//! Captures published one at a time and in the order asked, as Photos & captures' Share publicly does it
//! (controller/shares.rs `share`, its upload records, the same files), without a notice for each: for hundreds of them while
//! nobody watches. The library and the Map explorer are refreshed after each all the same.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use super::Controller;
use crate::addon::host::PublishSeen;
use orbiters_core::account::Server;
use orbiters_core::shares;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// How a queued picture is published: Photos & captures' share for real ([`super::shares::share`]), a stand-in in tests.
type ShareFn = Arc<dyn Fn(Server, super::shares::Entry, shares::Share, super::shares::Report) -> anyhow::Result<shares::Shared> + Send + Sync>;

/// A picture waiting to be published.
pub(super) struct Job {
    pub dir: PathBuf,
    pub server: Server,
    pub entry: super::shares::Entry,
    pub public: bool,
}

/// Publishing, one picture at a time and in the order asked, pacing itself on Orbiters' answer: a 429 holds the queue until
/// its `Retry-After` has passed (nothing is sent meanwhile: each refused request counts in Orbiters' window), then the
/// same picture goes again. What Orbiters accepted of it before (its upload, by the upload records) is not sent again.
///
/// Why: on the world tour (2026-11-15 05:55 to 05:58Z) twelve publishes went at once, the thirteenth and every retry got
/// "Too many attempts": production's `POST /maps/worlds/:worldId/previews` allows 12 an hour (`maps-preview-upload`, a
/// fixed window from the first upload).
pub(super) struct Pacer {
    /// By session folder: the environment it goes to, and where it stands.
    jobs: Mutex<HashMap<PathBuf, (Server, PublishSeen)>>,
    queue: Mutex<VecDeque<Job>>,
    /// Orbiters asked to wait until then, per environment.
    hold: Mutex<Vec<(Server, Instant)>>,
    working: Mutex<bool>,
    share: ShareFn,
    /// After each picture (refresh the library and the Map explorer).
    after: Arc<dyn Fn() + Send + Sync>,
}

