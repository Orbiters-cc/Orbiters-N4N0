//! VRChat's frame rate as SteamVR's compositor sees it (contracts `Docs/world-performance.md`): the interval between
//! the scene application's frames, gathered while VRChat has the scene and is not loading, handed to the tray service
//! about every ten seconds. The service matches them with the world and the avatars.

use crate::state::FrameChunk;
use orbiters_openvr::compositor::FrameTiming;
use orbiters_openvr::{self as vr};
use std::time::{Duration, Instant};

const CHUNK: Duration = Duration::from_secs(10);
/// The compositor keeps the last frames: reading 64 of them five times a second misses none below 320 Hz.
const POLL: Duration = Duration::from_millis(200);
/// A frame length is what VRChat's frames are now for this long after its last new frame.
const GAME_FRAME_KEPT: Duration = Duration::from_secs(2);
/// How much of each read's length goes into the eased one: most of a change within a second.
const GAME_FRAME_EASED: f32 = 0.35;

/// How long VRChat's frames were: from one's start to the next's in SteamVR's records, over [`FrameLengths::ACROSS`] frames, a
/// start being put on one of the headset's own frames. SteamVR's "client frame interval" says something else: 15.1 ms at
/// 33.5 frames a second, 6.7 ms at 44 (recorded 2026-12-21).
#[derive(Default)]
struct FrameLengths {
    starts: std::collections::VecDeque<(u32, f64)>,
    lengths_ms: Vec<f32>,
}

impl FrameLengths {
    const ACROSS: usize = 5;

    /// The mean length over the last starts, in seconds.
    fn now(&self) -> Option<f32> {
        let (first, last) = (self.starts.front()?, self.starts.back()?);
        (self.starts.len() == Self::ACROSS && last.0 > first.0).then(|| ((last.1 - first.1) / f64::from(last.0 - first.0)) as f32)
    }

    /// Frame `index` started at `start` (seconds, SteamVR's clock): each frame once, oldest first.
    fn started(&mut self, index: u32, start: f64) {
        if self.starts.back().is_some_and(|&(last, at)| index <= last || start - at > 2.0) {
            self.starts.clear();
        }
        self.starts.push_back((index, start));
        if self.starts.len() > Self::ACROSS {
            let (first, at) = self.starts.pop_front().unwrap();
            // (A record missed is a frame all the same.)
            let ms = (start - at) * 1000.0 / f64::from(index - first);
            if ms > 0.5 {
                self.lengths_ms.push(ms as f32);
            }
        }
    }
}

/// How long VRChat's frames are, after a read that says `now`.
fn eased(was: Option<f32>, now: f32) -> f32 {
    was.map_or(now, |was| was + (now - was) * GAME_FRAME_EASED)
}

/// Frames SteamVR recorded (the VR sandbox at 72 Hz, 2026-12-25, a scene of our own), and what [`FrameSampler::game_frame`] makes of them.
#[cfg(test)]
pub(in crate::overlay) mod recorded {
    use super::{eased, FrameLengths, POLL};

    /// From each frame's start to the next's, in 144ths of a second (base 36). 20 s asked for 72 fps that came to some 59, and 8 s at 36.
    pub const WAVERING: &str = "\
        42422y6222224222044242241122422424114042422464114242422112422242222062242421z462424114242224206222242204242227z622224042422242044241122424240222442424\
        113z624224212z44242242204426242424222424242222224042224240222422242204242242211314222241222z6242222226224202242222242224222242242222224224112224224402\
        22422244023z44242223144224112422224220242424220242224114422242204222242023324242411316224241124224224202424424121442224223x823322244422224402242222024\
        22441124424220422421214422422204242242422212z4624242220422422y6422224242422411226222442114024222411224222422204442422062422202424220242231242226211242\
        42241124244222242244224224204222224024222242024222222222222427va4a22422442412142222422064222411242242222222421z42424402204242248wa24842422422260240422\
        42042242222044222642023144242421142422411442224121422422422112242441122622226211404222241306222422y6222604244022244224422222122142224222204222241z4222\
        424224241221244222420042422411224422422222413026222411242222402422242202242224242122142242222222241221422424212142242411222422422204224130242422244023\
        16224402204424224211422242422424112242222244241212222421142222241214424242222222244242242204224222042444221z62224422122z6";
    pub const AT_36: &str = "\
        42446424644624444264444644444424642448224642444444444449344264424644264c444246424462444644464424444444442464246444246424644444444446424444264246444446\
        262624444444444444c24444444444624464246244468446444628244244444642444246446246444244462444448224446444246442465342643364624426464";

    /// At each read, its time in seconds and how long the frames are then, in seconds.
    pub fn paces(frames: &str) -> Vec<(f64, f32)> {
        read(frames.chars().map(|c| f64::from(c.to_digit(36).unwrap()) / 144.0))
    }

