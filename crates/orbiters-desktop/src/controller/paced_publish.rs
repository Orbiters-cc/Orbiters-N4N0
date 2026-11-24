//! Captures published one at a time and in the order asked, as Photos & captures' Share publicly does it
//! (controller/shares.rs `share`, its upload records, the same files), without a notice for each: for hundreds of them while
//! nobody watches. The library and the Map explorer are refreshed after each all the same.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use super::Controller;
use super::through::{Leave, Sending};
use crate::addon::host::PublishSeen;
use crate::addon::shown::Outcome;
use orbiters_core::account::Server;
use orbiters_core::shares;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// How a queued picture is published: Photos & captures' share for real ([`super::shares::share_as`]), a stand-in in tests.
pub(super) type ShareFn = Arc<dyn Fn(&Job, shares::Share, super::shares::Report) -> anyhow::Result<shares::Shared> + Send + Sync>;

/// Whether what was queued may still go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum May {
    Go,
    /// Not now (the person paused it).
    Wait,
    /// Never: the identity or the session it was asked under is over, or the person took their word back.
    Drop,
}

/// A picture waiting to be published.
pub(super) struct Job {
    pub dir: PathBuf,
    pub server: Server,
    pub entry: super::shares::Entry,
    pub public: bool,
    /// The member that asked, and the session and the identity it asked under: whose account it is sent with, and no other's.
    pub member: String,
    pub owner: (u64, u64),
    /// Leave, taken before each thing that is sent, each try again included: none is kept.
    pub leave: Arc<dyn Fn() -> Result<Sending, May> + Send + Sync>,
    /// Leave to undo what it did there, which needs less.
    pub undo: Arc<dyn Fn() -> Result<Sending, May> + Send + Sync>,
    /// A test's, called as a request of it is about to go.
    pub wire: super::through::Wire,
    /// Told what came of it, once.
    pub over: Arc<dyn Fn(Outcome) + Send + Sync>,
}

impl Job {
    fn may(&self) -> May {
        match (self.leave)() {
            Ok(_) => May::Go,
            Err(not) => not,
        }
    }
}

/// Publishing, one picture at a time and in the order asked, pacing itself on Orbiters' answer: a 429 holds the queue until
/// its `Retry-After` has passed (nothing is sent meanwhile: each refused request counts in Orbiters' window), then the
/// same picture goes again. What Orbiters accepted of it before (its upload, by the upload records) is not sent again.
///
/// Why: with an agent's pictures (2026-11-15 05:55 to 05:58Z) twelve publishes went at once, the thirteenth and every retry got
/// "Too many attempts": production's `POST /maps/worlds/:worldId/previews` allows 12 an hour (`maps-preview-upload`, a
/// fixed window from the first upload).
pub(super) struct Pacer {
    /// By member and session folder: the environment it goes to, whether for everyone, and where it stands.
    jobs: Mutex<HashMap<(String, PathBuf), (Server, bool, PublishSeen)>>,
    queue: Mutex<VecDeque<Job>>,
    /// Orbiters asked to wait until then, per environment.
    hold: Mutex<Vec<(Server, Instant)>>,
    working: Mutex<bool>,
    share: ShareFn,
    /// After each picture (refresh the library and the Map explorer).
    after: Arc<dyn Fn() + Send + Sync>,
    /// How long a paused picture waits before it is looked at again.
    paused_for: Duration,
}

