//! The Live view of the N4N0 page (batch 1208, Enzo: "it would be nice to be able to see the frame time of N4N0, VRChat, and
//! the comparison of the CPU / GPU live usage of the two in live in a graph"): every second, the last five minutes, N4N0's
//! frame time beside VRChat's, and the processor and the graphics card each of them takes.
//!
//! The points are the service's, recorded from its start whether anyone looks or not (`super::recorder`). While a view shows (it asks
//! every second, [`crate::backend::Ctl::watch_live`]):
//! - a point is made every second, and published;
//! - the overlay's loop (or the desktop panels') already times its turns and already reads VRChat's frames from SteamVR's
//!   compositor for its ten-second summary ([`super::TurnMeter`]); it also sends its last second ([`LiveTurns`]), and only
//!   while the view shows ([`crate::parts::footprint::Machine::live`]). The window sends its own for each second it draws in.
//!
//! The service publishes only its last [`TAIL`] points, and all five minutes when a view that opened says it misses some
//! ([`Series::lacks`]); the view keeps them ([`Series`]), merging by number, so that a state it skipped loses nothing.

use orbiters_booster::frames::{summarize, Frame};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How often a point is made while the view shows.
pub const EVERY: Duration = Duration::from_secs(1);
/// What the window keeps: five minutes at a point a second.
pub const SPAN_S: u64 = 300;
/// The points the service publishes: the window merges them by number, so it may miss a few states.
pub const TAIL: usize = 10;
/// A loop's second older than this is from a loop that ended (or stopped sending: the view closed in between).
pub const TURNS_FRESH: Duration = Duration::from_millis(2_500);

/// VRChat's frames over a second, as SteamVR's compositor saw them (VR only): medians, milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveFrames {
    /// Time from one of its frames to the next.
    pub frame_ms: f32,
    /// What its processor and its graphics card took for a frame (the compositor's estimates).
    pub cpu_ms: f32,
    pub gpu_ms: f32,
    /// Distinct frames a second.
    pub fps: f32,
    /// One refresh of the headset, when SteamVR said its rate (no line is drawn from a guess).
    pub budget_ms: Option<f32>,
}

/// A loop's last second (`overlay`: VR; `orbit-desktop`: the panels over VRChat's window).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveTurns {
    pub process: String,
    /// Mean work of a turn (one frame of its own), and the longest, milliseconds; its wait is not counted.
    pub work_ms: f32,
    pub work_max_ms: f32,
    pub turns_per_s: f32,
    /// Overlay sheet presentation metrics over the last second (published for the Resource/Live page):
    /// mean and worst interval between consecutive presented sheet frames (`None` while at rest),
    /// presented frames per second, and mean sheet paint+present work time in ms.
    pub present_ms: Option<f32>,
    pub present_max_ms: Option<f32>,
    pub presents_per_s: f32,
    pub paint_ms: Option<f32>,
    pub vrchat: Option<LiveFrames>,
    /// The rate of what this loop draws on, as the system said it: the headset (`overlay`), or the screen.
    pub refresh_hz: Option<f32>,
}

/// A loop's measure over the current second (inside [`super::TurnMeter`]: the same calls feed both).
#[derive(Debug)]
pub struct LiveMeter {
    since: Instant,
    turns: u32,
    busy: Duration,
    longest: Duration,
    presents: u32,
    last_present: Option<Instant>,
    present_intervals: u32,
    present_interval_sum: Duration,
    present_interval_max: Duration,
    paint_sum: Duration,
    frames: Vec<Frame>,
    refresh_hz: Option<f32>,
    /// Someone looked at the last second's end: this second is measured. Otherwise the loop's calls only return (batch 1208,
    /// verification L2: closed, the view cost a count a turn and a copy of up to 400 of VRChat's frames a second).
    on: bool,
}

