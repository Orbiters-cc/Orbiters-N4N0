//! Batch 1227 D: the copy of VRChat's camera panel on an avatar without N4N0's marks, kept on VRChat's panel by VRChat's own pose of it
//! (`/usercamera/Pose`), against a simulated VRChat that obeys what was measured on 2026-12-01: the panel rigid on the controller, the
//! pose the panel in VRChat's world (scaled and turned), sent once a VRChat frame while it moves, from that frame's hands.
//!
//! Every number here is a simulation, unproven in a headset. What is simulated:
//! - VRChat's frames: 11, 14, 28, 42 and 58 ms with ±12 % jitter, steady or changing every 1.6 s mid-motion
//!   ([`crate::calcheck::motions::vrchat_frame_ms`]); its poses are for each frame's render moment (the frame's time plus one frame and
//!   12 ms to the photons).
//! - OSC: each pose received 1-4 ms after its frame began plus a delay ("late": up to 25 ms more), one in three sent ("sparse"), or one
//!   in four lost ("lost").
//! - The frame clock's dating error: up to ±2 ms (a vsync's spread of where a frame's moment falls). The clock itself is streams B/F's
//!   (`overlay::vrchat_frame`, its own tests); here it is given.
//! - Our overlay: 90 turns a second, the hands SteamVR's exact prediction 25 ms ahead. Only the copy's grip on the hand is judged here
//!   (what VRChat's pose corrects); the held tools' timing against VRChat's frame is stream B's twin.
//!
//! The copy starts with the opening's error that nightly.48's logs showed before a correction (25 mm and 5°), VRChat's world unknown,
//! VRChat's switches said (Auto Level and Smooth Movement off) or not said. A short handling (moves and stops) comes first, as a person
//! picks the camera up; then one of the seven motions of `docs/calibration-check.md`.

use super::*;
use crate::calcheck::motions::{self, Motion};
use crate::calcheck::Device;
use std::time::{Duration, Instant};

fn of_device(d: &Device) -> Matrix34 {
    let [w, x, y, z] = d.q;
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ];
    Matrix34 { m: std::array::from_fn(|i| [r[i][0], r[i][1], r[i][2], d.p[i]]) }
}

