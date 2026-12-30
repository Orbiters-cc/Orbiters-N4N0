//! Lining two tracking systems up, from the poses the driver reports to where the second system goes: the steps a person sees,
//! and keeping it right afterwards with a tracker that stays on the headset. Arithmetic only: no SteamVR, no clock of its own.

use crate::calibrate::{alike, angle, covered, done, exp, fit_late, fit_later, held_together, length, pairs, quat_mul, rotate, space_at, turn, Fit, Pair, Rigid, Seen};
use crate::shake::{self, Prior, Shake, Shook};
use std::collections::{HashMap, VecDeque};

#[cfg(feature = "install")]
pub mod kept;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Head,
    Hand,
    Tracker,
    /// A base station: it goes with its system and measures nothing.
    Fixed,
}

/// A device SteamVR knows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub index: u32,
    pub kind: Kind,
    /// SteamVR's name of its tracking system.
    pub system: String,
    pub serial: String,
}

/// The tracker that stays on the headset.
#[derive(Clone, Debug, PartialEq)]
pub struct OnHead {
    pub serial: String,
    /// Where the headset is on it.
    pub sits: Rigid,
    /// How late its system is on the headset's, in seconds.
    pub late: f64,
}

/// A line-up to keep: enough to use it again.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    /// The headset's system and the one moved.
    pub systems: [String; 2],
    pub space: Rigid,
    pub within: f64,
    pub on_head: Option<OnHead>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    GoOn,
    TurnMore,
    Slower,
    Tighter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Nothing asked, nothing lined up.
    Rest,
    /// Waiting for two devices, one of each system, that move as one.
    Looking,
    Measuring { done: f64, within: Option<f64>, advice: Advice },
    /// The other way: each tracker shaken with a controller in the same hand.
    Shaking(Shaking),
    Failed,
    /// `fresh`: measured in this session.
    Lined { within: f64, fresh: bool },
}

/// A line-up by shaking, so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shaking {
    /// The tracker in the hand now.
    pub held: Option<u32>,
    /// How much of its shake is done.
    pub done: f64,
    /// It slides in the hand.
    pub loose: bool,
    /// The trackers shaken, one bit a device index.
    pub taken: u64,
    /// What they make together: places in the room are right within this.
    pub within: Option<f64>,
    /// The same of the shake under way, as far as it is measured.
    pub so_far: Option<f64>,
    /// What became of the last shake.
    pub last: Option<Shaken>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shaken {
    Good,
    /// The line-up there was fits at least as well: it stays.
    WasRight,
    /// The two moved on each other.
    Loose,
    /// The tracking of one of them was lost on the way.
    Lost,
    /// Too little, or one way only.
    Little,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    /// No tracker is known to be on the headset yet, or it is not seen.
    Looking,
    /// No tracker is on the headset.
    NoneFixed,
    Steady { within: f64 },
    /// It moved on the headset: how it sits now is being measured.
    Slipped,
}

/// Alike enough to be one thing in the hand.
const TOGETHER: f64 = 0.85;
/// A line-up no worse than this is given.
const GOOD: f64 = 0.02;
/// Readings a second a fit is made from.
const RATE: f64 = 45.0;
const GIVE_UP: f64 = 60.0;
/// The movements are over before their ten seconds where the answer is sure: so much of the turning a fit needs, for this long at least, a
/// fit this close, and an answer that stayed within so many metres around the hand for so long while more went into it.
const SOON_TURNED: f64 = 0.7;
const SOON: f64 = 4.0;
const SOON_GOOD: f64 = 0.01;
const SOON_STAYED: (f64, f64) = (0.006, 1.4);
/// The movements begin anew after a leap this often at most: a tracker that leaps all the time is measured through it.
const LEAPS: u8 = 4;
/// Both systems know which way is down: a line-up that leans is a wrong one.
const LEAN: f64 = 0.17;
/// The most a followed space moves, so that it never shows.
const FOLLOW_M_S: f64 = 0.05;
const FOLLOW_RAD_S: f64 = 0.035;
/// The headset's own pose leaping by this between two readings while the tracker on it does not: it was recentred.
const LEAP: f64 = 0.1;
const SLIPPED_M: f64 = 0.025;
/// After a step in what the tracker says, this long at most until it is known whether the space shifted or the tracker slipped.
const TOLD_APART: f64 = 1.5;
/// The head turned this much tells the two apart.
const TOLD_BY_TURN: f64 = 0.35;
/// A slip found this long after a step was that step.
const STEP_WAS_SLIP: f64 = 30.0;
/// A tracker further than this from the headset is not fixed to it.
const ON_HEAD_M: f64 = 0.35;
/// Without a line-up yet, a headset turned this much in three seconds shows whether a tracker goes with it.
const TOLD_BY: f64 = 0.9;

/// A shake is found and measured from this much of it on, in seconds.
const SHAKE_FOUND: f64 = 1.3;
const SHAKE_LEAST: f64 = 1.1;
/// Less alike than [`TOGETHER`] is enough where no other two are nearly so: a streamed controller turns unevenly.
const SHAKE_LIKELY: f64 = 0.6;
const SHAKE_CLEARLY: f64 = 0.15;
/// Readings of a shake are kept this long, and it is given up this long after nothing came of it.
const SHAKE_KEPT: f64 = 14.0;
const SHAKE_MOST: f64 = 20.0;
/// Not seen, or moving by itself, for this long: the shake is over.
const SHAKE_LOST: f64 = 3.0;
const SHAKE_PARTED: f64 = 1.2;
/// A tracker further than this from the controller is in no hand with it.
const IN_HAND: f64 = 0.35;
/// The two move on each other by more than this, whatever the delay: no hand that holds them does. It lines nothing up, however long it
/// goes on: after this long it is said, so that they are held tighter.
const GIVES: (f64, f64) = (0.016, 0.14);
const GIVES_LONG: f64 = 8.0;
/// A shake cut short is asked for no less than one of this long.
const WHOLE: f64 = 4.0;
/// Two trackers that say the room lies this far apart, beyond what each leaves open: one of them is wrong.
const DISAGREE: f64 = 0.08;

/// How sure of the room a shake of so many seconds has to be (metres): good at first, then what the usual ways reach, then what a
/// streamed headset that struggles does. A further tracker makes it better, and shaking on for long does not.
fn enough(seconds: f64) -> f64 {
    let line = |from: (f64, f64), to: (f64, f64)| from.1 + (to.1 - from.1) * ((seconds - from.0) / (to.0 - from.0)).clamp(0.0, 1.0);
    if seconds < 4.0 { line((2.0, 0.014), (4.0, 0.022)) } else { line((4.0, 0.022), (9.0, 0.035)) }
}
/// How sure a line-up is that was just carried over a jump: radians, metres.
const AFTER_JUMP: (f64, f64) = (0.07, 0.08);

/// A line-up by shaking under way.
struct Shakes {
    /// One tracker is enough, and what was there before is nearly right.
    quick: bool,
    prior: Option<Rigid>,
    found: Option<Found>,
    since: f64,
    /// Nothing before this is looked at: it was said of already.
    from: f64,
    /// When something last happened.
    active: f64,
    system: Option<String>,
    taken: Vec<Shake>,
    /// What those taken make together.
    all: Option<Shook>,
    /// The shake under way as last measured, and from what.
    shook: Option<(Shake, Shook)>,
    /// Since when the two move each by itself.
    parted: Option<f64>,
    /// The line-up is another since it began.
    changed: bool,
    is: Shaking,
}

#[derive(Clone, Copy, Debug)]
struct Found {
    a: u32,
    b: u32,
    late: f64,
}

/// What the pair on the headset said of the space at a moment.
#[derive(Clone, Copy, Debug)]
struct Said {
    at: f64,
    space: Rigid,
    pair: Pair,
}

pub struct LineUp {
    tracks: HashMap<u32, VecDeque<Seen>>,
    step: Step,
    began: f64,
    looked: f64,
    found: Option<Found>,
    kept: Option<Kept>,
    /// What was kept before the last line-up.
    before: Option<Option<Kept>>,
    following: bool,
    follow: Follow,
    on_head: Option<Found>,
    follow_turn: Option<f64>,
    said: VecDeque<Said>,
    recentred: bool,
    slipping: f64,
    /// The last step in what the tracker says, and the space before it.
    stepped: Option<(f64, Rigid)>,
    /// The mount is measured from readings after this.
    from: f64,
    shakes: Option<Shakes>,
    /// The space before the last jump it was carried over.
    before_jump: Option<Rigid>,
    /// The space may lie anywhere: it moved while nothing was seen.
    adrift: bool,
    /// The shakes that ended, until they are asked for.
    reports: Vec<Report>,
    /// What the figure eights say so far, and how much of them is done.
    so_far: Option<(Rigid, f64)>,
    /// They are measured from here on: one of the two spaces was another before. And how often that was.
    clean: (f64, u8),
    /// What they said over the last moment.
    answers: VecDeque<(f64, Rigid)>,
}