impl LiveMeter {
    /// A second at 144 Hz, and some.
    const FRAMES_KEPT: usize = 400;
    /// Gaps longer than this between two presented sheet frames are treated as an idle pause, not a frame interval.
    const PRESENT_GAP_MAX: Duration = Duration::from_millis(250);

    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            turns: 0,
            busy: Duration::ZERO,
            longest: Duration::ZERO,
            presents: 0,
            last_present: None,
            present_intervals: 0,
            present_interval_sum: Duration::ZERO,
            present_interval_max: Duration::ZERO,
            paint_sum: Duration::ZERO,
            frames: Vec::new(),
            refresh_hz: None,
            on: false,
        }
    }

    /// The rate of the screen this loop draws on (the overlay's comes with VRChat's frames, [`Self::frames`]).
    pub fn screen(&mut self, refresh_hz: Option<f32>) {
        self.refresh_hz = display_rate(refresh_hz);
    }

    pub fn turn(&mut self, took: Duration) {
        if !self.on {
            return;
        }
        self.turns += 1;
        self.busy += took;
        self.longest = self.longest.max(took);
    }

    /// Records a presented overlay sheet frame at `at` whose paint+present work took `paint_took`.
    /// No-op when nobody is watching the Live view.
    pub fn presented(&mut self, at: Instant, paint_took: Duration) {
        if !self.on {
            return;
        }
        self.presents += 1;
        self.paint_sum += paint_took;
        if let Some(prev) = self.last_present {
            let dt = at.saturating_duration_since(prev);
            if dt > Duration::ZERO && dt <= Self::PRESENT_GAP_MAX {
                self.present_intervals += 1;
                self.present_interval_sum += dt;
                self.present_interval_max = self.present_interval_max.max(dt);
            }
        }
        self.last_present = Some(at);
    }

    /// VRChat's frames since the last turn, and the headset's rate as last read ([`display_rate`]: none after a failed read).
    pub fn frames(&mut self, fresh: &[Frame], refresh_hz: Option<f32>) {
        self.refresh_hz = display_rate(refresh_hz);
        if !self.on {
            return;
        }
        let room = Self::FRAMES_KEPT.saturating_sub(self.frames.len());
        self.frames.extend(fresh.iter().take(room).copied());
    }

    /// The second that ended, once [`EVERY`] has passed, when someone looks (`wanted`, asked once a second). Whether the next
    /// second is measured goes by the same answer: while nobody looks, a turn costs a test of a flag and nothing is kept.
    pub fn take(&mut self, process: &str, now: Instant, wanted: impl FnOnce() -> bool) -> Option<LiveTurns> {
        let seconds = now.saturating_duration_since(self.since).as_secs_f32();
        if seconds < EVERY.as_secs_f32() {
            return None;
        }
        let on = wanted();
        let out = (on && self.on && self.turns > 0).then(|| {
            // The summary's own pace figures need a rate; the headset's line is drawn only from one SteamVR said.
            let hz = self.refresh_hz.unwrap_or(90.0);
            let vrchat = summarize(&self.frames, hz).map(|s| LiveFrames {
                frame_ms: s.interval.median,
                cpu_ms: s.app_cpu.median,
                gpu_ms: s.app_gpu.median,
                fps: s.real_fps,
                budget_ms: self.refresh_hz.map(orbiters_booster::frames::budget_ms),
            });
            let present_ms = (self.present_intervals > 0).then(|| round2(self.present_interval_sum.as_secs_f32() * 1000.0 / self.present_intervals as f32));
            let present_max_ms = (self.present_intervals > 0).then(|| round2(self.present_interval_max.as_secs_f32() * 1000.0));
            let paint_ms = (self.presents > 0).then(|| round2(self.paint_sum.as_secs_f32() * 1000.0 / self.presents as f32));
            LiveTurns {
                process: process.to_string(),
                work_ms: round2(self.busy.as_secs_f32() * 1000.0 / self.turns as f32),
                work_max_ms: round2(self.longest.as_secs_f32() * 1000.0),
                turns_per_s: round2(self.turns as f32 / seconds),
                present_ms,
                present_max_ms,
                presents_per_s: round2(self.presents as f32 / seconds),
                paint_ms,
                vrchat,
                refresh_hz: self.refresh_hz,
            }
        });
        let hz = self.refresh_hz;
        let last_present = if on { self.last_present } else { None };
        self.frames.clear();
        *self = Self { frames: std::mem::take(&mut self.frames), refresh_hz: hz, last_present, on, ..Self::new(now) };
        out
    }
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// One second of the Live view. Shares are of the whole computer (its processor, its graphics card: Task Manager's way);
/// `None` where it is not measured (no graphics counters, not in VR, the program not running).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePoint {
    /// Its number, one more for each point the service made since it started.
    pub seq: u64,
    /// Milliseconds since 1970.
    pub at_ms: u64,
    /// Processor, percent of the whole: N4N0's processes together, VRChat, the whole computer.
    pub cpu: [Option<f32>; 3],
    /// Graphics card, percent, on the card VRChat renders on (`Machine::gpu_card`): N4N0's processes and VRChat's (each
    /// engine's uses added, then the busiest, as Task Manager's column), and that card's busiest engine.
    pub gpu: [Option<f32>; 3],
    /// Private memory, MB: N4N0's processes together, VRChat, and the whole computer's memory in use.
    #[serde(default)]
    pub mem_mb: [Option<f32>; 3],
    /// N4N0's frame time: the mean work of a turn of the overlay's loop (VR), the desktop panels', or this window's, and its longest.
    pub n4n0_ms: Option<f32>,
    pub n4n0_max_ms: Option<f32>,
    /// Overlay sheet presentation frame times (mean/max interval between presented frames, effective presented FPS,
    /// and mean paint+present work time in ms); `None` when the overlay is at rest.
    pub overlay_present_ms: Option<f32>,
    pub overlay_present_max_ms: Option<f32>,
    pub overlay_fps: Option<f32>,
    pub overlay_paint_ms: Option<f32>,
    /// True when `n4n0_ms` came from the desktop window's own loop rather than the overlay or desktop panels.
    #[serde(default)]
    pub n4n0_window: bool,
    /// VRChat's frames, from SteamVR's compositor (VR only).
    pub vrchat: Option<LiveFrames>,
    /// The loop of `n4n0_ms` is the overlay's (in VR), and the rate of what it draws on: the headset, or the screen.
    pub n4n0_vr: bool,
    pub refresh_hz: Option<f32>,
    /// The card `gpu` is of ([`card_key`] of its `luid_…_phys_0`, 0: none), and whether it is VRChat's: a line of the
    /// graphics card is never joined across two cards (re-check of batch 1208: VRChat starting on the RTX after the window's
    /// Intel card was shown).
    pub card: u32,
    pub card_of_vrchat: bool,
    /// How often points came when this one was made, ms (a second; 3 s beside a game on a Mac or with nobody looking, 30 s at rest there): two points further apart than
    /// [`crate::pages::live_chart::gap_ms`] of it are not joined, and the newest is fresh within it.
    pub every_ms: u32,
}

