//! Tests that turn (batch 1227 B): a simulated VRChat drawing the held camera's panel at its own frame's predicted hand, our overlay
//! placing a tool beside it by each [`Carry`], and the angle at the eye between the two at every vsync.
//!
//! What the simulation assumes (none of it is proven in a headset; the recorder of stream A measures it):
//! - SteamVR predicts by extrapolating the pose of `SAMPLE_LATENCY_S` ago with its velocity (Virtual Desktop gives the speeds).
//! - VRChat reads every pose at its `WaitGetPoses`, `WAIT_AFTER_S` after its frame's vsync, predicted for its first display, and its
//!   picture stays up until its next frame is displayed (a repeated present shows it unmoved).
//! - The compositor composes `COMPOSE_BEFORE_S` before each vsync with the overlay transforms told by then, and a device-relative
//!   overlay by the controller predicted then for that vsync's display.
//! - Stick and snap turns move nothing in SteamVR's space: a panel held in the hand and our tools on it are untouched by them, so
//!   they are the sideways and body-turn motions here.

use super::*;
use crate::overlay::orbit::camera_reckon::{then, undone};

type R3 = [[f32; 3]; 3];

fn mat(r: R3, p: [f32; 3]) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| [r[i][0], r[i][1], r[i][2], p[i]]) }
}
fn rot_of(m: &Matrix34) -> R3 {
    std::array::from_fn(|i| [m.m[i][0], m.m[i][1], m.m[i][2]])
}
fn pos_of(m: &Matrix34) -> [f32; 3] {
    [m.m[0][3], m.m[1][3], m.m[2][3]]
}
fn mul(a: &R3, b: &R3) -> R3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
fn tr(a: &R3) -> R3 {
    std::array::from_fn(|i| std::array::from_fn(|j| a[j][i]))
}
const I3: R3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
fn axis_angle(axis: [f32; 3], angle: f32) -> R3 {
    let l = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if l < 1e-9 || angle.abs() < 1e-12 {
        return I3;
    }
    let [x, y, z] = axis.map(|v| v / l);
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [[t * x * x + c, t * x * y - s * z, t * x * z + s * y], [t * x * y + s * z, t * y * y + c, t * y * z - s * x], [t * x * z - s * y, t * y * z + s * x, t * z * z + c]]
}
/// The rotation vector of `r` (axis times angle).
fn log(r: &R3) -> [f32; 3] {
    // atan2 of the skew part and the trace: exact for the small turns of a millisecond (acos of the trace is not, in f32).
    let v = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    let sin2 = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let angle = sin2.atan2(r[0][0] + r[1][1] + r[2][2] - 1.0);
    if sin2 < 1e-12 {
        return [0.0; 3];
    }
    v.map(|x| x * angle / sin2)
}
fn exp(v: [f32; 3]) -> R3 {
    let a = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    axis_angle(v, a)
}

/// A device's true pose at `t` seconds.
type Track = fn(&Motion, f64) -> Matrix34;

#[derive(Clone, Copy)]
struct Motion {
    name: &'static str,
    /// Peak angular speed, rad/s (or linear speed, m/s, for the slide).
    speed: f32,
    hand: Track,
    head: Track,
}

const HEAD_AT: [f32; 3] = [0.0, 1.6, 0.0];
const HAND_AT: [f32; 3] = [0.12, 1.3, -0.38];
/// The panel in the controller's frame, and a tool beside it on the panel's plane: about 25 cm from the controller.
const GRIP: [f32; 3] = [0.0, 0.08, -0.12];
const TOOL_ON_PANEL: [f32; 3] = [0.19, 0.04, 0.0];
/// A swing's frequency: at `speed` peak, the amplitude is speed / (2 pi f).
const SWING_HZ: f64 = 0.6;

fn swing(m: &Motion, t: f64) -> f32 {
    let w = 2.0 * std::f64::consts::PI * SWING_HZ;
    (f64::from(m.speed) / w * (w * t).sin()) as f32
}
/// A worn headset held as still as one can: tracking still moves it by a few micrometres.
fn still_head(_: &Motion, t: f64) -> Matrix34 {
    let tremor = (2e-5 * (2.0 * std::f64::consts::PI * 7.0 * t).sin()) as f32;
    mat(I3, [HEAD_AT[0] + tremor, HEAD_AT[1], HEAD_AT[2]])
}
fn still_hand(_: &Motion, _: f64) -> Matrix34 {
    mat(I3, HAND_AT)
}
/// Rolled about the forearm (the controller's -Z).
fn wrist_roll(m: &Motion, t: f64) -> Matrix34 {
    mat(axis_angle([0.0, 0.0, 1.0], swing(m, t)), HAND_AT)
}
/// Yawed and pitched about the wrist, the two out of step.
fn wrist_flick(m: &Motion, t: f64) -> Matrix34 {
    let yaw = axis_angle([0.0, 1.0, 0.0], swing(m, t));
    let pitch = axis_angle([1.0, 0.0, 0.0], swing(m, t + 0.37) * 0.7);
    mat(mul(&yaw, &pitch), HAND_AT)
}
/// The head going round the held-still panel at half a metre, looking at it.
fn head_orbit(m: &Motion, t: f64) -> Matrix34 {
    let around = swing(m, t);
    let centre = [HAND_AT[0], HEAD_AT[1], HAND_AT[2]];
    let r = axis_angle([0.0, 1.0, 0.0], around);
    let p = [centre[0] + 0.5 * r[0][2], centre[1], centre[2] + 0.5 * r[2][2]];
    mat(r, p)
}
/// The whole body turning on the spot (the person turning round): head and hand about a vertical axis through the body.
fn body_turn_of(m: &Motion, t: f64, base: Matrix34) -> Matrix34 {
    let r = axis_angle([0.0, 1.0, 0.0], swing(m, t));
    let p = pos_of(&base);
    let pivot = [0.0, p[1], 0.13];
    let off = [p[0] - pivot[0], 0.0, p[2] - pivot[2]];
    let turned = [r[0][0] * off[0] + r[0][2] * off[2], 0.0, r[2][0] * off[0] + r[2][2] * off[2]];
    mat(mul(&r, &rot_of(&base)), [pivot[0] + turned[0], p[1], pivot[2] + turned[2]])
}
fn body_hand(m: &Motion, t: f64) -> Matrix34 {
    body_turn_of(m, t, wrist_roll(m, t))
}
fn body_head(m: &Motion, t: f64) -> Matrix34 {
    body_turn_of(m, t, still_head(m, t))
}
fn both_hand(m: &Motion, t: f64) -> Matrix34 {
    wrist_roll(m, t)
}
fn slide(m: &Motion, t: f64) -> Matrix34 {
    let w = 2.0 * std::f64::consts::PI * SWING_HZ;
    let x = (f64::from(m.speed) / w * (w * t).sin()) as f32;
    mat(I3, [HAND_AT[0] + x, HAND_AT[1], HAND_AT[2]])
}