/// Where the second system is thought to lie while that is being measured, for the eyes: nothing is moved by it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guess {
    /// From where it lay before to where the measure has it now, as far as that is sure: it comes nearer as it gets better, and is there
    /// when the line-up is taken.
    pub space: Rigid,
    /// The tracker in the hand, in its own system: what goes straight from the one to the other.
    pub about: [f64; 3],
    /// The controller and the tracker in one hand.
    pub held: Option<(u32, u32)>,
    /// How much of it is done, 0 to 1.
    pub done: f64,
}

/// How a shake went, for the log and to look into: nothing of whose devices they are.
#[derive(Clone, Debug)]
pub struct Report {
    pub end: Shaken,
    pub seconds: f64,
    pub shook: Option<Shook>,
    /// What the controller and the tracker said, each in its own system.
    pub hand: Vec<Seen>,
    pub tracker: Vec<Seen>,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} after {:.1} s, {} and {} readings", self.end, self.seconds, self.hand.len(), self.tracker.len())?; // i18n: not shown (the log)
        let Some(s) = &self.shook else { return f.write_str(", nothing measured") }; // i18n: not shown (the log)
        let mm = |m: f64| m * 1e3;
        write!(f, "; room {:.0} mm, halves {} mm apart; misses {:.0} mm slow, {:.0} mm fast; delay {:.1} ms, wandered {:.1} ms", mm(s.room), s.halves.map_or("?".into(), |h| format!("{:.0}", mm(h))), mm(s.slow), mm(s.fast), s.late * 1e3, s.wandered * 1e3)?; // i18n: not shown (the log)
        let Some(n) = s.noise.last() else { return Ok(()) };
        write!(f, "; noise {:.1} mm, {:.1} degrees, {:.1} ms; slid {:.0} mm, {:.0} degrees", mm(n.place), n.turn.to_degrees(), n.late * 1e3, mm(s.slid.0), s.slid.1.to_degrees()) // i18n: not shown (the log)
    }
}

impl Default for LineUp {
    fn default() -> Self {
        Self::new(None)
    }
}

impl LineUp {
    pub fn new(kept: Option<Kept>) -> Self {
        let kept = kept.filter(|k| k.space.finite());
        let step = kept.as_ref().map_or(Step::Rest, |k| Step::Lined { within: k.within, fresh: false });
        Self {
            tracks: HashMap::new(),
            step,
            began: 0.0,
            looked: f64::MIN,
            found: None,
            kept,
            before: None,
            following: false,
            follow: Follow::Looking,
            on_head: None,
            follow_turn: None,
            said: VecDeque::new(),
            recentred: false,
            slipping: 0.0,
            stepped: None,
            from: f64::MIN,
            shakes: None,
            before_jump: None,
            adrift: false,
            reports: Vec::new(),
            so_far: None,
            clean: (0.0, 0),
            answers: VecDeque::new(),
        }
    }

    /// Where the trackers are thought to be now, while something is measured; `about` is their own system's place then.
    pub fn guess(&self, devices: &[Device]) -> Option<Guess> {
        if !self.measuring() {
            return None;
        }
        let was = self.moves(devices).map_or(Rigid::IDENTITY, |(_, space)| space);
        let (found, from) = self.shakes.as_ref().map_or((self.found, self.began), |s| (s.found, s.since));
        // The first place of the one in the hand: the same all along, so that nothing sways with the hand.
        let place = |f: Found| self.tracks.get(&f.b).and_then(|t| t.get(t.partition_point(|s| s.at < from))).map(|s| s.pose.t);
        let (fit, done) = match &self.shakes {
            None => (self.so_far, self.so_far.map_or(0.0, |s| s.1)),
            Some(s) => {
                let part = |k: &Shook| match &s.all {
                    // Those shaken before say it as well: each as sure as it is.
                    Some(all) => all.room.powi(2) / (all.room.powi(2) + k.room.powi(2)),
                    None => s.is.done / 0.95,
                };
                let fit = s.shook.as_ref().filter(|(_, k)| s.found.is_some() && !leans(&k.space)).map(|(_, k)| (k.space, part(k)));
                (fit, if s.found.is_some() { s.is.done } else { 0.0 })
            }
        };
        let about = found.and_then(place).unwrap_or_default();
        let space = fit.filter(|_| found.is_some()).map_or(was, |(to, part)| was.toward_about(&to, about, part.clamp(0.0, 1.0)));
        Some(Guess { space, about, held: found.map(|f| (f.a, f.b)), done })
    }

    /// The shakes that ended since this was last asked.
    pub fn reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    pub fn step(&self) -> Step {
        self.step
    }
    pub fn follow(&self) -> Option<Follow> {
        self.following.then_some(self.follow)
    }
    pub fn kept(&self) -> Option<&Kept> {
        self.kept.as_ref()
    }
    pub fn can_undo(&self) -> bool {
        self.before.is_some() || self.kept.is_some()
    }
    /// The driver's poses are needed: only then is it asked for them.
    pub fn needs_poses(&self) -> bool {
        self.measuring() || self.following
    }
    /// Something is being measured now.
    pub fn measures(&self) -> bool {
        self.measuring()
    }
    /// The shake under way is the quick one.
    pub fn quick(&self) -> bool {
        self.shakes.as_ref().is_some_and(|s| s.quick)
    }
    fn measuring(&self) -> bool {
        matches!(self.step, Step::Looking | Step::Measuring { .. } | Step::Shaking(_))
    }

    pub fn start(&mut self, now: f64) {
        self.tracks.clear();
        self.found = None;
        self.began = now;
        self.looked = now;
        self.shakes = None;
        self.clean = (now, 0);
        self.forget_answers();
        self.step = Step::Looking;
    }

    fn forget_answers(&mut self) {
        self.so_far = None;
        self.answers.clear();
    }

    /// The other way: each tracker is taken in the hand that holds a controller and shaken. `quick`: one of them, to mend what a
    /// jump left.
    pub fn start_shakes(&mut self, now: f64, quick: bool) {
        self.tracks.clear();
        self.found = None;
        let prior = self.kept.as_ref().filter(|_| quick && !self.adrift).map(|k| k.space);
        self.shakes = Some(Shakes { quick, prior, found: None, since: now, from: now, active: now, system: None, taken: Vec::new(), all: None, shook: None, parted: None, changed: false, is: Shaking::default() });
        self.step = Step::Shaking(Shaking::default());
    }

    /// Enough trackers were shaken.
    pub fn end_shakes(&mut self) {
        let Some(shakes) = self.shakes.take() else { return };
        let nothing = shakes.taken.is_empty() && shakes.is.last != Some(Shaken::WasRight);
        self.step = if nothing && self.kept.is_none() { Step::Failed } else { self.rest() };
    }

    /// The headset's space, or the other one, jumped by `by` in its own coordinates: the line-up is carried along.
    pub fn jumped(&mut self, home: bool, by: &Rigid) {
        let Some(kept) = self.kept.as_mut() else { return };
        let space = if home { by.then(&kept.space) } else { kept.space.then(&by.inverse()) };
        if !space.finite() {
            return;
        }
        self.before_jump = Some(kept.space);
        kept.space = space;
        self.said.clear();
        (self.recentred, self.slipping, self.stepped) = (false, 0.0, None);
    }

    /// As it was before the last jump.
    pub fn undo_jump(&mut self) {
        if let (Some(kept), Some(before)) = (self.kept.as_mut(), self.before_jump.take()) {
            kept.space = before;
        }
    }

    /// Something moved while the headset was not seen: the next shake starts from nothing.
    pub fn set_adrift(&mut self) {
        self.adrift = self.kept.is_some();
    }

    /// Back to what it was before it was started.
    pub fn cancel(&mut self) {
        self.found = None;
        if self.shakes.take().is_some_and(|s| s.changed) {
            if let Some(before) = self.before.take() {
                self.kept = before;
            }
        }
        self.step = self.rest();
    }

    fn rest(&self) -> Step {
        self.kept.as_ref().map_or(Step::Rest, |k| Step::Lined { within: k.within, fresh: true })
    }

    /// What was there before the last line-up; with none, nothing is moved any more. At once, whatever is under way, and
    /// following ends with it: it would bring back at once what was just undone.
    pub fn undo(&mut self) {
        self.kept = self.before.take().flatten();
        self.following = false;
        self.forget_follow();
        self.cancel();
    }

    pub fn set_follow(&mut self, on: bool) {
        if on != self.following {
            self.following = on;
            self.forget_follow();
        }
    }

    fn forget_follow(&mut self) {
        self.follow = Follow::Looking;
        self.on_head = None;
        self.follow_turn = None;
        self.said.clear();
        self.recentred = false;
        self.slipping = 0.0;
        self.stepped = None;
    }

