//! Lining the trackers up with the headset, on the overlay's side: which devices SteamVR has, what was asked, and a thread of
//! its own that reads the driver's poses a hundred times a second and gives it where the second system goes. A frame that
//! takes long so never costs a reading, and measuring never costs a frame.
//!
//! The line-up is kept in a file and used again at the next start. Whatever ends the overlay ends it: the driver puts every
//! device back where its own system has it (`orbiters_smooth::space`).

use crate::vr_space::shaking::{Shaken, Shaking};
use super::space_aside::{Aside, Both};
use super::space_beside::{Beside, Ours, Turn};
use super::space_live::{self, Live};
use super::space_profile::{self, Profile, Theirs};
use crate::vr_space::{Advice, Ask, Calibration, Follow, Other, SpaceStatus};
use orbiters_core::locks::*;
use orbiters_openvr as vr;
use orbiters_smooth::calibrate::{angle, length, Rigid, Seen};
use orbiters_smooth::jump::{self, Watch};
use orbiters_smooth::lineup::{self, Device, Kept, Kind, LineUp, OnHead, Step};
use orbiters_smooth::space::SpaceBlock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const DEVICES_EVERY: Duration = Duration::from_secs(1);
/// A followed line-up is written this often at most.
const WRITE_EVERY: f64 = 60.0;
/// SteamVR's driver answers well within this of the overlay's start; later it is one from before this version, or turned off.
const DRIVER_WITHIN: f64 = 6.0;
/// How often the devices are looked at for a jump: a person cannot tell a correction this much later from one at once.
const WATCH_EVERY: f64 = 0.02;
/// Once nothing has moved for so long they are looked at less often: a jump out of rest is seen as well, and the first of it brings the quick looks
/// back. With no device seen at all there is nothing to look at.
const RESTS: f64 = 10.0;
const REST_EVERY: Duration = Duration::from_millis(60);
const BLIND_EVERY: Duration = Duration::from_millis(250);
/// A device that stays within this is at rest, in metres and radians: less than a head that is worn does.
const STILL: (f64, f64) = (0.005, 0.01);
/// Nothing of another calibrator's found this long after its driver was turned off: there is none.
const NONE_LEFT: f64 = 20.0;

/// How often the other calibrator's own calibration is read: sooner than what it adds can be measured, so that a new one is known for one.
const PROFILE_EVERY: f64 = 0.5;

/// A device as SteamVR has it now.
#[derive(Clone, Copy, Debug)]
struct Shown {
    device: u32,
    at: Rigid,
    speed: f64,
    spin: f64,
}

/// A tracking space jumped.
#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    /// The headset's own space went by this: the play space is to go along.
    pub home: Option<Rigid>,
    /// How far things around the person went; unknown where nobody saw it.
    pub cm: Option<u16>,
    turned: u16,
    /// The trackers' line-up was moved along, or is known to be off now.
    pub carried: bool,
}

