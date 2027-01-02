//! Orbiters beside VRChat in the play space (docs/floating-overlay.md): the watch on a wrist that opens and closes the
//! menu ([`watch`]) and, beside it, the button of this computer's screen ([`screen`]), the menu mismatch strip beside it ([`strip`]), the band before the eyes ([`prompt`]), and the
//! controllers' own lasers that use them ([`laser`], [`input`]). (The floating panel, the
//! old dashboard tab's pages opened by its Float button, went with those pages in batch 1130 P: the tab is the window's
//! Home now, `overlay::tab`. Its surface, [`input::PANEL`], is the computer's screen since batch 1237.)
//!
//! SteamVR's dashboard, and any overlay that turns SteamVR's laser mouse on, take the controllers from VRChat while
//! they show. These take nothing: SteamVR gives the overlay's actions (each hand's tip, trigger and grip,
//! [`crate::overlay::actions`]) to VRChat as well, and only a laser on the watch, the strip or the band
//! does anything here. A trigger pulled there reaches VRChat too, as it always does, except on the computer's screen: a hand on it has its
//! trigger, grip and stick taken from VRChat ([`Turn::screen_hands`]). (N4N0's menu in the play space, which these
//! lasers used too, is gone since batch 1295: the menu before the person has the orbit panels' own.)
//!
//! Every turn costs one read of the poses (predicted to when the turn's changes light the displays) while the watch is
//! on or something is up, the actions only while there is something to point at, and SteamVR calls only for what moved:
//! the watch and the strip when their hover changes, the lasers' pictures once.

pub mod input;
pub mod laser;
pub mod prompt;
pub mod screen;
pub mod stop;
pub mod space;
pub mod strip;
pub mod watch;

use super::actions::Actions;
use super::fingers;
use super::{Presenter, SharedCtx};
use super::orbit::block::{Block, HandNow};
use crate::backend::Ctl;
use crate::state::Snapshot;
use input::{HandIn, Interaction, Outcome, Surface, Target, Targets, PANEL, SURFACES};
use orbiters_core::settings::Hand;
use orbiters_openvr::{self as vr, Pose, Universe, MAX_DEVICES};
use std::sync::Arc;
use std::time::Instant;
use watch::Watch;

/// What a turn of the overlay's loop hands the watch, the strip, the band and the lasers.
pub struct Cx<'a, 'o> {
    pub overlay: &'a vr::Overlay<'o>,
    pub steamvr: &'a vr::Client,
    pub(in crate::overlay) presenter: &'a mut Presenter,
    pub snap: &'a Arc<Snapshot>,
    pub backend: &'a Ctl,
    pub actions: &'a Actions,
    /// This turn's actions were read.
    pub input_read: bool,
    /// SteamVR's dashboard shows (it has the controllers: the lasers rest).
    pub dashboard: bool,
    /// The menu is open (before the person or on the avatar's screen): the watch's ring is lit.
    pub menu_open: bool,
    /// Live translation reads the view and nothing covers it (no menu of N4N0's, VRChat's or SteamVR's up, as of the last
    /// turn): "Stop translating" shows at the top of the view ([`stop`]).
    pub translating: bool,
    /// A menu of VRChat's is up, as of the last turn: the computer's screen gives way to it.
    pub vrchat_menu: bool,
    /// VRChat shows its world: it gets the controllers' input.
    pub in_game: bool,
    /// The headset is on the face (not known: it is).
    pub worn: bool,
    /// The QR codes marked in the world, as they show ([`crate::overlay::codes`]).
    pub codes: [Option<crate::overlay::codes::Target>; input::CODES],
    /// VRChat is being started, or was not: its card (`crate::launching`).
    pub launching: Option<&'a crate::launching::Card>,
    /// Cached `[LeftHand, RightHand]` controller device indices for this turn.
    pub controllers: [Option<u32>; 2],
    /// Cached `steamvr.time_since_vsync()` for this turn.
    pub since_vsync: Option<f32>,
    /// The hands whose finger is at a part of the menu or its keyboard, as of the last turn: it touches nothing here.
    pub fingers_away: [bool; 2],
}

/// What a turn did beyond its pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    /// A press happened (for the click sound).
    pub clicked: bool,
    /// The watch was pressed: the menu opens, or closes.
    pub toggle_menu: bool,
    /// A row of the menu mismatch strip was pressed: what it says is to be reported ([`crate::mismatch`]).
    pub mismatch: Option<crate::mismatch::Kind>,
    /// "Share with friends…" on the card of a 3D picture just taken (`crate::overlay::offer_card`): N4N0's menu opens on its friends to
    /// choose, for the picture of this folder.
    pub share_friends: Option<String>,
    /// "Open in Social" pressed on a "Want to play with you" notification: pre-select this friend in the Social sheet.
    pub open_social: Option<String>,
    /// "Stop translating" was pressed: live translation is to be turned off.
    pub stop_translating: bool,
    /// The hands on the computer's screen: their sticks are wanted from VRChat (their triggers and grips are [`Floating::screen_block`]'s).
    pub screen_hands: [bool; 2],
    /// The marked QR code a laser is on, and the one that was pressed: its page is to open.
    pub code_pointed: Option<u64>,
    pub code_pressed: Option<u64>,
    /// A press on the card of VRChat being started (`crate::launching`).
    pub launching: Option<crate::launching::Part>,
}

/// The top bit of the band's id for the window's offers ([`crate::window_rest`]): they and "Talk with N4N0?" both count
/// from 1.
const REST_BIT: u64 = 1 << 63;
/// The top bits of a friend's offer to look at a 3D picture together, and of the share chip's friend picker
/// (`crate::shared_view_ui`).
const SHARE_BIT: u64 = 1 << 62;
const PICK_BIT: u64 = 1 << 61;
/// Steps of a band's line of time left that are painted.
const STEPS: f32 = 60.0;
/// And the world notices' ([`crate::world_notice`], REQUEST13), which count from 1 too.
const NOTICE_BIT: u64 = 1 << 60;
/// And the avatar gun's cards (`crate::avatar_gun_ui`), after the share picker and before Keep open.
const GUN_BIT: u64 = 1 << 59;
/// And the friend alerts (`crate::friend_watch_ui`, batch 1130 K), after the world notice.
const WATCH_BIT: u64 = 1 << 58;
/// And the card of a 3D picture just taken (`crate::overlay::offer_card`, batch 1201 B round 2): its picture's id, cut under the bits.
const CAPTURE_BIT: u64 = 1 << 57;
/// Group photo announcement & "Want to play with you" notifications (batch 1211).
const GROUP_PHOTO_BIT: u64 = 1 << 56;
const WANT_TO_PLAY_BIT: u64 = 1 << 55;
/// And the question to link the VRChat account played here (`crate::vrchat_link_ui`): its account's digest, cut under the bits.
const LINK_BIT: u64 = 1 << 54;
/// And VRChat being started (`crate::launching`): when, in milliseconds.
const LAUNCHING_BIT: u64 = 1 << 53;

/// The step of a busy mark's turn now, twelve a second: a card with one is painted again as it changes.
pub(super) fn turning() -> u64 {
    static SINCE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    SINCE.get_or_init(Instant::now).elapsed().as_millis() as u64 / 83
}

/// SteamVR did not make one of these overlays. (Full, it is no fault: other programs hold most of its room.)
fn refused(e: &anyhow::Error) {
    if !super::slots::is_full(e) {
        log_warn!("{e}", e = e);
    }
}

/// The band's id for the card of the picture `offer` ([`crate::controller::explorer::Offer::id`], a hash: cut under the kinds' bits).
fn capture_band_id(offer: u64) -> u64 {
    (offer & (CAPTURE_BIT - 1)) | CAPTURE_BIT
}

/// What has the band, one at a time, in this order when several are up: "Talk with N4N0?", a friend's offer to look at a
/// 3D picture together, the share chip's friend picker, Keep open (the window's countdown), then the world notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandOffer {
    Talk(u64),
    Share(u64),
    Pick(u64),
    Rest(u64),
    Notice(u64),
    Gun(u64),
    Watch(u64),
    GroupPhoto(u64),
    WantToPlay(u64),
    Link(u64),
}

impl BandOffer {
    /// The first of those up.
    fn first(talk: Option<u64>, share: Option<u64>, pick: Option<u64>, rest: Option<u64>, notice: Option<u64>) -> Option<Self> {
        talk.map(Self::Talk).or(share.map(Self::Share)).or(pick.map(Self::Pick)).or(rest.map(Self::Rest)).or(notice.map(Self::Notice))
    }

    /// Its id on the band: each kind counts from 1 under a top bit of its own, so two kinds never share an id.
    fn id(self) -> u64 {
        match self {
            Self::Talk(id) => id,
            Self::Share(id) => id | SHARE_BIT,
            Self::Pick(id) => id | PICK_BIT,
            Self::Rest(id) => id | REST_BIT,
            Self::Notice(id) => id | NOTICE_BIT,
            Self::Gun(id) => id | GUN_BIT,
            Self::Watch(id) => id | WATCH_BIT,
            Self::GroupPhoto(id) => id | GROUP_PHOTO_BIT,
            Self::WantToPlay(id) => id | WANT_TO_PLAY_BIT,
            Self::Link(id) => (id & (LINK_BIT - 1)) | LINK_BIT,
        }
    }
}

/// What the band has to tell the service of the window's offer it shows (`showing`: now), given what it last said:
/// `Some(what)` when that changed, then remembered as said.
fn band_says(said: &mut Option<u64>, showing: Option<u64>) -> Option<Option<u64>> {
    (*said != showing).then(|| {
        *said = showing;
        showing
    })
}

