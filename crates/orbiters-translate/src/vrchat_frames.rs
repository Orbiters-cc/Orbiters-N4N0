//! How late VRChat's picture shows what the sticks did (batch 1227, translate-turns).
//!
//! The overlay reads the sticks every turn (about 11 ms) and could move what it places at once; VRChat reads them once a frame,
//! as it gets its poses (`WaitGetPoses`), and its picture of that frame stays on the headset until its next frame is ready: one
//! vsync at full rate, two or more when VRChat runs slower than the display (half rate, motion smoothing, a heavy world). A stick
//! turn applied to our translations at once runs ahead of VRChat's world by that age (at 200 degrees a second and a 28 ms frame,
//! 5.6 degrees: the owner's "falls apart when turning"). This works out, every turn and from what SteamVR's compositor says of
//! its last frames (never a constant: VRChat runs from about 17 to 90 frames a second and changes in the middle of a turn), how
//! old VRChat's input is in the picture that the overlay's next transform will be shown beside.
//!
//! The model (stated, not proven in a headset):
//! - compositor frame `i` starts at its vsync, `start_s`; the newest entry is the frame now under way, and `since_vsync_s` is
//!   how far into it the overlay's turn is;
//! - an application frame that takes `r` vsyncs (`r = round(app interval / display period)`, at least 1) got its poses and its
//!   input `wait_get_poses_ms` after the start of the compositor frame `r` vsyncs before the one where it is first shown;
//! - the frame on screen has been shown `presents` times; while that is fewer than `r` the next vsync shows it again, else the
//!   next vsync shows a new one.
//!
//! With a full-rate VRChat (r = 1) the age is a few milliseconds; at half rate it is a sawtooth of about one and two vsyncs.

/// What the overlay needs of one compositor frame (SteamVR's `Compositor_FrameTiming`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompositorFrame {
    pub index: u32,
    /// The frame's vsync, SteamVR's system time (seconds).
    pub start_s: f64,
    /// How long after its frame's start VRChat asked for its poses (milliseconds).
    pub wait_get_poses_ms: f32,
    /// How many times the application's frame on screen in this compositor frame has been shown (0: none known yet).
    pub presents: u32,
    /// VRChat's own frame interval (milliseconds; 0 when not known).
    pub app_interval_ms: f32,
}

/// The longest age taken (seconds): beyond it VRChat is stalled or loading, and nothing of the sticks is held back.
pub const MOST_AGE_S: f32 = 0.15;

/// How old VRChat's inputs are now (seconds before now).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    /// The input of the picture that will be on the headset at the next vsync, beside the overlay's next transform.
    pub shown_next: f32,
    /// The newest input VRChat read (the frame it is making now): where its world is, not yet shown.
    pub newest: f32,
}

/// How long ago (seconds, from now) VRChat read the input of the picture that will be on the headset at the next vsync, or
/// `None` when SteamVR says nothing usable (no frames, no display rate). `frames` oldest first, the newest the frame under way.
pub fn input_age(frames: &[CompositorFrame], since_vsync_s: f32, period_s: f32) -> Option<f32> {
    inputs(frames, since_vsync_s, period_s).map(|i| i.shown_next)
}

