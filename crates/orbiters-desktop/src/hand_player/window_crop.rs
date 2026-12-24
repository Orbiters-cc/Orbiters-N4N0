//! What VRChat's window shows of the left eye, measured on the scene itself and kept (batch 1235, rows 20 and 21).
//!
//! Until it is known, nothing the window shows of the hand player's screen can be placed, and the eye alone mostly shows our own video over it. It is
//! measured from the first moment the player is looked for ([`orbiters_n4n0_core::eye_crop`]), on a thread of its own, from pictures taken while the head
//! was still; several must agree. It is measured again now and then, and replaced when the window comes to show something else. The last one is
//! kept on this computer and used from the start of the next session, then checked at once.

use crate::eye_mirror::Mirror;
use orbiters_n4n0_core::eye_crop::{self, Crop, Grey};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Measures agree within this (tangents: 3 mm on a screen half a meter away), and so does one that confirms what is known.
const SAME: f32 = 0.006;
/// Agreeing measures wanted, over this long at least: one picture may have been drawn while something moved.
const NEEDED: usize = 3;
const APART: Duration = Duration::from_millis(180);
/// Measures kept, the newest.
const KEPT: usize = 9;
/// Between two measures: while it is not known or was contradicted, while few measures make it, and once it is.
const EVERY: [Duration; 3] = [Duration::from_millis(200), Duration::from_millis(1500), Duration::from_secs(12)];
/// How much the head may have turned while the pictures were drawn, at first, and when no such moment comes.
const STILL_DEG: [f32; 2] = [0.35, 1.0];
const PATIENCE: Duration = Duration::from_secs(3);

fn differ(a: &Mirror, b: &Mirror) -> f32 {
    (0..2).map(|k| (a.from[k] - b.from[k]).abs().max((a.from[k] + a.spans[k] - b.from[k] - b.spans[k]).abs())).fold(0.0, f32::max)
}

#[derive(Default)]
struct Pool {
    /// When, what, and how much it counts.
    seen: Vec<(Instant, Mirror, f32)>,
}

impl Pool {
    /// The mean of the newest and all that agree with it, when they are enough.
    fn add(&mut self, at: Instant, crop: Mirror, turned_deg: f32) -> Option<Mirror> {
        self.seen.push((at, crop, 1.0 / (0.1 + turned_deg)));
        if self.seen.len() > KEPT {
            self.seen.remove(0);
        }
        let with = || self.seen.iter().filter(|(_, c, _)| differ(c, &crop) <= SAME);
        if with().count() < NEEDED || with().next().is_none_or(|(first, ..)| at.duration_since(*first) < APART) {
            return None;
        }
        let whole: f32 = with().map(|s| s.2).sum();
        let mean = |of: fn(&Mirror) -> [f32; 2]| std::array::from_fn(|k| with().map(|(_, c, w)| of(c)[k] * w).sum::<f32>() / whole);
        Some(Mirror { from: mean(|c| c.from), spans: mean(|c| c.spans) })
    }

    fn agreeing(&self, crop: &Mirror) -> usize {
        self.seen.iter().filter(|(_, c, _)| differ(c, crop) <= SAME).count()
    }
}

/// Kept from one session to the next: for this headset's eye and this size of the window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    eye: [f32; 4],
    window: [f32; 2],
    from: [f32; 2],
    spans: [f32; 2],
}

fn saved_at() -> PathBuf {
    orbiters_core::paths::local_data_root().join("hand-player-window.json")
}

/// A measure under way: when its pictures were taken, how much the head turned, and its answer.
struct Job {
    at: Instant,
    turned_deg: f32,
    answer: Receiver<Option<Mirror>>,
}

pub struct WindowCrop {
    raw: [f32; 4],
    size: Option<[f32; 2]>,
    known: Option<Mirror>,
    /// What is known was measured in this session, by at least [`NEEDED`].
    sure: bool,
    pool: Pool,
    job: Option<Job>,
    tried: Option<Instant>,
    wanted_since: Option<Instant>,
    against: bool,
    failed: u32,
    path: Option<PathBuf>,
}

impl WindowCrop {
    pub fn new(raw: [f32; 4]) -> Self {
        Self { raw, size: None, known: None, sure: false, pool: Pool::default(), job: None, tried: None, wanted_since: None, against: false, failed: 0, path: Some(saved_at()) }
    }

