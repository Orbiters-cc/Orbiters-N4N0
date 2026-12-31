//! The Automation page's flows, run by the tray service (batch 1237; the model and its judging: `orbiters_n4n0_core::flows`).
//!
//! Where nothing runs: with no flow on, a publish of the friends list looks at an empty list and that is all; no thread, no
//! timer, nothing kept of the friends. With one on that a friend starts, the same publish compares the list with what was kept
//! of it; so with who is in the instance, the place and the account's own status, each only while a flow starts by it. With one
//! on that the clock starts, one task of the service's scheduler sleeps until its moment; a sleep of the computer or a clock set
//! meanwhile is noticed by the friends list's own look ([`Controller::flows_clock`]).
//!
//! Runs go one after the other, in the order they started, on that one task: a flow's steps from the top, and the rest left
//! when one fails. An invite that asks first is parked with what follows it until the yes, a no, or [`flows::ASK_S`]; so is what
//! follows a wait, until its moment, and it is dropped when the flow is turned off or changed meanwhile. A repeat is laid down the same
//! way between two rounds: nothing runs then but the scheduler's sleep, and Stop or turning it off ends it there
//! (`orbiters_n4n0_core::flows::walk`). A flow that repeats is under way once at a time, and does not go on after the app closed.
//!
//! The auto-accept rules (`controller/automations.rs`) and the friend alerts (`controller/friend_watch.rs`) run as they always did.

use super::automations::{here, rule_answers, signed_in, HISTORY_SHOWN};
use super::flows_also::{hooks, shown, Outside, LOOK_S};
use super::flows_moves::SWITCHES;
use super::notify_sounds::{Cue, Played};
use super::{unix_ms, Controller, NoticeKind, Shared};
use crate::automations_view::{Ask, Old, Running, Tried};
use crate::controller::friend_watch::{Alert, ALERT_MS};
use crate::state::Snapshot;
use orbiters_core::automation_store as store;
use orbiters_core::launcher::{Action, InviteKind, Notice, Presence, ProfileEdit, Status as Dot, Whereabouts};
use orbiters_core::app_log::Word;
use orbiters_core::history_store::{held_by, is_busy};
use orbiters_core::locks::*;
use orbiters_core::{log_info, log_warn};
use orbiters_core::osc::OscValue;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::automations::{self, Person, SetBy, Verdict, FRESH_S, WAIT_UNKNOWN_S};
use orbiters_n4n0_core::flows::{self, Admit, Around, Cause, Engine, Facts, Flow, Last, Made, Moment, Music, Ran, Run, Sound, Spot, Step, They, Turn, Went, Who};
use orbiters_n4n0_core::flows::walk::{self, Next, Walk};
use orbiters_n4n0_core::senses::Feel;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, TryLockError};
use std::time::{Duration, Instant};

/// The flows whose repeat is under way, in the account's store: a service that finds any was closed in the middle of it.
const REPEATING: &str = "flow_repeating"; // i18n: not shown (a store's key)
/// The page's playground, in the account's store, and the most of it that is kept (bytes).
pub(super) const BOARD: &str = "flow_board"; // i18n: not shown (a store's key)
const BOARD_MOST: usize = 4 << 20;
const TASK: &str = "flows"; // i18n: not shown (a task's name)
/// A run whose checks cannot be known yet (the game's log catching up after a join) is looked at again this often.
const AGAIN: Duration = Duration::from_secs(5);
/// How long a run ChatGPT asked for waits for that: whoever asked is told soon that it cannot be (seconds).
const ASKED_UNKNOWN_S: i64 = 8;
/// How long the headset's band asks; the page asks as long as the question stands ([`flows::ASK_S`]).
const ASK_BAND_MS: u64 = 30_000;

/// What another write of the store kept from being written, each with its account: an edited flow as it is to be, and runs. It is shown as if
/// it were written, and written by [`Controller::flows_write_again`] while its account's store is the open one; another account's leaves it be.
#[derive(Default)]
pub(super) struct Unwritten {
    flows: BTreeMap<(String, u64), String>,
    runs: Vec<(String, Ran)>,
    /// How often it was tried again.
    tries: u32,
}

impl Unwritten {
    pub(super) fn of(&self, account: &str) -> bool {
        self.flows.keys().any(|k| k.0 == account) || self.runs.iter().any(|r| r.0 == account)
    }

    fn forget(&mut self, account: &str) {
        self.flows.retain(|k, _| k.0 != account);
        self.runs.retain(|r| r.0 != account);
        self.tries = 0;
    }
}

/// Tried again this often (each [`AGAIN`] after the last: a minute), it is worth a report.
const UNWRITTEN_LONG: u32 = 12;
/// How long SQLite waits for another write (`history_store`), and how long a try of the task does.
pub(super) const PATIENCE: Duration = Duration::from_secs(8);
pub(super) const LITTLE: Duration = Duration::from_millis(250);

/// The store is written to under this lock alone, so what waits and what is newer never pass each other.
impl super::automations::Runtime {
    /// Whether something waits for the open store.
    fn waits(&self) -> bool {
        self.conn.is_some() && self.account.as_deref().is_some_and(|a| self.unwritten.of(a))
    }

    /// `put` into `account`'s store, or kept by `keep` while another write holds it. False: that store is not the open one.
    fn write(&mut self, account: &str, put: impl FnOnce(&store::Connection) -> Result<(), store::Error>, keep: impl FnOnce(&mut Unwritten)) -> Result<bool, store::Error> {
        let Some(conn) = self.conn.as_ref().filter(|_| self.account.as_deref() == Some(account)) else { return Ok(false) };
        // Behind one that waits: at once, not after eight seconds more.
        if !self.unwritten.of(account) {
            match put(conn) {
                Err(e) if is_busy(&e) => log_info!("flows: kept to be written again, the store is busy: {work}", work = busy_with()), // i18n: not shown (the log)
                done => return done.map(|()| true),
            }
        }
        keep(&mut self.unwritten);
        Ok(true)
    }

    /// What waits for the open store, written whole or not at all. Before anything else changes the flows there.
    pub(super) fn write_waiting(&mut self, patience: Duration) -> Result<(), store::Error> {
        let (Some(conn), Some(account)) = (self.conn.as_ref().filter(|_| self.waits()), self.account.clone()) else { return Ok(()) };
        let _ = conn.busy_timeout(patience);
        let done = (|| {
            let all = conn.unchecked_transaction()?;
            self.unwritten.flows.iter().filter(|(k, _)| k.0 == account).try_for_each(|(k, json)| store::put_flow(&all, k.1, json))?;
            self.unwritten.runs.iter().filter(|r| r.0 == account).try_for_each(|r| written(&all, &r.1))?;
            all.commit()
        })();
        let _ = conn.busy_timeout(PATIENCE);
        if done.is_ok() {
            log_info!("flows: what waited is written, after {n} more tries", n = self.unwritten.tries); // i18n: not shown (the log)
            self.unwritten.forget(&account);
        }
        done
    }

    /// The open store's `rows` of flows, as they are to be.
    pub(super) fn with_waiting(&self, rows: &mut Vec<(u64, String)>) {
        for ((_, id), json) in self.unwritten.flows.iter().filter(|(k, _)| Some(&k.0) == self.account.as_ref()) {
            rows.retain(|r| r.0 != *id);
            rows.push((*id, json.clone()));
        }
        rows.sort_by_key(|r| r.0);
    }
}

/// Which work of ours holds the store, for the log.
fn busy_with() -> Word {
    Word(held_by().map_or("no long write of this process", |h| h.0)) // i18n: not shown (the log)
}

/// A run that waits for a yes, until `until` (Unix seconds): it stands at `walk` in `steps`, those it was started with.
struct Parked {
    ask: u64,
    run: Run,
    walk: Walk,
    steps: Vec<Step>,
    until: i64,
}

/// A run that waits for its moment (`at`, Unix seconds), at `walk` in `steps`, those it was started with. `over`: it waits for the
/// step it stands at to hold, looked at again at `at`, until then at the latest.
pub(super) struct Later {
    pub(super) at: i64,
    pub(super) run: Run,
    pub(super) walk: Walk,
    pub(super) steps: Vec<Step>,
    pub(super) over: Option<i64>,
}

/// The most runs that wait at once, of all flows: a wait that is started over and over keeps no more.
const LATER_MOST: usize = 50;

/// The last thing told, for friends who come right after each other.
struct Told {
    flow: u64,
    step: usize,
    alert: u64,
    at: i64,
    people: Vec<Person>,
    carded: bool,
}

/// Why the steps being done now are the last ones: Stop, or the flow turned off or removed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Stop,
    Off,
}

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) engine: Engine,
    /// Whose flows they are ([`super::automations::Runtime::account`]).
    pub(super) book: Option<String>,
    /// The flow whose steps are being done.
    doing: Option<(u64, Option<End>)>,
    /// What [`REPEATING`] holds.
    repeating: BTreeSet<u64>,
    /// Invites and invite requests looked at in this run of the service.
    requests: HashSet<String>,
    /// The flow deleted last, for Undo: its number, its row as it was written, whose it is.
    gone: Option<(u64, String, String)>,
    pub(super) queue: VecDeque<Run>,
    /// Runs whose checks cannot be known yet.
    waiting: Vec<Run>,
    parked: Vec<Parked>,
    pub(super) later: Vec<Later>,
    /// The MIDI devices heard for the flows that start by one.
    pub(super) devices: BTreeSet<String>,
    /// The ports and addresses heard for them.
    pub(super) ears: Vec<flows::osc::Wants>,
    /// What is felt for them: VRChat's frames, the connection, a pose, a phrase.
    pub(super) feels: Vec<Feel>,
    /// A test's stand-in for Discord and the programs of this computer; none: they themselves, and in a test nothing.
    pub(super) outside: Option<Arc<dyn Outside>>,
    tries: Vec<(Flow, u64)>,
    /// The page asked for the parameters of the avatar worn.
    look: bool,
    answers: Vec<(u64, bool)>,
    told: Option<Told>,
    asked: u64,
    runs: u64,
    /// The moment the scheduler's task sleeps to was reckoned with these: both clocks and the offset from UTC.
    reckoned: Option<(Instant, i64, i64)>,
}

/// What an account's store has of its flows: those this version knows, the names of those a newer one made, what they did, the switches
/// that are on and the Discord channels.
#[derive(Default)]
pub(super) struct Read {
    pub(super) flows: Vec<Flow>,
    pub(super) newer: Vec<(u64, String)>,
    pub(super) ran: Vec<Ran>,
    pub(super) switches: Vec<String>,
    pub(super) hooks: Vec<flows::also::Hook>,
    pub(super) board: Option<String>,
    pub(super) came: Vec<crate::automations_view::Came>,
    pub(super) mine: Vec<flows::mine::Mine>,
}

