//! Avatars' player screens as one eye sees them: a thread reads the compositor's left eye ten times a second while a
//! hand player's screen is looked for in VR (ours, or those of the people around), finds the cards carrying their tags
//! ([`super::quad5`]) and places them in the room ([`super::screen_pose`]). The overlay puts the videos there. The
//! picture goes no further than the reading of it.

use super::quad5::{self, Luma};
use super::screen_pose;
use crate::overlay::orbit::camera_track::Mirror;
use orbiters_openvr::Matrix34;
use std::time::Instant;

/// A sighting: the screen's centre and turn in the room, when the picture was read.
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    pub world: Matrix34,
    pub at: Instant,
}

/// How far a sighting may stray from a rigid rectangle and still place the video (tangent units: about 0.6° at the eye).
pub const MOST_RESIDUAL: f32 = 0.01;

/// The card with tag `tag` on a picture `whole` pixels big covering `mirror` of the eye, which was at `eye` (the room's
/// space) when it was drawn; `width` meters wide. Its pose in the room, if it is there and reads as a rigid card.
pub fn look(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, tag: u8, width: f32) -> Option<(Matrix34, f32)> {
    look_all(picture, whole, mirror, eye, &[(tag, width)]).into_iter().next().map(|(_, world, residual)| (world, residual))
}

/// [`look`] for several cards at once: each `(tag, width)` of `aims` found, with its pose and residual.
pub fn look_all(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[(u8, f32)]) -> Vec<(u8, Matrix34, f32)> {
    let ds = if whole[0] >= 2400.0 { 8 } else { 4 };
    let mut seen: Vec<(u8, Matrix34, f32)> = Vec::new();
    for found in quad5::find_near_or_far(picture, ds, 4) {
        let Some(&(tag, width)) = aims.iter().find(|(tag, _)| *tag == found.id) else { continue };
        if seen.iter().any(|(t, ..)| *t == tag) {
            continue;
        }
        let tangents = found.corners().map(|[x, y]| mirror.tangent(x / whole[0], y / whole[1]));
        if let Some(pose) = screen_pose::pose(tangents, width).filter(|p| p.residual <= MOST_RESIDUAL) {
            seen.push((tag, screen_pose::then(eye, &pose.local), pose.residual));
        }
    }
    seen
}

#[cfg(windows)]
pub use reader::ScreenWatch;

#[cfg(windows)]
mod reader {
    use super::*;
    use orbiters_core::locks::*;
    use orbiters_openvr::compositor::{Eye, MirrorSource};
    use orbiters_openvr::mirror::EyeReader;
    use orbiters_openvr::HeadPoseSource;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const LOOK_EVERY: Duration = Duration::from_millis(100);

    /// Reads until dropped.
    pub struct ScreenWatch {
        /// The tags looked for, each with its screen's width (they change with the broadcasts and their sizes).
        aim: Arc<Mutex<Vec<(u8, f32)>>>,
        seen: Arc<Mutex<Vec<(u8, Sighting)>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl ScreenWatch {
        pub fn start(source: MirrorSource, head: HeadPoseSource, adapter: Option<u32>, eye_to_head: Matrix34, raw: [f32; 4]) -> Self {
            let aim = Arc::new(Mutex::new(Vec::new()));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (a, s, st) = (aim.clone(), seen.clone(), stop.clone());
            let mirror = Mirror::whole_eye(raw);
            let thread = std::thread::Builder::new()
                .name("hand player screen".into()) // i18n: not shown (thread name)
                .spawn(move || {
                    let Ok(reader) = EyeReader::new(adapter) else { return };
                    while !st.load(Ordering::Relaxed) {
                        let began = Instant::now();
                        let aim = a.locked().clone();
                        if let (false, Some(head)) = (aim.is_empty(), head.current()) {
                            if let Ok(picture) = reader.read_part(source, Eye::Left, None) {
                                let luma = Luma::from_rgba(picture.width as usize, picture.height as usize, &picture.rgba);
                                let eye = screen_pose::then(&head, &eye_to_head);
                                let whole = [picture.whole[0] as f32, picture.whole[1] as f32];
                                let found = look_all(&luma, whole, &mirror, &eye, &aim);
                                if !found.is_empty() {
                                    let mut seen = s.locked();
                                    for (tag, world, _) in found {
                                        seen.retain(|(t, _)| *t != tag);
                                        seen.push((tag, Sighting { world, at: began }));
                                    }
                                }
                            }
                        }
                        std::thread::sleep(LOOK_EVERY.saturating_sub(began.elapsed()));
                    }
                })
                .ok();
            Self { aim, seen, stop, thread }
        }

        /// The cards to look for: none, and the eye is not read.
        pub fn aim(&self, tags: &[(u8, f32)]) {
            let mut aim = self.aim.locked();
            if *aim != tags {
                *aim = tags.to_vec();
            }
        }

        /// The newest sighting of each card, once.
        pub fn take(&self) -> Vec<(u8, Sighting)> {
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
        let all = look_all(&picture, [size as f32; 2], &mirror, &eye, &[(7, 0.9), (42, width)]);
        assert_eq!(all.iter().map(|(t, ..)| *t).collect::<Vec<_>>(), [42]);
    }
}
