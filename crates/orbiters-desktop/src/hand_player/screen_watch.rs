//! Find the player in VRChat's own window. The compositor mirror includes overlays,
//! so it is only a fallback for an uncovered, positively identified tag.
//! No image leaves this worker.

use super::quad5::{self, Homography, Luma};
use super::screen_pose;
use crate::overlay::orbit::camera_track::Mirror;
use orbiters_openvr::Matrix34;
use std::time::Instant;

/// The key of the card that says the world shares no video picture (a broadcast's key is its 8-bit tag).
pub const NO_WORLD_VIDEO: u16 = 0x100;

/// A card to look for: its key (a broadcast's tag, or [`NO_WORLD_VIDEO`]), its screen's width in meters, and where it was
/// last placed in the room, if it was (it is then followed by its corner marks when its tag does not show).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub key: u16,
    pub width: f32,
    pub prior: Option<Matrix34>,
}

/// A sighting: the screen's centre and turn in the room, when the picture was read; whether the head held still while it
/// was drawn (a moving one places it by as much as it turned meanwhile); the hands as they were then, each with whether
/// it held still.
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    pub width: f32,
    pub world: Matrix34,
    pub at: Instant,
    pub steady: bool,
    pub room: Option<[f32; 3]>,
    pub hands: [Option<(Matrix34, bool)>; 2],
}

/// How far a sighting may stray from a rigid rectangle and still place the video (tangent units: about 0.6° at the eye).
pub const MOST_RESIDUAL: f32 = 0.01;
/// A card followed by its corners is taken only this near where it was (a hand's move between two reads, and more).
pub const TRACK_MOST_M: f32 = 0.35;
pub const TRACK_MOST_DEG: f32 = 35.0;

/// The card's corners (top-left, top-right, bottom-right, bottom-left) in the room, `width` wide, placed at `pose`.
fn corners_in_room(pose: &Matrix34, width: f32) -> [[f32; 3]; 4] {
    let h = width / quad5::card::ASPECT;
    [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]]
        .map(|[x, y]| std::array::from_fn(|i| pose.m[i][0] * x + pose.m[i][1] * y + pose.m[i][3]))
}

/// Where a point of the room lands on the picture (pixels), the eye at `eye`; `None` behind it.
fn on_picture(p: [f32; 3], eye: &Matrix34, mirror: &Mirror, whole: [f32; 2]) -> Option<[f64; 2]> {
    let d: [f32; 3] = std::array::from_fn(|i| p[i] - eye.m[i][3]);
    // Into the eye's axes (the transpose of its turn).
    let local: [f32; 3] = std::array::from_fn(|j| (0..3).map(|i| eye.m[i][j] * d[i]).sum());
    if local[2] > -0.02 {
        return None;
    }
    let t = [local[0] / -local[2], -local[1] / -local[2]];
    Some([f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * whole[0]), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * whole[1])])
}

/// How far apart two poses are: meters between their centres, degrees between their turns.
pub fn apart(a: &Matrix34, b: &Matrix34) -> (f32, f32) {
    let d = ((0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>()).sqrt();
    let trace: f32 = (0..3).map(|j| (0..3).map(|i| a.m[i][j] * b.m[i][j]).sum::<f32>()).sum();
    (d, ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees())
}

/// The card with tag `tag` on a picture `whole` pixels big covering `mirror` of the eye, which was at `eye` (the room's
/// space) when it was drawn; `width` meters wide. Its pose in the room, if it is there and reads as a rigid card.
pub fn look(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, tag: u8, width: f32) -> Option<(Matrix34, f32)> {
    look_all(picture, whole, mirror, eye, &[Aim { key: u16::from(tag), width, prior: None }]).into_iter().next().map(|(_, world, residual)| (world, residual))
}

/// [`look`] for several cards at once: each of `aims` found, with its pose and residual; a card whose tag does not show
/// is followed by its corners from its prior place.
pub fn look_all(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim]) -> Vec<(u16, Matrix34, f32)> {
    let ds = if whole[0] >= 2400.0 { 8 } else { 4 };
    let mut seen: Vec<(u16, Matrix34, f32)> = Vec::new();
    let place = |found: &quad5::Found, width: f32| {
        let tangents = found.corners().map(|[x, y]| mirror.tangent(x / whole[0], y / whole[1]));
        screen_pose::pose(tangents, width).filter(|p| p.residual <= MOST_RESIDUAL).map(|pose| (screen_pose::then(eye, &pose.local), pose.residual))
    };
    for found in quad5::find_near_or_far(picture, ds, 4) {
        let key = if found.no_world_video { NO_WORLD_VIDEO } else { u16::from(found.id) };
        let Some(aim) = aims.iter().find(|a| a.key == key) else { continue };
        if seen.iter().any(|(k, ..)| *k == key) {
            continue;
        }
        if let Some((world, residual)) = place(&found, aim.width) {
            seen.push((key, world, residual));
        }
    }
    for aim in aims {
        let Some(prior) = aim.prior.filter(|_| !seen.iter().any(|(k, ..)| *k == aim.key)) else { continue };
        let Some(corners) = corners_in_room(&prior, aim.width).into_iter().map(|p| on_picture(p, eye, mirror, whole)).collect::<Option<Vec<_>>>() else { continue };
        let Some(card) = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners) else { continue };
        // Reach: a fifth of the card's height on the picture, at least 12 pixels.
        let tall = ((corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]) as f32).max(1.0);
        let Some(found) = quad5::track(picture, &card, (aim.key & 0xFF) as u8, (tall * 0.2).max(12.0)) else { continue };
        if let Some((world, residual)) = place(&found, aim.width) {
            let (d, deg) = apart(&world, &prior);
            if d <= TRACK_MOST_M && deg <= TRACK_MOST_DEG {
                seen.push((aim.key, world, residual));
            }
        }
    }
    seen
}

