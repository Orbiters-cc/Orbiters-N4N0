//! The one recording of what N4N0 costs, in the service from its start: the last five minutes, a point at a time, read by the
//! window's Live graph, the menus' Footprint page and the statistics' graphics card figures (`crate::usage::perf`). A page that opens
//! finds it full, and one that was left finds no gap.
//!
//! How often a point comes (`controller::n4n0` makes them):
//! - a page shows the figures: every second (every two for the Footprint alone; every three beside a game on a Mac);
//! - nobody looks: at the watchers' look, which happens anyway, so the recording wakes nothing: every three seconds while a window, the
//!   menus or VRChat are there; at rest every nine, and on a Mac every thirty, as they look there ([`LOOK_AT_REST_S`]).
//!
//! A point costs one read of the processes, shared with the watchers' and the self-check's (`super::scan_cached`), and one of Windows'
//! graphics counters. The loops' frame times are those they already send: their seconds while someone looks, else the ten-second summary
//! of the self-check ([`super::Keeper::loop_now`]). What it holds is fixed: [`KEPT`] points of a few hundred bytes.
//!
//! Nothing of it leaves the computer. The statistics take from it only what they sent before (the graphics card's mean over their own
//! sample), under the same consent.

use super::gpu::{Gpu, GpuNow, Mean};
use super::live::{LivePoint, LiveTurns, Loops, SPAN_S, TAIL, TURNS_FRESH};
use super::Raw;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Five minutes at a point a second, both ends counted.
pub const KEPT: usize = SPAN_S as usize + 1;
/// Nobody looks, but a window, the menus or a game are there.
pub const BESIDE: Duration = Duration::from_secs(3);
/// How often the watchers look while nobody does and nothing runs, seconds.
pub const LOOK_AT_REST_S: u64 = if cfg!(target_os = "macos") { 30 } else { 3 };
/// Nobody looks and nothing runs: the first of their looks nine seconds after the last point.
pub const AT_REST: Duration = Duration::from_secs(if LOOK_AT_REST_S > 9 { LOOK_AT_REST_S } else { 9 });
/// Graphics counters that did not open are tried again after this long.
const GPU_AGAIN: Duration = Duration::from_secs(60);

/// The processes and the whole processor at the last look: what a point is counted against.
pub struct Look {
    pub at: Instant,
    pub scan: Arc<Vec<Raw>>,
}

#[derive(Default)]
pub struct Recorder {
    points: VecDeque<LivePoint>,
    seq: u64,
    pub before: Option<Look>,
    pub times: Option<(u64, u64)>,
    /// The last point, and the cadence it was made at.
    made: Option<(Instant, Duration)>,
    loops: Loops,
    gpu: Option<Gpu>,
    gpu_missing: Option<Instant>,
    mean: Mean,
    /// Whether the computer has heavy work to do for others.
    pub load: super::load::Load,
    /// What the points cost since the statistics last asked, and how many they were.
    spent: (Duration, u32),
    /// The same since the start.
    spent_in_all: (Duration, u32),
    /// Someone who shows the graphs misses points: the next publish carries them all.
    whole: bool,
    #[cfg(not(any(windows, target_os = "macos")))]
    pub system: Option<sysinfo::System>,
}

impl Recorder {
    /// Whether a point is due at a cadence of `every`. A turn a little early counts: the next would come late.
    pub fn due(&self, now: Instant, every: Duration) -> bool {
        let early = if every <= Duration::from_secs(1) { Duration::from_millis(150) } else { Duration::from_millis(500) };
        self.made.is_none_or(|(at, _)| now.saturating_duration_since(at) + early >= every)
    }

    /// Whether the last look is too old to count from (the computer slept): the next only takes a look.
    pub fn stale(&self, now: Instant, every: Duration) -> bool {
        let usual = self.made.map_or(every, |(_, was)| was.max(every));
        self.before.as_ref().is_none_or(|b| now.saturating_duration_since(b.at) > 3 * usual)
    }

    /// The graphics card now, since the last point.
    pub fn graphics(&mut self, now: Instant) -> Option<GpuNow> {
        if self.gpu.is_none() && self.gpu_missing.is_none_or(|at| now.saturating_duration_since(at) >= GPU_AGAIN) {
            self.gpu = Gpu::open();
            self.gpu_missing = self.gpu.is_none().then_some(now);
        }
        let read = self.gpu.as_mut().and_then(Gpu::sample)?;
        let since = self.before.as_ref().map_or(1.0, |b| now.saturating_duration_since(b.at).as_secs_f32());
        self.mean.add(&read, since);
        Some(read)
    }

    pub fn gpu_missing(&self) -> bool {
        self.gpu_missing.is_some()
    }

    /// The graphics card's mean since this was last asked, and what one reading of the recording cost: the statistics' sample, which made
    /// one such reading itself before the recorder did.
    pub fn since_last_sample(&mut self) -> (Option<GpuNow>, Duration) {
        let (spent, points) = std::mem::take(&mut self.spent);
        (std::mem::take(&mut self.mean).now(), spent / points.max(1))
    }

    pub fn cost(&mut self, took: Duration) {
        for spent in [&mut self.spent, &mut self.spent_in_all] {
            spent.0 += took;
            spent.1 += 1;
        }
    }

    /// The points made since the start, and what one cost on average.
    pub fn cost_in_all(&self) -> (u32, Duration) {
        (self.spent_in_all.1, self.spent_in_all.0 / self.spent_in_all.1.max(1))
    }

    /// A loop's second came.
    pub fn note(&mut self, at: Instant, turns: LiveTurns) {
        self.loops.note(at, turns);
    }

