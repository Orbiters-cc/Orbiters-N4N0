//! Cooperative background loop scheduler for the tray service.
//!
//! Replaces 20+ dedicated sleeping OS threads (`account`, `language`, `presence`, `explorer`,
//! `shared-inbox`, `vrchat-link`, `vrchat-service`, `world-captures`, `world-feedback-*`, `perf`,
//! `vrchat-feature`, `groups-explore`, `friends-graph`, `calls`, `social-messages`, `avatar-gun`, `shared-view`,
//! `devices`, `launcher`, `updates`, `n4n0-watch`, `n4n0-resources`, `vrchat-kept`, `addon-host`,
//! `vr-audio`, `fps-booster`, `diagnostics-names`) with two lightweight lanes:
//! (`friends-graph` starts `friends-import` beside it when VRCX's or VRCNext's files changed, and the device link's `device-friends`.)
//! - [`Lane::Local`]: 1 shared thread (`ctl-local`) for fast non-blocking local/state loops.
//! - [`Lane::Io`]: 2 shared worker threads (`ctl-io-0`, `ctl-io-1`) for network/disk loops, leasing
//!   each task exclusively. Two slow requests hold both: whom a person waits for has the next free one ([`ORDER`]), the others
//!   in the order they came.
//!
//! Every scheduled task registers its turn counter in `Controller::rests`, wakes immediately on
//! watched [`Snapshot`] changes, `rests.wake(name)`, `rests.wake_all()`, or its timeout, and never
//! misses a wake-up arriving while its step is executing.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::{Controller, Shared};
use crate::state::Snapshot;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

thread_local! {
    static CURRENT_TASK: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Name of the scheduled task currently executing on this thread, if any.
pub(super) fn current_task() -> Option<&'static str> {
    CURRENT_TASK.with(Cell::get)
}

struct TaskGuard(Option<&'static str>);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        CURRENT_TASK.with(|c| c.set(self.0));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lane {
    Local,
    Io,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Sleep until woken or until `Some(duration)` elapses (`None` = sleep until woken).
    Wait(Option<Duration>),
    /// Exit and remove this task from the scheduler.
    Done,
}

struct Task {
    id: u64,
    name: &'static str,
    turns: Arc<AtomicU64>,
    watch: Box<dyn FnMut(&Snapshot) -> bool + Send>,
    /// `None` while leased to a worker thread.
    step: Option<Box<dyn FnMut(&Shared) -> Step + Send>>,
    dirty: bool,
    next_at: Option<Instant>,
    done: bool,
}

#[derive(Default)]
struct LaneInner {
    tasks: Vec<Task>,
    closed: bool,
    /// The app starts: no loop has its first turn before those of [`ORDER`] are there ([`Scheduler::hold`]).
    held: bool,
}

struct LaneState {
    kind: Lane,
    inner: Mutex<LaneInner>,
    cond: Condvar,
    started: AtomicBool,
}

impl LaneState {
    fn new(kind: Lane) -> Arc<Self> {
        Arc::new(Self {
            kind,
            inner: Mutex::new(LaneInner::default()),
            cond: Condvar::new(),
            started: AtomicBool::new(false),
        })
    }

    fn ensure_started(self: &Arc<Self>, ctl: &Shared) {
        if self.started.swap(true, Ordering::AcqRel) {
            return;
        }
        let workers: &[&str] = match self.kind {
            Lane::Local => &["ctl-local"],
            Lane::Io => &["ctl-io-0", "ctl-io-1"],
        };
        for &thread_name in workers {
            let weak = Arc::downgrade(ctl);
            let lane = Arc::clone(self);
            std::thread::Builder::new()
                .name(thread_name.into()) // i18n: not shown (thread name)
                .spawn(move || worker_loop(weak, lane))
                .or_log("a thread could not be started");
        }
    }
}

/// How long a loop that panicked waits before its next turn.
const AFTER_PANIC: Duration = Duration::from_secs(60);

