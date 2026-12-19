//! The differential picture (batch 1227): our own fiducials, drawn rigidly on the camera's copy (where our tools are laid), beside
//! VRChat's N4N0 marks on its camera panel, found in ONE mirror frame. The offset between where our fiducial is and where VRChat's
//! marks say it should be (a homography from the marks' places on the panel to their pixels) is the error the eye sees, needing no
//! clock and no pose: both are in the same composited picture. In pixels, and as an angle at the eye in milliradians (1 mrad is 1 mm
//! at 1 m): the pixel's ray through the eye's projection, so no depth is needed for the angle; the copy's distance is kept beside it to
//! say it in millimetres.
//!
//! What it cannot see: the springs of each tile beside the copy (the fiducials ride the copy itself, as a rigid tile would, which is
//! what decision D1 makes the tools while held), anything the compositor does after the mirror (Virtual Desktop's reprojection on the
//! headset), and frames between two looks (it looks at most [`EVERY`]).
//!
//! The hand player and translations have no fiducial version here: their measure is "seen against shown" at each sighting or reading
//! ([`super::Rec::Correction`]), which is dated by the picture's compositor frame and so depends on the frame's clock. Said in
//! `docs/calibration-check.md`.

use crate::overlay::orbit::camera_reposition as rp;
use crate::eye_mirror::Mirror;
use orbiters_openvr::Matrix34;
use std::fmt::Write as _;
use std::time::Duration;

/// At most one look this often while recording: 5 a second. A look reads one eye's crop round the panel (about 1000 x 600 pixels of
/// the 3168 x 3456 eye, 2.4 MB) and finds 9 marks: 3-14 ms of reading and 2-4 ms of finding in the owner's 12-17 logs, so at most 90 ms
/// a second of one low-priority thread and 12 MB/s copied from the GPU. Two minutes give about 600 looks, 40 to 80 per motion: enough
/// for a 95th percentile, not for every frame (the frame records say what happens between).
pub const EVERY: Duration = Duration::from_millis(200);

/// One differential look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offsets {
    /// The compositor frame read (0: not known).
    pub frame_index: u32,
    /// 0 left, 1 right.
    pub eye: u8,
    /// VRChat's marks found, and our fiducials found.
    pub marks: u8,
    pub ours: u8,
    /// VRChat's marks that our own parts drew over in this picture (the calibration guide's card): a mark under one cannot be found,
    /// so a look with fewer than four marks says here whether we hid them.
    pub covered: u8,
    /// Why VRChat's marks may not be found, whatever was found: [`Why`].
    pub why: Why,
    /// Each fiducial: where it is less where VRChat's marks say it should be, in the eye's pixels.
    pub px: [Option<[f32; 2]>; 4],
    /// The same as an angle at the eye.
    pub mrad: [Option<f32>; 4],
    /// The copy's distance from the eye (to say the angle in millimetres).
    pub depth_m: f32,
    /// How well VRChat's marks fit a plane (pixels, root mean square): the look's own noise.
    pub fit_px: f32,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Offsets {
    pub fn example() -> Self {
        Self { frame_index: 9, eye: 0, marks: 5, ours: 4, covered: 1, why: Why::Clear, px: [Some([1.0, -0.5]), None, Some([2.0, 0.0]), Some([0.0, 0.0])], mrad: [Some(0.7), None, Some(1.4), Some(0.0)], depth_m: 0.5, fit_px: 0.4 }
    }

    pub(super) fn write(&self, out: &mut String) {
        let _ = write!(out, "\"fi\":{},\"eye\":{},\"nm\":{},\"no\":{},\"cv\":{},\"why\":{},\"px\":[", self.frame_index, self.eye, self.marks, self.ours, self.covered, self.why as u8);
        for (i, p) in self.px.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match p {
                Some([x, y]) => {
                    let _ = write!(out, "[{x:.2},{y:.2}]");
                }
                None => out.push_str("null"),
            }
        }
        out.push_str("],\"mr\":[");
        for (i, m) in self.mrad.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match m {
                Some(m) if m.is_finite() => {
                    let _ = write!(out, "{m:.3}");
                }
                _ => out.push_str("null"),
            }
        }
        let _ = write!(out, "],\"z\":{:.4},\"rms\":{:.3}", if self.depth_m.is_finite() { self.depth_m } else { 0.0 }, if self.fit_px.is_finite() { self.fit_px } else { 0.0 });
    }
}

