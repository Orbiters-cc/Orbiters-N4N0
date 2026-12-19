//! Where VRChat's world is in SteamVR's tracking space now, as the person walks and turns with the sticks.
//!
//! A translation is laid over a sign in SteamVR's standing space. Walking with the stick and turning with it move
//! VRChat's world through that space (the play area goes with the player), so an anchor kept in tracking space slides off
//! its sign as soon as the person moves: Enzo's "it doesn't stick well to the vrchat world space as we move around"
//! (2026-11-13). [`Locomotion`] follows that motion and keeps translations in an *anchor space* that moves with the world:
//! `to_tracking` takes a point of the anchor space to where it is in tracking space now.
//!
//! What it follows (measured in the VR sandbox with real VRChat, see done4-translate.md):
//! - walking: the walking stick's direction, about the head's heading (VRChat walks where the head faces), at the speed
//!   VRChat says over OSC (the avatar's `VelocityX`/`VelocityZ`: their length does not depend on which way the avatar's
//!   body faces), divided by the world's scale; without OSC, at VRChat's default speed for that push of the stick;
//!   up and down (stairs, jumps, falls) from `VelocityY`;
//! - turning: VRChat's turning stick, smoothly or in steps as VRChat's comfort setting says, as the immersive 3D view
//!   already does ([`TurnStick`]), about the head (VRChat turns the play area about the player);
//! - what it gets wrong (another walking speed, a world's own movers, a scale guess) is corrected when a look finds a
//!   followed line again ([`Locomotion::correct`]): the whole anchor space moves by what that re-reading showed, and the
//!   walking speed learns from it ([`Locomotion::gain`]).

use crate::geometry::{self, add, axis, compose, normalized, origin, scale, V3, IDENTITY, M34};

/// VRChat's address for the avatar's eye height in the world (`orbiters_n4n0_core::states::EYE_HEIGHT`).
pub const EYE_HEIGHT: &str = "/avatar/eyeheight";

/// Under this a stick is at rest (VRChat's own dead zone is about this).
pub const STICK_REST: f32 = 0.15;
/// VRChat's speeds when a world leaves them as they are (`VRCPlayerApi` defaults): run 4 m/s, walk 2 m/s, strafe 2 m/s.
/// A stick pushed all the way runs.
pub const DEFAULT_RUN: f32 = 4.0;
pub const DEFAULT_STRAFE: f32 = 2.0;
/// VRChat's speeds come over OSC a little late: after the stick is let go they still say how far the player went
/// (the sandbox, 2026-11-13: a half-second push went 1.97 m; counting VRChat's speed only while the stick was pushed
/// made 1.3 m of it). They count this long after a stick was let go.
pub const COAST_S: f64 = 0.6;
/// OSC speeds older than this no longer count (VRChat sends a value when it changes: a link that went quiet while the
/// stick is still pushed must not walk the anchors on and on).
const SPEED_FRESH_S: f64 = 0.5;
/// How fast a smooth turn goes with the stick all the way, radians a second; how far a step goes. The immersive view's
/// figures, corrected by re-reading (measured in the sandbox, done4-translate.md).
pub const TURNS_PER_S: f32 = 1.75;
pub const TURN_STEP: f32 = std::f32::consts::FRAC_PI_6;
const TURN_REST: f32 = 0.2;
const TURN_PUSHED: f32 = 0.7;

/// What [`Locomotion`] follows and with which figures. [`Tuning::before`] is how it followed the world before batch
/// 2026-11-30 (live translation's); the default is what the recorded runs in the sandbox measured best
/// (`crate::replay`, stream M's report).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// The walking stick moves the player (at VRChat's speed over OSC).
    pub walk: bool,
    /// VRChat's vertical speed moves the player up and down.
    pub vertical: bool,
    /// The turning stick turns the player.
    pub turn: bool,
    /// A smooth turn with the stick all the way, radians a second; a step.
    pub turns_per_s: f32,
    pub turn_step: f32,
    /// From how far the turning stick is pushed a smooth turn starts: under it not at all, from it in proportion up to its full
    /// speed with the stick all the way, as VRChat turned in the sandbox. 2026-11-30: half a push turned nothing, a whole push
    /// 200 degrees a second. 2026-12-06, batch 1206 live runs, six pushes of 0.6 held 1.8 to 17.7 s: 40 degrees a second,
    /// steady, as the eyes anchor followed it. The model until then turned at full speed from 0.7 and not at all below,
    /// so those turns were never seen and the anchor had to make up 5 to 9 degrees. 0: from the stick's rest, as before.
    pub turn_full_from: f32,
    /// VRChat's speed still counts this long after the stick was let go.
    pub coast_s: f64,
    /// Standing on the ground (`Grounded`), with the stick at rest, a small vertical speed is no motion (metres a second).
    pub grounded_still: f32,
    /// Walking goes at VRChat's speed for the push from the moment it is pushed until it is let go ([`stick_velocity`],
    /// times the world's own speed learnt from VRChat's steady speed); else at the speed VRChat says, which comes late.
    pub stick_speeds: bool,
    /// N4N0's world anchor on the avatar, when its values come, replaces what the sticks made of each moment.
    pub anchor: bool,
    /// The first anchor's receivers (Toolkit 0.5.6 to 0.5.9) are read as they are on the avatar: on the head bone, turned like
    /// the avatar's body (upright), not like the headset ([`AnchorFrame::Body`]); off, as the app read them before batch 1130 M
    /// round 7 (turned like the headset, at the eyes), for comparisons.
    pub anchor_body_frame: bool,
    /// The eyes anchor's readings fused with the sticks ([`crate::fuse`], batch 1206), and the world's scale from VRChat's own
    /// tracking scale when its log says it ([`TRACKING_SCALE`]); off, batch 1205's reading after reading (for comparisons).
    pub fused: bool,
}

impl Tuning {
    pub const fn before() -> Self {
        Self { walk: true, vertical: true, turn: true, turns_per_s: TURNS_PER_S, turn_step: TURN_STEP, turn_full_from: 0.0, coast_s: COAST_S, grounded_still: 0.0, stick_speeds: false, anchor: false, anchor_body_frame: false, fused: false }
    }

    /// Batch 1205's eyes anchor (0.3.14-nightly.5, what the owner tried): each reading against the one before.
    pub fn batch_1205() -> Self {
        Self { fused: false, ..Self::default() }
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Self { grounded_still: 0.3, turns_per_s: 3.5, turn_full_from: 0.5, stick_speeds: true, anchor: true, anchor_body_frame: true, fused: true, ..Self::before() }
    }
}

/// An estimate that never moves: what a capture fixed in the room does.
pub const IDENTITY_TUNING: Tuning = Tuning { walk: false, vertical: false, turn: false, ..Tuning::before() };

/// A push held this long (seconds) walks at its steady speed: VRChat's Velocity parameters have caught up with it.
const WALK_SETTLED_S: f64 = 0.6;
/// Under this a stick's push walks nothing; from it to all the way, VRChat's speed grows in proportion.
const WALK_DEAD: f32 = 0.25;

/// What VRChat walks at for a push of the walking stick (x right, y forward), world metres a second sideways and forward,
/// at its default speeds: forward and back run (4), sideways strafes (2), a part push in proportion past its dead zone.
/// Measured with VRChat's camera in the sandbox (2026-11-30): forward 4.0, back 4.0, sideways 2.0, diagonal 3.0, half
/// forward 1.33 m/s.
pub fn stick_velocity(stick: [f32; 2]) -> [f32; 2] {
    let m = stick[0].hypot(stick[1]);
    if m <= WALK_DEAD {
        return [0.0; 2];
    }
    let r = ((m.min(1.0) - WALK_DEAD) / (1.0 - WALK_DEAD)) / m;
    [stick[0] * r * DEFAULT_STRAFE, stick[1] * r * DEFAULT_RUN]
}

/// VRChat's turning stick: smoothly, or a step each push (the same rule as the immersive 3D view's
/// `overlay::worlds::stereo::TurnStick`).
#[derive(Clone, Copy, Debug, Default)]
pub struct TurnStick {
    pushed: bool,
}

impl TurnStick {
    /// How far the world turns now, in radians about up: pushed right, what is ahead goes to the left.
    pub fn step(&mut self, stick: f32, seconds: f32, in_steps: bool, per_s: f32) -> f32 {
        self.step_by(stick, seconds, in_steps, per_s, TURN_STEP, 0.0)
    }

    /// The same, a step being `step` radians.
    pub fn step_by(&mut self, stick: f32, seconds: f32, in_steps: bool, per_s: f32, step: f32, full_from: f32) -> f32 {
        if in_steps {
            if stick.abs() < TURN_REST {
                self.pushed = false;
            } else if stick.abs() >= TURN_PUSHED && !self.pushed {
                self.pushed = true;
                return step * stick.signum();
            }
            return 0.0;
        }
        if full_from > 0.0 {
            let part = ((stick.abs() - full_from) / (1.0 - full_from).max(1e-3)).clamp(0.0, 1.0);
            return part * stick.signum() * per_s * seconds;
        }
        if stick.abs() < TURN_REST {
            return 0.0;
        }
        (stick.abs() - TURN_REST) / (1.0 - TURN_REST) * stick.signum() * per_s * seconds
    }
}

/// One turn of the overlay: the sticks and the head now.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    /// Seconds since the start, monotonic.
    pub now: f64,
    /// The head in tracking space.
    pub head: M34,
    /// The walking stick (x right, y forward), -1 to 1.
    pub walk: [f32; 2],
    /// The turning stick's side to side, -1 to 1.
    pub turn: f32,
    /// VRChat turns in steps (its comfort turning).
    pub turn_in_steps: bool,
    /// A menu of VRChat's is up: the sticks then move in its lists, not the player.
    pub menu_up: bool,
    /// A grip is held: VRChat's camera may be in a hand, its pose then says nothing of the world ([`Locomotion::camera`]).
    pub grip: bool,
}

/// What VRChat said over OSC lately.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Osc {
    /// The avatar's velocity, its own axes (x right, y up, z forward), world metres a second, and when it came.
    pub velocity: Option<([f32; 3], f64)>,
    /// Per-axis times. A jump must not renew an old horizontal speed.
    pub velocity_at: [Option<f64>; 3],
    /// For an update received between display frames, integrate the old
    /// value only up to the update and the new value only after it.
    previous_velocity: [Option<(f32, f64)>; 3],
    /// AngularY indicates activity, but its magnitude is not degrees/s.
    pub angular: Option<(f32, f64)>,
    /// The avatar's eye height in the world, metres (`/avatar/eyeheight`).
    pub eye_height: Option<f32>,
    /// A speed ever came over OSC: VRChat's OSC is on, and a speed not sent lately is the last one said (VRChat sends
    /// a value when it changes).
    pub speaks: bool,
    /// The avatar stands on something (`Grounded`), as VRChat last said.
    pub grounded: Option<bool>,
}

/// N4N0's world anchor (the Toolkit's `N4N0Installer.World`): its parameters, as VRChat sends them over OSC, and the
/// service's count of drops (`controller/world_anchor.rs`).
pub const ANCHOR_PREFIX: &str = "N4N0/World/";
pub const ANCHOR_HOLD: &str = "N4N0/World/Hold";
/// Not one of the avatar's: the service's word that VRChat changed avatars (`/avatar/change`), so that nothing of the last
/// avatar's anchor is kept (batch 1205: switching to an avatar without N4N0 and back kept the old one's readings and scale).
pub const ANCHOR_AVATAR: &str = "N4N0/World/Avatar";
/// Not one of the avatar's either: VRChat's tracking scale (world metres a room metre) as its log last said it (`[VRCTrackingManager]
/// ... Changed player height... tracking scale:<s>`, at each avatar load and height change), passed on by the service (batch 1206).
/// Measured in the VR sandbox: a head move of 8 cm moved the anchor's readings by 8.5 world centimetres with the log saying 1.063.
pub const TRACKING_SCALE: &str = "N4N0/World/TrackingScale";
/// How long after a hold its readings are not used yet (seconds).
pub const ANCHOR_SETTLE_S: f64 = 0.025;
/// The Toolkit's figures. How far a receiver reads, in VRChat's world metres whatever the avatar's size (VRChat's contacts
/// read no further than 3 m: a radius of 10 in the prefab, or receivers scaled 10 times, still stopped at 3, and an avatar
/// scaled 2 times read world metres against 3 m: the SDK's contact simulation, 2026-11-30). In N4N0's own units, which scale
/// with the avatar: the receivers' spacing (at the eyes, then along the head's right, up and forward), point B from A.
pub const ANCHOR_REACH: f32 = 3.0;
pub const ANCHOR_SPACING: f32 = 0.15;
pub const ANCHOR_BASELINE: f32 = 0.6;
/// The eyes receivers' origin before the headset's (room metres, the head's forward): the VR sandbox's fit of all head moves.
pub const RECEIVERS_AHEAD_M: f32 = 0.028;
/// A reading whose moment has no overlay turn this near on either side (seconds) fell in a stall.
const READING_GAP_S: f64 = 0.025;
/// Its senders' radius, N4N0's units: a proximity reads from the sender's surface (the VRChat SDK's contact simulation,
/// 2026-11-30: `1 - (distance - radius) / reach`, to 0.03 mm).
pub const ANCHOR_SENDER: f32 = 0.001;
/// A reading under this is near the receiver's edge: the service drops the anchor anew there.
pub const ANCHOR_EDGE: f32 = 0.25;
/// Relative change of scale that requires new world coordinates.
const REGISTRATION_SCALE: f32 = 0.01;
/// Between two readings the head moving at least this (room metres) teaches the scale.
const ANCHOR_SCALE_FROM_M: f32 = 0.002;

/// The second anchor's values (Toolkit 0.5.10 on): the same eight, `N4N0/World/Eyes/A0..B3`, read on receivers at the eyes turned
/// like the head ([`AnchorFrame::Eyes`]).
pub const ANCHOR_EYES: &str = "Eyes/";
/// How long after the turning stick was let go a turn of the anchor's line is still the world's (seconds): VRChat's turn and its
/// readings come a frame or two after the stick.
const ANCHOR_TURN_TAIL_S: f64 = 0.25;
/// Where the head bone is from the eyes on an avatar whose eyes are 1.6 m up (the Toolkit's `DefaultEyes`, from the head bone:
/// 9 cm up, 7 cm forward), N4N0's units (they scale with the avatar), SteamVR's axes (z back).
const ANCHOR_BONE_FROM_EYES: V3 = [0.0, -0.09, 0.07];
/// How many of the overlay's turns old a reading is when it comes, against the head's pose of the same turn: VRChat's frame that
/// made it, one before (round 3: a walk's input showed in the anchor 26 ms later, in VRChat's speed 20 ms later). Learning it
/// from the walks was tried in round 7's simulation and did not settle (the body's heading moves the readings as much).
const ANCHOR_LAG: usize = 1;
/// How fast what is learnt of the body's following fades, a solve (about 3 s at 90 readings a second).
const ANCHOR_FOLLOW_KEEP: f32 = 0.996;
/// [`AnchorFrame::Eyes`] (batch 1205, the owner's headset: "moving my head around seems to move a bit the 3D space"): VRChat makes
/// a reading with the head it PREDICTS for its frame's light (SteamVR's prediction, larger over Virtual Desktop), not the head the
/// overlay reads as the value comes; read with the overlay's head of a turn before (round 7's rule, right on the desktop and in
/// round 7's simulation, where both are the same head), every look about turned the world by the head's turn in that gap. The head
/// of a reading is the overlay's at `read_at + lead`, the lead learnt: with the sticks at rest the line A to B stands still in the
/// room, so of the candidate leads the one that keeps it stillest while the head turns is the right one. Candidates from
/// [`LEAD_FROM`] in steps of [`LEAD_STEP`]; each pair of readings' score fades by [`LEAD_KEEP`]; used once the head turned
/// [`LEAD_TURNED_RAD`] in pairs scored. A reading waits for its head (at most the longest lead).
const LEAD_FROM: f32 = -0.06;
const LEAD_STEP: f32 = 0.005;
const LEADS: usize = 37;
const LEAD_KEEP: f32 = 0.995;
const LEAD_TURNED_RAD: f32 = 0.8;
/// Two readings this far apart at most are compared for the lead (seconds).
const LEAD_PAIR_S: f64 = 0.1;
/// Before it is learnt: the head of a turn before, round 7's rule (a turn at 90 Hz).
const LEAD_START: f32 = -0.011;
/// The head's poses kept (seconds): the longest lead and the readings' wait.
pub const ANCHOR_TIMELINE_S: f64 = 0.5;
/// [`AnchorFrame::Eyes`]: the scale from each drop's still moments together (where the head was against where the anchor said its
/// point was, both from their middle), not from one reading to the next: from one reading to the next the head moves 2-9 mm, and
/// the point's own error (the head of the wrong moment turned it, by as much as the head turned in that gap, times its distance:
/// metres away after a walk) was as large or larger, which pulled the scale towards 0 (the owner's session, 2026-12-04 13:11: 0.11 to
/// 0.17, then the floor of 0.05, for an avatar of about his size; with it the anchor took back 95 % of every walk). The head's
/// spread over its covariance with the point (the point's own error does not bias that). Counted from this long into a drop, the
/// head turning slower than this (radians a second), once the head's places spread this much (square metres about their middle);
/// a still moment whose point is this far from the others' (room metres) starts a new set (the world moved: a mover).
const SCALE_SETTLE_S: f64 = 0.15;
/// A reading of the eyes anchor moves the world only if the head turned slower than this then (radians a second): before the lead
/// is learnt (it may be 50 ms off: at 3 rad/s, a 10 degree turn of the world, kept for the whole drop, and a walk then goes
/// sideways; batch 1205's replay of the owner's session), and after (a few milliseconds off). The others still teach the lead;
/// the sticks carry the world meanwhile.
const TRUST_TURN_UNLEARNT: f32 = 0.5;
const TRUST_TURN: f32 = 1.5;
/// Values said before a hold are the anchor where VRChat froze it: about two of its frames after the hold, and the way to the
/// overlay (seconds after the overlay heard of the hold, as a reading's time is when it came).
const ANCHOR_FREEZE_S: f64 = 0.035;
/// A0's value with point A on it: the anchor still at the head (the service's own test, `controller/world_anchor.rs`).
const ANCHOR_AT_HEAD: f32 = 0.9999;
const SCALE_TURN_MAX: f32 = 0.6;
const SCALE_SPREAD: f32 = 0.004;
const SCALE_MOVED_M: f32 = 0.1;
/// The receivers' spacing changing more than this part: the avatar was scaled (VRChat's avatar scaling): the scale is learnt anew.
const SCALE_RESIZED: f32 = 0.02;
/// Scales of avatars worn before, kept for when one is worn again (its receivers' spacing and VRChat's eye height tell it apart).
const KNOWN_SCALES: usize = 8;
/// Walking with the stick, the world goes the other way from where the head faces (VRChat walks where the head faces): the
/// body's heading in the room is learnt from it. Once this much was walked (world metres), a step that says more than
/// [`ANCHOR_WALK_OFF_RAD`] off is no walk where the head faces (a wall slid along) and is not learnt from.
const ANCHOR_WALK_LEARNT_M: f32 = 0.3;
const ANCHOR_WALK_OFF_RAD: f32 = 0.35;
/// After a turn of the stick, the body's heading may be off by more, not by this much (radians); a step learns from at least this
/// much walk (world metres), the stick pushed this long (seconds).
const ANCHOR_WALK_UNSURE_RAD: f32 = 1.0;
const ANCHOR_WALK_STEP_M: f32 = 0.003;
const ANCHOR_WALK_AFTER_S: f64 = 0.15;
/// A new drop's height is bridged by VRChat's vertical speed when the readings of the two drops are at most this far apart (seconds)
/// and it says less than this (metres): else (a teleport, a respawn, a lost link) as the turns had it. VRChat's speed has caught
/// up this long after the old drop's last reading (its Velocity parameters ramp over about 0.4 s, round 1).
const ANCHOR_GAP_S: f64 = 0.5;
const ANCHOR_GAP_M: f32 = 3.0;
const ANCHOR_GAP_SETTLE_S: f64 = 0.5;
/// VRChat's vertical speed under this (metres a second): the player no longer climbs or falls, the speed has caught up.
const ANCHOR_GAP_QUIET: f32 = 0.05;
const ANCHOR_GAP_LONGEST_S: f64 = 15.0;
/// What VRChat's vertical speed summed may be off by: a part of the climb, and metres.
const ANCHOR_GAP_TRUST: f32 = 0.15;
const ANCHOR_GAP_LEAST_M: f32 = 0.04;