/// The loop that asks Orbiters whether VRChat may be used, and restores its session: Home's friends, Social and all that is sent
/// wait for it, so it has the first free thread of its lane. With Orbiters slow (5 s an answer), it waited behind three rounds of
/// questions nobody was waiting for: 15 s at each start. The others keep their order and the lane's other thread.
pub(super) const FIRST: &str = "vrchat-feature"; // i18n: not shown (a worker's name)
/// The signed-in account's own picture ([`Controller::vrchat_portrait_tick`]).
pub(super) const PORTRAIT: &str = "vrchat-portrait"; // i18n: not shown (a worker's name)
/// The friends list's loop ([`Controller::launcher_tick`]). Its first look needs no network and is what the window's first picture
/// waits for (`App::ready_first_page`).
const FRIENDS: &str = "launcher"; // i18n: not shown (a worker's name)
/// Who has a free thread before the loops that waited longer: what this run's friends wait for, one after the other, then the
/// account's own picture.
const ORDER: [&str; 3] = [FIRST, FRIENDS, PORTRAIT];

/// The loop whose turn it is: the first of [`ORDER`] that is ready, else the one there longest.
fn whose_turn(tasks: &[Task], now: Instant) -> Option<usize> {
    // The own picture waits until the friends were read: beside them it would hold the lane's other thread, and with VRChat slow
    // nothing else would have a turn. Whoever ends a turn looks here again, so it is not forgotten.
    let friends_read = tasks.iter().any(|t| t.name == FRIENDS && t.step.is_none());
    let ready = |t: &Task| t.step.is_some() && !t.done && (t.dirty || t.next_at.is_some_and(|at| at <= now)) && !(friends_read && t.name == PORTRAIT);
    let rank = |t: &Task| ORDER.iter().position(|name| *name == t.name).unwrap_or(ORDER.len());
    tasks.iter().enumerate().filter(|(_, t)| ready(t)).min_by_key(|(_, t)| rank(t)).map(|(i, _)| i)
}

/// While it lives, no loop of the I/O lane has its first turn ([`Scheduler::hold`]).
pub(super) struct Hold(Arc<LaneState>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.inner.locked().held = false;
        self.0.cond.notify_all();
    }
}

fn worker_loop(weak: Weak<Controller>, lane: Arc<LaneState>) {
    loop {
        let picked = {
            let mut inner = lane.inner.locked();
            loop {
                if inner.held && !inner.closed {
                    inner = lane.cond.wait_locked(inner);
                    continue;
                }
                let now = Instant::now();
                if let Some(i) = whose_turn(&inner.tasks, now) {
                    let task = &mut inner.tasks[i];
                    let id = task.id;
                    let name = task.name;
                    let turns = Arc::clone(&task.turns);
                    let step = task.step.take().expect("checked is_some");
                    task.dirty = false;
                    task.next_at = None;
                    break Some((id, name, turns, step));
                }
                if inner.closed {
                    break None;
                }
                if weak.strong_count() == 0 {
                    break None;
                }
                let earliest = inner
                    .tasks
                    .iter()
                    .filter(|t| t.step.is_some() && !t.done)
                    .filter_map(|t| t.next_at)
                    .min();
                match earliest {
                    Some(at) => {
                        let wait = at.saturating_duration_since(now);
                        if wait.is_zero() {
                            continue;
                        }
                        let (guard, _) = lane.cond.wait_timeout_locked(inner, wait);
                        inner = guard;
                    }
                    None => {
                        inner = lane.cond.wait_locked(inner);
                    }
                }
            }
        };

        let Some((id, name, turns, mut step)) = picked else {
            return;
        };
        let Some(ctl) = weak.upgrade() else {
            return;
        };
        let _guard = TaskGuard(CURRENT_TASK.with(|c| c.replace(Some(name))));
        // A loop that panics takes neither its thread nor the lane's other loops with it: its panic is reported by the hook,
        // and it has its next turn later.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (step)(&ctl))).unwrap_or(Step::Wait(Some(AFTER_PANIC)));
        drop(_guard);
        turns.fetch_add(1, Ordering::Relaxed);
        drop(ctl);

        let mut inner = lane.inner.locked();
        if let Some(pos) = inner.tasks.iter().position(|t| t.id == id) {
            match outcome {
                Step::Done => {
                    inner.tasks.remove(pos);
                }
                Step::Wait(wait) => {
                    let task = &mut inner.tasks[pos];
                    task.step = Some(step);
                    if task.dirty {
                        task.next_at = None;
                        lane.cond.notify_one();
                    } else {
                        task.next_at = wait.map(|d| Instant::now() + d);
                        if task.next_at.is_some() {
                            lane.cond.notify_one();
                        }
                    }
                }
            }
        }
    }
}