fn motions() -> Vec<Motion> {
    let mut out = Vec::new();
    for deg in [60.0_f32, 200.0] {
        let s = deg.to_radians();
        out.push(Motion { name: "wrist roll", speed: s, hand: wrist_roll, head: still_head });
        out.push(Motion { name: "wrist yaw/pitch", speed: s, hand: wrist_flick, head: still_head });
        out.push(Motion { name: "head orbit", speed: s, hand: still_hand, head: head_orbit });
        out.push(Motion { name: "roll + orbit", speed: s, hand: both_hand, head: head_orbit });
        out.push(Motion { name: "body turn", speed: s, hand: body_hand, head: body_head });
    }
    for mps in [0.3_f32, 0.7] {
        out.push(Motion { name: "sideways", speed: mps, hand: slide, head: still_head });
    }
    out
}

/// SteamVR's samples arrive this late; a prediction extrapolates the last one with its velocity.
const SAMPLE_LATENCY_S: f64 = 0.012;
const WAIT_AFTER_S: f64 = 0.002;
const COMPOSE_BEFORE_S: f64 = 0.002;
const PHOTONS_S: f64 = 0.0139;

/// SteamVR's prediction, made at `made`, of the device at `target`.
fn predicted(track: Track, m: &Motion, made: f64, target: f64) -> Matrix34 {
    let at = made - SAMPLE_LATENCY_S;
    let eps = 0.001;
    let (now, before) = (track(m, at), track(m, at - eps));
    let w = log(&mul(&rot_of(&now), &tr(&rot_of(&before)))).map(|v| v / eps as f32);
    let v: [f32; 3] = std::array::from_fn(|i| (pos_of(&now)[i] - pos_of(&before)[i]) / eps as f32);
    let dt = (target - at) as f32;
    mat(mul(&exp(w.map(|x| x * dt)), &rot_of(&now)), std::array::from_fn(|i| pos_of(&now)[i] + v[i] * dt))
}

fn tool(hand: &Matrix34) -> [f32; 3] {
    let panel = then(hand, &mat(I3, GRIP));
    let p = then(&panel, &mat(I3, TOOL_ON_PANEL));
    pos_of(&p)
}

/// The angle at the eye between two points, milliradians.
fn mrad(eye: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let d: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
    let to: [f32; 3] = std::array::from_fn(|i| (a[i] + b[i]) / 2.0 - eye[i]);
    let far = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    // Only what is across the line of sight is seen.
    let along = (d[0] * to[0] + d[1] * to[1] + d[2] * to[2]) / far;
    let across = ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) - along * along).max(0.0).sqrt();
    across / far * 1000.0
}

#[derive(Clone, Copy, Debug)]
struct Setup {
    display_hz: f64,
    /// VRChat's frame times (ms), in turn, each for `change_s`: its frame rate changes while the camera is held.
    frames_ms: &'static [f64],
    change_s: f64,
    /// Each frame's time is off by up to this (ms), at random.
    jitter_ms: f64,
    /// Our loop stops from 2.0 s for this long.
    stall_s: f64,
    /// The compositor keeps one record per vsync (VRChat's frame repeated, more presents) rather than one per VRChat frame.
    per_vsync: bool,
    /// SteamVR predicts each frame for the vsync it expects it shown on (the last frame's length) rather than the next vsync.
    predicts_ahead: bool,
    /// VRChat's frames on a steady beat (each up on the first vsync at or after it, 0.3 ms of jitter) rather than each frame's time
    /// drawn at random about the frame time (`jitter_ms`). Which of the two VRChat does is unproven.
    patterned: bool,
    /// What the overlay does with the twin's next frame and its chance.
    pick: Pick,
    /// Forced, or None: the twin's own choice.
    predictor: Option<Predictor>,
    /// Our turns every this many seconds whatever the carry (Optimized mode: 33 ms), rather than per vsync held (11 ms before).
    turn_every_s: Option<f64>,
    /// SteamVR's motion smoothing: the vsyncs between VRChat's frames show its last two frames' motion carried on (the panel's
    /// picture extrapolated, as its pixels move), flagged on the records; and whether the twin follows it.
    smoothing: bool,
    follow_smoothing: bool,
}

/// What is placed when VRChat's next frame may or may not be up on the vsync landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    /// The two frames' hands weighed by the chance.
    Blend,
    /// The frame the twin is sure of by the vsync landed on, never its chance of the next.
    Surely,
    /// The frame up NOW (on the last vsync), never a later one: "never ahead".
    Current,
    /// The likelier of the two.
    Likelier,
    /// The shared frame clock's reading ([`FrameTwin::read`], [`FrameTwin::hands_read`]): what the camera places by.
    Read,
}

#[derive(Debug)]
struct Scored {
    p95: f32,
    max: f32,
    /// Longest run of vsyncs above 3 mrad.
    stretch: usize,
    /// Transform calls per second for the tool.
    calls: f32,
    /// Vsyncs where the likelier of the twin's two frames was the one up, of those scored.
    hit: f32,
    /// p95 over the vsyncs where it was, and where it was not.
    p95_hit: f32,
    p95_miss: f32,
}

const BASE: Setup = Setup { display_hz: 72.0, frames_ms: &[27.8], change_s: 10.0, jitter_ms: 2.0, stall_s: 0.0, per_vsync: false, predicts_ahead: false, patterned: false, pick: Pick::Blend, predictor: None, turn_every_s: None, smoothing: false, follow_smoothing: true };
/// VRChat's frame times the owner's headsets see, alone and changing every 0.6 s.
const FRAME_TIMES: [&[f64]; 6] = [&[11.0], &[14.0], &[28.0], &[42.0], &[58.0], &[58.0, 28.0, 14.0, 42.0, 11.0, 28.0, 58.0]];

/// One VRChat frame: when it begins (its `WaitGetPoses`), the moment its poses are predicted for, and the vsync it is first shown on.
#[derive(Clone, Copy, Debug)]
struct Frame {
    begins: f64,
    render: f64,
    shown_from: f64,
}

