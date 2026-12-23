//! A simulated sighting sequence after an avatar's or a world's change (batch 1230), without VRChat: the real anchor
//! ([`super::super::hand_anchor::Anchor`]) and [`super::Settle`] turn at 90 Hz while the eye's sightings of the screen on
//! the right hand come in as the logs show them.
//!
//! The eye's first sighting after its search comes after one of [`SEARCH_MS`] (main's logs: from the first picture ready
//! to the screen placed, when its place had to be searched), then one every 59 ms (17 a second, the logs' window reads),
//! each 60 to 90 ms old, its position off by 1.5 mm (one standard deviation, per axis). Times count from when the hand
//! status says which hand holds the screen: what VRChat takes to load the avatar and say so comes before, in both.

use super::super::hand_anchor::Anchor;
use super::super::hand_screen::Rest;
use super::Settle;
use crate::hand_player::screen_watch::apart;
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

/// Main's waits for the screen's place after its picture was ready, when the place was searched (ms; logs of the
/// sandbox's and the owner's test apps, 2026-12-14 to 12-17, each once).
pub(super) const SEARCH_MS: [u64; 27] = [56, 643, 682, 772, 782, 877, 989, 1007, 1099, 1755, 1936, 2254, 2323, 2327, 2363, 2365,
    2368, 2442, 2485, 2662, 2756, 2914, 3403, 3559, 3561, 3656, 29011];
