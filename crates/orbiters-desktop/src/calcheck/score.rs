//! The calibration check's offline scorer (batch 1227). Reads a recording ([`super`]) and says, per motion of the guide:
//! - the differential picture's offset at the eye (p50, p95, max in mrad) and the longest stretch above [`PASS_MRAD`];
//! - how long from the camera's opening (and from a take) to the tools on the panel;
//! - how often each code path placed each element, and every refusal by corrector and reason, with the turn rates then;
//! - the hand player's and translations' sightings against where they were shown (mm, degrees);
//! and over the whole recording, from the frame records:
//! - VRChat's real frame rate and the distribution of `presents`;
//! - whether the head pose VRChat drew with (`hmd_pose`) can be rebuilt from SteamVR's pose history, at which horizon, with what
//!   residual (the "pose twin" of stream B rests on this), and what that horizon's prediction error is for the controllers;
//! - how far a fresh per-turn prediction of the hand is from the sample VRChat holds for its whole frame (mm at a 25 cm lever).
//!
//! Run on a file: `CALCHECK_FILE=<path> cargo test -p orbiters-desktop calcheck::score::tests::score_file -- --ignored --nocapture`.
//! The baseline from logs (no recording): `CALCHECK_LOGS=<logs folder> ... calcheck::score::tests::baseline_from_logs -- --ignored
//! --nocapture`. Codes: see `docs/calibration-check.md`.

use super::motions::Motion;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The proposed pass line (PLAN.md D2): p95 at or under 3 mrad, no stretch above it longer than two compositor frames.
pub const PASS_MRAD: f32 = 3.0;
/// The lever the hand's figures are given at.
pub const LEVER_M: f32 = 0.25;

/// A device's pose at a time (seconds, our clock).
#[derive(Clone, Copy, Debug, Default)]
struct At {
    t: f64,
    p: [f32; 3],
    q: [f32; 4],
    v: [f32; 3],
    w: [f32; 3],
}

fn parse_device(v: &serde_json::Value) -> Option<([f32; 3], [f32; 4], [f32; 3], [f32; 3])> {
    let a = v.as_array()?;
    let f = |i: usize, n: usize| -> Option<Vec<f32>> { a.get(i)?.as_array().map(|x| x.iter().map(|y| y.as_f64().unwrap_or(f64::NAN) as f32).collect()).filter(|x: &Vec<f32>| x.len() == n) };
    let (p, q, vel, w) = (f(0, 3)?, f(1, 4)?, f(2, 3)?, f(3, 3)?);
    Some(([p[0], p[1], p[2]], [q[0], q[1], q[2], q[3]], [vel[0], vel[1], vel[2]], [w[0], w[1], w[2]]))
}

fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// The angle between two rotations, radians.
fn angle(a: [f32; 4], b: [f32; 4]) -> f32 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]).abs().min(1.0);
    2.0 * d.acos()
}

fn slerp(a: [f32; 4], b: [f32; 4], s: f32) -> [f32; 4] {
    let mut b = b;
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = b.map(|x| -x);
        d = -d;
    }
    let out: [f32; 4] = if d > 0.9995 {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s)
    } else {
        let th = d.acos();
        let (wa, wb) = (((1.0 - s) * th).sin() / th.sin(), (s * th).sin() / th.sin());
        std::array::from_fn(|i| a[i] * wa + b[i] * wb)
    };
    let n = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    out.map(|x| x / n)
}

/// A world-frame turn `w` (rad/s) for `dt` seconds applied to `q`.
fn turned(q: [f32; 4], w: [f32; 3], dt: f32) -> [f32; 4] {
    let r = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt() * dt;
    if r < 1e-9 {
        return q;
    }
    let s = (r / 2.0).sin() / (r / dt);
    qmul([(r / 2.0).cos(), w[0] * s, w[1] * s, w[2] * s], q)
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A device's path over the recording, from every sample.
#[derive(Default)]
struct Path {
    at: Vec<At>,
}

impl Path {
    fn finish(&mut self) {
        self.at.sort_by(|a, b| a.t.total_cmp(&b.t));
        // Samples closer than a millisecond say the same moment twice: the newest ask kept.
        self.at.dedup_by(|b, a| (b.t - a.t).abs() < 0.0005);
    }

    fn sample(&self, t: f64) -> Option<At> {
        let i = self.at.partition_point(|a| a.t < t);
        if i == 0 || i >= self.at.len() {
            return None;
        }
        let (a, b) = (self.at[i - 1], self.at[i]);
        // A gap longer than 40 ms is not rebuilt.
        if b.t - a.t > 0.040 {
            return None;
        }
        let s = ((t - a.t) / (b.t - a.t)) as f32;
        let lerp = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|k| x[k] + (y[k] - x[k]) * s);
        Some(At { t, p: lerp(a.p, b.p), q: slerp(a.q, b.q, s), v: lerp(a.v, b.v), w: lerp(a.w, b.w) })
    }
}

fn percentile(v: &mut [f32], p: f32) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let i = ((v.len() - 1) as f32 * p).round() as usize;
    Some(v[i.min(v.len() - 1)])
}

/// The figures of one motion at one speed.
#[derive(Clone, Debug, Default)]
pub struct MotionScore {
    pub seconds: f32,
    /// The differential picture's worst fiducial per look (mrad), and the looks that could not measure (fewer than four marks).
    pub diff_mrad: Vec<f32>,
    pub diff_lost: u32,
    /// Of those, the looks our own parts lost: under our card (`why` 1), or searched where the tools last lay because the overlay placed
    /// nothing (`why` 2).
    pub diff_lost_covered: u32,
    pub diff_lost_unplaced: u32,
    /// The longest run of looks above the pass line: from the first to the last such look, and how many.
    pub stretch_ms: f32,
    pub stretch_looks: u32,
    pub paths: BTreeMap<(u8, u8), u32>,
    pub refusals: BTreeMap<(u8, u8), u32>,
    /// Head and hand turn rates (deg/s) at each refusal.
    pub refusal_rates: Vec<(f32, f32)>,
    pub sightings: Vec<(u8, f32, f32)>,
    /// Fresh per-turn prediction against VRChat's held sample, mm at the lever.
    pub fresh_vs_held_mm: Vec<f32>,
    pub head_deg_s: Vec<f32>,
    pub hand_deg_s: Vec<f32>,
}

/// VRChat's frame-time bands the figures are split by: VRChat at about 90, 72, 36, 24 and 17 fps. The same error budget reads very
/// differently in each (a held frame is shown 1 to 4+ times), so no figure is averaged across them.
pub const BANDS_MS: [(f32, f32, &str); 5] = [(0.0, 12.5, "~11 ms"), (12.5, 20.0, "~14 ms"), (20.0, 35.0, "~28 ms"), (35.0, 50.0, "~42 ms"), (50.0, f32::INFINITY, "~58 ms+")]; // i18n: not shown (a developer's report)

/// The band of a VRChat frame time (ms).
pub fn band_of(frame_ms: f32) -> u8 {
    BANDS_MS.iter().position(|(lo, hi, _)| frame_ms >= *lo && frame_ms < *hi).unwrap_or(BANDS_MS.len() - 1) as u8
}

/// The figures of one frame-time band.
#[derive(Clone, Debug, Default)]
pub struct Regime {
    /// VRChat's frames in the band, and their compositor frames.
    pub frames: u32,
    pub vsyncs: u32,
    pub frame_ms: Vec<f32>,
    pub presents: BTreeMap<u32, u32>,
    pub twin_mrad: Vec<f32>,
    pub hand_prediction_mm: Vec<f32>,
    pub fresh_vs_held_mm: Vec<f32>,
    pub diff_mrad: Vec<f32>,
}