pub struct Floating {
    key: String,
    watch: Watch,
    /// The computer screen's button beside it (none when SteamVR would not make its overlay, or where there is no such screen), and the
    /// screen while it is open.
    screen_button: Option<Watch>,
    screen: Option<screen::Screen>,
    /// The closing effect it leaves with.
    screen_leaving: screen::leaving::Leaving,
    /// Which hands' triggers and grips the screen takes from VRChat, by the panels' rules ([`crate::overlay::orbit::block`]).
    screen_triggers: Block,
    screen_grips: Block,
    /// The menu mismatch strip (none when SteamVR would not make its overlay).
    strip: Option<strip::Strip>,
    /// Whether it is folded now ([`strip::Folding`]).
    folding: strip::Folding,
    /// "Talk with N4N0?", or the window's "will minimize to save memory" (none when SteamVR would not make its overlay).
    prompt: Option<prompt::Prompt>,
    /// "Stop translating" (none when SteamVR would not make its overlay).
    stop: Option<stop::Stop>,
    /// When it was pressed: it stays away while translation stops (a second or two), unless that does not come.
    stopped: Option<Instant>,
    /// The first-person video its capsule last said shows, and when ([`REC_BEAT`]).
    rec_beat: Option<(u64, Instant)>,
    /// The window's offer to close the band last told the service it shows (`None`: it said it shows none).
    rest_said: Option<u64>,
    /// When the world notice was last said to be held back behind a menu (once a second at most).
    notice_held: Option<Instant>,
    /// When the service last heard that a laser is on the world notice (batch 1201 B: its time starts again).
    notice_pointed: Option<Instant>,
    /// The card of a 3D picture just taken: the picture whose first time's question is up on it; when the service last heard
    /// that a laser is on it (batch 1201 B round 2).
    capture_asking: Option<u64>,
    /// The picture whose card shows its shares, where its 3D view is made being chosen (batch 1236).
    capture_shares: Option<u64>,
    capture_pointed: Option<Instant>,
    /// The picture whose card was up last turn: a card comes up only for a picture whose sharing is undecided, and once up it stays
    /// while a share pressed on it goes ([`crate::overlay::offer_card::wanted`]).
    capture_up: Option<u64>,
    /// The world notice whose "Take a 3D picture" a trigger pulled: it acts when let go on it ([`notice_release`]).
    notice_down: Option<u64>,
    /// When the friend alert was last said to be held back behind a menu (once a second at most).
    watch_held: Option<Instant>,
    /// Held/pointed tracking for group photo and want-to-play cards (batch 1211).
    group_photo_held: Option<Instant>,
    group_photo_pointed: Option<Instant>,
    want_to_play_held: Option<Instant>,
    want_to_play_pointed: Option<Instant>,
    lasers: laser::Lasers,
    input: Interaction,
    /// Shared lightweight egui context for watch, strip, prompt, stop (lazily created on first paint).
    shared: Option<SharedCtx>,
    /// The headset's frame and its photons' delay after a vsync, for the poses' prediction (read once).
    timing: Option<(f32, f32)>,
    last_turn: Option<Instant>,
    /// Nothing of it shows (the watch off, nothing up): the last turn put everything away.
    resting: bool,
    /// Something of it could be pointed at, or is held, as of the last turn.
    reachable: bool,
    /// Pointing was active on the previous turn (avoids redundant reset/laser-hide work while idle).
    was_pointing: bool,
    /// Each hand's finger at what floats, and how far in front of it, when it is at something ([`Floating::fingers_turn`]).
    fingers: [fingers::Finger<Target>; 2],
    finger_gaps: [Option<f32>; 2],
}

