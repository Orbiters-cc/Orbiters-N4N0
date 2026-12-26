//! The frame clock replayed on recorded timing (batch 1227, frame-clock round): VRChat's frame sequences as the owner's frame log has
//! them (18 windows of 300 frames, numbers only: each frame's length in vsyncs at 72 Hz and SteamVR's motion smoothing flag, chosen
//! for the most changes of frame length, for stalls, unsmoothed stretches and two steady ones; `testdata_frame_clock`), our
//! overlay's turns at the intervals a sandbox recording logged (one camera turn each, 1151 intervals, cycled), and the held camera's
//! hand on the motions of [`super::motions`] at 60 and 200 deg/s. Scored at every vsync against what the screen shows of the panel.
//!
//! What the screen shows on a vsync between VRChat's frames under smoothing is not in any log: SteamVR documents motion smoothing as
//! extrapolating the last two frames, which is what is scored against (the panel's points moved on by the vsyncs since the frame went up
//! over the frames' spacing, at most one spacing). Each frame is posed for the display SteamVR schedules it for (one vsync plus the vsyncs the log says it throttled VRChat
//! by): a frame that comes late shows an older pose than its display, as VRChat cannot know it will be late.

use super::*;

/// The owner's frames: (vsyncs at 72 Hz, smoothed, the vsyncs SteamVR throttled VRChat to), per window.
fn windows() -> Vec<Vec<(u32, bool, u32)>> {
    let throttles: Vec<&str> = include_str!("testdata_frame_clock/vrchat-throttles.txt").lines().filter(|l| !l.is_empty()).collect();
    include_str!("testdata_frame_clock/vrchat-frames.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .zip(throttles)
        .map(|(l, t)| {
            l.bytes()
                .zip(t.bytes())
                .map(|(b, t)| {
                    let throttled = u32::from(t - b'0');
                    if b >= b'a' { (u32::from(b - b'a').max(1), true, throttled) } else { (u32::from(b - b'A').max(1), false, throttled) }
                })
                .collect()
        })
        .collect()
}

/// Our turns' intervals (seconds), as a sandbox recording logged them.
fn turn_intervals() -> Vec<f64> {
    include_str!("testdata_frame_clock/turn-intervals.txt").split_whitespace().filter_map(|s| s.parse::<f64>().ok()).map(|x| x / 1e4).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    /// nightly.8's recipe: the frame foreseen up (two weighed by their chance), carried on under smoothing only when no next frame may come.
    Old,
    /// [`FrameTwin::read`].
    New,
}

struct Frame {
    begins: f64,
    render: f64,
    shown_from: f64,
    smoothed: bool,
    length: u32,
}

/// Plays `m` over `sequence` (72 Hz), our turns at `intervals` (cycled), our loop paused for `pause` (from, seconds), tools carried by
/// the controller (the default carry). Every vsync's error (mrad) from 1 s on.
fn replay(m: &Motion, sequence: &[(u32, bool, u32)], intervals: &[f64], clock: Clock, pause: Option<(f64, f64)>) -> Vec<f32> {
    let period = 1.0 / 72.0;
    let mut frames = Vec::new();
    let mut k = 0u32;
    for &(length, smoothed, throttled) in sequence {
        let begins = f64::from(k) * period;
        let shown_from = f64::from(k + length) * period;
        // Posed for the display SteamVR schedules it for (one vsync, plus the vsyncs it throttles VRChat by): VRChat cannot know a
        // frame will come late, so a late frame shows an older pose than its display.
        let render = begins + f64::from(1 + throttled) * period + PHOTONS_S;
        frames.push(Frame { begins, render, shown_from, smoothed, length });
        k += length;
    }
    let until = frames.last().map_or(0.0, |f| f.shown_from) - 0.1;
    let base = Instant::now();
    let instant = |t: f64| base + Duration::from_secs_f64(t);
    let sys = |t: f64| t + 1000.0;
    let hand_of = |f: &Frame| predicted(m.hand, m, f.begins + WAIT_AFTER_S, f.render);
    let head_of = |f: &Frame| predicted(m.head, m, f.begins + WAIT_AFTER_S, f.render);
    let shown_at = |v: f64| frames.iter().rposition(|f| f.shown_from <= v + 1e-9);
    let mut twin = FrameTwin::new(base);
    let mut turns = Vec::new();
    let mut t = 0.0037;
    let mut i = 0;
    while t < until {
        if !pause.is_some_and(|(from, long)| t >= from && t < from + long) {
            turns.push(t);
        }
        t += intervals[i % intervals.len()];
        i += 1;
    }
    let mut told: Vec<(f64, Matrix34)> = Vec::new();
    for &t in &turns {
        let v = (t / period + 1e-9).floor() * period;
        let Some(n) = shown_at(v) else { continue };
        let f = &frames[n];
        let record = FrameSeen { index: n as u32, system_s: sys(f.begins), presents: f.length, wait_get_poses_ms: 2.0, new_poses_ready_ms: None, new_frame_ready_ms: None, head: Some(head_of(f)), reprojection: if f.smoothed { MOTION_SMOOTHED } else { 0 } };
        twin.observe(instant(t), instant(v), record);
        // Given the render moments a perfect fit finds (as `play` without learning).
        let bias = twin.link().unwrap() - (0.0 - sys(0.0));
        for anchor in [Anchor::Own, Anchor::Next] {
            let leads = &mut twin.leads[anchor as usize];
            leads.clear();
            for j in n.saturating_sub(LEADS_KEPT)..n {
                let counted = frames[j + anchor as usize].begins;
                leads.push_back((frames[j].render - counted - bias) as f32);
            }
        }
        let since = t - v;
        let frame_ms = (period * 1000.0).ceil() / 1000.0;
        let display_in = (frame_ms - since).clamp(0.0, 0.05) + PHOTONS_S;
        let landing_in = (display_in - PHOTONS_S) as f32;
        let hand_display = predicted(m.hand, m, t, t + display_in);
        let mut sample = |at: Instant| [Some(predicted(m.hand, m, t, signed(base, at))), None];
        if let Some(at) = twin.drawing(instant(t)) {
            twin.hands_for(at, || sample(at));
        }
        let hand = match clock {
            Clock::Old => twin.shown(instant(t), landing_in).map(|shown| {
                let up = twin.hands_for(shown.render, || sample(shown.render))[0].unwrap();
                let up = match shown.next {
                    Some((next, w)) => blend(&up, &twin.hands_for(next, || sample(next))[0].unwrap(), w),
                    None => up,
                };
                match twin.smoothing(instant(t), landing_in).and_then(|(before, w)| twin.held_for(before).map(|b| (b, w))) {
                    Some((before, w)) => extrapolate(&before[0].unwrap(), &up, w),
                    None => up,
                }
            }),
            Clock::New => twin.read(instant(t), landing_in).and_then(|reading| twin.hands_read(&reading, &mut sample)[0]),
        };
        let hand = hand.unwrap_or(hand_display);
        told.push((t, then(&undone(&hand_display), &hand)));
    }
    let mut errors = Vec::new();
    let mut v = (1.0 / period).ceil() * period;
    while v < until {
        let compose = v - COMPOSE_BEFORE_S;
        let n = shown_at(v).unwrap();
        let up = &frames[n];
        let theirs = tool(&hand_of(up));
        let theirs = if up.smoothed && n >= 1 && v > up.shown_from + period / 2.0 {
            let before = tool(&hand_of(&frames[n - 1]));
            let past = ((v - up.shown_from) / (up.shown_from - frames[n - 1].shown_from)).min(1.0) as f32;
            std::array::from_fn(|i| theirs[i] + (theirs[i] - before[i]) * past)
        } else {
            theirs
        };
        if let Some(k) = told.iter().rposition(|(at, _)| *at <= compose) {
            let (at, rel) = &told[k];
            let ours = tool(&then(&predicted(m.hand, m, compose, v + PHOTONS_S), rel));
            errors.push(mrad(pos_of(&(m.head)(m, v + PHOTONS_S)), ours, theirs));
        }
        v += period;
    }
    errors
}

fn pct(v: &[f32], q: f32) -> f32 {
    let mut v = v.to_vec();
    v.sort_by(f32::total_cmp);
    if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * q).round() as usize] }
}