/// VRChat's OSC signals over the recording (counts only).
#[derive(Clone, Debug, Default)]
pub struct OscSeen {
    pub seconds: u32,
    pub camera_pose: u32,
    /// Seconds in which no camera pose came while the camera's tools showed.
    pub camera_silent_shown_s: u32,
    pub wrists: [u32; 2],
    pub world_moved: u32,
    pub receiving_s: u32,
    pub heard_lately_s: u32,
    pub addresses: u32,
}

/// The chain the recording ran on (codes: `super::driver_code`, `super::model_code`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ChainSeen {
    pub driver: u8,
    pub model: u8,
    pub smoothing: i8,
    pub resolution_scale: f32,
    pub vsync_to_photons_ms: f32,
}

/// A recording's figures.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub chain: Option<ChainSeen>,
    /// VRChat's frame times (ms, from SteamVR's client frame interval) and the compositor frames SteamVR says it reprojected:
    /// asynchronously, by motion smoothing, for the CPU, for the GPU.
    pub frame_ms: Vec<f32>,
    pub reprojected: [u32; 4],
    /// VRChat's frame rate from its presents (the display's rate over the mean presents), beside the one counted from its frames.
    pub vrchat_fps_by_presents: Option<f32>,
    pub regimes: BTreeMap<u8, Regime>,
    pub osc: OscSeen,
    pub seconds: f32,
    pub bytes: u64,
    pub records: u64,
    pub dropped: u64,
    pub writer_cpu_ms: f32,
    pub frames: u32,
    pub display_hz: Option<f32>,
    pub vrchat_fps: Option<f32>,
    pub presents: BTreeMap<u32, u32>,
    /// Our clock against SteamVR's frame times: the median delay we saw frames at (seconds).
    pub seen_delay_s: Option<f32>,
    /// The horizon that best rebuilds `hmd_pose` by extrapolating SteamVR's pose at VRChat's `WaitGetPoses`, and the residual then
    /// (p50, p95: mrad of rotation, mm of position), over how many frames.
    pub twin_horizon_ms: Option<f32>,
    pub twin_mrad: Option<(f32, f32)>,
    pub twin_mm: Option<(f32, f32)>,
    pub twin_frames: u32,
    /// What a prediction to that horizon misses against where the device then truly was (head; and the right hand, mm at the lever).
    pub head_prediction_mrad: Option<(f32, f32)>,
    pub hand_prediction_mm: Option<(f32, f32)>,
    pub open_to_shown_ms: Vec<f32>,
    pub take_to_carry_ms: Vec<f32>,
    pub shown_to_on_panel_ms: Vec<f32>,
    pub motions: BTreeMap<(u8, bool), MotionScore>,
}

