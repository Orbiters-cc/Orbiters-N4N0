//! The hand player in a headset (batch 1214, D1): the video plays here, in the overlay's process, and shows over the avatar's
//! player screen where an eye sees its card ([`crate::hand_player::screen_watch`]); until it is seen (or with an avatar
//! whose screen is not in view), on the left hand, as the screen sits there. What plays is said to N4N0
//! ([`crate::hand_player::said`]): the avatar's screen opens and the people around follow.
//!
//! A laser on the screen brings up its controls ([`super::hand_controls`]) over its bottom: the timeline, play or pause,
//! stop, the world's video or ours (the world's stops ours), smaller, larger, the sound and close. A trigger on them is
//! the controls', not VRChat's.

use super::hand_controls::{Bar, Control, Shows};
use super::hand_eyes::Eyes;
use crate::hand_player::said::Said;
use crate::hand_player::{slider_of_volume, volume_of_slider, Session};
use crate::ipc::N4n0Command;
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space;
use orbiters_n4n0::hand::PlayerOrder;
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// A sighting places the video for this long; then it rests on the hand again until the next one.
pub(super) const SIGHTING_HOLDS: Duration = Duration::from_millis(1500);
/// How fast the video follows sightings (a share of the way per turn at 90 Hz): sightings come ten times a second.
pub(super) const FOLLOW: f32 = 0.35;
const SORT_ORDER: u32 = 40;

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

/// Where the screen is while our own video covers its card: the eye reads the headset's picture with our overlays in it,
/// so once the video is over the card it is not seen again. The room's place, or the carrying hand's (the avatar's latch
/// says which hand holds it: the screen follows that hand).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rest {
    Room(Matrix34),
    /// The hand (0 left, 1 right) and the screen's pose in its space.
    Hand(usize, Matrix34),
}

impl Rest {
    /// The screen at `pose`, carried by `carrier` (the hand and its pose now) or standing in the room.
    pub(super) fn at(pose: &Matrix34, carrier: Option<(usize, Matrix34)>) -> Self {
        match carrier {
            Some((h, hand)) => Rest::Hand(h, space::compose(&space::inverse(&hand), pose)),
            None => Rest::Room(*pose),
        }
    }

    /// Where it is now, given the hands' poses (none when the carrying hand is not tracked).
    pub(super) fn pose(&self, hands: [Option<Matrix34>; 2]) -> Option<Matrix34> {
        match self {
            Rest::Room(p) => Some(*p),
            Rest::Hand(h, local) => hands[*h].map(|hand| space::compose(&hand, local)),
        }
    }
}

/// The hand that alone carries the screen (both hands stretch it, neither leaves it in the room).
pub(super) fn carrier(held: [bool; 2]) -> Option<usize> {
    match held {
        [true, false] => Some(0),
        [false, true] => Some(1),
        _ => None,
    }
}

pub(super) struct HandScreen {
    handle: Option<vr::OverlayHandle>,
    bar: Bar,
    session: Option<Session>,
    /// The video last played: the world's video stops ours, and ours plays it again.
    last: Option<(String, String)>,
    /// Our own video on the screen (mode B), or the world's (mode A).
    mine: bool,
    open: bool,
    said: Said,
    /// The last sighting's pose, when, and the pose shown now (eased towards it).
    seen: Option<(Matrix34, Instant)>,
    shown: Option<Matrix34>,
    /// Where the screen is while our video covers its card ([`Rest`]), and the hand that carried it at the last turn.
    rest: Option<Rest>,
    carried_by: Option<usize>,
    /// The screen in the room as it was last placed (over the screen, or on the hand), for the laser.
    placed: Option<Matrix34>,
    /// The frame shown last.
    frame: u64,
    visible: bool,
    /// A press asked by the VR sandbox's inlet (`hand <control>`), done at the next turn.
    asked: Option<Control>,
    /// Over its screen at the last turn (for the log's line when that changes).
    over_screen: bool,
}

