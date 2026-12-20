//! Settings' "3D picture timings" (batch 1229 M), off by default and in Settings' advanced part only: the same numbers as `--world-bench`, from a
//! real session. Every ten seconds while SteamVR runs and the switch is on, one line of `<logs>/3d-picture-timings.jsonl`:
//!
//! - what each batch of a 3D picture cost the GPU, pass by pass (the render thread's device is timed from the next picture shown after the switch
//!   is turned on: [`super::view::View::timed`]), and its wall time;
//! - SteamVR's frame timing of the game (VRChat) while a picture is hidden, shown with the head still, and shown with the head moving:
//!   `total_render_gpu_ms`, `client_frame_interval_ms`, `compositor_render_gpu_ms`, and the dropped, mispresented and reprojected frames.
//!
//! Numbers only: no picture, name or place. Off, it costs a turn of the overlay one bool test, and the render thread's device has no timestamp
//! feature and its renderer no profiler (`render::device_with`, `FaceRenderer::time_batches`).

use super::pacing::Kind;
use super::view::{GpuBatch, PictureState, View};
use orbiters_openvr::{self as vr, compositor::FrameTiming};
use serde_json::{json, Value};
use std::io::Write as _;
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

/// How often a line is written.
const EVERY: Duration = Duration::from_secs(10);
/// SteamVR's timings are read at most this often (it keeps the last frames: 16 are asked for).
const READ_EVERY: Duration = Duration::from_millis(50);
/// The file's size before it is set aside (one `.old` kept).
const MOST_BYTES: u64 = 4 << 20;
const FILE: &str = "3d-picture-timings.jsonl";
const SAMPLES: usize = 4096;

#[derive(Default)]
struct Series(Vec<f64>);

impl Series {
    fn add(&mut self, v: f64) {
        if v.is_finite() && self.0.len() < SAMPLES {
            self.0.push(v);
        }
    }

    fn take(&mut self) -> Value {
        let mut v = std::mem::take(&mut self.0);
        if v.is_empty() {
            return Value::Null;
        }
        v.sort_by(f64::total_cmp);
        let at = |q: f64| (v[((v.len() - 1) as f64 * q).round() as usize] * 1000.0).round() / 1000.0;
        json!({ "n": v.len(), "p50": at(0.5), "p95": at(0.95), "max": at(1.0) })
    }
}

/// The game's frames while a picture was in one state.
#[derive(Default)]
struct Frames {
    total_render_gpu_ms: Series,
    client_frame_interval_ms: Series,
    compositor_render_gpu_ms: Series,
    frames: u64,
    dropped: u64,
    mispresented: u64,
    /// Frames shown more than once (`num_frame_presents` over 1).
    repeated: u64,
    /// Reprojected for the game's CPU (flag 0x01) or its GPU (0x02).
    reprojected_cpu: u64,
    reprojected_gpu: u64,
}

impl Frames {
    fn add(&mut self, t: &FrameTiming) {
        self.frames += 1;
        self.total_render_gpu_ms.add(t.total_render_gpu_ms as f64);
        self.client_frame_interval_ms.add(t.client_frame_interval_ms as f64);
        self.compositor_render_gpu_ms.add(t.compositor_render_gpu_ms as f64);
        self.dropped += t.num_dropped_frames as u64;
        self.mispresented += t.num_mis_presented as u64;
        self.repeated += (t.num_frame_presents > 1) as u64;
        self.reprojected_cpu += (t.reprojection_flags & 0x01 != 0) as u64;
        self.reprojected_gpu += (t.reprojection_flags & 0x02 != 0) as u64;
    }

    fn take(&mut self) -> Value {
        if self.frames == 0 {
            return Value::Null;
        }
        let out = json!({
            "frames": self.frames, "total_render_gpu_ms": self.total_render_gpu_ms.take(),
            "client_frame_interval_ms": self.client_frame_interval_ms.take(), "compositor_render_gpu_ms": self.compositor_render_gpu_ms.take(),
            "dropped": self.dropped, "mispresented": self.mispresented, "repeated": self.repeated,
            "reprojected_cpu": self.reprojected_cpu, "reprojected_gpu": self.reprojected_gpu,
        });
        *self = Self::default();
        out
    }
}

