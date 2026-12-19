//! How well [`Locomotion`] follows VRChat's world, measured on recorded timelines (batch 2026-11-30, stream M).
//!
//! **A recording** is what the overlay saw, turn by turn ([`Record`], one JSON object a line): the head in SteamVR's
//! standing space and the sticks at each of its turns, what VRChat said over OSC (the avatar's `VelocityX`/`Y`/`Z`,
//! `Grounded`, its eye height, and its camera's pose `/usercamera/Pose` while the camera is out), and the harness's own
//! marks naming each part of a run ("walk", "turn", "room", "still"...). The overlay writes one when a development build
//! is started with `ORBITERS_WORLD_MOTION_RECORD` naming the file (`overlay/world_motion.rs`). [`run`] replays it into an
//! estimate and [`evaluate`] measures that estimate against the ground truth.
//!
//! **The ground truth** is VRChat's own camera. Opened and left alone, its panel stays where it is in SteamVR's space
//! (measured in the sandbox, 2026-11-13: under 1 mm through walking and snap turns), so its pose in the world, which
//! VRChat says over OSC, moves exactly as the play space moves through the world. Two constants are not said and are
//! fitted once a run, each on the parts of the run where VRChat's own rule fixes it, never on the estimate:
//! - the yaw between the world and the play space at the start: walking with the stick goes where the head faces (the
//!   parts marked `walk`),
//! - where the panel is in the room: a turn with the stick turns the play space about the player's head (`turn`),
//! - the world's scale (world metres a room metre) is the estimate's own: nothing outside VRChat measures it (walking in
//!   the room, VRChat sends no speed), so a wrong scale is not seen by this measure.
//!
//! **The error** at a moment is where the estimate has the world near the head against where it is: how far, in room
//! metres, a point of the world at the head is from where the estimate shows it, and the yaw between the two. That is what
//! a person sees of a capture held in the world: near them, off by that much, and turned by that much.

use crate::geometry::{self, add, apply, axis, compose, inverse, norm, origin, rotate, scale, sub, M34, V3};
use crate::motion::{Input, Locomotion, Tuning};
use serde::{Deserialize, Serialize};

/// One line of a recording. Times are seconds from the recording's start, on the overlay's monotonic clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Record {
    /// What was read once when it began: the person's height in VRChat's settings, and whether VRChat turns in steps.
    /// `desktop`: a desktop VRChat's run (a harness's, batch 2026-11-30 M round 3): no headset, the head stands still and the
    /// world is the room, so the anchor's scale is 1 (it is learnt from a headset's moves, which a desktop has none of).
    Start {
        t: f64,
        player_height: Option<f32>,
        steps: bool,
        #[serde(default)]
        desktop: bool,
    },
    /// One turn of the overlay: the head (standing space), the walking stick, the turning stick's side to side, and
    /// whether the sticks then moved something else than the player (SteamVR's dashboard up).
    Turn {
        t: f64,
        head: M34,
        walk: [f32; 2],
        turn: f32,
        menu: bool,
        /// A grip is held (VRChat's camera may be in a hand).
        #[serde(default)]
        grip: bool,
    },
    /// A value VRChat said over OSC, when the overlay got it (a pose's six values come as `<address>.0` to `.5`).
    Osc { t: f64, n: String, v: f32 },
    /// The harness's mark: a part of the run begins (`<kind> <words>`), or `end`.
    Mark { t: f64, text: String },
    /// Live translation's own estimate (a recording of a real session, batch 1130 M round 11): the world (anchor space) to the
    /// play space as the overlay had it this turn, and how it followed the world then (`eyes`, `head`, `none`, `waiting`).
    Mapped { t: f64, to_tracking: M34, follow: String },
    /// A translation placed or moved (anchor space; drawn at `to_tracking` of it): which line, its middle and axes, its width.
    Placed { t: f64, track: u64, pose: M34, width: f32 },
}

impl Record {
    pub fn t(&self) -> f64 {
        match self {
            Record::Start { t, .. } | Record::Turn { t, .. } | Record::Osc { t, .. } | Record::Mark { t, .. } | Record::Mapped { t, .. } | Record::Placed { t, .. } => *t,
        }
    }
}

/// A recording read from its lines; a line that is not a record is skipped (a recording cut short ends mid-line).
pub fn parse(text: &str) -> Vec<Record> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The camera's pose address, and its six values' names as the overlay forwards them.
pub const CAMERA_POSE: &str = "/usercamera/Pose";

/// A pose as VRChat's OSC says it (x, y, z metres; Euler x, y, z degrees, Unity's: left-handed, Y up, Z forward, turned
/// Z then X then Y) in right-handed axes with Z back, as SteamVR's (the overlay's `camera_reckon::unity_pose`).
pub fn unity_pose(v: [f32; 6]) -> M34 {
    let (x, y, z) = (v[3].to_radians(), v[4].to_radians(), v[5].to_radians());
    let rx = [[1.0, 0.0, 0.0], [0.0, x.cos(), -x.sin()], [0.0, x.sin(), x.cos()]];
    let ry = [[y.cos(), 0.0, y.sin()], [0.0, 1.0, 0.0], [-y.sin(), 0.0, y.cos()]];
    let rz = [[z.cos(), -z.sin(), 0.0], [z.sin(), z.cos(), 0.0], [0.0, 0.0, 1.0]];
    let r = mul3(&mul3(&ry, &rx), &rz);
    let s = |i: usize| if i == 2 { -1.0 } else { 1.0 };
    std::array::from_fn(|i| [r[i][0] * s(i) * s(0), r[i][1] * s(i) * s(1), r[i][2] * s(i) * s(2), v[i] * s(i)])
}

