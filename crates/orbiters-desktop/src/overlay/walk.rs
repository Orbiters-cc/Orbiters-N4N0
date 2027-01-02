//! Walk boost: while VRChat walks the avatar with the stick, every tracked device is carried the same way, so the avatar
//! covers more ground than VRChat's own walking.
//!
//! There are two ways to carry them. **Through the driver**, when Orbiters - N4N0's SteamVR driver runs (the same one as
//! tracking smoothing, [`SmoothLink`]): each device's pose gets the walk added in SteamVR's raw tracking space, and the play
//! space is never touched. Whatever else moves the play space (OVR Advanced Settings' Space Drag and Turn, a recenter)
//! simply adds up with the walk. The overlay writes where the walk is and how fast it goes on, in continuous time, so each
//! device gets it whenever its pose comes. The first few metres are checked: every device must really have followed
//! ([`Proof`]), and if one did not, the boost goes back to the other way, and says so.
//!
//! **Through the play space**, the lesser way, without the driver (SteamVR has not loaded it, or runs an older one): the
//! working copy of SteamVR's chaperone setup is previewed live, like OVR Advanced Settings' space drag, never saved. The
//! chaperone's walls move the other way, so they stay on the room's walls. It is the lesser way as SteamVR shows one
//! application's play space at a time. The rest of this comment is about it.
//!
//! The boost waits while the stick is not walking: N4N0's menu or the calibration stands in the play space, a setting
//! of the boost was just changed (the Walk boost radial of VRChat's Action Menu turns with the same stick), VRChat says
//! the owner is away, and, when VRChat says how it moves the avatar, while it sits in a station or does not walk it.
//!
//! Like OVR Advanced Settings' space drag, the boost keeps the play space it started from (the base) itself and only
//! ever writes the base moved by the carry, then shows it: it never reverts the working copy, hides its preview or
//! reads SteamVR's setup back while its carry shows. SteamVR raises play-space events for each preview (and other
//! applications' connections raise more); reverting or hiding to look at them put the play space back where it
//! started, and a carry rebased onto a setup that had it already threw the person by it. So only what a person does
//! ends a carry, at once, the play space going back to SteamVR's own setup (their new one): a recenter, a seated reset
//! (not one just after the boost's own preview, which may be its echo), a room setup, another tracking universe. The
//! walk releases both transports when a leave or new join is seen during loading, before spawn begins. A late join
//! snapshot keeps the current carry. A switch-off
//! holds the visible preview. SteamVR can still discard it when its owner exits.
//! On the driver path a switch-off holds the current raw translation and zeroes velocity.
//!
//! **What was walked never outlives its use** (batch 1315: a person had to restart SteamVR to get back). Whoever switches
//! Fast walk off stays where they are, and both ways give the distance back at the next world's loading, off or on
//! ([`WalkBoost::give_back`]). They give it back at once when VRChat closes, when the play space becomes another one, when
//! the person asks ("Back to my place"), and when the overlay ends. An overlay that dies says nothing: the driver then gives it
//! back by itself, once no other took its place (`orbiters_smooth_driver`).
//!
//! **A recenter** puts SteamVR's centre where the headset is, and SteamVR saves it (openvr.h, `ResetZeroPose`: "overrides the
//! user's previously saved zero pose"). Through the driver the headset is where the walk put it, so the saved centre would be
//! off by everything walked, after a restart too. So the walk is given back and SteamVR is asked for the same recenter once
//! more, without the walk in it ([`Recentring`]). SteamVR says a standing reset for another application's drag as well: only
//! one that puts the headset at the centre is a recenter.
//!
//! Through the play space, hiding a preview makes SteamVR read its chaperone file again, and a recenter of this session is not in
//! that file yet (simulator, 31 December 2026: the person ended 354 mm beside their place, and a recenter made in a walk was
//! lost). It hides late: the setup read right after is still the walk's, and what is shown right after is lost. So once
//! the poses show it hidden, the play space is compared with where the walk began, and that is shown when it is not the same ([`WalkBoost::settle`]);
//! a recenter under our preview is asked of SteamVR once more after the preview is gone.
//!
//! SteamVR's working copy belongs to each application, and the preview that shows is whichever application showed one
//! last. OVR Advanced Settings shows its own at every step of its Space Drag and Space Turn: the play space as it knows
//! it, with none of the boost's carry in it. So its show puts the person back where the walk began, at once, and the
//! boost's next step showed the old base plus the whole carry, throwing them forward again and undoing what that drag
//! did (Enzo, 2026-11-07, "random positions resets and it starts to move me all over the place": his Advanced Settings
//! drags with Y, B and the right thumbrest, and its log has writes within 2 s of the end of 4 of his 5 walks that day). So the boost reads
//! the play space everyone sees each frame while it carries ([`PlaySpace::live_standing`]; reading changes nothing). What
//! it did not show itself is another application's: the carry is over, without touching the play space, and the boost
//! holds until that application has been quiet a moment ([`OTHER_APP_QUIET`]). A walk always starts from the play space
//! as it is then. The person is put back once, by that application, and never thrown; nothing here can keep the distance
//! walked through such a show, as the other application writes a whole play space that lacks it.
//!
//! **More than one tracking system** (Enzo's Quest Pro over Virtual Desktop with Vive trackers on base stations, aligned by
//! OpenVR Space Calibrator): the walk goes through the play space, never the driver. Space Calibrator's driver hooks the same
//! pose function as ours, but inside the function (MinHook) where ours patches its table entry, so ours always runs first: it
//! then turns and moves the world-from-driver transform of every device of its target tracking system (`R·t + T`), the
//! walk we had just added to it included. The trackers were carried by `R·d` while the headset went `d`: off by `2·sin(θ/2)`
//! of every metre walked, θ being the calibration's turn (walk-boost.log, 2026-11-22 03:46: devices 1, 4 and 8, his three
//! lighthouse trackers, 0.41 m off after 3.02 m, θ ≈ 8°, under the check's 1 m; 32 m walked then put them ~4 m from him).
//! SteamVR applies the play space (the standing universe's zero pose) to every device's final raw pose, after every driver,
//! so a walk through it carries every device by the same `d` whatever the calibration, and Space Calibrator, which calibrates
//! in the raw space, never sees it. Which devices a calibrator may move is told by SteamVR's `Prop_TrackingSystemName_String`,
//! the very property Space Calibrator chooses them by ([`TrackingSystems`]).
//!
//! `walk-boost.log` in the logs folder says when a walk starts and stops and why, and what another application did, and which
//! tracking systems the devices come from.

use super::actions::Walk;
use orbiters_core::settings::{Follow, Hand, WalkBoostSettings};
use orbiters_smooth::{WalkLink, WalkNow};
use orbiters_openvr::chaperone::{ChaperoneSetup, Quad};
use super::floating::space::{compose, inverse};
use orbiters_openvr::{self as vr, Matrix34, Pose, Universe, MAX_DEVICES};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// VRChat's running speed (m/s), reached with the stick pushed all the way.
pub const RUN_SPEED: f32 = 4.0;
/// Stick travel ignored around the centre.
const DEADZONE: f32 = 0.12;
/// A frame longer than this moves as far as this (no jump after a stall).
const MAX_STEP_S: f32 = 0.05;
/// After a setting of the boost changes, the stick is taken for a menu's this long: the Walk boost radial in
/// VRChat's Action Menu turns with it, and a toggle there is chosen with it.
const MENU_QUIET: Duration = Duration::from_millis(1500);
/// Room setup lets go of the play space until it is saved, this long at most (it can be left without saving).
const ROOM_SETUP: Duration = Duration::from_secs(180);
/// VRChat moves an avatar it walks at least this fast (m/s), before the boost adds anything.
const VRCHAT_WALKS: f32 = 0.4;
/// Explicit near-zero raw speed indicates the avatar is standing still.
const VRCHAT_STILL: f32 = 0.15;
/// VRChat's own walking this long below [`VRCHAT_STILL`] stops the carry (a change of push shows late, briefly).
const STILL_FOR: Duration = Duration::from_millis(300);
/// Setups this close (metres, and rotation terms) are the same one: SteamVR may hand its numbers back a little off.
#[cfg(test)]
const SAME_SETUP: f32 = 1e-3;
/// SteamVR raises play-space events for the previews the boost shows: a seated reset this soon after one may be its
/// echo (the boost moves the seated zero too), never a reason to end the carry.
const OWN_EVENTS: Duration = Duration::from_millis(1000);
/// Two readings of where a universe sits this close (metres, and rotation terms) are the same place. Another
/// application's show further off than this is a jump a person sees; one closer changes nothing they would notice.
const SAME_PLACE: f32 = 0.02;
const SAME_TURN: f32 = 0.01;
/// Give a transient missing pose a chance to recover before changing the settings card.
const HANDOFF_NOTICE_AFTER: Duration = Duration::from_secs(1);
/// What the boost showed may be what every application sees this late.
const SHOWN_LATE: Duration = Duration::from_secs(1);
/// After another application moved the play space, the boost waits until it has not for this long: both showing in
/// turn would be the person flickering between the two places.
const OTHER_APP_QUIET: Duration = Duration::from_millis(400);
/// The reading of the play space is trusted once it was seen following the boost's own shows, within this long of
/// walking. A reading that does not follow them says nothing, and the boost goes without it (see [`Reading`]).
const READING_TRIAL: Duration = Duration::from_secs(2);
/// The walk boost's page says for this long that another application moved the play space.
const TAKEN_SAID_FOR: Duration = Duration::from_secs(30);
/// How fast the walk through the driver gathers or loses speed (m/s²): from standing to the boost's most in 0.125 s.
/// SteamVR predicts each frame ahead with the walk's speed, 30 to 40 ms when VRChat runs at 45 frames a second: at once from 0
/// to 8 m/s, or back, that is a lurch of 30 cm in one frame.
const WALK_ACCELERATION: f32 = 64.0;
/// A walk this far through the driver shows whether every device followed.
const PROOF_METRES: f32 = 3.0;
/// A device further than this from where the walk should have put it did not follow: a hand reaches about that far while
/// the walk goes on, and a device left behind or carried at 20° off is further.
const PROOF_MISS_METRES: f32 = 1.0;
/// Readings further apart than this start over: the person may have moved about too much for them to tell anything.
const PROOF_WITHIN: Duration = Duration::from_secs(20);
/// VRChat is closed once it has not run for this long: the service may miss it for a moment.
const VRCHAT_GONE: Duration = Duration::from_secs(3);
/// A recenter moves the play space at least this far in one turn, or changes too little to matter (metres).
const RECENTRE_MOVES: f32 = 0.3;
/// It then leaves the headset this close to the centre (metres), looking this straight ahead (the cosine of the angle): the
/// person goes on moving until its event is read.
const AT_CENTRE: f32 = 0.3;
const AT_CENTRE_AHEAD: f32 = 0.82;
/// The event of a change of the play space comes this long after it at most.
const EVENT_LATE: Duration = Duration::from_secs(1);
/// The poses show that the walk is gone within this long; a headset that is not tracked is waited for longer.
const RECENTRE_SHOWS: Duration = Duration::from_millis(250);
/// A hidden preview is waited for until the poses show it gone, this long at most (one that moved nothing never shows).
const HIDES_WITHIN: Duration = Duration::from_secs(1);
const RECENTRE_WAITS: Duration = Duration::from_secs(10);
/// Less than this from their place is not worth a word (metres).
const LEFT_SAID: f32 = 0.5;
/// Which tracking system each device comes from is read again this often (and at once when a device comes or goes).
const SYSTEMS_EVERY: Duration = Duration::from_secs(2);

/// Which tracking system each device that moves with the person comes from (SteamVR's `Prop_TrackingSystemName_String`), and
/// whether a calibration add-on is loaded. A device of another system than the headset's is one a tracking-space calibrator
/// (Space Calibrator chooses its devices by this very name) moves after every hook of ours: the walk must not go through the
/// driver then. Base stations and other devices fixed in the room do not count; nor does a device whose system SteamVR does
/// not name (Space Calibrator leaves those alone too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackingSystems {
    /// The headset's tracking system, when SteamVR names it.
    pub head: Option<String>,
    /// Each device that moves with the person, and its system.
    pub devices: Vec<(u32, String)>,
    /// The drivers SteamVR has whose name says they calibrate tracking spaces (`01spacecalibrator`), enabled or not; `None`
    /// when SteamVR did not say.
    pub calibrators: Option<Vec<(String, bool)>>,
}

impl TrackingSystems {
    /// From each device's index, class and tracking system name, and the drivers SteamVR has.
    pub fn of(devices: impl IntoIterator<Item = (u32, vr::DeviceClass, Option<String>)>, drivers: Option<Vec<(String, bool)>>) -> Self {
        let mut out = TrackingSystems { calibrators: drivers.map(|d| d.into_iter().filter(|(name, _)| is_calibrator(name)).collect()), ..Default::default() };
        for (index, class, system) in devices {
            let moves = matches!(class, vr::DeviceClass::Hmd | vr::DeviceClass::Controller | vr::DeviceClass::GenericTracker);
            let Some(system) = system.filter(|s| moves && !s.is_empty()) else { continue };
            if class == vr::DeviceClass::Hmd && out.head.is_none() {
                out.head = Some(system.clone());
            }
            out.devices.push((index, system));
        }
        out
    }

    /// The devices of another tracking system than the headset's (without a named headset: of any but the first system seen).
    pub fn others(&self) -> Vec<u32> {
        let Some(first) = self.head.as_ref().or_else(|| self.devices.first().map(|(_, s)| s)) else { return Vec::new() };
        self.devices.iter().filter(|(_, s)| s != first).map(|(i, _)| *i).collect()
    }

    /// More than one tracking system carries the person: the walk goes through the play space.
    pub fn mixed(&self) -> bool {
        !self.others().is_empty()
    }

    /// The system of device `index`, when known.
    fn of_device(&self, index: u32) -> Option<&str> {
        self.devices.iter().find(|(i, _)| *i == index).map(|(_, s)| s.as_str())
    }

    /// One line for the walk's log: how many devices each system has, which are not the headset's, the calibrator.
    fn line(&self) -> String {
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for (_, system) in &self.devices {
            match counts.iter_mut().find(|(s, _)| *s == system) {
                Some((_, n)) => *n += 1,
                None => counts.push((system, 1)),
            }
        }
        let systems = counts.iter().map(|(s, n)| format!("{s} {n}")).collect::<Vec<_>>().join(", ");
        let head = self.head.as_deref().unwrap_or("not named"); // i18n: not shown (the walk's log)
        let others = self.others();
        let calibrators = match &self.calibrators {
            None => "drivers not listed".to_string(), // i18n: not shown (the walk's log)
            Some(c) if c.is_empty() => "no calibration driver".to_string(), // i18n: not shown (the walk's log)
            Some(c) => c.iter().map(|(name, on)| format!("calibration driver {name} {}", if *on { "enabled" } else { "disabled" })).collect::<Vec<_>>().join(", "), // i18n: not shown (the walk's log)
        };
        let universes = if others.is_empty() { 1 } else { counts.len() };
        format!("tracking systems: {systems} (the headset's: {head}); {universes} universe(s); devices of another system: {others:?}; {calibrators}") // i18n: not shown (the walk's log)
    }
}

/// A driver whose name says it aligns tracking spaces: Space Calibrator's (`01spacecalibrator`) and its forks.
pub(super) fn is_calibrator(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("calibrat") || name.contains("spacecal")
}

fn valid_frame(frame: &Matrix34) -> bool {
    let [a, b, c] = frame.m;
    let dot = |u: [f32; 4], v: [f32; 4]| u[0]*v[0] + u[1]*v[1] + u[2]*v[2];
    let cross = [a[1]*b[2] - a[2]*b[1], a[2]*b[0] - a[0]*b[2], a[0]*b[1] - a[1]*b[0], 0.0];
    frame.m.as_flattened().iter().all(|x| x.is_finite())
        && [a,b,c].into_iter().all(|v| (dot(v,v) - 1.0).abs() < 0.01)
        && dot(a,b).abs() < 0.01 && dot(b,c).abs() < 0.01 && dot(a,c).abs() < 0.01
        && dot(cross,c) > 0.99
}

/// Whether two matrices place a universe at the same spot, the same way round.
pub(super) fn same_place(a: &Matrix34, b: &Matrix34) -> bool {
    (0..3).all(|r| (a.m[r][3] - b.m[r][3]).abs() <= SAME_PLACE && (0..3).all(|c| (a.m[r][c] - b.m[r][c]).abs() <= SAME_TURN))
}

/// How far apart two matrices place a universe, in metres.
fn distance(a: &Matrix34, b: &Matrix34) -> f32 {
    (0..3).map(|r| (a.m[r][3] - b.m[r][3]).powi(2)).sum::<f32>().sqrt()
}

/// VRChat sets off this soon after the stick is pushed, or not at all.
const SETS_OFF_WITHIN: Duration = Duration::from_millis(700);

/// How far the stick is pushed (0 to 1, the dead zone removed; 0 for a reading that is not a number).
pub fn push(stick: [f32; 2]) -> f32 {
    if !(stick[0].is_finite() && stick[1].is_finite()) {
        return 0.0;
    }
    let len = (stick[0] * stick[0] + stick[1] * stick[1]).sqrt();
    ((len - DEADZONE) / (1.0 - DEADZONE)).clamp(0.0, 1.0)
}

/// The horizontal direction the stick points in the standing universe, scaled by [`push`]: forward is where `frame`
/// (the head or the walking hand) looks (its −Z), right its +X.
pub fn direction(stick: [f32; 2], frame: &Matrix34) -> [f32; 3] {
    let amount = push(stick);
    if amount == 0.0 {
        return [0.0; 3];
    }
    let flat = |v: [f32; 3]| {
        let len = (v[0] * v[0] + v[2] * v[2]).sqrt();
        // Looking straight up or down, or a pose that is not a number: no way forward.
        if len >= 1e-4 {
            Some([v[0] / len, 0.0, v[2] / len])
        } else {
            None
        }
    };
    let m = &frame.m;
    let Some(forward) = flat([-m[0][2], -m[1][2], -m[2][2]]) else { return [0.0; 3] };
    // Right is forward turned a quarter clockwise seen from above (the frame's own X may tilt with a rolled hand).
    let right = [-forward[2], 0.0, forward[0]];
    let len = (stick[0] * stick[0] + stick[1] * stick[1]).sqrt().max(1e-6);
    let (x, y) = (stick[0] / len, stick[1] / len);
    [(right[0] * x + forward[0] * y) * amount, 0.0, (right[2] * x + forward[2] * y) * amount]
}

/// A play space: where the standing and seated universes sit in the raw tracking space, and the chaperone's walls
/// (in the standing universe).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub standing: Matrix34,
    pub seated: Option<Matrix34>,
    pub bounds: Vec<Quad>,
}

impl Setup {
    // A transform must be a rigid, right-handed tracking frame. A driver
    // returning an uninitialised matrix must never move the room or its walls.
    pub(super) fn valid(&self) -> bool {
        valid_frame(&self.standing) && self.seated.as_ref().is_none_or(valid_frame)
            && self.bounds.iter().all(|q| q.corners.as_flattened().iter().all(|x| x.is_finite()))
    }

    /// This setup with its standing universe where it is `live`: the seated universe moves with it, and the walls stay
    /// where they are in the room. What another application's preview adds (its Space Drag) so stays under the walk.
    pub(super) fn at_live(&self, live: &Matrix34) -> Setup {
        if same_place(&self.standing, live) {
            return self.clone();
        }
        self.placed(live)
    }

    /// The same, however little it is from where it was.
    pub(super) fn placed(&self, live: &Matrix34) -> Setup {
        let moved = compose(live, &inverse(&self.standing));
        let to_new_standing = compose(&inverse(live), &self.standing);
        let corner = |c: [f32; 3]| [0, 1, 2].map(|r| to_new_standing.m[r][0] * c[0] + to_new_standing.m[r][1] * c[1] + to_new_standing.m[r][2] * c[2] + to_new_standing.m[r][3]);
        Setup {
            standing: *live,
            seated: self.seated.as_ref().map(|s| compose(&moved, s)),
            bounds: self.bounds.iter().map(|q| Quad { corners: q.corners.map(corner) }).collect(),
        }
    }

    /// The same play space, to a millimetre (the tests' measure).
    #[cfg(test)]
    pub fn close_to(&self, other: &Setup) -> bool {
        let near = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= SAME_SETUP);
        let matrix = |a: &Matrix34, b: &Matrix34| near(a.m.as_flattened(), b.m.as_flattened());
        let walls = |q: &[Quad]| q.iter().flat_map(|q| q.corners.as_flattened().iter().copied()).collect::<Vec<f32>>();
        matrix(&self.standing, &other.standing)
            && match (&self.seated, &other.seated) {
                (Some(a), Some(b)) => matrix(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
            && near(&walls(&self.bounds), &walls(&other.bounds))
    }
}

/// The play space as it was before walking, and how far the person was carried since (in the standing universe).
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    pub base: Setup,
    over_other: bool,
    pub offset: [f32; 3],
}

impl Carried {
    /// The play space that carries the person `offset` metres: the universes' origins move by −offset in the room
    /// (so every tracked position reads +offset), and the walls' corners by +offset in the standing universe (so they
    /// stay where they are in the room).
    pub fn shifted(&self) -> Setup {
        let r = &self.base.standing.m;
        let o = self.offset;
        // The offset in raw tracking space: the standing universe's rotation applied to it.
        let raw = [
            r[0][0] * o[0] + r[0][1] * o[1] + r[0][2] * o[2],
            r[1][0] * o[0] + r[1][1] * o[1] + r[1][2] * o[2],
            r[2][0] * o[0] + r[2][1] * o[1] + r[2][2] * o[2],
        ];
        let moved = |m: &Matrix34| {
            let mut out = *m;
            for (row, d) in out.m.iter_mut().zip(raw) {
                row[3] -= d;
            }
            out
        };
        let bounds = self.base.bounds.iter().map(|q| Quad { corners: q.corners.map(|c| [c[0] + o[0], c[1] + o[1], c[2] + o[2]]) }).collect();
        Setup { standing: moved(&self.base.standing), seated: self.base.seated.as_ref().map(moved), bounds }
    }
}

/// SteamVR's chaperone setup as walk boost uses it (a stand-in in tests). While a preview shows, it is what SteamVR
/// calls the live setup: every application sees it, and the working copy reverts to it rather than to the saved one.
pub trait PlaySpace {
    /// The working copy back to the live setup: the preview showing, or else the saved setup.
    fn revert(&mut self);
    /// The working copy.
    fn read(&mut self) -> Option<Setup>;
    fn write(&mut self, setup: &Setup);
    /// The working copy shown to every application: a preview, never saved.
    fn show(&mut self);
    /// The preview hidden: the saved setup is the live one again.
    fn hide(&mut self);
    /// Where the standing universe sits in the raw tracking space for every application right now, whoever's preview
    /// that is (`None` while the headset is not tracked). It only reads, and leaves the working copy alone.
    fn live_standing(&mut self) -> Option<Matrix34>;
    /// Each tracked device (its index, the headset's being 0) and where it is in the standing universe.
    fn devices(&mut self) -> Vec<(u32, [f32; 3])> {
        Vec::new()
    }
    /// The headset in the standing universe (`None` while it is not tracked).
    fn head(&mut self) -> Option<Matrix34> {
        None
    }
    /// SteamVR's own recenter, which it saves: only after the person asked for one.
    fn recenter(&mut self) {}
}