impl Runtime {
    /// Whether a run of flow `id` waits for something.
    fn under_way(&self, id: u64) -> bool {
        self.parked.iter().map(|p| &p.run).chain(self.later.iter().map(|l| &l.run)).any(|r| r.flow == id)
    }

    /// The flows are those of `book` now, and `signed` is signed in, or none is. Of other flows nothing waits any more. Of the same ones those
    /// that need the account stop where they are when it is not there; those that need none go on. What was asked and is not any more.
    fn of_account(&mut self, book: Option<&str>, signed: Option<&str>, flows: &[Flow], now: i64) -> Dropped {
        let mut dropped = Dropped::default();
        if self.book.as_deref() != book {
            self.book = book.map(str::to_string);
            self.engine.account(signed);
            dropped.parked(std::mem::take(&mut self.parked));
            (self.queue, self.waiting, self.answers) = Default::default();
            self.later.clear();
            self.repeating.clear();
            (self.told, self.gone) = (None, None);
            if let Some(doing) = self.doing.as_mut() {
                doing.1.get_or_insert(End::Off);
            }
        } else if self.engine.signed(signed, now) {
            let signed = signed.unwrap_or_default();
            let runs = |id: u64| flows.iter().any(|f| f.id == id && f.runs_for(signed));
            self.queue.retain(|r| runs(r.flow));
            self.waiting.retain(|r| runs(r.flow));
            self.later.retain(|l| runs(l.run.flow));
            let (still, gone) = std::mem::take(&mut self.parked).into_iter().partition(|p| runs(p.run.flow));
            self.parked = still;
            dropped.parked(gone);
        }
        dropped
    }
}

/// The questions and the requests of ChatGPT's that went with an account.
#[derive(Default)]
struct Dropped {
    asks: Vec<u64>,
    requests: Vec<String>,
}

impl Dropped {
    fn parked(&mut self, gone: Vec<Parked>) {
        self.asks.extend(gone.iter().map(|p| p.ask));
        self.requests.extend(gone.iter().filter_map(|p| p.run.request()).map(str::to_string));
    }
}

pub(super) fn now_s() -> i64 {
    (unix_ms() / 1000) as i64
}

pub(super) fn offset(at: i64) -> i64 {
    i64::from(orbiters_core::presence_history::local_utc_offset_secs(at))
}

fn cue(sound: Sound) -> Cue {
    match sound {
        Sound::Notice => Cue::Other,
        Sound::Message => Cue::Message,
        Sound::Boop => Cue::Boop,
        Sound::Play => Cue::WantToPlay,
    }
}

/// The people of `a`, then those of `b` who are not among them.
fn together(a: &[Person], b: &[Person]) -> Vec<Person> {
    let mut all = a.to_vec();
    all.extend(b.iter().filter(|p| !a.iter().any(|q| q.id == p.id)).cloned());
    all
}

/// Whether `flow` may run on this computer now: every run asks it as it begins and as it goes on after a wait. One that needs its VRChat
/// account runs only where that is signed in.
fn vrchat_here(s: &Snapshot, flow: &Flow) -> bool {
    flow.runs_for(signed_in(s).unwrap_or_default())
}

/// Whose place in the game is asked about: the account signed in, else whoever plays on this computer. Empty: not known.
pub(super) fn plays(s: &Snapshot) -> &str {
    signed_in(s).or_else(|| automations::plays(&s.vrchat.world)).unwrap_or_default()
}

/// The account whose flows are open, unless another has signed in since: they are not run for that one.
fn book<'s>(s: &'s Snapshot, st: &'s crate::automations_view::Status) -> Option<&'s str> {
    st.account.as_deref().filter(|book| signed_in(s).is_none_or(|a| a == *book))
}

/// `ran` in the store, once however often it is written.
fn written(conn: &store::Connection, ran: &Ran) -> Result<(), store::Error> {
    store::log_flow(conn, &ran.key, ran.at, ran.flow, &serde_json::to_string(ran).unwrap_or_default()).map(drop)
}