fn mul3(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// VRChat's camera in the world at a moment (right-handed, world metres).
#[derive(Clone, Copy, Debug)]
pub struct CameraSample {
    pub t: f64,
    pub pose: M34,
}

/// The camera's poses in a recording, its six values put together.
pub fn camera_samples(records: &[Record]) -> Vec<CameraSample> {
    let mut out = Vec::new();
    let mut parts: [Option<(f64, f32)>; 6] = [None; 6];
    for r in records {
        let Record::Osc { t, n, v } = r else { continue };
        let Some(i) = n.strip_prefix(CAMERA_POSE).and_then(|s| s.strip_prefix('.')).and_then(|s| s.parse::<usize>().ok()).filter(|i| *i < 6) else { continue };
        parts[i] = Some((*t, *v));
        if parts.iter().all(|p| p.is_some_and(|(at, _)| (at - t).abs() < 1e-3)) {
            let v: [f32; 6] = std::array::from_fn(|k| parts[k].expect("all there").1);
            out.push(CameraSample { t: *t, pose: unity_pose(v) });
            parts = [None; 6];
        }
    }
    out
}

/// What is estimated: VRChat's world in tracking space, from the start of the recording (anchor space to tracking space).
#[derive(Clone, Debug, Default)]
pub struct Track {
    /// At each turn: its time, the estimate, the head.
    pub turns: Vec<(f64, M34, M34)>,
    /// How the anchor went at the end (readings used, the fused filter's references and corrections), for reports.
    pub anchor: String,
    /// When the world's registration was lost (a let-go of the anchor within its reach, another scale): the lines are read again.
    pub lost: Vec<f64>,
    /// What was drawn each turn ([`Locomotion::display`]).
    pub shown: Vec<(f64, M34)>,
    /// The show delay learnt and applied at the end.
    pub delay: (f32, f32),
}

impl Track {
    /// The estimate at `t`: the last turn's at or before it.
    pub fn at(&self, t: f64) -> Option<(M34, M34)> {
        let i = self.turns.partition_point(|(at, _, _)| *at <= t);
        let i = i.checked_sub(1)?;
        Some((self.turns[i].1, self.turns[i].2))
    }
}

/// What the overlay's 3D view did before batch 2026-11-30: the turning stick alone, at the stick model's speed; walking,
/// jumps and the world's own movers not followed at all.
impl Tuning {
    /// The replay's comparison (batch 1227 round 6): the model as on main, and with the rest correction.
    pub fn variants_for_replay() -> [(&'static str, Tuning); 2] {
        [("old", Tuning { rest_fix: false, ..Tuning::default() }), ("rest", Tuning::default())]
    }
}

pub fn turn_only() -> Tuning {
    Tuning { walk: false, vertical: false, ..Tuning::before() }
}

/// The recording replayed into a [`Locomotion`] tuned so. `camera`: VRChat's camera poses are given to it as they came
/// (the fusion), else it estimates from the outside signals alone.
pub fn run(records: &[Record], tuning: Tuning, camera: bool) -> Track {
    let mut l = Locomotion::default();
    l.tuning = tuning;
    let mut steps = false;
    let mut track = Track::default();
    let mut pose: [Option<(f64, f32)>; 6] = [None; 6];
    for r in records {
        match r {
            Record::Start { player_height, steps: s, desktop, .. } => {
                l.read_player_height(*player_height);
                steps = *s;
                if *desktop {
                    l.anchor.scale = Some(1.0);
                    l.desktop = true;
                }
            }
            Record::Osc { t, n, v } => {
                if let Some(i) = n.strip_prefix(CAMERA_POSE).and_then(|s| s.strip_prefix('.')).and_then(|s| s.parse::<usize>().ok()).filter(|i| *i < 6) {
                    pose[i] = Some((*t, *v));
                    if camera && pose.iter().all(|p| p.is_some_and(|(at, _)| (at - t).abs() < 1e-3)) {
                        let v: [f32; 6] = std::array::from_fn(|k| pose[k].expect("all there").1);
                        l.camera(*t, unity_pose(v));
                        pose = [None; 6];
                        // What the camera corrected counts from its moment, not from the next turn.
                        if let Some(head) = track.turns.last().map(|turn| turn.2) {
                            track.turns.push((*t, l.to_tracking, head));
                        }
                    }
                } else {
                    let before = l.registration;
                    l.osc_value(*t, n, *v);
                    if l.registration != before {
                        track.lost.push(*t);
                    }
                }
            }
            Record::Turn { t, head, walk, turn, menu, grip } => {
                let before = l.registration;
                l.step(&Input { now: *t, head: *head, walk: *walk, turn: *turn, turn_in_steps: steps, menu_up: *menu, grip: *grip });
                if l.registration != before {
                    track.lost.push(*t);
                }
                track.turns.push((*t, l.to_tracking, *head));
                track.shown.push((*t, l.drawn()));
            }
            Record::Mark { .. } | Record::Mapped { .. } | Record::Placed { .. } => {}
        }
    }
    track.delay = (l.show_delay.learnt, l.show_delay.applied);
    if std::env::var_os("ORBITERS_SHOW_DELAY_SCORES").is_some() {
        let lo = l.show_delay.scores.iter().cloned().fold(f64::MAX, f64::min).max(1e-12);
        println!("show delay scores (x best) {:?}; turned {:.2}; head lead {:.0} ms", l.show_delay.scores.iter().map(|s| (s / lo * 100.0).round() / 100.0).collect::<Vec<_>>(), l.show_delay.turned, 1000.0 * l.anchor.lead);
    }
    track.anchor = format!(
        "anchor readings used {}, scale {:?} (VRChat's {:?}, the distances' {:?}, VRChat's doubted {}, last solve tried {:?} of {} taken), lead {:.0} ms; fused: {} corrections on {} references, {} movers, the largest {:.2} deg {:.0} mm",
        l.anchor.used,
        l.anchor.scale,
        l.vrchat_scale,
        l.fused.range.k.map(|k| 1.0 / k),
        l.scale_check.doubted,
        l.fused.range.last,
        l.fused.range.solves,
        1000.0 * l.anchor.lead,
        l.fused.updates,
        l.fused.references,
        l.fused.movers,
        l.fused.most_fix.0.to_degrees(),
        1000.0 * l.fused.most_fix.1
    );
    track
}

/// What a translation 2 m before the head did while nothing moved VRChat's world (the sticks at rest, VRChat saying the avatar
/// stands still, no menu): it should not move at all in the room (batch 1205, the owner's "moving my head around seems to move a
/// bit the 3D space"). How far it moved from one turn to the next (millimetres), by how fast the head turned then: slower than 10
/// degrees a second, 10 to 40, faster; and how many seconds of such stillness there were.
#[derive(Clone, Debug, Default)]
pub struct IdleDrift {
    pub slow: Vec<f32>,
    pub mid: Vec<f32>,
    pub fast: Vec<f32>,
    pub seconds: f64,
    /// Summed over the stillness (millimetres): what a translation drifted in all, and how much of it went with the head's turns.
    pub total_mm: f32,
}

impl IdleDrift {
    /// Millimetres a second of stillness, in all.
    pub fn per_second(&self) -> f32 {
        if self.seconds > 0.0 {
            self.total_mm / self.seconds as f32
        } else {
            0.0
        }
    }
}

/// [`IdleDrift`] of a mapping of the world to the play space at each turn (time, anchor space to tracking space, the head): the
/// overlay's own (its recording's `mapped`, [`mapped_track`]) or a replay's ([`run`]).
pub fn idle_drift(records: &[Record], turns: &[(f64, M34, M34)]) -> IdleDrift {
    // Which turns nothing moved the world in: the sticks at rest, VRChat's last speed about zero.
    let mut still_at: Vec<(f64, bool)> = Vec::new();
    let mut speed = [0.0f32; 3];
    for r in records {
        match r {
            Record::Osc { n, v, .. } => match n.as_str() {
                "VelocityX" => speed[0] = *v,
                "VelocityY" => speed[1] = *v,
                "VelocityZ" => speed[2] = *v,
                _ => {}
            },
            Record::Turn { t, walk, turn, menu, .. } => {
                let still = walk[0].hypot(walk[1]) < crate::motion::STICK_REST && turn.abs() < 0.2 && !*menu && norm(speed) < 0.05;
                still_at.push((*t, still));
            }
            _ => {}
        }
    }
    let still = |t: f64| {
        let i = still_at.partition_point(|(at, _)| *at <= t + 1e-9);
        i > 0 && still_at[i - 1].1
    };
    let mut out = IdleDrift::default();
    for w in turns.windows(2) {
        let ((t0, m0, h0), (t1, m1, h1)) = (&w[0], &w[1]);
        let dt = t1 - t0;
        if !(dt > 0.0 && dt < 0.1) || !still(*t0) || !still(*t1) {
            continue;
        }
        let ahead = {
            let z = axis(h1, 2);
            geometry::normalized([-z[0], 0.0, -z[2]])
        };
        let p = add(origin(h1), scale(ahead, 2.0));
        let moved = 1000.0 * norm(sub(apply(m1, apply(&inverse(m0), p)), p));
        let (z0, z1) = (axis(h0, 2), axis(h1, 2));
        let turning = geometry::dot(z0, z1).clamp(-1.0, 1.0).acos().to_degrees() / dt as f32;
        out.seconds += dt;
        out.total_mm += moved;
        match turning {
            x if x < 10.0 => out.slow.push(moved),
            x if x <= 40.0 => out.mid.push(moved),
            _ => out.fast.push(moved),
        }
    }
    out
}

/// The overlay's own mapping as it recorded it (`mapped`), each with the head of its turn.
pub fn mapped_track(records: &[Record]) -> Vec<(f64, M34, M34)> {
    let mut head: Option<M34> = None;
    let mut out = Vec::new();
    for r in records {
        match r {
            Record::Turn { head: h, .. } => head = Some(*h),
            Record::Mapped { t, to_tracking, .. } => {
                if let Some(h) = head {
                    out.push((*t, *to_tracking, h));
                }
            }
            _ => {}
        }
    }
    out
}

/// How many of a walk's first camera samples fix the yaw (about 0.2 s, half a metre to a metre).
const YAW_FROM_SAMPLES: usize = 8;

/// The recording with N4N0's world anchor readings added as the avatar would have sent them (SIMULATED: a measure of the fusion's
/// mechanics on real motion, not of VRChat): the two points dropped at the head at the first camera sample, carried with the world
/// by the camera's truth, read from the head `late` seconds before each reading comes (VRChat's frame and OSC). Room metres an
/// N4N0 unit `unit`. Its receivers are the headset's (at the eyes, turned like the head): the second anchor's
/// ([`crate::motion::AnchorFrame::Eyes`]).
pub fn with_simulated_anchor(records: &[Record], truth: &Truth, late: f64, unit: f32) -> Vec<Record> {
    use crate::motion::{anchor_name, AnchorFrame, ANCHOR_BASELINE, ANCHOR_SPACING};
    let heads: Vec<(f64, M34)> = records.iter().filter_map(|r| if let Record::Turn { t, head, .. } = r { Some((*t, *head)) } else { None }).collect();
    let head_at = |t: f64| heads[heads.partition_point(|(at, _)| *at <= t).saturating_sub(1)].1;
    if truth.samples.is_empty() {
        return records.to_vec();
    }
    // The drop: where the points were at its sample, as the service drops it anew near the receivers' edge.
    let drop_at = |i: usize, head: &M34| (i, origin(head), add(origin(head), scale(axis(head, 0), ANCHOR_BASELINE * unit)));
    let mut drop: Option<(usize, V3, V3)> = None;
    let mut pending: Option<f64> = None;
    let mut out = Vec::with_capacity(records.len() * 2);
    for r in records {
        out.push(r.clone());
        let Record::Turn { t, .. } = r else { continue };
        let Some(i) = sample_before(&truth.samples, *t) else { continue };
        let head = head_at(*t - late);
        if pending.is_some_and(|at| *t >= at) {
            pending = None;
            drop = Some(drop_at(i, &head_at(*t)));
            out.push(Record::Osc { t: *t, n: crate::motion::ANCHOR_HOLD.into(), v: 1.0 });
        }
        if pending.is_some() {
            continue;
        }
        if drop.is_none() {
            out.push(Record::Osc { t: *t, n: crate::motion::ANCHOR_HOLD.into(), v: 1.0 });
        }
        let (i0, a0, b0) = *drop.get_or_insert_with(|| drop_at(i, &head));
        let (a, b) = (truth.carry(i0, i, a0), truth.carry(i0, i, b0));
        let mut values = [0.0f32; 8];
        for (k, point) in [a, b].iter().enumerate() {
            for j in 0..4 {
                let o = [[0.0, 0.0, 0.0], [ANCHOR_SPACING, 0.0, 0.0], [0.0, ANCHOR_SPACING, 0.0], [0.0, 0.0, -ANCHOR_SPACING]][j];
                let at = apply(&head, scale(o, unit));
                values[4 * k + j] = crate::motion::anchor_reading(norm(sub(*point, at)) / unit, 1.0);
            }
        }
        for (n, v) in values.iter().enumerate() {
            out.push(Record::Osc { t: *t, n: anchor_name(AnchorFrame::Eyes, n), v: *v });
        }
        if values.iter().any(|v| *v < crate::motion::ANCHOR_EDGE) {
            // As the service does: let go, held 60 ms later where the head is then (marked when it comes: see below).
            out.push(Record::Osc { t: *t, n: crate::motion::ANCHOR_HOLD.into(), v: 0.0 });
            pending = Some(*t + 0.06);
        }
    }
    out
}

/// A part of a run between two marks.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: String,
    pub text: String,
    pub from: f64,
    pub to: f64,
}

pub fn parts(records: &[Record]) -> Vec<Part> {
    let marks: Vec<(f64, &str)> = records.iter().filter_map(|r| if let Record::Mark { t, text } = r { Some((*t, text.as_str())) } else { None }).collect();
    let end = records.last().map_or(0.0, Record::t);
    marks
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| *text != "end")
        .map(|(i, (t, text))| Part { kind: text.split_whitespace().next().unwrap_or("").to_string(), text: text.to_string(), from: *t, to: marks.get(i + 1).map_or(end, |m| m.0) })
        .collect()
}

