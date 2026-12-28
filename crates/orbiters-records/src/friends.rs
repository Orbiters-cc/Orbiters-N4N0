//! Friends in common between the person's own computers (batch 1262, `orbiters_core::friend_graph`): what one has read from VRChat, the
//! others need not read again.
//!
//! - A computer asks the others while its graph is open: first which friends each has and when they were read, then those it has not or has older.
//!   So a full graph is sent once, and next to nothing after it.
//! - It is asked for one VRChat account and answered only when that is the one in use there. Direct paths only; the link itself admits nobody
//!   but the person's own computers. An N4N0 that does not know the request answers that it does not, which is nothing from there.
//! - What another computer gave is not passed on: each asks everyone itself, and what a removed one gave can go.
//! - Who asked lately has its graph open: of two of them one reads from the other end ([`Exchange::behind`]).
use anyhow::{ensure, Result};
use orbiters_core::friend_graph::{Kept, Record};
use orbiters_core::locks::*;
use orbiters_link::{wire::FRIENDS, Background, DeviceId, Handlers, PeerPath, Reply};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Asked again this often while the graph is open.
pub const EVERY: Duration = Duration::from_secs(20);
/// Who asked within this has its graph open too.
const READS_TOO: Duration = Duration::from_secs(50);
const ANSWER: Duration = Duration::from_secs(8);
/// Friends told of at once, and asked for at once. (An account with more shares the first ones.)
const TELLS: usize = 12_000;
const ASKS: usize = 1_000;
/// Records are sent up to about this many bytes at once.
const SENDS: usize = 700 * 1024;

#[derive(Serialize, Deserialize)]
struct Ask {
    account: String,
    /// Whose records; nobody: which there are.
    #[serde(default)]
    of: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Told {
    #[serde(default)]
    have: Vec<(String, i64)>,
    #[serde(default)]
    records: Vec<Record>,
}

/// What the service does for it.
pub trait Host: Send + Sync {
    /// The VRChat account in use, while the person's computers are used together. None: nothing is asked or answered.
    fn account(&self) -> Option<String>;
    /// Whether VRChat is shared with that computer (it may be stopped for one alone).
    fn with(&self, computer: &str) -> bool;
    /// All that is known of that account's friends.
    fn records(&self, account: &str) -> Vec<Record>;
    /// Another computer has these.
    fn take(&self, account: &str, records: Vec<Record>);
}

#[derive(Default)]
struct Shared {
    /// Until when the link's roster counts.
    host: Mutex<Option<(Arc<dyn Host>, Instant)>>,
    link: Mutex<Weak<Background>>,
    asking: AtomicUsize,
    asked: Mutex<HashMap<DeviceId, Instant>>,
}

#[derive(Clone, Default)]
pub struct Exchange(Arc<Shared>);

/// As the devices are called everywhere else.
fn name(id: DeviceId) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(id.as_bytes())
}

impl Exchange {
    /// The link runs, and who the person's computers are was verified: good until then.
    pub fn turn(&self, link: &Arc<Background>, host: Arc<dyn Host>, until: Instant) {
        *self.0.link.locked() = Arc::downgrade(link);
        *self.0.host.locked() = Some((host, until));
    }

    pub fn stop(&self) {
        *self.0.host.locked() = None;
        self.0.asked.locked().clear();
    }

    fn host(&self) -> Option<Arc<dyn Host>> {
        self.0.host.locked().as_ref().filter(|(_, until)| Instant::now() < *until).map(|(h, _)| h.clone())
    }

    /// `computer` may have what there is of `account`.
    fn host_for(&self, account: &str, computer: DeviceId) -> Option<Arc<dyn Host>> {
        self.host().filter(|h| h.account().as_deref() == Some(account) && h.with(&name(computer)))
    }

    pub fn handlers(&self, handlers: Handlers) -> Handlers {
        let (service, guard) = (self.clone(), self.clone());
        handlers
            .on_request(FRIENDS, move |from, body| {
                let service = service.clone();
                async move {
                    let told = tokio::task::spawn_blocking(move || service.told(from, &body)).await;
                    match told {
                        Ok(Ok(data)) => Ok(data.into()),
                        _ => Err("account".into()),
                    }
                }
            })
            .guard(FRIENDS, move || guard.host().is_some())
    }