impl Controller {
    /// The task that runs them: asleep until something starts, a moment comes or the person answers.
    pub(super) fn start_flows(self: &Shared) {
        use super::scheduler::{Lane, Step as Turn};
        self.schedule_with(Lane::Io, TASK, |_| (), false, |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return Turn::Done;
            }
            Turn::Wait(ctl.flows_turn())
        });
    }

    /// The page tried with the real engine (`--only b1239-live`): `account`'s flows are kept in the file at `path`, no one's own, and run.
    pub(crate) fn flows_live_stand_in(self: &Shared, account: &str, path: &std::path::Path) -> Result<(), String> {
        let conn = orbiters_core::history_store::open(path).map_err(|e| e.to_string())?;
        {
            let mut rt = self.automations.locked();
            (rt.account, rt.conn) = (Some(account.to_string()), Some(conn));
        }
        let Read { flows, newer, ran, switches, hooks, board, came, mine } = self.flows_read();
        self.update(|s| s.automations = crate::automations_view::Status { account: Some(account.into()), flows, newer, ran, switches, hooks, board, came, mine, ..Default::default() });
        self.flows_were_running();
        self.start_flows();
        Ok(())
    }

    /// As the program closing: what runs is left where it is.
    pub(crate) fn flows_live_closed(&self) {
        self.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
        self.flows_wake();
    }

    pub(super) fn flows_wake(&self) {
        self.scheduler.wake(TASK);
    }

    /// The account's flows, those of a newer version and what was done, read from its store (open already).
    pub(super) fn flows_read(&self) -> Read {
        let rt = self.automations.locked();
        let Some(conn) = rt.conn.as_ref() else { return Default::default() };
        let mut rows = store::flows(conn).unwrap_or_else(|e| {
            log_warn!("flows: could not be read ({e})", e = e); // i18n: not shown (the log)
            Vec::new()
        });
        rt.with_waiting(&mut rows);
        let (mut known, newer) = flows::read(&rows);
        let mine = super::flows_mine::mine(conn);
        known.iter_mut().for_each(|f| drop(flows::mine::agree(f, &mine)));
        let ran = store::recent_flows(conn, HISTORY_SHOWN).unwrap_or_default().iter().filter_map(|j| serde_json::from_str(j).ok()).collect();
        let switches = orbiters_core::history_store::meta(conn, SWITCHES).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
        let came = super::flows_shared::came(conn, &known);
        Read { flows: known, newer, ran, switches, hooks: hooks(conn), board: orbiters_core::history_store::meta(conn, BOARD), came, mine }
    }

    /// The friends list, the invite requests or the account's place were published changed: what they start is queued.
    pub(super) fn flows_observe(&self, s: &Snapshot) {
        let account = signed_in(s);
        let view = self.view();
        // Another account's flows are never run on this list: they are read with it (automations_open), just before.
        let st = Some(&view.automations).filter(|st| book(s, st).is_some());
        let any = st.is_some_and(|st| st.flows.iter().any(|f| f.on));
        let now = now_s();
        if self.flows_devices_differ(st.map_or(&[], |st| &st.flows), account.unwrap_or_default()) {
            self.flows_wake();
        }
        let mut started = false;
        self.flows_of(s, st);
        {
            let mut rt = self.flows.locked();
            let listens = st.is_some_and(|st| rt.engine.listens(&st.flows, now));
            // Opening a port is the flows' own task's.
            let ears = rt.engine.hears(st.map_or(&[], |st| &st.flows), now).to_vec();
            // So is asking for what they feel.
            let feels = rt.engine.feels(st.map_or(&[], |st| &st.flows), now) != rt.feels;
            if feels || ears != rt.ears || rt.engine.asks_parameters() {
                self.flows_wake();
            }
            self.flows_listen.store(listens || !ears.is_empty(), std::sync::atomic::Ordering::Relaxed);
            let Some(st) = st.filter(|_| any || !rt.engine.at_rest()) else { return };
            let launcher = &s.launcher;
            let behind = launcher.kept.or(launcher.behind.as_ref().map(|b| b.since.unwrap_or(now)));
            match behind {
                Some(since) => rt.engine.away(since),
                None => {
                    let own = launcher.me.as_ref().filter(|me| Some(me.id.as_str()) == account && me.presence != Presence::Offline).map(|me| me.status);
                    let runs = rt.engine.status(&st.flows, own, now);
                    rt.queue.extend(runs);
                    let mine = super::friend_watch::mine(s);
                    let runs = rt.engine.look(&st.flows, &launcher.friends, mine.as_deref(), now);
                    rt.queue.extend(runs);
                }
            }
            if st.flows.iter().any(|f| f.on && f.start.of_a_place()) || rt.engine.follows_room() {
                // The game's log says this one, whether the friends list is followed or not.
                let me = plays(s);
                let room = super::social::own_instance(s).and_then(|at| Some((at, automations::room_of(&s.vrchat.world, s.vrchat.running, me).ok()?)));
                // (The engine knows who is signed in, and leaves them out itself.)
                let room = room.map(|(at, mut room)| {
                    room.people.retain(|p| p.id != me);
                    (at, room)
                });
                let spot = room.as_ref().map(|(location, room)| Spot { location, people: &room.people });
                let runs = rt.engine.room(&st.flows, spot, &|id| known(s, id), now);
                rt.queue.extend(runs);
            }
            let asked = |kind: InviteKind| {
                st.flows.iter().any(|f| f.on && match kind {
                    InviteKind::Request => matches!(f.start, flows::Start::InviteRequest { .. }),
                    InviteKind::Invite => matches!(f.start, flows::Start::Invited { .. }),
                })
            };
            let asked = (asked(InviteKind::Request), asked(InviteKind::Invite));
            for req in launcher.invites.iter().filter(|i| (if i.kind == InviteKind::Request { asked.0 } else { asked.1 }) && !i.from_id.is_empty()) {
                if rt.requests.contains(&req.id) {
                    continue;
                }
                let from = Person { id: req.from_id.clone(), name: req.from_name.clone() };
                let favourite = launcher.member(&req.from_id).is_some_and(|f| !f.favourite_groups.is_empty());
                // Only what came while the flow was on and is still fresh; once, whatever restarts.
                let since = |id: u64| st.flows.iter().find(|f| f.id == id).map_or(0, |f| f.since);
                let fresh = |r: &Run| req.received_at <= 0 || (now - req.received_at <= FRESH_S && req.received_at + 5 >= since(r.flow));
                let runs = match req.kind {
                    InviteKind::Request => rt.engine.request(&st.flows, &req.id, &from, favourite, now),
                    InviteKind::Invite => rt.engine.invited(&st.flows, &req.id, &from, favourite, req.place.as_ref().map_or("", |p| p.world_name.as_str()), now),
                };
                let runs: Vec<Run> = runs.into_iter().filter(fresh).collect();
                rt.requests.insert(req.id.clone());
                let kept = self.automations.locked();
                let done = |r: &Run| kept.conn.as_ref().is_some_and(|c| store::flow_logged(c, &r.key()));
                rt.queue.extend(runs.into_iter().filter(|r| !done(r)));
            }
            started |= !rt.queue.is_empty() || rt.engine.next_left().is_some();
        }
        if started {
            self.flows_wake();
        }
    }

    /// The runtime told whose flows there are and who is signed in; what goes with that goes from the page too.
    fn flows_of(&self, s: &Snapshot, st: Option<&crate::automations_view::Status>) {
        let dropped = self.flows.locked().of_account(st.and_then(|st| st.account.as_deref()), signed_in(s), st.map_or(&[], |st| &st.flows), now_s());
        dropped.requests.iter().for_each(|r| self.chatgpt_end(r, "not_possible"));
        self.flows_unasked(&dropped.asks);
    }

    /// The avatar said `name` is `value` (the thread that listens to VRChat): nothing unless a flow starts by one.
    pub(super) fn flows_parameter(&self, name: &str, value: &OscValue) {
        if !self.flows_listen.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(to) = thousandths(value) else { return };
        let mut rt = self.flows.locked();
        if !rt.engine.listens_to(name) {
            return;
        }
        let runs = rt.engine.parameter(&self.view().automations.flows, name, to, now_s());
        let any = !runs.is_empty();
        rt.queue.extend(runs);
        drop(rt);
        if any {
            self.flows_wake();
        }
    }

    /// VRChat loaded an avatar: what it says first is how it is.
    pub(super) fn flows_avatar_loads(&self) {
        if self.flows_listen.load(std::sync::atomic::Ordering::Relaxed) {
            self.flows.locked().engine.avatar_loads(now_s());
        }
    }

    /// The friends list's own look: `slept`: the last one before the computer slept (Unix seconds). A clock set meanwhile, or a
    /// new time zone, has the next moment reckoned again. Nothing without a flow that waits for its moment.
    pub(super) fn flows_clock(&self, slept: Option<i64>) {
        let mut rt = self.flows.locked();
        if let Some(since) = slept.filter(|_| !rt.engine.at_rest()) {
            rt.engine.away(since);
        }
        let now = now_s();
        let moved = rt.reckoned.is_some_and(|(at, wall, off)| (now - wall - at.elapsed().as_secs() as i64).abs() > 2 || off != offset(now));
        if moved || (slept.is_some() && rt.reckoned.is_some()) {
            drop(rt);
            self.flows_wake();
        }
    }

    /// One turn of the task: everything that started, then how long until the next moment (none: until woken).
    pub(super) fn flows_turn(self: &Shared) -> Option<Duration> {
        self.automations_open(&self.view(), true);
        self.flows_write_again();
        let s = self.view();
        let account = book(&s, &s.automations).map(str::to_string);
        let flows = if account.is_some() { s.automations.flows.clone() } else { Vec::new() };
        let now = now_s();
        self.flows_of(&s, account.as_ref().map(|_| &s.automations));
        let may = signed_in(&s).unwrap_or_default();
        // Nothing is heard or measured for those that cannot run.
        let all: Vec<Flow> = flows.iter().filter(|f| f.runs_for(may)).cloned().collect();
        let all = all.as_slice();
        self.flows_devices(all, now);
        self.flows_ears(all, now);
        self.flows_senses(all, now);
        if self.flows.locked().engine.asks_parameters() {
            // How they are now, so that the first change is known for one.
            let said = self.n4n0.avatar_parameters();
            self.flows.locked().engine.said(said.iter().filter_map(|(name, value, _)| Some((name.as_str(), thousandths(value)?))));
        }
        let (tries, answers, missed, expired, due, look);
        {
            let mut rt = self.flows.locked();
            let (runs, late) = rt.engine.clock(&flows, now, &offset);
            rt.queue.extend(runs);
            let runs = rt.engine.left(&flows, &|id| known(&s, id), now);
            rt.queue.extend(runs);
            missed = late;
            tries = std::mem::take(&mut rt.tries);
            look = std::mem::take(&mut rt.look);
            answers = std::mem::take(&mut rt.answers);
            let again = std::mem::take(&mut rt.waiting);
            rt.queue.extend(again);
            let (now_due, still) = std::mem::take(&mut rt.later).into_iter().partition::<Vec<_>, _>(|l| l.at <= now);
            (due, rt.later) = (now_due, still);
            expired = rt.parked.iter().filter(|p| now >= p.until).map(|p| p.ask).collect::<Vec<_>>();
        }
        drop(s);
        for (flow, due) in missed {
            let account = account.clone().unwrap_or_default();
            let run = Run::new(flow, now, Vec::new(), Cause::Time { due });
            self.flows_went(&account, &run, Went::Missed { due });
        }
        for (ask, answer) in answers.into_iter().map(|(a, yes)| (a, Some(yes))).chain(expired.into_iter().map(|a| (a, None))) {
            self.flows_answered(ask, answer);
        }
        if look {
            let all = self.n4n0.avatar_parameters().into_iter().filter(|(n, ..)| flows::parameter_ok(n)).filter_map(|(name, value, sets)| {
                let kind = if matches!(value, OscValue::Bool(_)) { flows::Kind::Switch } else { flows::Kind::Number };
                Some(flows::Parameter { name, kind, now: thousandths(&value)?, sets })
            });
            let all: Vec<flows::Parameter> = all.collect();
            self.update(|s| s.automations.parameters = Some(all));
        }
        for later in due {
            self.flows_go_on(later, now);
        }
        for (flow, token) in tries {
            self.flows_tried(&flow, token);
        }
        loop {
            let Some(run) = self.flows.locked().queue.pop_front() else { break };
            self.flows_run(run);
        }
        self.flows_under_way();
        let now_ms = unix_ms() as i64;
        let flows = self.view().automations.flows.clone();
        let unwritten = self.automations.locked().waits().then_some(AGAIN);
        let mut rt = self.flows.locked();
        let clock = rt.engine.next(&flows, now_ms / 1000, &offset);
        rt.reckoned = clock.map(|_| (Instant::now(), now_ms / 1000, offset(now_ms / 1000)));
        let until = |at: i64| Duration::from_millis((at * 1000 - now_ms).max(20) as u64);
        // Nothing goes on being measured or heard for a flow whose time is over.
        let lets_go = flows.iter().filter(|f| f.live(now_ms / 1000) && flows::feels::feels_of(f).next().is_some()).filter_map(|f| f.until).min();
        let ask = rt.parked.iter().map(|p| p.until).chain(rt.later.iter().map(|l| l.at)).chain(rt.engine.next_left()).chain(lets_go).min();
        let again = (!rt.waiting.is_empty()).then_some(AGAIN);
        clock.into_iter().chain(ask).map(until).chain(again).chain(unwritten).min()
    }

    /// Runs `run`: judged now, counted, then its steps.
    fn flows_run(self: &Shared, mut run: Run) {
        let s = self.view();
        let Some(account) = book(&s, &s.automations).map(str::to_string) else { return };
        let now = now_s();
        // ChatGPT is told of a run that cannot be; of the others nobody asked.
        let not = |run: &Run, result| run.request().into_iter().for_each(|r| self.chatgpt_end(r, result));
        let Some(flow) = s.automations.flows.iter().find(|f| f.id == run.flow && f.account == account && f.live(now) && vrchat_here(&s, f)).cloned() else { return not(&run, "not_possible") };
        if !self.moves_let(&account, &flow) {
            return not(&run, "not_possible");
        }
        // One that repeats is under way once.
        if flow.repeats() && self.flows.locked().under_way(flow.id) {
            return not(&run, "busy");
        }
        let moment = Moment::new(here(&s, plays(&s), now), s.vrchat.running, self.flows_around(&s, &flow, &run.people), &offset);
        drop(s);
        let (verdict, people) = flow.judge(&run.people, &moment);
        match verdict {
            // Those of them its checks hold for.
            Verdict::Act => run.people = people,
            Verdict::No(why) if !flow.otherwise.is_empty() => run.otherwise = Some(why),
            Verdict::No(why) => {
                if run.said_when_idle() {
                    // That a check did not hold is for a run that began: Orbiters tells it apart from one that was never possible.
                    let _ = self.chatgpt_begin(&run);
                    self.flows_went(&account, &run, Went::NotRun { why });
                }
                return;
            }
            Verdict::Unknown(why) => {
                let most = if run.request().is_some() { ASKED_UNKNOWN_S } else { WAIT_UNKNOWN_S };
                if now - run.at < most && run.request().is_none_or(|r| self.chatgpt_waits(r)) {
                    self.flows.locked().waiting.push(run);
                } else {
                    self.flows_went(&account, &run, Went::NotRun { why });
                }
                return;
            }
        }
        if self.flows.locked().engine.resting(&flow, now) {
            return not(&run, "busy");
        }
        let admitted = self.flows.locked().engine.admit(&run);
        if admitted == Admit::Stop {
            self.flows_change(&account, flow.id, |f| (f.on, f.stopped) = (false, true));
            self.notify(NoticeKind::Warning, tr!("“{name}” ran more than 30 times in a minute and was turned off.", name = title(&flow)));
            return not(&run, "not_possible");
        }
        if run.request().is_some() {
            // One question for all of it, before any of it is done: ChatGPT waits a minute at most.
            if walk::all(flow.steps_of(&run)).iter().any(|s| flow.asks(s)) {
                return self.flows_ask(&flow, run, Walk::default());
            }
            if let Err(text) = self.chatgpt_begin(&run) {
                return self.flows_went(&account, &run, Went::Failed { step: 0, text });
            }
        }
        self.flows_steps(&account, &flow, run, Walk::default(), false);
    }

    /// The steps of `flow` from where `walk` stands, for `run`; the first that fails ends it. `yes`: the person said yes to
    /// that one; a run ChatGPT asked for had its yes to all of them.
    pub(super) fn flows_steps(self: &Shared, account: &str, flow: &Flow, run: Run, walk: Walk, yes: bool) {
        self.flows.locked().doing = Some((flow.id, None));
        let went = self.flows_walk(account, flow, run, walk, yes);
        self.flows.locked().doing = None;
        if let Some((run, went)) = went {
            self.flows_went(account, &run, went);
        }
    }

    /// [`Self::flows_steps`]' own: how the run went; none: it waits, or its flow was turned off.
    fn flows_walk(self: &Shared, account: &str, flow: &Flow, mut run: Run, mut walk: Walk, mut yes: bool) -> Option<(Run, Went)> {
        let steps = flow.steps_of(&run).to_vec();
        loop {
            match self.flows.locked().doing.and_then(|d| d.1) {
                Some(End::Stop) => return Some((run, Went::Stopped { closed: false })),
                Some(End::Off) => return None,
                None => {}
            }
            let now = now_s();
            let (n, list, at) = match walk.next(&steps, &mut run.people, now, |checks, people| self.flows_hold(flow, checks, people)) {
                Next::End => break,
                Next::Rest { until } => return self.flows_lay_down(flow, Later { at: until, run, walk, steps, over: None }),
                Next::Do { n, list, at } => (n, list, at),
            };
            let step = &list[at];
            let ready = self.flows_ready(step);
            let agreed = std::mem::take(&mut yes);
            let done = match step {
                _ if ready.is_err() => ready,
                step if flow.asks(step) && run.request().is_none() && !agreed => {
                    self.flows_ask(flow, run, walk);
                    return None;
                }
                Step::Tell { text } => {
                    self.flows_tell(flow, (n, list, at), &run, text);
                    Ok(())
                }
                Step::Sound { .. } if told_before(list, at) => Ok(()),
                // Said when it is gone, played with the words before it or alone.
                Step::SoundFile { sound } => match crate::own_sounds::path_of(&sound.id) {
                    None => Err(tr("That sound is not on this computer. Choose it again.").into()),
                    Some(_) if told_before(list, at) => Ok(()),
                    Some(path) => {
                        self.notify_file_alone(path);
                        Ok(())
                    }
                },
                Step::Sound { sound } => {
                    self.notify_sound_alone(cue(*sound));
                    Ok(())
                }
                Step::Status { .. } | Step::StatusAsked => {
                    let named = match (step, &run.cause) {
                        (Step::Status { status }, _) => Some(*status),
                        (_, Cause::Asked { status, .. }) => *status,
                        _ => None,
                    };
                    named.map_or(Ok(()), |status| {
                        self.flows.locked().engine.makes(&run, Made::Status(status), now_s());
                        self.flows_profile(account, ProfileEdit::Status(status))
                    })
                }
                Step::Invite => self.flows_invite(account, &run),
                Step::Wait { seconds } => return self.flows_lay_down(flow, Later { at: now + i64::from(*seconds), run, walk, steps, over: None }),
                Step::Until { check, minutes } => match self.flows_come(flow, check, &run.people) {
                    Ok(people) => {
                        run.people = people;
                        Ok(())
                    }
                    Err(_) => return self.flows_lay_down(flow, Later { at: now + LOOK_S, over: Some(now + i64::from(*minutes) * 60), run, walk, steps }),
                },
                step if step.is_new() => self.flows_also(account, &run, n, step),
                _ => self.flows_does(account, &run, step),
            };
            if let Err(text) = done {
                let step = flow.numbered(&run, n);
                return Some((run, Went::Failed { step, text }));
            }
            walk.done();
        }
        let went = match (walk.over, run.otherwise.clone()) {
            (Some((minutes, why)), _) => Went::TimeUp { minutes, why },
            (None, Some(why)) => Went::Otherwise { why },
            (None, None) => Went::Done,
        };
        Some((run, went))
    }

    /// `later` waits for its moment; how its run went when it cannot.
    pub(super) fn flows_lay_down(&self, flow: &Flow, later: Later) -> Option<(Run, Went)> {
        let mut rt = self.flows.locked();
        // Stop came while its steps were being done.
        if rt.doing.is_none_or(|d| d.1.is_none()) && rt.later.len() < LATER_MOST {
            // What comes after is not waited for by who asked.
            later.run.request().into_iter().for_each(|r| self.chatgpt_end(r, "started"));
            rt.later.push(later);
            return None;
        }
        match rt.doing.and_then(|d| d.1) {
            Some(End::Off) => None,
            Some(End::Stop) => Some((later.run, Went::Stopped { closed: false })),
            None => {
                let step = flow.numbered(&later.run, later.walk.number(&later.steps));
                Some((later.run, Went::Failed { step, text: tr("Too many flows are waiting already").into() }))
            }
        }
    }

    /// Stop: what flow `id` is doing now ends, wherever it is; the flow stays on.
    pub(super) fn flows_stop(&self, id: u64) -> Result<(), String> {
        let account = self.view().automations.account.clone().unwrap_or_default();
        let (runs, asks) = {
            let mut rt = self.flows.locked();
            let rt = &mut *rt;
            if let Some(doing) = rt.doing.as_mut().filter(|d| d.0 == id) {
                doing.1 = Some(End::Stop);
            }
            rt.queue.retain(|r| r.flow != id);
            rt.waiting.retain(|r| r.flow != id);
            let (parked, still): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.parked).into_iter().partition(|p| p.run.flow == id);
            rt.parked = still;
            let (later, still): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.later).into_iter().partition(|l| l.run.flow == id);
            rt.later = still;
            let asks: Vec<u64> = parked.iter().map(|p| p.ask).collect();
            (parked.into_iter().map(|p| p.run).chain(later.into_iter().map(|l| l.run)).collect::<Vec<_>>(), asks)
        };
        self.flows_unasked(&asks);
        for run in runs {
            self.flows_went(&account, &run, Went::Stopped { closed: false });
        }
        self.flows_under_way();
        self.flows_wake();
        Ok(())
    }

    /// These questions are asked no more.
    fn flows_unasked(&self, asks: &[u64]) {
        if !asks.is_empty() {
            self.update(|s| {
                s.automations.asks.retain(|a| !asks.contains(&a.id));
                s.friend_watch.alert.take_if(|a| a.ask.is_some_and(|ask| asks.contains(&ask)));
            });
        }
    }

    /// What is under way, for the page; and which of it repeats, for a service that starts after this one was closed in the middle.
    fn flows_under_way(&self) {
        let s = self.view();
        let flow = |id: u64| s.automations.flows.iter().find(|f| f.id == id);
        let (running, repeating) = {
            let mut rt = self.flows.locked();
            let at = |run: &Run, walk: &Walk, steps: &[Step], until: Option<i64>| {
                let flow = flow(run.flow)?;
                let step = walk.step(steps);
                Some(Running {
                    flow: flow.id,
                    step: step.map(|_| flow.numbered(run, walk.number(steps))),
                    rounds: walk.rounds(steps).into_iter().map(|(n, round)| (flow.numbered(run, n), round)).collect(),
                    until: until.filter(|_| matches!(step, Some(Step::Wait { .. }))),
                })
            };
            let parked = rt.parked.iter().filter_map(|p| at(&p.run, &p.walk, &p.steps, None));
            let running: Vec<Running> = parked.chain(rt.later.iter().filter_map(|l| at(&l.run, &l.walk, &l.steps, Some(l.at)))).collect();
            let repeating: BTreeSet<u64> = running.iter().map(|r| r.flow).filter(|id| flow(*id).is_some_and(Flow::repeats)).collect();
            let changed = rt.repeating != repeating;
            rt.repeating.clone_from(&repeating);
            (running, changed.then_some(repeating))
        };
        if let Some(all) = repeating {
            let rt = self.automations.locked();
            if let Some(conn) = rt.conn.as_ref().filter(|_| rt.account == s.automations.account) {
                let _ = orbiters_core::history_store::set_meta(conn, REPEATING, &serde_json::to_string(&all).unwrap_or_default());
            }
        }
        if s.automations.running != running {
            self.update(|s| s.automations.running = running);
        }
    }

    /// The service is gone without a word, as a crash leaves it: its store closes, nothing is written.
    #[cfg(test)]
    fn flows_shut_for_tests(&self) {
        self.automations.locked().conn = None;
    }

    /// The account's store was just read: a repeat that was under way when the app closed does not go on, and its flow says so.
    pub(super) fn flows_were_running(&self) {
        let (account, were) = {
            let rt = self.automations.locked();
            let (Some(account), Some(conn)) = (rt.account.clone(), rt.conn.as_ref()) else { return };
            let were: BTreeSet<u64> = orbiters_core::history_store::meta(conn, REPEATING).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
            if were.is_empty() {
                return;
            }
            let _ = orbiters_core::history_store::set_meta(conn, REPEATING, "[]"); // i18n: not shown (JSON)
            (account, were)
        };
        for flow in were {
            self.flows_went(&account, &Run::new(flow, now_s(), Vec::new(), Cause::Press), Went::Stopped { closed: true });
        }
    }

    /// What `later` waited for has come: its steps go on, unless its flow is off, gone or does something else now, or the moment
    /// passed long ago (the computer slept).
    fn flows_go_on(self: &Shared, mut later: Later, now: i64) {
        let s = self.view();
        let Some(account) = book(&s, &s.automations).map(str::to_string) else { return };
        let Some(flow) = s.automations.flows.iter().find(|f| f.id == later.run.flow && f.account == account && f.live(now) && vrchat_here(&s, f)).cloned() else { return };
        drop(s);
        if flow.steps_of(&later.run) != later.steps {
            return;
        }
        if let Some(over) = later.over {
            return self.flows_until(&account, &flow, later, over);
        }
        if now - later.at > flows::LATE_S {
            return self.flows_went(&account, &later.run, Went::Missed { due: later.at });
        }
        if matches!(later.walk.step(&later.steps), Some(Step::Wait { .. })) {
            later.walk.done();
        }
        self.flows_steps(&account, &flow, later.run, later.walk, false);
    }

    /// The steps that take a program besides this one, or this one's own switches.
    fn flows_does(self: &Shared, account: &str, run: &Run, step: &Step) -> Result<(), String> {
        if step.in_game() && !self.view().vrchat.running {
            return Err(tr("VRChat was not running").into());
        }
        match step {
            Step::State { state } => self.n4n0.state_put_on(&state.id),
            Step::Picture => self.n4n0.picture_taken().map_err(|e| tr(&e).to_string()),
            Step::Music { music } => {
                use orbiters_n4n0_core::menu::MediaCommand;
                self.n4n0.media().command(match music {
                    Music::Pause => MediaCommand::Pause,
                    Music::Play => MediaCommand::Play,
                    Music::Next => MediaCommand::Next,
                    Music::Previous => MediaCommand::Previous,
                });
                Ok(())
            }
            Step::Avatar { avatar } => self.flows_avatar(account, &avatar.id),
            Step::Parameter { name, to, .. } => self.flows_sets(run, name, *to),
            Step::Osc { to, address, values } => self.flows_sends(run, to, address, values),
            Step::Switch { name, turn } => self.flows_switched(account, name.trim(), *turn),
            _ if step.on_orbiters() => self.flows_on_orbiters(step, now_s(), &offset),
            _ => Ok(()),
        }
    }

    /// The avatar `id` put on, by VRChat's website, unless it is worn already.
    fn flows_avatar(self: &Shared, account: &str, id: &str) -> Result<(), String> {
        if worn(&self.view()).is_some_and(|a| a.id == id) {
            return Ok(());
        }
        self.flows_may_ask()?;
        let same = || self.vrchat_shown().as_deref() == Some(account);
        if !same() {
            return Err(tr("VRChat ran on another account than this rule's").into());
        }
        self.vrchat_source().select_avatar_while(id, same).map_err(|e| tr!("The avatar could not be changed: {error}", error = e))
    }

    /// The parameter `name` of the avatar worn set to `to`, in the kind of value it is, in the VRChat of this computer alone.
    fn flows_sets(&self, run: &Run, name: &str, to: i64) -> Result<(), String> {
        let mut address = format!("{}{name}", super::PARAMETERS_PREFIX);
        if !self.with_osc(|o| o.vrchat_target()).flatten().is_some_and(|a| a.ip().is_loopback()) {
            return Err(tr("VRChat's OSC was not found on this computer").into());
        }
        let known = self.osc_values.locked().latest.get(&address).and_then(|(v, _)| v.first().cloned());
        let known = known.or_else(|| {
            let all = self.n4n0.avatar_parameters();
            // The avatar may have been uploaded again since, and its parameter have another number before its name.
            let same = all.iter().find(|(n, ..)| n == name).or_else(|| all.iter().find(|(n, ..)| flows::plain_name(n) == flows::plain_name(name)))?;
            address = format!("{}{}", super::PARAMETERS_PREFIX, same.0);
            Some(same.1.clone())
        });
        let value = as_it_is(known.as_ref(), to).ok_or_else(|| tr!("Your avatar has no {parameter}", parameter = name))?;
        self.flows.locked().engine.makes(run, Made::Parameter(flows::plain_name(name).to_string()), now_s());
        match self.with_osc(|o| o.send(&address, vec![value])) {
            Some(Ok(())) => Ok(()),
            Some(Err(e)) => Err(e.to_string()),
            None => Err(tr("VRChat's OSC was not found on this computer").into()),
        }
    }

    /// The switch `name` of `account` turned, and kept.
    fn flows_switched(&self, account: &str, name: &str, turn: Turn) -> Result<(), String> {
        let _one = self.flow_writes.locked();
        let s = self.view();
        if s.automations.account.as_deref() != Some(account) {
            return Ok(());
        }
        let mut on = s.automations.switches.clone();
        drop(s);
        let was = on.iter().any(|n| n == name);
        let now = match turn { Turn::On => true, Turn::Off => false, Turn::Flip => !was };
        if was == now {
            return Ok(());
        }
        on.retain(|n| n != name);
        if now {
            on.push(name.to_string());
        }
        let kept = self.automations.locked().conn.as_ref().is_some_and(|c| orbiters_core::history_store::set_meta(c, SWITCHES, &serde_json::to_string(&on).unwrap_or_default()).is_ok());
        if !kept {
            return Err(Self::not_saved());
        }
        self.update(|s| s.automations.switches = on);
        Ok(())
    }

    /// The headset's band (when the overlay runs) and one notification on the desktop, with the flow's sound. Friends who come
    /// within [`flows::TOGETHER_S`] of each other are one message, that grows.
    fn flows_tell(&self, flow: &Flow, (step, list, at): (usize, &[Step], usize), run: &Run, text: &str) {
        let now = now_s();
        let before = self.flows.locked().told.take().filter(|t| t.flow == flow.id && t.step == step && !run.people.is_empty() && now - t.at <= flows::TOGETHER_S);
        let people = before.as_ref().map_or_else(|| run.people.clone(), |t| together(&t.people, &run.people));
        let words = Flow::told(text, &Run { people: people.clone(), ..run.clone() }, &facts(&self.view(), run, now));
        let alert = self.flows_band(&words, before.as_ref().map(|t| t.alert), None, ALERT_MS);
        let own = list[at..].iter().take_while(|s| at_once(s)).find_map(|s| match s {
            Step::Sound { sound } => Some(Played::Cue(cue(*sound))),
            Step::SoundFile { sound } => crate::own_sounds::path_of(&sound.id).map(Played::File),
            _ => None,
        });
        let carded = self.flows_desktop(&words, own.unwrap_or(Played::Cue(Cue::Other)), before.map(|t| t.carded));
        self.flows.locked().told = Some(Told { flow: flow.id, step, alert, at: now, people, carded });
    }

    /// `words` on the headset's band, in place of what `instead` still shows there. The band's number.
    fn flows_band(&self, words: &str, instead: Option<u64>, ask: Option<(u64, &str)>, for_ms: u64) -> u64 {
        let now = unix_ms();
        self.update(|s| {
            let up = s.friend_watch.alert.as_ref().filter(|a| Some(a.id) == instead && a.up(now)).map(|a| a.id);
            let mut rt = self.friend_watch.locked();
            let id = up.unwrap_or_else(|| {
                rt.alerts += 1;
                rt.held = None;
                rt.alerts
            });
            s.friend_watch.alert = Some(Alert { id, friend: String::new(), text: words.to_string(), until_ms: now + for_ms, for_ms, flow: true, ask: ask.map(|a| a.0), yes: ask.map_or(String::new(), |a| a.1.to_string()) });
            id
        })
    }

    /// `words` on the desktop: N4N0's card with its sound, else the system's own notification (which waits by its own rules),
    /// else the window's. `again`: it adds to one shown a moment ago, on a card (true) or not: no second one, no second sound.
    fn flows_desktop(&self, words: &str, sound: Played, again: Option<bool>) -> bool {
        use crate::desktop_notify::{self, DesktopNotice, NotifyKind};
        let card = || DesktopNotice::new(sound.cue(), NotifyKind::Automation, tr(super::friend_watch::FROM_FLOW), words, super::assistant::AUTOMATION);
        match again {
            Some(true) => {
                desktop_notify::push(card());
                return true;
            }
            Some(false) => return false,
            None => {}
        }
        // On a Mac the card is no more than a sound: its notification is the system's, silent when ours played, and opens this page.
        let (notice, cue) = (card(), sound.cue());
        let told = self.notify_played(sound, cue, None, notice);
        if told.card && cfg!(windows) {
            return true;
        }
        let shown = crate::system_notice::told_on("flows", words, tr(super::friend_watch::FROM_FLOW), super::assistant::AUTOMATION, told.sound);
        if !shown {
            self.notify(NoticeKind::Info, words.to_string());
        }
        false
    }

    /// The people of `run` invited into the account's instance; the request it answers is then put away, as its cross would.
    fn flows_invite(self: &Shared, account: &str, run: &Run) -> Result<(), String> {
        let request = match &run.cause {
            Cause::Request { id } => Some(id.clone()),
            _ => None,
        };
        for person in run.people.iter().take(flows::INVITE_MOST) {
            if request.as_ref().is_some_and(|r| rule_answers(&self.view(), account, r, &person.id, now_s())) {
                continue;
            }
            self.flows_invites(account, &person.id)?;
        }
        if let Some(id) = request {
            let _ = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Dismiss { id }) });
        }
        Ok(())
    }

    pub(super) fn flows_invites(self: &Shared, account: &str, id: &str) -> Result<(), String> {
        self.flows_may_ask()?;
        match self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Invite { to: id.to_string(), message: None }) }) {
            Some(Notice::Sent { .. }) => Ok(()),
            Some(Notice::Failed { text, .. } | Notice::Error(text)) => Err(text),
            _ => Err(tr("VRChat did not take the invite").into()),
        }
    }

    pub(super) fn flows_may_ask(&self) -> Result<(), String> {
        if self.flows.locked().engine.may_ask_vrchat(now_s()) {
            return Ok(());
        }
        Err(tr("Your flows asked VRChat 20 things in 10 minutes: this one was left out").into())
    }

    /// `run` waits for a yes to the step `walk` stands at (one ChatGPT asked for: to all that asks): asked on the band, on the desktop and on
    /// the page.
    fn flows_ask(&self, flow: &Flow, mut run: Run, walk: Walk) {
        run.at = now_s();
        let steps = flow.steps_of(&run).to_vec();
        let all = run.request().is_some();
        let at = walk.number(&steps);
        let asked: Vec<(usize, &Step)> = walk::all(&steps).into_iter().enumerate().filter(|(i, s)| if all { flow.asks(s) } else { *i == at }).collect();
        let often = walk::how_often(&steps);
        let often = asked.iter().filter(|_| all).filter_map(|(i, _)| often.get(*i)).fold((1, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        // A post goes out as it is read now.
        let s = self.view();
        let asking: Vec<Step> = asked
            .into_iter()
            .map(|(i, step)| {
                let (step, body) = shown(&s, &run, step);
                run.said.retain(|(n, _)| *n != i);
                run.said.extend(body.map(|b| (i, b)));
                step
            })
            .collect();
        drop(s);
        let (mut says, yes) = question(&asking.iter().collect::<Vec<_>>(), &run.people);
        // One yes to all its rounds says how many those are.
        says = match often {
            (_, 1..) => tr!("Again and again for up to {time}: {question}", time = flows::lasts(u32::from(often.1) * 60), question = says),
            (2.., _) => orbiters_i18n::fill(&orbiters_i18n::tr_n("Up to {count} time: {question}", "Up to {count} times: {question}", u64::from(often.0)), &[("question", &says)]),
            _ => says,
        };
        let mut until = run.at + flows::ASK_S;
        let mut band = ASK_BAND_MS;
        if let Cause::Asked { until: over, .. } = &run.cause {
            says = tr!("ChatGPT asks: {question}", question = says);
            until = until.min(*over);
            band = (until - run.at).max(1) as u64 * 1000;
        }
        let (people, id) = (run.people.clone(), run.flow);
        let ask = {
            let mut rt = self.flows.locked();
            // The same people asked about by the same flow: one question.
            if rt.parked.iter().any(|p| p.run.flow == id && flows::same_people(&p.run.people, &people)) {
                drop(rt);
                return run.request().into_iter().for_each(|r| self.chatgpt_end(r, "busy"));
            }
            rt.asked += 1;
            let ask = rt.asked;
            rt.parked.push(Parked { ask, run, walk, steps, until });
            rt.told = None;
            ask
        };
        self.update(|s| s.automations.asks.push(Ask { id: ask, flow: id, people, says: says.clone(), yes: yes.to_string(), until }));
        self.flows_band(&says, None, Some((ask, yes)), band);
        self.flows_desktop(&says, Played::Cue(Cue::Other), None);
    }

    /// A press on its yes or on No, on the band or the page.
    pub(super) fn flows_answer(&self, ask: u64, yes: bool) {
        self.flows.locked().answers.push((ask, yes));
        // Gone from both at once: the task does the rest.
        self.update(|s| {
            s.automations.asks.retain(|a| a.id != ask);
            s.friend_watch.alert.take_if(|a| a.ask == Some(ask));
        });
        self.flows_wake();
    }

    /// The answer to `ask` (`None`: none came): yes does the step, where the account is now, and goes on with what follows.
    fn flows_answered(self: &Shared, ask: u64, answer: Option<bool>) {
        let Some(p) = ({
            let mut rt = self.flows.locked();
            let at = rt.parked.iter().position(|p| p.ask == ask);
            at.map(|at| rt.parked.remove(at))
        }) else { return };
        if answer.is_none() {
            self.update(|s| {
                s.automations.asks.retain(|a| a.id != ask);
                s.friend_watch.alert.take_if(|a| a.ask == Some(ask));
            });
        }
        let s = self.view();
        let Some(account) = book(&s, &s.automations).map(str::to_string) else { return };
        let went = match answer {
            None => Went::Unanswered,
            Some(false) => Went::Refused,
            Some(true) => {
                let Some(flow) = s.automations.flows.iter().find(|f| f.id == p.run.flow && f.account == account && vrchat_here(&s, f)).cloned() else { return };
                // The yes was to what it did then ([`Self::flows_changed`] takes the question away).
                if flow.steps_of(&p.run) != p.steps {
                    return p.run.request().into_iter().for_each(|r| self.chatgpt_end(r, "not_possible"));
                }
                match self.chatgpt_begin(&p.run) {
                    Ok(()) => return self.flows_steps(&account, &flow, p.run, p.walk, true),
                    Err(text) => Went::Failed { step: flow.numbered(&p.run, p.walk.number(&p.steps)), text },
                }
            }
        };
        self.flows_went(&account, &p.run, went);
    }

    /// How `run` went, written down and shown on its flow; one that runs once is then off.
    pub(super) fn flows_went(&self, account: &str, run: &Run, went: Went) {
        self.chatgpt_went(run, &went);
        let at = now_s();
        let n = {
            let mut rt = self.flows.locked();
            rt.runs += 1;
            rt.runs
        };
        // A request's line is one a flow, whatever restarts; the others are each their own.
        let key = match &run.cause {
            Cause::Request { .. } | Cause::Invited { .. } => run.key(),
            _ => format!("{}-{}-{at}-{n}", run.flow, std::process::id()),
        };
        let ran = Ran { key, at, flow: run.flow, people: run.people.clone(), went: went.clone() };
        // Another account signed in meanwhile: its store and its flows are not this run's.
        let mine = |rt: &super::automations::Runtime| rt.account.as_deref() == Some(account);
        if !mine(&self.automations.locked()) {
            return;
        }
        if let Err(e) = self.automations.locked().write(account, |c| written(c, &ran), |u| u.runs.push((account.to_string(), ran.clone()))) {
            log_warn!("flows: a run was not written ({e})", e = e); // i18n: not shown (the log)
        }
        self.flows_change(account, run.flow, |f| {
            // One an older version of the app can run stays so: that it was stopped is in the history alone.
            if matches!(went, Went::Stopped { .. }) && !f.repeats() {
                return;
            }
            if matches!(went, Went::Done | Went::TimeUp { .. }) {
                f.ran = f.ran.saturating_add(1);
                f.on &= !f.once;
            }
            if matches!(went, Went::Otherwise { .. }) {
                f.ran = f.ran.saturating_add(1);
            }
            f.last = Some(Last { at, went: went.clone() });
        });
        self.update(|s| {
            if s.automations.account.as_deref() == Some(account) {
                s.automations.ran.insert(0, ran);
                s.automations.ran.truncate(HISTORY_SHOWN);
            }
        });
    }

    /// Flow `id` of `account` changed by `f`, kept and shown. Whether it is there and was kept.
    fn flows_change(&self, account: &str, id: u64, f: impl FnOnce(&mut Flow)) -> bool {
        let _one = self.flow_writes.locked();
        // The numbers start again for each account: another one's flow of the same number is not this one.
        let Some(mut flow) = self.view().automations.flows.iter().find(|x| x.id == id && x.account == account).cloned() else { return false };
        let was = flow.on;
        f(&mut flow);
        // One that moves is on again only when the move says so.
        flow.on &= was || self.moves_free(id).is_ok();
        self.flows_put(flow)
    }

    /// Kept and shown, with `flow_writes` held: into its own account's store, or not at all.
    fn flows_put(&self, mut flow: Flow) -> bool {
        // What an older version of the app can still run stays so.
        flow.kind = flow.needs();
        let json = serde_json::to_string(&flow).unwrap_or_default();
        let mut rt = self.automations.locked();
        let later = |u: &mut Unwritten| drop(u.flows.insert((flow.account.clone(), flow.id), json.clone()));
        let kept = rt.write(&flow.account, |c| store::put_flow(c, flow.id, &json), later).unwrap_or_else(|e| {
            log_warn!("flows: not saved ({e})", e = e); // i18n: not shown (the log)
            false
        });
        let waits = rt.waits();
        drop(rt);
        if kept {
            self.update(|s| {
                if s.automations.account.as_deref() != Some(flow.account.as_str()) {
                    return;
                }
                let all = &mut s.automations.flows;
                match all.iter_mut().find(|x| x.id == flow.id) {
                    Some(old) => *old = flow,
                    None => {
                        all.push(flow);
                        all.sort_by_key(|f| f.id);
                    }
                }
            });
        }
        if waits {
            self.flows_wake();
        }
        kept
    }

    /// What waits for the open store is tried again, without waiting long for it.
    fn flows_write_again(&self) {
        let mut rt = self.automations.locked();
        match rt.write_waiting(LITTLE) {
            Ok(()) => {}
            Err(e) if is_busy(&e) => {
                rt.unwritten.tries += 1;
                if rt.unwritten.tries == UNWRITTEN_LONG {
                    log_warn!("flows: not written after {n} tries ({e}): {work}", n = UNWRITTEN_LONG, e = e, work = busy_with()); // i18n: not shown (the log)
                }
            }
            Err(e) => {
                log_warn!("flows: what waited was not saved ({e})", e = e); // i18n: not shown (the log)
                let account = rt.account.clone().unwrap_or_default();
                rt.unwritten.forget(&account);
                drop(rt);
                self.notify(NoticeKind::Error, Self::not_saved());
            }
        }
    }

    /// The app closes: what waits is tried a last time, for two seconds in all, whoever holds the store or the lock.
    pub(super) fn flows_write_last(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            match self.automations.try_lock() {
                Ok(mut rt) => return drop(rt.write_waiting(until.saturating_duration_since(Instant::now()))),
                Err(TryLockError::Poisoned(p)) => return drop(p.into_inner().write_waiting(LITTLE)),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    /// The page's playground as it is now, kept with the account's flows. It runs nothing.
    pub(super) fn flows_board(&self, board: String) -> Result<(), String> {
        if board.len() > BOARD_MOST {
            return Err(Self::not_saved());
        }
        {
            let rt = self.automations.locked();
            let kept = rt.conn.as_ref().map(|c| orbiters_core::history_store::set_meta(c, BOARD, &board));
            if !matches!(kept, Some(Ok(()))) {
                drop(rt);
                self.notify(NoticeKind::Error, Self::not_saved());
                return Err(Self::not_saved());
            }
        }
        self.update(|s| s.automations.board = Some(board));
        Ok(())
    }

    pub(super) fn not_saved() -> String {
        tr("Your automations could not be saved on this computer.").into()
    }

    /// The page's Save or Turn on: a new flow, or one edited; what it takes the place of is removed once it is kept.
    pub(super) fn flows_save(&self, mut flow: Flow, instead_of: Option<Old>, by: SetBy) -> Result<u64, String> {
        let one = self.flow_writes.locked();
        let s = self.view();
        let account = book(&s, &s.automations).ok_or_else(Self::not_saved)?.to_string();
        let st = &s.automations;
        let now = now_s();
        flow.account = account;
        flow.stopped = false;
        self.moves_free(flow.id)?;
        let old = st.flows.iter().find(|f| f.id == flow.id && flow.id != 0);
        match old {
            Some(old) => {
                (flow.by, flow.made_at, flow.ran) = (old.by, old.made_at, old.ran);
                // What went wrong was the flow as it was.
                flow.last = old.last.clone().filter(|l| matches!(l.went, Went::Done));
            }
            None => {
                if st.flows.len() + st.newer.len() >= flows::FLOWS_MOST {
                    return Err(tr("You have 100 flows: remove one first").into());
                }
                flow.id = self.flows_number(st);
                if instead_of.is_none() {
                    (flow.by, flow.made_at) = (by, now);
                }
                (flow.ran, flow.last) = (0, None);
            }
        }
        flow.since = match old.filter(|o| o.on && flow.on && o.start == flow.start) {
            Some(old) => old.since,
            None => now,
        };
        flows::mine::agree(&mut flow, &st.mine);
        flow.valid().map_err(str::to_string)?;
        self.mine_came(&flow)?;
        let id = flow.id;
        if !self.flows_put(flow) {
            return Err(Self::not_saved());
        }
        drop(one);
        if let Some(old) = instead_of {
            self.came_moves(old, id);
        }
        match instead_of {
            Some(Old::Rule(id)) => drop(self.automations_do(super::automations::Command::Remove { id }, by)),
            Some(Old::Watch(id)) => self.friend_watch_command(super::friend_watch::Command::Remove { id }),
            None => {}
        }
        self.flows_changed();
        Ok(id)
    }

    pub(super) fn flows_switch(&self, id: u64, on: bool) -> Result<(), String> {
        let Some(account) = self.view().automations.flows.iter().find(|f| f.id == id).map(|f| f.account.clone()) else {
            return Err(tr("That automation is gone").into());
        };
        self.moves_free(id)?;
        let now = now_s();
        let kept = self.flows_change(&account, id, |f| {
            if on && !f.on {
                (f.since, f.stopped) = (now, false);
                // Turned on again past its end: until turned off.
                f.until = f.until.filter(|u| *u > now);
            }
            f.on = on;
        });
        if !kept {
            return Err(Self::not_saved());
        }
        self.flows_changed();
        Ok(())
    }

    /// The number of the flow deleted last, while Undo has it.
    pub(super) fn flows_gone(&self) -> Option<u64> {
        self.flows.locked().gone.as_ref().map(|g| g.0)
    }

    /// A number no flow has or had, as far as what they did is still shown.
    fn flows_number(&self, st: &crate::automations_view::Status) -> u64 {
        let gone = self.flows_gone().into_iter().chain(st.moves.iter().flat_map(|m| m.ours.iter().copied()));
        st.flows.iter().map(|f| f.id).chain(st.newer.iter().map(|n| n.0)).chain(st.ran.iter().map(|r| r.flow)).chain(gone).max().unwrap_or(0) + 1
    }

    /// `run` runs next, if its checks hold.
    pub(super) fn flows_push(&self, run: Run) {
        self.flows.locked().queue.push_back(run);
        self.flows_wake();
    }

    /// A press on Run.
    pub(super) fn flows_press(&self, id: u64) -> Result<(), String> {
        let s = self.view();
        let flow = s.automations.flows.iter().find(|f| f.id == id && f.start == flows::Start::Press).ok_or_else(|| tr("That automation is gone").to_string())?;
        if !vrchat_here(&s, flow) {
            return Err(tr("Sign in to VRChat in Settings first").into());
        }
        self.flows_push(Run::new(id, now_s(), Vec::new(), Cause::Press));
        Ok(())
    }

    /// Undo: the flow deleted last is back as it was written, one of a newer version of the app too.
    pub(super) fn flows_back(&self, id: u64) -> Result<(), String> {
        let one = self.flow_writes.locked();
        let account = self.view().automations.account.clone().unwrap_or_default();
        let gone = self.flows.locked().gone.take_if(|g| g.0 == id && g.2 == account);
        let (id, json, _) = gone.ok_or_else(|| tr("That automation is gone").to_string())?;
        let kept = {
            let mut rt = self.automations.locked();
            rt.write_waiting(PATIENCE).is_ok() && rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(account.as_str())).is_some_and(|c| store::put_flow(c, id, &json).is_ok())
        };
        if !kept {
            self.flows.locked().gone = Some((id, json, account));
            return Err(Self::not_saved());
        }
        let (mut known, newer) = flows::read(&[(id, json)]);
        self.update(|s| {
            // One of the person's own blocks may have changed while it was gone.
            known.iter_mut().for_each(|f| drop(flows::mine::agree(f, &s.automations.mine)));
            s.automations.flows.extend(known);
            s.automations.flows.sort_by_key(|f| f.id);
            s.automations.newer.extend(newer);
            s.automations.newer.sort_by_key(|f| f.0);
        });
        drop(one);
        self.flows_changed();
        Ok(())
    }

    pub(super) fn flows_remove(&self, id: u64) -> Result<(), String> {
        let one = self.flow_writes.locked();
        self.moves_free(id)?;
        let removed = {
            let mut rt = self.automations.locked();
            // Undo brings back what the store has: an edit that waits goes there first.
            rt.write_waiting(PATIENCE).map_err(|_| Self::not_saved())?;
            rt.conn.as_ref().and_then(|c| {
                let row = store::flows(c).ok()?.into_iter().find(|(i, _)| *i == id).map(|(_, json)| json);
                store::remove_flow(c, id).ok()?;
                Some((row, rt.account.clone().unwrap_or_default()))
            })
        };
        let Some((row, account)) = removed else { return Err(Self::not_saved()) };
        self.flows.locked().gone = row.map(|json| (id, json, account.clone()));
        self.update(|s| {
            s.automations.flows.retain(|f| f.id != id);
            s.automations.newer.retain(|f| f.0 != id);
        });
        self.moves_without(&account, id);
        drop(one);
        self.flows_changed();
        Ok(())
    }

    /// The list of flows changed: the friends as they are now are what the next change is measured from, a question of a flow that is
    /// off, gone or does something else goes, and the next moment is reckoned again.
    pub(super) fn flows_changed(&self) {
        let s = self.view();
        let off: Vec<u64> = {
            let mut rt = self.flows.locked();
            let on = |id: u64| s.automations.flows.iter().any(|f| f.id == id && f.on);
            let stands = |p: &Parked| s.automations.flows.iter().any(|f| f.id == p.run.flow && f.on && f.steps_of(&p.run) == p.steps);
            let (still, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.parked).into_iter().partition(stands);
            rt.parked = still;
            gone.iter().filter_map(|p| p.run.request()).for_each(|r| self.chatgpt_end(r, "not_possible"));
            let off = gone.iter().map(|p| p.ask).collect();
            rt.later.retain(|l| s.automations.flows.iter().any(|f| f.id == l.run.flow && f.on && f.steps_of(&l.run) == l.steps));
            if let Some(doing) = rt.doing.as_mut().filter(|d| !on(d.0)) {
                doing.1.get_or_insert(End::Off);
            }
            off
        };
        self.flows_unasked(&off);
        self.flows_under_way();
        self.flows_observe(&s);
        self.flows_wake();
    }

    /// The page offers the parameters of the avatar worn: read on the task, not here.
    pub(super) fn flows_look(&self) {
        self.flows.locked().look = true;
        self.flows_wake();
    }

    pub(super) fn flows_try(&self, flow: Flow, token: u64) {
        self.flows.locked().tries.push((flow, token));
        self.flows_wake();
    }

    /// Try it now: what only the person notices is done, with a friend the flow names (or one of theirs) standing in; what others
    /// would see is not. Nothing is counted or written down.
    fn flows_tried(self: &Shared, flow: &Flow, token: u64) {
        let s = self.view();
        let account = s.automations.account.clone().unwrap_or_default();
        let now = now_s();
        let friends = || s.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id) && !orbiters_core::service_accounts::is_service(&f.id));
        let named = Who::Anyone;
        let with = flow.start.who().or(flow.start.of_someone().then_some(&named)).map(|who| match who {
            Who::People { people } if !people.is_empty() => people[0].clone(),
            Who::Favourites => friends().find(|f| !f.favourite_groups.is_empty()).or_else(|| friends().next()).map(|f| Person::new(&f.id, &f.name)).unwrap_or_default(),
            _ => friends().next().map(|f| Person::new(&f.id, &f.name)).unwrap_or_default(),
        });
        let with = with.map(|p| if p.name.is_empty() { Person::new("", tr("A friend")) } else { p });
        let cause = match &flow.start {
            flows::Start::Friend { when, contains, .. } => Cause::Friend { when: *when, contains: contains.clone() },
            flows::Start::InviteRequest { .. } => Cause::Request { id: String::new() },
            flows::Start::Invited { .. } => Cause::Invited { id: String::new(), world: s.vrchat.world.world_name.clone().unwrap_or_default() },
            flows::Start::Someone { comes, .. } => Cause::Room { comes: *comes },
            flows::Start::World | flows::Start::Into { .. } => Cause::World,
            flows::Start::MyStatus { to } => Cause::Status { status: to.or(s.launcher.me.as_ref().map(|me| me.status)).unwrap_or(Dot::Active) },
            flows::Start::Press | flows::Start::Later(_) => Cause::Press,
            flows::Start::Asked { .. } => Cause::Asked { request: String::new(), until: now, status: Some(Dot::Active) },
            flows::Start::Parameter { name, is } => {
                let to = match is { flows::Goes::Off => 0, flows::Goes::Equal { to } => *to, flows::Goes::Above { than } | flows::Goes::Below { than } => *than, _ => flows::ONE };
                Cause::Parameter { name: name.clone(), to }
            }
            flows::Start::Midi { dial, is } => {
                let to = match is { flows::Goes::Off => 0, flows::Goes::Equal { to } => *to, flows::Goes::Above { than } | flows::Goes::Below { than } => *than, _ => i64::from(dial.what.most()) * flows::ONE };
                Cause::Midi { dial: dial.clone(), to }
            }
            flows::Start::At { .. } | flows::Start::Every { .. } => Cause::Time { due: now },
            flows::Start::Osc { address, is, .. } => Cause::Osc { address: address.clone(), values: is.example() },
            start @ (flows::Start::Frames(_) | flows::Start::Ping(_) | flows::Start::Freeze { .. } | flows::Start::Silent { .. } | flows::Start::Dropped | flows::Start::Pose { .. } | flows::Start::Said { .. }) => {
                start.feel().map(|f| flows::feels::example(&f)).map_or(Cause::Press, |f| Cause::Feels { feel: f.feel, value: f.value })
            }
        };
        let people: Vec<Person> = with.iter().cloned().collect();
        let signed_out = signed_in(&s).is_none() && flow.needs_vrchat();
        let would_not = match flow.judge(&people, &Moment::new(here(&s, plays(&s), now), s.vrchat.running, self.flows_around(&s, flow, &people), &offset)).0 {
            _ if signed_out => Some(automations::Why::SignedOut),
            Verdict::Act => None,
            Verdict::No(why) | Verdict::Unknown(why) => Some(why),
        };
        drop(s);
        let run = Run::new(0, now, people, cause);
        // Each once: what repeats goes one round.
        for (n, list, at) in walk::placed(&flow.steps) {
            let step = &list[at];
            match step {
                Step::Tell { text } => {
                    self.flows.locked().told = None;
                    self.flows_tell(flow, (n, list, at), &run, text);
                }
                Step::Sound { .. } if told_before(list, at) => {}
                Step::Sound { sound } => self.notify_sound_alone(cue(*sound)),
                Step::SoundFile { .. } if told_before(list, at) => {}
                Step::SoundFile { sound } => {
                    if let Some(path) = crate::own_sounds::path_of(&sound.id) {
                        self.notify_file_alone(path);
                    }
                }
                Step::Music { .. } => drop(self.flows_does(&account, &run, step)),
                // What others would see, and what would stay changed after.
                _ => {}
            }
        }
        self.flows.locked().told = None;
        self.update(|s| s.automations.tried = Some(Tried { token, at: now, with, would_not }));
    }
}