    /// Frames of `length` of the headset's at 72 Hz, for so many seconds.
    pub fn steady(length: f64, seconds: f64) -> Vec<(f64, f32)> {
        read((0..(seconds * 72.0 / length) as usize).map(|_| length / 72.0))
    }

    fn read(lengths: impl Iterator<Item = f64>) -> Vec<(f64, f32)> {
        let (mut frames, mut t, mut next, mut out) = (FrameLengths::default(), 0.0, POLL.as_secs_f64(), Vec::<(f64, f32)>::new());
        for (n, length) in lengths.enumerate() {
            while t >= next {
                if let Some(now) = frames.now() {
                    out.push((next, eased(out.last().map(|p| p.1), now)));
                }
                next += POLL.as_secs_f64();
            }
            frames.started(n as u32, t);
            t += length;
        }
        out
    }
}

pub struct FrameSampler {
    lengths: FrameLengths,
    /// How long VRChat's frames are now, in seconds, eased over the last reads; and when a new one was last seen.
    game_frame: Option<(f32, Instant)>,
    last_frame: Option<u32>,
    /// The FPS booster's frames since the last turn, and the last one it was given.
    fresh: Vec<orbiters_booster::frames::Frame>,
    fresh_through: Option<u32>,
    /// VRChat had the scene at the last read: the frames of a time out of it (a loading screen) are not given as its own.
    fresh_scene: bool,
    intervals: Vec<f32>,
    since: Instant,
    polled: Option<Instant>,
    refresh_hz: Option<f32>,
    headset: Option<String>,
    gpu: Option<String>,
}

impl FrameSampler {
    pub fn new(steamvr: &vr::Client) -> Self {
        Self {
            lengths: FrameLengths::default(),
            game_frame: None,
            last_frame: None,
            fresh: Vec::new(),
            fresh_through: None,
            fresh_scene: false,
            intervals: Vec::new(),
            since: Instant::now(),
            polled: None,
            refresh_hz: steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| *hz > 1.0),
            headset: steamvr.string_property(0, vr::prop::MODEL_NUMBER),
            gpu: adapter_name(steamvr),
        }
    }

    /// The frames [`FrameSampler::update`] just read, for the FPS booster, each once and oldest first. No second poller: this
    /// is the same read.
    pub fn fresh(&self) -> &[orbiters_booster::frames::Frame] {
        &self.fresh
    }

    /// How long VRChat's frames are now, in seconds: none out of its scene, and none once it shows no new one.
    pub fn game_frame(&self) -> Option<f32> {
        self.game_frame.filter(|(_, seen)| seen.elapsed() < GAME_FRAME_KEPT).map(|(s, _)| s)
    }

    /// Reads the frames VRChat showed since the last read (`vrchat_scene`: VRChat has the scene and is not loading),
    /// five times a second whatever the overlay loop's pace; a chunk once ten seconds were gathered.
    pub fn update(&mut self, steamvr: &vr::Client, vrchat_scene: bool) -> Option<FrameChunk> {
        self.fresh.clear();
        if self.polled.is_some_and(|t| t.elapsed() < POLL) {
            return None;
        }
        self.polled = Some(Instant::now());
        let Ok(compositor) = steamvr.compositor() else { return None };
        let mut timings = [FrameTiming::default(); 64];
        let n = compositor.frame_timings(&mut timings);
        let newest = timings[..n].iter().map(|t| t.frame_index).max();
        // The newest frame may still be presented again, and a frame presented again is what "filled in" counts: each goes
        // to the booster once a newer one came, when its count is final.
        let back_in_scene = vrchat_scene && !self.fresh_scene;
        self.fresh_scene = vrchat_scene;
        if let Some(newest) = newest.filter(|_| back_in_scene) {
            // What the compositor still holds is from before: a loading screen's frames, not the scene's.
            self.fresh_through = Some(newest.saturating_sub(1));
        } else if let Some(newest) = newest.filter(|_| vrchat_scene) {
            // The count starting over: another application has the scene now.
            let through = self.fresh_through.filter(|last| *last < newest.saturating_add(1000));
            for t in timings[..n].iter().filter(|t| t.frame_index < newest && through.is_none_or(|last| t.frame_index > last)) {
                // Each frame once, its last entry having its final count.
                match self.fresh.last_mut() {
                    Some(last) if last.index == t.frame_index => *last = crate::overlay::booster::frame_of(t),
                    _ => self.fresh.push(crate::overlay::booster::frame_of(t)),
                }
            }
            self.fresh_through = Some(newest.saturating_sub(1).max(through.unwrap_or(0)));
        }
        if vrchat_scene {
            let before = self.lengths.starts.back().map(|s| s.0);
            for t in &timings[..n] {
                let new = self.last_frame.is_none_or(|last| t.frame_index > last);
                if new && self.lengths.starts.back().is_none_or(|s| s.0 != t.frame_index) {
                    self.lengths.started(t.frame_index, t.system_time_s);
                }
                if new && t.client_frame_interval_ms > 0.5 && t.client_frame_interval_ms < 2000.0 {
                    self.intervals.push(t.client_frame_interval_ms);
                }
            }
            if let Some(now) = self.lengths.now().filter(|_| self.lengths.starts.back().map(|s| s.0) != before) {
                self.game_frame = Some((eased(self.game_frame(), now), Instant::now()));
            }
        } else {
            self.lengths.starts.clear();
            self.game_frame = None;
        }
        if newest.is_some() {
            self.last_frame = newest;
        }
        if self.since.elapsed() < CHUNK {
            return None;
        }
        self.since = Instant::now();
        if self.intervals.is_empty() {
            return None;
        }
        Some(FrameChunk {
            lengths_ms: std::mem::take(&mut self.lengths.lengths_ms),
            intervals_ms: std::mem::take(&mut self.intervals),
            refresh_hz: self.refresh_hz,
            headset: self.headset.clone(),
            gpu: self.gpu.clone(),
        })
    }
}