/// A similarity: `x ↦ s·R·x + T`.
#[derive(Clone, Copy, Debug)]
struct Similar {
    s: f32,
    r: M34,
}

impl Similar {
    fn apply(&self, x: V3) -> V3 {
        add(scale(rotate(&self.r, x), self.s), origin(&self.r))
    }
    fn undo(&self, y: V3) -> V3 {
        let r = inverse(&[[self.r[0][0], self.r[0][1], self.r[0][2], 0.0], [self.r[1][0], self.r[1][1], self.r[1][2], 0.0], [self.r[2][0], self.r[2][1], self.r[2][2], 0.0]]);
        scale(rotate(&r, sub(y, origin(&self.r))), 1.0 / self.s)
    }
}

/// A rotation's turn about +Y, radians (what it does to +Z, levelled).
fn yaw_of(m: &M34) -> f32 {
    let z = axis(m, 2);
    z[0].atan2(z[2])
}

fn yaw(angle: f32) -> M34 {
    geometry::rotation([0.0, 1.0, 0.0], angle, [0.0; 3])
}

fn rotation_only(m: &M34) -> M34 {
    [[m[0][0], m[0][1], m[0][2], 0.0], [m[1][0], m[1][1], m[1][2], 0.0], [m[2][0], m[2][1], m[2][2], 0.0]]
}

fn wrap(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

/// The truth's constants, and how they were found.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Fit {
    /// The play space's yaw in the world at the first camera sample, radians.
    pub yaw0: f32,
    /// Where the camera's panel is in the room (x, z), metres.
    pub panel: [f32; 2],
    /// World metres a room metre.
    pub scale: f32,
    pub yaw_from: usize,
    pub panel_from: usize,
    /// Where the scale came from (the estimate's own).
    pub scale_from: String,
}

/// The ground truth of a run: VRChat's world in tracking space at each camera sample, from the first.
pub struct Truth {
    pub fit: Fit,
    samples: Vec<CameraSample>,
    /// The panel's rotation in the room (from the first sample and the fitted yaw).
    panel_rotation: M34,
}

impl Truth {
    /// World from tracking at sample `i`.
    fn world(&self, i: usize) -> Similar {
        let c = &self.samples[i].pose;
        let r = compose(&rotation_only(c), &transposed(&self.panel_rotation));
        let p = [self.fit.panel[0], 0.0, self.fit.panel[1]];
        let t = sub(origin(c), scale(rotate(&r, p), self.fit.scale));
        let mut m = r;
        for k in 0..3 {
            m[k][3] = t[k];
        }
        Similar { s: self.fit.scale, r: m }
    }

    /// Where a point of the room at sample `a` is in the room at sample `b`, following the world.
    fn carry(&self, a: usize, b: usize, x: V3) -> V3 {
        self.world(b).undo(self.world(a).apply(x))
    }

    pub fn samples(&self) -> &[CameraSample] {
        &self.samples
    }
}

fn transposed(m: &M34) -> M34 {
    [[m[0][0], m[1][0], m[2][0], 0.0], [m[0][1], m[1][1], m[2][1], 0.0], [m[0][2], m[1][2], m[2][2], 0.0]]
}

/// The camera sample nearest `t` at or after it, and nearest at or before it.
fn sample_after(samples: &[CameraSample], t: f64) -> Option<usize> {
    let i = samples.partition_point(|s| s.t < t);
    (i < samples.len()).then_some(i)
}
fn sample_before(samples: &[CameraSample], t: f64) -> Option<usize> {
    samples.partition_point(|s| s.t <= t).checked_sub(1)
}