impl Pacer {
    fn new(share: ShareFn, after: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { jobs: Mutex::default(), queue: Mutex::default(), hold: Mutex::default(), working: Mutex::new(false), share, after })
    }

    /// The real one: Photos & captures' own share, the library and the Map explorer refreshed after each.
    pub fn for_controller(ctl: Weak<Controller>) -> Arc<Self> {
        let after: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(ctl) = ctl.upgrade() {
                ctl.bump_library();
                ctl.refresh_maps();
            }
        });
        Self::new(Arc::new(|server, entry, request, report| super::shares::share(server, entry, request, report)), after)
    }

    /// Whether anything is queued or under way.
    pub fn busy(&self) -> bool {
        self.jobs.lock().unwrap().values().any(|(_, seen)| matches!(seen, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }))
    }

    /// Seconds Orbiters still asked to wait, in that environment.
    fn wait_s(&self, server: Server) -> Option<u64> {
        let until = self.hold.lock().unwrap().iter().find(|(s, _)| *s == server)?.1;
        let left = until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then(|| left.as_secs().max(1))
    }

    /// Queued: published in its turn. A picture already queued or under way is not queued twice.
    pub fn add(self: &Arc<Self>, job: Job) {
        {
            let mut jobs = self.jobs.lock().unwrap();
            if matches!(jobs.get(&job.dir), Some((_, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }))) {
                return;
            }
            jobs.insert(job.dir.clone(), (job.server, stage(super::shares::Stage::Waiting)));
        }
        self.queue.lock().unwrap().push_back(job);
        let mut working = self.working.lock().unwrap();
        if !*working {
            *working = true;
            let me = self.clone();
            if std::thread::Builder::new().name("paced-publish".into()).spawn(move || me.work()).is_err() {
                *working = false;
            }
        }
    }

    fn work(self: Arc<Self>) {
        loop {
            let job = {
                let mut queue = self.queue.lock().unwrap();
                match queue.pop_front() {
                    Some(job) => job,
                    None => {
                        *self.working.lock().unwrap() = false;
                        return;
                    }
                }
            };
            // Orbiters asked to wait: nothing goes until then.
            if let Some(wait) = self.wait_s(job.server) {
                self.queue.lock().unwrap().push_front(job);
                std::thread::sleep(Duration::from_secs(wait.min(5)));
                continue;
            }
            let (jobs, dir, server) = (&self.jobs, job.dir.clone(), job.server);
            let report = |s: super::shares::Stage| {
                jobs.lock().unwrap().insert(dir.clone(), (server, stage(s)));
            };
            let request = shares::Share { public: job.public, recipients: Vec::new(), acknowledge_explicit: false, message: String::new() };
            let explicit = job.public && job.entry.content.explicit;
            match (self.share)(server, job.entry.clone(), request, &report) {
                Ok(shares::Shared::Item { item, .. }) => {
                    self.jobs.lock().unwrap().insert(dir, (server, done(server, &item)));
                }
                Ok(_) => {
                    self.jobs.lock().unwrap().insert(dir, (server, PublishSeen::Failed { message: "Orbiters answered with a share request, not the item.".into(), explicit: false })); // i18n: not shown (an AI client reads it)
                }
                Err(e) => match e.downcast_ref::<shares::RateLimited>() {
                    Some(limited) => {
                        let mut hold = self.hold.lock().unwrap();
                        hold.retain(|(s, _)| *s != server);
                        hold.push((server, Instant::now() + Duration::from_secs(limited.retry_after_s)));
                        drop(hold);
                        self.jobs.lock().unwrap().insert(dir, (server, PublishSeen::RateLimited { retry_after_s: limited.retry_after_s, ahead: 0 }));
                        self.queue.lock().unwrap().push_front(job);
                    }
                    None => {
                        self.jobs.lock().unwrap().insert(dir, (server, PublishSeen::Failed { message: format!("{e:#}"), explicit }));
                    }
                },
            }
            (self.after)();
        }
    }

    /// Where a picture publishing from here stands, a wait said with the seconds left now and its place in the queue.
    pub fn seen(&self, dir: &Path) -> Option<(Server, PublishSeen)> {
        let (server, seen) = self.jobs.lock().unwrap().get(dir).cloned()?;
        let queued = self.queue.lock().unwrap().iter().filter(|j| j.server == server).position(|j| j.dir == dir);
        match (self.wait_s(server), queued, seen) {
            (Some(wait), Some(ahead), PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }) => Some((server, PublishSeen::RateLimited { retry_after_s: wait, ahead })),
            (None, Some(_), PublishSeen::RateLimited { .. }) => Some((server, stage(super::shares::Stage::Waiting))),
            (_, _, seen) => Some((server, seen)),
        }
    }
}

/// A published item's page: a public capture's own page, else the account's gallery (only its owner sees a private one).
fn link(server: Server, item: &shares::Item) -> String {
    if item.public {
        format!("{}maps/{}/captures/{}", server.website(), item.world.id, item.id)
    } else {
        format!("{}gallery", server.website())
    }
}

pub(super) fn done(server: Server, item: &shares::Item) -> PublishSeen {
    PublishSeen::Done { id: item.id, public: item.public, link: link(server, item), world_id: item.world.id.clone() }
}

