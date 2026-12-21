//! A simulated VRChat beside the held camera's tools (batch 1227 frame-clock2): VRChat's frames on the headset's vsyncs at 17 to 90
//! frames a second, SteamVR's compositor records of them, our overlay turning about 89 times a second, and on every vsync the tools
//! against the panel VRChat's frame on screen drew, at the panel (millimetres, the panel half a metre from the eyes).
//!
//! Main: the tools at our turn's prediction of the hand (today's placing while VRChat's clock is not learnt, as in every sandbox
//! turn). Clock2: the frame on screen read from the compositor's records, its hands redone from our polls, eased in.
//!
//! What the simulation assumes (unproven in a headset): VRChat gets its poses at SteamVR's running start, predicted for the photons
//! of the vsync after ([`super::held_twin::FrameTwin::horizon`]); its frames go up on the first vsync after the GPU is done; our
//! picture goes up on the vsync after our turn. One case breaks the first assumption on purpose (SteamVR predicting for the vsync
//! the frame really goes up on), to show what a wrong horizon costs.

use super::held_twin::{blend, corrected, correction, extrapolate, Ease, FrameSeen, FrameTwin, OnScreen, PoseRing, Sampled};
use crate::overlay::orbit::camera_reckon::then;
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

const PHOTONS: f64 = 0.011;
const RUNNING_START: f64 = 0.003;
/// The panel's middle in the hand: a little up and 12 cm ahead of the controller.
const GRIP: [f32; 3] = [0.0, 0.03, -0.12];

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    /// The hand across the view and back at this speed (m/s), the head still.
    Hand(f64),
    /// The body turning on the spot at this rate (deg/s), the hand held before it.
    Turn(f64),
}

#[derive(Clone, Copy, PartialEq)]
enum Driver {
    /// A headset's driver: SteamVR predicts at constant speed and turn, our polls get its velocities.
    Headset,
    /// The sandbox's: no velocity, a prediction is the pose now.
    Sandbox,
}

fn yaw(m: &mut [[f32; 4]; 3], a: f64) {
    let (s, c) = (a.sin() as f32, a.cos() as f32);
    *m = [[c, 0.0, s, m[0][3]], [0.0, 1.0, 0.0, m[1][3]], [-s, 0.0, c, m[2][3]]];
}

/// The controller and the head at `t` (seconds).
fn truth(motion: Motion, t: f64) -> (Matrix34, Matrix34) {
    match motion {
        Motion::Hand(speed) => {
            // A triangle wave 50 cm wide: at full speed but for the turns at its ends.
            let span = 0.5;
            let u = (t * speed / span).rem_euclid(2.0);
            let x = if u < 1.0 { u } else { 2.0 - u } * span - span / 2.0;
            let mut hand = [[0.0; 4]; 3];
            yaw(&mut hand, 0.3);
            hand[0][3] = (0.05 + x) as f32;
            hand[1][3] = 1.25;
            hand[2][3] = -0.42;
            let mut head = [[0.0; 4]; 3];
            yaw(&mut head, 0.0);
            head[1][3] = 1.6;
            (Matrix34 { m: hand }, Matrix34 { m: head })
        }
        Motion::Turn(deg_s) => {
            let a = deg_s.to_radians() * t;
            let (s, c) = (a.sin(), a.cos());
            // The hand 15 cm right, 30 cm down and 45 cm ahead of the head, turning with the body.
            let (x, z) = (0.15, -0.45);
            let mut hand = [[0.0; 4]; 3];
            yaw(&mut hand, a + 0.3);
            hand[0][3] = (c * x + s * z) as f32;
            hand[1][3] = 1.3;
            hand[2][3] = (-s * x + c * z) as f32;
            let mut head = [[0.0; 4]; 3];
            yaw(&mut head, a);
            head[1][3] = 1.6;
            (Matrix34 { m: hand }, Matrix34 { m: head })
        }
    }
}