impl Floating {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        Ok(Self {
            key: key.to_string(),
            watch: Watch::new(overlay, key, watch::Button::Menu)?,
            screen_button: screen::OFFERED.then(|| Watch::new(overlay, key, watch::Button::Screen).map_err(|e| refused(&e)).ok()).flatten(),
            screen: None,
            screen_leaving: screen::leaving::Leaving::new(key),
            screen_triggers: Block::default(),
            screen_grips: Block::default(),
            strip: strip::Strip::new(overlay, key).map_err(|e| refused(&e)).ok(),
            folding: strip::Folding::default(),
            prompt: prompt::Prompt::new(overlay, key).map_err(|e| refused(&e)).ok(),
            stop: stop::Stop::new(overlay, key).map_err(|e| refused(&e)).ok(),
            stopped: None,
            rec_beat: None,
            rest_said: None,
            notice_held: None,
            notice_pointed: None,
            capture_asking: None,
            capture_shares: None,
            capture_pointed: None,
            capture_up: None,
            notice_down: None,
            watch_held: None,
            group_photo_held: None,
            group_photo_pointed: None,
            want_to_play_held: None,
            want_to_play_pointed: None,
            lasers: laser::Lasers::new(overlay, key)?,
            input: Interaction::default(),
            shared: None,
            timing: None,
            last_turn: None,
            resting: false,
            reachable: false,
            was_pointing: false,
            fingers: Default::default(),
            finger_gaps: [None; 2],
        })
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.watch.destroy(overlay);
        if let Some(button) = &self.screen_button {
            button.destroy(overlay);
        }
        if let Some(screen) = self.screen.as_mut() {
            screen.destroy(overlay, None);
        }
        self.screen_leaving.destroy(overlay);
        if let Some(strip) = &self.strip {
            strip.destroy(overlay);
        }
        if let Some(prompt) = &self.prompt {
            prompt.destroy(overlay);
        }
        if let Some(stop) = &self.stop {
            stop.destroy(overlay);
        }
        self.lasers.destroy(overlay);
    }

    /// Which hands' triggers and grips the computer's screen takes from VRChat from the next read on.
    pub fn screen_block(&self) -> ([bool; 2], [bool; 2]) {
        (self.screen_triggers.blocked(), self.screen_grips.blocked())
    }

    /// The computer's screen may be before the eyes, or what is left of it as it closes: a picture of what they see would have it.
    pub fn screen_shows(&self) -> bool {
        self.screen.as_ref().is_some_and(screen::Screen::showing) || self.screen_leaves()
    }

    /// Its closing effect plays: a picture of it at each of the headset's.
    pub fn screen_leaves(&self) -> bool {
        self.screen_leaving.playing()
    }

    /// Nothing of it could be pointed at, and none is held: the loop may take its time ([`super::turn_length`]).
    pub fn quiet(&self) -> bool {
        !self.reachable
    }

    /// Seconds from now to when what this turn changes lights the displays: the rest of this frame, then from its vsync
    /// to its photons.
    fn prediction(&mut self, steamvr: &vr::Client, since_vsync: Option<f32>) -> f32 {
        let (frame, photons) = *self.timing.get_or_insert_with(|| {
            let hz = steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| *hz > 1.0).unwrap_or(90.0);
            (1.0 / hz, steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| (0.0..0.1).contains(s)).unwrap_or(0.0))
        });
        let since = since_vsync.or_else(|| steamvr.time_since_vsync()).unwrap_or(0.0);
        ((frame - since).max(0.0) + photons).clamp(0.0, 0.05)
    }

    /// One turn: the watch, the strip, the band and the lasers.
    pub fn update(&mut self, cx: Cx<'_, '_>) -> Turn {
        let settings = &cx.snap.settings.floating;
        let now = Instant::now();
        let dt = self.last_turn.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_turn = Some(now);
        let mut turn = Turn::default();
        // The menu mismatch strip shows whenever its switch is on: the moments it is for are those where N4N0's menus are wrong. Its X closes it
        // for this VRChat session (batch 1216 [13]).
        let strip_on = crate::mismatch::shown(crate::mismatch::switches(&cx.snap.settings).buttons, cx.snap.vrchat.pid) && self.strip.is_some();
        // "Talk with N4N0?", while the wake word heard during a call has it up.
        let now_ms = crate::wake_offer::now_ms();
        let offer = crate::wake_offer::up(cx.snap.n4n0.voice.wake_offer, now_ms).filter(|_| self.prompt.is_some());
        // Or, the band free, a friend's offer to look at a 3D picture together, then the share chip's friend picker
        // (`crate::shared_view_ui`).
        let shared = cx.snap.shared_view.arc();
        let share_offer = shared.offer.clone().filter(|o| offer.is_none() && self.prompt.is_some() && o.until_ms > now_ms);
        let pick = crate::shared_view_ui::picking(now_ms).filter(|_| offer.is_none() && share_offer.is_none() && self.prompt.is_some() && shared.outgoing.is_none() && !shared.targets.is_empty());
        // Or, the band free, the avatar gun's question or notice (`crate::avatar_gun_ui`): the question before the eyes, the
        // notice low and to the right as the world notice.
        let gun = cx.snap.avatar_gun.card.clone().filter(|c| c.up(crate::controller::unix_ms()) && offer.is_none() && share_offer.is_none() && pick.is_none() && self.prompt.is_some());
        // Or, the band free, "Orbiters - N4N0 will minimize to save memory" with Keep open (`crate::window_rest`).
        let rest = cx.snap.window_rest.offer.filter(|o| offer.is_none() && share_offer.is_none() && pick.is_none() && gun.is_none() && self.prompt.is_some() && cx.snap.window_rest.kept != Some(o.id));
        // The band's ids: a wake offer's, a share offer's, a picker's, the gun's card, or a rest offer's, each kind with its top bit (all count from 1).
        let band = BandOffer::first(offer.map(|o| o.id), share_offer.as_ref().map(|o| o.id), pick.map(|p| p.id), rest.map(|o| o.id), None).or(gun.as_ref().map(|c| BandOffer::Gun(crate::avatar_gun_ui::shown_id(c)))).map(BandOffer::id);
        let in_the_way = cx.menu_open || cx.dashboard;
        // Or, the band free, VRChat being started, or why it was not (`crate::launching`): before what can wait, and beside our menu while that is up.
        let launching = cx.launching.filter(|c| band.is_none() && self.prompt.is_some() && launching_face(c, cx.menu_open, cx.dashboard).is_some());
        let band = band.or(launching.map(|c| (c.id & (LAUNCHING_BIT - 1)) | LAUNCHING_BIT));
        // Or, the band free, the card of a 3D picture just taken, with its shares (batch 1201 B round 2), where VRChat's camera
        // does not have them: never over a menu, our panel or SteamVR's dashboard (it waits: its time is minutes).
        let capture = crate::overlay::offer_card::wanted(cx.snap, self.capture_asking, self.capture_up, self.capture_shares).filter(|_| band.is_none() && self.prompt.is_some() && !in_the_way);
        if capture.is_none() {
            self.capture_asking = None;
        }
        self.capture_up = capture.as_ref().map(|c| c.offer.id);
        let band = band.or(capture.as_ref().map(|c| capture_band_id(c.offer.id)));
        // Or, the band free, a group photo announcement (batch 1211): larger card at bottom center; held behind a menu.
        let group_photo = cx.snap.social_notice.group_photo.clone().filter(|c| c.up(crate::controller::unix_ms()) && band.is_none() && self.prompt.is_some());
        if let Some(c) = group_photo.as_ref().filter(|_| in_the_way) {
            if self.group_photo_held.is_none_or(|at| now.duration_since(at).as_secs_f32() >= 1.0) {
                self.group_photo_held = Some(now);
                cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::HeldGroupPhoto { id: c.id });
            }
        }
        let group_photo = group_photo.filter(|_| !in_the_way);
        let band = band.or(group_photo.as_ref().map(|c| BandOffer::GroupPhoto(c.id).id()));
        // Or, the band free, a "Want to play with you" card (batch 1211): bottom center of view; held behind a menu.
        let want_to_play = cx.snap.social_notice.want_to_play.clone().filter(|c| c.up(crate::controller::unix_ms()) && band.is_none() && self.prompt.is_some());
        if let Some(c) = want_to_play.as_ref().filter(|_| in_the_way) {
            if self.want_to_play_held.is_none_or(|at| now.duration_since(at).as_secs_f32() >= 1.0) {
                self.want_to_play_held = Some(now);
                cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::HeldWantToPlay { id: c.id });
            }
        }
        let want_to_play = want_to_play.filter(|_| !in_the_way);
        let band = band.or(want_to_play.as_ref().map(|c| BandOffer::WantToPlay(c.id).id()));
        // Or, the band free, the question to link the VRChat account played here (owner 2026-12-16): it waits for its answer, so
        // behind a menu it is only out of the way.
        let link = crate::vrchat_link_ui::LinkCard::of(&cx.snap.vrchat_link).filter(|_| band.is_none() && self.prompt.is_some() && !in_the_way);
        let band = band.or(link.as_ref().map(|c| BandOffer::Link(c.id()).id()));
        // Or, the band still free, "No 3D picture of this world yet" (REQUEST13), never over a menu, our panel or SteamVR's
        // dashboard: held back while one is up (its time waits, a little).
        let notice = cx.snap.explorer.notice.clone().filter(|n| n.up(crate::controller::explorer::now_ms()) && band.is_none() && self.prompt.is_some());
        if let Some(n) = notice.as_ref().filter(|_| in_the_way) {
            if self.notice_held.is_none_or(|at| now.duration_since(at).as_secs_f32() >= 1.0) {
                self.notice_held = Some(now);
                cx.backend.explorer(crate::controller::explorer::Command::NoticeHeld { id: n.id });
            }
        }
        let notice = notice.filter(|_| !in_the_way);
        let band = band.or(notice.as_ref().map(|n| BandOffer::Notice(n.id).id()));
        // Or, the band still free, a friend alert (batch 1130 K), by the world notice's rules: held back behind a menu.
        let alert = cx.snap.friend_watch.alert.clone().filter(|a| a.up(crate::controller::unix_ms()) && band.is_none() && self.prompt.is_some());
        if let Some(a) = alert.as_ref().filter(|_| in_the_way) {
            if self.watch_held.is_none_or(|at| now.duration_since(at).as_secs_f32() >= 1.0) {
                self.watch_held = Some(now);
                cx.backend.friend_watch(crate::controller::friend_watch::Command::Held { id: a.id });
            }
        }
        let alert = alert.filter(|_| !in_the_way);
        let band = band.or(alert.as_ref().map(|a| BandOffer::Watch(a.id).id()));
        // The band at the size of what it shows: the world notice is taller; every other face is "Talk with N4N0?"'s size.
        if let (Some(p), Some(face)) = (self.prompt.as_mut(), launching.and_then(|c| launching_face(c, cx.menu_open, cx.dashboard))) {
            p.fit(cx.overlay, face);
        } else if let (Some(p), Some(_)) = (self.prompt.as_mut(), capture.as_ref()) {
            p.fit(cx.overlay, prompt::Face::Capture);
        } else if let (Some(p), Some(_)) = (self.prompt.as_mut(), group_photo.as_ref()) {
            p.fit(cx.overlay, prompt::Face::GroupPhoto);
        } else if let (Some(p), Some(_)) = (self.prompt.as_mut(), want_to_play.as_ref()) {
            p.fit(cx.overlay, prompt::Face::WantToPlay);
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), link.as_ref()) {
            p.fit(cx.overlay, prompt::Face::Link { tall: c.tall() });
        } else if let (Some(p), Some(n)) = (self.prompt.as_mut(), notice.as_ref()) {
            p.fit(cx.overlay, prompt::Face::World { earns_one: n.earns == Some(1.0), on: None, tall: n.switch.is_some() });
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), gun.as_ref()) {
            p.fit(cx.overlay, prompt::Face::Gun { ask: c.kind == crate::controller::avatar_gun::CardKind::Ask, px: crate::avatar_gun_ui::vr_px(c) });
        } else if let (Some(p), Some(_)) = (self.prompt.as_mut(), alert.as_ref()) {
            p.fit(cx.overlay, prompt::Face::Watch);
        } else if let Some(p) = self.prompt.as_mut().filter(|_| band.is_some()) {
            p.fit(cx.overlay, prompt::Face::Talk);
        }
        // "Stop translating": while translation reads an uncovered view and is not already being stopped by it.
        if !cx.translating || self.stopped.is_some_and(|at| now.duration_since(at) > STOPPING) {
            self.stopped = None;
        }
        // A first-person video recording in the headset (batch 1214) is said by the same capsule, its time and Stop, whatever
        // is up (a recording nothing shows does not go on): translation's Stop waits until it ends.
        let recording = recording_shown(&cx.snap.video_rec);
        let stop_on = (recording.is_some() || stop_shown(cx.translating, cx.menu_open, cx.dashboard, self.stopped.is_some())) && self.stop.is_some();
        if let Some(s) = self.stop.as_mut() {
            s.set_face(recording_face(&cx.snap.video_rec).unwrap_or(stop::Face::Translating));
        }
        let button_on = settings.screen.button && self.screen_button.is_some();
        // (None shows under SteamVR's dashboard or a menu: [`crate::overlay::codes`].)
        let codes_on = cx.codes.iter().any(Option::is_some);
        if !settings.watch && !button_on && self.screen.is_none() && !self.screen_leaving.playing() && !strip_on && band.is_none() && !stop_on && !codes_on {
            if !self.resting {
                self.rest(cx.overlay, cx.presenter, cx.backend);
            }
            self.reachable = false;
            return turn;
        }
        self.resting = false;
        let mut clicked = false;

        let seconds = self.prediction(cx.steamvr, cx.since_vsync);
        let mut poses_now = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, seconds, &mut poses_now);
        let head = poses_now[0].pose_is_valid.then_some(poses_now[0].device_to_absolute);
        let devices = [0, 1].map(|i| cx.controllers[i].filter(|&d| (d as usize) < MAX_DEVICES && poses_now[d as usize].pose_is_valid));
        let grip = |hand: usize| devices[hand].map(|d| poses_now[d as usize].device_to_absolute);

        // The watch, unless it is off, its hand holds the menu or SteamVR's dashboard has the controllers.
        let watch_right = settings.watch_hand == Hand::Right;
        let watch_hand = watch_right as usize;
        let wrist = (!cx.dashboard && self.input.holding() != Some(watch_hand)).then(|| devices[watch_hand].zip(grip(watch_hand)).map(|(d, g)| (d, watch_right, g))).flatten();
        let watch_at = wrist.filter(|_| settings.watch);
        let live = !cx.snap.settings.reduce_motion;
        let watch = self.watch.place(cx.overlay, watch_at, head.as_ref(), dt, live);
        let screen_button = self.screen_button.as_mut().and_then(|b| b.place(cx.overlay, wrist.filter(|_| button_on), head.as_ref(), dt, live));
        // The computer's screen: under every menu, and out of any picture kept of what the eyes see.
        let may = if recording.is_some() {
            screen::May::Private
        } else if in_the_way || cx.vrchat_menu {
            screen::May::GiveWay
        } else {
            screen::May::Show
        };
        let grips = [0, 1].map(|i| devices[i].zip(grip(i)));
        let on_screen = self.screen.as_mut().map(|s| s.place(cx.overlay, cx.presenter, head.as_ref(), grips, may, cx.worn, dt, live, now)).unwrap_or_default();
        let leaves_with = self.screen.as_ref().and_then(|_| super::closing::Look::of(cx.snap));
        // (Taken off, as a menu's.)
        let may_leave = if cx.worn { may } else { may.max(screen::May::GiveWay) };
        self.screen_leaving.turn(cx.overlay, cx.presenter, cx.steamvr, self.screen.as_mut(), grips, may_leave, leaves_with, now);
        if let Some(mut gone) = self.screen.take_if(|s| s.gone()) {
            gone.destroy(cx.overlay, Some(&mut *cx.presenter));
        }
        // The strip on the same wrist, beside it, unless that hand holds the menu or SteamVR's dashboard has the controllers.
        // Nor while VRChat's camera panel is looked for in the eyes' pictures: held, its X is just under the strip.
        let strip_at = (strip_on && !cx.dashboard && !crate::overlay::orbit::panel_spot::reading() && self.input.holding() != Some(watch_hand))
            .then(|| devices[watch_hand].zip(grip(watch_hand)).map(|(d, g)| (d, watch_right, g)))
            .flatten();
        let folded = self.folding.step(crate::mismatch::folded(&cx.snap.settings), cx.snap.camera_open_said == Some(true), now);
        let strip = self.strip.as_mut().and_then(|s| s.place(cx.overlay, strip_at, head.as_ref())).map(|q| if folded { strip::handle_quad(&q) } else { q });
        // Before the eyes, unless SteamVR's dashboard has the controllers.
        let prompt = self.prompt.as_mut().and_then(|p| p.place(cx.overlay, band.filter(|_| !cx.dashboard), head.as_ref()));
        let stop = self.stop.as_mut().and_then(|s| s.place(cx.overlay, stop_on, head.as_ref(), dt, live));
        // The window counts down only while the band is before the eyes showing its offer: said each time that changes,
        // both ways (hidden by SteamVR's dashboard, replaced by "Talk with N4N0?", gone), never once for good (SWEEP-7).
        let showing = rest.filter(|o| self.prompt.as_ref().is_some_and(|p| p.showing(BandOffer::Rest(o.id).id()))).map(|o| o.id);
        if let Some(said) = band_says(&mut self.rest_said, showing) {
            cx.backend.window_rest_shown(said);
        }

        // Who points at what.
        self.reachable = watch.is_some() || screen_button.is_some() || (self.screen.is_some() && cx.worn) || self.screen_leaving.playing() || strip.is_some() || prompt.is_some() || stop.is_some() || codes_on || self.input.holding().is_some();
        let pointing = !cx.dashboard && cx.input_read && head.is_some() && (watch.is_some() || screen_button.is_some() || on_screen.screen.is_some() || on_screen.bar.is_some() || strip.is_some() || prompt.is_some() || stop.is_some() || codes_on);
        // A hand on the screen has its trigger and grip read through what takes them from VRChat.
        let (taken_triggers, taken_grips) = cx.actions.desk_block();
        let mut held = [HandNow::default(); 2];
        let mut gripped = [HandNow::default(); 2];
        let mut finger_down = false;
        let outcome = match head.filter(|_| pointing) {
            Some(head) => {
                self.was_pointing = true;
                let lasers = cx.actions.lasers(cx.steamvr, seconds);
                let grabs = cx.actions.orbit_grips(cx.steamvr, taken_grips);
                let triggers = cx.actions.orbit_triggers(cx.steamvr, taken_triggers);
                let mut hands: [Option<HandIn>; 2] = std::array::from_fn(|i| {
                    grip(i).map(|g| HandIn { grip: g, tip: lasers[i].unwrap_or(g), trigger: triggers[i], grab: grabs[i] })
                });
                let mut surfaces = [None; SURFACES];
                surfaces[PANEL] = on_screen.screen.map(|quad| Surface { quad });
                let targets = Targets {
                    surfaces,
                    bar: on_screen.bar,
                    handle: on_screen.handle,
                    watch: watch.map(|q| (watch_hand, q)),
                    strip: strip.map(|q| (watch_hand, q)),
                    prompt,
                    stop,
                    screen_button: screen_button.map(|q| (watch_hand, q)),
                    panel_on: on_screen.on_hand,
                    bend: on_screen.bend,
                    codes: cx.codes.map(|c| c.map(|c| c.quad)),
                };
                screen::stand_in::lend(&mut hands, &targets, self.screen.as_ref().map(screen::Screen::under), now);
                // A finger at something stands in for that hand's laser, its touch for the trigger (`overlay::fingers`).
                let touches = self.fingers_turn(&cx, &targets, lasers, seconds);
                for (hand, touch) in hands.iter_mut().zip(touches) {
                    if let Some((hand, touch)) = hand.as_mut().zip(touch) {
                        hand.tip = touch.ray;
                        hand.trigger |= touch.down;
                        finger_down |= touch.down;
                    }
                }
                for i in 0..2 {
                    held[i].trigger = hands[i].map_or(triggers[i], |h| h.trigger);
                    gripped[i].trigger = hands[i].map_or(grabs[i], |h| h.grab);
                }
                self.input.face(&head, hands.map(|h| h.map(|h| h.grip)), dt);
                let mut outcome = self.input.step(hands, &targets);
                if folded {
                    outcome.strip_hover = outcome.strip_hover.map(strip::from_handle);
                    outcome.strip_press = outcome.strip_press.map(strip::from_handle);
                }
                withhold(&mut outcome, Current {
                    // The screen's buttons are offered only with their current picture ([`screen::bar::Bar::place`]).
                    bar: true,
                    screen_button: self.screen_button.as_ref().is_none_or(|b| b.current()),
                    watch: self.watch.current(),
                    strip: self.strip.as_ref().is_none_or(|s| s.current()),
                    prompt: self.prompt.as_ref().is_none_or(|p| p.current()),
                    stop: self.stop.as_ref().is_none_or(|s| s.current()),
                });
                self.lasers_for(cx.overlay, cx.presenter, &outcome, &hands, &devices, &head, &targets);
                outcome
            }
            None => {
                if std::mem::take(&mut self.was_pointing) {
                    self.input.reset();
                    self.fingers = Default::default();
                    for hand in 0..2 {
                        self.lasers.update(cx.overlay, cx.presenter, hand, None);
                    }
                }
                Outcome::default()
            }
        };
        let was_closing = self.screen.as_ref().is_some_and(screen::Screen::closing);
        self.use_screen(&cx, &outcome, &mut turn, held, gripped, dt, now);
        self.screen_leaving.pressed(cx.overlay, cx.presenter, self.screen.as_mut(), was_closing, may_leave, leaves_with, now);
        clicked |= std::mem::take(&mut turn.clicked);

        // The watch: the menu opens, or closes (the caller's, as the controller binding's).
        if outcome.watch_press {
            clicked = true;
            turn.toggle_menu = true;
        }
        // A QR code marked in the world: its page is the caller's to open.
        let code = |at: Option<usize>| at.and_then(|c| cx.codes[c]).map(|c| c.mark);
        (turn.code_pointed, turn.code_pressed) = (code(outcome.code_hover), code(outcome.code_press));
        clicked |= turn.code_pressed.is_some();
        // The recording's Stop: the video ends and is saved.
        if outcome.stop_press && recording.is_some() {
            clicked = true;
            match recording_face(&cx.snap.video_rec).zip(outcome.stop_at).map_or(Some(stop::Press::Stop), |(face, at)| face.press(at)) {
                Some(stop::Press::Mic(mic)) => cx.backend.patch_settings(mic.press()),
                Some(stop::Press::Stop) => cx.backend.stop_video(cx.snap.video_rec.session),
                None => {}
            }
        }
        // "Stop translating": translation off; it goes at once.
        if outcome.stop_press && recording.is_none() {
            clicked = true;
            turn.stop_translating = true;
            self.stopped = Some(now);
            if let Some(s) = self.stop.as_mut() {
                s.place(cx.overlay, false, None, 0.0, live);
            }
        }
        // The mismatch strip: a report, nothing else; its X closes it for this VRChat session (it goes next turn), its arrow folds it and its handle unfolds it.
        match outcome.strip_press.and_then(|uv| strip::hit_at(uv, folded)) {
            Some(strip::Hit::Row(kind)) => {
                clicked = true;
                turn.mismatch = Some(kind);
                if let Some(s) = self.strip.as_mut() {
                    s.pressed(kind, now);
                }
            }
            Some(strip::Hit::Close) => {
                clicked = true;
                crate::mismatch::close(cx.snap.vrchat.pid);
            }
            Some(strip::Hit::Fold) => {
                clicked = true;
                if let Some(folded) = self.folding.press(folded) {
                    cx.backend.patch_settings(crate::mismatch::fold(folded));
                }
            }
            None => {}
        }
        // "Talk with N4N0?": N4N0 listens.
        if let Some(offer) = offer.filter(|_| outcome.prompt_press) {
            clicked = true;
            cx.backend.n4n0(crate::ipc::N4n0Command::WakeOffer { accept: true, id: Some(offer.id) });
            if let Some(p) = self.prompt.as_mut() {
                p.pressed(cx.overlay, offer.id);
            }
        }
        // A friend's offer: Show or Not now, on the release, on its pill.
        if let (Some(o), Some(uv)) = (share_offer.as_ref(), outcome.prompt_release) {
            if let Some(accept) = crate::shared_view_ui::answer_at(uv) {
                clicked = true;
                cx.backend.shared_view(crate::ipc::SharedViewCommand::Answer { id: o.id, accept });
                if let Some(p) = self.prompt.as_mut() {
                    p.pressed(cx.overlay, BandOffer::Share(o.id).id());
                }
            }
        }
        // The picker: shown to the friend whose pill it is.
        if let (Some(pk), Some(uv)) = (pick, outcome.prompt_release) {
            if let Some(friend) = crate::shared_view_ui::pick_at(uv, shared.targets.len()).and_then(|i| shared.targets.get(i)) {
                clicked = true;
                cx.backend.shared_view(crate::ipc::SharedViewCommand::Share { contact: friend.id.clone(), capture: pk.capture, revision: pk.revision, reach: pk.reach, moved: pk.moved });
                crate::shared_view_ui::clear_pick();
                if let Some(p) = self.prompt.as_mut() {
                    p.pressed(cx.overlay, BandOffer::Pick(pk.id).id());
                }
            }
        }
        // The avatar gun's card: Allow, Not now, Undo or its cross, on the release, on its part.
        if let (Some(c), Some(uv)) = (gun.as_ref(), outcome.prompt_release) {
            if let Some(part) = crate::avatar_gun_ui::part_at_uv(c, uv) {
                clicked = true;
                cx.backend.avatar_gun(crate::avatar_gun_ui::command(c, part));
                if let Some(p) = self.prompt.as_mut() {
                    p.pressed(cx.overlay, BandOffer::Gun(crate::avatar_gun_ui::shown_id(c)).id());
                }
            }
        }
        // "Take a 3D picture" (the picture waits for VRChat's camera), or its cross. Unlike the two above it acts when let go
        // on the band, and a band gone or changed under the held trigger does nothing (verify-vr: presses on release).
        let held = finger_down || cx.actions.triggers().iter().any(|t| *t);
        let shown = notice.as_ref().map(|n| n.id);
        // A laser on it: its time starts again, so that it does not go while a press is coming (batch 1201 B).
        let pointed = shown.is_some() && outcome.prompt_hover && self.prompt.as_ref().is_some_and(|p| shown.is_some_and(|id| p.showing(BandOffer::Notice(id).id())));
        if let (Some(id), true) = (shown, crate::world_notice::pointed_due(&mut self.notice_pointed, pointed, now)) {
            cx.backend.explorer(crate::controller::explorer::Command::NoticePointed { id });
        }
        if let Some(id) = notice_release(&mut self.notice_down, shown, outcome.prompt_press, held, outcome.prompt_hover, cx.input_read) {
            clicked = true;
            let command = notice.as_ref().filter(|n| n.id == id).and_then(|n| notice_command(n, outcome.prompt_at));
            // "Don't show again" keeps the band: it says there, for a moment, where to turn these cards back on (batch 1215).
            let stays = matches!(command, Some(crate::controller::explorer::Command::NoticeOff { .. }));
            if let Some(command) = command {
                cx.backend.explorer(command);
            }
            if let Some(p) = self.prompt.as_mut().filter(|_| !stays) {
                p.pressed(cx.overlay, BandOffer::Notice(id).id());
            }
        }
        clicked |= outcome.prompt_press && shown.is_some();
        // The card of a 3D picture just taken: its shares, its question, its cross, on the release on them; a laser on it keeps it.
        if let Some(c) = capture.as_ref() {
            let on = outcome.prompt_hover && self.prompt.as_ref().is_some_and(|p| p.showing(capture_band_id(c.offer.id)));
            if crate::world_notice::pointed_due(&mut self.capture_pointed, on, now) {
                cx.backend.explorer(crate::controller::explorer::Command::OfferPointed { offer: c.offer.id });
            }
            if let Some(part) = outcome.prompt_release.and_then(|uv| crate::overlay::offer_card::part_at_uv(c, uv)) {
                clicked = true;
                match crate::overlay::offer_card::press(c, part) {
                    Some(crate::overlay::offer_card::Press::Explorer(command)) => {
                        if matches!(command, crate::controller::explorer::Command::OfferDismiss { .. }) {
                            if let Some(p) = self.prompt.as_mut() {
                                p.pressed(cx.overlay, capture_band_id(c.offer.id));
                            }
                        }
                        self.capture_asking = None;
                        cx.backend.explorer(command);
                    }
                    Some(crate::overlay::offer_card::Press::Ask(on)) => self.capture_asking = on.then_some(c.offer.id),
                    Some(crate::overlay::offer_card::Press::Friends(key)) => turn.share_friends = Some(key),
                    Some(crate::overlay::offer_card::Press::Shares) => self.capture_shares = Some(c.offer.id),
                    Some(crate::overlay::offer_card::Press::Make(key, to)) => {
                        self.capture_shares = Some(c.offer.id);
                        crate::overlay::offer_card::make(cx.backend, key, to);
                    }
                    None => {}
                }
            }
        } else {
            self.capture_pointed = None;
        }
        // Group photo announcement card: "Invite me" or dismiss on trigger release; pointed keeps it open.
        if let Some(c) = group_photo.as_ref() {
            let on = outcome.prompt_hover && self.prompt.as_ref().is_some_and(|p| p.showing(BandOffer::GroupPhoto(c.id).id()));
            if crate::world_notice::pointed_due(&mut self.group_photo_pointed, on, now) {
                cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::PointedGroupPhoto { id: c.id });
            }
            if let Some(part) = outcome.prompt_release.and_then(|uv| crate::social_notice_ui::group_part_at_uv(c, uv)) {
                clicked = true;
                match part {
                    crate::social_notice_ui::Part::Primary => {
                        cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::GroupPhotoInviteMe { id: c.id });
                    }
                    crate::social_notice_ui::Part::Close => {
                        cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissGroupPhoto { id: c.id });
                        if let Some(p) = self.prompt.as_mut() {
                            p.pressed(cx.overlay, BandOffer::GroupPhoto(c.id).id());
                        }
                    }
                }
            }
        } else {
            self.group_photo_pointed = None;
        }
        // "Want to play with you" card: Invite (in-world) or Open in Social, or dismiss on trigger release.
        if let Some(c) = want_to_play.as_ref() {
            let on = outcome.prompt_hover && self.prompt.as_ref().is_some_and(|p| p.showing(BandOffer::WantToPlay(c.id).id()));
            if crate::world_notice::pointed_due(&mut self.want_to_play_pointed, on, now) {
                cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::PointedWantToPlay { id: c.id });
            }
            if let Some(part) = outcome.prompt_release.and_then(|uv| crate::social_notice_ui::play_part_at_uv(c, uv)) {
                clicked = true;
                match part {
                    crate::social_notice_ui::Part::Primary => {
                        if c.can_invite {
                            cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::WantToPlayAct { id: c.id });
                        } else {
                            turn.open_social = Some(c.from_id.clone());
                            cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissWantToPlay { id: c.id });
                            if let Some(p) = self.prompt.as_mut() {
                                p.pressed(cx.overlay, BandOffer::WantToPlay(c.id).id());
                            }
                        }
                    }
                    crate::social_notice_ui::Part::Close => {
                        cx.backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissWantToPlay { id: c.id });
                        if let Some(p) = self.prompt.as_mut() {
                            p.pressed(cx.overlay, BandOffer::WantToPlay(c.id).id());
                        }
                    }
                }
            }
        } else {
            self.want_to_play_pointed = None;
        }
        // VRChat being started: hidden, tried again or read, by the overlay's own host of it.
        if let Some(part) = launching.zip(outcome.prompt_release).and_then(|(c, uv)| c.part_at_uv(uv)) {
            clicked = true;
            turn.launching = Some(part);
        }
        // The VRChat link question: Yes stays to say how it went; the other answers put it away.
        if let (Some(c), Some(uv)) = (link.as_ref(), outcome.prompt_release) {
            if let Some(part) = crate::vrchat_link_ui::part_at_uv(c, uv) {
                clicked = true;
                crate::vrchat_link_ui::press(cx.backend, c, part);
                if part != crate::vrchat_link_ui::Part::Yes {
                    if let Some(p) = self.prompt.as_mut() {
                        p.pressed(cx.overlay, BandOffer::Link(c.id()).id());
                    }
                }
            }
        }
        // A friend alert: its cross, on the release.
        if let (Some(a), Some(uv)) = (alert.as_ref(), outcome.prompt_release) {
            if let Some(command) = crate::friend_watch_ui::command(a, uv) {
                clicked = true;
                cx.backend.friend_watch(command);
                if let Some(p) = self.prompt.as_mut() {
                    p.pressed(cx.overlay, BandOffer::Watch(a.id).id());
                }
            }
        }
        // Keep open: the window stays.
        if let Some(o) = rest.filter(|_| outcome.prompt_press) {
            clicked = true;
            cx.backend.keep_window_open(o.id);
            if let Some(p) = self.prompt.as_mut() {
                p.pressed(cx.overlay, BandOffer::Rest(o.id).id());
            }
        }
        self.watch.paint(cx.overlay, cx.presenter, &mut self.shared, outcome.watch_hover, cx.menu_open);
        if let Some(button) = self.screen_button.as_mut() {
            button.paint(cx.overlay, cx.presenter, &mut self.shared, outcome.screen_hover, self.screen.as_ref().is_some_and(|s| !s.closing()));
        }
        if let Some(screen) = self.screen.as_mut() {
            screen.paint(cx.overlay, cx.presenter, &mut self.shared);
        }
        if let Some(s) = self.stop.as_mut() {
            s.paint(cx.overlay, cx.presenter, &mut self.shared, outcome.stop_hover);
        }
        // The recording goes on while its capsule shows: said to the service a few times a second (`video_indicator`).
        if let Some((session, _)) = recording.filter(|_| self.stop.as_ref().is_some_and(|s| s.showing() && s.current())) {
            if self.rec_beat.is_none_or(|(at_session, at)| at_session != session || now.duration_since(at) >= REC_BEAT) {
                self.rec_beat = Some((session, now));
                cx.backend.video_indicator(session, orbiters_core::clock::now_ns());
            }
        }
        if let Some(s) = self.strip.as_mut() {
            s.paint(cx.overlay, cx.presenter, &mut self.shared, outcome.strip_hover.and_then(|uv| strip::hit_at(uv, folded)), folded, now);
        }
        if let (Some(p), Some(offer)) = (self.prompt.as_mut(), offer) {
            p.paint(cx.overlay, cx.presenter, &mut self.shared, prompt::Face::Talk, outcome.prompt_hover, offer.left(now_ms));
        } else if let (Some(p), Some(o)) = (self.prompt.as_mut(), share_offer.as_ref()) {
            let hover = outcome.prompt_at.and_then(crate::shared_view_ui::answer_at);
            let left = o.left(now_ms);
            let look = prompt::look_of((o.id, &o.from, &o.title, hover, orbiters_i18n::language(), (left * STEPS).ceil() as u32));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::shared_view_ui::paint_offer(painter, &o.from, &o.title, hover, left));
        } else if let (Some(p), Some(pk)) = (self.prompt.as_mut(), pick) {
            let names: Vec<String> = shared.targets.iter().map(|t| t.name.clone()).collect();
            let hover = outcome.prompt_at.and_then(|uv| crate::shared_view_ui::pick_at(uv, names.len()));
            let left = pk.left(now_ms);
            let look = prompt::look_of((pk.id, &names, hover, orbiters_i18n::language(), (left * STEPS).ceil() as u32));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::shared_view_ui::paint_pick(painter, &names, hover, left));
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), gun.as_ref()) {
            let hover = outcome.prompt_at.and_then(|uv| crate::avatar_gun_ui::part_at_uv(c, uv));
            let left = c.left(crate::controller::unix_ms());
            let look = prompt::look_of((c.id, format!("{:?}{:?}", c.kind, c.hint), &c.from, &c.avatar, hover, orbiters_i18n::language(), (left * STEPS).ceil() as u32));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::avatar_gun_ui::paint_vr(painter, c, hover, left));
        } else if let (Some(p), Some(o)) = (self.prompt.as_mut(), rest) {
            p.paint(cx.overlay, cx.presenter, &mut self.shared, prompt::Face::KeepOpen { seconds: o.seconds(now_ms) }, outcome.prompt_hover, o.left(now_ms));
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), capture.as_ref()) {
            let hover = outcome.prompt_at.and_then(|uv| crate::overlay::offer_card::part_at_uv(c, uv));
            let look = prompt::look_of((crate::overlay::offer_card::look(c), hover, orbiters_i18n::language()));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::overlay::offer_card::paint(painter, egui::Pos2::ZERO, crate::overlay::offer_card::VR_S, crate::world_notice::GROUND, c, hover));
            p.fade(cx.overlay, 1.0);
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), group_photo.as_ref()) {
            crate::social_notice_ui::prime_art(&c.group_icon, None, cx.backend, cx.snap);
            let hover = outcome.prompt_at.and_then(|uv| crate::social_notice_ui::group_part_at_uv(c, uv));
            let look = prompt::look_of((prompt::group_look(c), hover, orbiters_i18n::language()));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::social_notice_ui::paint_group_photo_vr(painter, c, hover));
            p.fade(cx.overlay, crate::social_notice_ui::opacity_of(c.until_ms, c.for_ms, crate::controller::unix_ms()));
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), want_to_play.as_ref()) {
            crate::social_notice_ui::prime_art(&c.from_icon, Some(&c.from_id), cx.backend, cx.snap);
            let hover = outcome.prompt_at.and_then(|uv| crate::social_notice_ui::play_part_at_uv(c, uv));
            let look = prompt::look_of((prompt::play_look(c), hover, orbiters_i18n::language()));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::social_notice_ui::paint_want_to_play_vr(painter, c, hover));
            p.fade(cx.overlay, crate::social_notice_ui::opacity_of(c.until_ms, c.for_ms, crate::controller::unix_ms()));
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), launching) {
            super::launching::paint(p, cx.overlay, cx.presenter, &mut self.shared, c, outcome.prompt_at.and_then(|uv| c.part_at_uv(uv)));
        } else if let (Some(p), Some(c)) = (self.prompt.as_mut(), link.as_ref()) {
            crate::social_notice_ui::prime_art(&c.image_url, Some(&c.offer_id), cx.backend, cx.snap);
            let hover = outcome.prompt_at.and_then(|uv| crate::vrchat_link_ui::part_at_uv(c, uv));
            let look = prompt::look_of((crate::vrchat_link_ui::look(c), hover, orbiters_i18n::language()));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::vrchat_link_ui::paint_vr(painter, c, hover));
            p.fade(cx.overlay, 1.0);
        } else if let (Some(p), Some(n)) = (self.prompt.as_mut(), notice.as_ref()) {
            // No line of time on it: its picture changes only with the laser; it fades out at SteamVR's alpha.
            let tall = n.switch.is_some();
            let on = outcome.prompt_at.and_then(|uv| crate::world_notice::part_of_uv(n, uv));
            if tall || n.off {
                // With its avatar switch (batch 1129 D), or saying where to turn these cards back on (batch 1215): painted with its words.
                let look = prompt::look_of((n.id, n.switch.as_ref().map(|sw| sw.label()), n.off, on, n.earns == Some(1.0), orbiters_i18n::language()));
                p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::world_notice::paint_vr_notice(painter, n, on));
            } else {
                p.paint(cx.overlay, cx.presenter, &mut self.shared, prompt::Face::World { earns_one: n.earns == Some(1.0), on, tall }, outcome.prompt_hover, 0.0);
            }
            p.fade(cx.overlay, crate::world_notice::opacity(n, crate::controller::explorer::now_ms()));
        } else if let (Some(p), Some(a)) = (self.prompt.as_mut(), alert.as_ref()) {
            let lit = outcome.prompt_at.is_some_and(crate::friend_watch_ui::on_close);
            let yes = outcome.prompt_at.is_some_and(|uv| crate::friend_watch_ui::on_yes(a, uv));
            let look = prompt::look_of((a.id, &a.text, lit, yes, orbiters_i18n::language()));
            p.paint_with(cx.overlay, cx.presenter, &mut self.shared, look, |painter| crate::friend_watch_ui::paint_vr(painter, a, lit, yes));
            p.fade(cx.overlay, crate::friend_watch_ui::opacity(a, crate::controller::unix_ms()));
        } else if let Some(p) = self.prompt.as_mut() {
            p.evict_if_hidden(cx.presenter);
        }
        turn.clicked = clicked;
        turn
    }

    /// The computer's screen this turn: its button opens and closes it, the lasers use it, and the hands on it are taken from VRChat.
    #[allow(clippy::too_many_arguments)]
    fn use_screen(&mut self, cx: &Cx<'_, '_>, outcome: &Outcome, turn: &mut Turn, mut triggers: [HandNow; 2], mut grips: [HandNow; 2], dt: f32, now: Instant) {
        if outcome.screen_press {
            turn.clicked = true;
            match self.screen.as_mut() {
                Some(s) if s.closing() => s.stay(),
                Some(s) => s.close(),
                None => match screen::Screen::open(cx.overlay, &self.key, &cx.snap.settings.floating.screen) {
                    Ok(s) => self.screen = Some(s),
                    Err(e) => refused(&e),
                },
            }
        }
        let held_by = (0..2).find(|&hand| self.input.held_by(hand) == Some(PANEL));
        let hands = if self.screen.is_some() { screen::Screen::hands(outcome, held_by) } else { [false; 2] };
        turn.screen_hands = hands;
        for i in 0..2 {
            triggers[i].on_panel = hands[i];
            grips[i].on_panel = hands[i];
        }
        self.screen_triggers.step(triggers, self.screen.is_some());
        self.screen_grips.step(grips, self.screen.is_some());
        let Some(screen) = self.screen.as_mut() else { return };
        // Their sticks, once VRChat no longer gets them (where that can be): a push that began as a walk scrolls nothing.
        let sticks = if hands == [false; 2] {
            [[0.0; 2]; 2]
        } else {
            let (taken, can) = (cx.actions.sticks_taken(), cx.in_game && cx.actions.takes_sticks());
            let read = cx.actions.sticks(cx.steamvr);
            std::array::from_fn(|i| read.as_ref().filter(|_| hands[i] && (taken[i] || !can)).map_or([0.0; 2], |p| [p.sticks[i].x, p.sticks[i].y]))
        };
        let sticks = std::array::from_fn(|i| screen::stand_in::stick(i, now).unwrap_or(sticks[i]));
        if let Some(hand) = held_by {
            let by = screen::pushed(sticks[hand], dt);
            if by != 0.0 {
                self.input.push(by, screen::NEAREST_M, screen::FARTHEST_M);
            }
        }
        turn.clicked |= screen.act(cx.backend, outcome, held_by, sticks, triggers.map(|t| t.trigger), dt, now);
    }

    /// Each hand's finger at what floats within its reach: the watch and what stands beside it (the other hand's finger), the computer's screen and its
    /// bar, and the cards before the eyes. At nothing while it is at the menu, nor while a hand moves the screen.
    fn fingers_turn(&mut self, cx: &Cx<'_, '_>, targets: &Targets, lasers: [Option<vr::Matrix34>; 2], seconds: f32) -> [Option<fingers::Touch<Target>>; 2] {
        let tips = cx.actions.index_tips(cx.steamvr, seconds, lasers);
        let moving = self.input.holding().is_some();
        let (screen, bar) = (targets.surfaces[PANEL].map(|s| s.quad), targets.bar);
        std::array::from_fn(|h| {
            let other = |on: Option<(usize, space::Quad)>| on.filter(|(hand, _)| *hand != h).map(|(_, quad)| quad);
            let hung = targets.panel_on == Some(h);
            let faces: Vec<_> = [
                (Target::Surface(PANEL), screen.filter(|_| !hung)),
                (Target::Bar, bar.filter(|_| !hung)),
                (Target::Watch, other(targets.watch)),
                (Target::Screen, other(targets.screen_button)),
                (Target::Strip, other(targets.strip)),
                (Target::Prompt, targets.prompt),
                (Target::Stop, targets.stop),
            ]
            .into_iter()
            .filter_map(|(key, quad)| Some(fingers::Face { key, quad: quad?, keys: false }))
            .collect();
            let was_down = self.fingers[h].is_down();
            let touch = self.fingers[h].step(tips[h].filter(|_| !moving && !cx.fingers_away[h]), lasers[h].map(|tip| space::ray(&tip)), &faces);
            if touch.is_some_and(|t| t.down) && !was_down {
                cx.actions.pulse(cx.steamvr, h);
            }
            self.finger_gaps[h] = touch.map(|t| t.gap);
            touch
        })
    }

    /// Each hand's laser as this turn's outcome says: from its tip to what it is on.
    #[allow(clippy::too_many_arguments)]
    fn lasers_for(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, outcome: &Outcome, hands: &[Option<HandIn>; 2], devices: &[Option<u32>; 2], head: &vr::Matrix34, targets: &Targets) {
        for hand in 0..2 {
            let laser = outcome.lasers[hand].zip(hands[hand]).zip(devices[hand]).and_then(|(((target, hit), h), device)| {
                let surface = match target {
                    Target::Surface(s) => targets.surfaces[s]?.quad.transform,
                    Target::Bar => targets.bar?.transform,
                    Target::Watch => targets.watch?.1.transform,
                    Target::Strip => targets.strip?.1.transform,
                    Target::Prompt => targets.prompt?.transform,
                    Target::Stop => targets.stop?.transform,
                    Target::Screen => targets.screen_button?.1.transform,
                    Target::Code(c) => targets.codes[c]?.transform,
                };
                Some(laser::Laser { device, grip: h.grip, tip: h.tip, eyes: space::position(head), end: hit.point, surface, pressed: h.trigger, finger: self.finger_gaps[hand] })
            });
            self.lasers.update(overlay, presenter, hand, laser);
        }
    }

    /// Everything put away (the watch turned off with the menu closed): nothing more is read or drawn
    /// until something shows.
    fn rest(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, backend: &Ctl) {
        self.input.reset();
        if let Some(said) = band_says(&mut self.rest_said, None) {
            backend.window_rest_shown(said);
        }
        self.watch.place(overlay, None, None, 0.0, false);
        self.watch.evict(presenter);
        if let Some(button) = self.screen_button.as_mut() {
            button.place(overlay, None, None, 0.0, false);
            button.evict(presenter);
        }
        self.screen_triggers.release();
        self.screen_grips.release();
        if let Some(s) = self.strip.as_mut() {
            s.place(overlay, None, None);
            s.evict(presenter);
        }
        if let Some(p) = self.prompt.as_mut() {
            p.place(overlay, None, None);
            p.evict(presenter);
        }
        if let Some(s) = self.stop.as_mut() {
            s.place(overlay, false, None, 0.0, false);
            s.evict(presenter);
        }
        for hand in 0..2 {
            self.lasers.update(overlay, presenter, hand, None);
        }
        self.shared = None;
        self.was_pointing = false;
        self.notice_down = None;
        self.resting = true;
    }
}

