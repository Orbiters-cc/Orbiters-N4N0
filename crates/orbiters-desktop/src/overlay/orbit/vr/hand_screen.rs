//! The hand player in a headset (batch 1214, D1): the video plays here, in the overlay's process, and shows over the avatar's
//! player screen where an eye sees its card ([`crate::hand_player::screen_watch`]); until it is seen (or with an avatar
//! whose screen is not in view), on the left hand, as the screen sits there. What plays is said to N4N0
//! ([`crate::hand_player::said`]): the avatar's screen opens and the people around follow.

use crate::hand_player::said::Said;
use crate::hand_player::{volume_of_slider, Session};
use crate::ipc::N4n0Command;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use std::time::{Duration, Instant};

/// A sighting places the video for this long; then it rests on the hand again until the next one.
const SIGHTING_HOLDS: Duration = Duration::from_millis(1500);
/// How fast the video follows sightings (a share of the way per turn at 90 Hz): sightings come ten times a second.
const FOLLOW: f32 = 0.35;
const SORT_ORDER: u32 = 40;

/// Where it rests on the left hand: above the controller, facing the eyes when the palm is turned up a little.
fn on_hand(width: f32) -> Matrix34 {
    let lift = 0.06 + width / crate::hand_player::quad5::card::ASPECT / 2.0;
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 0.5, 0.866, lift], [0.0, -0.866, 0.5, -0.05]] }
}

pub(super) struct HandScreen {
    handle: Option<vr::OverlayHandle>,
    session: Option<Session>,
    said: Said,
    #[cfg(windows)]
    watch: Option<crate::hand_player::screen_watch::ScreenWatch>,
    /// The last sighting's pose, when, and the pose shown now (eased towards it).
    seen: Option<(Matrix34, Instant)>,
    shown: Option<Matrix34>,
    /// The frame shown last.
    frame: u64,
    visible: bool,
}

impl HandScreen {
    pub(super) fn new() -> Self {
        Self {
            handle: None,
            session: None,
            said: Said::default(),
            #[cfg(windows)]
            watch: None,
            seen: None,
            shown: None,
            frame: 0,
            visible: false,
        }
    }

    pub(super) fn playing(&self) -> bool {
        self.session.is_some()
    }

    /// Plays `video_id` on the hand player.
    pub(super) fn play(&mut self, video_id: &str, title: &str) {
        let volume = self.session.as_ref().map_or(volume_of_slider(0.7), Session::volume);
        self.session = Some(Session::start(video_id, title, 0.0, volume, std::sync::Arc::new(|| {})));
    }

    /// Closes it: the video stops, the avatar's screen closes, the broadcast ends.
    pub(super) fn close(&mut self, overlay: &vr::Overlay, backend: &crate::backend::Ctl) {
        self.session = None;
        if let Some(order) = self.said.close() {
            backend.n4n0(N4n0Command::Player { order });
        }
        self.seen = None;
        self.shown = None;
        if let Some(h) = self.handle.filter(|_| self.visible) {
            let _ = overlay.hide(h);
        }
        self.visible = false;
        #[cfg(windows)]
        if let Some(mut w) = self.watch.take() {
            w.finish();
        }
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle {
            let _ = overlay.destroy(h);
        }
    }

    /// Only at teardown, before the borrowed SteamVR client dies: the eye's reader ends.
    pub(super) fn finish(&mut self) {
        #[cfg(windows)]
        if let Some(mut w) = self.watch.take() {
            w.finish();
        }
    }

