//! Each account reads incremental pages directly from its peers. The account and
//! database path are chosen locally, never from a network request.
pub mod library;
mod store;
#[cfg(test)]
mod tests;

use anyhow::{ensure, Result};
use orbiters_core::{history_store, locks::*};
use orbiters_link::{wire::HISTORY, Background, Handlers, PeerPath, Reply};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct Scope {
    path: PathBuf,
    account: String,
    until: Instant,
    current: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Scope {
    fn valid(&self) -> bool {
        Instant::now() < self.until && (self.current)()
    }
}

/// The outcome of the last pull from one direct peer for the current account.
/// No account, path, record contents or remote error strings enter the UI.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HistoryState {
    Synced(u64),
    Connecting,
    Account,
    More,
    Local,
    Space,
    Remote,
    Update,
    Link,
}

#[derive(Debug)]
struct Problem(HistoryState, &'static str);
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}
impl std::error::Error for Problem {}

fn reply_data(reply: Reply) -> Result<Vec<u8>> {
    let problem = match reply {
        Reply::Ok(data) => return Ok(data.to_vec()),
        Reply::Ignored | Reply::Version(_) => Problem(HistoryState::Update, "history protocol unavailable"), // i18n: not shown (diagnostic)
        Reply::Failed(reason) if reason == "account" => Problem(HistoryState::Account, "history account unavailable"), // i18n: not shown (diagnostic)
        Reply::Failed(_) => Problem(HistoryState::Remote, "remote history unavailable"),                     // i18n: not shown (diagnostic)
        Reply::Busy => Problem(HistoryState::Remote, "remote history busy"),                                 // i18n: not shown (diagnostic)
        Reply::NotApproved => Problem(HistoryState::Link, "history link refused"),                           // i18n: not shown (diagnostic)
    };
    Err(problem.into())
}

fn failure(error: &anyhow::Error) -> HistoryState {
    if error.downcast_ref::<rusqlite::Error>().and_then(|e| e.sqlite_error_code()) == Some(rusqlite::ErrorCode::DiskFull)
        || error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull)
    {
        return HistoryState::Space;
    }
    if error.is::<orbiters_link::LinkError>() || error.is::<tokio::time::error::Elapsed>() {
        return HistoryState::Link;
    }
    if error.is::<serde_json::Error>() {
        return HistoryState::Remote;
    }
    error.downcast_ref::<Problem>().map_or(HistoryState::Local, |p| p.0)
}

// Don't print any peer-supplied values, SQL arguments, paths or record contents.
fn cause(error: &anyhow::Error) -> String {
    if let Some(e) = error.downcast_ref::<rusqlite::Error>() {
        return format!("SQLite {:?}", e.sqlite_error_code()); // i18n: not shown (diagnostic)
    }
    if let Some(e) = error.downcast_ref::<std::io::Error>() {
        return format!("I/O {:?}", e.kind()); // i18n: not shown (diagnostic)
    }
    if let Some(e) = error.downcast_ref::<serde_json::Error>() {
        return format!("JSON {:?}", e.classify()); // i18n: not shown (diagnostic)
    }
    if let Some(e) = error.downcast_ref::<orbiters_link::LinkError>() {
        return match e {
            orbiters_link::LinkError::Protocol(_) => "link protocol error".into(), // i18n: not shown (diagnostic)
            orbiters_link::LinkError::Closed(_) => "connection closed".into(),     // i18n: not shown (diagnostic)
            orbiters_link::LinkError::Start(_) => "link start failed".into(),      // i18n: not shown (diagnostic)
            _ => e.to_string(),
        };
    }
    error.to_string()
}