/// Fit an axis-aligned crop directly from a card visible in both pictures before
/// playback covers it. Window coordinates are normalized, eye coordinates tangents.
/// Keep the camera tune as the initial estimate if either picture lacks the tag.
fn fit_crop(window: [[f32; 2]; 4], eye: [[f32; 2]; 4], initial: &Mirror) -> Option<Mirror> {
    let mut fitted = Mirror { from: [0.; 2], spans: [0.; 2] };
    for axis in 0..2 {
        let w = window.iter().map(|p| p[axis]).sum::<f32>() * 0.25;
        let e = eye.iter().map(|p| p[axis]).sum::<f32>() * 0.25;
        let variance = window.iter().map(|p| (p[axis] - w).powi(2)).sum::<f32>();
        if variance < 0.01 { return None; }
        let cov = window.iter().zip(eye).map(|(p, q)| (p[axis] - w) * (q[axis] - e)).sum::<f32>();
        let scale = cov / variance;
        if !(0.65..=1.45).contains(&(scale / initial.spans[axis])) { return None; }
        fitted.spans[axis] = scale;
        fitted.from[axis] = e - scale * w;
        if (window.iter().zip(eye)).any(|(p, q)| (fitted.from[axis] + p[axis] * scale - q[axis]).abs() > 0.006) {
            return None;
        }
    }
    let ratio = fitted.spans[0] * initial.spans[1] / (fitted.spans[1] * initial.spans[0]);
    ((ratio - 1.).abs() < 0.035).then_some(fitted)
}

#[cfg(windows)]
pub use reader::ScreenWatch;

#[cfg(windows)]
mod reader {
    use super::*;
    use orbiters_core::locks::*;
    use orbiters_openvr::compositor::{Eye, MirrorSource};
    use orbiters_openvr::mirror::EyeReader;
    use orbiters_openvr::{HeadPoseSource, Pose, MAX_DEVICES};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const LOOK_EVERY: Duration = Duration::from_millis(50);
    /// When VRChat drew the picture read, before it is read: from 130 ms to 10 ms, 88 ms the middle (`camera_reposition`'s
    /// DRAWN_*, measured in the sandbox).
    const DRAWN_EARLIEST_S: f32 = 0.130;
    const DRAWN_MID_S: f32 = 0.088;
    const DRAWN_LATEST_S: f32 = 0.010;
    /// Held still over that window: the head (it places the card), and a hand (it may carry it).
    const HEAD_STILL_DEG: f32 = 2.5;
    const HEAD_STILL_M: f32 = 0.02;
    const HAND_STILL_DEG: f32 = 3.0;
    const HAND_STILL_M: f32 = 0.015;

    /// Reads until dropped.
    pub struct ScreenWatch {
        /// The cards looked for, and the hands' device indices (they change with the broadcasts, sizes and controllers).
        aim: Arc<Mutex<(Vec<Aim>, [Option<u32>; 2])>>,
        seen: Arc<Mutex<Vec<(u16, Sighting)>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    fn still(a: &Pose, b: &Pose, most_deg: f32, most_m: f32) -> bool {
        a.pose_is_valid && b.pose_is_valid && {
            let (d, deg) = apart(&a.device_to_absolute, &b.device_to_absolute);
            d <= most_m && deg <= most_deg
        }
    }