impl Pacer {
    /// One that sends by `share`.
    pub(super) fn new(share: ShareFn, after: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { jobs: Mutex::default(), queue: Mutex::default(), hold: Mutex::default(), working: Mutex::new(false), share, after, paused_for: Duration::from_millis(500) })
    }

    /// The real one: Photos & captures' own share, the library and the Map explorer refreshed after each.
    pub fn for_controller(ctl: Weak<Controller>) -> Arc<Self> {
        let refresh = ctl.clone();
        let after: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(ctl) = refresh.upgrade() {
                ctl.bump_library();
                ctl.refresh_maps();
            }
        });
        let share: ShareFn = Arc::new(move |job, request, report| {
            // As the identity it was asked under, or not at all: the account, and its records, are looked for again at each try.
            let whose = ctl.upgrade().ok_or_else(over).and_then(|c| super::shares::Whose::of(&c, job.owner.1, job.server).map_err(|_| over()))?;
            let (leave, undo) = (job.leave.clone(), job.undo.clone());
            let leave = Leave::Asked { send: Arc::new(move || leave().map_err(|_| over())), undo: Arc::new(move || undo().map_err(|_| over())), wire: job.wire.clone() };
            super::shares::share_as(&whose, leave, job.entry.clone(), request, report)
        });
        Self::new(share, after)
    }

    /// Whether anything is queued or under way.
    pub fn busy(&self) -> bool {
        self.jobs.lock().unwrap().values().any(|(_, _, seen)| matches!(seen, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }))
    }

    /// Seconds Orbiters still asked to wait, in that environment.
    fn wait_s(&self, server: Server) -> Option<u64> {
        let until = self.hold.lock().unwrap().iter().find(|(s, _)| *s == server)?.1;
        let left = until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then(|| left.as_secs().max(1))
    }

    /// Whether that picture is queued or under way already, as asked.
    pub fn has(&self, member: &str, dir: &Path, server: Server, public: bool) -> bool {
        let of = (member.to_string(), dir.to_path_buf());
        matches!(self.jobs.lock().unwrap().get(&of), Some((s, p, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. })) if *s == server && *p == public)
    }

    fn set(&self, job: &Job, seen: PublishSeen) {
        self.jobs.lock().unwrap().insert((job.member.clone(), job.dir.clone()), (job.server, job.public, seen));
    }

    /// Queued: published in its turn. A picture already queued or under way is not queued twice.
    pub fn add(self: &Arc<Self>, job: Job) {
        {
            let jobs = self.jobs.lock().unwrap();
            if matches!(jobs.get(&(job.member.clone(), job.dir.clone())), Some((_, _, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }))) {
                drop(jobs);
                (job.over)(Outcome::Stopped);
                return;
            }
        }
        self.set(&job, stage(super::shares::Stage::Waiting));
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
            match job.may() {
                May::Go => {}
                May::Wait => {
                    self.queue.lock().unwrap().push_front(job);
                    std::thread::sleep(self.paused_for);
                    continue;
                }
                May::Drop => {
                    self.dropped(&job);
                    continue;
                }
            }
            // Orbiters asked to wait: nothing goes until then.
            if let Some(wait) = self.wait_s(job.server) {
                self.queue.lock().unwrap().push_front(job);
                std::thread::sleep(Duration::from_secs(wait.min(5)));
                continue;
            }
            let server = job.server;
            let report = |s: super::shares::Stage| self.set(&job, stage(s));
            let request = shares::Share { public: job.public, recipients: Vec::new(), acknowledge_explicit: false, message: String::new() };
            let explicit = job.public && job.entry.content.explicit;
            match (self.share)(&job, request, &report) {
                Ok(shares::Shared::Item { item, .. }) => {
                    self.set(&job, done(server, &item));
                    (job.over)(Outcome::Done);
                }
                Ok(_) => {
                    self.set(&job, PublishSeen::Failed { message: "Orbiters answered with a share request, not the item.".into(), explicit: false }); // i18n: not shown (an AI client reads it)
                    (job.over)(Outcome::Failed);
                }
                Err(e) => match (e.downcast_ref::<shares::RateLimited>(), job.may()) {
                    // What it was asked under ended while it was sent: nothing more of it goes, now or later.
                    (_, May::Drop) => self.dropped(&job),
                    (Some(limited), _) => {
                        let mut hold = self.hold.lock().unwrap();
                        hold.retain(|(s, _)| *s != server);
                        hold.push((server, Instant::now() + Duration::from_secs(limited.retry_after_s)));
                        drop(hold);
                        self.set(&job, PublishSeen::RateLimited { retry_after_s: limited.retry_after_s, ahead: 0 });
                        self.queue.lock().unwrap().push_front(job);
                    }
                    // The person paused it: it goes on from there (what was taken of it is not sent again).
                    (None, May::Wait) => {
                        self.set(&job, stage(super::shares::Stage::Waiting));
                        self.queue.lock().unwrap().push_front(job);
                    }
                    (None, May::Go) => {
                        self.set(&job, PublishSeen::Failed { message: format!("{e:#}"), explicit });
                        (job.over)(Outcome::Failed);
                    }
                },
            }
            (self.after)();
        }
    }

    /// A picture that is not published after all.
    fn dropped(&self, job: &Job) {
        self.set(job, PublishSeen::Failed { message: over().to_string(), explicit: false });
        (job.over)(Outcome::Stopped);
    }

    /// Nothing queued by what `keep` (session, identity) says no to is published any more.
    pub fn cancel(&self, keep: impl Fn(u64, u64) -> bool) {
        let gone: Vec<Job> = {
            let mut queue = self.queue.lock().unwrap();
            let (stay, gone): (VecDeque<Job>, VecDeque<Job>) = std::mem::take(&mut *queue).into_iter().partition(|j| keep(j.owner.0, j.owner.1));
            *queue = stay;
            gone.into()
        };
        for job in &gone {
            self.dropped(job);
        }
    }

    /// Where a picture publishing from here stands, a wait said with the seconds left now and its place in the queue.
    pub fn seen(&self, member: &str, dir: &Path) -> Option<(Server, PublishSeen)> {
        let (server, _, seen) = self.jobs.lock().unwrap().get(&(member.to_string(), dir.to_path_buf())).cloned()?;
        let queued = self.queue.lock().unwrap().iter().filter(|j| j.server == server).position(|j| j.dir == dir && j.member == member);
        match (self.wait_s(server), queued, seen) {
            (Some(wait), Some(ahead), PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }) => Some((server, PublishSeen::RateLimited { retry_after_s: wait, ahead })),
            (None, Some(_), PublishSeen::RateLimited { .. }) => Some((server, stage(super::shares::Stage::Waiting))),
            (_, _, seen) => Some((server, seen)),
        }
    }
}

