//! The hand player in a headset (batch 1214, D1): the video plays here, in the overlay's process, and shows over the avatar's
//! player screen where an eye sees its card ([`crate::hand_player::screen_watch`]); until it is seen (or with an avatar
//! whose screen is not in view), on the left hand, as the screen sits there. What plays is said to N4N0
//! ([`crate::hand_player::said`]): the avatar's screen opens and the people around follow.
//!
//! A laser on the screen brings up its controls ([`super::hand_controls`]) over its bottom: the timeline, play or pause,
//! stop, the world's video or ours (the world's stops ours), smaller, larger, the sound and close. A trigger on them is
//! the controls', not VRChat's.

use super::hand_controls::{self, Control, ControlAt, Shows};
use crate::hand_player::said::Said;
use crate::hand_player::{volume_of_slider, Session};
use crate::ipc::N4n0Command;
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space::{self, Quad};
use orbiters_n4n0::hand::PlayerOrder;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use std::time::{Duration, Instant};

/// A sighting places the video for this long; then it rests on the hand again until the next one.
const SIGHTING_HOLDS: Duration = Duration::from_millis(1500);
/// How fast the video follows sightings (a share of the way per turn at 90 Hz): sightings come ten times a second.
const FOLLOW: f32 = 0.35;
const SORT_ORDER: u32 = 40;
/// The controls stay this long after the laser left the screen.
const CONTROLS_LINGER: Duration = Duration::from_millis(1800);
/// They are painted again at most this often while nothing on them changes but the time.
const CONTROLS_EVERY: Duration = Duration::from_millis(200);

/// Where it rests on the left hand: above the controller, facing the eyes when the palm is turned up a little.
fn on_hand(width: f32) -> Matrix34 {
    let lift = 0.06 + width / crate::hand_player::quad5::card::ASPECT / 2.0;
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 0.5, 0.866, lift], [0.0, -0.866, 0.5, -0.05]] }
}

/// The sizes from the smallest: the contract's codes, ordered by width.
fn sizes_by_width() -> Vec<u8> {
    let widths = orbiters_contracts::n4n0::player::WIDTHS;
    let mut codes: Vec<u8> = (0..widths.len() as u8).collect();
    codes.sort_by(|a, b| widths[*a as usize].total_cmp(&widths[*b as usize]));
    codes
}

/// The next size code smaller (`step` -1) or larger (+1) than `code`, if there is one.
pub(super) fn next_size(code: u8, step: i32) -> Option<u8> {
    let order = sizes_by_width();
    let i = order.iter().position(|c| *c == code)? as i32 + step;
    usize::try_from(i).ok().and_then(|i| order.get(i).copied())
}

pub(super) struct HandScreen {
    handle: Option<vr::OverlayHandle>,
    bar: Option<(vr::OverlayHandle, crate::overlay::Canvas)>,
    session: Option<Session>,
    /// The video last played: the world's video stops ours, and ours plays it again.
    last: Option<(String, String)>,
    /// Our own video on the screen (mode B), or the world's (mode A).
    mine: bool,
    open: bool,
    said: Said,
    #[cfg(windows)]
    watch: Option<crate::hand_player::screen_watch::ScreenWatch>,
    /// The last sighting's pose, when, and the pose shown now (eased towards it).
    seen: Option<(Matrix34, Instant)>,
    shown: Option<Matrix34>,
    /// The screen in the room as it was last placed (over the screen, or on the hand), for the laser.
    placed: Option<Matrix34>,
    /// The frame shown last.
    frame: u64,
    visible: bool,
    /// The controls: until when they show, what they showed last and when, the triggers at the last turn.
    controls_until: Option<Instant>,
    painted: Option<(Shows, Instant)>,
    bar_visible: bool,
    triggers_was: [bool; 2],
}

impl HandScreen {
    pub(super) fn new() -> Self {
        Self {
            handle: None,
            bar: None,
            session: None,
            last: None,
            mine: true,
            open: false,
            said: Said::default(),
            #[cfg(windows)]
            watch: None,
            seen: None,
            shown: None,
            placed: None,
            frame: 0,
            visible: false,
            controls_until: None,
            painted: None,
            bar_visible: false,
            triggers_was: [false; 2],
        }
    }