impl Gap {
    /// How much further up the world must move in the room (room metres; the player climbing moves it down) for the gap to be what
    /// VRChat's speed says, now that it has `climbed` (world metres) in all; `k` room metres a world metre. Nothing without a
    /// reading of the new drop, or past [`ANCHOR_GAP_M`].
    fn fix(&self, climbed: f64, k: f32) -> f32 {
        let up = (climbed - self.climbed) as f32;
        if !self.read || up.abs() > ANCHOR_GAP_M {
            return 0.0;
        }
        // The player climbed `up`; the anchor saw `-anchor_y / k` of it since the drop froze; the turns made `-turns_y / k` of the gap.
        let fix = -up * k - self.anchor_y - self.turns_y;
        // VRChat's speeds summed are no measure to a few per cent (round 1: its walking speeds summed went 14 % too far): only
        // what is clearly more than that is taken, as a stair lost in a gap is.
        if fix.abs() < ANCHOR_GAP_TRUST * up.abs() * k + ANCHOR_GAP_LEAST_M {
            return 0.0;
        }
        fix
    }
}

/// How the receivers that read the anchor are placed and turned on the avatar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnchorFrame {
    /// Toolkit 0.5.6 to 0.5.9 (`N4N0/World/A0..B3`): on a copy of N4N0's head, which is at the head bone and turned like the
    /// avatar (upright, the body's heading), not like the headset. Its height is the world's own; its heading in the room is the
    /// body's, which the app does not see: it is followed from the readings (a turn of the line A to B with the turning stick at
    /// rest is the body turning in the room, not the world), and learnt from walking (VRChat walks where the head faces).
    #[default]
    Body,
    /// Toolkit 0.5.10 on (`N4N0/World/Eyes/A0..B3`): at the eyes, turned like the head: the headset's own pose.
    Eyes,
}

/// Which of the anchor's eight values (A0..A3 then B0..B3) a parameter is.
pub fn anchor_index(name: &str) -> Option<usize> {
    anchor_value(name).map(|(_, i)| i)
}

/// Which of the anchor's eight values (A0..A3 then B0..B3) a parameter is, and which anchor says it.
pub fn anchor_value(name: &str) -> Option<(AnchorFrame, usize)> {
    let rest = name.strip_prefix(ANCHOR_PREFIX)?;
    let (frame, rest) = match rest.strip_prefix(ANCHOR_EYES) {
        Some(rest) => (AnchorFrame::Eyes, rest),
        None => (AnchorFrame::Body, rest),
    };
    if rest.len() != 2 {
        return None;
    }
    let (point, i) = rest.split_at(1);
    let i: usize = i.parse().ok().filter(|i| *i < 4)?;
    match point {
        "A" => Some((frame, i)),
        "B" => Some((frame, 4 + i)),
        _ => None,
    }
}

/// The parameter of one of the anchor's eight values (A0..A3 then B0..B3).
pub fn anchor_name(frame: AnchorFrame, i: usize) -> String {
    let eyes = if frame == AnchorFrame::Eyes { ANCHOR_EYES } else { "" };
    format!("{ANCHOR_PREFIX}{eyes}{}{}", if i < 4 { "A" } else { "B" }, i % 4)
}

/// What a receiver reads of a sender: 1 at it, 0 at [`ANCHOR_REACH`] world metres or further. `distance` in world metres,
/// `size` the world metres an N4N0 unit makes (the avatar's scale). For tests and the replay's simulated anchor.
pub fn anchor_reading(distance: f32, size: f32) -> f32 {
    (1.0 - (distance - ANCHOR_SENDER * size) / ANCHOR_REACH).clamp(0.0, 1.0)
}

/// The receivers' spacing in world metres (an N4N0 unit's world metres times [`ANCHOR_SPACING`]) from both points' readings:
/// the four distances of a point fix it and the spacing (with `u` the spacing squared, `D_i = d0^2 - d_i^2`:
/// `3u^2 + (2 sum D - 4 d0^2) u + sum D^2 = 0`), both points share it, and B stands `ANCHOR_BASELINE / ANCHOR_SPACING`
/// spacings from A. The root that agrees best on all three. `None` while a reading is at the edge or past it.
pub fn anchor_spacing(readings: [f32; 8]) -> Option<f32> {
    if readings.iter().any(|r| !r.is_finite() || *r <= 0.0) {
        return None;
    }
    let point = |k: usize| -> [f32; 4] { std::array::from_fn(|i| ANCHOR_REACH * (1.0 - readings[4 * k + i].min(1.0))) };
    let roots = |d: [f32; 4]| -> [f32; 2] {
        let dd: [f64; 3] = std::array::from_fn(|i| (d[0] as f64).powi(2) - (d[i + 1] as f64).powi(2));
        let (a, b, c) = (3.0, 2.0 * dd.iter().sum::<f64>() - 4.0 * (d[0] as f64).powi(2), dd.iter().map(|x| x * x).sum::<f64>());
        let disc = (b * b - 4.0 * a * c).max(0.0).sqrt();
        [((-b - disc) / (2.0 * a)) as f32, ((-b + disc) / (2.0 * a)) as f32]
    };
    let (da, db) = (point(0), point(1));
    let ratio = ANCHOR_BASELINE / ANCHOR_SPACING;
    let mut best: Option<(f32, f32)> = None;
    for u in roots(da).into_iter().chain(roots(db)) {
        if !(u > 1e-6) {
            continue;
        }
        let s = u.sqrt();
        let (Some(a), Some(b)) = (trilaterate_at(da, s), trilaterate_at(db, s)) else { continue };
        // How far each point's own distance and the baseline are from what this spacing makes of them.
        let miss = (geometry::norm(a) - da[0]).abs() + (geometry::norm(b) - db[0]).abs() + (geometry::norm(geometry::sub(b, a)) - ratio * s).abs();
        if best.is_none_or(|(_, m)| miss < m) {
            best = Some((s, miss));
        }
    }
    best.map(|(s, _)| s)
}

fn trilaterate_at(d: [f32; 4], s: f32) -> Option<V3> {
    let d = d.map(|d| d + ANCHOR_SENDER * s / ANCHOR_SPACING);
    let along = |k: usize| (d[0] * d[0] - d[k] * d[k] + s * s) / (2.0 * s);
    Some([along(1), along(2), along(3)])
}

/// A point's place in the head's frame, VRChat's world metres and Unity's axes (x right, y up, z forward), from its four
/// readings and the receivers' spacing in world metres ([`anchor_spacing`]). `None` while a reading is at the edge or past it.
pub fn trilaterate(readings: [f32; 4], spacing: f32) -> Option<V3> {
    if readings.iter().any(|r| !r.is_finite() || *r <= 0.0) || !(spacing > 0.0) {
        return None;
    }
    trilaterate_at(readings.map(|r| ANCHOR_REACH * (1.0 - r.min(1.0))), spacing)
}

/// What [`Locomotion::solve_anchor`] keeps.
#[derive(Clone, Debug)]
pub struct AnchorFix {
    /// The eight readings as VRChat last said them; some new since the last solve; any ever came.
    pub values: [Option<f32>; 8],
    fresh: bool,
    pub heard: bool,
    /// The drop the readings belong to; whether it is held (else it follows the head), since when.
    pub drop: u32,
    pub held: bool,
    held_since: Option<f64>,
    walked_at_hold: f32,
    /// The last solve's two points in the room and the head then, and what the sticks moved the world by since.
    last: Option<(V3, V3, V3, [V3; 2])>,
    since: M34,
    /// What the sticks moved the world by in the turns newer than a reading ([`ANCHOR_AGE_S`]: the last one): a reading says
    /// where the world was when VRChat made it, the sticks say at once what moved since (VRChat walks and stops within a frame of
    /// the stick); kept on top of the reading (round 7: without it the capture trailed 3 cm behind a run, a frame's walk).
    recent: M34,
    /// Room metres a world metre makes (the avatar's size against the person's), learnt from the head moving with the sticks
    /// at rest; its sums.
    pub scale: Option<f32>,
    scale_sums: (f32, f32),
    /// The receivers' spacing in world metres ([`anchor_spacing`]): the avatar's size, as the last full reading said.
    pub spacing: Option<f32>,
    pub used: u64,
    /// Which anchor the avatar has, as its values' names say.
    pub frame: AnchorFrame,
    /// [`AnchorFrame::Body`]: the body's heading in the room (radians, as [`heading`] has it), once a reading came; the line A to
    /// B's heading among the receivers at the last solve of this drop; when the turning stick was last pushed; world metres walked
    /// with the stick that taught the body's heading.
    pub body: Option<f32>,
    line: Option<f32>,
    turn_at: Option<f64>,
    walk_learnt: f32,
    /// The turning stick turned since walking last said the body's heading (world metres walked since): what was taken of the
    /// body's turn meanwhile may be off, and the world's turn with it by as much, so what walking says next turns the world too.
    pub unsure: bool,
    walked_since_turn: f32,
    /// Point A from the head bone at the last reading, turned with the body's heading as learnt by its end (what walking compares
    /// the next reading's with: a correction kept out of the world's turn must not read as a step).
    walk_ref: Option<V3>,
    /// How much of the head's turns in the room the body follows (0: none, 1: all), learnt while the turning stick rests (the line's
    /// turn is then the body's): while it turns, the body is taken to turn by as much of the head's turn. Its sums (body turn times
    /// head turn, head turn squared, both fading) and the head's heading at the last solve.
    pub follows: f32,
    follow_sums: (f32, f32),
    head_heading: Option<f32>,
    /// The head's last poses and the world's motion in the last turns (newest last), to read a reading with the head as it was
    /// when VRChat made it ([`ANCHOR_LAG`] turns before) and to keep what moved after it.
    heads: std::collections::VecDeque<(M34, M34)>,
    /// [`AnchorFrame::Eyes`]: the overlay's head at each turn, with the world's motion that turn (newest last), the last
    /// [`ANCHOR_TIMELINE_S`]; readings waiting for their head ([`LEAD_FROM`]); the lead (seconds) and what learns it.
    timeline: std::collections::VecDeque<(f64, M34, M34)>,
    waiting: std::collections::VecDeque<([f32; 8], f64)>,
    pub lead: f32,
    /// The lead was taken from what an earlier estimate learnt ([`Locomotion::adopt`]): used as learnt while new pairs refine it.
    pub lead_kept: bool,
    lead_scores: [f32; LEADS],
    pub lead_turned: f32,
    lead_queue: std::collections::VecDeque<(f64, V3, u32)>,
    lead_last: Option<(u32, f64, [V3; LEADS])>,
    /// [`AnchorFrame::Eyes`]: what this drop's still moments say of the scale ([`SCALE_SETTLE_S`]), the drops' before it (its
    /// numerator, denominator and the head's spread), the spacing they were read at, and whether the scale is the readings' own.
    drop_sums: ScaleSums,
    seg: (V3, f32),
    total_sums: (f32, f32, f32),
    sums_spacing: Option<f32>,
    pub learnt: bool,
    /// Scales learnt for avatars worn before: receivers' spacing, VRChat's eye height, scale ([`KNOWN_SCALES`]).
    pub known: Vec<(f32, Option<f32>, f32)>,
    /// When VRChat last changed avatars, as the service said ([`ANCHOR_AVATAR`]).
    pub avatar_at: Option<f64>,
    /// When the player last went through the world other than by turning (the walking stick, VRChat's own speeds): the turning
    /// centre is learnt only from turns with none of it ([`crate::fuse::TurnPivot`]).
    pub walked_at: Option<f64>,
    /// VRChat's vertical speed summed in VRChat's own time (as its values came: metres up, the last value and when), when the
    /// latest reading came, and that sum at the last reading solved: across a new drop the world went up and down by what
    /// VRChat's speed says between the last reading of the old drop and the first of the new one, both as late as each other
    /// (round 7: a stair stepped up while the anchor was dropped anew was lost when the speed, which comes a frame or two late
    /// and smoothed, was counted in the app's own turns).
    climbed: (f64, f32, f64),
    read_at: f64,
    climbed_solved: Option<(f64, f64)>,
    /// Across a new drop: that sum and its time at the old drop's last reading, how far up the turns moved the world in the gap,
    /// how far up the new drop's readings moved it since, and whether one came yet.
    gap: Option<Gap>,
}

/// One drop's still moments, for the scale: how many, the head's places summed, the anchor's point (turned into the room, world
/// metres) summed, and their products.
#[derive(Clone, Copy, Debug, Default)]
struct ScaleSums {
    n: f32,
    e: V3,
    u: V3,
    eu: f32,
    uu: f32,
    ee: f32,
}

impl ScaleSums {
    fn add(&mut self, e: V3, u: V3) {
        self.n += 1.0;
        self.e = add(self.e, e);
        self.u = add(self.u, u);
        self.eu += geometry::dot(e, u);
        self.uu += geometry::dot(u, u);
        self.ee += geometry::dot(e, e);
    }

    /// About their middle: the head's place against the point's (summed), the point's spread, the head's spread.
    fn centred(&self) -> (f32, f32, f32) {
        if self.n < 2.0 {
            return (0.0, 0.0, 0.0);
        }
        (self.eu - geometry::dot(self.e, self.u) / self.n, self.uu - geometry::dot(self.u, self.u) / self.n, self.ee - geometry::dot(self.e, self.e) / self.n)
    }
}

/// What [`AnchorFix::gap`] keeps.
#[derive(Clone, Copy, Debug)]
struct Gap {
    climbed: f64,
    at: f64,
    turns_y: f32,
    anchor_y: f32,
    read: bool,
}

impl Default for AnchorFix {
    fn default() -> Self {
        Self { values: [None; 8], fresh: false, heard: false, drop: 0, held: false, held_since: None, walked_at_hold: 0.0, last: None, since: IDENTITY, recent: IDENTITY, scale: None, scale_sums: (0.0, 0.0), spacing: None, used: 0, frame: AnchorFrame::Body, body: None, line: None, turn_at: None, walk_learnt: 0.0, unsure: false, walked_since_turn: 0.0, walk_ref: None, follows: 0.0, follow_sums: (0.0, 0.0), head_heading: None, heads: std::collections::VecDeque::new(),  climbed: (0.0, 0.0, 0.0), read_at: 0.0, climbed_solved: None, gap: None, timeline: std::collections::VecDeque::new(), waiting: std::collections::VecDeque::new(), lead: LEAD_START, lead_kept: false, lead_scores: [0.0; LEADS], lead_turned: 0.0, lead_queue: std::collections::VecDeque::new(), lead_last: None, drop_sums: ScaleSums::default(), seg: ([0.0; 3], 0.0), total_sums: (0.0, 0.0, 0.0), sums_spacing: None, learnt: false, known: Vec::new(), avatar_at: None, walked_at: None }
    }
}

/// VRChat sends the camera's pose when it changes (each frame while the world moves through the room), so a pose not sent
/// is the last one still: poses this far apart (seconds) are still compared. While none comes, the sticks moving the world
/// this far (metres, radians) in [`CAMERA_SILENT_S`] mean the camera does not follow the room (held to the world, or its
/// poses lost): it is not compared until it says something again.
const CAMERA_GAP_S: f64 = 10.0;
const CAMERA_SILENT_S: f64 = 0.3;
const CAMERA_SILENT_M: f32 = 0.3;
const CAMERA_SILENT_RAD: f32 = 0.15;
/// A grip held this lately: the camera may have been in a hand.
const CAMERA_GRIP_S: f64 = 0.3;
/// Between two poses, a turn larger than this (radians) is a moment of turning.
const CAMERA_TURNING_RAD: f32 = 0.002;
/// How far the sticks walk before the camera's heading in the room counts as known (room metres).
const CAMERA_LEARNT_M: f32 = 0.15;
/// Once the camera's heading is known, a moment whose walk says one further off than this (radians) is not learnt from.
const CAMERA_HEADING_OFF_RAD: f32 = 0.17;

/// What [`Locomotion::camera`] keeps.
#[derive(Clone, Debug)]
pub struct CameraFix {
    /// Its last pose (world, right-handed) and when.
    last: Option<(f64, M34)>,
    /// What the sticks moved the world by since then.
    since: M34,
    /// The head at the last turn.
    head: Option<V3>,
    grip_at: Option<f64>,
    /// Since when the sticks have moved the world since the last pose.
    moving_since: Option<f64>,
    flying: bool,
    mode: Option<i32>,
    /// The camera's heading in the room (radians, as [`heading`] has it), once learnt; and its learning (weighted sine, cosine, weight).
    pub heading: Option<f32>,
    learn: (f32, f32, f32),
    /// Pairs of poses compared; of them, used for where the world went.
    pub samples: u64,
    pub used: u64,
}

impl Default for CameraFix {
    fn default() -> Self {
        Self { last: None, since: IDENTITY, head: None, grip_at: None, moving_since: None, flying: false, mode: None, heading: None, learn: (0.0, 0.0, 0.0), samples: 0, used: 0 }
    }
}