    pub fn feed(&mut self, device: u32, seen: Seen) {
        let track = self.tracks.entry(device).or_default();
        // The same reading again, or a clock that went back.
        if track.back().is_some_and(|l| seen.at <= l.at) {
            return;
        }
        track.push_back(seen);
        while track.front().is_some_and(|f| seen.at - f.at > 32.0) {
            track.pop_front();
        }
    }

    fn since(&self, device: u32, from: f64) -> Vec<Seen> {
        let Some(track) = self.tracks.get(&device) else { return Vec::new() };
        track.range(track.partition_point(|s| s.at < from)..).copied().collect()
    }

    /// The best pair of one device of each system, among `firsts`, over the last seconds.
    fn look(&self, devices: &[Device], firsts: &[Kind], now: f64) -> Option<Found> {
        let home = &devices.iter().find(|d| d.kind == Kind::Head)?.system;
        let recent = |d: &Device| self.since(d.index, now - 3.0);
        let theirs: Vec<(u32, Vec<Seen>)> = devices.iter().filter(|d| d.system != *home && d.kind != Kind::Fixed).map(|d| (d.index, recent(d))).collect();
        let mut best: Option<(f64, Found)> = None;
        for a in devices.iter().filter(|d| d.system == *home && firsts.contains(&d.kind)) {
            let track = recent(a);
            for (b, other) in &theirs {
                let Some((alike, late)) = held_together(&track, other) else { continue };
                if alike > best.map_or(TOGETHER, |x| x.0) {
                    best = Some((alike, Found { a: a.index, b: *b, late }));
                }
            }
        }
        best.map(|(_, f)| f)
    }

    fn pairs_since(&self, f: &Found, from: f64) -> Vec<Pair> {
        pairs(&self.since(f.a, from), &self.since(f.b, from - 0.2), f.late, RATE)
    }

    fn fit_since(&self, f: &Found, from: f64) -> Option<(Found, Fit)> {
        let (late, line) = fit_late(&self.since(f.a, from), &self.since(f.b, from - 0.2), f.late, RATE)?;
        Some((Found { late, ..*f }, line))
    }

    /// One turn: what is lined up may change, and [`LineUp::moves`] with it.
    pub fn turn(&mut self, now: f64, devices: &[Device]) {
        if self.shakes.is_some() {
            if now - self.looked >= 0.1 || now < self.looked {
                self.looked = now;
                self.shake(now, devices);
            }
        } else if self.measuring() {
            if now - self.looked >= 0.2 {
                self.looked = now;
                self.measure(now, devices);
            }
        } else if self.following {
            self.keep_following(now, devices);
        }
    }

    /// The tracker that shakes with a hand, over the last moment.
    fn shaken(&self, devices: &[Device], s: &Shakes, now: f64) -> Option<Found> {
        let home = &devices.iter().find(|d| d.kind == Kind::Head)?.system;
        let recent = |d: &Device| self.since(d.index, s.from.max(now - SHAKE_FOUND - 0.35));
        let hands: Vec<(u32, Vec<Seen>)> = devices.iter().filter(|d| d.system == *home && d.kind == Kind::Hand).map(|d| (d.index, recent(d))).collect();
        let mut all: Vec<(f64, Found)> = Vec::new();
        // The body goes along with a shake, and the other hand with the body: the shaken one is among those that turn most.
        let turns = |t: &[Seen]| t.iter().step_by(4).zip(t.iter().step_by(4).skip(1)).map(|(x, y)| angle(x.pose.q, y.pose.q)).sum::<f64>();
        let most = devices.iter().filter(|d| d.system != *home && d.kind != Kind::Fixed).map(|d| turns(&recent(d))).fold(0.0, f64::max);
        for b in devices.iter().filter(|d| d.system != *home && d.kind != Kind::Fixed && s.is.taken & bit(d.index) == 0 && s.system.as_ref().is_none_or(|x| *x == d.system)) {
            let theirs = recent(b);
            if turns(&theirs) < 0.5 * most {
                continue;
            }
            for (a, track) in &hands {
                if let Some((alike, late)) = alike(track, &theirs, (SHAKE_FOUND * 100.0) as usize - 30) {
                    all.push((alike, Found { a: *a, b: b.index, late }));
                }
            }
        }
        all.sort_by(|x, y| y.0.total_cmp(&x.0));
        let (best, found) = *all.first()?;
        let next = all.get(1).map_or(0.0, |x| x.0);
        (best > TOGETHER || best > SHAKE_LIKELY && best > next + SHAKE_CLEARLY).then_some(found)
    }

    fn shake(&mut self, now: f64, devices: &[Device]) {
        let Some(mut s) = self.shakes.take() else { return };
        // (Somebody who walks about with their trackers on makes one bad shake after another: those do not keep it going.)
        if now - s.active > GIVE_UP && s.found.is_none() {
            self.shakes = Some(s);
            self.end_shakes();
            return;
        }
        match s.found {
            None => {
                if let Some(found) = self.shaken(devices, &s, now) {
                    (s.found, s.since) = (Some(found), s.from.max(now - SHAKE_FOUND - 0.35));
                    (s.shook, s.parted) = (None, None);
                    s.is = Shaking { held: Some(found.b), done: 0.1, loose: false, last: None, so_far: None, ..s.is };
                }
            }
            Some(found) => {
                if let Some(end) = self.shake_on(now, devices, &mut s, found) {
                    // (The tracker from as far before as it was measured from: a shake played again is as long.)
                    let (hand, tracker) = (self.since(found.a, s.since), self.since(found.b, s.since - 0.2));
                    self.reports.push(Report { end, seconds: now - s.since, shook: s.shook.take().map(|x| x.1), hand, tracker });
                    s.is = Shaking { held: None, done: 0.0, loose: false, last: Some(end), so_far: None, ..s.is };
                    (s.found, s.from) = (None, now);
                    if matches!(end, Shaken::Good | Shaken::WasRight) {
                        s.active = now;
                    }
                    let left = devices.iter().any(|d| s.system.as_ref() == Some(&d.system) && d.kind != Kind::Fixed && s.is.taken & bit(d.index) == 0);
                    if matches!(end, Shaken::Good | Shaken::WasRight) && (s.quick || !left) {
                        self.shakes = Some(s);
                        self.end_shakes();
                        return;
                    }
                }
            }
        }
        self.step = Step::Shaking(s.is);
        self.shakes = Some(s);
    }

    /// The shake of `found` goes on: how it ended, once it did. What was measured of it stays, whatever comes after: it ends
    /// without a line-up only where the two are not in one hand, are not seen, or hardly move.
    fn shake_on(&mut self, now: f64, devices: &[Device], s: &mut Shakes, found: Found) -> Option<Shaken> {
        let from = s.since.max(now - SHAKE_KEPT);
        let (a, b) = (self.since(found.a, from), self.since(found.b, from - 0.2));
        let last = |t: &[Seen]| t.last().map_or(f64::MIN, |l| l.at);
        let unseen = now - last(&a).min(last(&b));
        let gone = [found.a, found.b].iter().any(|i| !devices.iter().any(|d| d.index == *i));
        let lately = |t: &[Seen]| t[t.partition_point(|x| x.at < now - 1.3)..].to_vec();
        let parted = unseen < 0.3 && alike(&lately(&a), &lately(&b), 90).is_some_and(|(alike, _)| alike < 0.3);
        s.parted = if parted { s.parted.or(Some(now)) } else { None };
        let over = if gone || unseen > SHAKE_LOST {
            Some(Shaken::Lost)
        } else if s.parted.is_some_and(|since| now - since > SHAKE_PARTED) {
            Some(Shaken::Loose)
        } else if now - s.since > SHAKE_MOST {
            Some(if s.is.loose { Shaken::Loose } else { Shaken::Little })
        } else {
            None
        };
        // What they say while they are not seen, or once they are let go of, is of no use.
        if over.is_none() && unseen < 0.5 && s.parted.is_none() {
            let prior = s.prior.map(|space| Prior { space, yaw: AFTER_JUMP.0, place: AFTER_JUMP.1 });
            let shake = Shake::new(&a, &b, found.late);
            if let Some(shook) = shake::fit(std::slice::from_ref(&shake), prior.as_ref(), None) {
                s.shook = Some((shake, shook));
            }
        }
        let Some((shake, shook)) = s.shook.as_ref() else { return over };
        let lasted = shake.seen();
        let gives = shook.noise.first().is_some_and(|n| n.place > GIVES.0 || n.turn > GIVES.1);
        // Two that slide on each other say it less well than the sums know: no such shake is taken.
        let sane = !leans(&shook.space) && shook.halves.is_some() && length(shook.mounts[0].t) < IN_HAND && !gives;
        let limit = if over.is_some() { enough(lasted.max(WHOLE)) } else { enough(lasted) };
        if sane && lasted >= SHAKE_LEAST && shook.room <= limit {
            let (shake, shook) = (shake.clone(), shook.clone());
            return Some(self.took(devices, s, found, shake, &shook));
        }
        if over.is_none() && gives && lasted > GIVES_LONG {
            return Some(Shaken::Loose);
        }
        s.is.loose = gives && lasted > 2.0;
        s.is.so_far = Some(shook.within()).filter(|_| !leans(&shook.space));
        // Forward only: what is there stays there.
        let sure = (enough(lasted) / shook.room).min(1.0);
        s.is.done = s.is.done.max(0.95 * (lasted / 2.0).min(1.0) * if sane { sure } else { sure.min(0.5) });
        over
    }

