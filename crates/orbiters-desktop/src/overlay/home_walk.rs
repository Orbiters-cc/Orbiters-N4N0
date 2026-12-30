//! Walking in SteamVR before VRChat has an instance (batch 1291; the owner: "make it so the vrchat walking joystick (the same used for fast
//! walk) allows the user to walk in the SteamVR playspace until he is into a vrchat instance"): SteamVR's home, no game at all, VRChat starting
//! or loading. The stick that walks in VRChat, the hand it is on, its dead zone and what "ahead" means are fast walk's own ([`super::walk`]).
//!
//! It moves the play space, so it goes through the one that owns our part of it ([`super::space_drag::SpaceDrag::walk`]): a preview that is
//! never saved, seen by every application alike, the avatar worn here included. In an instance the walking is VRChat's: the way walked is taken
//! back as VRChat joins it, before it puts anybody into it, and as the switch goes off, a game of another's takes the scene, the headset comes
//! off or this process ends.
//!
//! It stands still while something else has the stick (our menus, a capture, SteamVR's dashboard, lining the trackers up), and the stick has to
//! come to rest once before it walks again: the push that chose on the wheel takes nobody away from it. While another application moves the play
//! space (OVR Advanced Settings' drag) it waits until that has been quiet a moment, and goes on from there.

use super::floating::space::{compose, inverse};
use super::space_drag::{SpaceDrag, Walked};
use super::walk::{self, same_place, PlaySpace};
use super::worn::when;
use crate::state::Snapshot;
use orbiters_core::settings::{Follow, Hand, WalkBoostSettings};
use orbiters_openvr::{self as vr, Matrix34, Universe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    /// Something else has the stick, or the room is to stay where it is.
    pub blocked: bool,
    /// The walking stick, where it could be read.
    pub stick: Option<[f32; 2]>,
}

#[derive(Default)]
pub struct HomeWalk {
    /// In the standing universe, m/s.
    speed: [f32; 3],
    last: Option<Instant>,
    /// The stick was at rest since something else had it.
    rested: bool,
    /// Where another application has the play space, and since when.
    other: Option<(Matrix34, Instant)>,
    /// Which program has the scene, and whether that is a game of another's.
    scene: Option<(u32, bool)>,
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

    /// Once a turn of the overlay's loop, before fast walk's. Whether the room moved, which wants the next frame at once.
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, steamvr: &vr::Client, snap: &Snapshot, drag: &mut SpaceDrag, worn: Option<bool>, blocked: bool, stick: Option<[f32; 2]>, frame: Option<Duration>) -> bool {
        let now = Instant::now();
        // (A Mac's headset has no play space to move: the stick is not even read for it.)
        let here = orbiters_core::here::HERE.steam_vr && snap.settings.vr_space.walk && worn == Some(true) && !self.joined.step(snap, now);
        if here && self.looked.is_none_or(|l| now.saturating_duration_since(l) >= LOOKS_EVERY) {
            self.looked = Some(now);
            self.scene = scene(steamvr, snap, self.scene);
        }
        self.here = here && !self.scene.is_some_and(|s| s.1);
        let m = Moment { on: self.here, blocked, stick };
        let pushed = stick.is_some_and(|s| walk::push(s) > 0.0);
        // Nothing of SteamVR's is asked while nobody walks.
        if !drag.walks() && (!m.on || m.blocked || !pushed) {
            self.still(&m, pushed);
            return false;
        }
        let Ok(mut play) = steamvr.chaperone_setup() else { return false };
        self.step(&mut play, drag, &m, || ahead(steamvr, &snap.settings.walk_boost), frame, now)
    }

    fn still(&mut self, m: &Moment, pushed: bool) {
        self.speed = [0.0; 3];
        self.last = None;
        self.rested = if m.on && !m.blocked { self.rested || !pushed } else { false };
    }

    /// One turn at `now`; `ahead`: the head, or the hand that walks, in the standing universe.
    pub fn step(&mut self, play: &mut dyn PlaySpace, drag: &mut SpaceDrag, m: &Moment, ahead: impl FnOnce() -> Option<Matrix34>, frame: Option<Duration>, now: Instant) -> bool {
        drag.show_again(play, now);
        if !m.on {
            let walked = drag.walks();
            drag.walk_back(play, now);
            if walked {
                self.said(None, "taken back"); // i18n: not shown (a log's word)
            }
            self.still(m, false);
            return walked;
        }
        let stick = m.stick.filter(|_| !m.blocked).unwrap_or_default();
        let pushed = walk::push(stick) > 0.0;
        if m.blocked || !self.rested {
            self.still(m, pushed);
            return false;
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
        let wants = if pushed { ahead().map_or([0.0; 3], |at| walk::direction(stick, &at).map(|v| v * SPEED)) } else { [0.0; 3] };
        let Some(last) = self.last.replace(now) else {
            // Its first turn: how long a turn is comes with the next.
            return pushed;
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
        if self.speed == [0.0; 3] {
            self.last = None;
            self.said(None, "stands"); // i18n: not shown (a log's word)
            return false;
        }
        let Some(live) = play.live_standing() else { return false };
        // Into the raw space, the play space's own turn on it.
        let by = [0, 1, 2].map(|r| (0..3).map(|c| live.m[r][c] * self.speed[c]).sum::<f32>() * dt);
        match drag.walk(play, by, now) {
            Walked::Went => {
                self.said(Some(now), "walks"); // i18n: not shown (a log's word)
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

/// Where the stick's "ahead" is taken from, as fast walk's setting has it.
fn ahead(steamvr: &vr::Client, settings: &WalkBoostSettings) -> Option<Matrix34> {
    let device = match settings.follow {
        Follow::Head => 0,
        Follow::Hand => {
            let role = if settings.hand == Hand::Left { vr::ControllerRole::LeftHand } else { vr::ControllerRole::RightHand };
            steamvr.controller_index(role).unwrap_or(0)
        }
    };
    let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
    steamvr.poses(Universe::Standing, &mut poses);
    poses.get(device as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute)
}

/// Which program has the scene, and whether that is a game of another's. `known`: the last answer.
fn scene(steamvr: &vr::Client, snap: &Snapshot, known: Option<(u32, bool)>) -> Option<(u32, bool)> {
    let pid = steamvr.compositor().ok()?.scene_focus_process();
    if pid == 0 || Some(pid) == snap.vrchat.pid {
        return None;
    }
    // (One whose name cannot be read is a game for all it is known.)
    Some(known.filter(|k| k.0 == pid).unwrap_or_else(|| (pid, !super::worn::program(pid).is_some_and(|p| when::leaves_room(&p)))))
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