/// A pose's heading about up, radians (where its +Z points, levelled: atan2(x, z)).
pub fn heading(m: &M34) -> f32 {
    let z = axis(m, 2);
    z[0].atan2(z[2])
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

#[derive(Clone, Debug)]
pub struct Locomotion {
    /// Anchor space to tracking space now.
    pub to_tracking: M34,
    pub tuning: Tuning,
    pub osc: Osc,
    /// The person's real height (VRChat's Player Height), metres: with the avatar's eye height, the world's scale.
    pub player_height: Option<f32>,
    /// What re-reading taught: how much further than estimated the world moves for the speed VRChat said.
    pub gain: f32,
    /// And how much further than [`TURNS_PER_S`] VRChat's smooth turn goes: in the sandbox (2026-11-14, pushes of 50
    /// to 300 ms) VRChat turned 6 to 17 % more than that rate, and a person's comfort settings may differ again.
    pub turn_gain: f32,
    /// Turned with the smooth turning stick since the last correction, radians, signed (as `turn_about` takes them).
    turned_by: f32,
    turn: TurnStick,
    last: Option<f64>,
    /// Walked and turned since the last correction (metres in tracking space, radians), for its log and to learn `gain`.
    pub walked: f32,
    pub turned: f32,
    walked_by: V3,
    /// Walked (metres) and turned (radians) in all, for [`crate::track::Tracker::moved`].
    pub total: [f32; 2],
    /// VRChat's camera, while it is out (see [`Locomotion::camera`]).
    pub cam: CameraFix,
    /// N4N0's world anchor on the avatar, when it has one (see [`Locomotion::solve_anchor`]).
    pub anchor: AnchorFix,
    /// The world's walking speeds against VRChat's defaults, learnt from VRChat's steady speed while a push is held.
    pub world_speed: f32,
    /// The walking stick's last push and when, and since when it is pushed.
    walk_last: Option<([f32; 2], f64)>,
    /// The push held the same since when ([`Tuning::stick_speeds`]).
    walk_held: Option<[f32; 2]>,
    walk_steady_since: Option<f64>,
    /// VRChat's horizontal speed at the last turn, and since when it has held still.
    said_last: Option<f32>,
    said_level_since: Option<f64>,
    walk_since: Option<f64>,
    /// A desktop VRChat's run (a harness's replay): no headset, the head stands still in the "room" and the avatar turns with
    /// the world (the mouse turns both), so the anchor's line turning is always the world turning.
    pub desktop: bool,
    /// VRChat's tracking scale (world metres a room metre) as its log last said ([`TRACKING_SCALE`]).
    pub vrchat_scale: Option<f32>,
    /// The eyes anchor fused with the sticks ([`Tuning::fused`]).
    pub fused: crate::fuse::Fused,
    /// Where VRChat turns the world with the stick, learnt from the eyes anchor ([`crate::fuse::TurnPivot`], batch 1206).
    pub pivot: crate::fuse::TurnPivot,
    /// VRChat's logged scale checked against the eyes anchor's distances ([`crate::fuse::ScaleCheck`], batch 1206).
    pub scale_check: crate::fuse::ScaleCheck,
    /// Counts the moments the world's registration was lost: what was placed before (in anchor space) cannot be carried over,
    /// and is to be placed again from what is seen (batch 1207 review). A let-go of the anchor with its points well within its
    /// reach (a teleport, a respawn, a jump of the playspace: nothing the sticks did took them out of reach), or another scale
    /// (VRChat's logged one, or the distances' while one drop lasts): no single rigid motion carries the old places over.
    pub registration: u32,
    /// How late VRChat's picture shows the sticks' motion (seconds, [`crate::vrchat_frames::input_age`]), as the overlay last
    /// said ([`Locomotion::set_display_lag`]); `None`: shown at once.
    display_lag: Option<f32>,
    /// The sticks' motion of the last turns (from, to, motion, a step turn), newest last: what VRChat may not show yet.
    held_back: std::collections::VecDeque<(f64, f64, M34, Held)>,
    /// SteamVR's motion smoothing draws the vsyncs between VRChat's frames ([`crate::vrchat_frames::Inputs::smoothed`]).
    smoothed: bool,
    /// How old VRChat's newest input is (seconds, [`crate::vrchat_frames::Inputs::newest`]): the stick turns the world once each of
    /// its frames, by the stick at that moment times its frame time, as VRChat does; `None`: turned continuously.
    vrchat_newest: Option<f32>,
    /// The last VRChat frame's input moment turned for, and the turning stick's last values (moment, value).
    framed_last: Option<f64>,
    stick_line: std::collections::VecDeque<(f64, f32)>,
    /// The walk's velocity across of the last turns (moment, metres a second in tracking space), framed like the turn stick.
    walk_line: std::collections::VecDeque<(f64, V3)>,
    /// The frames' turns told ahead of VRChat's read (from, read, its frame time, the speed taken), to correct once read.
    framed_guess: std::collections::VecDeque<(f64, f64, f32, f32)>,
    /// Anchor space to tracking space as VRChat's picture shows it now: [`Locomotion::to_tracking`] without the sticks' motion
    /// newer than [`Locomotion::display_lag`] (batch 1227, translate-turns). What is placed on the world is shown with this.
    pub display: M34,
}

impl Default for Locomotion {
    fn default() -> Self {
        Self { framed_guess: std::collections::VecDeque::new(), display_lag: None, vrchat_newest: None, framed_last: None, stick_line: std::collections::VecDeque::new(), walk_line: std::collections::VecDeque::new(), held_back: std::collections::VecDeque::new(), smoothed: false, display: IDENTITY, to_tracking: IDENTITY, tuning: Tuning::default(), osc: Osc::default(), player_height: None, gain: 1.0, turn_gain: 1.0, turned_by: 0.0, turn: TurnStick::default(), last: None, walked: 0.0, turned: 0.0, walked_by: [0.0; 3], total: [0.0; 2], cam: CameraFix::default(), anchor: AnchorFix::default(), world_speed: 1.0, walk_last: None, walk_held: None, walk_steady_since: None, said_last: None, said_level_since: None, walk_since: None, desktop: false, vrchat_scale: None, fused: crate::fuse::Fused::default(), pivot: crate::fuse::TurnPivot::with_prior(), scale_check: crate::fuse::ScaleCheck::default(), registration: 0 }
    }
}

/// The horizontal of a direction, unit (or none when it points straight up or down).
fn level(v: V3) -> Option<V3> {
    let h = [v[0], 0.0, v[2]];
    (geometry::norm(h) > 1e-3).then(|| normalized(h))
}

/// The turn stick at `at` from the readings `line` (oldest first): between the readings around it, else the nearest. VRChat
/// reads the same stick a little after our turn does; held from our reading before, a push's ramp turned a frame by the wrong
/// speed (3.7 mrad left for the whole turn at 200 degrees a second, simulated).
fn stick_at(line: &std::collections::VecDeque<(f64, f32)>, at: f64) -> f32 {
    let after = line.iter().position(|(t, _)| *t > at + 1e-6);
    match after {
        Some(0) => line.front().map_or(0.0, |(_, v)| *v),
        Some(i) => {
            let ((t0, v0), (t1, v1)) = (line[i - 1], line[i]);
            let k = if t1 - t0 > 1e-6 { ((at - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32 } else { 1.0 };
            v0 + (v1 - v0) * k
        }
        // Past the last reading (VRChat reads its stick a moment after the overlay's turn, at full rate): carried on along the
        // last two, a few milliseconds at most; a push that grows is not taken as it was a moment ago.
        None => match (line.len().checked_sub(2).map(|i| line[i]), line.back()) {
            (Some((t0, v0)), Some(&(t1, v1))) if t1 - t0 > 1e-4 && at > t1 => {
                let k = ((at - t1).min(AHEAD_S) / (t1 - t0)) as f32;
                (v1 + (v1 - v0) * k).clamp(-1.0, 1.0)
            }
            (_, last) => last.map_or(0.0, |(_, v)| *v),
        },
    }
}

/// The turning speed (radians a second, `speed` of a stick value) at `at` from the readings `line`: [`stick_at`]'s, but between
/// two readings the speeds are interpolated rather than the stick (in expectation right for a step between them, whatever the
/// speed curve: VRChat's turns nothing below half a push).
fn turn_rate_at(line: &std::collections::VecDeque<(f64, f32)>, at: f64, speed: impl Fn(f32) -> f32) -> f32 {
    match line.iter().position(|(t, _)| *t > at + 1e-6) {
        Some(i) if i > 0 => {
            let ((t0, v0), (t1, v1)) = (line[i - 1], line[i]);
            // A step (the stick still on both sides of the change: a thumb's flick, a harness): somewhere between the two
            // readings, so the speeds are interpolated. A ramp over several readings: the stick itself is.
            if !stepped_at(line, i) {
                return speed(stick_at(line, at));
            }
            let k = if t1 - t0 > 1e-6 { ((at - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32 } else { 1.0 };
            speed(v0) + (speed(v1) - speed(v0)) * k
        }
        _ => speed(stick_at(line, at)),
    }
}

/// Whether the stick stepped between readings `i - 1` and `i` (still on both sides of the change: a thumb's flick, a harness), not
/// ramped through several readings.
fn stepped_at(line: &std::collections::VecDeque<(f64, f32)>, i: usize) -> bool {
    let (Some((_, v0)), Some((_, v1))) = (i.checked_sub(1).and_then(|j| line.get(j)), line.get(i)) else { return false };
    let still = |a: Option<&(f64, f32)>, v: f32| a.is_none_or(|(_, w)| (w - v).abs() < 0.05);
    // The reading after the change must be there to tell (a ramp's next reading moves on).
    (v1 - v0).abs() >= 0.05 && still(i.checked_sub(2).and_then(|j| line.get(j)), *v0) && line.get(i + 1).is_some_and(|(_, w)| (w - v1).abs() < 0.05)
}

/// A let-go of N4N0's anchor this soon after the sticks last walked the player (seconds), and after this much walking since its
/// drop (metres a unit of the anchor's scale), is the walk's: what was placed is carried over ([`Locomotion::registration`]).
const WALKING_DROP_S: f64 = 0.5;
const WALKING_DROP_M: f32 = 0.3;

/// The longest frame time VRChat turns by (seconds): Unity's default `Time.maximumDeltaTime`, a third of a second. The sandbox's
/// VRChat held a frame six vsyncs (100 ms) and its next frame turned all of it; cut at 0.1 s, the estimate lost the rest for good
/// (round 4: 14.6 degrees after a 90 degree turn there and back, its frame records replayed).
const VRCHAT_LONGEST_FRAME_S: f64 = 1.0 / 3.0;

/// How far past the last reading [`stick_at`] and [`rate_at`] carry it on.
const AHEAD_S: f64 = 0.004;

/// The walk's velocity at `at` from the readings `line`, as [`stick_at`].
fn rate_at(line: &std::collections::VecDeque<(f64, V3)>, at: f64) -> V3 {
    match line.iter().position(|(t, _)| *t > at + 1e-6) {
        Some(0) => line.front().map_or([0.0; 3], |(_, v)| *v),
        Some(i) => {
            let ((t0, v0), (t1, v1)) = (line[i - 1], line[i]);
            let k = if t1 - t0 > 1e-6 { ((at - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32 } else { 1.0 };
            add(v0, scale(geometry::sub(v1, v0), k))
        }
        None => match (line.len().checked_sub(2).map(|i| line[i]), line.back()) {
            (Some((t0, v0)), Some(&(t1, v1))) if t1 - t0 > 1e-4 && at > t1 => {
                let k = ((at - t1).min(AHEAD_S) / (t1 - t0)) as f32;
                add(v1, scale(geometry::sub(v1, v0), k))
            }
            (_, last) => last.map_or([0.0; 3], |(_, v)| *v),
        },
    }
}

/// What a motion held back is ([`Locomotion::display`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// The overlay's own turn's motion, over its turn.
    Continuous,
    /// A step turn, shown once VRChat's input is past its middle.
    Step,
    /// One of VRChat's frames' (from the frame before it to its own input moment).
    Framed,
}

/// A turn of `radians` about the vertical through `at` (positive: what is ahead, -Z, goes to the left).
pub fn turn_about(at: V3, radians: f32) -> M34 {
    let r = geometry::rotation([0.0, 1.0, 0.0], radians, [0.0; 3]);
    let moved = geometry::rotate(&r, scale(at, -1.0));
    let mut m = r;
    for i in 0..3 {
        m[i][3] = moved[i] + at[i];
    }
    m
}

pub fn moved_by(d: V3) -> M34 {
    let mut m = IDENTITY;
    for i in 0..3 {
        m[i][3] = d[i];
    }
    m
}

/// The head at `t` from the turns' heads (newest last), between the two turns around it; the oldest or newest beyond them.
fn head_at(timeline: &std::collections::VecDeque<(f64, M34, M34)>, t: f64) -> Option<M34> {
    let i = timeline.partition_point(|(at, _, _)| *at <= t);
    if i == 0 {
        return timeline.front().map(|h| h.1);
    }
    if i >= timeline.len() {
        return timeline.back().map(|h| h.1);
    }
    let ((t0, a, _), (t1, b, _)) = (&timeline[i - 1], &timeline[i]);
    let f = if t1 > t0 { ((t - t0) / (t1 - t0)) as f32 } else { 0.0 };
    let mut m: M34 = std::array::from_fn(|r| std::array::from_fn(|c| a[r][c] + (b[r][c] - a[r][c]) * f));
    // Orthonormal again (the two are a turn apart: a degree or two).
    let x = normalized(axis(&m, 0));
    let y = normalized(geometry::sub(axis(&m, 1), scale(x, geometry::dot(x, axis(&m, 1)))));
    let z = geometry::cross(x, y);
    for r in 0..3 {
        m[r][0] = x[r];
        m[r][1] = y[r];
        m[r][2] = z[r];
    }
    Some(m)
}

/// The fastest the head turned (radians a second, over 30 ms) anywhere within `span` seconds either side of `t`: a reading's
/// moment is only known to the lead's jitter, so a look that starts or ends just after it is as much its head as the one before.
/// (Batch 1206 near sign, the live runs of 16:18 and 14:32: the turn back to the board after a look away, 90 degrees in 0.2 s,
/// let three readings of its first instant through the gate, measured over the 30 ms before their moment only; they read the
/// world 11 and 17.5 degrees off, were taken as the world moving by itself, and the next readings turned it back.)
fn fastest_turn(timeline: &std::collections::VecDeque<(f64, M34, M34)>, t: f64, span: f64) -> f32 {
    let mut most = 0.0f32;
    let mut s = t - span;
    while s <= t + span - 0.03 + 1e-9 {
        if let (Some(a), Some(b)) = (head_at(timeline, s), head_at(timeline, s + 0.03)) {
            most = most.max(turned_between(&a, &b) / 0.03);
        }
        s += 0.01;
    }
    most
}

/// The angle between two poses' turns (radians).
fn turned_between(a: &M34, b: &M34) -> f32 {
    let trace: f32 = (0..3).map(|i| geometry::dot(axis(a, i), axis(b, i))).sum();
    ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos()
}

/// Keeps the overlay's head and the world's motion of this turn ([`AnchorFix::timeline`]).
fn fix_timeline(fix: &mut AnchorFix, now: f64, head: M34, motion: M34) {
    fix.timeline.push_back((now, head, motion));
    while fix.timeline.front().is_some_and(|(t, _, _)| now - t > ANCHOR_TIMELINE_S) {
        fix.timeline.pop_front();
    }
}

/// Whether an avatar worn before is this one, as its anchor and VRChat say: the same receivers' spacing (to 1 %), and the same
/// eye height when both are known (to 2 %).
fn same_avatar(spacing: f32, eye: Option<f32>, now_spacing: f32, now_eye: Option<f32>) -> bool {
    (spacing - now_spacing).abs() <= 0.01 * now_spacing && match (eye, now_eye) {
        (Some(a), Some(b)) => (a - b).abs() <= 0.02 * b.abs().max(0.1),
        _ => true,
    }
}

impl Locomotion {
    /// World metres a tracking metre makes: an avatar taller than the person makes the world move faster under them. (Walking
    /// in the room cannot say it: VRChat sends no speed for it, measured in the sandbox 2026-11-30.)
    ///
    /// The eyes anchor's scale once its still moments taught it (it measures the avatar against the room itself); else VRChat's
    /// eye height against the Player Height (batch 1205: the owner's VRChat measures by arm span and keeps no Player Height, so
    /// the sticks walked at 1.0 whatever the avatar, and the anchor's gaps between drops went by as much off).
    pub fn world_scale(&self) -> f32 {
        // Batch 1206: VRChat's own figure, when its log said it (exact: the sandbox's anchor readings agreed to 0.3 %) and the
        // anchor's distances do not keep disagreeing with it; else the eyes anchor's distances alone ([`crate::fuse::RangeScale`]).
        if self.tuning.fused {
            if let Some(s) = self.logged_scale() {
                return s;
            }
            if let Some(k) = self.fused.range.k {
                return (1.0 / k).clamp(0.05, 20.0);
            }
        }
        if let (true, Some(k)) = (self.anchor.learnt, self.anchor.scale) {
            return (1.0 / k).clamp(0.05, 20.0);
        }
        match (self.osc.eye_height, self.player_height) {
            // VRChat fits the person's real height to the avatar's; eyes are about 93 % of a person's height.
            (Some(eye), Some(height)) if eye > 0.05 && height > 0.5 => (eye / (0.93 * height)).clamp(0.05, 20.0),
            _ => 1.0,
        }
    }

    /// One turn: how far the world moved through tracking space since the last, from the sticks and VRChat's speed.
    /// Returns the world's motion this turn (tracking space), identity when it did not move.
    pub fn step(&mut self, input: &Input) -> M34 {
        self.step_inner(input, false)
    }

    /// The dropped player can move without stick input (a ride), or stand
    /// still with a full push (a wall). Use reported signed avatar velocity.
    /// The heading is an estimate until corrected by an anchor or the card.
    pub fn player_step(&mut self, input: &Input) -> M34 {
        self.step_inner(input, true)
    }

    fn step_inner(&mut self, input: &Input, player: bool) -> M34 {
        let seconds = self.last.map_or(0.0, |t| (input.now - t).clamp(0.0, 0.1)) as f32;
        self.last = Some(input.now);
        if seconds == 0.0 || (input.menu_up && !player) {
            // A menu up: VRChat does not walk (the sticks scroll its lists); a turn step must not count on release.
            self.turn = TurnStick::default();
            self.update_display(input.now);
            return IDENTITY;
        }
        let head = origin(&input.head);
        let mut motion = IDENTITY;
        // Batch 1227: VRChat's frames known, the sticks move its world once a frame of its (at `tau`, by the stick then times
        // the time since its last frame): `tick` is a new frame of VRChat's since the last turn.
        let framed = self.vrchat_newest.is_some();
        let tick = match self.vrchat_newest {
            Some(age) => {
                let tau = input.now - f64::from(age);
                match self.framed_last {
                    Some(last) if tau > last + 5e-4 => {
                        self.framed_last = Some(tau);
                        Some((tau, (tau - last).min(VRCHAT_LONGEST_FRAME_S) as f32, last))
                    }
                    Some(_) => None,
                    None => {
                        self.framed_last = Some(tau);
                        None
                    }
                }
            }
            None => {
                self.framed_last = None;
                None
            }
        };
        // What something else set since the last turn (VRChat's camera, a look's correction): the fused estimate follows it.
        if self.tuning.fused {
            self.fused.follow_outside(&self.to_tracking);
        }
        // Walking: where the head faces, as VRChat walks.
        let push = (input.walk[0] * input.walk[0] + input.walk[1] * input.walk[1]).sqrt();
        let (forward, right) = (level(scale(axis(&input.head, 2), -1.0)), level(axis(&input.head, 0)));
        let fresh = self.osc.velocity.filter(|(_, at)| input.now - at < SPEED_FRESH_S).map(|(v, _)| v);
        let mut step = [0.0f32; 3];
        let pushed = push > STICK_REST;
        if pushed {
            self.walk_last = Some((input.walk, input.now));
            self.walk_since.get_or_insert(input.now);
        } else {
            self.walk_since = None;
        }
        // Standing still, VRChat said 0 and has said nothing since; its first speed comes about a tenth of a second
        // after the push. Until then (a little longer at most) the player is taken as not yet moving: VRChat's default
        // speed in that gap overestimated a 1.1 m walk by 0.3-0.4 m in the sandbox.
        let fresh = match fresh {
            None if self.osc.speaks && self.walk_since.is_some_and(|t| input.now - t < 0.3) => Some([0.0; 3]),
            other => other,
        };
        // Pushed, or let go a moment ago while VRChat still says the player moves.
        let stick = if pushed { Some(input.walk) } else { self.walk_last.filter(|(_, at)| input.now - at < self.tuning.coast_s && fresh.is_some()).map(|(s, _)| s) };
        // Change-only OSC has no heartbeat. Bound coasting on lost updates
        // to the maximum optical observation age, independently on each axis.
        let reported = self.osc.velocity.map(|(mut v, _)| {
            let start = input.now - f64::from(seconds);
            for (i, speed) in v.iter_mut().enumerate() {
                let Some(at) = self.osc.velocity_at[i] else { *speed = 0.; continue };
                let integrate = |value: f32, from: f64, until: f64| {
                    let dt = until.min(from + 0.25) - start.max(from);
                    if value.is_finite() && dt > 0. { value * dt as f32 } else { 0. }
                };
                let before = self.osc.previous_velocity[i].map_or(0., |(value, time)| integrate(value, time, at.min(input.now)));
                *speed = (before + integrate(*speed, at, input.now)) / seconds;
            }
            v
        });
        if player {
            if let (Some(v), Some(f), Some(r), true) = (reported, forward, right, self.tuning.walk) {
                let up = [0., 1., 0.];
                let right = level(geometry::cross(f, up)).unwrap_or(r);
                step = scale(add(scale(right, v[0]), scale(f, v[2])), seconds / self.world_scale());
            }
        } else if self.tuning.stick_speeds {
            // VRChat walks at its speed for the push at once and stops as the stick is let go (VRChat's camera in the sandbox,
            // 2026-11-30: full speed within a frame, still within a frame of the release), while its Velocity parameters ramp
            // up and down over 0.4 s: integrated, they walked 14 % too far and kept walking after each stop. They teach the
            // world's speed (their steady value against the push's) and say when a wall stops the player.
            if let (true, true, Some(f), Some(r)) = (pushed, self.tuning.walk, forward, right) {
                let model = stick_velocity(input.walk);
                let model_speed = model[0].hypot(model[1]);
                let said = self.osc.velocity.filter(|_| self.osc.speaks).map(|(v, _)| v[0].hypot(v[2]));
                let held = self.walk_since.map_or(0.0, |t| input.now - t);
                let steady = self.walk_held.is_some_and(|w| (w[0] - input.walk[0]).abs() < 0.05 && (w[1] - input.walk[1]).abs() < 0.05);
                if !steady {
                    self.walk_held = Some(input.walk);
                    self.walk_steady_since = Some(input.now);
                }
                let steady_for = self.walk_steady_since.map_or(0.0, |t| input.now - t);
                let mut speed = model_speed * self.world_speed;
                // VRChat's speed holding still (within 2 % for a fifth of a second): it caught up with the push.
                let level = said.is_some_and(|v| self.said_last.is_some_and(|l| (v - l).abs() <= 0.02 * l.max(0.1)));
                if !level {
                    self.said_level_since = None;
                } else if self.said_level_since.is_none() {
                    self.said_level_since = Some(input.now);
                }
                self.said_last = said;
                if let (Some(said), true) = (said, steady_for > WALK_SETTLED_S && held > WALK_SETTLED_S && model_speed > 0.5) {
                    if said < 0.5 * speed {
                        // A wall, or the world slowing the player: as VRChat says.
                        speed = said;
                    } else if said < 2.5 * speed && self.said_level_since.is_some_and(|t| input.now - t >= 0.2) {
                        // VRChat's steady speed for this push: the world's own walking speed (slowly: a wall slows the player too).
                        self.world_speed = (0.9 * self.world_speed + 0.1 * said / model_speed).clamp(0.25, 4.0);
                    }
                }
                let dir = normalized(add(scale(r, model[0]), scale(f, model[1])));
                step = scale(dir, speed / self.world_scale() * self.gain * seconds);
            } else {
                self.walk_held = None;
            }
        } else if let (Some(stick), Some(f), Some(r), true) = (stick, forward, right, self.tuning.walk) {
            let dir = normalized(add(scale(r, stick[0]), scale(f, stick[1])));
            let speed = match fresh {
                Some(v) => (v[0] * v[0] + v[2] * v[2]).sqrt() / self.world_scale(),
                // No OSC: VRChat's default speeds for this push (forward runs, sideways strafes).
                None => {
                    let along = (stick[1].abs() * DEFAULT_RUN).max(stick[0].abs() * DEFAULT_STRAFE);
                    along.min(DEFAULT_RUN) / self.world_scale()
                }
            };
            step = scale(dir, speed * self.gain * seconds);
        }
        // Framed (above): the walk across as VRChat steps it, at its frame's moment, by the speed of then (its first frame of a
        // push walks the whole frame; its release's, nothing). Continuous, half-rate and slower VRChats were left a frame's
        // walk apart from the sign while walking past it (simulated: 6 to 33 mrad at 28 to 58 ms).
        let mut walked_at = None;
        let (walked_from, framed_from) = tick.map_or((0.0, 0.0), |(_, _, last)| (last, last));
        if framed && !player {
            let rate = if seconds > 1e-6 { [step[0] / seconds, 0.0, step[2] / seconds] } else { [0.0; 3] };
            self.walk_line.push_back((input.now, rate));
            while self.walk_line.len() > 2 && self.walk_line.front().is_some_and(|(t, _)| input.now - t > 0.3) {
                self.walk_line.pop_front();
            }
            let across = tick.map_or([0.0; 3], |(tau, dt, _)| {
                walked_at = Some(tau);
                scale(rate_at(&self.walk_line, tau), dt)
            });
            step[0] = across[0];
            step[2] = across[2];
        }
        // Up and down: VRChat's own vertical speed (stairs, jumps, falls), whatever the stick does; but standing on the
        // ground with the stick at rest a little of it is no motion (it crept the world down while standing). With N4N0's anchor
        // the speed only carries the moments between two drops: the last one VRChat said, however old (it sends a value when it
        // changes: a lift or a long fall at a steady speed says it once; round 7, a lift lost 13 cm at each drop).
        let vertical = if player { reported } else { match fresh {
            None if self.tuning.anchor_body_frame && self.anchor.heard && self.osc.speaks => self.osc.velocity.map(|(v, _)| [0.0, v[1], 0.0]),
            other => other,
        }};
        if let Some(v) = vertical.filter(|_| self.tuning.vertical) {
            let standing = !pushed && stick.is_none() && self.osc.grounded == Some(true) && v[1].abs() < self.tuning.grounded_still;
            if !standing {
                step[1] = v[1] / self.world_scale() * seconds;
            }
        }
        // What of it the sticks did (VRChat shows it a frame late): the walk across, not VRChat's own vertical speed, nor a
        // dropped player's reported speed.
        let mut held = if player || framed { IDENTITY } else { moved_by([-step[0], 0.0, -step[2]]) };
        if let (Some(tau), false) = (walked_at, step[0] == 0.0 && step[2] == 0.0) {
            // At VRChat's own moment: shown whole once its picture of that moment is.
            self.held_back.push_back((walked_from, tau, moved_by([-step[0], 0.0, -step[2]]), Held::Framed));
        }
        if geometry::norm(step) > 0.0 {
            // The player moved by `step` through the world: the world moves the other way through tracking space.
            motion = moved_by(scale(step, -1.0));
            if step[0].hypot(step[2]) > 0.0 {
                self.anchor.walked_at = Some(input.now);
            }
            self.walked += geometry::norm([step[0], 0.0, step[2]]);
            self.total[0] += geometry::norm([step[0], 0.0, step[2]]);
            self.walked_by = add(self.walked_by, step);
        }
        // Turning: the stick's push at VRChat's usual speed. VRChat's `AngularY` was tried and is no turning speed: for a
        // 31 degree turn in 0.3 s it said 600 to 1000 in steps of 200 (the sandbox, 2026-11-13).
        let angular = self.osc.angular.is_some_and(|(v, at)| input.now - at <= 0.25 && v.abs() > 0.01);
        if player && (input.turn.abs() < TURN_REST || input.menu_up) {
            self.turn = TurnStick::default();
        }
        let turning_allowed = self.tuning.turn && (!player || angular && !input.menu_up);
        let per_s = self.tuning.turns_per_s * if input.turn_in_steps { 1.0 } else { self.turn_gain };
        self.stick_line.push_back((input.now, input.turn));
        while self.stick_line.len() > 2 && self.stick_line.front().is_some_and(|(t, _)| input.now - t > 0.3) {
            self.stick_line.pop_front();
        }
        // Batch 1227: with VRChat's frames known, the world turns as VRChat turns it: once a frame of its, by the stick as it read it
        // then, times that frame's time (a push's first frame counts all of it; its release's, none). Turned continuously, the
        // estimate was off by up to a frame's turn after each push (5.6 degrees at 200 degrees a second and 28 ms frames).
        let mut framed_at = None;
        let (from, full) = (self.tuning.turn_full_from, self.tuning.turn_step);
        let speed = |v: f32| TurnStick::default().step_by(v, 1.0, false, per_s, full, from);
        // A frame's turn told before VRChat read its stick (its read a few milliseconds after our turn, at full rate) took the stick
        // carried on from our last readings; read since, it is turned by what the stick was then (round 4: a push or a release
        // between our turn and VRChat's read was a frame's turn off for good).
        let mut corrected: Vec<(f64, f64, f32)> = Vec::new();
        // Told once two readings followed VRChat's read (whether it was a step needs the second).
        while let Some(&(from_g, tau_g, dt_g, rate_g)) = self.framed_guess.front() {
            if self.stick_line.iter().filter(|(t, _)| *t > tau_g + 1e-6).count() < 2 {
                break;
            }
            self.framed_guess.pop_front();
            // Only across a step: a ramp's frames were told by the stick carried along it, which a ramp beginning between two
            // readings bends no better (the simulation's 120 Hz regime: 0.3 degrees left for good).
            let stepped = self.stick_line.iter().position(|(t, _)| *t > tau_g + 1e-6).is_some_and(|i| stepped_at(&self.stick_line, i));
            if turning_allowed && framed && !input.turn_in_steps && stepped {
                let fix = (turn_rate_at(&self.stick_line, tau_g, speed) - rate_g) * dt_g;
                if fix != 0.0 {
                    corrected.push((from_g, tau_g, fix));
                }
            }
        }
        if !framed || input.turn_in_steps {
            self.framed_guess.clear();
        }
        let turned = match (turning_allowed, framed, tick) {
            (false, ..) => 0.0,
            (true, true, Some((tau, dt, _))) => {
                framed_at = Some(tau);
                if input.turn_in_steps {
                    self.turn.step_by(stick_at(&self.stick_line, tau), dt, true, per_s, self.tuning.turn_step, self.tuning.turn_full_from)
                } else {
                    // The turning speed between our readings, not the stick: a push is a step somewhere between two readings, and
                    // the stick halfway (0.5) is no turn at all (VRChat's dead half): the stick interpolated lost a whole frame's
                    // turn at each push's start and end (round 4, the sandbox's frame records replayed: 2.8 degrees a push at 72 Hz).
                    let rate = turn_rate_at(&self.stick_line, tau, speed);
                    if tau > input.now - 1e-6 {
                        self.framed_guess.push_back((framed_from, tau, dt, rate));
                        while self.framed_guess.len() > 8 {
                            self.framed_guess.pop_front();
                        }
                    }
                    rate * dt
                }
            }
            (true, true, None) => 0.0,
            (true, false, _) => self.turn.step_by(input.turn, seconds, input.turn_in_steps, per_s, self.tuning.turn_step, self.tuning.turn_full_from),
        };
        if !input.turn_in_steps {
            self.turned_by += turned;
        }
        if turned != 0.0 {
            // About VRChat's centre once the eyes anchor taught it (batch 1206: 13 cm behind the eyes in the sandbox), else its prior
            // (batch 1227); a desktop's view turns about itself.
            let centre = if self.tuning.fused && !self.desktop { self.pivot.centre(&input.head) } else { head };
            let turn = turn_about(centre, turned);
            motion = compose(&turn, &motion);
            match framed_at {
                // At VRChat's own moment: shown whole once its picture of that moment is.
                // (A step turn is instant even smoothed: VRChat's picture jumps.)
                Some(tau) => self.held_back.push_back((if input.turn_in_steps { tau } else { framed_from }, tau, turn, Held::Framed)),
                None => held = compose(&turn, &held),
            }
            self.turned += turned.abs();
            self.total[1] += turned.abs();
        }
        for (from_g, tau_g, fix) in corrected {
            let centre = if self.tuning.fused && !self.desktop { self.pivot.centre(&input.head) } else { head };
            let turn = turn_about(centre, fix);
            motion = compose(&turn, &motion);
            self.held_back.push_back((from_g, tau_g, turn, Held::Framed));
            self.turned_by += fix;
            self.turned += fix.abs();
            self.total[1] += fix.abs();
        }
        self.to_tracking = compose(&motion, &self.to_tracking);
        if held != IDENTITY {
            let kind = if input.turn_in_steps && turned != 0.0 && framed_at.is_none() { Held::Step } else { Held::Continuous };
            self.held_back.push_back((input.now - f64::from(seconds), input.now, held, kind));
        }
        self.cam.since = compose(&motion, &self.cam.since);
        self.anchor.since = compose(&motion, &self.anchor.since);
        // (Not on a desktop's replay: its keys were sent by a harness whose times are not VRChat's frames.)
        // The turns newer than a reading.
        let fix = &mut self.anchor;
        fix.heads.push_back((input.head, motion));
        while fix.heads.len() > ANCHOR_LAG + 1 {
            fix.heads.pop_front();
        }
        fix.recent = IDENTITY;
        if self.tuning.anchor_body_frame && !self.desktop {
            for (_, m) in fix.heads.iter().rev().take(ANCHOR_LAG) {
                fix.recent = compose(&fix.recent, m);
            }
        }
        if input.turn.abs() > TURN_REST {
            self.anchor.turn_at = Some(input.now);
        }
        // The eyes anchor's readings are read with the head of their own moment ([`LEAD_FROM`]).
        let timed = self.tuning.anchor_body_frame && !self.desktop && self.anchor.frame == AnchorFrame::Eyes;
        fix_timeline(&mut self.anchor, input.now, input.head, motion);
        if self.tuning.fused {
            self.fused.turn(input.now, &motion, head, ANCHOR_TIMELINE_S);
        }
        let fused = timed && self.tuning.fused;
        // Readings count once the drop has frozen in VRChat (its animator sees the parameter a frame or two later).
        let settled = self.anchor.held_since.is_some_and(|t| input.now - t >= ANCHOR_SETTLE_S);
        if timed {
            if self.tuning.anchor && settled && std::mem::take(&mut self.anchor.fresh) {
                let fix = &mut self.anchor;
                let values = std::array::from_fn(|i| fix.values[i].unwrap_or(0.0));
                // Values said before the hold are the anchor following the head (VRChat sends a value only when it changes): they
                // say where it froze, a moment after the hold, as long as nothing moved the player since; else VRChat's next
                // values are (batch 1205: taken as of when they were said, or as of now, each drop anew while walking put the
                // distance walked meanwhile into the world: half a metre a second off where the sticks alone were 1 cm).
                let held = fix.held_since.unwrap_or(input.now);
                let before_hold = fix.read_at < held;
                let moved_since = fix.timeline.iter().any(|(t, _, m)| *t >= held - 0.05 && *m != IDENTITY);
                if !(before_hold && moved_since) {
                    let at = if before_hold { held + ANCHOR_FREEZE_S } else { fix.read_at };
                    fix.waiting.push_back((values, at));
                    while fix.waiting.len() > 64 {
                        fix.waiting.pop_front();
                    }
                }
            }
            if fused {
                self.solve_fused(input.now, pushed || input.turn.abs() > TURN_REST);
            } else {
                self.solve_waiting(input.now, pushed || input.turn.abs() > TURN_REST);
            }
            self.score_lead(input.now);
        } else if self.tuning.anchor && settled && std::mem::take(&mut self.anchor.fresh) {
            // Walking with the stick a moment already (VRChat's first step and the reading's age behind it).
            let walking = (pushed && self.tuning.walk && self.walk_since.is_some_and(|t| input.now - t >= ANCHOR_WALK_AFTER_S)).then(|| (input.walk, forward, right));
            // The head as it was when VRChat made the reading (the pose closest to its age).
            let head = if self.tuning.anchor_body_frame && !self.desktop { self.anchor.heads.iter().rev().nth(ANCHOR_LAG).map_or(input.head, |h| h.0) } else { input.head };
            let all = std::array::from_fn(|i| self.anchor.values[i].unwrap_or(0.0));
            self.solve_anchor(all, &head, pushed || input.turn.abs() > TURN_REST, input.now, walking, false, true);
        }
        if fused {
            // Shown: the fused estimate, what is left of its corrections eased in (quickly while the world moves or the head
            // turns, when a correction is not seen).
            let turning = head_at(&self.anchor.timeline, input.now - 0.03).map_or(0.0, |before| turned_between(&before, &input.head) / 0.03);
            // Batch 1227: at a bounded speed at the eye, faster while the head or the world turns (where it is not told apart).
            let rate = turning + heading(&motion).abs() / seconds.max(1e-3);
            self.to_tracking = self.fused.show_gliding(head, seconds, rate);
        } else if self.tuning.fused {
            self.fused.follow_outside(&self.to_tracking);
        }
        self.cam.head = Some(head);
        if motion != IDENTITY && self.cam.moving_since.is_none() {
            self.cam.moving_since = Some(input.now);
        }
        // The sticks moved the world a while and the camera said nothing of it: it does not follow the room.
        if let (Some(_), Some(from)) = (self.cam.last, self.cam.moving_since) {
            let (moved, turned) = (geometry::norm(origin(&self.cam.since)), heading(&self.cam.since).abs());
            if input.now - from > CAMERA_SILENT_S && (moved > CAMERA_SILENT_M || turned > CAMERA_SILENT_RAD) {
                self.cam.last = None;
            }
        }
        if input.grip {
            self.cam.grip_at = Some(input.now);
        }
        self.update_display(input.now);
        motion
    }

    /// How late VRChat's picture shows the sticks' motion now (seconds; `None`: at once), from the compositor's frames
    /// ([`crate::vrchat_frames::input_age`]). Said before each [`Locomotion::step`].
    pub fn set_display_lag(&mut self, lag: Option<f32>) {
        self.display_lag = lag.filter(|l| l.is_finite()).map(|l| l.clamp(0.0, crate::vrchat_frames::MOST_AGE_S));
    }

    /// VRChat's inputs as the compositor's frames say them now ([`crate::vrchat_frames::inputs`]): the display lag, and the stick
    /// turned once a VRChat frame. Said before each [`Locomotion::step`]; `None` when SteamVR says nothing of them.
    pub fn set_vrchat_inputs(&mut self, inputs: Option<crate::vrchat_frames::Inputs>) {
        self.set_display_lag(inputs.map(|i| i.shown_next));
        self.smoothed = inputs.is_some_and(|i| i.smoothed);
        self.vrchat_newest = inputs.map(|i| i.newest).filter(|a| a.is_finite());
    }

    /// The display lag in use.
    pub fn display_lag(&self) -> Option<f32> {
        self.display_lag
    }

    /// [`Locomotion::display`]: the sticks' motion newer than VRChat's input of the picture shown next taken back off the
    /// estimate. A smooth turn's turn straddling that moment is taken back in part; a step turn shows whole once VRChat read it.
    fn update_display(&mut self, now: f64) {
        let keep = f64::from(crate::vrchat_frames::MOST_AGE_S) + 0.05;
        while self.held_back.front().is_some_and(|(_, to, _, _)| now - to > keep) {
            self.held_back.pop_front();
        }
        let Some(lag) = self.display_lag.filter(|l| *l > 0.0) else {
            self.display = self.to_tracking;
            return;
        };
        let cut = now - f64::from(lag);
        // Newest first: what is not shown yet, composed on the left (to_tracking = m_n .. m_1 T0).
        let mut pending = IDENTITY;
        // (Not in time order: a framed turn is at VRChat's moment, the walk at the overlay's. A few dozen at most.)
        for (from, to, m, kind) in self.held_back.iter().rev() {
            if *to <= cut + 1e-4 {
                continue;
            }
            let instant = match kind {
                // A step turn happened somewhere in its turn: VRChat shows it once its input is past the turn's middle.
                Held::Step => {
                    if 0.5 * (from + to) > cut + 1e-4 {
                        pending = compose(&pending, m);
                    }
                    continue;
                }
                // A frame's motion shows whole once VRChat's picture of that frame is up; smoothed, it is shown on its way there.
                // (Stamped at VRChat's moment, and the cut is that moment from another sum: a tenth of a millisecond is the same.)
                Held::Framed => !self.smoothed,
                Held::Continuous => false,
            };
            let part = if instant || *from >= cut || to - from <= 1e-9 {
                *m
            } else {
                crate::fuse::between(&IDENTITY, m, ((to - cut) / (to - from)) as f32)
            };
            pending = compose(&pending, &part);
        }
        let mut display = if pending == IDENTITY { self.to_tracking } else { compose(&geometry::inverse(&pending), &self.to_tracking) };
        // Smoothed and past VRChat's newest frame: SteamVR carries its picture on along that frame's motion; so does this.
        if let (true, Some(newest)) = (self.smoothed, self.framed_last) {
            if cut > newest + 1e-4 {
                let mut last = IDENTITY;
                let mut span = 0.0;
                for (from, to, m, kind) in self.held_back.iter().rev() {
                    if *kind == Held::Framed && (to - newest).abs() < 1e-6 && to - from > 1e-6 {
                        last = compose(&last, m);
                        span = to - from;
                    }
                }
                if span > 0.0 && last != IDENTITY {
                    let f = ((cut - newest) / span).min(1.5) as f32;
                    display = compose(&crate::fuse::between(&IDENTITY, &last, f), &display);
                }
            }
        }
        self.display = display;
    }

    /// A pose in anchor space, in tracking space as VRChat's picture shows the world now ([`Locomotion::display`]).
    pub fn shown(&self, anchored: &M34) -> M34 {
        compose(&self.display, anchored)
    }

    /// A pose in tracking space as VRChat's picture shows it now, in anchor space (a look at the eyes' pictures is of that world).
    pub fn anchor_shown(&self, tracking: &M34) -> M34 {
        compose(&geometry::inverse(&self.display), tracking)
    }

    /// What this estimate learnt that is the avatar's or the headset's, to keep ([`crate::learnt`]).
    pub fn learnt(&self) -> crate::learnt::Learnt {
        let pivot = self.pivot.learnt();
        crate::learnt::Learnt {
            pivot: pivot.map(|p| p.0),
            pivot_pairs: pivot.map_or(0, |p| p.1),
            turn_gain: (self.turn_gain != 1.0).then_some(self.turn_gain),
            lead_s: (self.anchor.lead_turned >= LEAD_TURNED_RAD || self.anchor.lead_kept).then_some(self.anchor.lead),
            prior: None,
        }
    }

    /// What was learnt before for this avatar and headset, taken up again (a new estimate, or another avatar worn).
    pub fn adopt(&mut self, kept: &crate::learnt::Learnt) {
        if let Some(c) = kept.pivot {
            if self.pivot.offset.is_none() {
                self.pivot.restore(c, kept.pivot_pairs);
            }
        } else if let Some(p) = kept.prior.filter(|p| p.iter().all(|v| v.is_finite())) {
            // A new avatar: the person's other avatars' centre until this one teaches its own (a prior is left out of the pairs).
            self.pivot.prior = Some(p);
        }
        if let Some(g) = kept.turn_gain {
            self.turn_gain = g.clamp(0.5, 2.0);
        }
        if let Some(l) = kept.lead_s.filter(|l| l.is_finite()) {
            if !(self.anchor.lead_turned >= LEAD_TURNED_RAD) {
                self.anchor.lead = l.clamp(LEAD_FROM, LEAD_FROM + LEAD_STEP * (LEADS - 1) as f32);
                self.anchor.lead_kept = true;
            }
        }
    }

    /// VRChat's logged tracking scale, unless the eyes anchor's distances keep disagreeing with it ([`crate::fuse::ScaleCheck`]).
    pub fn logged_scale(&self) -> Option<f32> {
        self.vrchat_scale.filter(|_| !self.scale_check.doubted)
    }

    /// [`Tuning::fused`]: the eyes anchor's readings whose head has come, each placed in the room with the head of its moment
    /// (`read_at + lead`) and the scale, and given to the filter ([`crate::fuse`]) with its noise: how fast the head turned and
    /// moved then times how unsure that moment is, and its distance from A times how unsure the scale is.
    fn solve_fused(&mut self, now: f64, sticks_now: bool) {
        let still = self.osc.grounded != Some(false) && self.osc.velocity.is_none_or(|(v, _)| geometry::norm(v) < 0.05);
        // Room metres a world metre: VRChat's own (its log), else the distances' ([`crate::fuse::RangeScale`]), else an avatar's
        // known one, VRChat's eye height against the Player Height, or 1.
        let prior = (self.osc.eye_height.is_some() && self.player_height.is_some()).then(|| 1.0 / self.world_scale());
        let (k, sure) = match (self.logged_scale(), self.fused.range.k) {
            (Some(s), _) => (1.0 / s, 0.003),
            (None, Some(k)) => (k, 0.02),
            (None, None) => (self.anchor.scale.or(prior).unwrap_or(1.0), 0.1),
        };
        // How unsure a reading's moment is: the lead, once learnt, to about its jitter (the sandbox: p10 to p90 of VRChat's
        // delay 25 to 44 ms).
        // (Batch 1206 review: 10 ms made a headset whose lead is 50 ms from the learnt one a world moving by itself at each
        // look; the sandbox's own jitter is p10 to p90 25 to 44 ms.)
        let sigma_t: f32 = if self.anchor.lead_turned >= LEAD_TURNED_RAD || self.anchor.lead_kept { 0.025 } else { 0.040 };
        // A reading waits until the head of two of those after its moment has come (`fastest_turn`): 50 to 80 ms more, under
        // the corrections' own easing.
        let span = 2.0 * sigma_t as f64;
        while let Some(&(values, at)) = self.anchor.waiting.front() {
            let lead = self.anchor.lead as f64;
            if at + lead + span > now && now - at < ANCHOR_TIMELINE_S - 0.05 {
                break;
            }
            self.anchor.waiting.pop_front();
            let fix = &mut self.anchor;
            let t = at + lead;
            let Some(head) = head_at(&fix.timeline, t) else { continue };
            let known = fix.timeline.front().is_some_and(|(first, _, _)| *first <= t - 0.03);
            if !known {
                continue;
            }
            // A reading whose moment fell in an overlay stall (a menu, his overlay-stalls.log: 150 to 540 ms) would get a head
            // interpolated across it: left out (batch 1206 review).
            let i = fix.timeline.partition_point(|(tt, _, _)| *tt <= t);
            let before_near = i > 0 && t - fix.timeline[i - 1].0 <= READING_GAP_S;
            let after_near = i == fix.timeline.len() || fix.timeline[i].0 - t <= READING_GAP_S;
            if !(before_near && after_near) {
                continue;
            }
            let mut quiet = !sticks_now;
            for (tt, _, m) in fix.timeline.iter() {
                if *tt >= at - 0.15 && *m != IDENTITY {
                    quiet = false;
                }
            }
            // The anchor still at the head while the sticks move: said before VRChat's frame froze it (see `solve_waiting`).
            let following = values[0] >= ANCHOR_AT_HEAD && fix.timeline.iter().any(|(tt, _, m)| *tt >= at - 0.05 && *tt <= at + 0.02 && *m != IDENTITY);
            if following {
                continue;
            }
            let settled_long = fix.held_since.is_some_and(|h| at - h >= SCALE_SETTLE_S);
            let before = head_at(&fix.timeline, t - 0.03).unwrap_or(head);
            let turning = turned_between(&before, &head) / 0.03;
            let speed = geometry::norm(geometry::sub(origin(&head), origin(&before))) / 0.03;
            if let Some(s) = anchor_spacing(values) {
                fix.spacing = Some(s);
            }
            let spacing = fix.spacing.unwrap_or(ANCHOR_SPACING);
            let read = |p: usize| -> Option<V3> { trilaterate(std::array::from_fn(|i| values[4 * p + i]), spacing) };
            let (Some(a), Some(b)) = (read(0), read(1)) else { continue };
            // Unity's axes to SteamVR's (Z back).
            let (a, b) = ([a[0], a[1], -a[2]], [b[0], b[1], -b[2]]);
            // The receivers sit before the headset's origin (the sandbox's fit of all head moves: 2.8 cm; unapplied, the placed
            // point was off by up to 5.6 cm as the head turned: batch 1206 review).
            let eyes = geometry::apply(&head, [0.0, 0.0, -RECEIVERS_AHEAD_M]);
            let pa = geometry::add(eyes, scale(geometry::rotate(&head, a), k));
            let pb = geometry::add(eyes, scale(geometry::rotate(&head, b), k));
            let drop = fix.drop;
            if quiet && still && settled_long {
                fix.lead_queue.push_back((at, normalized(geometry::sub(b, a)), drop));
                while fix.lead_queue.len() > 256 {
                    fix.lead_queue.pop_front();
                }
            }
            if quiet && still && settled_long && turning < SCALE_TURN_MAX {
                self.fused.range.add(t, drop, eyes, geometry::norm(a), geometry::norm(b), pa, pb);
                // Each new solve checks VRChat's figure (batch 1206: logged, not trusted blindly).
                if self.fused.range.solves != self.scale_check.seen {
                    self.scale_check.seen = self.fused.range.solves;
                    if let (Some(v), Some(kr), Some(last)) = (self.vrchat_scale, self.fused.range.k, self.fused.range.last) {
                        self.scale_check.check(v, kr, last.2, self.fused.range.added_total);
                    }
                }
            }
            // The stick turning the world and nothing else (no walk, no speed of VRChat's, the head nearly still): VRChat's turning
            // centre. (Batch 1207 review: a strafe with the turn, both sticks at once, taught 31.6 cm for a true 13.)
            let world_turning = fix.timeline.iter().any(|(tt, _, m)| *tt >= t - 0.15 && *tt <= t + 0.15 && heading(m).abs() > 1e-5);
            if world_turning && turning < 0.8 && speed < 0.2 {
                let walked_at = if still { fix.walked_at } else { Some(t) };
                self.pivot.add(t, drop, &head, pa, pb, walked_at);
            }
            // Timing error turns into angle error even at sustained high speed. Include the whole lead window
            // so that a reading just before a swing also receives the lower gain.
            let swing = fastest_turn(&fix.timeline, t, span);
            let world_rate = fix.timeline.iter().filter(|(tt, _, _)| *tt >= t - span && *tt <= t + span).map(|(_, _, m)| heading(m).abs()).sum::<f32>() / (2.0 * span) as f32;
            let rate = turning.max(swing) + world_rate;
            let far = k * geometry::norm(a);
            // Readings while the sticks move the world are trusted as at rest: a new drop is often taken while walking, and a
            // reference that unsure leaves nothing to correct with later (batch 1206: weighing them by the sticks' speed left the
            // sandbox's walks as off as the sticks alone, 337 mm against 56 mm).
            // The distances' scale changed while one drop lasts (no logged one): the places read before were read with another.
            if self.fused.reference.is_some_and(|(_, d, k0)| d == drop && (k - k0).abs() > REGISTRATION_SCALE * k0) {
                self.registration += 1;
            }
            let r_yaw = 0.003f32.powi(2) + (rate * sigma_t).powi(2);
            let r_pos = 0.002f32.powi(2) + (speed * sigma_t).powi(2) + (rate * sigma_t * far).powi(2) + (sure * far).powi(2);
            self.anchor.scale = Some(k);
            self.anchor.learnt = self.vrchat_scale.is_some() || self.fused.range.k.is_some();
            // A 40 mrad timing uncertainty halves the maximum gain; at 100 mrad a single reading
            // can remove at most 14% of the residual, even after a long measurement gap.
            let max_gain = 1.0 / (1.0 + (rate * sigma_t / 0.040).powi(2));
            if self.fused.reading(t, drop, k, pa, pb, [r_yaw, r_pos], max_gain).is_some() {
                self.anchor.used += 1;
            }
        }
    }

    /// The eyes anchor's readings whose head has come ([`LEAD_FROM`]), solved in order with it: the head of `read_at + lead`, and
    /// as the world's motion after it, the turns since the value came (round 7's rule: a reading is VRChat's world a turn before).
    fn solve_waiting(&mut self, now: f64, sticks_now: bool) {
        let still = self.osc.grounded != Some(false) && self.osc.velocity.is_none_or(|(v, _)| geometry::norm(v) < 0.05);
        while let Some(&(values, at)) = self.anchor.waiting.front() {
            let lead = self.anchor.lead as f64;
            // (A reading whose head would be older than the turns kept is read with the oldest.)
            if at + lead > now && now - at < ANCHOR_TIMELINE_S - 0.05 {
                break;
            }
            self.anchor.waiting.pop_front();
            let fix = &mut self.anchor;
            let Some(head) = head_at(&fix.timeline, at + lead) else { continue };
            let mut recent = IDENTITY;
            let mut quiet = !sticks_now;
            for (t, _, m) in fix.timeline.iter() {
                if *t >= at {
                    recent = compose(m, &recent);
                }
                // The sticks (or VRChat's speeds) moved the world about this reading: nothing of it is learnt.
                if *t >= at - 0.15 && *m != IDENTITY {
                    quiet = false;
                }
            }
            fix.recent = recent;
            let settled_long = fix.held_since.is_some_and(|h| at - h >= SCALE_SETTLE_S);
            let turning = head_at(&fix.timeline, at + lead - 0.03).map_or(0.0, |before| turned_between(&before, &head) / 0.03);
            let learn = quiet && still && settled_long && turning < SCALE_TURN_MAX;
            // (A head older than the turns kept is not known: the oldest stands for it, and its turn is unknown.)
            let known = fix.timeline.front().is_some_and(|(t, _, _)| *t <= at + lead - 0.03);
            // The anchor still at the head while the sticks move the player: VRChat said it after the hold but before its frame
            // froze it (a frame or two), so it is where the head was then, not where the drop is (batch 1205: each drop anew while
            // walking started 8 cm short, the world off by as much a drop).
            let following = values[0] >= ANCHOR_AT_HEAD && fix.timeline.iter().any(|(t, _, m)| *t >= at - 0.05 && *t <= at + 0.02 && *m != IDENTITY);
            let trusted = known && !following && turning < if fix.lead_turned >= LEAD_TURNED_RAD || fix.lead_kept { TRUST_TURN } else { TRUST_TURN_UNLEARNT };
            let drop = fix.drop;
            if let Some((a, b)) = self.solve_anchor(values, &head, !learn, at, None, true, trusted) {
                // The line A to B in the head's frame: what learns the lead, with the sticks at rest.
                if quiet && still && settled_long {
                    let fix = &mut self.anchor;
                    fix.lead_queue.push_back((at, normalized(geometry::sub(b, a)), drop));
                    while fix.lead_queue.len() > 256 {
                        fix.lead_queue.pop_front();
                    }
                }
            }
        }
    }

    /// Scores each candidate lead on the readings whose heads have all come: the line A to B turned into the room with each
    /// candidate's head moves less with the right one ([`LEAD_FROM`]).
    fn score_lead(&mut self, now: f64) {
        let fix = &mut self.anchor;
        let longest = (LEAD_FROM + LEAD_STEP * (LEADS - 1) as f32) as f64;
        while let Some(&(at, line, drop)) = fix.lead_queue.front() {
            if at + longest > now {
                break;
            }
            fix.lead_queue.pop_front();
            let mut seen = [[0.0f32; 3]; LEADS];
            for (j, d) in seen.iter_mut().enumerate() {
                let Some(head) = head_at(&fix.timeline, at + (LEAD_FROM + LEAD_STEP * j as f32) as f64) else { return };
                *d = geometry::rotate(&head, line);
            }
            if let Some((last_drop, last_at, last)) = fix.lead_last {
                if last_drop == drop && at - last_at <= LEAD_PAIR_S {
                    let mid = (LEAD_FROM + LEAD_STEP * (LEADS / 2) as f32) as f64;
                    let turned = match (head_at(&fix.timeline, last_at + mid), head_at(&fix.timeline, at + mid)) {
                        (Some(a), Some(b)) => turned_between(&a, &b),
                        _ => 0.0,
                    };
                    fix.lead_turned = LEAD_KEEP * fix.lead_turned + turned;
                    for j in 0..LEADS {
                        let d = geometry::sub(seen[j], last[j]);
                        fix.lead_scores[j] = LEAD_KEEP * fix.lead_scores[j] + geometry::dot(d, d);
                    }
                    if fix.lead_turned >= LEAD_TURNED_RAD || (fix.lead_kept && fix.lead_turned >= LEAD_TURNED_RAD / 4.0) {
                        let best = (0..LEADS).min_by(|a, b| fix.lead_scores[*a].total_cmp(&fix.lead_scores[*b])).unwrap_or(0);
                        // Between the candidates: the parabola through the best and its two neighbours.
                        let shift = if best > 0 && best + 1 < LEADS {
                            let (l, c, r) = (fix.lead_scores[best - 1], fix.lead_scores[best], fix.lead_scores[best + 1]);
                            let den = l - 2.0 * c + r;
                            if den > 1e-12 { (0.5 * (l - r) / den).clamp(-0.5, 0.5) } else { 0.0 }
                        } else {
                            0.0
                        };
                        // Batch 1227: towards the best by as much as this pair turned the head (a pair that turned it by
                        // LEAD_TURNED_RAD / 4 moves it all the way). Taken at once, the best of a flat score jumped between 22,
                        // 33, 41 and 50 ms in the owner's 12-17 session as the head turned little; and every start of
                        // translation began again from LEAD_START (-11 ms: 138 of its lines).
                        let best_lead = LEAD_FROM + LEAD_STEP * (best as f32 + shift);
                        let weight = (4.0 * turned / LEAD_TURNED_RAD).clamp(0.0, 1.0);
                        fix.lead = if fix.lead_turned >= LEAD_TURNED_RAD && !fix.lead_kept && fix.lead == LEAD_START { best_lead } else { fix.lead + weight * (best_lead - fix.lead) };
                    }
                }
            }
            fix.lead_last = Some((drop, at, seen));
        }
    }

    /// A look found followed lines again `by` away from where the anchors had them (tracking space; the lines were moved
    /// by it in anchor space, [`crate::track::Tracker::update`]): the walking speed learns how far off it was.
    pub fn learn(&mut self, by: V3) {
        // Walking stick pushed since the last correction: the part of `by` along that walk says the speed was off.
        let walked = geometry::norm([self.walked_by[0], 0.0, self.walked_by[2]]);
        if walked > 0.5 {
            let dir = normalized([self.walked_by[0], 0.0, self.walked_by[2]]);
            // `by` is how much further the world must move against the walk.
            let extra = -geometry::dot(by, dir);
            let ratio = ((walked + extra) / walked).clamp(0.5, 2.0);
            self.gain = (self.gain * (0.6 + 0.4 * ratio)).clamp(0.25, 4.0);
        }
        self.walked = 0.0;
        self.turned = 0.0;
        self.turned_by = 0.0;
        self.walked_by = [0.0; 3];
    }

    /// A look found followed lines turned `radians` about the head from where the anchors had them (the lines were
    /// turned by it in anchor space, [`crate::track::Tracker::update`]): the smooth turn's speed learns how far off it
    /// was. Called before [`Locomotion::learn`], which starts the next stretch.
    pub fn learn_turn(&mut self, radians: f32) {
        if self.turned_by.abs() > 0.35 {
            let ratio = ((self.turned_by + radians) / self.turned_by).clamp(0.6, 1.6);
            self.turn_gain = (self.turn_gain * (0.6 + 0.4 * ratio)).clamp(0.5, 2.0);
        }
    }

    /// A pose in tracking space now, in anchor space.
    pub fn anchor(&self, tracking: &M34) -> M34 {
        compose(&geometry::inverse(&self.to_tracking), tracking)
    }

    /// A pose in anchor space, in tracking space now.
    pub fn tracking(&self, anchored: &M34) -> M34 {
        compose(&self.to_tracking, anchored)
    }

    /// A value VRChat said over OSC at `now` (seconds, the clock of [`Input::now`]): its speeds, `Grounded`, its eye height.
    /// Others are not this one's.
    pub fn osc_value(&mut self, now: f64, name: &str, value: f32) {
        let set = |l: &mut Self, i: usize| {
            let mut v = l.osc.velocity.map_or([0.0; 3], |(v, _)| v);
            l.osc.previous_velocity[i] = l.osc.velocity_at[i].map(|at| (v[i], at));
            v[i] = value;
            l.osc.velocity_at[i] = Some(now);
            l.osc.velocity = Some((v, now));
            l.osc.speaks = true;
        };
        match name {
            "AngularY" => self.osc.angular = Some((value, now)),
            "VelocityX" => set(self, 0),
            "VelocityY" => {
                let c = &mut self.anchor.climbed;
                *c = (c.0 + c.1 as f64 * (now - c.2).max(0.0), value, now);
                set(self, 1)
            }
            "VelocityZ" => set(self, 2),
            "Grounded" => self.osc.grounded = Some(value > 0.5),
            EYE_HEIGHT => self.osc.eye_height = Some(value),
            "/usercamera/Mode" | "/usercamera/Flying" => self.camera_state(name, value),
            TRACKING_SCALE => {
                if value.is_finite() && (0.05..20.0).contains(&value) {
                    if self.vrchat_scale != Some(value) {
                        self.scale_check.restart();
                    }
                    if self.vrchat_scale.is_some_and(|was| (value - was).abs() > REGISTRATION_SCALE * was) {
                        self.registration += 1;
                    }
                    self.vrchat_scale = Some(value);
                }
            }
            ANCHOR_AVATAR => {
                self.osc.velocity_at = [None; 3];
                self.osc.previous_velocity = [None; 3];
                self.osc.angular = None;
                // Another avatar (or the same worn again): nothing of the last one's anchor is kept, but its scale, for when it is
                // worn again, and the lead (the headset's, not the avatar's). Its anchor follows the head until the service holds it.
                let fix = &mut self.anchor;
                if let (true, Some(k), Some(spacing)) = (fix.learnt, fix.scale, fix.spacing) {
                    let eye = self.osc.eye_height;
                    fix.known.retain(|(s, e, _)| !same_avatar(*s, *e, spacing, eye));
                    fix.known.push((spacing, eye, k));
                    if fix.known.len() > KNOWN_SCALES {
                        fix.known.remove(0);
                    }
                }
                let kept = AnchorFix { known: std::mem::take(&mut fix.known), lead: fix.lead, lead_kept: fix.lead_kept, lead_scores: fix.lead_scores, lead_turned: fix.lead_turned, avatar_at: Some(now), ..AnchorFix::default() };
                *fix = kept;
                self.osc.eye_height = None;
                self.fused.new_drop();
                self.fused.range.forget();
                self.scale_check.restart();
                self.scale_check.seen = 0;
                self.pivot.forget();
            }
            ANCHOR_HOLD => {
                // Held (dropped anew) or let go to follow the head (the service says, as it tells the avatar): nothing is compared
                // across it, and while it follows the head nothing is read. The values stay: VRChat sends a parameter only when
                // it changes, and a drop freezes the points where they followed the head, so the values read while it followed
                // (VRChat sends them about 20 ms after a release) are the drop's own until the player moves; cleared, the drop was
                // not read until all eight changed again (in VRChat 2026-11-30: 1.4 s after a drop, its first turn lost).
                // Only an observed walk beyond the full usable radius explains a routine edge re-drop.
                // Missing geometry and a release anywhere inside that radius start a new registration.
                if value <= 0.5 && self.anchor.held {
                    let scale = self.anchor.scale.unwrap_or(1.0);
                    let reach = scale * ANCHOR_REACH * (1.0 - ANCHOR_EDGE);
                    let walked = self.total[0] - self.anchor.walked_at_hold;
                    let walking = self.anchor.walked_at.is_some_and(|t| (0.0..0.15).contains(&(now - t)));
                    let position_error = self.fused.pos.iter().map(|p| p.xx).fold(0.0f64, f64::max).sqrt() as f32;
                    let walked_past_edge = self.fused.reference_room().zip(self.anchor.timeline.back()).is_some_and(|(points, (_, head, _))| {
                        walking && walked > reach - ANCHOR_BASELINE * scale && points.iter().any(|p| geometry::norm(geometry::sub(*p, origin(head))) > reach + 2.0 * position_error)
                    });
                    // Let go while the sticks walk the player (round 4, the sandbox: walking past a sign, the avatar dropped its anchor
                    // anew twice, inside the edge's test, and the lines were hidden and read again for 5 s): the world did not jump,
                    // the walk took the head on; what was placed is carried over, as at the edge.
                    let walked_on = self.anchor.walked_at.is_some_and(|t| (0.0..WALKING_DROP_S).contains(&(now - t))) && walked > WALKING_DROP_M * scale;
                    if !walked_past_edge && !walked_on {
                        self.registration = self.registration.wrapping_add(1);
                    }
                }
                let fix = &mut self.anchor;
                fix.walked_at_hold = self.total[0];
                fix.held = value > 0.5;
                fix.held_since = fix.held.then_some(now);
                fix.last = None;
                fix.line = None;
                fix.walk_ref = None;
                // Nothing waiting is compared across it; this drop's still moments join the others'.
                fix.waiting.clear();
                fix.lead_last = None;
                let (num, den, spread) = fix.drop_sums.centred();
                fix.total_sums = (fix.total_sums.0 + num, fix.total_sums.1 + den, fix.total_sums.2 + spread);
                fix.drop_sums = ScaleSums::default();
                fix.seg = ([0.0; 3], 0.0);
                fix.fresh = fix.held && fix.values.iter().all(Option::is_some);
                fix.drop += fix.held as u32;
                self.fused.new_drop();
            }
            _ => {
                if let Some((frame, i)) = anchor_value(name) {
                    if self.anchor.frame != frame {
                        // Another avatar's anchor: nothing of the other's is compared with it.
                        self.anchor.frame = frame;
                        self.anchor.values = [None; 8];
                        self.anchor.last = None;
                        self.anchor.line = None;
                    }
                    self.anchor.values[i] = Some(value);
                    self.anchor.read_at = now;
                    self.anchor.fresh = true;
                    self.anchor.heard = true;
                }
            }
        }
    }

    /// Where VRChat says its camera is in the world now (right-handed, as [`crate::replay::unity_pose`] makes it).
    ///
    /// Opened and left alone, VRChat's camera stays where it is in the room (its panel lives in SteamVR's space: walking and
    /// turning with the sticks leave it there to the millimetre, measured 2026-11-13), so between two of its poses the
    /// world moved through the room exactly as the camera moved through the world, the other way. That replaces what the
    /// sticks made of the same moment: what turned, always (its heading in the world turned by as much as the room did);
    /// what moved, once the camera's heading in the room is known (learnt from the first walks: the sticks say which way
    /// the player went, the camera how far and where in the world), and in moments without a turn (in one, the camera
    /// also swings round the head, and its place in the room is not known). A world's movers and teleports are moves
    /// too: nothing else from outside VRChat sees them. While a grip is held (the camera may be in a hand), flying, or
    /// closed, it says nothing, and its heading is learnt again after a grip.
    pub fn camera(&mut self, now: f64, pose: M34) {
        let s = self.world_scale();
        let fix = &mut self.cam;
        let usable = !fix.flying && fix.mode != Some(0) && pose.iter().flatten().all(|v| v.is_finite());
        let held = fix.grip_at.is_some_and(|t| now - t < CAMERA_GRIP_S);
        if held {
            fix.heading = None;
            fix.learn = (0.0, 0.0, 0.0);
        }
        let last = fix.last.replace((now, pose));
        let since = std::mem::replace(&mut fix.since, IDENTITY);
        fix.moving_since = None;
        let (Some((then, before)), true, false, Some(head)) = (last, usable, held, fix.head) else { return };
        if now - then > CAMERA_GAP_S || now <= then {
            return;
        }
        fix.samples += 1;
        // The world turned by `turned` in the room (about up), the camera by as much in the world the other way.
        let turned = -wrap(heading(&pose) - heading(&before));
        let estimated_turn = heading(&since);
        // How the camera moved through the world, level and up.
        let d = geometry::sub(origin(&pose), origin(&before));
        let mut correct = turn_about(head, turned - estimated_turn);
        let quiet = turned.abs() < CAMERA_TURNING_RAD && estimated_turn.abs() < CAMERA_TURNING_RAD;
        if quiet {
            // In the room the world moved by t: the camera moved by -s R t in the world, R the room's yaw there.
            let estimated = origin(&since);
            let level = [estimated[0], 0.0, estimated[2]];
            let world_level = [d[0], 0.0, d[2]];
            // Which way the camera faces in the room, learnt all along: the sticks' direction against the world's.
            let (a, b) = (geometry::norm(level), geometry::norm(world_level));
            if a > 1e-3 && b > 1e-3 {
                let phi = wrap((-world_level[0]).atan2(-world_level[2]) - level[0].atan2(level[2]));
                let room_yaw = wrap(heading(&before) - phi);
                // Once known, a moment far off it is no walk where the head faces (a wall the player slides along): not learnt.
                if !fix.heading.is_some_and(|h| wrap(room_yaw - h).abs() > CAMERA_HEADING_OFF_RAD) {
                    fix.learn.0 += a * room_yaw.sin();
                    fix.learn.1 += a * room_yaw.cos();
                    fix.learn.2 += a;
                    if fix.learn.2 >= CAMERA_LEARNT_M {
                        fix.heading = Some(fix.learn.0.atan2(fix.learn.1));
                    }
                }
            }
            match fix.heading {
                Some(room_yaw) => {
                    let r = geometry::rotation([0.0, 1.0, 0.0], -(heading(&before) - room_yaw), [0.0; 3]);
                    let t = scale(geometry::rotate(&r, d), -1.0 / s);
                    correct = compose(&correct, &moved_by(geometry::sub(t, estimated)));
                    fix.used += 1;
                }
                // Up and down is the same whichever way it faces.
                None => correct = compose(&correct, &moved_by([0.0, -d[1] / s - estimated[1], 0.0])),
            }
        }
        self.to_tracking = compose(&correct, &self.to_tracking);
    }

    /// N4N0's world anchor on the avatar (round 2 of batch 2026-11-30): two points dropped in VRChat's world, each read from the
    /// head by four receivers. Trilaterated among the receivers and placed in the room with the headset's pose, they say exactly
    /// how the world moved through the room between two readings: that replaces what the sticks made of the same moment, turns
    /// (from the line A to B) and moves alike. The room metres a world metre makes are learnt from the head moving with the
    /// sticks at rest (the anchor stays put in the world, so the points must stay put in the room); until then, one. Across a new
    /// drop nothing is compared; past the receivers' reach (a teleport, a respawn) nothing is known: the sticks' estimate goes on
    /// (the capture keeps its place against the player) until the anchor is dropped again.
    ///
    /// Where the receivers are and how they are turned is the anchor's ([`AnchorFrame`]). The first one's (round 7): at the head
    /// bone, turned like the body, upright. Read as if turned like the headset (as before round 7), looking down 30 degrees at a
    /// point 1.5 m ahead put it 0.75 m lower in the room, and a head turned 30 degrees from the body put it 0.75 m aside: the world
    /// "moved" with every look, and each new drop kept what that look had made of it (the owner's stairs, 2026-12-01). Now
    /// its height is read as it is (upright: the world's own up), from the head bone where the eyes put it; its heading in the
    /// room is the body's, followed from the readings ([`AnchorFrame::Body`]); `walking` is the walking stick's push and the
    /// head's level forward and right, while it is pushed.
    fn solve_anchor(&mut self, all: [f32; 8], head_pose: &M34, sticks: bool, now: f64, walking: Option<([f32; 2], Option<V3>, Option<V3>)>, timed: bool, trusted: bool) -> Option<(V3, V3)> {
        let new = self.tuning.anchor_body_frame;
        let body_frame = new && self.anchor.frame == AnchorFrame::Body;
        let desktop = self.desktop;
        // Until the head's moves teach the scale, VRChat's eye height against the Player Height says it, when both are known
        // (round 7: without it the anchor gave only turns until the head had moved 2 mm between two readings, and the stairs' and
        // jumps' heights came from VRChat's speeds; the sticks use the same figure).
        let prior = (self.tuning.anchor_body_frame && self.osc.eye_height.is_some() && self.player_height.is_some()).then(|| 1.0 / self.world_scale());
        // The scale is learnt only while VRChat says the avatar stands still on the ground: with the sticks at rest a jump, a fall,
        // a lift or a world's mover still moves the world through the room (round 7: a jump made while the head leant taught 0.6
        // for 1). VRChat sends no speed for the person's own steps in the room.
        let still = !self.tuning.anchor_body_frame || (self.osc.grounded != Some(false) && self.osc.velocity.is_none_or(|(v, _)| geometry::norm(v) < 0.05));
        let eye_height = self.osc.eye_height;
        let fix = &mut self.anchor;
        // The avatar's size can change at any moment (VRChat's avatar scaling): read with each reading; kept when it cannot be.
        if let Some(s) = anchor_spacing(all) {
            fix.spacing = Some(s);
            if timed {
                // Scaled since the scale was learnt: learnt anew. An avatar worn before starts with its own.
                if fix.sums_spacing.is_some_and(|s0| (s - s0).abs() > SCALE_RESIZED * s0) {
                    fix.drop_sums = ScaleSums::default();
                    fix.seg = ([0.0; 3], 0.0);
                    fix.total_sums = (0.0, 0.0, 0.0);
                    fix.scale = None;
                    fix.learnt = false;
                    fix.sums_spacing = None;
                }
                if fix.sums_spacing.is_none() {
                    fix.sums_spacing = Some(s);
                    if let Some(&(_, _, k)) = fix.known.iter().rev().find(|(ks, ke, _)| same_avatar(*ks, *ke, s, eye_height)) {
                        // As if a moment's still head had said it: refined by this wear's own.
                        fix.total_sums = (-SCALE_SPREAD / k, 0.0, SCALE_SPREAD);
                        fix.scale = Some(k);
                    }
                }
            }
        }
        let spacing = fix.spacing.unwrap_or(ANCHOR_SPACING);
        let read = |b: usize| -> Option<V3> { trilaterate(std::array::from_fn(|i| all[4 * b + i]), spacing) };
        let (Some(a), Some(b)) = (read(0), read(1)) else {
            fix.last = None;
            fix.line = None;
            fix.walk_ref = None;
            return None;
        };
        // Unity's axes to SteamVR's (Z back), then into the room at the learnt scale.
        let flip = |p: V3| [p[0], p[1], -p[2]];
        let (a, b) = (flip(a), flip(b));
        let eyes = origin(head_pose);
        let k = fix.scale.or(prior).unwrap_or(1.0);
        let (turn, head) = if body_frame {
            // The body's heading in the room. The line A to B stands still in the world: with the turning stick at rest the world
            // does not turn in the room, so a turn of the line among the receivers is the body turning (the other way); while the
            // stick turns (and a moment after), the body is taken as still in the room and the line's turn is the world's. A
            // desktop's avatar turns with the world: always the world's. The first: the head's heading (the body faces about
            // where the head does), then learnt from walking below.
            let ab = geometry::sub(b, a);
            let line = ab[0].atan2(ab[2]);
            let turning = desktop || fix.turn_at.is_some_and(|t| now - t < ANCHOR_TURN_TAIL_S);
            let head_heading = heading(head_pose);
            let head_turned = fix.head_heading.map_or(0.0, |h| wrap(head_heading - h));
            fix.head_heading = Some(head_heading);
            if turning && !desktop && fix.body.is_some() {
                fix.unsure = true;
                fix.walked_since_turn = 0.0;
            }
            let body = match (fix.body, fix.line) {
                (Some(body), Some(last)) if !turning => {
                    let turned = -wrap(line - last);
                    // How much of the head's turn the body followed.
                    fix.follow_sums = (ANCHOR_FOLLOW_KEEP * fix.follow_sums.0 + turned * head_turned, ANCHOR_FOLLOW_KEEP * fix.follow_sums.1 + head_turned * head_turned);
                    fix.follows = (fix.follow_sums.0 / (fix.follow_sums.1 + 1e-4)).clamp(0.0, 1.0);
                    wrap(body + turned)
                }
                (Some(body), _) if !desktop => wrap(body + fix.follows * head_turned),
                (Some(body), _) => body,
                (None, _) => head_heading,
            };
            fix.body = Some(body);
            fix.line = Some(line);
            // The receivers' middle is the head bone: below and behind the eyes, as the head is turned. (A desktop's "room" is the
            // view's, which VRChat turns about the avatar: the replays of round 3's desktop runs measured best without it.)
            let bone = if desktop { [0.0; 3] } else { scale(ANCHOR_BONE_FROM_EYES, spacing / ANCHOR_SPACING * k) };
            (geometry::rotation([0.0, 1.0, 0.0], body, [0.0; 3]), geometry::add(eyes, geometry::rotate(head_pose, bone)))
        } else {
            let mut turn = *head_pose;
            for row in turn.iter_mut() {
                row[3] = 0.0;
            }
            (turn, eyes)
        };
        let place = |p: V3| geometry::add(head, scale(geometry::rotate(&turn, p), k));
        let (va, vb) = (geometry::rotate(&turn, a), geometry::rotate(&turn, b));
        let (pa, pb) = (place(a), place(b));
        // Read with a head too uncertain (see [`TRUST_TURN`]): neither compared nor kept to compare with; the sticks' estimate
        // stands until the next.
        if !trusted {
            return Some((a, b));
        }
        // What the sticks moved since the last reading, and from now on what they moved after this one (the next reading covers it).
        let since = std::mem::replace(&mut fix.since, fix.recent);
        // The heading this reading's places keep (by default the body's as learnt by now).
        let mut keep: Option<f32> = None;
        // VRChat's climb summed up to this reading (see `climbed`).
        let c = fix.climbed;
        let climbed = c.0 + c.1 as f64 * (fix.read_at - c.2).max(0.0);
        if fix.last.is_none() {
            // A new drop starts with the values read while the anchor followed the head (its points at the head): what the turns
            // made of the moment between the old drop's last reading and this one is kept for now (but for this turn's, which the
            // next reading replaces), and noted (see below); with one still open (drops in quick succession: a staircase, a
            // fall) the two make one.
            let turns_y = since[1][3] - fix.recent[1][3];
            match (fix.climbed_solved.take().filter(|(_, at)| new && !desktop && fix.read_at - at < ANCHOR_GAP_S), fix.gap.as_mut()) {
                (Some(_), Some(gap)) => gap.turns_y += turns_y,
                (Some((climbed, at)), None) => fix.gap = Some(Gap { climbed, at, turns_y, anchor_y: 0.0, read: false }),
                (None, _) => fix.gap = None,
            }
        }
        if let Some((la, lb, lhead, lv)) = fix.last {
            // The scale: the points stand still in the world; with the sticks at rest the world stood still in the room, so
            // head + scale * v must not move: d(head) + scale * d(v) = 0.
            let dh = geometry::sub(head, lhead);
            let dv = geometry::sub(va, lv[0]);
            if timed {
                // Each drop's still moments together ([`SCALE_SETTLE_S`]): the head's place against the point's, from their middle.
                if !sticks && still {
                    // The world moved meanwhile (a mover, with VRChat saying no speed): what came before is a set of its own.
                    let point = fix.scale.or(prior).map(|k| geometry::add(head, scale(va, k)));
                    if let (Some(p), true) = (point, fix.seg.1 >= 1.0) {
                        if geometry::norm(geometry::sub(p, scale(fix.seg.0, 1.0 / fix.seg.1))) > SCALE_MOVED_M {
                            let (cov, uu, spread) = fix.drop_sums.centred();
                            fix.total_sums = (fix.total_sums.0 + cov, fix.total_sums.1 + uu, fix.total_sums.2 + spread);
                            fix.drop_sums = ScaleSums::default();
                            fix.seg = ([0.0; 3], 0.0);
                        }
                    }
                    if let Some(p) = point {
                        fix.seg = (geometry::add(fix.seg.0, p), fix.seg.1 + 1.0);
                    }
                    fix.drop_sums.add(head, va);
                    let (cov, _, spread) = fix.drop_sums.centred();
                    let (cov, spread) = (fix.total_sums.0 + cov, fix.total_sums.2 + spread);
                    if spread >= SCALE_SPREAD && -cov > 1e-9 {
                        fix.scale = Some((spread / -cov).clamp(0.05, 20.0));
                        fix.learnt = true;
                    }
                }
            } else if !sticks && still && geometry::norm(dh) > ANCHOR_SCALE_FROM_M && geometry::norm(dv) > 1e-4 {
                fix.scale_sums.0 -= geometry::dot(dh, dv);
                fix.scale_sums.1 += geometry::dot(dv, dv);
                if fix.scale_sums.1 > 1e-3 {
                    fix.scale = Some((fix.scale_sums.0 / fix.scale_sums.1).clamp(0.05, 20.0));
                }
            }
            // The body's heading from walking: the point went the other way from where VRChat walked the player (where the head
            // faces, as the stick pushes), in the room; the heading it was placed with is off by as much as the two disagree. Learnt
            // for the next readings. A first heading's error (the head's, taken for the body's) is no turn of the world: this
            // reading's places are put where the new heading says before they are kept. After a turn of the stick the world's turn was
            // off by as much as the body's taken meanwhile: the correction turns the world too (the places are kept as they were).
            let turning = fix.turn_at.is_some_and(|t| now - t < ANCHOR_TURN_TAIL_S);
            if let (true, false, false, Some((stick, Some(f), Some(r))), Some(body), Some(from)) = (body_frame, desktop, turning, walking, fix.body, fix.walk_ref) {
                let push = stick_velocity(stick);
                let went = geometry::sub(va, from);
                let went = [went[0], 0.0, went[2]];
                let step = geometry::norm(went);
                if push[0].hypot(push[1]) > 0.0 && step > ANCHOR_WALK_STEP_M {
                    let walk = add(scale(r, push[0]), scale(f, push[1]));
                    let off = wrap((-walk[0]).atan2(-walk[2]) - went[0].atan2(went[2]));
                    let limit = if fix.walk_learnt < ANCHOR_WALK_LEARNT_M || fix.unsure { ANCHOR_WALK_UNSURE_RAD } else { ANCHOR_WALK_OFF_RAD };
                    if off.abs() < limit {
                        fix.body = Some(wrap(body + off * step / (step + 0.1)));
                        fix.walk_learnt += step;
                        if fix.unsure {
                            keep = Some(body);
                            fix.walked_since_turn += step;
                            fix.unsure = fix.walked_since_turn < ANCHOR_WALK_LEARNT_M;
                        }
                    }
                }
            }
            // How the world moved through the room from the last reading: the line A to B turned by `turned` about up, A went
            // from `la` to `pa`.
            let (l, n) = (geometry::sub(lb, la), geometry::sub(pb, pa));
            let turned = wrap(n[0].atan2(n[2]) - l[0].atan2(l[2]));
            let r = turn_about([0.0; 3], turned);
            // Until the scale is known a point's place in the room is not (the turn is: it is the line's), and the head's own moves
            // would read as the world's: the sticks' move then, about the head.
            let moved = if fix.scale.or(prior).is_some() {
                geometry::sub(pa, geometry::rotate(&r, la))
            } else {
                geometry::add(geometry::sub(eyes, geometry::rotate(&r, eyes)), origin(&since))
            };
            let mut world = r;
            for k in 0..3 {
                world[k][3] = moved[k];
            }
            // Replace the sticks' estimate since the last reading by the anchor's (but for what moved after it was made, once the
            // anchor says how the world moves: until the scale is known the sticks' move is taken whole).
            let after = if fix.scale.or(prior).is_some() { fix.recent } else { IDENTITY };
            fix.since = after;
            let correct = compose(&after, &compose(&world, &geometry::inverse(&since)));
            self.to_tracking = compose(&correct, &self.to_tracking);
            // The gap of a new drop: how far up the world went in it is what VRChat's vertical speed says from the old drop's last
            // reading on, less what the new drop's readings say since it froze, once VRChat's speed has caught up (it ramps:
            // [`ANCHOR_GAP_SETTLE_S`], and the player no longer climbs). The turns' estimate of it (VRChat's speed in the app's own
            // turns, a frame or two late and ramped) lost a stair stepped up in the gap whole (round 7). Left after
            // [`ANCHOR_GAP_LONGEST_S`] (VRChat's speed summed so long says less than the anchor).
            if let Some(gap) = fix.gap.as_mut() {
                gap.anchor_y += moved[1];
                gap.read = true;
                let quiet = fix.climbed.1.abs() < ANCHOR_GAP_QUIET;
                if fix.read_at - gap.at >= ANCHOR_GAP_SETTLE_S && quiet {
                    let gap = fix.gap.take().expect("there");
                    self.to_tracking = compose(&moved_by([0.0, gap.fix(climbed, k), 0.0]), &self.to_tracking);
                } else if fix.read_at - gap.at > ANCHOR_GAP_LONGEST_S {
                    fix.gap = None;
                }
            }
            fix.climbed_solved = Some((climbed, fix.read_at));
            fix.used += 1;
        }
        let (va, vb, pa, pb) = match keep.or(fix.body) {
            Some(body) if body_frame => {
                let turn = geometry::rotation([0.0, 1.0, 0.0], body, [0.0; 3]);
                let (va, vb) = (geometry::rotate(&turn, a), geometry::rotate(&turn, b));
                (va, vb, add(head, scale(va, k)), add(head, scale(vb, k)))
            }
            _ => (va, vb, pa, pb),
        };
        fix.last = Some((pa, pb, head, [va, vb]));
        fix.walk_ref = fix.body.filter(|_| body_frame).map(|body| geometry::rotate(&geometry::rotation([0.0, 1.0, 0.0], body, [0.0; 3]), a));
        Some((a, b))
    }

    /// What VRChat says of its camera besides its pose (`/usercamera/Mode`, `/usercamera/Flying`).
    fn camera_state(&mut self, name: &str, value: f32) {
        match name {
            "/usercamera/Mode" => {
                self.cam.mode = Some(value.round() as i32);
                if value.round() as i32 == 0 {
                    self.cam.last = None;
                }
            }
            "/usercamera/Flying" => self.cam.flying = value > 0.5,
            _ => {}
        }
    }

    /// The person's real height from VRChat's settings (its `PlayerHeight`, metres), when it says.
    pub fn read_player_height(&mut self, metres: Option<f32>) {
        self.player_height = metres.filter(|m| (0.5..3.0).contains(m));
    }
}

/// The middle of a set of displacements, coordinate by coordinate (what a few re-read lines agree on).
pub fn median(by: &[V3]) -> Option<V3> {
    if by.is_empty() {
        return None;
    }
    Some(std::array::from_fn(|k| {
        let mut v: Vec<f32> = by.iter().map(|b| b[k]).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            0.5 * (v[n / 2 - 1] + v[n / 2])
        }
    }))
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_part_push_turns_in_proportion_from_half_a_push() {
        // VRChat in the sandbox: half a push nothing, 0.6 about 40 degrees a second, all the way about 200 (batch 1206).
        let per_s = 200f32.to_radians();
        let rate = |stick: f32| TurnStick::default().step_by(stick, 1.0, false, per_s, TURN_STEP, Tuning::default().turn_full_from).to_degrees();
        assert_eq!(rate(0.5), 0.0);
        assert!((rate(0.6) - 40.0).abs() < 0.5, "{}", rate(0.6));
        assert!((rate(-0.6) + 40.0).abs() < 0.5, "{}", rate(-0.6));
        assert!((rate(1.0) - 200.0).abs() < 0.5, "{}", rate(1.0));
    }

    use super::*;
    use crate::geometry::{apply, inverse, norm, sub};

    fn input(now: f64, head: M34, walk: [f32; 2], turn: f32) -> Input {
        Input { now, head, walk, turn, turn_in_steps: false, menu_up: false, grip: false }
    }
    fn standing(x: f32, z: f32, yaw: f32) -> M34 {
        let mut m = geometry::rotation([0.0, 1.0, 0.0], yaw, [0.0; 3]);
        m[0][3] = x;
        m[1][3] = 1.6;
        m[2][3] = z;
        m
    }

    #[test]
    fn a_reading_just_before_a_fast_look_includes_the_swing_in_its_noise() {
        const FAST: f32 = 2.5;
        // The turn back to a sign after a look away (batch 1206 near sign: 90 degrees in 0.2 s), from 1.0 s; turns every 11 ms.
        let mut timeline = std::collections::VecDeque::new();
        let mut t = 0.0;
        while t < 1.4 {
            let yaw = if t > 1.0 { ((t - 1.0) as f32 * 7.85).min(1.57) } else { 0.0 };
            timeline.push_back((t, standing(0.0, 0.0, yaw), IDENTITY));
            t += 0.011;
        }
        // A reading's moment 20 ms before the look: the 30 ms before it were still, the gate of old let it through...
        let at = 0.98;
        let (before, head) = (head_at(&timeline, at - 0.03).unwrap(), head_at(&timeline, at).unwrap());
        assert!(turned_between(&before, &head) / 0.03 < FAST);
        // ...though its head may be 40 ms later, 18 degrees on. Within two of its moment's sigmas the look is seen.
        assert!(fastest_turn(&timeline, at, 0.05) > FAST);
        assert!(fastest_turn(&timeline, at, 0.08) > FAST);
        // Readings well before the look, and once the head is still again, are kept.
        assert!(fastest_turn(&timeline, 0.8, 0.08) < FAST);
        assert!(fastest_turn(&timeline, 1.35, 0.08) < FAST);
    }

    /// Batch 1207 review's probes on the whole estimator: VRChat's world made apart from it (`world`, frames at 72 Hz), the
    /// eyes anchor's eight values each frame (two points 0.5 m ahead, 0.6 m apart).
    fn frame_of(l: &mut Locomotion, frame: usize, head: M34, world: M34, walk: [f32; 2], turn: f32, reading: bool) {
        let now = frame as f64 / 72.0;
        if reading {
            let eyes = apply(&head, [0.0, 0.0, -RECEIVERS_AHEAD_M]);
            let eyes_frame = geometry::rotation([0.0, 1.0, 0.0], heading(&head), eyes);
            for (k, p) in [[0.08, 0.12, -0.5], [0.68, 0.12, -0.5]].iter().enumerate() {
                for (j, receiver) in [[0.0; 3], [0.15, 0.0, 0.0], [0.0, 0.15, 0.0], [0.0, 0.0, -0.15]].iter().enumerate() {
                    let v = anchor_reading(geometry::norm(sub(apply(&world, *p), apply(&eyes_frame, *receiver))), 1.0);
                    l.osc_value(now, &anchor_name(AnchorFrame::Eyes, 4 * k + j), v);
                }
            }
        }
        l.step(&Input { now, head, walk, turn, turn_in_steps: false, menu_up: false, grip: false });
    }

    fn held_anchor() -> Locomotion {
        let mut l = Locomotion::default();
        l.osc_value(0.0, ANCHOR_HOLD, 1.0);
        l.osc_value(0.0, TRACKING_SCALE, 1.0);
        l
    }

    #[test]
    fn release_at_two_metres_invalidates_stationary_words() {
        let mut l = held_anchor();
        let world = moved_by([0.0, 0.0, -1.37]);
        for frame in 0..100 {
            frame_of(&mut l, frame, IDENTITY, world, [0.0; 2], 0.0, true);
        }
        let far = l.fused.reference_room().unwrap().map(norm).into_iter().fold(0.0f32, f32::max);
        assert!((1.98..2.01).contains(&far));
        l.osc_value(1.4, ANCHOR_HOLD, 0.0);
        assert_eq!(l.registration, 1, "stationary release at {far} m");
    }

    #[test]
    fn sustained_fast_head_and_stick_turns_keep_correcting() {
        for rate in [2.4, 2.6, 4.0] {
            let mut l = held_anchor();
            let mut previous = 0;
            let mut worst = 0.0f32;
            for frame in 0usize..936 {
                let t = frame.saturating_sub(72) as f32 / 72.0;
                let world = turn_about([0.0; 3], 38f32.to_radians() * t);
                let head = geometry::rotation([0.0, 1.0, 0.0], rate * t, [0.0; 3]);
                frame_of(&mut l, frame, head, world, [0.0; 2], if frame >= 72 { 0.6 } else { 0.0 }, true);
                if frame >= 144 {
                    worst = worst.max(wrap(heading(&world) - heading(&l.to_tracking)).abs().to_degrees());
                    if frame % 72 == 0 {
                        assert!(l.fused.updates > previous + 30, "{rate} rad/s, frame {frame}");
                        previous = l.fused.updates;
                    }
                }
            }
            assert!(worst < 2.0, "{rate} rad/s, {worst} degrees");
        }
    }

    /// Both sticks at once (a 0.65 m/s strafe with a 3.5 rad/s turn about the true centre, 13 cm behind the eyes): nothing is
    /// learnt from it, and the turn alone teaches 13 cm (batch 1207 review: the strafe taught 31.6).
    #[test]
    fn a_strafe_with_the_turn_teaches_no_turning_centre() {
        let true_pivot = [0.0, 0.0, 0.13];
        let (mut mixed, mut clean) = (held_anchor(), held_anchor());
        let (mut world, mut turned) = (IDENTITY, IDENTITY);
        for frame in 0..144 {
            let active = frame >= 36;
            if active {
                let rotate = turn_about(true_pivot, 3.5 / 72.0);
                world = compose(&rotate, &compose(&moved_by([-0.65 / 72.0, 0.0, 0.0]), &world));
                turned = compose(&rotate, &turned);
            }
            let turn = if active { 1.0 } else { 0.0 };
            frame_of(&mut mixed, frame, IDENTITY, world, if active { [0.5, 0.0] } else { [0.0; 2] }, turn, true);
            frame_of(&mut clean, frame, IDENTITY, turned, [0.0; 2], turn, true);
        }
        let o = clean.pivot.offset.expect("the turn alone");
        assert!((o[1] - 0.13).abs() < 0.015 && o[0].abs() < 0.015, "{o:?}");
        assert_eq!((mixed.pivot.pairs, mixed.pivot.offset), (0, None), "the turn is about the eyes until a clean turn teaches it");
    }

    /// A stick turn of 4 s with VRChat's world turning at 38 degrees a second where the model says 40 (batch 1207 review: every
    /// reading refused, 8.96 degrees off at the end): the readings during the turn keep the heading near VRChat's.
    #[test]
    fn a_long_stick_turn_is_corrected_while_it_turns() {
        let mut l = held_anchor();
        let (mut most, mut was) = (0.0f32, 0);
        for frame in 0usize..360 {
            let turning = frame >= 72;
            let t = frame.saturating_sub(72) as f32 / 72.0;
            let world = turn_about([0.0; 3], 38f32.to_radians() * t);
            frame_of(&mut l, frame, IDENTITY, world, [0.0; 2], if turning { 0.6 } else { 0.0 }, true);
            if frame == 108 {
                was = l.fused.updates;
            }
            if frame >= 144 {
                most = most.max(wrap(heading(&world) - heading(&l.to_tracking)).abs().to_degrees());
            }
        }
        assert!(l.fused.updates > was + 100, "corrections during the turn: {}", l.fused.updates - was);
        assert!(most < 1.5, "the heading off by {most} degrees in the turn");
    }

    /// The head turning steadily at 1.6 rad/s with the world still: after the reference, later readings correct.
    #[test]
    fn a_steady_head_turn_is_still_corrected() {
        let mut l = held_anchor();
        for frame in 0..144 {
            let head = geometry::rotation([0.0, 1.0, 0.0], frame as f32 / 72.0 * 1.6, [0.0; 3]);
            frame_of(&mut l, frame, head, IDENTITY, [0.0; 2], 0.0, true);
        }
        assert_eq!(l.fused.references, 1);
        assert!(l.fused.updates > 30, "{}", l.fused.updates);
        let off = origin(&l.to_tracking);
        assert!(geometry::norm(off) < 0.01 && heading(&l.to_tracking).abs() < 0.3f32.to_radians(), "{off:?}");
    }

    /// Batch 1207 review: a let-go with the anchor's points well within reach (a 5 m teleport, nothing on the sticks) loses the
    /// world's registration (what was placed is placed again from what is seen); one at the end of a walk beyond reach does not.
    /// Another scale loses it too.
    #[test]
    fn a_let_go_within_reach_or_another_scale_loses_the_registration() {
        let mut l = held_anchor();
        for frame in 0..72 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0; 2], 0.0, true);
        }
        assert_eq!(l.registration, 0);
        l.osc_value(1.0, ANCHOR_HOLD, 0.0);
        assert_eq!(l.registration, 1, "let go 0.5 m from its points");
        for frame in 72..90 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0; 2], 0.0, false);
        }
        l.osc_value(1.25, ANCHOR_HOLD, 1.0);
        for frame in 90..216 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0; 2], 0.0, true);
        }
        assert_eq!(l.registration, 1, "the new drop keeps it");
        // Walking back with the stick until the points are past the edge's reach, then let go: the walk explains it.
        for frame in 216..400 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0, -1.0], 0.0, false);
        }
        let far = l.fused.reference_room().unwrap().map(|p| norm(p)).into_iter().fold(0.0f32, f32::max);
        assert!(far > ANCHOR_REACH * (1.0 - ANCHOR_EDGE), "walked {far} m away");
        l.osc_value(5.6, ANCHOR_HOLD, 0.0);
        assert_eq!(l.registration, 1, "let go at the end of a walk");
        l.osc_value(5.7, TRACKING_SCALE, 2.0);
        assert!(l.registration >= 2, "another scale");
    }

    /// Round 4 (the sandbox's walk past a sign): the anchor let go while the stick walks the player, well inside its reach, keeps
    /// the registration (the lines stay where they are); standing still, the same let-go loses it.
    #[test]
    fn a_let_go_while_walking_carries_what_was_placed() {
        let mut l = held_anchor();
        for frame in 0..72 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0; 2], 0.0, true);
        }
        // Sideways at 0.7 for half a second (about 0.7 m), still inside the anchor's reach.
        for frame in 72..108 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.7, 0.0], 0.0, true);
        }
        let far = l.fused.reference_room().unwrap().map(|p| norm(p)).into_iter().fold(0.0f32, f32::max);
        assert!(far < ANCHOR_REACH * (1.0 - ANCHOR_EDGE), "{far} m");
        l.osc_value(108.0 / 72.0, ANCHOR_HOLD, 0.0);
        assert_eq!(l.registration, 0, "let go while walking");
        l.osc_value(108.0 / 72.0 + 0.02, ANCHOR_HOLD, 1.0);
        for frame in 110..200 {
            frame_of(&mut l, frame, IDENTITY, IDENTITY, [0.0; 2], 0.0, true);
        }
        l.osc_value(200.0 / 72.0, ANCHOR_HOLD, 0.0);
        assert_eq!(l.registration, 1, "let go standing still");
    }

    #[test]
    fn walking_forward_brings_a_sign_ahead_closer() {
        let mut l = Locomotion::default();
        l.osc.velocity = Some(([0.0, 0.0, 4.0], 0.0));
        let sign = [0.0, 1.6, -5.0];
        let head = standing(0.0, 0.0, 0.0);
        for k in 0..=100 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([0.0, 0.0, 4.0], now));
            l.step(&input(now, head, [0.0, 1.0], 0.0));
        }
        // One second at 4 m/s: the sign is 1 m ahead now.
        let now = apply(&l.to_tracking, sign);
        assert!((now[2] - -1.0).abs() < 0.05, "{now:?}");
        assert!(now[0].abs() < 1e-3);
    }

    #[test]
    fn walking_goes_where_the_head_faces() {
        // The rule before batch 1130 (VRChat's speeds integrated), kept as `Tuning::before`.
        let mut l = Locomotion { tuning: Tuning::before(), ..Locomotion::default() };
        // Facing 90 degrees to the left (-X), stick forward: the world comes along +X.
        let head = standing(0.0, 0.0, std::f32::consts::FRAC_PI_2);
        for k in 0..=50 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([0.0, 0.0, 2.0], now));
            l.step(&input(now, head, [0.0, 1.0], 0.0));
        }
        let moved = apply(&l.to_tracking, [0.0; 3]);
        assert!((moved[0] - 1.0).abs() < 0.05 && moved[2].abs() < 0.01, "{moved:?}");
    }

    #[test]
    fn the_head_walking_in_the_room_moves_nothing() {
        // Walking for real, stick at rest: the world stays where it is in tracking space, whatever speed VRChat says.
        let mut l = Locomotion::default();
        for k in 0..=100 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([0.0, 0.0, 1.2], now));
            l.step(&input(now, standing(0.0, -0.012 * k as f32, 0.0), [0.0, 0.05], 0.0));
        }
        assert_eq!(l.to_tracking, IDENTITY);
    }

    #[test]
    fn a_quiet_osc_link_falls_back_to_vrchats_default_speed() {
        // The rule before batch 1130 (VRChat's speeds integrated), kept as `Tuning::before`.
        let mut l = Locomotion { tuning: Tuning::before(), ..Locomotion::default() };
        l.osc.velocity = Some(([0.0, 0.0, 9.0], 0.0));
        for k in 0..=100 {
            l.step(&input(k as f64 * 0.01, standing(0.0, 0.0, 0.0), [0.0, 1.0], 0.0));
        }
        let moved = apply(&l.to_tracking, [0.0; 3]);
        // 9 m/s for the first half second, then the default run.
        assert!((moved[2] - (0.5 * 9.0 + 0.5 * DEFAULT_RUN)).abs() < 0.15, "{moved:?}");
    }

    #[test]
    fn turning_turns_the_world_about_the_head() {
        // (About the eyes when no centre is known nor taken: the prior's own test is below.)
        let mut l = Locomotion { pivot: crate::fuse::TurnPivot::default(), ..Locomotion::default() };
        let head = standing(0.3, 0.2, 0.0);
        for k in 0..=50 {
            l.step(&input(k as f64 * 0.01, head, [0.0; 2], 1.0));
        }
        // The head stays where it is; a sign ahead went to the left (turning right).
        let h = apply(&l.to_tracking, origin(&head));
        assert!(norm(sub(h, origin(&head))) < 1e-4);
        let ahead = apply(&l.to_tracking, [0.3, 1.6, -2.0 + 0.2]);
        assert!(ahead[0] < 0.3 - 1.0, "{ahead:?}");
        assert!((norm(sub(ahead, origin(&head))) - 2.0).abs() < 1e-3);
        assert!((l.turned - 0.5 * l.tuning.turns_per_s).abs() < 0.05);
    }

    /// Batch 1227: before any centre is learnt the stick turns the world about a point 12 cm behind the eyes (VRChat's root, the
    /// sandbox's 13 world centimetres), not the eyes: a 90 degree turn about the eyes was 18 cm off at once.
    #[test]
    fn before_anything_is_learnt_the_turn_is_about_the_prior_centre_behind_the_eyes() {
        let mut l = Locomotion::default();
        let head = standing(0.3, 0.2, 0.0);
        for k in 0..=50 {
            l.step(&input(k as f64 * 0.01, head, [0.0; 2], 1.0));
        }
        let centre = add(origin(&head), [0.0, 0.0, crate::fuse::PIVOT_PRIOR[1]]);
        assert!(norm(sub(apply(&l.to_tracking, centre), centre)) < 1e-4);
        assert!(norm(sub(apply(&l.to_tracking, origin(&head)), origin(&head))) > 0.1);
    }

    /// Batch 1227: told how late VRChat shows its frames, what is shown keeps the sticks' newest motion back by that long, and
    /// shows it all once the stick is let go long enough; the estimate itself is not held back.
    #[test]
    fn the_shown_world_turns_as_late_as_vrchat_s_picture() {
        let mut l = Locomotion { pivot: crate::fuse::TurnPivot::default(), ..Locomotion::default() };
        let head = standing(0.0, 0.0, 0.0);
        l.set_display_lag(Some(0.03));
        for k in 0..=40 {
            l.step(&input(k as f64 * 0.01, head, [0.0; 2], 1.0));
        }
        let (est, shown) = (crate::fuse::heading_of(&l.to_tracking), crate::fuse::heading_of(&l.display));
        let rate = l.tuning.turns_per_s;
        assert!(((est - shown).abs() - 0.03 * rate).abs() < 0.012, "{est} {shown}");
        for k in 41..=50 {
            l.step(&input(k as f64 * 0.01, head, [0.0; 2], 0.0));
        }
        assert!(norm(sub(apply(&l.display, [0.0, 0.0, -2.0]), apply(&l.to_tracking, [0.0, 0.0, -2.0]))) < 1e-4);
    }

    /// Batch 1227: what an estimate learnt comes back in the next one (translation turned off and on, the 3D view's world motion).
    #[test]
    fn what_was_learnt_is_taken_up_again() {
        let mut l = Locomotion::default();
        l.pivot.restore([0.01, -0.09, 0.14], 9);
        l.turn_gain = 1.1;
        l.anchor.lead = 0.031;
        l.anchor.lead_turned = 1.0;
        let kept = l.learnt();
        let mut fresh = Locomotion::default();
        fresh.adopt(&kept);
        assert_eq!(fresh.pivot.learnt().map(|p| p.0), Some([0.01, -0.09, 0.14]));
        assert_eq!((fresh.turn_gain, fresh.anchor.lead, fresh.anchor.lead_kept), (1.1, 0.031, true));
    }

    #[test]
    fn steps_turn_once_a_push() {
        let mut l = Locomotion::default();
        let head = standing(0.0, 0.0, 0.0);
        let mut i = input(0.0, head, [0.0; 2], 0.0);
        i.turn_in_steps = true;
        for (k, stick) in [0.0, 0.9, 0.9, 0.9, 0.0, -0.9, 0.0].into_iter().enumerate() {
            i.now = k as f64 * 0.02;
            i.turn = stick;
            l.step(&i);
        }
        // One step right, one left: back where it was.
        assert!(norm(sub(apply(&l.to_tracking, [0.0, 0.0, -2.0]), [0.0, 0.0, -2.0])) < 1e-4);
        assert!((l.turned - 2.0 * TURN_STEP).abs() < 1e-4);
    }

    #[test]
    fn nothing_moves_while_a_menu_is_up() {
        let mut l = Locomotion::default();
        let mut i = input(0.0, standing(0.0, 0.0, 0.0), [0.0, 1.0], 1.0);
        i.menu_up = true;
        for k in 0..50 {
            i.now = k as f64 * 0.01;
            l.step(&i);
        }
        assert_eq!(l.to_tracking, IDENTITY);
    }

    #[test]
    fn anchors_follow_the_world_and_back() {
        let mut l = Locomotion::default();
        let sign = standing(1.0, -3.0, 0.4);
        let anchored = l.anchor(&sign);
        for k in 0..=60 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([1.0, 0.0, 3.0], now));
            l.step(&input(now, standing(0.0, 0.0, 0.0), [0.3, 1.0], 0.6));
        }
        let now = l.tracking(&anchored);
        assert!(norm(sub(origin(&now), origin(&sign))) > 1.0, "it moved with the world");
        let back = l.anchor(&now);
        assert!(norm(sub(origin(&back), origin(&anchored))) < 1e-4);
    }

    #[test]
    fn a_re_reading_teaches_the_speed() {
        let mut l = Locomotion::default();
        // VRChat said 4 m/s but the world went 5 m/s (a world's own speed, or the scale guess): 2 s forward.
        for k in 0..=200 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([0.0, 0.0, 4.0], now));
            l.step(&input(now, standing(0.0, 0.0, 0.0), [0.0, 1.0], 0.0));
        }
        // Seen 2 m nearer than estimated.
        l.learn([0.0, 0.0, 2.0]);
        assert!(l.gain > 1.05 && l.gain < 1.25, "{}", l.gain);
        assert_eq!(l.walked, 0.0);
        // Walking again the same: the world now goes 10 % further each second.
        let before = apply(&l.to_tracking, [0.0; 3]);
        for k in 201..=301 {
            let now = k as f64 * 0.01;
            l.osc.velocity = Some(([0.0, 0.0, 4.0], now));
            l.step(&input(now, standing(0.0, 0.0, 0.0), [0.0, 1.0], 0.0));
        }
        let went = apply(&l.to_tracking, [0.0; 3])[2] - before[2];
        assert!((went - 4.0 * l.gain).abs() < 0.1, "{went}");
    }

    #[test]
    fn vrchats_speed_counts_a_moment_after_the_stick_is_let_go() {
        // VRChat's speed comes 0.2 s late: pushed 0.5 s, the speed says 4 m/s from 0.2 s to 0.7 s.
        // The rule before batch 1130 (VRChat's speeds integrated), kept as `Tuning::before`.
        let mut l = Locomotion { tuning: Tuning::before(), ..Locomotion::default() };
        for k in 0..=150 {
            let now = k as f64 * 0.01;
            let v = if (0.2..0.7).contains(&now) { 4.0 } else { 0.0 };
            l.osc.velocity = Some(([0.0, 0.0, v], now));
            l.step(&input(now, standing(0.0, 0.0, 0.0), [0.0, if now < 0.5 { 1.0 } else { 0.0 }], 0.0));
        }
        assert!((l.total[0] - 2.0).abs() < 0.1, "{}", l.total[0]);
    }

    #[test]
    fn the_first_speed_is_waited_for_after_a_push() {
        // Standing: VRChat said 0 long ago. Pushed at 1 s; its speeds come from 1.1 s, 4 m/s, until 1.6 s.
        // The rule before batch 1130 (VRChat's speeds integrated), kept as `Tuning::before`.
        let mut l = Locomotion { tuning: Tuning::before(), ..Locomotion::default() };
        l.osc.speaks = true;
        l.osc.velocity = Some(([0.0; 3], 0.0));
        for k in 0..=250 {
            let now = k as f64 * 0.01;
            if (1.1..1.6).contains(&now) {
                l.osc.velocity = Some(([0.0, 0.0, 4.0], now));
            } else if (1.6..1.62).contains(&now) {
                l.osc.velocity = Some(([0.0; 3], now));
            }
            l.step(&input(now, standing(0.0, 0.0, 0.0), [0.0, if (1.0..1.5).contains(&now) { 1.0 } else { 0.0 }], 0.0));
        }
        assert!((l.total[0] - 2.0).abs() < 0.1, "{}", l.total[0]);
    }

    /// Batch 1130 M: VRChat walks at once at its speed for the push and stops at the release (its camera in the sandbox); its late,
    /// ramping speeds teach the world's own speed, and say when a wall stops the player.
    #[test]
    fn walking_goes_at_the_push_s_speed_from_the_push_to_the_release() {
        assert_eq!(stick_velocity([0.0, 1.0]), [0.0, 4.0]);
        assert!((stick_velocity([0.0, 0.5])[1] - 4.0 / 3.0).abs() < 1e-4);
        assert_eq!(stick_velocity([1.0, 0.0]), [2.0, 0.0]);
        assert_eq!(stick_velocity([0.1, 0.1]), [0.0, 0.0]);
        let walk = |said: &dyn Fn(f64) -> f32, seconds: f64| {
            let mut l = Locomotion::default();
            for k in 0..=((seconds + 1.0) * 100.0) as usize {
                let now = k as f64 * 0.01;
                l.osc_value(now, "VelocityZ", said(now));
                l.step(&input(now, standing(0.0, 0.0, 0.0), [0.0, if now < seconds { 1.0 } else { 0.0 }], 0.0));
            }
            (l.total[0], l.world_speed)
        };
        // VRChat's speed ramping up over 0.4 s and down over 0.4 s after the release: 1.5 s at 4 m/s is 6 m, not more.
        let ramp = |now: f64| (4.0 * (now / 0.4).min(1.0) * ((1.9 - now) / 0.4).clamp(0.0, 1.0)) as f32;
        let (went, speed) = walk(&ramp, 1.5);
        assert!((went - 6.0).abs() < 0.1, "{went}");
        assert!((speed - 1.0).abs() < 0.05);
        // A world twice as fast: learnt from its steady speed.
        let (went, speed) = walk(&|now| if now < 3.0 { 8.0 } else { 0.0 }, 3.0);
        assert!(speed > 1.7, "{speed}");
        assert!(went > 18.0 && went < 24.0, "{went}");
        // A wall after a second: as VRChat says from then on.
        let (went, _) = walk(&|now| if now < 1.0 { 4.0 } else { 0.0 }, 2.0);
        assert!((went - 4.0).abs() < 0.2, "{went}");
    }

    /// Round 2 of batch 1130 M: N4N0's world anchor on the avatar. Its eight readings, made from where its two points stand in
    /// the room against the head's receivers, carry the world as it really moved (the sticks saying nothing of it), and the
    /// world's scale (1.3 room metres a world metre here) is learnt from the head moving in the room first; N4N0 is 1.7 times
    /// its size on that avatar, which the readings say by themselves (its receivers' reach is in world metres). The second anchor
    /// (round 7: receivers turned like the head), which also sees the world turning with no stick (a world's own movers).
    #[test]
    fn the_avatar_s_anchor_carries_the_world_and_learns_its_scale() {
        let (unit, size) = (1.3f32, 1.7f32);
        // Where the two points were dropped in the room, and the head.
        let (a0, b0) = ([0.2f32, 1.5, -0.1], [0.2 + ANCHOR_BASELINE * size * unit, 1.5, -0.1]);
        let readings = |world: &M34, head: &M34| -> [f32; 8] {
            let (a, b) = (apply(world, a0), apply(world, b0));
            let mut out = [0.0; 8];
            for (k, point) in [a, b].iter().enumerate() {
                for i in 0..4 {
                    // Unity's head axes (z forward) to SteamVR's (z back), N4N0's units to room metres.
                    let o = [[0.0, 0.0, 0.0], [ANCHOR_SPACING, 0.0, 0.0], [0.0, ANCHOR_SPACING, 0.0], [0.0, 0.0, -ANCHOR_SPACING]][i];
                    let at = apply(head, scale(o, size * unit));
                    out[4 * k + i] = anchor_reading(norm(sub(*point, at)) / unit, size);
                }
            }
            out
        };
        let mut l = Locomotion::default();
        // Batch 1205's own estimate (its scale learnt from the head's moves); the fused one is tested in `crate::fuse` and anchor_sim.
        l.tuning = Tuning::batch_1205();
        l.osc_value(0.0, ANCHOR_HOLD, 1.0);
        let mut world = IDENTITY;
        let mut t = 0.0f64;
        // Each reading comes a turn after VRChat made it (round 3: a frame), with the head as it was then.
        let mut made: Option<(M34, M34)> = None;
        let mut tick = |l: &mut Locomotion, world: &M34, head: M34, t: &mut f64| {
            let (then_world, then_head) = made.replace((*world, head)).unwrap_or((*world, head));
            for (i, v) in readings(&then_world, &then_head).iter().enumerate() {
                l.osc_value(*t, &anchor_name(AnchorFrame::Eyes, i), *v);
            }
            l.step(&input(*t, head, [0.0; 2], 0.0));
            *t += 0.011;
        };
        // The head walks 40 cm in the room and back, the world still: the scale is learnt, the world stays.
        for k in 0..=80 {
            let x = 0.4 * (k as f32 / 40.0).min(2.0 - k as f32 / 40.0);
            tick(&mut l, &world, standing(x, 0.0, 0.0), &mut t);
        }
        let learnt = l.anchor.scale.expect("learnt");
        assert!((learnt - unit).abs() < 0.01, "{learnt}");
        let spacing = l.anchor.spacing.expect("read");
        assert!((spacing - ANCHOR_SPACING * size).abs() < 1e-3, "{spacing}");
        // Now the world turns 90 degrees about the head and moves 3 m, with no stick: the anchor alone says so.
        let start = l.to_tracking;
        let head = standing(0.0, 0.0, 0.0);
        for k in 1..=60 {
            let f = k as f32 / 60.0;
            world = compose(&moved_by([0.0, 0.0, 3.0 * f]), &turn_about(origin(&head), std::f32::consts::FRAC_PI_2 * f));
            tick(&mut l, &world, head, &mut t);
        }
        tick(&mut l, &world, head, &mut t);
        let moved = compose(&l.to_tracking, &inverse(&start));
        for p in [[1.0, 1.0, -2.0], [-3.0, 0.0, 4.0]] {
            assert!(norm(sub(apply(&moved, p), apply(&world, p))) < 0.01, "{:?} against {:?}", apply(&moved, p), apply(&world, p));
        }
        assert!(l.anchor.used > 100);
        // Let go and held anew: nothing is compared across it, nor read while it follows the head or settles.
        l.osc_value(t, ANCHOR_HOLD, 0.0);
        l.osc_value(t, ANCHOR_HOLD, 1.0);
        let before = l.to_tracking;
        tick(&mut l, &compose(&moved_by([5.0, 0.0, 0.0]), &world), head, &mut t);
        assert_eq!(l.to_tracking, before, "settling");
        for _ in 0..12 {
            tick(&mut l, &compose(&moved_by([5.0, 0.0, 0.0]), &world), head, &mut t);
        }
        assert_eq!(l.to_tracking, before, "the first reading of a new drop only starts it");
        // Dropped anew where nothing changes: VRChat sends nothing new (a parameter goes out only when it changes), and the
        // values kept are the drop's. The first move after it counts whole.
        l.osc_value(t, ANCHOR_HOLD, 0.0);
        // While it follows the head VRChat says where the points are: dropped by the head, as the first time.
        let world = IDENTITY;
        tick(&mut l, &world, head, &mut t);
        l.osc_value(t, ANCHOR_HOLD, 1.0);
        for _ in 0..10 {
            l.step(&input(t, head, [0.0; 2], 0.0));
            t += 0.011;
        }
        let before = l.to_tracking;
        // (The reading of the move comes a turn later.)
        for _ in 0..2 {
            tick(&mut l, &compose(&moved_by([0.0, 0.0, 1.0]), &world), head, &mut t);
        }
        let moved = compose(&l.to_tracking, &inverse(&before));
        assert!(norm(sub(apply(&moved, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0])) < 0.01, "{:?}", apply(&moved, [0.0, 0.0, 0.0]));
    }

    /// Round 7 of batch 1130 M: the first anchor's receivers (Toolkit 0.5.6 to 0.5.9) are on a copy of N4N0's head: at the head
    /// bone, turned like the avatar's body (upright), not like the headset. Read as the headset's (before round 7), looking down at
    /// the stairs and turning the head from the body moved the world in the room; now neither does, the body turning in the room
    /// with the sticks at rest is no turn of the world, a step's height is the world's own, and a turn of the stick is the world's.
    #[test]
    fn the_first_anchor_is_read_upright_from_the_head_bone() {
        // The world's motion through the room, the body's heading in the room, the head (eyes) in the room.
        let readings = |world: &M34, body: f32, head: &M34| -> [f32; 8] {
            let (a0, b0) = ([0.0f32, 1.5, 0.0], [ANCHOR_BASELINE, 1.5, 0.0]);
            let (a, b) = (apply(world, a0), apply(world, b0));
            let bone = apply(head, [0.0, -0.1, 0.06]);
            let turn = geometry::rotation([0.0, 1.0, 0.0], body, [0.0; 3]);
            let mut out = [0.0; 8];
            for (k, point) in [a, b].iter().enumerate() {
                for i in 0..4 {
                    let o = [[0.0, 0.0, 0.0], [ANCHOR_SPACING, 0.0, 0.0], [0.0, ANCHOR_SPACING, 0.0], [0.0, 0.0, -ANCHOR_SPACING]][i];
                    out[4 * k + i] = anchor_reading(norm(sub(*point, add(bone, geometry::rotate(&turn, o)))), 1.0);
                }
            }
            out
        };
        let looking = |down: f32, aside: f32| -> M34 {
            let mut m = compose(&geometry::rotation([0.0, 1.0, 0.0], aside, [0.0; 3]), &geometry::rotation([1.0, 0.0, 0.0], -down, [0.0; 3]));
            m[1][3] = 1.6;
            m
        };
        let run = |tuning: Tuning| -> [f32; 3] {
            let mut l = Locomotion { tuning, ..Locomotion::default() };
            l.anchor.scale = Some(1.0);
            l.osc_value(0.0, ANCHOR_HOLD, 1.0);
            let mut t = 0.0f64;
            let mut worst = [0.0f32; 3];
            // Each reading comes a turn after VRChat made it, with the head and the body as they were then.
            let mut made: Option<(M34, f32, M34)> = None;
            let mut tick = |l: &mut Locomotion, world: &M34, body: f32, head: M34, turn: f32, t: &mut f64| {
                let (world_then, body_then, head_then) = made.replace((*world, body, head)).unwrap_or((*world, body, head));
                for (i, v) in readings(&world_then, body_then, &head_then).iter().enumerate() {
                    l.osc_value(*t, &anchor_name(AnchorFrame::Body, i), *v);
                }
                l.step(&input(*t, head, [0.0; 2], turn));
                *t += 0.011;
                // How far a point 2 m before the start is from where the world has it.
                norm(sub(apply(&l.to_tracking, [0.0, 0.0, -2.0]), apply(world, [0.0, 0.0, -2.0])))
            };
            // 1. The world still: the head looks down 35 degrees and 40 degrees aside, then the body turns 30 degrees in the room.
            let world = IDENTITY;
            for k in 0..=60 {
                let f = k as f32 / 60.0;
                worst[0] = worst[0].max(tick(&mut l, &world, 0.0, looking(0.6 * f, 0.7 * f), 0.0, &mut t));
            }
            for k in 0..=30 {
                worst[0] = worst[0].max(tick(&mut l, &world, 0.5 * k as f32 / 30.0, looking(0.6, 0.7), 0.0, &mut t));
            }
            // 2. Up three steps of 18 cm (the world goes down in the room), still looking down: once each step's reading came.
            let mut world = IDENTITY;
            for step in 1..=3 {
                world = moved_by([0.0, -0.18 * step as f32, 0.0]);
                for k in 0..10 {
                    let e = tick(&mut l, &world, 0.5, looking(0.6, 0.7), 0.0, &mut t);
                    if k > 0 {
                        worst[1] = worst[1].max(e);
                    }
                }
            }
            // 3. The turning stick turns the world 90 degrees about the head, the body still in the room.
            let head = looking(0.1, 0.5);
            for _ in 0..30 {
                tick(&mut l, &world, 0.5, head, 0.0, &mut t);
            }
            let start = world;
            for k in 1..=36 {
                let turned = compose(&turn_about(origin(&head), std::f32::consts::FRAC_PI_2 * k as f32 / 36.0), &start);
                worst[2] = worst[2].max(tick(&mut l, &turned, 0.5, head, 1.0, &mut t));
                world = turned;
            }
            for _ in 0..30 {
                worst[2] = worst[2].max(tick(&mut l, &world, 0.5, head, 0.0, &mut t));
            }
            worst
        };
        let before = run(Tuning { anchor_body_frame: false, ..Tuning::default() });
        assert!(before[0] > 0.5, "before round 7 the looks moved the world: {before:?}");
        let now = run(Tuning::default());
        assert!(now[0] < 0.01 && now[1] < 0.01 && now[2] < 0.03, "{now:?}");
    }

    #[test]
    fn a_taller_avatar_moves_the_world_faster_per_metre() {
        let mut l = Locomotion::default();
        l.read_player_height(Some(1.73));
        l.osc.eye_height = Some(1.73 * 0.93 * 2.0);
        assert!((l.world_scale() - 2.0).abs() < 1e-4);
    }

    /// The receivers' spacing comes out of the readings alone, for an avatar of any size and any place of the points, even with
    /// A dropped at the eyes (its four distances then say the spacing twice over).
    #[test]
    fn the_readings_say_the_avatar_s_size() {
        for size in [0.3f32, 1.0, 2.0, 6.0] {
            let s = ANCHOR_SPACING * size;
            for (a, b) in [([0.0f32, 0.0, 0.0], [0.6 * size, 0.0, 0.0]), ([0.4, -0.2, 1.1], [0.9, 0.1, 0.8]), ([-1.5, 0.3, 1.2], [-0.9, 0.3, 1.0])] {
                // Keep B on the baseline from A.
                let dir = sub(b, a);
                let b = add(a, scale(dir, ANCHOR_BASELINE * size / norm(dir)));
                let mut r = [0.0f32; 8];
                for (k, p) in [a, b].iter().enumerate() {
                    for i in 0..4 {
                        let o = [[0.0, 0.0, 0.0], [s, 0.0, 0.0], [0.0, s, 0.0], [0.0, 0.0, s]][i];
                        r[4 * k + i] = anchor_reading(norm(sub(*p, o)), size);
                    }
                }
                if r.iter().any(|v| *v <= 0.0) {
                    continue;
                }
                let got = anchor_spacing(r).expect("spacing");
                assert!((got - s).abs() < 2e-3 * size.max(1.0), "size {size}: {got} for {s}");
                let at = trilaterate(std::array::from_fn(|i| r[i]), got).unwrap();
                assert!(norm(sub(at, a)) < 5e-3 * size.max(1.0), "size {size}: {at:?} for {a:?}");
            }
        }
    }

    #[test]
    fn the_median_ignores_one_odd_line() {
        let m = median(&[[0.1, 0.0, 0.0], [0.12, 0.0, 0.01], [3.0, 1.0, 1.0]]).unwrap();
        assert!((m[0] - 0.12).abs() < 1e-6 && m[1] == 0.0 && (m[2] - 0.01).abs() < 1e-6);
    }

    /// VRChat turned 12 % more than the stick model says (the sandbox, 2026-11-14): the error found again on the signs
    /// teaches the turning speed, and the next turn of the same push comes out nearer.
    #[test]
    fn the_turning_speed_learns_from_lines_found_again() {
        let head = standing(0.0, 0.0, 0.0);
        let turn_for = |l: &mut Locomotion, from: f64| {
            let start = l.to_tracking;
            for k in 0..=30 {
                l.step(&input(from + k as f64 * 0.01, head, [0.0, 0.0], 1.0));
            }
            l.step(&input(from + 0.31, head, [0.0, 0.0], 0.0));
            // How far the world turned this time, radians.
            let a = geometry::axis(&geometry::compose(&l.to_tracking, &geometry::inverse(&start)), 0);
            a[2].atan2(a[0]).abs()
        };
        let mut l = Locomotion::default();
        let first = turn_for(&mut l, 0.0);
        // The lines were found 12 % further round.
        let error = 0.12 * first;
        let mut later = 0.0;
        for round in 0..6 {
            l.learn_turn(if round == 0 { error } else { 1.12 * first - later });
            l.learn([0.0; 3]);
            later = turn_for(&mut l, 10.0 * (round + 1) as f64);
        }
        assert!((later / first - 1.12).abs() < 0.03, "{first} then {later}: x{}", l.turn_gain);
        // A turn in steps is a step, whatever was learnt.
        let mut steps = Locomotion { turn_gain: 1.3, ..Locomotion::default() };
        steps.step(&Input { turn_in_steps: true, ..input(0.0, head, [0.0, 0.0], 0.0) });
        steps.step(&Input { turn_in_steps: true, ..input(0.01, head, [0.0, 0.0], 1.0) });
        let a = geometry::axis(&steps.to_tracking, 0);
        assert!((a[2].atan2(a[0]).abs() - TURN_STEP).abs() < 1e-4);
    }
}