fn vrchat_frames(setup: &Setup, until: f64) -> Vec<Frame> {
    let period = 1.0 / setup.display_hz;
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut out = Vec::new();
    let (mut k, mut last) = (0_i64, None);
    let mut beat = 0.0_f64;
    while k as f64 * period < until {
        let b = k as f64 * period;
        let vsyncs = if setup.patterned {
            let ms = setup.frames_ms[((beat / setup.change_s) as usize) % setup.frames_ms.len()] + 0.3 * (2.0 * random() - 1.0);
            beat = (beat + ms / 1000.0).max(b + 1e-6);
            (((beat / period) - 1e-9).ceil() as i64 - k).max(1)
        } else {
            let ms = setup.frames_ms[((b / setup.change_s) as usize) % setup.frames_ms.len()] + setup.jitter_ms * (2.0 * random() - 1.0);
            ((ms / 1000.0) / period).round().max(1.0) as i64
        };
        let expected = if setup.predicts_ahead { last.unwrap_or(vsyncs) } else { 1 };
        out.push(Frame { begins: b, render: b + expected as f64 * period + PHOTONS_S, shown_from: (k + vsyncs) as f64 * period });
        last = Some(vsyncs);
        k += vsyncs;
    }
    out
}

/// Plays `m` for 4.5 s under `setup`, our overlay placing the tool by `carry` (the twin learning VRChat's clock from the compositor's
/// records and SteamVR's history when `learn`, else given it as a perfect fit would find it), and scores every vsync from 1 s.
fn play(m: &Motion, setup: Setup, carry: Carry, learn: bool) -> Scored {
    let period = 1.0 / setup.display_hz;
    let frames = vrchat_frames(&setup, 5.0);
    let base = Instant::now();
    let instant = |t: f64| base + Duration::from_secs_f64(t);
    // The compositor's clock is SteamVR's: 1000 s ahead of ours.
    let sys = |t: f64| t + 1000.0;
    let hand_of = |f: &Frame| predicted(m.hand, m, f.begins + WAIT_AFTER_S, f.render);
    let head_of = |f: &Frame| predicted(m.head, m, f.begins + WAIT_AFTER_S, f.render);
    // The VRChat frame shown on vsync `v`.
    let shown_at = |v: f64| frames.iter().rposition(|f| f.shown_from <= v + 1e-9);
    // When the twin counts a frame from: its beginning, or (one record per vsync) the first vsync it is shown on.
    let counted = |n: usize| if setup.per_vsync { frames[n].shown_from } else { frames[n].begins };
    let mut twin = FrameTwin::new(base);
    twin.predictor = setup.predictor;
    twin.follow_smoothing = setup.follow_smoothing;
    let flags = if setup.smoothing { MOTION_SMOOTHED } else { 0 };
    // The likelier frame's render moment the twin gave at each turn (seconds from `base`).
    let mut likelier: Vec<(f64, f64)> = Vec::new();
    // Our turns: free running every 11 ms (as before), or one per vsync 1 ms after it (held: paced as an animation).
    let paced = carry != Carry::Turn;
    let mut turns: Vec<f64> = Vec::new();
    let mut t = 0.0037;
    while t < 4.5 {
        if !(t >= 2.0 && t < 2.0 + setup.stall_s) {
            turns.push(t);
        }
        t = match setup.turn_every_s {
            Some(every) => t + every,
            None if paced => ((t / period).floor() + 1.0) * period + 0.001,
            None => t + 0.011,
        };
    }
    // What the compositor has: absolute (room) or relative to the controller, and when told.
    #[derive(Clone, Copy)]
    enum Told {
        Room(Matrix34),
        Hand(Matrix34),
    }
    let mut told: Vec<(f64, Told)> = Vec::new();
    let mut last: Option<Told> = None;
    let mut calls = 0usize;
    for &t in &turns {
        let v = (t / period + 1e-9).floor() * period;
        // The compositor's newest record: of VRChat's frame shown on the last vsync.
        if let Some(n) = shown_at(v) {
            let record = if setup.per_vsync {
                let presents = ((v - frames[n].shown_from) / period).round() as u32 + 1;
                FrameSeen { index: (v / period).round() as u32, system_s: sys(v), presents, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(head_of(&frames[n])), reprojection: flags }
            } else {
                FrameSeen { index: n as u32, system_s: sys(frames[n].begins), presents: ((frames[n + 1].begins - frames[n].begins) / period).round() as u32, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(head_of(&frames[n])), reprojection: flags }
            };
            twin.observe(instant(t), instant(v), record);
            if learn {
                let mut history = |s: f32| Some((m.head)(m, t + f64::from(s)));
                twin.learn(instant(t), &mut history);
            } else {
                // Given: every frame shown so far fitted perfectly, on the twin's own clock (it runs behind by the least delay a
                // record was seen with).
                let bias = twin.link().unwrap() - (0.0 - sys(0.0));
                for anchor in [Anchor::Own, Anchor::Next] {
                    let leads = &mut twin.leads[anchor as usize];
                    leads.clear();
                    for k in n.saturating_sub(LEADS_KEPT)..n {
                        leads.push_back((frames[k].render - counted(k + anchor as usize) - bias) as f32);
                    }
                }
            }
        }
        // Our prediction to the next vsync and its photons (`frame - since`, the frame rounded up to a millisecond).
        let since = t - v;
        let frame_ms = (period * 1000.0).ceil() / 1000.0;
        let display_in = (frame_ms - since).clamp(0.0, 0.05) + PHOTONS_S;
        let hand_display = predicted(m.hand, m, t, t + display_in);
        let wanted = match carry {
            Carry::Turn => Told::Room(hand_display),
            Carry::Frame | Carry::Device => {
                let landing_in = (display_in - PHOTONS_S) as f32;
                if let Some(at) = twin.drawing(instant(t)) {
                    twin.hands_for(at, || [Some(predicted(m.hand, m, t, signed(base, at))), None]);
                }
                let shown = if setup.pick == Pick::Current { twin.shown(instant(t), 0.0) } else { twin.shown(instant(t), landing_in) };
                if let Some(shown) = shown {
                    let pick = match shown.next {
                        Some((next, w)) if w >= 0.5 => next,
                        _ => shown.render,
                    };
                    likelier.push((t, signed(base, pick)));
                }
                let twin_hand = if setup.pick == Pick::Read {
                    twin.read(instant(t), landing_in).and_then(|r| twin.hands_read(&r, &mut |at| [Some(predicted(m.hand, m, t, signed(base, at))), None])[0])
                } else { shown.map(|shown| {
                    let mut at = |at: Instant| twin.hands_for(at, || [Some(predicted(m.hand, m, t, signed(base, at))), None])[0].unwrap();
                    let up = at(shown.render);
                    let up = match (shown.next, setup.pick) {
                        (Some((next, w)), Pick::Blend) => blend(&up, &at(next), w),
                        (Some((next, w)), Pick::Likelier) if w >= 0.5 => at(next),
                        _ => up,
                    };
                    match twin.smoothing(instant(t), landing_in).and_then(|(before, w)| twin.held_for(before).map(|b| (b, w))) {
                        Some((before, w)) => extrapolate(&before[0].unwrap(), &up, w),
                        None => up,
                    }
                }) };
                let hand = twin_hand.unwrap_or(hand_display);
                if carry == Carry::Frame { Told::Room(hand) } else { Told::Hand(then(&undone(&hand_display), &hand)) }
            }
        };
        let same = match (last, wanted) {
            (Some(Told::Room(a)), Told::Room(b)) | (Some(Told::Hand(a)), Told::Hand(b)) => a.m == b.m,
            _ => false,
        };
        if !same {
            calls += 1;
            told.push((t, wanted));
            last = Some(wanted);
        }
    }
    // Every vsync from 1 s: VRChat's shown frame against our tool.
    let mut errors = Vec::new();
    let (mut hits, mut misses) = (Vec::new(), Vec::new());
    let mut run = 0usize;
    let mut stretch = 0usize;
    let mut v = (1.0 / period).ceil() * period;
    while v < 4.4 {
        let compose = v - COMPOSE_BEFORE_S;
        let n = shown_at(v).unwrap();
        let up = &frames[n];
        let theirs = tool(&hand_of(up));
        // Motion smoothing: between VRChat's frames its last two pictures' motion carried on (the panel's pixels, so its points).
        let theirs = if setup.smoothing && n >= 1 && v > up.shown_from + period / 2.0 {
            let before = tool(&hand_of(&frames[n - 1]));
            let past = ((v - up.shown_from) / (up.shown_from - frames[n - 1].shown_from)).min(1.0) as f32;
            std::array::from_fn(|i| theirs[i] + (theirs[i] - before[i]) * past)
        } else {
            theirs
        };
        let Some((_, ours)) = told.iter().rev().find(|(at, _)| *at <= compose) else {
            v += period;
            continue;
        };
        let ours = match ours {
            Told::Room(hand) => tool(hand),
            Told::Hand(rel) => tool(&then(&predicted(m.hand, m, compose, v + PHOTONS_S), rel)),
        };
        let eye = pos_of(&(m.head)(m, v + PHOTONS_S));
        let e = mrad(eye, ours, theirs);
        errors.push(e);
        if let Some((_, pick)) = likelier.iter().rev().find(|(at, _)| *at <= compose) {
            if (pick - up.render).abs() < 0.004 { hits.push(e) } else { misses.push(e) }
        }
        run = if e > 3.0 { run + 1 } else { 0 };
        stretch = stretch.max(run);
        v += period;
    }
    let p95 = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        if v.is_empty() { 0.0 } else { v[(v.len() * 95) / 100] }
    };
    let hit = hits.len() as f32 / (hits.len() + misses.len()).max(1) as f32;
    Scored { p95: p95(&mut errors), max: *errors.last().unwrap(), stretch, calls: calls as f32 / 4.5, hit, p95_hit: p95(&mut hits), p95_miss: p95(&mut misses) }
}

