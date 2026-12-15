//! The hand player in a headset (batch 1214, D1): the video plays here, in the overlay's process, and shows over the avatar's
//! player screen where an eye sees its card ([`crate::hand_player::screen_watch`]); until it is seen (or with an avatar
//! whose screen is not in view), on the left hand, as the screen sits there. What plays is said to N4N0
//! ([`crate::hand_player::said`]): the avatar's screen opens and the people around follow.
//!
//! A laser on the screen brings up its controls ([`super::hand_controls`]) over its bottom: the timeline, play or pause,
//! stop, the world's video or ours (the world's stops ours), smaller, larger, the sound, N4N0's YouTube page and close. A
//! trigger on them is the controls', not VRChat's.
//!
//! Batch 1216 (Enzo: "it doesn't refresh / sync the overlay screen position often enough so it can stay a long time
//! completely unsynced"): our video leaves a hole over each of the card's corner marks ([`punch_marks`]), so the eye keeps
//! finding the screen under it ([`crate::hand_player::screen_watch`]); a sighting taken while the head (and the hand that
//! carries the screen) held still corrects where the screen is kept, in the room or in that hand ([`Rest`]); between
//! sightings the video rides that hand at the headset's rate. Lost while it covers the screen, the video steps aside a
//! moment so the eye sees the card whole. On the world's video, the avatar's screen shows its owner the card that says the
//! world shares no picture with it: the overlay then says so over it ([`super::hand_controls::paint_no_world_picture`]).

use super::hand_controls::{Bar, Control, Shows};
use super::hand_eyes::{Aim, Eyes};
use crate::hand_player::quad5::card;
use crate::hand_player::screen_watch::{self, MARK_HOLE, NO_WORLD_VIDEO};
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
/// How much a still sighting moves where the screen is kept (the rest of the way at the next ones); more than
/// [`JUMP_M`] / [`JUMP_DEG`] off, it is taken whole (the screen was moved, the world turned).
const CORRECT: f32 = 0.6;
const JUMP_M: f32 = 0.08;
const JUMP_DEG: f32 = 12.0;
/// Shown over its screen with no sighting for this long, the video steps aside for [`PEEK`] so the eye sees the card whole;
/// at most once every [`PEEK_EVERY`], and only while the screen is in front of the eyes.
const LOST_AFTER: Duration = Duration::from_millis(1200);
const PEEK: Duration = Duration::from_millis(350);
const PEEK_EVERY: Duration = Duration::from_secs(4);
/// How often the log says how far a sighting is from where the video shows (the measure of following it).
const GAP_LOGGED_EVERY: Duration = Duration::from_millis(500);
/// In front of the eyes: this near where the head looks.
const IN_VIEW_DEG: f32 = 45.0;
/// The card that says the world shares no picture, last seen this recently: the message shows.
const NO_WORLD_HOLDS: Duration = Duration::from_secs(3);
/// Under Orbiters' menus (10 to 16), floating parts (12) and lasers (30): a screen in the room never covers a menu opened
/// in front of it (its YouTube button opens one where the screen often is, batch 1216); over the small view (2, 3).
const SORT_ORDER: u32 = 5;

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
    /// The same kind of place (the room, or the same hand).
    fn same_kind(&self, other: &Rest) -> bool {
        matches!((self, other), (Rest::Room(_), Rest::Room(_))) || matches!((self, other), (Rest::Hand(a, _), Rest::Hand(b, _)) if a == b)
    }

    /// `share` of the way to `to`, in the same space (the room's, or the hand's); another kind of place is taken whole.
    pub(super) fn toward(&self, to: &Rest, share: f32) -> Rest {
        match (self, to) {
            (Rest::Room(a), Rest::Room(b)) => Rest::Room(ease(a, b, share)),
            (Rest::Hand(h, a), Rest::Hand(k, b)) if h == k => Rest::Hand(*h, ease(a, b, share)),
            _ => *to,
        }
    }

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