/// The batches of one kind.
#[derive(Default)]
struct Batches {
    busy: Series,
    span: Series,
    wall: Series,
    dispatches: Series,
    submits: Series,
    passes: Vec<(&'static str, Series)>,
}

impl Batches {
    fn add(&mut self, b: &GpuBatch) {
        self.busy.add(b.times.busy_ms);
        self.span.add(b.times.span_ms);
        self.wall.add(b.wall_ms);
        self.dispatches.add(b.times.dispatches as f64);
        self.submits.add(b.times.submits as f64);
        for &(name, ms, _) in &b.times.passes {
            match self.passes.iter_mut().find(|p| p.0 == name) {
                Some(p) => p.1.add(ms),
                None => {
                    let mut s = Series::default();
                    s.add(ms);
                    self.passes.push((name, s));
                }
            }
        }
    }

    fn take(&mut self) -> Value {
        let passes: serde_json::Map<String, Value> = self.passes.iter_mut().map(|(n, s)| (n.to_string(), s.take())).collect();
        let out = json!({
            "gpu_busy_ms": self.busy.take(), "gpu_span_ms": self.span.take(), "wall_ms": self.wall.take(),
            "dispatches": self.dispatches.take(), "submits": self.submits.take(), "passes": passes,
        });
        *self = Self::default();
        out
    }
}

/// The switch's state in the overlay's turn.
#[derive(Default)]
pub struct LiveTimings {
    writer: Option<SyncSender<Value>>,
    since: Option<Instant>,
    read: Option<Instant>,
    last_frame: Option<u32>,
    states: [Frames; 3],
    kinds: [Batches; 3],
}

impl LiveTimings {
    /// A turn of the overlay: `on` is the switch. Off and idle, nothing but this test.
    pub fn turn(&mut self, on: bool, steamvr: &vr::Client, view: &mut View, now: Instant) {
        view.timed = on;
        if !on {
            if self.writer.is_some() {
                self.write(now, view);
                *self = Self::default();
                view.take_gpu_batches();
            }
            return;
        }
        if self.writer.is_none() {
            self.writer = start_writer();
            self.since = Some(now);
        }
        for b in view.take_gpu_batches() {
            self.kinds[b.kind as usize].add(&b);
        }
        if self.read.is_none_or(|t| now.saturating_duration_since(t) >= READ_EVERY) {
            self.read = Some(now);
            let mut timings = [FrameTiming::default(); 16];
            let n = steamvr.compositor().map(|c| c.frame_timings(&mut timings)).unwrap_or(0);
            self.frames(&timings[..n], view.picture_state());
        }
        if self.since.is_some_and(|t| now.saturating_duration_since(t) >= EVERY) {
            self.write(now, view);
        }
    }

    /// New frames (oldest first, as SteamVR hands them), counted for the picture's state now.
    fn frames(&mut self, timings: &[FrameTiming], state: PictureState) {
        let newer = |a: u32, b: u32| a != b && a.wrapping_sub(b) < u32::MAX / 2;
        // The newest frame older than the last one counted: SteamVR started again, counted from there.
        if let (Some(last), Some(newest)) = (self.last_frame, timings.last()) {
            if newest.frame_index != last && !newer(newest.frame_index, last) {
                self.last_frame = None;
            }
        }
        let frames = &mut self.states[state as usize];
        for t in timings {
            if self.last_frame.is_some_and(|last| !newer(t.frame_index, last)) {
                continue;
            }
            self.last_frame = Some(t.frame_index);
            frames.add(t);
        }
    }