impl PlaySpace for ChaperoneSetup<'_> {
    fn revert(&mut self) {
        self.revert_working_copy();
    }

    fn read(&mut self) -> Option<Setup> {
        let standing = self.working_standing_zero()?;
        Some(Setup { standing, seated: self.working_seated_zero(), bounds: self.working_collision_bounds()? })
    }

    fn write(&mut self, setup: &Setup) {
        self.set_working_standing_zero(&setup.standing);
        if let Some(seated) = &setup.seated {
            self.set_working_seated_zero(seated);
        }
        if !setup.bounds.is_empty() {
            self.set_working_collision_bounds(&setup.bounds);
        }
    }

    fn show(&mut self) {
        self.show_working_set_preview();
    }

    fn hide(&mut self) {
        self.hide_working_set_preview();
    }

    fn live_standing(&mut self) -> Option<Matrix34> {
        // The headset in both spaces: what separates them is the play space every application is given. Its poses are
        // the very ones VRChat reads, so a preview that moves it is seen here, whoever showed it.
        let client = self.client();
        let (mut standing, mut raw) = ([Pose::default(); MAX_DEVICES], [Pose::default(); MAX_DEVICES]);
        client.poses(Universe::Standing, &mut standing);
        client.poses(Universe::Raw, &mut raw);
        (standing[0].pose_is_valid && raw[0].pose_is_valid).then(|| compose(&raw[0].device_to_absolute, &inverse(&standing[0].device_to_absolute)))
    }

    fn head(&mut self) -> Option<Matrix34> {
        let mut poses = [Pose::default(); MAX_DEVICES];
        self.client().poses(Universe::Standing, &mut poses);
        poses[0].pose_is_valid.then_some(poses[0].device_to_absolute)
    }

    fn recenter(&mut self) {
        if let Err(e) = self.client().reset_standing_zero() {
            log_warn!("the play space could not be recentred: {e}", e = e); // i18n: not shown (a log's line)
        }
    }

    fn devices(&mut self) -> Vec<(u32, [f32; 3])> {
        let client = self.client();
        let mut poses = [Pose::default(); MAX_DEVICES];
        client.poses(Universe::Standing, &mut poses);
        let mut out = Vec::new();
        for (i, pose) in poses.iter().enumerate() {
            // What is fixed in the room (a base station) follows too, but nothing rides on it.
            let moves = matches!(client.device_class(i as u32), vr::DeviceClass::Hmd | vr::DeviceClass::Controller | vr::DeviceClass::GenericTracker);
            if moves && pose.pose_is_valid && pose.device_is_connected {
                let m = &pose.device_to_absolute.m;
                out.push((i as u32, [m[0][3], m[1][3], m[2][3]]));
            }
        }
        out
    }
}

/// SteamVR's driver as walk boost uses it (a stand-in in tests).
pub trait DriverLink {
    /// Whether the driver would carry a walk now.
    fn state(&mut self) -> DriverState;
    /// Fast walk may use it: it hooks SteamVR's poses for that.
    fn want(&mut self, on: bool);
    /// Where the walk is, and how fast it goes on.
    fn send(&mut self, walk: &WalkNow);
    /// Identify the current SteamVR session before reusing a local integrator.
    fn sync_session(&mut self) -> u32;
    /// What a device sees at this instant. Stand-ins advance their clock by the time since the last frame.
    fn current(&self, elapsed: Duration) -> WalkNow;
    /// Poses it moved so far, for the log.
    fn walked(&mut self) -> u32 {
        0
    }
}

/// What the driver can do for the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverState {
    /// It runs, its hooks are in place.
    Ready,
    /// It runs and was just asked: its hooks come on its next frame.
    Hooking,
    /// It runs, in a version from before the walk could use it: SteamVR loads a driver when it starts.
    Old,
    /// SteamVR did not load it, or the service has not set it up yet.
    NotRunning,
}

/// How the walk goes now, for the windows and menus: the driver, or the play space and why.
pub use crate::state::{WalkPath, WhyPlaySpace};

/// The real driver, through the control block the tray service keeps. Tried again every second until it opens.
#[derive(Default)]
pub struct SmoothLink {
    link: Option<WalkLink>,
    tried: Option<Instant>,
    wanted: bool,
}

impl SmoothLink {
    fn open(&mut self) -> Option<&WalkLink> {
        if self.link.is_none() && self.tried.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.tried = Some(Instant::now());
            self.link = WalkLink::open().ok();
            if let Some(link) = &self.link {
                link.set_wanted(self.wanted);
            }
        }
        self.link.as_ref()
    }
}

impl DriverLink for SmoothLink {
    fn state(&mut self) -> DriverState {
        match self.open().map(WalkLink::driver) {
            Some(Some(status)) if !status.walk => DriverState::Old,
            Some(Some(status)) if status.hooks == 0 => DriverState::Hooking,
            Some(Some(_)) => DriverState::Ready,
            _ => DriverState::NotRunning,
        }
    }

    fn want(&mut self, on: bool) {
        if self.wanted != on {
            self.wanted = on;
            if let Some(link) = &self.link {
                link.set_wanted(on);
            }
        }
    }

    fn send(&mut self, walk: &WalkNow) {
        if let Some(link) = &self.link {
            link.send(walk);
        }
    }

    fn sync_session(&mut self) -> u32 {
        self.open();
        self.link.as_mut().map_or(0, WalkLink::sync_session)
    }

    fn current(&self, _elapsed: Duration) -> WalkNow {
        self.link.as_ref().map_or_else(WalkNow::default, WalkLink::current)
    }

    fn walked(&mut self) -> u32 {
        self.link.as_ref().and_then(WalkLink::driver).map_or(0, |status| status.walked)
    }
}

/// The walk through the driver.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Through {
    /// Where it put everyone, in the raw tracking space.
    offset: [f32; 3],
    /// How fast it goes, in the standing universe.
    velocity: [f32; 3],
    /// The same in the raw tracking space, as last written.
    velocity_raw: [f32; 3],
}

/// Checks that the walk through the driver really moves everything: the headset, each controller, each tracker. Hooks of other
/// drivers sit in the same place (Space Calibrator's turns what comes through it, for the devices it moves), so this can only
/// be seen by looking.
#[derive(Clone, Debug)]
struct Proof {
    since: Instant,
    /// The walk then, in the raw tracking space, and where the standing universe sat.
    offset: [f32; 3],
    standing: Matrix34,
    /// Each device then, in the standing universe.
    devices: Vec<(u32, [f32; 3])>,
}

/// The rotation of `m` applied to `v`.
fn turned(m: &Matrix34, v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m.m[r][0] * v[0] + m.m[r][1] * v[1] + m.m[r][2] * v[2])
}

/// The inverse of that.
fn turned_back(m: &Matrix34, v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|c| m.m[0][c] * v[0] + m.m[1][c] * v[1] + m.m[2][c] * v[2])
}

/// What VRChat says of the avatar over OSC (its `InStation`, `Seated` and `VelocityMagnitude` parameters).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// In a station (a chair, a vehicle), seated or not: VRChat does not walk the avatar.
    pub in_station: bool,
    /// VRChat's own locomotion speed (m/s), used independently of injected pose movement.
    pub speed: f32,
    pub speed_at_ms: Option<u64>,
}

/// Native locomotion permission, independent of the speed added to tracked poses.
/// Start at VRCHAT_WALKS and stop below VRCHAT_STILL after STILL_FOR: quarter-m/s
/// rounding around the start threshold cannot flap. An unchanged OSC value remains
/// valid regardless of receive age. A stopped push resumes on native motion alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gate {
    since: Option<Instant>,
    still_since: Option<Instant>,
    station: bool,
    logged: Option<Instant>,
}
impl Gate {
    pub fn carries(&mut self, now: Instant, pushed: bool, motion: Option<&Motion>) -> bool {
        // A positive station exit is required even across missing OSC and stick release.
        if let Some(m) = motion { self.station = m.in_station; }
        if !pushed || self.station {
            self.since = None;
            self.still_since = None;
            return false;
        }
        let walking = motion.is_some_and(|m| m.speed.is_finite() && m.speed >= VRCHAT_WALKS);
        let uncertain = motion.is_none_or(|m| !m.speed.is_finite() || m.speed < VRCHAT_STILL);
        if self.since.is_none() {
            if !walking { return false; }
            self.since = Some(now);
        }
        if uncertain {
            if now.saturating_duration_since(*self.still_since.get_or_insert(now)) >= STILL_FOR {
                self.since = None;
                return false;
            }
        } else {
            self.still_since = None;
        }
        true
    }
}

/// SteamVR's play-space events, as walk boost takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaySpaceEvent {
    /// `VREvent_StandingZeroPoseReset`: the person recentred (SteamVR saved a new standing zero).
    StandingReset,
    /// `VREvent_SeatedZeroPoseReset`.
    SeatedReset,
    /// `VREvent_ChaperoneUniverseHasChanged`, with the tracking universe before and after (the same one for the
    /// boost's own previews).
    UniverseChanged { from: u64, to: u64 },
    /// `VREvent_ChaperoneFlushCache`: cached chaperone data to read again (raised for previews too).
    FlushCache,
    /// `VREvent_ChaperoneRoomSetupStarting`.
    RoomSetupStarting,
    /// `VREvent_ChaperoneRoomSetupCommitted`: room setup, or any application, saved a setup.
    SetupCommitted,
}

impl PlaySpaceEvent {
    /// The event SteamVR raised, if it is one of these.
    pub fn from_event(e: &vr::Event) -> Option<Self> {
        Some(match e.event_type {
            vr::event::STANDING_ZERO_POSE_RESET => Self::StandingReset,
            vr::event::SEATED_ZERO_POSE_RESET => Self::SeatedReset,
            vr::event::CHAPERONE_UNIVERSE_CHANGED => {
                let (from, to) = e.chaperone_universes();
                Self::UniverseChanged { from, to }
            }
            vr::event::CHAPERONE_FLUSH_CACHE => Self::FlushCache,
            vr::event::ROOM_SETUP_STARTING => Self::RoomSetupStarting,
            vr::event::ROOM_SETUP_COMMITTED => Self::SetupCommitted,
            _ => return None,
        })
    }
}

/// What the overlay loop knows of VRChat for walking.
pub struct Moment<'a> {
    pub settings: &'a WalkBoostSettings,
    /// VRChat runs, is in a world and has the scene (not a loading screen, not the dashboard).
    pub walking_allowed: bool,
    /// World and instance from the same service snapshot as the loading and arrival flags.
    pub place: Option<&'a str>,
    pub game_running: bool,
    pub spawn_started: bool,
    pub in_world: bool,
    pub arrived: bool,
    /// Something stands in the play space where it was put (N4N0's menu, the calibration's mirror): moving the play
    /// space would carry the person away from it.
    pub held: bool,
    /// VRChat says the owner is away.
    pub away: bool,
    /// How VRChat says the avatar moves, while it talks to Orbiters.
    pub motion: Option<Motion>,
    /// SteamVR's controllers were read this frame: a stick read after a failed read is the last one's.
    pub input_read: bool,
}

/// Whether [`PlaySpace::live_standing`] follows what the boost shows. It should (it is what applications are given), but
/// a headset's driver may place its raw space otherwise, and that cannot be checked without one: until seen following,
/// the boost does not act on the reading, and if it never does, it goes on without it, as it did before there was one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    /// Since when walking far enough to tell, if yet.
    Unproven(Option<Instant>),
    Follows,
    Unrelated,
}

/// `walk-boost.log` in the logs folder: what the boost did, to read after a headset session (tests keep it in memory).
#[derive(Default)]
struct Log {
    #[cfg(test)]
    said: Vec<String>,
}

impl Log {
    #[cfg(test)]
    fn say(&mut self, what: String) {
        self.said.push(what);
    }

    /// One line, with the time as SteamVR's own logs give it. The boost says little: a walk's start and end at most.
    #[cfg(not(test))]
    fn say(&mut self, what: String) {
        use std::io::Write;
        let dir = orbiters_core::paths::logs_dir();
        let path = dir.join("walk-boost.log");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
            let _ = std::fs::rename(&path, dir.join("walk-boost.previous.log"));
        }
        let t = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        use orbiters_core::app_log::OrLog as _;
        std::fs::create_dir_all(&dir).or_log("a folder could not be made");
        if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(&path) {
            let _ = writeln!(file, "{} {:02}:{:02}:{:02}.{:03} {what}", t.date(), t.hour(), t.minute(), t.second(), t.millisecond());
        }
    }
}