/// Every setup the tests turn under: 72, 90 and 120 Hz; VRChat's frame times of 11, 14, 28, 42 and 58 ms and all of them changing
/// every 0.6 s, each with 2 ms of jitter; records per VRChat frame or per vsync; predicted for the next vsync or the one expected.
fn setups() -> Vec<Setup> {
    let mut out = Vec::new();
    for display_hz in [72.0, 90.0, 120.0] {
        for frames_ms in FRAME_TIMES {
            for (per_vsync, predicts_ahead) in [(false, false), (false, true), (true, false), (true, true)] {
                out.push(Setup { display_hz, frames_ms, change_s: 0.6, per_vsync, predicts_ahead, ..BASE });
            }
        }
    }
    out
}

fn label(s: &Setup) -> String {
    let ms = if s.frames_ms.len() > 1 { "changing".to_string() } else { format!("{:.0} ms", s.frames_ms[0]) };
    format!("{:>3.0} Hz {:>8} {} {}", s.display_hz, ms, if s.per_vsync { "per-vsync" } else { "per-frame" }, if s.predicts_ahead { "ahead" } else { "next " })
}

/// Whether every frame time of `s` lasts the same number of vsyncs whatever its jitter: then which VRChat frame is up on a vsync
/// follows from the frames seen. On a vsync's edge (28 ms at 90 Hz: frames of 2 and 3 vsyncs at random), it cannot be known
/// before the vsync from an overlay.
fn steady(s: &Setup) -> bool {
    let period_ms = 1000.0 / s.display_hz;
    s.frames_ms.len() == 1 && s.frames_ms.iter().all(|ms| ((ms - s.jitter_ms) / period_ms).round() == ((ms + s.jitter_ms) / period_ms).round())
}