    /// Open: a video plays on it, or the world's shows there with its controls.
    pub(super) fn open(&self) -> bool {
        self.open
    }

    /// Plays `video_id` on the hand player (our own video on the screen).
    pub(super) fn play(&mut self, video_id: &str, title: &str) {
        let volume = self.session.as_ref().map_or(volume_of_slider(0.7), Session::volume);
        self.session = Some(Session::start(video_id, title, 0.0, volume, std::sync::Arc::new(|| {})));
        self.last = Some((video_id.to_string(), title.to_string()));
        self.mine = true;
        self.open = true;
    }

    /// Closes it: the video stops, the avatar's screen closes, the broadcast ends.
    pub(super) fn close(&mut self, overlay: &vr::Overlay, backend: &crate::backend::Ctl) {
        self.session = None;
        self.open = false;
        self.mine = true;
        if let Some(order) = self.said.close() {
            backend.n4n0(N4n0Command::Player { order });
        } else {
            backend.n4n0(N4n0Command::Player { order: PlayerOrder::Close });
        }
        self.seen = None;
        self.shown = None;
        self.placed = None;
        self.hide(overlay);
        self.controls_until = None;
        #[cfg(windows)]
        if let Some(mut w) = self.watch.take() {
            w.finish();
        }
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle.filter(|_| self.visible) {
            let _ = overlay.hide(h);
        }
        self.visible = false;
        if let Some((h, _)) = self.bar.as_ref().filter(|_| self.bar_visible) {
            let _ = overlay.hide(*h);
        }
        self.bar_visible = false;
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        for h in self.handle.into_iter().chain(self.bar.as_ref().map(|(h, _)| *h)) {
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

    /// A turn: the session advances, what changed is said, the video goes where the screen is, a laser on it brings up its
    /// controls. `menus_up`: Orbiters' menus are up, and theirs are the lasers. Returns the lasers to draw on it.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, menus_up: bool) -> [Option<Laser>; 2] {
        if !self.open {
            cx.actions.set_player_block([false; 2]);
            return [None, None];
        }
        if let Some(session) = self.session.as_mut() {
            session.poll();
            if cx.snap.n4n0.player {
                for order in self.said.orders(&session.video_id, &session.title, &session.state(), Instant::now()) {
                    cx.backend.n4n0(N4n0Command::Player { order });
                }
            }
        }
        let hand = cx.snap.n4n0.hand.clone();
        let size = hand.as_ref().map_or(0, |h| h.size);
        let width = orbiters_contracts::n4n0::player::WIDTHS.get(size as usize).copied().unwrap_or(0.6);
        let height = width / crate::hand_player::quad5::card::ASPECT;
        if self.handle.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player"), "Orbiters hand player") else { return [None, None] }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_sort_order(h, SORT_ORDER);
            self.handle = Some(h);
        }
        let Some(handle) = self.handle else { return [None, None] };
        let _ = cx.overlay.set_width_in_meters(handle, width);
        // The eye's reader, while the broadcast's tag is known and our card is on the screen.
        #[cfg(windows)]
        {
            let tag = hand.as_ref().and_then(|h| h.tag).filter(|_| self.mine);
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
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES && poses[d as usize].pose_is_valid));
        // Over the screen while it is seen; on the hand otherwise; with the world's video where it was last.
        let target = self.seen.filter(|(_, at)| at.elapsed() < SIGHTING_HOLDS).map(|(pose, _)| pose);
        match target {
            Some(pose) => {
                let eased = self.shown.map_or(pose, |shown| ease(&shown, &pose, FOLLOW));
                self.shown = Some(eased);
                self.placed = Some(eased);
                let _ = cx.overlay.set_transform_absolute(handle, &eased);
            }
            None if self.mine => {
                self.shown = None;
                if let Some(device) = devices[0] {
                    let local = on_hand(width);
                    let _ = cx.overlay.set_transform_device_relative(handle, device, &local);
                    self.placed = Some(space::compose(&poses[device as usize].device_to_absolute, &local));
                } else if self.visible {
                    let _ = cx.overlay.hide(handle);
                    self.visible = false;
                }
            }
            None => {}
        }
        if self.mine {
            if let Some(frame) = self.session.as_ref().and_then(|s| s.frame_after(self.frame)) {
                self.frame = frame.serial;
                cx.presenter.show(cx.overlay, handle, &frame.rgba, frame.width, frame.height);
                if !self.visible {
                    let _ = cx.overlay.show(handle);
                    self.visible = true;
                }
            }
        } else if self.visible {
            let _ = cx.overlay.hide(handle);
            self.visible = false;
        }
        self.controls(cx, key, menus_up, width, height, size, &poses, devices)
    }

    /// The controls' turn: lasers on the screen, presses on the bar.
    #[allow(clippy::too_many_arguments)]
    fn controls(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, menus_up: bool, width: f32, height: f32, size: u8, poses: &[vr::Pose; vr::MAX_DEVICES], devices: [Option<u32>; 2]) -> [Option<Laser>; 2] {
        let Some(placed) = self.placed.filter(|_| !menus_up) else {
            cx.actions.set_player_block([false; 2]);
            if let Some((h, _)) = self.bar.as_ref().filter(|_| self.bar_visible) {
                let _ = cx.overlay.hide(*h);
                self.bar_visible = false;
            }
            return [None, None];
        };
        let screen = Quad { transform: placed, width, height };
        let bar_h = width * hand_controls::PX[1] as f32 / hand_controls::PX[0] as f32;
        // Over the bottom of the screen, a little in front of it.
        let bar_pose = space::offset(&placed, [0.0, -height / 2.0 + bar_h / 2.0, 0.004]);
        let bar = Quad { transform: bar_pose, width, height: bar_h };
        let lasers = cx.actions.lasers(cx.steamvr, 0.0);
        let now = Instant::now();
        let mut on_bar: [Option<(ControlAt, f32)>; 2] = [None; 2];
        let mut ends: [Option<(space::V3, Matrix34)>; 2] = [None; 2];
        for hand in 0..2 {
            let Some(tip) = lasers[hand] else { continue };
            let (origin, direction) = space::ray(&tip);
            let shown = self.controls_until.is_some_and(|t| t > now);
            if let Some(hit) = bar.hit(origin, direction, 0.0).filter(|_| shown) {
                on_bar[hand] = hand_controls::at(hit.uv);
                ends[hand] = Some((hit.point, bar_pose));
                self.controls_until = Some(now + CONTROLS_LINGER);
            } else if let Some(hit) = screen.hit(origin, direction, 0.0) {
                ends[hand] = Some((hit.point, placed));
                self.controls_until = Some(now + CONTROLS_LINGER);
            }
        }
        let shown = self.controls_until.is_some_and(|t| t > now);
        // The trigger of a hand on the bar is ours from the next read.
        cx.actions.set_player_block(std::array::from_fn(|h| shown && on_bar[h].is_some()));
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        let state = self.session.as_ref().map(Session::state).unwrap_or_default();
        let mut shows = Shows {
            position_s: state.position_s,
            duration_s: state.duration_s,
            live: state.live,
            playing: self.session.as_ref().is_some_and(|s| !s.paused()),
            mine: self.mine,
            volume: self.session.as_ref().map_or(0.7, Session::volume),
            muted: self.session.as_ref().is_some_and(Session::muted),
            can_smaller: next_size(size, -1).is_some(),
            can_larger: next_size(size, 1).is_some(),
            pointed: on_bar.iter().flatten().next().map(|(c, _)| *c),
            pressed: (0..2).any(|h| on_bar[h].is_some() && triggers[h]),
        };
        for h in 0..2 {
            if triggers[h] && !self.triggers_was[h] && cx.actions.blocked_active()[h] {
                if let Some(c) = on_bar[h].and_then(|at| hand_controls::control(at, &shows)) {
                    self.act(c, size, cx.overlay, cx.backend);
                    if !self.open {
                        self.triggers_was = triggers;
                        return [None, None];
                    }
                }
            }
        }
        self.triggers_was = triggers;
        if !shown {
            if let Some((h, _)) = self.bar.as_ref().filter(|_| self.bar_visible) {
                let _ = cx.overlay.hide(*h);
                self.bar_visible = false;
            }
            return [None, None];
        }
        if self.bar.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player-bar"), "Orbiters hand player's controls") else { return [None, None] }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = cx.overlay.set_sort_order(h, SORT_ORDER + 1);
            self.bar = Some((h, crate::overlay::Canvas::new(hand_controls::PX[0], hand_controls::PX[1])));
        }
        let Some((bar_handle, canvas)) = self.bar.as_mut() else { return [None, None] };
        let _ = cx.overlay.set_width_in_meters(*bar_handle, width);
        let _ = cx.overlay.set_transform_absolute(*bar_handle, &bar_pose);
        // Painted when what it shows changed, the time at most five times a second.
        shows.position_s = (shows.position_s * 5.0).floor() / 5.0;
        let due = match &self.painted {
            Some((was, at)) => *was != shows && (was.position_s == shows.position_s || at.elapsed() >= CONTROLS_EVERY),
            None => true,
        };
        if due {
            let pixels = canvas.paint(0.0, |p| hand_controls::paint(p, &shows)).to_vec();
            cx.presenter.show(cx.overlay, *bar_handle, &pixels, hand_controls::PX[0], hand_controls::PX[1]);
            self.painted = Some((shows, now));
        }
        if !self.bar_visible {
            let _ = cx.overlay.show(*bar_handle);
            self.bar_visible = true;
        }
        let head = poses[0].device_to_absolute;
        std::array::from_fn(|h| {
            let ((end, surface), device) = ends[h].zip(devices[h])?;
            Some(Laser { device, grip: poses[device as usize].device_to_absolute, tip: lasers[h]?, eyes: space::position(&head), end, surface, pressed: triggers[h] })
        })
    }

    /// What a press on the controls does.
    fn act(&mut self, control: Control, size: u8, overlay: &vr::Overlay, backend: &crate::backend::Ctl) {
        let say = |order: PlayerOrder| backend.n4n0(N4n0Command::Player { order });
        match control {
            Control::Seek(share) => {
                if let Some(s) = self.session.as_mut() {
                    let d = s.state().duration_s;
                    if d.is_finite() && d > 0.0 {
                        s.seek(f64::from(share) * d);
                    }
                }
            }
            Control::PlayPause => {
                if let Some(s) = self.session.as_mut() {
                    if s.paused() {
                        s.play();
                    } else {
                        s.pause();
                    }
                }
            }
            Control::Stop => {
                if let Some(s) = self.session.as_mut() {
                    s.pause();
                    s.seek(0.0);
                }
            }
            Control::Mode if self.mine => {
                // The world's video: ours stops (as the owner asked: switching to the world's stops what played).
                self.session = None;
                self.mine = false;
                self.seen = None;
                say(PlayerOrder::Mode { mine: false });
            }
            Control::Mode => {
                say(PlayerOrder::Mode { mine: true });
                if let Some((id, title)) = self.last.clone() {
                    self.play(&id, &title);
                }
            }
            Control::Smaller | Control::Larger => {
                if let Some(next) = next_size(size, if control == Control::Smaller { -1 } else { 1 }) {
                    say(PlayerOrder::Size { size: next });
                }
            }
            Control::Mute => {
                if let Some(s) = self.session.as_mut() {
                    let muted = s.muted();
                    s.set_muted(!muted);
                }
            }
            Control::Volume(v) => {
                if let Some(s) = self.session.as_mut() {
                    s.set_muted(false);
                    s.set_volume(volume_of_slider(v));
                }
            }
            Control::Close => self.close(overlay, backend),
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

    #[test]
    fn sizes_step_by_width_and_stop_at_either_end() {
        // WIDTHS [0.6, 0.45, 0.9, 1.3]: from the smallest, codes 1, 0, 2, 3.
        assert_eq!(next_size(0, -1), Some(1));
        assert_eq!(next_size(0, 1), Some(2));
        assert_eq!(next_size(1, -1), None);
        assert_eq!(next_size(3, 1), None);
        assert_eq!(next_size(2, 1), Some(3));
    }
}