/// A control named by the VR sandbox's inlet: `show` (the bar only), `seek 0.5`, `playpause`, `stop`, `mode`, `smaller`,
/// `larger`, `mute`, `volume 0.3`, `close`.
fn named(words: &str) -> Option<Option<Control>> {
    let mut w = words.split_whitespace();
    let share = |v: Option<&str>| v.and_then(|v| v.parse::<f32>().ok()).map(|v| v.clamp(0.0, 1.0));
    Some(Some(match w.next()? {
        "show" => return Some(None),
        "seek" => Control::Seek(share(w.next())?),
        "playpause" => Control::PlayPause,
        "stop" => Control::Stop,
        "mode" => Control::Mode,
        "smaller" => Control::Smaller,
        "larger" => Control::Larger,
        "mute" => Control::Mute,
        "volume" => Control::Volume(share(w.next())?),
        "close" => Control::Close,
        _ => return None,
    }))
}

impl HandScreen {
    pub(super) fn new() -> Self {
        Self {
            handle: None,
            bar: Bar::new("hand-player-bar", SORT_ORDER + 1),
            session: None,
            last: None,
            mine: true,
            open: false,
            said: Said::default(),
            seen: None,
            shown: None,
            rest: None,
            carried_by: None,
            placed: None,
            frame: 0,
            visible: false,
            asked: None,
            over_screen: false,
        }
    }

    /// The VR sandbox's inlet: `hand <control>` (see [`named`]); whether it was understood.
    pub(super) fn sandbox_ask(&mut self, words: &str) -> bool {
        let Some(control) = named(words) else { return false };
        self.bar.show_now();
        self.asked = control;
        true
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
        // The new video counts its pictures from the start (`StreamPlayer::frame_after` takes an older count too).
        self.frame = 0;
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
        self.rest = None;
        self.placed = None;
        self.hide(overlay);
        self.bar.forget(overlay);
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle.filter(|_| self.visible) {
            let _ = overlay.hide(h);
        }
        self.visible = false;
        self.bar.hide(overlay);
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle {
            let _ = overlay.destroy(h);
        }
        self.bar.destroy(overlay);
    }

    /// The card to look for in the eye: ours, while our video is on the avatar's screen and the broadcast's tag is known.
    pub(super) fn aim(&self, snap: &crate::state::Snapshot) -> Option<(u8, f32)> {
        let hand = snap.n4n0.hand.as_ref().filter(|_| self.open && self.mine)?;
        Some((hand.tag?, orbiters_contracts::n4n0::player::WIDTHS.get(hand.size as usize).copied().unwrap_or(0.6)))
    }