    /// The frame times of the next point: the overlay's or the desktop panels' last second, else their last summary (`summary`), else
    /// the window's frames since the last point. None: N4N0 drew nothing in it.
    pub fn turns(&mut self, now: Instant, summary: impl FnOnce() -> Option<LiveTurns>) -> Option<LiveTurns> {
        let since = self.made.map_or(Duration::ZERO, |(at, _)| now.saturating_duration_since(at));
        match self.loops.within(now, TURNS_FRESH.max(since)) {
            Some(t) if t.process != "window" => Some(t),
            window => summary().or(window),
        }
    }

    /// Whether a point was made yet: before it, a look was only the one to count the first from.
    pub fn made(&self) -> bool {
        self.made.is_some()
    }

    /// The next point's number.
    pub fn next_seq(&self) -> u64 {
        self.seq + 1
    }

    /// Keeps a point made `at`, at a cadence of `every`. At a slower cadence they reach further back than five minutes: a view leaves those
    /// out by their age, and fewer than [`TAIL`] are only ever the first ones ([`super::live::Series::merge`] goes by that).
    pub fn push(&mut self, at: Instant, every: Duration, point: LivePoint) {
        self.seq = point.seq;
        self.made = Some((at, every));
        if self.points.len() >= KEPT {
            self.points.pop_front();
        }
        self.points.push_back(point);
    }

    /// Someone who shows the graphs misses points.
    pub fn ask_whole(&mut self) {
        self.whole = true;
    }

    /// Whether they wait for them.
    pub fn whole_asked(&self) -> bool {
        self.whole
    }

    /// What a publish carries: the last few points, or all of them when someone asked.
    pub fn handed(&mut self) -> Vec<LivePoint> {
        let from = if std::mem::take(&mut self.whole) { 0 } else { self.points.len().saturating_sub(TAIL) };
        self.points.range(from..).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::live::Series;
    use super::*;

    fn record(r: &mut Recorder, at: Instant, at_ms: u64, every: Duration) {
        let point = LivePoint { seq: r.next_seq(), at_ms, every_ms: every.as_millis() as u32, n4n0_ms: Some(1.0), ..Default::default() };
        r.push(at, every, point);
    }

    /// What Enzo saw: a graph that began where one looked. A page opened after ten minutes has the five minutes whole, one left for a
    /// while and come back to has no hole, though each publish in between carried only the last few points; and what is held stays small.
    #[test]
    fn a_page_opens_on_the_whole_five_minutes_and_comes_back_without_a_hole() {
        let (t0, mut r, mut page) = (Instant::now(), Recorder::default(), Series::default());
        let at = |s: u64| (t0 + Duration::from_secs(s), 1_000_000 + s * 1000);
        for s in 0..600 {
            record(&mut r, at(s).0, at(s).1, Duration::from_secs(1));
        }
        // The first state a page sees may be one another page has published: a few points do not stand for five minutes.
        page.merge(&r.handed());
        assert!(page.lacks() && page.points().is_empty());
        r.ask_whole();
        page.merge(&r.handed());
        assert!(!page.lacks());
        assert_eq!(page.points().len(), KEPT);
        // Left for a minute, then back.
        for s in 600..660 {
            record(&mut r, at(s).0, at(s).1, Duration::from_secs(1));
        }
        page.merge(&r.handed());
        assert!(page.lacks(), "the last points alone would leave a hole");
        r.ask_whole();
        page.merge(&r.handed());
        let seqs: Vec<u64> = page.points().iter().map(|p| p.seq).collect();
        assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1) && seqs.last() == Some(&660), "{seqs:?}");
        assert!(std::mem::size_of::<LivePoint>() * KEPT < 100_000, "{} bytes a point", std::mem::size_of::<LivePoint>());
    }

    /// A window that drew nothing since the last point gives no frame time, whatever it drew before; what it drew since then counts,
    /// also at the slow cadence.
    #[test]
    fn a_window_at_rest_has_no_frame_time() {
        let (t0, mut r) = (Instant::now(), Recorder::default());
        record(&mut r, t0, 1_000_000, AT_REST);
        let frames = || LiveTurns { process: "window".into(), work_ms: 3.0, ..Default::default() };
        r.note(t0 + Duration::from_secs(2), frames());
        let t = t0 + AT_REST;
        assert_eq!(r.turns(t, || None).map(|t| t.work_ms), Some(3.0));
        record(&mut r, t, 1_000_000 + AT_REST.as_millis() as u64, AT_REST);
        assert_eq!(r.turns(t + AT_REST, || None), None);
        // The overlay's ten-second summary stands in while nobody looks.
        assert_eq!(r.turns(t + AT_REST, || Some(LiveTurns { process: "overlay".into(), work_ms: 1.5, ..Default::default() })).map(|t| t.work_ms), Some(1.5));
    }
    /// With the app closed the watchers look rarely, on a Mac every thirty seconds: their looks still make the five minutes (measured
    /// 2026-12-27: each came too late to count from the one before, and four minutes held one point).
    #[test]
    fn a_closed_app_is_recorded_at_the_watchers_own_looks() {
        let (t0, mut r) = (Instant::now(), Recorder::default());
        for s in (0..=300).step_by(LOOK_AT_REST_S as usize) {
            let now = t0 + Duration::from_secs(s);
            if r.due(now, AT_REST) {
                let first = r.stale(now, AT_REST);
                r.before = Some(Look { at: now, scan: Default::default() });
                if !first {
                    record(&mut r, now, 1_000_000 + s * 1000, AT_REST);
                }
            }
        }
        r.ask_whole();
        let points = r.handed();
        assert!(points.len() >= 9, "{} points in five minutes", points.len());
        let apart = points.windows(2).map(|w| w[1].at_ms - w[0].at_ms).max().unwrap_or_default();
        assert!(apart <= 2 * AT_REST.as_millis() as u64, "a hole of {apart} ms");
    }
}