/// Scores a recording's text.
pub fn score(text: &str) -> Report {
    let mut report = Report::default();
    let mut paths: [Path; 3] = Default::default();
    struct F {
        t: f64,
        st: f64,
        wgp: f32,
        hmd: Option<([f32; 3], [f32; 4])>,
        index: u32,
        presents: u32,
        cfi: f32,
    }
    let mut frames: Vec<F> = Vec::new();
    let mut steps: Vec<(f64, u8, bool)> = Vec::new();
    let mut lines: Vec<serde_json::Value> = Vec::new();
    let mut first_t: Option<f64> = None;
    let mut last_t = 0f64;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let t = v["t"].as_f64().unwrap_or(0.0) / 1e9;
        match v["k"].as_str() {
            Some("h") => {
                report.chain = Some(ChainSeen {
                    driver: v["drv"].as_u64().unwrap_or(0) as u8,
                    model: v["model"].as_u64().unwrap_or(0) as u8,
                    smoothing: v["ms"].as_i64().unwrap_or(-1) as i8,
                    resolution_scale: v["ss"].as_f64().unwrap_or(-1.0) as f32,
                    vsync_to_photons_ms: v["v2p"].as_f64().unwrap_or(-1.0) as f32,
                });
            }
            Some("o") => {
                let o = &mut report.osc;
                o.seconds += 1;
                o.camera_pose += v["cam"].as_u64().unwrap_or(0) as u32;
                for h in 0..2 {
                    o.wrists[h] += v["wr"][h].as_u64().unwrap_or(0) as u32;
                }
                o.world_moved += v["mv"].as_u64().unwrap_or(0) as u32;
                o.receiving_s += v["rx"].as_u64().unwrap_or(0) as u32;
                o.heard_lately_s += v["hl"].as_u64().unwrap_or(0) as u32;
                o.addresses = o.addresses.max(v["addr"].as_u64().unwrap_or(0) as u32);
            }
            Some("e") => {
                report.bytes = v["bytes"].as_u64().unwrap_or(0);
                report.records = v["rec"].as_u64().unwrap_or(0);
                report.dropped = v["drop"].as_u64().unwrap_or(0);
                report.writer_cpu_ms = v["cpu_ms"].as_f64().unwrap_or(0.0) as f32;
            }
            Some("f") => {
                report.frames += 1;
                if let Some(hz) = v["hz"].as_f64() {
                    report.display_hz.get_or_insert(hz as f32);
                }
                let presents = v["pr"].as_u64().unwrap_or(0) as u32;
                *report.presents.entry(presents).or_default() += 1;
                let rf = v["rf"].as_u64().unwrap_or(0);
                for (k, bit) in [0x04u64, 0x08, 0x01, 0x02].into_iter().enumerate() {
                    if rf & bit != 0 {
                        report.reprojected[k] += 1;
                    }
                }
                let mut add = |s: &serde_json::Value| {
                    let Some(a) = s.as_array() else { return };
                    let offset = a.first().and_then(|o| o.as_f64()).unwrap_or(0.0);
                    for d in 0..3 {
                        if let Some((p, q, vel, w)) = a.get(d + 1).and_then(parse_device) {
                            paths[d].at.push(At { t: t + offset, p, q, v: vel, w });
                        }
                    }
                };
                // The turn's own prediction ("pp") is not where the device was: only the samples build its path.
                if let Some(ss) = v["s"].as_array() {
                    for s in ss {
                        add(s);
                    }
                }
                frames.push(F {
                    t,
                    st: v["st"].as_f64().unwrap_or(0.0),
                    wgp: v["wgp"].as_f64().unwrap_or(0.0) as f32,
                    hmd: parse_device(&v["hmd"]).map(|(p, q, ..)| (p, q)),
                    index: v["i"].as_u64().unwrap_or(0) as u32,
                    presents,
                    cfi: v["cfi"].as_f64().unwrap_or(0.0) as f32,
                });
            }
            Some("s") => steps.push((t, v["m"].as_u64().unwrap_or(0) as u8, v["fast"].as_u64() == Some(1))),
            _ => {}
        }
        if t > 0.0 {
            first_t.get_or_insert(t);
            last_t = last_t.max(t);
        }
        lines.push(v);
    }
    report.seconds = (last_t - first_t.unwrap_or(last_t)) as f32;
    for p in &mut paths {
        p.finish();
    }
    let segment_of = |t: f64| -> Option<(u8, bool)> { steps.iter().rev().find(|(s, ..)| *s <= t).map(|(_, m, f)| (*m, *f)) };
    let rates_at = |t: f64| -> (f32, f32) {
        let mag = |w: [f32; 3]| (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt().to_degrees();
        (paths[0].sample(t).map_or(f32::NAN, |a| mag(a.w)), paths[2].sample(t).or_else(|| paths[1].sample(t)).map_or(f32::NAN, |a| mag(a.w)))
    };
    // The display's rate and VRChat's.
    let mut by_index: Vec<&F> = frames.iter().collect();
    by_index.sort_by_key(|f| f.index);
    by_index.dedup_by_key(|f| f.index);
    if let (Some(a), Some(b)) = (by_index.first(), by_index.last()) {
        if b.st > a.st && b.index > a.index {
            let hz = (b.index - a.index) as f64 / (b.st - a.st);
            report.display_hz = Some(hz as f32);
            let mean_presents = by_index.iter().map(|f| f.presents.max(1) as f64).sum::<f64>() / by_index.len() as f64;
            report.vrchat_fps_by_presents = Some((hz / mean_presents) as f32);
        }
    }
    // Our clock against SteamVR's: the same performance counter when the delays are a fraction of a second.
    let mut delays: Vec<f32> = frames.iter().filter(|f| f.st > 0.0).map(|f| (f.t - f.st) as f32).collect();
    let delay = percentile(&mut delays, 0.5);
    report.seen_delay_s = delay;
    let offset = match delay {
        Some(d) if (0.0..0.5).contains(&d) => 0.0,
        _ => {
            let mut d: Vec<f32> = frames.iter().filter(|f| f.st > 0.0).map(|f| (f.t - f.st) as f32).collect();
            d.sort_by(f32::total_cmp);
            d.first().copied().unwrap_or(0.0) as f64
        }
    };
    // VRChat's own frames: the compositor's frames that show one VRChat frame share its WaitGetPoses moment (a frame shown twice is
    // one of VRChat's, not two). Its time, its presents (the most any of its compositor frames says), its frame time and its band.
    let wgp_of = |f: &F| f.st + offset + f.wgp as f64 / 1000.0;
    let period_s = report.display_hz.filter(|hz| *hz > 1.0).map_or(1.0 / 72.0, |hz| 1.0 / hz as f64);
    let mut vframes: Vec<F> = Vec::new();
    let mut band_of_index: BTreeMap<u32, u8> = BTreeMap::new();
    {
        let mut by_moment: BTreeMap<i64, usize> = BTreeMap::new();
        let mut sorted: Vec<&F> = frames.iter().collect();
        sorted.sort_by_key(|f| f.index);
        for f in sorted {
            let key = (wgp_of(f) * 10_000.0).round() as i64;
            match by_moment.get(&key) {
                Some(&i) => {
                    let v: &mut F = &mut vframes[i];
                    v.presents = v.presents.max(f.presents);
                    v.cfi = v.cfi.max(f.cfi);
                }
                None => {
                    by_moment.insert(key, vframes.len());
                    vframes.push(F { t: f.t, st: f.st, wgp: f.wgp, hmd: f.hmd, index: f.index, presents: f.presents, cfi: f.cfi });
                }
            }
        }
    }
    let frame_ms_of = |f: &F| if f.cfi > 0.0 { f.cfi } else { (f.presents.max(1) as f64 * period_s * 1000.0) as f32 };
    let vbands: Vec<u8> = vframes.iter().map(|f| band_of(frame_ms_of(f))).collect();
    // Each compositor frame's band, through the VRChat frame it showed (the slot noted above).
    let mut slot_of: BTreeMap<u32, usize> = BTreeMap::new();
    {
        let mut by_moment: BTreeMap<i64, usize> = BTreeMap::new();
        for (i, f) in vframes.iter().enumerate() {
            by_moment.insert((wgp_of(f) * 10_000.0).round() as i64, i);
        }
        for f in &frames {
            if let Some(&i) = by_moment.get(&((wgp_of(f) * 10_000.0).round() as i64)) {
                slot_of.insert(f.index, i);
            }
        }
    }
    for (index, slot) in &slot_of {
        band_of_index.insert(*index, vbands[*slot]);
    }
    for (f, band) in vframes.iter().zip(&vbands) {
        let r = report.regimes.entry(*band).or_default();
        r.frames += 1;
        r.vsyncs += f.presents.max(1);
        r.frame_ms.push(frame_ms_of(f));
        *r.presents.entry(f.presents).or_default() += 1;
        report.frame_ms.push(frame_ms_of(f));
    }
    if let (Some(a), Some(b)) = (vframes.iter().map(|f| f.st).reduce(f64::min), vframes.iter().map(|f| f.st).reduce(f64::max)) {
        if b > a && vframes.len() > 1 {
            report.vrchat_fps = Some(((vframes.len() - 1) as f64 / (b - a)) as f32);
        }
    }
    // The band at a moment: the compositor frame nearest it.
    let mut frame_times: Vec<(f64, u32)> = frames.iter().map(|f| (f.t, f.index)).collect();
    frame_times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let band_at = |t: f64, index: Option<u32>| -> Option<u8> {
        if let Some(b) = index.and_then(|i| band_of_index.get(&i)) {
            return Some(*b);
        }
        let i = frame_times.partition_point(|x| x.0 < t);
        let near = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|k| frame_times.get(k)).min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))?;
        band_of_index.get(&near.1).copied()
    };
    // The pose twin: hmd_pose against SteamVR's head at VRChat's WaitGetPoses, extrapolated by a horizon; the best horizon on a grid.
    let twin = |h: f32| -> Vec<(f32, f32)> {
        vframes
            .iter()
            .filter_map(|f| {
                let (hp, hq) = f.hmd?;
                let at = paths[0].sample(wgp_of(f))?;
                let p: [f32; 3] = std::array::from_fn(|k| at.p[k] + at.v[k] * h);
                let q = turned(at.q, at.w, h);
                Some((angle(q, hq) * 1000.0, dist(p, hp) * 1000.0))
            })
            .collect()
    };
    let mut best: Option<(f32, f32)> = None;
    for step in 0..=80 {
        let h = step as f32 / 1000.0;
        let mut r: Vec<f32> = twin(h).into_iter().map(|x| x.0).collect();
        if let Some(m) = percentile(&mut r, 0.5) {
            if best.is_none_or(|(_, b)| m < b) {
                best = Some((h, m));
            }
        }
    }
    if let Some((h, _)) = best {
        let all = twin(h);
        report.twin_frames = all.len() as u32;
        for (f, band) in vframes.iter().zip(&vbands) {
            if let (Some((_, hq)), Some(at)) = (f.hmd, paths[0].sample(wgp_of(f))) {
                report.regimes.entry(*band).or_default().twin_mrad.push(angle(turned(at.q, at.w, h), hq) * 1000.0);
            }
        }
        let (mut r, mut p): (Vec<f32>, Vec<f32>) = all.into_iter().unzip();
        report.twin_horizon_ms = Some(h * 1000.0);
        report.twin_mrad = percentile(&mut r, 0.5).zip(percentile(&mut r, 0.95));
        report.twin_mm = percentile(&mut p, 0.5).zip(percentile(&mut p, 0.95));
        // What predicting to that horizon misses: the head's and the right hand's extrapolation against where each truly was then.
        let miss = |path: &Path, lever: bool| -> Vec<(u8, f32)> {
            vframes
                .iter()
                .zip(&vbands)
                .filter_map(|(f, band)| {
                    let t = wgp_of(f);
                    let (a, b) = (path.sample(t)?, path.sample(t + h as f64)?);
                    let p: [f32; 3] = std::array::from_fn(|k| a.p[k] + a.v[k] * h);
                    let q = turned(a.q, a.w, h);
                    Some((*band, if lever { (dist(p, b.p) + angle(q, b.q) * LEVER_M) * 1000.0 } else { angle(q, b.q) * 1000.0 }))
                })
                .collect()
        };
        let mut head: Vec<f32> = miss(&paths[0], false).into_iter().map(|x| x.1).collect();
        report.head_prediction_mrad = percentile(&mut head, 0.5).zip(percentile(&mut head, 0.95));
        let hand_banded = miss(&paths[2], true);
        for (band, mm) in &hand_banded {
            report.regimes.entry(*band).or_default().hand_prediction_mm.push(*mm);
        }
        let mut hand: Vec<f32> = hand_banded.into_iter().map(|x| x.1).collect();
        report.hand_prediction_mm = percentile(&mut hand, 0.5).zip(percentile(&mut hand, 0.95));
        // A fresh prediction each vsync against VRChat's sample held for its whole frame: VRChat's frame aims at its WaitGetPoses plus
        // the horizon and is shown `presents` vsyncs; our parts are placed afresh for each of them. Where the right hand truly was at
        // each of those moments against the moment VRChat's frame aimed at.
        for (f, band) in vframes.iter().zip(&vbands) {
            let held_at = wgp_of(f) + h as f64;
            let Some(a) = paths[2].sample(held_at) else { continue };
            let seg = segment_of(f.t);
            for k in 1..f.presents.max(1) {
                if let Some(b) = paths[2].sample(held_at + k as f64 * period_s) {
                    let mm = (dist(a.p, b.p) + angle(a.q, b.q) * LEVER_M) * 1000.0;
                    if let Some(seg) = seg {
                        report.motions.entry(seg).or_default().fresh_vs_held_mm.push(mm);
                    }
                    report.regimes.entry(*band).or_default().fresh_vs_held_mm.push(mm);
                }
            }
        }
    }
    // Everything else, per motion.
    let mut camera_state: Option<(u8, u8)> = None;
    let mut opened_at: Option<f64> = None;
    let mut pinned_at: Option<f64> = None;
    let mut shown_at: Option<f64> = None;
    let mut run: Option<(f64, f64, u32)> = None;
    let mut run_segment: Option<(u8, bool)> = None;
    for v in &lines {
        let t = v["t"].as_f64().unwrap_or(0.0) / 1e9;
        let seg = segment_of(t);
        match v["k"].as_str() {
            Some("p") => {
                let (e, c, w) = (v["e"].as_u64().unwrap_or(0) as u8, v["c"].as_u64().unwrap_or(0) as u8, v["w"].as_u64().unwrap_or(0) as u8);
                if let Some(seg) = seg {
                    *report.motions.entry(seg).or_default().paths.entry((e, c)).or_default() += 1;
                }
                if e == super::Element::CameraTools as u8 {
                    let hidden = c == super::CodePath::Hidden as u8;
                    let was = camera_state;
                    camera_state = Some((c, w));
                    if hidden && w == super::Hidden::NotOpen as u8 {
                        opened_at = None;
                        shown_at = None;
                    } else if was.is_none_or(|(pc, pw)| pc == super::CodePath::Hidden as u8 && pw == super::Hidden::NotOpen as u8) {
                        opened_at = Some(t);
                    }
                    if !hidden && was.is_none_or(|(pc, _)| pc == super::CodePath::Hidden as u8) {
                        if let Some(o) = opened_at.take() {
                            report.open_to_shown_ms.push(((t - o) * 1000.0) as f32);
                        }
                        shown_at = Some(t);
                    }
                    if c == super::CodePath::PinnedPending as u8 && was.is_none_or(|(pc, _)| pc != c) {
                        pinned_at = Some(t);
                    }
                    if c == super::CodePath::DeviceCarry as u8 {
                        if let Some(p) = pinned_at.take() {
                            report.take_to_carry_ms.push(((t - p) * 1000.0) as f32);
                        }
                    }
                }
            }
            Some("r") => {
                if let Some(seg) = seg {
                    let m = report.motions.entry(seg).or_default();
                    *m.refusals.entry((v["c"].as_u64().unwrap_or(0) as u8, v["y"].as_u64().unwrap_or(0) as u8)).or_default() += 1;
                    m.refusal_rates.push(rates_at(t));
                }
            }
            Some("c") => {
                if let Some(seg) = seg {
                    report.motions.entry(seg).or_default().sightings.push((v["e"].as_u64().unwrap_or(0) as u8, v["mm"].as_f64().unwrap_or(f64::NAN) as f32, v["deg"].as_f64().unwrap_or(f64::NAN) as f32));
                }
            }
            Some("o") => {
                let shown = camera_state.is_some_and(|(c, _)| c != super::CodePath::Hidden as u8);
                if shown && v["cam"].as_u64().unwrap_or(0) == 0 {
                    report.osc.camera_silent_shown_s += 1;
                }
            }
            Some("d") => {
                let worst = v["mr"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).fold(f64::NAN, f64::max)).unwrap_or(f64::NAN) as f32;
                let measured = worst.is_finite() && v["nm"].as_u64().unwrap_or(0) >= 4;
                if measured {
                    let index = v["fi"].as_u64().filter(|i| *i > 0).map(|i| i as u32);
                    if let Some(band) = band_at(t, index) {
                        report.regimes.entry(band).or_default().diff_mrad.push(worst);
                    }
                }
                if measured {
                    if let Some(s) = shown_at.take() {
                        if worst <= PASS_MRAD {
                            report.shown_to_on_panel_ms.push(((t - s) * 1000.0) as f32);
                        } else {
                            shown_at = Some(s);
                        }
                    }
                }
                if let Some(seg) = seg {
                    let m = report.motions.entry(seg).or_default();
                    if measured {
                        m.diff_mrad.push(worst);
                    } else {
                        m.diff_lost += 1;
                        match v["why"].as_u64() {
                            Some(1) => m.diff_lost_covered += 1,
                            Some(2) => m.diff_lost_unplaced += 1,
                            _ => {}
                        }
                    }
                    // A run above the line, within one motion.
                    if measured && worst > PASS_MRAD && run_segment == Some(seg) {
                        let r = run.get_or_insert((t, t, 0));
                        r.1 = t;
                        r.2 += 1;
                    } else if measured && worst > PASS_MRAD {
                        run = Some((t, t, 1));
                        run_segment = Some(seg);
                    } else if measured {
                        run = None;
                    }
                    if let Some((a, b, n)) = run.filter(|_| run_segment == Some(seg)) {
                        let ms = ((b - a) * 1000.0) as f32;
                        if n > m.stretch_looks || ms > m.stretch_ms {
                            (m.stretch_ms, m.stretch_looks) = (m.stretch_ms.max(ms), m.stretch_looks.max(n));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Each motion's span and its turn rates.
    for (i, (start, m, f)) in steps.iter().enumerate() {
        let end = steps.get(i + 1).map_or(last_t, |s| s.0);
        let score = report.motions.entry((*m, *f)).or_default();
        score.seconds += (end - start) as f32;
        let mut t = *start;
        while t < end {
            let (h, w) = rates_at(t);
            if h.is_finite() {
                score.head_deg_s.push(h);
            }
            if w.is_finite() {
                score.hand_deg_s.push(w);
            }
            t += 0.05;
        }
    }
    report
}

/// The driver code's name, for the report (the file holds the code only).
pub fn driver_name(code: u8) -> &'static str {
    ["other", "SteamVR tracking", "Oculus Link / Air Link", "Virtual Desktop", "Steam Link", "ALVR", "Windows Mixed Reality", "Pico streaming", "null or test driver"].get(code as usize).copied().unwrap_or("other") // i18n: not shown (a developer's report)
}

/// The headset code's name, for the report.
pub fn model_name(code: u8) -> &'static str {
    match code {
        1 => "Quest", // i18n: not shown (a developer's report)
        2 => "Quest 2", // i18n: not shown (a developer's report)
        3 => "Quest 3", // i18n: not shown (a developer's report)
        4 => "Quest 3S", // i18n: not shown (a developer's report)
        5 => "Quest Pro", // i18n: not shown (a developer's report)
        10 => "Index", // i18n: not shown (a developer's report)
        11 => "Vive", // i18n: not shown (a developer's report)
        12 => "Pico", // i18n: not shown (a developer's report)
        13 => "Bigscreen Beyond", // i18n: not shown (a developer's report)
        14 => "Windows Mixed Reality", // i18n: not shown (a developer's report)
        _ => "other",
    }
}

fn pair(v: Option<(f32, f32)>, unit: &str) -> String {
    v.map_or("none".into(), |(a, b)| format!("{a:.1} / {b:.1} {unit}")) // i18n: not shown (a developer's report)
}

fn pct(v: &[f32], p: f32) -> Option<f32> {
    let mut c = v.to_vec();
    percentile(&mut c, p)
}

impl Report {
    /// The report as markdown, for a person.
    pub fn markdown(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "## Recording\n"); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- {:.1} s, {} frames, {} records, {} dropped, {:.1} MB ({:.2} MB a minute), writer CPU {:.0} ms", self.seconds, self.frames, self.records, self.dropped, self.bytes as f32 / 1e6, self.bytes as f32 / 1e6 / (self.seconds / 60.0).max(1e-3), self.writer_cpu_ms); // i18n: not shown (a developer's report)
        if let Some(c) = self.chain {
            let _ = writeln!(o, "- chain: driver {} ({}), headset {} ({}), SteamVR motion smoothing {}, resolution scale {:.2}, vsync to photons {:.1} ms", c.driver, driver_name(c.driver), c.model, model_name(c.model), match c.smoothing { 1 => "on", 0 => "off", _ => "not said" }, c.resolution_scale, c.vsync_to_photons_ms); // i18n: not shown (a developer's report)
        }
        let _ = writeln!(o, "- display {:?} Hz, VRChat {:?} fps counted ({:?} by presents), presents per compositor frame {:?}, frames seen {:?} s after their time", self.display_hz.map(|x| (x * 10.0).round() / 10.0), self.vrchat_fps.map(|x| (x * 10.0).round() / 10.0), self.vrchat_fps_by_presents.map(|x| (x * 10.0).round() / 10.0), self.presents, self.seen_delay_s); // i18n: not shown (a developer's report)
        let f1 = |x: Option<f32>| x.map_or("-".into(), |v| format!("{v:.1}"));
        let _ = writeln!(o, "- VRChat frame time p5/p50/p95 {} / {} / {} ms; SteamVR reprojected {} frames asynchronously, {} by motion smoothing, {} for the CPU, {} for the GPU", f1(pct(&self.frame_ms, 0.05)), f1(pct(&self.frame_ms, 0.5)), f1(pct(&self.frame_ms, 0.95)), self.reprojected[0], self.reprojected[1], self.reprojected[2], self.reprojected[3]); // i18n: not shown (a developer's report)
        let s = &self.osc;
        let per = |n: u32| if s.seconds > 0 { n as f32 / s.seconds as f32 } else { 0.0 };
        let _ = writeln!(o, "- VRChat's OSC over {} s: camera pose {:.1}/s ({} s silent while the tools showed), wrists {:.1}/s and {:.1}/s, player moving {:.1}/s, receiving {} s, heard lately {} s, {} addresses", s.seconds, per(s.camera_pose), s.camera_silent_shown_s, per(s.wrists[0]), per(s.wrists[1]), per(s.world_moved), s.receiving_s, s.heard_lately_s, s.addresses); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "\n| VRChat frame time | VRChat frames | share | presents | hmd twin p95 mrad | hand prediction p95 mm | fresh vs held p50/p95 mm | diff looks | diff p95 mrad |"); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "|---|---|---|---|---|---|---|---|---|");
        let total: u32 = self.regimes.values().map(|r| r.frames).sum::<u32>().max(1);
        for (band, r) in &self.regimes {
            let f = |x: Option<f32>| x.map_or("-".into(), |v| format!("{v:.2}"));
            let _ = writeln!(o, "| {} (p50 {}) | {} | {:.0}% | {:?} | {} | {} | {} / {} | {} | {} |", BANDS_MS[*band as usize].2, f1(pct(&r.frame_ms, 0.5)), r.frames, 100.0 * r.frames as f32 / total as f32, r.presents, f(pct(&r.twin_mrad, 0.95)), f(pct(&r.hand_prediction_mm, 0.95)), f(pct(&r.fresh_vs_held_mm, 0.5)), f(pct(&r.fresh_vs_held_mm, 0.95)), r.diff_mrad.len(), f(pct(&r.diff_mrad, 0.95)));
        }
        let _ = writeln!(o);
        let _ = writeln!(o, "- hmd_pose rebuilt from SteamVR's history at VRChat's WaitGetPoses + {:?} ms: residual p50/p95 {} and {} over {} frames", self.twin_horizon_ms, pair(self.twin_mrad, "mrad"), pair(self.twin_mm, "mm"), self.twin_frames); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- a prediction to that horizon misses, p50/p95: head {}, right hand {} (at a {:.0} cm lever)", pair(self.head_prediction_mrad, "mrad"), pair(self.hand_prediction_mm, "mm"), LEVER_M * 100.0); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- camera: open to tools shown {:?} ms; take to carry {:?} ms; shown to on the panel (first look <= {PASS_MRAD} mrad) {:?} ms\n", self.open_to_shown_ms, self.take_to_carry_ms, self.shown_to_on_panel_ms); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "| motion | speed | s | looks | lost (under our card, not placed) | p50 mrad | p95 mrad | max | stretch > {PASS_MRAD} | head deg/s p95 | hand deg/s p95 | fresh vs held p50/p95 mm | sightings p95 mm | paths (element,path):n | refusals (corrector,reason):n |"); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        for ((m, fast), s) in &self.motions {
            let name = Motion::from_index(*m).map_or("?", |m| m.key());
            let f = |x: Option<f32>| x.map_or("-".into(), |v| format!("{v:.2}"));
            let sight: Vec<f32> = s.sightings.iter().map(|x| x.1).filter(|x| x.is_finite()).collect();
            let _ = writeln!(
                o,
                "| {name} | {} | {:.1} | {} | {} ({}, {}) | {} | {} | {} | {:.0} ms ({} looks) | {} | {} | {} / {} | {} | {:?} | {:?} |", // i18n: not shown (a developer's report)
                if *fast { "fast" } else { "slow" },
                s.seconds,
                s.diff_mrad.len(),
                s.diff_lost,
                s.diff_lost_covered,
                s.diff_lost_unplaced,
                f(pct(&s.diff_mrad, 0.5)),
                f(pct(&s.diff_mrad, 0.95)),
                f(s.diff_mrad.iter().copied().reduce(f32::max)),
                s.stretch_ms,
                s.stretch_looks,
                f(pct(&s.head_deg_s, 0.95)),
                f(pct(&s.hand_deg_s, 0.95)),
                f(pct(&s.fresh_vs_held_mm, 0.5)),
                f(pct(&s.fresh_vs_held_mm, 0.95)),
                f(pct(&sight, 0.95)),
                s.paths,
                s.refusals,
            );
        }
        o
    }
}