/// Whether what follows `step` is done in the same moment.
fn at_once(step: &Step) -> bool {
    !step.waits() && !matches!(step, Step::Loop { .. } | Step::If { .. } | Step::Group { .. })
}

/// Whether the sound `list[at]` was played with what was told before it in the same moment ([`Controller::flows_tell`]).
fn told_before(list: &[Step], at: usize) -> bool {
    list[..at].iter().rev().take_while(|s| at_once(s)).any(|s| matches!(s, Step::Tell { .. }))
}

/// Whether `id` is a friend of the account's, and then whether a favourite.
fn known(s: &Snapshot, id: &str) -> Option<bool> {
    s.launcher.member(id).filter(|_| !orbiters_core::service_accounts::is_service(id)).map(|f| !f.favourite_groups.is_empty())
}

/// What the checks of `flow` ask about: where the account is, what it wears and who started it. Read only for a flow with such a
/// check.
pub(super) fn around(s: &Snapshot, account: &str, flow: &Flow, people: &[Person]) -> Around {
    if !flow.checks().any(|c| matches!(c, flows::Check::More(_))) {
        return Around::default();
    }
    let world = &s.vrchat.world;
    let place = super::social::own_instance(s);
    let room = automations::room_of(world, s.vrchat.running, account);
    let l = &s.launcher;
    let followed = l.kept.is_none() && l.behind.is_none();
    let them = |p: &Person| {
        let friend = l.friend(&p.id);
        let with_me = match (&room, &place) {
            (Ok(room), _) => Some(room.people.iter().any(|r| r.id == p.id)),
            // In no instance: with nobody.
            (Err(_), None) => Some(false),
            _ => None,
        };
        They { groups: l.member(&p.id).map(|f| f.favourite_groups.clone()), status: friend.map(|f| if f.presence == Presence::Offline { Dot::Offline } else { f.status }), text: friend.map(|f| f.status_text.clone()).unwrap_or_default(), with_me }
    };
    Around {
        world: place.as_ref().and(world.world_id.clone()).map(|id| Person { id, name: world.world_name.clone().unwrap_or_default() }),
        access: place.as_ref().and(world.instance.as_deref()).map(|i| orbiters_core::launcher_feed::access(i).0),
        avatar: worn(s),
        them: followed.then(|| people.iter().map(|p| (p.id.clone(), them(p))).collect::<HashMap<_, _>>()),
        switches: s.automations.switches.iter().cloned().collect(),
        osc: HashMap::new(),
        felt: HashMap::new(),
        my_text: l.me.as_ref().filter(|me| followed && me.id == account).map(|me| me.status_text.clone()),
    }
}