    /// The window is `size` pixels: another size is another crop.
    pub fn window(&mut self, size: [f32; 2]) {
        if self.size == Some(size) {
            return;
        }
        let path = self.path.take();
        *self = Self { path, size: Some(size), ..Self::new(self.raw) };
        let saved = self.path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Saved>(&b).ok());
        self.known = saved.filter(|s| s.eye == self.raw && s.window == size && s.spans.iter().all(|v| (0.05..8.0).contains(v)) && s.from.iter().all(|v| v.abs() < 8.0)).map(|s| Mirror { from: s.from, spans: s.spans });
    }

    /// The window is gone: another one may show something else.
    pub fn gone(&mut self) {
        if self.size.is_some() {
            *self = Self { path: self.path.take(), ..Self::new(self.raw) };
        }
    }

    pub fn known(&self) -> Option<Mirror> {
        self.known
    }

    /// Measured now, when the person asks for the screen's place again.
    pub fn again(&mut self) {
        self.tried = None;
        self.against = true;
    }

    /// Whether to take the two pictures now, the head having turned by `turned_deg` while the last was drawn.
    pub fn due(&mut self, now: Instant, turned_deg: f32) -> bool {
        if self.job.is_some() {
            return false;
        }
        let every = if !self.sure || self.against { EVERY[0] } else if self.pool.seen.len() < KEPT - 3 { EVERY[1] } else { EVERY[2] };
        // Where the scene says nothing (a dark or an empty place), it is not asked over and over.
        let every = every * (1 + self.failed.min(12));
        if self.tried.is_some_and(|t| now.duration_since(t) < every) {
            return false;
        }
        let since = *self.wanted_since.get_or_insert(now);
        turned_deg <= STILL_DEG[usize::from(now.duration_since(since) > PATIENCE)]
    }

    /// Looked for on a thread of its own: `window` (grey) on the eye's `rgba`, near what is known or `initial`.
    #[allow(clippy::too_many_arguments)]
    pub fn measure(&mut self, now: Instant, at: Instant, turned_deg: f32, window: Vec<u8>, size: [usize; 2], rgba: Vec<u8>, eye_size: [usize; 2], initial: &Mirror) {
        self.tried = Some(now);
        self.wanted_since = None;
        let eye = Mirror::whole_eye(self.raw);
        // What was known may be another window's: from the numbers every other time it does not answer.
        let about = self.known.filter(|_| self.failed % 2 == 0).unwrap_or(*initial);
        let guess = Crop { from: std::array::from_fn(|k| (about.from[k] - eye.from[k]) / eye.spans[k]), spans: std::array::from_fn(|k| about.spans[k] / eye.spans[k]) };
        let (say, answer) = std::sync::mpsc::channel();
        let run = move || {
            let grey: Vec<u8> = rgba.chunks_exact(4).map(|p| ((54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2])) >> 8) as u8).collect();
            let fit = eye_crop::find(Grey { pixels: &window, width: size[0], height: size[1] }, Grey { pixels: &grey, width: eye_size[0], height: eye_size[1] }, guess);
            let _ = say.send(fit.map(|f| Mirror { from: std::array::from_fn(|k| eye.from[k] + f.crop.from[k] * eye.spans[k]), spans: std::array::from_fn(|k| f.crop.spans[k] * eye.spans[k]) }));
        };
        if std::thread::Builder::new().name("hand player window".into()).spawn(run).is_ok() { // i18n: not shown (thread name)
            self.job = Some(Job { at, turned_deg, answer });
        }
    }

    /// The answer of the measure under way, if it came: whether what is known changed (for the log).
    pub fn turn(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        let answer = match job.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
        };
        let (at, turned) = (job.at, job.turned_deg);
        self.job = None;
        self.take(at, turned, answer)
    }

    fn take(&mut self, at: Instant, turned_deg: f32, answer: Option<Mirror>) -> bool {
        let Some(crop) = answer else {
            self.failed += 1;
            return false;
        };
        self.failed = 0;
        self.against = self.known.is_some_and(|k| differ(&k, &crop) > SAME);
        let Some(mean) = self.pool.add(at, crop, turned_deg) else { return false };
        // The newest and those with it are fewer than those that made what is known: it stays, until they are not.
        if self.sure && self.against && self.known.is_some_and(|k| self.pool.agreeing(&k) > self.pool.agreeing(&crop)) {
            return false;
        }
        let changed = !self.sure || self.known.is_none_or(|k| differ(&k, &mean) > 0.0005);
        self.known = Some(mean);
        self.sure = true;
        self.against = false;
        if changed {
            self.save(mean);
        }
        changed
    }

    fn save(&self, crop: Mirror) {
        let (Some(path), Some(window)) = (self.path.clone(), self.size) else { return };
        let Ok(bytes) = serde_json::to_vec(&Saved { eye: self.raw, window, from: crop.from, spans: crop.spans }) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let part = path.with_extension("json.part");
        if std::fs::write(&part, bytes).is_ok() {
            let _ = std::fs::rename(&part, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: [f32; 4] = [-1.376, 0.839, -1.376, 0.900];
    const SIZE: [f32; 2] = [1280.0, 720.0];

    fn crop(by: f32) -> Mirror {
        Mirror { from: [-0.9 + by, -0.5], spans: [1.6, 0.9] }
    }

    fn fresh(name: &str) -> WindowCrop {
        let path = orbiters_core::paths::local_data_root().join("window-crop-tests").join(format!("{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut c = WindowCrop { path: Some(path), ..WindowCrop::new(RAW) };
        c.window(SIZE);
        c
    }

    #[test]
    fn three_that_agree_make_it_and_one_that_does_not_changes_nothing() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut c = fresh("agree");
        assert!(!c.take(ms(0), 0.1, Some(crop(0.0))));
        assert!(!c.take(ms(300), 0.1, Some(crop(0.09))), "one taken while the head turned");
        assert!(!c.take(ms(600), 0.1, Some(crop(0.002))));
        assert_eq!(c.known(), None);
        assert!(c.take(ms(900), 0.1, Some(crop(-0.001))));
        assert!(differ(&c.known().unwrap(), &crop(0.0)) < 0.001);
        // Known: one elsewhere is looked at again soon, and does not count alone.
        assert!(!c.take(ms(1200), 0.1, Some(crop(0.3))));
        assert!(differ(&c.known().unwrap(), &crop(0.0)) < 0.001);
        assert!(c.due(ms(1300), 0.1) && !c.due(ms(1300), 5.0));
        // The window shows something else for good: that, once it is most of what is seen.
        let mut until = None;
        for i in 0..8 {
            if c.take(ms(1500 + 250 * i), 0.1, Some(crop(0.3))) {
                until = Some(i);
                break;
            }
        }
        assert!(until.is_some_and(|i| i <= 3), "{until:?}");
        assert!(differ(&c.known().unwrap(), &crop(0.3)) < 0.001);
    }

    #[test]
    fn it_is_there_from_the_start_of_the_next_session_for_the_same_headset_and_window() {
        let t = Instant::now();
        let mut c = fresh("again");
        for i in 0..3 {
            c.take(t + Duration::from_millis(200 * i), 0.1, Some(crop(0.0)));
        }
        let path = c.path.clone();
        let mut next = WindowCrop { path: path.clone(), ..WindowCrop::new(RAW) };
        next.window(SIZE);
        assert!(differ(&next.known().unwrap(), &crop(0.0)) < 1e-5);
        assert!(!next.sure && next.due(t, 0.1), "and it is checked at once");
        next.window([1600.0, 900.0]);
        assert_eq!(next.known(), None);
        let mut other = WindowCrop { path: path.clone(), ..WindowCrop::new([-1.0, 1.0, -1.0, 1.0]) };
        other.window(SIZE);
        assert_eq!(other.known(), None);
        std::fs::write(path.as_ref().unwrap(), b"{no").unwrap();
        let mut broken = WindowCrop { path: path.clone(), ..WindowCrop::new(RAW) };
        broken.window(SIZE);
        assert_eq!(broken.known(), None);
        let _ = std::fs::remove_file(path.unwrap());
    }

    /// Pictures of a room, through the thread, as the reader asks for them.
    #[test]
    fn it_is_measured_from_the_pictures() {
        let mut c = fresh("pictures");
        let (ew, eh) = (990usize, 1080usize);
        let mut seed = 5u32;
        let mut next = |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % most
        };
        let mut eye = vec![70u8; ew * eh];
        for _ in 0..300 {
            let (x, y, w, h, v) = (next(ew), next(eh), next(110) + 8, next(110) + 8, next(230) as u8);
            for j in y..(y + h).min(eh) {
                eye[j * ew + x..j * ew + (x + w).min(ew)].fill(v);
            }
        }
        let whole = Mirror::whole_eye(RAW);
        let initial = Mirror::window(RAW, SIZE[0] / SIZE[1], 0.716, [0.0; 2]);
        let truth = Mirror { from: [initial.from[0] - 0.05, initial.from[1] + 0.03], spans: [initial.spans[0] * 1.06, initial.spans[1] * 1.03] };
        let size = [640usize, 360];
        let window: Vec<u8> = (0..size[0] * size[1]).map(|i| {
            let t = truth.tangent(((i % size[0]) as f32 + 0.5) / size[0] as f32, ((i / size[0]) as f32 + 0.5) / size[1] as f32);
            let (x, y) = ((t[0] - whole.from[0]) / whole.spans[0] * ew as f32, (t[1] - whole.from[1]) / whole.spans[1] * eh as f32);
            eye[(y as usize).min(eh - 1) * ew + (x as usize).min(ew - 1)]
        }).collect();
        let rgba: Vec<u8> = eye.iter().flat_map(|v| [*v, *v, *v, 255]).collect();
        let t = Instant::now();
        for i in 0..3u64 {
            let at = t + Duration::from_millis(250 * i);
            assert!(c.due(at, 0.1));
            c.measure(at, at, 0.1, window.clone(), size, rgba.clone(), [ew, eh], &initial);
            assert!(!c.due(at + Duration::from_secs(1), 0.1), "one at a time");
            while c.job.is_some() {
                c.turn();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let off = differ(&c.known().expect("measured"), &truth);
        println!("measured {off:.5} tangents off");
        assert!(off < 0.004, "{off}");
        let _ = std::fs::remove_file(c.path.unwrap());
    }
}