    fn write(&mut self, now: Instant, view: &View) {
        let seconds = self.since.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64());
        self.since = Some(now);
        let line = json!({
            "at": orbiters_core::now_utc_iso(), "version": orbiters_core::app_version(), "seconds": (seconds * 100.0).round() / 100.0,
            "gpu_timed": view.gpu_timed(),
            "game": { "hidden": self.states[PictureState::Hidden as usize].take(), "still": self.states[PictureState::Still as usize].take(), "moving": self.states[PictureState::Moving as usize].take() },
            "batches": { "wide": self.kinds[Kind::Wide as usize].take(), "face": self.kinds[Kind::Face as usize].take(), "cube": self.kinds[Kind::Cube as usize].take() },
            "measurement": "GPU timestamps of the overlay's 3D picture batches; SteamVR's frame timing of the scene application; no pictures",
        });
        if let Some(tx) = &self.writer {
            let _ = tx.try_send(line);
        }
    }
}

/// The file's writer, on a thread of its own (no file work on the overlay's turn).
fn start_writer() -> Option<SyncSender<Value>> {
    let (tx, rx) = mpsc::sync_channel::<Value>(4);
    std::thread::Builder::new()
        .name("3d-picture-timings".into())
        .spawn(move || {
            let dir = orbiters_core::paths::logs_dir();
            let path = dir.join(FILE);
            if std::fs::create_dir_all(&dir).is_err() {
                return;
            }
            while let Ok(value) = rx.recv() {
                if std::fs::metadata(&path).is_ok_and(|m| m.len() > MOST_BYTES) {
                    let old = path.with_extension("old.jsonl");
                    let _ = std::fs::remove_file(&old);
                    let _ = std::fs::rename(&path, old);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&path) {
                    let _ = writeln!(f, "{value}");
                }
            }
        })
        .ok()?;
    Some(tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: u32, gpu: f32) -> FrameTiming {
        FrameTiming { frame_index: index, total_render_gpu_ms: gpu, client_frame_interval_ms: 11.1, num_frame_presents: 1, ..Default::default() }
    }

    #[test]
    fn each_frame_is_counted_once_for_the_state_it_was_read_in() {
        let mut live = LiveTimings::default();
        live.frames(&[frame(10, 5.0), frame(11, 6.0)], PictureState::Hidden);
        // The same frames again with a new one: only the new one counts, for the state now.
        live.frames(&[frame(10, 5.0), frame(11, 6.0), frame(12, 9.0)], PictureState::Moving);
        let mut repeated = frame(13, 7.0);
        repeated.num_frame_presents = 2;
        repeated.reprojection_flags = 0x02;
        repeated.num_dropped_frames = 1;
        live.frames(&[repeated], PictureState::Moving);
        assert_eq!(live.states[PictureState::Hidden as usize].frames, 2);
        let moving = &live.states[PictureState::Moving as usize];
        assert_eq!((moving.frames, moving.repeated, moving.reprojected_gpu, moving.dropped), (2, 1, 1, 1));
        assert_eq!(live.states[PictureState::Still as usize].frames, 0);
        // SteamVR started again: its frames count from the start.
        live.frames(&[frame(1, 4.0)], PictureState::Still);
        assert_eq!(live.states[PictureState::Still as usize].frames, 1);
        let line = live.states[PictureState::Moving as usize].take();
        assert_eq!(line["total_render_gpu_ms"]["p50"], json!(9.0));
        assert_eq!(live.states[PictureState::Moving as usize].frames, 0, "taken: the next window starts empty");
    }

    #[test]
    fn batches_keep_each_pass_apart() {
        use orbiters_reconstruct::gpu::PassTimes;
        let mut b = Batches::default();
        for k in 0..4 {
            b.add(&GpuBatch {
                kind: Kind::Wide,
                wall_ms: 8.0,
                times: PassTimes { passes: vec![("project", 1.0 + k as f64, 2), ("sort", 3.0, 16)], busy_ms: 4.0 + k as f64, span_ms: 6.0, dispatches: 18, submits: 5 },
            });
        }
        let v = b.take();
        assert_eq!(v["passes"]["sort"]["n"], json!(4));
        assert_eq!(v["passes"]["project"]["max"], json!(4.0));
        assert_eq!(v["submits"]["p50"], json!(5.0));
    }
}