/// A parameter's value in thousandths; none: it is no number.
pub(super) fn thousandths(value: &OscValue) -> Option<i64> {
    match value {
        OscValue::Bool(on) => Some(i64::from(*on) * flows::ONE),
        OscValue::Int(n) => Some(i64::from(*n) * flows::ONE),
        OscValue::Float(f) if f.is_finite() => Some((f64::from(*f) * flows::ONE as f64).round() as i64),
        _ => None,
    }
}

/// `to` (thousandths) as the kind of value `known` is; none: the avatar has no such parameter.
fn as_it_is(known: Option<&OscValue>, to: i64) -> Option<rosc::OscType> {
    match known? {
        OscValue::Bool(_) => Some(rosc::OscType::Bool(to != 0)),
        OscValue::Int(_) => Some(rosc::OscType::Int((to / flows::ONE).clamp(0, 255) as i32)),
        OscValue::Float(_) => Some(rosc::OscType::Float((to as f32 / flows::ONE as f32).clamp(-1.0, 1.0))),
        _ => None,
    }
}

/// The avatar the account wears in the game on this computer: its id, and its name when the log gave one.
fn worn(s: &Snapshot) -> Option<Person> {
    let w = &s.vrchat.world;
    let id = w.local_avatar_id.clone().filter(|id| s.vrchat.running && !id.is_empty())?;
    Some(Person { id, name: w.avatar_name.clone().unwrap_or_default() })
}