// ---- the baseline from logs (no recording) -------------------------------------------------------------------------------------------

/// What the owner's existing logs say, scored as far as they allow.
#[derive(Clone, Debug, Default)]
pub struct Baseline {
    /// The keeper's corrections: how far the tools were off when put back (mm, degrees).
    pub keeper_puts: Vec<(f32, f32)>,
    pub looks_kept: u32,
    pub looks_refused: BTreeMap<String, u32>,
    /// The keeper's summaries: head turning (deg/s) and the share of measures refused for the head's move.
    pub keeper_head: Vec<(f32, u32, u32)>,
    pub tools_shown_ms: Vec<f32>,
    pub carry_timeouts: u32,
    pub resyncs: u32,
    pub horizons_ms: Vec<f32>,
    /// The hand player's sightings against the shown screen: (cm, deg, moving).
    pub player: Vec<(f32, f32, bool)>,
    pub translate_corrections: Vec<(f32, f32)>,
    pub presents: BTreeMap<u32, u32>,
    pub frame_interval_ms: Vec<f32>,
}

fn number_after(s: &str, key: &str) -> Option<f32> {
    let rest = &s[s.find(key)? + key.len()..];
    let rest = rest.trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The baseline from the camera's and hand player's log (`vr-test.log`, its `.old`), the translation log and a frame-timing CSV.
pub fn baseline(vr_test: &str, translate: &str, fps_csv: &str) -> Baseline {
    let mut b = Baseline::default();
    for line in vr_test.lines() {
        if let Some(i) = line.find("keeper: put back on VRChat's panel by Marks, ") { // i18n: not shown (a developer's report)
            let s = &line[i + 44..];
            if let (Some(mm), Some(deg)) = (number_after(s, ""), number_after(s, "mm and")) { // i18n: not shown (a developer's report)
                b.keeper_puts.push((mm, deg));
            }
        } else if line.contains("camera reposition: look ") { // i18n: not shown (a developer's report)
            // What a look concluded is after "markers N / N: ".
            if let Some(i) = line.find("markers ").and_then(|i| line[i..].find(": ").map(|j| i + j + 2)) { // i18n: not shown (a developer's report)
                let tail = &line[i..];
                if tail.starts_with("Marks at") || tail.starts_with("N4N0's corner marks fit") { // i18n: not shown (a developer's report)
                    b.looks_kept += 1;
                } else {
                    let key: String = tail.chars().take(48).collect();
                    let key = key.split(|c: char| c.is_ascii_digit()).next().unwrap_or("").trim().to_string();
                    *b.looks_refused.entry(key).or_default() += 1;
                }
            }
        } else if line.contains("camera keeper: ") && line.contains("measures kept") { // i18n: not shown (a developer's report)
            let s = &line[line.find("camera keeper: ").unwrap_or(0) + 15..]; // i18n: not shown (a developer's report)
            let kept = number_after(s, "").unwrap_or(0.0) as u32;
            let not = number_after(s, "kept,").unwrap_or(0.0) as u32; // i18n: not shown (a developer's report)
            if let Some(turning) = number_after(s, "head turning Some(") { // i18n: not shown (a developer's report)
                b.keeper_head.push((turning, kept, not));
            }
        } else if line.contains("the tools show ") { // i18n: not shown (a developer's report)
            if let Some(ms) = number_after(line, "the tools show ") { // i18n: not shown (a developer's report)
                b.tools_shown_ms.push(ms);
            }
        } else if line.contains("unconfirmed carry timed out") { // i18n: not shown (a developer's report)
            b.carry_timeouts += 1;
        } else if line.contains("camera resync:") { // i18n: not shown (a developer's report)
            b.resyncs += 1;
        } else if line.contains("hand player: seen ") { // i18n: not shown (a developer's report)
            if let (Some(cm), Some(deg)) = (number_after(line, "hand player: seen "), number_after(line, "cm")) { // i18n: not shown (a developer's report)
                b.player.push((cm, deg, line.contains(", moving)"))); // i18n: not shown (a developer's report)
            }
        }
        if line.contains("camera reckon: Happened") { // i18n: not shown (a developer's report)
            if let Some(ms) = number_after(line, "predicted ") { // i18n: not shown (a developer's report)
                b.horizons_ms.push(ms);
            }
        }
    }
    for line in translate.lines() {
        if let Some(i) = line.find("world following: ") { // i18n: not shown (a developer's report)
            let s = &line[i..];
            if let (Some(deg), Some(mm)) = (number_after(s, "correction "), number_after(s, "deg")) { // i18n: not shown (a developer's report)
                b.translate_corrections.push((mm, deg));
            }
        }
    }
    for line in fps_csv.lines().skip(1) {
        let f: Vec<&str> = line.split(',').collect();
        if let (Some(p), Some(i)) = (f.get(3).and_then(|x| x.parse::<u32>().ok()), f.get(5).and_then(|x| x.parse::<f32>().ok())) {
            *b.presents.entry(p).or_default() += 1;
            b.frame_interval_ms.push(i);
        }
    }
    b
}

impl Baseline {
    pub fn markdown(&self) -> String {
        let mut o = String::new();
        let p = |v: Vec<f32>, q: f32| pct(&v, q).map_or("-".into(), |x| format!("{x:.1}"));
        let mm: Vec<f32> = self.keeper_puts.iter().map(|x| x.0).collect();
        let deg: Vec<f32> = self.keeper_puts.iter().map(|x| x.1).collect();
        let _ = writeln!(o, "- keeper corrections (tools off when put back): {} puts, mm p50 {} p95 {} max {}, deg p50 {} p95 {}", self.keeper_puts.len(), p(mm.clone(), 0.5), p(mm.clone(), 0.95), p(mm, 1.0), p(deg.clone(), 0.5), p(deg, 0.95)); // i18n: not shown (a developer's report)
        let refused: u32 = self.looks_refused.values().sum();
        let _ = writeln!(o, "- camera looks: {} measured, {} refused: {:?}", self.looks_kept, refused, self.looks_refused); // i18n: not shown (a developer's report)
        let turning: Vec<String> = self.keeper_head.iter().map(|(h, k, n)| format!("{h:.0}°/s {k} kept {n} not")).collect(); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- keeper while the head turned: {}", turning.join("; ")); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- tools shown after the opening: {:?} ms; unconfirmed carries timed out: {}; OSC resyncs: {}", self.tools_shown_ms, self.carry_timeouts, self.resyncs); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- prediction horizon at camera events: p5 {} p50 {} p95 {} ms", p(self.horizons_ms.clone(), 0.05), p(self.horizons_ms.clone(), 0.5), p(self.horizons_ms.clone(), 0.95)); // i18n: not shown (a developer's report)
        for moving in [false, true] {
            let cm: Vec<f32> = self.player.iter().filter(|x| x.2 == moving).map(|x| x.0).collect();
            let dg: Vec<f32> = self.player.iter().filter(|x| x.2 == moving).map(|x| x.1).collect();
            let _ = writeln!(o, "- hand player seen vs shown ({}): {} sightings, cm p50 {} p95 {}, deg p50 {} p95 {}", if moving { "moving" } else { "steady" }, cm.len(), p(cm.clone(), 0.5), p(cm, 0.95), p(dg.clone(), 0.5), p(dg, 0.95)); // i18n: not shown (a developer's report)
        }
        let tm: Vec<f32> = self.translate_corrections.iter().map(|x| x.0).collect();
        let td: Vec<f32> = self.translate_corrections.iter().map(|x| x.1).collect();
        let _ = writeln!(o, "- translations' world corrections: {}, mm p50 {} p95 {}, deg p50 {} p95 {}", tm.len(), p(tm.clone(), 0.5), p(tm, 0.95), p(td.clone(), 0.5), p(td, 0.95)); // i18n: not shown (a developer's report)
        let _ = writeln!(o, "- frames: presents {:?}, VRChat frame interval p50 {} p95 {} ms", self.presents, p(self.frame_interval_ms.clone(), 0.5), p(self.frame_interval_ms.clone(), 0.95)); // i18n: not shown (a developer's report)
        o
    }
}