impl std::fmt::Display for Jump {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let which = if self.home.is_some() { "headset" } else { "trackers" }; // i18n: not shown (a log's line)
        match self.cm {
            Some(cm) => write!(f, "{which} {cm} cm, {} degrees, line-up moved along {}", self.turned, self.carried), // i18n: not shown (a log's line)
            None => write!(f, "while the headset was off, line-up off {}", self.carried), // i18n: not shown (a log's line)
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Placed {
    turn: [f64; 4],
    place: [f64; 3],
}

impl From<Rigid> for Placed {
    fn from(r: Rigid) -> Self {
        Self { turn: r.q, place: r.t }
    }
}
impl From<Placed> for Rigid {
    fn from(p: Placed) -> Self {
        Self { q: p.turn, t: p.place }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedHead {
    serial: String,
    sits: Placed,
    late: f64,
}

/// What the driver was told last, for whoever takes SteamVR's poses for true: a turn and a shift the trackers have had from it already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Put {
    /// The devices that are where SteamVR has them, a bit each: by this place, or by another calibrator that has them to itself (then there is no
    /// place). None: nothing is lined up, or it is known to be off.
    pub devices: u64,
    pub place: Rigid,
    /// Where the headset's own system had it just then: what the driver adds to every device (fast walk) is what it is shown beside that.
    pub head: Option<[f64; 3]>,
}
impl Default for Put {
    fn default() -> Self {
        Self { devices: 0, place: Rigid::IDENTITY, head: None }
    }
}
pub type LinedUp = Arc<Mutex<Put>>;

/// The file's content.
#[derive(Serialize, Deserialize)]
struct Saved {
    systems: [String; 2],
    space: Placed,
    within: f64,
    #[serde(default)]
    on_head: Option<SavedHead>,
    /// The calibration of another program this one was made over (its mark): as long as that has no newer one, this is what counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    over: Option<u64>,
}

fn saved(kept: &Kept, over: Option<u64>) -> Saved {
    let on_head = kept.on_head.clone().map(|h| SavedHead { serial: h.serial, sits: h.sits.into(), late: h.late });
    Saved { systems: kept.systems.clone(), space: kept.space.into(), within: kept.within, on_head, over }
}

fn read(path: &std::path::Path) -> Option<(Kept, Option<u64>)> {
    let s: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let on_head = s.on_head.map(|h| OnHead { serial: h.serial, sits: h.sits.into(), late: h.late });
    Some(Kept { systems: s.systems, space: s.space.into(), within: s.within, on_head }).filter(|k| k.space.finite() && k.within.is_finite() && k.on_head.as_ref().is_none_or(|h| h.sits.finite())).map(|k| (k, s.over))
}

fn write(path: &std::path::Path, kept: Option<&Kept>, over: Option<u64>) {
    let done = match kept {
        Some(kept) => serde_json::to_vec_pretty(&saved(kept, over)).map_err(std::io::Error::other).and_then(|bytes| orbiters_core::write_atomic(path, &bytes)),
        None => std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(e) = done {
        log_warn!("the trackers' line-up was not saved: {e}", e = e); // i18n: not shown (the log)
    }
}

/// What the overlay's turn tells the thread.
#[derive(Default)]
struct Told {
    devices: Arc<Vec<Device>>,
    /// What each is worn as.
    roles: Arc<Vec<(u32, String)>>,
    other: Other,
    /// What SteamVR shows, while it is asked for.
    shown: Vec<Shown>,
    follow: bool,
    mend: bool,
    asks: Vec<Ask>,
    end: bool,
}

/// Whether anything moves, for how closely it is watched.
#[derive(Default)]
struct Rest {
    at: Vec<(u32, Rigid)>,
    since: f64,
}

impl Rest {
    fn look(&mut self, now: f64, devices: &[Device], seen: impl Fn(u32) -> Option<Seen>) {
        let is: Vec<(u32, Rigid)> = devices.iter().filter(|d| d.kind != Kind::Fixed).filter_map(|d| Some((d.index, seen(d.index)?.pose))).collect();
        let near = |a: &Rigid, b: &Rigid| length(std::array::from_fn(|k| a.t[k] - b.t[k])) < STILL.0 && angle(a.q, b.q) < STILL.1;
        if is.len() != self.at.len() || is.iter().zip(&self.at).any(|(a, b)| a.0 != b.0 || !near(&a.1, &b.1)) {
            (self.at, self.since) = (is, now);
        }
    }

    /// How soon they are looked at again.
    fn next(&self, now: f64) -> Duration {
        if self.at.is_empty() {
            BLIND_EVERY
        } else if now - self.since > RESTS {
            REST_EVERY
        } else {
            Duration::from_secs_f64(WATCH_EVERY)
        }
    }
}

/// The measuring itself, one tick at a time.
struct Engine {
    line: LineUp,
    path: Option<PathBuf>,
    began: f64,
    given: Option<(u64, Rigid)>,
    /// [`Self::given`], for the avatar's thread.
    lined: LinedUp,
    kept: Option<Kept>,
    written: f64,
    /// The follow setting as it was last told: undo ends following, and only turning it on again starts it.
    follow_told: bool,
    watch: Watch,
    watched: f64,
    rest: Rest,
    jumps: Vec<Jump>,
    other: Other,
    aside: Aside,
    /// Since when nothing of another calibrator's was found.
    nothing: Option<f64>,
    trying: Option<Trying>,
    beside: Beside,
    /// What it has of its own for these devices.
    theirs: Theirs,
    /// What SteamVR shows is to be known, for what it adds.
    looks: bool,
    /// Its calibration that ours was made over, and as that is written down.
    over: Option<u64>,
    over_kept: Option<u64>,
    /// Another calibrator had the trackers since this began: what it left is measured before ours goes on.
    had: bool,
    /// Where the trackers are thought to be while something is measured, for the eyes.
    live: Option<Live>,
}

/// A shake as the log may keep it: numbers only.
struct Numbers(lineup::Report);

impl std::fmt::Display for Numbers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl orbiters_core::app_log::Plain for Numbers {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// N4N0's line-up made while another calibrator runs: undone, what there was before comes back.
struct Trying {
    before: Option<Kept>,
    /// Nothing was measured to its end yet: the other's stays on until then.
    first: bool,
    /// The last one asked for is measured.
    ended: bool,
}

/// What a tick goes by.
#[derive(Clone, Copy)]
struct Now<'a> {
    devices: &'a [Device],
    follow: bool,
    mend: bool,
    other: Other,
    profile: &'a Profile,
    shown: &'a [Shown],
    asks: &'a [Ask],
}

/// A jump is of two tracking systems: with one, a headset recentred is what the person asked for.
fn two_systems(devices: &[Device]) -> bool {
    let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
    home.is_some() && devices.iter().any(|d| d.kind != Kind::Fixed && Some(d.system.as_str()) != home)
}

/// Those of another system than the headset's, a bit each; base stations are none.
fn others(devices: &[Device]) -> u64 {
    let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
    devices.iter().filter(|d| d.kind != Kind::Fixed && Some(d.system.as_str()) != home && d.index < 64).fold(0, |m, d| m | 1 << d.index)
}

impl Engine {
    fn new(path: Option<PathBuf>, now: f64) -> Self {
        let (kept, over) = path.as_deref().and_then(read).map_or((None, None), |(kept, over)| (Some(kept), over));
        Self { line: LineUp::new(kept.clone()), path, began: now, given: None, lined: LinedUp::default(), kept, written: now, follow_told: false, watch: Watch::default(), watched: f64::MIN, rest: Rest::default(), jumps: Vec::new(), other: Other::None, aside: Aside::default(), nothing: None, trying: None, beside: Beside::default(), theirs: Theirs::Unknown, looks: false, over, over_kept: over, had: false, live: None }
    }

    /// One tick; how soon it wants the next.
    fn tick(&mut self, now: f64, block: &SpaceBlock, Now { devices, follow, mend, other, profile, shown, asks }: Now<'_>) -> Duration {
        self.is_there(other);
        if other.on() && !two_systems(devices) {
            // One system: there is nothing of anybody's to line up.
            self.line.cancel();
            self.looks = false;
            self.leave(now, block, 0);
            block.looking.store(0, std::sync::atomic::Ordering::Release);
            return Duration::from_millis(500);
        }
        let turn = if other.on() { self.beside_turn(now, profile.theirs(devices)) } else { Turn::Nobody };
        // It is there, and may have the trackers.
        let on = turn != Turn::Nobody;
        for ask in asks {
            let calibrate = matches!(ask, Ask::Calibrate | Ask::Shake | Ask::QuickShake);
            if calibrate && on && self.moves_by_itself(now) {
                continue; // Ours would be corrected away.
            }
            if calibrate && on && self.trying.is_none() {
                self.trying = Some(Trying { before: self.line.kept().cloned(), first: !self.beside.ours(), ended: false });
            }
            if let Some(trying) = self.trying.as_mut().filter(|_| calibrate) {
                trying.ended = false;
            }
            match ask {
                Ask::Calibrate => self.line.start(now),
                Ask::Shake => self.line.start_shakes(now, false),
                Ask::QuickShake => self.line.start_shakes(now, true),
                Ask::Cancel if self.trying.as_ref().is_some_and(|t| t.first) => self.stop_trying(),
                Ask::Undo if on => {
                    // The other one's is what counts again.
                    self.over = None;
                    self.beside.let_go();
                    self.stop_trying();
                }
                Ask::ShakesDone => self.line.end_shakes(),
                Ask::Cancel => self.line.cancel(),
                Ask::Undo => self.line.undo(),
                Ask::UndoJump => self.line.undo_jump(),
                _ => {}
            }
        }
        if follow != self.follow_told {
            self.follow_told = follow;
            self.line.set_follow(follow);
        }
        if turn == Turn::Theirs && self.trying.is_none() {
            // Two would add up: it has the trackers, and this holds nothing.
            self.line.cancel();
            self.leave(now, block, others(devices));
            self.keep(now, false);
            block.looking.store(u32::from(self.looks), std::sync::atomic::Ordering::Release);
            if self.looks {
                self.look_at_theirs(now, block, devices, shown);
            }
            return Duration::from_millis(if self.looks { 20 } else { 500 });
        }
        let poses = self.line.needs_poses();
        let watching = mend && !on && two_systems(devices);
        let theirs = self.wants_shown();
        block.looking.store(u32::from(poses || watching || theirs), std::sync::atomic::Ordering::Release);
        if watching && !self.line.measures() {
            if now - self.watched >= WATCH_EVERY || now < self.watched {
                self.watched = now;
                self.look_for_a_jump(now, block, devices);
            }
        } else {
            (self.watch, self.rest) = (Watch::default(), Rest::default());
        }
        if poses {
            for d in devices {
                if let Some(seen) = block.seen(d.index).filter(|s| now - s.at < 1.0) {
                    self.line.feed(d.index, seen);
                }
            }
        }
        self.line.turn(now, devices);
        self.keep_shakes();
        if let Some(trying) = self.trying.as_mut().filter(|t| !t.ended && !self.line.measures() && matches!(self.line.step(), Step::Lined { .. })) {
            (trying.first, trying.ended) = (false, true);
            // Newer than what the other one has now.
            if let Theirs::Calibrated(mark) = self.theirs {
                self.over = Some(mark);
            }
        }
        if theirs {
            self.look_at_theirs(now, block, devices, shown);
        }
        self.look_live(now, devices);
        let mut place = self.place(devices);
        // Not before the eyes have it there: the marks arrive first.
        if let Some(live) = self.live.as_mut() {
            if place == self.given {
                live.nothing_waits();
            } else if !live.arrived(now) {
                place = self.given;
            }
        }
        self.give(now, block, place);
        if self.given.is_none() {
            // (Not known yet whose they are: as SteamVR has them.)
            self.lined.locked().devices = if on { others(devices) } else { 0 };
        }
        self.keep(now, false);
        if watching && !poses && !theirs && self.live.is_none() {
            return self.rest.next(now);
        }
        Duration::from_millis(if poses { 10 } else if theirs || self.live.is_some() { 20 } else { 250 })
    }

    /// Every reading since the last tick, as [`Reader`] has them: the block holds each device's last only.
    fn read(&mut self, readings: Vec<(u32, Seen)>) {
        readings.into_iter().for_each(|(device, seen)| self.line.feed(device, seen));
    }

    /// Each shake that ended: a line in the log, and its poses in a small file beside the line-up, to play again where one goes
    /// wrong. It never leaves this computer.
    fn keep_shakes(&mut self) {
        let shakes: Vec<Numbers> = self.line.reports().into_iter().map(Numbers).collect();
        for shake in &shakes {
            log_info!("a tracker shaken: {shake}", shake = shake); // i18n: not shown (the log)
        }
        let shakes: Vec<_> = shakes.into_iter().map(|s| s.0).filter(lineup::kept::worth).collect();
        let Some(path) = self.path.as_ref().filter(|_| !shakes.is_empty()).map(|p| p.with_file_name("vr-shakes.json")) else { return };
        let file = std::fs::read_to_string(&path).unwrap_or_default();
        if let Err(e) = orbiters_core::write_atomic(&path, lineup::kept::with(&file, &shakes).as_bytes()) {
            log_warn!("the last shakes were not saved: {e}", e = e); // i18n: not shown (the log)
        }
    }

    /// Another calibrator came, was turned off, or is on again.
    fn is_there(&mut self, other: Other) {
        if other == self.other {
            return;
        }
        let (was, is) = (self.other.on(), other.on());
        self.other = other;
        self.nothing = None;
        self.had |= is;
        if is && !was {
            self.aside = Aside::default();
        }
        if was && !is {
            // Ours is what there is now: what was tried stays, and is written down.
            self.trying = None;
            self.looks = false;
        }
        if is != was {
            self.beside = Beside::default();
        }
    }

    /// Whose the trackers are now, by what the other one has of its own for them.
    fn beside_turn(&mut self, now: f64, theirs: Theirs) -> Turn {
        if self.beside.is_another(theirs) {
            self.aside.anew(now);
        }
        self.theirs = theirs;
        let ours = Ours { made: self.trying.as_ref().is_some_and(|t| !t.first), over: self.over, on: self.given.is_some() };
        let turn = self.beside.turn(now, theirs, ours, self.aside.adds());
        match turn {
            Turn::Anew(new) => self.made_anew(&new),
            // Nothing of theirs is there: what was made here is as any other.
            Turn::Nobody => self.trying = None,
            _ => {}
        }
        // (Its own from now on, ours is taken off this turn: nothing depends on what it adds any more.)
        let ours = Ours { on: ours.on && turn != Turn::Theirs, ..ours };
        self.looks = self.trying.is_some() || self.beside.looks(now, theirs, ours, self.aside.adds());
        turn
    }

    /// It was calibrated with ours on, and measured the trackers through it: what the two come to is what holds from now on.
    fn made_anew(&mut self, theirs: &Rigid) {
        let Some(((_, place), kept)) = self.given.zip(self.line.kept().cloned()) else { return };
        // (One followed by a tracker on the headset goes by that tracker.)
        if self.line.follow().is_none() {
            self.line = LineUp::new(Some(Kept { space: theirs.then(&place), ..kept }));
            self.follow_told = false;
        }
        self.trying = None;
        self.over = if let Theirs::Calibrated(mark) = self.theirs { Some(mark) } else { None };
        log_info!("the other calibrator was calibrated anew with N4N0's line-up on: the two together are kept"); // i18n: not shown (the log)
    }

    /// It corrects the trackers all the time: nothing measured here would stay.
    fn moves_by_itself(&self, now: f64) -> bool {
        self.other.on() && !self.beside.nobody() && (self.theirs == Theirs::Continuous || self.aside.changes(now))
    }

    /// Nothing of ours is on; `devices` are where SteamVR has them all the same, for the avatar.
    fn leave(&mut self, now: f64, block: &SpaceBlock, devices: u64) {
        self.live = None;
        self.give(now, block, None);
        self.lined.locked().devices = devices;
    }

    fn can_undo(&self) -> bool {
        if self.other.on() && !self.beside.nobody() { self.trying.as_ref().is_some_and(|t| !t.first) || self.beside.ours() } else { self.line.can_undo() }
    }

    fn stop_trying(&mut self) {
        if let Some(trying) = self.trying.take() {
            self.line = LineUp::new(trying.before);
            self.follow_told = false;
        }
    }

    /// Whether what SteamVR shows is to be known: what another calibrator's driver adds is measured by it.
    fn wants_shown(&self) -> bool {
        match self.other {
            Other::On | Other::Refused => self.looks,
            Other::Off => self.nothing.is_none_or(|since| since > f64::MIN),
            Other::None | Other::Waits => false,
        }
    }

    fn look_at_theirs(&mut self, now: f64, block: &SpaceBlock, devices: &[Device], shown: &[Shown]) {
        let Some(head) = devices.iter().find(|d| d.kind == Kind::Head) else { return };
        let shown = |i: u32| shown.iter().find(|s| s.device == i);
        let seen = |i: u32| block.seen(i).filter(|s| now - s.at < 0.1).map(|s| s.pose);
        let Some((here, was)) = shown(head.index).zip(seen(head.index)) else { return };
        if here.speed > 0.15 {
            return;
        }
        // The walk moves the headset with everything else.
        let walk: [f64; 3] = std::array::from_fn(|k| here.at.t[k] - was.t[k]);
        let walk = if length(walk) < 0.005 { [0.0; 3] } else { walk };
        let both = devices.iter().filter(|d| d.system != head.system && d.kind != Kind::Fixed).filter_map(|d| {
            let (is, raw) = shown(d.index).zip(seen(d.index))?;
            let mut sent = block.place_of(d.index).map_or(raw, |place| place.then(&raw));
            (0..3).for_each(|k| sent.t[k] += walk[k]);
            Some(Both { shown: is.at, sent, speed: is.speed, spin: is.spin })
        });
        self.aside.look(now, both);
        // Turned off in another session, there is nothing to look for all day.
        self.nothing = match (self.aside.is(), self.nothing) {
            (Some(&Rigid::IDENTITY), None) => Some(now),
            (Some(&Rigid::IDENTITY), Some(since)) if now - since > NONE_LEFT => Some(f64::MIN),
            (Some(&Rigid::IDENTITY), since) => since,
            _ => None,
        };
    }

    /// Where the trackers go: our line-up, over what another calibrator's driver still adds.
    fn place(&self, devices: &[Device]) -> Option<(u64, Rigid)> {
        let ours = self.line.moves(devices);
        let theirs = self.aside.is();
        let over = |ours: Option<(u64, Rigid)>, theirs: &Rigid| {
            if *theirs == Rigid::IDENTITY {
                return ours;
            }
            let home = &devices.iter().find(|d| d.kind == Kind::Head)?.system;
            // Base stations are left out: the other one may not move them.
            let mask = devices.iter().filter(|d| d.system != *home && d.kind != Kind::Fixed && d.index < 64).fold(0u64, |m, d| m | 1 << d.index);
            let (mask, space) = ours.map_or((mask, Rigid::IDENTITY), |(m, space)| (m & mask, space));
            (mask != 0).then(|| (mask, theirs.inverse().then(&space)))
        };
        match self.other {
            Other::On | Other::Refused if self.beside.nobody() => ours,
            // As that was when ours went on: one that corrects all the time is not chased.
            Other::On | Other::Refused => self.beside.over().and_then(|theirs| ours.and_then(|o| over(Some(o), theirs))),
            Other::Off => match theirs {
                Some(theirs) => over(ours, theirs),
                None if self.had => None,
                None => ours,
            },
            Other::None | Other::Waits => ours,
        }
    }

    /// What is left of another calibrator's under ours, where that is known.
    fn under(&self) -> Option<Rigid> {
        match self.other {
            Other::None | Other::Waits => Some(Rigid::IDENTITY),
            Other::Off => self.aside.is().copied().or((!self.had).then_some(Rigid::IDENTITY)),
            Other::On | Other::Refused => self.beside.nobody().then_some(Rigid::IDENTITY),
        }
    }

    /// Where the marks go: from where the trackers are shown to where the measure has them, and a moment longer once it is over. Beside another
    /// calibrator there are none: where that one has the trackers is not known until the end.
    fn look_live(&mut self, now: f64, devices: &[Device]) {
        let Some(under) = self.under() else { return self.live = None };
        let guess = self.line.guess(devices);
        if guess.is_none() && self.live.is_none() {
            return;
        }
        let place = |given: Option<(u64, Rigid)>| under.then(&given.map_or(Rigid::IDENTITY, |g| g.1));
        let is = place(self.given);
        let live = self.live.get_or_insert_with(|| Live::new(is, is, now));
        let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
        live.trackers = devices.iter().filter(|d| d.kind == Kind::Tracker && Some(d.system.as_str()) != home && d.index < 64).fold(0, |m, d| m | 1 << d.index);
        match guess {
            Some(guess) => {
                live.goes(guess.space, guess.about, now);
                (live.held, live.done, live.ended) = (guess.held, guess.done, None);
            }
            None => {
                let to = self.line.moves(devices).map_or(Rigid::IDENTITY, |m| m.1);
                live.goes(to, live.way.about, now);
                live.held = None;
                live.ended.get_or_insert(now);
            }
        }
        if live.over(now) {
            self.live = None;
        }
    }

    fn look_for_a_jump(&mut self, now: f64, block: &SpaceBlock, devices: &[Device]) {
        let used = self.given.is_some();
        let space = self.line.kept().filter(|_| used).map(|k| k.space);
        let seen = |i: u32| block.seen(i).filter(|s| now - s.at < 1.0);
        self.rest.look(now, devices, seen);
        let noticed = self.watch.turn(now, devices, seen, space.as_ref());
        if let Some((metres, why)) = self.watch.missed() {
            log_info!("the headset leapt {cm:.0} cm, taken for no jump: {why}", cm = metres * 100.0, why = why); // i18n: not shown (the log)
        }
        let jump = match noticed {
            Some(jump::Noticed::Jump(j)) => {
                // One followed by a tracker on the headset is put right by that tracker.
                if used && self.line.follow().is_none() {
                    self.line.jumped(j.home, &j.by);
                }
                let turned = (2.0 * j.by.q[1].atan2(j.by.q[0])).to_degrees().abs();
                Jump { home: j.home.then_some(j.by), cm: Some((j.metres * 100.0).round().clamp(1.0, 9999.0) as u16), turned: turned.min(360.0 - turned).round() as u16, carried: used }
            }
            Some(jump::Noticed::Adrift) if used && self.line.follow().is_none() => {
                self.line.set_adrift();
                // (The avatar places them by the person until they are lined up again.)
                self.lined.locked().devices = 0;
                Jump { home: None, cm: None, turned: 0, carried: true }
            }
            _ => return,
        };
        self.jumps.push(jump);
    }

    fn give(&mut self, now: f64, block: &SpaceBlock, moves: Option<(u64, Rigid)>) {
        if moves != self.given {
            self.aside.sent_anew(now);
            let (devices, place) = moves.unwrap_or((0, Rigid::IDENTITY));
            // (Before the poses are elsewhere.)
            let head = block.seen(0).filter(|s| now - s.at < 0.1).map(|s| s.pose.t);
            *self.lined.locked() = Put { devices, place, head };
            block.put(devices, &place);
            self.given = moves;
            if let Some((under, live)) = self.under().zip(self.live.as_mut()) {
                live.gave(under.then(&place), now);
            }
        }
    }

    /// Writes the line-up: at once when it is another one, now and then while it is followed.
    fn keep(&mut self, now: f64, last: bool) {
        if self.other.on() && !self.beside.nobody() && (self.over.is_none() && self.over_kept.is_none() || self.trying.as_ref().is_some_and(|t| t.first)) {
            return; // Nothing says that it is newer than the other one's.
        }
        let is = self.line.kept();
        if is == self.kept.as_ref() && self.over == self.over_kept {
            return;
        }
        let same = |a: &Kept, b: &Kept| a.systems == b.systems && a.on_head == b.on_head && a.within == b.within;
        if !last && self.over == self.over_kept && now - self.written < WRITE_EVERY && is.zip(self.kept.as_ref()).is_some_and(|(a, b)| same(a, b)) {
            return;
        }
        (self.kept, self.over_kept) = (is.cloned(), self.over);
        self.written = now;
        if let Some(path) = &self.path {
            write(path, self.kept.as_ref(), self.over);
        }
    }

    fn calibration(&self, now: f64, driver: bool, devices: &[Device], roles: &[(u32, String)]) -> Calibration {
        let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
        let others = devices.iter().any(|d| d.kind != Kind::Fixed && Some(d.system.as_str()) != home);
        let beside = self.other.on() && !self.beside.nobody();
        if beside && others && self.moves_by_itself(now) && !self.line.measures() {
            return Calibration::OtherMoves;
        }
        let newer = matches!(self.theirs, Theirs::Calibrated(mark) if self.over == Some(mark));
        if beside && self.trying.is_none() && !(others && (newer || self.beside.ours())) {
            return Calibration::OtherCalibrator;
        }
        if !driver {
            return if now - self.began < DRIVER_WITHIN { Calibration::Absent } else { Calibration::Restart };
        }
        if home.is_none() || !others {
            return if devices.iter().any(|d| d.kind == Kind::Tracker) { Calibration::OneSystem } else { Calibration::NoTracker };
        }
        let mm = |m: f64| (m * 1000.0).round().clamp(1.0, 999.0) as u16;
        match (self.line.step(), self.line.follow()) {
            (Step::Looking, _) => Calibration::Looking,
            (Step::Measuring { done, within, advice }, _) => Calibration::Measuring {
                done: done as f32,
                within_mm: within.map(mm),
                advice: match advice {
                    lineup::Advice::GoOn => Advice::GoOn,
                    lineup::Advice::TurnMore => Advice::TurnMore,
                    lineup::Advice::Slower => Advice::Slower,
                    lineup::Advice::Tighter => Advice::Tighter,
                },
            },
            (Step::Shaking(s), _) => {
                let role = |i: u32| roles.iter().find(|(d, _)| *d == i).map(|(_, role)| role.clone()).unwrap_or_default();
                let moves = |d: &&Device| d.kind == Kind::Tracker && Some(d.system.as_str()) != home;
                Calibration::Shaking(Shaking {
                    quick: self.line.quick(),
                    held: s.held.map(role),
                    done: s.done as f32,
                    loose: s.loose,
                    trackers: devices.iter().filter(moves).map(|d| (role(d.index), s.taken & 1 << d.index != 0)).collect(),
                    within_mm: s.within.map(mm),
                    so_far_mm: s.so_far.map(mm),
                    last: s.last.map(|last| match last {
                        lineup::Shaken::Good => Shaken::Good,
                        lineup::Shaken::WasRight => Shaken::WasRight,
                        lineup::Shaken::Loose => Shaken::Loose,
                        lineup::Shaken::Lost => Shaken::Lost,
                        lineup::Shaken::Little => Shaken::Little,
                    }),
                })
            }
            (Step::Failed, _) => Calibration::Failed,
            (_, Some(follow)) => Calibration::Following(match follow {
                lineup::Follow::Looking => Follow::Looking,
                lineup::Follow::NoneFixed => Follow::NoneFixed,
                lineup::Follow::Steady { within } => Follow::Steady { within_mm: mm(within) },
                lineup::Follow::Slipped => Follow::Slipped,
            }),
            (Step::Lined { .. }, None) if beside && self.given.is_none() => Calibration::Settling,
            (Step::Lined { within, .. }, None) if beside => Calibration::Trying { within_mm: mm(within), kept: newer },
            // Kept, but for another headset or other trackers than those here now.
            (Step::Lined { .. }, None) if self.given.is_none() => Calibration::Ready,
            (Step::Lined { within, .. }, None) => Calibration::Lined { within_mm: mm(within) },
            (Step::Rest, None) => Calibration::Ready,
        }
    }
}

#[derive(Default)]
struct Shared {
    told: Mutex<Told>,
    wake: Condvar,
    said: Mutex<(Calibration, bool)>,
    /// Those the overlay has not heard of yet, and whether they are looked for.
    jumps: Mutex<(Vec<Jump>, bool)>,
    /// What SteamVR shows is asked for.
    wants_shown: std::sync::atomic::AtomicBool,
    /// The marks, while there are any.
    live: Mutex<Option<space_live::Told>>,
    lined: LinedUp,
}

/// The overlay's hold on it. Dropped: every device is back where its own system has it before this returns.
pub struct SpaceLines {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    devices_read: Option<Instant>,
}

impl SpaceLines {
    /// Starts it; without the shared memory (never seen) there is no calibration, and nothing else changes.
    #[cfg(windows)]
    pub fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let thread = std::thread::Builder::new().name("vr space".into()).spawn(move || run(&theirs)).map_err(|e| log_warn!("the space calibration did not start: {e}", e = e)).ok(); // i18n: not shown (the log)
        Self { shared, thread, devices_read: None }
    }
    #[cfg(not(windows))]
    pub fn start() -> Self {
        Self { shared: Arc::default(), thread: None, devices_read: None }
    }

    /// The overlay's turn: what SteamVR has now, the setting, what was asked.
    pub fn turn(&mut self, steamvr: &vr::Client, other: Other, follow: bool, mend: bool, ask: Option<Ask>, now: Instant) {
        let read = self.devices_read.is_none_or(|t| now.saturating_duration_since(t) >= DEVICES_EVERY).then(|| (devices(steamvr), roles(steamvr)));
        let shown = self.shared.wants_shown.load(std::sync::atomic::Ordering::Relaxed).then(|| shown(steamvr));
        let mut told = self.shared.told.locked();
        let mut wake = false;
        if let Some((devices, roles)) = read {
            self.devices_read = Some(now);
            wake = *told.devices != devices;
            (told.devices, told.roles) = (Arc::new(devices), Arc::new(roles));
        }
        if let Some(shown) = shown {
            // Read again at once: the two ends of a pose are compared as they were at one time.
            told.shown = shown;
            wake = true;
        }
        wake |= told.other != other;
        told.other = other;
        wake |= told.follow != follow || told.mend != mend;
        (told.follow, told.mend) = (follow, mend);
        if let Some(ask @ (Ask::Calibrate | Ask::Shake | Ask::QuickShake | Ask::ShakesDone | Ask::Cancel | Ask::Undo | Ask::UndoJump)) = ask {
            told.asks.push(ask);
            wake = true;
        }
        drop(told);
        if wake {
            self.shared.wake.notify_all();
        }
    }

    /// The jumps since the last turn.
    pub fn jumps(&self) -> Vec<Jump> {
        std::mem::take(&mut self.shared.jumps.locked().0)
    }

    /// Jumps are looked for now: where the room is is to be remembered.
    pub fn watching(&self) -> bool {
        self.shared.jumps.locked().1
    }

    /// Something is being measured, a shake included: nothing may move the space meanwhile.
    pub fn measuring(&self) -> bool {
        matches!(self.shared.said.locked().0, Calibration::Measuring { .. } | Calibration::Shaking(_))
    }

    /// The person does something else now: what the shaken trackers said stays, and no further one is waited for.
    pub fn end_shaking(&self) {
        let ask = match &self.shared.said.locked().0 {
            Calibration::Shaking(s) if s.taken() > 0 => Ask::ShakesDone,
            Calibration::Shaking(_) => Ask::Cancel,
            _ => return,
        };
        self.shared.told.locked().asks.push(ask);
        self.shared.wake.notify_all();
    }

    /// Where the trackers are thought to be, while that is measured and a moment after.
    pub fn live(&self) -> Option<space_live::Told> {
        self.shared.live.locked().clone().filter(|t| t.at.elapsed() < space_live::BELIEVED)
    }

    /// What the driver has lined up, as it is told: for the thread that draws the avatar.
    pub fn lined_up(&self) -> LinedUp {
        self.shared.lined.clone()
    }

    /// Fills its part of what the surfaces show.
    pub fn say(&self, status: &mut SpaceStatus) {
        (status.calibration, status.undo) = self.shared.said.locked().clone();
    }
}

impl Drop for SpaceLines {
    fn drop(&mut self) {
        self.shared.told.locked().end = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn shown(steamvr: &vr::Client) -> Vec<Shown> {
    let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
    steamvr.poses(vr::Universe::Raw, &mut poses);
    let long = |v: [f32; 3]| length(v.map(f64::from));
    (0u32..)
        .zip(&poses)
        .filter(|(_, p)| p.pose_is_valid && p.device_is_connected && p.tracking_result == 200)
        .filter_map(|(device, p)| Some(Shown { device, at: super::space_mend::rigid(&p.device_to_absolute)?, speed: long(p.velocity), spin: long(p.angular_velocity) }))
        .collect()
}

/// Where each tracker is worn, as SteamVR's tracker settings have it.
fn roles(steamvr: &vr::Client) -> Vec<(u32, String)> {
    (0..vr::MAX_DEVICES as u32)
        .filter(|&i| steamvr.is_connected(i) && steamvr.device_class(i) == vr::DeviceClass::GenericTracker)
        .map(|i| (i, vr::role_name(vr::DeviceClass::GenericTracker, vr::ControllerRole::Invalid, steamvr.string_property(i, vr::prop::CONTROLLER_TYPE).as_deref())))
        .collect()
}

fn devices(steamvr: &vr::Client) -> Vec<Device> {
    (0..vr::MAX_DEVICES as u32)
        .filter(|&i| steamvr.is_connected(i))
        .filter_map(|index| {
            let kind = match steamvr.device_class(index) {
                vr::DeviceClass::Hmd => Kind::Head,
                vr::DeviceClass::Controller => Kind::Hand,
                vr::DeviceClass::GenericTracker => Kind::Tracker,
                // A base station goes with the trackers it sees.
                vr::DeviceClass::TrackingReference => Kind::Fixed,
                _ => return None,
            };
            let system = steamvr.string_property(index, vr::prop::TRACKING_SYSTEM_NAME).filter(|s| !s.is_empty())?;
            Some(Device { index, kind, system, serial: steamvr.string_property(index, vr::prop::SERIAL_NUMBER).unwrap_or_default() })
        })
        .collect()
}

/// Reads every pose the driver gives while something is measured. The block holds each device's last pose only, a hand that shakes
/// goes centimetres between two of them, and the measuring thread has sums to do meanwhile: this one does nothing else.
#[derive(Default)]
struct Reader {
    /// The devices to read, one bit each; none: it rests.
    devices: std::sync::atomic::AtomicU64,
    end: std::sync::atomic::AtomicBool,
    read: Mutex<Vec<(u32, Seen)>>,
}

impl Reader {
    /// More than this waiting: nobody takes them.
    const MOST: usize = 60_000;

    fn run(&self, block: &SpaceBlock) {
        use std::sync::atomic::Ordering::Relaxed;
        let mut last = [0.0; 64];
        while !self.end.load(Relaxed) {
            let devices = self.devices.load(Relaxed);
            if devices == 0 {
                std::thread::park_timeout(Duration::from_millis(500));
                continue;
            }
            let fresh: Vec<(u32, Seen)> = (0..64u32).filter(|i| devices & 1 << i != 0).filter_map(|i| Some((i, block.seen(i).filter(|s| s.at - last[i as usize] > 0.003 || s.at < last[i as usize] - 1.0)?))).collect();
            if !fresh.is_empty() {
                fresh.iter().for_each(|(i, s)| last[*i as usize] = s.at);
                let mut read = self.read.locked();
                if read.len() < Self::MOST {
                    read.extend(fresh);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The reader ends with whoever it reads for, however that ends: it is waited for.
struct EndsWith<'a>(&'a Reader, std::thread::Thread);

impl Drop for EndsWith<'_> {
    fn drop(&mut self) {
        self.0.end.store(true, std::sync::atomic::Ordering::Relaxed);
        self.1.unpark();
    }
}

#[cfg(windows)]
fn run(shared: &Shared) {
    let link = match orbiters_smooth::space::SpaceLink::open() {
        Ok(link) => link,
        Err(e) => {
            log_warn!("the space calibration has no memory to share: {e}", e = e); // i18n: not shown (the log)
            return;
        }
    };
    let reader = Reader::default();
    std::thread::scope(|scope| {
        let reading = scope.spawn(|| reader.run(link.block()));
        let _end = EndsWith(&reader, reading.thread().clone());
        // The driver's own clock: its readings and this thread's turns are on the same line.
        let now = || orbiters_smooth::win::micros() as f64 * 1e-6;
        let mut engine = Engine::new(Some(orbiters_core::paths::config_dir().join("vr-space.json")), now());
        engine.lined = shared.lined.clone();
        let mut wait = Duration::ZERO;
        let (mut profile, mut profile_read) = (Profile::Unknown, f64::MIN);
        loop {
            let (devices, roles, follow, mend, other, shown, asks, end) = {
                let mut told = shared.told.locked();
                if !wait.is_zero() && told.asks.is_empty() && !told.end {
                    told = shared.wake.wait_timeout(told, wait).unwrap_or_else(|e| e.into_inner()).0;
                }
                (told.devices.clone(), told.roles.clone(), told.follow, told.mend, told.other, std::mem::take(&mut told.shown), std::mem::take(&mut told.asks), told.end)
            };
            if end {
                break;
            }
            engine.read(std::mem::take(&mut *reader.read.locked()));
            if other.on() && now() - profile_read >= PROFILE_EVERY && two_systems(&devices) {
                (profile, profile_read) = (space_profile::read(), now());
            }
            // Nothing to say of a room whose devices were not read yet.
            wait = if devices.is_empty() { Duration::from_millis(250) } else { engine.tick(now(), link.block(), Now { devices: &devices, follow, mend, other, profile: &profile, shown: &shown, asks: &asks }) };
            let read = if engine.line.measures() { devices.iter().filter(|d| d.kind != Kind::Fixed && d.index < 64).fold(0, |m, d| m | 1 << d.index) } else { 0 };
            if reader.devices.swap(read, std::sync::atomic::Ordering::Relaxed) == 0 && read != 0 {
                reading.thread().unpark();
            }
            shared.wants_shown.store(!devices.is_empty() && engine.wants_shown(), std::sync::atomic::Ordering::Relaxed);
            let said = if devices.is_empty() { Calibration::Absent } else { engine.calibration(now(), link.driver(), &devices, &roles) };
            {
                let mut jumps = shared.jumps.locked();
                jumps.0.append(&mut engine.jumps);
                jumps.1 = mend && (!other.on() || engine.beside.nobody()) && link.driver() && two_systems(&devices);
            }
            *shared.live.locked() = engine.live.clone().map(|live| space_live::Told { live, now: now(), at: Instant::now() });
            *shared.said.locked() = (said, engine.can_undo());
        }
        engine.keep(now(), true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::space_profile::made_up;
    use orbiters_smooth::calibrate::{exp, length, quat_mul};
    use std::sync::atomic::Ordering;

    fn room() -> Vec<Device> {
        let d = |index, kind, system: &str| Device { index, kind, system: system.into(), serial: format!("{system}{index}") };
        vec![d(0, Kind::Head, "headset"), d(1, Kind::Hand, "headset"), d(4, Kind::Fixed, "stations"), d(5, Kind::Tracker, "stations")]
    }

    fn now<'a>(devices: &'a [Device], follow: bool, other: bool, asks: &'a [Ask]) -> Now<'a> {
        Now { devices, follow, mend: false, other: if other { Other::On } else { Other::None }, profile: &Profile::Unknown, shown: &[], asks }
    }

    fn truth() -> Rigid {
        Rigid { q: exp([0.0, 2.1, 0.0]), t: [1.0, 0.05, -2.0] }
    }

    fn block() -> Box<SpaceBlock> {
        // SAFETY: atomics only, zero is a value of each.
        unsafe { Box::new(std::mem::zeroed()) }
    }

    /// The driver says where a hand and the tracker in it are at `t`.
    fn wave(block: &SpaceBlock, t: f64) {
        let q = quat_mul(exp([0.0, 0.8 * (1.3 * t).sin(), 0.0]), quat_mul(exp([0.6 * (2.1 * t).sin(), 0.0, 0.0]), exp([0.0, 0.0, 0.5 * (1.7 * t).sin()])));
        let hand = Rigid { q, t: [0.25 * (1.5 * t).sin(), 1.2 + 0.12 * (3.0 * t).sin(), -0.4] };
        let sits = Rigid { q: exp([0.4, 0.0, 0.3]), t: [0.02, 0.05, 0.0] };
        block.saw(1, Some(&hand), (t * 1e6) as u64);
        block.saw(5, Some(&truth().inverse().then(&hand).then(&sits.inverse())), (t * 1e6) as u64);
    }

    fn calibrated(path: Option<PathBuf>) -> (Engine, Box<SpaceBlock>, f64) {
        let (mut e, b) = (Engine::new(path, 0.0), block());
        let mut t = 1.0;
        e.tick(t, &b, now(&room(), false, false, &[Ask::Calibrate]));
        while t < 25.0 && !matches!(e.line.step(), Step::Lined { .. }) {
            t += 0.01;
            wave(&b, t);
            e.tick(t, &b, now(&room(), false, false, &[]));
        }
        assert_eq!(b.looking.load(Ordering::Relaxed), 1);
        // The marks arrive, then the driver has it.
        let taken = t;
        while t < taken + 0.6 {
            t += 0.01;
            e.tick(t, &b, now(&room(), false, false, &[]));
        }
        (e, b, t)
    }

    #[test]
    fn a_calibration_reaches_the_driver_is_kept_and_undo_takes_it_off_at_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-vr-space-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vr-space.json");
        let (mut e, b, t) = calibrated(Some(path.clone()));
        assert!(matches!(e.calibration(t, true, &room(), &[]), Calibration::Lined { .. }), "{:?}", e.calibration(t, true, &room(), &[]));
        let p = [0.3, 0.4, 1.0];
        let miss = |r: Rigid| length(std::array::from_fn(|k| r.apply(p)[k] - truth().apply(p)[k]));
        assert!(miss(b.place_of(5).unwrap()) < 0.01 && b.place_of(4).is_some(), "the base station goes with its trackers");
        assert!(b.place_of(0).is_none() && b.place_of(1).is_none());
        assert_eq!(b.looking.load(Ordering::Relaxed), 0, "measured, the driver is left alone");

        // The next session starts with it, at once.
        let (mut again, b2) = (Engine::new(Some(path.clone()), 0.0), block());
        again.tick(0.0, &b2, now(&room(), false, false, &[]));
        assert!(miss(b2.place_of(5).unwrap()) < 0.01);
        assert!(matches!(again.calibration(0.0, true, &room(), &[]), Calibration::Lined { .. }));

        e.tick(t + 1.0, &b, now(&room(), false, false, &[Ask::Undo]));
        assert!(!b.moves_any() && !path.exists());
        assert_eq!(e.calibration(t + 1.0, true, &room(), &[]), Calibration::Ready);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_reader_gets_what_comes_between_two_ticks_and_rests_when_nothing_is_measured() {
        let (b, reader) = (block(), Reader::default());
        std::thread::scope(|s| {
            let reading = s.spawn(|| reader.run(&b));
            let _end = EndsWith(&reader, reading.thread().clone());
            b.saw(1, Some(&Rigid::IDENTITY), 1);
            std::thread::sleep(Duration::from_millis(30));
            assert!(reader.read.locked().is_empty(), "nothing is asked for");
            reader.devices.store(1 << 1, Ordering::Relaxed);
            reading.thread().unpark();
            for i in 1..=20u64 {
                b.saw(1, Some(&Rigid { t: [i as f64, 0.0, 0.0], ..Rigid::IDENTITY }), i * 10_000);
                let since = std::time::Instant::now();
                while reader.read.locked().len() < i as usize {
                    assert!(since.elapsed() < Duration::from_secs(20), "reading {i} never came");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let read = reader.read.locked();
        // Each once.
        assert!(read.len() == 20 && read.windows(2).all(|w| w[1].1.at > w[0].1.at), "{}", read.len());
    }

    /// Everything lies still: they are looked at less often, and a jump out of that rest is told as soon as anybody would notice it.
    #[test]
    fn at_rest_it_looks_seldom_and_still_sees_a_jump_at_once() {
        let (mut e, b) = (Engine::new(None, 0.0), block());
        let by = Rigid { q: exp([0.0, 0.8, 0.0]), t: [0.9, 0.0, -0.5] };
        let (mut t, mut looks, mut told) = (1.0_f64, 0, None);
        while t < 23.0 && told.is_none() {
            let home = |at: [f64; 3]| if t > 21.0 { by.then(&Rigid { t: at, ..Rigid::IDENTITY }) } else { Rigid { t: at, ..Rigid::IDENTITY } };
            // (Readings shake by half a millimetre.)
            let shakes = 0.0005 * (50.0 * t).sin();
            let us = (t * 1e6) as u64;
            b.saw(0, Some(&home([shakes, 1.1, 0.0])), us);
            b.saw(1, Some(&home([0.4, 1.0, shakes])), us);
            b.saw(5, Some(&Rigid { t: [2.0, 0.3, 1.0 + shakes], ..Rigid::IDENTITY }), us);
            let wait = e.tick(t, &b, Now { mend: true, ..now(&room(), false, false, &[]) });
            looks += i32::from((15.0..20.0).contains(&t));
            told = e.jumps.pop().map(|j| (t, j));
            t += wait.as_secs_f64();
        }
        assert!((20..100).contains(&looks), "{looks} looks in five seconds of rest");
        let (at, jump) = told.expect("it jumped");
        assert!(at < 21.5 && jump.home.is_some() && jump.cm.is_some_and(|cm| cm > 50), "after {:.2} s: {jump}", at - 21.0);
        // Nothing is seen: hardly ever.
        assert_eq!(e.tick(30.0, &b, Now { mend: true, ..now(&room(), false, false, &[]) }), BLIND_EVERY);
    }

    /// Shaken in the hand, a tracker is lined up; the headset's space jumps, and tracker and controller still agree; undone, they do not.
    #[test]
    fn a_shake_lines_up_and_a_jump_of_the_headset_carries_the_trackers_along() {
        let (mut e, b) = (Engine::new(None, 0.0), block());
        let mut room = room();
        room.push(Device { index: 2, kind: Kind::Hand, system: "headset".into(), serial: "right".into() });
        let shake = |t: f64| {
            let (w, s) = (std::f64::consts::TAU, f64::sin);
            Rigid { q: quat_mul(exp([0.35 * s(w * 3.1 * t), 0.0, 0.0]), exp([0.0, 0.3 * s(w * 2.3 * t), 0.25 * s(w * 3.7 * t)])), t: [0.2 + 0.05 * s(w * 3.0 * t), 1.2 + 0.04 * s(w * 2.6 * t), -0.4 + 0.04 * s(w * 3.4 * t)] }
        };
        let still = |t: f64| Rigid { q: [1.0, 0.0, 0.0, 0.0], t: [0.01 * (0.7 * t).sin(), 1.7, 0.0] };
        let sits = Rigid { q: exp([0.4, 0.0, 0.3]), t: [0.02, 0.05, 0.0] };
        let by = Rigid { q: exp([0.0, 0.8, 0.0]), t: [0.9, 0.0, -0.5] };
        let mut say = |e: &mut Engine, t: f64, hand: Rigid, jumped: bool, asks: &[Ask]| {
            let home = |r: Rigid| if jumped { by.then(&r) } else { r };
            let us = (t * 1e6) as u64;
            b.saw(0, Some(&home(still(t))), us);
            b.saw(1, Some(&home(hand)), us);
            b.saw(2, Some(&home(Rigid { t: [0.4, 1.0, 0.0], ..Rigid::IDENTITY })), us);
            b.saw(5, Some(&truth().inverse().then(&hand).then(&sits.inverse())), us);
            e.tick(t, &b, Now { devices: &room, follow: false, mend: true, other: Other::None, profile: &Profile::Unknown, shown: &[], asks });
        };
        let mut t = 1.0;
        say(&mut e, t, shake(t), false, &[Ask::Shake]);
        assert!(matches!(e.calibration(t, true, &room, &[(5, "waist".into())]), Calibration::Shaking(_)));
        while t < 8.0 && !matches!(e.line.step(), Step::Lined { .. }) {
            t += 0.01;
            say(&mut e, t, shake(t), false, &[]);
        }
        assert!(matches!(e.line.step(), Step::Lined { .. }) && t < 4.0, "the only tracker: done by itself, {t}");
        assert!(b.place_of(5).is_none(), "shown first: the marks are on their way");
        let taken = t;
        while t < taken + 0.6 {
            t += 0.01;
            say(&mut e, t, shake(t), false, &[]);
        }
        // How far the tracker is from the controller it is in, as SteamVR shows them.
        let miss = |t: f64, jumped: bool| {
            let there = b.place_of(5).unwrap().then(&truth().inverse().then(&still(t)));
            let is = if jumped { by.then(&still(t)) } else { still(t) };
            length(std::array::from_fn(|k| there.t[k] - is.t[k]))
        };
        assert!(miss(t, false) < 0.03, "{}", miss(t, false));
        let from = t;
        while t < from + 2.0 {
            t += 0.01;
            let still_hand = Rigid { t: [0.2, 1.2 + 0.02 * (2.0 * t).sin(), -0.4], ..Rigid::IDENTITY };
            say(&mut e, t, still_hand, t > from + 1.0, &[]);
        }
        let jumps = std::mem::take(&mut e.jumps);
        assert_eq!(jumps.len(), 1, "{jumps:?}");
        assert!(jumps[0].home.is_some() && jumps[0].carried && jumps[0].cm.is_some_and(|cm| cm > 50), "{}", jumps[0]);
        assert!(miss(t, true) < 0.05, "{}", miss(t, true));
        let still_hand = Rigid { t: [0.2, 1.2, -0.4], ..Rigid::IDENTITY };
        say(&mut e, t + 0.02, still_hand, true, &[Ask::UndoJump]);
        assert!(miss(t, true) > 0.5);
    }

    /// The owner: "live the trackers getting closer to their real location (and to the controllers we're shaking)", and no jump at the end.
    #[test]
    fn a_calibration_is_seen_live_and_the_driver_gets_it_once_the_marks_are_there() {
        for ask in [Ask::Calibrate, Ask::Shake] {
            let (mut e, b) = (Engine::new(None, 0.0), block());
            let mut t = 1.0;
            assert!(e.live.is_none());
            e.tick(t, &b, now(&room(), false, false, &[ask]));
            assert!(e.live.is_some(), "from the start on, where their own system has them");
            let (mut gaps, mut given, mut last): (Vec<f64>, Option<f64>, Option<[f64; 3]>) = Default::default();
            while t < 30.0 && e.live.is_some() {
                t += 0.01;
                // Shaken: three times as fast.
                let turn = if ask == Ask::Shake { t * 3.0 } else { t };
                wave(&b, turn);
                let (hand, raw) = (b.seen(1).unwrap().pose, b.seen(5).unwrap().pose);
                b.saw(1, Some(&hand), (t * 1e6) as u64);
                b.saw(5, Some(&raw), (t * 1e6) as u64);
                e.tick(t, &b, now(&room(), false, false, &[]));
                let Some(live) = &e.live else { break };
                let place = b.place_of(5);
                if place.is_some() && given.is_none() {
                    given = Some(t);
                }
                let is = place.map_or(raw, |p| p.then(&raw));
                let at = live.thought(&is, last, t);
                last = Some(at.t);
                gaps.push(length(std::array::from_fn(|k| at.t[k] - hand.t[k])));
                assert_eq!(live.trackers, 1 << 5);
                if given.is_some() {
                    assert!(gaps[gaps.len() - 1] < 0.09, "{ask:?}: as the driver has it, it was there already: {}", gaps[gaps.len() - 1]);
                }
            }
            assert!(gaps[0] > 1.0 && given.is_some() && e.live.is_none(), "{ask:?} {given:?} {t}: gone once it was seen");
            // Halfway seen on its way, not only there and here. (A clean shake is sure at once: one way there, half a second long.)
            let between = gaps.iter().filter(|g| (0.2..0.8).contains(&(*g / gaps[0]))).count();
            assert!(between > if ask == Ask::Shake { 10 } else { 20 }, "{ask:?}: {between} hundredths of a second on the way");
            let back = gaps.iter().scan(f64::MAX, |m, x| { *m = m.min(*x); Some(x - *m) }).fold(0.0, f64::max);
            assert!(back < 0.25 * gaps[0], "{ask:?}: {back}");
        }
        // Left on the way: back where they were, and nothing was moved.
        let (mut e, b) = (Engine::new(None, 0.0), block());
        e.tick(1.0, &b, now(&room(), false, false, &[Ask::Calibrate]));
        e.tick(1.1, &b, now(&room(), false, false, &[Ask::Cancel]));
        (0..200).for_each(|i| _ = e.tick(1.1 + f64::from(i) * 0.02, &b, now(&room(), false, false, &[])));
        assert!(e.live.is_none() && !b.moves_any());
    }

    /// Its numbers were left out of the log as nobody's to keep: "a tracker shaken: …" said nothing of what went wrong.
    #[test]
    fn a_shake_is_told_in_the_log_by_its_numbers() {
        use orbiters_core::app_log::Plain;
        let report = lineup::Report { end: lineup::Shaken::Loose, seconds: 4.2, shook: None, hand: Vec::new(), tracker: Vec::new() };
        assert!(Numbers(report).plain().contains("Loose after 4.2 s"));
    }

    /// Another calibrator's driver goes on moving the tracker after ours: tried, ours is what is shown; undone, theirs is as it was;
    /// turned off, ours stays, is written down, and outlives what theirs leaves.
    #[test]
    fn ours_is_tried_beside_another_calibrator_and_kept_once_that_one_is_off() {
        let path = std::env::temp_dir().join(format!("orbiters-vr-space-beside-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut e, b, room) = (Engine::new(Some(path.clone()), 0.0), block(), room());
        // Its own line-up is a few centimetres off.
        let theirs = Rigid { q: exp([0.0, 2.05, 0.0]), t: [1.06, 0.0, -2.0] };
        let sits = Rigid { q: exp([0.4, 0.0, 0.3]), t: [0.02, 0.05, 0.0] };
        let mut t = 1.0;
        // How far the tracker is shown from where it is, and from where theirs has it.
        let mut say = |e: &mut Engine, still: bool, other: Other, them: Rigid, asks: &[Ask]| {
            t += 0.01;
            wave(&b, if still { 3.0 } else { t });
            let us = (t * 1e6) as u64;
            let head = Rigid { t: [0.0, 1.7, 0.0], ..Rigid::IDENTITY };
            b.saw(0, Some(&head), us);
            if still {
                let hand = b.seen(1).unwrap().pose;
                b.saw(1, Some(&hand), us);
                b.saw(5, Some(&truth().inverse().then(&hand).then(&sits.inverse())), us);
            }
            let raw = b.seen(5).unwrap().pose;
            let at = them.then(&b.place_of(5).map_or(raw, |p| p.then(&raw)));
            let speed = if still { 0.0 } else { 0.5 };
            let shown = [Shown { device: 0, at: head, speed: 0.0, spin: 0.0 }, Shown { device: 5, at, speed, spin: speed }];
            e.tick(t, &b, Now { devices: &room, follow: false, mend: false, other, profile: &Profile::Unknown, shown: &shown, asks });
            let miss = |r: Rigid| length(std::array::from_fn(|k| at.t[k] - r.then(&raw).t[k]));
            (miss(truth()), miss(theirs), e.calibration(t, true, &room, &[]))
        };
        assert_eq!(say(&mut e, false, Other::On, theirs, &[]).2, Calibration::OtherCalibrator);
        say(&mut e, false, Other::On, theirs, &[Ask::Calibrate]);
        for _ in 0..3000 {
            let (_, off, is) = say(&mut e, false, Other::On, theirs, &[]);
            assert!(off < 1e-9, "theirs stays on while ours is measured");
            if is == Calibration::Settling {
                break;
            }
        }
        let mut last = (1.0, 0.0, Calibration::Absent);
        for _ in 0..100 {
            last = say(&mut e, true, Other::On, theirs, &[]);
        }
        assert!(last.0 < 0.01 && last.1 > 0.02 && matches!(last.2, Calibration::Trying { kept: false, .. }) && e.can_undo(), "{last:?}");
        assert!(!path.exists(), "what is only tried is not written down");
        // Theirs again, untouched.
        say(&mut e, true, Other::On, theirs, &[Ask::Undo]);
        last = say(&mut e, true, Other::On, theirs, &[]);
        assert!(last.1 < 1e-9 && last.2 == Calibration::OtherCalibrator, "{last:?}");
        // Tried once more, and the other one turned off: its driver still adds the same until SteamVR restarts.
        say(&mut e, false, Other::On, theirs, &[Ask::Calibrate]);
        for _ in 0..3000 {
            if say(&mut e, false, Other::On, theirs, &[]).2 == Calibration::Settling {
                break;
            }
        }
        (0..100).for_each(|_| last = say(&mut e, true, Other::On, theirs, &[]));
        for _ in 0..50 {
            last = say(&mut e, true, Other::Off, theirs, &[]);
            assert!(last.0 < 0.01, "{last:?}");
        }
        assert!(matches!(last.2, Calibration::Lined { .. }) && path.exists());
        // Its driver lets go, then.
        (0..300).for_each(|_| last = say(&mut e, true, Other::Off, Rigid::IDENTITY, &[]));
        assert!(last.0 < 0.01, "{last:?}");
        std::fs::remove_file(&path).unwrap();
    }

    /// Turned off with nothing of ours: the trackers are where their own system has them.
    #[test]
    fn turned_off_its_correction_goes_at_once() {
        let (mut e, b, room) = (Engine::new(None, 0.0), block(), room());
        let theirs = Rigid { q: exp([0.0, 1.0, 0.0]), t: [1.0, 0.0, -2.0] };
        let raw = Rigid { q: exp([0.2, 0.1, 0.0]), t: [0.4, 0.9, 0.3] };
        let head = Rigid { t: [0.0, 1.7, 0.0], ..Rigid::IDENTITY };
        let mut shown_at = theirs.then(&raw);
        for i in 0..200 {
            let t = 1.0 + i as f64 * 0.02;
            b.saw(0, Some(&head), (t * 1e6) as u64);
            b.saw(5, Some(&raw), (t * 1e6) as u64);
            shown_at = theirs.then(&b.place_of(5).map_or(raw, |p| p.then(&raw)));
            let shown = [Shown { device: 0, at: head, speed: 0.0, spin: 0.0 }, Shown { device: 5, at: shown_at, speed: 0.0, spin: 0.0 }];
            let other = if i < 20 { Other::On } else { Other::Off };
            e.tick(t, &b, Now { devices: &room, follow: false, mend: false, other, profile: &Profile::Unknown, shown: &shown, asks: &[] });
        }
        assert!(length(std::array::from_fn(|k| shown_at.t[k] - raw.t[k])) < 0.001);
        assert_eq!(e.calibration(6.0, true, &room, &[]), Calibration::Ready);
        // On again: all of it is theirs.
        e.tick(6.0, &b, now(&room, false, true, &[]));
        assert!(!b.moves_any());
    }

    #[test]
    fn another_calibrator_has_the_trackers_to_itself() {
        let (mut e, b, t) = calibrated(None);
        e.tick(t, &b, now(&room(), true, true, &[]));
        assert!(!b.moves_any() && b.looking.load(Ordering::Relaxed) == 0);
        assert_eq!(e.calibration(t, true, &room(), &[]), Calibration::OtherCalibrator);
        // Turned off, this one's holds again.
        e.tick(t + 1.0, &b, now(&room(), false, false, &[]));
        assert!(b.moves_any());
    }

    /// Space Calibrator beside ours: its driver adds `adds` after ours, its profile is `profile`, and the person stands still.
    struct Two {
        b: Box<SpaceBlock>,
        room: Vec<Device>,
        profile: Profile,
        adds: Rigid,
        t: f64,
        e: Engine,
    }

    impl Two {
        fn new(path: Option<PathBuf>, profile: &str, adds: Rigid) -> Self {
            Self { b: block(), room: room(), profile: made_up::profile(profile), adds, t: 0.0, e: Engine::new(path, 0.0) }
        }

        /// Where the tracker is, as the headset's system would have it, and as its own has it.
        fn real() -> Rigid {
            Rigid { q: exp([0.2, 0.1, 0.0]), t: [0.4, 0.9, 0.3] }
        }
        fn raw() -> Rigid {
            truth().inverse().then(&Self::real())
        }

        fn shown(&self) -> Rigid {
            self.adds.then(&self.b.place_of(5).map_or(Self::raw(), |p| p.then(&Self::raw())))
        }

        /// How far SteamVR shows it from there.
        fn off(&self, from: &Rigid) -> f64 {
            length(std::array::from_fn(|k| self.shown().t[k] - from.t[k]))
        }

        fn ask(&mut self, asks: &[Ask]) {
            self.t += 0.05;
            let us = (self.t * 1e6) as u64;
            let head = Rigid { t: [0.0, 1.7, 0.0], ..Rigid::IDENTITY };
            self.b.saw(0, Some(&head), us);
            self.b.saw(5, Some(&Self::raw()), us);
            let shown = [Shown { device: 0, at: head, speed: 0.0, spin: 0.0 }, Shown { device: 5, at: self.shown(), speed: 0.0, spin: 0.0 }];
            // (As the overlay does: only while it is asked for.)
            let shown = if self.e.wants_shown() { &shown[..] } else { &[] };
            self.e.tick(self.t, &self.b, Now { devices: &self.room, follow: false, mend: false, other: Other::On, profile: &self.profile, shown, asks });
        }

        fn stand(&mut self, seconds: f64) {
            let until = self.t + seconds;
            while self.t < until {
                self.ask(&[]);
            }
        }

        fn says(&self) -> Calibration {
            self.e.calibration(self.t, true, &self.room, &[])
        }

        fn mark(&self) -> Option<u64> {
            match self.profile.theirs(&self.room) {
                Theirs::Calibrated(mark) => Some(mark),
                _ => None,
            }
        }
    }

    fn a_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("orbiters-vr-space-{name}-{}.json", std::process::id()))
    }

    fn ours() -> Kept {
        Kept { systems: ["headset".into(), "stations".into()], space: truth(), within: 0.004, on_head: None }
    }

    /// Its line-up, some centimetres off, so that whose is shown can be told.
    fn sc() -> Rigid {
        Rigid { q: exp([0.0, 2.05, 0.0]), t: [1.06, 0.0, -2.0] }
    }

    /// The owner: "make sure it doesn't screw up or override a manual calibration from space calibrator. A manual calibration from N4N0 can override
    /// a manual calibration from space calibrator." Whose the trackers are, for all there can be of theirs and of ours.
    #[test]
    fn beside_space_calibrator_the_trackers_are_whose_calibration_it_is() {
        #[derive(Debug, PartialEq)]
        enum Whose {
            /// Nothing is moved, and the avatar takes them where SteamVR has them.
            Its,
            /// Nothing is moved, and the avatar lines them up by itself, roughly.
            Rough,
            /// SteamVR shows them by our own calibration, once.
            Ours,
        }
        use Whose::*;
        let made = made_up::text("headset", "stations", 117.5, "");
        let older = r#"[{"reference_tracking_system":"headset","target_tracking_system":"stations","roll":0,"yaw":90,"pitch":0,"x":1,"y":2,"z":3}]"#;
        let all_the_time = made_up::text("headset", "stations", 117.5, r#","autostart_continuous_calibration":true"#);
        let another = made_up::text("another", "stations", 117.5, "");
        let (none, path) = (Rigid::IDENTITY, a_file("whose"));
        // What it is, its profile, what it adds, whether we have one: `Some(true)`: made over just this one of theirs.
        for (what, profile, adds, have, whose) in [
            ("never calibrated", "", none, None, Rough),
            ("calibrated for another headset", &another, none, None, Rough),
            ("calibrated", &made, sc(), None, Its),
            ("calibrated by an old version", older, sc(), None, Its),
            ("calibrated, and not used", &made, none, None, Rough),
            ("not to be read", "[{", none, None, Its),
            ("not to be read, and it corrects", "[{", sc(), None, Its),
            ("corrects with nothing written down", "", sc(), None, Its),
            ("all the time", &all_the_time, sc(), None, Its),
            ("never calibrated, ours is", "", none, Some(false), Ours),
            ("both, nobody knows which is newer", &made, sc(), Some(false), Its),
            ("both, ours is newer", &made, sc(), Some(true), Ours),
            ("both, ours is newer and its is not used", &made, none, Some(true), Ours),
            ("all the time, ours is there", &all_the_time, sc(), Some(true), Its),
            ("not to be read, ours is there", "[{", sc(), Some(true), Its),
        ] {
            let _ = std::fs::remove_file(&path);
            let mark = Two::new(None, &made, none).mark();
            if let Some(newer) = have {
                write(&path, Some(&ours()), mark.filter(|_| newer));
            }
            let was = std::fs::read(&path).ok();
            let mut two = Two::new(Some(path.clone()), profile, adds);
            // From the first moment nothing is on top of its correction.
            while two.t < 90.0 {
                two.ask(&[]);
                assert!(two.off(&adds.then(&Two::raw())) < 1e-9 || two.off(&Two::real()) < 0.01, "{what}: at {:.2} s it is shown where neither has it", two.t);
            }
            let is = if two.b.moves_any() { Ours } else if two.e.lined.locked().devices == 1 << 5 { Its } else { Rough };
            assert_eq!(is, whose, "{what}");
            match is {
                Ours => assert!(two.off(&Two::real()) < 0.01 && matches!(two.says(), Calibration::Lined { .. } | Calibration::Trying { kept: true, .. }), "{what}: {:?}", two.says()),
                Rough => assert_eq!(two.says(), Calibration::Ready, "{what}"),
                Its if what.starts_with("all the time") => assert_eq!(two.says(), Calibration::OtherMoves, "{what}"),
                Its => assert_eq!(two.says(), Calibration::OtherCalibrator, "{what}"),
            }
            assert_eq!(std::fs::read(&path).ok(), was, "{what}: ours stays written down as it was");
        }
        // One tracking system: nothing at all, whatever it has.
        let mut two = Two::new(None, &made, none);
        two.room.iter_mut().for_each(|d| d.system = "headset".into());
        two.stand(90.0);
        assert!(!two.b.moves_any() && two.e.lined.locked().devices == 0 && two.b.looking.load(Ordering::Relaxed) == 0 && !two.e.wants_shown());
        let _ = std::fs::remove_file(&path);
    }

    /// Ours over its own, then calibrated in Space Calibrator once more: it measured the trackers through ours, so what it made is right only with ours
    /// left as it is. It is what holds then, in the next session too.
    #[test]
    fn a_new_calibration_of_its_own_is_what_holds_and_nothing_moves_while_it_is_made() {
        let path = a_file("anew");
        let first = made_up::text("headset", "stations", 117.5, "");
        let mark = Two::new(None, &first, sc()).mark();
        write(&path, Some(&ours()), mark);
        let mut two = Two::new(Some(path.clone()), &first, sc());
        two.stand(10.0);
        let held = two.b.place_of(5).expect("ours is on");
        // Read just as it is being written: ours stays, and is no other one after that.
        let known = std::mem::replace(&mut two.profile, made_up::profile("[{"));
        two.ask(&[]);
        two.profile = known;
        two.stand(5.0);
        assert_eq!((two.b.place_of(5), two.e.line.kept()), (Some(held), Some(&ours())));
        // It takes its own part off, and measures for a while.
        two.adds = Rigid::IDENTITY;
        two.stand(40.0);
        assert_eq!(two.b.place_of(5), Some(held), "moved while it measured");
        // What the person made of it: a hand's width from where ours had it.
        let wanted = Rigid { t: [0.5, 0.9, 0.3], ..Two::real() };
        two.adds = wanted.then(&held.then(&Two::raw()).inverse());
        two.profile = made_up::profile(&made_up::text("headset", "stations", 33.0, ""));
        for _ in 0..200 {
            two.ask(&[]);
            assert!(two.off(&wanted) < 1e-6, "{}", two.off(&wanted));
        }
        // SteamVR starts again: both are on, and it is there again.
        let mut next = Two::new(Some(path.clone()), "", two.adds);
        next.profile = two.profile.clone();
        next.stand(10.0);
        assert!(next.b.moves_any() && next.off(&wanted) < 0.012, "{}", next.off(&wanted));
        // Made while N4N0 was not there: it is right by itself, and ours is the older one.
        let mut alone = Two::new(Some(path.clone()), &made_up::text("headset", "stations", 90.0, ""), truth());
        alone.stand(40.0);
        assert!(!alone.b.moves_any() && alone.says() == Calibration::OtherCalibrator);
        std::fs::remove_file(&path).unwrap();
    }

    /// Never calibrated by it, ours on: its first calibration is made through ours, and the two together are right.
    #[test]
    fn its_first_calibration_made_over_ours_stays_right() {
        let path = a_file("first");
        write(&path, Some(&ours()), None);
        let mut two = Two::new(Some(path.clone()), "", Rigid::IDENTITY);
        two.stand(20.0);
        assert!(two.off(&Two::real()) < 0.01);
        let wanted = Rigid { t: [0.43, 0.9, 0.3], ..Two::real() };
        two.adds = wanted.then(&two.shown().inverse());
        two.profile = made_up::profile(&made_up::text("headset", "stations", 1.0, ""));
        two.stand(40.0);
        assert!(two.off(&wanted) < 1e-6, "{}", two.off(&wanted));
        let mut next = Two::new(Some(path.clone()), "", two.adds);
        next.profile = two.profile.clone();
        next.stand(40.0);
        assert!(next.off(&wanted) < 0.012, "{}", next.off(&wanted));
        std::fs::remove_file(&path).unwrap();
    }

    /// The orchestrator's: "our inverse must not chase a continuous correction with visible wobble". It moves what is shown; ours lies still under it.
    #[test]
    fn a_correction_that_never_rests_is_not_chased_and_the_sheet_says_so() {
        let path = a_file("restless");
        let made = made_up::text("headset", "stations", 117.5, "");
        let mark = Two::new(None, &made, sc()).mark();
        write(&path, Some(&ours()), mark);
        let mut two = Two::new(Some(path.clone()), &made, sc());
        two.stand(10.0);
        let held = two.b.place_of(5).unwrap();
        for k in 0..12 {
            two.adds = Rigid { t: [1.06 + 0.03 * f64::from(k % 3), 0.0, -2.0], ..sc() };
            two.stand(3.0);
            assert_eq!(two.b.place_of(5), Some(held));
        }
        assert_eq!(two.says(), Calibration::OtherMoves);
        // Asked for all the same, nothing is begun; undone, all of it is its own.
        two.ask(&[Ask::Shake]);
        assert_eq!(two.says(), Calibration::OtherMoves);
        two.ask(&[Ask::Undo]);
        two.stand(1.0);
        assert!(!two.b.moves_any());
        assert_eq!(read(&path).unwrap().1, None);
        std::fs::remove_file(&path).unwrap();
    }

    /// Made here beside it, a line-up is still what counts after SteamVR restarts, and a measure that was left changes nothing of it.
    #[test]
    fn made_here_beside_it_a_line_up_outlives_a_restart() {
        let path = a_file("outlives");
        let _ = std::fs::remove_file(&path);
        let made = made_up::text("headset", "stations", 117.5, "");
        let mut two = Two::new(Some(path.clone()), &made, sc());
        two.stand(5.0);
        two.ask(&[Ask::Calibrate]);
        // (Moved by the hand that holds it: SteamVR's side stays unmeasured meanwhile.)
        let from = two.t;
        while two.t < from + 30.0 && !matches!(two.e.line.step(), Step::Lined { .. }) {
            two.t += 0.01;
            wave(&two.b, two.t);
            two.e.tick(two.t, &two.b, Now { devices: &two.room, follow: false, mend: false, other: Other::On, profile: &two.profile, shown: &[], asks: &[] });
            assert!(!two.b.moves_any(), "its own stays on until ours is measured");
        }
        two.stand(5.0);
        assert!(two.off(&Two::real()) < 0.012 && matches!(two.says(), Calibration::Trying { kept: true, .. }) && two.e.can_undo(), "{} {:?}", two.off(&Two::real()), two.says());
        let mut next = Two::new(Some(path.clone()), &made, sc());
        next.ask(&[Ask::Calibrate]);
        next.ask(&[Ask::Cancel]);
        next.stand(5.0);
        assert!(next.off(&Two::real()) < 0.012 && next.e.can_undo(), "{}", next.off(&Two::real()));
        next.ask(&[Ask::Undo]);
        next.stand(5.0);
        assert!(!next.b.moves_any() && next.says() == Calibration::OtherCalibrator);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn what_is_missing_is_said() {
        let e = Engine::new(None, 0.0);
        let room = room();
        assert_eq!(e.calibration(1.0, true, &room, &[]), Calibration::Ready);
        assert_eq!(e.calibration(1.0, true, &room[..3], &[]), Calibration::NoTracker, "a base station alone is no tracker");
        let mut one = room.clone();
        one.iter_mut().for_each(|d| d.system = "headset".into());
        assert_eq!(e.calibration(1.0, true, &one, &[]), Calibration::OneSystem);
        assert_eq!(e.calibration(1.0, false, &room, &[]), Calibration::Absent, "the driver has a moment to answer");
        assert_eq!(e.calibration(60.0, false, &room, &[]), Calibration::Restart);
    }

    #[test]
    fn a_broken_file_is_no_line_up() {
        let path = std::env::temp_dir().join(format!("orbiters-vr-space-broken-{}.json", std::process::id()));
        for text in ["", "{}", r#"{"systems":["a","b"],"space":{"turn":[0,0,0,0],"place":[0,0,0]},"within":0.01}"#] {
            std::fs::write(&path, text).unwrap();
            assert!(read(&path).is_none(), "{text}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