pub(super) fn over() -> anyhow::Error {
    anyhow::anyhow!("What it was asked under (the account signed in, or the session that asked) is over: it was not published.") // i18n: not shown (an AI client reads it)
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

    /// That case: Orbiters takes a few, then answers 429 with Retry-After. The queue goes one at a time, sends nothing
    /// while asked to wait (each refused request counts in Orbiters' window), says the wait with its seconds and each
    /// picture's place, then goes on by itself with the same picture.
    #[test]
    fn publishing_paces_itself_on_orbiters_retry_after_and_goes_on_by_itself() {
        let sent: Arc<Mutex<Vec<(PathBuf, Instant)>>> = Arc::default();
        let allowed = Arc::new(Mutex::new(2usize));
        let at_once = Arc::new(Mutex::new((0usize, 0usize)));
        let share: ShareFn = {
            let (sent, allowed, at_once) = (sent.clone(), allowed.clone(), at_once.clone());
            Arc::new(move |job: &Job, request: shares::Share, report: crate::controller::shares::Report| {
                let dir = match job.entry.local.as_ref() {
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
            pacer.add(Job { dir: dir.clone(), server: Server::Production, entry: e, public: true, member: "a".into(), owner: (1, 1), leave: Arc::new(|| go(May::Go)), undo: Arc::new(|| go(May::Go)), wire: None, over: Arc::new(|_| ()) });
            // Asked twice: queued once.
            let mut e = entry();
            e.local = Some(crate::controller::shares::Local::Session(dir.clone()));
            pacer.add(Job { dir: dir.clone(), server: Server::Production, entry: e, public: true, member: "a".into(), owner: (1, 1), leave: Arc::new(|| go(May::Go)), undo: Arc::new(|| go(May::Go)), wire: None, over: Arc::new(|_| ()) });
        }
        // Two go, the third is refused: the queue holds, says so, and sends nothing for 2 s.
        let until = Instant::now() + Duration::from_secs(5);
        while !matches!(pacer.seen("a", &dirs[2]), Some((_, PublishSeen::RateLimited { .. }))) {
            assert!(Instant::now() < until, "never held");
            std::thread::sleep(Duration::from_millis(10));
        }
        let refused_at = Instant::now();
        assert!(matches!(pacer.seen("a", &dirs[0]), Some((_, PublishSeen::Done { id: 1, .. }))));
        assert!(matches!(pacer.seen("a", &dirs[2]), Some((_, PublishSeen::RateLimited { retry_after_s: 1..=2, ahead: 0 }))), "{:?}", pacer.seen("a", &dirs[2]));
        assert!(matches!(pacer.seen("a", &dirs[3]), Some((_, PublishSeen::RateLimited { ahead: 1, .. }))), "{:?}", pacer.seen("a", &dirs[3]));
        assert_eq!(sent.lock().unwrap().len(), 3);
        *allowed.lock().unwrap() = 10;
        let until = Instant::now() + Duration::from_secs(10);
        while !matches!(pacer.seen("a", &dirs[3]), Some((_, PublishSeen::Done { .. }))) {
            assert!(Instant::now() < until, "never went on");
            std::thread::sleep(Duration::from_millis(20));
        }
        let sent = sent.lock().unwrap().clone();
        assert_eq!(sent.iter().map(|(d, _)| d.clone()).collect::<Vec<_>>(), [&dirs[0], &dirs[1], &dirs[2], &dirs[2], &dirs[3]].map(|d| d.clone()), "in order, each once, the refused one again");
        assert!(sent[3].1.duration_since(refused_at) >= Duration::from_millis(1500), "nothing sent before Retry-After passed");
        assert_eq!(at_once.lock().unwrap().1, 1, "one at a time, never a burst");
    }

    fn job(dir: &str, owner: (u64, u64), may: &Arc<Mutex<May>>) -> Job {
        let may = may.clone();
        Job { dir: dir.into(), server: Server::Production, entry: entry(), public: true, member: "a".into(), owner, leave: Arc::new(move || go(*may.lock().unwrap())), undo: Arc::new(|| go(May::Go)), wire: None, over: Arc::new(|_| ()) }
    }

    /// Leave, when `may` says so.
    fn go(may: May) -> Result<Sending, May> {
        match may {
            May::Go => Leave::Person.now().map_err(|_| May::Drop),
            not => Err(not),
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < limit, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A picture that waits for Orbiters, and the ones behind it, never go once what they were asked under is over: not at
    /// the try again, not as the next account, not later.
    #[test]
    fn nothing_queued_goes_once_the_identity_or_the_session_it_was_asked_under_is_over() {
        let sent: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let share: ShareFn = {
            let sent = sent.clone();
            Arc::new(move |job: &Job, _, _| {
                sent.lock().unwrap().push(job.dir.clone());
                Err(shares::RateLimited { retry_after_s: 1, message: "wait".into() }.into())
            })
        };
        let pacer = Pacer::new(share, Arc::new(|| {}));
        let may = Arc::new(Mutex::new(May::Go));
        pacer.add(job("first", (1, 7), &may));
        pacer.add(job("second", (1, 7), &may));
        until("the first was tried", || sent.lock().unwrap().len() == 1);
        *may.lock().unwrap() = May::Drop;
        until("both are over", || ["first", "second"].iter().all(|d| matches!(pacer.seen("a", Path::new(d)), Some((_, PublishSeen::Failed { .. })))));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(*sent.lock().unwrap(), [PathBuf::from("first")], "tried once, as who asked; never again");
        assert!(!pacer.busy());
    }

    /// What the host takes back leaves the queue at once, and what others asked stays.
    #[test]
    fn what_is_cancelled_leaves_the_queue_and_the_others_stay() {
        let open = Arc::new(Mutex::new(false));
        let share: ShareFn = {
            let open = open.clone();
            Arc::new(move |_: &Job, request: shares::Share, _| {
                while !*open.lock().unwrap() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(shares::Shared::Item { explorer: None, item: item(1, request.public) })
            })
        };
        let pacer = Pacer::new(share, Arc::new(|| {}));
        let may = Arc::new(Mutex::new(May::Go));
        for (dir, owner) in [("a", (1, 7)), ("b", (1, 7)), ("c", (2, 7)), ("d", (2, 8))] {
            pacer.add(job(dir, owner, &may));
        }
        until("one is under way", || pacer.queue.lock().unwrap().len() == 3);
        pacer.cancel(|session, epoch| session == 2 && epoch == 7);
        assert!(["b", "d"].iter().all(|d| matches!(pacer.seen("a", Path::new(d)), Some((_, PublishSeen::Failed { .. })))));
        *open.lock().unwrap() = true;
        until("the other session's is published", || matches!(pacer.seen("a", Path::new("c")), Some((_, PublishSeen::Done { .. }))));
    }

    /// Paused by the person, nothing goes; resumed, it goes on.
    #[test]
    fn a_pause_holds_the_queue_until_it_is_over() {
        let sent: Arc<Mutex<u32>> = Arc::default();
        let share: ShareFn = {
            let sent = sent.clone();
            Arc::new(move |_: &Job, request: shares::Share, _| {
                *sent.lock().unwrap() += 1;
                Ok(shares::Shared::Item { explorer: None, item: item(1, request.public) })
            })
        };
        let pacer = Pacer::new(share, Arc::new(|| {}));
        let may = Arc::new(Mutex::new(May::Wait));
        pacer.add(job("a", (1, 1), &may));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*sent.lock().unwrap(), 0);
        *may.lock().unwrap() = May::Go;
        until("it goes on", || *sent.lock().unwrap() == 1);
    }

    /// Paused while a picture is being sent (its next request is refused): it is not a failure, and it goes again once it is
    /// over, as what became of it says, once.
    #[test]
    fn a_pause_in_the_middle_of_a_picture_is_not_its_failure() {
        let may = Arc::new(Mutex::new(May::Go));
        let tries: Arc<Mutex<u32>> = Arc::default();
        let share: ShareFn = {
            let (may, tries) = (may.clone(), tries.clone());
            Arc::new(move |job: &Job, request: shares::Share, _| {
                *tries.lock().unwrap() += 1;
                if *tries.lock().unwrap() == 1 {
                    *may.lock().unwrap() = May::Wait;
                    (job.leave)().map_err(|_| over())?;
                }
                Ok(shares::Shared::Item { explorer: None, item: item(1, request.public) })
            })
        };
        let pacer = Pacer::new(share, Arc::new(|| {}));
        let ends: Arc<Mutex<Vec<Outcome>>> = Arc::default();
        let told = ends.clone();
        pacer.add(Job { over: Arc::new(move |o| told.lock().unwrap().push(o)), ..job("a", (1, 1), &may) });
        until("it was tried", || *tries.lock().unwrap() == 1);
        std::thread::sleep(Duration::from_millis(100));
        assert!(matches!(pacer.seen("a", Path::new("a")), Some((_, PublishSeen::Running { .. }))) && ends.lock().unwrap().is_empty());
        *may.lock().unwrap() = May::Go;
        until("it goes on", || matches!(pacer.seen("a", Path::new("a")), Some((_, PublishSeen::Done { .. }))));
        assert_eq!((*tries.lock().unwrap(), ends.lock().unwrap().clone()), (2, vec![Outcome::Done]));
        assert!(pacer.seen("b", Path::new("a")).is_none(), "another member is told nothing of it");
    }
}
