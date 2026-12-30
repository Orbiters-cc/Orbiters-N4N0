//! Walking in SteamVR before VRChat has an instance (batch 1291; the owner: "make it so the vrchat walking joystick (the same used for fast
//! walk) allows the user to walk in the SteamVR playspace until he is into a vrchat instance"): SteamVR's home, no game at all, VRChat starting
//! or loading. The stick that walks in VRChat, the hand it is on, its dead zone and what "ahead" means are fast walk's own ([`super::walk`]).
//! The other stick turns them (batch 1295), about where their head is, smoothly or in steps as they have it in VRChat, and the hands are those of
//! VRChat's own binding where that can be read ([`sticks`]).
//!
//! It moves the play space, so it goes through the one that owns our part of it ([`super::space_drag::SpaceDrag::go`]): a preview that is
//! never saved, seen by every application alike, the avatar worn here included. In an instance the walking is VRChat's: the way walked is taken
//! back as VRChat joins it, before it puts anybody into it, and as the switch goes off, a game of another's takes the scene, the headset comes
//! off or this process ends.
//!
//! It stands still while something else has the stick (our menus, a capture, SteamVR's dashboard, lining the trackers up), and each stick has to
//! come to rest once before it does anything again: the push that chose on the wheel takes nobody away from it. SteamVR's own home turns with
//! the sticks by itself, and is left to. While another application moves the play
//! space (OVR Advanced Settings' drag) it waits until that has been quiet a moment, and goes on from there.

use super::floating::space::{compose, inverse};
use super::space_drag::{SpaceDrag, Walked};
use super::walk::{self, same_place, PlaySpace};
use super::worn::when;
use crate::state::Snapshot;
use orbiters_core::settings::{Follow, WalkBoostSettings};
use orbiters_openvr::{self as vr, Matrix34, Universe};
use orbiters_translate::motion::{TurnStick, TURN_REST, TURN_STEP};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod sticks;

/// VRChat's running speed, the stick pushed all the way (m/s).
const SPEED: f32 = walk::RUN_SPEED;
/// How fast it is gathered and lost (m/s²): full speed in an eighth of a second, as VRChat's own start and stop feel.
const GATHERS: f32 = 32.0;
/// A turn longer than this walks as far as this.
const LONGEST: f32 = 0.05;
/// Another application's play space has to stay where it is for this long.
const QUIET: Duration = Duration::from_millis(400);
/// The program that has the scene is looked at this often.
const LOOKS_EVERY: Duration = Duration::from_millis(500);
/// VRChat has opened a log of its own by then: whichever is read is this run's.
const OLD_FOR: Duration = Duration::from_secs(15);

/// What a turn needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Its switch, a headset that is worn, and no instance and no other game to be in.
    pub on: bool,
    /// Something else has the stick that walks, or the one that turns, or the room is to stay where it is.
    pub blocked: [bool; 2],
    /// The walking stick, where it could be read.
    pub stick: Option<[f32; 2]>,
    /// The turning one, to the right.
    pub turn: Option<f32>,
    /// It turns in steps.
    pub steps: bool,
}

/// Where a step starts from, in the raw tracking space: what it does to the play space does not move these.
#[derive(Clone, Copy, Debug)]
pub struct Sees {
    /// The head, or the hand the stick's "ahead" is taken from.
    pub ahead: Matrix34,
    pub head: Matrix34,
}

/// The program that has the scene.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scene {
    pub(super) pid: u32,
    /// A game of another's.
    pub(super) game: bool,
    /// SteamVR's own home, which turns the person with the same sticks.
    pub(super) turns: bool,
}

#[derive(Default)]
pub struct HomeWalk {
    /// In the standing universe, m/s.
    speed: [f32; 3],
    last: Option<Instant>,
    /// Each stick, the walking and the turning one, was at rest since something else had it.
    rested: [bool; 2],
    turner: TurnStick,
    sticks: sticks::Sticks,
    /// Where another application has the play space, and since when.
    other: Option<(Matrix34, Instant)>,
    scene: Option<Scene>,
    looked: Option<Instant>,
    joined: Joined,
    /// The switch and where the person is let them walk.
    here: bool,
    /// Said in the log: since when it walks.
    since: Option<Instant>,
}

/// Whether VRChat has the person in an instance, or is putting them into one: from its log's "Joining" on, before anybody is placed there.
#[derive(Debug, Default)]
struct Joined {
    /// The log of the run before: for a moment after VRChat starts it is still the one that is read, and its person was in an instance.
    old_log: Option<PathBuf>,
    /// Since when this run is there.
    runs: Option<Instant>,
}

impl Joined {
    fn step(&mut self, snap: &Snapshot, now: Instant) -> bool {
        let (runs, world) = (snap.vrchat.running, &snap.vrchat.world);
        let log = world.log_file.as_deref();
        if !runs && self.old_log.as_deref() != log {
            self.old_log = log.map(Path::to_path_buf);
        }
        self.runs = runs.then(|| self.runs.unwrap_or(now));
        let news = log.is_none() || log != self.old_log.as_deref() || self.runs.is_some_and(|r| now.saturating_duration_since(r) >= OLD_FOR);
        runs && news && (world.in_world || world.spawn_started || world.arrived)
    }
}

