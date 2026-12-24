//! The hand player in a headset (batch 1214, D1): the video plays here, in the overlay's process, and shows over the avatar's
//! player screen where an eye sees its card ([`crate::hand_player::screen_watch`]). Wait for a measured pose before showing it.
//! What plays is said to N4N0
//! ([`crate::hand_player::said`]): the avatar's screen opens and the people around follow.
//!
//! A laser on the screen brings up its controls ([`super::hand_controls`]) over its bottom: the timeline, play or pause,
//! stop, the world's video or ours (the world's stops ours), smaller, larger, the sound, N4N0's YouTube page and close. A
//! trigger on them is the controls', not VRChat's.
//!
//! Video frames are submitted at their own size, in the world's light where the card says it
//! ([`crate::hand_player::world_light`]). The game window supplies uncovered cards.
//! A dropped screen rests in the room. A held screen rides the controller at display rate.
//! See [`super::hand_anchor`] for the independent checks against the game picture.

use super::hand_anchor::Anchor;
use super::hand_place::{self, Places, Settle};
use super::hand_controls::{Bar, Control, Shows};
use super::hand_eyes::{Aim, Eyes};
use super::hand_search::{Ask, Playing, Search};
use super::hand_stretch::Stretch;
use crate::hand_player::screen_watch::{self, NO_WORLD_VIDEO};
use crate::hand_player::recolour::Viewed;
use crate::hand_player::said::Said;
use crate::hand_player::{slider_of_volume, volume_of_slider, Session};
use crate::ipc::N4n0Command;
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space;
use orbiters_n4n0::hand::PlayerOrder;
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// Native confirmation dialogs live on the Quick Menu or Main Menu and
/// remain covered even when our own panels have been dismissed.
#[derive(Clone, Copy)]
pub(super) struct View {
    headset: bool,
    game: bool,
    ours: bool,
    dashboard: bool,
}

impl View {
    pub(super) fn current(headset: bool, buttons: &super::MenuButtons, ours: bool, dashboard: bool) -> Self {
        let game = buttons.open() != super::Open::Closed || buttons.main_menu() || buttons.wheels().contains(&true);
        Self { headset, game, ours, dashboard }
    }

    pub(super) fn clear(self) -> bool {
        self.headset && !self.game && !self.ours && !self.dashboard
    }

    fn picture(self, ended: bool, playing: bool) -> Picture {
        if ended { Picture::Close }
        else if playing && self.clear() { Picture::Show }
        else { Picture::Hide }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Picture { Close, Hide, Show }

mod stand_in;
use stand_in::StandIn;

/// A nearby viewer keeps following the last observation for this long.
pub(super) const SIGHTING_HOLDS: Duration = Duration::from_millis(1500);
/// How fast the video follows sightings (a share of the way per turn at 90 Hz): sightings come ten times a second.
pub(super) const FOLLOW: f32 = 0.35;
/// How often the log says how far a sighting is from where the video shows (the measure of following it).
const GAP_LOGGED_EVERY: Duration = Duration::from_millis(500);
/// Asked for its place again and not seen for this long: it comes back where it was.
const SEARCH_ENDS: Duration = Duration::from_millis(1500);
/// The card that says the world shares no picture, last seen this recently: the message shows.
const NO_WORLD_HOLDS: Duration = Duration::from_secs(3);
/// Under Orbiters' menus (10 to 16), floating parts (12) and lasers (30): a screen in the room never covers a menu opened
/// in front of it (its YouTube button opens one where the screen often is, batch 1216); over the small view (2, 3).
const SORT_ORDER: u32 = 5;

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

/// The anchor in standing space or relative to a controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rest {
    Room(Matrix34),
    /// The hand (0 left, 1 right) and the screen's pose in its space.
    Hand(usize, Matrix34),
}

impl Rest {
    pub(super) fn local(&self) -> &Matrix34 {
        match self { Self::Room(p) | Self::Hand(_, p) => p }
    }