fn stage(stage: super::shares::Stage) -> PublishSeen {
    use super::shares::Stage;
    let (name, sent, total) = match stage {
        Stage::Starting => ("starting", 0, 0),
        Stage::Waiting => ("waiting", 0, 0),
        Stage::Preparing => ("preparing", 0, 0),
        Stage::Sending { sent, total } => ("sending", sent, total),
        Stage::Replacing => ("replacing", 0, 0),
        Stage::Sharing => ("sharing", 0, 0),
        Stage::Items { .. } => ("sharing", 0, 0),
    };
    PublishSeen::Running { stage: name.into(), sent, total }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::shares::{Entry, Stage};
    use orbiters_core::shares::Kind;

    fn item(id: u64, public: bool) -> shares::Item {
        shares::Item { kind: Kind::Capture, id, public, mine: true, ..Default::default() }
    }

    fn entry() -> Entry {
        crate::controller::shares::remote_entry(shares::Item::default())
    }

    /// The tour's case: Orbiters takes a few, then answers 429 with Retry-After. The queue goes one at a time, sends nothing
    /// while asked to wait (each refused request counts in Orbiters' window), says the wait with its seconds and each
    /// picture's place, then goes on by itself with the same picture.
    #[test]
    fn publishing_paces_itself_on_orbiters_retry_after_and_goes_on_by_itself() {
        let sent: Arc<Mutex<Vec<(PathBuf, Instant)>>> = Arc::default();
        let allowed = Arc::new(Mutex::new(2usize));
        let at_once = Arc::new(Mutex::new((0usize, 0usize)));
        let share: ShareFn = {
            let (sent, allowed, at_once) = (sent.clone(), allowed.clone(), at_once.clone());
            Arc::new(move |_server, entry: Entry, request: shares::Share, report: crate::controller::shares::Report| {
                let dir = match entry.local.as_ref() {
                    Some(crate::controller::shares::Local::Session(d)) => d.clone(),
                    _ => PathBuf::new(),
                };
                {
                    let mut n = at_once.lock().unwrap();
                    n.0 += 1;
                    n.1 = n.1.max(n.0);
                }
                report(Stage::Sending { sent: 1, total: 2 });
                std::thread::sleep(Duration::from_millis(30));
                at_once.lock().unwrap().0 -= 1;
                let mut left = allowed.lock().unwrap();
                sent.lock().unwrap().push((dir.clone(), Instant::now()));
                if *left == 0 {
                    return Err(shares::RateLimited { retry_after_s: 2, message: "Too many attempts. Please wait before trying again.".into() }.into());
                }
                *left -= 1;
                let id = sent.lock().unwrap().len() as u64;
                Ok(shares::Shared::Item { explorer: None, item: item(id, request.public) })
            })
        };
        let pacer = Pacer::new(share, Arc::new(|| {}));
        let dirs: Vec<PathBuf> = (0..4).map(|n| PathBuf::from(format!("picture-{n}"))).collect();
        for dir in &dirs {
            let mut e = entry();
            e.local = Some(crate::controller::shares::Local::Session(dir.clone()));
            pacer.add(Job { dir: dir.clone(), server: Server::Production, entry: e, public: true });
            // Asked twice: queued once.
            let mut e = entry();
            e.local = Some(crate::controller::shares::Local::Session(dir.clone()));
            pacer.add(Job { dir: dir.clone(), server: Server::Production, entry: e, public: true });
        }
        // Two go, the third is refused: the queue holds, says so, and sends nothing for 2 s.
        let until = Instant::now() + Duration::from_secs(5);
        while !matches!(pacer.seen(&dirs[2]), Some((_, PublishSeen::RateLimited { .. }))) {
            assert!(Instant::now() < until, "never held");
            std::thread::sleep(Duration::from_millis(10));
        }
        let refused_at = Instant::now();
        assert!(matches!(pacer.seen(&dirs[0]), Some((_, PublishSeen::Done { id: 1, .. }))));
        assert!(matches!(pacer.seen(&dirs[2]), Some((_, PublishSeen::RateLimited { retry_after_s: 1..=2, ahead: 0 }))), "{:?}", pacer.seen(&dirs[2]));
        assert!(matches!(pacer.seen(&dirs[3]), Some((_, PublishSeen::RateLimited { ahead: 1, .. }))), "{:?}", pacer.seen(&dirs[3]));
        assert_eq!(sent.lock().unwrap().len(), 3);
        *allowed.lock().unwrap() = 10;
        let until = Instant::now() + Duration::from_secs(10);
        while !matches!(pacer.seen(&dirs[3]), Some((_, PublishSeen::Done { .. }))) {
            assert!(Instant::now() < until, "never went on");
            std::thread::sleep(Duration::from_millis(20));
        }
        let sent = sent.lock().unwrap().clone();
        assert_eq!(sent.iter().map(|(d, _)| d.clone()).collect::<Vec<_>>(), [&dirs[0], &dirs[1], &dirs[2], &dirs[2], &dirs[3]].map(|d| d.clone()), "in order, each once, the refused one again");
        assert!(sent[3].1.duration_since(refused_at) >= Duration::from_millis(1500), "nothing sent before Retry-After passed");
        assert_eq!(at_once.lock().unwrap().1, 1, "one at a time, never a burst");
    }
}