impl HomeWalk {
    /// The stick is to be read, and at the loop's full pace: a push walks at once.
    pub fn listens(&self) -> bool {
        self.here
    }

    /// The hands (0 left, 1 right) whose stick walks and whose stick turns.
    pub fn hands(&self, settings: &WalkBoostSettings) -> [usize; 2] {
        self.sticks.hands(settings.hand)
    }

    /// Once a turn of the overlay's loop, before fast walk's: `blocked` and `sticks` are the walking and the turning hand's ([`HomeWalk::hands`]).
    /// Whether the room moved, which wants the next frame at once.
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, steamvr: &vr::Client, snap: &Snapshot, drag: &mut SpaceDrag, worn: Option<bool>, blocked: [bool; 2], sticks: [Option<[f32; 2]>; 2], frame: Option<Duration>) -> bool {
        let now = Instant::now();
        // (A Mac's headset has no play space to move: the stick is not even read for it.)
        let here = orbiters_core::here::HERE.steam_vr && snap.settings.vr_space.walk && worn == Some(true) && !self.joined.step(snap, now);
        if here && self.looked.is_none_or(|l| now.saturating_duration_since(l) >= LOOKS_EVERY) {
            self.looked = Some(now);
            self.scene = scene(steamvr, snap, self.scene);
        }
        let was = std::mem::replace(&mut self.here, here && !self.scene.is_some_and(|s| s.game));
        if self.here {
            if !was {
                self.sticks.again();
            }
            self.sticks.read(steamvr, now);
        }
        let hand = self.hands(&snap.settings.walk_boost)[0];
        let blocked = [blocked[0], blocked[1] || self.sticks.pads || self.scene.is_some_and(|s| s.turns)];
        let m = Moment { on: self.here, blocked, stick: sticks[0], turn: sticks[1].map(|s| s[0]), steps: self.sticks.steps };
        // Nothing of SteamVR's is asked while nobody walks or turns.
        if !drag.walks() && (!m.on || !self.rest(&m).contains(&true)) {
            self.still(&m);
            return false;
        }
        let Ok(mut play) = steamvr.chaperone_setup() else { return false };
        self.step(&mut play, drag, &m, || sees(steamvr, &snap.settings.walk_boost, hand), frame, now)
    }

    /// Which of the two sticks are pushed and heard, each having been at rest since something else had it.
    fn rest(&mut self, m: &Moment) -> [bool; 2] {
        let pushed = [m.stick.is_some_and(|s| walk::push(s) > 0.0), m.turn.is_some_and(|x| x.is_finite() && x.abs() >= TURN_REST)];
        std::array::from_fn(|i| {
            self.rested[i] = m.on && !m.blocked[i] && (self.rested[i] || !pushed[i]);
            self.rested[i] && pushed[i]
        })
    }

    fn still(&mut self, m: &Moment) {
        self.speed = [0.0; 3];
        self.last = None;
        self.turner = TurnStick::default();
        self.rest(m);
    }

    /// One turn at `now`; `sees` is only asked where a stick is pushed.
    pub fn step(&mut self, play: &mut dyn PlaySpace, drag: &mut SpaceDrag, m: &Moment, sees: impl FnOnce() -> Option<Sees>, frame: Option<Duration>, now: Instant) -> bool {
        drag.show_again(play, now);
        if !m.on {
            let walked = drag.walks();
            drag.walk_back(play, now);
            if walked {
                self.said(None, "taken back"); // i18n: not shown (a log's word)
            }
            self.still(m);
            return walked;
        }
        let pushed = self.rest(m);
        if !self.rested[0] {
            self.speed = [0.0; 3];
        }
        if !pushed[1] {
            self.turner = TurnStick::default();
        }
        if let Some((at, since)) = self.other {
            match play.live_standing() {
                Some(live) if !same_place(&live, &at) => self.other = Some((live, now)),
                Some(_) if now.saturating_duration_since(since) >= QUIET => self.other = None,
                _ => {}
            }
            self.speed = [0.0; 3];
            self.last = None;
            return false;
        }
        if !pushed.contains(&true) && self.speed == [0.0; 3] {
            if self.last.take().is_some() {
                self.said(None, "stands"); // i18n: not shown (a log's word)
            }
            return false;
        }
        let Some(last) = self.last.replace(now) else {
            // Its first turn: how long a turn is comes with the next.
            return true;
        };
        let Some(live) = play.live_standing() else { return false };
        let sees = if pushed.contains(&true) { sees() } else { None };
        let wants = match (sees, m.stick) {
            (Some(sees), Some(stick)) if pushed[0] => walk::direction(stick, &compose(&inverse(&live), &sees.ahead)).map(|v| v * SPEED),
            _ => [0.0; 3],
        };
        let mut dt = now.saturating_duration_since(last).as_secs_f32();
        if let Some(f) = frame.map(|f| f.as_secs_f32()).filter(|f| *f > 0.0) {
            // Whole frames: the loop waits for each of the compositor's while this moves, give or take a little.
            dt = (dt / f).round().max(1.0) * f;
        }
        let dt = dt.min(LONGEST);
        let short: [f32; 3] = std::array::from_fn(|i| wants[i] - self.speed[i]);
        let long = short.iter().map(|x| x * x).sum::<f32>().sqrt();
        let part = if long > GATHERS * dt { GATHERS * dt / long } else { 1.0 };
        self.speed = std::array::from_fn(|i| self.speed[i] + short[i] * part);
        // As VRChat does, at once: a turn that is gathered and lost goes on after the thumb has stopped, which is what makes one unwell.
        let turn = match (sees, m.turn) {
            (Some(_), Some(push)) if pushed[1] => self.turner.step_by(push, dt, m.steps, sticks::PER_S, TURN_STEP, sticks::FULL_FROM),
            _ => 0.0,
        };
        if self.speed == [0.0; 3] && turn == 0.0 {
            // A stick that is held turns again within a frame where it does so smoothly, and not before it is let go where in steps.
            return pushed[1] && !m.steps;
        }
        // Into the raw space, the play space's own turn on it.
        let by = [0, 1, 2].map(|r| (0..3).map(|c| live.m[r][c] * self.speed[c]).sum::<f32>() * dt);
        let head = sees.map_or([0.0; 3], |s| [0, 1, 2].map(|r| s.head.m[r][3]));
        match drag.go(play, by, turn, head, now) {
            Walked::Went => {
                self.said(Some(now), "walks or turns"); // i18n: not shown (a log's word)
                true
            }
            Walked::Stood => false,
            Walked::Taken => {
                self.said(None, "another application moves the play space"); // i18n: not shown (a log's word)
                self.other = Some((live, now));
                self.speed = [0.0; 3];
                false
            }
        }
    }

    /// A line as it begins, stands and is taken back.
    fn said(&mut self, walks: Option<Instant>, what: &str) {
        match (self.since, walks) {
            (None, Some(now)) => {
                self.since = Some(now);
                super::vr_log::line(&format!("walking outside VRChat: {what}")); // i18n: not shown (a log's line)
            }
            (Some(since), None) => {
                self.since = None;
                super::vr_log::line(&format!("walking outside VRChat: {what} after {:.1} s", since.elapsed().as_secs_f32())); // i18n: not shown (a log's line)
            }
            _ => {}
        }
    }
}

