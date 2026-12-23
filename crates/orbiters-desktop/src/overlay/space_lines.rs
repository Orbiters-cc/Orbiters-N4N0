//! Lining the trackers up with the headset, on the overlay's side: which devices SteamVR has, what was asked, and a thread of
//! its own that reads the driver's poses a hundred times a second and gives it where the second system goes. A frame that
//! takes long so never costs a reading, and measuring never costs a frame.
//!
//! The line-up is kept in a file and used again at the next start. Whatever ends the overlay ends it: the driver puts every
//! device back where its own system has it (`orbiters_smooth::space`).

use crate::vr_space::shaking::{Shaken, Shaking};
use crate::vr_space::{Advice, Ask, Calibration, Follow, SpaceStatus};
use orbiters_core::locks::*;
use orbiters_openvr as vr;
use orbiters_smooth::calibrate::Rigid;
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

/// The file's content.
#[derive(Serialize, Deserialize)]
struct Saved {
    systems: [String; 2],
    space: Placed,
    within: f64,
    #[serde(default)]
    on_head: Option<SavedHead>,
}

fn saved(kept: &Kept) -> Saved {
    let on_head = kept.on_head.clone().map(|h| SavedHead { serial: h.serial, sits: h.sits.into(), late: h.late });
    Saved { systems: kept.systems.clone(), space: kept.space.into(), within: kept.within, on_head }
}

fn read(path: &std::path::Path) -> Option<Kept> {
    let s: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let on_head = s.on_head.map(|h| OnHead { serial: h.serial, sits: h.sits.into(), late: h.late });
    Some(Kept { systems: s.systems, space: s.space.into(), within: s.within, on_head }).filter(|k| k.space.finite() && k.within.is_finite() && k.on_head.as_ref().is_none_or(|h| h.sits.finite()))
}

fn write(path: &std::path::Path, kept: Option<&Kept>) {
    let done = match kept {
        Some(kept) => serde_json::to_vec_pretty(&saved(kept)).map_err(std::io::Error::other).and_then(|bytes| orbiters_core::write_atomic(path, &bytes)),
        None => std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(e) = done {
        log_warn!("the trackers' line-up was not saved: {e}", e = e); // i18n: not shown (the log)
    }
}

/// What the overlay's turn tells the thread.
#[derive(Default)]
struct Told {
    devices: Vec<Device>,
    /// What each is worn as.
    roles: Vec<(u32, String)>,
    other_calibrator: bool,
    follow: bool,
    mend: bool,
    asks: Vec<Ask>,
    end: bool,
}

/// The measuring itself, one tick at a time.
struct Engine {
    line: LineUp,
    path: Option<PathBuf>,
    began: f64,
    given: Option<(u64, Rigid)>,
    kept: Option<Kept>,
    written: f64,
    /// The follow setting as it was last told: undo ends following, and only turning it on again starts it.
    follow_told: bool,
    watch: Watch,
    watched: f64,
    jumps: Vec<Jump>,
}

/// What a tick goes by.
#[derive(Clone, Copy)]
struct Now<'a> {
    devices: &'a [Device],
    follow: bool,
    mend: bool,
    other_calibrator: bool,
    asks: &'a [Ask],
}

/// A jump is of two tracking systems: with one, a headset recentred is what the person asked for.
fn two_systems(devices: &[Device]) -> bool {
    let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
    home.is_some() && devices.iter().any(|d| d.kind != Kind::Fixed && Some(d.system.as_str()) != home)
}

impl Engine {
    fn new(path: Option<PathBuf>, now: f64) -> Self {
        let kept = path.as_deref().and_then(read);
        Self { line: LineUp::new(kept.clone()), path, began: now, given: None, kept, written: now, follow_told: false, watch: Watch::default(), watched: f64::MIN, jumps: Vec::new() }
    }