/// The hand that carries the screen, the avatar's latch says (`held`: a hand on each handle), the one that carried it
/// before being `was`. Since batch 1216 the hand player is never stretched: a second hand leaves it in the first, which
/// still carries it; both at once from where it lay, the left (Toolkit, `Rig.CarryWithWrist`). Neither leaves it in the room.
pub(super) fn carrier(held: [bool; 2], was: Option<usize>) -> Option<usize> {
    match held {
        [true, false] => Some(0),
        [false, true] => Some(1),
        [true, true] => Some(was.unwrap_or(0)),
        [false, false] => None,
    }
}

/// Clears a hole round each of the card's corner marks in a picture shown over the screen (`width` by `height` pixels, as wide
/// as the screen and centred on it): the eye, which reads the headset's picture with our overlays in it, still finds them.
pub(super) fn punch_marks(rgba: &mut [u8], width: usize, height: usize) {
    let card_h = width as f32 / card::ASPECT;
    let top = (height as f32 - card_h) / 2.0;
    let r = MARK_HOLE * card_h;
    for m in &card::MARKS[..4] {
        let (cx, cy) = (m[0] * width as f32, top + m[1] * card_h);
        let (y0, y1) = ((cy - r).floor().max(0.0) as usize, ((cy + r).ceil() as usize).min(height));
        let (x0, x1) = ((cx - r).floor().max(0.0) as usize, ((cx + r).ceil() as usize).min(width));
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if dx * dx + dy * dy < r * r {
                    rgba[(y * width + x) * 4..][..4].fill(0);
                }
            }
        }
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
    /// When the eye last saw the screen (its card, by its tag or its corners), and the pose shown now.
    seen: Option<Instant>,
    shown: Option<Matrix34>,
    /// Where the screen is ([`Rest`]: the room, or the hand that carries it), as the sightings say; where the video is shown
    /// (eased towards it, in the same space); the hand that carried it at the last turn.
    rest: Option<Rest>,
    rest_shown: Option<Rest>,
    carried_by: Option<usize>,
    /// The video stepped aside until then (lost while it covered its screen), and when it last did.
    peek_until: Option<Instant>,
    peeked_at: Option<Instant>,
    /// When the eye last saw the card that says the world shares no picture (on the world's video).
    no_world_seen: Option<Instant>,
    /// The message shown for it: in which words (language, whether the world's player played something), and its picture.
    message: Option<((String, bool), Vec<u8>)>,
    /// A picture of ours with its holes ([`punch_marks`]), kept to be filled again.
    holed: Vec<u8>,
    /// YouTube was pressed on the controls: the standalone menu opens on N4N0's YouTube page at the next turn.
    youtube_asked: bool,
    gap_logged: Option<Instant>,
    /// The screen in the room as it was last placed (over the screen, or on the hand), for the laser.
    placed: Option<Matrix34>,
    /// The frame shown last.
    frame: u64,
    lighting: crate::hand_player::light::Lighting,
    visible: bool,
    /// A press asked by the VR sandbox's inlet (`hand <control>`), done at the next turn.
    asked: Option<Control>,
    /// Over its screen at the last turn (for the log's line when that changes).
    over_screen: bool,
}