/// VRChat's OSC pose of a panel at `p` in the room, in `world`.
pub(super) fn osc_of(world: &World, p: &Matrix34) -> [f32; 6] {
    let w = world.to_world(p);
    let r = |i: usize, j: usize| w.m[i][j] * if (i == 2) != (j == 2) { -1.0 } else { 1.0 };
    let x = (-r(1, 2)).asin();
    let y = r(0, 2).atan2(r(2, 2));
    let z = r(1, 0).atan2(r(1, 1));
    [w.m[0][3], w.m[1][3], -w.m[2][3], x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

fn rotation(axis: [f32; 3], angle: f32) -> Matrix34 {
    let a = unit(axis).unwrap();
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    Matrix34 { m: [
        [t * a[0] * a[0] + c, t * a[0] * a[1] - s * a[2], t * a[0] * a[2] + s * a[1], 0.0],
        [t * a[0] * a[1] + s * a[2], t * a[1] * a[1] + c, t * a[1] * a[2] - s * a[0], 0.0],
        [t * a[0] * a[2] - s * a[1], t * a[1] * a[2] + s * a[0], t * a[2] * a[2] + c, 0.0],
    ] }
}

/// A deterministic share in 0..1 for `n` (the same on every run).
fn hash01(n: u64, salt: u64) -> f32 {
    let h = (n.wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15))).wrapping_mul(0xBF58_476D_1CE4_E5B9).rotate_left(31).wrapping_mul(0x94D0_49BB_1331_11EB);
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// How VRChat's poses reach Orbiters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Osc {
    Steady,
    /// Up to 25 ms more on the way, at random.
    Late,
    /// One pose in three sent (a busy machine, a throttled sender).
    Sparse,
    /// One in four lost.
    Lost,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Regime {
    /// VRChat's frame time (ms), or None: changing every 1.6 s over the five.
    pub frame_ms: Option<f32>,
    pub osc: Osc,
    /// Dated by VRChat's frame clock (batch 1227 D), else by the fixed 30 ms of before.
    pub dated: bool,
    /// VRChat's switches said (Auto Level, Smooth Movement off), else never said (read from the poses).
    pub said: bool,
    /// The copy lined up by the person before (3 mm and half a degree off), else as laid at the opening (25 mm and 5°). The person's: kept
    /// against VRChat's poses, never put on them.
    pub lined_up: bool,
    /// Lined up, and at an opening after the first one: where VRChat's poses put the copy then is kept (1 mm off what it is), and VRChat's
    /// world is learnt with it (round 2).
    pub kept: bool,
}

/// What a run measured: the angular error at the eye of the copy's corners against VRChat's panel's, each overlay turn of the motion
/// (mrad), and the longest stretch above 3 mrad in compositor frames (90 Hz).
pub(super) struct Run {
    pub errors: Vec<f32>,
    /// The copy's wobble on the hand while turning: the error at the eye of the copy against itself held rigidly at its median grip of the
    /// motion (mrad), what lag or a late correction shows; its constant offset from VRChat's panel is the opening's, which only a line-up or
    /// N4N0's marks tell.
    pub wobble: Vec<f32>,
    pub longest_over: usize,
    pub world_learnt: bool,
    pub drift: Drift,
    /// Puts (VRChat's pose said the copy was elsewhere) and refits of VRChat's world during the motion.
    pub puts: u32,
    pub refined: u32,
    /// Time spent in the resync's own calls (its turn, the poses heard, its settle) over the whole run.
    pub spent: Duration,
}

const TURN_S: f64 = 1.0 / 90.0;
const AHEAD_S: f64 = 0.025;
const PRELUDE_S: f64 = 4.0;
const MOTION_S: f64 = 8.0;

/// The hand (right) and head at `t` seconds of the run: a prelude of handling (moves and stops, turning the camera), then the motion.
fn moment(motion: Motion, fast: bool, t: f64) -> (Matrix34, Matrix34) {
    if t < PRELUDE_S {
        // Four moves of 0.6 s, each followed by 0.4 s still: 10-12 cm along a square, up to 25° of yaw and 20° of pitch, as a camera is picked
        // up and aimed.
        let k = (t / 1.0).floor();
        let u = ((t - k) / 0.6).clamp(0.0, 1.0) as f32;
        let ease = u * u * (3.0 - 2.0 * u);
        let corners = [[0.0f32, 0.0], [0.12, 0.0], [0.12, 0.10], [0.0, 0.10], [0.0, 0.0]];
        let (a, b) = (corners[k as usize % 4], corners[k as usize % 4 + 1]);
        let off = [a[0] + (b[0] - a[0]) * ease, a[1] + (b[1] - a[1]) * ease];
        let yaws = [0.0f32, 25.0, -10.0, 20.0, 0.0];
        let yaw = (yaws[k as usize % 4] + (yaws[k as usize % 4 + 1] - yaws[k as usize % 4]) * ease).to_radians();
        let pitches = [0.0f32, 20.0, -15.0, 10.0, 0.0];
        let pitch = (pitches[k as usize % 4] + (pitches[k as usize % 4 + 1] - pitches[k as usize % 4]) * ease).to_radians();
        let start = motions::at(motion, fast, 0.0);
        let mut hand = then(&then(&of_device(&start.hands[1]), &rotation([0.0, 1.0, 0.0], yaw)), &rotation([1.0, 0.0, 0.0], pitch));
        hand.m[0][3] += off[0];
        hand.m[1][3] += off[1];
        return (hand, of_device(&start.head));
    }
    let m = motions::at(motion, fast, (t - PRELUDE_S) as f32);
    (of_device(&m.hands[1]), of_device(&m.head))
}

/// How the room lies over VRChat's world as it was at the start, at `t`: a stick turn turns VRChat's world about the pivot behind the eyes
/// (the room's pose `p` is the start's `turned × p`), read from where the motion's world-fixed screen went.
fn world_turned(motion: Motion, fast: bool, t: f64) -> Matrix34 {
    if t < PRELUDE_S {
        return moved_by([0.0; 3]);
    }
    let m = motions::at(motion, fast, (t - PRELUDE_S) as f32);
    let angle = -2.0 * m.screen.q[2].atan2(m.screen.q[0]);
    let r = rotation([0.0, 1.0, 0.0], angle);
    let place = sub(motions::SCREEN_AT, turn(&r, m.screen.p));
    then(&moved_by(place), &r)
}

/// Whether a stick is pushed at `t` (what makes the overlay say VRChat's world may move).
fn stick_pushed(motion: Motion, fast: bool, t: f64) -> bool {
    t >= PRELUDE_S && { let m = motions::at(motion, fast, (t - PRELUDE_S) as f32); m.stick[0].hypot(m.stick[1]) > 0.2 }
}

/// The panel's corners in its own frame (metres): what the eye judges.
const CORNERS: [[f32; 3]; 4] = [[-0.143, -0.08, 0.0], [0.143, -0.08, 0.0], [-0.143, 0.08, 0.0], [0.143, 0.08, 0.0]];

/// The largest angle at `eye` between the corners of `a` and of `b` (radians).
fn at_eye(eye: [f32; 3], a: &Matrix34, b: &Matrix34) -> f32 {
    CORNERS.iter().map(|c| {
        let (pa, pb) = (sub(add(column(a, 3), turn(a, *c)), eye), sub(add(column(b, 3), turn(b, *c)), eye));
        let cos = dot(pa, pb) / (dot(pa, pa).sqrt() * dot(pb, pb).sqrt());
        cos.clamp(-1.0, 1.0).acos()
    }).fold(0.0, f32::max)
}

/// One run of `motion` at `fast`, under `regime`.
pub(super) fn run(motion: Motion, fast: bool, regime: Regime) -> Run {
    let world = World { yaw: 0.7, scale: 0.925, at: [3.0, 0.1, -2.0] };
    // VRChat's true grip: the panel 12 cm along the hand's forward (the motions' own). The copy's opening error: 25 mm and 5°.
    let grip_true = moved_by(motions::GRIP);
    let (off, deg) = if regime.lined_up { ([0.0018, -0.0014, 0.0019], 0.5f32) } else { ([0.015, -0.012, 0.016], 5.0) };
    let grip_copy = then(&then(&grip_true, &moved_by(off)), &rotation([0.3, 1.0, 0.2], deg.to_radians()));
    let clock = Instant::now();
    let at = |s: f64| clock + Duration::from_secs_f64(s);
    let hand_at = |s: f64| moment(motion, fast, s).0;
    // The copy: taken by the right hand at the start, with its own grip.
    let (h0, _) = moment(motion, fast, AHEAD_S);
    let mut reckon = Reckon::lying_at(then(&h0, &grip_copy));
    reckon.step_at(at(0.0), [None, Some(h0)], [false, true], [false; 2]);
    reckon.put(Some(1), then(&h0, &grip_copy), Some(h0));
    let mut resync = Resync::default();
    if regime.lined_up && regime.kept {
        let offset = column(&then(&undone(&grip_copy), &grip_true), 3);
        resync.know_offset(Some(add(offset, [0.0006, -0.0005, 0.0006])));
    }
    let mut options = if regime.said { PoseOptions { smooth: Some(false), level: Some(false) } } else { PoseOptions::default() };
    // Tracing one switch said alone (`NO_MARKS_SAY=smooth|level`): which of the two inferred ones costs what.
    match std::env::var("NO_MARKS_SAY").as_deref() {
        Ok("smooth") => options.smooth = Some(false),
        Ok("level") => options.level = Some(false),
        _ => {}
    }
    // VRChat's frames: when each begins, its render moment, and its pose's arrival.
    let mut frames: Vec<(f64, f64)> = Vec::new();
    let (mut b, mut n) = (0.0f64, 0u32);
    while b < PRELUDE_S + MOTION_S + 0.2 {
        let ms = match regime.frame_ms {
            Some(f) => f * (1.0 + motions::FRAME_JITTER * (2.0 * hash01(u64::from(n), 7) - 1.0)),
            None => motions::vrchat_frame_ms((b - PRELUDE_S).max(0.0) as f32, n, 0),
        } as f64 / 1000.0;
        frames.push((b, b + ms + 0.012));
        b += ms;
        n += 1;
    }
    let mut arrivals: Vec<(f64, usize)> = frames.iter().enumerate().filter_map(|(k, (begin, _))| {
        let keep = match regime.osc {
            Osc::Sparse => k % 3 == 0,
            Osc::Lost => hash01(k as u64, 11) >= 0.25,
            _ => true,
        };
        let late = 0.001 + 0.003 * f64::from(hash01(k as u64, 3)) + if regime.osc == Osc::Late { 0.025 * f64::from(hash01(k as u64, 5)) } else { 0.0 };
        keep.then_some((begin + late, k))
    }).collect();
    arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut next = 0usize;
    let mut last_sent: Option<[f32; 6]> = None;
    let mut errors = Vec::new();
    let mut grips: Vec<(Matrix34, Matrix34, [f32; 3])> = Vec::new();
    let (mut over, mut longest) = (0usize, 0usize);
    let mut t = 0.0f64;
    let mut puts_before = 0;
    let mut spent = Duration::ZERO;
    while t < PRELUDE_S + MOTION_S {
        if t < PRELUDE_S {
            puts_before = resync.puts;
        }
        t += TURN_S;
        let now = at(t);
        if stick_pushed(motion, fast, t) {
            resync.world_moving(now + Duration::from_millis(400));
            resync.locomotion_moving(now + Duration::from_millis(400));
            resync.vrchat_moving(now + Duration::from_millis(400));
        }
        let hand = hand_at(t + AHEAD_S);
        let hands = [None, Some(hand)];
        let (frame, happened) = reckon.step_at(now, hands, [false, true], [false; 2]);
        let clock = std::time::Instant::now();
        resync.turn_for(now, Duration::from_secs_f64(AHEAD_S), frame, hands, [false, true], &happened);
        spent += clock.elapsed();
        while next < arrivals.len() && arrivals[next].0 <= t {
            let (arrived, k) = arrivals[next];
            next += 1;
            let render = frames[k].1;
            // VRChat predicts the hands for its render moment, but turns its world by the stick it read when the frame began: it cannot
            // know of a push after that (round 2: turned at the render moment, a 58 ms frame's pose held 70 ms of a turn the overlay had not
            // seen pushed yet, and a settle put the copy 33 mm off at the turn's start).
            let pose = osc_of(&world, &then(&world_turned(motion, fast, frames[k].0), &then(&hand_at(render), &grip_true)));
            // VRChat sends a pose only when it changed.
            if last_sent.is_some_and(|l| l.iter().zip(pose).all(|(a, b)| (a - b).abs() < 1e-5)) {
                continue;
            }
            last_sent = Some(pose);
            let made = regime.dated.then(|| at(render + 0.002 * (2.0 * f64::from(hash01(k as u64, 13)) - 1.0)));
            let refined = resync.refined;
            let clock = std::time::Instant::now();
            let done = resync.heard_dated(at(arrived), made, pose, options, &mut reckon);
            spent += clock.elapsed();
            if trace() && resync.refined != refined {
                let gaps: Vec<f32> = resync.refine.iter().map(|(w, h)| { let d = sub(column(&world.to_room(w), 3), column(&then(h, &grip_true), 3)); dot(d, d).sqrt() * 1000.0 }).collect();
                println!("  pairs against the true world: {:?} mm", gaps.iter().map(|g| (g * 10.0).round() / 10.0).collect::<Vec<_>>());
                let copy = reckon.where_now(hands).unwrap();
                let truth = then(&hand, &grip_true);
                println!("{t:.3} refit {} (kept {}): world {:?} copy-truth {:.1} mm, {:.2} deg", resync.refined, resync.refine.len(), resync.world, dot(sub(column(&copy, 3), column(&truth, 3)), sub(column(&copy, 3), column(&truth, 3))).sqrt() * 1000.0, {
                    let tr: f32 = (0..3).map(|k| dot(column(&copy, k), column(&truth, k))).sum(); ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() });
            }
            if trace() && done.is_some() {
                let copy = reckon.where_now(hands).unwrap();
                let truth = then(&hand, &grip_true);
                println!("{t:.3} {done:?} world {:?} copy-truth {:.1} mm", resync.world, dot(sub(column(&copy, 3), column(&truth, 3)), sub(column(&copy, 3), column(&truth, 3))).sqrt() * 1000.0);
            }
            // A lining up restored for the avatar is the person's: kept against VRChat's poses, not put on them (`vr/camera.rs`).
            if let Some(Resynced::Learnt { offset, .. }) = done {
                if resync.apply_learnt_offset(offset, regime.lined_up) {
                    reckon.shift(offset, None);
                }
            }
        }
        let clock = std::time::Instant::now();
        let settled = resync.settle(now, &mut reckon);
        spent += clock.elapsed();
        if trace() && (t / 0.25).fract() < TURN_S / 0.25 && t < PRELUDE_S + 0.3 {
            println!("{t:.3} state: level {} smooth {:?} heard {} world {} summary {:?}", resync.levelled(), resync.smooth_seen, resync.heard_count, resync.world.is_some(), (resync.summary.dated, resync.summary.fixed, resync.summary.refused_not_quiet));
        }
        if trace() && settled.is_some() {
            println!("{t:.3} settle {settled:?}");
        }
        if let Some(Resynced::Learnt { offset, .. }) = settled {
            if resync.apply_learnt_offset(offset, regime.lined_up) {
                reckon.shift(offset, None);
            }
        }
        if t >= PRELUDE_S {
            let (_, head) = moment(motion, fast, t + AHEAD_S);
            let copy = reckon.where_now(hands).unwrap();
            let truth = then(&hand, &grip_true);
            let e = at_eye(column(&head, 3), &copy, &truth) * 1000.0;
            if trace() && errors.len() % 45 == 0 {
                println!("{t:.3} error {e:.1} mrad, held {:?}, {:.1} mm", reckon.held_hand(), dot(sub(column(&copy, 3), column(&truth, 3)), sub(column(&copy, 3), column(&truth, 3))).sqrt() * 1000.0);
            }
            errors.push(e);
            grips.push((then(&undone(&hand), &copy), hand, column(&head, 3)));
            over = if e > 3.0 { over + 1 } else { 0 };
            longest = longest.max(over);
        }
    }
    // The median grip: each of its columns' medians, made square again.
    let median = |f: &dyn Fn(&Matrix34) -> f32| { let mut v: Vec<f32> = grips.iter().map(|(g, _, _)| f(g)).collect(); v.sort_by(f32::total_cmp); v[v.len() / 2] };
    let col = |c: usize| [median(&|g| g.m[0][c]), median(&|g| g.m[1][c]), median(&|g| g.m[2][c])];
    let (x, z) = (unit(col(0)).unwrap(), unit(col(2)).unwrap());
    let y = unit(cross(z, x)).unwrap();
    let rigid = { let p = col(3); Matrix34 { m: std::array::from_fn(|i| [x[i], y[i], cross(x, y)[i], p[i]]) } };
    let wobble = grips.iter().map(|(g, hand, eye)| at_eye(*eye, &then(hand, g), &then(hand, &rigid)) * 1000.0).collect();
    Run { errors, wobble, longest_over: longest, world_learnt: resync.world.is_some(), drift: resync.drift(at(t)), puts: resync.puts - puts_before, refined: resync.refined, spent }
}

fn trace() -> bool {
    std::env::var_os("NO_MARKS_TRACE").is_some()
}

/// One run printed turn by turn (`NO_MARKS_TRACE=1`).
#[test]
#[ignore]
fn trace_one() {
    std::env::set_var("NO_MARKS_TRACE", "1");
    let said = std::env::var("NO_MARKS_SAID").map_or(true, |v| v == "1");
    let motion = std::env::var("NO_MARKS_MOTION").ok().and_then(|v| v.parse::<usize>().ok()).map_or(Motion::WristRoll, |i| Motion::SEVEN[i]);
    let fast = std::env::var("NO_MARKS_FAST").is_ok_and(|v| v == "1");
    let frame_ms = std::env::var("NO_MARKS_FRAME").ok().and_then(|v| v.parse::<f32>().ok()).or(Some(11.0));
    let lined_up = std::env::var("NO_MARKS_LINED").is_ok_and(|v| v == "1");
    let osc = match std::env::var("NO_MARKS_OSC").as_deref() { Ok("Late") => Osc::Late, Ok("Sparse") => Osc::Sparse, Ok("Lost") => Osc::Lost, _ => Osc::Steady };
    let frame_ms = frame_ms.filter(|f| *f > 0.0);
    let kept = std::env::var("NO_MARKS_KEPT").is_ok_and(|v| v == "1");
    let r = run(motion, fast, Regime { frame_ms, osc, dated: true, said, lined_up, kept });
    println!("p95 {:.2} longest {}", p95(&r.errors), r.longest_over);
}

/// The longest run of values over `line`.
pub(super) fn longest_over(v: &[f32], line: f32) -> usize {
    v.iter().fold((0usize, 0usize), |(run, most), e| { let run = if *e > line { run + 1 } else { 0 }; (run, most.max(run)) }).1
}

/// The worst of a regime's fourteen runs.
#[derive(Default)]
pub(super) struct Worst {
    pub p95: f32,
    pub max: f32,
    pub over: usize,
    pub wobble: f32,
    pub wobble_over: usize,
    pub unlearnt: usize,
}

impl Worst {
    pub fn add(&mut self, r: &Run) {
        self.p95 = self.p95.max(p95(&r.errors));
        self.max = self.max.max(r.errors.iter().copied().fold(0.0, f32::max));
        self.over = self.over.max(r.longest_over);
        self.wobble = self.wobble.max(p95(&r.wobble));
        self.wobble_over = self.wobble_over.max(longest_over(&r.wobble, 3.0));
        self.unlearnt += usize::from(!r.world_learnt);
    }
}

pub(super) fn p95(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    s[((s.len() as f32 * 0.95) as usize).min(s.len() - 1)]
}

/// The regimes of the brief: five steady frame times and a changing one, OSC steady, late, sparse and lost.
pub(super) fn regimes(dated: bool, said: bool, lined_up: bool, kept: bool) -> Vec<(String, Regime)> {
    let mut out = Vec::new();
    for frame_ms in [Some(11.0), Some(14.0), Some(28.0), Some(42.0), Some(58.0), None] {
        for osc in [Osc::Steady, Osc::Late, Osc::Sparse, Osc::Lost] {
            let name = format!("{} ms, {osc:?}", frame_ms.map_or("changing".to_string(), |f: f32| format!("{f:.0}")));
            out.push((name, Regime { frame_ms, osc, dated, said, lined_up, kept }));
        }
    }
    out
}

/// What holds in the simulation, as a guard (the proposal's line, p95 <= 3 mrad at the eye with no stretch over it longer than two
/// compositor frames, is NOT reached without N4N0's marks: see [`report`] and the notes). VRChat's world is learnt in every run; the held
/// copy is never put down; and from VRChat's frame times of 28 ms up, poses dated by its frame clock keep the copy closer to VRChat's
/// panel than the fixed 30 ms of before, in every motion's worst case.
#[test]
fn dated_poses_keep_the_copy_nearer_vrchat_s_panel_than_the_fixed_lateness() {
    for frame_ms in [28.0, 42.0, 58.0] {
        for osc in [Osc::Steady, Osc::Late] {
            let (mut dated, mut fixed) = (Worst::default(), Worst::default());
            for motion in Motion::SEVEN {
                for fast in [false, true] {
                    let regime = Regime { frame_ms: Some(frame_ms), osc, dated: true, said: true, lined_up: true, kept: false };
                    let d = run(motion, fast, regime);
                    assert!(d.world_learnt, "{frame_ms} ms {osc:?} {motion:?}: VRChat's world not learnt");
                    assert_eq!(d.puts, 0, "{frame_ms} ms {osc:?} {motion:?}: the held copy was put elsewhere");
                    dated.add(&d);
                    fixed.add(&run(motion, fast, Regime { dated: false, ..regime }));
                }
            }
            assert!(dated.p95 < fixed.p95 && dated.wobble < fixed.wobble, "{frame_ms} ms {osc:?}: dated p95 {:.2} wobble {:.2}, fixed {:.2} / {:.2}", dated.p95, dated.wobble, fixed.p95, fixed.wobble);
        }
    }
}

/// The table for the notes: p95 / max (mrad) and the longest stretch over 3 mrad, dated against the fixed lateness, per regime (worst
/// motion). `cargo test ... camera_reckon::no_marks::report -- --ignored --nocapture`.
#[test]
#[ignore]
fn report() {
    let only = std::env::var("NO_MARKS_ONLY").ok();
    for (said, lined_up, kept) in [(true, true, true), (false, true, true), (true, true, false), (false, true, false), (true, false, false), (false, false, false)] {
        if only.as_deref().is_some_and(|o| o != format!("{}{}{}", u8::from(said), u8::from(lined_up), u8::from(kept))) {
            continue;
        }
        println!("\nswitches said: {said}, lined up before: {lined_up}, its offset kept from an earlier opening: {kept}\n| regime | dated: p95 / max / frames over 3 | dated wobble: p95 / longest over 3 | fixed 30 ms: p95 / max / frames over | fixed wobble: p95 / longest over 3 | unlearnt (fixed) |\n|---|---|---|---|---|---|");
        for ((name, dated), (_, fixed)) in regimes(true, said, lined_up, kept).into_iter().zip(regimes(false, said, lined_up, kept)) {
            let worst = |regime: Regime| {
                let mut w = Worst::default();
                for motion in Motion::SEVEN {
                    for fast in [false, true] {
                        w.add(&run(motion, fast, regime));
                    }
                }
                w
            };
            let (d, f) = (worst(dated), worst(fixed));
            println!("| {name} | {:.2} / {:.2} / {} | {:.2} / {} | {:.2} / {:.2} / {} | {:.2} / {} | {} of 14 |", d.p95, d.max, d.over, d.wobble, d.wobble_over, f.p95, f.max, f.over, f.wobble, f.wobble_over, f.unlearnt);
        }
    }
}

/// Per motion: p95 (mrad), puts and refits, slow and fast, for one regime each (`NO_MARKS_REGIME` like `11,Steady,1,0`: frame ms or 0 for
/// changing, OSC, dated, said).
#[test]
#[ignore]
fn per_motion() {
    let spec = std::env::var("NO_MARKS_REGIME").unwrap_or_else(|_| "11,Steady,1,1".into());
    let f: Vec<&str> = spec.split(',').collect();
    let frame_ms = f[0].parse::<f32>().ok().filter(|v| *v > 0.0);
    let osc = match f[1] { "Late" => Osc::Late, "Sparse" => Osc::Sparse, "Lost" => Osc::Lost, _ => Osc::Steady };
    let regime = Regime { frame_ms, osc, dated: f[2] == "1", said: f[3] == "1", lined_up: f.get(4).is_some_and(|v| *v == "1"), kept: f.get(5).is_some_and(|v| *v == "1") };
    println!("{regime:?}");
    for motion in Motion::SEVEN {
        for fast in [false, true] {
            let r = run(motion, fast, regime);
            println!("  {motion:?} fast {fast}: p95 {:.2} max {:.2} over {} wobble p95 {:.2} over {} puts {} refined {} learnt {}", p95(&r.errors), r.errors.iter().copied().fold(0.0, f32::max), r.longest_over, p95(&r.wobble), longest_over(&r.wobble, 3.0), r.puts, r.refined, r.world_learnt);
        }
    }
}

/// Cost of the resync's own work with the camera held and VRChat's poses coming each frame (a release build:
/// `cargo test --release ... camera_reckon::no_marks::resync_cost -- --ignored --nocapture`): microseconds a second of the overlay, dated
/// by VRChat's frame clock (now) against the fixed lateness (the path before), over the seven motions at 11 and 28 ms. Nothing of it runs
/// while the camera is closed: the overlay's camera turn returns before it.
#[test]
#[ignore]
fn resync_cost() {
    for frame_ms in [11.0, 28.0] {
        for dated in [false, true] {
            let (mut spent, mut seconds) = (Duration::ZERO, 0.0);
            for _ in 0..3 {
                for motion in Motion::SEVEN {
                    let r = run(motion, true, Regime { frame_ms: Some(frame_ms), osc: Osc::Steady, dated, said: false, lined_up: false, kept: false });
                    spent += r.spent;
                    seconds += PRELUDE_S + MOTION_S;
                }
            }
            println!("{frame_ms} ms frames, {}: {:.0} us a second", if dated { "dated (now)" } else { "fixed 30 ms (before)" }, spent.as_secs_f64() * 1e6 / seconds);
        }
    }
}

// ---- The behaviour copy's transitions (batch 1227 D), one test each. ----

const PLAIN: PoseOptions = PoseOptions { smooth: Some(false), level: Some(false) };

/// A lying copy at `panel`, VRChat's world `world`, and `n` overlay turns from `start` 11 ms apart with no hands.
fn lying(resync: &mut Resync, reckon: &mut Reckon, start: Instant, n: u32) -> Instant {
    let mut now = start;
    for _ in 0..n {
        now += Duration::from_millis(11);
        let (frame, happened) = reckon.step_at(now, [None, None], [false; 2], [false; 2]);
        resync.turn(now, frame, [None, None], [false; 2], &happened);
    }
    now
}

#[test]
fn vrchat_s_word_that_its_player_moves_forgets_nothing_and_the_sticks_do() {
    let mut resync = Resync::default();
    let panel = moved_by([0.1, 1.3, -0.4]);
    resync.pairs.push_back((panel, panel));
    let now = Instant::now();
    resync.vrchat_moving(now + Duration::from_millis(400));
    assert_eq!(resync.pairs.len(), 1, "a head turn or a room-scale step leaves VRChat's world where it was");
    resync.world_moving(now + Duration::from_millis(400));
    assert!(resync.pairs.is_empty(), "a pushed stick may move it");
}

#[test]
fn a_jump_while_vrchat_says_its_player_moves_moves_its_world_not_the_copy() {
    let world = World { yaw: 0.4, scale: 0.9, at: [1.0, 0.0, 2.0] };
    for said in [false, true] {
        let panel = moved_by([0.1, 1.3, -0.4]);
        let mut reckon = Reckon::lying_at(panel);
        let mut resync = Resync::with_world(world);
        let mut now = lying(&mut resync, &mut reckon, Instant::now(), 10);
        assert_eq!(resync.heard(now, osc_of(&world, &panel), PLAIN, &mut reckon), Some(Resynced::Agreed));
        now = lying(&mut resync, &mut reckon, now, 10);
        if said {
            resync.vrchat_moving(now + Duration::from_millis(400));
        }
        // A world's mover carries the player 3 cm: VRChat's pose of the lying camera moves, the copy and the hands do not.
        let jumped = osc_of(&world, &moved_by([0.13, 1.3, -0.4]));
        let done = resync.heard(now, jumped, PLAIN, &mut reckon);
        if said {
            assert_eq!(done, Some(Resynced::WorldMoved));
            assert!(reckon.where_now([None, None]).is_some_and(|p| (column(&p, 3)[0] - 0.1).abs() < 1e-4), "the copy stays");
        } else {
            assert_eq!(done, None, "one pose apart is not yet a put, nor a world moved");
        }
    }
}

#[test]
fn auto_level_never_said_is_read_from_the_poses() {
    let world = World { yaw: 0.0, scale: 1.0, at: [0.0; 3] };
    let unsaid = PoseOptions { smooth: Some(false), level: None };
    let mut resync = Resync::default();
    let mut reckon = Reckon::lying_at(moved_by([0.0, 1.3, -0.4]));
    let now = lying(&mut resync, &mut reckon, Instant::now(), 5);
    resync.heard(now, osc_of(&world, &moved_by([0.0, 1.3, -0.4])), unsaid, &mut reckon);
    assert!(resync.levelled(), "level poses say nothing: taken as levelled");
    let pitched = then(&moved_by([0.0, 1.3, -0.4]), &rotation([1.0, 0.0, 0.0], 0.3));
    resync.heard(now, osc_of(&world, &pitched), unsaid, &mut reckon);
    assert!(resync.levelled(), "pitched alone: Auto Level may keep only the roll");
    let rolled = then(&moved_by([0.0, 1.3, -0.4]), &rotation([0.0, 0.0, 1.0], 0.3));
    resync.heard(now, osc_of(&world, &rolled), unsaid, &mut reckon);
    assert!(!resync.levelled(), "off level about both axes: VRChat does not level them");
    resync.heard(now, osc_of(&world, &rolled), PoseOptions { level: Some(true), ..unsaid }, &mut reckon);
    assert!(resync.levelled(), "what VRChat says wins");
}

/// Hands moving 0.3 m/s for half a second then still, twice, VRChat's poses either on the hand or 150 ms behind it (Smooth Movement's
/// ease): what the resync reads of Smooth Movement.
fn smooth_read(eased: bool) -> Option<bool> {
    let world = World { yaw: 0.0, scale: 1.0, at: [0.0; 3] };
    let unsaid = PoseOptions { smooth: None, level: Some(false) };
    let start = Instant::now();
    let x = |t: f64| { let c = t % 1.0; 0.3 * c.min(0.5) as f32 };
    let hand_at = |t: f64| moved_by([x(t), 1.3, -0.4]);
    let mut reckon = Reckon::lying_at(then(&hand_at(0.0), &moved_by([0.0, 0.0, -0.12])));
    let mut resync = Resync::default();
    let mut t = 0.0;
    while t < 2.0 {
        t += 0.011;
        let now = start + Duration::from_secs_f64(t);
        let hands = [None, Some(hand_at(t))];
        let (frame, happened) = reckon.step_at(now, hands, [false; 2], [false; 2]);
        resync.turn_for(now, Duration::ZERO, frame, hands, [false; 2], &happened);
        let shown = if eased { (t - 0.15).max(0.0) } else { t } - 0.03;
        let pose = osc_of(&world, &then(&hand_at(shown.max(0.0)), &moved_by([0.0, 0.0, -0.12])));
        if resync.last_pose.is_none_or(|(_, last)| last.iter().zip(pose).any(|(a, b)| (a - b).abs() > 1e-6)) {
            resync.heard(now, pose, unsaid, &mut reckon);
        }
    }
    resync.smooth_seen
}

#[test]
fn smooth_movement_never_said_is_read_from_the_poses_after_a_stop() {
    assert_eq!(smooth_read(true), Some(true), "poses still moving after the hands stopped: its ease");
    assert_eq!(smooth_read(false), Some(false), "two stops with nothing after: off");
}

#[test]
fn the_alarm_is_quiet_until_it_knows_and_says_unsure_only_on_evidence() {
    let world = World { yaw: 0.0, scale: 1.0, at: [0.0; 3] };
    let panel = moved_by([0.1, 1.3, -0.4]);
    let mut reckon = Reckon::lying_at(panel);
    let mut resync = Resync::default();
    let start = Instant::now();
    assert_eq!(resync.drift(start), Drift::Unknown, "a camera just opened, or closed and still: nothing to say");
    // Poses for 9 s and VRChat's world never learnt (the copy never matched them): unsure.
    let mut now = start;
    for _ in 0..30 {
        now = lying(&mut resync, &mut reckon, now, 27);
        resync.heard(now, osc_of(&world, &panel), PLAIN, &mut reckon);
    }
    assert_eq!(resync.drift(now), Drift::Unsure);
    // Learnt and agreeing: confirmed, and still so while VRChat, its camera still, says nothing.
    let mut resync = Resync::with_world(world);
    let now = lying(&mut resync, &mut reckon, start, 10);
    resync.heard(now, osc_of(&world, &panel), PLAIN, &mut reckon);
    assert_eq!(resync.drift(now), Drift::Confirmed);
    assert_eq!(resync.drift(now + Duration::from_secs(60)), Drift::Confirmed);
    // Three puts within ten seconds: the copy keeps leaving VRChat's camera.
    for k in 0..3 {
        resync.put_times.push_back(now + Duration::from_secs(k));
    }
    assert_eq!(resync.drift(now + Duration::from_secs(3)), Drift::Unsure);
}

#[test]
fn a_pose_for_a_moment_past_the_newest_turn_waits_for_it() {
    let world = World { yaw: 0.0, scale: 1.0, at: [0.0; 3] };
    let panel = moved_by([0.1, 1.3, -0.4]);
    let mut reckon = Reckon::lying_at(panel);
    let mut resync = Resync::with_world(world);
    let now = lying(&mut resync, &mut reckon, Instant::now(), 10);
    let made = now + Duration::from_millis(40);
    assert_eq!(resync.heard_dated(now, Some(made), osc_of(&world, &panel), PLAIN, &mut reckon), None);
    assert_eq!(resync.waiting.len(), 1);
    let later = lying(&mut resync, &mut reckon, now, 4);
    assert!(resync.settle(later, &mut reckon).is_some(), "compared once a turn covers its moment");
    assert!(resync.waiting.is_empty());
}

#[test]
fn the_frame_clock_dates_a_pose_by_the_frame_that_sent_it() {
    use crate::overlay::vrchat_frame::{FrameSeen, FrameTwin};
    let base = Instant::now();
    let period = 1.0 / 90.0;
    let mut twin = FrameTwin::new(base);
    let at = |s: f64| base + Duration::from_secs_f64(s);
    let head = moved_by([0.0, 1.6, 0.0]);
    // VRChat at 45 fps: a new frame every second vsync.
    for j in 0..200i64 {
        let record = FrameSeen { index: (j / 2 + 1000) as u32, system_s: 1000.0 + (j / 2 * 2) as f64 * period, presents: (j % 2 + 1) as u32, wait_get_poses_ms: 1.5, head: Some(head), reprojection: 0 };
        twin.observe(at(j as f64 * period + 0.002), at(j as f64 * period), record);
    }
    // The render moment's lead as stream B's fit learns it from the frames' heads (not fed here): 20 ms after a frame begins.
    for _ in 0..crate::overlay::vrchat_frame::LEADS_NEEDED {
        twin.leads[0].push_back(0.020);
    }
    assert!(twin.ready(), "the clock linked, its interval and lead known");
    let received = at(199.0 * period + 0.004);
    let made = twin.sent_by_frame(received).expect("dated");
    assert!(made >= received.checked_sub(Duration::from_millis(30)).unwrap() && made <= received + Duration::from_millis(80), "about one frame and its scan-out from the frame that sent it");
    assert!(twin.sent_by_frame(received + Duration::from_millis(30)).unwrap() >= made, "later poses, later frames");
}

/// Batch 1227 D round 2: one lining up made to count, per avatar and its size, checked against VRChat's first learnt poses.
mod one_line_up {
    use super::*;

    fn lined(eye: Option<f32>) -> Fit {
        Fit { nudge_m: [0.01, 0.04, 0.0], by_person: true, eye_height_m: eye, ..Fit::SANDBOX }
    }

    #[test]
    fn a_lining_up_is_kept_per_avatar_and_per_its_size() {
        let mut fits = Fits::default();
        fits.keep(Some("avtr_a"), lined(Some(1.60)));
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.60)).map(|f| f.1), Some(FitFrom::Person));
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.61)).map(|f| f.1), Some(FitFrom::Person), "VRChat's rounding is the same size");
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.20)), None, "another size is not laid by it");
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), None).map(|f| f.1), Some(FitFrom::Person), "the size not said: the latest");
        // Lined up at the second size too: each keeps its own.
        let small = Fit { nudge_m: [0.0, 0.02, 0.0], ..lined(Some(1.20)) };
        fits.keep(Some("avtr_a"), small);
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.20)).map(|f| f.0.nudge_m), Some(small.nudge_m));
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.60)).map(|f| f.0.nudge_m), Some(lined(None).nudge_m));
        // Through the file, and forgotten at every size by Reset.
        let mut read = Fits::parse(&serde_json::to_string(&fits).unwrap());
        assert_eq!(read, fits);
        assert!(read.forget_person(Some("avtr_a")));
        assert_eq!(read.for_avatar_at(Some("avtr_a"), Some(1.60)), None);
        assert_eq!(read.for_avatar_at(Some("avtr_a"), Some(1.20)), None);
        // A file from before has no sizes: read as before.
        assert_eq!(Fits::parse(r#"{"version":2,"people":{"avtr_b":{"from_wrist":[0.0424,-0.1735,-0.0884],"width_m":0.288}}}"#).for_avatar_at(Some("avtr_b"), Some(1.5)).map(|f| f.1), Some(FitFrom::Person));
    }

    #[test]
    fn the_first_learnt_poses_are_kept_then_checked_against_the_lining_up() {
        let mut fits = Fits::default();
        assert_eq!(fits.check_offset(Some("avtr_a"), Some(1.6), [0.0; 3]), OffsetCheck::Nothing, "nothing lined up");
        fits.keep(Some("avtr_a"), lined(Some(1.6)));
        assert_eq!(fits.check_offset(Some("avtr_a"), Some(1.6), [0.004, -0.002, 0.0]), OffsetCheck::Kept);
        assert_eq!(fits.for_avatar_at(Some("avtr_a"), Some(1.6)).unwrap().0.osc_offset_m, Some([0.004, -0.002, 0.0]));
        assert_eq!(fits.check_offset(Some("avtr_a"), Some(1.6), [0.012, -0.004, 0.0]), OffsetCheck::Holds, "within what a hand lines up");
        let OffsetCheck::Moved(by) = fits.check_offset(Some("avtr_a"), Some(1.6), [0.004, 0.030, 0.0]) else { panic!("3 cm is moved") };
        assert!((by - 0.032).abs() < 1e-4, "{by}");
        // Lined up again: learnt anew.
        fits.keep(Some("avtr_a"), lined(Some(1.6)));
        assert_eq!(fits.check_offset(Some("avtr_a"), Some(1.6), [0.004, 0.030, 0.0]), OffsetCheck::Kept);
    }

    #[test]
    fn the_first_lining_up_is_offered_once_per_avatar() {
        let mut fits = Fits::default();
        assert!(!fits.first_line_up(None), "an avatar VRChat did not name");
        assert!(fits.first_line_up(Some("avtr_a")));
        assert!(fits.line_up_offered(Some("avtr_a")));
        assert!(!fits.line_up_offered(Some("avtr_a")));
        let read = Fits::parse(&serde_json::to_string(&fits).unwrap());
        assert!(!read.first_line_up(Some("avtr_a")), "never again, also after a restart");
        assert!(read.first_line_up(Some("avtr_b")));
        let mut fits = Fits::default();
        fits.keep(Some("avtr_c"), lined(None));
        assert!(!fits.first_line_up(Some("avtr_c")), "lined up before");
    }

    #[test]
    fn a_kept_offset_learns_vrchat_s_world_from_a_camera_turned_about_one_axis_and_a_moved_one_does_not_fit() {
        let world = World { yaw: 0.7, scale: 0.925, at: [3.0, 0.1, -2.0] };
        let offset = [0.012, -0.008, 0.004];
        // A held camera turned about the vertical only, at places 5 cm apart: the free fit cannot tell the offset along that axis.
        let pairs: Vec<(Matrix34, Matrix34)> = (0..12).map(|i| {
            let copy = then(&moved_by([0.05 * (i % 4) as f32, 1.2 + 0.02 * (i / 4) as f32, -0.4]), &rotation([0.0, 1.0, 0.0], (i as f32 * 4.0).to_radians()));
            (world.to_world(&then(&copy, &moved_by(offset))), copy)
        }).collect();
        let (learnt, residual) = fit_world_known(&pairs, offset).unwrap();
        assert!(residual < 1e-4 && (learnt.yaw - world.yaw).abs() < 0.003 && (learnt.scale - world.scale).abs() < 1e-3, "{learnt:?} {residual}");
        let d = sub(learnt.at, world.at);
        assert!(dot(d, d).sqrt() < 0.002, "{learnt:?}");
        // Kept 3 cm off across the turn's axis: its residual says it no longer holds.
        let (_, moved) = fit_world_known(&pairs, add(offset, [0.03, 0.0, 0.0])).unwrap();
        assert!(moved > KNOWN_OFFSET_HOLDS_M, "{moved}");
    }

    /// Round 2: with Smooth Movement never said, the pairs gathered before the poses told it were biased by the hands' lag; dropped once it
    /// is known, the world is learnt with the kept offset and the copy holds.
    #[test]
    fn with_smooth_movement_never_said_a_kept_offset_still_holds_the_copy() {
        for motion in [Motion::WristRoll, Motion::Both] {
            let r = run(motion, false, Regime { frame_ms: Some(42.0), osc: Osc::Steady, dated: true, said: false, lined_up: true, kept: true });
            assert!(r.world_learnt && r.puts == 0, "{motion:?}");
            assert!(p95(&r.errors) < 6.0 && p95(&r.wobble) < 4.0, "{motion:?}: p95 {:.2} wobble {:.2}", p95(&r.errors), p95(&r.wobble));
        }
    }

    #[test]
    fn a_lining_up_that_no_longer_holds_makes_the_drift_unsure_until_lined_up_again() {
        let mut resync = Resync::default();
        let now = std::time::Instant::now();
        assert_eq!(resync.drift(now), Drift::Unknown);
        resync.doubt();
        assert_eq!(resync.drift(now), Drift::Unsure);
        resync.undoubt();
        assert_eq!(resync.drift(now), Drift::Unknown);
    }
}