    /// A turn: the session advances, what changed is said, the video goes where the screen is, a laser on it brings up its
    /// controls. `menus_up`: Orbiters' menus are up, and theirs are the lasers. Returns the lasers to draw on it.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, eyes: &Eyes, menus_up: bool) -> [Option<Laser>; 2] {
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
        // Where the eye last saw our card (looked for while our video is on the screen: [`Self::aim`]).
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES && poses[d as usize].pose_is_valid));
        let hands = devices.map(|d| d.map(|d| poses[d as usize].device_to_absolute));
        let carried_by = carrier(hand.as_ref().map_or([false; 2], |h| h.held));
        let carrying = carried_by.and_then(|h| hands[h].map(|pose| (h, pose)));
        // A hand took the screen or let it go: where it is now is kept in the hand's space or the room's.
        if carried_by != self.carried_by {
            self.carried_by = carried_by;
            if let Some(now) = self.rest.and_then(|r| r.pose(hands)) {
                self.rest = Some(Rest::at(&now, carrying));
            }
        }
        if let Some(seen) = hand.as_ref().and_then(|h| h.tag).filter(|_| self.mine).and_then(|tag| eyes.seen(tag)) {
            if self.seen.map_or(true, |(_, at)| at != seen.1) {
                self.rest = Some(Rest::at(&seen.0, carrying));
            }
            self.seen = Some(seen);
        }
        // Over the screen while it is seen, or while our video covers its card where it was; on the hand otherwise;
        // with the world's video where it was last.
        let covered = self.rest.filter(|_| self.over_screen && self.visible).and_then(|r| r.pose(hands));
        let target = self.seen.filter(|(_, at)| at.elapsed() < SIGHTING_HOLDS).map(|(pose, _)| pose).or(covered);
        if target.is_some() != self.over_screen {
            self.over_screen = target.is_some();
            let p = target.map(|t| space::position(&t)).unwrap_or_default();
            crate::overlay::vr_log::line(&format!("hand player: {} ({:.2}, {:.2}, {:.2})", if self.over_screen { "over its screen" } else { "its screen not seen" }, p[0], p[1], p[2])); // i18n: not shown (a log's line)
        }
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
        // The controls: lasers on the screen, presses on the bar.
        let state = self.session.as_ref().map(Session::state).unwrap_or_default();
        let shows = Shows {
            position_s: state.position_s,
            duration_s: state.duration_s,
            live: state.live,
            playing: self.session.as_ref().is_some_and(|s| !s.paused()),
            mine: self.mine,
            // The slider's place, not the gain (`volume_of_slider` squares it): 0.2 shows at a fifth of the way, not at 0.04.
            volume: self.session.as_ref().map_or(0.7, |s| slider_of_volume(s.volume())),
            muted: self.session.as_ref().is_some_and(Session::muted),
            can_smaller: next_size(size, -1).is_some(),
            can_larger: next_size(size, 1).is_some(),
            ..Default::default()
        };
        let (pressed, lasers) = self.bar.turn(cx, key, self.placed.filter(|_| !menus_up), width, height, shows, &poses, devices);
        if let Some(c) = pressed.or(self.asked.take()) {
            crate::overlay::vr_log::line(&format!("hand player: {c:?}")); // i18n: not shown (a log's line)
            self.act(c, size, cx.overlay, cx.backend);
            if !self.open {
                return [None, None];
            }
        }
        lasers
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
                self.rest = None;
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
pub(super) fn ease(from: &Matrix34, to: &Matrix34, share: f32) -> Matrix34 {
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
    fn a_covered_screen_stays_in_the_room_or_follows_the_hand_that_carries_it() {
        let screen = Matrix34 { m: [[1.0, 0.0, 0.0, 0.2], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.4]] };
        let (c, s) = (0.5f32.cos(), 0.5f32.sin());
        let left = Matrix34 { m: [[c, 0.0, s, -0.1], [0.0, 1.0, 0.0, 1.2], [-s, 0.0, c, -0.3]] };
        let moved = Matrix34 { m: [[c, -s, 0.0, 0.3], [s, c, 0.0, 1.1], [0.0, 0.0, 1.0, -0.5]] };
        let near = |a: Matrix34, b: Matrix34| a.m.iter().flatten().zip(b.m.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-4);
        // In the room it stays where it was seen, wherever the hands go.
        assert_eq!(Rest::at(&screen, None).pose([Some(moved), None]), Some(screen));
        // Carried by the left hand: where it was seen at first, then wherever the hand takes it.
        let carried = Rest::at(&screen, Some((0, left)));
        assert!(near(carried.pose([Some(left), None]).unwrap(), screen));
        assert!(near(carried.pose([Some(moved), None]).unwrap(), space::compose(&moved, &space::compose(&space::inverse(&left), &screen))));
        // The carrying hand untracked: nowhere known.
        assert_eq!(carried.pose([None, Some(left)]), None);
        // One hand carries it; both stretch it in place; none leaves it.
        assert_eq!([carrier([true, false]), carrier([false, true]), carrier([true, true]), carrier([false, false])], [Some(0), Some(1), None, None]);
    }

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
    fn the_sandbox_names_each_control() {
        assert_eq!(named("seek 0.5"), Some(Some(Control::Seek(0.5))));
        assert_eq!(named("volume 2"), Some(Some(Control::Volume(1.0))));
        assert_eq!(named("show"), Some(None));
        assert_eq!(named("close"), Some(Some(Control::Close)));
        assert_eq!(named("seek"), None);
        assert_eq!(named("jump"), None);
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