#[cfg(test)]
mod tests {
    use super::super::motions::{self, Motion};
    use super::super::{diff::Offsets, line, Device, Element, Frame, Rec, Sample};
    use super::*;

    /// A synthetic recording of a motion on a display at `hz`: VRChat's frames last `frame_ms(t, n)` (each shown on as many vsyncs as
    /// that rounds to, as SteamVR says in `presents`), each dated by its WaitGetPoses 1 ms after its first vsync and drawn with the
    /// head predicted `horizon` ahead (exactly, as a perfect predictor would); SteamVR's samples of the true poses with true speeds;
    /// and a differential look every 14 vsyncs whose error is a known lag: our part drawn `lag` behind the panel, seen from the head.
    fn synthetic_with(motion: Motion, fast: bool, lag: f32, horizon: f32, hz: f32, frame_ms: &dyn Fn(f32, u32) -> f32) -> (String, f32) {
        let mut out = String::new();
        let mut text = |r: &Rec| {
            line(r, &mut out);
            out.push('\n');
        };
        let t0 = 100.0f64;
        text(&Rec::Step { t: (t0 * 1e9) as u64, motion: motion as u8, fast });
        let dev = |d: &Device| Some(*d);
        let period = 1.0 / hz;
        let vsyncs = (8.0 / period) as usize;
        let mut expected = Vec::new();
        let (mut i, mut n) = (0usize, 0u32);
        while i < vsyncs {
            let start = i as f32 * period;
            let ms = frame_ms(start, n);
            let k = ((ms / 1000.0 / period).round() as usize).max(1);
            let wgp_at = start + 0.001;
            let ahead = motions::at(motion, fast, wgp_at + horizon);
            let hmd = Device { p: ahead.head.p, q: ahead.head.q, ..Default::default() };
            for j in i..(i + k).min(vsyncs) {
                let local = j as f32 * period;
                let st = t0 + local as f64;
                // Seen 2 ms after the frame's time: a sample `offset` from then is the pose at the frame's time + 2 ms + offset.
                let s = |offset: f32| {
                    let x = motions::at(motion, fast, (local + 0.002 + offset).max(0.0));
                    Sample { offset_s: offset, devices: [dev(&x.head), dev(&x.hands[0]), dev(&x.hands[1])] }
                };
                let f = Frame { t: ((st + 0.002) * 1e9) as u64, index: j as u32 + 1, system_time_s: st, wait_get_poses_ms: (wgp_at - local) * 1000.0, presents: k as u32, client_interval_ms: ms, hmd: Some(hmd), horizon_s: horizon, display_hz: hz, predicted: s(horizon), samples: [s(-0.002), s(-0.0159), s(-0.0298)], ..Default::default() };
                text(&Rec::Frame(Box::new(f)));
                if j % 14 == 0 && j > 0 {
                    // The known error: the panel's centre now against where it was `lag` ago, as an angle at the head.
                    let now = motions::at(motion, fast, local);
                    let then = motions::at(motion, fast, (local - lag).max(0.0));
                    let eye = now.head.p;
                    let a: [f32; 3] = std::array::from_fn(|c| now.panel.p[c] - eye[c]);
                    let b: [f32; 3] = std::array::from_fn(|c| then.panel.p[c] - eye[c]);
                    let mrad = super::super::diff::angle_mrad(a, b);
                    expected.push(mrad);
                    let measured = Offsets { frame_index: j as u32 + 1, marks: 5, ours: 4, mrad: [Some(mrad); 4], px: [Some([0.0; 2]); 4], depth_m: 0.5, ..Default::default() };
                    text(&Rec::Diff { t: ((st + 0.003) * 1e9) as u64, element: Element::CameraTools, measured });
                }
            }
            i += k;
            n += 1;
        }
        let p95 = pct(&expected, 0.95).unwrap();
        (out, p95)
    }