/// The world notice's press, acted on when let go: `down` the notice a pull began on; `shown` the notice the band shows
/// now; `pulled` a trigger was pulled on the band this turn; `held` a trigger is still down; `on` a laser is on the band;
/// `read` this turn's input was read. Returns the notice to take now. A band showing another notice, or none, cancels.
pub fn notice_release(down: &mut Option<u64>, shown: Option<u64>, pulled: bool, held: bool, on: bool, read: bool) -> Option<u64> {
    if shown.is_none() || (down.is_some() && *down != shown) {
        *down = None;
        return None;
    }
    if pulled {
        *down = shown;
        return None;
    }
    if !read || held {
        return None;
    }
    let id = down.take()?;
    on.then_some(id)
}

/// What a let-go on the world notice asks, by where the laser was on it (`at`, from its top left): its cross closes it (that
/// world is not told again), its avatar switch's row puts that avatar on (batch 1129 D), anywhere else takes a 3D picture
/// (Request20).
fn notice_command(notice: &crate::controller::explorer::WorldNotice, at: Option<[f32; 2]>) -> Option<crate::controller::explorer::Command> {
    crate::world_notice::command(notice, at.and_then(|uv| crate::world_notice::part_of_uv(notice, uv)))
}

/// Which of the floating pieces show a picture of their current layout ([`crate::overlay::presented::Presented::current`]).
#[derive(Clone, Copy, Debug)]
struct Current {
    bar: bool,
    watch: bool,
    strip: bool,
    prompt: bool,
    stop: bool,
    screen_button: bool,
}