/// What the blanks of a text are filled with: the world is the invite's, or where the friend went, else the account's own.
pub(super) fn facts(s: &Snapshot, run: &Run, now: i64) -> Facts {
    let own = || super::social::own_instance(s).and(s.vrchat.world.world_name.clone()).unwrap_or_default();
    let world = match (&run.cause, run.people.as_slice()) {
        (Cause::Invited { world, .. }, _) => world.clone(),
        (Cause::Friend { .. }, [one]) => match s.launcher.friend(&one.id).map(|f| &f.whereabouts) {
            Some(Whereabouts::World(place)) => place.world_name.clone(),
            _ => String::new(),
        },
        _ => own(),
    };
    let place = super::social::own_instance(s);
    let room = place.as_ref().and_then(|_| automations::room_of(&s.vrchat.world, s.vrchat.running, plays(s)).ok());
    let people = if place.is_none() { Some(0) } else { room.as_ref().map(|r| r.people.len()) };
    let mut friends: Vec<Person> = room.map(|r| r.people.into_iter().filter(|p| known(s, &p.id).is_some()).collect()).unwrap_or_default();
    friends.sort_by(|a, b| a.name.cmp(&b.name));
    let access = s.vrchat.world.instance.as_deref().filter(|_| place.is_some());
    let who = run.people.first().and_then(|p| s.launcher.friend(&p.id));
    Facts {
        time: crate::words::local_clock(now.max(0) as u64),
        world,
        people,
        avatar: worn(s).map(|a| a.name).unwrap_or_default(),
        access: access.map(|i| flows::access_name(orbiters_core::launcher_feed::access(i).0).to_string()).unwrap_or_default(),
        friends: flows::all_of(&friends),
        status: who.map(|f| automations::status_name(if f.presence == Presence::Offline { Dot::Offline } else { f.status }).to_string()).unwrap_or_default(),
        text: who.map(|f| f.status_text.clone()).unwrap_or_default(),
    }
}

