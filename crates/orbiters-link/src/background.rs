//! A [`Link`] with its own small runtime, for an app that has none (the desktop's tray service; a phone's FFI later):
//! one worker thread and at most two blocking threads (the mailbox's HTTPS calls), stopped when dropped.

use crate::{BlobSource, Config, DeviceId, Handlers, Link, LinkError, LinkStatus, NetworkCost, Peers, Signalling};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

pub struct Background {
    runtime: Option<tokio::runtime::Runtime>,
    link: Option<Link>,
    reaching: std::sync::Mutex<std::collections::HashMap<DeviceId, tokio::task::JoinHandle<()>>>,
    /// Changes when every waiting dial is to be tried now ([`Background::redial`]).
    again: watch::Sender<()>,
    /// [`Config::redial_after`].
    redial_after: Duration,
    /// Its worker is gone ([`Background::alive`] found it so): nothing runs on it any more, nothing is waited for.
    dead: watch::Sender<bool>,
}

/// The name of the runtime's threads (a panic's note names it).
pub const THREAD: &str = "orbiters-link";

/// A new device key's secret (from the system's random source): what the device list (stream F) makes once per install.
pub fn new_secret_key() -> [u8; 32] {
    iroh::SecretKey::generate().to_bytes()
}

/// The key the LAN announcements are tagged with, from the account's current sync key (SPEC.md amendment, stream L: a
/// key only the member's devices have, changing with the key epoch). BLAKE3's key derivation, purpose-labelled.
pub fn lan_key_from(sync_key: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key("orbiters-link 2026-11-30 LAN tag key", sync_key)
}

/// The device id (public key) of a device key's secret.
pub fn device_id_of(secret: &[u8; 32]) -> DeviceId {
    iroh::SecretKey::from_bytes(secret).public()
}