    /// A client-area capture excludes SteamVR overlays even when another window covers the game.
    /// Drain the frame pool, discard stale/minimized frames, and never read desktop pixels.
    #[derive(Default)]
    struct Window {
        frames: Option<crate::overlay::orbit::camera_frames::imp::Frames>,
        tried: Option<Instant>,
        last: u64,
    }

    impl Window {
        fn read(&mut self, reader: &EyeReader, now: Instant) -> Option<(Luma, [f32; 2], Instant, &[u8], usize)> {
            use crate::overlay::orbit::camera_frames::imp::Frames;
            if self.frames.as_ref().is_some_and(|f| !f.alive()) {
                self.frames = None;
            }
            if self.frames.is_none() && self.tried.is_none_or(|t| now.duration_since(t) > Duration::from_secs(3)) {
                self.tried = Some(now);
                let (device, context) = reader.device();
                match Frames::open_on(Some((device.clone(), context.clone()))) {
                    Ok(f) => self.frames = Some(f),
                    Err(e) => crate::overlay::vr_log::line(&format!("hand player: window capture unavailable: {e}")), // i18n: not shown (diagnostics)
                }
            }
            let frames = self.frames.as_mut()?;
            let earliest = orbiters_core::clock::now_ns().saturating_sub(95_000_000).max(self.last + 1);
            let (bgra, _, _, stride, left, top, [w, h]) = frames.next_since(earliest)?;
            let (w, h) = (w as usize, h as usize);
            if w < 64 || h < 64 { return None; }
            let mut luma = Luma::new(w, h);
            for (y, dst) in luma.pixels.chunks_exact_mut(w).enumerate() {
                let start = (top as usize + y) * stride + left as usize * 4;
                for (p, src) in dst.iter_mut().zip(bgra.get(start..start + w * 4)?.chunks_exact(4)) {
                    *p = ((54 * u32::from(src[2]) + 183 * u32::from(src[1]) + 19 * u32::from(src[0])) >> 8) as u8;
                }
            }
            let ns = frames.captured_ns;
            self.last = ns;
            let age = Duration::from_nanos(orbiters_core::clock::now_ns().saturating_sub(ns));
            if age > Duration::from_millis(95) { return None; }
            let start = top as usize * stride + left as usize * 4;
            Some((luma, [w as f32, h as f32], Instant::now().checked_sub(age)?, bgra.get(start..)?, stride))
        }
    }

    /// Reject a turn that returned to its starting pose between the end samples too.
    fn stable(early: &Pose, mid: &Pose, late: &Pose, deg: f32, m: f32) -> bool {
        still(early, late, deg, m) && still(early, mid, deg, m) && still(mid, late, deg, m)
    }

