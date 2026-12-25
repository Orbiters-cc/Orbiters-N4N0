//! The Automation page's flows, run by the tray service (batch 1237; the model and its judging: `orbiters_n4n0_core::flows`).
//!
//! Where nothing runs: with no flow on, a publish of the friends list looks at an empty list and that is all; no thread, no
//! timer, nothing kept of the friends. With one on that a friend starts, the same publish compares the list with what was kept
//! of it; so with who is in the instance, the place and the account's own status, each only while a flow starts by it. With one
//! on that the clock starts, one task of the service's scheduler sleeps until its moment; a sleep of the computer or a clock set
//! meanwhile is noticed by the friends list's own look ([`Controller::flows_clock`]).
//!
//! Runs go one after the other, in the order they started, on that one task: a flow's steps from the top, and the rest left
//! when one fails. An invite that asks first is parked with what follows it until the yes, a no, or [`flows::ASK_S`].
//!
//! The auto-accept rules (`controller/automations.rs`) and the friend alerts (`controller/friend_watch.rs`) run as they always did.

use super::automations::{here, rule_answers, signed_in, HISTORY_SHOWN};
use super::notify_sounds::Cue;
use super::{unix_ms, Controller, NoticeKind, Shared};
use crate::automations_view::{Ask, Old, Tried};
use crate::controller::friend_watch::{Alert, ALERT_MS};
use crate::state::Snapshot;
use orbiters_core::automation_store as store;
use orbiters_core::launcher::{Action, InviteKind, Notice, Presence, ProfileEdit, Saving, Status as Dot, Whereabouts};
use orbiters_core::locks::*;
use orbiters_core::log_warn;
use orbiters_i18n::tr;
use orbiters_n4n0_core::automations::{self, Person, SetBy, Verdict, FRESH_S, WAIT_UNKNOWN_S};
use orbiters_n4n0_core::flows::{self, Admit, Around, Cause, Engine, Facts, Flow, Last, Moment, Ran, Run, Sound, Spot, Step, They, Went, Who};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

const TASK: &str = "flows"; // i18n: not shown (a task's name)
/// A run whose checks cannot be known yet (the game's log catching up after a join) is looked at again this often.
const AGAIN: Duration = Duration::from_secs(5);
/// How long the headset's band asks; the page asks as long as the question stands ([`flows::ASK_S`]).
const ASK_BAND_MS: u64 = 30_000;

/// A run that waits for a yes: its steps from `from` are still to come.
struct Parked {
    ask: u64,
    run: Run,
    from: usize,
}

/// The last thing told, for friends who come right after each other.
struct Told {
    flow: u64,
    step: usize,
    alert: u64,
    at: i64,
    people: Vec<Person>,
    carded: bool,
}

#[derive(Default)]
pub(super) struct Runtime {
    engine: Engine,
    /// Invites and invite requests looked at in this run of the service.
    requests: HashSet<String>,
    /// The flow deleted last, for Undo: its number, its row as it was written, whose it is.
    gone: Option<(u64, String, String)>,
    queue: VecDeque<Run>,
    /// Runs whose checks cannot be known yet.
    waiting: Vec<Run>,
    parked: Vec<Parked>,
    tries: Vec<(Flow, u64)>,
    answers: Vec<(u64, bool)>,
    told: Option<Told>,
    asked: u64,
    runs: u64,
    /// The moment the scheduler's task sleeps to was reckoned with these: both clocks and the offset from UTC.
    reckoned: Option<(Instant, i64, i64)>,
}

impl Runtime {
    /// Another account signed in, or none: nothing of the one before waits any more.
    fn of_account(&mut self, account: Option<&str>) {
        if self.engine.account(account) {
            (self.queue, self.waiting, self.parked, self.answers) = Default::default();
            (self.told, self.gone) = (None, None);
        }
    }
}

fn now_s() -> i64 {
    (unix_ms() / 1000) as i64
}