/// Both of VRChat's input ages ([`Inputs`]).
pub fn inputs(frames: &[CompositorFrame], since_vsync_s: f32, period_s: f32) -> Option<Inputs> {
    if !(period_s > 1e-4) || !since_vsync_s.is_finite() {
        return None;
    }
    let newest = *frames.last()?;
    // The newest frame whose presents are known: the one under way may not be counted yet.
    let (shown, extra) = frames.iter().rev().enumerate().find(|(_, f)| f.presents > 0).map(|(k, f)| (*f, newest.index.wrapping_sub(f.index).min(k as u32 + 8)))?;
    let interval = if shown.app_interval_ms > 0.0 { shown.app_interval_ms } else { newest.app_interval_ms };
    let vsyncs = |ms: f32| ((ms / 1000.0) / period_s).round().max(1.0) as u32;
    // The picture on screen took `r` vsyncs to make (its input `r` vsyncs before it was first shown).
    let r = if interval > 0.0 { vsyncs(interval) } else { shown.presents.max(1) };
    // How long it stays is how long the next one takes, not yet known: the middle of VRChat's last three pictures (each once,
    // at its first showing). The picture's own time alone mistakes a jittered heavy world's one slow frame for the next; a
    // longer average lags a change of rate by several frames, each a wrong picture a vsync.
    let mut known: Vec<u32> =
        frames.iter().rev().filter(|f| f.presents == 1 && f.app_interval_ms > 0.0).take(3).map(|f| vsyncs(f.app_interval_ms)).collect();
    known.sort_unstable();
    let next = known.get(known.len() / 2).copied().unwrap_or(r);
    let presents = shown.presents + extra;
    let wgp = (if newest.wait_get_poses_ms > 0.0 { newest.wait_get_poses_ms } else { shown.wait_get_poses_ms }).clamp(0.0, 1000.0 * period_s) / 1000.0;
    // Vsyncs from the newest frame's start back to the start of the frame in which the next picture's input was read.
    let back = if presents < next {
        // Shown again: first shown `presents - 1` vsyncs ago, its input `r` vsyncs before that.
        (presents.saturating_sub(1) + r) as f32
    } else {
        // A new picture next vsync: the frame VRChat began as the one on screen was first shown (`presents - 1` vsyncs ago;
        // `r - 1` when on time, more when that frame is late and the one on screen is shown again and again).
        presents.saturating_sub(1) as f32
    };
    let shown_next = (since_vsync_s + back * period_s - wgp).clamp(0.0, MOST_AGE_S);
    // The frame VRChat makes now began as the one on screen was first shown (`presents - 1` vsyncs ago); not yet read this
    // vsync, the one before it is the newest.
    let mut newest_age = since_vsync_s + presents.saturating_sub(1) as f32 * period_s - wgp;
    if newest_age < 0.0 {
        newest_age += r as f32 * period_s;
    }
    Some(Inputs { shown_next, newest: newest_age.clamp(0.0, MOST_AGE_S).min(shown_next) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(rate_hz: f32, vsyncs_a_frame: &[u32], wgp_ms: f32, app_ms: f32) -> Vec<CompositorFrame> {
        let period = 1.0 / rate_hz as f64;
        let mut out = Vec::new();
        let mut index = 100;
        for &n in vsyncs_a_frame {
            for p in 1..=n {
                out.push(CompositorFrame { index, start_s: index as f64 * period, wait_get_poses_ms: wgp_ms, presents: p, app_interval_ms: app_ms });
                index += 1;
            }
        }
        out
    }

    #[test]
    fn a_full_rate_vrchat_is_a_few_milliseconds_old() {
        let f = frames(90.0, &[1, 1, 1], 2.0, 11.1);
        let age = input_age(&f, 0.005, 1.0 / 90.0).unwrap();
        assert!((age - 0.003).abs() < 1e-4, "{age}");
    }

    #[test]
    fn half_rate_is_a_sawtooth_of_one_and_two_vsyncs() {
        let period = 1.0 / 72.0;
        // Shown once so far: shown again next vsync, its input two vsyncs before its first.
        let once = frames(72.0, &[2, 1], 2.0, 27.8);
        let a = input_age(&once, 0.004, period).unwrap();
        assert!((a - (0.004 + 2.0 * period - 0.002)).abs() < 1e-4, "{a}");
        // Shown twice: a new picture next vsync, read a vsync before it, so in the frame under way.
        let twice = frames(72.0, &[2, 2], 2.0, 27.8);
        let b = input_age(&twice, 0.004, period).unwrap();
        assert!((b - (0.004 + period - 0.002)).abs() < 1e-4, "{b}");
        assert!(a > b);
    }

    #[test]
    fn the_age_follows_vrchat_s_rate_from_11_to_58_ms() {
        for (hz, app_ms) in [(90.0f32, 11.1f32), (72.0, 14.0), (72.0, 28.0), (72.0, 42.0), (120.0, 58.0)] {
            let period = 1.0 / hz;
            let r = ((app_ms / 1000.0) / period).round().max(1.0) as u32;
            let f = frames(hz, &[r, r, r], 1.5, app_ms);
            let mut ages = Vec::new();
            for k in 1..=f.len() {
                ages.push(input_age(&f[..k], 0.5 * period, period).unwrap());
            }
            // From a frame's interval (read a vsync before it shows) to two less a vsync (its last showing).
            let most = ages.iter().cloned().fold(0.0, f32::max);
            let least = ages.iter().cloned().fold(f32::MAX, f32::min);
            assert!(most <= (2.0 * r as f32 - 1.0) * period + 1e-4, "{hz} Hz, {app_ms} ms: {most}");
            assert!(least >= (r as f32 - 1.0) * period, "{hz} Hz, {app_ms} ms: {least}");
        }
    }

    #[test]
    fn the_newest_input_is_the_frame_vrchat_makes_now() {
        let period = 1.0 / 72.0;
        // Half rate, shown once: VRChat began its next frame as this one was first shown, at this vsync's start.
        let once = frames(72.0, &[2, 1], 2.0, 27.8);
        let i = inputs(&once, 0.004, period).unwrap();
        assert!((i.newest - 0.002).abs() < 1e-4, "{i:?}");
        // Early in the vsync, before VRChat asked for its poses: the one before.
        let early = inputs(&once, 0.001, period).unwrap();
        assert!((early.newest - (0.001 + 2.0 * period - 0.002)).abs() < 1e-4, "{early:?}");
        assert!(early.newest <= early.shown_next);
    }

    #[test]
    fn a_late_frame_s_successor_was_read_when_the_late_one_was_first_shown() {
        let period = 1.0 / 72.0;
        // Half rate, but the picture on screen has been shown three times: the next one began three vsyncs ago... two back.
        let late = frames(72.0, &[2, 3], 2.0, 27.8);
        let a = input_age(&late, 0.004, period).unwrap();
        assert!((a - (0.004 + 2.0 * period - 0.002)).abs() < 1e-4, "{a}");
    }

    #[test]
    fn nothing_known_holds_nothing_back() {
        assert_eq!(input_age(&[], 0.004, 1.0 / 90.0), None);
        let unknown = [CompositorFrame { index: 3, ..Default::default() }];
        assert_eq!(input_age(&unknown, 0.004, 1.0 / 90.0), None);
        assert_eq!(input_age(&frames(90.0, &[1], 2.0, 11.0), 0.004, 0.0), None);
    }

    #[test]
    fn a_stall_is_bounded() {
        let mut f = frames(90.0, &[1], 2.0, 400.0);
        f[0].presents = 30;
        assert!(input_age(&f, 0.01, 1.0 / 90.0).unwrap() <= MOST_AGE_S);
    }
}