    /// One more tracker says where the space is: all of them together do.
    fn took(&mut self, devices: &[Device], s: &mut Shakes, found: Found, shake: Shake, shook: &Shook) -> Shaken {
        let of = |i: u32| devices.iter().find(|d| d.index == i);
        let (Some(a), Some(b)) = (of(found.a), of(found.b)) else { return Shaken::Lost };
        if let Some(all) = s.all.as_ref().filter(|all| shook.parts(all) > DISAGREE + 2.0 * (all.room + shook.room)) {
            if all.room < shook.room {
                return Shaken::Loose;
            }
            // Those before it say something else, and are less sure.
            s.taken.clear();
            (s.all, s.is.taken) = (None, 0);
        }
        s.taken.push(shake);
        let prior = s.prior.map(|space| Prior { space, yaw: AFTER_JUMP.0, place: AFTER_JUMP.1 });
        let near = s.all.as_ref().map_or_else(|| shook.clone(), |all| all.with(shook));
        let all = if s.taken.len() == 1 { near } else { shake::fit(&s.taken, prior.as_ref(), Some(&near)).filter(|k| !leans(&k.space)).unwrap_or(near) };
        let systems = [a.system.clone(), b.system.clone()];
        s.system = Some(b.system.clone());
        s.is.taken |= bit(found.b);
        s.is.within = Some(all.within());
        // What was right stays.
        let old = self.kept.as_ref().filter(|k| k.systems == systems);
        let right = old.is_some_and(|k| shake::better(&s.taken, &k.space, &all) == Some(false));
        let (space, within) = (all.space, all.within());
        s.all = Some(all);
        if right {
            self.adrift = false;
            return Shaken::WasRight;
        }
        let on_head = old.and_then(|k| k.on_head.clone());
        if !s.changed {
            s.changed = true;
            self.before = Some(self.kept.clone());
        }
        self.kept = Some(Kept { systems, space, within, on_head });
        self.adrift = false;
        self.before_jump = None;
        self.forget_follow();
        Shaken::Good
    }

    fn measure(&mut self, now: f64, devices: &[Device]) {
        if now - self.began > GIVE_UP {
            self.found = None;
            self.step = Step::Failed;
            return;
        }
        let Some(found) = self.found else {
            self.found = self.look(devices, &[Kind::Head, Kind::Hand], now);
            if self.found.is_some() {
                self.step = Step::Measuring { done: 0.0, within: None, advice: Advice::GoOn };
            }
            return;
        };
        let mut from = (now - 25.0).max(self.clean.0);
        let mut pair = self.pairs_since(&found, from);
        // A headset recentred on the way: what was measured before it is of another space.
        if let Some(leap) = leapt(&pair).filter(|_| self.clean.1 < LEAPS) {
            from = pair[leap].at;
            pair.drain(..leap);
            self.clean = (from, self.clean.1 + 1);
            self.forget_answers();
        }
        let seen_lately = pair.last().is_some_and(|p| now - p.at < 1.5);
        if !seen_lately || [found.a, found.b].iter().any(|i| !devices.iter().any(|d| d.index == *i)) {
            self.found = None;
            self.forget_answers();
            self.step = Step::Looking;
            return;
        }
        let (turned, seconds, one_axis) = covered(&pair);
        let part = turned.min(seconds / 10.0).clamp(0.0, 1.0);
        // Most are sure long before the ten seconds: the ring goes by that.
        let shown = part.max(0.8 * (turned / SOON_TURNED).min(seconds / SOON).clamp(0.0, 1.0));
        // (The delay is looked for once; from there on it only gets finer.)
        let known = self.so_far.is_some();
        let fit = || {
            let (a, b) = (self.since(found.a, from), self.since(found.b, from - 0.2));
            let (late, line) = if known { fit_later(&a, &b, found.late, RATE, &[0.003, 0.0015]) } else { fit_late(&a, &b, found.late, RATE) }?;
            Some((Found { late, ..found }, line))
        };
        let line = (part > 0.35 || turned > 0.35 && seconds > SOON - SOON_STAYED.1 - 0.6).then(fit).flatten();
        let mut stayed = false;
        match line.as_ref().filter(|(_, fit)| !leans(&fit.space)) {
            Some((found, fit)) => {
                self.found = Some(*found);
                self.so_far = Some((fit.space, shown));
                stayed = self.stays(now, &fit.space, pair[pair.len() - 1].b.t);
            }
            None => self.answers.clear(),
        }
        let soon = stayed && turned >= SOON_TURNED && seconds >= SOON;
        let within = line.filter(|_| part > 0.35).map(|l| l.1.within);
        let advice = if too_fast(&pair, now) {
            Advice::Slower
        } else if within.is_some_and(|w| w > GOOD * 0.75) {
            Advice::Tighter
        } else if one_axis {
            Advice::TurnMore
        } else {
            Advice::GoOn
        };
        match line.filter(|l| part >= 1.0 && l.1.within <= GOOD || soon && l.1.within <= SOON_GOOD) {
            Some((found, line)) => self.take(&line, &found, devices),
            // The ring does not stand full while it waits for better.
            None => self.step = Step::Measuring { done: shown.min(0.95), within, advice },
        }
    }

    /// Whether the answer is still what it was a moment ago, around `there`, a place of the other space.
    fn stays(&mut self, now: f64, space: &Rigid, there: [f64; 3]) -> bool {
        self.answers.push_back((now, *space));
        while self.answers.get(1).is_some_and(|a| now - a.0 >= SOON_STAYED.1) {
            self.answers.pop_front();
        }
        now - self.answers[0].0 >= SOON_STAYED.1 && self.answers.iter().all(|(_, was)| shake::part(was, space, there) < SOON_STAYED.0)
    }

    fn take(&mut self, line: &Fit, found: &Found, devices: &[Device]) {
        let of = |i: u32| devices.iter().find(|d| d.index == i);
        let (Some(a), Some(b)) = (of(found.a), of(found.b)) else { return };
        self.found = None;
        if leans(&line.space) {
            self.step = Step::Failed;
            return;
        }
        let on_head = (a.kind == Kind::Head).then(|| OnHead { serial: b.serial.clone(), sits: line.mount, late: found.late });
        self.before = Some(self.kept.take());
        self.kept = Some(Kept { systems: [a.system.clone(), b.system.clone()], space: line.space, within: line.within, on_head });
        self.step = Step::Lined { within: line.within, fresh: true };
        self.forget_follow();
    }

    /// The devices to move and where, for the driver.
    pub fn moves(&self, devices: &[Device]) -> Option<(u64, Rigid)> {
        let kept = self.kept.as_ref()?;
        let home = &devices.iter().find(|d| d.kind == Kind::Head)?.system;
        if *home != kept.systems[0] {
            return None; // Another headset: that line-up says nothing of it.
        }
        let mask = devices.iter().filter(|d| d.system == kept.systems[1] && d.index < 64).fold(0u64, |m, d| m | 1 << d.index);
        (mask != 0).then_some((mask, kept.space))
    }