/// Takes out of a turn's outcome the pointing and pressing on a piece whose picture SteamVR has not taken yet (verify2: its
/// controls are the new picture's, what shows is the old one). The dashboard tab takes its events through the same rule.
fn withhold(outcome: &mut Outcome, current: Current) {
    if !current.bar {
        outcome.bar_hover = None;
        outcome.bar_press = None;
    }
    if !current.watch {
        outcome.watch_hover = false;
        outcome.watch_press = false;
    }
    if !current.strip {
        outcome.strip_hover = None;
        outcome.strip_press = None;
    }
    if !current.prompt {
        outcome.prompt_hover = false;
        outcome.prompt_press = false;
        outcome.prompt_at = None;
        outcome.prompt_release = None;
    }
    if !current.stop {
        outcome.stop_hover = false;
        outcome.stop_press = false;
    }
    if !current.screen_button {
        outcome.screen_hover = false;
        outcome.screen_press = false;
    }
}

/// How long "Stop translating" stays away after its press while translation is still said to run (its reader ends within a
/// second or two); past it, if translation still runs (the switch was turned on again at once), it shows again.
const STOPPING: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether "Stop translating" shows: translation reads an uncovered view (`translating`), the menu is not open (before the
/// person or on the avatar's screen), SteamVR's dashboard is not up, and it was not just pressed.
/// How often the service hears that a first-person video's capsule shows: well inside its 1.5 s (`RecordingControl::visible`).
const REC_BEAT: std::time::Duration = std::time::Duration::from_millis(350);

/// A first-person video recording in the headset, to say at the top of the view: its session and seconds (batch 1214).
pub fn recording_shown(video: &crate::state::VideoRecStatus) -> Option<(u64, u64)> {
    ((video.first_person || video.capsule) && video.from_vr && matches!(video.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording))
        .then_some((video.session, video.seconds))
}

/// The capsule's face while `video` records in the headset: its time, and "No game sound" when the video has none (REC-04).
pub fn recording_face(video: &crate::state::VideoRecStatus) -> Option<stop::Face> {
    let (_, seconds) = recording_shown(video)?;
    let mic = video.microphone(false);
    if !video.mic_waits && !video.picture_hidden && seconds < video.view_restored_until_s {
        Some(stop::Face::ViewRestored { seconds, no_sound: video.no_game_sound, mic })
    } else {
        Some(stop::Face::Recording { seconds, no_sound: video.no_game_sound, hidden: video.picture_hidden, mic, line: video.mic_waits })
    }
}

/// How the card of VRChat being started stands: the way out of the dark, and why a start failed, are in reach with a menu of ours open too. Under
/// SteamVR's dashboard, which has the controllers, there is none.
fn launching_face(card: &crate::launching::Card, menu_open: bool, dashboard: bool) -> Option<prompt::Face> {
    (!dashboard).then_some(prompt::Face::Launching { failed: card.failed(), over_menu: menu_open })
}

pub fn stop_shown(translating: bool, menu_open: bool, dashboard: bool, just_pressed: bool) -> bool {
    translating && !menu_open && !dashboard && !just_pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With our menu open the card of a start stays, with its Hide or the failure's reason, and stands over the menu: nothing of it before the menu,
    /// at each of the sizes the panels have. Under SteamVR's dashboard it waits.
    #[test]
    fn the_launching_card_stays_in_reach_over_an_open_menu() {
        use crate::launching::{Card, Says};
        use crate::overlay::orbit::standalone;
        use orbiters_openvr::Matrix34;
        let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.2], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, -0.4]] };
        let eyes = space::position(&head);
        let up = |at: space::V3| {
            let d = space::sub(at, eyes);
            d[1].atan2((d[0] * d[0] + d[2] * d[2]).sqrt()).to_degrees()
        };
        for says in [Says::Starting, Says::Failed("Made-up reason".into())] {
            let card = Card { id: 1, says, world: None };
            assert!(launching_face(&card, false, true).is_none() && launching_face(&card, true, true).is_none());
            assert_eq!(launching_face(&card, false, false).unwrap().spot(), crate::launching::VR_SPOT);
            let face = launching_face(&card, true, false).expect("in reach with the menu open");
            let ((distance, below, right), (px, width)) = (face.spot(), face.size());
            let high = width * px[1] as f32 / px[0] as f32;
            let at = space::before_eyes_aside(&head, distance, below, right);
            let edge = |frame: &Matrix34, y: f32| space::position(&space::compose(frame, &space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, y, 0.0])));
            assert!(up(edge(&at, high / 2.0)) < 32.0, "seen without leaning back");
            for size in [0.8, 1.0, 1.25] {
                // The page's top edge is 240 of its units over the menu's middle, and the round buttons over it end within 60 more.
                let menu = standalone::place(&head);
                let top = up(edge(&menu, 300.0 * standalone::UNIT_M * size));
                assert!(up(edge(&at, -high / 2.0)) > top + 2.0, "size {size}: the card's foot at {} degrees, the menu's top at {top}", up(edge(&at, -high / 2.0)));
            }
        }
    }

    /// verify2: the bar, the watch, the strip and the band are neither pointed at nor pressed while their picture is not the
    /// current one; each piece on its own, the others untouched.
    #[test]
    fn a_floating_piece_behind_its_picture_is_not_pressed() {
        let all = Outcome {
            bar_hover: Some([0.5, 0.5]),
            bar_press: Some([0.5, 0.5]),
            watch_hover: true,
            watch_press: true,
            strip_hover: Some([0.5, 0.5]),
            strip_press: Some([0.5, 0.5]),
            prompt_hover: true,
            prompt_press: true,
            prompt_at: Some([0.5, 0.5]),
            prompt_release: Some([0.5, 0.5]),
            stop_hover: true,
            stop_press: true,
            screen_hover: true,
            screen_press: true,
            ..Default::default()
        };
        let every = Current { bar: true, watch: true, strip: true, prompt: true, stop: true, screen_button: true };
        let mut kept = all;
        withhold(&mut kept, every);
        assert_eq!(kept, all, "all current: nothing withheld");
        let mut o = all;
        withhold(&mut o, Current { bar: false, ..every });
        assert!(o.bar_hover.is_none() && o.bar_press.is_none() && o.watch_press && o.prompt_press);
        let mut o = all;
        withhold(&mut o, Current { watch: false, ..every });
        assert!(!o.watch_hover && !o.watch_press && o.bar_press.is_some());
        let mut o = all;
        withhold(&mut o, Current { strip: false, ..every });
        assert!(o.strip_hover.is_none() && o.strip_press.is_none() && o.watch_press);
        let mut o = all;
        withhold(&mut o, Current { prompt: false, ..every });
        assert!(!o.prompt_hover && !o.prompt_press && o.prompt_at.is_none() && o.prompt_release.is_none() && o.strip_press.is_some());
        let mut o = all;
        withhold(&mut o, Current { screen_button: false, ..every });
        assert!(!o.screen_hover && !o.screen_press && o.watch_press, "the screen's button");
        let mut o = all;
        withhold(&mut o, Current { stop: false, ..every });
        assert!(!o.stop_hover && !o.stop_press && o.prompt_press);
    }

    /// Batch 1213: "Stop translating" shows only while translation reads an uncovered view, never with a menu of N4N0's
    /// open or hanging in the play space, SteamVR's dashboard up, or just after its own press.
    /// Batch 1214: a first-person video recording in the headset is said at the top of the view (its time and Stop) while it starts
    /// and records, whatever menu is up; not a video of VRChat's camera (its tile says that), not one shown on the desktop.
    #[test]
    fn a_first_person_video_in_the_headset_is_said_by_the_capsule() {
        use crate::state::{VideoRecState, VideoRecStatus};
        let fpv = |state| VideoRecStatus { session: 9, seconds: 4, first_person: true, from_vr: true, state, ..Default::default() };
        assert_eq!(recording_shown(&fpv(VideoRecState::Starting)), Some((9, 4)));
        assert_eq!(recording_shown(&fpv(VideoRecState::Recording)), Some((9, 4)));
        assert_eq!(recording_shown(&fpv(VideoRecState::Stopping)), None, "saving: nothing more to stop");
        assert_eq!(recording_shown(&fpv(VideoRecState::Idle)), None);
        assert_eq!(recording_shown(&VideoRecStatus { first_person: false, ..fpv(VideoRecState::Recording) }), None, "VRChat's camera's video: its tile");
        assert_eq!(recording_shown(&VideoRecStatus { from_vr: false, ..fpv(VideoRecState::Recording) }), None, "on a screen: the badge");
        // REC-04: a video without game sound (no per-app sound on this Windows) says so in the headset, beside its time.
        assert_eq!(recording_face(&fpv(VideoRecState::Recording)), Some(stop::Face::Recording { seconds: 4, no_sound: false, hidden: false, mic: None, line: false }));
        assert_eq!(
            recording_face(&VideoRecStatus { no_game_sound: true, ..fpv(VideoRecState::Recording) }),
            Some(stop::Face::Recording { seconds: 4, no_sound: true, hidden: false, mic: None, line: false })
        );
        // REC-03: while the headset shows something else than VRChat, the video is black and the capsule says so.
        assert_eq!(
            recording_face(&VideoRecStatus { picture_hidden: true, ..fpv(VideoRecState::Recording) }),
            Some(stop::Face::Recording { seconds: 4, no_sound: false, hidden: true, mic: None, line: false })
        );
        // The overlay can miss every hidden update if SteamVR itself froze. The
        // service must retain the recovery long enough for the headset to show it.
        let mut video = fpv(VideoRecState::Recording);
        video.update_picture(5, true);
        video.update_picture(9, false);
        video.update_picture(10, false);
        assert_eq!(recording_face(&video), Some(stop::Face::ViewRestored { seconds: 10, no_sound: false, mic: None }));
        video.update_picture(14, false);
        assert_eq!(recording_face(&video), Some(stop::Face::Recording { seconds: 14, no_sound: false, hidden: false, mic: None, line: false }));
        video.update_picture(18, true);
        video.update_picture(20, false);
        video.update_picture(21, true);
        assert_eq!(recording_face(&video), Some(stop::Face::Recording { seconds: 21, no_sound: false, hidden: true, mic: None, line: false }));
        // Its face paints in every language without a panic (the words fitted to the capsule).
        for lang in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(lang, || {
                let ctx = egui::Context::default();
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let p = ui.painter();
                    stop::paint_face(p, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(440.0, 96.0)), false, stop::Face::Recording { seconds: 3725, no_sound: false, hidden: false, mic: None, line: false });
                });
                out.textures_delta.clear();
            });
        }
    }

    /// Every kind of offer on the band in turn (night4/window and explorer-app together): one at a time in the band's
    /// order, each under an id of its own, Keep open counted only while it shows, the world notice only when the band is
    /// free of the four before it and acting on the let-go on it, and each one withdrawn leaving the band to the next.
    /// (The pulls and releases of Talk, Keep open, the friend's offer and the picker, and SteamVR's own confirmation of
    /// the picture, are in `Floating::update` and `prompt.rs`'s own test.)
    #[test]
    fn every_offer_on_the_band_keeps_its_own_rules() {
        use BandOffer::*;
        // One number for all five kinds: their ids never meet.
        let all = [Talk(7), Share(7), Pick(7), Rest(7), Notice(7)];
        let ids: std::collections::BTreeSet<u64> = all.iter().map(|o| o.id()).collect();
        assert_eq!(ids.len(), all.len(), "{ids:?}");
        // In turn: with a kind and those after it up, that kind has the band; all withdrawn, the band is free.
        for (i, kind) in all.iter().enumerate() {
            let up = |k: usize| (k >= i).then_some(7u64);
            assert_eq!(BandOffer::first(up(0), up(1), up(2), up(3), up(4)), Some(*kind), "with {kind:?} and those after it up");
        }
        assert_eq!(BandOffer::first(None, None, None, None, None), None, "all withdrawn: the band is free");
        // Keep open: the window counts down only while the band shows it; any kind before it replaces it, and it says so.
        let rest_showing = |band: Option<BandOffer>| band.and_then(|b| matches!(b, Rest(_)).then_some(7));
        let mut said = None;
        assert_eq!(band_says(&mut said, rest_showing(BandOffer::first(None, None, None, Some(7), Some(3)))), Some(Some(7)), "Keep open shows, before the notice");
        for (talk, share, pick) in [(Some(1), None, None), (None, Some(2), None), (None, None, Some(4))] {
            assert_eq!(band_says(&mut said, rest_showing(BandOffer::first(talk, share, pick, Some(7), None))), Some(None), "replaced: not counting");
            assert_eq!(band_says(&mut said, rest_showing(BandOffer::first(None, None, None, Some(7), None))), Some(Some(7)), "back: counting again");
        }
        assert_eq!(band_says(&mut said, rest_showing(BandOffer::first(None, None, None, None, Some(3)))), Some(None), "withdrawn: not counting");
        // The world notice: not on the band under another kind; on it, nothing on the pull, the picture on the let-go on it,
        // and nothing when another kind took the band under the held trigger.
        let notice_shown = |band: Option<BandOffer>| band.and_then(|b| if let Notice(n) = b { Some(n) } else { None });
        let mut down = None;
        assert_eq!(notice_release(&mut down, notice_shown(BandOffer::first(Some(1), None, None, None, Some(3))), true, true, true, true), None, "under Talk it is not on the band");
        let shown = notice_shown(BandOffer::first(None, None, None, None, Some(3)));
        assert_eq!(notice_release(&mut down, shown, true, true, true, true), None, "the pull does nothing");
        assert_eq!(notice_release(&mut down, shown, false, false, true, true), Some(3), "the let-go on it takes the picture");
        assert_eq!(notice_release(&mut down, shown, true, true, true, true), None);
        assert_eq!(notice_release(&mut down, notice_shown(BandOffer::first(None, None, None, Some(7), Some(3))), false, false, true, true), None, "Keep open came under the held trigger: nothing");
    }

    /// The notice's "Take a 3D picture": nothing on the pull, done on the let-go on it; let go off it, or the band gone or
    /// showing another notice under the held trigger, nothing.
    #[test]
    fn the_world_notice_acts_when_let_go_on_it_and_never_after_it_went() {
        let mut down = None;
        assert_eq!(notice_release(&mut down, Some(4), true, true, true, true), None, "the pull does nothing yet");
        assert_eq!(notice_release(&mut down, Some(4), false, true, true, true), None, "held");
        assert_eq!(notice_release(&mut down, Some(4), false, false, true, false), None, "input not read: nothing decided");
        assert_eq!(notice_release(&mut down, Some(4), false, false, true, true), Some(4), "let go on it");
        assert_eq!(notice_release(&mut down, Some(4), false, false, true, true), None, "once");
        notice_release(&mut down, Some(4), true, true, true, true);
        assert_eq!(notice_release(&mut down, Some(4), false, false, false, true), None, "let go off it");
        assert_eq!(down, None);
        notice_release(&mut down, Some(4), true, true, true, true);
        assert_eq!(notice_release(&mut down, None, false, true, false, true), None, "the band went under the trigger");
        assert_eq!(notice_release(&mut down, Some(4), false, false, true, true), None, "and came back: nothing");
        notice_release(&mut down, Some(4), true, true, true, true);
        assert_eq!(notice_release(&mut down, Some(5), false, false, true, true), None, "another notice");
    }

    /// Request20: let go on the notice's cross, it closes; anywhere else on it, it takes a 3D picture.
    #[test]
    fn the_notice_s_cross_closes_it_and_the_rest_takes_a_picture() {
        use crate::controller::explorer::{Command, WorldNotice};
        use crate::controller::notice_switch::{Switch, SwitchState};
        let mut n = WorldNotice { id: 3, world_id: "wrld_x".into(), world_name: String::new(), earns: None, until_ms: u64::MAX, for_ms: 1, switch: None, off: false };
        let pressed = |n: &WorldNotice, at| notice_command(n, at).unwrap();
        assert_eq!(pressed(&n, Some([0.97, 0.5])), Command::NoticeDismiss { id: 3 });
        assert_eq!(pressed(&n, Some([0.86, 0.05])), Command::NoticeDismiss { id: 3 }, "the cross's part is the card's whole height");
        assert_eq!(pressed(&n, Some([0.4, 0.5])), Command::NoticeTake { id: 3 });
        assert_eq!(pressed(&n, Some([0.05, 0.1])), Command::NoticeTake { id: 3 });
        assert_eq!(pressed(&n, None), Command::NoticeTake { id: 3 }, "on it with no place (its edge): the card's own action");
        // Batch 1215: its last row, left of the cross, is "Don't show again"; the cross beside it still closes only this card.
        assert_eq!(pressed(&n, Some([0.3, 0.8])), Command::NoticeOff { id: 3 });
        assert_eq!(pressed(&n, Some([0.97, 0.8])), Command::NoticeDismiss { id: 3 });
        // Batch 1129 D: with its avatar switch, the row under the action (left of the cross) switches, "Don't show again" under it.
        n.switch = Some(Switch { avatar_id: "avtr_x".into(), name: None, state: SwitchState::Offered });
        assert_eq!(pressed(&n, Some([0.3, 0.6])), Command::NoticeSwitch { id: 3 });
        assert_eq!(pressed(&n, Some([0.3, 0.3])), Command::NoticeTake { id: 3 });
        assert_eq!(pressed(&n, Some([0.3, 0.9])), Command::NoticeOff { id: 3 });
        assert_eq!(pressed(&n, Some([0.97, 0.85])), Command::NoticeDismiss { id: 3 });
        n.switch.as_mut().unwrap().state = SwitchState::Switching;
        assert_eq!(notice_command(&n, Some([0.3, 0.6])), None, "under way: nothing");
        // Once pressed, it only says where to turn them back on: a press anywhere on it closes it, nothing else.
        n.switch = None;
        n.off = true;
        for at in [[0.3, 0.8], [0.3, 0.3], [0.97, 0.5]] {
            assert_eq!(pressed(&n, Some(at)), Command::NoticeDismiss { id: 3 }, "{at:?}");
        }
    }

    /// Night3, SWEEP-7 and -8: what the band says of the window's offer follows what it shows, both ways, every time:
    /// shown, hidden (the dashboard, "Talk with N4N0?"), shown again; and an offer shown, gone, then one of the same
    /// number (a later window) is said again (it was said once for good and never again).
    #[test]
    fn the_band_says_what_it_shows_each_time_it_changes() {
        let mut said = None;
        assert_eq!(band_says(&mut said, Some(1)), Some(Some(1)), "shown");
        assert_eq!(band_says(&mut said, Some(1)), None, "nothing new");
        assert_eq!(band_says(&mut said, None), Some(None), "hidden");
        assert_eq!(band_says(&mut said, Some(1)), Some(Some(1)), "shown again");
        assert_eq!(band_says(&mut said, None), Some(None), "gone");
        assert_eq!(band_says(&mut said, Some(1)), Some(Some(1)), "the same number again: said again");
    }
}