    /// A turn: the session advances, what changed is said, the video goes where the screen is.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, left_hand: Option<u32>) {
        let Some(session) = self.session.as_mut() else { return };
        session.poll();
        let hand = cx.snap.n4n0.hand.clone();
        if cx.snap.n4n0.player {
            for order in self.said.orders(&session.video_id, &session.title, &session.state(), Instant::now()) {
                cx.backend.n4n0(N4n0Command::Player { order });
            }
        }
        let size = hand.as_ref().map_or(0, |h| h.size) as usize;
        let width = orbiters_contracts::n4n0::player::WIDTHS.get(size).copied().unwrap_or(0.6);
        if self.handle.is_none() {
            match crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player"), "Orbiters hand player") { // i18n: not shown (a name for SteamVR)
                Ok(h) => {
                    let _ = cx.overlay.set_sort_order(h, SORT_ORDER);
                    let _ = cx.overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, false);
                    self.handle = Some(h);
                }
                Err(_) => return,
            }
        }
        let Some(handle) = self.handle else { return };
        let _ = cx.overlay.set_width_in_meters(handle, width);
        // The eye's reader, while the broadcast's tag is known.
        #[cfg(windows)]
        {
            let tag = hand.as_ref().and_then(|h| h.tag);
            if self.watch.is_none() && tag.is_some() {
                if let Ok(compositor) = cx.steamvr.compositor() {
                    self.watch = Some(crate::hand_player::screen_watch::ScreenWatch::start(
                        compositor.mirror_source(),
                        cx.steamvr.head_pose_source(),
                        cx.steamvr.dxgi_adapter_index(),
                        cx.steamvr.eye_to_head(vr::compositor::Eye::Left),
                        cx.steamvr.projection_raw(vr::compositor::Eye::Left),
                    ));
                }
            }
            if let Some(w) = &self.watch {
                w.aim(tag, width);
                if let Some(s) = w.take() {
                    self.seen = Some((s.world, s.at));
                }
            }
        }
        // Over the screen while it is seen; on the hand otherwise.
        let target = self.seen.filter(|(_, at)| at.elapsed() < SIGHTING_HOLDS).map(|(pose, _)| pose);
        match target {
            Some(pose) => {
                let eased = match self.shown {
                    Some(shown) => ease(&shown, &pose, FOLLOW),
                    None => pose,
                };
                self.shown = Some(eased);
                let _ = cx.overlay.set_transform_absolute(handle, &eased);
            }
            None => {
                self.shown = None;
                match left_hand {
                    Some(device) => {
                        let _ = cx.overlay.set_transform_device_relative(handle, device, &on_hand(width));
                    }
                    None => {
                        if self.visible {
                            let _ = cx.overlay.hide(handle);
                            self.visible = false;
                        }
                        return;
                    }
                }
            }
        }
        if let Some(frame) = session.frame_after(self.frame) {
            self.frame = frame.serial;
            cx.presenter.show(cx.overlay, handle, &frame.rgba, frame.width, frame.height);
            if !self.visible {
                let _ = cx.overlay.show(handle);
                self.visible = true;
            }
        }
    }
}

/// `from` moved `share` of the way to `to` (positions straight, axes blended and made square again).
fn ease(from: &Matrix34, to: &Matrix34, share: f32) -> Matrix34 {
    let mix = |a: f32, b: f32| a + (b - a) * share;
    let mut m = Matrix34 { m: std::array::from_fn(|i| std::array::from_fn(|j| mix(from.m[i][j], to.m[i][j]))) };
    let col = |m: &Matrix34, j: usize| [m.m[0][j], m.m[1][j], m.m[2][j]];
    let norm = |v: [f32; 3]| {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        v.map(|x| x / n)
    };
    let x = norm(col(&m, 0));
    let y0 = col(&m, 1);
    let d = x[0] * y0[0] + x[1] * y0[1] + x[2] * y0[2];
    let y = norm(std::array::from_fn(|i| y0[i] - d * x[i]));
    let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    for i in 0..3 {
        m.m[i][0] = x[i];
        m.m[i][1] = y[i];
        m.m[i][2] = z[i];
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_keeps_the_axes_square_and_gets_there() {
        let a = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        let (c, s) = (0.8f32.cos(), 0.8f32.sin());
        let b = Matrix34 { m: [[c, 0.0, s, 1.0], [0.0, 1.0, 0.0, 2.0], [-s, 0.0, c, 3.0]] };
        let mut m = a;
        for _ in 0..60 {
            m = ease(&m, &b, FOLLOW);
            let col = |j: usize| [m.m[0][j], m.m[1][j], m.m[2][j]];
            for j in 0..3 {
                let v = col(j);
                assert!(((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) - 1.0).abs() < 1e-4);
            }
        }
        for i in 0..3 {
            for j in 0..4 {
                assert!((m.m[i][j] - b.m[i][j]).abs() < 1e-3, "{:?}", m.m);
            }
        }
    }
}