impl Background {
    pub fn start(
        config: Config,
        peers: Arc<dyn Peers>,
        signalling: Arc<dyn Signalling>,
        source: Arc<dyn BlobSource>,
        cost: Arc<dyn NetworkCost>,
        handlers: Handlers,
    ) -> Result<Background, LinkError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .thread_name(THREAD)
            .enable_all()
            .build()
            .map_err(|e| LinkError::Start(e.to_string()))?;
        let redial_after = config.redial_after;
        let link = runtime.block_on(Link::start(config, peers, signalling, source, cost, handlers))?;
        Ok(Background { runtime: Some(runtime), link: Some(link), reaching: Default::default(), again: watch::channel(()).0, redial_after, dead: watch::channel(false).0 })
    }

    /// `f`, which gives the runtime something to do, unless the worker is gone. With its event queue closed tokio panics on
    /// the thread that hands it work or a timer too ("failed to wake I/O driver"): never the end of whoever asked (the actor),
    /// but the proof that it is dead.
    fn guarded<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        if *self.dead.borrow() {
            return None;
        }
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok();
        if done.is_none() {
            self.dead.send_replace(true);
        }
        done
    }

    fn link(&self) -> &Link {
        self.link.as_ref().expect("a running link")
    }

    /// Discard an abandoned partial, never a shared transfer in progress.
    /// Check the age under the same lock that admits a new fetch of this hash.
    pub fn discard_partial(&self, hash: &[u8; 32], age: Duration) {
        let inner = &self.link().inner;
        let dir = inner.blob_dir.join("partial");
        if crate::store::check_dir(&inner.blob_dir).is_err() || crate::store::check_dir(&dir).is_err() {
            return;
        }
        let path = dir.join(format!("{}.part", crate::blobs::hex(hash)));
        let active = crate::locked(&inner.fetching);
        if active.contains_key(hash) {
            return;
        }
        if std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.is_file() && (age.is_zero() || m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d >= age)))
        {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn id(&self) -> DeviceId {
        self.link().id()
    }

    pub fn status(&self) -> watch::Receiver<LinkStatus> {
        self.link().status()
    }

    /// See [`Link::on_addresses`].
    pub fn on_addresses(&self, noted: impl Fn() + Send + 'static) {
        self.guarded(|| {
            let _guard = self.runtime.as_ref().map(|r| r.enter());
            self.link().on_addresses(noted);
        });
    }

    /// See [`Link::peers_changed`].
    pub fn peers_changed(&self) {
        self.guarded(|| {
            let _guard = self.runtime.as_ref().map(|r| r.enter());
            self.link().peers_changed();
        });
    }

    /// See [`Link::signalling_changed`] (waits for the read).
    pub fn signalling_changed(&self) {
        let _ = self.try_block_on(|l| l.signalling_changed());
    }

    /// Start on admission, restart on a fresh publication and stop on removal.
    /// No server turn is needed to retry or notice a dropped connection.
    pub fn maintain_peers(&self, before: &[(DeviceId, Vec<u8>, u64)], after: &[(DeviceId, Vec<u8>, u64)]) {
        self.guarded(|| self.maintain_these(before, after));
    }

    fn maintain_these(&self, before: &[(DeviceId, Vec<u8>, u64)], after: &[(DeviceId, Vec<u8>, u64)]) {
        let ids = self.link().inner.peers.approved();
        let mut reaching = crate::locked(&self.reaching);
        reaching.retain(|peer, task| {
            let was = before.iter().find(|r| r.0 == *peer);
            let now = after.iter().find(|r| r.0 == *peer);
            let keep = ids.contains(peer) && was == now && !task.is_finished();
            if !keep {
                task.abort();
            }
            keep
        });
        for peer in ids.into_iter().filter(|id| *id != self.id()) {
            reaching.entry(peer).or_insert_with(|| self.maintain(peer));
        }
    }

    /// What to call when what kept this computer from the others is gone (macOS' local network permission was given):
    /// every device not connected is dialled now, not at the end of a wait that may be minutes long. A dial in progress
    /// is tried again at once if it fails; an open connection is not touched. It does not keep the link alive.
    pub fn redial(&self) -> impl Fn() + Send + Sync + 'static {
        let again = self.again.clone();
        move || {
            again.send_replace(());
        }
    }

    /// One dial loop per approved peer. A new address replaces the loop,
    /// never an established connection. Waiting for the RPC connection itself
    /// to close also works when a separate blob connection stays open.
    fn maintain(&self, peer: DeviceId) -> tokio::task::JoinHandle<()> {
        let inner = self.link().inner.clone();
        let mut again = self.again.subscribe();
        let redial_after = self.redial_after;
        self.runtime.as_ref().expect("a running link").spawn(async move {
            let mut misses = 0u32;
            while inner.approved(&peer) {
                again.borrow_and_update();
                let dial = inner.connection(peer, crate::wire::ALPN_RPC);
                let result = if misses < 2 && !inner.status.borrow().outbound_only_peers.contains(&peer) {
                    tokio::time::timeout(Duration::from_secs(5), dial).await.unwrap_or(Err(LinkError::Timeout))
                } else {
                    dial.await
                };
                match result {
                    Ok(conn) => {
                        misses = 0;
                        conn.closed().await;
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    Err(LinkError::NotApproved | LinkError::Stopped) => break,
                    Err(_) => {
                        inner.unreachable(peer);
                        let delay = (redial_after * (1u32 << misses.min(8))).min(Duration::from_secs(300));
                        misses = misses.saturating_add(1);
                        if let Ok(Ok(())) = tokio::time::timeout(delay, again.changed()).await {
                            misses = 0;
                        }
                    }
                }
            }
        })
    }

    /// See [`Link::reach_all`].
    pub fn reach_all(&self, again: Duration) {
        self.guarded(|| {
            let _guard = self.runtime.as_ref().map(|r| r.enter());
            self.link().reach_all(again);
        });
    }

    /// See [`Link::dial_back`].
    pub fn dial_back(&self, peer: DeviceId, alpn: &'static [u8]) {
        self.guarded(|| {
            let _guard = self.runtime.as_ref().map(|r| r.enter());
            self.link().dial_back(peer, alpn);
        });
    }

    /// Runs `f` on the link's runtime in the background (ended with it).
    pub fn spawn<F: Future<Output = ()> + Send + 'static>(&self, f: F) {
        self.guarded(|| {
            if let Some(r) = self.runtime.as_ref() {
                r.spawn(f);
            }
        });
    }

    /// See [`Link::sends_besides`].
    pub fn sends_besides(&self, kind: crate::wire::Kind) -> bool {
        self.link.as_ref().is_some_and(|l| l.sends_besides(kind))
    }

    /// See [`Link::recheck_inbound`].
    pub fn recheck_inbound(&self) {
        let _ = self.try_block_on(|l| l.recheck_inbound());
    }

    /// Whether its worker still runs what it is given: a task handed to it now comes back within `wait` (from a thread that
    /// is not the runtime's). Not: it is dead for good, and everything that waits on it is let go of. The worker is the only
    /// thread that polls the sockets AND the timers: without it no request is answered and no timeout ever ends.
    pub fn alive(&self, wait: Duration) -> bool {
        if *self.dead.borrow() {
            return false;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.spawn(async move {
            let _ = tx.try_send(());
        });
        let alive = !self.died() && rx.recv_timeout(wait).is_ok();
        if !alive {
            self.dead.send_replace(true);
        }
        alive
    }

    /// Whether [`Background::alive`] found its worker gone.
    pub fn died(&self) -> bool {
        *self.dead.borrow()
    }

    /// Runs `f` with the link on its runtime and waits for it (from a thread that is not the runtime's), or until the link
    /// is found dead ([`Background::alive`]): the timeouts inside `f` do not end by themselves then.
    pub fn try_block_on<'a, F, Fut, T>(&'a self, f: F) -> Result<T, LinkError>
    where
        F: FnOnce(&'a Link) -> Fut,
        Fut: Future<Output = T> + 'a,
    {
        let runtime = self.runtime.as_ref().ok_or(LinkError::Stopped)?;
        let mut dead = self.dead.subscribe();
        if *dead.borrow_and_update() {
            return Err(LinkError::Stopped);
        }
        self.guarded(|| {
            runtime.block_on(async {
                tokio::select! {
                    biased;
                    done = f(self.link()) => Ok(done),
                    _ = dead.changed() => Err(LinkError::Stopped),
                }
            })
        })
        .unwrap_or(Err(LinkError::Stopped))
    }

    /// [`Background::try_block_on`] for the tests and tools, which end with their link.
    pub fn block_on<'a, F, Fut, T>(&'a self, f: F) -> T
    where
        F: FnOnce(&'a Link) -> Fut,
        Fut: Future<Output = T> + 'a,
    {
        let runtime = self.runtime.as_ref().expect("a running link");
        runtime.block_on(f(self.link()))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        // The polite end below waits with a timeout, which would never end without the worker.
        if !self.alive(Duration::from_secs(3)) {
            if let Some(runtime) = self.runtime.take() {
                let link = self.link.take();
                // What it wakes as it ends may panic here too ([`Background::guarded`]).
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let guard = runtime.enter();
                    drop(link);
                    drop(guard);
                }));
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.shutdown_background()));
            }
            return;
        }
        for (_, dial) in crate::locked(&self.reaching).drain() {
            dial.abort();
        }
        if let (Some(runtime), Some(link)) = (self.runtime.as_ref(), self.link.take()) {
            // Closing politely tells the other devices at once; never more than two seconds of an app's quit.
            runtime.block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(2), link.shutdown()).await;
            });
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
    }
}
