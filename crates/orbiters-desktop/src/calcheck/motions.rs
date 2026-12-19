//! The seven motions of the calibration check (batch 1227, PLAN.md stream A): each about 8 s at two speeds (about 60 and 200 degrees a
//! second). Three uses:
//! - the guide in the headset (`overlay::calcheck_guide`) shows them one after the other during a recording ([`SCRIPT`], [`step_at`]), and each
//!   step is written to the file so the scorer judges each motion apart;
//! - offline replay: [`stream`] gives the head's and hands' poses WITH their speeds (what the VR sandbox's controllers lack), the stick,
//!   and where VRChat's elements truly are, for any motion at any speed;
//! - the VR sandbox: [`sandbox_keyframes`] writes them as pose commands for `tools/calcheck/play_motion.py`. The sandbox's controllers
//!   report no velocity, so SteamVR predicts nothing there: lag figures from it say nothing of a headset, and are labelled so.

use super::Device;
use orbiters_i18n::tr;

/// The motions, in the guide's order (0 is getting ready).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Motion {
    Ready = 0,
    WristRoll = 1,
    WristFlicks = 2,
    HeadOrbit = 3,
    Both = 4,
    StickTurn = 5,
    SnapTurn = 6,
    Sideways = 7,
}

impl Motion {
    pub const SEVEN: [Motion; 7] = [Motion::WristRoll, Motion::WristFlicks, Motion::HeadOrbit, Motion::Both, Motion::StickTurn, Motion::SnapTurn, Motion::Sideways];

    pub fn from_index(i: u8) -> Option<Self> {
        [Motion::Ready].into_iter().chain(Self::SEVEN).find(|m| *m as u8 == i)
    }

    /// Its name in the guide and the report.
    pub fn name(self) -> &'static str {
        match self {
            Motion::Ready => tr("Get ready"),
            Motion::WristRoll => tr("Wrist roll"),
            Motion::WristFlicks => tr("Wrist turns"),
            Motion::HeadOrbit => tr("Around the camera"),
            Motion::Both => tr("Both at once"),
            Motion::StickTurn => tr("Smooth turn"),
            Motion::SnapTurn => tr("Snap turn"),
            Motion::Sideways => tr("Sideways"),
        }
    }

    /// What to do, said to the person in the headset.
    pub fn line(self) -> &'static str {
        match self {
            Motion::Ready => tr("Open VRChat's camera and hold it in front of you. Keep the hand player and a translated sign in view if you use them."),
            Motion::WristRoll => tr("Roll your wrist left and right, the camera in your hand."),
            Motion::WristFlicks => tr("Turn your wrist side to side, then up and down."),
            Motion::HeadOrbit => tr("Keep the camera still at arm's length and move your head a quarter turn around it, looking at it."),
            Motion::Both => tr("Walk around the camera while you turn your wrist."),
            Motion::StickTurn => tr("Turn half a circle with the stick, the camera in your hand."),
            Motion::SnapTurn => tr("Snap-turn a few times with the stick."),
            Motion::Sideways => tr("Slide the camera left and right without turning it."),
        }
    }

    /// The scorer's short name (not shown in the app).
    pub fn key(self) -> &'static str {
        match self {
            Motion::Ready => "ready",
            Motion::WristRoll => "wrist-roll",
            Motion::WristFlicks => "wrist-flicks",
            Motion::HeadOrbit => "head-orbit",
            Motion::Both => "both",
            Motion::StickTurn => "stick-turn",
            Motion::SnapTurn => "snap-turn",
            Motion::Sideways => "sideways",
        }
    }
}

/// Getting ready, then each motion slowly and then fast: 8 + 7 x 2 x 8 = 120 s, the recording's length.
pub const READY_S: f32 = 8.0;
pub const EACH_S: f32 = 8.0;

/// The two speeds: degrees a second at the turning joint (the sideways slide: 0.3 and 0.7 m/s).
pub const SLOW_DEG_S: f32 = 60.0;
pub const FAST_DEG_S: f32 = 200.0;
pub const SLIDE_M_S: [f32; 2] = [0.3, 0.7];