/// Process-local cooperative scheduler owned by [`Controller`].
pub(super) struct Scheduler {
    local: Arc<LaneState>,
    io: Arc<LaneState>,
    next_id: AtomicU64,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self {
            local: LaneState::new(Lane::Local),
            io: LaneState::new(Lane::Io),
            next_id: AtomicU64::new(1),
        }
    }
}

impl Scheduler {
    fn lane(&self, kind: Lane) -> &Arc<LaneState> {
        match kind {
            Lane::Local => &self.local,
            Lane::Io => &self.io,
        }
    }

    /// Until what it gives is dropped, the I/O lane only takes loops in. Its two threads used to begin with whichever two came
    /// first, while the app was still starting the others: with a slow server, those answers were waited for before the first of
    /// [`ORDER`] had a turn at all.
    pub(super) fn hold(&self) -> Hold {
        self.io.inner.locked().held = true;
        Hold(self.io.clone())
    }

    pub(super) fn on_publish(&self, snap: &Snapshot) {
        for lane in [&self.local, &self.io] {
            let mut inner = lane.inner.locked();
            let mut woke = false;
            for task in &mut inner.tasks {
                if !task.done && (task.watch)(snap) {
                    task.dirty = true;
                    woke = true;
                }
            }
            if woke {
                lane.cond.notify_all();
            }
        }
    }

    pub(super) fn wake(&self, name: &str) {
        for lane in [&self.local, &self.io] {
            let mut inner = lane.inner.locked();
            let mut woke = false;
            for task in &mut inner.tasks {
                if !task.done && task.name == name {
                    task.dirty = true;
                    woke = true;
                }
            }
            if woke {
                lane.cond.notify_all();
            }
        }
    }

    pub(super) fn wake_all(&self) {
        for lane in [&self.local, &self.io] {
            let mut inner = lane.inner.locked();
            for task in &mut inner.tasks {
                if !task.done {
                    task.dirty = true;
                }
            }
            lane.cond.notify_all();
        }
    }

    pub(super) fn close(&self) {
        for lane in [&self.local, &self.io] {
            let mut inner = lane.inner.locked();
            inner.closed = true;
            for task in &mut inner.tasks {
                if !task.done {
                    task.dirty = true;
                }
            }
            lane.cond.notify_all();
        }
    }
}

/// Its controller is gone: threads that wait for a change nobody makes any more look up, and end.
impl Drop for Scheduler {
    fn drop(&mut self) {
        for lane in [&self.local, &self.io] {
            let _inner = lane.inner.locked();
            lane.cond.notify_all();
        }
    }
}

impl Controller {
    /// Registers a cooperative loop on `lane` watching `watched`, running its first turn immediately.
    pub(crate) fn schedule<K: PartialEq + Send + 'static>(
        self: &Shared,
        lane: Lane,
        name: &'static str,
        watched: fn(&Snapshot) -> K,
        step: impl FnMut(&Shared) -> Step + Send + 'static,
    ) {
        self.schedule_with(lane, name, watched, true, step);
    }

    /// Registers a cooperative loop on `lane`; when `run_now` is false it sleeps until first woken.
    pub(crate) fn schedule_with<K: PartialEq + Send + 'static>(
        self: &Shared,
        lane: Lane,
        name: &'static str,
        watched: fn(&Snapshot) -> K,
        run_now: bool,
        step: impl FnMut(&Shared) -> Step + Send + 'static,
    ) {
        let mut last = watched(&self.view());
        let watch = Box::new(move |snap: &Snapshot| {
            let now = watched(snap);
            if now != last {
                last = now;
                true
            } else {
                false
            }
        });
        let turns = self.rests.register_counter(name);
        let id = self.scheduler.next_id.fetch_add(1, Ordering::Relaxed);
        let state = self.scheduler.lane(lane);
        {
            let mut inner = state.inner.locked();
            if inner.closed {
                return;
            }
            inner.tasks.push(Task {
                id,
                name,
                turns,
                watch,
                step: Some(Box::new(step)),
                dirty: run_now,
                next_at: None,
                done: false,
            });
            state.cond.notify_all();
        }
        state.ensure_started(self);
    }
}