    /// The owner's usual case: VRChat at 36 fps on a 72 Hz display, every frame shown twice.
    fn synthetic(motion: Motion, fast: bool, lag: f32, horizon: f32) -> (String, f32) {
        synthetic_with(motion, fast, lag, horizon, 72.0, &|_, _| 1000.0 / 36.0)
    }

    /// The scorer finds a known error's 95th percentile on a turning stream, and the horizon VRChat's head was drawn with.
    #[test]
    fn the_scorer_finds_a_known_error_on_rotating_streams() {
        for (motion, fast) in [(Motion::WristRoll, true), (Motion::WristRoll, false), (Motion::HeadOrbit, true), (Motion::Both, true), (Motion::Sideways, false)] {
            let (text, p95) = synthetic(motion, fast, 0.028, 0.030);
            let r = score(&text);
            let m = &r.motions[&(motion as u8, fast)];
            let got = pct(&m.diff_mrad, 0.95).unwrap();
            assert!((got - p95).abs() < 1e-3, "{motion:?} {fast}: {got} vs {p95}");
            // The panel holds still in the room during the head's orbit: our parts drawn late are still on it.
            assert!(p95 > 0.0 || motion == Motion::HeadOrbit, "{motion:?} moves the panel");
            if matches!(motion, Motion::HeadOrbit | Motion::Both) {
                let horizon = r.twin_horizon_ms.unwrap();
                assert!((horizon - 30.0).abs() <= 2.0, "{motion:?}: the head's horizon {horizon}");
                // VRChat's head here is the true head at the horizon: what is left is the extrapolation's own miss (the two figures differ
                // only by the path's interpolation between samples and the horizon's 1 ms grid).
                let (twin, head) = (r.twin_mrad.unwrap().1, r.head_prediction_mrad.unwrap().1);
                assert!((twin - head).abs() < 0.25 * head + 0.5, "{motion:?}: twin {twin} against the head's own miss {head}");
            }
            assert_eq!(r.presents.get(&2), Some(&r.frames));
            assert!((r.vrchat_fps.unwrap() - 36.0).abs() < 0.5, "{:?}", r.vrchat_fps);
        }
        // A fast wrist roll at a one-VRChat-frame lag is well over the pass line; a slow slide is not.
        let (fast_roll, _) = synthetic(Motion::WristRoll, true, 0.028, 0.03);
        let (slow_slide, _) = synthetic(Motion::Sideways, false, 0.028, 0.03);
        assert!(pct(&score(&fast_roll).motions[&(Motion::WristRoll as u8, true)].diff_mrad, 0.95).unwrap() > PASS_MRAD);
        assert!(pct(&score(&slow_slide).motions[&(Motion::Sideways as u8, false)].diff_mrad, 0.95).unwrap() < 20.0);
    }