/// The guide's step at `elapsed` seconds into a recording: the motion, whether fast, the seconds left in it.
pub fn step_at(elapsed: f32) -> (Motion, bool, f32) {
    if elapsed < READY_S {
        return (Motion::Ready, false, READY_S - elapsed);
    }
    let into = elapsed - READY_S;
    let n = (into / EACH_S).floor() as usize;
    let left = EACH_S - (into - n as f32 * EACH_S);
    match Motion::SEVEN.get(n / 2) {
        Some(m) => (*m, n % 2 == 1, left),
        None => (Motion::Sideways, true, 0.0),
    }
}

/// The whole script, as (start second, motion, fast).
pub fn script() -> Vec<(f32, Motion, bool)> {
    let mut out = vec![(0.0, Motion::Ready, false)];
    for (i, m) in Motion::SEVEN.into_iter().enumerate() {
        for fast in [false, true] {
            out.push((READY_S + (i * 2 + usize::from(fast)) as f32 * EACH_S, m, fast));
        }
    }
    out
}

// ---- the poses of a motion -----------------------------------------------------------------------------------------------------------

/// One moment of a motion: the head and hands (with speeds), the right stick, and where VRChat's elements truly are: the camera panel
/// (held in the right hand, or lying for the head orbit), a dropped hand-player screen and a translated sign (both in the world, which
/// a stick turn turns about the pivot behind the eyes).
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub t: f32,
    pub head: Device,
    pub hands: [Device; 2],
    pub stick: [f32; 2],
    pub panel: Device,
    pub screen: Device,
    pub sign: Device,
}

type V3 = [f32; 3];

fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

fn axis_angle(axis: V3, angle: f32) -> [f32; 4] {
    let (s, c) = (angle / 2.0).sin_cos();
    [c, axis[0] * s, axis[1] * s, axis[2] * s]
}