/// Production 12-23 (0.3.17-nightly.48): a loop panicked, and `ctl-local` with the eleven loops it runs was gone until the
/// app's next start.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_that_goes_takes_its_threads_with_it() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let lanes = [Arc::downgrade(&ctl.scheduler.local), Arc::downgrade(&ctl.scheduler.io)];
        let (tx, rx) = std::sync::mpsc::channel();
        for lane in [Lane::Local, Lane::Io] {
            let tx = tx.clone();
            ctl.schedule(lane, "waits", |_| (), move |_| {
                tx.send(()).unwrap();
                Step::Wait(None)
            });
            rx.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        assert!(lanes.iter().all(|l| l.strong_count() > 1), "held by their threads");
        drop(ctl);
        let until = Instant::now() + Duration::from_secs(20);
        while lanes.iter().any(|l| l.strong_count() > 0) {
            assert!(Instant::now() < until, "threads left behind");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_loop_that_panics_leaves_the_others_their_thread() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let panicking = tx.clone();
        ctl.schedule(Lane::Local, "panics", |_| (), move |_| {
            panicking.send("panics").unwrap();
            panic!("a loop's panic, on purpose");
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), "panics");
        ctl.schedule(Lane::Local, "goes-on", |_| (), move |_| {
            assert_eq!(std::thread::current().name(), Some("ctl-local"));
            tx.send("goes on").unwrap();
            Step::Done
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), "goes on", "the same thread, after the panic");
        ctl.scheduler.close();
    }

    /// 10WH: both threads held by slow answers, others waiting before it: the sign-in's question has the first one that is free.
    #[test]
    fn the_sign_in_s_question_goes_before_the_loops_that_waited_longer() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let mut holds = Vec::new();
        for name in ["slow-1", "slow-2"] {
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let tx = tx.clone();
            holds.push(go);
            ctl.schedule(Lane::Io, name, |_| (), move |_| {
                tx.send(name).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(20));
                Step::Done
            });
        }
        let next = |rx: &std::sync::mpsc::Receiver<&'static str>| rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let mut held = [next(&rx), next(&rx)];
        held.sort();
        assert_eq!(held, ["slow-1", "slow-2"], "both threads are taken");
        for name in ["other-1", "other-2", FIRST, "other-3"] {
            let tx = tx.clone();
            ctl.schedule(Lane::Io, name, |_| (), move |_| {
                tx.send(name).unwrap();
                Step::Done
            });
        }
        // One thread is free again: it takes them one after the other.
        holds[0].send(()).unwrap();
        assert_eq!([next(&rx), next(&rx), next(&rx), next(&rx)], [FIRST, "other-1", "other-2", "other-3"]);
        holds[1].send(()).unwrap();
        ctl.scheduler.close();
    }

    /// 10WH: at the start the loops that came first took both threads, before the sign-in's question and the friends were there.
    #[test]
    fn the_start_s_first_turns_are_the_sign_in_s_and_the_friends() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let mut holds = Vec::new();
        let network = ctl.scheduler.hold();
        for name in ["slow-1", "slow-2", FIRST, FRIENDS] {
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let tx = tx.clone();
            holds.push(go);
            ctl.schedule(Lane::Io, name, |_| (), move |_| {
                tx.send(name).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(20));
                Step::Done
            });
        }
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "nobody has a turn before all are there");
        drop(network);
        let next = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let mut first = [next(), next()];
        first.sort();
        assert_eq!(first, [FRIENDS, FIRST]);
        drop(holds);
        let mut then = [next(), next()];
        then.sort();
        assert_eq!(then, ["slow-1", "slow-2"], "the others have theirs after them");
        ctl.scheduler.close();
    }

    /// 10WH: the own picture comes after the friends, and leaves the other thread to the others meanwhile.
    #[test]
    fn the_own_picture_waits_for_the_friends_and_the_others_do_not() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let network = ctl.scheduler.hold();
        let friends = tx.clone();
        ctl.schedule(Lane::Io, FRIENDS, |_| (), move |_| {
            friends.send(FRIENDS).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(20));
            Step::Wait(None)
        });
        for name in [PORTRAIT, "other"] {
            let tx = tx.clone();
            ctl.schedule(Lane::Io, name, |_| (), move |_| {
                tx.send(name).unwrap();
                Step::Wait(None)
            });
        }
        drop(network);
        let mut first = [rx.recv_timeout(Duration::from_secs(20)).unwrap(), rx.recv_timeout(Duration::from_secs(20)).unwrap()];
        first.sort();
        assert_eq!(first, [FRIENDS, "other"]);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "not while the friends are read");
        go.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), PORTRAIT, "and right after them");
        ctl.scheduler.close();
    }
}