/// A card's short key: FNV-1a of its `luid_…_phys_0`, never 0 (0 is "no card").
pub fn card_key(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)).max(1)
}

/// A rate SteamVR said (Hz) as kept: a failed or absurd read is no rate, never the last one kept (re-check of batch 1208, L5:
/// after one good read at 72 Hz, a failed one went on drawing the 13.9 ms line).
pub fn display_rate(read: Option<f32>) -> Option<f32> {
    read.filter(|hz| hz.is_finite() && *hz > 1.0)
}

/// What the service has of the loops' last seconds, by process.
#[derive(Debug, Default)]
pub struct Loops(Vec<(Instant, LiveTurns)>);

impl Loops {
    pub fn note(&mut self, at: Instant, turns: LiveTurns) {
        self.0.retain(|(_, t)| t.process != turns.process);
        self.0.push((at, turns));
    }

    /// The freshest loop's second: the overlay's first, then the desktop panels', then the desktop window's.
    #[cfg(test)]
    pub fn now(&mut self, now: Instant) -> Option<LiveTurns> {
        self.within(now, TURNS_FRESH)
    }

    /// The same, of those sent in the last `fresh`.
    pub fn within(&mut self, now: Instant, fresh: Duration) -> Option<LiveTurns> {
        self.0.retain(|(at, _)| now.saturating_duration_since(*at) <= fresh);
        ["overlay", "orbit-desktop", "window"].iter().find_map(|p| self.0.iter().find(|(_, t)| t.process == *p)).map(|(_, t)| t.clone())
    }
}