fn offset(at: i64) -> i64 {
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

    fn flows_wake(&self) {
        self.scheduler.wake(TASK);
    }

    /// The account's flows, those of a newer version and what was done, read from its store (open already).
    pub(super) fn flows_read(&self) -> (Vec<Flow>, Vec<(u64, String)>, Vec<Ran>) {
        let rt = self.automations.locked();
        let Some(conn) = rt.conn.as_ref() else { return Default::default() };
        let rows = store::flows(conn).unwrap_or_else(|e| {
            log_warn!("flows: could not be read ({e})", e = e); // i18n: not shown (the log)
            Vec::new()
        });
        let (known, newer) = flows::read(&rows);
        let ran = store::recent_flows(conn, HISTORY_SHOWN).unwrap_or_default().iter().filter_map(|j| serde_json::from_str(j).ok()).collect();
        (known, newer, ran)
    }

    /// The friends list, the invite requests or the account's place were published changed: what they start is queued.
    pub(super) fn flows_observe(&self, s: &Snapshot) {
        let account = signed_in(s);
        let view = self.view();
        // Another account's flows are never run on this list: they are read with it (automations_load), just before.
        let st = Some(&view.automations).filter(|st| st.account.as_deref() == account);
        let any = st.is_some_and(|st| st.flows.iter().any(|f| f.on));
        let now = now_s();
        let mut started = false;
        {
            let mut rt = self.flows.locked();
            rt.of_account(account);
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
            if st.flows.iter().any(|f| f.on && matches!(f.start, flows::Start::World | flows::Start::Someone { .. })) || rt.engine.follows_room() {
                // The game's log says this one, whether the friends list is followed or not.
                let room = account.and_then(|a| Some((super::social::own_instance(s)?, automations::room_of(&s.vrchat.world, s.vrchat.running, a).ok()?)));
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
                let favourite = launcher.friend(&req.from_id).is_some_and(|f| !f.favourite_groups.is_empty());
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
        let s = self.view();
        let account = signed_in(&s).map(str::to_string);
        let flows = s.automations.flows.clone();
        let now = now_s();
        let (tries, answers, missed, expired);
        {
            let mut rt = self.flows.locked();
            rt.of_account(account.as_deref());
            let (runs, late) = rt.engine.clock(&flows, now, &offset);
            rt.queue.extend(runs);
            let runs = rt.engine.left(&flows, &|id| known(&s, id), now);
            rt.queue.extend(runs);
            missed = late;
            tries = std::mem::take(&mut rt.tries);
            answers = std::mem::take(&mut rt.answers);
            let again = std::mem::take(&mut rt.waiting);
            rt.queue.extend(again);
            expired = rt.parked.iter().filter(|p| now >= p.run.at + flows::ASK_S).map(|p| p.ask).collect::<Vec<_>>();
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
        for (flow, token) in tries {
            self.flows_tried(&flow, token);
        }
        loop {
            let Some(run) = self.flows.locked().queue.pop_front() else { break };
            self.flows_run(run);
        }
        let now_ms = unix_ms() as i64;
        let flows = self.view().automations.flows.clone();
        let mut rt = self.flows.locked();
        let clock = rt.engine.next(&flows, now_ms / 1000, &offset);
        rt.reckoned = clock.map(|_| (Instant::now(), now_ms / 1000, offset(now_ms / 1000)));
        let until = |at: i64| Duration::from_millis((at * 1000 - now_ms).max(20) as u64);
        let ask = rt.parked.iter().map(|p| p.run.at + flows::ASK_S).min().into_iter().chain(rt.engine.next_left()).min();
        let again = (!rt.waiting.is_empty()).then_some(AGAIN);
        clock.into_iter().chain(ask).map(until).chain(again).min()
    }

    /// Runs `run`: judged now, counted, then its steps.
    fn flows_run(self: &Shared, mut run: Run) {
        let s = self.view();
        let Some(account) = signed_in(&s).map(str::to_string) else { return };
        let now = now_s();
        let Some(flow) = s.automations.flows.iter().find(|f| f.id == run.flow && f.account == account && f.live(now)).cloned() else { return };
        let moment = Moment::new(here(&s, &account, now), s.vrchat.running, around(&s, &account, &flow, &run.people), &offset);
        drop(s);
        let (verdict, people) = flow.judge(&run.people, &moment);
        match verdict {
            // Those of them its checks hold for.
            Verdict::Act => run.people = people,
            Verdict::No(why) => {
                if run.said_when_idle() {
                    self.flows_went(&account, &run, Went::NotRun { why });
                }
                return;
            }
            Verdict::Unknown(why) => {
                if now - run.at < WAIT_UNKNOWN_S {
                    self.flows.locked().waiting.push(run);
                } else {
                    self.flows_went(&account, &run, Went::NotRun { why });
                }
                return;
            }
        }
        if self.flows.locked().engine.resting(&flow, now) {
            return;
        }
        let admitted = self.flows.locked().engine.admit(&run);
        if admitted == Admit::Stop {
            self.flows_change(&account, flow.id, |f| (f.on, f.stopped) = (false, true));
            self.notify(NoticeKind::Warning, tr!("“{name}” ran more than 30 times in a minute and was turned off.", name = title(&flow)));
            return;
        }
        self.flows_steps(&account, &flow, run, 0);
    }

    /// The steps of `flow` from the one numbered `from`, for `run`; the first that fails ends it.
    fn flows_steps(self: &Shared, account: &str, flow: &Flow, run: Run, from: usize) {
        for (i, step) in flow.steps.iter().enumerate().skip(from) {
            let done = match step {
                Step::Tell { text } => {
                    self.flows_tell(flow, i, &run, text);
                    Ok(())
                }
                // One told before it plays it ([`Self::flows_tell`]).
                Step::Sound { .. } if flow.steps[..i].iter().any(|s| matches!(s, Step::Tell { .. })) => Ok(()),
                Step::Sound { sound } => {
                    self.notify_sound_alone(cue(*sound));
                    Ok(())
                }
                Step::Status { status } => {
                    self.flows.locked().engine.sets_status(&run, *status, now_s());
                    self.flows_status(account, *status)
                }
                Step::Invite if flow.asks(step) => return self.flows_ask(run, i),
                Step::Invite => self.flows_invite(account, &run),
            };
            if let Err(text) = done {
                self.flows_went(&account, &run, Went::Failed { step: i, text });
                return;
            }
        }
        self.flows_went(&account, &run, Went::Done);
    }

    /// The headset's band (when the overlay runs) and one notification on the desktop, with the flow's sound. Friends who come
    /// within [`flows::TOGETHER_S`] of each other are one message, that grows.
    fn flows_tell(&self, flow: &Flow, step: usize, run: &Run, text: &str) {
        let now = now_s();
        let before = self.flows.locked().told.take().filter(|t| t.flow == flow.id && t.step == step && !run.people.is_empty() && now - t.at <= flows::TOGETHER_S);
        let people = before.as_ref().map_or_else(|| run.people.clone(), |t| together(&t.people, &run.people));
        let words = Flow::told(text, &Run { people: people.clone(), ..run.clone() }, &facts(&self.view(), run, now));
        let alert = self.flows_band(&words, before.as_ref().map(|t| t.alert), None, ALERT_MS);
        let own = flow.steps[step..].iter().find_map(|s| match s { Step::Sound { sound } => Some(cue(*sound)), _ => None });
        let carded = self.flows_desktop(&words, own.unwrap_or(Cue::Other), before.map(|t| t.carded));
        self.flows.locked().told = Some(Told { flow: flow.id, step, alert, at: now, people, carded });
    }

    /// `words` on the headset's band, in place of what `instead` still shows there. The band's number.
    fn flows_band(&self, words: &str, instead: Option<u64>, ask: Option<u64>, for_ms: u64) -> u64 {
        let now = unix_ms();
        self.update(|s| {
            let up = s.friend_watch.alert.as_ref().filter(|a| Some(a.id) == instead && a.up(now)).map(|a| a.id);
            let mut rt = self.friend_watch.locked();
            let id = up.unwrap_or_else(|| {
                rt.alerts += 1;
                rt.held = None;
                rt.alerts
            });
            s.friend_watch.alert = Some(Alert { id, friend: String::new(), text: words.to_string(), until_ms: now + for_ms, for_ms, flow: true, ask });
            id
        })
    }

    /// `words` on the desktop: N4N0's card with its sound, else the system's own notification (which waits by its own rules),
    /// else the window's. `again`: it adds to one shown a moment ago, on a card (true) or not: no second one, no second sound.
    fn flows_desktop(&self, words: &str, cue: Cue, again: Option<bool>) -> bool {
        use crate::desktop_notify::{self, DesktopNotice, NotifyKind};
        let card = || DesktopNotice::new(cue, NotifyKind::FriendAlert, words, tr(super::friend_watch::FROM_FLOW), super::assistant::AUTOMATION);
        match again {
            Some(true) => {
                desktop_notify::push(card());
                return true;
            }
            Some(false) => return false,
            None => {}
        }
        // On a Mac the card is no more than a sound: its notification is the system's.
        if self.notify_sound_with(cue, None, card()) && cfg!(windows) {
            return true;
        }
        let shown = crate::system_notice::here() && crate::system_notice::show(words, tr(super::friend_watch::FROM_FLOW)).map_err(|e| log_warn!("flows: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
        if !shown {
            self.notify(NoticeKind::Info, words.to_string());
        }
        false
    }

    /// The account's status set, unless it is so already; VRChat's own words when it would not.
    fn flows_status(self: &Shared, account: &str, status: Dot) -> Result<(), String> {
        let s = self.view();
        if s.launcher.me.as_ref().is_some_and(|me| me.id == account && me.status == status) {
            return Ok(());
        }
        // The app's own pace of changes to a profile: a few seconds after another one, waited out.
        let wait = s.launcher.mine.as_ref().and_then(|m| m.next_change_at).map_or(0, |at| (at - now_s()).clamp(0, 6));
        let answered = s.launcher.mine.as_ref().map_or(0, |m| m.answered);
        drop(s);
        self.flows_may_ask()?;
        if wait > 0 {
            std::thread::sleep(Duration::from_secs(wait as u64));
        }
        let _ = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::EditProfile(ProfileEdit::Status(status))) });
        let s = self.view();
        match s.launcher.mine.as_ref().filter(|m| m.answered != answered).and_then(|m| m.saving.as_ref()) {
            Some(Saving::Saved(_)) => Ok(()),
            Some(Saving::Failed(_, text)) => Err(text.clone()),
            _ => Err(tr("VRChat did not take the change. Try again in a moment.").into()),
        }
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
            self.flows_may_ask()?;
            let sent = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Invite { to: person.id.clone(), message: None }) });
            match sent {
                Some(Notice::Sent { .. }) => {}
                Some(Notice::Failed { text, .. } | Notice::Error(text)) => return Err(text),
                _ => return Err(tr("VRChat did not take the invite").into()),
            }
        }
        if let Some(id) = request {
            let _ = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Dismiss { id }) });
        }
        Ok(())
    }

    fn flows_may_ask(&self) -> Result<(), String> {
        if self.flows.locked().engine.may_ask_vrchat(now_s()) {
            return Ok(());
        }
        Err(tr("Your flows asked VRChat 20 things in 10 minutes: this one was left out").into())
    }

    /// The invite of `run` (its step `at`) waits for a yes: asked on the band, on the desktop and on the page.
    fn flows_ask(&self, mut run: Run, at: usize) {
        run.at = now_s();
        let (people, until, flow) = (run.people.clone(), run.at + flows::ASK_S, run.flow);
        let ask = {
            let mut rt = self.flows.locked();
            // The same people asked about by the same flow: one question.
            if rt.parked.iter().any(|p| p.run.flow == flow && flows::same_people(&p.run.people, &people)) {
                return;
            }
            rt.asked += 1;
            let ask = rt.asked;
            rt.parked.push(Parked { ask, run, from: at });
            rt.told = None;
            ask
        };
        let words = asks(&people);
        self.update(|s| s.automations.asks.push(Ask { id: ask, flow, people, until }));
        self.flows_band(&words, None, Some(ask), ASK_BAND_MS);
        self.flows_desktop(&words, Cue::Other, None);
    }

    /// A press on Invite or No, on the band or the page.
    pub(super) fn flows_answer(&self, ask: u64, yes: bool) {
        self.flows.locked().answers.push((ask, yes));
        // Gone from both at once: the task does the rest.
        self.update(|s| {
            s.automations.asks.retain(|a| a.id != ask);
            s.friend_watch.alert.take_if(|a| a.ask == Some(ask));
        });
        self.flows_wake();
    }

    /// The answer to `ask` (`None`: none came): yes invites, where the account is now, and goes on with what follows.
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
        let Some(account) = signed_in(&s).map(str::to_string) else { return };
        let went = match answer {
            None => Went::Unanswered,
            Some(false) => Went::Refused,
            Some(true) => {
                let Some(flow) = s.automations.flows.iter().find(|f| f.id == p.run.flow && f.account == account).cloned() else { return };
                match self.flows_invite(&account, &p.run) {
                    Ok(()) => return self.flows_steps(&account, &flow, p.run, p.from + 1),
                    Err(text) => Went::Failed { step: p.from, text },
                }
            }
        };
        self.flows_went(&account, &p.run, went);
    }

    /// How `run` went, written down and shown on its flow; one that runs once is then off.
    fn flows_went(&self, account: &str, run: &Run, went: Went) {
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
        if let Some(conn) = self.automations.locked().conn.as_ref() {
            if let Err(e) = store::log_flow(conn, &ran.key, at, ran.flow, &serde_json::to_string(&ran).unwrap_or_default()) {
                log_warn!("flows: a run was not written ({e})", e = e); // i18n: not shown (the log)
            }
        }
        self.flows_change(account, run.flow, |f| {
            if went == Went::Done {
                f.ran = f.ran.saturating_add(1);
                f.on &= !f.once;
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
        f(&mut flow);
        self.flows_put(flow)
    }

    /// Kept and shown, with `flow_writes` held: into its own account's store, or not at all.
    fn flows_put(&self, mut flow: Flow) -> bool {
        // What an older version of the app can still run stays so.
        flow.kind = flow.needs();
        let json = serde_json::to_string(&flow).unwrap_or_default();
        let rt = self.automations.locked();
        let conn = rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(flow.account.as_str()));
        let kept = conn.is_some_and(|c| store::put_flow(c, flow.id, &json).map_err(|e| log_warn!("flows: not saved ({e})", e = e)).is_ok()); // i18n: not shown (the log)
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
        kept
    }

    fn not_saved() -> String {
        tr("Your automations could not be saved on this computer.").into()
    }

    /// The page's Save or Turn on: a new flow, or one edited; what it takes the place of is removed once it is kept.
    pub(super) fn flows_save(&self, mut flow: Flow, instead_of: Option<Old>, by: SetBy) -> Result<u64, String> {
        let one = self.flow_writes.locked();
        let s = self.view();
        let account = signed_in(&s).ok_or_else(|| tr("Sign in to VRChat in Settings first").to_string())?.to_string();
        let st = &s.automations;
        let now = now_s();
        flow.account = account;
        flow.stopped = false;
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
        flow.valid().map_err(str::to_string)?;
        let id = flow.id;
        if !self.flows_put(flow) {
            return Err(Self::not_saved());
        }
        drop(one);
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

    /// A number no flow has or had, as far as what they did is still shown.
    fn flows_number(&self, st: &crate::automations_view::Status) -> u64 {
        let gone = self.flows.locked().gone.as_ref().map(|g| g.0);
        st.flows.iter().map(|f| f.id).chain(st.newer.iter().map(|n| n.0)).chain(st.ran.iter().map(|r| r.flow)).chain(gone).max().unwrap_or(0) + 1
    }

    /// A press on Run: it runs next, if its checks hold.
    pub(super) fn flows_press(&self, id: u64) -> Result<(), String> {
        if !self.view().automations.flows.iter().any(|f| f.id == id && f.start == flows::Start::Press) {
            return Err(tr("That automation is gone").into());
        }
        self.flows.locked().queue.push_back(Run::new(id, now_s(), Vec::new(), Cause::Press));
        self.flows_wake();
        Ok(())
    }

    /// Undo: the flow deleted last is back as it was written, one of a newer version of the app too.
    pub(super) fn flows_back(&self, id: u64) -> Result<(), String> {
        let one = self.flow_writes.locked();
        let account = self.view().automations.account.clone().unwrap_or_default();
        let gone = self.flows.locked().gone.take_if(|g| g.0 == id && g.2 == account);
        let (id, json, _) = gone.ok_or_else(|| tr("That automation is gone").to_string())?;
        let kept = {
            let rt = self.automations.locked();
            rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(account.as_str())).is_some_and(|c| store::put_flow(c, id, &json).is_ok())
        };
        if !kept {
            self.flows.locked().gone = Some((id, json, account));
            return Err(Self::not_saved());
        }
        let (known, newer) = flows::read(&[(id, json)]);
        self.update(|s| {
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
        let removed = {
            let rt = self.automations.locked();
            rt.conn.as_ref().and_then(|c| {
                let row = store::flows(c).ok()?.into_iter().find(|(i, _)| *i == id).map(|(_, json)| json);
                store::remove_flow(c, id).ok()?;
                Some((row, rt.account.clone().unwrap_or_default()))
            })
        };
        let Some((row, account)) = removed else { return Err(Self::not_saved()) };
        self.flows.locked().gone = row.map(|json| (id, json, account));
        self.update(|s| {
            s.automations.flows.retain(|f| f.id != id);
            s.automations.newer.retain(|f| f.0 != id);
        });
        drop(one);
        self.flows_changed();
        Ok(())
    }

    /// The list of flows changed: the friends as they are now are what the next change is measured from, a question of a flow that is
    /// off or gone goes, and the next moment is reckoned again.
    fn flows_changed(&self) {
        let s = self.view();
        let off: Vec<u64> = {
            let mut rt = self.flows.locked();
            let on = |id: u64| s.automations.flows.iter().any(|f| f.id == id && f.on);
            let off = rt.parked.iter().filter(|p| !on(p.run.flow)).map(|p| p.ask).collect();
            rt.parked.retain(|p| on(p.run.flow));
            off
        };
        if !off.is_empty() {
            self.update(|s| {
                s.automations.asks.retain(|a| !off.contains(&a.id));
                s.friend_watch.alert.take_if(|a| a.ask.is_some_and(|ask| off.contains(&ask)));
            });
        }
        self.flows_observe(&s);
        self.flows_wake();
    }

    pub(super) fn flows_try(&self, flow: Flow, token: u64) {
        self.flows.locked().tries.push((flow, token));
        self.flows_wake();
    }

    /// Try it now: what only the person notices is done, with a friend the flow names (or one of theirs) standing in; what others
    /// would see is not. Nothing is counted or written down.
    fn flows_tried(&self, flow: &Flow, token: u64) {
        let s = self.view();
        let Some(account) = signed_in(&s).map(str::to_string) else { return };
        let now = now_s();
        let friends = || s.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id) && !orbiters_core::service_accounts::is_service(&f.id));
        let with = flow.start.who().map(|who| match who {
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
            flows::Start::World => Cause::World,
            flows::Start::MyStatus { to } => Cause::Status { status: to.or(s.launcher.me.as_ref().map(|me| me.status)).unwrap_or(Dot::Active) },
            flows::Start::Press => Cause::Press,
            flows::Start::At { .. } | flows::Start::Every { .. } => Cause::Time { due: now },
        };
        let people: Vec<Person> = with.iter().cloned().collect();
        let would_not = match flow.judge(&people, &Moment::new(here(&s, &account, now), s.vrchat.running, around(&s, &account, flow, &people), &offset)).0 {
            Verdict::Act => None,
            Verdict::No(why) | Verdict::Unknown(why) => Some(why),
        };
        drop(s);
        let run = Run::new(0, now, people, cause);
        for (i, step) in flow.steps.iter().enumerate() {
            match step {
                Step::Tell { text } => {
                    self.flows.locked().told = None;
                    self.flows_tell(flow, i, &run, text);
                }
                Step::Sound { .. } if flow.steps[..i].iter().any(|s| matches!(s, Step::Tell { .. })) => {}
                Step::Sound { sound } => self.notify_sound_alone(cue(*sound)),
                Step::Status { .. } | Step::Invite => {}
            }
        }
        self.flows.locked().told = None;
        self.update(|s| s.automations.tried = Some(Tried { token, at: now, with, would_not }));
    }
}

/// Whether `id` is a friend of the account's, and then whether a favourite.
fn known(s: &Snapshot, id: &str) -> Option<bool> {
    s.launcher.friend(id).filter(|_| !orbiters_core::service_accounts::is_service(id)).map(|f| !f.favourite_groups.is_empty())
}

/// What the checks of `flow` ask about: where the account is, what it wears and who started it. Read only for a flow with such a
/// check.
fn around(s: &Snapshot, account: &str, flow: &Flow, people: &[Person]) -> Around {
    if !flow.only_if.iter().any(|c| matches!(c, flows::Check::More(_))) {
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
        They { groups: friend.map(|f| f.favourite_groups.clone()), status: friend.map(|f| if f.presence == Presence::Offline { Dot::Offline } else { f.status }), text: friend.map(|f| f.status_text.clone()).unwrap_or_default(), with_me }
    };
    Around {
        world: place.as_ref().and(world.world_id.clone()).map(|id| Person { id, name: world.world_name.clone().unwrap_or_default() }),
        access: place.as_ref().and(world.instance.as_deref()).map(|i| orbiters_core::launcher_feed::access(i).0),
        avatar: worn(s),
        them: followed.then(|| people.iter().map(|p| (p.id.clone(), them(p))).collect::<HashMap<_, _>>()),
    }
}

/// The avatar the account wears in the game on this computer: its id, and its name when the log gave one.
fn worn(s: &Snapshot) -> Option<Person> {
    let w = &s.vrchat.world;
    let id = w.local_avatar_id.clone().filter(|id| s.vrchat.running && !id.is_empty())?;
    Some(Person { id, name: w.avatar_name.clone().unwrap_or_default() })
}

/// What the blanks of a text are filled with: the world is the invite's, or where the friend went, else the account's own.
fn facts(s: &Snapshot, run: &Run, now: i64) -> Facts {
    let own = || super::social::own_instance(s).and(s.vrchat.world.world_name.clone()).unwrap_or_default();
    let world = match (&run.cause, run.people.as_slice()) {
        (Cause::Invited { world, .. }, _) => world.clone(),
        (Cause::Friend { .. }, [one]) => match s.launcher.friend(&one.id).map(|f| &f.whereabouts) {
            Some(Whereabouts::World(place)) => place.world_name.clone(),
            _ => String::new(),
        },
        _ => own(),
    };
    let people = signed_in(s).and_then(|a| match (super::social::own_instance(s), automations::room_of(&s.vrchat.world, s.vrchat.running, a)) {
        (None, _) => Some(0),
        (_, room) => room.ok().map(|r| r.people.len()),
    });
    Facts { time: crate::words::local_clock(now.max(0) as u64), world, people }
}

/// "Invite Kira here?"
pub fn asks(people: &[Person]) -> String {
    let some = &people[..people.len().min(flows::INVITE_MOST)];
    tr!("Invite {names} here?", names = flows::all_of(some))
}

/// A flow's name, or its sentence.
pub fn title(flow: &Flow) -> String {
    if flow.name.trim().is_empty() { flows::plain(&flow.sentence()) } else { flow.name.trim().to_string() }
}

/// How a run went, in a line.
pub fn went_says(went: &Went) -> String {
    match went {
        Went::Done => tr("Ran").into(),
        Went::NotRun { why } => tr!("Did not run: {why}", why = why.says()),
        Went::Failed { step: 0, text } => tr!("Did not work: {why}", why = text),
        Went::Failed { text, .. } => tr!("Stopped halfway: {why}", why = text),
        Went::Missed { due } => tr!("Skipped {time}: this computer was asleep or its clock was changed", time = crate::words::local_time_unix((*due).max(0) as u64)),
        Went::Refused => tr("You said no").into(),
        Went::Unanswered => tr("You did not answer in 2 minutes").into(),
    }
}

#[cfg(test)]
#[path = "flows_tests.rs"]
mod tests;