/// A control named by the VR sandbox's inlet: `show` (the bar only), `seek 0.5`, `playpause`, `stop`, `mode`, `smaller`,
/// `larger`, `mute`, `volume 0.3`, `close`, `youtube`.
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
        "youtube" => Control::YouTube,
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
            rest_shown: None,
            carried_by: None,
            peek_until: None,
            peeked_at: None,
            no_world_seen: None,
            message: None,
            holed: Vec::new(),
            youtube_asked: false,
            gap_logged: None,
            placed: None,
            frame: 0,
            lighting: Default::default(),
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
        self.forget_place();
        self.hide(overlay);
        self.bar.forget(overlay);
    }

    /// Where the screen was is no longer known (closed, or the world's video took the place of ours).
    fn forget_place(&mut self) {
        self.seen = None;
        self.shown = None;
        self.rest = None;
        self.rest_shown = None;
        self.placed = None;
        self.peek_until = None;
        self.no_world_seen = None;
    }

    /// YouTube was pressed on the controls since the last call.
    pub(super) fn take_youtube(&mut self) -> bool {
        std::mem::take(&mut self.youtube_asked)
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

    /// The card to look for in the eye: ours, while our video is on the avatar's screen and the broadcast's tag is known; on
    /// the world's video, the card that says the world shares no picture (an avatar with the hand player). Followed by its
    /// corners from where it is shown.
    pub(super) fn aim(&self, snap: &crate::state::Snapshot) -> Option<Aim> {
        let hand = snap.n4n0.hand.as_ref().filter(|_| self.open)?;
        let width = orbiters_contracts::n4n0::player::WIDTHS.get(hand.size as usize).copied().unwrap_or(0.6);
        let key = if self.mine { u16::from(hand.tag?) } else if snap.n4n0.player { NO_WORLD_VIDEO } else { return None };
        Some(Aim { key, width, prior: self.shown })
    }

    /// On the world's video, the avatar's screen says (to its owner) the world shares no picture with it.
    pub(super) fn no_world_picture(&self) -> bool {
        !self.mine && self.no_world_seen.is_some_and(|at| at.elapsed() < NO_WORLD_HOLDS)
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
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES && poses[d as usize].pose_is_valid));
        let hands = devices.map(|d| d.map(|d| poses[d as usize].device_to_absolute));
        let now = Instant::now();
        let carried_by = carrier(hand.as_ref().map_or([false; 2], |h| h.held), self.carried_by);
        // A hand took the screen or let it go: where it is now is kept in the hand's space or the room's.
        if carried_by != self.carried_by {
            self.carried_by = carried_by;
            let carrying = carried_by.and_then(|h| hands[h].map(|pose| (h, pose)));
            self.rest = self.rest.and_then(|r| r.pose(hands)).map(|now| Rest::at(&now, carrying)).or(self.rest);
            self.rest_shown = self.rest_shown.and_then(|r| r.pose(hands)).map(|now| Rest::at(&now, carrying)).or(self.rest_shown);
        }
        // What the eye saw of the screen ([`Self::aim`]): ours by its tag or its corners, or the card that says the world
        // shares no picture. A sighting taken while the head and the carrying hand held still corrects where it is kept.
        let card = if self.mine { hand.as_ref().and_then(|h| h.tag).map(u16::from) } else { Some(NO_WORLD_VIDEO) };
        if let Some(sighting) = card.and_then(|k| eyes.sighting(k)).filter(|s| self.seen != Some(s.at)) {
            self.seen = Some(sighting.at);
            if !self.mine {
                self.no_world_seen = Some(sighting.at);
            }
            let then = carried_by.map(|h| sighting.hands[h]);
            let still = sighting.steady && then.is_none_or(|t| t.is_some_and(|(_, still)| still));
            let seen = Rest::at(&sighting.world, then.flatten().and_then(|(pose, _)| carried_by.map(|h| (h, pose))));
            // How far it was seen from where the video shows now (in the space it is kept in).
            if let Some((shown, at)) = self.rest_shown.and_then(|r| r.pose(hands)).zip(seen.pose(hands)) {
                if self.gap_logged.is_none_or(|t| t.elapsed() >= GAP_LOGGED_EVERY) {
                    self.gap_logged = Some(now);
                    let (d, deg) = screen_watch::apart(&shown, &at);
                    let space = match carried_by { Some(0) => "left hand", Some(_) => "right hand", None => "room" };
                    crate::overlay::vr_log::line(&format!("hand player: seen {:.1} cm {deg:.1} deg from the video ({space}, {})", d * 100.0, if still { "steady" } else { "moving" })); // i18n: not shown (a log's line)
                }
            }
            if still || self.rest.is_none() {
                let jump = self.rest.and_then(|r| r.pose(hands)).zip(seen.pose(hands)).is_none_or(|(a, b)| {
                    let (d, deg) = screen_watch::apart(&a, &b);
                    d > JUMP_M || deg > JUMP_DEG
                });
                self.rest = Some(match self.rest {
                    Some(r) if r.same_kind(&seen) && !jump => r.toward(&seen, CORRECT),
                    _ => seen,
                });
                if self.rest_shown.is_none_or(|r| jump || !r.same_kind(&seen)) {
                    self.rest_shown = self.rest;
                }
            }
        }
        // Shown where it is kept, eased in that space: riding the carrying hand at the headset's rate, corrections gliding in.
        if let Some(rest) = self.rest {
            self.rest_shown = Some(self.rest_shown.map_or(rest, |shown| shown.toward(&rest, FOLLOW)));
        }
        let target = self.rest_shown.and_then(|r| r.pose(hands)).filter(|_| self.mine || self.no_world_picture());
        if target.is_some() != self.over_screen {
            self.over_screen = target.is_some();
            let p = target.map(|t| space::position(&t)).unwrap_or_default();
            crate::overlay::vr_log::line(&format!("hand player: {} ({:.2}, {:.2}, {:.2})", if self.over_screen { "over its screen" } else { "its screen not seen" }, p[0], p[1], p[2])); // i18n: not shown (a log's line)
        }
        // Lost while it covers its screen (in front of the eyes): it steps aside a moment, and the eye sees the card whole.
        let in_view = target.is_some_and(|t| {
            let head = poses[0].device_to_absolute;
            let to = space::sub(space::position(&t), space::position(&head));
            let ahead = space::scale(space::axis(&head, 2), -1.0);
            poses[0].pose_is_valid && space::unit(to).is_some_and(|to| space::dot(to, ahead) > IN_VIEW_DEG.to_radians().cos())
        });
        let lost = self.seen.is_none_or(|at| at.elapsed() > LOST_AFTER);
        if self.visible && in_view && lost && self.peek_until.is_none() && self.peeked_at.is_none_or(|at| at.elapsed() > PEEK_EVERY) {
            self.peek_until = Some(now + PEEK);
            self.peeked_at = Some(now);
            crate::overlay::vr_log::line("hand player: its screen lost under the video, stepping aside a moment"); // i18n: not shown (a log's line)
        }
        let peeking = self.peek_until.is_some_and(|until| until > now);
        if !peeking {
            self.peek_until = None;
        }
        match target {
            Some(pose) => {
                self.shown = Some(pose);
                self.placed = Some(pose);
                let _ = cx.overlay.set_transform_absolute(handle, &pose);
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
            None => {
                self.shown = None;
            }
        }
        let show = |overlay: &vr::Overlay, visible: &mut bool, on: bool| {
            if on && !*visible {
                let _ = overlay.show(handle);
                *visible = true;
            } else if !on && *visible {
                let _ = overlay.hide(handle);
                *visible = false;
            }
        };
        if self.mine {
            if let Some(frame) = self.session.as_ref().and_then(|s| s.frame_after(self.frame)) {
                self.frame = frame.serial;
                if cx.snap.settings.n4n0.player_room_light {
                    self.lighting.picture(now, &frame.rgba, frame.width as usize, frame.height as usize);
                }
                self.holed.clear();
                self.holed.extend_from_slice(&frame.rgba);
                punch_marks(&mut self.holed, frame.width as usize, frame.height as usize);
                cx.presenter.show(cx.overlay, handle, &self.holed, frame.width, frame.height);
                show(cx.overlay, &mut self.visible, !peeking);
            } else if self.frame > 0 {
                show(cx.overlay, &mut self.visible, !peeking);
            }
        } else if self.no_world_picture() && target.is_some() {
            // What is the matter and what to do, over the avatar's screen, in the person's words.
            let played = cx.snap.n4n0.world_video.is_some();
            let words = (format!("{:?}", orbiters_i18n::language()), played);
            if self.message.as_ref().is_none_or(|(w, _)| *w != words) {
                let mut canvas = crate::overlay::Canvas::new(super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                let mut pixels = canvas.paint(0.0, |p| super::hand_controls::paint_no_world_picture(p, played)).to_vec();
                punch_marks(&mut pixels, super::hand_controls::MESSAGE_PX[0] as usize, super::hand_controls::MESSAGE_PX[1] as usize);
                cx.presenter.show(cx.overlay, handle, &pixels, super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                crate::overlay::vr_log::line(&format!("hand player: the world shares no video picture ({}), said over the screen", if played { "its player played a video" } else { "nothing played" })); // i18n: not shown (a log's line)
                self.message = Some((words, pixels));
            }
            show(cx.overlay, &mut self.visible, !peeking);
        } else {
            if self.message.take().is_some() {
                // Shown again from the first picture of whatever comes next.
                self.frame = 0;
            }
            show(cx.overlay, &mut self.visible, false);
        }
        let room = card.and_then(|k| eyes.sighting(k)).and_then(|s| s.room);
        let settings = &cx.snap.settings.n4n0;
        if let Some(tint) = self.lighting.adapt(now, room, self.mine && settings.player_adapt_light) {
            let _ = cx.overlay.set_color(handle, tint);
        }
        let lit = settings.player_room_light && self.mine && cx.snap.n4n0.player && self.session.as_ref().is_some_and(|s| !s.paused());
        if let Some(rgb) = self.lighting.emit(now, lit) {
            cx.backend.n4n0(N4n0Command::Player { order: PlayerOrder::Light { rgb } });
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
            no_world_picture: self.no_world_picture(),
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
                self.forget_place();
                say(PlayerOrder::Mode { mine: false });
            }
            Control::Mode => {
                self.forget_place();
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
            Control::YouTube => self.youtube_asked = true,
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
        // One hand carries it; a second leaves it in the first (no stretch since batch 1216: both at once, the left); none leaves it.
        assert_eq!([carrier([true, false], None), carrier([false, true], None), carrier([false, false], Some(1))], [Some(0), Some(1), None]);
        assert_eq!([carrier([true, true], Some(1)), carrier([true, true], Some(0)), carrier([true, true], None)], [Some(1), Some(0), Some(0)]);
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

    /// Batch 1216 ([24]): our video leaves a hole round each corner mark of the card it covers, and nothing else.
    #[test]
    fn the_video_leaves_the_corner_marks_seen() {
        // A 16:9 picture as wide as the screen, and a 4:3 one (taller than the screen, centred on it).
        for (w, h) in [(320usize, 180usize), (320, 240)] {
            let mut rgba = vec![255u8; w * h * 4];
            punch_marks(&mut rgba, w, h);
            let card_h = w as f32 / card::ASPECT;
            let top = (h as f32 - card_h) / 2.0;
            let alpha = |u: f32, v: f32| rgba[(((top + v * card_h) as usize) * w + (u * w as f32) as usize) * 4 + 3];
            for m in &card::MARKS[..4] {
                assert_eq!(alpha(m[0], m[1]), 0, "a hole over {m:?}");
                // The mark's whole ring and a margin.
                assert_eq!(alpha(m[0] + 0.09 / card::ASPECT, m[1]), 0);
            }
            assert_eq!(alpha(card::MARKS[4][0], card::MARKS[4][1]), 255, "the fifth mark stays under the video");
            assert_eq!(alpha(0.5, 0.5), 255);
            assert_eq!(alpha(0.3, 0.05), 255, "between the holes");
        }
    }

    /// Batch 1216 ([23], [24]): a sighting corrects where the screen is kept in its own space, partly; a far one is taken whole.
    #[test]
    fn a_rest_glides_towards_a_sighting_in_its_own_space() {
        let a = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] };
        let b = Matrix34 { m: [[1.0, 0.0, 0.0, 0.02], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] };
        let r = Rest::Room(a).toward(&Rest::Room(b), CORRECT);
        let Rest::Room(m) = r else { panic!("in the room") };
        assert!((m.m[0][3] - 0.012).abs() < 1e-5);
        // In a hand, it stays in that hand's space; another hand's is taken whole.
        assert_eq!(Rest::Hand(0, a).toward(&Rest::Hand(1, b), CORRECT), Rest::Hand(1, b));
        assert!(matches!(Rest::Hand(1, a).toward(&Rest::Hand(1, b), 0.5), Rest::Hand(1, _)));
        assert!(Rest::Room(a).same_kind(&Rest::Room(b)) && !Rest::Room(a).same_kind(&Rest::Hand(0, b)));
    }

    #[test]
    fn the_sandbox_names_each_control() {
        assert_eq!(named("seek 0.5"), Some(Some(Control::Seek(0.5))));
        assert_eq!(named("volume 2"), Some(Some(Control::Volume(1.0))));
        assert_eq!(named("show"), Some(None));
        assert_eq!(named("close"), Some(Some(Control::Close)));
        assert_eq!(named("youtube"), Some(Some(Control::YouTube)));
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