    fn keep_following(&mut self, now: f64, devices: &[Device]) {
        let elapsed = self.follow_turn.map_or(0.0, |t| (now - t).clamp(0.0, 0.1));
        self.follow_turn = Some(now);
        let known = self.kept.as_ref().and_then(|k| k.on_head.clone());
        if self.on_head.is_none() {
            // The tracker known to be on the headset, or whichever moves as the headset does.
            let head = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.index);
            let same = known.as_ref().and_then(|k| Some((devices.iter().find(|d| d.serial == k.serial)?.index, k.late))).zip(head);
            if let Some(((b, late), a)) = same {
                self.on_head = Some(Found { a, b, late });
            } else if now - self.looked >= 0.5 {
                self.looked = now;
                self.on_head = self.look(devices, &[Kind::Head], now);
                self.from = now - 3.0;
            }
            if self.on_head.is_none() {
                if let Some(none) = self.none_fixed(devices, now) {
                    self.follow = if none { Follow::NoneFixed } else { Follow::Looking };
                }
            } else {
                self.follow = Follow::Looking;
            }
        }
        let Some(found) = self.on_head else { return };
        if [found.a, found.b].iter().any(|i| !devices.iter().any(|d| d.index == *i)) {
            self.forget_follow();
            return;
        }
        let Some(OnHead { sits, .. }) = known.filter(|k| self.follow != Follow::Slipped && devices.iter().any(|d| d.index == found.b && d.serial == k.serial)) else {
            self.learn(now, &found, devices);
            return;
        };
        let Some(pair) = self.pairs_since(&found, now - 0.15).pop() else {
            if self.said.back().is_none_or(|s| now - s.at > 3.0) {
                self.follow = Follow::Looking;
            }
            return;
        };
        let last = self.said.back().copied();
        if last.is_none_or(|l| pair.at - l.at >= 0.03) {
            if let Some(l) = last {
                let part = |x: &Rigid, y: &Rigid| length(std::array::from_fn(|k| x.t[k] - y.t[k])).max(angle(x.q, y.q));
                // Two readings on either side of a sleep say nothing of a leap: it may have woken elsewhere.
                if pair.at - l.at > 1.0 || part(&pair.a, &l.pair.a) > part(&pair.b, &l.pair.b) + LEAP {
                    self.recentred = true;
                    self.said.clear();
                    self.slipping = 0.0;
                }
            }
            self.said.push_back(Said { at: pair.at, space: space_at(&pair, &sits), pair });
            while self.said.front().is_some_and(|s| pair.at - s.at > 8.0) {
                self.said.pop_front();
            }
        }
        self.approach(now, elapsed);
    }

    /// Whether no tracker is on the headset. Lined up, their places tell it at once; before that, a headset that turned while no
    /// tracker did as it does. `None` where neither can tell.
    fn none_fixed(&self, devices: &[Device], now: f64) -> Option<bool> {
        let head = devices.iter().find(|d| d.kind == Kind::Head)?;
        let last = |i: u32| self.tracks.get(&i).and_then(|t| t.back()).filter(|s| now - s.at < 1.0).map(|s| s.pose);
        let at = last(head.index)?;
        let theirs = || devices.iter().filter(|d| d.system != head.system && d.kind != Kind::Fixed);
        if let Some(kept) = self.kept.as_ref().filter(|k| k.systems[0] == head.system) {
            let near = |b: Rigid| length(std::array::from_fn(|k| kept.space.apply(b.t)[k] - at.t[k])) < ON_HEAD_M;
            return Some(!theirs().filter_map(|d| last(d.index)).any(near));
        }
        let track = self.since(head.index, now - 3.0);
        let turned: f64 = track.windows(2).map(|w| angle(w[0].pose.q, w[1].pose.q)).sum();
        let whole = track.first().is_some_and(|f| now - f.at > 2.5);
        (whole && turned > TOLD_BY && track.iter().any(|s| angle(s.pose.q, at.q) > 0.4)).then_some(true)
    }

    /// How the tracker sits on the headset, measured in the background; the space holds meanwhile.
    fn learn(&mut self, now: f64, found: &Found, devices: &[Device]) {
        if now - self.looked < 0.5 {
            return;
        }
        self.looked = now;
        match held_together(&self.since(found.a, now - 3.0), &self.since(found.b, now - 3.0)) {
            Some((alike, late)) if alike > TOGETHER => self.on_head = Some(Found { late, ..*found }),
            // It moves by itself: off the headset, in a hand.
            Some((alike, _)) if alike < 0.5 => {
                self.forget_follow();
                if let Some(k) = self.kept.as_mut() {
                    k.on_head = None;
                }
                return;
            }
            _ => {}
        }
        let from = (now - 30.0).max(self.from);
        if done(&self.pairs_since(found, from)).0 < 1.0 {
            return;
        }
        let Some((found, line)) = self.fit_since(found, from).filter(|(_, l)| l.within <= GOOD && !leans(&l.space)) else { return };
        let of = |i: u32| devices.iter().find(|d| d.index == i);
        let (Some(a), Some(b)) = (of(found.a), of(found.b)) else { return };
        // Undo goes back to before all of the following.
        if self.before.is_none() {
            self.before = Some(self.kept.clone());
        }
        let on_head = Some(OnHead { serial: b.serial.clone(), sits: line.mount, late: found.late });
        self.kept = Some(Kept { systems: [a.system.clone(), b.system.clone()], space: line.space, within: line.within, on_head });
        self.step = Step::Lined { within: line.within, fresh: true };
        self.on_head = Some(found);
        self.said.clear();
        self.slipping = 0.0;
        self.stepped = None;
        self.follow = Follow::Steady { within: line.within };
    }

    fn approach(&mut self, now: f64, elapsed: f64) {
        let (Some(space), Some(last)) = (self.kept.as_ref().map(|k| k.space), self.said.back().copied()) else { return };
        let recent = |seconds: f64| -> Vec<Said> { self.said.iter().filter(|s| last.at - s.at <= seconds).copied().collect() };
        // All of it is measured where the head is: a turn of the space about its far origin is no metre of error.
        let there = last.pair.b.t;
        let is = space.apply(there);
        let moved = |turned: [f64; 3], step: [f64; 3]| -> Rigid {
            let q = quat_mul(exp(turned), space.q);
            let about = rotate(q, there);
            Rigid { q, t: std::array::from_fn(|k| is[k] + step[k] - about[k]) }
        };

        if self.recentred {
            let fresh = recent(0.5);
            if fresh.len() < 6 {
                return;
            }
            let (step, turned, loose) = left(&fresh, &space, there);
            let to = moved(turned, step);
            if loose < 0.03 && !leans(&to) {
                self.recentred = false;
                self.stepped = None;
                self.set_space(to);
            }
            return;
        }

        // A step: what was said before it says nothing of where the space is now, nor of a tracker that moves on the headset.
        if let Some(at) = step_in(&self.said, &space, there) {
            self.said.retain(|s| s.at >= at);
            self.slipping = 0.0;
            self.stepped = Some((at, self.stepped.filter(|(t, _)| at - t < 1.0).map_or(space, |(_, before)| before)));
        }
        let recent = |seconds: f64| -> Vec<Said> { self.said.iter().filter(|s| last.at - s.at <= seconds).copied().collect() };

        let long = recent(8.0);
        let (_, _, spread) = left(&long, &space, there);
        // A tracker that moved on the headset says another space for each way the head looks.
        let turned = long.iter().map(|s| angle(s.pair.a.q, last.pair.a.q)).fold(0.0, f64::max);
        self.slipping = if spread > SLIPPED_M && turned > TOLD_BY_TURN { self.slipping + elapsed } else { 0.0 };
        if self.slipping > 2.0 {
            self.follow = Follow::Slipped;
            self.from = now - 1.5;
            self.said.clear();
            self.slipping = 0.0;
            // The step was the tracker's own: the space never moved.
            if let Some((_, before)) = self.stepped.take().filter(|(at, _)| now - at < STEP_WAS_SLIP) {
                self.set_space(before);
            }
            return;
        }
        if self.slipping > 0.0 || self.stepped.is_some_and(|(at, _)| last.at - at < TOLD_APART && turned < TOLD_BY_TURN) {
            return; // Holds while it may be going.
        }
        let (step, turned, _) = left(&recent(3.0), &space, there);
        let limit = |v: [f64; 3], most: f64| {
            let part = (elapsed * 1.5).min(1.0).min(most * elapsed / length(v).max(1e-9));
            v.map(|x| x * part)
        };
        let to = moved(limit(turned, FOLLOW_RAD_S), limit(step, FOLLOW_M_S));
        if !leans(&to) {
            self.set_space(to);
        }
        self.follow = Follow::Steady { within: spread.max(0.001) };
    }

    fn set_space(&mut self, space: Rigid) {
        if let Some(kept) = self.kept.as_mut().filter(|_| space.finite()) {
            kept.space = space;
            self.step = Step::Lined { within: kept.within, fresh: true };
        }
    }
}

/// When what the tracker says of the space stepped, within the last half second: two fifths of a second that part by more than
/// the head's own turn meanwhile makes a tracker that sits elsewhere say.
fn step_in(said: &VecDeque<Said>, space: &Rigid, there: [f64; 3]) -> Option<f64> {
    const HALF: f64 = 0.2;
    let end = said.back()?.at;
    let part = |from: f64, to: f64| -> Vec<Said> { said.iter().filter(|s| s.at > end - from && s.at <= end - to).copied().collect() };
    let (before, after) = (part(2.0 * HALF, HALF), part(HALF, -1.0));
    if before.len() < 3 || after.len() < 3 {
        return None;
    }
    let ((was, ..), (is, ..)) = (left(&before, space, there), left(&after, space, there));
    let turned = angle(before[0].pair.a.q, after[after.len() - 1].pair.a.q);
    (length(std::array::from_fn(|k| is[k] - was[k])) > SLIPPED_M.max(0.12 * turned)).then_some(after[0].at)
}