    impl ScreenWatch {
        pub fn start(source: MirrorSource, head: HeadPoseSource, adapter: Option<u32>, eye_to_head: Matrix34, raw: [f32; 4], share: f32, moved: [f32; 2]) -> Self {
            let aim = Arc::new(Mutex::new((Vec::<Aim>::new(), [None::<u32>; 2])));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (a, s, st) = (aim.clone(), seen.clone(), stop.clone());
            let mirror = Mirror::whole_eye(raw);
            let thread = std::thread::Builder::new()
                .name("hand player screen".into()) // i18n: not shown (thread name)
                .spawn(move || {
                    let Ok(reader) = EyeReader::new(adapter) else { return };
                    let mut early = [Pose::default(); MAX_DEVICES];
                    let mut mid = [Pose::default(); MAX_DEVICES];
                    let mut late = [Pose::default(); MAX_DEVICES];
                    let mut window = Window::default();
                    let mut calibrated = None::<([f32; 2], Mirror)>;
                    let mut trying_since = None::<Instant>;
                    let mut last_log = None::<Instant>;
                    let mut last_eye = None::<Instant>;
                    let mut idle = None::<Instant>;
                    while !st.load(Ordering::Relaxed) {
                        let began = Instant::now();
                        let (aims, hands) = a.locked().clone();
                        if aims.is_empty() {
                            trying_since = None;
                            if idle.get_or_insert(began).elapsed() > Duration::from_secs(2) {
                                window = Window::default();
                            }
                        } else {
                            idle = None;
                            let mut found = Vec::new();
                            let mut rooms = Vec::new();
                            let project = |key, world: &Matrix34, whole, crop: &Mirror, eye: &Matrix34| {
                                let width = aims.iter().find(|a| a.key == key)?.width;
                                let mut corners = [[0.0; 2]; 4];
                                for (out, corner) in corners.iter_mut().zip(corners_in_room(world, width)) {
                                    *out = on_picture(corner, eye, crop, whole)?.map(|v| v as f32);
                                }
                                Some(corners)
                            };
                            let mut source_name = "window";
                            let mut captured = began;
                            let mut read_poses = |at: Instant, mid_s: f32| {
                                let read = |out: &mut [Pose; MAX_DEVICES], ago: f32| head.poses_at(-(ago + at.elapsed().as_secs_f32()), out);
                                if read(&mut early, DRAWN_EARLIEST_S) && read(&mut mid, mid_s) && read(&mut late, DRAWN_LATEST_S) && mid[0].pose_is_valid {
                                    Some((screen_pose::then(&mid[0].device_to_absolute, &eye_to_head),
                                        stable(&early[0], &mid[0], &late[0], HEAD_STILL_DEG, HEAD_STILL_M),
                                        hands.map(|d| {
                                            let d = d? as usize;
                                            (d < MAX_DEVICES && mid[d].pose_is_valid).then(|| (mid[d].device_to_absolute, stable(&early[d], &mid[d], &late[d], HAND_STILL_DEG, HAND_STILL_M)))
                                        })))
                                } else { None }
                            };
                            let mut poses = None;
                            if let Some((luma, whole, at, bgra, stride)) = window.read(&reader, began) {
                                let initial = Mirror::window(raw, whole[0] / whole[1], share, moved);
                                poses = read_poses(at, 0.045);
                                if let Some((eye, steady, ..)) = poses {
                                    captured = at;
                                    if calibrated.as_ref().is_some_and(|(size, _)| *size != whole) {
                                        calibrated = None;
                                    }
                                    if calibrated.is_none() && steady && aims.iter().any(|a| a.prior.is_none()) {
                                        let cards = quad5::find_near_or_far(&luma, if whole[0] >= 2400. { 8 } else { 4 }, 4);
                                        let pair = cards.iter().find(|f| aims.iter().any(|a| a.key == if f.no_world_video { NO_WORLD_VIDEO } else { u16::from(f.id) }));
                                        if let Some(card) = pair {
                                            if let Ok(picture) = reader.read_part(source, Eye::Left, None) {
                                                last_eye = Some(began);
                                                let (w, h) = (picture.width, picture.height);
                                                let image = Luma::from_rgba(w as usize, h as usize, &picture.rgba);
                                                let tags = quad5::find_near_or_far(&image, if w >= 2400 { 8 } else { 4 }, 4);
                                                if let Some(other) = tags.iter().find(|f| f.id == card.id && f.no_world_video == card.no_world_video) {
                                                    let client = card.corners().map(|[x, y]| [x / whole[0], y / whole[1]]);
                                                    let tangents = other.corners().map(|[x, y]| mirror.tangent(x / w as f32, y / h as f32));
                                                    calibrated = fit_crop(client, tangents, &initial).map(|m| (whole, m));
                                                }
                                            }
                                        }
                                    }
                                    let crop = calibrated.as_ref().map_or(&initial, |(_, crop)| crop);
                                    found = look_all(&luma, whole, crop, &eye, &aims);
                                    for (key, world, _) in &found {
                                        let room = project(*key, world, whole, crop, &eye).and_then(|corners| {
                                            super::super::light::sample_strided(bgra, whole[0] as usize, whole[1] as usize, stride, corners)
                                                .map(|[b, g, r]| [r, g, b])
                                        });
                                        rooms.push(room);
                                    }
                                }
                            }
                            // When the window is gone, stale or cropped, only a decoded tag in the
                            // mirror can place a screen. Never fit a movie's bright spots to a prior.
                            if found.is_empty() && trying_since.get_or_insert(began).elapsed() >= Duration::from_millis(100)
                                && last_eye.is_none_or(|t| began.duration_since(t) >= Duration::from_millis(200)) {
                                last_eye = Some(began);
                                source_name = "mirror";
                                if let Ok(picture) = reader.read_part(source, Eye::Left, None) {
                                    captured = began;
                                    poses = read_poses(began, DRAWN_MID_S);
                                    if let Some((eye, ..)) = poses {
                                        let luma = Luma::from_rgba(picture.width as usize, picture.height as usize, &picture.rgba);
                                        let whole = [picture.whole[0] as f32, picture.whole[1] as f32];
                                        let tags: Vec<_> = aims.iter().map(|a| Aim { prior: None, ..*a }).collect();
                                        found = look_all(&luma, whole, &mirror, &eye, &tags);
                                        for (key, world, _) in &found {
                                            rooms.push(project(*key, world, whole, &mirror, &eye).and_then(|corners| {
                                                super::super::light::sample(&picture.rgba, picture.width as usize, picture.height as usize, corners)
                                            }));
                                        }
                                    }
                                }
                            }
                            if last_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                                last_log = Some(began);
                                crate::overlay::vr_log::line(&format!("hand player: {source_name} {} of {}, age {} ms, read and solve {} ms, crop measured {}", found.len(), aims.len(), captured.elapsed().as_millis(), began.elapsed().as_millis(), calibrated.is_some())); // i18n: not shown (diagnostics)
                            }
                            if let Some((_, steady, hands)) = poses {
                                let mut seen = s.locked();
                                for ((key, world, _), room) in found.into_iter().zip(rooms) {
                                    let Some(aim) = aims.iter().find(|a| a.key == key) else { continue };
                                    seen.retain(|(k, _)| *k != key);
                                    seen.push((key, Sighting { width: aim.width, world, at: captured, steady, hands, room }));
                                }
                            }
                        }
                        std::thread::sleep(LOOK_EVERY.saturating_sub(began.elapsed()));
                    }
                })
                .ok();
            Self { aim, seen, stop, thread }
        }