/// Fits the truth's constants on the parts of the run where VRChat's rules fix them.
pub fn truth(records: &[Record]) -> Option<Truth> {
    let samples = camera_samples(records);
    if samples.len() < 2 {
        return None;
    }
    let parts = parts(records);
    let heads: Vec<(f64, M34)> = records.iter().filter_map(|r| if let Record::Turn { t, head, .. } = r { Some((*t, *head)) } else { None }).collect();
    let head_at = |t: f64| -> Option<M34> {
        let i = heads.partition_point(|(at, _)| *at <= t).checked_sub(1)?;
        Some(heads[i].1)
    };
    let mut fit = Fit { scale: 1.0, ..Fit::default() };
    // The scale: what the estimate takes (the avatar's eye height against the person's height, else 1). Nothing outside VRChat
    // measures it otherwise: walking in the room, VRChat sends no speed (the sandbox, 2026-11-30). So the errors are in room
    // metres at the estimate's own scale: a wrong scale is not measured here.
    let mut l = Locomotion::default();
    for r in records {
        match r {
            Record::Start { player_height, .. } => l.read_player_height(*player_height),
            Record::Osc { t, n, v } => l.osc_value(*t, n, *v),
            _ => {}
        }
    }
    fit.scale = l.world_scale();
    fit.scale_from = "the estimate's (eye height and player height, else 1)".into();
    let c0 = rotation_only(&samples[0].pose);
    // The yaw: a walk forward moves the world against where the head faces. Each walk's camera displacement, in the frame of
    // the first sample's camera turned by the yaw, must point where the head's forward points.
    let (mut sin, mut cos) = (0.0f32, 0.0f32);
    for p in parts.iter().filter(|p| p.kind == "walk") {
        let (Some(a), Some(end), Some(head)) = (sample_before(&samples, p.from + 0.05), sample_before(&samples, p.to - 0.02), head_at(p.from + 0.05)) else { continue };
        // The walk's first samples only (its first metre or so): a walk that met a wall slides along it after.
        let b = end.min(a + YAW_FROM_SAMPLES);
        if b <= a {
            continue;
        }
        // In room axes up to the yaw: R_ct = Ry(yaw0)^T C0; R_w(b)^T = R_ct C(b)^T: the room displacement is Ry(-yaw0) u.
        let cb = rotation_only(&samples[b].pose);
        let u = rotate(&compose(&c0, &transposed(&cb)), sub(origin(&samples[a].pose), origin(&samples[b].pose)));
        if u[0].hypot(u[2]) < 0.1 {
            continue;
        }
        // Where the world goes in the room: against the head's forward (-Z), i.e. along +Z of the head, levelled.
        let back = axis(&head, 2);
        let want = back[0].atan2(back[2]);
        let got = u[0].atan2(u[2]);
        // Ry(-yaw0) turns `got` to `want`: a rotation about +Y by -yaw0 adds -yaw0 to atan2(x, z).
        let d = wrap(got - want);
        sin += d.sin();
        cos += d.cos();
        fit.yaw_from += 1;
    }
    if fit.yaw_from == 0 {
        return None;
    }
    fit.yaw0 = sin.atan2(cos);
    let panel_rotation = compose(&transposed(&yaw(fit.yaw0)), &c0);
    let mut truth = Truth { fit, samples, panel_rotation };
    // The panel: a turn turns the room about the head. For each turn, the head where it was (room) is carried by the truth
    // to where it is after: that must be the head. The carried point is affine in the panel's place: solved for it.
    let (mut ata, mut atb) = ([[0.0f64; 2]; 2], [0.0f64; 2]);
    for p in parts.iter().filter(|p| p.kind == "turn") {
        let (Some(a), Some(b), Some(h)) = (sample_before(&truth.samples, p.from + 0.05), sample_before(&truth.samples, p.to - 0.02), head_at(p.from + 0.05)) else { continue };
        if b <= a {
            continue;
        }
        let h = origin(&h);
        // f(panel) = carry(a, b, h) - h = A panel + c: probe it at three places.
        let at = |x: f32, z: f32, truth: &mut Truth| {
            truth.fit.panel = [x, z];
            sub(truth.carry(a, b, h), h)
        };
        let f0 = at(0.0, 0.0, &mut truth);
        let fx = sub(at(1.0, 0.0, &mut truth), f0);
        let fz = sub(at(0.0, 1.0, &mut truth), f0);
        for (row, want) in [(0usize, -f0[0]), (2usize, -f0[2])] {
            let g = [fx[row] as f64, fz[row] as f64];
            for i in 0..2 {
                for j in 0..2 {
                    ata[i][j] += g[i] * g[j];
                }
                atb[i] += g[i] * want as f64;
            }
        }
        truth.fit.panel_from += 1;
    }
    let det = ata[0][0] * ata[1][1] - ata[0][1] * ata[1][0];
    truth.fit.panel = if truth.fit.panel_from > 0 && det.abs() > 1e-9 {
        [((atb[0] * ata[1][1] - atb[1] * ata[0][1]) / det) as f32, ((ata[0][0] * atb[1] - ata[1][0] * atb[0]) / det) as f32]
    } else {
        // No turn: the panel at the first head, which only matters for turns.
        let h = head_at(truth.samples[0].t).map_or([0.0; 3], |h| origin(&h));
        [h[0], h[2]]
    };
    Some(truth)
}

/// The error of an estimate at a moment.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Error {
    /// Room metres: a point of the world at the head, where the estimate has it against where it is. Level and up.
    pub level_m: f32,
    pub up_m: f32,
    /// Degrees of yaw between the two.
    pub yaw_deg: f32,
}

/// What a part of a run did, and how far the estimate went wrong in it (from the part's start) and in all (from the run's).
#[derive(Clone, Debug, Serialize)]
pub struct PartReport {
    pub text: String,
    /// How far the world moved through the room in it (room metres, at the head) and turned (degrees), by the truth.
    pub moved_m: f32,
    pub turned_deg: f32,
    pub within: Error,
    pub since_start: Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub fit: Fit,
    pub camera_samples: usize,
    pub parts: Vec<PartReport>,
    /// At the end of the run, from its start.
    pub end: Error,
    /// The largest error from the start over the run, and the sum of the parts' own errors.
    pub worst: Error,
    pub moved_m: f32,
    pub turned_deg: f32,
}

fn error_between(truth: &Truth, track: &Track, a: usize, b: usize) -> Option<Error> {
    let (ta, tb) = (truth.samples[a].t, truth.samples[b].t);
    let ((ea, _), (eb, head)) = (track.at(ta)?, track.at(tb)?);
    let h = origin(&head);
    // A point of the world at the head at b: where it was in the room at a (the truth), carried by the estimate to b.
    let was = truth.carry(b, a, h);
    let shown = apply(&compose(&eb, &inverse(&ea)), was);
    let d = sub(shown, h);
    // The yaw: the estimate's turn from a to b against the truth's.
    let est = yaw_of(&compose(&eb, &inverse(&ea)));
    // The room at a to the room at b, following the world: its rotation's yaw.
    let true_turn = yaw_of(&compose(&transposed(&rotation_only(&truth.world(b).r)), &rotation_only(&truth.world(a).r)));
    Some(Error { level_m: d[0].hypot(d[2]), up_m: d[1].abs(), yaw_deg: wrap(est - true_turn).to_degrees().abs() })
}

/// The estimate in `track` against the truth, part by part and over the run.
pub fn evaluate(records: &[Record], truth: &Truth, track: &Track) -> Report {
    let n = truth.samples.len();
    let mut reports = Vec::new();
    let (mut moved, mut turned) = (0.0f32, 0.0f32);
    for p in parts(records) {
        let (Some(a), Some(b)) = (sample_before(&truth.samples, p.from).or_else(|| sample_after(&truth.samples, p.from)), sample_before(&truth.samples, p.to - 0.02)) else { continue };
        if b <= a {
            continue;
        }
        let Some(head) = track.at(truth.samples[b].t).map(|(_, h)| origin(&h)) else { continue };
        let m = norm(sub(truth.carry(b, a, head), head));
        let wa = truth.world(a);
        let wb = truth.world(b);
        let t = wrap(yaw_of(&compose(&transposed(&rotation_only(&wb.r)), &rotation_only(&wa.r)))).to_degrees().abs();
        moved += m;
        turned += t;
        let within = error_between(truth, track, a, b).unwrap_or_default();
        let since_start = error_between(truth, track, 0, b).unwrap_or_default();
        reports.push(PartReport { text: p.text, moved_m: m, turned_deg: t, within, since_start });
    }
    let mut worst = Error::default();
    for b in 1..n {
        if let Some(e) = error_between(truth, track, 0, b) {
            worst.level_m = worst.level_m.max(e.level_m);
            worst.up_m = worst.up_m.max(e.up_m);
            worst.yaw_deg = worst.yaw_deg.max(e.yaw_deg);
        }
    }
    Report { fit: truth.fit.clone(), camera_samples: n, parts: reports, end: error_between(truth, track, 0, n - 1).unwrap_or_default(), worst, moved_m: moved, turned_deg: turned }
}