    fn told(&self, from: DeviceId, body: &[u8]) -> Result<Vec<u8>> {
        let ask: Ask = serde_json::from_slice(body)?;
        let host = self.host_for(&ask.account, from);
        ensure!(host.is_some());
        let own = host.map(|h| h.records(&ask.account)).unwrap_or_default().into_iter().filter(|(_, _, k)| k.by.is_none());
        let mut told = Told::default();
        if ask.of.is_empty() {
            self.0.asked.locked().insert(from, Instant::now());
            told.have = own.map(|(id, at, _)| (id, at)).take(TELLS).collect();
        } else {
            let of: std::collections::HashSet<&String> = ask.of.iter().collect();
            let mut size = 0;
            for record in own.filter(|(id, _, _)| of.contains(id)) {
                size += 120 + record.2.with.iter().map(|id| id.len() + 3).sum::<usize>();
                if size > SENDS && !told.records.is_empty() {
                    break;
                }
                told.records.push(record);
            }
        }
        // Another account since, or not shared any more.
        ensure!(self.host_for(&ask.account, from).is_some());
        Ok(serde_json::to_vec(&told)?)
    }

    /// Asks the others for what they have of the account in use, each on a thread of its own. Whether there is anybody to ask.
    pub fn ask(&self) -> bool {
        let (Some(host), Some(link)) = (self.host(), self.0.link.locked().upgrade()) else { return false };
        let Some(account) = host.account() else { return false };
        let near: Vec<DeviceId> = link.status().borrow().peers.iter().filter(|(id, p)| matches!(p, PeerPath::Direct { .. }) && host.with(&name(**id))).map(|(id, _)| *id).collect();
        if near.is_empty() || self.busy() {
            return !near.is_empty();
        }
        for id in near {
            self.0.asking.fetch_add(1, Ordering::SeqCst);
            let (this, account) = (self.clone(), account.clone());
            let began = std::thread::Builder::new().name("device-friends".into()).spawn(move || {
                let _done = Done(&this.0.asking);
                match this.pull(id, &account) {
                    Ok(0) => {}
                    Ok(n) => orbiters_core::log_info!("devices: {n} friends' records came from another computer", n = n), // i18n: not shown (the log)
                    Err(_) => orbiters_core::log_info!("devices: another computer has no friends in common to give now"), // i18n: not shown (the log)
                }
            });
            if began.is_err() {
                self.0.asking.fetch_sub(1, Ordering::SeqCst);
            }
        }
        true
    }

    /// Still waiting for an answer.
    pub fn busy(&self) -> bool {
        self.0.asking.load(Ordering::SeqCst) > 0
    }

    /// Another computer has its graph open too and comes before this one: it reads from the front, this one from the end.
    pub fn behind(&self) -> bool {
        let Some(me) = self.0.link.locked().upgrade().map(|l| l.id()) else { return false };
        self.0.asked.locked().iter().any(|(id, at)| at.elapsed() < READS_TOO && id.as_bytes() < me.as_bytes())
    }

    fn pull(&self, id: DeviceId, account: &str) -> Result<usize> {
        let known: HashMap<String, i64> = self.host_for(account, id).map(|h| h.records(account)).unwrap_or_default().into_iter().map(|(id, at, _)| (id, at)).collect();
        let have = self.call(id, &Ask { account: account.into(), of: Vec::new() })?.have;
        let mut want: Vec<String> = have.into_iter().filter(|(id, at)| known.get(id).is_none_or(|k| k < at)).map(|(id, _)| id).collect();
        let (by, mut n) = (name(id), 0);
        while !want.is_empty() {
            let of: Vec<String> = want.iter().take(ASKS).cloned().collect();
            let mut records = self.call(id, &Ask { account: account.into(), of: of.clone() })?.records;
            records.retain(|(id, _, _)| of.contains(id));
            if records.is_empty() {
                break;
            }
            let came: std::collections::HashSet<String> = records.iter().map(|r| r.0.clone()).collect();
            want.retain(|id| !came.contains(id));
            n += records.len();
            // Theirs, whatever it says of itself.
            let records = records.into_iter().map(|(id, at, k)| (id, at, Kept { by: Some(by.clone()), ..k })).collect();
            let Some(host) = self.host_for(account, id) else { break };
            host.take(account, records);
        }
        Ok(n)
    }

    fn call(&self, id: DeviceId, ask: &Ask) -> Result<Told> {
        let link = self.0.link.locked().upgrade().ok_or(orbiters_link::LinkError::Stopped)?;
        ensure!(self.host_for(&ask.account, id).is_some());
        let body = serde_json::to_vec(ask)?;
        let reply = link.try_block_on(|l| async { tokio::time::timeout(ANSWER, l.call(id, FRIENDS, &body)).await })???;
        let Reply::Ok(data) = reply else { anyhow::bail!("nothing from there") }; // i18n: not shown (diagnostic)
        Ok(serde_json::from_slice(&data)?)
    }
}

struct Done<'a>(&'a AtomicUsize);
impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
