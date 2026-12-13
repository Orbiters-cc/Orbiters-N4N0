//! The avatar's player screen as one eye sees it: a thread reads the compositor's left eye ten times a second while the
//! hand player is open in VR, finds the card carrying the owner's tag ([`super::quad5`]) and places it in the room
//! ([`super::screen_pose`]). The overlay puts the video there. The picture goes no further than the reading of it.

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
    let ds = if whole[0] >= 2400.0 { 8 } else { 4 };
    let found = quad5::find_near_or_far(picture, ds, 4).into_iter().find(|f| f.id == tag)?;
    let tangents = found.corners().map(|[x, y]| mirror.tangent(x / whole[0], y / whole[1]));
    let pose = screen_pose::pose(tangents, width)?;
    (pose.residual <= MOST_RESIDUAL).then(|| (screen_pose::then(eye, &pose.local), pose.residual))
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

    /// What the reader is told: the tag to look for, and the screen's width (both change with the broadcast and the size).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Aim {
        tag: Option<u8>,
        width: f32,
    }

    /// Reads until dropped.
    pub struct ScreenWatch {
        aim: Arc<Mutex<Aim>>,
        seen: Arc<Mutex<Option<Sighting>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl ScreenWatch {
        pub fn start(source: MirrorSource, head: HeadPoseSource, adapter: Option<u32>, eye_to_head: Matrix34, raw: [f32; 4]) -> Self {
            let aim = Arc::new(Mutex::new(Aim::default()));
            let seen = Arc::new(Mutex::new(None));
            let stop = Arc::new(AtomicBool::new(false));
            let (a, s, st) = (aim.clone(), seen.clone(), stop.clone());
            let mirror = Mirror::whole_eye(raw);
            let thread = std::thread::Builder::new()
                .name("hand player screen".into()) // i18n: not shown (thread name)
                .spawn(move || {
                    let Ok(reader) = EyeReader::new(adapter) else { return };
                    while !st.load(Ordering::Relaxed) {
                        let began = Instant::now();
                        let aim = *a.locked();
                        if let (Some(tag), Some(head)) = (aim.tag, head.current()) {
                            if let Ok(picture) = reader.read_part(source, Eye::Left, None) {
                                let luma = Luma::from_rgba(picture.width as usize, picture.height as usize, &picture.rgba);
                                let eye = screen_pose::then(&head, &eye_to_head);
                                let whole = [picture.whole[0] as f32, picture.whole[1] as f32];
                                if let Some((world, _)) = look(&luma, whole, &mirror, &eye, tag, aim.width) {
                                    *s.locked() = Some(Sighting { world, at: began });
                                }
                            }
                        }
                        std::thread::sleep(LOOK_EVERY.saturating_sub(began.elapsed()));
                    }
                })
                .ok();
            Self { aim, seen, stop, thread }
        }

        pub fn aim(&self, tag: Option<u8>, width: f32) {
            *self.aim.locked() = Aim { tag, width };
        }

        /// The newest sighting, once.
        pub fn take(&self) -> Option<Sighting> {
            self.seen.locked().take()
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
    }
}