/// The ray through a pixel of an eye's picture (`size` its whole pixels), in the eye's own axes (looking down -z).
pub fn ray(px: [f32; 2], mirror: &Mirror, size: [f32; 2]) -> [f32; 3] {
    let t = [mirror.from[0] + px[0] / size[0] * mirror.spans[0], mirror.from[1] + px[1] / size[1] * mirror.spans[1]];
    [t[0], -t[1], -1.0]
}

/// The angle between two rays, in milliradians.
pub fn angle_mrad(a: [f32; 3], b: [f32; 3]) -> f32 {
    let cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let sin = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    let cos = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    sin.atan2(cos) * 1000.0
}

fn apply(h: &[[f32; 3]; 3], p: [f32; 2]) -> [f32; 2] {
    let q = h.map(|r| r[0] * p[0] + r[1] * p[1] + r[2]);
    [q[0] / q[2], q[1] / q[2]]
}

/// The offsets of our fiducials (found at `ours_px`, laid at `ours_units` on the copy) from where VRChat's marks (found at `marks_px`,
/// laid at `marks_units` on its panel) say those places are, in one picture. `None` with fewer than four of VRChat's marks: a plane
/// needs four.
pub fn offsets(marks_units: &[[f32; 2]], marks_px: &[Option<[f32; 2]>], ours_units: &[[f32; 2]; 4], ours_px: &[Option<[f32; 2]>; 4], mirror: &Mirror, size: [f32; 2]) -> Option<([Option<[f32; 2]>; 4], [Option<f32>; 4], f32)> {
    let points: Vec<([f32; 2], [f32; 2])> = marks_units.iter().zip(marks_px).filter_map(|(u, p)| p.map(|p| (*u, p))).collect();
    if points.len() < 4 {
        return None;
    }
    let h = crate::overlay::orbit::camera_track::fit(&points)?;
    let rms = (points.iter().map(|(u, p)| {
        let q = apply(&h, *u);
        (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)
    }).sum::<f32>() / points.len() as f32).sqrt();
    let mut px = [None; 4];
    let mut mrad = [None; 4];
    for k in 0..4 {
        if let Some(found) = ours_px[k] {
            let expected = apply(&h, ours_units[k]);
            px[k] = Some([found[0] - expected[0], found[1] - expected[1]]);
            mrad[k] = Some(angle_mrad(ray(found, mirror, size), ray(expected, mirror, size)));
        }
    }
    Some((px, mrad, rms))
}

/// Where our fiducials lie on the copy, in its units: the press's markers' places, round VRChat's panel just outside its picture.
pub fn fiducial_units() -> [[f32; 2]; 4] {
    rp::MARKERS
}

/// A fiducial's picture: our markers' green disc in a magenta ring (as the press draws them), transparent outside, [`FIDUCIAL_PX`] square.
pub const FIDUCIAL_PX: u32 = 32;

