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
}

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
            .thread_name("orbiters-link")
            .enable_all()
            .build()
            .map_err(|e| LinkError::Start(e.to_string()))?;
        let link = runtime.block_on(Link::start(config, peers, signalling, source, cost, handlers))?;
        Ok(Background { runtime: Some(runtime), link: Some(link) })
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

    /// See [`Link::peers_changed`].
    pub fn peers_changed(&self) {
        let _guard = self.runtime.as_ref().map(|r| r.enter());
        self.link().peers_changed();
    }

    /// See [`Link::signalling_changed`] (waits for the read).
    pub fn signalling_changed(&self) {
        self.block_on(|l| l.signalling_changed());
    }

    /// See [`Link::reach_all`].
    pub fn reach_all(&self, again: Duration) {
        let _guard = self.runtime.as_ref().map(|r| r.enter());
        self.link().reach_all(again);
    }

    /// See [`Link::dial_back`].
    pub fn dial_back(&self, peer: DeviceId, alpn: &'static [u8]) {
        let _guard = self.runtime.as_ref().map(|r| r.enter());
        self.link().dial_back(peer, alpn);
    }

    /// Runs `f` on the link's runtime in the background (ended with it).
    pub fn spawn<F: Future<Output = ()> + Send + 'static>(&self, f: F) {
        if let Some(r) = self.runtime.as_ref() {
            r.spawn(f);
        }
    }

    /// See [`Link::recheck_inbound`].
    pub fn recheck_inbound(&self) {
        self.block_on(|l| l.recheck_inbound());
    }

    /// Runs `f` with the link on its runtime and waits for it (from a thread that is not the runtime's).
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