/// A point from a reading of the processes (`rows`: the footprint's, `cpu_percent` of one core), the whole computer, the
/// loop's last second, and the graphics card shown (`card`: the one VRChat renders on, N4N0's and VRChat's shares there; none
/// read, none said).
/// `every_ms`: the cadence it is made at.
pub fn point(seq: u64, at_ms: u64, rows: &[orbiters_n4n0::status::ProcessUsage], machine: &crate::parts::footprint::Machine, cores: f32, turns: Option<&LiveTurns>, card: Option<&super::gpu::ShownCard>, every_ms: u32) -> LivePoint {
    let cores = cores.max(1.0);
    let of = |role: &str| rows.iter().find(|r| r.role == role && !r.part);
    let (ours, vrchat) = (of("orbiters"), of("vrchat")); // i18n: not shown (processes' roles)
    LivePoint {
        seq,
        at_ms,
        cpu: [ours.map(|r| round2(r.cpu_percent / cores)), vrchat.map(|r| round2(r.cpu_percent / cores)), machine.cpu_percent.map(round2)],
        gpu: card.map_or([None; 3], |c| [c.ours.filter(|_| ours.is_some()), c.vrchat.filter(|_| vrchat.is_some()), Some(c.whole)]),
        mem_mb: [ours.map(|r| round2(r.memory_mb)), vrchat.map(|r| round2(r.memory_mb)), machine.memory_used_mb.map(round2)],
        n4n0_ms: turns.map(|t| t.work_ms),
        n4n0_max_ms: turns.map(|t| t.work_max_ms),
        overlay_present_ms: turns.and_then(|t| t.present_ms),
        overlay_present_max_ms: turns.and_then(|t| t.present_max_ms),
        overlay_fps: turns.filter(|t| t.presents_per_s > 0.0).map(|t| t.presents_per_s),
        overlay_paint_ms: turns.and_then(|t| t.paint_ms),
        n4n0_window: turns.is_some_and(|t| t.process == "window"),
        vrchat: turns.and_then(|t| t.vrchat).filter(|_| vrchat.is_some()),
        n4n0_vr: turns.is_some_and(|t| t.process == "overlay"),
        refresh_hz: turns.and_then(|t| t.refresh_hz),
        card: card.map_or(0, |c| card_key(&c.id)),
        card_of_vrchat: card.is_some_and(|c| c.of_vrchat && vrchat.is_some()),
        every_ms,
    }
}

/// The last [`TAIL`] points, as the service publishes them.
#[cfg(test)]
pub fn push_tail(tail: &mut Vec<LivePoint>, point: LivePoint) {
    tail.push(point);
    if tail.len() > TAIL {
        tail.drain(..tail.len() - TAIL);
    }
}

/// The five minutes the window shows, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    points: VecDeque<LivePoint>,
    /// What was published last did not join what is kept.
    apart: bool,
}

impl Series {
    /// Takes in the service's last points: those newer than the last kept, in order. A number that goes back is a service
    /// that started again: what was kept is from before, and goes.
    ///
    /// Points that do not follow the last kept are not taken: they would leave a hole. [`Self::lacks`] then says so, and the view
    /// asks for all of them.
    pub fn merge(&mut self, tail: &[LivePoint]) {
        // The state read again before the next point.
        if !self.points.is_empty() && self.points.back() == tail.last() {
            self.apart = false;
            return;
        }
        if let (Some(last), Some(first)) = (self.points.back(), tail.last()) {
            if first.seq < last.seq || first.at_ms + SPAN_S * 1000 < last.at_ms {
                self.points.clear();
            }
        }
        let Some(first) = tail.first() else { return };
        // All there is (more than the last few, or from the very first point) joins anything.
        let joins = tail.len() > TAIL || first.seq == 1 || self.points.back().is_some_and(|last| first.seq <= last.seq + 1);
        self.apart = !joins;
        if self.apart {
            return;
        }
        if tail.len() > TAIL {
            self.points.clear();
        }
        for p in tail {
            if self.points.back().is_none_or(|last| p.seq > last.seq) {
                self.points.push_back(*p);
            }
        }
        let newest = self.points.back().map_or(0, |p| p.at_ms);
        while self.points.front().is_some_and(|p| p.at_ms + SPAN_S * 1000 < newest) {
            self.points.pop_front();
        }
    }

    pub fn points(&self) -> &VecDeque<LivePoint> {
        &self.points
    }

    pub fn last(&self) -> Option<&LivePoint> {
        self.points.back()
    }