#[derive(Clone, Default)]
pub struct Exchange {
    scope: Arc<Mutex<Option<Scope>>>,
    working: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Instant>>>,
    results: Arc<Mutex<HashMap<String, HistoryState>>>,
    changed: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Exchange {
    pub fn with_wake(changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { changed: Some(changed), ..Self::default() }
    }

    pub fn state(&self, peer: &str) -> HistoryState {
        if self.scope.locked().is_none() {
            return HistoryState::Account;
        }
        self.results.locked().get(peer).copied().unwrap_or(HistoryState::Connecting)
    }

    fn report(&self, account: &str, peer: String, result: HistoryState) {
        let scope = self.scope.locked();
        if scope.as_ref().is_none_or(|s| s.account != account) {
            return;
        }
        let previous = self.results.locked().insert(peer, result);
        drop(scope);
        if previous != Some(result) {
            if let Some(wake) = &self.changed {
                wake();
            }
        }
    }

    fn active(&self) -> Option<Scope> {
        let scope = self.scope.locked().clone();
        scope.filter(Scope::valid)
    }
    pub fn stop(&self) {
        let mut scope = self.scope.locked();
        *scope = None;
        self.results.locked().clear();
        *self.last.locked() = None;
    }

    pub fn handlers(&self, handlers: Handlers) -> Handlers {
        let service = self.clone();
        let guard = self.clone();
        handlers
            .on_request(HISTORY, move |_, body| {
                let service = service.clone();
                async move {
                    let work = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                        let q: store::Ask = serde_json::from_slice(&body)?;
                        let scope = service.active().ok_or_else(|| anyhow::anyhow!("offline"))?;
                        ensure!(scope.account == q.account, Problem(HistoryState::Account, "history account unavailable")); // i18n: not shown (diagnostic)
                        let mut db = history_store::open(&scope.path)?;
                        store::setup(&mut db)?;
                        let page = store::page(&db, &q)?;
                        ensure!(scope.valid() && service.active().is_some_and(|s| s.account == q.account));
                        Ok(serde_json::to_vec(&page)?)
                    })
                    .await;
                    match work {
                        Ok(Ok(data)) => Ok(data.into()),
                        Ok(Err(e)) => {
                            orbiters_core::log_warn!("devices: could not serve history ({cause})", cause = cause(&e)); // i18n: not shown (diagnostic)
                            Err(if failure(&e) == HistoryState::Account { "account" } else { "unavailable" }.into())
                        }
                        Err(_) => {
                            orbiters_core::log_warn!("devices: history reader stopped"); // i18n: not shown (diagnostic)
                            Err("unavailable".into())
                        }
                    }
                }
            })
            .guard(HISTORY, move || guard.active().is_some())
    }

    /// The caller refreshes this lease only after checking the signed roster.
    pub fn turn(&self, bg: &Arc<Background>, account: String, path: PathBuf, until: Instant, current: Arc<dyn Fn() -> bool + Send + Sync>) {
        self.turn_with_game(bg, account, path, until, current, Arc::new(|| false));
    }

    pub fn turn_with_game(
        &self,
        bg: &Arc<Background>,
        account: String,
        path: PathBuf,
        until: Instant,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
        playing: Arc<dyn Fn() -> bool + Send + Sync>,
    ) {
        let scope = Scope { account, path, until, current };
        {
            let mut active = self.scope.locked();
            if active.as_ref().is_none_or(|s| s.account != scope.account) {
                self.results.locked().clear();
                *self.last.locked() = None;
            }
            *active = Some(scope.clone());
        }
        let peers: Vec<_> = bg.status().borrow().peers.iter().filter_map(|(id, p)| matches!(p, PeerPath::Direct { .. }).then_some(*id)).collect();
        if peers.is_empty() || self.last.locked().is_some_and(|t| t.elapsed() < Duration::from_secs(3)) || self.working.swap(true, Ordering::AcqRel) {
            return;
        }
        *self.last.locked() = Some(Instant::now());
        let service = self.clone();
        let weak = Arc::downgrade(bg);
        // Keep SQLite and waits for remote machines off both the actor and iroh's worker.
        let mut targets = std::collections::VecDeque::from(peers.clone());
        let account_for_failure = scope.account.clone();
        let started = std::thread::Builder::new().name("device-history".into()).spawn(move || {
            while let Some(id) = targets.pop_front() {
                if !scope.valid() {
                    break;
                }
                let peer = id.to_string();
                let sync = || -> Result<HistoryState> {
                    ensure!(scope.valid());
                    let mut db = history_store::open(&scope.path)?;
                    store::setup(&mut db)?;
                    for _ in 0..64 {
                        if playing() {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        ensure!(scope.valid());
                        ensure!(service.active().is_some_and(|s| s.account == scope.account));
                        let q = store::cursor(&db, &peer, &scope.account)?;
                        let bytes = serde_json::to_vec(&q)?;
                        let bg = weak.upgrade().ok_or(orbiters_link::LinkError::Stopped)?;
                        let reply = bg.block_on(|link| async { tokio::time::timeout(Duration::from_secs(8), link.call(id, HISTORY, &bytes)).await })??;
                        let data = reply_data(reply)?;
                        ensure!(scope.valid() && service.active().is_some_and(|s| s.account == scope.account));
                        ensure!(
                            matches!(bg.status().borrow().peers.get(&id), Some(PeerPath::Direct { .. })),
                            Problem(HistoryState::Link, "history disconnected") // i18n: not shown (SQL or diagnostic)
                        ); // i18n: not shown (diagnostic)
                        let page: store::Page = serde_json::from_slice(&data)?;
                        let more = page.more;
                        store::apply(&mut db, &peer, &q, page)?;
                        if !more {
                            return Ok(HistoryState::Synced(orbiters_core::diagnostics::now_ms()));
                        }
                    }
                    Ok(HistoryState::More)
                };
                let state = match sync() {
                    Ok(state) => state,
                    Err(e) => {
                        orbiters_core::log_warn!("devices: history pull interrupted ({cause})", cause = cause(&e)); // i18n: not shown (diagnostic)
                        failure(&e)
                    }
                };
                if scope.valid() {
                    service.report(&scope.account, peer, state);
                    // Rotate among direct peers. During a game leave further
                    // batches to the next normal turn. Never extend the lease.
                    if continue_copy(state, playing()) {
                        targets.push_back(id);
                        std::thread::yield_now();
                    }
                }
            }
            service.working.store(false, Ordering::Release);
        });
        if let Err(e) = started {
            orbiters_core::log_warn!("devices: history thread could not start ({kind:?})", kind = e.kind()); // i18n: not shown (diagnostic)
            self.working.store(false, Ordering::Release);
            for id in peers {
                self.report(&account_for_failure, id.to_string(), HistoryState::Local);
            }
        }
    }
}

fn continue_copy(state: HistoryState, playing: bool) -> bool {
    state == HistoryState::More && !playing
}