/// "Invite Kira here?"
pub fn asks(people: &[Person]) -> String {
    let some = &people[..people.len().min(flows::INVITE_MOST)];
    tr!("Invite {names} here?", names = flows::all_of(some))
}

/// What is asked before `steps` are done with `people`, and the word that says yes.
pub fn question(steps: &[&Step], people: &[Person]) -> (String, &'static str) {
    // Whom an invite goes to is said first: a small card has room for that whatever follows.
    let (invites, others): (Vec<&Step>, Vec<&Step>) = steps.iter().partition(|s| matches!(s, Step::Invite | Step::Bring { .. } | Step::AskInvite { .. } | Step::Answer { .. }));
    let mut out: Vec<(String, &'static str)> = Vec::new();
    for step in invites.into_iter().chain(others) {
        out.push(match step {
            Step::Update { commission, .. } => (tr!("Post the update on {commission}?", commission = commission.name), tr_ctx("flow", "Post")),
            Step::AskInvite { to, text } => {
                let names = to.as_ref().map_or_else(|| flows::all_of(&people[..people.len().min(flows::INVITE_MOST)]), |p| p.name.clone());
                let says = if text.trim().is_empty() { tr!("Ask {name} for an invite?", name = names) } else { tr!("Ask {name} for an invite, saying “{text}”?", name = names, text = text.trim()) };
                (says, tr_ctx("flow", "Ask"))
            }
            Step::Answer { text } => (tr!("Answer {name} “{text}”?", name = flows::all_of(people), text = text.trim()), tr_ctx("flow", "Send")),
            Step::Bring { people } => (asks(people), tr_ctx("flow", "Invite")),
            Step::Discord { hook, text, card } => {
                // Where it goes comes first: a long text is what a small card may cut.
                let says = match (text.trim(), card) {
                    ("", _) => tr!("Post where you are to {channel} on Discord?", channel = hook.name),
                    (text, false) => tr!("Post to {channel} on Discord: “{text}”?", text = text, channel = hook.name),
                    (text, true) => tr!("Post to {channel} on Discord, with where you are: “{text}”?", text = text, channel = hook.name),
                };
                (says, tr_ctx("flow", "Post"))
            }
            Step::Close => (tr("Close VRChat?").into(), tr_ctx("flow", "Close")),
            _ => (asks(people), tr_ctx("flow", "Invite")),
        });
    }
    out.dedup();
    let yes = match out.as_slice() { [one] => one.1, _ => tr_ctx("flow", "Yes") };
    (out.into_iter().map(|q| q.0).collect::<Vec<_>>().join(" "), yes)
}

/// A flow's name, or its sentence.
pub fn title(flow: &Flow) -> String {
    if flow.name.trim().is_empty() { flows::plain(&flow.sentence()) } else { flow.name.trim().to_string() }
}

/// How a run went, in a line.
pub fn went_says(went: &Went) -> String {
    match went {
        Went::Done => tr("Ran").into(),
        Went::Otherwise { why } => tr!("Did what it does otherwise: {why}", why = why.says()),
        Went::NotRun { why } => tr!("Did not run: {why}", why = why.says()),
        Went::Failed { step: 0 | flows::STEPS_MOST | walk::ALL_MOST, text } => tr!("Did not work: {why}", why = text),
        Went::Failed { text, .. } => tr!("Stopped halfway: {why}", why = text),
        Went::Missed { due } => tr!("Skipped {time}: this computer was asleep or its clock was changed", time = crate::words::local_time_unix((*due).max(0) as u64)),
        Went::Refused => tr("You said no").into(),
        Went::Unanswered => tr("You did not answer in time").into(),
        Went::TimeUp { minutes, why: None } => tr!("Stopped repeating after {time}", time = flows::lasts(u32::from(*minutes) * 60)),
        Went::TimeUp { minutes, why: Some(why) } => tr!("Stopped repeating after {time}: {why}", time = flows::lasts(u32::from(*minutes) * 60), why = why.says()),
        Went::Stopped { closed: false } => tr("You stopped it").into(),
        Went::Stopped { closed: true } => tr("Stopped: Orbiters - N4N0 closed while it repeated").into(),
    }
}

#[cfg(test)]
#[path = "flows_tests.rs"]
pub(in crate::controller) mod tests;
#[cfg(test)]
#[path = "flows_moves_tests.rs"]
mod moves_tests;
#[cfg(test)]
#[path = "flows_loop_tests.rs"]
mod loop_tests;