/// The motions the bar is on: the hand's turns and the body turning round, at 60 and 200 deg/s.
fn bar_motions() -> Vec<Motion> {
    motions().into_iter().filter(|m| ["wrist roll", "wrist yaw/pitch", "body turn", "roll + orbit"].contains(&m.name)).collect()
}

/// Scored on the owner's windows, the screen carrying smoothed frames on (as SteamVR documents): the new clock is better than
/// nightly.8's pooled per window kind and never worse on one window and motion by more than 12 % + 0.5 mrad p95 (a stall window is,
/// by up to 11 %). The bar (median under 3 mrad, p95 under 8) is not met on the windows changing most: the notes say why.
#[test]
fn the_frame_clock_bounds_the_owner_s_changing_frames() {
    let intervals = turn_intervals();
    let windows = windows();
    let kinds = ["smoothed, changing most"; 8].iter().chain(["unsmoothed, changing"; 4].iter()).chain(["stalls"; 4].iter()).chain(["steady smoothed"; 2].iter()).copied().collect::<Vec<_>>();
    let mut failures = Vec::new();
    let mut all = std::collections::BTreeMap::<&str, [Vec<f32>; 2]>::new();
    for (w, sequence) in windows.iter().enumerate() {
        for m in bar_motions() {
            let [old, new] = [Clock::Old, Clock::New].map(|clock| replay(&m, sequence, &intervals, clock, None));
            let (before, after) = (pct(&old, 0.95), pct(&new, 0.95));
            if after > before * 1.12 + 0.5 {
                failures.push(format!("window {w} {} {:.0}: new p95 {after:.2} > old {before:.2}", m.name, m.speed.to_degrees()));
            }
            let pooled = all.entry(kinds[w]).or_default();
            pooled[0].extend(old);
            pooled[1].extend(new);
        }
    }
    for (kind, [old, new]) in &all {
        if pct(new, 0.5) > pct(old, 0.5) + 0.05 || pct(new, 0.95) > pct(old, 0.95) + 0.05 {
            failures.push(format!("{kind} pooled: new worse than old"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A 0.5 s pause of our own loop in the middle of the owner's frames leaves nothing stranded: from 0.25 s after the loop turns again,
/// the new clock scores as it does without the pause, or no worse than the old after the same pause (VRChat's cadence is learnt again
/// from six frames).
#[test]
fn a_paused_loop_strands_nothing_with_the_new_clock() {
    let intervals = turn_intervals();
    let windows = windows();
    let period = 1.0 / 72.0;
    // Errors are scored on every vsync from the first one at or after 1 s.
    let at = |s: f64| ((s - (1.0 / period as f64).ceil() * period) / period).round() as usize;
    for m in bar_motions().iter().filter(|m| m.speed.to_degrees() > 100.0) {
        for w in [0usize, 8, 12] {
            let paused = Some((2.0, 0.5));
            let after = at(2.75)..at(3.75);
            let [b, a, f] = [(Clock::Old, paused), (Clock::New, paused), (Clock::New, None)]
                .map(|(clock, pause)| pct(&replay(m, &windows[w], &intervals, clock, pause)[after.clone()], 0.95));
            assert!(a <= b.max(f) + 0.5, "{} window {w}: {a} after the pause > old {b} / unpaused {f}", m.name);
        }
    }
}