    /// VRChat at 11 to 58 ms a frame, changing within the motion and jittering, on 72 and 90 Hz displays: each band is found, its
    /// presents are its frame time over the vsync, the held frame's miss grows with the frame time, and VRChat's rate is counted from
    /// its frames (not from each compositor frame).
    #[test]
    fn the_regimes_are_told_apart_at_every_frame_time() {
        for hz in [72.0f32, 90.0] {
            let (text, _) = synthetic_with(Motion::WristRoll, true, 0.0, 0.03, hz, &|t, n| motions::vrchat_frame_ms(t, n, 0));
            let r = score(&text);
            for band in 0..5u8 {
                assert!(r.regimes.get(&band).is_some_and(|g| g.frames > 5), "{hz} Hz: band {band} missing: {:?}", r.regimes.keys().collect::<Vec<_>>());
            }
            let held = |band: u8| pct(&r.regimes[&band].fresh_vs_held_mm, 0.95).unwrap_or(0.0);
            assert!(held(2) > 0.0 && held(3) > held(2) && held(4) > held(3), "{hz} Hz: {} {} {}", held(2), held(3), held(4));
            for (band, g) in &r.regimes {
                let mean_ms = g.frame_ms.iter().sum::<f32>() / g.frame_ms.len() as f32;
                let presents = g.vsyncs as f32 / g.frames as f32;
                assert!((presents - (mean_ms / 1000.0 * hz).max(1.0)).abs() < 0.6, "{hz} Hz band {band}: {presents} presents for {mean_ms} ms");
            }
            // VRChat's own frames over the time: 8 s at the schedule's mean rate (about 40 fps), never the display's rate.
            let fps = r.vrchat_fps.unwrap();
            assert!(fps > 25.0 && fps < 60.0, "{hz} Hz: {fps} fps");
            assert!(r.markdown().contains("~58 ms+"));
        }
    }