/// The table the notes quote, and the pass line. Steady frame times (every frame the same number of vsyncs): the twin's p95
/// within 3 mrad with never more than two vsyncs in a row above it, for every motion when placed in the room by VRChat's frame,
/// and for the hand's motions when carried by the controller (whose own prediction differs from ours by what the simulated
/// prediction gets wrong in 11 ms: most on the whole-body turn). Frame times on a vsync's edge and changing: better than before
/// over all motions and setups. Run with `--nocapture` for the worst of each setup and of each motion.
#[test]
fn held_tools_stay_on_vrchats_panel_while_turning() {
    let mut failures = Vec::new();
    let mut by_motion: Vec<(String, [f32; 3])> = Vec::new();
    let mut unsteady: [Vec<f32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    println!("setup -> worst over the motions: p95 mrad / longest vsyncs over 3 mrad / calls per s: turn | frame | device");
    for setup in setups() {
        let mut worst = [(0.0_f32, 0_usize, 0.0_f32); 3];
        for (i, m) in motions().iter().enumerate() {
            let scored = [Carry::Turn, Carry::Frame, Carry::Device].map(|c| play(m, setup, c, false));
            for c in 0..3 {
                worst[c] = (worst[c].0.max(scored[c].p95), worst[c].1.max(scored[c].stretch), worst[c].2.max(scored[c].calls));
            }
            let name = format!("{} {:.0}", m.name, if m.name == "sideways" { m.speed * 100.0 } else { m.speed.to_degrees() });
            if by_motion.len() <= i {
                by_motion.push((name, [0.0; 3]));
            }
            for c in 0..3 {
                by_motion[i].1[c] = by_motion[i].1[c].max(scored[c].p95);
            }
            if steady(&setup) {
                let [turn, frame, device] = &scored;
                let mut check = |what: &str, s: &Scored| {
                    if s.p95 > 3.0 || s.stretch > 2 {
                        failures.push(format!("{} on {}: {what} {s:?}, before {turn:?}", by_motion[i].0, label(&setup)));
                    }
                };
                check("frame", frame);
                if m.name != "body turn" {
                    check("device", device);
                }
            } else {
                for c in 0..3 {
                    unsteady[c].push(scored[c].p95);
                }
            }
        }
        println!("{} {} -> {:6.2}/{:3}/{:4.0} | {:6.2}/{:3}/{:4.0} | {:6.2}/{:3}/{:4.0}", label(&setup), if steady(&setup) { "steady" } else { "edge  " }, worst[0].0, worst[0].1, worst[0].2, worst[1].0, worst[1].1, worst[1].2, worst[2].0, worst[2].1, worst[2].2);
    }
    println!("motion (deg/s, or cm/s) -> worst p95 over the setups: turn | frame | device");
    for (name, w) in &by_motion {
        println!("{name:20} -> {:6.2} | {:6.2} | {:6.2}", w[0], w[1], w[2]);
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let [mut turn, mut frame, mut device] = unsteady;
    let (turn, frame, device) = (median(&mut turn), median(&mut frame), median(&mut device));
    println!("on a vsync's edge or changing, median p95: turn {turn:.2} | frame {frame:.2} | device {device:.2}");
    assert!(failures.is_empty(), "{} fail:\n{}", failures.len(), failures.join("\n"));
    assert!(frame < turn && device < turn, "turn {turn} frame {frame} device {device}");
}

/// A stall of our loop (300 and 500 ms, as seen in the logs): carried by the controller, the tools stay near the panel; told in the
/// room, they stop in the air.
#[test]
fn a_stalled_loop_never_leaves_the_tools_in_the_air() {
    for stall_s in [0.3, 0.5] {
        for frames_ms in [FRAME_TIMES[2], FRAME_TIMES[5]] {
            let setup = Setup { stall_s, frames_ms, change_s: 0.6, ..BASE };
            for m in motions() {
                let frame = play(&m, setup, Carry::Frame, false);
                let device = play(&m, setup, Carry::Device, false);
                println!("{:16} {:5.2} {} stall {stall_s} -> frame max {:7.2}, device max {:7.2} p95 {:5.2}", m.name, m.speed, label(&setup), frame.max, device.max, device.p95);
                assert!(device.max < frame.max || frame.max < 3.0, "{} at {}: device {device:?} frame {frame:?}", m.name, m.speed);
            }
        }
    }
}

/// The move that failed: a wrist roll at 200 deg/s at 36 fps. Before: tens of milliradians at the 95th percentile; with VRChat's
/// frame's hand, under the pass line, and with fewer calls.
#[test]
fn a_fast_wrist_roll_at_36_fps_no_longer_tears_the_tools_off() {
    let roll = Motion { name: "wrist roll", speed: 200f32.to_radians(), hand: wrist_roll, head: still_head };
    let before = play(&roll, BASE, Carry::Turn, false);
    let frame = play(&roll, BASE, Carry::Frame, false);
    let device = play(&roll, BASE, Carry::Device, false);
    assert!(before.p95 > 10.0, "{before:?}");
    assert!(frame.p95 < 1.5 && device.p95 < 3.0, "{frame:?} {device:?}");
    assert!(frame.calls < before.calls / 2.0, "{frame:?} {before:?}");
    assert!(device.calls < before.calls, "{device:?} {before:?}");
}

/// Learnt rather than known: the twin finds VRChat's render moment from the compositor's head poses and the head's history while the
/// person turns, and then places as well as with the clock known.
#[test]
fn the_render_moment_is_learnt_on_the_head_while_turning() {
    let m = Motion { name: "roll + orbit", speed: 120f32.to_radians(), hand: both_hand, head: head_orbit };
    let mut learnt_worst = 0.0_f32;
    for setup in [BASE, Setup { frames_ms: FRAME_TIMES[4], ..BASE }, Setup { per_vsync: true, predicts_ahead: true, ..BASE }] {
        let learnt = play(&m, setup, Carry::Frame, true);
        let known = play(&m, setup, Carry::Frame, false);
        learnt_worst = learnt_worst.max(learnt.p95);
        // A fit lands within a fraction of a millisecond: the compositor's head is a prediction, the history the truth.
        assert!(learnt.p95 <= known.p95 + 1.5, "{setup:?}: learnt {learnt:?} known {known:?}");
        assert!(learnt.p95 <= 3.0, "{learnt:?}");
    }
    println!("learnt, worst p95 {learnt_worst:.2}");
}

/// The twin's own learning, alone: a turning head, a frame every 27.8 ms, the compositor's `hmd_pose` predicted for each frame's
/// display; the lead comes out within a millisecond of the truth, and a still head teaches nothing.
#[test]
fn the_lead_is_found_within_a_millisecond_and_not_from_a_still_head() {
    let m = Motion { name: "head orbit", speed: 90f32.to_radians(), hand: still_hand, head: head_orbit };
    let base = Instant::now();
    let mut twin = FrameTwin::new(base);
    let period = 1.0 / 72.0;
    let truth = period + PHOTONS_S;
    let mut kinds = (0, 0, 0);
    let mut t = 0.0;
    while t < 3.0 {
        let n = (t / (2.0 * period)).floor() as i64 - 1;
        if n >= 0 {
            let vs = n as f64 * 2.0 * period;
            let head = predicted(m.head, &m, vs + WAIT_AFTER_S, vs + truth);
            twin.observe(base + Duration::from_secs_f64(t), base + Duration::from_secs_f64(t), FrameSeen { index: n as u32, system_s: vs + 50.0, presents: 1, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(head), reprojection: 0 });
            let mut history = |s: f32| Some((m.head)(&m, t + f64::from(s)));
            match twin.learn(base + Duration::from_secs_f64(t), &mut history) {
                Some(Fitted::Learnt { .. }) => kinds.0 += 1,
                Some(Fitted::TooStill) => kinds.1 += 1,
                Some(Fitted::NoMatch) => kinds.2 += 1,
                None => {}
            }
        }
        t += 0.011;
    }
    let lead = twin.lead().expect("learnt");
    // The compositor's pose is a prediction made from a sample SAMPLE_LATENCY_S old; the history is the truth: they agree at the
    // render moment to within the prediction's error. The lead is on the twin's own clock: the render moment it gives, on ours, is
    // the truth.
    let frame_sys = 10.0 * 2.0 * period + 50.0;
    let render = signed(base, twin.instant_of(frame_sys + f64::from(lead)).unwrap());
    assert!((render - (frame_sys - 50.0 + truth)).abs() < 0.001, "render {render}, truth {}, fits {kinds:?}", frame_sys - 50.0 + truth);
    assert!(twin.ready());
    assert!((twin.interval().unwrap() - 2.0 * period).abs() < 1e-6);

    let still = Motion { name: "still", speed: 0.0, hand: still_hand, head: still_head };
    let mut twin = FrameTwin::new(base);
    let mut t = 0.0;
    let mut learnt = 0;
    while t < 2.0 {
        let n = (t / (2.0 * period)).floor() as i64 - 1;
        if n >= 0 {
            let vs = n as f64 * 2.0 * period;
            twin.observe(base + Duration::from_secs_f64(t), base + Duration::from_secs_f64(t), FrameSeen { index: n as u32, system_s: vs + 50.0, presents: 1, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(still_head(&still, vs)), reprojection: 0 });
            let mut history = |s: f32| Some(still_head(&still, t + f64::from(s)));
            learnt += usize::from(matches!(twin.learn(base + Duration::from_secs_f64(t), &mut history), Some(Fitted::Learnt { .. })));
        }
        t += 0.011;
    }
    assert_eq!(learnt, 0);
    assert!(!twin.ready());
}

/// One sample of the hands per VRChat frame: asked again for the frame shown, the twin gives the hands it holds, never a new sample.
#[test]
fn the_hands_are_held_for_the_frame_shown() {
    let base = Instant::now();
    let mut twin = FrameTwin::new(base);
    let at = |s: f64| base + Duration::from_secs_f64(s);
    let a = mat(I3, [0.0, 1.0, 0.0]);
    let b = mat(I3, [0.0, 2.0, 0.0]);
    assert_eq!(twin.hands_for(at(0.10), || [Some(a), None])[0].unwrap().m, a.m);
    // The same frame's moment, as an overlay turn a vsync later computes it (within the clocks' rounding): the same hands.
    assert_eq!(twin.hands_for(at(0.1012), || [Some(b), None])[0].unwrap().m, a.m);
    assert_eq!(twin.hands_for(at(0.1278), || [Some(b), None])[0].unwrap().m, b.m);
    assert_eq!(twin.hands_for(at(0.10), || [Some(b), None])[0].unwrap().m, a.m);
    twin.release();
    assert_eq!(twin.hands_for(at(0.1278), || [Some(a), None])[0].unwrap().m, a.m);
}

/// A grip's press is taken in the first VRChat frame that read input after it: its render moment, not our poll's.
#[test]
fn a_take_is_dated_by_the_frame_that_read_it() {
    let base = Instant::now();
    let mut twin = FrameTwin::new(base);
    let period = 1.0 / 72.0;
    // Each frame's record is seen as the frame begins (the assumption the take's dating rests on: see `first_frame_after`).
    for n in 0..10u32 {
        let vs = f64::from(n) * 2.0 * period;
        twin.observe(base + Duration::from_secs_f64(vs + 0.002), base + Duration::from_secs_f64(vs + 0.002), FrameSeen { index: n, system_s: vs + 50.0, presents: 1, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: None, reprojection: 0 });
    }
    for _ in 0..LEADS_NEEDED {
        twin.leads[Anchor::Own as usize].push_back(0.0278);
    }
    // Frame 6 begins at 6 * 27.8 ms + 2 ms; a press 1 ms before is read there, one 1 ms after in frame 7.
    let begins = 6.0 * 2.0 * period + 0.002;
    let in6 = twin.first_frame_after(base + Duration::from_secs_f64(begins - 0.001)).unwrap();
    let in7 = twin.first_frame_after(base + Duration::from_secs_f64(begins + 0.001)).unwrap();
    // The lead is on the twin's clock, 2 ms behind ours (the records seen 2 ms after their time).
    let at = |i: Instant| signed(base, i);
    assert!((at(in6) - (6.0 * 2.0 * period + 0.0278 + 0.002)).abs() < 1e-4, "{}", at(in6));
    assert!((at(in7) - (7.0 * 2.0 * period + 0.0278 + 0.002)).abs() < 1e-4, "{}", at(in7));
}

/// The retimed panel keeps what was done to it in the hand.
#[test]
fn retiming_keeps_the_grip() {
    let hand_now = mat(axis_angle([0.0, 0.0, 1.0], 0.4), [0.1, 1.2, -0.3]);
    let hand_twin = mat(axis_angle([0.0, 1.0, 0.0], -0.2), [0.12, 1.21, -0.31]);
    let grip = mat(axis_angle([1.0, 0.0, 0.0], 0.3), GRIP);
    let frame = then(&hand_now, &grip);
    let out = retimed(&frame, &hand_now, &hand_twin);
    let want = then(&hand_twin, &grip);
    for i in 0..3 {
        for j in 0..4 {
            assert!((out.m[i][j] - want.m[i][j]).abs() < 1e-5);
        }
    }
}

/// The frame rates of the owner's evidence (VRChat's own FPS every 10 s, 353 samples on 2026-12-17: median 36.7, a quarter at 74
/// and over, a twentieth at 85 and over, 17 at the low end): 27.2, 13.5, 11.8 and 55 ms, alone and changing every 0.6 s, at 72 and
/// 90 Hz. Per regime: how often the twin's likelier frame is the one up on the vsync (hit), the p95 when it is and when it is not,
/// for each predictor and each pick. Run with `--nocapture` for the table the notes quote.
#[test]
fn whether_vrchats_next_frame_is_up_is_told_per_regime() {
    const EVIDENCE: [&[f64]; 5] = [&[27.2], &[13.5], &[11.8], &[55.0], &[27.2, 13.5, 27.2, 11.8, 55.0, 27.2]];
    let probe = [
        Motion { name: "wrist roll", speed: 200f32.to_radians(), hand: wrist_roll, head: still_head },
        Motion { name: "wrist yaw/pitch", speed: 60f32.to_radians(), hand: wrist_flick, head: still_head },
        Motion { name: "body turn", speed: 60f32.to_radians(), hand: body_hand, head: body_head },
    ];
    println!("regime -> hit share/phase/middle/chosen | p95 (hit/miss) chosen | p95 worst motion: share blend, phase blend, middle blend, chosen: blend, surely, likelier, current (never ahead)");
    let mut worse = Vec::new();
    for display_hz in [72.0, 90.0] {
        for frames_ms in EVIDENCE {
            for patterned in [false, true] {
                let setup = Setup { display_hz, frames_ms, change_s: 0.6, patterned, ..BASE };
                let mut row = [0.0_f32; 4];
                let mut p95 = [0.0_f32; 7];
                let (mut hit_p95, mut miss_p95) = (0.0_f32, 0.0_f32);
                for m in &probe {
                    let runs = [(Some(Predictor::Share), Pick::Blend), (Some(Predictor::Phase), Pick::Blend), (Some(Predictor::Middle), Pick::Blend), (None, Pick::Blend), (None, Pick::Surely), (None, Pick::Likelier), (None, Pick::Current)]
                        .map(|(predictor, pick)| play(m, Setup { predictor, pick, ..setup }, Carry::Frame, false));
                    for i in 0..4 {
                        row[i] += runs[i].hit / probe.len() as f32;
                    }
                    hit_p95 = hit_p95.max(runs[3].p95_hit);
                    miss_p95 = miss_p95.max(runs[3].p95_miss);
                    for i in 0..7 {
                        p95[i] = p95[i].max(runs[i].p95);
                    }
                }
                let ms = if frames_ms.len() > 1 { "changing".to_string() } else { format!("{:.1} ms", frames_ms[0]) };
                let regime = format!("{display_hz:>3.0} Hz {ms:>9} {}", if patterned { "beat  " } else { "random" });
                println!("{regime} -> {:5.1}% / {:5.1}% / {:5.1}% / {:5.1}% | {:5.2} / {:6.2} | {:6.2} {:6.2} {:6.2} | {:6.2} {:6.2} {:6.2} {:6.2}", row[0] * 100.0, row[1] * 100.0, row[2] * 100.0, row[3] * 100.0, hit_p95, miss_p95, p95[0], p95[1], p95[2], p95[3], p95[4], p95[5], p95[6]);
                // The twin's choice never does worse than the share (as before) by more than noise.
                if row[3] + 0.02 < row[0] || p95[3] > p95[0] * 1.1 + 0.3 {
                    worse.push(regime);
                }
            }
        }
    }
    assert!(worse.is_empty(), "the twin's choice does worse than the share on {worse:?}");
}

/// A loop held up to 33 ms a turn (a heavy page, a busy computer; Optimized's pace until batch 1235), held camera included: carried by the controller the tools keep to the panel
/// between our turns (SteamVR moves them every vsync), placed in the room they stand still for two or three vsyncs. The table the
/// notes quote; run with `--nocapture`.
#[test]
fn with_slow_turns_the_controller_carries_the_tools_between_them() {
    let mut worst = [0.0_f32; 3];
    for frames_ms in [FRAME_TIMES[2], FRAME_TIMES[5]] {
        for display_hz in [72.0, 90.0] {
            let setup = Setup { display_hz, frames_ms, change_s: 0.6, turn_every_s: Some(0.033), ..BASE };
            for m in motions() {
                let s = [Carry::Turn, Carry::Frame, Carry::Device].map(|c| play(&m, setup, c, false));
                println!("{:16} {:5.2} {} slow turns -> p95 turn {:6.2} frame {:6.2} device {:6.2}, calls/s {:4.0} {:4.0} {:4.0}", m.name, m.speed, label(&setup), s[0].p95, s[1].p95, s[2].p95, s[0].calls, s[1].calls, s[2].calls);
                for c in 0..3 {
                    worst[c] = worst[c].max(s[c].p95);
                }
            }
        }
    }
    println!("slow turns, worst p95: turn {:.2} frame {:.2} device {:.2}", worst[0], worst[1], worst[2]);
    assert!(worst[2] < worst[1] && worst[2] < worst[0], "{worst:?}");
}

/// The twin's own cost per overlay turn while the camera is held (release build: `cargo test --release ... twin_cost -- --ignored
/// --nocapture`): a 90 Hz loop, VRChat at 36 fps, the head turning; SteamVR's calls counted, not timed (no SteamVR here).
#[test]
#[ignore]
fn twin_cost() {
    for read in [false, true] {
        twin_cost_of(read);
    }
}

fn twin_cost_of(read: bool) {
    let m = Motion { name: "roll + orbit", speed: 120f32.to_radians(), hand: both_hand, head: head_orbit };
    let setup = Setup { display_hz: 90.0, frames_ms: &[27.2], ..BASE };
    let period = 1.0 / setup.display_hz;
    let frames = vrchat_frames(&setup, 31.0);
    let base = Instant::now();
    let instant = |t: f64| base + Duration::from_secs_f64(t);
    let mut twin = FrameTwin::new(base);
    let (mut asks, mut samples, mut turns) = (0usize, 0usize, 0usize);
    let mut spent = Duration::ZERO;
    let mut t = 0.001;
    while t < 30.0 {
        let v = (t / period + 1e-9).floor() * period;
        let Some(n) = frames.iter().rposition(|f| f.shown_from <= v + 1e-9) else {
            t = ((t / period).floor() + 1.0) * period + 0.001;
            continue;
        };
        let f = frames[n];
        let record = FrameSeen { index: n as u32, system_s: f.begins + 1000.0, presents: 2, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(predicted(m.head, &m, f.begins + WAIT_AFTER_S, f.render)), reprojection: 0 };
        let hand = predicted(m.hand, &m, t, t + 0.02);
        let started = Instant::now();
        twin.observe(instant(t), instant(v), record);
        let mut history = |s: f32| {
            asks += 1;
            Some((m.head)(&m, t + f64::from(s)))
        };
        twin.learn(instant(t), &mut history);
        let mut sample = || {
            samples += 1;
            [Some(hand), None]
        };
        if let Some(at) = twin.drawing(instant(t)) {
            twin.hands_for(at, &mut sample);
        }
        if read {
            if let Some(placed) = twin.read(instant(t), 0.01).and_then(|r| twin.hands_read(&r, &mut |_| sample())[0]) {
                std::hint::black_box(retimed(&hand, &hand, &placed));
            }
        } else if let Some(shown) = twin.shown(instant(t), 0.01) {
            let up = twin.hands_for(shown.render, &mut sample)[0].unwrap();
            let placed = match shown.next {
                Some((next, w)) => blend(&up, &twin.hands_for(next, &mut sample)[0].unwrap(), w),
                None => up,
            };
            std::hint::black_box(retimed(&hand, &hand, &placed));
        }
        spent += started.elapsed();
        turns += 1;
        t = ((t / period).floor() + 1.0) * period + 0.001;
    }
    let secs = 30.0;
    println!("{} per held turn: {:.2} us of our own (history asks and samples answered in no time), {:.0} turns/s, {:.0} history asks/s, {:.1} pose samples/s, {:.3} ms of CPU a second", if read { "shared reading" } else { "nightly.8's recipe" }, spent.as_secs_f64() * 1e6 / turns as f64, turns as f64 / secs, asks as f64 / secs, samples as f64 / secs, spent.as_secs_f64() * 1000.0 / secs);
}

/// The camera on the shared frame clock ([`FrameTwin::read`]) places as nightly.8's recipe did at steady frame rates (every frame
/// the same number of vsyncs), with and without SteamVR's motion smoothing: p95 no worse by more than 0.05 mrad. `--nocapture`
/// prints the table the notes quote.
#[test]
fn the_shared_reading_places_as_before_at_steady_rates() {
    let mut failures = Vec::new();
    let mut worst = [[0.0_f32; 2]; 2];
    println!("steady setup, smoothing -> worst p95 over the motions (mrad): nightly.8 frame | shared frame | nightly.8 device | shared device");
    let smoothed: [(f64, &[f64]); 4] = [(72.0, &[27.8]), (90.0, &[22.2]), (90.0, &[33.3]), (120.0, &[25.0])];
    let plain = setups().into_iter().filter(steady);
    let with_smoothing = smoothed.into_iter().map(|(display_hz, frames_ms)| Setup { display_hz, frames_ms, smoothing: true, ..BASE });
    for setup in plain.chain(with_smoothing) {
        let mut row = [[0.0_f32; 2]; 2];
        for m in motions() {
            for (c, carry) in [Carry::Frame, Carry::Device].into_iter().enumerate() {
                if carry == Carry::Device && m.name == "body turn" {
                    continue;
                }
                let old = play(&m, Setup { pick: Pick::Blend, ..setup }, carry, false);
                let new = play(&m, Setup { pick: Pick::Read, ..setup }, carry, false);
                row[c] = [row[c][0].max(old.p95), row[c][1].max(new.p95)];
                if new.p95 > old.p95 + 0.05 {
                    failures.push(format!("{} on {} {carry:?}: {:.2} > {:.2}", m.name, label(&setup), new.p95, old.p95));
                }
            }
        }
        for c in 0..2 {
            worst[c] = [worst[c][0].max(row[c][0]), worst[c][1].max(row[c][1])];
        }
        println!("{} {} -> {:5.2} | {:5.2} | {:5.2} | {:5.2}", label(&setup), if setup.smoothing { "smoothed" } else { "plain   " }, row[0][0], row[0][1], row[1][0], row[1][1]);
    }
    println!("worst: frame {:.2} -> {:.2}, device {:.2} -> {:.2}", worst[0][0], worst[0][1], worst[1][0], worst[1][1]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The carry by name (the switch and the sandbox's file): anything else is the default.
#[test]
fn a_carry_is_chosen_by_name() {
    assert_eq!(Carry::named(Some("frame\r\n")), Carry::Frame);
    assert_eq!(Carry::named(Some("turn")), Carry::Turn);
    assert_eq!(Carry::named(Some("device")), Carry::Device);
    assert_eq!(Carry::named(None), Carry::Device);
}

/// SteamVR's motion smoothing, the owner's usual regime (91.5% of his logged frames): VRChat throttled to a half or a third of the
/// display, the vsyncs between its frames made by carrying its last two frames' motion on. The panel then moves on between frames;
/// the tools follow it when the twin extrapolates the same two frames' hands, and stand still (a frame's motion behind) when not.
/// Run with `--nocapture` for the table the notes quote.
#[test]
fn under_motion_smoothing_the_tools_move_on_with_the_panel() {
    let regimes: [(f64, &[f64]); 4] = [(72.0, &[27.8]), (90.0, &[22.2]), (90.0, &[33.3]), (120.0, &[25.0])];
    let mut failures = Vec::new();
    let mut worst = [0.0_f32; 4];
    for (display_hz, frames_ms) in regimes {
        for m in motions() {
            let setup = Setup { display_hz, frames_ms, jitter_ms: 0.5, smoothing: true, ..BASE };
            let held = play(&m, Setup { follow_smoothing: false, ..setup }, Carry::Frame, false);
            let frame = play(&m, setup, Carry::Frame, false);
            let device = play(&m, setup, Carry::Device, false);
            let turn = play(&m, setup, Carry::Turn, false);
            let name = format!("{} {:.0}", m.name, if m.name == "sideways" { m.speed * 100.0 } else { m.speed.to_degrees() });
            println!("{display_hz:>3.0} Hz {:>5.1} ms smoothed, {name:20} -> p95 old {:6.2} | held frame {:6.2} | followed: frame {:6.2} device {:6.2}", frames_ms[0], turn.p95, held.p95, frame.p95, device.p95);
            for (w, s) in worst.iter_mut().zip([turn.p95, held.p95, frame.p95, device.p95]) {
                *w = w.max(s);
            }
            // The whole-body turn is a curve, which smoothing's straight carry of pixels is not: up to 6 mrad at a third of the
            // display; carried by the controller, our own prediction adds to it (see the turning test).
            let body = m.name == "body turn";
            if frame.p95 > if body { 6.0 } else { 3.0 } || (!body && device.p95 > 3.0) || frame.p95 > held.p95 || device.p95 > held.p95 {
                failures.push(format!("{name} at {display_hz} Hz {} ms: frame {frame:?} device {device:?}", frames_ms[0]));
            }
        }
    }
    println!("smoothed, worst p95: old {:.2} | held frame {:.2} | followed frame {:.2} device {:.2}", worst[0], worst[1], worst[2], worst[3]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[path = "held_twin_replay.rs"]
mod replay;