fn length(v: &[f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadRelease {
    Watching,
    Pending,
    Released,
}

/// A recenter made while the walk carried the person: the walk is given back, and once the poses show it, SteamVR is asked
/// for the recenter again.
#[derive(Clone, Copy, Debug)]
struct Recentring {
    since: Instant,
    from: Carrier,
}

/// What the walk given back was carried by, and so what shows it gone.
#[derive(Clone, Copy, Debug)]
enum Carrier {
    /// The headset is no longer there, by about what the driver had carried it.
    Driver { head: [f32; 3], walked: f32 },
    /// The play space is no longer the one seen when our preview was hidden.
    Preview(Option<Matrix34>),
}

/// A walk through the play space given back: its preview is hidden, and SteamVR takes a moment for it.
#[derive(Clone, Debug)]
struct Settling {
    since: Instant,
    /// Where the walk began.
    base: Setup,
    /// Where it had carried the play space.
    walked_to: Matrix34,
}

pub struct WalkBoost {
    pub(super) actions: Option<Walk>,
    carried: Option<Carried>,
    place: Option<String>,
    load_release: LoadRelease,
    handoff_wait: Option<(WhyPlaySpace, Instant)>,
    handoff_preview: Option<Matrix34>,
    last: Option<Instant>,
    /// The manifest could not be loaded: said once.
    gate: Gate,
    /// Since when the stick is pushed with nothing in the walk's way.
    pushed_at: Option<Instant>,
    /// How fast the boost dragged the play space on the last frame (m/s; 0 when it did not).
    boost: f32,
    /// The play space moved on the last frame.
    moving: bool,
    /// The boost's settings last seen (on, strength), and when they last changed.
    seen: Option<(bool, f32)>,
    changed: Option<Instant>,
    /// Room setup started then, and was not saved yet.
    room_setup: Option<Instant>,
    /// When the boost last showed its preview (a seated reset that soon after may be its own).
    shown_at: Option<Instant>,
    /// The headset's frame, when known: steps are whole frames of it, so that the loop's timing noise does not
    /// make some frames move further than others.
    frame: Option<Duration>,
    /// What the boost showed lately (and the base, first), to tell it from another application's show.
    shown: VecDeque<(Instant, Matrix34)>,
    /// A preview of the boost's may still show: a recenter hides it, even when the carry already went.
    showing: bool,
    reading: Reading,
    /// Until the headset's raw-to-standing transform moves, limit unconfirmed preview travel.
    probe: Option<(Matrix34, Option<Instant>)>,
    tracking_lost: Option<Instant>,
    unsafe_preview: bool,
    reset_pending: bool,
    /// Another application moved the play space: where to last, and the boost holds until then at least.
    other_app: Option<(Matrix34, Instant)>,
    /// When it last did so while the boost carried.
    taken_at: Option<Instant>,
    /// Its preview is the one that shows, as far as the boost saw: reverting may not tell, as SteamVR may hand over either
    /// the preview or its own setup.
    other_showing: bool,
    /// Since when the play space moves in this run of frames, for the log.
    run: Option<Instant>,
    log: Log,
    /// The way through SteamVR's driver, when there is one here.
    driver: Option<Box<dyn DriverLink>>,
    /// The walk through it, while it has carried anyone.
    through: Option<Through>,
    driver_session: u32,
    /// Room setup arrived while the chaperone interface was unavailable.
    clear_preview_for_setup: bool,
    /// Where the standing universe last sat: the walk turns with it.
    standing: Option<Matrix34>,
    /// When it last moved far in one turn: the event that says why comes after.
    jumped: Option<Instant>,
    recentring: Option<Recentring>,
    settling: Option<Settling>,
    /// Since when VRChat does not run.
    game_gone: Option<Instant>,
    /// How far from their place the switched-off walk leaves the person, as last said.
    left_said: Option<u16>,
    /// The driver did not move every device: not asked again until the overlay starts over.
    refused: bool,
    refused_with_head_carried: bool,
    proof: Option<Proof>,
    /// The first walk through it was checked, and every device followed.
    proven: bool,
    /// How the walk goes now, and what was last said of it.
    path: WalkPath,
    path_said: Option<WalkPath>,
    /// Which tracking systems the devices come from, when last read, and what of it was last said.
    systems: Option<TrackingSystems>,
    systems_read: Option<Instant>,
    systems_said: Option<TrackingSystems>,
}

impl WalkBoost {
    /// Walk boost with the overlay's actions (none when SteamVR's input could not load them).
    pub fn new(actions: Option<Walk>) -> Self {
        Self {
            actions,
            carried: None,
            place: None,
            load_release: LoadRelease::Watching,
            handoff_wait: None,
            handoff_preview: None,
            last: None,
            gate: Gate::default(),
            boost: 0.0,
            pushed_at: None,
            moving: false,
            seen: None,
            changed: None,
            room_setup: None,
            shown_at: None,
            frame: None,
            shown: VecDeque::new(),
            showing: false,
            reading: Reading::Unproven(None),
            probe: None,
            tracking_lost: None,
            unsafe_preview: false,
            reset_pending: false,
            other_app: None,
            taken_at: None,
            other_showing: false,
            run: None,
            log: Log::default(),
            driver: None,
            through: None,
            driver_session: 0,
            clear_preview_for_setup: false,
            standing: None,
            jumped: None,
            recentring: None,
            settling: None,
            game_gone: None,
            left_said: None,
            refused: false,
            refused_with_head_carried: false,
            proof: None,
            proven: false,
            path: WalkPath::PlaySpace(WhyPlaySpace::NotRunning),
            path_said: None,
            systems: None,
            systems_read: None,
            systems_said: None,
        }
    }

    /// Which tracking systems the devices come from now: more than one, and the walk goes through the play space from the
    /// next step. Said in the log when it changed (the calibrator's state is said with it, never alone).
    pub fn set_tracking_systems(&mut self, systems: TrackingSystems) {
        let said = self.systems_said.as_ref().is_some_and(|s| s.devices == systems.devices && s.head == systems.head);
        if !said {
            self.log.say(systems.line());
            self.systems_said = Some(systems.clone());
        }
        self.systems = Some(systems);
    }

    /// A device came, went or changed role: which tracking systems carry the person is read again on the next frame.
    pub fn devices_changed(&mut self) {
        self.systems_read = None;
    }

    /// The way through SteamVR's driver.
    pub fn set_driver(&mut self, driver: Box<dyn DriverLink>) {
        self.driver = Some(driver);
    }

    /// How the walk goes now, when that changed since this was last asked.
    pub fn path_changed(&mut self) -> Option<WalkPath> {
        let path = self.reported_path(Instant::now());
        (self.path_said != Some(path)).then(|| {
            self.path_said = Some(path);
            path
        })
    }

    fn reported_path(&self, now: Instant) -> WalkPath {
        if self.unsafe_preview && self.path != WalkPath::Driver {
            return WalkPath::PlaySpace(WhyPlaySpace::UnsafePreview);
        }
        if let Some((why, since)) = self.handoff_wait {
            if now.saturating_duration_since(since) >= HANDOFF_NOTICE_AFTER {
                return WalkPath::PlaySpace(why);
            }
        }
        self.path
    }

    fn wait_for_handoff(&mut self, why: WhyPlaySpace, now: Instant) {
        if self.handoff_wait.is_none_or(|(last, _)| last != why) {
            self.handoff_wait = Some((why, now));
            self.log.say(format!("driver handoff paused: {why:?}; keeping the remaining translation and retrying")); // i18n: not shown (walk log)
        }
    }

    fn needs_handoff(&self) -> bool {
        self.systems.as_ref().is_some_and(TrackingSystems::mixed) || self.refused_with_head_carried
    }

    /// The compositor may read a pose between publishing the preview and reducing
    /// the driver translation. Only one slice can be outstanding, even after a stall.
    fn transfer_slice(&mut self, play: &mut dyn PlaySpace, raw: [f32; 3], now: Instant) {
        let Some(live) = play.live_standing() else {
            self.wait_for_handoff(WhyPlaySpace::WaitingForHeadset, now);
            return;
        };
        if self.carried.is_some() && self.handoff_preview.is_some_and(|shown| !same_place(&shown, &live)) {
            self.wait_for_handoff(WhyPlaySpace::WaitingForPreview, now);
            return;
        }
        if self.start_preview(play, Some(live), now).is_err() {
            self.wait_for_handoff(WhyPlaySpace::WaitingForSetup, now);
            return;
        }
        self.handoff_wait = None;
        let (slice, left) = orbiters_smooth::handoff_slice(raw);
        let standing = self.carried.as_ref().expect("preview ready").base.standing;
        self.add_preview(play, turned_back(&standing, slice), now);
        self.driver.as_mut().expect("translation came from driver").send(&WalkNow { offset: left, velocity: [0.0; 3] });
        self.handoff_preview = self.shown.back().map(|(_, shown)| *shown);
        self.moving = true; // Request the next compositor frame, including while the switch is off.
        if left == [0.0; 3] {
            self.log.say("transferred driver offset to the play space in bounded steps, driver zero".to_owned()); // i18n: not shown (walk log)
        }
    }

    /// How the walk goes now.
    fn choose_path(&mut self, settings: &WalkBoostSettings) -> WalkPath {
        let mixed = self.systems.as_ref().is_some_and(TrackingSystems::mixed);
        let wanted = settings.enabled && settings.through_driver && !self.refused && !mixed;
        let Some(driver) = self.driver.as_mut() else { return WalkPath::PlaySpace(WhyPlaySpace::NotRunning) };
        driver.want(wanted);
        if !settings.through_driver {
            return WalkPath::PlaySpace(WhyPlaySpace::Setting);
        }
        // Another tracking system's devices are moved after the driver's walk by whatever aligns them: only the play space
        // carries them with the headset.
        if mixed {
            return WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem);
        }
        if self.refused {
            return WalkPath::PlaySpace(WhyPlaySpace::Refused);
        }
        match driver.state() {
            DriverState::Ready => WalkPath::Driver,
            DriverState::Old => WalkPath::PlaySpace(WhyPlaySpace::OldDriver),
            // The hooks come at its next frame: only while it is off is there nothing to wait for.
            DriverState::Hooking if wanted => WalkPath::Driver,
            DriverState::Hooking | DriverState::NotRunning => WalkPath::PlaySpace(WhyPlaySpace::NotRunning),
        }
    }

    /// Stop at the position currently visible to a device, including the fraction
    /// of the last step already predicted since the overlay published it.
    fn hold_driver(&mut self, elapsed: Duration, why: &str) {
        if let (Some(_), Some(driver)) = (self.through.take(), self.driver.as_mut()) {
            let at = driver.current(elapsed);
            driver.send(&WalkNow { offset: at.offset, velocity: [0.0; 3] });
            self.log.say(format!("{why}: driver offset {:?} m held ({:.2} m), velocity zero", at.offset, length(&at.offset))); // i18n: not shown (walk log)
        }
        self.proof = None;
        self.boost = 0.0;
        self.moving = false;
    }

    /// The headset's frame (from its refresh rate), which steps are counted in.
    pub fn set_frame(&mut self, frame: Option<Duration>) {
        self.frame = frame.filter(|f| !f.is_zero() && f.as_secs_f32() <= MAX_STEP_S);
    }

    /// The play space moved on the last frame: the overlay loop then runs once per frame the compositor shows.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Another application moved the play space lately, and the distance walked went with it: its page says so.
    pub fn taken_lately(&self, now: Instant) -> bool {
        self.taken_at.is_some_and(|t| now.saturating_duration_since(t) < TAKEN_SAID_FOR)
    }

    /// What holds the boost back, if anything, in words for the log.
    fn held_back(&self, m: &Moment, now: Instant) -> Option<&'static str> {
        let since = |t: Instant| now.saturating_duration_since(t);
        if self.actions.is_none() {
            Some("no controls") // i18n: not shown (the walk's log)
        } else if !m.settings.enabled || m.settings.strength <= 0.0 {
            Some("turned off") // i18n: not shown (the walk's log)
        } else if !m.walking_allowed {
            Some("VRChat's scene not in front (dashboard, loading)") // i18n: not shown (the walk's log)
        } else if m.held {
            Some("a menu or the calibration stands in the play space") // i18n: not shown (the walk's log)
        } else if m.away {
            Some("away")
        } else if self.changed.is_some_and(|t| since(t) < MENU_QUIET) {
            Some("a setting just changed") // i18n: not shown (the walk's log)
        } else if self.room_setup.is_some_and(|t| since(t) < ROOM_SETUP) {
            Some("room setup") // i18n: not shown (the walk's log)
        } else if self.other_app.is_some() {
            Some("another application moves the play space") // i18n: not shown (the walk's log)
        } else {
            None
        }
    }

    /// Reads the play space everyone sees: whether it still is what the boost showed. When it is not, another
    /// application showed its own: the carry is over and nothing here touches the play space, which is that
    /// application's now. While it goes on moving it, the boost keeps waiting.
    fn watch_others(&mut self, play: &mut dyn PlaySpace, now: Instant) {
        if self.carried.is_none() && self.other_app.is_none() {
            self.tracking_lost = None;
            return;
        }
        let Some(live) = play.live_standing() else {
            if self.carried.is_some() && now.saturating_duration_since(*self.tracking_lost.get_or_insert(now)) >= READING_TRIAL {
                self.refuse_preview(play, "lost play space tracking"); // i18n: not shown (walk log)
            }
            return;
        };
        self.tracking_lost = None;
        if self.carried.is_some() && !valid_frame(&live) {
            self.refuse_preview(play, "invalid live tracking transform"); // i18n: not shown (walk log)
            return;
        }
        if self.reading == Reading::Unrelated { return; }
        if let Some((place, until)) = self.other_app {
            if !same_place(&place, &live) {
                self.other_app = Some((live, now + OTHER_APP_QUIET));
            } else if now >= until {
                self.other_app = None;
            }
            return;
        }
        let Some(carried) = &self.carried else { return };
        if let Some((start, since)) = self.probe {
            // Different drivers may report a constant origin offset. Test the change,
            // not equality with the chaperone origin, and allow delayed compositor reads.
            if distance(&start, &live) > SAME_PLACE {
                self.probe = None;
            } else if length(&carried.offset) >= SAME_PLACE * 10.0 {
                let since = since.unwrap_or(now);
                self.probe = Some((start, Some(since)));
                if now.saturating_duration_since(since) >= READING_TRIAL {
                    self.refuse_preview(play, "headset did not follow the preview"); // i18n: not shown (walk log)
                }
                return;
            }
        }
        let keep = self.shown.len().saturating_sub(1);
        let late = self.shown.iter().take(keep).take_while(|(at, _)| now.saturating_duration_since(*at) > SHOWN_LATE).count();
        self.shown.drain(..late);
        let ours = self.shown.iter().any(|(_, m)| same_place(m, &live));
        let carried_far = length(&carried.offset) > SAME_PLACE * 10.0;
        if let Reading::Unproven(since) = self.reading {
            if ours && carried_far && !same_place(&carried.base.standing, &live) {
                self.reading = Reading::Follows;
            } else if carried_far {
                let since = since.unwrap_or(now);
                self.reading = if now.saturating_duration_since(since) < READING_TRIAL {
                    Reading::Unproven(Some(since))
                } else {
                    self.log.say(format!("the play space read from the headset's poses does not follow the walk's shows: another application's will not be noticed (read {:?})", live.m)); // i18n: not shown (the walk's log)
                    Reading::Unrelated
                };
            }
            return;
        }
        if !ours {
            let (carried, back) = (length(&carried.offset), distance(&carried.base.standing, &live));
            self.log.say(format!("another application showed its own play space: {carried:.2} m walked are gone, it is {back:.2} m from where the walk began")); // i18n: not shown (the walk's log)
            self.carried = None;
            self.shown.clear();
            self.taken_at = Some(now);
            self.other_showing = true;
            self.other_app = Some((live, now + OTHER_APP_QUIET));
        }
    }

    /// Whether walk boost has any active carry, preview, handoff, or transition that requires per-frame SteamVR polling.
    pub fn has_active_state(&self) -> bool {
        self.carried.is_some()
            || self.through.is_some()
            || self.showing
            || self.moving
            || self.reset_pending
            || self.clear_preview_for_setup
            || self.handoff_wait.is_some()
            || self.handoff_preview.is_some()
            || self.needs_handoff()
            || self.seen.is_some_and(|s| s.0)
            || self.load_release != LoadRelease::Watching
            || self.other_showing
            || self.recentring.is_some()
            || self.settling.is_some()
            || self.driver_holds() != [0.0; 3]
            || self.systems_read.is_none()
    }

    /// Nothing to do this frame: off, and nothing walked is left to give back.
    fn at_rest(&self, settings: &WalkBoostSettings) -> bool {
        !settings.enabled && !self.has_active_state()
    }

    /// What the driver adds to every device's pose now, and how fast that goes on.
    pub fn driven_by(&self) -> WalkNow {
        self.driver.as_ref().map_or_else(WalkNow::default, |d| d.current(Duration::ZERO))
    }

    /// The driver is about to walk the person: the stick was pushed a moment ago (or the walk goes on). VRChat's own first step, which the walk waits for, is
    /// later than that. A stick pushed for longer without a step is not a walk.
    pub fn sets_off(&self) -> bool {
        self.path == WalkPath::Driver && (self.boost > 0.0 || self.pushed_at.is_some_and(|at| at.elapsed() < SETS_OFF_WITHIN))
    }

    /// What the driver adds to every pose now, whoever wrote it: an earlier overlay's too.
    fn driver_holds(&self) -> [f32; 3] {
        self.driver.as_ref().map_or([0.0; 3], |d| d.current(Duration::ZERO).offset)
    }

    /// How far (whole metres) the switched-off walk leaves the person from their place, when that changed since this was last asked.
    pub fn left_changed(&mut self, settings: &WalkBoostSettings) -> Option<Option<u16>> {
        let metres = length(&self.driver_holds()) + self.carried.as_ref().map_or(0.0, |c| length(&c.offset));
        let left = (!settings.enabled && metres >= LEFT_SAID).then(|| (metres.round() as u16).max(1));
        (std::mem::replace(&mut self.left_said, left) != left).then_some(left)
    }

    /// The driver adds nothing to any pose from now on.
    fn drop_driver(&mut self) {
        if let Some(driver) = self.driver.as_mut() {
            driver.send(&WalkNow::default());
        }
        self.through = None;
        self.proof = None;
        self.run = None;
        self.moving = false;
        self.boost = 0.0;
        self.handoff_wait = None;
        self.handoff_preview = None;
    }

    /// Everything walked given back at once, whichever way it went: the person is where they really stand.
    fn give_back(&mut self, play: &mut dyn PlaySpace, why: &str, now: Instant) {
        let raw = self.driver_holds();
        self.drop_driver();
        let preview = self.carried.as_ref().map_or([0.0; 3], |c| c.offset);
        self.shown.clear();
        // Keep someone else's live drag. Only remove a preview we still own.
        if let Some(carried) = self.carried.take() {
            self.showing = false;
            if carried.over_other {
                play.write(&carried.base);
                play.show();
            } else {
                play.hide();
                play.revert();
                self.settling = Some(Settling { since: now, walked_to: carried.shifted().standing, base: carried.base });
            }
        }
        self.probe = None;
        self.log.say(format!("{why}: released driver {raw:?} m and preview {preview:?} m")); // i18n: not shown (walk log)
    }

    /// The play space once the poses show our preview hidden, against where the walk began. SteamVR reads its file for it, which has no recenter made
    /// since it started: the walk's beginning is shown then, or the person would be beside their place by what they had recentred. Whether it is
    /// still waited for.
    fn settle(&mut self, play: &mut dyn PlaySpace, now: Instant) -> bool {
        let Some(s) = self.settling.take() else { return false };
        let waited = now.saturating_duration_since(s.since);
        let live = play.live_standing();
        let gone = live.is_some_and(|live| !same_place(&live, &s.walked_to));
        if !gone && waited < if live.is_some() { HIDES_WITHIN } else { RECENTRE_WAITS } {
            self.settling = Some(s);
            self.moving = true;
            return true;
        }
        if let Some(live) = live.filter(|live| !same_place(live, &s.base.standing)) {
            play.write(&s.base);
            play.show();
            self.shown.push_back((now, s.base.standing));
            self.shown_at = Some(now);
            self.showing = true;
            self.log.say(format!("hidden after {} ms, SteamVR's file has its centre {:.3} m from where the walk began: the walk's beginning is shown", waited.as_millis(), distance(&live, &s.base.standing))); // i18n: not shown (walk log)
        }
        false
    }

    /// "Back to my place".
    pub fn back_to_my_place(&mut self, steamvr: &vr::Client) {
        match steamvr.chaperone_setup() {
            Ok(mut play) => self.give_back(&mut play, "asked for", Instant::now()), // i18n: not shown (walk log)
            Err(_) => {
                self.drop_driver();
                self.reset_pending = true;
            }
        }
    }

    /// Where the standing universe is now, and whether it just went far in one turn.
    fn see_standing(&mut self, live: Matrix34, now: Instant) {
        if self.standing.is_some_and(|was| distance(&was, &live) >= RECENTRE_MOVES) {
            self.jumped = Some(now);
        }
        self.standing = Some(live);
    }

    /// The recenter asked of SteamVR again, once the poses show the walk gone. Whether it is still waited for.
    fn recentre_again(&mut self, play: &mut dyn PlaySpace, now: Instant) -> bool {
        let Some(r) = self.recentring else { return false };
        let waited = now.saturating_duration_since(r.since);
        let head = play.head().map(|m| [m.m[0][3], m.m[1][3], m.m[2][3]]);
        let (gone, shows) = match r.from {
            Carrier::Driver { head: was, walked } => (head.is_some_and(|h| length(&[h[0] - was[0], h[1] - was[1], h[2] - was[2]]) >= walked * 0.5), RECENTRE_SHOWS),
            Carrier::Preview(was) => (was.zip(play.live_standing()).is_some_and(|(was, live)| !same_place(&was, &live)), HIDES_WITHIN),
        };
        if !gone && waited < if head.is_some() { shows } else { RECENTRE_WAITS } {
            self.moving = true;
            return true;
        }
        self.recentring = None;
        if head.is_some() {
            play.recenter();
            self.standing = None;
            self.log.say("recentred again, without the walk".to_owned()); // i18n: not shown (walk log)
        } else {
            self.log.say("the headset is not tracked: SteamVR's saved centre keeps the walk until the next recenter".to_owned()); // i18n: not shown (walk log)
        }
        false
    }

    /// One frame: reads the stick and carries the person further.
    pub fn update(&mut self, steamvr: &vr::Client, m: &Moment) {
        let now = Instant::now();
        if self.at_rest(m.settings) {
            self.last = Some(now);
            self.seen = Some((false, m.settings.strength));
            self.moving = false;
            if self.place.as_deref() != m.place {
                self.place = m.place.map(str::to_owned);
            }
            return;
        }
        if self.systems_read.is_none_or(|t| now.saturating_duration_since(t) >= SYSTEMS_EVERY) {
            self.systems_read = Some(now);
            let devices = (0..MAX_DEVICES as u32)
                .filter(|&i| steamvr.is_connected(i))
                .map(|i| (i, steamvr.device_class(i), steamvr.string_property(i, vr::prop::TRACKING_SYSTEM_NAME)));
            let drivers = steamvr.driver_names();
            let drivers = (!drivers.is_empty()).then_some(drivers);
            self.set_tracking_systems(TrackingSystems::of(devices.collect::<Vec<_>>(), drivers));
        }
        let Ok(mut setup) = steamvr.chaperone_setup() else {
            if self.needs_handoff() {
                if let Some(driver) = self.driver.as_mut() {
                    driver.sync_session();
                }
                let elapsed = self.last.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
                self.hold_driver(elapsed, "waiting for the play space"); // i18n: not shown (walk log)
                if self.driver.as_ref().is_some_and(|d| d.current(elapsed).offset != [0.0; 3]) {
                    self.wait_for_handoff(WhyPlaySpace::WaitingForSetup, now);
                }
            } else {
                self.handoff_wait = None;
            }
            return;
        };
        if self.reset_pending {
            self.let_go(&mut setup, "tracking reset while setup was unavailable"); // i18n: not shown (walk log)
            self.reset_pending = false;
        }
        let actions = self.actions;
        // The overlay loop read every action set this frame (actions::Actions::update).
        let stick = || {
            let walk = actions?;
            let action = if m.settings.hand == Hand::Left { walk.left } else { walk.right };
            let stick = steamvr.input().ok()?.analog(action).ok()?;
            stick.active.then_some([stick.x, stick.y])
        };
        let frame = || {
            let mut poses = [Pose::default(); MAX_DEVICES];
            steamvr.poses(Universe::Standing, &mut poses);
            let device = match m.settings.follow {
                Follow::Head => 0,
                Follow::Hand => {
                    let role = if m.settings.hand == Hand::Left { vr::ControllerRole::LeftHand } else { vr::ControllerRole::RightHand };
                    steamvr.controller_index(role).unwrap_or(0)
                }
            };
            let pose = poses[device as usize];
            pose.pose_is_valid.then_some(pose.device_to_absolute)
        };
        self.step(&mut setup, m, stick, frame, Instant::now());
    }

    /// One frame at `now`, reading what SteamVR says only when needed: the stick (`None`: not active) and where
    /// forward points (the head or the walking hand, `None` while not tracked).
    pub fn step(
        &mut self,
        play: &mut dyn PlaySpace,
        m: &Moment,
        stick: impl FnOnce() -> Option<[f32; 2]>,
        frame: impl FnOnce() -> Option<Matrix34>,
        now: Instant,
    ) {
        let elapsed = self.last.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        let real_dt = elapsed.as_secs_f32().min(MAX_STEP_S);
        let mut dt = elapsed.as_secs_f32();
        if let (Some(frame), true) = (self.frame, dt > 0.0) {
            // Whole frames: the loop waits for each of the compositor's frames while walking, give or take a little.
            let f = frame.as_secs_f32();
            dt = (dt / f).round().max(1.0) * f;
        }
        let dt = dt.min(MAX_STEP_S);
        self.last = Some(now);
        self.moving = false;
        let session = self.driver.as_mut().map_or(0, |driver| driver.sync_session());
        if self.driver_session != session {
            if self.driver_session != 0 {
                // SteamVR dropped its previous client previews when that session ended.
                self.carried = None;
                self.showing = false;
                self.shown.clear();
                self.other_app = None;
                self.other_showing = false;
                self.reading = Reading::Unproven(None);
                self.unsafe_preview = false;
                self.probe = None;
            }
            self.handoff_wait = None;
            self.handoff_preview = None;
            self.driver_session = session;
            self.refused = false;
            self.refused_with_head_carried = false;
            self.standing = None;
            self.through = None;
            self.proof = None;
            self.proven = false;
            self.recentring = None;
            self.settling = None;
        }
        if m.settings.enabled && self.seen.is_some_and(|s| !s.0) { self.unsafe_preview = false; }
        let seen = (m.settings.enabled, m.settings.strength);
        let switched_off = !m.settings.enabled && self.seen.is_some_and(|s| s.0);
        if self.seen.is_some_and(|s| s != seen) {
            self.changed = Some(now);
        }
        self.seen = Some(seen);
        self.watch_others(play, now);
        let path = self.choose_path(m.settings);
        if path != self.path {
            self.path = path;
            self.log.say(format!("the walk goes {path:?}")); // i18n: not shown (the walk's log)
        }
        if self.clear_preview_for_setup {
            if let Some(driver) = self.driver.as_mut() {
                driver.send(&WalkNow::default());
            }
            self.release_preview_for_setup(play);
            self.clear_preview_for_setup = false;
        }
        self.observe_world(play, m, now);
        if self.settle(play, now) || self.recentre_again(play, now) {
            return;
        }
        // Off, or carried by the play space: a recenter is still to be told from a drag.
        if self.through.is_none() && self.driver_holds() != [0.0; 3] {
            if let Some(live) = play.live_standing() {
                self.see_standing(live, now);
            }
        }
        let stopping_active_driver = switched_off && self.through.is_some();
        if !m.settings.enabled {
            if switched_off {
                if let Some(c) = &self.carried {
                    let raw = self.driver.as_ref().map_or([0.0; 3], |d| d.current(elapsed).offset);
                    self.log.say(format!("turned off: play space offset {:?} m held ({:.2} m), preview left in place; driver offset {raw:?} m held", c.offset, length(&c.offset))); // i18n: not shown (walk log)
                } else if self.through.is_none() {
                    let offset = self.driver.as_ref().map_or([0.0; 3], |d| d.current(elapsed).offset);
                    self.log.say(format!("turned off: no active carry, driver offset {offset:?} m left in place")); // i18n: not shown (walk log)
                }
                self.hold_driver(elapsed, "turned off"); // i18n: not shown (walk log)
                self.run = None;
            }
            self.gate.carries(now, false, m.motion.as_ref());
        }
        if self.load_release == LoadRelease::Released && !m.arrived && !m.spawn_started {
            self.gate.carries(now, false, m.motion.as_ref());
            return;
        }
        let parked_this_frame = path != WalkPath::Driver && self.through.is_some();
        if parked_this_frame {
            self.hold_driver(elapsed, "switching to the play space"); // i18n: not shown (walk log)
        }
        if self.needs_handoff() {
            let raw = self.driver.as_ref().map_or([0.0; 3], |d| d.current(Duration::ZERO).offset);
            if raw != [0.0; 3] {
                if parked_this_frame || stopping_active_driver {
                    // This frame already includes the last coast of the driver walk.
                    self.moving = true;
                } else {
                    self.transfer_slice(play, raw, now);
                }
                return;
            }
        }
        self.handoff_wait = None;
        self.handoff_preview = None;
        if !m.settings.enabled || parked_this_frame {
            return;
        }
        let advanced = if path == WalkPath::Driver {
            self.advance_through(play, m, stick, frame, real_dt, now)
        } else {
            self.advance(play, m, stick, frame, dt, now)
        };
        match advanced {
            Ok(()) => {
                if self.run.is_none() {
                    self.run = Some(now);
                    let carried = self.through.as_ref().map_or_else(|| self.carried.as_ref().map_or(0.0, |c| length(&c.offset)), |t| length(&t.offset));
                    self.log.say(format!("walking: {carried:.2} m on the current transport")); // i18n: not shown (the walk's log)
                }
            }
            Err(why) => {
                if let Some(start) = self.run.take() {
                    let carried = self.through.as_ref().map_or_else(|| self.carried.as_ref().map_or(0.0, |c| length(&c.offset)), |t| length(&t.offset));
                    let lasted = now.saturating_duration_since(start).as_secs_f32();
                    self.log.say(format!("stopped after {lasted:.2} s, {carried:.2} m on the current transport: {why}")); // i18n: not shown (the walk's log)
                }
            }
        }
    }

    fn observe_world(&mut self, play: &mut dyn PlaySpace, m: &Moment, now: Instant) {
        // An absent game or a missing log is not a departure. OnLeftRoom keeps
        // the known place and clears both flags in the same service snapshot.
        if !m.game_running {
            self.place = None;
            self.load_release = LoadRelease::Watching;
            // VRChat closed: there is no avatar left where the walk went, only a play space that is off.
            if (self.carried.is_some() || self.driver_holds() != [0.0; 3]) && now.saturating_duration_since(*self.game_gone.get_or_insert(now)) >= VRCHAT_GONE {
                self.give_back(play, "VRChat closed", now); // i18n: not shown (walk log)
            }
            return;
        }
        self.game_gone = None;
        if m.place.is_none() && self.place.is_none() {
            return;
        }
        let changed = m.place.is_some_and(|p| self.place.as_deref() != Some(p));
        if changed {
            self.place = m.place.map(str::to_owned);
        }
        if m.arrived || m.spawn_started {
            if (changed || self.load_release == LoadRelease::Pending) && self.load_release != LoadRelease::Released {
                self.log.say(format!("current carry kept: spawning already started or local player arrived (spawn_started={}, arrived={})", m.spawn_started, m.arrived)); // i18n: not shown (walk log)
            }
            self.load_release = LoadRelease::Watching;
            return;
        }
        if (changed || !m.in_world) && self.load_release == LoadRelease::Watching {
            self.load_release = LoadRelease::Pending;
        }
        if self.load_release != LoadRelease::Pending || m.walking_allowed {
            return;
        }
        self.give_back(play, "world loading before local arrival", now); // i18n: not shown (walk log)
        self.load_release = LoadRelease::Released;
    }

    /// Where the stick wants to go now in the standing universe, at what speed, or why it does not. Asked once a frame:
    /// VRChat's gate counts its calls.
    fn wanted(
        &mut self,
        m: &Moment,
        stick: impl FnOnce() -> Option<[f32; 2]>,
        frame: impl FnOnce() -> Option<Matrix34>,
        now: Instant,
    ) -> Result<([f32; 3], f32), &'static str> {
        let held = self.held_back(m, now);
        let stick = if held.is_none() && m.input_read { stick() } else { None };
        let pushed = stick.is_some_and(|s| push(s) > 0.0);
        self.pushed_at = pushed.then(|| self.pushed_at.unwrap_or(now));
        let was_carrying = self.gate.since.is_some();
        let boost = std::mem::take(&mut self.boost);
        let carries = self.gate.carries(now, pushed, m.motion.as_ref());
        if was_carrying != carries || (pushed && self.gate.logged.is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(1))) {
            self.gate.logged = Some(now);
            let age = m.motion.and_then(|m| m.speed_at_ms).map(|at| {
                (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64).saturating_sub(at)
            });
            self.log.say(format!("motion gate={carries} stick={stick:?} raw={:?} age_ms={age:?} held={held:?} input={} boost={}", m.motion, m.input_read, boost)); // i18n: not shown (diagnostic log)
        }
        if let Some(why) = held {
            return Err(why);
        }
        if !m.input_read {
            return Err("the controllers could not be read"); // i18n: not shown (the walk's log)
        }
        let Some(stick) = stick else { return Err("the stick is not active") }; // i18n: not shown (the walk's log)
        if !pushed {
            return Err("the stick was let go"); // i18n: not shown (the walk's log)
        }
        if !carries {
            return Err("VRChat motion is stopped or uncertain"); // i18n: not shown (the walk's log)
        }
        let Some(frame) = frame() else { return Err("forward is not tracked") }; // i18n: not shown (the walk's log)
        let dir = direction(stick, &frame);
        if dir == [0.0; 3] {
            return Err("no way forward"); // i18n: not shown (the walk's log)
        }
        Ok((dir, RUN_SPEED * m.settings.strength.clamp(0.0, 1.0) * WalkBoostSettings::MAX_EXTRA))
    }

    /// A step further through the driver, or why not. The walk's speed follows the stick within [`WALK_ACCELERATION`], and what
    /// it covered at the speed last written is what the driver has been adding since, so the two agree at every moment:
    /// the driver's own coasting stops at [`MAX_STEP_S`] as this does, after a stall too.
    fn advance_through(
        &mut self,
        play: &mut dyn PlaySpace,
        m: &Moment,
        stick: impl FnOnce() -> Option<[f32; 2]>,
        frame: impl FnOnce() -> Option<Matrix34>,
        dt: f32,
        now: Instant,
    ) -> Result<(), &'static str> {
        let wanted = self.wanted(m, stick, frame, now);
        if let Some(live) = play.live_standing() {
            self.see_standing(live, now);
        }
        let standing = self.standing.unwrap_or(Matrix34::IDENTITY);
        let goal = wanted.map_or([0.0; 3], |(dir, speed)| dir.map(|d| d * speed));
        let idle = self.through.is_none_or(|t| t.velocity == [0.0; 3]);
        if idle && goal == [0.0; 3] {
            return wanted.map(drop);
        }
        let mut through = self.through.unwrap_or_else(|| {
            let origin = self.driver.as_ref().map_or([0.0; 3], |d| d.current(Duration::from_secs_f32(dt)).offset);
            Through { offset: origin, ..Through::default() }
        });
        let before = through;
        for (o, v) in through.offset.iter_mut().zip(through.velocity_raw) {
            *o += v * dt;
        }
        let change = [0, 1, 2].map(|i| goal[i] - through.velocity[i]);
        let most = WALK_ACCELERATION * dt;
        let scale = if length(&change) > most { most / length(&change) } else { 1.0 };
        for (v, c) in through.velocity.iter_mut().zip(change) {
            *v += c * scale;
        }
        through.velocity_raw = turned(&standing, through.velocity);
        if through != before {
            if let Some(driver) = self.driver.as_mut() {
                driver.send(&WalkNow { offset: through.offset, velocity: through.velocity_raw });
            }
        }
        self.through = Some(through);
        self.boost = length(&through.velocity);
        self.moving = self.boost > 0.0;
        self.check_proof(play, standing, now);
        wanted.map(drop)
    }

    /// Whether every device went where the walk should have put it: see [`Proof`]. What another application does to the play
    /// space does not count against it, and starts the check over.
    fn check_proof(&mut self, play: &mut dyn PlaySpace, standing: Matrix34, now: Instant) {
        if self.proven {
            return;
        }
        let Some(through) = self.through else { return };
        let stale = self.proof.as_ref().is_some_and(|p| now.saturating_duration_since(p.since) > PROOF_WITHIN || !same_place(&p.standing, &standing));
        if stale {
            self.proof = None;
        }
        let Some(proof) = &self.proof else {
            self.proof = Some(Proof { since: now, offset: through.offset, standing, devices: play.devices() });
            return;
        };
        let moved = [0, 1, 2].map(|i| through.offset[i] - proof.offset[i]);
        if length(&moved) < PROOF_METRES {
            return;
        }
        let expected = turned_back(&standing, moved);
        let devices = play.devices();
        let mut lines = Vec::new();
        let mut behind = false;
        let mut head_followed = false;
        for (device, then) in &proof.devices {
            let Some((_, now_at)) = devices.iter().find(|(d, _)| d == device) else { continue };
            let went = [0, 1, 2].map(|i| now_at[i] - then[i]);
            let missed = length(&[went[0] - expected[0], went[1] - expected[1], went[2] - expected[2]]);
            let system = self.systems.as_ref().and_then(|s| s.of_device(*device)).map(|s| format!(" ({s})")).unwrap_or_default();
            lines.push(format!("device {device}{system} {:.2} m, missed by {missed:.2}", length(&went))); // i18n: not shown (the walk's log)
            if *device == 0 {
                head_followed = missed <= PROOF_MISS_METRES;
            }
            behind |= missed > PROOF_MISS_METRES;
        }
        if lines.is_empty() {
            self.proof = None;
            return;
        }
        let poses = self.driver.as_mut().map_or(0, |d| d.walked());
        let asked = length(&moved);
        if behind {
            self.log.say(format!("through the driver: NOT every device followed {asked:.2} m ({}), {poses} poses moved: the walk goes back to the play space", lines.join("; "))); // i18n: not shown (the walk's log)
            self.refused = true;
            self.refused_with_head_carried = head_followed;
            // The controllers went without the headset: there is nothing of the person's to keep, and hands metres away reach no menu.
            if !head_followed {
                self.drop_driver();
            }
        } else {
            self.log.say(format!("through the driver: every device followed {asked:.2} m ({}), {poses} poses moved", lines.join("; "))); // i18n: not shown (the walk's log)
            self.proven = true;
        }
        self.proof = None;
    }

    /// A step further through the play space, or why not.
    fn advance(
        &mut self,
        play: &mut dyn PlaySpace,
        m: &Moment,
        stick: impl FnOnce() -> Option<[f32; 2]>,
        frame: impl FnOnce() -> Option<Matrix34>,
        dt: f32,
        now: Instant,
    ) -> Result<(), &'static str> {
        let (dir, speed) = self.wanted(m, stick, frame, now)?;
        if dt <= 0.0 {
            return Err("the first frame"); // i18n: not shown (the walk's log)
        }
        let step = dir.map(|d| d * speed * dt);
        if !step.iter().all(|s| s.is_finite()) {
            return Err("a step that is not a number"); // i18n: not shown (the walk's log)
        }
        if self.unsafe_preview || self.tracking_lost.is_some() || self.probe.is_some_and(|(_, waiting)| waiting.is_some()) {
            return Err("unconfirmed play space"); // i18n: not shown (walk log)
        }
        if self.carried.is_none() {
            let Some(live) = play.live_standing() else { return Err("waiting for headset tracking") }; // i18n: not shown (walk log)
            if !valid_frame(&live) {
                self.refuse_preview(play, "invalid live tracking transform"); // i18n: not shown (walk log)
                return Err("invalid headset transform"); // i18n: not shown (walk log)
            }
            self.start_preview(play, (self.reading == Reading::Follows).then_some(live), now)?;
            if matches!(self.reading, Reading::Unproven(_)) { self.probe = Some((live, None)); }
        }
        self.add_preview(play, step, now);
        self.boost = speed * dir[0].hypot(dir[2]);
        self.moving = true;
        Ok(())
    }

    fn start_preview(&mut self, play: &mut dyn PlaySpace, live: Option<Matrix34>, now: Instant) -> Result<(), &'static str> {
        if self.unsafe_preview { return Err("play space refused"); } // i18n: not shown (walk log)
        if self.carried.is_none() {
            // No preview of the boost's shows now: the working copy reverts to SteamVR's own setup or to another
            // application's preview. The walk starts from what everyone sees, whichever that is.
            play.revert();
            let Some(own) = play.read() else { return Err("SteamVR gave no setup") }; // i18n: not shown (the walk's log)
            if !own.valid() || live.as_ref().is_some_and(|m| !valid_frame(m)) {
                self.refuse_preview(play, "invalid play space"); // i18n: not shown (walk log)
                return Err("invalid play space"); // i18n: not shown (walk log)
            }
            let base = live.map_or_else(|| own.clone(), |live| own.at_live(&live));
            // The beginning of an earlier walk, still shown by us ([`WalkBoost::settle`]), is nobody else's.
            let still_ours = self.showing && self.shown.back().is_some_and(|(_, m)| same_place(m, &base.standing));
            let over_other = self.other_showing || !still_ours && !same_place(&own.standing, &base.standing);
            if over_other {
                self.log.say(format!("the walk starts on another application's play space, {:.2} m from SteamVR's own setup", distance(&own.standing, &base.standing))); // i18n: not shown (the walk's log)
            }
            self.shown.clear();
            self.shown.push_back((now, base.standing));
            self.carried = Some(Carried { base, over_other, offset: [0.0; 3] });
        }
        Ok(())
    }

    fn add_preview(&mut self, play: &mut dyn PlaySpace, step: [f32; 3], now: Instant) {
        let carried = self.carried.as_mut().expect("set above");
        for (o, s) in carried.offset.iter_mut().zip(step) {
            *o += s;
        }
        let setup = carried.shifted();
        play.write(&setup);
        play.show();
        self.shown.push_back((now, setup.standing));
        self.showing = true;
        self.shown_at = Some(now);
    }

    fn say_put_back(&mut self, why: &str) {
        if let Some(carried) = &self.carried {
            let walked = length(&carried.offset);
            let o = carried.offset;
            self.log.say(format!("back where the carry began, {walked:.2} m ago: {why}; play space offset [{:.3}, {:.3}, {:.3}] taken back, never saved", o[0], o[1], o[2])); // i18n: not shown (the walk's log)
        }
    }

    fn refuse_preview(&mut self, play: &mut dyn PlaySpace, why: &'static str) {
        self.restore_owned(play);
        self.unsafe_preview = true;
        self.log.say(format!("preview refused: {why}")); // i18n: not shown (walk log)
        crate::mismatch::menu_event(&format!("Fast walk preview refused: {why}")); // i18n: not shown (diagnostics)
    }

    /// Never hide a foreign drag after it replaced our preview.
    pub(super) fn restore_owned(&mut self, play: &mut dyn PlaySpace) {
        self.probe = None;
        self.handoff_preview = None;
        if self.carried.is_some() {
            self.let_go(play, "releasing our preview"); // i18n: not shown (walk log)
        }
    }

    /// The driver outlives the overlay, so what it holds is given back here. SteamVR owns a client's preview and drops it on disconnect.
    pub fn stop(&mut self) {
        let raw = self.driver_holds();
        self.drop_driver();
        self.log.say(format!("overlay ended: driver offset {raw:?} m given back")); // i18n: not shown (walk log)
        if let Some(c) = &self.carried {
            self.log.say(format!("overlay ended: leaving preview {:?} m to SteamVR on disconnect", c.offset)); // i18n: not shown (walk log)
        }
    }

    /// Room setup needs the person's saved physical room. Hide our own preview,
    /// even if it began on another app's drag. Never replay that old drag into
    /// calibration. A foreign preview that has already replaced ours is theirs.
    fn release_preview_for_setup(&mut self, play: &mut dyn PlaySpace) {
        self.probe = None;
        self.settling = None;
        self.unsafe_preview = false;
        self.reading = Reading::Unproven(None);
        self.moving = false;
        self.boost = 0.0;
        self.shown.clear();
        if self.carried.take().is_some() {
            play.hide();
            play.revert();
        }
        self.showing = false;
        self.other_app = None;
        self.other_showing = false;
    }

    /// What a person did to the play space itself (a recenter, room setup): SteamVR's own setup is theirs now, and no
    /// preview of the boost's stays over it, even one whose carry another application seemed to end a moment ago (the
    /// recentred play space, read before SteamVR's event came).
    fn let_go(&mut self, play: &mut dyn PlaySpace, why: &str) {
        self.probe = None;
        self.settling = None;
        self.unsafe_preview = false;
        self.reading = Reading::Unproven(None);
        self.say_put_back(why);
        self.moving = false;
        self.boost = 0.0;
        self.shown.clear();
        self.carried = None;
        self.other_app = None;
        self.other_showing = false;
        if std::mem::take(&mut self.showing) {
            play.hide();
            play.revert();
        }
    }

    /// One of SteamVR's play-space events (see [`WalkBoost::play_space_event_in`]).
    pub fn play_space_event(&mut self, steamvr: &vr::Client, event: PlaySpaceEvent) {
        match steamvr.chaperone_setup() {
            Ok(mut setup) => self.play_space_event_in(&mut setup, event, Instant::now()),
            Err(_) => match event {
                PlaySpaceEvent::RoomSetupStarting => self.start_room_setup(Instant::now()),
                PlaySpaceEvent::SetupCommitted => self.room_setup = None,
                PlaySpaceEvent::StandingReset => self.reset_pending = true,
                PlaySpaceEvent::SeatedReset if self.shown_at.is_none_or(|t| t.elapsed() >= OWN_EVENTS) => self.reset_pending = true,
                PlaySpaceEvent::UniverseChanged { from, to } if from != to => {
                    self.drop_driver();
                    self.reset_pending = true;
                }
                _ => {}
            },
        }
    }

    fn start_room_setup(&mut self, now: Instant) {
        self.handoff_wait = None;
        self.handoff_preview = None;
        self.room_setup = Some(now);
        self.clear_preview_for_setup = true;
        self.through = None;
        self.proof = None;
        self.run = None;
        self.recentring = None;
        if let Some(driver) = self.driver.as_mut() {
            driver.sync_session();
            driver.send(&WalkNow::default());
        }
        self.moving = false;
        self.boost = 0.0;
        self.log.say("room setup starting: driver offset and velocity zero, releasing the walk preview".to_owned()); // i18n: not shown (walk log)
    }

    /// Whether a reset is only SteamVR's word for our own preview hidden or the walk's beginning shown, both after a walk given back. Taken for a
    /// person's it ended the wait for the poses, and the person stayed beside their place (batch 1317, the simulator).
    fn own_reset(&mut self, play: &mut dyn PlaySpace, event: PlaySpaceEvent) -> bool {
        let beginning_shows = self.carried.is_none() && self.showing;
        let own = self.settling.is_some()
            || beginning_shows && event == PlaySpaceEvent::StandingReset && play.live_standing().is_some_and(|live| self.shown.iter().any(|(_, m)| same_place(m, &live)));
        if own {
            self.log.say(format!("{event:?} is our own: the walk given back (its preview still hiding: {})", self.settling.is_some())); // i18n: not shown (walk log)
        }
        own
    }

    /// One of SteamVR's play-space events at `now`, with `play`. What a person does ends the carry at once, the play
    /// space back to SteamVR's own setup (theirs now): a recenter, a seated reset (not within [`OWN_EVENTS`] of the
    /// boost's own preview: the boost moves the seated zero too, and that may be its echo), another tracking universe,
    /// room setup (which also holds the boost until it is saved). The rest, raised for every preview the boost shows
    /// and for other applications, changes nothing: the boost never looks at SteamVR's setup while its carry shows
    /// (reverting the working copy to look put the play space back where it started, the person's position reset,
    /// until the next push showed the carry again).
    pub fn play_space_event_in(&mut self, play: &mut dyn PlaySpace, event: PlaySpaceEvent, now: Instant) {
        let raw = self.driver_holds();
        if matches!(event, PlaySpaceEvent::StandingReset | PlaySpaceEvent::SeatedReset) && self.own_reset(play, event) {
            return;
        }
        let centred = |h: &Matrix34| h.m[0][3].hypot(h.m[2][3]) <= AT_CENTRE && h.m[2][2] >= AT_CENTRE_AHEAD;
        if raw == [0.0; 3] && self.showing && event == PlaySpaceEvent::StandingReset {
            let live = play.live_standing();
            let moved = live.is_some_and(|live| !self.shown.iter().any(|(_, m)| same_place(m, &live)));
            if moved && play.head().is_some_and(|h| centred(&h)) {
                self.recentring = Some(Recentring { since: now, from: Carrier::Preview(live) });
                self.log.say("a recenter under our preview: the preview goes, and the centre is taken again without it".to_owned()); // i18n: not shown (walk log)
            }
        }
        if raw != [0.0; 3] && matches!(event, PlaySpaceEvent::StandingReset | PlaySpaceEvent::SeatedReset) {
            if let Some(live) = play.live_standing() {
                self.see_standing(live, now);
            }
            let jumped = self.jumped.is_some_and(|t| now.saturating_duration_since(t) <= EVENT_LATE);
            let head = play.head().filter(|h| event == PlaySpaceEvent::StandingReset && jumped && centred(h));
            if let Some(h) = head {
                self.jumped = None;
                self.drop_driver();
                self.recentring = Some(Recentring { since: now, from: Carrier::Driver { head: [h.m[0][3], h.m[1][3], h.m[2][3]], walked: length(&raw) } });
                self.log.say(format!("a recenter with driver offset {raw:?} m: given back, and the centre is taken again without it")); // i18n: not shown (walk log)
            } else {
                self.log.say(format!("{event:?} with driver offset {raw:?} m, not a recenter (the play space jumped: {jumped}): the walk goes on")); // i18n: not shown (walk log)
            }
        }
        let own_echo = self.shown_at.is_some_and(|t| now.saturating_duration_since(t) < OWN_EVENTS);
        match event {
            PlaySpaceEvent::StandingReset => self.let_go(play, "a recenter"), // i18n: not shown (the walk's log)
            PlaySpaceEvent::SeatedReset if !own_echo => self.let_go(play, "a seated reset"), // i18n: not shown (the walk's log)
            PlaySpaceEvent::UniverseChanged { from, to } if from != to => {
                self.drop_driver();
                self.let_go(play, "another tracking universe"); // i18n: not shown (the walk's log)
            }
            PlaySpaceEvent::RoomSetupStarting => {
                self.start_room_setup(now);
                self.watch_others(play, now);
                self.say_put_back("room setup"); // i18n: not shown (walk log)
                self.release_preview_for_setup(play);
                self.clear_preview_for_setup = false;
            }
            // Room setup saved its play space: the boost may move it. Another application's saved change leaves the
            // carry as it is (it goes back to that setup when the carry ends).
            PlaySpaceEvent::SetupCommitted => self.room_setup = None,
            PlaySpaceEvent::SeatedReset | PlaySpaceEvent::UniverseChanged { .. } | PlaySpaceEvent::FlushCache => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_smooth::HANDOFF_SLICE_M;

    fn yaw(degrees: f32) -> Matrix34 {
        let (s, c) = degrees.to_radians().sin_cos();
        // A rotation about +Y (a head turned left by `degrees`).
        Matrix34 { m: [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 1.7], [-s, 0.0, c, 0.0]] }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn the_stick_points_where_the_head_looks() {
        // Looking down −Z: forward is −Z, right is +X.
        assert!(close(direction([0.0, 1.0], &yaw(0.0)), [0.0, 0.0, -1.0]));
        assert!(close(direction([1.0, 0.0], &yaw(0.0)), [1.0, 0.0, 0.0]));
        // Turned left a quarter: forward is −X.
        assert!(close(direction([0.0, 1.0], &yaw(90.0)), [-1.0, 0.0, 0.0]));
        // The dead zone, and half a push.
        assert_eq!(direction([0.05, 0.05], &yaw(0.0)), [0.0; 3]);
        let half = direction([0.0, 0.56], &yaw(0.0));
        assert!((half[2] + 0.5).abs() < 1e-3, "{half:?}");
    }

    #[test]
    fn carrying_moves_tracking_and_keeps_the_walls_in_the_room() {
        let standing = yaw(30.0);
        let wall = Quad { corners: [[1.0, 0.0, 1.0], [1.0, 2.0, 1.0], [1.0, 2.0, -1.0], [1.0, 0.0, -1.0]] };
        let carried = Carried { over_other: false, base: Setup { standing, seated: None, bounds: vec![wall] }, offset: [0.5, 0.0, -2.0] };
        let Setup { standing: moved, bounds, .. } = carried.shifted();
        // A device fixed in the room (raw p) reads `offset` further in the standing universe.
        let raw = [0.3, 1.2, 0.4];
        let standing_of = |z: &Matrix34, p: [f32; 3]| {
            let d = [p[0] - z.m[0][3], p[1] - z.m[1][3], p[2] - z.m[2][3]];
            [0, 1, 2].map(|c| z.m[0][c] * d[0] + z.m[1][c] * d[1] + z.m[2][c] * d[2])
        };
        let before = standing_of(&standing, raw);
        let after = standing_of(&moved, raw);
        assert!(close([after[0] - before[0], after[1] - before[1], after[2] - before[2]], [0.5, 0.0, -2.0]));
        // A wall corner sits at the same place in the room.
        let room = |z: &Matrix34, c: [f32; 3]| [0, 1, 2].map(|r| z.m[r][0] * c[0] + z.m[r][1] * c[1] + z.m[r][2] * c[2] + z.m[r][3]);
        assert!(close(room(&standing, wall.corners[0]), room(&moved, bounds[0].corners[0])));
    }

    #[test]
    fn readings_that_are_not_numbers_do_not_move() {
        assert_eq!(push([f32::NAN, 0.5]), 0.0);
        assert_eq!(direction([f32::NAN, 1.0], &yaw(0.0)), [0.0; 3]);
        let mut broken = yaw(0.0);
        broken.m[0][2] = f32::NAN;
        assert_eq!(direction([0.0, 1.0], &broken), [0.0; 3]);
    }

    #[test]
    fn native_speed_resumes_without_release_and_threshold_rounding_does_not_flap() {
        let t = Instant::now();
        let mut g = Gate::default();
        let mut m = Motion { speed: 0.25, ..Motion::default() };
        assert!(!g.carries(t, true, Some(&m)), "wait for native start; no timed allowance");
        m.speed = 0.5;
        assert!(g.carries(t, true, Some(&m)));
        for frame in 1..3000 {
            m.speed = if frame % 2 == 0 { 0.25 } else { 0.5 };
            assert!(g.carries(t + Duration::from_millis(frame * 10), true, Some(&m)));
        }
        m.speed = 0.0;
        assert!(g.carries(t + Duration::from_secs(30), true, Some(&m)));
        assert!(!g.carries(t + Duration::from_secs(30) + STILL_FOR, true, Some(&m)));
        for sec in 31..60 { assert!(!g.carries(t + Duration::from_secs(sec), true, Some(&m))); }
        m.speed = 1.0;
        assert!(g.carries(t + Duration::from_secs(60), true, Some(&m)));
    }

    #[test]
    fn carries_only_while_vrchat_walks() {
        let start = Instant::now();
        for hz in [72, 90] {
            for speed in [1.0, 2.0, 4.0] {
                let mut g = Gate::default();
                let mut m = Motion { speed, speed_at_ms: Some(1), ..Motion::default() };
                for frame in 0..30 * hz {
                    let now = start + Duration::from_secs_f64(frame as f64 / hz as f64);
                    let motion = if frame > 0 && frame % 19 == 0 { None } else { Some(&m) };
                    assert!(g.carries(now, true, motion));
                }
                let now = start + Duration::from_secs(30);
                m.speed = 0.0;
                assert!(g.carries(now, true, Some(&m)));
                assert!(!g.carries(now + STILL_FOR, true, Some(&m)));
                m.speed = 4.0;
                assert!(g.carries(now + Duration::from_secs(1), true, Some(&m)));
                m.in_station = true;
                assert!(!g.carries(now, true, Some(&m)));
                m.in_station = false;
                assert!(!g.carries(now, false, Some(&m)));
                assert!(g.carries(now, true, Some(&m)));
            }
        }
    }

    /// How SteamVR's working copy, preview and saved setup relate. Without a headset that cannot be checked, so walk
    /// boost must hold under each.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    enum Semantics {
        /// A preview is a copy of the working copy when shown; reverting the working copy gives the preview while one
        /// shows (what the boost assumed until now).
        #[default]
        Snapshot,
        /// A shown preview follows the working copy until hidden, and reverting re-reads the saved setup (SteamVR's
        /// log reads the chaperone file at each revert): reverting while a preview shows puts the play space back.
        Bound,
        /// A preview is a copy when shown; reverting gives the saved setup.
        SnapshotRevertSaved,
    }

    const EVERY_SEMANTICS: [Semantics; 3] = [Semantics::Snapshot, Semantics::Bound, Semantics::SnapshotRevertSaved];

    /// SteamVR's chaperone as walk boost meets it: a saved setup, the preview that shows (the live setup while it
    /// does), and the working copy.
    #[derive(Default)]
    struct Room {
        saved: Setup,
        /// A recenter of this session, which SteamVR's file has not: it is live until a preview is hidden.
        unsaved: Option<Setup>,
        /// SteamVR hides late, as the simulator showed: for this many of its frames the poses and the setup are still the preview's, and what is
        /// shown meanwhile is lost.
        hides_after: u32,
        hiding: Option<(Setup, u32)>,
        preview: Option<Setup>,
        working: Setup,
        shows: usize,
        hides: usize,
        reverts: usize,
        semantics: Semantics,
        /// The preview that shows is another application's: this one's working copy has no hold on it.
        theirs: bool,
        /// The headset is not tracked: the play space cannot be read.
        untracked: bool,
        /// What the reading is off by, for a driver whose raw space is not the one the setup is given in.
        reading_off: f32,
        ignores_preview: bool,
    }

    impl Room {
        fn new(standing: Matrix34) -> Self {
            Self { saved: Setup { standing, ..Default::default() }, ..Default::default() }
        }

        fn with(semantics: Semantics) -> Self {
            Self { semantics, ..Self::new(Matrix34::IDENTITY) }
        }

        /// What every application sees.
        fn live(&self) -> &Setup {
            if let Some((still, _)) = &self.hiding {
                return still;
            }
            self.preview.as_ref().unwrap_or(self.own())
        }

        /// One of SteamVR's frames.
        fn frame(&mut self) {
            self.hiding = self.hiding.take().and_then(|(still, left)| (left > 1).then(|| (still, left - 1)));
        }

        fn own(&self) -> &Setup {
            self.unsaved.as_ref().unwrap_or(&self.saved)
        }
    }

    impl PlaySpace for Room {
        fn revert(&mut self) {
            self.reverts += 1;
            if let Some((still, _)) = &self.hiding {
                self.working = still.clone();
                return;
            }
            self.working = match self.semantics {
                Semantics::Snapshot => self.live().clone(),
                Semantics::Bound | Semantics::SnapshotRevertSaved => self.own().clone(),
            };
            if self.semantics == Semantics::Bound && self.preview.is_some() && !self.theirs {
                self.preview = Some(self.working.clone());
            }
        }

        fn read(&mut self) -> Option<Setup> {
            Some(self.working.clone())
        }

        fn write(&mut self, setup: &Setup) {
            self.working = setup.clone();
            if self.semantics == Semantics::Bound && self.preview.is_some() && !self.theirs {
                self.preview = Some(self.working.clone());
            }
        }

        fn show(&mut self) {
            if self.hiding.is_some() {
                return;
            }
            self.preview = Some(self.working.clone());
            self.theirs = false;
            self.shows += 1;
        }

        fn hide(&mut self) {
            self.hiding = (self.hides_after > 0).then(|| (self.live().clone(), self.hides_after));
            self.preview = None;
            self.unsaved = None;
            self.theirs = false;
            self.hides += 1;
        }

        fn live_standing(&mut self) -> Option<Matrix34> {
            let mut live = if self.ignores_preview { self.saved.standing } else { self.live().standing };
            live.m[0][3] += self.reading_off;
            (!self.untracked).then_some(live)
        }
    }

    impl Room {
        /// OVR Advanced Settings' Space Drag at one tick: its own working copy shown, the saved setup moved by what it
        /// was dragged, with nothing of the boost's carry.
        fn other_app_shows(&mut self, dragged: [f32; 3]) {
            let mut theirs = self.saved.clone();
            for (row, d) in theirs.standing.m.iter_mut().zip(dragged) {
                row[3] -= d;
            }
            self.preview = Some(theirs);
            self.theirs = true;
        }
    }

    fn settings() -> WalkBoostSettings {
        WalkBoostSettings { enabled: true, strength: 0.5, ..Default::default() }
    }

    fn moment<'a>(settings: &'a WalkBoostSettings, place: Option<&'a str>) -> Moment<'a> {
        Moment { settings, walking_allowed: true, place, game_running: true, spawn_started: false, in_world: true, arrived: true, held: false, away: false, motion: Some(Motion { speed: 4.0, ..Motion::default() }), input_read: true }
    }

    fn boost() -> WalkBoost {
        WalkBoost::new(Some(Walk { set: 1, left: 2, right: 3 }))
    }

    const FORWARD: Option<[f32; 2]> = Some([0.0, 1.0]);

    /// The play space's standing origin, moved by the carry, as `room` shows it.
    fn carried_by(room: &Room) -> [f32; 3] {
        let (live, saved) = (&room.live().standing.m, &room.saved.standing.m);
        [0, 1, 2].map(|r| saved[r][3] - live[r][3])
    }

    #[test]
    fn carries_and_puts_back() {
        let (s, mut room, mut walk) = (settings(), Room::new(Matrix34::IDENTITY), boost());
        let t0 = Instant::now();
        let frame = |ms: u64| t0 + Duration::from_millis(ms);
        let m = moment(&s, Some("wrld_1"));
        walk.step(&mut room, &m, || FORWARD, || Some(yaw(0.0)), frame(0));
        assert!(!walk.moving(), "the first frame only starts the clock");
        walk.step(&mut room, &m, || FORWARD, || Some(yaw(0.0)), frame(10));
        assert!(walk.moving() && room.preview.is_some());
        // 10 ms at the full push: 4 m/s × 0.5 × 2 more, ahead (−Z) of the head.
        assert!(close(carried_by(&room), [0.0, 0.0, -0.04]), "{:?}", carried_by(&room));
        // Controllers that could not be read this frame: no step on a stale stick.
        walk.step(&mut room, &Moment { input_read: false, ..moment(&s, Some("wrld_1")) }, || FORWARD, || Some(yaw(0.0)), frame(20));
        assert!(!walk.moving());
        // Let go: the play space stays where it was carried.
        walk.step(&mut room, &m, || Some([0.0, 0.0]), || Some(yaw(0.0)), frame(30));
        assert!(!walk.moving() && room.preview.is_some() && room.hides == 0);
        // The delayed place signal keeps the visible position. Room setup releases both layers.
        let before = room.live().clone();
        walk.step(&mut room, &moment(&s, Some("wrld_2")), || None, || None, frame(40));
        assert_eq!(room.live(), &before);
        walk.play_space_event_in(&mut room, PlaySpaceEvent::RoomSetupStarting, frame(50));
        assert!(room.preview.is_none() && room.hides == 1 && room.working == room.saved);
    }

    /// Walks forward `steps` frames of 10 ms from `from` ms; returns the time of the last step.
    fn walk_for(walk: &mut WalkBoost, room: &mut Room, s: &WalkBoostSettings, t0: Instant, from: u64, steps: u64) -> u64 {
        let m = moment(s, None);
        for i in 0..=steps {
            walk.step(room, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(from + i * 10));
        }
        from + steps * 10
    }

    /// Turn off while moving. Both tracking paths hold the position at the switch
    /// through idle frames, an external room transform and the next enable.
    #[test]
    fn turning_it_off_holds_the_visible_position_and_resumes_from_there() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let s = settings();
        let off = WalkBoostSettings { enabled: false, ..s.clone() };
        for semantics in EVERY_SEMANTICS {
            let (mut room, mut walk) = (Room::with(semantics), boost());
            let end = walk_for(&mut walk, &mut room, &s, t0, 0, 50);
            let visible = room.live().clone();
            assert!(length(&carried_by(&room)) > 0.5);
            let writes = (room.shows, room.hides, room.reverts);
            walk.step(&mut room, &moment(&off, None), || FORWARD, || Some(yaw(0.0)), at(end + 10));
            walk.step(&mut room, &moment(&s, None), || None, || None, at(end + 20));
            assert_eq!(room.live(), &visible);
            assert_eq!((room.shows, room.hides, room.reverts), writes);
            assert!(walk.log.said.iter().any(|l| l.contains("turned off: play space offset")));
            walk.step(&mut room, &moment(&off, None), || None, || None, at(end + 40));
            room.other_app_shows([9.0, 0.0, 1.0]);
            let theirs = room.live().clone();
            walk.step(&mut room, &moment(&off, None), || None, || None, at(end + 400));
            walk.step(&mut room, &moment(&s, None), || None, || None, at(end + 500));
            assert_eq!(room.live(), &theirs);
            assert_eq!((room.shows, room.hides, room.reverts), writes);
            walk.step(&mut room, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(end + 3000));
            let displacement = distance(&room.live().standing, &theirs.standing);
            assert!((displacement - 0.2).abs() < 1e-4, "{semantics:?}: only a new step from the external preview");
        }

        let fake = Fake::new();
        let mut walk = through_driver(&fake);
        let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
        for i in 0..=100u64 {
            walk.step(&mut rig, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(i * 10));
        }
        let visible = fake.at(Duration::from_millis(10)).offset;
        assert!(length(&visible) > 0.5);
        walk.step(&mut rig, &moment(&off, None), || FORWARD, || Some(yaw(0.0)), at(1010));
        assert_eq!(fake.at(Duration::from_secs(5)), WalkNow { offset: visible, velocity: [0.0; 3] });
        assert!(walk.log.said.iter().any(|l| l.contains("turned off: driver offset") && l.contains("velocity zero")));
        rig.other_app_moves(placed(34.0, [3.0, 0.0, -1.0]));
        let head = rig.head_standing();
        // Both the existing and a replacement overlay resume without adding the retained offset twice.
        for mut overlay in [walk, through_driver(&fake)] {
            overlay.step(&mut rig, &moment(&s, None), || None, || None, at(2000));
            assert_eq!(rig.head_standing(), head);
            overlay.step(&mut rig, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(4000));
            assert_eq!(fake.at(Duration::ZERO).offset, visible);
            overlay.step(&mut rig, &moment(&off, None), || None, || None, at(4000));
        }
        // Fresh install: off; a new session turns it off unless kept on.
        assert!(!WalkBoostSettings::default().enabled && !WalkBoostSettings::default().keep_on);
        assert!(WalkBoostSettings { enabled: true, ..Default::default() }.off_at_start());
        assert!(!WalkBoostSettings { enabled: true, keep_on: true, ..Default::default() }.off_at_start());
        assert!(!WalkBoostSettings::default().off_at_start());
    }

    #[test]
    fn events_never_move_the_play_space() {
        let quiet = [PlaySpaceEvent::FlushCache, PlaySpaceEvent::UniverseChanged { from: 7, to: 7 }, PlaySpaceEvent::SetupCommitted];
        for semantics in EVERY_SEMANTICS {
            let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
            let t0 = Instant::now();
            let mut last = walk_for(&mut walk, &mut room, &s, t0, 0, 10);
            let mut expected = carried_by(&room);
            assert!(expected[2] < -0.3, "{semantics:?}: carried {expected:?}");
            for (round, after) in [5u64, 500, 1200, 2500, 6000].into_iter().enumerate() {
                let at = last + after;
                for event in quiet {
                    walk.play_space_event_in(&mut room, event, t0 + Duration::from_millis(at));
                    assert!(
                        close(carried_by(&room), expected),
                        "{semantics:?}: {event:?} {after} ms after a step moved {expected:?} to {:?}",
                        carried_by(&room)
                    );
                }
                // A seated reset just after the boost's own preview may be its echo: nothing either.
                if after < 1000 {
                    walk.play_space_event_in(&mut room, PlaySpaceEvent::SeatedReset, t0 + Duration::from_millis(at));
                    assert!(close(carried_by(&room), expected), "{semantics:?}: an echo moved the play space");
                }
                assert_eq!((room.hides, room.reverts), (0, 1), "{semantics:?}: reverted once, at the start, and never hidden");
                // Walking on carries on from where the person is, every round.
                last = walk_for(&mut walk, &mut room, &s, t0, at + 10, 5);
                assert!(carried_by(&room)[2] < expected[2] - 0.15, "{semantics:?} round {round}: the walk goes on");
                expected = carried_by(&room);
            }
        }
    }

    /// A recenter ends the carry at once, the play space back to SteamVR's own new setup: the next push starts from
    /// it, never thrown by the distance walked before (the old rebase kept the carry on the new setup: a recenter, or
    /// a setup someone saved with the carry in it, threw the person that far).
    #[test]
    fn a_recenter_ends_the_carry_without_throwing_the_person() {
        for semantics in EVERY_SEMANTICS {
            for steamvr_drops_the_preview in [true, false] {
                let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
                let t0 = Instant::now();
                let last = walk_for(&mut walk, &mut room, &s, t0, 0, 20);
                assert!(carried_by(&room)[2] < -0.7);
                // The person recentres: SteamVR saves a new standing zero.
                let mut recentred = yaw(90.0);
                recentred.m[0][3] = 0.4;
                room.saved.standing = recentred;
                if steamvr_drops_the_preview {
                    room.preview = None;
                }
                walk.play_space_event_in(&mut room, PlaySpaceEvent::StandingReset, t0 + Duration::from_millis(last + 5));
                let case = format!("{semantics:?}, preview dropped: {steamvr_drops_the_preview}");
                assert!(room.preview.is_none(), "{case}: the carry ended");
                assert!(room.live().close_to(&room.saved), "{case}: the recentred setup is the live one");
                // The next push starts from the recentred setup: two steps away from it (the first after a pause moves
                // 50 ms' worth at most, then 10 ms, at 4 m/s), not the 0.8 m walked before on top.
                walk_for(&mut walk, &mut room, &s, t0, last + 100, 1);
                let moved = carried_by(&room);
                let distance = (moved[0] * moved[0] + moved[2] * moved[2]).sqrt();
                assert!((distance - 0.24).abs() < 1e-3, "{case}: two steps from the new setup, not {distance} m");
            }
        }
    }

    #[test]
    fn a_seated_reset_after_the_walk_another_universe_and_room_setup_end_the_carry() {
        for semantics in EVERY_SEMANTICS {
            let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
            let t0 = Instant::now();
            let last = walk_for(&mut walk, &mut room, &s, t0, 0, 10);
            walk.play_space_event_in(&mut room, PlaySpaceEvent::SeatedReset, t0 + Duration::from_millis(last + 1500));
            assert!(room.preview.is_none() && room.live().close_to(&room.saved), "{semantics:?}: a seated reset, long after");

            let last = walk_for(&mut walk, &mut room, &s, t0, last + 2000, 10);
            assert!(room.preview.is_some());
            walk.play_space_event_in(&mut room, PlaySpaceEvent::UniverseChanged { from: 1, to: 2 }, t0 + Duration::from_millis(last + 5));
            assert!(room.preview.is_none(), "{semantics:?}: another tracking universe");

            // Room setup: back at once, and the boost holds until the new setup is saved.
            let last = walk_for(&mut walk, &mut room, &s, t0, last + 100, 10);
            walk.play_space_event_in(&mut room, PlaySpaceEvent::RoomSetupStarting, t0 + Duration::from_millis(last + 5));
            assert!(room.preview.is_none());
            let last = walk_for(&mut walk, &mut room, &s, t0, last + 100, 10);
            assert!(room.preview.is_none() && !walk.moving(), "{semantics:?}: held during room setup");
            walk.play_space_event_in(&mut room, PlaySpaceEvent::SetupCommitted, t0 + Duration::from_millis(last + 5));
            walk_for(&mut walk, &mut room, &s, t0, last + 100, 2);
            assert!(walk.moving() && room.preview.is_some(), "{semantics:?}: saved, the boost moves the new play space");
        }
    }

    #[test]
    fn steps_are_whole_frames() {
        let (s, mut walk, mut room) = (settings(), boost(), Room::new(Matrix34::IDENTITY));
        let frame = Duration::from_secs_f32(1.0 / 90.0);
        walk.set_frame(Some(frame));
        let t0 = Instant::now();
        let m = moment(&s, None);
        // The loop's turns land a little early or late on the compositor's frames.
        let mut last = 0.0;
        for (i, us) in [0u64, 11_900, 21_400, 34_100, 44_000, 67_300].into_iter().enumerate() {
            walk.step(&mut room, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_micros(us));
            let now = -carried_by(&room)[2];
            let step = now - last;
            last = now;
            if i == 0 {
                continue;
            }
            // 4 m/s × 0.5 × 2 = 4 m/s: a whole number of frames' worth each time (one, but two after the late turn).
            let frames = step / (4.0 * frame.as_secs_f32());
            assert!((frames - frames.round()).abs() < 1e-3 && frames.round() >= 1.0, "step {i}: {frames} frames");
        }
        assert!((last - 4.0 * 6.0 * frame.as_secs_f32()).abs() < 1e-3, "six frames in all: {last}");
    }

    #[test]
    fn waits_while_the_stick_drives_a_menu() {
        let (mut s, mut room, mut walk) = (settings(), Room::new(Matrix34::IDENTITY), boost());
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        walk.step(&mut room, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(0));
        // The Walk boost radial turned: the stick is on the Action Menu for a moment.
        s.strength = 0.6;
        walk.step(&mut room, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(10));
        walk.step(&mut room, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(1000));
        assert!(!walk.moving() && room.preview.is_none());
        walk.step(&mut room, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), at(1600));
        assert!(walk.moving());
        // Something else of ours open, or the owner away: it waits too.
        let held = Moment { held: true, ..moment(&s, None) };
        walk.step(&mut room, &held, || FORWARD, || Some(yaw(0.0)), at(1610));
        assert!(!walk.moving());
        let away = Moment { away: true, ..moment(&s, None) };
        walk.step(&mut room, &away, || FORWARD, || Some(yaw(0.0)), at(1620));
        assert!(!walk.moving());
        // VRChat says the avatar stands still: a push does not start the carry.
        let still = Moment { motion: Some(Motion { in_station: false, speed: 0.0, speed_at_ms: None }), ..moment(&s, None) };
        walk.step(&mut room, &still, || FORWARD, || Some(yaw(0.0)), at(1630));
        assert!(!walk.moving());
    }

    fn metres(v: [f32; 3]) -> f32 {
        length(&v)
    }

    /// A first walk with the play space read back, so that the reading is known to follow.
    fn proven(walk: &mut WalkBoost, room: &mut Room, s: &WalkBoostSettings, t0: Instant) -> u64 {
        let last = walk_for(walk, room, s, t0, 0, 30);
        assert_eq!(walk.reading, Reading::Follows);
        last
    }

    /// The reset Enzo met (2026-11-07), as his logs suggest: OVR Advanced Settings wrote the play space right after most of his
    /// walks (its Space Drag on Y, B and the right thumbrest), its show has none of the carry, so he went back where the
    /// walk began, and the next push threw him forward by all of it. That throw is what must never happen again.
    #[test]
    fn another_application_s_show_puts_the_person_back_once_and_the_next_push_starts_from_there() {
        for semantics in EVERY_SEMANTICS {
            let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
            let t0 = Instant::now();
            let last = proven(&mut walk, &mut room, &s, t0);
            let last = walk_for(&mut walk, &mut room, &s, t0, last + 10, 200);
            assert!(metres(carried_by(&room)) > 8.0, "{semantics:?}: {:?}", carried_by(&room));
            // The other application shows its play space: back, by its doing.
            room.other_app_shows([0.0; 3]);
            let idle = moment(&s, None);
            walk.step(&mut room, &idle, || None, || None, t0 + Duration::from_millis(last + 10));
            assert!(walk.carried.is_none() && walk.taken_lately(t0 + Duration::from_millis(last + 10)));
            assert!(room.theirs && room.hides == 0, "{semantics:?}: its preview stays as it is");
            // Pushing at once: the boost holds until it has been quiet a moment, and shows nothing over it.
            let shows = room.shows;
            let at = walk_for(&mut walk, &mut room, &s, t0, last + 20, 5);
            assert!(!walk.moving() && room.shows == shows && room.theirs, "{semantics:?}: no fight over the play space");
            // Then a walk from there, a step away: not the 8 m walked before.
            walk_for(&mut walk, &mut room, &s, t0, at + 500, 1);
            assert!(walk.moving());
            assert!(metres(carried_by(&room)) < 0.5, "{semantics:?}: thrown {:?}", carried_by(&room));
        }
    }

    /// A drag that goes on while the stick is pushed: nobody flickers between the two, and the boost waits for it.
    #[test]
    fn a_drag_under_way_is_not_fought_and_what_it_did_stays_under_the_next_walk() {
        for semantics in EVERY_SEMANTICS {
            let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
            let t0 = Instant::now();
            let mut at = proven(&mut walk, &mut room, &s, t0) + 10;
            let m = moment(&s, None);
            let mut dragged = 0.0;
            for _ in 0..60 {
                dragged += 0.03;
                room.other_app_shows([dragged, 0.0, 0.0]);
                walk.step(&mut room, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(at));
                assert!(!walk.moving() && room.theirs, "{semantics:?}: the boost keeps out of it");
                assert!((carried_by(&room)[0] - dragged).abs() < 1e-3, "{semantics:?}: the drag is what shows");
                at += 10;
            }
            // Let go of the drag: after a quiet moment the walk starts on top of what it did.
            walk.step(&mut room, &m, || None, || None, t0 + Duration::from_millis(at + 500));
            assert!(walk.other_app.is_none(), "{semantics:?}: quiet");
            walk_for(&mut walk, &mut room, &s, t0, at + 600, 1);
            let moved = carried_by(&room);
            assert!(walk.moving() && (moved[0] - dragged).abs() < 1e-3, "{semantics:?}: the drag is kept: {moved:?}");
            assert!(moved[2] < -0.05 && moved[2] > -0.5, "{semantics:?}: a step ahead of it: {moved:?}");
            // A world change keeps both offsets. Room setup clears our preview without republishing the old drag.
            walk.step(&mut room, &moment(&s, Some("wrld_2")), || None, || None, t0 + Duration::from_millis(at + 700));
            assert!(close(carried_by(&room), moved));
            let shows = room.shows;
            walk.play_space_event_in(&mut room, PlaySpaceEvent::RoomSetupStarting, t0 + Duration::from_millis(at + 710));
            assert_eq!(room.live(), &room.saved, "{semantics:?}: physical room in setup");
            assert_eq!(room.shows, shows, "never republish the earlier drag into calibration");
        }
    }

    /// The boost's own shows, read back a little late, are its own.
    #[test]
    fn its_own_shows_read_late_are_its_own() {
        struct Late(Room, VecDeque<Matrix34>);
        impl PlaySpace for Late {
            fn revert(&mut self) {
                self.0.revert()
            }
            fn read(&mut self) -> Option<Setup> {
                self.0.read()
            }
            fn write(&mut self, setup: &Setup) {
                self.0.write(setup)
            }
            fn show(&mut self) {
                self.0.show();
                self.1.push_back(self.0.live().standing);
            }
            fn hide(&mut self) {
                self.0.hide()
            }
            fn live_standing(&mut self) -> Option<Matrix34> {
                // Ten frames behind.
                if self.1.len() > 10 {
                    self.1.pop_front();
                }
                Some(self.1.front().copied().unwrap_or(self.0.live().standing))
            }
        }
        let (s, mut walk, mut late) = (settings(), boost(), Late(Room::new(Matrix34::IDENTITY), VecDeque::new()));
        let t0 = Instant::now();
        let m = moment(&s, None);
        for i in 0..500 {
            walk.step(&mut late, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(i * 10));
            assert!(walk.taken_at.is_none(), "frame {i}");
        }
        assert_eq!(walk.reading, Reading::Follows);
        assert!(metres(carried_by(&late.0)) > 19.0);
    }

    #[test]
    fn frozen_tracking_refuses_the_preview_and_restores_the_original_room() {
        for semantics in EVERY_SEMANTICS {
            let (s, mut walk, mut room) = (settings(), boost(), Room::with(semantics));
            let original = room.saved.clone();
            room.ignores_preview = true;
            let t = Instant::now();
            let at = walk_for(&mut walk, &mut room, &s, t, 0, 100);
            assert!(metres(carried_by(&room)) < 0.3 && !walk.moving());
            walk_for(&mut walk, &mut room, &s, t, at, 400);
            assert!(room.preview.is_none() && room.working == original && room.saved == original);
            assert_eq!(room.hides, 1);
            assert_eq!(walk.reported_path(t), WalkPath::PlaySpace(WhyPlaySpace::UnsafePreview));
            room.ignores_preview = false;
            walk.play_space_event_in(&mut room, PlaySpaceEvent::UniverseChanged { from: 1, to: 2 }, t + Duration::from_secs(6));
            walk_for(&mut walk, &mut room, &s, t, 6010, 100);
            assert!(walk.moving());
            walk.restore_owned(&mut room);
            assert!(room.preview.is_none() && room.working == original);
        }
    }

    #[test]
    fn raw_tracking_loss_stops_writes_even_when_standing_poses_still_arrive() {
        let (s, mut walk, mut room) = (settings(), boost(), Room::new(Matrix34::IDENTITY));
        let t = Instant::now();
        let last = proven(&mut walk, &mut room, &s, t);
        room.untracked = true;
        let shows = room.shows;
        walk_for(&mut walk, &mut room, &s, t, last + 10, 400);
        assert_eq!(room.shows, shows);
        assert!(walk.unsafe_preview && room.preview.is_none() && room.working == room.saved);
    }

    #[test]
    fn broken_room_geometry_is_never_shown() {
        for bad in [Matrix34 { m: [[0.0; 4]; 3] }, Matrix34 { m: [[f32::NAN; 4]; 3] }] {
            let mut room = Room::new(Matrix34::IDENTITY);
            let mut invalid_live = Room::new(bad);
            let mut first = boost();
            walk_for(&mut first, &mut invalid_live, &settings(), Instant::now(), 0, 30);
            assert_eq!(invalid_live.shows, 0);
            assert!(first.unsafe_preview);
            room.saved.seated = Some(bad);
            let mut walk = boost();
            walk_for(&mut walk, &mut room, &settings(), Instant::now(), 0, 30);
            assert_eq!(room.shows, 0);
            assert!(walk.unsafe_preview);
        }
    }

    /// A reading that does not follow what is shown tells nothing: the boost carries on as it would without one, and
    /// never takes its own walk for another application's.
    #[test]
    fn a_reading_that_does_not_follow_is_left_alone() {
        let (s, mut walk, mut room) = (settings(), boost(), Room::new(Matrix34::IDENTITY));
        room.reading_off = 3.0;
        let t0 = Instant::now();
        walk_for(&mut walk, &mut room, &s, t0, 0, 400);
        assert_eq!(walk.reading, Reading::Unrelated);
        assert!(walk.taken_at.is_none() && walk.moving());
        assert_eq!(room.reverts, 1, "one carry all along");
        assert!(walk.log.said.iter().any(|l| l.contains("does not follow")), "{:?}", walk.log.said);
    }

    /// No reading while the headset is not tracked: nothing is decided on it, and a walk held up by that goes on.
    #[test]
    fn tracking_lost_a_moment_decides_nothing() {
        let (s, mut walk, mut room) = (settings(), boost(), Room::new(Matrix34::IDENTITY));
        let t0 = Instant::now();
        let last = proven(&mut walk, &mut room, &s, t0);
        let before = carried_by(&room);
        room.untracked = true;
        for i in 1..=30u64 {
            walk.step(&mut room, &moment(&s, None), || FORWARD, || None, t0 + Duration::from_millis(last + i * 10));
            assert!(!walk.moving(), "no way forward without tracking");
        }
        assert!(walk.carried.is_some() && close(carried_by(&room), before), "it stays where it is");
        room.untracked = false;
        walk_for(&mut walk, &mut room, &s, t0, last + 310, 1);
        let moved = metres(carried_by(&room)) - metres(before);
        assert!(walk.moving() && moved > 0.0 && moved < 0.3, "on from there: {moved}");
    }

    /// A recenter read as a move of the play space before SteamVR's event says what it is: its preview still goes.
    #[test]
    fn a_recenter_seen_before_its_event_still_hides_the_preview() {
        let (s, mut walk, mut room) = (settings(), boost(), Room::new(Matrix34::IDENTITY));
        let t0 = Instant::now();
        let last = proven(&mut walk, &mut room, &s, t0);
        room.other_app_shows([0.4, 0.0, 0.0]);
        walk.step(&mut room, &moment(&s, None), || None, || None, t0 + Duration::from_millis(last + 10));
        assert!(walk.carried.is_none());
        walk.play_space_event_in(&mut room, PlaySpaceEvent::StandingReset, t0 + Duration::from_millis(last + 20));
        assert!(room.preview.is_none() && walk.other_app.is_none(), "SteamVR's own setup, and free to walk");
    }

    /// A small repeatable noise (xorshift).
    fn noise(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// A long walk with all that comes with it, at 90, 60, 45 and 30 frames a second: stalls, tracking lost, the stick
    /// let go, the avatar stopped by VRChat, recenters, another world and another application's drags. Between two frames
    /// the play space moves one step at most, unless another application or a person moved it at that very moment.
    #[test]
    fn a_long_walk_never_jumps() {
        for semantics in EVERY_SEMANTICS {
            let s = WalkBoostSettings { enabled: true, strength: 1.0, ..Default::default() };
            let (mut walk, mut room, mut state) = (boost(), Room::with(semantics), 0x9E37_79B9_7F4A_7C15u64);
            walk.set_frame(Some(Duration::from_secs_f32(1.0 / 90.0)));
            let t0 = Instant::now();
            let (mut ms, mut last, mut jumps_by_others, mut walked) = (0.0f64, carried_by(&room), 0, 0.0);
            let mut push_for = 0u32;
            let mut heading = 0.0f32;
            // Ten minutes of frames: each frame rate at least twice, and with this noise 9 stalls, 4 recenters and 11 changes of world.
            while ms < 10.0 * 60.0 * 1000.0 {
                let roll = noise(&mut state) % 5_000;
                // The frame rate falls and comes back; now and then a long stall.
                let frame_ms = [11.1, 16.7, 22.2, 33.3][(ms / 60_000.0) as usize % 4] + if roll == 0 { 400.0 } else { 0.0 };
                ms += frame_ms;
                let now = t0 + Duration::from_micros((ms * 1000.0) as u64);
                if push_for == 0 && noise(&mut state) % 40 == 0 {
                    push_for = (noise(&mut state) % 400) as u32;
                }
                push_for = push_for.saturating_sub(1);
                heading += (noise(&mut state) % 7) as f32 - 3.0;
                // A neutral reading is release; unavailable input must not rearm a safety stop.
                let stick = Some([0.0, if push_for > 0 { 1.0 } else { 0.0 }]);
                let tracked = noise(&mut state) % 500 != 0;
                room.untracked = !tracked;
                // Another application's drag, a recenter, another world: all may move the play space in one go.
                let event = noise(&mut state) % 4_000;
                let mut moved_by_someone = false;
                if event < 3 {
                    room.other_app_shows([0.1 * event as f32, 0.0, 0.0]);
                    moved_by_someone = true;
                } else if event == 3 {
                    walk.play_space_event_in(&mut room, PlaySpaceEvent::StandingReset, now);
                    moved_by_someone = true;
                }
                let place = if event == 4 { "wrld_2" } else { "wrld_1" };

                // This fixture models total speed including injection; zero still models a freeze.
                let speed = (noise(&mut state) % 8) as f32;
                let m = Moment { place: Some(place), motion: Some(Motion { in_station: false, speed, speed_at_ms: None }), ..moment(&s, None) };
                walk.step(&mut room, &m, || stick, || tracked.then(|| yaw(heading)), now);
                let at = carried_by(&room);
                let jump = metres([at[0] - last[0], at[1] - last[1], at[2] - last[2]]);
                // 8 m/s for 50 ms at most.
                assert!(moved_by_someone || jump <= 0.4 + 1e-2, "{semantics:?} at {ms} ms: a jump of {jump} m");
                if moved_by_someone {
                    jumps_by_others += 1;
                } else {
                    walked += jump;
                }
                last = at;
            }
            assert!(walked > 300.0 && jumps_by_others > 15, "{semantics:?}: walked {walked} m with {jumps_by_others} moves by others");
        }
    }

    #[test]
    fn quitting_gives_the_driver_s_walk_back_and_an_overlay_after_a_crash_takes_it_over() {
        let fake = Fake::new();
        let s = settings();
        let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
        let mut walk = through_driver(&fake);
        let start = Instant::now();
        let tick = |ms| start + Duration::from_millis(ms);
        let step = |walk: &mut WalkBoost, rig: &mut Rig, ms| {
            walk.step(rig, &moment(&s, Some("world")), || FORWARD, || Some(yaw(0.0)), tick(ms));
        };
        for frame in 0..=50 {
            step(&mut walk, &mut rig, frame * 10);
        }
        let at_disconnect = fake.at(Duration::from_millis(4)).offset;
        walk.step(&mut rig, &Moment { walking_allowed: false, ..moment(&s, None) }, || None, || None, tick(504));
        assert_eq!(fake.at(Duration::ZERO).offset, at_disconnect, "losing the place on quit cannot unwind the carry");
        let visible = fake.at(Duration::from_millis(2)).offset;
        walk.stop();
        assert_eq!(fake.at(Duration::from_secs(60)), WalkNow::default(), "nobody restarts SteamVR to be back where they stand");
        // One that died gave nothing back: the one started in its place goes on from there.
        fake.send_initial(visible);
        let mut walk = through_driver(&fake);
        step(&mut walk, &mut rig, 700);
        step(&mut walk, &mut rig, 710);
        assert_eq!(fake.at(Duration::ZERO).offset, visible);
        step(&mut walk, &mut rig, 720);
        let delta = length(&minus(fake.at(Duration::ZERO).offset, visible));
        assert!(delta > 0.0 && delta < 0.01, "only the fresh step: {delta}");
        {
            let mut driver = fake.0.lock().unwrap();
            driver.session += 1;
            driver.written = WalkNow::default();
        }
        step(&mut walk, &mut rig, 730);
        assert_eq!(fake.at(Duration::ZERO).offset, [0.0; 3], "same overlay, new runtime");
    }

    /// The driver as a test sees it: what it was last written, and what it would add at each moment.
    #[derive(Default)]
    struct FakeDriver {
        session: u32,
        state: Option<DriverState>,
        wanted: bool,
        written: WalkNow,
        written_at: Option<Instant>,
        writes: usize,
    }

    /// A shared handle to it: the boost owns the link, the test looks at the same one.
    #[derive(Clone)]
    struct Fake(std::sync::Arc<std::sync::Mutex<FakeDriver>>);

    impl DriverLink for Fake {
        fn state(&mut self) -> DriverState {
            let d = self.0.lock().unwrap();
            d.state.unwrap_or(if d.wanted { DriverState::Ready } else { DriverState::Hooking })
        }
        fn want(&mut self, on: bool) {
            self.0.lock().unwrap().wanted = on;
        }
        fn sync_session(&mut self) -> u32 {
            self.0.lock().unwrap().session
        }
        fn current(&self, elapsed: Duration) -> WalkNow {
            self.at(elapsed)
        }
        fn send(&mut self, walk: &WalkNow) {
            let mut d = self.0.lock().unwrap();
            d.written = *walk;
            d.writes += 1;
        }
    }

    impl Fake {
        fn new() -> Self {
            Self(Default::default())
        }

        /// What the driver adds to a pose at `now`, written at the last `at`.
        fn at(&self, age: Duration) -> WalkNow {
            self.0.lock().unwrap().written.after(age.as_micros() as u64)
        }

        fn send_initial(&self, offset: [f32; 3]) {
            self.0.lock().unwrap().written = WalkNow { offset, velocity: [0.0; 3] };
        }

        fn set(&self, state: DriverState) {
            self.0.lock().unwrap().state = Some(state);
        }
    }

    /// The headset (and other devices) as SteamVR gives them with the driver in the way: each raw pose moved by the walk, then
    /// read in the universe that shows. What moves the play space is [`Room::other_app_shows`]'s, or a turn of it here.
    struct Rig {
        room: Room,
        fake: Fake,
        /// The head's real place in the raw tracking space.
        head: [f32; 3],
        /// A device whose driver hook does not follow the walk at all.
        left_behind: Option<u32>,
    }

    impl Rig {
        fn new(standing: Matrix34, fake: &Fake) -> Self {
            Self { room: Room::new(standing), fake: fake.clone(), head: [0.2, 1.7, -0.3], left_behind: None }
        }

        fn universe(&self) -> Matrix34 {
            self.room.live().standing
        }

        /// A place in the raw tracking space, as read in the standing universe that shows.
        fn standing_of(&self, raw: [f32; 3]) -> [f32; 3] {
            let u = self.universe();
            turned_back(&u, [raw[0] - u.m[0][3], raw[1] - u.m[1][3], raw[2] - u.m[2][3]])
        }

        /// The head, walk included, in the standing universe.
        fn head_standing(&self) -> [f32; 3] {
            let o = self.fake.at(Duration::ZERO).offset;
            self.standing_of([self.head[0] + o[0], self.head[1] + o[1], self.head[2] + o[2]])
        }

        /// A recenter as SteamVR makes it, saved: the centre where the headset is for it, the walk included.
        fn recentred(&mut self) {
            let o = self.fake.at(Duration::ZERO).offset;
            self.room.saved.standing = placed(0.0, [self.head[0] + o[0], 0.0, self.head[2] + o[2]]);
            self.room.preview = None;
        }

        /// Where the head looks in the standing universe, for a head looking `yaw` degrees in the raw tracking space.
        fn head_frame(&self, degrees: f32) -> Matrix34 {
            compose(&inverse(&self.universe()), &yaw(degrees))
        }

        /// Another application shows its play space: as its own working copy, this one turned and moved, no walk in it.
        fn other_app_moves(&mut self, standing: Matrix34) {
            let mut theirs = self.room.saved.clone();
            theirs.standing = standing;
            self.room.preview = Some(theirs);
            self.room.theirs = true;
        }
    }

    impl PlaySpace for Rig {
        fn revert(&mut self) {
            self.room.revert();
        }
        fn read(&mut self) -> Option<Setup> {
            self.room.read()
        }
        fn write(&mut self, setup: &Setup) {
            self.room.write(setup);
        }
        fn show(&mut self) {
            self.room.show();
        }
        fn hide(&mut self) {
            self.room.hide();
        }
        fn live_standing(&mut self) -> Option<Matrix34> {
            Some(self.universe())
        }
        fn devices(&mut self) -> Vec<(u32, [f32; 3])> {
            let o = self.fake.at(Duration::ZERO).offset;
            let mut out = vec![(0, if self.left_behind == Some(0) { self.standing_of(self.head) } else { self.head_standing() })];
            let hand = [self.head[0] + 0.3, self.head[1] - 0.4, self.head[2]];
            out.push((3, self.standing_of([hand[0] + o[0], hand[1] + o[1], hand[2] + o[2]])));
            if let Some(device) = self.left_behind {
                out.push((device, self.standing_of(hand)));
            }
            out
        }
        fn head(&mut self) -> Option<Matrix34> {
            let mut head = compose(&inverse(&self.universe()), &placed(0.0, [0.0; 3]));
            for (row, at) in head.m.iter_mut().zip(self.head_standing()) {
                row[3] = at;
            }
            Some(head)
        }
        fn recenter(&mut self) {
            if self.room.hiding.is_none() {
                self.recentred();
            }
        }
    }

    fn through_driver(fake: &Fake) -> WalkBoost {
        let mut walk = boost();
        walk.set_driver(Box::new(fake.clone()));
        walk
    }

    #[test]
    fn continuous_push_never_interrupts_driver_at_72_or_90_hz() {
        for hz in [72, 90] {
            // Full injection (8 m/s) with each native speed, plus partial-stick cases.
            for (stick, speed) in [(1.0, 4.0), (1.0, 2.0), (1.0, 1.0), (0.56, 2.0), (0.34, 1.0)] {
                let fake = Fake::new();
                let s = WalkBoostSettings { strength: 1.0, ..settings() };
                let mut walk = through_driver(&fake);
                let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
                let start = Instant::now();
                for frame in 0..=30 * hz {
                    let now = start + Duration::from_secs_f64(frame as f64 / hz as f64);
                    let motion = Some(Motion { speed, speed_at_ms: Some(1), ..Motion::default() });
                    let m = Moment { motion, ..moment(&s, None) };
                    let head = rig.head_frame(0.0);
                    walk.step(&mut rig, &m, || Some([0.0, stick]), || Some(head), now);
                    if frame > 0 { assert!(walk.moving(), "{hz} Hz, stick {stick}, frame {frame}"); }
                    if frame > hz {
                        assert!((length(&fake.at(Duration::ZERO).velocity) - 8.0 * push([0.0, stick])).abs() < 0.001);
                    }
                }
                assert_eq!(walk.path, WalkPath::Driver);
                assert!(!walk.log.said.iter().any(|s| s.contains("motion is stopped or uncertain")));
            }
        }
    }

    #[test]
    fn review_driver_station_missing_and_zero_motion_stop_and_resume() {
        for hz in [72, 90] {
            for station in [false, true] {
                let fake = Fake::new();
                let s = WalkBoostSettings { strength: 1.0, ..settings() };
                let mut walk = through_driver(&fake);
                let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
                let t = Instant::now();
                let mut stopped_offset = None;
                for frame in 0..=10 * hz {
                    let motion = if frame < hz || frame >= 8 * hz {
                        Some(Motion { speed: 4.0, ..Motion::default() })
                    } else if station && frame == hz {
                        Some(Motion { in_station: true, speed: 4.0, ..Motion::default() })
                    } else if station { None }
                    else { Some(Motion::default()) };
                    let m = Moment { motion, ..moment(&s, None) };
                    let head = rig.head_frame(0.0);
                    let stick = if station && frame == 3 * hz { Some([0.0, 0.0]) } else { FORWARD };
                    let now = t + Duration::from_secs_f64(frame as f64 / hz as f64);
                    walk.step(&mut rig, &m, || stick, || Some(head), now);
                    if frame == hz + (0.3 * hz as f64).ceil() as u64 {
                        assert!(walk.gate.since.is_none(), "gate stops within debounce plus one frame");
                    }
                    if frame >= 2 * hz && frame < 8 * hz {
                        assert!(!walk.moving(), "station={station}, {hz} Hz, frame={frame}");
                        let offset = fake.at(Duration::ZERO).offset;
                        assert_eq!(*stopped_offset.get_or_insert(offset), offset, "no retry or drift");
                    }
                    if frame > 8 * hz { assert!(walk.moving(), "resumes while still pushed"); }
                }
            }
        }
    }

    fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    /// Enzo: "I want both to work well together". Fast walk and OVR Advanced Settings' drag at once: at every frame, at any
    /// frame rate, in a play space turned any way, what the head does in the standing universe is the walk plus the drag,
    /// and the play space is never written by the boost.
    #[test]
    fn the_walk_and_another_application_s_drag_add_up_at_every_frame() {
        for start in [Matrix34::IDENTITY, yaw(30.0), yaw(-140.0)] {
            let fake = Fake::new();
            let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(start, &fake));
            let t0 = Instant::now();
            let m = moment(&s, None);
            let speed = RUN_SPEED * 0.5 * WalkBoostSettings::MAX_EXTRA;
            let mut ms = 0.0f64;
            // Up to speed, with the stick pushed and nobody else moving.
            for _ in 0..30 {
                ms += 11.1;
                let frame = rig.head_frame(0.0);
                walk.step(&mut rig, &m, || FORWARD, || Some(frame), t0 + Duration::from_micros((ms * 1000.0) as u64));
            }
            assert_eq!(walk.path, WalkPath::Driver);
            assert!(walk.moving());
            // Then the drag on top, frame after frame, with the frame rate falling: a metre a second in the standing universe.
            let forward = direction([0.0, 1.0], &rig.head_frame(0.0));
            let (mut last, mut dragged) = (rig.head_standing(), [0.0f32; 3]);
            for (i, frame_ms) in [11.1f64, 16.7, 22.2, 33.3].into_iter().cycle().take(400).enumerate() {
                ms += frame_ms;
                let dt = frame_ms as f32 / 1000.0;
                let drag_step = [dt, 0.0, -0.5 * dt];
                for (d, s) in dragged.iter_mut().zip(drag_step) {
                    *d += s;
                }
                // In the raw tracking space, the universe goes the other way.
                let raw = turned(&start, dragged);
                let mut moved = start;
                for (row, d) in moved.m.iter_mut().zip(raw) {
                    row[3] -= d;
                }
                rig.other_app_moves(moved);
                let frame = rig.head_frame(0.0);
                walk.step(&mut rig, &m, || FORWARD, || Some(frame), t0 + Duration::from_micros((ms * 1000.0) as u64));
                let head = rig.head_standing();
                let went = minus(head, last);
                let expected = [0, 1, 2].map(|c| forward[c] * speed * dt + drag_step[c]);
                let off = length(&minus(went, expected));
                assert!(off < 2e-3, "frame {i}: went {went:?}, the walk and the drag are {expected:?}");
                last = head;
                assert!(walk.moving() && walk.carried.is_none());
            }
            assert_eq!((rig.room.shows, rig.room.reverts), (0, 0), "the boost never touched the play space");
            assert!(walk.taken_at.is_none(), "nobody took anything from anybody");
            // Let go of the stick: the walk stays where it got to, the drag goes on, and nobody goes back.
            let held = rig.head_standing();
            for _ in 0..40 {
                ms += 11.1;
                walk.step(&mut rig, &m, || Some([0.0, 0.0]), || None, t0 + Duration::from_micros((ms * 1000.0) as u64));
            }
            assert!(!walk.moving());
            let still = rig.head_standing();
            let slowed = length(&minus(still, held));
            // At most what it takes to stop from that speed.
            assert!(slowed < speed * speed / (2.0 * WALK_ACCELERATION) + 0.2, "{slowed}");
            for _ in 0..40 {
                ms += 11.1;
                walk.step(&mut rig, &m, || None, || None, t0 + Duration::from_micros((ms * 1000.0) as u64));
            }
            assert_eq!(rig.head_standing(), still, "standing still, it stays");
        }
    }

    /// Space Turn around the head while walking: the walk goes on where the head looks in the universe that shows, no jump.
    #[test]
    fn the_walk_goes_on_through_another_application_s_turn() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let t0 = Instant::now();
        let m = moment(&s, None);
        let speed = RUN_SPEED * 0.5 * WalkBoostSettings::MAX_EXTRA;
        let mut ms = 0u64;
        for _ in 0..30 {
            ms += 10;
            let frame = rig.head_frame(0.0);
            walk.step(&mut rig, &m, || FORWARD, || Some(frame), t0 + Duration::from_millis(ms));
        }
        let mut last = rig.head_standing();
        for i in 1..=300 {
            // A degree every 10 ms about where the head is now: its standing place stays, its standing way round turns.
            let o = fake.at(Duration::ZERO).offset;
            let head = [rig.head[0] + o[0], rig.head[1] + o[1], rig.head[2] + o[2]];
            let at = rig.head_standing();
            let mut turned_universe = yaw(i as f32);
            let r = turned(&turned_universe, at);
            for (k, row) in turned_universe.m.iter_mut().enumerate() {
                row[3] = head[k] - r[k];
            }
            rig.other_app_moves(turned_universe);
            let head_after_turn = rig.head_standing();
            assert!(length(&minus(head_after_turn, at)) < 1e-3, "a turn about the head leaves it there");
            ms += 10;
            let frame = rig.head_frame(0.0);
            let forward = direction([0.0, 1.0], &frame);
            walk.step(&mut rig, &m, || FORWARD, || Some(frame), t0 + Duration::from_millis(ms));
            let now = rig.head_standing();
            let went = minus(now, last);
            assert!((length(&went) - speed * 0.01).abs() < 2e-3, "turn {i}: went {} m in a frame", length(&went));
            // What was written a frame ago: a degree behind at most.
            let along = went[0] * forward[0] + went[2] * forward[2];
            assert!(along > 0.99 * speed * 0.01, "turn {i}: went {went:?}, forward is {forward:?}");
            last = now;
        }
    }

    /// The driver coasts between the overlay's writes, at the very speed it was given: wherever a device's pose falls between
    /// two frames, it is on the line between them. After a stall too, the next write starts where the driver stopped.
    #[test]
    fn what_the_driver_adds_between_two_writes_is_on_the_way_from_one_to_the_next() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (WalkBoostSettings { strength: 1.0, ..settings() }, through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let t0 = Instant::now();
        let m = moment(&s, None);
        let mut ms = 0u64;
        for _ in 0..30 {
            ms += 11;
            walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
        }
        for gap in [11u64, 17, 33, 45, 400, 11, 2000, 11] {
            let before = fake.at(Duration::ZERO);
            // What a pose arriving just before the next write would get, the driver's own coasting cut off as it is.
            let coasted = fake.at(Duration::from_millis(gap.saturating_sub(1)));
            ms += gap;
            walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
            let after = fake.at(Duration::ZERO);
            let jump = length(&minus(after.offset, coasted.offset));
            assert!(jump < 8.0 * 0.0015, "after {gap} ms: from {:?} to {:?}, a jump of {jump}", coasted.offset, after.offset);
            let step = length(&minus(after.offset, before.offset));
            assert!(step <= 8.0 * MAX_STEP_S + 1e-3, "after {gap} ms: a step of {step} m");
        }
    }

    /// Starting and stopping are gathered over a few frames: SteamVR predicts each frame ahead with the walk's speed.
    #[test]
    fn the_walk_gathers_and_loses_speed_within_its_acceleration() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (WalkBoostSettings { strength: 1.0, ..settings() }, through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let t0 = Instant::now();
        let m = moment(&s, None);
        let mut last = 0.0f32;
        for i in 1..200u64 {
            let pushed = i < 100;
            walk.step(&mut rig, &m, || if pushed { FORWARD } else { Some([0.0, 0.0]) }, || Some(yaw(0.0)), t0 + Duration::from_millis(i * 10));
            let speed = length(&fake.at(Duration::ZERO).velocity);
            assert!((speed - last).abs() <= WALK_ACCELERATION * 0.01 + 1e-3, "frame {i}: from {last} to {speed} m/s");
            last = speed;
        }
        assert_eq!(last, 0.0, "stopped");
        assert!(walk.boost == 0.0 && !walk.moving());
    }

    /// A long walk with everything that comes with it, as `a_long_walk_never_jumps` for the play space: the frame rate falling,
    /// stalls, tracking lost, the stick let go, VRChat stopping the avatar, another application dragging on and off, recenters.
    /// At every frame the head does what the drag did plus at most a step of the walk: nothing is ever lost, nothing thrown.
    #[test]
    fn a_long_walk_with_a_drag_never_jumps() {
        let fake = Fake::new();
        let s = WalkBoostSettings { enabled: true, strength: 1.0, ..Default::default() };
        let (mut walk, mut rig, mut state) = (through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake), 0x9E37_79B9_7F4A_7C15u64);
        let t0 = Instant::now();
        let (mut ms, mut push_for, mut drag_for, mut heading) = (0.0f64, 0u32, 0u32, 0.0f32);
        let mut dragged = [0.0f32; 3];
        let mut last = rig.head_standing();
        let (mut walked, mut total_dragged, mut frames) = (0.0f32, 0.0f32, 0u64);
        // Ten minutes of frames: with this noise 4 stalls, 69 frames without tracking and 6 recenters.
        while ms < 10.0 * 60.0 * 1000.0 {
            let roll = noise(&mut state) % 5_000;
            let frame_ms = [11.1, 16.7, 22.2, 33.3][(ms / 60_000.0) as usize % 4] + if roll == 0 { 400.0 } else { 0.0 };
            ms += frame_ms;
            let now = t0 + Duration::from_micros((ms * 1000.0) as u64);
            if push_for == 0 && noise(&mut state) % 40 == 0 {
                push_for = (noise(&mut state) % 400) as u32;
            }
            push_for = push_for.saturating_sub(1);
            if drag_for == 0 && noise(&mut state) % 200 == 0 {
                drag_for = (noise(&mut state) % 200) as u32;
            }
            heading += (noise(&mut state) % 7) as f32 - 3.0;
            let stick = (push_for > 0).then_some([0.0, 1.0]);
            let tracked = noise(&mut state) % 500 != 0;
            // The drag this frame.
            let mut drag_step = [0.0; 3];
            if drag_for > 0 {
                drag_for -= 1;
                let dt = frame_ms.min(50.0) as f32 / 1000.0;
                drag_step = [dt, 0.0, 0.3 * dt];
                for (d, s) in dragged.iter_mut().zip(drag_step) {
                    *d += s;
                }
                let mut moved = Matrix34::IDENTITY;
                for (row, d) in moved.m.iter_mut().zip(dragged) {
                    row[3] = -d;
                }
                rig.other_app_moves(moved);
            }
            if noise(&mut state) % 6_000 == 0 {
                walk.play_space_event_in(&mut rig, PlaySpaceEvent::StandingReset, now);
            }
            let speed = (noise(&mut state) % 16) as f32;
            let m = Moment { place: None, motion: Some(Motion { in_station: false, speed, speed_at_ms: None }), ..moment(&s, None) };
            let frame = rig.head_frame(heading);
            walk.step(&mut rig, &m, || stick, || tracked.then_some(frame), now);
            let head = rig.head_standing();
            let by_walk = minus(minus(head, last), drag_step);
            let jump = length(&by_walk);
            // 8 m/s for 50 ms at most.
            assert!(jump <= 0.4 + 1e-2, "at {ms} ms: {jump} m besides the drag");
            walked += jump;
            total_dragged += length(&drag_step);
            frames += 1;
            last = head;
        }
        assert!(walked > 300.0 && total_dragged > 30.0, "walked {walked} m, dragged {total_dragged} m in {frames} frames");
        // All of it is there: the drag whole, and the walk the driver was told, in one place.
        let o = fake.at(Duration::ZERO).offset;
        let expected = [rig.head[0] + o[0] + dragged[0], rig.head[1] + o[1] + dragged[1], rig.head[2] + o[2] + dragged[2]];
        assert!(length(&minus(last, expected)) < 0.05, "{last:?} is not {expected:?}");
        assert_eq!((rig.room.shows, rig.room.reverts), (0, 0));
    }

    /// Without the driver the lesser way goes on as it did, and says why; a driver SteamVR loaded before this version too.
    #[test]
    fn without_the_driver_the_walk_moves_the_play_space_and_says_why() {
        for (state, why) in [(DriverState::NotRunning, WhyPlaySpace::NotRunning), (DriverState::Old, WhyPlaySpace::OldDriver)] {
            let fake = Fake::new();
            fake.set(state);
            let (s, mut walk, mut room) = (settings(), through_driver(&fake), Room::new(Matrix34::IDENTITY));
            walk_for(&mut walk, &mut room, &s, Instant::now(), 0, 20);
            assert_eq!(walk.path, WalkPath::PlaySpace(why));
            assert!(room.shows > 0 && metres(carried_by(&room)) > 0.5);
            assert_eq!(fake.0.lock().unwrap().writes, 0, "nothing written to a driver that would not add it");
            assert_eq!(walk.path_changed(), Some(WalkPath::PlaySpace(why)));
            assert_eq!(walk.path_changed(), None, "said once");
        }
        // The setting turned off: the same, for that reason, and the driver is not asked to hook anything.
        let fake = Fake::new();
        let s = WalkBoostSettings { through_driver: false, ..settings() };
        let (mut walk, mut room) = (through_driver(&fake), Room::new(Matrix34::IDENTITY));
        walk_for(&mut walk, &mut room, &s, Instant::now(), 0, 20);
        assert_eq!(walk.path, WalkPath::PlaySpace(WhyPlaySpace::Setting));
        assert!(room.shows > 0 && !fake.0.lock().unwrap().wanted);
        // Fast walk off: nothing asks the driver to hook SteamVR's poses for it.
        let fake = Fake::new();
        let s = WalkBoostSettings { enabled: false, ..settings() };
        let (mut walk, mut room) = (through_driver(&fake), Room::new(Matrix34::IDENTITY));
        walk_for(&mut walk, &mut room, &s, Instant::now(), 0, 2);
        assert!(!fake.0.lock().unwrap().wanted);
        assert_eq!(room.shows, 0);
    }

    /// Whichever way it goes, the first metres are looked at. A device that did not come along (a hook in the way, a driver that
    /// sends its poses another way) means the driver cannot carry this rig: back to the lesser way, with what it had carried
    /// taken back, and the log says which device.
    #[test]
    fn a_device_that_does_not_follow_sends_the_walk_back_to_the_play_space() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        rig.left_behind = Some(5);
        let t0 = Instant::now();
        let m = moment(&s, None);
        let mut ms = 0u64;
        while walk.path != WalkPath::PlaySpace(WhyPlaySpace::Refused) {
            ms += 11;
            assert!(ms < 5000, "never noticed");
            walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
            if walk.refused {
                walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(ms + 11));
            }
        }
        assert!(walk.log.said.iter().any(|l| l.contains("NOT every device") && l.contains("device 5")), "{:?}", walk.log.said);
        // The rejected transport moves to the preview a slice per subsequent frame.
        for _ in 0..100 {
            ms += 11;
            walk.step(&mut rig, &m, || None, || None, t0 + Duration::from_millis(ms + 11));
            if fake.at(Duration::ZERO).is_zero() { break; }
        }
        assert!(fake.at(Duration::ZERO).is_zero(), "what it carried is all in the preview");
        assert!(!fake.0.lock().unwrap().wanted, "and the driver is no longer asked");
        // It walks on the other way.
        ms += 100;
        for _ in 0..5 {
            ms += 11;
            walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
        }
        assert!(rig.room.shows > 0);

        // Every device there: said once, and on with the driver.
        let fake = Fake::new();
        let (mut walk, mut rig) = (through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        for i in 1..200u64 {
            walk.step(&mut rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(i * 11));
        }
        assert!(walk.proven && walk.path == WalkPath::Driver);
        assert_eq!(walk.log.said.iter().filter(|l| l.contains("every device followed")).count(), 1, "{:?}", walk.log.said);
    }

    /// A drag in the middle of the check does not count against the driver.
    #[test]
    fn a_drag_does_not_fail_the_check() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let t0 = Instant::now();
        let m = moment(&s, None);
        for i in 1..300u64 {
            let mut moved = Matrix34::IDENTITY;
            moved.m[0][3] = -(i as f32) * 0.05;
            rig.other_app_moves(moved);
            walk.step(&mut rig, &m, || FORWARD, || Some(rig_frame()), t0 + Duration::from_millis(i * 11));
        }
        assert!(!walk.refused, "{:?}", walk.log.said);
        assert_eq!(walk.path, WalkPath::Driver);
    }

    fn rig_frame() -> Matrix34 {
        yaw(0.0)
    }

    /// SteamVR says a standing reset for another application's move of the play space too: that keeps the walk, as nothing of the play space is the
    /// boost's (a real recenter: [`a_recenter_never_saves_the_walk_in_steamvr_s_centre`]). Room setup needs the devices where they are. Changing worlds
    /// keeps the position.
    #[test]
    fn through_the_driver_a_moved_play_space_keeps_the_walk_and_room_setup_holds_it() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let t0 = Instant::now();
        let m = moment(&s, Some("wrld_1"));
        let mut ms = 0u64;
        let mut go = |walk: &mut WalkBoost, rig: &mut Rig, m: &Moment, stick: Option<[f32; 2]>, frames: u64| {
            for _ in 0..frames {
                ms += 10;
                walk.step(rig, m, || stick, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
            }
            t0 + Duration::from_millis(ms)
        };
        let now = go(&mut walk, &mut rig, &m, FORWARD, 100);
        let carried = fake.at(Duration::ZERO).offset;
        assert!(length(&carried) > 2.0);
        rig.room.saved.standing = yaw(90.0);
        rig.room.preview = None;
        walk.play_space_event_in(&mut rig, PlaySpaceEvent::StandingReset, now);
        assert_eq!(fake.at(Duration::ZERO).offset, carried, "the walk goes on");
        assert_eq!((rig.room.hides, rig.room.reverts), (0, 0), "SteamVR's setup is left as the person made it");
        assert!(walk.log.said.iter().any(|l| l.contains("StandingReset") && l.contains("the walk goes on")), "{:?}", walk.log.said);
        // Walking on, in the recentred play space: the way it faces now.
        let now = go(&mut walk, &mut rig, &m, FORWARD, 30);
        assert!(length(&minus(fake.at(Duration::ZERO).offset, carried)) > 0.5);
        // Room setup: back, and held.
        walk.play_space_event_in(&mut rig, PlaySpaceEvent::RoomSetupStarting, now);
        assert!(fake.at(Duration::ZERO).is_zero());
        let now = go(&mut walk, &mut rig, &m, FORWARD, 20);
        assert!(fake.at(Duration::ZERO).is_zero() && !walk.moving(), "held");
        walk.play_space_event_in(&mut rig, PlaySpaceEvent::SetupCommitted, now);
        go(&mut walk, &mut rig, &m, FORWARD, 20);
        assert!(!fake.at(Duration::ZERO).is_zero(), "saved, it walks again");
        // A new place may already have spawned: retain its head position.
        let before = rig.head_standing();
        let other = moment(&s, Some("wrld_2"));
        go(&mut walk, &mut rig, &other, None, 1);
        assert!(length(&minus(rig.head_standing(), before)) <= 0.041);
        assert!(!fake.at(Duration::ZERO).is_zero());
    }

    /// SteamVR's file has no recenter of this session, and hiding a preview reads that file: "Back to my place" left the person 354 mm beside it, and a
    /// recenter made in a walk through the play space was lost (batch 1316, the simulator).
    #[test]
    fn a_recenter_that_steamvr_s_file_has_not_survives_the_walk_and_one_in_the_walk_counts() {
        // From one frame to most of a second: how late differs by computer.
        for (semantics, hides_after) in EVERY_SEMANTICS.into_iter().flat_map(|s| [1, 4, 80].map(|n| (s, n))) {
            let fake = Fake::new();
            let on = WalkBoostSettings { through_driver: false, ..settings() };
            let (mut walk, mut rig) = (through_driver(&fake), Rig::new(yaw(20.0), &fake));
            (rig.room.semantics, rig.room.hides_after) = (semantics, hides_after);
            let t0 = Instant::now();
            walk.systems_read = Some(t0);
            let mut ms = 0;
            let mut go = |walk: &mut WalkBoost, rig: &mut Rig, stick: Option<[f32; 2]>, frames: u64| {
                for _ in 0..frames {
                    ms += 10;
                    let hiding = rig.room.hiding.is_some();
                    rig.room.frame();
                    // SteamVR tells of our own hiding as of a reset, once it did it, long after the last preview.
                    if hiding {
                        for event in [PlaySpaceEvent::SeatedReset, PlaySpaceEvent::StandingReset] {
                            walk.play_space_event_in(rig, event, t0 + Duration::from_millis(ms));
                        }
                    }
                    walk.step(rig, &moment(&on, Some("one")), || stick, || Some(yaw(0.0)), t0 + Duration::from_millis(ms));
                }
                t0 + Duration::from_millis(ms)
            };
            let centre = |rig: &Rig| placed(0.0, [rig.head[0], 0.0, rig.head[2]]);
            rig.room.unsaved = Some(Setup { standing: centre(&rig), ..Default::default() });
            for again in 0..2 {
                let now = go(&mut walk, &mut rig, FORWARD, 100);
                assert!(distance(&rig.universe(), &centre(&rig)) > 2.0);
                let now = go(&mut walk, &mut rig, None, 150).max(now);
                walk.give_back(&mut rig, "asked for", now);
                let now = go(&mut walk, &mut rig, None, 120);
                walk.play_space_event_in(&mut rig, PlaySpaceEvent::StandingReset, now);
                go(&mut walk, &mut rig, None, 120);
                assert!(same_place(&rig.universe(), &centre(&rig)), "{semantics:?}, {hides_after} frames, {again}: {:?}", walk.log.said);
            }
            for walked in [100, 0] {
                go(&mut walk, &mut rig, FORWARD, walked);
                rig.head = [rig.head[0] + 1.0, rig.head[1], rig.head[2] - 0.7];
                rig.room.preview = None;
                rig.room.unsaved = Some(Setup { standing: centre(&rig), ..Default::default() });
                let now = go(&mut walk, &mut rig, None, 1);
                walk.play_space_event_in(&mut rig, PlaySpaceEvent::StandingReset, now);
                go(&mut walk, &mut rig, None, 120);
                let head = rig.head_standing();
                assert!(head[0].hypot(head[2]) < 1e-3, "{semantics:?}, {hides_after} frames, walked {walked}: the head is at {head:?}: {:?}", walk.log.said);
            }
        }
    }

    /// SteamVR saves a recenter: with the walk in it the person would be off by all of it even after a restart (batch 1315).
    #[test]
    fn a_recenter_never_saves_the_walk_in_steamvr_s_centre() {
        for still_on in [true, false] {
            let fake = Fake::new();
            let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
            let t0 = Instant::now();
            let at = |frame: u64| t0 + Duration::from_millis(frame * 10);
            for frame in 0..100 {
                walk.step(&mut rig, &moment(&s, Some("one")), || FORWARD, || Some(yaw(0.0)), at(frame));
            }
            let after = WalkBoostSettings { enabled: still_on, ..s.clone() };
            for frame in 100..120 {
                walk.step(&mut rig, &moment(&after, Some("one")), || None, || None, at(frame));
            }
            assert!(length(&fake.at(Duration::ZERO).offset) > 2.0);
            rig.recentred();
            // Its event comes a turn later than what it changed.
            walk.step(&mut rig, &moment(&after, Some("one")), || None, || None, at(120));
            walk.play_space_event_in(&mut rig, PlaySpaceEvent::StandingReset, at(121));
            for frame in 121..125 {
                walk.step(&mut rig, &moment(&after, Some("one")), || None, || None, at(frame));
            }
            assert!(fake.at(Duration::ZERO).is_zero(), "on {still_on}: {:?}", walk.log.said);
            let saved = rig.room.saved.standing;
            assert!((saved.m[0][3] - rig.head[0]).abs() < 1e-4 && (saved.m[2][3] - rig.head[2]).abs() < 1e-4, "on {still_on}: the centre is where they really stand, not {:?}", saved.m);
            let head = rig.head_standing();
            assert!(head[0].abs() < 1e-4 && head[2].abs() < 1e-4, "{head:?}");
        }
    }

    /// Switched off, the walk leaves the person where they are, and is still theirs to have back: the overlay went to rest at once instead, and only
    /// Room Setup or a restart of SteamVR brought them back (batch 1315).
    #[test]
    fn switched_off_the_walk_comes_back_at_the_next_world_and_when_asked() {
        for driver in [true, false] {
            for asked in [true, false] {
                let fake = Fake::new();
                let on = WalkBoostSettings { through_driver: driver, ..settings() };
                let off = WalkBoostSettings { enabled: false, ..on.clone() };
                let (mut walk, mut rig) = (through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
                let t0 = Instant::now();
                walk.systems_read = Some(t0);
                for frame in 0..200 {
                    walk.step(&mut rig, &moment(&on, Some("one")), || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(frame * 10));
                }
                assert_eq!(walk.left_changed(&on), None, "on: they are walking");
                for frame in 200..205 {
                    walk.step(&mut rig, &moment(&off, Some("one")), || None, || None, t0 + Duration::from_millis(frame * 10));
                }
                let away = length(&minus(rig.head_standing(), rig.head));
                assert!(away > 4.0);
                assert!(!walk.at_rest(&off), "driver {driver}: something is still to give back");
                assert_eq!(walk.left_changed(&off), Some(Some(away.round() as u16)));
                assert_eq!(walk.left_changed(&off), None, "said once");
                if asked {
                    walk.give_back(&mut rig, "asked for", t0 + Duration::from_secs(3));
                } else {
                    let loading = Moment { arrived: false, walking_allowed: false, ..moment(&off, Some("two")) };
                    walk.step(&mut rig, &loading, || None, || None, t0 + Duration::from_secs(3));
                }
                assert!(close(rig.head_standing(), rig.head), "driver {driver}, asked {asked}");
                walk.step(&mut rig, &moment(&off, Some(if asked { "one" } else { "two" })), || None, || None, t0 + Duration::from_secs(4));
                assert_eq!(walk.left_changed(&off), Some(None));
                assert!(walk.at_rest(&off), "driver {driver}, asked {asked}: and nothing more to do");
            }
        }
    }

    #[test]
    fn vrchat_closed_or_another_play_space_gives_the_walk_back_at_once() {
        for driver in [true, false] {
            for closed in [true, false] {
                let fake = Fake::new();
                let s = WalkBoostSettings { through_driver: driver, ..settings() };
                let (mut walk, mut rig) = (through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
                let t0 = Instant::now();
                let at = |ms: u64| t0 + Duration::from_millis(ms);
                for frame in 0..200 {
                    walk.step(&mut rig, &moment(&s, Some("one")), || FORWARD, || Some(yaw(0.0)), at(frame * 10));
                }
                let gone = Moment { game_running: false, walking_allowed: false, ..moment(&s, None) };
                // Missed for a moment by the service: the walk slows down and nothing is thrown.
                for frame in 200..215 {
                    walk.step(&mut rig, &gone, || None, || None, at(frame * 10));
                }
                let held = rig.head_standing();
                walk.step(&mut rig, &moment(&s, Some("one")), || None, || None, at(2200));
                assert!(close(rig.head_standing(), held) && length(&minus(held, rig.head)) > 4.0);
                if closed {
                    walk.step(&mut rig, &gone, || None, || None, at(3000));
                    walk.step(&mut rig, &gone, || None, || None, at(6100));
                } else {
                    walk.play_space_event_in(&mut rig, PlaySpaceEvent::UniverseChanged { from: 1, to: 2 }, at(3000));
                }
                assert!(close(rig.head_standing(), rig.head), "driver {driver}, closed {closed}: {:?}", walk.log.said);
            }
        }
    }

    /// The headset's poses come another way than the controllers': what went without it is given back whole, never left metres from the person's hands.
    #[test]
    fn controllers_that_went_without_the_headset_come_back_to_it() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        rig.left_behind = Some(0);
        let t0 = Instant::now();
        let mut frame = 0;
        while !walk.refused {
            frame += 1;
            assert!(frame < 500, "never noticed");
            walk.step(&mut rig, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis(frame * 11));
        }
        assert!(fake.at(Duration::from_secs(1)).is_zero(), "{:?}", walk.log.said);
        for more in 1..20 {
            walk.step(&mut rig, &moment(&s, None), || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_millis((frame + more) * 11));
        }
        assert!(walk.path == WalkPath::PlaySpace(WhyPlaySpace::Refused) && rig.room.shows > 0 && fake.at(Duration::ZERO).is_zero(), "on through the play space");
    }

    /// OVR Advanced Settings' Space Drag as its source has it (`MoveCenterTabController::updateHandDrag`): it reads the hand in the
    /// standing universe, adds its own offset, and adds what that changed by to its offset, which moves the universe. So it takes
    /// everything the hand does in the standing universe for the hand's own motion, the walk included.
    struct RealDrag {
        offset: [f32; 3],
        last: Option<[f32; 3]>,
        /// The dragging hand's real place in the raw tracking space.
        hand: [f32; 3],
    }

    impl RealDrag {
        fn tick(&mut self, rig: &mut Rig, hand_moved: [f32; 3], held: bool) {
            if !held {
                self.last = None;
                return;
            }
            self.hand = [self.hand[0] + hand_moved[0], self.hand[1] + hand_moved[1], self.hand[2] + hand_moved[2]];
            let walked = rig.fake.at(Duration::ZERO).offset;
            let relative = rig.standing_of([self.hand[0] + walked[0], self.hand[1] + walked[1], self.hand[2] + walked[2]]);
            let absolute = [relative[0] + self.offset[0], relative[1] + self.offset[1], relative[2] + self.offset[2]];
            if let Some(last) = self.last {
                for ((o, a), l) in self.offset.iter_mut().zip(absolute).zip(last) {
                    *o += a - l;
                }
            }
            self.last = Some(absolute);
            let mut universe = Matrix34::IDENTITY;
            for (row, o) in universe.m.iter_mut().zip(self.offset) {
                row[3] = o;
            }
            rig.other_app_moves(universe);
        }
    }

    /// With its real arithmetic: a drag held holds the hand where it is in the universe, so for as long as it is held the walk
    /// (which it reads as the hand moving) is taken back by the drag itself, and the hand's own motion drags as it always does.
    /// That is what a drag means. What must hold: nothing jumps going in or coming out, nobody goes back, and the walk goes on
    /// at its speed once the drag is let go.
    #[test]
    fn a_real_drag_held_holds_the_person_and_letting_go_walks_on_from_there() {
        let fake = Fake::new();
        let (s, mut walk, mut rig) = (settings(), through_driver(&fake), Rig::new(Matrix34::IDENTITY, &fake));
        let mut drag = RealDrag { offset: [0.0; 3], last: None, hand: [0.5, 1.2, -0.3] };
        let t0 = Instant::now();
        let m = moment(&s, None);
        let speed = RUN_SPEED * 0.5 * WalkBoostSettings::MAX_EXTRA;
        let step_most = speed * 0.0111 + 1e-3;
        let mut ms = 0.0f64;
        let mut go = |walk: &mut WalkBoost, rig: &mut Rig, drag: &mut RealDrag, held: bool, hand: [f32; 3]| {
            ms += 11.1;
            drag.tick(rig, hand, held);
            walk.step(rig, &m, || FORWARD, || Some(yaw(0.0)), t0 + Duration::from_micros((ms * 1000.0) as u64));
        };
        for _ in 0..200 {
            go(&mut walk, &mut rig, &mut drag, false, [0.0; 3]);
        }
        let walked = rig.head_standing();
        assert!(walked[2] < -5.0, "{walked:?}");
        // Held still: the walk is taken back as it comes, with no jump on the way in, and what was walked stays.
        let mut last = walked;
        for i in 0..100 {
            go(&mut walk, &mut rig, &mut drag, true, [0.0; 3]);
            let head = rig.head_standing();
            let moved = length(&minus(head, last));
            assert!(moved <= step_most, "frame {i} of the drag: {moved} m");
            last = head;
        }
        let held = rig.head_standing();
        assert!(length(&minus(held, walked)) < 3.0 * step_most, "held where it was: from {walked:?} to {held:?}");
        // The hand's own motion drags as it does alone: half a metre forward, the person half a metre back.
        for _ in 0..50 {
            go(&mut walk, &mut rig, &mut drag, true, [0.0, 0.0, -0.01]);
        }
        let dragged = rig.head_standing();
        assert!((dragged[2] - held[2] - 0.5).abs() < 0.1, "from {held:?} to {dragged:?}");
        // Let go: no jump, and the walk goes on from where the drag left it, at its speed.
        last = dragged;
        for i in 0..100 {
            go(&mut walk, &mut rig, &mut drag, false, [0.0; 3]);
            let head = rig.head_standing();
            let moved = minus(head, last);
            assert!(length(&moved) <= step_most, "frame {i} after the drag: {moved:?}");
            assert!(moved[2] <= 1e-3, "frame {i}: never back");
            last = head;
        }
        assert!((dragged[2] - last[2] - speed * 1.11).abs() < 0.1, "on at its speed: from {dragged:?} to {last:?}");
        assert_eq!((rig.room.shows, rig.room.reverts, rig.room.hides), (0, 0, 0), "the boost never touched the play space");
    }


    // ---- Two tracking universes (Enzo, 2026-11-22: a Quest Pro over Virtual Desktop, Vive trackers on base stations,
    // aligned by OpenVR Space Calibrator 1.3) ----

    /// A rotation about +Y by `degrees`, then a move by `t`.
    fn placed(degrees: f32, t: [f32; 3]) -> Matrix34 {
        let mut m = yaw(degrees);
        for (row, v) in m.m.iter_mut().zip(t) {
            row[3] = v;
        }
        m
    }

    /// `m` applied to the point `p`.
    fn applied(m: &Matrix34, p: [f32; 3]) -> [f32; 3] {
        let r = turned(m, p);
        [r[0] + m.m[0][3], r[1] + m.m[1][3], r[2] + m.m[2][3]]
    }

    /// Two tracking systems as SteamVR meets them with Space Calibrator 1.3 in vrserver: the headset and its controllers in
    /// the headset's raw space ("oculus"), three trackers in the base stations' ("lighthouse"). Each pose goes through our
    /// hook first (the walk added to its world-from-driver translation), then through Space Calibrator's, which for the
    /// trackers turns and moves that transform by its calibration: `R·(t + walk) + T`
    /// (`ServerTrackedDeviceProvider::HandleDevicePoseUpdated`, v1.3). Then SteamVR applies the play space that shows.
    struct TwoSystems {
        room: Room,
        // A consumer sampling immediately after the preview publication, while the
        // driver is still carrying its previous slice.
        preview_heads: Vec<[f32; 3]>,
        setup_available: bool,
        reported_standing: Option<Matrix34>,
        fake: Fake,
        /// Space Calibrator's calibration: the lighthouse raw space into the headset's.
        calibration: Matrix34,
        /// Each device where it really is, in its own system's raw space, the person standing still.
        oculus: Vec<(u32, [f32; 3])>,
        lighthouse: Vec<(u32, [f32; 3])>,
    }

    impl TwoSystems {
        fn new(standing: Matrix34, calibration: Matrix34, fake: &Fake) -> Self {
            let head = [0.2, 1.7, -0.3];
            let oculus = vec![(0, head), (2, [head[0] - 0.3, 1.2, head[2] - 0.2]), (3, [head[0] + 0.3, 1.2, head[2] - 0.2])];
            // Hips and feet, under the head in the headset's raw space: in the base stations' raw space, where calibration's
            // inverse puts them.
            let back = inverse(&calibration);
            let lighthouse = [(1, [0.0, -0.75, 0.05]), (4, [-0.15, -1.6, 0.0]), (8, [0.15, -1.6, 0.0])]
                .into_iter()
                .map(|(i, d)| (i, applied(&back, [head[0] + d[0], head[1] + d[1], head[2] + d[2]])))
                .collect();
            Self { room: Room::new(standing), preview_heads: Vec::new(), setup_available: true, reported_standing: None, fake: fake.clone(), calibration, oculus, lighthouse }
        }

        /// What SteamVR says each device is, and its tracking system; a base station too.
        fn systems(&self) -> TrackingSystems {
            let mut devices = vec![(0, vr::DeviceClass::Hmd, Some("oculus".to_string()))];
            devices.extend([2, 3].map(|i| (i, vr::DeviceClass::Controller, Some("oculus".to_string()))));
            devices.extend([1, 4, 8].map(|i| (i, vr::DeviceClass::GenericTracker, Some("lighthouse".to_string()))));
            devices.push((7, vr::DeviceClass::TrackingReference, Some("lighthouse".to_string())));
            TrackingSystems::of(devices, Some(vec![("lighthouse".into(), true), ("01spacecalibrator".into(), true), ("oculus".into(), true)]))
        }

        /// Device `i` in SteamVR's raw space, after both hooks.
        fn raw(&self, i: u32) -> [f32; 3] {
            let o = self.fake.at(Duration::ZERO).offset;
            let walked = |p: [f32; 3]| [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
            if let Some((_, p)) = self.oculus.iter().find(|(d, _)| *d == i) {
                return walked(*p);
            }
            let (_, p) = self.lighthouse.iter().find(|(d, _)| *d == i).expect("a device of the rig");
            applied(&self.calibration, walked(*p))
        }

        /// Device `i` in the standing universe that shows: what VRChat reads.
        fn standing(&self, i: u32) -> [f32; 3] {
            let u = self.room.live().standing;
            let raw = self.raw(i);
            turned_back(&u, [raw[0] - u.m[0][3], raw[1] - u.m[1][3], raw[2] - u.m[2][3]])
        }

        /// From the headset to each tracker, in the standing universe: the body as VRChat's full-body IK sees it.
        fn body(&self) -> Vec<[f32; 3]> {
            let head = self.standing(0);
            self.lighthouse.iter().map(|(i, _)| minus(self.standing(*i), head)).collect()
        }

        fn head_frame(&self, degrees: f32) -> Matrix34 {
            compose(&inverse(&self.room.live().standing), &yaw(degrees))
        }
    }

    impl PlaySpace for TwoSystems {
        fn revert(&mut self) {
            self.room.revert();
        }
        fn read(&mut self) -> Option<Setup> {
            self.setup_available.then(|| self.room.read()).flatten()
        }
        fn write(&mut self, setup: &Setup) {
            self.room.write(setup);
        }
        fn show(&mut self) {
            self.room.show();
            self.preview_heads.push(self.standing(0));
        }
        fn hide(&mut self) {
            self.room.hide();
        }
        fn live_standing(&mut self) -> Option<Matrix34> {
            (!self.room.untracked).then(|| self.reported_standing.unwrap_or(self.room.live().standing))
        }
        fn devices(&mut self) -> Vec<(u32, [f32; 3])> {
            let mut all: Vec<u32> = self.oculus.iter().chain(&self.lighthouse).map(|(i, _)| *i).collect();
            all.sort();
            all.into_iter().map(|i| (i, self.standing(i))).collect()
        }
    }

    /// Walks the rig for `seconds` at 72 Hz along a winding path (the head turning, the stick pushed this way and that), from
    /// `t0` + `from`; returns the time reached.
    fn wind(walk: &mut WalkBoost, rig: &mut TwoSystems, s: &WalkBoostSettings, t0: Instant, from: Duration, seconds: f32) -> Duration {
        let m = moment(s, Some("wrld_1"));
        let frames = (seconds * 72.0) as u32;
        let mut at = from;
        for f in 0..frames {
            at = from + Duration::from_secs_f64(f as f64 / 72.0);
            let turn = 50.0 * (f as f32 / 90.0).sin();
            let stick = [0.4 * (f as f32 / 37.0).cos(), 0.9];
            let head = rig.head_frame(turn);
            walk.step(rig, &m, || Some(stick), || Some(head), t0 + at);
        }
        at
    }

    fn calibration() -> Matrix34 {
        // θ ≈ 8°, as walk-boost.log's 0.41 m off after 3.02 m says (2·sin(θ/2)·3.02 = 0.42), and a move of the base stations'
        // origin.
        placed(7.8, [1.4, 0.15, -2.2])
    }

    /// The fix: SteamVR naming another tracking system for some devices than the headset's, the walk moves the play space,
    /// never the driver, and every tracker stays where it was on the body, whatever path was walked, in any play space.
    #[test]
    fn with_two_tracking_systems_every_device_moves_together() {
        for standing in [Matrix34::IDENTITY, placed(-35.0, [0.8, 0.0, 1.9])] {
            let fake = Fake::new();
            let (s, mut walk) = (settings(), through_driver(&fake));
            let mut rig = TwoSystems::new(standing, calibration(), &fake);
            walk.set_tracking_systems(rig.systems());
            let (body, head) = (rig.body(), rig.standing(0));
            let start = rig.room.saved.clone();
            let t0 = Instant::now();
            let at = wind(&mut walk, &mut rig, &s, t0, Duration::ZERO, 6.0);
            assert_eq!(walk.path, WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem));
            assert!(!fake.0.lock().unwrap().wanted && fake.0.lock().unwrap().writes == 0, "the driver is never asked nor written");
            let went = length(&minus(rig.standing(0), head));
            assert!(went > 10.0, "walked {went} m");
            for (now, then) in rig.body().iter().zip(&body) {
                assert!(length(&minus(*now, *then)) < 1e-3, "a tracker moved on the body by {:?} after {went} m", minus(*now, *then));
            }
            // Changing worlds preserves the head. Room setup restores the physical room.
            let before = rig.standing(0);
            walk.step(&mut rig, &moment(&s, Some("wrld_2")), || None, || None, t0 + at + Duration::from_millis(14));
            assert!(close(rig.standing(0), before));
            walk.play_space_event_in(&mut rig, PlaySpaceEvent::RoomSetupStarting, t0 + at + Duration::from_millis(15));
            assert!(rig.room.preview.is_none() && rig.room.saved == start && rig.room.live().close_to(&start));
            assert!(length(&minus(rig.standing(0), head)) < 1e-3);
            assert!(walk.log.said.iter().any(|l| l.contains("tracking systems: oculus 3, lighthouse 3") && l.contains("[1, 4, 8]") && l.contains("01spacecalibrator enabled")), "{:?}", walk.log.said);
            assert!(walk.log.said.iter().any(|l| l.contains("taken back, never saved")), "{:?}", walk.log.said);
        }
    }

    /// A tracker of another system turned on in the middle of a walk through the driver: the driver's offset is taken back at
    /// once (nothing is left added to any pose) and the walk goes on through the play space, the body whole again.
    #[test]
    fn a_second_tracking_system_appearing_mid_walk_takes_the_driver_s_offset_back() {
        let fake = Fake::new();
        let (s, mut walk) = (settings(), through_driver(&fake));
        let mut rig = TwoSystems::new(Matrix34::IDENTITY, calibration(), &fake);
        let body = rig.body();
        fake.send_initial([13.0, 0.0, -21.0]);
        let t0 = Instant::now();
        let at = wind(&mut walk, &mut rig, &s, t0, Duration::ZERO, 2.0);
        assert!(walk.path == WalkPath::Driver && length(&fake.at(Duration::ZERO).offset) > 3.0);
        let before = rig.standing(0);
        walk.set_tracking_systems(rig.systems());
        walk.step(&mut rig, &moment(&s, None), || None, || None, t0 + at + Duration::from_millis(14));
        assert!(length(&minus(rig.standing(0), before)) <= 4.0 * 0.014 + 0.0001);
        wind(&mut walk, &mut rig, &s, t0, at + Duration::from_millis(28), 6.0);
        assert_eq!(walk.path, WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem));
        assert!(fake.at(Duration::ZERO).is_zero() && fake.at(Duration::from_secs(1)).is_zero(), "the driver adds nothing any more");
        for (now, then) in rig.body().iter().zip(&body) {
            assert!(length(&minus(*now, *then)) < 1e-3, "{now:?} {then:?}");
        }
        assert!(walk.log.said.iter().any(|l| l.contains("transferred driver offset")), "{:?}", walk.log.said);
    }

    #[test]
    fn held_driver_with_a_new_tracking_system_preserves_the_head_and_restores_the_body() {
        let fake = Fake::new();
        let mut walk = through_driver(&fake);
        let mut rig = TwoSystems::new(placed(37.0, [0.8, 0.2, -0.5]), calibration(), &fake);
        let body = rig.body();
        // Stationary sample of a different overlay in the same runtime.
        fake.send_initial([21.0, 1.0, -10.0]);
        let head = rig.standing(0);
        let off = WalkBoostSettings { enabled: false, ..settings() };
        walk.set_tracking_systems(rig.systems());
        let t = Instant::now();
        let mut left = length(&fake.at(Duration::ZERO).offset);
        for i in 0..300 {
            walk.step(&mut rig, &moment(&off, Some("new")), || None, || None, t + Duration::from_millis(14 * i));
            assert!(close(rig.standing(0), head));
            let next = length(&fake.at(Duration::ZERO).offset);
            assert!(next <= left && left - next <= HANDOFF_SLICE_M + 0.0001);
            left = next;
        }
        assert_eq!(left, 0.0);
        assert!(rig.body().iter().zip(&body).all(|(a, b)| close(*a, *b)));
        assert!(rig.preview_heads.iter().all(|p| length(&minus(*p, head)) <= HANDOFF_SLICE_M + 0.0001));
        walk.play_space_event_in(&mut rig, PlaySpaceEvent::RoomSetupStarting, t + Duration::from_secs(1));
        assert!(rig.room.preview.is_none() && fake.at(Duration::ZERO).is_zero());
    }

    #[test]
    fn a_second_system_after_eighteen_metres_never_doubles_the_walk_between_writes() {
        let fake = Fake::new();
        let mut walk = through_driver(&fake);
        let mut rig = TwoSystems::new(Matrix34::IDENTITY, calibration(), &fake);
        let body = rig.body();
        let s = settings();
        let start = Instant::now();
        let mut frame = 0;
        while length(&fake.at(Duration::ZERO).offset) < 18.0 {
            walk.step(&mut rig, &moment(&s, Some("one")), || FORWARD, || Some(yaw(0.0)), start + Duration::from_millis(14 * frame));
            frame += 1;
            assert!(frame < 400);
        }
        let before = rig.standing(0);
        walk.set_tracking_systems(rig.systems());
        walk.step(&mut rig, &moment(&s, Some("one")), || None, || None, start + Duration::from_millis(14 * frame));
        let coast = rig.standing(0);
        assert!(length(&minus(coast, before)) <= 0.0561);
        let mut samples = 0;
        for _ in 0..230 {
            frame += 1;
            walk.step(&mut rig, &moment(&s, Some("one")), || None, || None, start + Duration::from_millis(14 * frame));
            for head in &rig.preview_heads[samples..] {
                assert!(length(&minus(*head, coast)) <= HANDOFF_SLICE_M + 0.0001, "preview visible before driver update: {head:?}");
            }
            samples = rig.preview_heads.len();
            assert!(close(rig.standing(0), coast), "after the driver update");
        }
        assert!(samples >= 200 && fake.at(Duration::ZERO).is_zero());
        assert!(rig.body().iter().zip(&body).all(|(a, b)| close(*a, *b)));
    }

    #[test]
    fn waiting_for_tracking_setup_or_preview_keeps_the_head_and_reports_each_stall_once() {
        let fake = Fake::new();
        fake.send_initial([2.0, 0.0, 0.0]);
        let mut walk = through_driver(&fake);
        let mut rig = TwoSystems::new(Matrix34::IDENTITY, calibration(), &fake);
        walk.set_tracking_systems(rig.systems());
        let off = WalkBoostSettings { enabled: false, ..settings() };
        let start = Instant::now();
        let mut frame = 0;
        let mut tick = |walk: &mut WalkBoost, rig: &mut TwoSystems| {
            let at = start + Duration::from_millis(14 * frame);
            frame += 1;
            walk.step(rig, &moment(&off, Some("one")), || None, || None, at);
            walk.reported_path(at)
        };
        let head = rig.standing(0);
        for reason in [WhyPlaySpace::WaitingForHeadset, WhyPlaySpace::WaitingForSetup, WhyPlaySpace::WaitingForPreview] {
            rig.room.untracked = reason == WhyPlaySpace::WaitingForHeadset;
            rig.setup_available = reason != WhyPlaySpace::WaitingForSetup;
            if reason == WhyPlaySpace::WaitingForPreview {
                rig.reported_standing = Some(rig.room.live().standing);
                tick(&mut walk, &mut rig); // first slice submitted, reported transform still old
            }
            let left = fake.at(Duration::ZERO);
            for _ in 0..80 {
                tick(&mut walk, &mut rig);
            }
            assert_eq!(tick(&mut walk, &mut rig), WalkPath::PlaySpace(reason));
            assert_eq!(fake.at(Duration::ZERO), left);
            assert!(close(rig.standing(0), head));
            assert_eq!(walk.log.said.iter().filter(|l| l.contains(&format!("handoff paused: {reason:?}"))).count(), 1);
            assert!(WalkPath::PlaySpace(reason).lesser_words().is_some());
        }
        rig.reported_standing = None;
        for _ in 0..30 {
            tick(&mut walk, &mut rig);
        }
        assert!(fake.at(Duration::ZERO).is_zero() && close(rig.standing(0), head));
        assert_eq!(tick(&mut walk, &mut rig), WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem));
    }

    #[test]
    fn switching_paths_preserves_head_position_moving_and_held() {
        let fake = Fake::new();
        let mut walk = through_driver(&fake);
        let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
        let start = Instant::now();
        let mut index = 0;
        for (enabled, driver, frames) in [
            (true, true, 200),
            (true, false, 200),
            (true, true, 200),
            (false, true, 1),
            (false, false, 1),
            (false, true, 1),
            (true, false, 200),
            (false, false, 1),
        ] {
            let s = WalkBoostSettings { enabled, through_driver: driver, ..settings() };
            for _ in 0..frames {
                let before = rig.head_standing();
                walk.step(&mut rig, &moment(&s, Some("first")), || FORWARD, || Some(yaw(0.0)), start + Duration::from_millis(index * 10));
                index += 1;
                assert!(length(&minus(rig.head_standing(), before)) <= 0.0401, "frame {index}");
            }
        }
        let head = rig.head_standing();
        assert!(length(&minus(head, rig.head)) > 15.0);
        for driver in [false, true] {
            let off = WalkBoostSettings { enabled: false, through_driver: driver, ..settings() };
            walk.step(&mut rig, &moment(&off, Some(if driver { "third" } else { "second" })), || None, || None, start + Duration::from_millis(index * 10));
            index += 1;
            assert!(close(rig.head_standing(), head));
        }
        walk.play_space_event_in(&mut rig, PlaySpaceEvent::RoomSetupStarting, start + Duration::from_millis(index * 10));
        assert!(close(rig.head_standing(), rig.head) && rig.room.preview.is_none() && fake.at(Duration::ZERO).is_zero());
    }

    #[test]
    fn changing_world_after_two_walks_keeps_the_whole_distance_on_either_transport() {
        for through_driver_setting in [false, true] {
            let fake = Fake::new();
            let mut walk = through_driver(&fake);
            let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
            let t = Instant::now();
            let mut frame = 0;
            let mut tick = |walk: &mut WalkBoost, rig: &mut Rig, enabled, place, stick| {
                let s = WalkBoostSettings { enabled, through_driver: through_driver_setting, ..settings() };
                walk.step(rig, &moment(&s, Some(place)), || stick, || Some(yaw(0.0)), t + Duration::from_millis(frame * 10));
                frame += 1;
            };
            for _ in 0..220 {
                tick(&mut walk, &mut rig, true, "one", FORWARD);
            }
            tick(&mut walk, &mut rig, false, "one", None);
            let first = rig.head_standing();
            assert!(rig.head[2] - first[2] > 4.0);
            tick(&mut walk, &mut rig, false, "two", None);
            assert!(close(rig.head_standing(), first));
            for _ in 0..240 {
                tick(&mut walk, &mut rig, true, "two", FORWARD);
            }
            tick(&mut walk, &mut rig, false, "two", None);
            let second = rig.head_standing();
            assert!(first[2] - second[2] > 2.0);
            tick(&mut walk, &mut rig, false, "three", None);
            assert!(close(rig.head_standing(), second));
            walk.play_space_event_in(&mut rig, PlaySpaceEvent::RoomSetupStarting, t + Duration::from_secs(8));
            assert!(close(rig.head_standing(), rig.head));
            assert!(fake.at(Duration::ZERO).is_zero() && rig.room.preview.is_none());
        }
    }

    #[test]
    fn loading_releases_both_transports_once_before_arrival_regardless_of_toggles() {
        for driver in [true, false] {
            for toggles in [vec![true], vec![true, false], vec![true, false, true], vec![true, false, true, false]] {
                for left_seen in [true, false] {
                    let fake = Fake::new();
                    let mut walk = through_driver(&fake);
                    let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
                    let start = Instant::now();
                    let mut frame = 0;
                    let mut tick = |walk: &mut WalkBoost, rig: &mut Rig, m: &Moment, stick| {
                        walk.step(rig, m, || stick, || Some(yaw(0.0)), start + Duration::from_millis(10 * frame));
                        frame += 1;
                    };
                    let on = WalkBoostSettings { through_driver: driver, ..settings() };
                    for _ in 0..250 {
                        tick(&mut walk, &mut rig, &moment(&on, Some("old")), FORWARD);
                    }
                    let mut s = on;
                    for enabled in &toggles {
                        s.enabled = *enabled;
                        tick(&mut walk, &mut rig, &moment(&s, Some("old")), None);
                    }
                    assert!(length(&minus(rig.head_standing(), rig.head)) > 5.0);
                    if left_seen {
                        tick(&mut walk, &mut rig, &Moment { in_world: false, arrived: false, walking_allowed: false, ..moment(&s, Some("old")) }, None);
                        assert!(close(rig.head_standing(), rig.head));
                    }
                    let loading = Moment { arrived: false, walking_allowed: false, ..moment(&s, Some("new")) };
                    tick(&mut walk, &mut rig, &loading, None);
                    assert!(close(rig.head_standing(), rig.head) && fake.at(Duration::ZERO).is_zero() && rig.room.preview.is_none());
                    let writes = (fake.0.lock().unwrap().writes, rig.room.hides);
                    tick(&mut walk, &mut rig, &loading, None);
                    tick(&mut walk, &mut rig, &moment(&s, Some("new")), None);
                    assert_eq!((fake.0.lock().unwrap().writes, rig.room.hides), writes);
                    assert_eq!(walk.log.said.iter().filter(|l| l.contains("world loading before local arrival")).count(), 1);
                }
            }
        }
    }

    #[test]
    fn loading_mid_handoff_releases_the_remaining_driver_and_only_our_preview_steps() {
        let fake = Fake::new();
        let mut walk = through_driver(&fake);
        let mut rig = TwoSystems::new(Matrix34::IDENTITY, calibration(), &fake);
        rig.room.semantics = Semantics::SnapshotRevertSaved;
        rig.room.other_app_shows([0.38, 0.0, -0.15]);
        let external = rig.room.live().clone();
        let room_head = rig.standing(0);
        fake.send_initial([18.0, 0.0, 0.0]);
        walk.set_tracking_systems(rig.systems());
        let off = WalkBoostSettings { enabled: false, ..settings() };
        let start = Instant::now();
        for frame in 0..15 {
            walk.step(&mut rig, &moment(&off, Some("old")), || None, || None, start + Duration::from_millis(frame * 14));
        }
        assert!(fake.at(Duration::ZERO).offset[0] > 16.0 && walk.carried.as_ref().unwrap().offset[0] > 1.0);
        let loading = Moment { in_world: false, arrived: false, walking_allowed: false, ..moment(&off, Some("old")) };
        walk.step(&mut rig, &loading, || None, || None, start + Duration::from_secs(1));
        assert!(fake.at(Duration::ZERO).is_zero() && walk.carried.is_none());
        assert!(close(rig.standing(0), room_head) && rig.room.live().close_to(&external));
        let shows = rig.room.shows;
        walk.step(&mut rig, &loading, || None, || None, start + Duration::from_secs(2));
        assert_eq!(rig.room.shows, shows);
    }

    #[test]
    fn combined_join_and_arrival_keeps_a_held_offset_even_behind_the_dashboard() {
        let fake = Fake::new();
        fake.send_initial([0.0, 0.0, -18.0]);
        let mut walk = through_driver(&fake);
        let mut rig = Rig::new(Matrix34::IDENTITY, &fake);
        let head = rig.head_standing();
        let off = WalkBoostSettings { enabled: false, ..settings() };
        let t = Instant::now();
        walk.step(&mut rig, &moment(&off, Some("old")), || None, || None, t);
        for (i, (place, spawn_started, arrived)) in [("second", true, false), ("second", true, true), ("third", false, true)].into_iter().enumerate() {
            walk.step(
                &mut rig,
                &Moment { spawn_started, arrived, walking_allowed: false, ..moment(&off, Some(place)) },
                || None,
                || None,
                t + Duration::from_millis(14 * (1 + i as u64)),
            );
            assert_eq!(rig.head_standing(), head);
        }
        assert_eq!(fake.0.lock().unwrap().writes, 0);
        assert!(walk.log.said.iter().any(|l| l.contains("spawn_started=true, arrived=false")));
        assert!(walk.log.said.iter().any(|l| l.contains("spawn_started=false, arrived=true")));
    }

    /// Which devices count: those that move with the person and that SteamVR names a system for; base stations not.
    #[test]
    fn tracking_systems_are_told_by_the_devices_that_carry_the_person() {
        let fake = Fake::new();
        let rig = TwoSystems::new(Matrix34::IDENTITY, calibration(), &fake);
        let mixed = rig.systems();
        assert!(mixed.mixed() && mixed.others() == vec![1, 4, 8]);
        assert_eq!(mixed.calibrators, Some(vec![("01spacecalibrator".to_string(), true)]));
        // All lighthouse (an Index with Vive trackers): one system, base stations of course the same, the driver may carry.
        let one = TrackingSystems::of(
            [(0, vr::DeviceClass::Hmd, "lighthouse"), (1, vr::DeviceClass::Controller, "lighthouse"), (5, vr::DeviceClass::GenericTracker, "lighthouse"), (7, vr::DeviceClass::TrackingReference, "lighthouse")]
                .map(|(i, c, s)| (i, c, Some(s.to_string()))),
            None,
        );
        assert!(!one.mixed() && one.devices.len() == 3);
        // A base station of another system (lighthouse stations with a Quest and no trackers) moves nothing: one system.
        let stations = TrackingSystems::of([(0, vr::DeviceClass::Hmd, Some("oculus".into())), (7, vr::DeviceClass::TrackingReference, Some("lighthouse".into()))], None);
        assert!(!stations.mixed());
        // A device SteamVR names no system for is not one a calibrator chooses.
        let unnamed = TrackingSystems::of([(0, vr::DeviceClass::Hmd, Some("oculus".into())), (4, vr::DeviceClass::GenericTracker, None)], None);
        assert!(!unnamed.mixed());
        // The same systems said once, however often read.
        let mut walk = boost();
        for _ in 0..5 {
            walk.set_tracking_systems(rig.systems());
        }
        assert_eq!(walk.log.said.iter().filter(|l| l.starts_with("tracking systems:")).count(), 1);
        walk.set_tracking_systems(one);
        assert_eq!(walk.log.said.iter().filter(|l| l.starts_with("tracking systems:")).count(), 2);
    }
}