    /// The fresh-against-held figure grows with the hand's turn rate.
    #[test]
    fn fresh_against_held_grows_with_the_turn() {
        let slow = score(&synthetic(Motion::WristRoll, false, 0.0, 0.03).0);
        let fast = score(&synthetic(Motion::WristRoll, true, 0.0, 0.03).0);
        let a = pct(&slow.motions[&(Motion::WristRoll as u8, false)].fresh_vs_held_mm, 0.95).unwrap_or(0.0);
        let b = pct(&fast.motions[&(Motion::WristRoll as u8, true)].fresh_vs_held_mm, 0.95).unwrap_or(0.0);
        assert!(b > a * 2.0, "{a} {b}");
    }

    /// A stretch above the line is the run of consecutive looks above it, within one motion.
    #[test]
    fn a_stretch_is_the_longest_run_above_the_line() {
        let mut out = String::new();
        let mut text = |r: &Rec| {
            line(r, &mut out);
            out.push('\n');
        };
        text(&Rec::Step { t: 1_000_000_000, motion: 1, fast: false });
        for (k, mrad) in [1.0, 4.0, 5.0, 6.0, 2.0, 4.0].into_iter().enumerate() {
            let measured = Offsets { marks: 5, ours: 4, mrad: [Some(mrad), None, None, None], ..Default::default() };
            text(&Rec::Diff { t: 1_000_000_000 + (k as u64 + 1) * 200_000_000, element: Element::CameraTools, measured });
        }
        let r = score(&out);
        let m = &r.motions[&(1, false)];
        assert_eq!(m.stretch_looks, 3);
        assert!((m.stretch_ms - 400.0).abs() < 1.0, "{}", m.stretch_ms);
    }

    /// A look that lost VRChat's marks under our own card says so, and the report counts it apart from the others lost.
    #[test]
    fn looks_lost_under_our_card_are_counted_apart() {
        let mut out = String::new();
        let mut text = |r: &Rec| {
            line(r, &mut out);
            out.push('\n');
        };
        text(&Rec::Step { t: 1_000_000_000, motion: 2, fast: true });
        use crate::calcheck::diff::Why;
        for (k, (marks, covered, why)) in [(0u8, 5u8, Why::UnderOurCard), (2, 3, Why::UnderOurCard), (0, 0, Why::NotPlaced), (1, 0, Why::Clear), (5, 0, Why::Clear)].into_iter().enumerate() {
            let measured = Offsets { marks, ours: 4, covered, why, mrad: [Some(1.0), None, None, None], ..Default::default() };
            text(&Rec::Diff { t: 1_000_000_000 + (k as u64 + 1) * 200_000_000, element: Element::CameraTools, measured });
        }
        assert!(out.contains("\"cv\":5,\"why\":1"), "{out}");
        let r = score(&out);
        let m = &r.motions[&(2, true)];
        assert_eq!((m.diff_lost, m.diff_lost_covered, m.diff_lost_unplaced, m.diff_mrad.len()), (4, 2, 1, 1));
    }

    #[test]
    fn the_baseline_reads_the_logs_lines() {
        let vr = "2026-12-17T02:00:27Z camera keeper: put back on VRChat's panel by Marks, 4.2 mm and 1.50° off (2 puts)\n\
2026-12-17T02:00:27Z camera reckon: the tools show 1205 ms after the opening, no reading of the marks yet: at the fit's place\n\
2026-12-17T02:00:27Z hand player: seen 10.9 cm 5.5 deg from the video (room, moving)\n\
2026-12-17T02:00:27Z camera reckon: Happened { taken: Some(0) }, predicted 32.0 ms\n\
2026-12-17T02:00:27Z camera reposition: look 3 (kept), 10x10 px, read 4 ms, found 2 ms, solved 0 ms; eye by Frame (x); marks 5 / 5, markers 0 / 4: Marks at [1, 2, 3] stereo, rms 0.4\n\
2026-12-17T02:00:27Z camera reposition: look 4 (kept), 10x10 px, read 4 ms, found 2 ms, solved 0 ms; eye by Frame (x); marks 2 / 5, markers 0 / 4: fewer than three of N4N0's marks\n";
        let b = baseline(vr, "", "kind,index,time_s,presents,flags,interval_ms\nS,1,0.1,2,300,5.5\n");
        assert_eq!(b.keeper_puts, vec![(4.2, 1.5)]);
        assert_eq!(b.tools_shown_ms, vec![1205.0]);
        assert_eq!(b.player, vec![(10.9, 5.5, true)]);
        assert_eq!(b.horizons_ms, vec![32.0]);
        assert_eq!(b.looks_kept, 1);
        assert_eq!(b.looks_refused.values().sum::<u32>(), 1);
        assert_eq!(b.presents.get(&2), Some(&1));
    }

    /// Scores a real recording: `CALCHECK_FILE=<path>`.
    #[test]
    #[ignore]
    fn score_file() {
        let path = std::env::var("CALCHECK_FILE").expect("CALCHECK_FILE");
        let text = std::fs::read_to_string(&path).expect("read");
        println!("{}", score(&text).markdown());
    }

    /// The baseline from a logs folder: `CALCHECK_LOGS=<folder>` holding `vr-test.log`/`.old.log`, `translate.log`, `fps-frames-*.csv`
    /// (the evidence folder's `logs_` names are read too).
    #[test]
    #[ignore]
    fn baseline_from_logs() {
        let dir = std::path::PathBuf::from(std::env::var("CALCHECK_LOGS").expect("CALCHECK_LOGS"));
        let read = |names: &[&str]| names.iter().filter_map(|n| std::fs::read_to_string(dir.join(n)).ok()).collect::<Vec<_>>().join("\n");
        let vr = read(&["vr-test.old.log", "vr-test.log", "logs_vr-test.old.log", "logs_vr-test.log"]);
        let translate = read(&["translate.old.log", "translate.log"]);
        let csv = std::fs::read_dir(&dir).map(|r| r.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("fps-frames-")).filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        println!("{}", baseline(&vr, &translate, &csv).markdown());
    }
}