/// What is left between `space` and what was `said`, at `there`: metres, a turn, and within how much nine in ten agree.
fn left(said: &[Said], space: &Rigid, there: [f64; 3]) -> ([f64; 3], [f64; 3], f64) {
    let is = space.apply(there);
    let spots: Vec<[f64; 3]> = said.iter().map(|s| s.space.apply(there)).collect();
    let turns: Vec<[f64; 3]> = said.iter().map(|s| turn(space.q, s.space.q)).collect();
    let middle = |v: &[[f64; 3]]| -> [f64; 3] {
        std::array::from_fn(|k| {
            let mut v: Vec<f64> = v.iter().map(|s| s[k]).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        })
    };
    let at = middle(&spots);
    let mut away: Vec<f64> = spots.iter().map(|s| length(std::array::from_fn(|k| s[k] - at[k]))).collect();
    away.sort_by(f64::total_cmp);
    (std::array::from_fn(|k| at[k] - is[k]), middle(&turns), away[(away.len() - 1) * 9 / 10])
}

fn bit(device: u32) -> u64 {
    if device < 64 { 1 << device } else { 0 }
}

fn leans(space: &Rigid) -> bool {
    rotate(space.q, [0.0, 1.0, 0.0])[1] < LEAN.cos()
}

/// From which of `pairs` on one of the two spaces is another: two that go together turn by the same angle and go as far, but for how far they
/// sit from each other. The last such leap; not one of a reading or two, which the fit leaves out by itself.
fn leapt(pairs: &[Pair]) -> Option<usize> {
    const HOLDS: usize = 4;
    let parts = |x: &Pair, y: &Pair| {
        let gone = |x: &Rigid, y: &Rigid| (angle(x.q, y.q), length(std::array::from_fn(|k| x.t[k] - y.t[k])));
        let ((a, go), (b, goes)) = (gone(&x.a, &y.a), gone(&x.b, &y.b));
        (a - b).abs() > 2.0 * LEAP || (go - goes).abs() > LEAP + ON_HEAD_M * a.min(b)
    };
    (1..(pairs.len() + 1).saturating_sub(HOLDS)).rev().find(|i| pairs[*i..*i + HOLDS].iter().all(|p| parts(&pairs[*i - 1], p)))
}