/// A pose with its velocities at `t` (central differences).
fn sampled(motion: Motion, t: f64, which: usize) -> Sampled {
    let e = 0.0005;
    let pick = |t: f64| if which == 0 { truth(motion, t).0 } else { truth(motion, t).1 };
    let (a, b, m) = (pick(t - e), pick(t + e), pick(t));
    let velocity = std::array::from_fn(|i| ((b.m[i][3] - a.m[i][3]) as f64 / (2.0 * e)) as f32);
    // b = R a: R = b aᵀ, its skew part over 2e is the angular velocity (small angle).
    let r = |i: usize, j: usize| (0..3).map(|k| b.m[i][k] * a.m[j][k]).sum::<f32>();
    let angular = [(r(2, 1) - r(1, 2)) / 2.0, (r(0, 2) - r(2, 0)) / 2.0, (r(1, 0) - r(0, 1)) / 2.0].map(|w| (f64::from(w) / (2.0 * e)) as f32);
    Sampled { pose: m, velocity, angular }
}

/// SteamVR's answer, asked at `asked` for `target`.
fn predicted(motion: Motion, driver: Driver, asked: f64, target: f64, which: usize) -> Sampled {
    let now = sampled(motion, asked, which);
    match driver {
        Driver::Headset => Sampled { pose: now.carried((target - asked) as f32), ..now },
        Driver::Sandbox => Sampled { velocity: [0.0; 3], angular: [0.0; 3], ..now },
    }
}

fn panel(hand: &Matrix34) -> [f32; 3] {
    let m = &hand.m;
    std::array::from_fn(|i| m[i][0] * GRIP[0] + m[i][1] * GRIP[1] + m[i][2] * GRIP[2] + m[i][3])
}