    /// One tick; how soon it wants the next.
    fn tick(&mut self, now: f64, block: &SpaceBlock, Now { devices, follow, mend, other_calibrator, asks }: Now<'_>) -> Duration {
        for ask in asks {
            match ask {
                Ask::Calibrate if !other_calibrator => self.line.start(now),
                Ask::Shake if !other_calibrator => self.line.start_shakes(now, false),
                Ask::QuickShake if !other_calibrator => self.line.start_shakes(now, true),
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
        if other_calibrator {
            // Two would add up: it has the trackers, and this holds nothing.
            self.line.cancel();
            self.give(block, None);
            block.looking.store(0, std::sync::atomic::Ordering::Release);
            return Duration::from_millis(500);
        }
        let poses = self.line.needs_poses();
        let watching = mend && two_systems(devices);
        block.looking.store(u32::from(poses || watching), std::sync::atomic::Ordering::Release);
        if watching && !self.line.measures() {
            if now - self.watched >= WATCH_EVERY || now < self.watched {
                self.watched = now;
                self.look_for_a_jump(now, block, devices);
            }
        } else {
            self.watch = Watch::default();
        }
        if poses {
            for d in devices {
                if let Some(seen) = block.seen(d.index).filter(|s| now - s.at < 1.0) {
                    self.line.feed(d.index, seen);
                }
            }
        }
        self.line.turn(now, devices);
        self.give(block, self.line.moves(devices));
        self.keep(now, false);
        Duration::from_millis(if poses { 10 } else if watching { 20 } else { 250 })
    }

    fn look_for_a_jump(&mut self, now: f64, block: &SpaceBlock, devices: &[Device]) {
        let used = self.given.is_some();
        let space = self.line.kept().filter(|_| used).map(|k| k.space);
        let seen = |i: u32| block.seen(i).filter(|s| now - s.at < 1.0);
        let jump = match self.watch.turn(now, devices, seen, space.as_ref()) {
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
                Jump { home: None, cm: None, turned: 0, carried: true }
            }
            _ => return,
        };
        self.jumps.push(jump);
    }

    fn give(&mut self, block: &SpaceBlock, moves: Option<(u64, Rigid)>) {
        if moves != self.given {
            let (devices, place) = moves.unwrap_or((0, Rigid::IDENTITY));
            block.put(devices, &place);
            self.given = moves;
        }
    }

    /// Writes the line-up: at once when it is another one, now and then while it is followed.
    fn keep(&mut self, now: f64, last: bool) {
        let is = self.line.kept();
        if is == self.kept.as_ref() {
            return;
        }
        let same = |a: &Kept, b: &Kept| a.systems == b.systems && a.on_head == b.on_head && a.within == b.within;
        if !last && now - self.written < WRITE_EVERY && is.zip(self.kept.as_ref()).is_some_and(|(a, b)| same(a, b)) {
            return;
        }
        self.kept = is.cloned();
        self.written = now;
        if let Some(path) = &self.path {
            write(path, self.kept.as_ref());
        }
    }

    fn calibration(&self, now: f64, driver: bool, devices: &[Device], roles: &[(u32, String)], other_calibrator: bool) -> Calibration {
        let home = devices.iter().find(|d| d.kind == Kind::Head).map(|d| d.system.as_str());
        let others = devices.iter().any(|d| d.kind != Kind::Fixed && Some(d.system.as_str()) != home);
        if other_calibrator {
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
    pub fn turn(&mut self, steamvr: &vr::Client, follow: bool, mend: bool, ask: Option<Ask>, now: Instant) {
        let read = self.devices_read.is_none_or(|t| now.saturating_duration_since(t) >= DEVICES_EVERY).then(|| (devices(steamvr), roles(steamvr), steamvr.driver_names().iter().any(|(name, on)| *on && super::walk::is_calibrator(name))));
        let mut told = self.shared.told.locked();
        let mut wake = false;
        if let Some((devices, roles, other)) = read {
            self.devices_read = Some(now);
            wake = told.devices != devices || told.other_calibrator != other;
            (told.devices, told.roles, told.other_calibrator) = (devices, roles, other);
        }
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

#[cfg(windows)]
fn run(shared: &Shared) {
    let link = match orbiters_smooth::space::SpaceLink::open() {
        Ok(link) => link,
        Err(e) => {
            log_warn!("the space calibration has no memory to share: {e}", e = e); // i18n: not shown (the log)
            return;
        }
    };
    // The driver's own clock: its readings and this thread's turns are on the same line.
    let now = || orbiters_smooth::win::micros() as f64 * 1e-6;
    let mut engine = Engine::new(Some(orbiters_core::paths::config_dir().join("vr-space.json")), now());
    let mut wait = Duration::ZERO;
    loop {
        let (devices, roles, follow, mend, other, asks, end) = {
            let mut told = shared.told.locked();
            if !wait.is_zero() && told.asks.is_empty() && !told.end {
                told = shared.wake.wait_timeout(told, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            (told.devices.clone(), told.roles.clone(), told.follow, told.mend, told.other_calibrator, std::mem::take(&mut told.asks), told.end)
        };
        if end {
            break;
        }
        // Nothing to say of a room whose devices were not read yet.
        wait = if devices.is_empty() { Duration::from_millis(250) } else { engine.tick(now(), link.block(), Now { devices: &devices, follow, mend, other_calibrator: other, asks: &asks }) };
        let said = if devices.is_empty() { Calibration::Absent } else { engine.calibration(now(), link.driver(), &devices, &roles, other) };
        {
            let mut jumps = shared.jumps.locked();
            jumps.0.append(&mut engine.jumps);
            jumps.1 = mend && !other && link.driver() && two_systems(&devices);
        }
        *shared.said.locked() = (said, engine.line.can_undo() && !other);
    }
    engine.keep(now(), true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_smooth::calibrate::{exp, length, quat_mul};
    use std::sync::atomic::Ordering;

    fn room() -> Vec<Device> {
        let d = |index, kind, system: &str| Device { index, kind, system: system.into(), serial: format!("{system}{index}") };
        vec![d(0, Kind::Head, "headset"), d(1, Kind::Hand, "headset"), d(4, Kind::Fixed, "stations"), d(5, Kind::Tracker, "stations")]
    }

    fn now<'a>(devices: &'a [Device], follow: bool, other_calibrator: bool, asks: &'a [Ask]) -> Now<'a> {
        Now { devices, follow, mend: false, other_calibrator, asks }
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
        (e, b, t)
    }

    #[test]
    fn a_calibration_reaches_the_driver_is_kept_and_undo_takes_it_off_at_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-vr-space-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vr-space.json");
        let (mut e, b, t) = calibrated(Some(path.clone()));
        assert!(matches!(e.calibration(t, true, &room(), &[], false), Calibration::Lined { .. }), "{:?}", e.calibration(t, true, &room(), &[], false));
        let p = [0.3, 0.4, 1.0];
        let miss = |r: Rigid| length(std::array::from_fn(|k| r.apply(p)[k] - truth().apply(p)[k]));
        assert!(miss(b.place_of(5).unwrap()) < 0.01 && b.place_of(4).is_some(), "the base station goes with its trackers");
        assert!(b.place_of(0).is_none() && b.place_of(1).is_none());
        assert_eq!(b.looking.load(Ordering::Relaxed), 1);
        e.tick(t + 0.01, &b, now(&room(), false, false, &[]));
        assert_eq!(b.looking.load(Ordering::Relaxed), 0, "measured, the driver is left alone");

        // The next session starts with it, at once.
        let (mut again, b2) = (Engine::new(Some(path.clone()), 0.0), block());
        again.tick(0.0, &b2, now(&room(), false, false, &[]));
        assert!(miss(b2.place_of(5).unwrap()) < 0.01);
        assert!(matches!(again.calibration(0.0, true, &room(), &[], false), Calibration::Lined { .. }));

        e.tick(t + 1.0, &b, now(&room(), false, false, &[Ask::Undo]));
        assert!(!b.moves_any() && !path.exists());
        assert_eq!(e.calibration(t + 1.0, true, &room(), &[], false), Calibration::Ready);
        std::fs::remove_dir_all(&dir).unwrap();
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
            e.tick(t, &b, Now { devices: &room, follow: false, mend: true, other_calibrator: false, asks });
        };
        let mut t = 1.0;
        say(&mut e, t, shake(t), false, &[Ask::Shake]);
        assert!(matches!(e.calibration(t, true, &room, &[(5, "waist".into())], false), Calibration::Shaking(_)));
        while t < 8.0 && !matches!(e.line.step(), Step::Lined { .. }) {
            t += 0.01;
            say(&mut e, t, shake(t), false, &[]);
        }
        assert!(matches!(e.line.step(), Step::Lined { .. }) && t < 4.0, "the only tracker: done by itself, {t}");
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

    #[test]
    fn another_calibrator_has_the_trackers_to_itself() {
        let (mut e, b, t) = calibrated(None);
        e.tick(t, &b, now(&room(), true, true, &[Ask::Calibrate]));
        assert!(!b.moves_any() && b.looking.load(Ordering::Relaxed) == 0);
        assert_eq!(e.calibration(t, true, &room(), &[], true), Calibration::OtherCalibrator);
        // Turned off, this one's holds again.
        e.tick(t + 1.0, &b, now(&room(), false, false, &[]));
        assert!(b.moves_any());
    }

    #[test]
    fn what_is_missing_is_said() {
        let e = Engine::new(None, 0.0);
        let room = room();
        assert_eq!(e.calibration(1.0, true, &room, &[], false), Calibration::Ready);
        assert_eq!(e.calibration(1.0, true, &room[..3], &[], false), Calibration::NoTracker, "a base station alone is no tracker");
        let mut one = room.clone();
        one.iter_mut().for_each(|d| d.system = "headset".into());
        assert_eq!(e.calibration(1.0, true, &one, &[], false), Calibration::OneSystem);
        assert_eq!(e.calibration(1.0, false, &room, &[], false), Calibration::Absent, "the driver has a moment to answer");
        assert_eq!(e.calibration(60.0, false, &room, &[], false), Calibration::Restart);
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
