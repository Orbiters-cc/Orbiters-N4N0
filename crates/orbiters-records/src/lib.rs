//! Each account reads incremental pages directly from its peers. The account and
//! database path are chosen locally, never from a network request.
pub mod library;
mod store;
#[cfg(test)]
mod tests;

use anyhow::{ensure, Result};
use orbiters_core::{history_store, locks::*};
use orbiters_link::{wire::HISTORY, Background, Handlers, PeerPath, Reply};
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

#[derive(Clone, Default)]
pub struct Exchange {
    scope: Arc<Mutex<Option<Scope>>>,
    working: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Instant>>>,
}

impl Exchange {
    fn active(&self) -> Option<Scope> {
        let scope = self.scope.locked().clone();
        scope.filter(Scope::valid)
    }
    pub fn stop(&self) {
        *self.scope.locked() = None;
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
                        ensure!(scope.account == q.account);
                        let mut db = history_store::open(&scope.path)?;
                        store::setup(&mut db)?;
                        let page = store::page(&db, &q)?;
                        ensure!(scope.valid() && service.active().is_some_and(|s| s.account == q.account));
                        Ok(serde_json::to_vec(&page)?)
                    })
                    .await;
                    match work {
                        Ok(Ok(data)) => Ok(data.into()),
                        _ => Err("unavailable".into()),
                    }
                }
            })
            .guard(HISTORY, move || guard.active().is_some())
    }

    /// The caller refreshes this lease only after checking the signed roster.
    pub fn turn(&self, bg: &Arc<Background>, account: String, path: PathBuf, until: Instant, current: Arc<dyn Fn() -> bool + Send + Sync>) {
        let scope = Scope { account, path, until, current };
        *self.scope.locked() = Some(scope.clone());
        let peers: Vec<_> = bg.status().borrow().peers.iter().filter_map(|(id, p)| matches!(p, PeerPath::Direct { .. }).then_some(*id)).collect();
        if peers.is_empty() || self.last.locked().is_some_and(|t| t.elapsed() < Duration::from_secs(3)) || self.working.swap(true, Ordering::AcqRel) {
            return;
        }
        *self.last.locked() = Some(Instant::now());
        let service = self.clone();
        let weak = Arc::downgrade(bg);
        // Keep SQLite and waits for remote machines off both the actor and iroh's worker.
        let started = std::thread::Builder::new().name("device-history".into()).spawn(move || {
            for id in peers {
                let sync = || -> Result<()> {
                    ensure!(scope.valid());
                    let mut db = history_store::open(&scope.path)?;
                    store::setup(&mut db)?;
                    for _ in 0..64 {
                        ensure!(service.active().is_some_and(|s| s.account == scope.account));
                        let peer = id.to_string();
                        let q = store::cursor(&db, &peer, &scope.account)?;
                        let bytes = serde_json::to_vec(&q)?;
                        let Some(bg) = weak.upgrade() else { break };
                        let reply = bg.block_on(|link| async { tokio::time::timeout(Duration::from_secs(8), link.call(id, HISTORY, &bytes)).await })??;
                        let Reply::Ok(data) = reply else { break };
                        ensure!(scope.valid() && service.active().is_some_and(|s| s.account == scope.account));
                        ensure!(matches!(bg.status().borrow().peers.get(&id), Some(PeerPath::Direct { .. })));
                        let page: store::Page = serde_json::from_slice(&data)?;
                        let more = page.more;
                        store::apply(&mut db, &peer, &q, page)?;
                        if !more {
                            break;
                        }
                    }
                    Ok(())
                };
                if sync().is_err() {
                    orbiters_core::log_warn!("devices: history sync interrupted, retrying on the next turn"); // i18n: not shown (SQL or diagnostic)
                }
            }
            service.working.store(false, Ordering::Release);
        });
        if started.is_err() {
            self.working.store(false, Ordering::Release);
        }
    }
}