        /// The cards to look for (none, and the eye is not read), and the hands' devices.
        pub fn aim(&self, aims: &[Aim], hands: [Option<u32>; 2]) {
            let mut aim = self.aim.locked();
            if aim.0 != aims || aim.1 != hands {
                *aim = (aims.to_vec(), hands);
            }
        }

        /// The newest sighting of each card, once.
        pub fn take(&self) -> Vec<(u16, Sighting)> {
            std::mem::take(&mut *self.seen.locked())
        }

        /// Only during teardown (before the borrowed SteamVR client dies).
        pub fn finish(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Drop for ScreenWatch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_crop_uses_the_same_card_as_the_eye_and_rejects_mismatches() {
        let raw = [-1.25, 1.15, -1.2, 1.1];
        let initial = Mirror::window(raw, 1.6, 0.716, [0.; 2]);
        let actual = Mirror::window(raw, 1.6, 0.81, [0.03, -0.02]);
        let client = [[0.1, 0.17], [0.78, 0.13], [0.8, 0.82], [0.13, 0.9]];
        let mut tangents = client.map(|[x, y]| actual.tangent(x, y));
        let fit = fit_crop(client, tangents, &initial).unwrap();
        for i in 0..2 {
            assert!((fit.from[i] - actual.from[i]).abs() < 1e-5);
            assert!((fit.spans[i] - actual.spans[i]).abs() < 1e-5);
        }
        tangents[0][1] += 0.1;
        assert!(fit_crop(client, tangents, &initial).is_none());
    }
    use crate::hand_player::quad5::{card, Homography};

    fn turned(yaw: f32, at: [f32; 3]) -> Matrix34 {
        let (c, s) = (yaw.cos(), yaw.sin());
        Matrix34 { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
    }

    #[test]
    fn the_owner_s_card_on_an_eye_picture_is_placed_in_the_room() {
        // A 1600 x 1600 eye of about 100° each way; the eye 1.6 m up, turned a little; the card 0.6 m wide, 0.8 m ahead.
        let (size, raw) = (1600usize, [-1.2f32, 1.2, -1.2, 1.2]);
        let mirror = Mirror::whole_eye(raw);
        let eye = turned(0.3, [0.5, 1.6, 0.2]);
        let local = turned(-0.35, [0.05, -0.1, -0.8]);
        let width = 0.6;
        let h = width / card::ASPECT;
        // The card's corners on the picture.
        let corners = [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]].map(|[x, y]| {
            let v: [f32; 3] = std::array::from_fn(|i| local.m[i][0] * x + local.m[i][1] * y + local.m[i][3]);
            let t = [v[0] / -v[2], -v[1] / -v[2]];
            [f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * size as f32), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * size as f32)]
        });
        let place = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners).unwrap();
        let mut picture = Luma::new(size, size);
        picture.pixels.fill(118);
        quad5::draw_card(&mut picture, &place, Some(42), None);
        let (world, residual) = look(&picture, [size as f32; 2], &mirror, &eye, 42, width).expect("found and placed");
        let truth = screen_pose::then(&eye, &local);
        for i in 0..3 {
            assert!((world.m[i][3] - truth.m[i][3]).abs() < 0.02, "centre {:?} against {:?} (residual {residual})", world.m, truth.m);
            for j in 0..3 {
                assert!((world.m[i][j] - truth.m[i][j]).abs() < 0.05, "turn {:?} against {:?}", world.m, truth.m);
            }
        }
        // Another broadcast's card is not the owner's.
        assert!(look(&picture, [size as f32; 2], &mirror, &eye, 43, width).is_none());
        // Looked for among others, it is found under its own tag only.
        let aims = [Aim { key: 7, width: 0.9, prior: None }, Aim { key: 42, width, prior: None }];
        let all = look_all(&picture, [size as f32; 2], &mirror, &eye, &aims);
        assert_eq!(all.iter().map(|(t, ..)| *t).collect::<Vec<_>>(), [42]);
    }

    /// Batch 1216 ([24]): our video over the card, a hole left at each corner mark. Its tag hidden, the card is followed from
    /// where it was last placed (3 cm and 4° off) and placed again where it is, within 1.5 cm; with no prior it is not found.
    /// A look-alike of the fifth mark in the video does not bend it (it did in the sandbox: no sighting but in peeks).
    #[test]
    fn under_our_video_a_card_followed_is_placed_again_by_its_corners() {
        let (size, raw) = (1600usize, [-1.2f32, 1.2, -1.2, 1.2]);
        let mirror = Mirror::whole_eye(raw);
        let eye = turned(0.3, [0.5, 1.6, 0.2]);
        let local = turned(-0.3, [0.05, -0.1, -0.7]);
        let width = 0.6;
        let h = width / card::ASPECT;
        let corners = [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]].map(|[x, y]| {
            let v: [f32; 3] = std::array::from_fn(|i| local.m[i][0] * x + local.m[i][1] * y + local.m[i][3]);
            let t = [v[0] / -v[2], -v[1] / -v[2]];
            [f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * size as f32), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * size as f32)]
        });
        let place = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners).unwrap();
        let back = Homography::from_points(&corners, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).unwrap();
        let mut picture = Luma::new(size, size);
        picture.pixels.fill(118);
        quad5::draw_card(&mut picture, &place, Some(42), None);
        // The video: stripes of every shade, but for the holes (0.11 card heights round each corner mark).
        for y in 0..size {
            for x in 0..size {
                let [u, v] = back.apply([x as f64 + 0.5, y as f64 + 0.5]);
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                let hole = card::MARKS[..4].iter().any(|m| ((u - f64::from(m[0])) * f64::from(card::ASPECT)).hypot(v - f64::from(m[1])) < 0.11_f64);
                if !hole {
                    picture.pixels[y * size + x] = ((x / 9 + y / 13) % 7 * 36) as u8;
                    // In the video, a bright spot ringed by dark a little below the fifth mark: it looks like the mark.
                    let lookalike = ((u - f64::from(card::MARKS[4][0])) * f64::from(card::ASPECT)).hypot(v - f64::from(card::MARKS[4][1]) - 0.12);
                    if lookalike < f64::from(card::MOAT_R) {
                        picture.pixels[y * size + x] = if lookalike < f64::from(card::MARK_R) { 235 } else { 8 };
                    }
                }
            }
        }
        let truth = screen_pose::then(&eye, &local);
        assert!(look(&picture, [size as f32; 2], &mirror, &eye, 42, width).is_none(), "the tag is under the video");
        let off = screen_pose::then(&truth, &Matrix34 { m: [[0.9976, 0.0, 0.0698, 0.03], [0.0, 1.0, 0.0, 0.01], [-0.0698, 0.0, 0.9976, 0.0]] });
        let found = look_all(&picture, [size as f32; 2], &mirror, &eye, &[Aim { key: 42, width, prior: Some(off) }]);
        let (_, world, _) = found.first().expect("followed by its corners");
        let (d, deg) = apart(world, &truth);
        assert!(d < 0.015 && deg < 2.0, "{d} m, {deg}°");
    }
}