/// The head, and where the stick's "ahead" is taken from, as fast walk's setting has it: that, or the `hand` that walks.
fn sees(steamvr: &vr::Client, settings: &WalkBoostSettings, hand: usize) -> Option<Sees> {
    let device = match settings.follow {
        Follow::Head => 0,
        Follow::Hand => steamvr.controller_index(if hand == 0 { vr::ControllerRole::LeftHand } else { vr::ControllerRole::RightHand }).unwrap_or(0),
    };
    let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
    steamvr.poses(Universe::Raw, &mut poses);
    let at = |device: u32| poses.get(device as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
    Some(Sees { ahead: at(device)?, head: at(0)? })
}

/// Which program has the scene. `known`: the last answer.
pub(super) fn scene(steamvr: &vr::Client, snap: &Snapshot, known: Option<Scene>) -> Option<Scene> {
    let pid = steamvr.compositor().ok()?.scene_focus_process();
    // (A Mac's headset names no process, and shows no game but the engine's.)
    if cfg!(target_os = "macos") || pid == 0 || Some(pid) == snap.vrchat.pid {
        return None;
    }
    // (One whose name cannot be read is a game for all it is known.)
    Some(known.filter(|k| k.pid == pid).unwrap_or_else(|| {
        let program = super::worn::program(pid);
        Scene { pid, game: !program.as_deref().is_some_and(when::leaves_room), turns: program.as_deref().is_some_and(turns_by_itself) }
    }))
}

/// SteamVR's home environment: its own bindings turn the person in steps with either stick (its `cfg/bindings_*.json`, TurnLeft and TurnRight).
fn turns_by_itself(program: &str) -> bool {
    program.rsplit(['\\', '/']).next().unwrap_or(program).to_ascii_lowercase().trim_end_matches(".exe") == "steamtours"
}

/// Where the standing universe is now for every application, in the raw tracking space: read by whoever draws for a place in it on a thread of
/// their own, as they read their poses.
#[allow(dead_code)]
pub fn stands(poses: &vr::HeadPoseSource) -> Option<Matrix34> {
    let [raw, standing] = poses.head_in_both()?;
    Some(compose(&raw, &inverse(&standing)))
}

/// `at`, a place in the standing universe as it was when the poses it was drawn for were read (`then`), in the one there is `now`: while the
/// person walks, the play space goes on under a picture that is being drawn. Placed so, it stands where it was drawn for to the frame it shows.
#[allow(dead_code)]
pub fn as_it_stands(at: &Matrix34, then: &Matrix34, now: &Matrix34) -> Matrix34 {
    if then == now { *at } else { compose(&inverse(now), &compose(then, at)) }
}

#[cfg(test)]
mod tests;