    /// Some of the five minutes are missing here: nothing was taken yet, or what came last left a hole.
    pub fn lacks(&self) -> bool {
        self.apart || self.points.is_empty()
    }

    pub fn clear(&mut self) {
        self.apart = false;
        self.points.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_n4n0::status::ProcessUsage;

    fn at(seq: u64) -> LivePoint {
        LivePoint { seq, at_ms: 1_000_000 + seq * 1000, ..Default::default() }
    }

    /// The window keeps every point once, in order, though it saw only some of the service's states; five minutes of them.
    #[test]
    fn the_series_merges_by_number_and_keeps_five_minutes() {
        let mut s = Series::default();
        let mut tail = Vec::new();
        for seq in 1..=4 {
            push_tail(&mut tail, at(seq));
        }
        s.merge(&tail);
        // States 5 to 9 skipped by the window: the tail still holds them.
        for seq in 5..=12 {
            push_tail(&mut tail, at(seq));
        }
        assert_eq!(tail.len(), TAIL);
        s.merge(&tail);
        s.merge(&tail);
        assert_eq!(s.points().iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>(), "each once, none lost");
        for seq in 13..=400 {
            push_tail(&mut tail, at(seq));
            s.merge(&tail);
        }
        assert_eq!(s.points().len(), SPAN_S as usize + 1, "five minutes, both ends counted");
        assert_eq!(s.last().map(|p| p.seq), Some(400));
        // The service started again: its numbers start over, and what was kept is from before.
        s.merge(&[at(1)]);
        assert_eq!(s.points().iter().map(|p| p.seq).collect::<Vec<_>>(), vec![1]);
    }

    /// A point reads N4N0's and VRChat's rows as shares of the whole processor, the graphics card as measured, and the loop's
    /// frame times; VRChat's frames only while VRChat runs.
    #[test]
    fn a_point_compares_n4n0_with_vrchat() {
        let row = |role: &str, cpu: f32, mem: f32, gpu: Option<f32>, part: bool| ProcessUsage { name: role.into(), role: role.into(), cpu_percent: cpu, memory_mb: mem, gpu_percent: gpu, part, ..Default::default() };
        let rows = vec![row("orbiters", 32.0, 420.0, Some(3.0), false), row("overlay", 20.0, 120.0, Some(2.0), true), row("vrchat", 480.0, 6144.0, Some(71.0), false)];
        let machine = crate::parts::footprint::Machine { cpu_percent: Some(41.0), memory_used_mb: Some(18432.0), gpu_percent: Some(88.0), watched: true, ..Default::default() };
        let frames = LiveFrames { frame_ms: 13.9, cpu_ms: 9.0, gpu_ms: 11.5, fps: 72.0, budget_ms: Some(13.9) };
        let card = super::super::gpu::ShownCard { id: "luid_0x00000000_0x0000BBBB_phys_0".into(), of_vrchat: true, name: Some("NVIDIA GeForce RTX 4080".into()), ours: Some(3.0), vrchat: Some(71.0), whole: 88.0, vram_mb: None };
        let turns = LiveTurns { process: "overlay".into(), work_ms: 1.4, work_max_ms: 3.0, turns_per_s: 72.0, vrchat: Some(frames), ..Default::default() };
        let p = point(7, 5, &rows, &machine, 16.0, Some(&turns), Some(&card), 1000);
        assert_eq!(p.cpu, [Some(2.0), Some(30.0), Some(41.0)]);
        assert_eq!(p.gpu, [Some(3.0), Some(71.0), Some(88.0)]);
        assert_eq!(p.mem_mb, [Some(420.0), Some(6144.0), Some(18432.0)]);
        assert!(!p.n4n0_window);
        assert_eq!((p.n4n0_ms, p.n4n0_max_ms, p.vrchat), (Some(1.4), Some(3.0), Some(frames)));
        assert_eq!((p.card, p.card_of_vrchat, p.every_ms), (card_key("luid_0x00000000_0x0000BBBB_phys_0"), true, 1000));
        let win_turns = LiveTurns { process: "window".into(), work_ms: 3.2, work_max_ms: 5.0, turns_per_s: 60.0, vrchat: None, ..Default::default() };
        let pw = point(10, 8, &rows[..2], &machine, 16.0, Some(&win_turns), Some(&card), 1000);
        assert!(pw.n4n0_window && pw.n4n0_ms == Some(3.2));
        let p = point(8, 6, &rows[..2], &machine, 16.0, Some(&turns), Some(&card), 1000);
        assert_eq!((p.cpu[1], p.vrchat, p.card_of_vrchat), (None, None, false), "VRChat closed: none of its figures, nor its card");
        let p = point(9, 7, &[], &Default::default(), 16.0, None, None, 15_000);
        assert_eq!(p, LivePoint { seq: 9, at_ms: 7, every_ms: 15_000, ..Default::default() }, "nothing measured: nothing said");
    }

    /// The loop's second: mean and longest work a frame, VRChat's medians; nothing kept or sent while nobody looks.
    #[test]
    fn a_loop_s_second_is_sent_only_while_the_view_shows() {
        let t0 = Instant::now();
        let mut m = LiveMeter::new(t0);
        let frames: Vec<Frame> = (0..72)
            .map(|i| Frame { index: i, time_s: i as f64 / 72.0, presents: 1, interval_ms: 13.9, pre_submit_gpu_ms: 9.0, post_submit_gpu_ms: 1.0, poses_ready_ms: 1.0, frame_ready_ms: 8.0, ..Default::default() })
            .collect();
        // Nobody looked yet: nothing counted or kept, nothing sent; the answer at the second's end starts the next.
        m.turn(Duration::from_millis(2));
        m.frames(&frames, Some(72.0));
        assert_eq!((m.turns, m.frames.len()), (0, 0), "closed, a turn costs nothing");
        assert_eq!(m.take("overlay", t0 + Duration::from_millis(500), || panic!("asked before the second")), None, "not a second yet");
        assert_eq!(m.take("overlay", t0 + Duration::from_secs(1), || true), None, "the view just opened: the next second is measured");
        let t0 = t0 + Duration::from_secs(1);
        for ms in [1, 2, 3, 6] {
            m.turn(Duration::from_millis(ms));
        }
        m.frames(&frames, Some(72.0));
        let got = m.take("overlay", t0 + Duration::from_secs(1), || true).expect("a second");
        assert_eq!((got.work_ms, got.work_max_ms, got.turns_per_s), (3.0, 6.0, 4.0));
        let v = got.vrchat.expect("VRChat's frames");
        assert_eq!((v.frame_ms, v.cpu_ms, v.gpu_ms), (13.9, 7.0, 10.0));
        assert!((v.budget_ms.unwrap() - 13.89).abs() < 0.01 && (v.fps - 72.0).abs() < 1.5, "{v:?}");
        // The next second starts empty, with the headset's rate as read again (the overlay gives it every turn; a failed read
        // is no rate: `a_failed_rate_read_forgets_the_last_rate`).
        m.turn(Duration::from_millis(2));
        m.frames(&frames[..2], Some(72.0));
        let next = m.take("overlay", t0 + Duration::from_secs(2), || true).unwrap();
        assert_eq!(next.turns_per_s, 1.0);
        assert!((next.vrchat.unwrap().budget_ms.unwrap() - 13.89).abs() < 0.01);
        // Nobody looks any more: nothing sent, and from the next second nothing counted or kept.
        m.turn(Duration::from_millis(2));
        assert_eq!(m.take("overlay", t0 + Duration::from_secs(3), || false), None);
        m.turn(Duration::from_millis(2));
        m.frames(&frames, None);
        assert_eq!((m.turns, m.frames.len()), (0, 0));
    }

    /// Batch 1208, verification L5: SteamVR never said the headset's rate (its read failed): VRChat's frames are still timed,
    /// but no headset line is drawn from a guess of 90 Hz.
    #[test]
    fn no_headset_line_without_its_rate() {
        let t0 = Instant::now();
        let mut m = LiveMeter::new(t0);
        assert_eq!(m.take("overlay", t0 + Duration::from_secs(1), || true), None);
        let frames: Vec<Frame> = (0..72)
            .map(|i| Frame { index: i, time_s: i as f64 / 72.0, presents: 1, interval_ms: 13.9, pre_submit_gpu_ms: 9.0, post_submit_gpu_ms: 1.0, poses_ready_ms: 1.0, frame_ready_ms: 8.0, ..Default::default() })
            .collect();
        m.turn(Duration::from_millis(1));
        m.frames(&frames, None);
        let v = m.take("overlay", t0 + Duration::from_secs(2), || true).unwrap().vrchat.unwrap();
        assert_eq!((v.gpu_ms, v.budget_ms), (10.0, None));
    }

    /// Re-check of batch 1208 (L5): one good read at 72 Hz, then a failed one: the rate is no longer known, and the 13.9 ms line
    /// goes (in the overlay's poller and in the meter alike).
    #[test]
    fn a_failed_rate_read_forgets_the_last_rate() {
        assert_eq!(display_rate(Some(72.0)), Some(72.0));
        assert_eq!((display_rate(None), display_rate(Some(0.0)), display_rate(Some(f32::NAN))), (None, None, None));
        let t0 = Instant::now();
        let mut m = LiveMeter::new(t0);
        assert_eq!(m.take("overlay", t0 + Duration::from_secs(1), || true), None);
        let frames: Vec<Frame> = (0..72)
            .map(|i| Frame { index: i, time_s: i as f64 / 72.0, presents: 1, interval_ms: 13.9, pre_submit_gpu_ms: 9.0, post_submit_gpu_ms: 1.0, poses_ready_ms: 1.0, frame_ready_ms: 8.0, ..Default::default() })
            .collect();
        m.turn(Duration::from_millis(1));
        m.frames(&frames, Some(72.0));
        let v = m.take("overlay", t0 + Duration::from_secs(2), || true).unwrap().vrchat.unwrap();
        assert!((v.budget_ms.unwrap() - 13.89).abs() < 0.01);
        m.turn(Duration::from_millis(1));
        m.frames(&frames, None);
        let v = m.take("overlay", t0 + Duration::from_secs(3), || true).unwrap().vrchat.unwrap();
        assert_eq!(v.budget_ms, None, "a failed read: no headset line from the rate before");
    }

    /// The overlay's second comes before the desktop panels', which comes before the window's; one that stopped sending is gone.
    #[test]
    fn the_freshest_loop_is_the_overlay_s() {
        let t0 = Instant::now();
        let mut loops = Loops::default();
        loops.note(t0, LiveTurns { process: "window".into(), work_ms: 3.5, ..Default::default() });
        assert_eq!(loops.now(t0).map(|t| t.work_ms), Some(3.5));
        loops.note(t0, LiveTurns { process: "orbit-desktop".into(), work_ms: 2.0, ..Default::default() });
        assert_eq!(loops.now(t0).map(|t| t.work_ms), Some(2.0));
        loops.note(t0, LiveTurns { process: "overlay".into(), work_ms: 1.0, ..Default::default() });
        assert_eq!(loops.now(t0).map(|t| t.work_ms), Some(1.0));
        assert_eq!(loops.now(t0 + Duration::from_secs(3)), None, "none sent for three seconds");
    }

    #[test]
    fn presented_sheet_frame_times_publish_only_while_watched() {
        let t0 = Instant::now();
        let mut m = LiveMeter::new(t0);
        // Unwatched: records nothing.
        m.presented(t0 + Duration::from_millis(10), Duration::from_millis(2));
        assert_eq!(m.take("orbit-desktop", t0 + Duration::from_secs(1), || true), None);
        let t1 = t0 + Duration::from_secs(1);
        for i in 0..60u64 {
            let at = t1 + Duration::from_micros(i * 16_667);
            m.turn(Duration::from_millis(1));
            m.presented(at, Duration::from_micros(1_200));
        }
        let got = m.take("orbit-desktop", t1 + Duration::from_secs(1), || true).expect("watched second");
        assert!(got.present_ms.is_some_and(|v| (v - 16.67).abs() < 0.2), "{got:?}");
        assert!(got.paint_ms.is_some_and(|v| (v - 1.2).abs() < 0.1), "{got:?}");
        assert!((got.presents_per_s - 60.0).abs() < 1.0, "{got:?}");
        let p = point(1, 1000, &[], &Default::default(), 8.0, Some(&got), None, 1000);
        assert_eq!(p.overlay_present_ms, got.present_ms);
        assert_eq!(p.overlay_fps, Some(got.presents_per_s));
        assert_eq!(p.overlay_paint_ms, got.paint_ms);
    }
}