fn apart_mm(a: [f32; 3], b: [f32; 3]) -> f64 {
    (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum::<f64>().sqrt() * 1000.0
}

struct VrFrame {
    read: f64,
    /// When its GPU work was done, and the vsync it went up on.
    done: f64,
    up: f64,
    hand: Matrix34,
    head: Matrix34,
}

/// A tiny deterministic generator (the same runs every time).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// VRChat's frames over `seconds`: GPU-bound at about `fps` (each frame ±10 %: from its read to ready takes its share of a second
/// less SteamVR's running start and the 1.5 ms the compositor needs), up on the first vsync it is ready 1 ms before, its next poses
/// at the running start before that vsync (SteamVR's `WaitGetPoses` hands them out once the frame before is due up).
/// `real_display`: SteamVR predicts for the vsync the frame really goes up on.
fn vrchat(motion: Motion, driver: Driver, fps: f64, hz: f64, seconds: f64, real_display: bool, rng: &mut Lcg) -> Vec<VrFrame> {
    let period = 1.0 / hz;
    let mut frames = Vec::new();
    let mut read = (0.1 / period).ceil() * period - RUNNING_START;
    while read < seconds {
        let cost = ((1.0 / fps) * (1.0 + (rng.next() - 0.5) * 0.2) - RUNNING_START - 0.0015).max(0.002);
        let done = read + cost;
        let up = (((done + 0.001) / period).ceil() * period).max(read + RUNNING_START + period);
        let target = if real_display { up + PHOTONS } else { read + RUNNING_START + period + PHOTONS };
        frames.push(VrFrame { read, done, up, hand: predicted(motion, driver, read, target, 0).pose, head: predicted(motion, driver, read, target, 1).pose });
        read = up - RUNNING_START;
    }
    frames
}

#[derive(Default)]
struct Run {
    main: Vec<f64>,
    clock2: Vec<f64>,
    ages: Vec<f64>,
    /// Clock2's tools on every vsync (from the start), to compare two runs that differ only in the clock being lost.
    tools: Vec<(f64, [f32; 3])>,
    /// Main's tools on every vsync, alike.
    mains: Vec<[f32; 3]>,
}

/// One case: on every vsync from the second second on, main's and clock2's tools against VRChat's panel on screen.
fn run(motion: Motion, driver: Driver, fps: f64, hz: f64, real_display: bool, lose_clock: Option<(f64, f64)>) -> Run {
    let seconds = 8.0;
    let period = 1.0 / hz;
    let mut rng = Lcg(0x5eed ^ (fps as u64) << 8 ^ hz as u64);
    let frames = vrchat(motion, driver, fps, hz, seconds, real_display, &mut rng);
    let base = Instant::now();
    let at = |t: f64| base + Duration::from_secs_f64(t);
    let mut twin = FrameTwin::new(base);
    twin.set_photons(PHOTONS as f32);
    let mut ring = PoseRing::default();
    let mut ease = Ease::default();
    // What each overlay turn submits, by the vsync it goes up on: (main's room pose of the panel's hand, clock2's hand-relative
    // correction or the room pose).
    let mut shown_main: Option<Matrix34> = None;
    let mut shown_clock: Option<(Option<Matrix34>, Matrix34)> = None;
    let mut pending: Vec<(f64, Matrix34, (Option<Matrix34>, Matrix34))> = Vec::new();
    let mut out = Run::default();
    let mut last_turn: Option<f64> = None;
    let mut turn = 0.0005;
    let mut vsync_n = 0i64;
    let mut seen_index = 0usize;
    loop {
        let next_vsync = (vsync_n + 1) as f64 * period;
        if next_vsync > seconds {
            break;
        }
        // Our turns before this vsync.
        while turn < next_vsync {
            let t = turn;
            let since = t - (t / period).floor() * period;
            let vsync = t - since;
            let to_vsync = period - since;
            let for_t = t + to_vsync + PHOTONS;
            let hand_s = predicted(motion, driver, t, for_t, 0);
            let head_s = predicted(motion, driver, t, for_t, 1);
            ring.push(at(t), at(for_t), [None, Some(hand_s), Some(head_s)]);
            // The newest compositor record: the newest frame up by now.
            while seen_index + 1 < frames.len() && frames[seen_index + 1].up <= t {
                seen_index += 1;
            }
            let f = &frames[seen_index];
            if f.up <= t {
                // The record's own time a little before the read (as SteamVR's records have it), its poses ready at the read.
                let st = f.read - 0.0004;
                let presents = (((t - f.up) / period).floor() + 1.0) as u32;
                let record = FrameSeen { index: seen_index as u32, system_s: st + 1000.0, presents, wait_get_poses_ms: 5.0, new_poses_ready_ms: Some(((f.read - st) * 1000.0) as f32), new_frame_ready_ms: Some(((f.done - st) * 1000.0) as f32), head: Some(f.head), reprojection: 0 };
                // The link: SteamVR's clock is ours plus 1000 s (records are seen after their time).
                twin.observe(at(t), at(vsync), record);
            }
            let lost = lose_clock.is_some_and(|(a, b)| t >= a && t < b);
            let reading = if lost { None } else { twin.read(at(t), to_vsync as f32) };
            let hands_at = |r: Instant| twin.read_of(r).and_then(|read| ring.at(read, r)).and_then(|p| p[1]);
            let then_hand = reading.and_then(|r| match r.on_screen {
                OnScreen::Frame(a) => hands_at(a),
                OnScreen::Blend(a, b, w) => Some(blend(&hands_at(a)?, &hands_at(b)?, w)),
                OnScreen::CarriedOn(a, b, w) => Some(extrapolate(&hands_at(a)?, &hands_at(b)?, w)),
            });
            if let Some(r) = reading.filter(|_| t > 1.0) {
                out.ages.push(f64::from(r.lag_s) * 1000.0);
            }
            let dt = last_turn.map_or(0.0, |l| (t - l) as f32);
            last_turn = Some(t);
            let hand_now = hand_s.pose;
            let c = ease.step(then_hand.map(|h| correction(&hand_now, &h)), dt);
            // The tools' frame: the panel in the hand (identity grip here; the panel's middle is GRIP from the hand).
            let frame = hand_now;
            let clock = match c {
                Some(c) => (Some(super::held_twin::correction(&hand_now, &corrected(&frame, &hand_now, &c))), hand_now),
                None => (None, frame),
            };
            pending.push((next_vsync, frame, clock));
            turn += 0.01124 + (rng.next() - 0.5) * 0.002;
        }
        // The vsync: what our turns submitted before it goes up.
        for (v, m, c) in pending.drain(..) {
            if v <= next_vsync + 1e-9 {
                shown_main = Some(m);
                shown_clock = Some(c);
            }
        }
        vsync_n += 1;
        let v = next_vsync;
        // VRChat's frame on screen from this vsync.
        let Some(on) = frames.iter().rev().find(|f| f.up <= v + 1e-9) else { continue };
        let (Some(main), Some(clock)) = (shown_main, shown_clock) else { continue };
        // The controller as the compositor lays a device-relative overlay on this vsync: predicted for its photons.
        let device_now = predicted(motion, driver, v, v + PHOTONS, 0).pose;
        let clock_tools = match clock {
            (Some(rel), _) => then(&device_now, &rel),
            (None, room) => room,
        };
        let vr_panel = panel(&on.hand);
        let (m_at, c_at) = (panel(&main), panel(&clock_tools));
        if v > 1.0 {
            out.main.push(apart_mm(m_at, vr_panel));
            out.clock2.push(apart_mm(c_at, vr_panel));
        }
        out.tools.push((v, c_at));
        out.mains.push(m_at);
    }
    out
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s.get(((s.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(f64::NAN)
}

const RATES: [(f64, f64); 5] = [(17.0, 72.0), (20.0, 72.0), (35.0, 72.0), (72.0, 72.0), (90.0, 90.0)];
const MOTIONS: [(Motion, &str); 3] = [(Motion::Hand(0.5), "hand 0.5 m/s"), (Motion::Hand(1.0), "hand 1 m/s"), (Motion::Turn(90.0), "body turn 90 deg/s")];

/// The table (run with `--nocapture`): main against clock2 per rate and motion, p50 and p90 in mm at the panel, half a metre away.
#[test]
fn simulated_vrchat_main_against_clock2() {
    let mut lines = vec!["fps display motion | main p50 p90 | clock2 p50 p90 | age p50 ms".to_string()];
    let mut failed = Vec::new();
    for (fps, hz) in RATES {
        for (motion, name) in MOTIONS {
            let r = run(motion, Driver::Headset, fps, hz, false, None);
            let (m50, m90, c50, c90) = (pct(&r.main, 0.5), pct(&r.main, 0.9), pct(&r.clock2, 0.5), pct(&r.clock2, 0.9));
            lines.push(format!("{fps:>3} {hz:>3} {name:<20} | {m50:6.1} {m90:6.1} | {c50:6.1} {c90:6.1} | {:5.1}", pct(&r.ages, 0.5)));
            // Clock2 never worse than main beyond a millimetre, and at most half of main's p90 where VRChat is slow.
            // Where VRChat keeps up, which frame is up at a vsync is sometimes weighed (a frame due right at it): 2.5 mm allowed there.
            if c90 > m90 + if fps < 40.0 { 1.0 } else { 2.5 } {
                failed.push(format!("{fps} fps {name}: clock2 p90 {c90:.1} mm, main {m90:.1}"));
            }
            if fps < 40.0 && c90 > 0.5 * m90 {
                failed.push(format!("{fps} fps {name}: clock2 p90 {c90:.1} mm, not half of main's {m90:.1}"));
            }
            // Nothing changes where VRChat keeps up: within a millimetre of main.
            if fps >= 40.0 && (c50 - m50).abs() > 1.0 {
                failed.push(format!("{fps} fps {name}: clock2 p50 {c50:.1} mm, main {m50:.1}"));
            }
        }
    }
    println!("{}", lines.join("\n"));
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The sandbox's driver (no velocity): clock2 still takes VRChat's hands as its frame read them.
#[test]
fn simulated_sandbox_driver() {
    let mut lines = vec!["sandbox: fps motion | main p50 p90 | clock2 p50 p90".to_string()];
    for (fps, hz) in [(20.0, 72.0), (35.0, 72.0), (72.0, 72.0)] {
        for (motion, name) in MOTIONS {
            let r = run(motion, Driver::Sandbox, fps, hz, false, None);
            let (m50, m90, c50, c90) = (pct(&r.main, 0.5), pct(&r.main, 0.9), pct(&r.clock2, 0.5), pct(&r.clock2, 0.9));
            lines.push(format!("{fps:>3} {name:<20} | {m50:6.1} {m90:6.1} | {c50:6.1} {c90:6.1}"));
            assert!(c90 <= m90 + 1.0, "sandbox {fps} fps {name}: clock2 p90 {c90:.1} mm, main {m90:.1}");
        }
    }
    println!("{}", lines.join("\n"));
}

/// SteamVR predicting for the vsync a frame really goes up on (the horizon assumed is then wrong for slow frames): what it costs.
#[test]
fn simulated_wrong_horizon() {
    let mut lines = vec!["wrong horizon: fps motion | main p50 p90 | clock2 p50 p90".to_string()];
    for (fps, hz) in [(20.0, 72.0), (35.0, 72.0)] {
        for (motion, name) in MOTIONS {
            let r = run(motion, Driver::Headset, fps, hz, true, None);
            let (m50, m90, c50, c90) = (pct(&r.main, 0.5), pct(&r.main, 0.9), pct(&r.clock2, 0.5), pct(&r.clock2, 0.9));
            lines.push(format!("{fps:>3} {name:<20} | {m50:6.1} {m90:6.1} | {c50:6.1} {c90:6.1}"));
        }
    }
    println!("{}", lines.join("\n"));
}

/// The clock lost for a second and found again. What clock2 adds to today's placing (its tools less main's, on every vsync) changes
/// from one vsync to the next by no more than it does with the clock never lost (it follows VRChat's frames, which step) plus the
/// eased way over ([`super::held_twin::EASE_S`], at most 1.5 times the even pace): never a jump. While lost it is today's placing,
/// and after the way back it is the calm run again.
#[test]
fn losing_and_finding_the_clock_never_jumps() {
    let (lost_from, found_at) = (3.0, 4.0);
    let calm = run(Motion::Hand(1.0), Driver::Headset, 20.0, 72.0, false, None);
    let lost = run(Motion::Hand(1.0), Driver::Headset, 20.0, 72.0, false, Some((lost_from, found_at)));
    let added = |r: &Run| -> Vec<[f32; 3]> { r.tools.iter().zip(&r.mains).map(|((_, c), m)| std::array::from_fn(|i| c[i] - m[i])).collect() };
    let (a_calm, a_lost) = (added(&calm), added(&lost));
    let step = |a: &[[f32; 3]]| a.windows(2).map(|w| apart_mm(w[0], w[1])).fold(0.0, f64::max);
    let most = a_calm.iter().map(|a| apart_mm(*a, [0.0; 3])).fold(0.0, f64::max);
    let even = most * f64::from((1.0 / 72.0) / super::held_twin::EASE_S);
    let (s_calm, s_lost) = (step(&a_calm), step(&a_lost));
    let v = |i: usize| lost.tools[i].0;
    let while_lost = (0..a_lost.len()).filter(|i| v(*i) > lost_from + f64::from(super::held_twin::EASE_S) + 0.03 && v(*i) < found_at).map(|i| apart_mm(a_lost[i], [0.0; 3])).fold(0.0, f64::max);
    let after = (0..a_lost.len()).filter(|i| v(*i) > found_at + 0.3).map(|i| apart_mm(a_lost[i], a_calm[i])).fold(0.0, f64::max);
    println!("clock lost {lost_from}-{found_at} s: largest change a vsync of what clock2 adds {s_lost:.1} mm (never lost {s_calm:.1}, eased pace {even:.1}); while lost {while_lost:.2} mm from today's; after {after:.2} mm from the calm run");
    assert!(s_lost <= s_calm + 1.5 * even + 1.0, "a jump: {s_lost:.1} mm in a vsync, {s_calm:.1} never lost");
    assert!(while_lost < 0.5, "not today's placing while the clock is lost: {while_lost:.1} mm");
    assert!(after < 0.5, "not back on the calm run: {after:.1} mm");
}

/// The way over itself: from none to whole in [`super::held_twin::EASE_S`], eased at both ends, and back.
#[test]
fn the_ease_goes_over_evenly() {
    use super::held_twin::IDENTITY;
    let mut ease = Ease::default();
    let mut c = IDENTITY;
    c.m[0][3] = 0.05;
    let mut was = 0.0f32;
    let mut steps = 0;
    while ease.weight < 1.0 {
        let applied = ease.step(Some(c), 0.011).expect("a correction while it is given");
        let at = applied.m[0][3];
        assert!(at >= was && at - was <= 0.05 * 1.5 * 0.011 / super::held_twin::EASE_S + 1e-6, "step {} to {}", was, at);
        was = at;
        steps += 1;
    }
    assert!((steps as f32 * 0.011 - super::held_twin::EASE_S).abs() < 0.012, "{steps} steps");
    while ease.weight > 0.0 {
        if let Some(applied) = ease.step(None, 0.011) {
            assert!(applied.m[0][3] <= was + 1e-6);
            was = applied.m[0][3];
        }
    }
    assert_eq!(ease.step(None, 0.011), None, "back to today's placing");
}