    /// The same kind of place (the room, or the same hand).
    pub(super) fn same_kind(&self, other: &Rest) -> bool {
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

#[derive(Default, PartialEq)]
struct Context {
    world: Option<String>,
    instance: Option<String>,
    inside: bool,
    avatar: Option<String>,
    player: bool,
    hand: bool,
    read: bool,
}

#[derive(Debug, PartialEq)]
enum Change {
    Same,
    Replace { close: bool, instance: bool },
}

impl Context {
    fn same(&self, snap: &crate::state::Snapshot) -> bool {
        let w = &snap.vrchat.world;
        self.world == w.world_id && self.instance == w.instance && self.inside == w.in_world
            && self.avatar == snap.n4n0.avatar_id && self.read == snap.n4n0.avatar_read && (!self.read || self.player == snap.n4n0.player) && self.hand == snap.n4n0.hand.is_some()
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
    pub(super) anchor: Anchor,
    applied: Option<u8>,
    context: Option<Context>,
    // Only a playing session crossing worlds may borrow a temporary screen.
    travelling: bool,
    /// That temporary screen (batch 1218, P1): its own pose, never `shown` or the anchor's.
    stand_in: StandIn,
    /// When the eye last saw the card that says the world shares no picture (on the world's video).
    no_world_seen: Option<Instant>,
    /// The message shown for it: in which words (language, whether the world's player played something), and its picture.
    message: Option<((String, bool), Vec<u8>)>,
    /// A video is looked for in the player's own frame (its YouTube button), and what the VR sandbox's inlet asks of it.
    search: Option<Search>,
    /// How wide our picture is over the avatar's card, stretched by its sides.
    stretch: Stretch,
    search_asked: Option<String>,
    gap_logged: Option<Instant>,
    /// Since when, and after which change (a world's, an avatar's), the screen's place is searched again; taken when it
    /// shows again.
    searched_since: Option<(Instant, &'static str)>,
    /// The places kept per avatar on the hand ([`hand_place`]), and how a kept place shown moves to where the eye sees it.
    places: Places,
    settle: Settle,
    /// A kept place was shown since the last change (for the log's line).
    kept_shown: bool,
    /// The kind of each hand's controller (`oculus_touch`, `knuckles`...), by its device: asked of SteamVR once per device.
    controllers: [Option<(u32, String)>; 2],
    /// The screen in the room as it was last placed (over the screen, or on the hand), for the laser.
    placed: Option<Matrix34>,
    /// The frame shown last.
    frame: u64,
    lighting: crate::hand_player::light::Lighting,
    recolour: crate::hand_player::recolour::Recolour,
    visible: bool,
    /// A press asked by the VR sandbox's inlet (`hand <control>`), done at the next turn.
    asked: Option<Control>,
    /// Over its screen at the last turn (for the log's line when that changes).
    over_screen: bool,
    alpha: f32,
    /// Last `snap.n4n0.player_manual_open` counter observed (user manually enabled the hand player in VRChat's Action Menu).
    seen_manual_open: u32,
    /// The video's still picture is on the screen (until its first moving picture).
    still_shown: bool,
    /// The quality picker's sizes are up on the controls in place of their buttons.
    quality_open: bool,
    /// Its place is looked for again because the person asked: since when, and where it was.
    searching: Option<(Instant, Rest)>,
    /// Video id we already attached to (or just closed) from `snap.n4n0.hand`, so closing never immediately re-opens on a stale snapshot.
    attached_video: Option<String>,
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
        "reposition" => Control::Reposition,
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
            anchor: Anchor::default(),
            applied: None,
            context: None,
            travelling: false,
            stand_in: StandIn::default(),
            no_world_seen: None,
            message: None,
            search: None,
            stretch: Stretch::load(),
            search_asked: None,
            gap_logged: None,
            searched_since: None,
            places: Places::default(),
            settle: Settle::default(),
            kept_shown: false,
            controllers: [None, None],
            placed: None,
            frame: 0,
            lighting: Default::default(),
            recolour: Default::default(),
            visible: false,
            asked: None,
            over_screen: false,
            alpha: 1.,
            seen_manual_open: 0,
            attached_video: None,
            still_shown: false,
            quality_open: false,
            searching: None,
        }
    }

    /// The VR sandbox's inlet: `hand <control>` (see [`named`]); whether it was understood.
    pub(super) fn sandbox_ask(&mut self, words: &str) -> bool {
        if let Some(asked) = words.strip_prefix("search ").filter(|_| self.search.is_some()) {
            self.search_asked = Some(asked.to_string());
            return true;
        }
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
        self.attached_video = Some(video_id.to_string());
        // The new video counts its pictures from the start (`StreamPlayer::frame_after` takes an older count too).
        self.frame = 0;
        self.recolour.restart();
        self.still_shown = false;
        self.mine = true;
        self.open = true;
    }

    /// Reacts to external hand-player changes from the service:
    /// 1. The wearer manually enabled `N4N0/Player/Open` in VRChat's Action Menu: attach/play the active video (or last video),
    ///    or refresh the screen state if already open.
    /// 2. A video was started for the hand player from another surface (e.g. desktop Home/Videos while in VR with an N4N0 avatar):
    ///    start playing it on the avatar's hand screen automatically.
    pub(super) fn sync_external(&mut self, snap: &crate::state::Snapshot) {
        if snap.n4n0.hand.is_none() {
            self.attached_video = None;
        }
        let manual = snap.n4n0.player_manual_open != self.seen_manual_open;
        if manual {
            self.seen_manual_open = snap.n4n0.player_manual_open;
            if !self.open {
                if let Some(hand) = snap.n4n0.hand.as_ref().filter(|h| !h.video.is_empty()) {
                    self.play(&hand.video, &hand.title);
                } else if let Some((id, title)) = self.last.clone() {
                    self.play(&id, &title);
                } else {
                    self.open = true;
                    self.mine = false;
                }
            } else {
                // Re-opened in the Action Menu while we were already open: re-anchor and resend the active video/tag.
                self.forget_place();
                self.said = Said::default();
            }
            return;
        }
        if !self.open && snap.n4n0.player {
            if let Some(hand) = snap.n4n0.hand.as_ref().filter(|h| !h.video.is_empty()) {
                if self.attached_video.as_deref() != Some(hand.video.as_str()) {
                    self.play(&hand.video, &hand.title);
                }
            }
        }
    }

    /// Closes it: the video stops, the avatar's screen closes, the broadcast ends.
    pub(super) fn close(&mut self, overlay: &vr::Overlay, backend: &crate::backend::Ctl) {
        self.session = None;
        self.open = false;
        self.travelling = false;
        self.stand_in.clear();
        self.mine = true;
        if let Some(order) = self.said.close() {
            backend.n4n0(N4n0Command::Player { order });
        } else {
            backend.n4n0(N4n0Command::Player { order: PlayerOrder::Close });
        }
        self.forget_place();
        self.stretch.closed();
        self.end_search(overlay);
        self.hide(overlay);
        self.bar.forget(overlay);
    }

    /// Where the screen was is no longer known (closed, or the world's video took the place of ours).
    fn forget_place(&mut self) {
        self.seen = None;
        self.shown = None;
        self.anchor = Anchor::default();
        self.applied = None;
        self.placed = None;
        self.no_world_seen = None;
        self.settle = Settle::default();
        self.searching = None;
        self.places.flush(Instant::now(), true);
    }

    /// The search is put away.
    fn end_search(&mut self, overlay: &vr::Overlay) {
        self.search_asked = None;
        if let Some(search) = self.search.take() {
            search.destroy(overlay);
        }
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle.filter(|_| self.visible) {
            let _ = overlay.hide(h);
        }
        self.visible = false;
        self.bar.hide(overlay);
        if let Some(search) = self.search.as_mut() {
            search.hide(overlay);
        }
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle {
            let _ = overlay.destroy(h);
        }
        self.bar.destroy(overlay);
        if let Some(search) = &self.search {
            search.destroy(overlay);
        }
    }

    /// Never reuse a previous avatar's screen or a room pose across a world change.
    fn transition(&mut self, snap: &crate::state::Snapshot) -> Change {
        if self.context.as_ref().is_some_and(|c| c.same(snap)) { return Change::Same; }
        let w = &snap.vrchat.world;
        let next = Context { world: w.world_id.clone(), instance: w.instance.clone(), inside: w.in_world,
            avatar: snap.n4n0.avatar_id.clone(), read: snap.n4n0.avatar_read,
            // Retain the last known capability during the avatar settle interval.
            player: if snap.n4n0.avatar_read { snap.n4n0.player } else { self.context.as_ref().is_some_and(|old| old.player) },
            hand: snap.n4n0.hand.is_some() };
        let Some(old) = self.context.replace(next) else { return Change::Same };
        let instance = old.world != w.world_id || old.instance != w.instance || old.inside != w.in_world;
        if !instance && old.read == snap.n4n0.avatar_read && !old.hand && snap.n4n0.hand.is_some()
            && old.player == snap.n4n0.player && old.avatar == snap.n4n0.avatar_id {
            return Change::Same;
        }
        Change::Replace { close: self.open && old.player && snap.n4n0.avatar_read && !snap.n4n0.player, instance }
    }

    /// Only a confirmed loss closes a decoder and its broadcast. Tracking
    /// invalidation and a real world change have different lifetimes.
    pub(super) fn reconcile(&mut self, snap: &crate::state::Snapshot, overlay: &vr::Overlay, backend: &crate::backend::Ctl) -> Option<bool> {
        let Change::Replace { close, instance } = self.transition(snap) else { return None };
        // The screen's place is searched again: when it shows in place again is logged (sandbox turns time it).
        let what = if instance { "world" } else { "avatar" };
        crate::overlay::vr_log::line(&format!("hand player: its place searched again (a {what} change)")); // i18n: not shown (diagnostics)
        self.searched_since = Some((Instant::now(), what));
        self.kept_shown = false;
        if close {
            self.close(overlay, backend);
        } else {
            self.travelling |= instance && self.open && self.mine && self.session.is_some();
            self.reset_placement();
            self.hide(overlay);
        }
        self.lighting = Default::default();
        self.recolour = Default::default();
        if let Some(h) = self.handle { let _ = overlay.set_color(h, [1.; 3]); }
        Some(instance)
    }

    fn reset_placement(&mut self) {
        self.forget_place();
        self.said = Said::default();
    }

    pub(super) fn aim(&self, snap: &crate::state::Snapshot) -> Option<Aim> {
        let hand = snap.n4n0.hand.as_ref().filter(|_| self.open && snap.n4n0.avatar_read)?;
        let width = orbiters_contracts::n4n0::player::WIDTHS.get(hand.size as usize).copied().unwrap_or(0.6);
        let key = if self.mine { hand.tag.map_or(screen_watch::LOCAL_VIDEO, u16::from) } else if snap.n4n0.player { NO_WORLD_VIDEO } else { return None };
        (self.applied != Some(hand.size) || self.anchor.due(Instant::now())).then_some(Aim { key, width, prior: self.shown, prior_width: self.applied.and_then(|i| orbiters_contracts::n4n0::player::WIDTHS.get(i as usize).copied()) })
    }

    /// On the world's video, the avatar's screen says (to its owner) the world shares no picture with it.
    pub(super) fn no_world_picture(&self) -> bool {
        !self.mine && self.no_world_seen.is_some_and(|at| at.elapsed() < NO_WORLD_HOLDS)
    }

    // A cached pose bridges a controller dropout only for a placed screen.
    // In particular a visible controller is not evidence of a card on it.
    #[cfg(test)]
    fn target(&self, hands: [Option<Matrix34>; 2]) -> Option<Matrix34> {
        self.target_at(self.anchor.placement(), hands)
    }

    /// Where the screen shows, at the place `place` (the anchor's, or a kept place moving to it).
    fn target_at(&self, place: Option<Rest>, hands: [Option<Matrix34>; 2]) -> Option<Matrix34> {
        place?.pose(hands).or(self.shown).filter(|_| self.mine || self.no_world_picture())
    }

    /// The kind of controller hand `h` holds (device `device`), asked of SteamVR only when the device is new.
    fn controller(&mut self, steamvr: &vr::Client, h: usize, device: Option<u32>) -> String {
        let Some(d) = device else { return String::new() };
        if self.controllers[h].as_ref().is_none_or(|(known, _)| *known != d) {
            let kind = steamvr.string_property(d, vr::prop::CONTROLLER_TYPE).unwrap_or_default();
            self.controllers[h] = Some((d, kind));
        }
        self.controllers[h].as_ref().map(|(_, kind)| kind.clone()).unwrap_or_default()
    }

    /// What a place on hand `h` is kept for now (none while nobody is signed in or the avatar is not known).
    fn place_key(&mut self, snap: &crate::state::Snapshot, steamvr: &vr::Client, h: usize, size: u8, device: Option<u32>) -> Option<(String, hand_place::Key)> {
        let member = snap.account.member.clone()?;
        let avatar = snap.n4n0.avatar_id.clone().filter(|_| snap.n4n0.avatar_read)?;
        Some((member, hand_place::Key { avatar, hand: h as u8, size, controller: self.controller(steamvr, h, device) }))
    }

    /// A turn: the session advances, what changed is said, the video goes where the screen is, a laser on it brings up its
    /// controls. Returns the lasers to draw on it.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, eyes: &Eyes, view: View) -> [Option<Laser>; 2] {
        let menus_up = !view.clear();
        if !self.open {
            cx.actions.set_player_block([false; 2]);
            return [None, None];
        }
        let ended = self.session.as_mut().is_some_and(|session| {
            session.poll();
            // Under a menu, or the headset off: no picture is drawn, copied or uploaded (the sound and the clock go on).
            session.set_shown(view.clear());
            session.state().ended
        });
        // The video that ends while the next one is looked for leaves its last picture: the search stays.
        let ended = ended && self.search.is_none();
        let picture = view.picture(ended, self.session.is_some());
        if picture == Picture::Close {
            self.close(cx.overlay, cx.backend);
            cx.actions.set_player_block([false; 2]);
            return [None, None];
        }
        if !self.travelling && !cx.snap.n4n0.avatar_read && self.context.as_ref().is_some_and(|c| c.player) {
            self.hide(cx.overlay);
            cx.actions.set_player_block([false; 2]);
            return [None, None];
        }
        if let Some(session) = self.session.as_mut() {
            if cx.snap.n4n0.avatar_read && cx.snap.n4n0.player {
                for order in self.said.orders(&session.video_id, &session.title, &session.state(), Instant::now()) {
                    cx.backend.n4n0(N4n0Command::Player { order });
                }
            }
        }
        let hand = cx.snap.n4n0.hand.clone();
        let requested = hand.as_ref().map_or(0, |h| h.size);
        if self.mine && hand.is_some() && cx.snap.n4n0.avatar_read && cx.snap.n4n0.player {
            if let Some(size) = self.stretch.card(requested) {
                crate::overlay::vr_log::line(&format!("hand player: opened at the width kept, on a card of size {size}")); // i18n: not shown (a log's line)
                cx.backend.n4n0(N4n0Command::Player { order: PlayerOrder::Size { size } });
            }
        }
        let card = if self.mine { hand.as_ref().map(|h| h.tag.map_or(screen_watch::LOCAL_VIDEO, u16::from)) } else { Some(NO_WORLD_VIDEO) };
        let reading = card.and_then(|k| eyes.sighting(k)).filter(|s| self.seen.is_none_or(|t| t < s.at) && s.at.elapsed() < Duration::from_millis(250));
        let widths = orbiters_contracts::n4n0::player::WIDTHS;
        if reading.is_some_and(|s| s.steady && widths.get(requested as usize) == Some(&s.width)) {
            self.applied = Some(requested);
        }
        let mut size = self.applied.unwrap_or(0);
        let mut width = widths.get(size as usize).copied().unwrap_or(0.6);
        if self.handle.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player"), "Orbiters hand player") else { return [None, None] }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_sort_order(h, SORT_ORDER);
            self.handle = Some(h);
        }
        let Some(handle) = self.handle else { return [None, None] };
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, cx.prediction.clamp(0.0, 0.025), &mut poses);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES && poses[d as usize].pose_is_valid));
        let hands = devices.map(|d| d.map(|d| poses[d as usize].device_to_absolute));
        let now = Instant::now();
        let holder = hand.as_ref().and_then(|h| h.holder);
        let reported = match holder {
            Some(1) => Some(0),
            Some(2) => Some(1),
            Some(_) => None,
            None => carrier(hand.as_ref().map_or([false; 2], |h| h.held), self.anchor.carrier),
        };
        let ns = hand.as_ref().map_or(0, |h| h.carrier_ns);
        let age = Duration::from_nanos(orbiters_core::clock::now_ns().saturating_sub(ns));
        let grips = if cx.input_read { cx.actions.grab_states(cx.steamvr) } else { [None; 2] };
        let local = self.mine && reported.is_none() && holder != Some(3) && age > Duration::from_millis(250);
        let carried_by = if local {
            let optical = reading.filter(|s| s.steady && s.width == width).map(|s| (s.at, s.world));
            self.anchor.local_grip(now, grips, hands, width, optical)
        } else {
            self.anchor.reported_grip(grips);
            reported
        };
        if local && carried_by != self.anchor.carrier {
            crate::overlay::vr_log::line(&format!("hand player: controller fallback {carried_by:?}")); // i18n: not shown (diagnostics)
        }
        let (at, transfer) = self.anchor.transfer_hands(now, carried_by, age, hands, |seconds| {
            let mut past = [vr::Pose::default(); vr::MAX_DEVICES];
            cx.steamvr.predicted_poses(vr::Universe::Standing, seconds, &mut past);
            devices.map(|d| d.and_then(|d| past[d as usize].pose_is_valid.then_some(past[d as usize].device_to_absolute)))
        });
        self.anchor.update(at, carried_by, holder == Some(3), size, transfer, self.shown);
        // No place yet (an avatar's or a world's change, a new video): the one kept for this avatar's hand shows at once,
        // and the eye's search only confirms it ([`hand_place`]).
        if let Some((since, was)) = self.searching {
            if let Some(found) = self.anchor.rest {
                self.searching = None;
                let by = if was.same_kind(&found) { screen_watch::apart(was.local(), found.local()) } else { Default::default() };
                crate::overlay::vr_log::line(&format!("hand player: found again {} ms after it was asked, {:.1} cm {:.1} deg from where it was", since.elapsed().as_millis(), by.0 * 100.0, by.1)); // i18n: not shown (diagnostics)
            } else if since.elapsed() >= SEARCH_ENDS {
                self.searching = None;
                self.anchor.seed(now, was);
                crate::overlay::vr_log::line("hand player: not seen again after it was asked: back where it was"); // i18n: not shown (diagnostics)
            }
        }
        if self.mine && self.anchor.rest.is_none() && self.searching.is_none() {
            if let Some(h) = carried_by.filter(|h| hands[*h].is_some()) {
                if let Some((member, key)) = self.place_key(cx.snap, cx.steamvr, h, requested, devices[h]) {
                    if let Some(local) = self.places.find(&member, &key, cx.snap.vrchat_eye_height) {
                        if size != requested {
                            // Kept for the size asked: shown at that size at once, not after the eye has read it.
                            self.applied = Some(requested);
                            size = requested;
                            width = widths.get(size as usize).copied().unwrap_or(0.6);
                            self.anchor.update(now, carried_by, false, size, hands, self.shown);
                        }
                        self.anchor.seed(now, Rest::Hand(h, local));
                        self.settle.seeded();
                        self.kept_shown = true;
                        crate::overlay::vr_log::line(&format!("hand player: its kept place on the {} hand shown at once (size {size})", if h == 0 { "left" } else { "right" })); // i18n: not shown (a log's line)
                    }
                }
            }
        }
        // The motion pass already read the pads, including display turns
        // without menu input. Ignore sticks used by the app itself.
        let mut draw = hands;
        if let Some(h) = carried_by {
            draw[h] = hands[h].map(|p| self.anchor.draw_hand(now, p));
        } else if poses[0].pose_is_valid {
            self.anchor.distance_check(now, &poses[0].device_to_absolute, width);
        }
        let taken = cx.actions.sticks_taken();
        let pushed = carried_by.is_none() && cx.pads.as_ref().and_then(Option::as_ref)
            .is_some_and(|pads| pads.sticks.iter().enumerate().any(|(i, s)| !taken[i] && s.x.hypot(s.y) > 0.25));
        self.anchor.environment(now, cx.snap.vrchat_eye_height, cx.snap.vrchat_world_moved_ns, pushed);
        // What the eye saw of the screen ([`Self::aim`]): ours by its tag or its corners, or the card that says the world
        // shares no picture. A sighting taken while the head and the carrying hand held still corrects where it is kept.
        let mut agree_now = false;
        if let Some(sighting) = reading.filter(|s| s.width == width) {
            self.seen = Some(sighting.at);
            if !self.mine {
                // The notice itself can obscure the mirror marker. Show it
                // once per mode entry there, without cycling opacity. An
                // independent window can continuously confirm the warning.
                if !sighting.mirror || self.no_world_seen.is_none() {
                    self.no_world_seen = Some(sighting.at);
                }
            }
            let then = carried_by.map(|h| sighting.hands[h]);
            let still = sighting.steady && then.is_none_or(|t| t.is_some_and(|(_, still)| still));
            let seen = Rest::at(&sighting.world, then.flatten().and_then(|(pose, _)| carried_by.map(|h| (h, pose))));
            // How far it was seen from where the video shows now (in the space it is kept in).
            if let Some((shown, at)) = self.anchor.rest.and_then(|r| r.pose(hands)).zip(seen.pose(hands)) {
                if crate::calcheck::on() {
                    let (d, deg) = screen_watch::apart(&shown, &at);
                    crate::calcheck::push(crate::calcheck::Rec::Correction { t: crate::calcheck::now(), element: crate::calcheck::Element::HandPlayer, mm: d * 1000.0, deg });
                }
                if self.gap_logged.is_none_or(|t| t.elapsed() >= GAP_LOGGED_EVERY) {
                    self.gap_logged = Some(now);
                    let (d, deg) = screen_watch::apart(&shown, &at);
                    let space = match carried_by { Some(0) => "left hand", Some(_) => "right hand", None if self.anchor.friend => "friend", None => "room" }; // i18n: not shown (tracking diagnostics)
                    crate::overlay::vr_log::line(&format!("hand player: seen {:.1} cm {deg:.1} deg from the video ({space}, {})", d * 100.0, if still { "steady" } else { "moving" })); // i18n: not shown (a log's line)
                }
            }
            let counted = self.anchor.seen_at();
            let before = self.anchor.placement();
            self.anchor.correct_from(now, sighting.at, seen, still, sighting.confirmed, sighting.mirror);
            let insisted = self.anchor.insist(now, sighting.at, seen, sighting.doubts[carried_by.unwrap_or(2)]);
            // It goes there softly, whatever moved it; a screen that moves by itself is followed as it is seen.
            if let Some((before, after)) = before.zip(self.anchor.placement()).filter(|(a, b)| a != b && a.same_kind(b)) {
                if !self.anchor.friend && !self.anchor.follows() {
                    self.settle.corrected(&before, &after);
                }
                let (d, deg) = screen_watch::apart(before.local(), after.local());
                if d > 0.003 || deg > 1.0 {
                    crate::overlay::vr_log::line(&format!("hand player: moved {:.1} cm {deg:.1} deg to where it is seen ({})", d * 100.0, if insisted { "seen there again and again" } else { "one still look" })); // i18n: not shown (diagnostics)
                }
            }
            // A sighting that counted and agrees with the place on the hand: that place is kept for this avatar's hand.
            if self.mine && self.anchor.seen_at() != counted {
                if let (Some(h), Some(rest)) = (carried_by, self.anchor.rest) {
                    if matches!(rest, Rest::Hand(k, _) if k == h) && hand_place::agrees(&rest, &seen) {
                        agree_now = true;
                        if let Some((member, key)) = self.place_key(cx.snap, cx.steamvr, h, size, devices[h]) {
                            if self.places.keep(&member, &key, rest.local(), cx.snap.vrchat_eye_height) {
                                crate::overlay::vr_log::line(&format!("hand player: its place on the {} hand kept for this avatar (size {size})", if h == 0 { "left" } else { "right" })); // i18n: not shown (a log's line)
                            }
                        }
                    }
                }
            }
        }
        self.places.flush(now, false);
        let place = self.settle.draw(now, self.anchor.placement(), agree_now);
        let real = self.target_at(place, draw);
        // The picture over the card, as wide as the two hands made it. From here on `wide` and `tall` are the picture's, `width` the card's.
        let held = self.stretch.held();
        if self.mine && !menus_up {
            let card_now = self.target_at(place, hands);
            if let Some(size) = self.stretch.turn(grips, hands, carried_by, card_now.as_ref(), width, size) {
                cx.backend.n4n0(N4n0Command::Player { order: PlayerOrder::Size { size } });
            }
        }
        if self.stretch.held() && !held {
            crate::overlay::vr_log::line("hand player: the other hand stretches it"); // i18n: not shown (a log's line)
        }
        let wide = if self.mine { self.stretch.width(width) } else { width };
        let tall = wide / crate::hand_player::quad5::card::ASPECT;
        let _ = cx.overlay.set_width_in_meters(handle, wide);
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        let temporary = self.temporary(real, now, head, hands, grips, wide, tall, !menus_up && !cx.dashboard);
        let alpha = if menus_up { 0.0 } else if temporary.is_some() { 1.0 } else { self.anchor.opacity(now) };
        if alpha != self.alpha && cx.overlay.set_alpha(handle, alpha).is_ok() {
            self.alpha = alpha;
        }
        let target = real;
        if target.is_some() != self.over_screen {
            self.over_screen = target.is_some();
            let p = target.map(|t| space::position(&t)).unwrap_or_default();
            crate::overlay::vr_log::line(&format!("hand player: {} ({:.2}, {:.2}, {:.2})", if self.over_screen { "over its screen" } else { "its screen not seen" }, p[0], p[1], p[2])); // i18n: not shown (a log's line)
        }
        // Do not keep a laser target at the last pose when tracking goes away. The stand-in is no target for the
        // controls and no prior for the tracking.
        self.placed = None;
        self.shown = target;
        let over = target.map(|card| if self.mine { self.stretch.over(&card) } else { card });
        let mut positioned = false;
        if let Some(pose) = over.or(temporary) {
            if cx.overlay.set_transform_absolute(handle, &pose).is_ok() {
                positioned = true;
                self.placed = over;
            }
        }
        if crate::calcheck::on() {
            use crate::calcheck::{CodePath, Hidden};
            let sighted = reading.is_some_and(|s| s.width == width);
            let (path, hidden) = if menus_up {
                (CodePath::Hidden, Hidden::MenusUp)
            } else if !positioned {
                (CodePath::Hidden, Hidden::NotSeen)
            } else if target.is_none() {
                (CodePath::PinnedPending, Hidden::No)
            } else if sighted {
                (CodePath::MarksSolve, Hidden::No)
            } else if carried_by.is_some() {
                (CodePath::DeviceCarry, Hidden::No)
            } else {
                (CodePath::BehaviourCopy, Hidden::No)
            };
            crate::calcheck::placed(crate::calcheck::Element::HandPlayer, 0, path, hidden, target.or(temporary).filter(|_| positioned), width);
        }
        let show = |overlay: &vr::Overlay, visible: &mut bool, on: bool| {
            if on && !*visible {
                *visible = overlay.show(handle).is_ok();
            } else if !on && *visible {
                let _ = overlay.hide(handle);
                *visible = false;
            }
        };
        if let Some(seen) = card.and_then(|k| eyes.sighting(k)) {
            self.recolour.seen(seen.at, &seen.light);
        }
        if self.mine {
            // From the press to the first moving picture, the video's still picture with what is happening over it.
            if self.frame == 0 && !self.still_shown && !menus_up {
                if let Some(still) = self.session.as_ref().and_then(Session::still) {
                    let mut canvas = crate::overlay::Canvas::new(super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                    let picture = canvas.ctx().load_texture("hand-player-still", egui::ColorImage::from_rgba_unmultiplied([still.width as usize, still.height as usize], &still.rgba), egui::TextureOptions::LINEAR);
                    let pixels = canvas.paint(0.0, |p| super::hand_controls::paint_still(p, picture.id())).to_vec();
                    cx.presenter.show(cx.overlay, handle, &pixels, super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                    self.still_shown = true;
                    if let Some(session) = self.session.as_ref() {
                        crate::overlay::vr_log::line(&format!("hand player: still picture after {} ms", session.opened.elapsed().as_millis())); // i18n: not shown (timing)
                    }
                }
            }
            // Under the search it is shown small, there; this one takes the newest again as the search is put away.
            let covered = self.search.as_ref().is_some_and(|s| !s.ends && s.up());
            let from = self.placed.zip(head).map(|(pose, head)| Viewed::new(&pose, space::position(&head), wide)).unwrap_or_default();
            let next = self.session.as_ref().filter(|_| !covered)
                .and_then(|s| self.recolour.next(now, cx.snap.settings.n4n0.player_adapt_light, from, self.frame, |after| s.frame_after(after)));
            if let Some(next) = next {
                let frame = next.frame().clone();
                // The room takes the video's own colours, not those the room gave it.
                if frame.serial != self.frame && cx.snap.settings.n4n0.player_room_light && cx.snap.n4n0.player_light {
                    self.lighting.picture(now, &frame.rgba, frame.width as usize, frame.height as usize);
                }
                if cx.presenter.show_part(cx.overlay, handle, next.rgba(), frame.width, frame.height, [0, 0, frame.width, frame.height]) {
                    if self.frame == 0 {
                        if let Some(session) = self.session.as_ref() {
                            crate::overlay::vr_log::line(&format!("hand player: first texture after {} ms, positioned {}", session.opened.elapsed().as_millis(), positioned)); // i18n: not shown (timing)
                        }
                    }
                    self.frame = frame.serial;
                }
                self.recolour.shown(next);
            }
            // Do not show an unplaced overlay at the origin, or hide and show
            // it again in the same frame when a controller drops out.
            let was_visible = self.visible;
            show(cx.overlay, &mut self.visible, picture == Picture::Show && (self.frame > 0 || self.still_shown) && positioned);
            if !was_visible && self.visible {
                if let Some(session) = self.session.as_ref() {
                    crate::overlay::vr_log::line(&format!("hand player: visible {} ms after Play", session.opened.elapsed().as_millis())); // i18n: not shown (timing)
                }
                if let Some((since, what)) = self.searched_since.take() {
                    let how = if self.kept_shown { "its kept place" } else { "searched" }; // i18n: not shown (a log's line)
                    crate::overlay::vr_log::line(&format!("hand player: in its place again {} ms after the {what} change ({how})", since.elapsed().as_millis())); // i18n: not shown (timing)
                }
            }
            if let Some(session) = self.session.as_mut() {
                session.report_viewing(cx.backend, self.visible);
            }
        } else if self.no_world_picture() && self.placed.is_some() && !menus_up {
            // What is the matter and what to do, over the avatar's screen, in the person's words.
            let played = cx.snap.n4n0.world_video.is_some();
            let words = (format!("{:?}", orbiters_i18n::language()), played);
            if self.message.as_ref().is_none_or(|(w, _)| *w != words) {
                let mut canvas = crate::overlay::Canvas::new(super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                let pixels = canvas.paint(0.0, |p| super::hand_controls::paint_no_world_picture(p, played)).to_vec();
                cx.presenter.show(cx.overlay, handle, &pixels, super::hand_controls::MESSAGE_PX[0], super::hand_controls::MESSAGE_PX[1]);
                crate::overlay::vr_log::line(&format!("hand player: the world shares no video picture ({}), said over the screen", if played { "its player played a video" } else { "nothing played" })); // i18n: not shown (a log's line)
                self.message = Some((words, pixels));
            }
            show(cx.overlay, &mut self.visible, true);
        } else {
            if self.message.take().is_some() {
                // Shown again from the first picture of whatever comes next.
                self.frame = 0;
                self.recolour.restart();
            }
            show(cx.overlay, &mut self.visible, false);
        }
        let room = card.and_then(|k| eyes.room(k, now, width));
        let settings = &cx.snap.settings.n4n0;
        if let Some(tint) = self.lighting.adapt(now, room, self.mine && settings.player_adapt_light, self.recolour.by_the_card()) {
            let _ = cx.overlay.set_color(handle, tint);
        }
        let lit = self.visible && self.placed.is_some() && settings.player_room_light && self.mine && cx.snap.n4n0.player_light && self.session.as_ref().is_some_and(|s| !s.paused());
        if let Some(rgb) = self.lighting.emit(now, lit, settings.player_light_strength) {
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
            can_smaller: self.can_step(requested, -1),
            can_larger: self.can_step(requested, 1),
            no_world_picture: self.no_world_picture(),
            ..Default::default()
        };
        let shows = super::hand_controls::with_quality(shows, self.session.as_ref().filter(|_| self.mine), self.quality_open);
        let placed = self.placed.filter(|_| self.visible && !menus_up && !cx.dashboard && cx.in_game);
        if self.search.as_ref().is_some_and(|s| s.ends) {
            self.end_search(cx.overlay);
        }
        if self.search.is_some() {
            self.bar.hide(cx.overlay);
            return self.looked_for(cx, key, placed, wide, &poses, devices);
        }
        let (pressed, lasers) = self.bar.turn(cx, key, placed, wide, tall, shows, &poses, devices);
        if !self.bar.up() {
            self.quality_open = false;
        }
        if let Some(c) = pressed.or(self.asked.take()) {
            crate::overlay::vr_log::line(&format!("hand player: {c:?}")); // i18n: not shown (a log's line)
            if c == Control::YouTube {
                self.search = Some(Search::open(cx.snap));
            }
            self.act(c, requested, cx.overlay, cx.backend);
            if !self.open {
                // Close was pressed on the bar itself. There may be no next turn for this player.
                cx.actions.player_hidden("hand player closed"); // i18n: not shown (diagnostics)
                return [None, None];
            }
        }
        lasers
    }

    /// A turn of the search in the player's frame: what plays goes on small beside it, and what is chosen there plays here.
    fn looked_for(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, placed: Option<Matrix34>, width: f32, poses: &[vr::Pose; vr::MAX_DEVICES], devices: [Option<u32>; 2]) -> [Option<Laser>; 2] {
        let Some(search) = self.search.as_mut() else { return [None, None] };
        let session = self.session.as_ref().filter(|_| self.mine);
        let frame = session.filter(|_| placed.is_some()).and_then(|s| s.frame_after(search.frame));
        let playing = frame.as_ref().map(|f| Playing { rgba: &f.rgba, size: [f.width, f.height], serial: f.serial });
        let (ask, lasers) = search.turn(cx, key, SORT_ORDER + 1, placed, width, playing, session.is_some(), poses, devices);
        let ask = ask.or_else(|| self.search_asked.take().and_then(|words| search.sandbox_ask(&words, cx.snap, cx.backend)));
        match ask {
            Some(Ask::Close) => {
                crate::overlay::vr_log::line("hand player: back from its search"); // i18n: not shown (a log's line)
                search.ends = true;
            }
            Some(Ask::Play { id, title }) => {
                crate::overlay::vr_log::line("hand player: a video chosen in its search"); // i18n: not shown (a log's line)
                search.ends = true;
                if !self.mine {
                    self.forget_place();
                    cx.backend.n4n0(N4n0Command::Player { order: PlayerOrder::Mode { mine: true } });
                }
                self.play(&id, &title);
            }
            None => {}
        }
        lasers
    }

    /// The real card seen ends the crossing at once. Until then, a playing video crossing worlds shows on the stand-in
    /// ([`stand_in`]), its pose kept apart from the real screen's. `free`: the grips may take it (no menu is up).
    #[allow(clippy::too_many_arguments)]
    fn temporary(&mut self, real: Option<Matrix34>, now: Instant, head: Option<Matrix34>, hands: [Option<Matrix34>; 2],
                 grips: [Option<bool>; 2], width: f32, height: f32, free: bool) -> Option<Matrix34> {
        if real.is_some() {
            self.travelling = false;
        }
        if !(self.travelling && self.mine) {
            if self.stand_in.active() {
                crate::overlay::vr_log::line(if real.is_some() { "hand player: temporary screen gives way to its screen" } else { "hand player: temporary screen ends" }); // i18n: not shown (a log's line)
            }
            self.stand_in.clear();
            return None;
        }
        let was = (self.stand_in.active(), self.stand_in.held());
        let pose = self.stand_in.turn(now, head, hands, grips, width, height, free);
        let is = (self.stand_in.active(), self.stand_in.held());
        if was != is {
            crate::overlay::vr_log::line(&format!("hand player: temporary screen before the eyes, held by {:?}", is.1)); // i18n: not shown (a log's line)
        }
        pose
    }

    /// Whether it can be made smaller (`step` -1) or larger (1): our own from the width it shows, the world's by the avatar's sizes.
    fn can_step(&self, size: u8, step: i32) -> bool {
        if self.mine { self.stretch.can(size, step) } else { next_size(size, step).is_some() }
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
                self.travelling = false;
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
                let step = if control == Control::Smaller { -1 } else { 1 };
                if let Some(next) = if self.mine { self.stretch.step(size, step) } else { next_size(size, step) } {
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
            // The search is opened by the turn, which knows the settings it starts from.
            Control::YouTube => {}
            Control::Reposition => {
                // Our video off its screen for the moment it takes: the eye then sees the whole of the pattern under it.
                if let Some(was) = self.anchor.placement().or(self.anchor.rest) {
                    let now = Instant::now();
                    self.searching = Some((now, was));
                    self.anchor.search(now);
                    self.settle = Settle::default();
                    self.shown = None;
                }
            }
            Control::Quality => self.quality_open = !self.quality_open,
            Control::Choose(i) => {
                self.quality_open = false;
                if let Some(s) = self.session.as_mut() {
                    if let Some(q) = crate::hand_player::quality::choices(&s.qualities()).get(usize::from(i)) {
                        s.set_quality(*q);
                    }
                }
            }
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
    fn headset_round_trip_checks_the_current_menus_and_never_resurrects_a_finished_video() {
        use super::super::{MenuButtons, Open};
        use crate::overlay::orbit::qm_buttons::{QmCheck, Verdict, Why};
        let now = Instant::now();
        for (native, main, ours, dashboard) in [
            (Open::Closed, false, false, false),
            (Open::QuickMenu(0), false, false, false),
            (Open::Closed, true, false, false),
            (Open::Closed, false, true, false),
            (Open::Closed, false, false, true),
            (Open::QuickMenu(1), false, true, false),
        ] {
            let mut buttons = MenuButtons::default();
            buttons.open = native;
            buttons.main_menu_said(main, now);
            let mut check = QmCheck::default();
            let covered = native != Open::Closed || main || ours || dashboard;
            if matches!(native, Open::QuickMenu(_)) {
                check.taken(true, now);
                assert_eq!(check.found(Some(3), true), None);
            }
            for worn in [false, true] {
                buttons.headset_change(worn, &mut check, now);
                let view = View::current(worn, &buttons, ours, dashboard);
                assert_eq!(view.picture(false, true) == Picture::Show, worn && !covered);
                assert_eq!(view.picture(true, true), Picture::Close);
                assert_eq!(view.picture(false, false), Picture::Hide);
            }
            if matches!(native, Open::QuickMenu(_)) {
                assert_eq!(check.why(), Some(Why::Resumed));
                // Replay the real Go Home confirmation: three matches before
                // removal and only a single dim tab on several return frames.
                for tabs in [Some(1), Some(1), None, Some(1)] {
                    assert_eq!(check.found(tabs, true), None);
                    assert_eq!(View::current(true, &buttons, false, false).picture(false, true), Picture::Hide);
                }
                assert_eq!(check.found(Some(0), true), None);
                assert_eq!(check.found(Some(0), true), Some(Verdict::IdleGone));
            }
            buttons.reset();
            let clear = View::current(true, &buttons, false, false);
            assert_eq!(clear.picture(false, true), Picture::Show);
            assert_eq!(clear.picture(true, true), Picture::Close);
            assert_eq!(clear.picture(false, false), Picture::Hide, "a closed session cannot show its old texture");
        }
    }

    #[test]
    fn a_held_wheel_ends_on_headset_removal_and_no_old_frame_returns() {
        use super::super::{MenuButtons, Open};
        let mut buttons = MenuButtons::default();
        buttons.open = Open::Wheel(1);
        let mut check = crate::overlay::orbit::qm_buttons::QmCheck::default();
        let now = Instant::now();
        assert_eq!(View::current(true, &buttons, false, false).picture(false, true), Picture::Hide);
        buttons.headset_change(false, &mut check, now);
        assert_eq!(View::current(false, &buttons, false, false).picture(true, true), Picture::Close);
        buttons.headset_change(true, &mut check, now);
        assert_eq!(buttons.open(), Open::Closed);
        assert_eq!(View::current(true, &buttons, false, false).picture(false, false), Picture::Hide);
    }

    #[test]
    fn no_world_warning_expires_without_an_independent_picture() {
        let mut screen = HandScreen::new();
        screen.mine = false;
        for seconds in [0, 1, 2, 3, 10, 60, 120] {
            screen.no_world_seen = Some(Instant::now() - Duration::from_secs(seconds));
            assert_eq!(screen.no_world_picture(), seconds < 3);
        }
    }

    #[test]
    fn reload_waits_for_confirmed_absence_before_ending_the_broadcast() {
        for same_id in [false, true] {
            for returns in [false, true] {
                for ticks in [1, 108, 180, 600] {
                    let mut screen = HandScreen::new();
                    screen.open = true;
                    let mut snap = crate::state::Snapshot::new(Default::default());
                    snap.n4n0.avatar_read = true;
                    snap.n4n0.player = true;
                    snap.n4n0.avatar_id = Some("first".into());
                    snap.n4n0.hand = Some(Default::default());
                    assert_eq!(screen.transition(&snap), Change::Same);
                    if !same_id { snap.n4n0.avatar_id = Some("next".into()); }
                    snap.n4n0.avatar_read = false;
                    snap.n4n0.player = false;
                    snap.n4n0.hand = None;
                    for _ in 0..ticks {
                        assert!(!matches!(screen.transition(&snap), Change::Replace { close: true, .. }));
                        assert!(screen.aim(&snap).is_none());
                    }
                    snap.n4n0.avatar_read = true;
                    snap.n4n0.player = returns;
                    assert_eq!(screen.transition(&snap), Change::Replace { close: !returns, instance: false });
                    assert_eq!(screen.transition(&snap), Change::Same);
                }
            }
        }
    }

    #[test]
    fn cold_start_and_loss_of_both_sources_hide_the_picture() {
        for hz in [72, 90, 120] {
            let start = Instant::now();
            let hands = [Some(Matrix34::IDENTITY); 2];
            let mut screen = HandScreen::new();
            screen.mine = true;
            screen.shown = Some(Matrix34::IDENTITY);
            let mut p = Matrix34::IDENTITY;
            p.m[2][3] = -0.75;
            for i in 0..=hz * 6 {
                let t = start + Duration::from_millis(i * 1000 / hz);
                screen.anchor.observe(t, t, Rest::Room(p), false);
                assert!(screen.target(hands).is_none());
            }
            for i in 1..=5 {
                let t = start + Duration::from_millis(6000 + i * 1000 / hz);
                screen.anchor.observe(t, t, Rest::Room(p), true);
                if i == 1 { assert!(screen.target(hands).is_none()); }
            }
            assert_eq!(screen.target(hands), Some(p));
            for i in 0..=hz {
                let t = start + Duration::from_millis(6100 + i * 1000 / hz);
                screen.anchor.advance(t, Matrix34::IDENTITY);
                screen.anchor.environment(t, None, 0, i < hz / 2);
                if i >= hz / 5 { assert!(screen.target(hands).is_none()); }
            }
            p.m[0][3] += 0.3;
            for ms in [7200, 7230] {
                let t = start + Duration::from_millis(ms);
                screen.anchor.observe(t, t, Rest::Room(p), true);
                if ms == 7200 { assert!(screen.target(hands).is_none()); }
            }
            assert_eq!(screen.target(hands), Some(p));
        }
    }

    #[test]
    fn player_loss_and_world_change_invalidate_placement_and_announce_again() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.n4n0.player = true;
        snap.n4n0.avatar_read = true;
        snap.n4n0.hand = Some(Default::default());
        snap.n4n0.avatar_id = Some("avatar".into());
        let w = &snap.vrchat.world;
        let old = Context { world: w.world_id.clone(), instance: w.instance.clone(), inside: w.in_world,
            avatar: snap.n4n0.avatar_id.clone(), player: true, hand: true, read: true };
        assert!(old.same(&snap));
        let mut screen = HandScreen::new();
        screen.open = true;
        assert_eq!(screen.aim(&snap).unwrap().key, screen_watch::LOCAL_VIDEO);
        snap.n4n0.player = false;
        assert!(!old.same(&snap));
        snap.n4n0.player = true;
        snap.n4n0.hand = None;
        assert!(!old.same(&snap));
        snap.n4n0.hand = Some(Default::default());
        snap.vrchat.world.instance = Some("another".into());
        assert!(!old.same(&snap));
        screen.shown = Some(Matrix34::IDENTITY);
        screen.anchor.rest = Some(Rest::Room(Matrix34::IDENTITY));
        let state = Default::default();
        assert!(!screen.said.orders("video", "title", &state, Instant::now()).is_empty());
        screen.reset_placement();
        assert!(screen.anchor.rest.is_none() && screen.shown.is_none());
        assert!(matches!(screen.said.orders("video", "title", &state, Instant::now()).first(), Some(PlayerOrder::Play { .. })));
    }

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

    /// Batch 1216 ([23], [24]): a sighting corrects where the screen is kept in its own space, partly; a far one is taken whole.
    #[test]
    fn a_rest_glides_towards_a_sighting_in_its_own_space() {
        let a = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] };
        let b = Matrix34 { m: [[1.0, 0.0, 0.0, 0.02], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] };
        let r = Rest::Room(a).toward(&Rest::Room(b), 0.6);
        let Rest::Room(m) = r else { panic!("in the room") };
        assert!((m.m[0][3] - 0.012).abs() < 1e-5);
        // In a hand, it stays in that hand's space; another hand's is taken whole.
        assert_eq!(Rest::Hand(0, a).toward(&Rest::Hand(1, b), 0.6), Rest::Hand(1, b));
        assert!(matches!(Rest::Hand(1, a).toward(&Rest::Hand(1, b), 0.5), Rest::Hand(1, _)));
        assert!(Rest::Room(a).same_kind(&Rest::Room(b)) && !Rest::Room(a).same_kind(&Rest::Hand(0, b)));
    }

    /// Batch 1218 (P1): crossing worlds, the video shows on an upright stand-in; the real card takes over at once, and the
    /// stand-in never becomes where the real screen is believed to be.
    #[test]
    fn a_crossing_borrows_a_stand_in_until_the_real_card_is_seen() {
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let now = Instant::now();
        let mut screen = HandScreen::new();
        screen.open = true;
        assert!(screen.temporary(None, now, Some(head), [None; 2], [None; 2], 0.6, 0.34, true).is_none(), "not crossing: none");
        screen.travelling = true;
        let p = screen.temporary(None, now, Some(head), [None; 2], [None; 2], 0.6, 0.34, true).expect("crossing: before the eyes");
        assert!((space::axis(&p, 1)[1] - 1.0).abs() < 1e-4 && (space::position(&p)[2] + stand_in::DISTANCE_M).abs() < 1e-3);
        assert!(screen.shown.is_none() && screen.anchor.placement().is_none() && screen.target([None; 2]).is_none());
        // The world's video instead of ours: no stand-in.
        screen.mine = false;
        assert!(screen.temporary(None, now, Some(head), [None; 2], [None; 2], 0.6, 0.34, true).is_none());
        screen.mine = true;
        assert!(screen.temporary(None, now, Some(head), [None; 2], [None; 2], 0.6, 0.34, true).is_some());
        // Even a held stand-in yields to a real sighting on the same turn.
        let hands = [None, Some(p)];
        let grips = [Some(false), Some(true)];
        let held = now + Duration::from_millis(20);
        assert!(screen.temporary(None, held, Some(head), hands, grips, 0.6, 0.34, true).is_some());
        assert_eq!(screen.stand_in.held(), Some(1));
        let real = Some(Matrix34::IDENTITY);
        assert!(screen.temporary(real, held, Some(head), hands, grips, 0.6, 0.34, true).is_none());
        assert_eq!(screen.stand_in.held(), None);
        assert!(!screen.travelling && !screen.stand_in.active());
        assert!(screen.temporary(None, now, Some(head), [None; 2], [None; 2], 0.6, 0.34, true).is_none());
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

    #[test]
    fn manual_action_menu_open_and_external_hand_status_attach_and_play_video() {
        let mut screen = HandScreen::new();
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.n4n0.player = true;
        snap.n4n0.avatar_read = true;
        snap.n4n0.hand = Some(orbiters_n4n0::hand::HandStatus {
            video: "dQw4w9WgXcQ".into(),
            title: "Test Track".into(),
            mine: true,
            ..Default::default()
        });
        // 1. User manually enables Hand Player in VRChat's Action Menu while a video is active: attaches and plays!
        snap.n4n0.player_manual_open = 1;
        screen.sync_external(&snap);
        assert!(screen.open, "opens hand screen on manual Action Menu enable");
        assert!(screen.mine, "attaches active video in mine mode");
        assert_eq!(screen.session.as_ref().map(|s| s.video_id.as_str()), Some("dQw4w9WgXcQ"));

        // 2. If closed while snapshot still carries the same video, sync_external does NOT immediately resurrect it.
        screen.open = false;
        screen.session = None;
        screen.sync_external(&snap);
        assert!(!screen.open, "does not immediately re-open on stale hand status after close");

        // 3. Once a new video starts externally on an N4N0 avatar, sync_external attaches automatically.
        snap.n4n0.hand.as_mut().unwrap().video = "9bZkp7q19f0".into();
        screen.sync_external(&snap);
        assert!(screen.open && screen.session.as_ref().map(|s| s.video_id.as_str()) == Some("9bZkp7q19f0"));
    }
}