pub fn fiducial_rgba() -> Vec<u8> {
    let n = FIDUCIAL_PX as usize;
    let mut out = vec![0u8; n * n * 4];
    let half = n as f32 / 2.0;
    for y in 0..n {
        for x in 0..n {
            let d = ((x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half)) / half * rp::RING_UNITS;
            if let Some([r, g, b]) = rp::marker_colour(d) {
                let i = (y * n + x) * 4;
                out[i..i + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    out
}

/// A fiducial's place in the room: on the copy `frame` (unit `unit` metres a unit) at `at`, turned as the copy.
pub fn fiducial_pose(frame: &Matrix34, unit: f32, at: [f32; 2]) -> Matrix34 {
    let p = rp::on_panel(frame, unit, at);
    let mut m = *frame;
    for (i, v) in p.into_iter().enumerate() {
        m.m[i][3] = v;
    }
    m
}

/// The fiducials' width in metres: the ring's diameter.
pub fn fiducial_width(unit: f32) -> f32 {
    2.0 * rp::RING_UNITS * unit
}

/// What a look needs: where the copy is (the fiducials ride it), the eyes' offsets and pictures' shapes, whether our framing guide
/// shows (VRChat's marks are read under it then).
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    pub frame: Matrix34,
    pub unit: f32,
    pub eye_to_head: [Matrix34; 2],
    pub mirrors: [Mirror; 2],
    pub guided: bool,
    /// The head now, for a frame whose own head is not known.
    pub head: Matrix34,
    /// Our own part drawn over the world while recording (the guide's card): its pose and half width and height in metres.
    pub cover: Option<(Matrix34, [f32; 2])>,
    /// When the camera's turn last placed the tools.
    pub placed: std::time::Instant,
}

/// A look's reason code (`"why"`): what of ours stood in the way of finding VRChat's marks, so a look that found fewer than four says why
/// from the file alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Why {
    /// Nothing of ours in the way.
    #[default]
    Clear = 0,
    /// Our own card covered so many of VRChat's marks that fewer than four were left to find.
    UnderOurCard = 1,
    /// The tools were not placed for [`STALE`] or more (the overlay paused, as for a headset read as taken off): the look searched where
    /// they last lay, wherever VRChat's panel had gone.
    NotPlaced = 2,
}

/// How long without a placement makes a look's place stale.
pub const STALE: Duration = Duration::from_millis(500);

impl Why {
    pub fn of(covered: u8, placed_ago: Duration) -> Self {
        if placed_ago >= STALE {
            Why::NotPlaced
        } else if covered as usize > rp::MARKS - 4 {
            Why::UnderOurCard
        } else {
            Why::Clear
        }
    }
}

/// How many of VRChat's marks (on its panel at `frame`, `unit`) lie behind `cover` as the eye at `eye` sees them: SteamVR draws our
/// overlays over the game's picture whatever their distance, so a mark is hidden wherever the line from the eye to it crosses the card.
pub fn marks_covered(eye: &Matrix34, frame: &Matrix34, unit: f32, cover: Option<&(Matrix34, [f32; 2])>) -> u8 {
    let Some((card, half)) = cover else { return 0 };
    let col = |m: &Matrix34, k: usize| [m.m[0][k], m.m[1][k], m.m[2][k]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let (from, at, x, y, z) = (col(eye, 3), col(card, 3), col(card, 0), col(card, 1), col(card, 2));
    rp::mark_units()
        .iter()
        .filter(|u| {
            let ray = sub(rp::on_panel(frame, unit, **u), from);
            let along = dot(ray, z);
            if along.abs() < 1e-6 {
                return false;
            }
            let k = dot(sub(at, from), z) / along;
            if k <= 0.0 {
                return false;
            }
            let hit = sub([from[0] + ray[0] * k, from[1] + ray[1] * k, from[2] + ray[2] * k], at);
            dot(hit, x).abs() <= half[0] && dot(hit, y).abs() <= half[1]
        })
        .count() as u8
}

/// One look on one eye's picture part, the eye at `eye` (the head VRChat drew this frame with): the offsets, or none when the copy is
/// not in that part.
pub fn look_part(part: rp::Part, mirror: &Mirror, eye: &Matrix34, frame: &Matrix34, unit: f32, cover: Option<&(Matrix34, [f32; 2])>) -> Offsets {
    let size = part.size;
    let ours_units = fiducial_units();
    let ours_room = ours_units.map(|u| rp::on_panel(frame, unit, u));
    let mut ours_px = [None; 4];
    let mut marks_px = [None; rp::MARKS];
    if let [Some(a), Some(b), Some(c), Some(d)] = ours_room.map(|p| rp::project(eye, mirror, size, p)) {
        let all = [a, b, c, d];
        let (radius, search) = rp::marker_sizes(&all, 0.0, eye, [0.0; 3]);
        ours_px = all.map(|q| rp::find_marker(part.rgba, part.width, part.height, part.from, q, search, radius).map(|m| m.at));
    }
    if let Some((q, radius, search)) = rp::marks_predicted(eye, mirror, size, frame, unit) {
        let kind = if part.guided { rp::Kind::N4n0UnderGuide } else { rp::Kind::N4n0 };
        marks_px = q.map(|q| rp::find_marker_of(kind, part.rgba, part.width, part.height, part.from, q, search, radius).map(|m| m.at));
    }
    let eye_at = [eye.m[0][3], eye.m[1][3], eye.m[2][3]];
    let middle = rp::on_panel(frame, unit, [0.0, 0.0]);
    let depth_m = (0..3).map(|i| (middle[i] - eye_at[i]).powi(2)).sum::<f32>().sqrt();
    let mut out = Offsets { marks: marks_px.iter().flatten().count() as u8, ours: ours_px.iter().flatten().count() as u8, covered: marks_covered(eye, frame, unit, cover), depth_m, ..Default::default() };
    if let Some((px, mrad, rms)) = offsets(&rp::mark_units(), &marks_px, &ours_units, &ours_px, mirror, size) {
        (out.px, out.mrad, out.fit_px) = (px, mrad, rms);
    }
    out
}

/// The pixels to read on an eye round the copy: its marks and our fiducials, with room for the marks' search.
pub fn area(aim: &Aim, eye: &Matrix34, k: usize, size: [f32; 2]) -> Option<[u32; 4]> {
    let mut q: Vec<[f32; 2]> = fiducial_units().iter().filter_map(|u| rp::project(eye, &aim.mirrors[k], size, rp::on_panel(&aim.frame, aim.unit, *u))).collect();
    if q.len() < 4 {
        return None;
    }
    if let Some((m, _, search)) = rp::marks_predicted(eye, &aim.mirrors[k], size, &aim.frame, aim.unit) {
        q.extend(m.iter().flat_map(|p| [[p[0] - search, p[1] - search], [p[0] + search, p[1] + search]]));
    }
    Some(rp::area_for(&q, size, 0.05))
}

/// The developer's second switch: with a file named `crops` in the calibration folder, each look's crop is also saved as a picture
/// (at most [`MOST_CROPS`] a recording, beside its file in `crops-<file>`). Off for everyone else: a recording holds numbers only.
pub fn crops_wanted() -> bool {
    super::folder().join("crops").is_file() // i18n: not shown (a file's name)
}

/// At most this many crops are saved in a recording.
pub const MOST_CROPS: u32 = 60;

pub use host::{Fiducials, Looker};

#[cfg(windows)]
mod host {
    use super::*;
    use orbiters_core::locks::*;
    use orbiters_openvr::{self as vr, compositor::MirrorSource};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// Our four fiducials while a recording runs and the camera's tools show: small overlays rigid on the copy.
    #[derive(Default)]
    pub struct Fiducials {
        handles: Option<[vr::OverlayHandle; 4]>,
        shown: bool,
        refused: bool,
    }

    /// Above our tools (theirs go to 30), under the quit veil.
    const ORDER: u32 = 60;

    impl Fiducials {
        /// Each turn: laid on `plane` (the copy and its unit) while recording, else hidden; made at the first need, given back at
        /// [`Self::drop_all`].
        pub fn follow(&mut self, overlay: &vr::Overlay, plane: Option<(Matrix34, f32)>) {
            let wanted = crate::calcheck::on() && plane.is_some();
            if !wanted {
                if self.shown {
                    for h in self.handles.iter().flatten() {
                        let _ = overlay.hide(*h);
                    }
                    self.shown = false;
                }
                return;
            }
            if self.handles.is_none() && !self.refused {
                self.handles = Self::make(overlay);
                self.refused = self.handles.is_none();
            }
            let (Some(handles), Some((frame, unit))) = (self.handles, plane) else { return };
            for (h, at) in handles.iter().zip(fiducial_units()) {
                let _ = overlay.set_width_in_meters(*h, fiducial_width(unit));
                let _ = overlay.set_transform_absolute(*h, &fiducial_pose(&frame, unit, at));
            }
            if !self.shown {
                for h in handles {
                    let _ = overlay.show(h);
                }
                self.shown = true;
            }
        }

        fn make(overlay: &vr::Overlay) -> Option<[vr::OverlayHandle; 4]> {
            let rgba = fiducial_rgba();
            let mut made = Vec::with_capacity(4);
            for k in 0..4 {
                match crate::overlay::slots::create(overlay, &format!("{}.calibration-fiducial.{k}", crate::overlay::KEY), "Orbiters calibration check") { // i18n: not shown (a name for SteamVR)
                    Ok(h) => {
                        let _ = overlay.set_raw(h, &rgba, FIDUCIAL_PX, FIDUCIAL_PX);
                        let _ = overlay.set_sort_order(h, ORDER);
                        made.push(h);
                    }
                    Err(_) => {
                        for h in made {
                            let _ = overlay.destroy(h);
                        }
                        return None;
                    }
                }
            }
            made.try_into().ok()
        }

        /// Gives the overlays back (the recording ended, or the overlay ends).
        pub fn drop_all(&mut self, overlay: &vr::Overlay) {
            if let Some(handles) = self.handles.take() {
                for h in handles {
                    let _ = overlay.destroy(h);
                }
            }
            self.shown = false;
            self.refused = false;
        }
    }

    /// The differential looker: a thread of its own that reads one eye's crop round the copy at most every [`EVERY`] (the eyes in
    /// turn), finds our fiducials and VRChat's marks in it and pushes the offsets to the recording. Started with the recording, stopped
    /// with it.
    pub struct Looker {
        aim: Arc<Mutex<Option<Aim>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Looker {
        pub fn start(source: MirrorSource, adapter: Option<u32>) -> Self {
            let aim = Arc::new(Mutex::new(None));
            let stop = Arc::new(AtomicBool::new(false));
            let (a, s) = (aim.clone(), stop.clone());
            let thread = std::thread::Builder::new()
                .name("calibration check looks".into()) // i18n: not shown (a thread's name)
                .spawn(move || run(source, adapter, &a, &s))
                .ok();
            Self { aim, stop, thread }
        }

        /// Where the copy is now (none: not shown, nothing is read).
        pub fn aim(&self, aim: Option<Aim>) {
            *self.aim.locked() = aim;
        }
    }

    impl Drop for Looker {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    fn run(source: MirrorSource, adapter: Option<u32>, aim: &Mutex<Option<Aim>>, stop: &AtomicBool) {
        // The developer's crops (`crops_wanted`), beside the recording's file.
        let crops = crops_wanted().then(|| super::super::recording_path()).flatten().map(|f| f.with_file_name(format!("crops-{}", f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()))); // i18n: not shown (a folder's name)
        let mut cropped = 0u32;
        let reader = match orbiters_openvr::mirror::EyeReader::new(adapter) {
            Ok(r) => r,
            Err(error) => {
                crate::overlay::vr_log::line(&format!("calibration check: no reader for the eyes: {error}")); // i18n: not shown (diagnostics)
                return;
            }
        };
        let mut whole: Option<[f32; 2]> = None;
        let mut eye = 0usize;
        while !stop.load(Ordering::Relaxed) {
            let began = Instant::now();
            let current = *aim.locked();
            if let Some(now) = current {
                let head_eye = |h: &Matrix34, k: usize| crate::overlay::orbit::camera_reckon::then(h, &now.eye_to_head[k]);
                // The first read only learns the eye's size; then the crop round the copy on one eye, the eyes in turn.
                let wanted = match whole {
                    None => Some([0, 0, 8, 8]),
                    Some(size) => area(&now, &head_eye(&now.head, eye), eye, size),
                };
                if let Some(wanted) = wanted {
                    let which = if eye == 0 { vr::compositor::Eye::Left } else { vr::compositor::Eye::Right };
                    let before = source.frame_index();
                    if let Ok(p) = reader.read_part(source, which, Some(wanted)) {
                        // The picture is of one frame only when no frame came between asking and reading.
                        let index = before.filter(|i| Some(*i) == source.frame_index());
                        let first = whole.is_none();
                        whole = Some([p.whole[0] as f32, p.whole[1] as f32]);
                        if !first {
                            // The eye VRChat drew this very frame with, when SteamVR says; else the head now.
                            let head = index.and_then(|i| source.frame_timing_of(i)).filter(|t| t.hmd_pose.pose_is_valid).map(|t| t.hmd_pose.device_to_absolute).unwrap_or(now.head);
                            let part = rp::Part { rgba: &p.rgba, width: p.width as usize, height: p.height as usize, from: [p.from[0] as f32, p.from[1] as f32], size: [p.whole[0] as f32, p.whole[1] as f32], guided: now.guided };
                            let mut measured = look_part(part, &now.mirrors[eye], &head_eye(&head, eye), &now.frame, now.unit, now.cover.as_ref());
                            measured.frame_index = index.unwrap_or(0);
                            measured.why = Why::of(measured.covered, now.placed.elapsed());
                            measured.eye = eye as u8;
                            if let Some(dir) = crops.as_ref().filter(|_| cropped < MOST_CROPS) {
                                cropped += 1;
                                let _ = std::fs::create_dir_all(dir);
                                let name = dir.join(format!("{:04}-{}-eye{eye}.png", cropped, measured.frame_index));
                                let _ = image::save_buffer(name, &p.rgba, p.width, p.height, image::ColorType::Rgba8);
                            }
                            crate::calcheck::push(crate::calcheck::Rec::Diff { t: crate::calcheck::now(), element: crate::calcheck::Element::CameraTools, measured });
                            eye = 1 - eye;
                        }
                    }
                }
            }
            std::thread::sleep(EVERY.saturating_sub(began.elapsed()).max(Duration::from_millis(5)));
        }
    }
}

#[cfg(not(windows))]
mod host {
    use super::*;

    /// No eye pictures off Windows: nothing is drawn or read.
    #[derive(Default)]
    pub struct Fiducials;

    impl Fiducials {
        pub fn follow(&mut self, _: &orbiters_openvr::Overlay, _: Option<(Matrix34, f32)>) {}
        pub fn drop_all(&mut self, _: &orbiters_openvr::Overlay) {}
    }

    pub struct Looker;

    impl Looker {
        pub fn start(_: orbiters_openvr::compositor::MirrorSource, _: Option<u32>) -> Self {
            Self
        }
        pub fn aim(&self, _: Option<Aim>) {}
    }
}