fn too_fast(pairs: &[Pair], now: f64) -> bool {
    let recent = &pairs[pairs.partition_point(|p| now - p.at > 0.6)..];
    let (Some(first), Some(last)) = (recent.first(), recent.last()) else { return false };
    let (mut turned, mut gone) = (0.0, 0.0);
    for w in recent.windows(2) {
        turned += angle(w[0].b.q, w[1].b.q);
        gone += length(std::array::from_fn(|k| w[1].b.t[k] - w[0].b.t[k]));
    }
    let seconds = last.at - first.at;
    seconds > 0.3 && (turned / seconds > 4.5 || gone / seconds > 1.6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibrate::tests::{drawn, truth, Dice};

    mod shake;
    mod streamed;

    fn device(index: u32, kind: Kind, system: &str) -> Device {
        Device { index, kind, system: system.into(), serial: format!("{system}-{index}") }
    }

    /// Headset 0 and hand 1 of one system; trackers 5 and 6 of the other.
    fn room() -> Vec<Device> {
        vec![device(0, Kind::Head, "home"), device(1, Kind::Hand, "home"), device(5, Kind::Tracker, "far"), device(6, Kind::Tracker, "far")]
    }

    const TURN: [f64; 3] = [0.6, 0.8, 0.5];
    const NOISE: (f64, f64) = (0.001, 0.002);

    /// Plays the first of `tracks` as device `first` and the second as tracker 5 from `start` on, `each` called every turn.
    fn play(l: &mut LineUp, start: f64, first: u32, tracks: &(Vec<Seen>, Vec<Seen>), mut each: impl FnMut(&mut LineUp, f64)) -> f64 {
        let mut now = start;
        for (a, b) in tracks.0.iter().zip(&tracks.1) {
            now = start + a.at.max(b.at);
            l.feed(first, Seen { at: start + a.at, ..*a });
            l.feed(5, Seen { at: start + b.at, ..*b });
            l.turn(now, &room());
            each(l, now);
        }
        now
    }

    /// How far off places in the room are, once moved.
    fn off(l: &LineUp, space: &Rigid) -> f64 {
        let Some((mask, moved)) = l.moves(&room()) else { return f64::INFINITY };
        assert_eq!(mask, 1 << 5 | 1 << 6, "every device of the other system, none of the headset's");
        let miss = |p: [f64; 3]| {
            let q = moved.apply(space.inverse().apply(p));
            length(std::array::from_fn(|k| q[k] - p[k]))
        };
        miss([0.0, 1.0, 0.0]).max(miss([0.5, 0.0, -0.5]))
    }

    #[test]
    fn a_tracker_in_the_hand_lines_the_room_up_and_one_press_undoes_it() {
        let mut l = LineUp::default();
        l.start(0.0);
        let mut seen = Vec::new();
        play(&mut l, 0.0, 1, &drawn(20.0, 0.012, TURN, NOISE, &mut Dice(21)), |l, _| seen.push(l.step()));
        assert_eq!(seen[0], Step::Looking);
        let done: Vec<f64> = seen.iter().filter_map(|s| if let Step::Measuring { done, .. } = s { Some(*done) } else { None }).collect();
        assert!(!done.is_empty() && done.windows(2).all(|w| w[1] >= w[0] - 1e-9), "the ring only fills");
        assert!(matches!(l.step(), Step::Lined { fresh: true, within } if within < 0.01), "{:?}", l.step());
        let at = seen.iter().position(|s| matches!(s, Step::Lined { .. })).unwrap() as f64 / 90.0;
        assert!(at < 16.0, "{at}");
        assert!(off(&l, &truth().0) < 0.01, "{}", off(&l, &truth().0));
        assert_eq!(l.kept().unwrap().on_head, None, "a hand's tracker is no headset's");
        assert!(l.can_undo());
        l.undo();
        assert_eq!((l.step(), l.moves(&room())), (Step::Rest, None));
    }

    /// Ten seconds were asked for though the answer was there after four: it ends as soon as it is sure.
    #[test]
    fn clear_movements_are_over_as_soon_as_the_answer_is_sure() {
        for seed in 21..=28 {
            let mut l = LineUp::default();
            l.start(0.0);
            let mut at = None;
            play(&mut l, 0.0, 1, &drawn(20.0, 0.012, TURN, NOISE, &mut Dice(seed)), |l, now| at = at.or(matches!(l.step(), Step::Lined { .. }).then_some(now)));
            println!("seed {seed}: after {at:?}, off {:.1} mm", off(&l, &truth().0) * 1e3);
            assert!(at.is_some_and(|t| (3.9..8.0).contains(&t)), "seed {seed}: {at:?}");
            assert!(off(&l, &truth().0) < 0.01, "seed {seed}: {}", off(&l, &truth().0));
        }
    }

    /// Seen badly, late and with gaps: it takes its time, and is no worse for it.
    #[test]
    fn rough_movements_take_the_time_they_need() {
        for seed in 1..=6 {
            let mut l = LineUp::default();
            l.start(0.0);
            let mut dice = Dice(seed * 7919);
            let (a, b) = drawn(40.0, 0.04, TURN, (0.005, 0.01), &mut dice);
            // Two readings in three, and a gap of a fifth of a second now and then.
            let gap = |t: f64| (t * 0.7).fract() < 0.14 && (t * 0.7) as u64 % 3 == 0;
            let some = |t: Vec<Seen>, on: bool| -> Vec<Seen> { t.into_iter().enumerate().filter(|(i, s)| i % 3 != 0 && !(on && gap(s.at))).map(|x| x.1).collect() };
            let (a, b) = (some(a, false), some(b, true));
            let (mut next, mut at) = (0, None);
            for s in &a {
                while next < b.len() && b[next].at <= s.at {
                    l.feed(5, b[next]);
                    next += 1;
                }
                l.feed(1, *s);
                l.turn(s.at, &room());
                at = at.or(matches!(l.step(), Step::Lined { .. }).then_some(s.at));
            }
            println!("seed {seed}: after {at:?}, off {:.1} mm, {:?}", off(&l, &truth().0) * 1e3, l.step());
            assert!(at.is_none() || off(&l, &truth().0) < 0.02, "seed {seed}: {at:?} {}", off(&l, &truth().0));
        }
    }

    /// The headset is recentred on the way: it begins anew from there, and what it gives is of the space as it is now.
    #[test]
    fn a_recentre_among_the_movements_begins_them_anew() {
        let recentre = Rigid { q: exp([0.0, 1.2, 0.0]), t: [0.6, 0.0, -0.3] };
        for seed in 21..=24 {
            let (mut a, b) = drawn(20.0, 0.012, TURN, NOISE, &mut Dice(seed));
            a.iter_mut().filter(|s| s.at > 3.5).for_each(|s| s.pose = recentre.then(&s.pose));
            let mut l = LineUp::default();
            l.start(0.0);
            let mut at = None;
            play(&mut l, 0.0, 1, &(a, b), |l, now| at = at.or(matches!(l.step(), Step::Lined { .. }).then_some(now)));
            let end = recentre.then(&truth().0);
            println!("seed {seed}: after {at:?}, off {:.1} mm", off(&l, &end) * 1e3);
            assert!(at.is_some_and(|t| t < 12.5), "seed {seed}: {at:?}");
            assert!(off(&l, &end) < 0.01, "seed {seed}: {}", off(&l, &end));
        }
    }

    #[test]
    fn undo_goes_back_to_the_one_before_which_holds_while_a_new_one_is_measured() {
        let old = Kept { systems: ["home".into(), "far".into()], space: Rigid { t: [9.0, 0.0, 0.0], ..Rigid::IDENTITY }, within: 0.004, on_head: None };
        let mut l = LineUp::new(Some(old.clone()));
        assert_eq!(l.step(), Step::Lined { within: 0.004, fresh: false });
        l.start(0.0);
        assert_eq!(l.moves(&room()).unwrap().1, old.space);
        l.cancel();
        assert!(matches!(l.step(), Step::Lined { .. }));
        l.start(0.0);
        play(&mut l, 0.0, 1, &drawn(20.0, 0.0, TURN, NOISE, &mut Dice(4)), |_, _| {});
        assert!(off(&l, &truth().0) < 0.01);
        l.undo();
        assert_eq!(l.kept(), Some(&old));
    }

    #[test]
    fn a_hand_at_rest_or_a_sleeping_tracker_never_lines_anything_up() {
        let mut l = LineUp::default();
        l.start(0.0);
        play(&mut l, 0.0, 1, &drawn(20.0, 0.0, [0.0; 3], NOISE, &mut Dice(9)), |_, _| {});
        assert_eq!(l.step(), Step::Looking);
        l.start(100.0);
        let (a, b) = drawn(70.0, 0.0, TURN, NOISE, &mut Dice(9));
        for s in &a {
            l.feed(1, Seen { at: 100.0 + s.at, ..*s });
            l.turn(100.0 + s.at, &room());
        }
        assert_eq!(l.step(), Step::Failed, "it says so after a minute");
        assert_eq!(l.moves(&room()), None);
        // It falls asleep on the way: back to looking, no line-up from half of it.
        l.start(200.0);
        for (s, o) in a.iter().zip(&b).take(12 * 90) {
            l.feed(1, Seen { at: 200.0 + s.at, ..*s });
            if s.at < 5.0 {
                l.feed(5, Seen { at: 200.0 + o.at, ..*o });
            }
            l.turn(200.0 + s.at, &room());
        }
        assert_eq!(l.step(), Step::Looking);
        assert_eq!(l.moves(&room()), None);
    }

    #[test]
    fn another_headset_is_left_alone() {
        let kept = Kept { systems: ["home".into(), "far".into()], space: truth().0, within: 0.004, on_head: None };
        let l = LineUp::new(Some(kept));
        assert!(l.moves(&room()).is_some());
        let mut other = room();
        other.iter_mut().take(2).for_each(|d| d.system = "third".into());
        assert_eq!(l.moves(&other), None);
        assert_eq!(l.moves(&room()[..2]), None, "and with no device of the other system there is nothing to move");
    }

    fn followed() -> (LineUp, f64) {
        let mut l = LineUp::default();
        l.start(0.0);
        let now = play(&mut l, 0.0, 0, &drawn(16.0, 0.0, TURN, NOISE, &mut Dice(31)), |_, _| {});
        assert!(l.kept().unwrap().on_head.is_some());
        l.set_follow(true);
        (l, now)
    }

    #[test]
    fn a_slow_drift_is_followed_without_a_step_anyone_sees() {
        let (mut l, start) = followed();
        let (space, _) = truth();
        // The headset's own space creeps 4 mm a second for 30 s.
        let drift = |t: f64| [t * 0.0033, 0.0, -t * 0.002];
        let (mut a, b) = drawn(30.0, 0.0, TURN, NOISE, &mut Dice(32));
        a.iter_mut().for_each(|s| (0..3).for_each(|k| s.pose.t[k] += drift(s.at)[k]));
        let mut last: Option<Rigid> = None;
        play(&mut l, start + 0.02, 0, &(a, b), |l, now| {
            let is = l.kept().unwrap().space;
            let at = space.inverse().apply([0.0, 1.2, 0.0]);
            if let Some(last) = last.filter(|_| now > start + 1.0) {
                let (p, q) = (last.apply(at), is.apply(at));
                assert!(length(std::array::from_fn(|k| q[k] - p[k])) < 0.002, "a step at {}", now - start);
            }
            last = Some(is);
        });
        let end = Rigid { q: space.q, t: std::array::from_fn(|k| space.t[k] + drift(30.0)[k]) };
        assert!(off(&l, &end) < 0.022, "{}", off(&l, &end));
        assert!(matches!(l.follow(), Some(Follow::Steady { .. })), "{:?}", l.follow());
    }

    #[test]
    fn a_recentred_headset_is_right_again_within_a_second() {
        let (mut l, start) = followed();
        let (space, _) = truth();
        let recentre = Rigid { q: exp([0.0, 1.2, 0.0]), t: [0.6, 0.0, -0.3] };
        let (mut a, b) = drawn(6.0, 0.0, TURN, NOISE, &mut Dice(33));
        a.iter_mut().filter(|s| s.at > 3.0).for_each(|s| s.pose = recentre.then(&s.pose));
        let end = recentre.then(&space);
        let mut right = None;
        play(&mut l, start + 0.02, 0, &(a, b), |l, now| {
            if right.is_none() && off(l, &end) < 0.03 {
                right = Some(now - start - 3.02);
            }
        });
        assert!(right.is_some_and(|t| t < 1.0), "{right:?}");
        assert!(off(&l, &end) < 0.03, "{}", off(&l, &end));
    }

    /// The other system jumps by six centimetres (a base station settled): told from a tracker that slipped, whether the head turns or rests.
    #[test]
    fn a_sudden_shift_is_followed_and_is_no_slip() {
        for (still, seed) in [(false, 51), (false, 52), (true, 53), (true, 54)] {
            let (mut l, start) = followed();
            let start = play(&mut l, start + 0.02, 0, &worn(12.0, 0.0, false, &mut Dice(seed)), |_, _| {});
            assert!(matches!(l.follow(), Some(Follow::Steady { .. })), "{:?}", l.follow());
            let (space, _) = truth();
            let jump = Rigid { q: Rigid::IDENTITY.q, t: [0.06, 0.0, 0.0] };
            let (a, mut b) = worn(20.0, 0.0, still, &mut Dice(seed + 10));
            b.iter_mut().filter(|s| s.at > 5.0).for_each(|s| s.pose = jump.then(&s.pose));
            let end = space.then(&jump.inverse());
            let mut right = None;
            play(&mut l, start + 0.02, 0, &(a, b), |l, now| {
                let t = now - start - 0.02;
                assert_ne!(l.follow(), Some(Follow::Slipped), "still {still}, {t}");
                right = if off(l, &end) < 0.015 { right.or(Some(t - 5.0)) } else { None };
            });
            assert!(right.is_some_and(|t| t < 5.0), "still {still}: {right:?}, off {}", off(&l, &end));
        }
    }

    /// The tracker is knocked while the head rests: once the head turns it is known, and the space is where it was.
    #[test]
    fn a_tracker_knocked_at_rest_gives_the_space_back() {
        let (mut l, start) = followed();
        let start = play(&mut l, start + 0.02, 0, &worn(12.0, 0.0, false, &mut Dice(61)), |_, _| {});
        let before = l.kept().unwrap().space;
        let knock = |(a, mut b): (Vec<Seen>, Vec<Seen>), from: f64| {
            b.iter_mut().filter(|s| s.at > from).for_each(|s| s.pose = s.pose.then(&Rigid { q: exp([0.0, 0.0, 0.3]), t: [0.07, 0.03, 0.0] }));
            (a, b)
        };
        let start = play(&mut l, start + 0.02, 0, &knock(worn(6.0, 0.0, true, &mut Dice(62)), 3.0), |_, _| {});
        let mut given = None;
        play(&mut l, start + 0.02, 0, &knock(worn(15.0, 0.0, false, &mut Dice(63)), 0.0), |l, _| {
            if given.is_none() && l.follow() == Some(Follow::Slipped) {
                given = Some(off(l, &before));
            }
        });
        assert!(given.is_some_and(|off| off < 0.01), "{given:?}");
    }

    #[test]
    fn a_tracker_that_slips_is_noticed_and_measured_again() {
        let (mut l, start) = followed();
        let (space, _) = truth();
        let (a, mut b) = drawn(45.0, 0.0, TURN, NOISE, &mut Dice(34));
        b.iter_mut().filter(|s| s.at > 3.0).for_each(|s| s.pose = s.pose.then(&Rigid { q: exp([0.0, 0.0, 0.5]), t: [0.06, 0.03, 0.0] }));
        let mut slipped = false;
        play(&mut l, start + 0.02, 0, &(a, b), |l, _| slipped |= l.follow() == Some(Follow::Slipped));
        assert!(slipped, "it said so");
        assert!(matches!(l.follow(), Some(Follow::Steady { .. })), "{:?}", l.follow());
        assert!(off(&l, &space) < 0.012, "{}", off(&l, &space));
    }

    #[test]
    fn no_tracker_on_the_headset_is_said_at_once_and_one_put_there_is_found() {
        // Lined up with a tracker in the hand; nothing is on the headset.
        let mut l = LineUp::default();
        l.start(0.0);
        let now = play(&mut l, 0.0, 1, &drawn(16.0, 0.0, TURN, NOISE, &mut Dice(41)), |_, _| {});
        assert!(matches!(l.step(), Step::Lined { .. }), "{:?}", l.step());
        let tracker = l.tracks[&5].back().unwrap().pose;
        let far = Rigid { t: std::array::from_fn(|k| tracker.t[k] + [0.9, 0.0, 0.0][k]), ..tracker };
        l.set_follow(true);
        for i in 1..=3 {
            let at = now + 0.01 * f64::from(i);
            l.feed(0, Seen { at, pose: l.kept().unwrap().space.then(&far) });
            l.feed(5, Seen { at, pose: tracker });
            l.turn(at, &room());
        }
        assert_eq!(l.follow(), Some(Follow::NoneFixed), "within three readings");
        let held = l.kept().unwrap().space;
        // Strapped on, it is found by the headset's own movement.
        play(&mut l, now + 2.0, 0, &drawn(25.0, 0.0, TURN, NOISE, &mut Dice(42)), |_, _| {});
        assert!(matches!(l.follow(), Some(Follow::Steady { .. })), "{:?}", l.follow());
        assert!(length(std::array::from_fn(|k| held.t[k] - l.kept().unwrap().space.t[k])) < 0.03);
    }

    #[test]
    fn before_any_line_up_a_headset_that_turns_alone_says_so_too() {
        let mut l = LineUp::default();
        l.set_follow(true);
        let (a, _) = drawn(8.0, 0.0, TURN, NOISE, &mut Dice(43));
        let still = Rigid { q: [1.0, 0.0, 0.0, 0.0], t: [1.0, 0.5, 0.0] };
        let mut said = None;
        for s in &a {
            l.feed(0, *s);
            l.feed(5, Seen { at: s.at, pose: still });
            l.turn(s.at, &room());
            if said.is_none() && l.follow() == Some(Follow::NoneFixed) {
                said = Some(s.at);
            }
        }
        assert!(said.is_some_and(|t| t < 4.0), "{said:?}");
        assert_eq!(l.moves(&room()), None);
    }

    /// Lined up and followed: a new calibration needs no undo, holds the old one until it is done, and is followed in its turn.
    #[test]
    fn a_followed_room_is_calibrated_again_as_it_is() {
        let (mut l, now) = followed();
        l.start(now);
        assert!(l.moves(&room()).is_some(), "the old one holds meanwhile");
        l.cancel();
        assert!(matches!(l.step(), Step::Lined { .. }) && l.follow().is_some());
        l.start(now + 0.1);
        play(&mut l, now + 0.1, 0, &drawn(16.0, 0.0, TURN, NOISE, &mut Dice(44)), |_, _| {});
        assert!(matches!(l.step(), Step::Lined { .. }), "{:?}", l.step());
        assert!(l.follow().is_some() && off(&l, &truth().0) < 0.012);
    }

    /// The headset of [`followed`] with its tracker, looking around, or nearly at rest.
    fn worn(seconds: f64, late: f64, still: bool, dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
        let (space, sits) = truth();
        let much = if still { 0.02 } else { 1.0 };
        let head = |t: f64| Rigid {
            q: quat_mul(exp([0.0, 0.7 * much * (0.9 * t).sin(), 0.0]), exp([0.45 * much * (1.4 * t).sin(), 0.0, 0.0])),
            t: [0.05 * much * t.sin(), 1.65, 0.03 * much * (1.7 * t).sin()],
        };
        let mut rough = |r: Rigid| Rigid { q: quat_mul(r.q, exp(std::array::from_fn(|_| (dice.next() - 0.5) * 0.004))), t: r.t.map(|x| x + (dice.next() - 0.5) * 0.002) };
        (0..(seconds * 72.0) as usize).map(|i| i as f64 / 72.0).map(|at| (Seen { at, pose: head(at) }, Seen { at, pose: rough(space.inverse().then(&head(at - late).then(&sits.inverse()))) })).unzip()
    }

    /// A person looks around: left and right and a little up and down, never tilting, slower than a hand draws.
    /// `stops`: the headset's picture of itself is a new one only this often (seconds), as with a stream that struggles.
    fn looks(seconds: f64, late: f64, stops: f64, dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
        let sits = Rigid { q: exp([0.7, 0.0, 0.0]), t: [0.03, 0.12, 0.05] };
        let (space, _) = truth();
        let head = |t: f64| {
            let t = if stops > 0.0 { (t / stops).floor() * stops } else { t };
            Rigid {
            q: quat_mul(exp([0.0, 0.7 * (0.9 * t).sin(), 0.0]), exp([0.45 * (1.4 * t).sin(), 0.0, 0.0])),
            t: [0.05 * t.sin(), 1.65, 0.03 * (1.7 * t).sin()],
            }
        };
        let mut rough = |r: Rigid, by: f64| Rigid { q: quat_mul(r.q, exp(std::array::from_fn(|_| (dice.next() - 0.5) * 3.4 * by * 2.0))), t: r.t.map(|x| x + (dice.next() - 0.5) * 3.4 * by) };
        let mut out = (Vec::new(), Vec::new());
        for i in 0..(seconds * 72.0) as usize {
            let at = i as f64 / 72.0;
            out.0.push(Seen { at, pose: head(at) });
            out.1.push(Seen { at, pose: rough(space.inverse().then(&head(at - late).then(&sits)), 4e-4) });
        }
        out
    }

    #[test]
    fn looking_around_is_enough_to_find_the_tracker_on_the_headset() {
        // No delay, the longest one, and a stream that struggles most.
        for (seed, late, stops) in [(51, 0.0, 0.0), (53, 0.03, 0.0), (57, 0.02, 0.1)] {
            let mut l = LineUp::default();
            l.start(0.0);
            let start = play(&mut l, 0.0, 1, &drawn(16.0, 0.0, TURN, NOISE, &mut Dice(seed)), |_, _| {});
            assert!(matches!(l.step(), Step::Lined { .. }));
            l.set_follow(true);
            let mut found = None;
            play(&mut l, start + 0.5, 0, &looks(25.0, late, stops, &mut Dice(seed)), |l, now| {
                if found.is_none() && matches!(l.follow(), Some(Follow::Steady { .. })) {
                    found = Some(now - start);
                }
            });
            assert!(found.is_some_and(|t| t < 25.0), "late {late} stops {stops}: found {found:?} {:?} {:?}", l.follow(), l.on_head);
        }
    }

    #[test]
    fn a_tracker_that_sleeps_leaves_the_room_where_it_was() {
        let (mut l, start) = followed();
        let before = l.kept().unwrap().space;
        let (a, _) = drawn(10.0, 0.0, TURN, NOISE, &mut Dice(35));
        for s in &a {
            l.feed(0, Seen { at: start + 0.5 + s.at, ..*s });
            l.turn(start + 0.5 + s.at, &room());
        }
        assert_eq!(l.kept().unwrap().space, before);
        assert_eq!(l.follow(), Some(Follow::Looking));
    }

    #[test]
    fn following_finds_the_tracker_on_the_headset_by_itself_and_undo_ends_it() {
        let mut l = LineUp::default();
        l.set_follow(true);
        play(&mut l, 0.0, 0, &drawn(25.0, 0.01, TURN, NOISE, &mut Dice(36)), |_, _| {});
        assert!(matches!(l.follow(), Some(Follow::Steady { .. })), "{:?}", l.follow());
        assert!(off(&l, &truth().0) < 0.012, "{}", off(&l, &truth().0));
        l.set_follow(false);
        assert!(l.follow().is_none() && l.moves(&room()).is_some(), "off, it stays where it is");
        l.set_follow(true);
        l.undo();
        play(&mut l, 100.0, 0, &drawn(25.0, 0.01, TURN, NOISE, &mut Dice(37)), |_, _| {});
        assert_eq!((l.follow(), l.moves(&room())), (None, None), "what was undone does not come back by itself");
    }
}