#[cfg(test)]
mod tests {
    /// Batch 1227 round 6: every turn replayed (`ORBITERS_TRANSLATION_RECORDS`, `;`-separated) written to
    /// `ORBITERS_REPLAY_DUMP/<recording>-<variant>.csv` (moment, the world's heading as shown, degrees), for the old model and with
    /// the rest correction, to be scored against the filmed board (vr-sandbox/translate/truth.py).
    #[test]
    #[ignore]
    fn replayed_turns_dump() {
        let (Some(paths), Some(out)) = (std::env::var_os("ORBITERS_TRANSLATION_RECORDS"), std::env::var_os("ORBITERS_REPLAY_DUMP")) else { return };
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).expect("the dump folder");
        for path in paths.to_string_lossy().split(';').filter(|p| !p.is_empty()) {
            let records = super::parse(&std::fs::read_to_string(path).expect("the recording"));
            let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
            for (variant, tuning) in super::Tuning::variants_for_replay() {
                let track = super::run(&records, tuning, false);
                let mut text = String::from("t,heading_deg\n");
                for (t, m) in &track.shown {
                    text += &format!("{t:.6},{:.5}\n", crate::motion::heading(m).to_degrees());
                }
                println!("{name} {variant}: delay learnt {:.0} ms, applied {:.0} ms", 1000.0 * track.delay.0, 1000.0 * track.delay.1);
                std::fs::write(out.join(format!("{name}-{variant}.csv")), text).expect("written");
                println!("{name} {variant}: {} turns", track.turns.len());
            }
        }
    }

    /// Batch 1227 round 6: a run of the simulated session with several stick turns (fast and slow, both ways, 90 and 180 degrees)
    /// at VRChat's `hz`, its overlay turns and readings as recorded, and what the world truly was at each turn.
    fn turning_session(hz: f64) -> (Vec<Record>, Vec<(f64, M34)>) {
        use crate::anchor_sim::{run_real, Real};
        const TURNS: &[(f64, f64, f32)] = &[(3.0, 3.5, 1.0), (5.0, 5.5, -1.0), (7.0, 8.0, 1.0), (9.5, 10.5, 0.63), (12.0, 12.6, -1.0), (14.0, 14.5, 1.0)];
        let e = run_real(&Real { vrchat_hz: hz, reading_hz: hz.min(48.0), turns: TURNS, ..Real::his() }, 17.0);
        (e.records, e.true_world)
    }

    /// The eyes anchor's distances among a recording's values.
    fn is_reading(n: &str) -> bool {
        use crate::motion::{ANCHOR_AVATAR, ANCHOR_HOLD, ANCHOR_PREFIX, TRACKING_SCALE};
        n.starts_with(ANCHOR_PREFIX) && n != ANCHOR_HOLD && n != ANCHOR_AVATAR && n != TRACKING_SCALE
    }

    /// When the turning stick was pushed (from, to), from the recording's turns.
    fn pushes(records: &[Record]) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut from = None;
        for r in records {
            if let Record::Turn { t, turn, .. } = r {
                match (turn.abs() > 0.05, from) {
                    (true, None) => from = Some(*t),
                    (false, Some(f)) => {
                        out.push((f, *t));
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// The readings of a recording made worse: `kind` 0 as they are, 1 none from 0.2 s into each push to 0.6 s after it, 2 every
    /// one 100 ms late, 3 VRChat stalling 100 ms every 0.6 s (what came meanwhile arrives at once), 4 from each push's end for a
    /// second what the same receiver said a second before (another place, another sign with the same word).
    fn worse(records: &[Record], kind: u32) -> Vec<Record> {
        let pushed = pushes(records);
        let mut said: std::collections::HashMap<String, Vec<(f64, f32)>> = Default::default();
        let mut out: Vec<Record> = Vec::new();
        for r in records {
            let Record::Osc { t, n, v } = r else {
                out.push(r.clone());
                continue;
            };
            if !is_reading(n) {
                out.push(r.clone());
                continue;
            }
            said.entry(n.clone()).or_default().push((*t, *v));
            match kind {
                1 if pushed.iter().any(|(a, b)| *t >= a + 0.2 && *t <= b + 0.6) => {}
                2 => out.push(Record::Osc { t: t + 0.1, n: n.clone(), v: *v }),
                3 => {
                    let k = (t / 0.6).floor() * 0.6;
                    out.push(Record::Osc { t: if *t < k + 0.1 { k + 0.1 } else { *t }, n: n.clone(), v: *v });
                }
                4 if pushed.iter().any(|(_, b)| *t >= *b && *t <= b + 1.0) => {
                    let before = said[n].iter().rev().find(|(at, _)| *at <= t - 1.0).map_or(*v, |s| s.1);
                    out.push(Record::Osc { t: *t, n: n.clone(), v: before });
                }
                _ => out.push(r.clone()),
            }
        }
        out.sort_by(|a, b| a.t().total_cmp(&b.t()));
        out
    }

    /// How a variant's shown world did against the truth: the largest yaw error 0.3 s or more after a push (degrees), and the
    /// largest change of that error from one turn to the next while the stick rests (what the eye sees move); up to the first
    /// registration lost.
    fn against_truth(records: &[Record], truth: &[(f64, M34)], tuning: Tuning, trace: bool) -> (f32, f32) {
        let track = run(records, tuning, false);
        // A registration lost re-places the world on purpose (what was placed is carried or hidden): scored up to it.
        let until = track.lost.first().copied().unwrap_or(f64::INFINITY);
        let pushed = pushes(records);
        let at_rest = |t: f64| !pushed.iter().any(|(a, b)| t >= *a && t < b + 0.3) && t > 2.0;
        let mut truth_at = truth.iter().peekable();
        let (mut settled, mut step, mut last): (f32, f32, Option<f32>) = (0.0, 0.0, None);
        for (t, shown) in track.shown.iter().take_while(|(t, _)| *t < until) {
            while truth_at.peek().is_some_and(|(at, _)| at < t) {
                truth_at.next();
            }
            let Some((at, real)) = truth_at.peek() else { break };
            if (at - t).abs() > 1e-9 {
                continue;
            }
            let err = wrap(crate::motion::heading(shown) - crate::motion::heading(real)).to_degrees();
            if trace && ((t * 20.0).round() - t * 20.0).abs() < 0.006 {
                println!("  {t:.2} err {err:+.2} delay {:?}", track.delay);
            }
            if at_rest(*t) {
                settled = settled.max(err.abs());
                if let Some(l) = last {
                    step = step.max(wrap((err - l).to_radians()).to_degrees().abs());
                }
                last = Some(err);
            } else {
                last = None;
            }
        }
        (settled, step)
    }

    /// Batch 1227 round 6: the rest correction (the anchor's readings placing each turn where VRChat showed it) leaves a world no
    /// worse than the old model's when its readings are dropped, late, stalled or false, with VRChat at 17, 72 or 90 frames a
    /// second: at rest after every turn within 0.25 degree of the old model's error, and no step the old model does not make.
    #[test]
    fn bad_readings_leave_the_rest_correction_no_worse_than_the_old_model() {
        let (old, rest) = (Tuning { rest_fix: false, ..Tuning::default() }, Tuning::default());
        for hz in [17.0, 72.0, 90.0] {
            let (records, truth) = turning_session(hz);
            assert!(pushes(&records).len() >= 6, "the turns are in the run");
            for kind in 0..5 {
                let records = worse(&records, kind);
                let trace = std::env::var("ORBITERS_REST_TRACE").is_ok_and(|v| v == format!("{hz}-{kind}"));
                let (o, r) = (against_truth(&records, &truth, old, trace), against_truth(&records, &truth, rest, trace));
                println!("{hz} Hz, readings {kind}: old settled {:.2} step {:.3}, rest settled {:.2} step {:.3}", o.0, o.1, r.0, r.1);
                // Where the old model itself loses the world (dropped, late or false readings: tens of degrees, its own finding),
                // the rest correction is held to it within a few degrees; elsewhere within a quarter degree and its steps.
                let (settled, step) = if o.0 > 20.0 { (5.0, 5.0) } else { (0.25, 0.12) };
                assert!(r.0 <= o.0 + settled, "{hz} Hz, readings {kind}: settled {r:?} against the old model's {o:?}");
                assert!(r.1 <= o.1 + step, "{hz} Hz, readings {kind}: steps {r:?} against the old model's {o:?}");
            }
        }
    }

    /// Batch 1227 (translate fixes): every turn this build replays from recordings (`ORBITERS_TRANSLATION_RECORDS`, `;`-separated),
    /// printed as a digest per recording and the largest yaw/position of the world it gave, so two builds can be compared line for
    /// line (the fixes must leave every turn where it was).
    /// `cargo test -p orbiters-translate --lib replayed_turns_digest -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn replayed_turns_digest() {
        use std::hash::{Hash, Hasher};
        let Some(paths) = std::env::var_os("ORBITERS_TRANSLATION_RECORDS") else { return };
        for path in paths.to_string_lossy().split(';').filter(|p| !p.is_empty()) {
            let records = super::parse(&std::fs::read_to_string(path).expect("the recording"));
            for camera in [false, true] {
                // The movement model's cost a turn (best of 5; the turns' records only, as the overlay steps it each turn).
                let best = (0..5)
                    .map(|_| {
                        let t0 = std::time::Instant::now();
                        std::hint::black_box(super::run(&records, super::Tuning::default(), camera));
                        t0.elapsed().as_secs_f64()
                    })
                    .fold(f64::MAX, f64::min);
                let track = super::run(&records, super::Tuning::default(), camera);
                println!("cost {path} camera {camera}: {:.2} us a turn", 1e6 * best / track.turns.len().max(1) as f64);
                let mut h = std::collections::hash_map::DefaultHasher::new();
                let mut far = 0.0f32;
                for (t, a, b) in &track.turns {
                    t.to_bits().hash(&mut h);
                    for m in [a, b] {
                        for row in m.iter() {
                            for v in row.iter() {
                                v.to_bits().hash(&mut h);
                            }
                            far = far.max(row[3].abs());
                        }
                    }
                }
                println!("{path} camera {camera}: {} turns, digest {:016x}, farthest {far:.4} m, anchor report {}, registration lost at {:?}", track.turns.len(), h.finish(), track.anchor.len(), track.lost);
            }
        }
    }

    /// Batch 1205: his "Record two minutes" file (`ORBITERS_TRANSLATION_RECORD=<translation-record-*.jsonl>`): what his overlay
    /// did live (its `mapped`) against this build's estimate on the same values, while nothing moved the world.
    /// `cargo test -p orbiters-translate --lib his_translation_recording -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn his_translation_recording_is_measured() {
        let Some(path) = std::env::var_os("ORBITERS_TRANSLATION_RECORD") else { return };
        let records = super::parse(&std::fs::read_to_string(path).expect("the recording"));
        let live = super::idle_drift(&records, &super::mapped_track(&records));
        let replayed = super::run(&records, super::Tuning::default(), false);
        let now = super::idle_drift(&records, &replayed.turns);
        for (label, d) in [("live, as recorded", &live), ("replayed through this build", &now)] {
            let s = |v: &[f32]| crate::anchor_sim::stats(v);
            println!(
                "{label:<28} {:.1} s still: {:.0} mm/s; per turn median/p95 mm: head still {:?}, turning 10-40 deg/s {:?}, faster {:?}",
                d.seconds,
                d.per_second(),
                s(&d.slow),
                s(&d.mid),
                s(&d.fast)
            );
        }
    }

    /// The measure: a mapping that turns with the head while nothing moves (what a reading read with the head of the wrong moment
    /// does) is seen, in the turns with the head turning, and a mapping that stays put is not.
    #[test]
    fn a_drift_with_the_head_s_turns_is_seen_and_a_still_world_is_not() {
        use crate::geometry::IDENTITY;
        use crate::motion::turn_about;
        let mut records = Vec::new();
        let (mut drifting, mut still) = (Vec::new(), Vec::new());
        for i in 0..100 {
            let t = i as f64 * 0.01;
            let yaw = (0.8 * (3.0 * t).sin()) as f32;
            let head = crate::geometry::rotation([0.0, 1.0, 0.0], yaw, [0.0, 1.6, 0.0]);
            records.push(super::Record::Turn { t, head, walk: [0.0; 2], turn: 0.0, menu: false, grip: false });
            drifting.push((t, turn_about([0.0, 1.6, 0.0], 0.05 * yaw), head));
            still.push((t, IDENTITY, head));
        }
        let d = super::idle_drift(&records, &drifting);
        let s = super::idle_drift(&records, &still);
        assert!(d.seconds > 0.9 && s.seconds > 0.9);
        assert!(s.total_mm < 1e-3, "{}", s.total_mm);
        assert!(d.per_second() > 100.0, "{}", d.per_second());
        assert!(!d.fast.is_empty() && crate::anchor_sim::stats(&d.fast).0 > crate::anchor_sim::stats(&d.slow).0);
    }

    use super::*;
    use crate::motion::IDENTITY_TUNING;

    /// A run made up: the world turned and walked as VRChat does; the camera's panel fixed in the room; its world poses as
    /// VRChat would say them. The fitted truth finds the constants back, and a perfect estimate has no error.
    fn made_up(rate: f32) -> Vec<Record> {
        made_up_saying(rate, 1.0)
    }

    /// The same, VRChat's speed over OSC `said` times the real one.
    fn made_up_saying(rate: f32, said: f32) -> Vec<Record> {
        // World from room: yaw psi, scale s, at T. The panel in the room at (0.4, 1.2, -0.3), turned 20 degrees, tipped 10.
        let s = 1.3f32;
        let panel = compose(&geometry::rotation([0.0, 1.0, 0.0], 0.35, [0.4, 1.2, -0.3]), &geometry::rotation([1.0, 0.0, 0.0], 0.17, [0.0; 3]));
        let mut psi = 0.7f32;
        let mut t_w = [3.0f32, 0.5, -2.0];
        let head = geometry::rotation([0.0, 1.0, 0.0], -0.4, [0.1, 1.6, 0.2]);
        // The eye height that makes the scale 1.3 for a person of 1.7 m (`Locomotion::world_scale`).
        let mut out = vec![Record::Start { t: 0.0, player_height: Some(1.7), steps: false, desktop: false }, Record::Osc { t: 0.0, n: crate::motion::EYE_HEIGHT.into(), v: 1.3 * 0.93 * 1.7 }];
        let dt = 1.0 / 90.0;
        let mut t = 0.0f64;
        let push = |out: &mut Vec<Record>, t: f64, psi: f32, t_w: V3, walk: [f32; 2], turn: f32| {
            out.push(Record::Turn { t, head, walk, turn, menu: false, grip: false });
            // The camera in the world: W ∘ panel, as Unity says it.
            let r = compose(&yaw(psi), &rotation_only(&panel));
            let p = add(scale(rotate(&yaw(psi), origin(&panel)), s), t_w);
            // Back to Unity's axes and Euler angles (Y X Z): from the right-handed matrix, flip Z.
            let f = |i: usize| if i == 2 { -1.0 } else { 1.0 };
            let u: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| r[i][j] * f(i) * f(j)));
            // R = Ry Rx Rz: x = asin(-u[1][2]), y = atan2(u[0][2], u[2][2]), z = atan2(u[1][0], u[1][1]).
            let ex = (-u[1][2]).asin();
            let ey = u[0][2].atan2(u[2][2]);
            let ez = u[1][0].atan2(u[1][1]);
            let v = [p[0], p[1], -p[2], ex.to_degrees(), ey.to_degrees(), ez.to_degrees()];
            for (k, value) in v.iter().enumerate() {
                out.push(Record::Osc { t, n: format!("{CAMERA_POSE}.{k}"), v: *value });
            }
        };
        let forward_room = scale(axis(&head, 2), -1.0);
        let forward_room = geometry::normalized([forward_room[0], 0.0, forward_room[2]]);
        out.push(Record::Mark { t, text: "still".into() });
        for _ in 0..45 {
            push(&mut out, t, psi, t_w, [0.0; 2], 0.0);
            t += dt as f64;
        }
        out.push(Record::Mark { t, text: "walk forward".into() });
        for _ in 0..180 {
            // 2 m/s in the world along the head's forward.
            let step = scale(rotate(&yaw(psi), forward_room), 2.0 * dt);
            t_w = add(t_w, step);
            out.push(Record::Osc { t, n: "VelocityZ".into(), v: 2.0 * said });
            push(&mut out, t, psi, t_w, [0.0, 1.0], 0.0);
            t += dt as f64;
        }
        out.push(Record::Osc { t, n: "VelocityZ".into(), v: 0.0 });
        out.push(Record::Mark { t, text: "turn right".into() });
        for _ in 0..90 {
            // Turning about the head: the world's place of the head stays.
            let hw = add(scale(rotate(&yaw(psi), origin(&head)), s), t_w);
            psi -= rate * dt;
            t_w = sub(hw, scale(rotate(&yaw(psi), origin(&head)), s));
            push(&mut out, t, psi, t_w, [0.0; 2], 1.0);
            t += dt as f64;
        }
        out.push(Record::Mark { t, text: "end".into() });
        push(&mut out, t, psi, t_w, [0.0; 2], 0.0);
        out
    }

    /// Stream M: VRChat's camera, out and left alone, corrects what the sticks get wrong: a turn 43 % slower than the stick model's
    /// and a speed said 1.5 times too high.
    #[test]
    fn the_camera_corrects_what_the_sticks_get_wrong() {
        let records = made_up_saying(1.0, 1.5);
        let truth = truth(&records).expect("a truth");
        let outside = evaluate(&records, &truth, &run(&records, Tuning::default(), false));
        let fused = evaluate(&records, &truth, &run(&records, Tuning::default(), true));
        assert!(outside.end.yaw_deg > 20.0 && outside.end.level_m > 1.0, "{:?}", outside.end);
        assert!(fused.end.yaw_deg < 1.0 && fused.end.level_m < 0.12, "{:?}", fused.end);
    }

    /// A recording made in the VR sandbox (`ORBITERS_MOTION_RECORDING=<world-motion.jsonl>`): every estimate's report, as JSON lines, to
    /// `<recording>.report.json`. `cargo test -p orbiters-translate --lib -- --ignored a_recording_is_measured`.
    #[test]
    #[ignore = "needs a recording"]
    fn a_recording_is_measured() {
        let path = std::env::var("ORBITERS_MOTION_RECORDING").expect("ORBITERS_MOTION_RECORDING");
        let records = parse(&std::fs::read_to_string(&path).unwrap());
        let truth = truth(&records).expect("a truth: the camera out, walks and turns marked");
        let mut out = String::new();
        let mut estimates: Vec<(String, Tuning, bool)> = vec![("3D view before (turning stick only)".into(), turn_only(), false), ("live translation's estimate before".into(), Tuning::before(), false), ("outside only, now".into(), Tuning { anchor: false, ..Tuning::default() }, false), ("with VRChat's camera, now".into(), Tuning { anchor: false, ..Tuning::default() }, true), ("with N4N0 on the avatar, camera closed".into(), Tuning::default(), false)];
        // More to try, without building again: `ORBITERS_MOTION_TUNINGS=[["name", {"turns_per_s": 1.9}, false], ...]` (what a tuning leaves out is the default's).
        if let Ok(more) = std::env::var("ORBITERS_MOTION_TUNINGS") {
            estimates.extend(serde_json::from_str::<Vec<(String, Tuning, bool)>>(&more).expect("ORBITERS_MOTION_TUNINGS"));
        }
        // The avatar's anchor, SIMULATED from the camera's truth (its mechanics on real motion, not VRChat's contacts): read as
        // they come, and a VRChat frame and an OSC hop late. Its scale learnt from the room walk.
        for (late, label) in [(0.0, "with N4N0 on the avatar, camera closed (SIMULATED readings, on time)"), (0.025, "with N4N0 on the avatar, camera closed (SIMULATED readings, 25 ms late)")] {
            let simulated = with_simulated_anchor(&records, &truth, late, 1.0);
            let report = evaluate(&simulated, &truth, &run(&simulated, Tuning::default(), false));
            out.push_str(&serde_json::to_string(&serde_json::json!({ "estimate": label, "report": report })).unwrap());
            out.push('\n');
            println!("{label}: end {:?} worst {:?} over {:.1} m and {:.0} degrees", report.end, report.worst, report.moved_m, report.turned_deg);
        }
        for (name, tuning, camera) in estimates {
            let report = evaluate(&records, &truth, &run(&records, tuning, camera));
            out.push_str(&serde_json::to_string(&serde_json::json!({ "estimate": name, "report": report })).unwrap());
            out.push('\n');
            println!("{name}: end {:?} worst {:?} over {:.1} m and {:.0} degrees", report.end, report.worst, report.moved_m, report.turned_deg);
        }
        std::fs::write(format!("{path}.report.json"), out).unwrap();
    }

    /// Batch 1206: recordings of the VR sandbox with real VRChat and N4N0's eyes anchor (`ORBITERS_ANCHOR_RECORDINGS`, paths
    /// separated by `;`), replayed through batch 1205's anchor (what the owner tried) and the fused one. VRChat's tracking scale
    /// from its log (`ORBITERS_ANCHOR_TRACKING_SCALE`) is given as the service gives it. A part whose mark starts with `look`,
    /// `lean` or `still` moved nothing but the head: the world stood still in the room, any motion of the estimate is its error. A
    /// recording with VRChat's camera out and walks and turns marked is measured against the camera too. Every estimate turn by
    /// turn goes to `<recording>.<estimate>.track.jsonl` (for pictures of it).
    /// `cargo test -p orbiters-translate --lib sandbox_anchor -- --ignored --nocapture`
    #[test]
    #[ignore = "needs recordings"]
    fn sandbox_anchor_recordings_are_measured() {
        let Ok(paths) = std::env::var("ORBITERS_ANCHOR_RECORDINGS") else { return };
        let scale = std::env::var("ORBITERS_ANCHOR_TRACKING_SCALE").ok().and_then(|s| s.parse::<f32>().ok());
        for path in paths.split(';').filter(|p| !p.is_empty()) {
            let mut records = parse(&std::fs::read_to_string(path).expect("the recording"));
            let given = scale.filter(|_| !records.iter().any(|r| matches!(r, Record::Osc { n, .. } if n == crate::motion::TRACKING_SCALE)));
            if let Some(s) = given {
                let at = records.first().map_or(0.0, Record::t);
                records.insert(1.min(records.len()), Record::Osc { t: at, n: crate::motion::TRACKING_SCALE.into(), v: s });
            }
            println!("== {path}");
            for (name, tuning) in [("batch-1205", Tuning::batch_1205()), ("fused", Tuning::default()), ("sticks-only", Tuning { anchor: false, ..Tuning::default() })] {
                let track = run(&records, tuning, false);
                let mut dump = String::new();
                for (t, m, h) in &track.turns {
                    dump.push_str(&serde_json::to_string(&serde_json::json!({ "t": t, "to_tracking": m, "head": h })).unwrap());
                    dump.push('\n');
                }
                std::fs::write(format!("{path}.{name}.track.jsonl"), dump).unwrap();
                println!("{name:<12} {}", track.anchor);
                for line in still_world_report(&records, &track) {
                    println!("{name:<12} {line}");
                }
                if let Some(mut truth) = truth(&records) {
                    if let Some(s) = scale {
                        truth.fit.scale = s;
                        truth.fit.scale_from = "VRChat's log (tracking scale)".into();
                    }
                    let report = evaluate(&records, &truth, &track);
                    for p in &report.parts {
                        println!(
                            "{name:<12} camera {:<14} moved {:5.2} m turned {:5.1} deg | within: {:4.0} mm {:4.1} deg | since start: {:4.0} mm {:4.1} deg",
                            p.text,
                            p.moved_m,
                            p.turned_deg,
                            p.within.level_m * 1000.0,
                            p.within.yaw_deg,
                            p.since_start.level_m * 1000.0,
                            p.since_start.yaw_deg
                        );
                    }
                    println!("{name:<12} camera end {:.0} mm {:.1} deg, worst {:.0} mm {:.1} deg ({} samples)", report.end.level_m * 1000.0, report.end.yaw_deg, report.worst.level_m * 1000.0, report.worst.yaw_deg, report.camera_samples);
                }
            }
        }
    }

    /// Batch 1206, the heading left after a stick turn: the fused filter's yaw state turn by turn, replayed from a live recording
    /// (`ORBITERS_ANCHOR_YAW_DUMP` = recording, `ORBITERS_ANCHOR_TRACKING_SCALE`), to `<recording>.yaw.jsonl`.
    #[test]
    #[ignore = "needs a recording"]
    fn sandbox_anchor_yaw_dump() {
        let Ok(path) = std::env::var("ORBITERS_ANCHOR_YAW_DUMP") else { return };
        let scale = std::env::var("ORBITERS_ANCHOR_TRACKING_SCALE").ok().and_then(|s| s.parse::<f32>().ok());
        let mut records = parse(&std::fs::read_to_string(&path).expect("the recording"));
        if let Some(s) = scale {
            let at = records.first().map_or(0.0, Record::t);
            records.insert(1.min(records.len()), Record::Osc { t: at, n: crate::motion::TRACKING_SCALE.into(), v: s });
        }
        let mut l = Locomotion::default();
        l.tuning = Tuning::default();
        let mut out = String::new();
        let mut last = (0u64, 0u64);
        // Every turn between these moments (seconds), the position's state too (batch 1206: the replay's 4.85 m jump).
        let window = |k: &str| std::env::var(k).ok().and_then(|s| s.parse::<f64>().ok());
        let (from, to) = (window("ORBITERS_ANCHOR_DUMP_FROM").unwrap_or(f64::MAX), window("ORBITERS_ANCHOR_DUMP_TO").unwrap_or(f64::MIN));
        for r in &records {
            match r {
                Record::Start { player_height, .. } => l.read_player_height(*player_height),
                Record::Osc { t, n, v } => l.osc_value(*t, n, *v),
                Record::Turn { t, head, walk, turn, menu, grip } => {
                    l.step(&Input { now: *t, head: *head, walk: *walk, turn: *turn, turn_in_steps: false, menu_up: *menu, grip: *grip });
                    let f = &l.fused;
                    let inside = *t >= from && *t <= to;
                    if (f.updates, f.references) != last || *turn != 0.0 || inside {
                        last = (f.updates, f.references);
                        let y = &f.yaw;
                        out.push_str(&serde_json::to_string(&serde_json::json!({
                            "t": t, "turn": turn, "walk": walk, "drop": l.anchor.drop, "updates": f.updates, "refs": f.references,
                            "xx": y.xx, "bb": y.bb, "xb": y.xb, "b": y.b, "strikes": y.strikes, "fix_yaw": f.last_fix.0, "fix_m": f.last_fix.1,
                            "est_yaw": crate::fuse::heading_of(&f.est), "shown_yaw": crate::fuse::heading_of(&l.to_tracking),
                            "pivot": l.pivot.offset, "turn_gain": l.turn_gain, "last_at": f.last_at,
                            "line": f.line.len(), "line_from": f.line.front().map(|e| e.0), "line_q": f.line.iter().map(|e| e.2[1]).sum::<f32>(),
                            "pos": if inside { serde_json::json!(f.pos.iter().map(|d| [d.xx, d.bb, d.xb, d.b, d.strikes as f64]).collect::<Vec<_>>()) } else { serde_json::Value::Null },
                            "pivot_room": f.pivot_room(), "est_axes": [norm(axis(&f.est, 0)), norm(axis(&f.est, 1)), norm(axis(&f.est, 2))], "head_o": origin(head), "est_o": origin(&f.est), "shown_o": origin(&l.to_tracking), "movers": f.movers, "used": l.anchor.used,
                        })).unwrap());
                        out.push('\n');
                    }
                }
                _ => {}
            }
        }
        std::fs::write(format!("{path}.yaw.jsonl"), out).unwrap();
    }

    /// For each part that moved only the head: how far a point of the world 2 m before the eyes moved in the room (it must not),
    /// median / p95 / largest in mm, the world's yaw (degrees, largest), and how much the world turned for each degree the head
    /// turned (0: not at all; the owner's video showed his labels turn 0.45 more than the world).
    fn still_world_report(records: &[Record], track: &Track) -> Vec<String> {
        let mut out = Vec::new();
        for p in parts(records) {
            if !(p.kind == "look" || p.kind == "lean" || p.kind == "still") {
                continue;
            }
            let turns: Vec<&(f64, M34, M34)> = track.turns.iter().filter(|(t, _, _)| *t >= p.from && *t < p.to).collect();
            let Some(first) = turns.first() else { continue };
            let base = inverse(&first.1);
            let (mut moved, mut yaws, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
            let head0 = yaw_of(&first.2);
            for (_, m, h) in &turns {
                let rel = compose(m, &base);
                let z = axis(h, 2);
                let ahead = add(origin(h), scale(geometry::normalized([-z[0], 0.0, -z[2]]), 2.0));
                moved.push(1000.0 * norm(sub(apply(&rel, ahead), ahead)));
                let world = wrap(yaw_of(&rel)).to_degrees();
                yaws.push(world.abs());
                pairs.push((wrap(yaw_of(h) - head0).to_degrees(), world));
            }
            let (sxx, sxy) = pairs.iter().fold((0.0f32, 0.0f32), |(a, b), (x, y)| (a + x * x, b + x * y));
            let gain = if sxx > 1.0 { sxy / sxx } else { 0.0 };
            let (med, p95, _) = crate::anchor_sim::stats(&moved);
            let most = moved.iter().cloned().fold(0.0f32, f32::max);
            let yaw_most = yaws.iter().cloned().fold(0.0f32, f32::max);
            let drift = idle_drift(records, &track.turns.iter().filter(|(t, _, _)| *t >= p.from && *t < p.to).cloned().collect::<Vec<_>>());
            out.push(format!(
                "still {:<14} {:5.1} s: point 2 m ahead moved median {:4.0} p95 {:4.0} max {:4.0} mm, world yaw max {:4.1} deg, world turned {:+.3} deg per head deg, {:4.0} mm/s",
                p.text,
                p.to - p.from,
                med,
                p95,
                most,
                yaw_most,
                gain,
                drift.per_second()
            ));
        }
        out
    }

    #[test]
    fn the_truth_finds_the_constants_back() {
        let records = made_up(1.75 * 0.75 / 0.8);
        let truth = truth(&records).expect("a truth");
        assert!((truth.fit.yaw0 - 0.7).abs() < 1e-3, "{:?}", truth.fit);
        assert!((truth.fit.panel[0] - 0.4).abs() < 1e-2 && (truth.fit.panel[1] + 0.3).abs() < 1e-2, "{:?}", truth.fit);
    }

    #[test]
    fn a_perfect_estimate_has_no_error_and_one_that_never_moves_has_it_all() {
        let records = made_up(1.0);
        let mut truth = truth(&records).expect("a truth");
        // The scale as made up (no room walk in it).
        truth.fit.scale = 1.3;
        // The estimate that is the truth: replayed from the truth itself.
        let mut perfect = Track::default();
        let samples = truth.samples().to_vec();
        for (i, s) in samples.iter().enumerate() {
            let head = records.iter().rev().find_map(|r| if let Record::Turn { t, head, .. } = r { (*t <= s.t).then_some(*head) } else { None }).unwrap();
            // The truth's map from the room at 0 to the room at i, as a rigid transform.
            let o = truth.carry(0, i, [0.0; 3]);
            let x = sub(truth.carry(0, i, [1.0, 0.0, 0.0]), o);
            let y = sub(truth.carry(0, i, [0.0, 1.0, 0.0]), o);
            let z = sub(truth.carry(0, i, [0.0, 0.0, 1.0]), o);
            perfect.turns.push((s.t, geometry::from_axes(x, y, z, o), head));
        }
        let report = evaluate(&records, &truth, &perfect);
        assert!(report.end.level_m < 1e-3 && report.end.yaw_deg < 0.05, "{:?}", report.end);
        let still = run(&records, IDENTITY_TUNING, false);
        let report = evaluate(&records, &truth, &still);
        assert!((report.end.yaw_deg - 57.3).abs() < 1.0, "{:?}", report.end);
        assert!(report.end.level_m > 3.0, "{:?}", report.end);
    }
}