#[cfg(windows)]
fn adapter_name(steamvr: &vr::Client) -> Option<String> {
    vr::gpu::adapter_name(steamvr.dxgi_adapter_index())
}

#[cfg(not(windows))]
fn adapter_name(_: &vr::Client) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames SteamVR recorded of VRChat (the VR sandbox, 2026-12-21), their starts in seconds: at 33.5 frames a second,
    /// where its "client frame interval" read 15.1 ms, and at 44, where it read 6.7.
    const AT_33: [f64; 36] = [0.0, 0.0329, 0.052, 0.0808, 0.1209, 0.1551, 0.1702, 0.1976, 0.2321, 0.2711, 0.287, 0.3181, 0.3489, 0.3809, 0.4126, 0.4404, 0.482, 0.5115, 0.5376, 0.5654, 0.5982, 0.6129, 0.6531, 0.667, 0.6948, 0.7401, 0.7704, 0.7876, 0.8293, 0.8571, 0.8987, 0.9149, 0.9404, 0.9713, 0.9992, 1.0316];
    const AT_44: [f64; 36] = [0.0, 0.0176, 0.0299, 0.0556, 0.0877, 0.114, 0.1389, 0.1528, 0.169, 0.1944, 0.2222, 0.25, 0.2639, 0.2917, 0.3194, 0.3333, 0.3611, 0.3783, 0.4028, 0.4306, 0.4498, 0.4722, 0.4861, 0.5139, 0.5282, 0.5417, 0.5833, 0.6111, 0.6389, 0.6667, 0.6945, 0.7222, 0.7361, 0.7778, 0.7917, 0.8194];

    fn lengths(starts: &[f64]) -> (f32, f32) {
        let mut l = FrameLengths::default();
        for (i, start) in starts.iter().enumerate() {
            l.started(100 + i as u32, 500.0 + start);
        }
        let mut v = l.lengths_ms;
        v.sort_by(f32::total_cmp);
        (v[v.len() / 2], v[v.len() * 9 / 10])
    }

    #[test]
    fn a_frame_s_length_is_from_start_to_start() {
        let ((usual, slow), (usual_44, slow_44)) = (lengths(&AT_33), lengths(&AT_44));
        assert!((28.0..31.5).contains(&usual) && slow < 34.0, "33.5 fps: {usual} {slow}");
        assert!((21.0..25.0).contains(&usual_44) && slow_44 < 28.0, "44 fps: {usual_44} {slow_44}");
        // What the owner's screen makes of it: two frames, where it made less than one and a half of them.
        let mut pace = orbiters_n4n0_core::menu::screen::LocalPace::new(Instant::now());
        pace.frames(&[slow; 30]);
        assert!((0.058..0.07).contains(&pace.local_step().as_secs_f32()), "{:?}", pace.local_step());
    }

    #[test]
    fn a_missed_record_and_a_time_out_of_the_scene_are_no_long_frames() {
        let mut l = FrameLengths::default();
        for i in (0..30u32).filter(|i| i % 7 != 3) {
            l.started(i, f64::from(i) * 0.02);
        }
        assert!((l.now().unwrap() - 0.02).abs() < 1e-4, "{:?}", l.now());
        l.started(1000, 60.0);
        assert!(l.lengths_ms.len() > 15 && l.lengths_ms.iter().all(|ms| (ms - 20.0).abs() < 0.1), "{:?}", l.lengths_ms);
        assert_eq!((l.starts.len(), l.now()), (1, None));
    }
}