fn rotate(q: [f32; 4], v: V3) -> V3 {
    let p = qmul(qmul(q, [0.0, v[0], v[1], v[2]]), [q[0], -q[1], -q[2], -q[3]]);
    [p[1], p[2], p[3]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A rotation looking from `from` at `to`, upright (its -z towards `to`).
fn looking(from: V3, to: V3) -> [f32; 4] {
    let d = sub(to, from);
    let yaw = (-d[0]).atan2(-d[2]);
    let pitch = d[1].atan2(d[0].hypot(d[2]));
    qmul(axis_angle([0.0, 1.0, 0.0], yaw), axis_angle([1.0, 0.0, 0.0], pitch))
}

/// The standing head, the right hand holding the camera in front, the panel 12 cm along the hand's forward.
pub const HEAD_AT: V3 = [0.0, 1.6, 0.0];
pub const HAND_AT: V3 = [0.12, 1.35, -0.42];
/// The panel's centre in the hand's frame: about the 25 cm lever the plan's figures use at the tools' far side.
pub const GRIP: V3 = [0.0, 0.05, -0.12];
/// VRChat's stick-turn pivot: about 13 cm behind the eyes (memory `vrchat-turn-pivot`).
pub const PIVOT_BEHIND_M: f32 = 0.13;
pub const SCREEN_AT: V3 = [-0.6, 1.2, -1.2];
pub const SIGN_AT: V3 = [0.8, 1.7, -2.5];
/// Snap turns: VRChat's default step.
pub const SNAP_DEG: f32 = 30.0;

/// The peak rate of a motion at a speed (rad/s), or for the slide its peak speed (m/s).
pub fn peak(motion: Motion, fast: bool) -> f32 {
    if motion == Motion::Sideways {
        SLIDE_M_S[usize::from(fast)]
    } else {
        (if fast { FAST_DEG_S } else { SLOW_DEG_S }).to_radians()
    }
}

/// The motion at `t` seconds into it. Rates are exact derivatives (what a real controller reports), not differences.
pub fn at(motion: Motion, fast: bool, t: f32) -> Moment {
    let w = peak(motion, fast);
    let id = [1.0, 0.0, 0.0, 0.0];
    let mut head = Device { p: HEAD_AT, q: looking(HEAD_AT, HAND_AT), ..Default::default() };
    let mut hand = Device { p: HAND_AT, q: id, ..Default::default() };
    let left = Device { p: [-0.2, 1.0, -0.1], q: id, ..Default::default() };
    let mut stick = [0.0; 2];
    // A to-and-fro of amplitude `a` whose peak rate is `w`: angle a sin(w t / a), rate w cos(w t / a).
    let swing = |a: f32| ((w * t / a).sin() * a, (w * t / a).cos() * w);
    let mut world_turn = 0.0f32;
    match motion {
        Motion::Ready => {}
        Motion::WristRoll => {
            // About the hand's forward axis (-z).
            let (angle, rate) = swing(45f32.to_radians());
            hand.q = axis_angle([0.0, 0.0, -1.0], angle);
            hand.w = [0.0, 0.0, -rate];
        }
        Motion::WristFlicks => {
            // Yaw for the first half of each cycle's pair, pitch for the other: one at a time, as a wrist does.
            let a = 40f32.to_radians();
            let period = 2.0 * std::f32::consts::PI * a / w;
            let (angle, rate) = swing(a);
            let pitch = ((t / period) as u32) % 2 == 1;
            let axis = if pitch { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            hand.q = axis_angle(axis, angle);
            hand.w = axis.map(|c| c * rate);
        }
        Motion::HeadOrbit | Motion::Both => {
            // The panel held still at arm's length; the head walks a quarter turn round it and back, looking at it, at 0.5 m.
            let centre = add(HAND_AT, GRIP);
            let (a, rate) = swing(45f32.to_radians());
            let r = 0.5;
            head.p = [centre[0] + r * a.sin(), HEAD_AT[1], centre[2] + r * a.cos()];
            head.v = [r * a.cos() * rate, 0.0, -r * a.sin() * rate];
            head.q = looking(head.p, centre);
            head.w = [0.0, rate, 0.0];
            if motion == Motion::Both {
                let (roll, roll_rate) = swing(45f32.to_radians());
                hand.q = axis_angle([0.0, 0.0, -1.0], roll);
                hand.w = [0.0, 0.0, -roll_rate];
            }
        }
        Motion::StickTurn => {
            // Half a circle at the rate, then still; the world turns about the pivot, the head and hand do not move in the room.
            let turn = std::f32::consts::PI;
            let span = turn / w;
            world_turn = (t.min(span)) * w * if (t / (2.0 * span)) as u32 % 2 == 0 { 1.0 } else { -1.0 };
            stick = [if t < span { 1.0 } else { 0.0 }, 0.0];
        }
        Motion::SnapTurn => {
            // A snap every second.
            let snaps = t.floor();
            world_turn = (snaps * SNAP_DEG).to_radians() * if (snaps as u32 / 4) % 2 == 0 { 1.0 } else { -1.0 };
            stick = [if t.fract() < 0.1 { 1.0 } else { 0.0 }, 0.0];
        }
        Motion::Sideways => {
            // Side to side, 0.25 m each way, without turning.
            let a = 0.25;
            let x = (w * t / a).sin() * a;
            hand.p = add(HAND_AT, [x, 0.0, 0.0]);
            hand.v = [(w * t / a).cos() * w, 0.0, 0.0];
        }
    }
    let panel_p = add(hand.p, rotate(hand.q, GRIP));
    // The panel's speed at its centre: the hand's plus the turn times the lever.
    let lever = rotate(hand.q, GRIP);
    let spin = [hand.w[1] * lever[2] - hand.w[2] * lever[1], hand.w[2] * lever[0] - hand.w[0] * lever[2], hand.w[0] * lever[1] - hand.w[1] * lever[0]];
    let panel = Device { p: panel_p, q: hand.q, v: add(hand.v, spin), w: hand.w };
    // The world's elements, turned by the stick about the pivot behind the eyes (in the room they turn the other way).
    let forward = rotate(head.q, [0.0, 0.0, -1.0]);
    let pivot = sub(head.p, [forward[0] * PIVOT_BEHIND_M, 0.0, forward[2] * PIVOT_BEHIND_M]);
    let turned = |p: V3| add(pivot, rotate(axis_angle([0.0, 1.0, 0.0], -world_turn), sub(p, pivot)));
    let screen = Device { p: turned(SCREEN_AT), q: axis_angle([0.0, 1.0, 0.0], -world_turn), ..Default::default() };
    let sign = Device { p: turned(SIGN_AT), q: axis_angle([0.0, 1.0, 0.0], -world_turn), ..Default::default() };
    Moment { t, head, hands: [left, hand], stick, panel, screen, sign }
}

/// A motion sampled every `step` seconds for `seconds`.
/// VRChat's frame times the harness and the synthetic streams cover (ms): about 90, 72, 36, 24 and 17 fps. Headsets reached by
/// streaming (Virtual Desktop, Steam Link, Air Link) see VRChat anywhere in this range, changing from moment to moment.
pub const FRAME_TIMES_MS: [f32; 5] = [11.0, 14.0, 28.0, 42.0, 58.0];
/// The frame time changes this often within a motion (five times in each of the guide's eight seconds).
pub const FRAME_TIME_CHANGES_S: f32 = 1.6;
/// Each VRChat frame's time varies by up to this share around its phase's (deterministic).
pub const FRAME_JITTER: f32 = 0.12;

/// VRChat's frame time at `t` seconds into a motion for its `n`-th frame: [`FRAME_TIMES_MS`] in turn, a new one every
/// [`FRAME_TIME_CHANGES_S`] starting from `phase`, with [`FRAME_JITTER`] of deterministic jitter.
pub fn vrchat_frame_ms(t: f32, n: u32, phase: usize) -> f32 {
    let base = FRAME_TIMES_MS[((t.max(0.0) / FRAME_TIME_CHANGES_S) as usize + phase) % FRAME_TIMES_MS.len()];
    // A small hash of the frame's number: the same jitter on every run.
    let h = n.wrapping_mul(2_654_435_761).rotate_left(13).wrapping_mul(0x9E37_79B9);
    let unit = (h >> 8) as f32 / (1u32 << 24) as f32;
    base * (1.0 + FRAME_JITTER * (2.0 * unit - 1.0))
}

pub fn stream(motion: Motion, fast: bool, seconds: f32, step: f32) -> Vec<Moment> {
    let n = (seconds / step).round() as usize;
    (0..=n).map(|i| at(motion, fast, i as f32 * step)).collect()
}

/// The motion as the VR sandbox's pose commands (`sandbox.py`'s `pose` action: position, quaternion w x y z, duration), one per device
/// every `step` seconds, and the right stick: what `tools/calcheck/play_motion.py` plays.
pub fn sandbox_keyframes(motion: Motion, fast: bool, seconds: f32, step: f32) -> serde_json::Value {
    let frames: Vec<serde_json::Value> = stream(motion, fast, seconds, step)
        .iter()
        .enumerate()
        .map(|(n, m)| {
            serde_json::json!({
                "t": m.t,
                "vrchat_frame_ms": vrchat_frame_ms(m.t, n as u32, 0),
                "head": { "position": m.head.p, "rotation": m.head.q },
                "right": { "position": m.hands[1].p, "rotation": m.hands[1].q },
                "left": { "position": m.hands[0].p, "rotation": m.hands[0].q },
                "stick_x": m.stick[0],
                "panel": { "position": m.panel.p, "rotation": m.panel.q },
                "screen": { "position": m.screen.p, "rotation": m.screen.q },
                "sign": { "position": m.sign.p, "rotation": m.sign.q },
            })
        })
        .collect();
    serde_json::json!({
        "motion": motion.key(),
        "fast": fast,
        "peak": peak(motion, fast),
        "step_s": step,
        "note": "sandbox controllers report no velocity: SteamVR predicts nothing there, so lag figures from a sandbox run say nothing of a headset. vrchat_frame_ms is the frame-time schedule for offline replay; the sandbox cannot set VRChat's own frame time", // i18n: not shown (a file for developers)
        "frames": frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script fills the recording exactly: getting ready, then every motion slowly then fast.
    #[test]
    fn the_script_fills_two_minutes() {
        let s = script();
        assert_eq!(s.len(), 15);
        let end = s.last().unwrap().0 + EACH_S;
        assert!((end - super::super::LENGTH.as_secs_f32()).abs() < 1e-3, "{end}");
        for (start, m, fast) in &s {
            let (at, f, left) = step_at(start + 0.01);
            assert_eq!((at, f), (*m, *fast), "{start}");
            assert!(left > 0.0);
        }
        assert_eq!(step_at(200.0).0, Motion::Sideways);
    }

    /// Each motion turns (or slides) at its stated peak rate, and the rates given are the poses' real derivatives: what a headset's
    /// controllers report and the sandbox's do not.
    #[test]
    fn the_motions_turn_at_their_rates_with_true_speeds() {
        let dt = 1e-3;
        for m in [Motion::WristRoll, Motion::WristFlicks, Motion::Both] {
            for fast in [false, true] {
                let peak_w = stream(m, fast, 8.0, 0.01).iter().map(|x| (x.hands[1].w[0].powi(2) + x.hands[1].w[1].powi(2) + x.hands[1].w[2].powi(2)).sqrt()).fold(0.0, f32::max);
                assert!((peak_w - peak(m, fast)).abs() / peak(m, fast) < 0.02, "{m:?} {fast}: {peak_w}");
            }
        }
        for fast in [false, true] {
            let peak_head = stream(Motion::HeadOrbit, fast, 8.0, 0.01).iter().map(|x| x.head.w[1].abs()).fold(0.0, f32::max);
            assert!((peak_head - peak(Motion::HeadOrbit, fast)).abs() / peak(Motion::HeadOrbit, fast) < 0.02);
            let slide = stream(Motion::Sideways, fast, 8.0, 0.01).iter().map(|x| x.hands[1].v[0].abs()).fold(0.0, f32::max);
            assert!((slide - SLIDE_M_S[usize::from(fast)]).abs() < 0.01);
        }
        // The stated speeds are the poses' derivatives.
        for m in Motion::SEVEN {
            for t in [0.3f32, 1.7, 4.2] {
                let (a, b) = (at(m, true, t), at(m, true, t + dt));
                let v = sub(b.hands[1].p, a.hands[1].p).map(|d| d / dt);
                for i in 0..3 {
                    assert!((v[i] - a.hands[1].v[i]).abs() < 0.05, "{m:?} {t} v{i}: {} vs {}", v[i], a.hands[1].v[i]);
                }
                let hv = sub(b.head.p, a.head.p).map(|d| d / dt);
                for i in 0..3 {
                    assert!((hv[i] - a.head.v[i]).abs() < 0.05, "{m:?} {t} head v{i}: {} vs {}", hv[i], a.head.v[i]);
                }
            }
        }
    }

    /// The frame-time schedule covers every band, changes within a motion and jitters, the same on every run.
    #[test]
    fn the_frame_times_cover_every_band_and_change_within_a_motion() {
        let mut seen = [false; 5];
        let mut previous = None;
        let mut changes = 0;
        for n in 0..2000u32 {
            let t = n as f32 * 0.004;
            let ms = vrchat_frame_ms(t, n, 0);
            assert_eq!(ms, vrchat_frame_ms(t, n, 0));
            let k = FRAME_TIMES_MS.iter().position(|b| (ms / b - 1.0).abs() <= FRAME_JITTER + 1e-4).unwrap();
            seen[k] = true;
            if previous.is_some_and(|p| p != k) {
                changes += 1;
            }
            previous = Some(k);
        }
        assert_eq!(seen, [true; 5]);
        assert!(changes >= 4, "{changes}");
        let spread: Vec<f32> = (0..50).map(|n| vrchat_frame_ms(0.1, n, 0)).collect();
        assert!(spread.iter().copied().fold(0.0, f32::max) - spread.iter().copied().fold(f32::MAX, f32::min) > 1.5);
    }

    /// The orbit keeps the head 0.5 m from the held-still panel, looking at it, over a quarter turn.
    #[test]
    fn the_head_orbits_a_still_panel() {
        let s = stream(Motion::HeadOrbit, false, 8.0, 0.02);
        let centre = s[0].panel.p;
        let mut yaws = Vec::new();
        for m in &s {
            assert!(sub(m.panel.p, centre).iter().all(|d| d.abs() < 1e-5), "the panel holds still");
            let d = sub(centre, m.head.p);
            assert!(((d[0] * d[0] + d[2] * d[2]).sqrt() - 0.5).abs() < 1e-3);
            let ahead = rotate(m.head.q, [0.0, 0.0, -1.0]);
            let cos = (ahead[0] * d[0] + ahead[2] * d[2]) / (d[0].hypot(d[2]) * ahead[0].hypot(ahead[2]));
            assert!(cos > 0.999, "looking at it");
            let e = sub(m.head.p, centre);
            yaws.push(e[0].atan2(e[2]));
        }
        let span = yaws.iter().fold(f32::MIN, |a, b| a.max(*b)) - yaws.iter().fold(f32::MAX, |a, b| a.min(*b));
        assert!((span.to_degrees() - 90.0).abs() < 2.0, "{}", span.to_degrees());
    }

    /// A smooth stick turn turns the world's elements half a circle about the pivot behind the eyes while the hand holds the panel.
    #[test]
    fn a_stick_turn_turns_the_world_about_the_pivot() {
        let a = at(Motion::StickTurn, false, 0.0);
        let b = at(Motion::StickTurn, false, 3.1);
        assert!(sub(a.panel.p, b.panel.p).iter().all(|d| d.abs() < 1e-6), "the held panel stays in the room");
        let forward = rotate(a.head.q, [0.0, 0.0, -1.0]);
        let pivot = sub(a.head.p, [forward[0] * PIVOT_BEHIND_M, 0.0, forward[2] * PIVOT_BEHIND_M]);
        let r = |p: V3| sub(p, pivot)[0].hypot(sub(p, pivot)[2]);
        assert!((r(a.sign.p) - r(b.sign.p)).abs() < 1e-4);
        assert!(sub(a.sign.p, b.sign.p)[0].hypot(sub(a.sign.p, b.sign.p)[2]) > 2.0, "about half a circle");
    }

    #[test]
    fn the_sandbox_keyframes_say_they_have_no_velocity() {
        let k = sandbox_keyframes(Motion::WristRoll, true, 1.0, 0.02);
        assert_eq!(k["frames"].as_array().unwrap().len(), 51);
        assert!(k["note"].as_str().unwrap().contains("no velocity"));
    }

    /// The harness's keyframes of every motion at both speeds, for `tools/calcheck/play_motion.py`: `CALCHECK_EXPORT=<folder>`.
    #[test]
    #[ignore]
    fn export_keyframes() {
        let dir = std::path::PathBuf::from(std::env::var("CALCHECK_EXPORT").expect("CALCHECK_EXPORT"));
        std::fs::create_dir_all(&dir).unwrap();
        for m in Motion::SEVEN {
            for fast in [false, true] {
                let name = format!("{}-{}.json", m.key(), if fast { "fast" } else { "slow" });
                std::fs::write(dir.join(&name), serde_json::to_string_pretty(&sandbox_keyframes(m, fast, EACH_S, 0.05)).unwrap()).unwrap();
                println!("{}", dir.join(name).display());
            }
        }
    }
}