const TURN: Duration = Duration::from_micros(11_111);
const RUN: Duration = Duration::from_secs(8);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn normal(&mut self) -> f32 {
        let (a, b) = (self.next().max(1e-6), self.next());
        (-2. * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

fn place(x: f32, y: f32, z: f32) -> Matrix34 {
    let mut m = Matrix34::IDENTITY;
    m.m[0][3] = x;
    m.m[1][3] = y;
    m.m[2][3] = z;
    m
}

/// The controller, still, where a hand is held in front of the chest.
fn hand() -> Matrix34 {
    place(0.2, 1.1, -0.35)
}

/// What one run shows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Run {
    /// From the hand status to the screen shown (opaque past a half).
    pub shown_ms: Option<u64>,
    /// From the hand status to the screen shown within 1 cm of its true place, and staying there.
    pub right_ms: Option<u64>,
    /// The largest move of the screen from one picture to the next, where both show it (mm).
    pub step_mm: f32,
    /// How far from its true place it ends (mm).
    pub end_mm: f32,
}

/// One run: `kept` the place kept for this avatar's hand (none: main, or a first time on this avatar), the true place
/// `off` metres from it along the hand, the search taking `search`.
pub(super) fn run(kept: Option<Matrix34>, off: f32, search: Duration, seed: u64) -> Run {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let base = kept.unwrap_or(place(0.0, 0.08, -0.05));
    let mut truth = base;
    truth.m[0][3] += off;
    let t0 = Instant::now();
    let mut anchor = Anchor::default();
    let mut settle = Settle::default();
    let hands = [None, Some(hand())];
    let mut next_sighting = t0 + search;
    let mut last: Option<(Matrix34, f32)> = None;
    let mut out = Run { shown_ms: None, right_ms: None, step_mm: 0., end_mm: f32::NAN };
    let mut t = t0;
    while t < t0 + RUN {
        let ms = (t - t0).as_millis() as u64;
        anchor.update(t, Some(1), false, 2, hands, last.map(|(p, _)| p));
        let draw = [None, Some(anchor.draw_hand(t, hand()))];
        anchor.environment(t, Some(1.6), 0, false);
        if let (Some(local), true) = (kept, anchor.rest.is_none()) {
            anchor.seed(t, Rest::Hand(1, local));
            settle.seeded();
        }
        let mut agree = false;
        if t >= next_sighting {
            let age = Duration::from_millis(60 + (rng.next() * 30.) as u64);
            let mut seen = truth;
            for row in 0..3 { seen.m[row][3] += 0.0015 * rng.normal(); }
            let seen = Rest::Hand(1, seen);
            let counted = anchor.seen_at();
            let before = anchor.placement();
            anchor.correct_from(t, t - age.min(t - t0), seen, true, false, false);
            anchor.insist(t, t - age.min(t - t0), seen, Default::default());
            if let Some((before, after)) = before.zip(anchor.placement()) {
                settle.corrected(&before, &after);
            }
            agree = anchor.seen_at() != counted && anchor.rest.is_some_and(|r| super::agrees(&r, &seen));
            next_sighting = t + Duration::from_millis(44 + (rng.next() * 30.) as u64);
        }
        let at = settle.draw(t, anchor.placement(), agree);
        let alpha = anchor.opacity(t);
        let drawn = at.and_then(|r| r.pose(draw));
        if let Some(p) = drawn.filter(|_| alpha > 0.5) {
            out.shown_ms.get_or_insert(ms);
            let err = apart(&p, &crate::overlay::floating::space::compose(&hand(), &truth)).0;
            if err <= 0.01 { out.right_ms.get_or_insert(ms); } else { out.right_ms = None; }
            out.end_mm = err * 1000.;
        }
        if let (Some(p), Some((q, a))) = (drawn, last) {
            if alpha > 0.05 && a > 0.05 { out.step_mm = out.step_mm.max(apart(&p, &q).0 * 1000.); }
        }
        last = drawn.map(|p| (p, alpha));
        t += TURN;
    }
    out
}

fn median(mut v: Vec<u64>) -> Option<u64> {
    v.sort_unstable();
    v.get(v.len() / 2).copied()
}

fn p90(mut v: Vec<u64>) -> Option<u64> {
    v.sort_unstable();
    v.get(v.len() * 9 / 10).copied()
}

/// Each search time of the logs, `per` seeds each: the rows of the table.
pub(super) fn table(per: u64) -> String {
    let kept = place(0.01, 0.07, -0.06);
    let cases: [(&str, Option<Matrix34>, f32); 6] = [
        ("main (place searched)", None, 0.),
        ("kept place, right", Some(kept), 0.),
        ("kept place 6 mm off", Some(kept), 0.006),
        ("kept place 2 cm off", Some(kept), 0.02),
        ("kept place 5 cm off", Some(kept), 0.05),
        ("kept place 15 cm off", Some(kept), 0.15),
    ];
    let mut s = String::from("| case | shown ms (median / p90) | within 1 cm ms (median / p90) | largest step in one picture mm (max) | end error mm (median) |\n|---|---|---|---|---|\n");
    for (name, k, off) in cases {
        let mut runs = Vec::new();
        for (i, wait) in SEARCH_MS.iter().enumerate() {
            for seed in 0..per {
                runs.push(run(k, off, Duration::from_millis(*wait), i as u64 * 1000 + seed));
            }
        }
        let shown: Vec<u64> = runs.iter().map(|r| r.shown_ms.unwrap_or(u64::MAX)).collect();
        let right: Vec<u64> = runs.iter().map(|r| r.right_ms.unwrap_or(u64::MAX)).collect();
        let step = runs.iter().map(|r| r.step_mm).fold(0f32, f32::max);
        let mut ends: Vec<u64> = runs.iter().map(|r| (r.end_mm * 10.) as u64).collect();
        ends.sort_unstable();
        let f = |v: Option<u64>| v.filter(|v| *v != u64::MAX).map_or("never".to_string(), |v| v.to_string());
        s += &format!("| {name} | {} / {} | {} / {} | {step:.1} | {:.1} |\n", f(median(shown.clone())), f(p90(shown)), f(median(right.clone())), f(p90(right)), ends[ends.len() / 2] as f32 / 10.);
    }
    s += &format!("\n{} runs a case: each of the logs' {} search times, {per} seeds. A run lasts {} s; \"never\": not within 1 cm by then (the 29 s search).\n", SEARCH_MS.len() as u64 * per, SEARCH_MS.len(), RUN.as_secs());
    s
}

#[test]
fn a_kept_place_shows_at_once_and_a_wrong_one_comes_right_without_a_jump() {
    let kept = place(0.01, 0.07, -0.06);
    for (off, search) in [(0., 2300), (0.006, 2300), (0.02, 700), (0.05, 2300), (0.15, 2300)] {
        for seed in 0..5 {
            let main = run(None, off, Duration::from_millis(search), seed);
            let branch = run(Some(kept), off, Duration::from_millis(search), seed);
            assert_eq!(branch.shown_ms, Some(0), "off {off}: shown at the first turn");
            assert!(main.shown_ms.unwrap() >= search, "main waits for its search");
            // Right once the eye has seen it, as main is: never later than main by more than the glide.
            let (b, m) = (branch.right_ms.unwrap(), main.right_ms.unwrap());
            if off <= 0.006 { assert_eq!(b, 0, "off {off}: right from the start"); }
            assert!(b <= m + 400, "off {off} seed {seed}: right at {b} ms, main at {m}");
            // No jump: a picture moves by a tenth of the way at most.
            assert!(branch.step_mm < 4. + off * 110., "off {off}: a {} mm step", branch.step_mm);
            assert!(branch.end_mm < 6., "off {off}: ends {} mm off", branch.end_mm);
        }
    }
}

#[test]
#[ignore = "bench: BENCH_OUT=<file> cargo test -p orbiters-desktop hand_place_bench -- --ignored"]
fn hand_place_bench() {
    let per = std::env::var("BENCH_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    let table = table(per);
    println!("{table}");
    if let Ok(out) = std::env::var("BENCH_OUT") {
        std::fs::write(out, format!("## The hand player's place after an avatar's or a world's change (simulated sightings)\n\n{table}")).unwrap();
    }
}
