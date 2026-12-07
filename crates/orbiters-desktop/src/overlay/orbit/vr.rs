//! The panels in VR: a SteamVR overlay each, on a plane riding the hand that opened VRChat's menu (Enzo, on 2026-11-07: its wheel "follows the rotation of the hand", and its Quick Menu "is
//! attached to the hand that opened it, the same way"), pointed at with the other hand's laser ([`super::super::floating::laser`]) with the pointing hand's trigger taken from VRChat
//! ([`super::block`]).
//!
//! **What cannot be known in VR, said plainly.** VRChat tells nothing about its menus (see [`super::detect`]), and no eye picture is read here. What is known is the button: VRChat's own
//! bindings (`VRChat_Data/StreamingAssets/SteamVR`) put its `Menu` action on B (Index), Y and B (Touch and most others) and the application menu button (Vive, WMR), a short press being the
//! Quick Menu and a held one the wheel (timed on SteamVR's own times of the press, [`ButtonRead`], against Settings' hold time). What else is known: VRChat's log
//! names its Main Menu's pages as they show ([`MenuButtons::main_menu_said`]), its setting "Hold Quick Menu for Action Menu" ([`vrchat_hold_opens_wheel`]),
//! and SteamVR says when the headset comes off. [`MenuButtons`] follows that and nothing more, so:
//! - only one menu is open at a time, and each thing known to close one closes it here too (Enzo, 2026-11-07: "walking, opening another menu"): the Quick Menu goes with the left stick,
//!   the other menu opening takes the first's place. Anything else that closes one leaves these out of step, as nothing says so: **the parts' close button says nothing is open** and puts that
//!   right at once, and so does a world change, or a long time with no press and no laser on them.
//! - where the menus are on the hand, and how large, can only be measured in a headset: [`Tune`] holds it, set by grabbing the parts and laying them on VRChat's menu ([`Tune::align`]).

use super::super::actions::Actions;
use super::super::floating::laser::{self, Lasers};
use super::super::floating::space::{self, Quad, V3};
use super::super::Presenter;
use super::block::{Block, HandNow, Stuck};
use super::zones::{self, Around, Placed, Zone};
use orbiters_core::settings::VrMotion;
use orbiters_i18n::mark;
use super::Panels;
use crate::backend::Ctl;
use super::camera_frames::{CameraWatch, Source};
use super::camera_track;
use crate::state::{OrbitStatus, Snapshot};
use egui::Pos2;
use orbiters_openvr::{self as vr, ControllerRole, Matrix34, Pose, Universe, MAX_DEVICES};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A press this long is the wheel's, shorter the Quick Menu's, unless Settings says otherwise ([`orbiters_core::settings::OrbitSettings::wheel_hold`]).
/// VRChat does not publish its own: to be confirmed in the headset.
pub const HOLD: Duration = Duration::from_millis(orbiters_core::settings::OrbitSettings::DEFAULT_WHEEL_HOLD_MS as u64);
/// With no press, no laser on them and nothing seen of VRChat's menu for this long, the panels go and nothing is taken to be open: VRChat says nothing of
/// its menus, so a menu taken as open and never confirmed is let go rather than kept over what VRChat shows now (2026-11-29: from 300 s).
pub const IDLE_OPEN: Duration = Duration::from_secs(60);
/// The Quick Menu taken as open with nothing touched for [`IDLE_OPEN`] is not let go at once any more (batch 1201 C: Enzo left it open with All tools up
/// and every part of ours went while VRChat's menu stayed): the eye's picture is looked at every [`IDLE_LOOK_EVERY`]; seen there, it stays; seen gone by
/// trusted looks ([`super::qm_buttons::Verdict::IdleGone`]), it goes; never confirmed either way, it goes after this long (the rule before 2026-11-29).
pub const IDLE_UNSEEN: Duration = Duration::from_secs(300);
pub const IDLE_LOOK_EVERY: Duration = Duration::from_secs(10);

/// What a menu taken as open with nothing touched for `idle` comes to: the Quick Menu (`quick_menu`) is looked for in the eye's picture, a look
/// `since_look` ago at the latest; a wheel goes at [`IDLE_OPEN`] as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleStep {
    Stay,
    Look,
    LetGo,
}

pub fn idle_step(idle: Duration, quick_menu: bool, since_look: Option<Duration>) -> IdleStep {
    if idle < IDLE_OPEN {
        IdleStep::Stay
    } else if !quick_menu || idle >= IDLE_UNSEEN {
        IdleStep::LetGo
    } else if since_look.is_none_or(|t| t >= IDLE_LOOK_EVERY) {
        IdleStep::Look
    } else {
        IdleStep::Stay
    }
}

/// One hand's menu button as SteamVR read it: held or not, and when that last changed (SteamVR's own time of the change, `fUpdateTime`, not the turn's:
/// at 72 Hz a turn is 14 ms, and a busy one far more).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonRead {
    pub down: bool,
    pub since: Instant,
}

impl ButtonRead {
    /// What SteamVR said at `read`: `update_time` is the change's time relative to the read, in seconds (negative: before it). A time SteamVR did
    /// not give (0, not a number, after the read) is the read's own; one far back is held to [`ButtonRead::FURTHEST`].
    pub fn from_steamvr(down: bool, update_time: f32, read: Instant) -> Self {
        let ago = if update_time.is_finite() && update_time < 0.0 { Duration::from_secs_f32(-update_time).min(Self::FURTHEST) } else { Duration::ZERO };
        Self { down, since: read.checked_sub(ago).unwrap_or(read) }
    }

    /// The furthest back a change is believed: a turn is never late by more.
    pub const FURTHEST: Duration = Duration::from_secs(2);
}

/// How far the left stick goes before the avatar walks, and for how long, as a thumb resting on it does not.
const WALKS_AT: f32 = 0.5;
const WALKS_AFTER: Duration = Duration::from_millis(200);

/// What the buttons say shows, on which hand (0 left, 1 right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Closed,
    QuickMenu(usize),
    Wheel(usize),
}

/// What VRChat had up when a press began: its own rules for that press hang on it (measured in the SteamVR sandbox on 2026-11-30, batch 1130 L,
/// Touch controllers, VRChat's "Hold Quick Menu for Action Menu" on, `docs/orbit-overlays.md`, "What VRChat does with its menu button").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// None of its menus: short, its Quick Menu on that hand at the release; held, its wheel on that hand.
    Nothing,
    /// Its Quick Menu on the pressing hand: it closes at the release, held or not, and no wheel opens (a held press closes it at the release too).
    QuickMenuHere,
    /// Its Quick Menu on the other hand: short, it moves to the pressing hand; held, nothing, until the other hand closes it: then the held press opens its
    /// wheel (round 2, `h12`).
    QuickMenuThere,
    /// Its wheel on the pressing hand: it closes at the release.
    WheelHere,
    /// Its wheel on the other hand: short, it closes and the Quick Menu opens on the pressing hand; held, a second wheel opens on the pressing hand, both
    /// stay (round 2, `h3`).
    WheelThere,
    /// Its Main Menu: short, it closes and nothing opens; held, nothing at all happens, even once the other hand closed it (round 2, `h4`).
    MainMenu,
}

/// A press of one hand's menu button under way. Each hand's is its own: VRChat acts on a press of one hand while the other is held (round 2, `h12`).
#[derive(Clone, Copy, Debug)]
struct Press {
    /// When it began, as SteamVR timed it.
    began: Instant,
    found: Found,
    /// It began within [`DOUBLE_TAP`] of the release of a tap on the same hand that opened the Quick Menu, with VRChat's double tap on: short, it is its Main Menu.
    second_tap: bool,
    /// It opened a wheel while held: its release does nothing more.
    used: bool,
    /// It began in the same frame of VRChat's as the other hand's press: VRChat saw only that one (both buttons together, twice in the sandbox).
    unseen: bool,
}

/// A short press began this soon after the release of a short press on the same hand is a double tap: with its setting on, VRChat opens its Main Menu
/// (sandbox, 2026-11-30, at 72 Hz: second presses 115 to 160 ms after the first's release opened it, 157 to 169 ms did not; the app's own edge times, a frame either way).
pub const DOUBLE_TAP: Duration = Duration::from_millis(155);

/// One frame of VRChat's at the emulated headset's 72 Hz, where it was measured: two presses that begin within it are one to VRChat.
pub const FRAME_72: Duration = Duration::from_micros(13_889);

/// From the menu button of each hand to what VRChat should be showing, as VRChat has them: one Quick Menu or Main Menu, or a wheel on either hand or both.
#[derive(Clone, Copy, Debug)]
pub struct MenuButtons {
    /// What shows, with the newest wheel when there are two.
    open: Open,
    /// With a wheel taken as open: the other hand's wheel is open too (VRChat keeps both; ours have a ring for the one in `open`).
    second_wheel: bool,
    down: [bool; 2],
    /// Each hand's press under way.
    presses: [Option<Press>; 2],
    /// VRChat's Main Menu is up (a button of its Quick Menu, a double tap, a binding opened it): a short press of the menu button closes it and opens
    /// nothing, a held one does nothing (seen in the SteamVR sandbox).
    main_menu: bool,
    /// The hand of the last press.
    last: Option<usize>,
    /// When the last press began, as SteamVR timed it.
    began: Option<Instant>,
    /// The last tap that opened the Quick Menu: its hand and its release (for VRChat's double tap).
    last_short: Option<(usize, Instant)>,
    /// How long a press is held to be the wheel's ([`HOLD`] unless Settings says otherwise).
    hold: Duration,
    /// VRChat opens its wheel on a held menu button (its setting "Hold Quick Menu for Action Menu", on unless turned off): off, a press of any length is the
    /// Quick Menu's.
    hold_opens_wheel: bool,
    /// VRChat opens its Main Menu on a double tap of the menu button (its setting, read like the one above; off unless it says on).
    double_tap: bool,
    /// One frame of the headset's (VRChat renders at its rate): presses of both hands within it are one press to VRChat.
    frame: Duration,
    /// The person said what shows with a feedback button: a look at the eye's picture does not overrule that until the next press.
    said_by_person: bool,
    /// Presses let go so far (that VRChat saw): each asks for looks at the eye's picture, also when it changed nothing here.
    releases: u32,
    /// Why `open` is what it is: the rule that last changed it (for the menu mismatch reports, [`crate::mismatch`]).
    why: &'static str,
}

impl Default for MenuButtons {
    fn default() -> Self {
        // Buttons taken as held: one already down when this starts presses nothing.
        Self {
            open: Open::Closed,
            second_wheel: false,
            down: [true; 2],
            presses: [None; 2],
            main_menu: false,
            last: None,
            began: None,
            last_short: None,
            hold: HOLD,
            hold_opens_wheel: true,
            double_tap: false,
            frame: FRAME_72,
            said_by_person: false,
            releases: 0,
            why: "start",
        }
    }
}

impl MenuButtons {
    pub fn open(&self) -> Open {
        self.open
    }

    /// The rule that last changed what is taken as open.
    pub fn why(&self) -> &'static str {
        self.why
    }

    /// Whether VRChat's Main Menu is taken as up.
    pub fn main_menu(&self) -> bool {
        self.main_menu
    }

    /// Whether VRChat has a wheel open on each hand, as taken.
    pub fn wheels(&self) -> [bool; 2] {
        std::array::from_fn(|h| self.wheel_on(h))
    }

    fn wheel_on(&self, hand: usize) -> bool {
        self.open == Open::Wheel(hand) || (self.second_wheel && self.open == Open::Wheel(1 - hand))
    }

    /// Presses let go so far: a change asks for looks at the eye's picture.
    pub fn releases(&self) -> u32 {
        self.releases
    }

    /// A press under way on either hand.
    fn pressing(&self) -> bool {
        self.presses.iter().any(Option::is_some)
    }

    /// [`MenuButtons::reset`], saying why.
    pub fn reset_because(&mut self, why: &'static str) {
        self.reset();
        self.why = why;
    }

    /// Nothing is open: the person said so with the parts' close, or VRChat is not where a menu can be (a world change, the dashboard, it closed), or nothing happened for a long time.
    pub fn reset(&mut self) {
        self.open = Open::Closed;
        self.second_wheel = false;
        self.presses = [None; 2];
        self.main_menu = false;
        self.last_short = None;
        self.why = "reset";
    }

    /// The person pressed "Menu should be off" (batch 1130 L): nothing of ours is to show, at once, and it is not to come back wrongly. What VRChat's log says
    /// of its Main Menu now (`main_menu_up`) is taken anew, so that the next press does what VRChat will do with it (with its Main Menu up, it closes it and opens
    /// nothing); the presses under way, if any, are forgotten (their release opens nothing of ours); and no look at the eye's picture reopens the Quick Menu's
    /// parts before the next press.
    pub fn person_said_off(&mut self, main_menu_up: bool) {
        self.open = Open::Closed;
        self.second_wheel = false;
        self.presses = [None; 2];
        self.main_menu = main_menu_up;
        self.last_short = None;
        self.said_by_person = true;
        self.why = "the person pressed \"Menu should be off\": nothing is taken as open, VRChat's Main Menu as its log says"; // i18n: not shown (a menu mismatch report's line)
    }

    /// The person pressed "Wrong menu showing" (batch 1130 L): what shows is the other of VRChat's two menus on the same hand, the Quick Menu's parts for the
    /// wheel's and the other way round; with VRChat's log saying its Main Menu is up, ours over it go (none of ours goes with its Main Menu). With nothing of ours
    /// up there is nothing to change. Says what is taken as open now.
    pub fn person_said_wrong(&mut self, main_menu_up: bool) -> Open {
        self.presses = [None; 2];
        self.last_short = None;
        self.second_wheel = false;
        self.said_by_person = true;
        (self.open, self.why) = match self.open {
            Open::QuickMenu(_) if main_menu_up => {
                self.main_menu = true;
                (Open::Closed, "the person pressed \"Wrong menu showing\" over the Quick Menu's parts with VRChat's Main Menu up: ours went") // i18n: not shown (a menu mismatch report's line)
            }
            Open::QuickMenu(hand) => (Open::Wheel(hand), "the person pressed \"Wrong menu showing\" over the Quick Menu's parts: the wheel's on that hand"), // i18n: not shown (a menu mismatch report's line)
            Open::Wheel(hand) => (Open::QuickMenu(hand), "the person pressed \"Wrong menu showing\" over the wheel's parts: the Quick Menu's on that hand"), // i18n: not shown (a menu mismatch report's line)
            Open::Closed => (Open::Closed, "the person pressed \"Wrong menu showing\" with nothing of ours taken as open: nothing to change"), // i18n: not shown (a menu mismatch report's line)
        };
        if matches!(self.open, Open::Wheel(_) | Open::QuickMenu(_)) {
            self.main_menu = false;
        }
        self.open
    }

    /// VRChat's Quick Menu was seen to go under a click of one of its buttons: its Main Menu took its place, most likely (`qm_buttons`).
    pub fn main_menu_opened(&mut self) {
        self.reset();
        self.main_menu = true;
        self.why = "the Quick Menu's tabs were gone from the eye's picture after a click VRChat got: its Main Menu, most likely"; // i18n: not shown (a menu mismatch report's line)
    }

    /// VRChat's Quick Menu was not seen at all after these took it as opened, by a look that has seen it at earlier openings this session (round 2): VRChat did
    /// not open it (ours and VRChat's were out of step), so nothing is taken as open.
    pub fn not_opened(&mut self) {
        if matches!(self.open, Open::QuickMenu(_)) && !self.pressing() {
            self.open = Open::Closed;
            self.why = "the Quick Menu was taken as opened, and looks that see it at other openings saw nothing: VRChat had not opened it"; // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// VRChat's Quick Menu was seen up on `hand` while these took it as closed. Not over what the person said with a feedback button, nor over VRChat's Main
    /// Menu as its log has it (its tabs are seen for a moment while a double tap turns the Quick Menu into the Main Menu: sandbox, 2026-11-30).
    pub fn seen_open(&mut self, hand: usize) {
        if self.said_by_person || self.main_menu || self.pressing() {
            return;
        }
        self.open = Open::QuickMenu(hand);
        self.second_wheel = false;
        self.why = "the Quick Menu's tabs were seen in the eye's picture while it was taken as closed"; // i18n: not shown (a menu mismatch report's line)
    }

    /// The hand that last pressed the menu button.
    pub fn last_hand(&self) -> Option<usize> {
        self.last
    }

    /// The avatar walks: VRChat closes its Quick Menu then, and not its wheel, whose hand's stick picks its slices.
    pub fn walking(&mut self) {
        if matches!(self.open, Open::QuickMenu(_)) {
            self.open = Open::Closed;
            self.why = "the left stick walked: VRChat closes its Quick Menu then"; // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// VRChat's camera opened: its wheel goes then (Enzo).
    pub fn camera_opened(&mut self) {
        self.open = Open::Closed;
        self.second_wheel = false;
        self.why = "VRChat said its camera opened: its wheel goes then"; // i18n: not shown (a menu mismatch report's line)
        self.presses = [None; 2];
    }

    /// How long a press is held to be the wheel's, whether a held press opens VRChat's wheel at all, and whether a double tap opens its Main Menu (its own settings).
    pub fn set_rule(&mut self, hold: Duration, hold_opens_wheel: bool, double_tap: bool) {
        (self.hold, self.hold_opens_wheel, self.double_tap) = (hold, hold_opens_wheel, double_tap);
    }

    /// The headset's frame: SteamVR's display frequency (VRChat renders at it).
    pub fn set_frame(&mut self, hz: f32) {
        if hz.is_finite() && (30.0..=240.0).contains(&hz) {
            self.frame = Duration::from_secs_f32(1.0 / hz);
        }
    }

    /// The hold now in force.
    pub fn hold(&self) -> Duration {
        self.hold
    }

    /// VRChat's log said its Main Menu came up (`up`) or went, in the second ending at `until` (its lines carry whole seconds). Up, the Quick Menu is not
    /// what shows: what was taken as open goes, unless a press began within or after that second (that press may be newer than what the log says, and its
    /// own rules stand: the campaign's quick taps opened and closed the Main Menu within one second, and its line, read after them, closed the Quick Menu the
    /// last tap had opened). Gone, nothing of it is left to close: the next short press opens the Quick Menu.
    pub fn main_menu_said(&mut self, up: bool, until: Instant) {
        if !up {
            if std::mem::take(&mut self.main_menu) {
                self.why = "VRChat's log said its Main Menu closed"; // i18n: not shown (a menu mismatch report's line)
            }
            return;
        }
        let second = until.checked_sub(Duration::from_secs(1)).unwrap_or(until);
        if self.began.is_some_and(|began| began > second) || self.pressing() {
            return;
        }
        self.main_menu = true;
        if matches!(self.open, Open::QuickMenu(_)) {
            self.open = Open::Closed;
            self.why = "VRChat's log said its Main Menu came up: the Quick Menu is not what shows"; // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// The headset came off: VRChat's menus are no longer looked at, and whatever comes on again is taken anew from the next press.
    pub fn headset_off(&mut self) {
        if self.open != Open::Closed {
            self.reset();
            self.why = "the headset was taken off"; // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// [`MenuButtons::step_read`] with each button's change taken at this turn: what a turn without SteamVR's times has.
    pub fn step(&mut self, down: [bool; 2], now: Instant) -> Open {
        self.step_read(down.map(|down| ButtonRead { down, since: now }), now)
    }

    /// What VRChat has up for a press beginning on `hand`.
    fn found(&self, hand: usize) -> Found {
        match self.open {
            Open::Wheel(_) if self.wheel_on(hand) => Found::WheelHere,
            Open::Wheel(_) => Found::WheelThere,
            Open::QuickMenu(h) if h == hand => Found::QuickMenuHere,
            Open::QuickMenu(_) => Found::QuickMenuThere,
            Open::Closed if self.main_menu => Found::MainMenu,
            Open::Closed => Found::Nothing,
        }
    }

    /// One turn: each hand's menu button as read, with SteamVR's time of its last change. A press is timed from its own press to its own release, never from
    /// the turns that saw them: a turn late by a frame or a stall moves neither (VRChat times them on its own frames, independent of these). Each hand's
    /// press is its own, as VRChat's are; what it does is VRChat's own rule for what it found up when it began ([`Found`]) and for what is up when it acts:
    /// nothing here makes VRChat do anything.
    pub fn step_read(&mut self, read: [ButtonRead; 2], now: Instant) -> Open {
        // Off in VRChat, a held button never opens its wheel: every press is the Quick Menu's.
        let wheel_at = if self.hold_opens_wheel { self.hold } else { Duration::MAX };
        // The one SteamVR has first, the right on a tie.
        let order = if read[0].since < read[1].since { [0, 1] } else { [1, 0] };
        for hand in order {
            if read[hand].down && !self.down[hand] && self.presses[hand].is_none() {
                let began = read[hand].since.min(now);
                // Both buttons together: VRChat saw the first only (twice in the sandbox, 2 and 6 ms apart, its right hand's both times).
                let unseen = self.presses[1 - hand].is_some_and(|other| !other.unseen && began.saturating_duration_since(other.began) < self.frame);
                let second_tap = self.double_tap && self.last_short.is_some_and(|(h, released)| h == hand && began.saturating_duration_since(released) <= DOUBLE_TAP);
                self.presses[hand] = Some(Press { began, found: self.found(hand), second_tap, used: false, unseen });
                if !unseen {
                    self.last = Some(hand);
                    self.began = Some(began);
                    self.said_by_person = false;
                }
            }
        }
        // VRChat opens its wheel while a button is still held, once nothing but a wheel of the other hand is up: at the hold over nothing, over the other
        // hand's wheel (a second one), or when the other hand's Quick Menu goes while it is held. Not over its own hand's Quick Menu or wheel, nor over its Main
        // Menu, even once that went.
        for hand in [1, 0] {
            let Some(mut press) = self.presses[hand] else { continue };
            let free = !matches!(self.open, Open::QuickMenu(_)) && !self.main_menu && !self.wheel_on(hand);
            if read[hand].down && !press.unseen && !press.used && matches!(press.found, Found::Nothing | Found::WheelThere | Found::QuickMenuThere) && free && now.saturating_duration_since(press.began) >= wheel_at {
                self.wheel(hand);
                press.used = true;
                self.presses[hand] = Some(press);
            }
        }
        for hand in order {
            let Some(press) = self.presses[hand].filter(|_| !read[hand].down) else { continue };
            // Let go when SteamVR says it was, not when this turn saw it.
            let released = read[hand].since.clamp(press.began, now.max(press.began));
            let long = released.saturating_duration_since(press.began) >= wheel_at;
            if !press.unseen {
                self.releases = self.releases.wrapping_add(1);
                if !press.used {
                    self.release(hand, press, long);
                }
                // Only a tap that found nothing up (it opened the Quick Menu) begins a double tap: seven quick taps in the sandbox gave the Quick Menu, its Main
                // Menu, closed, the Quick Menu, its Main Menu, closed, the Quick Menu (campaign case `fast-clicks`, 2026-11-30).
                self.last_short = (!long && !press.second_tap && press.found == Found::Nothing).then_some((hand, released));
            }
            self.presses[hand] = None;
        }
        self.down = read.map(|r| r.down);
        self.open
    }

    /// The wheel on `hand` closes; the other hand's stays if it is open.
    fn close_wheel(&mut self, hand: usize) {
        if self.open == Open::Wheel(hand) {
            self.open = if self.second_wheel { Open::Wheel(1 - hand) } else { Open::Closed };
        }
        self.second_wheel = false;
    }

    /// What VRChat does at the release of a press of `hand` that opened no wheel, held past the hold or not.
    fn release(&mut self, hand: usize, press: Press, long: bool) {
        if press.second_tap && !long {
            (self.open, self.second_wheel, self.main_menu) = (Open::Closed, false, true);
            self.why = "a second short press within the double tap: VRChat's Main Menu"; // i18n: not shown (a menu mismatch report's line)
            return;
        }
        if long {
            // Held past the hold and let go before a turn saw it held that long (a late turn): VRChat opened its wheel while it was held, if it could.
            let free = !matches!(self.open, Open::QuickMenu(_)) && !self.main_menu && !self.wheel_on(hand);
            if free && matches!(press.found, Found::Nothing | Found::WheelThere | Found::QuickMenuThere) {
                self.wheel(hand);
                return;
            }
            match press.found {
                Found::QuickMenuHere if self.open == Open::QuickMenu(hand) => {
                    self.open = Open::Closed;
                    self.why = "held press on the Quick Menu's own hand: VRChat closes it at the release, and opens no wheel"; // i18n: not shown (a menu mismatch report's line)
                }
                Found::WheelHere if self.wheel_on(hand) => {
                    self.close_wheel(hand);
                    self.why = "menu button pressed and let go on that hand's open wheel: closed"; // i18n: not shown (a menu mismatch report's line)
                }
                _ => self.why = "held press with a menu of VRChat's up that opens no wheel: VRChat does nothing", // i18n: not shown (a menu mismatch report's line)
            }
            return;
        }
        // A tap: what VRChat does with what is up now.
        if self.wheel_on(hand) {
            self.close_wheel(hand);
            self.why = "menu button pressed and let go on that hand's open wheel: closed"; // i18n: not shown (a menu mismatch report's line)
        } else if self.wheel_on(1 - hand) {
            (self.open, self.second_wheel) = (Open::QuickMenu(hand), false);
            self.why = "short press on the other hand with a wheel open: VRChat closes the wheel and opens its Quick Menu on this hand"; // i18n: not shown (a menu mismatch report's line)
        } else {
            (self.open, self.why) = match self.open {
                Open::QuickMenu(h) if h == hand => (Open::Closed, "short press on the Quick Menu's own hand: closed"), // i18n: not shown (a menu mismatch report's line)
                Open::QuickMenu(_) => (Open::QuickMenu(hand), "short press on the other hand: the Quick Menu moves to it"), // i18n: not shown (a menu mismatch report's line)
                _ if self.main_menu => {
                    self.main_menu = false;
                    (Open::Closed, "short press with VRChat's Main Menu taken as up: it closed, nothing opened") // i18n: not shown (a menu mismatch report's line)
                }
                _ => (Open::QuickMenu(hand), "short press (under the hold) let go: the Quick Menu on that hand"), // i18n: not shown (a menu mismatch report's line)
            };
        }
    }

    /// A held press of `hand` opens a wheel there: a second one when the other hand's is open.
    fn wheel(&mut self, hand: usize) {
        self.second_wheel = self.wheel_on(1 - hand);
        self.open = Open::Wheel(hand);
        self.main_menu = false;
        self.why = if self.second_wheel { "menu button held past the hold time with the other hand's wheel open: a second wheel, on this hand" } else { "menu button held past the hold time with nothing up: the wheel" }; // i18n: not shown (a menu mismatch report's line)
    }
}

/// VRChat's setting "Hold Quick Menu for Action Menu" for a SteamVR controller type (`VRC_BINDING_STEAMVR_<TOUCH|INDEX>_HOLD_QM`, Enzo's: 1 on both,
/// read 2026-11-29): off, a held menu button does not open VRChat's wheel. `None` where it has no such setting or it cannot be read: VRChat's default, on.
fn vrchat_hold_opens_wheel(controller: &str) -> Option<bool> {
    let name = hold_qm_value(controller)?;
    vrchat_dword(name).map(|v| v != 0)
}

/// VRChat's setting "double tap the menu button for the Main Menu" in SteamVR (`VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2`, Enzo's: 1, read 2026-11-29). `None` where it
/// cannot be read: then a double tap is left to VRChat's log, a second or so late, rather than guessed.
fn vrchat_double_tap_main_menu() -> Option<bool> {
    vrchat_dword("VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2_h2259292525").map(|v| v != 0) // i18n: not shown (a registry value name)
}

/// The registry value that holds it, by SteamVR's controller type.
fn hold_qm_value(controller: &str) -> Option<&'static str> {
    match controller {
        "oculus_touch" => Some("VRC_BINDING_STEAMVR_TOUCH_HOLD_QM_h2199240096"), // i18n: not shown (a registry value name)
        "knuckles" => Some("VRC_BINDING_STEAMVR_INDEX_HOLD_QM_h3878045915"), // i18n: not shown (a registry value name)
        _ => None,
    }
}

#[cfg(windows)]
fn vrchat_dword(name: &str) -> Option<u32> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    if cfg!(test) {
        // Tests never read the person's registry.
        return None;
    }
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the buffer and its size are valid for the call, and the type asked for is that size.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\VRChat\\VRChat"), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size)) };
    status.is_ok().then_some(value)
}

#[cfg(target_os = "linux")]
fn vrchat_dword(name: &str) -> Option<u32> {
    if cfg!(test) {
        return None;
    }
    orbiters_core::proton::vrchat()?.prefix.vrchat_registry().u32(name)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn vrchat_dword(_name: &str) -> Option<u32> {
    None
}

/// What the VR menus last noted for the menu mismatch reports.
#[derive(Debug, Default)]
struct Noted {
    down: Option<[bool; 2]>,
    triggers: Option<[bool; 2]>,
    stick: Option<i32>,
    camera: Option<Option<bool>>,
    open: Option<(Open, &'static str)>,
}

/// A pose on a hand, as saved: three rows of a matrix.
pub type Saved = [f32; 12];

fn to_saved(m: &Matrix34) -> Saved {
    std::array::from_fn(|i| m.m[i / 4][i % 4])
}

fn from_saved(saved: &Saved) -> Matrix34 {
    let mut m = Matrix34::IDENTITY;
    for (i, v) in saved.iter().enumerate() {
        m.m[i / 4][i % 4] = *v;
    }
    m
}

/// A pose on one hand as it lies on the other: the two hands mirror each other across the controller's own middle.
fn mirrored(on_hand: &Matrix34) -> Matrix34 {
    let flip = |v: [f32; 3]| [-v[0], v[1], v[2]];
    let (y, z) = (flip(space::axis(on_hand, 1)), flip(space::axis(on_hand, 2)));
    space::from_axes(space::cross(y, z), y, z, flip(space::position(on_hand)))
}

/// The wheel on the right hand and the Quick Menu on each, as Enzo laid the parts on VRChat's own in his headset on 2026-11-07. The wheel lies flat on the controller's top, its first slice
/// toward where it points, and the left hand's is its mirror image. Measured to the plane's middle, so the right hand's Quick Menu is taken back by the 886 units (0.797 m) he had moved it so that
/// the wing lies on its left, which [`quick_menu_places`] does: it then comes within 1 cm of the left hand's mirror image.
const WHEEL_RIGHT: Saved = [1.000_019, -0.001_379, -0.004_553, 0.000_158, 0.004_526, -0.011_102, 0.999_986, -0.017_823, -0.001_471, -0.999_988, -0.011_089, -0.062_023];
const QM_LEFT: Saved = [0.971_491, -0.236_440, -0.017_445, 0.158_526, -0.023_072, -0.167_546, 0.985_601, -0.027_001, -0.235_958, -0.957_100, -0.168_225, -0.126_699];
const QM_RIGHT: Saved = [0.969_537, 0.244_993, 0.003_284, -0.157_4, 0.034_260, -0.148_824, 0.988_287, -0.034_1, 0.242_606, -0.958_053, -0.152_679, -0.128_4];

/// Where VRChat's menus are on the hand, and how large: VRChat says nowhere, and only a headset can show it. `orbit-vr-tune.json` in the app's data folder can change any of it, read live. With
/// `align` on in it, the hand not holding the menu grabs the parts by its grip and lays them on VRChat's menu: letting go saves that, for that hand and, mirrored, for the other until it has its
/// own. Holding the other grip too, the distance between the hands scales them. It is how the values below were measured, and how to measure them again if VRChat moves its menus.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tune {
    /// The parts can be grabbed and laid on VRChat's menu.
    pub align: bool,
    /// As laid there, on the left hand and on the right.
    pub wheel_on: [Option<Saved>; 2],
    pub qm_on: [Option<Saved>; 2],
    /// The estimates, until then. How far the plane leans back from the top of the controller toward the wrist, in degrees: 0 lies flat on it, 90 stands across it.
    pub wheel_tilt: f32,
    /// How far from the grip, along where the controller points and along its top, in metres.
    pub wheel_ahead: f32,
    pub wheel_up: f32,
    pub wheel_radius: f32,
    pub qm_tilt: f32,
    pub qm_ahead: f32,
    pub qm_up: f32,
    /// What one of the Quick Menu's units is, in metres (its main panel is 376 wide).
    pub qm_unit: f32,
    /// VRChat's camera panel: how wide it is in metres, which only moves how far away the tiles seem.
    pub camera_panel_m: f32,
    /// How old what is read of the eye, and of VRChat's window, is by the time it is read, in milliseconds. Tiles that swim as the head turns and settle when it stops: this is too little or too much.
    pub camera_eye_age_ms: f32,
    pub camera_window_age_ms: f32,
    /// Reads VRChat's window and not what the compositor has of the eye.
    pub camera_use_window: bool,
    /// How much of the eye's width VRChat's window shows, and how far its middle lies from the eye's, right and down, of the eye's width. Only for reading the window.
    pub camera_window_share: f32,
    pub camera_window_moved: [f32; 2],
    /// Keeps a frame a second in the logs' folder (`camera-frames`), for measuring.
    pub camera_keep_frames: bool,
}

impl Default for Tune {
    fn default() -> Self {
        Self { align: false, wheel_on: [None, Some(WHEEL_RIGHT)], qm_on: [Some(QM_LEFT), Some(QM_RIGHT)], wheel_tilt: 0.0, wheel_ahead: 0.062, wheel_up: -0.018, wheel_radius: 0.101_8, qm_tilt: 10.0, qm_ahead: 0.127, qm_up: -0.03, qm_unit: 0.0009 , camera_panel_m: camera_track::PANEL_M, camera_eye_age_ms: 15.0, camera_window_age_ms: 45.0, camera_use_window: false, camera_window_share: WINDOW_SHARE, camera_window_moved: WINDOW_MOVED, camera_keep_frames: false}
    }
}

impl Tune {
    fn file() -> std::path::PathBuf {
        orbiters_core::paths::local_data_root().join("orbit-vr-tune.json")
    }

    fn read() -> Option<Self> {
        match serde_json::from_str(&std::fs::read_to_string(Self::file()).ok()?) {
            Ok(tune) => Some(tune),
            Err(e) => {
                log_warn!("{}: {e}", Self::file().display(), e = e);
                None
            }
        }
    }

    fn write(&self) {
        let written = serde_json::to_string_pretty(self).map_err(|e| e.to_string()).and_then(|text| std::fs::write(Self::file(), text).map_err(|e| e.to_string()));
        if let Err(e) = written {
            log_warn!("{}: {e}", Self::file().display(), e = e);
        }
    }

    /// The wheel's plane on this hand, from its grip.
    pub fn wheel(&self, hand: usize) -> Matrix34 {
        on_this_hand(&self.wheel_on, hand).unwrap_or_else(|| on_hand(self.wheel_tilt, self.wheel_ahead, self.wheel_up))
    }

    /// The Quick Menu's plane on this hand, from its grip.
    pub fn quick_menu(&self, hand: usize) -> Matrix34 {
        on_this_hand(&self.qm_on, hand).unwrap_or_else(|| on_hand(self.qm_tilt, self.qm_ahead, self.qm_up))
    }
}

/// What was laid on this hand, else on the other, mirrored.
fn on_this_hand(saved: &[Option<Saved>; 2], hand: usize) -> Option<Matrix34> {
    saved[hand].as_ref().map(from_saved).or_else(|| saved[1 - hand].as_ref().map(|other| mirrored(&from_saved(other))))
}

/// A plane on a controller's own axes, leaning `tilt` degrees from its top toward its wrist, `ahead` along where it points and `up` along its top. Its +Z faces who holds it.
fn on_hand(tilt: f32, ahead: f32, up: f32) -> Matrix34 {
    let (sin, cos) = tilt.to_radians().sin_cos();
    space::from_axes([1.0, 0.0, 0.0], [0.0, sin, -cos], [0.0, cos, sin], [0.0, up, -ahead])
}

/// How far a wing's tile stands off VRChat's panels, in menu units, at least a tile's gap; and off a sheet up beside it, which is nearer the eyes and would seem to run into it.
const WING_OFF_ITS_PANEL: f32 = 12.0;
const WING_OFF_A_SHEET: f32 = 22.0 + (VR_SHEET_SCALE - 1.0) * 352.0;
/// How much larger a sheet is in a headset than on a screen, about its foot's middle (its foot stays over VRChat's tab row). Enzo, 2026-11-11: at 1.25 (and 1.16 before
/// it, both from judges' renders) the pages were "in the face", larger than VRChat's own Quick Menu; they are its size again, as until Nov 10, and their words are made to
/// read at that size rather than the surfaces larger.
pub const VR_SHEET_SCALE: f32 = 1.0;
/// The wing's tiles against a screen's, about its inner edge's middle: at VRChat's own scale, a tile about 1.1 times a Launch Pad button and its name at most 1.3
/// times VRChat's labels (round 19's judges, with Fable's figures: a quarter larger, the wing read as 1.5 times VRChat's buttons and louder than the menu it stands
/// beside; round 18's had asked for readable names, not for larger tiles). Settled here: it is not to swing again.
pub const VR_WING_SCALE: f32 = 1.08;
/// How far up the wing lies in a headset against a screen, in the menu's units: turned towards the eyes it is nearer them than the menu, and its top and its foot
/// then lie on VRChat's main panel's (round 19's judges).
const VR_WING_RAISED: f32 = 30.0;
/// What is read over the wheel's ring, its one head, against a screen's.
const VR_WHEEL_HEAD_SCALE: f32 = 1.25;
/// Where that head's caption ends and its Hide begins, in the wheel's units.
const WHEEL_HEAD_SPLIT: f32 = 106.0;
/// How far each side of the ring's axis that head reaches: wide enough for what a pointed cell says, whole.
const WHEEL_HEAD_HALF: f32 = 190.0;

/// `placed` scaled about `anchor`, what is drawn on it as large with it.
fn scaled(mut placed: Placed, anchor: egui::Pos2, by: f32) -> Placed {
    let at = |p: egui::Pos2| anchor + (p - anchor) * by;
    placed.rect = egui::Rect::from_min_max(at(placed.rect.min), at(placed.rect.max));
    placed.unit *= by;
    placed
}

/// A part of the wheel where a headset has it: what is read over the ring, its caption and Hide ring, a quarter larger than on a screen about the ring's top (their
/// words read at about 11 px in a headset's picture, the round 19 pre-check); the ring's cells as they are.
pub fn wheel_place(zone: Zone) -> Placed {
    let mut placed = zones::in_units(zone);
    // One head over the ring (round 19's judges: two stacked pills rode on the hand): the caption, and Hide at its right end, side by side with nothing between.
    let head = zones::in_units(Zone::WheelCaption).rect;
    let head = egui::Rect::from_min_max(egui::pos2(-WHEEL_HEAD_HALF, head.min.y), egui::pos2(WHEEL_HEAD_HALF, head.max.y));
    match zone {
        Zone::WheelCaption => placed.rect = egui::Rect::from_min_max(head.min, egui::pos2(WHEEL_HEAD_SPLIT, head.max.y)),
        Zone::WheelHide => placed.rect = egui::Rect::from_min_max(egui::pos2(WHEEL_HEAD_SPLIT, head.min.y), head.max),
        _ => return placed,
    }
    scaled(placed, egui::pos2(0.0, -196.0), VR_WHEEL_HEAD_SCALE)
}

/// A sheet's page or head (`Zone::Takeover`, `Zone::SheetBack`) where a headset has it.
pub fn sheet_place(zone: Zone) -> Placed {
    sheet_place_at(zone, 1.0)
}

/// The same at the page's size chosen in Settings ([`orbiters_core::settings::OrbitSettings::page_size`]): about its foot's middle, so that
/// it grows up and to the sides and never further over VRChat's tab row; its head goes with it.
pub fn sheet_place_at(zone: Zone, page: f32) -> Placed {
    scaled(zones::in_units(zone), egui::pos2(0.0, 200.0), VR_SHEET_SCALE * page)
}
/// How far a sheet lies over where it does on a screen: nearer the eyes, its foot would seem to reach VRChat's tab row.
const SHEET_OVER_THE_TABS: f32 = 9.0;

/// Where a part lies in a headset, from where it does on a screen. OWNER DECISION, DO NOT REMOVE: with a page up the Quick Menu's side tiles stay and are moved off it
/// here, never hidden (Enzo asked repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions"; test `side_tiles_stay_beside_a_page`).
pub fn clear_of_sheet(placed: Placed, sheet_up: bool) -> Placed {
    clear_of_sheet_at(placed, sheet_up, 1.0)
}

/// [`clear_of_sheet`] with the page at its size chosen: a larger page pushes the side tiles out as far as it grows, so they stay beside it.
pub fn clear_of_sheet_at(mut placed: Placed, sheet_up: bool, page: f32) -> Placed {
    if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare) {
        let side = if placed.rect.center().x < 0.0 { -1.0 } else { 1.0 };
        let grown = if sheet_up { (page - 1.0).max(0.0) * 352.0 * VR_SHEET_SCALE } else { 0.0 };
        placed.rect = placed.rect.translate(egui::vec2(side * (if sheet_up { WING_OFF_A_SHEET } else { WING_OFF_ITS_PANEL } + grown), 0.0));
    } else if matches!(placed.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner) {
        placed.rect = placed.rect.translate(egui::vec2(0.0, -SHEET_OVER_THE_TABS));
    }
    placed
}

/// The grip that would hold a plane lying `on_hand` as it is, for the pictures of a hand held where a person looks at its menu.
pub fn grip_holding(frame: &Matrix34, on_hand: &Matrix34) -> Matrix34 {
    space::compose(frame, &space::inverse(on_hand))
}

/// One grip's hold on the parts while they are laid on VRChat's menu.
#[derive(Clone, Copy, Debug)]
struct Aligning {
    /// The plane as held by the grabbing hand.
    held: Matrix34,
    /// With the other grip too: how far apart the hands were, and the size then.
    scaling: Option<(f32, f32)>,
}

/// A tile on its spring: where it is and how fast it goes, and how it is turned. Enzo: "a bit of a spring effect as it moves".
#[derive(Clone, Copy, Debug)]
pub struct Jelly {
    at: V3,
    speed: V3,
    axes: [V3; 3],
}

/// How far a tile can trail, in metres: a hand flung about does not leave the menu behind.
const JELLY_REACH_M: f32 = 0.05;

impl Jelly {
    pub fn at(target: &Matrix34) -> Self {
        Self { at: space::position(target), speed: [0.0; 3], axes: [space::axis(target, 0), space::axis(target, 1), space::axis(target, 2)] }
    }

    /// `dt` further toward `target`, `soft` from 0 (near the hand, firm) to 1 (far out on it, looser), `own` from -1 to 1 being this tile's own character: no two alike, so that they seem
    /// independent (Enzo). Where it is now.
    pub fn step(&mut self, target: &Matrix34, soft: f32, own: f32, dt: f32) -> Matrix34 {
        // A little bounce, as the Quick Menu's own parts have when they appear: past the mark once, and settled in a fraction of a second.
        let stiff = (520.0 - 240.0 * soft.clamp(0.0, 1.0)) * (1.0 + 0.4 * own);
        let damp = 2.0 * (0.5 - 0.1 * own) * stiff.sqrt();
        let goal = space::position(target);
        let mut left = dt.min(0.05);
        while left > 0.0 {
            let h = left.min(0.004);
            let off = space::sub(goal, self.at);
            self.speed = space::add(self.speed, space::scale(space::sub(space::scale(off, stiff), space::scale(self.speed, damp)), h));
            self.at = space::add(self.at, space::scale(self.speed, h));
            left -= h;
        }
        let off = space::sub(self.at, goal);
        let far = space::length(off);
        if far > JELLY_REACH_M {
            self.at = space::add(goal, space::scale(off, JELLY_REACH_M / far));
        }
        // It turns toward the hand's turn the same way, without the bounce.
        let turn = 1.0 - (-(30.0 - 12.0 * soft) * dt).exp();
        for (i, axis) in self.axes.iter_mut().enumerate() {
            *axis = space::add(*axis, space::scale(space::sub(space::axis(target, i), *axis), turn));
        }
        let frame = space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at);
        space::orthonormal(&frame).unwrap_or(*target)
    }
}

/// A tile's character now, from -1 to 1. It keeps changing, slowly, each tile on its own course, so that its springiness is never something to recognise (Enzo).
fn character(zone: Zone, seconds: f32) -> f32 {
    let order = Zone::WHEEL.iter().position(|z| *z == zone).or_else(|| Zone::QUICK_MENU.iter().position(|z| *z == zone)).unwrap_or(0) as f32;
    let slow = (seconds * (0.23 + 0.09 * (order * 1.7).sin().abs()) + order * 2.4).sin();
    let quick = (seconds * (0.71 + 0.23 * (order * 0.9).cos().abs()) + order * 4.1).sin();
    slow * 0.65 + quick * 0.35
}

/// How a rigid part follows the hand: smoothly, as VRChat's menu seems to. A delay did not match it (Enzo: 1.5 frames was still ahead, and it jerked), as a delay has every jitter of the hand in it.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    at: V3,
    axes: [V3; 3],
}

impl Smooth {
    pub fn at(pose: &Matrix34) -> Self {
        Self { at: space::position(pose), axes: [space::axis(pose, 0), space::axis(pose, 1), space::axis(pose, 2)] }
    }

    /// `dt` further toward `pose`, with this time constant in seconds. Where it is now.
    pub fn step(&mut self, pose: &Matrix34, constant: f32, dt: f32) -> Matrix34 {
        let k = if constant <= 0.0 { 1.0 } else { 1.0 - (-dt / constant).exp() };
        self.at = space::add(self.at, space::scale(space::sub(space::position(pose), self.at), k));
        for (i, axis) in self.axes.iter_mut().enumerate() {
            *axis = space::add(*axis, space::scale(space::sub(space::axis(pose, i), *axis), k));
        }
        space::orthonormal(&space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at)).unwrap_or(*pose)
    }
}

/// How a part is told where it is.
#[derive(Clone, Copy)]
enum Placing {
    /// In the room, where the quad says.
    Room,
    /// In the room, somewhere else than the quad: smoothed, or on its spring.
    At(Matrix34),
}

/// The Quick Menu's parts as a row under its tabs, its words under that: wherever the hand, it is on neither side.
pub fn strip_places() -> Vec<Placed> {
    let mut words = zones::in_units(Zone::QmCaption);
    words.rect = egui::Rect::from_min_max(egui::pos2(-262.0, 326.0), egui::pos2(262.0, 364.0));
    vec![zones::in_units(Zone::QmStrip), words]
}

/// How much further out than on a screen the wing lies in a headset, in the menu's units: a clear gap from My Profile, which reaches past the main panel.
// VRChat's own gap between its panels, with what the tiles stand off them (round 19's judges: it was four times that).
const VR_WING_CLEAR: f32 = -10.0;
/// Where the wing turns, in the menu's units from its middle (just inside its inner edge), and by how much, in radians: about as much as VRChat's side panels.
const WING_HINGE: f32 = 400.0;
const WING_YAW: f32 = 0.3;

/// The Quick Menu's parts on this hand. The wing lies on the side of the menu away from the hand that holds it: on the right hand it is on the left (as Enzo laid it there). The sheet is not one of
/// these: it stays on the menu.
pub fn quick_menu_places(hand: usize) -> Vec<Placed> {
    Zone::around(Around::QuickMenu)
        .iter()
        .map(|zone| {
            let mut placed = zones::in_units(*zone);
            // In a headset VRChat's My Profile reaches past the menu's main panel, and the tiles move on their springs: a clear gap from it (a judge saw them overlap).
            placed.rect = placed.rect.translate(egui::vec2(VR_WING_CLEAR, 0.0));
            // Its caption over the name pill, which holds Hide tiles here.
            if *zone == Zone::QmCaption {
                placed.rect = placed.rect.translate(egui::vec2(0.0, -zones::QM_CAPTION_OVER_THE_NAME));
                // And a row for the beta's chip at its foot, over the pill: the words keep the room they had.
                placed.rect.min.y -= super::panels::BETA_ROW;
            }
            if hand == 1 {
                let rect = placed.rect;
                // The wing as a whole, its tiles in the same order; the caption over it.
                placed.rect = if *zone == Zone::QmCaption {
                    egui::Rect::from_min_max(egui::pos2(-rect.right(), rect.top()), egui::pos2(-rect.left(), rect.bottom()))
                } else {
                    rect.translate(egui::vec2(-(362.0 + 524.0 + VR_WING_CLEAR * 2.0), 0.0))
                };
            }
            // Larger than on a screen, away from the menu: about the middle of the edge it has towards it.
            let inner = if hand == 1 { -(362.0 + VR_WING_CLEAR) } else { 362.0 + VR_WING_CLEAR };
            let mut placed = scaled(placed, egui::pos2(inner, 27.0), VR_WING_SCALE);
            placed.rect = placed.rect.translate(egui::vec2(0.0, -VR_WING_RAISED));
            placed
        })
        .collect()
}

/// The sheet opened from the wheel: it stays where it opened, before the eyes, with no menu of VRChat's under it to ride with. At 0.0015 a unit its page was 1.06 m wide at
/// 0.75 m (70 degrees, 82 with the 1.25 of Nov 10): 0.001 makes it 0.70 m, about 50 degrees, the width the Quick Menu's own page takes held at a forearm's length.
pub const SHEET_DISTANCE_M: f32 = 0.75;
pub const SHEET_BELOW_M: f32 = 0.1;
pub const SHEET_UNIT_M: f32 = 0.001;
/// Panels hang this little in front of the plane of what they are around; a sheet (its head and its page, one picture) further, clear of VRChat's own menu.
const NEAR_M: f32 = 0.004;
const TAKEOVER_NEAR_M: f32 = 0.02;

/// How far in front of its plane a part hangs. The sheet's page and its back with its head lie in one plane, as one picture ([`compose_sheet`]): Enzo saw the page float over
/// its frame, 4 mm apart (IMG6). With a sheet up the rest is in that plane too: nearer than it, it would seem to run into it.
fn near(zone: Zone, sheet_up: bool) -> f32 {
    match zone {
        Zone::Takeover | Zone::SheetBack => TAKEOVER_NEAR_M,
        _ if sheet_up => TAKEOVER_NEAR_M,
        _ => NEAR_M,
    }
}
/// Overlays' order: over N4N0's menu, under the lasers.
const SORT_ORDER: u32 = 15;

/// VRChat's camera panel as last laid here (its middle, +Z facing the eyes, standing space), its size in metres, and when: the Translate
/// control by VRChat's camera reads what its viewfinder shows and lays the translations on it (`overlay::translate`, batch 1130 M round 10).
pub static CAMERA_PANEL: std::sync::Mutex<Option<CameraPanel>> = std::sync::Mutex::new(None);

#[derive(Clone, Copy)]
pub struct CameraPanel {
    pub at: Instant,
    pub frame: Matrix34,
    pub size: [f32; 2],
    pub mount: Option<CameraMount>,
}

/// The controller frame used to submit every overlay on the camera.
#[derive(Clone, Copy)]
pub struct CameraMount {
    device: u32,
    inverse: Matrix34,
}

#[derive(Default)]
struct SceneHand {
    // First sight of an ID does not date it. Observe a new render on this grip
    // before using it, and expire repeated frames even while the device is valid.
    last: Option<(u32, u32, Instant)>,
    advanced: bool,
}

type DeviceRide = (usize, u32, Matrix34);

struct CameraSubmission {
    frame: Option<Matrix34>,
    ride: Option<DeviceRide>,
    render_hand: Option<(u32, Matrix34)>,
    source: &'static str,
}

impl SceneHand {
    #[allow(clippy::too_many_arguments)]
    fn submit(&mut self, now: Instant, frame: Option<Matrix34>, ride: Option<DeviceRide>, edge: bool,
              calibrated: bool, reach: f32, render: impl FnOnce(u32) -> Option<(u32, Matrix34)>) -> CameraSubmission {
        let mut out = CameraSubmission { frame, ride, render_hand: None, source: "room" };
        if let (Some(panel), Some((_, device, live))) = (frame, ride) {
            if !edge && !calibrated {
                out.render_hand = render(device);
                out.source = match self.panel(now, device, live, panel, reach, out.render_hand) {
                    Ok((shown, bounded)) => {
                        out.frame = Some(shown);
                        out.ride = None;
                        if bounded { "scene render hand, travel limited" } else { "scene render hand" } // i18n: not shown (flight recorder)
                    }
                    Err(why) => why,
                };
                return out;
            }
            out.source = if edge { "grip edge" } else { "calibrated device" }; // i18n: not shown (flight recorder)
        }
        *self = Self::default();
        out
    }

    fn panel(&mut self, now: Instant, device: u32, live: Matrix34, panel: Matrix34, reach: f32,
             scene: Option<(u32, Matrix34)>) -> Result<(Matrix34, bool), &'static str> {
        let Some((id, hand)) = scene else {
            *self = Self::default();
            return Err("scene hand unavailable"); // i18n: not shown (flight recorder)
        };
        match self.last {
            Some((d, old_id, seen)) if d == device && now.saturating_duration_since(seen) <= super::camera_lag::GAP => {
                if id != old_id {
                    self.advanced = id.wrapping_sub(old_id) < (1 << 31);
                    self.last = Some((device, id, now));
                }
            }
            _ => {
                self.advanced = false;
                self.last = Some((device, id, now));
            }
        }
        if !self.advanced {
            return Err("waiting for a new scene hand"); // i18n: not shown (flight recorder)
        }
        let grip = space::compose(&space::inverse(&live), &panel);
        let shown = space::compose(&hand, &grip);
        super::camera_lag::scene_plane(panel, shown, reach).ok_or("invalid scene hand") // i18n: not shown (flight recorder)
    }
}

impl CameraMount {
    pub(crate) fn new(device: u32, hand: Matrix34) -> Self {
        Self { device, inverse: space::inverse(&hand) }
    }

    pub fn placement(mount: Option<Self>, room: Matrix34) -> (Matrix34, Option<u32>) {
        match mount {
            Some(m) => (space::compose(&m.inverse, &room), Some(m.device)),
            None => (room, None),
        }
    }
}

/// The size of VRChat's camera's picture on its panel of `unit` metres per panel unit: 410 units wide (its viewfinder's border,
/// [`camera_track::PANEL_SIZE`]), 16:9 like its picture (the 220 units tall of the glyph grid squeezed the translations by 4 %).
pub(crate) fn camera_picture_size(unit: f32) -> [f32; 2] {
    let width = unit * camera_track::PANEL_SIZE[0];
    [width, width * 9.0 / 16.0]
}

/// Where the camera's plane shows in the room while it rides `hand` turned back by `back` (VRChat draws its panel the lag behind the
/// controller, `camera_lag::Lag::back`): C × plane with C = hand × back × hand⁻¹. One placement for every part of the camera (Astra,
/// round 4: the buttons were drawn turned back while the laser's targets, the X exclusion and the translations used the plane as laid,
/// up to 35 mm apart): the plane `camera_reckon_turn` returns is this one, and a part rides the controller as hand⁻¹ × part.
pub(crate) fn camera_shown(frame: &Matrix34, hand: &Matrix34, back: &Matrix34) -> Matrix34 {
    use super::camera_reckon::{then, undone};
    then(hand, &then(back, &then(&undone(hand), frame)))
}

/// Evaluate the live plane and its device from this poll's holder. SceneHand
/// chooses the submission space after this step, using the same grip.
pub(super) fn camera_ride(
    lag: &mut super::camera_lag::Lag,
    at: Instant,
    frame: Option<Matrix34>,
    holder: Option<usize>,
    devices: [Option<(u32, Matrix34)>; 2],
    room_fixed: bool,
    reach: f32,
) -> (Option<Matrix34>, Option<(usize, u32, Matrix34)>) {
    let ride = holder.filter(|_| !room_fixed).and_then(|h| devices[h].map(|(d, pose)| (h, d, pose)));
    match (frame, ride) {
        (Some(raw), Some((h, device, pose))) => {
            let back = lag.panel_back(h, at, pose, raw, reach);
            (Some(camera_shown(&raw, &pose, &back)), Some((h, device, pose)))
        }
        (room, _) => {
            lag.let_go();
            (room, None)
        }
    }
}

/// Where the camera's tools were laid this frame, for its translations ([`CAMERA_PANEL`]): from either placement (the reckoning, the
/// default, or the eye pictures').
fn publish_camera_panel(frame: &Matrix34, unit: f32, mount: Option<CameraMount>) {
    *orbiters_core::locks::Locked::locked(&CAMERA_PANEL) = Some(CameraPanel { at: Instant::now(), frame: *frame, size: camera_picture_size(unit), mount });
}

/// A plane the panels sit on, its +Z facing the eyes, and what one unit is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub frame: Matrix34,
    pub unit: f32,
}

impl Plane {
    /// Camera tools share the detected panel plane. No shell depth offset or radial spring
    /// may move their hull back over the panel at a grazing angle.
    pub fn camera_quad(&self, placed: &Placed) -> Quad { self.quad(placed,0.0,0.0) }

    /// SteamVR culls the back of an overlay, whereas VRChat's camera remains
    /// visible from either side. Reverse the tile's face about its own centre;
    /// its measured position, footprint and camera plane do not change.
    pub fn camera_quad_facing(&self, placed: &Placed, head: &Matrix34) -> Quad {
        let mut quad = self.camera_quad(placed);
        let toward = std::array::from_fn(|i| head.m[i][3] - quad.transform.m[i][3]);
        if space::dot(space::axis(&quad.transform, 2), toward) < 0.0 {
            for row in &mut quad.transform.m {
                row[0] = -row[0];
                row[2] = -row[2];
            }
        }
        quad
    }

    /// Where a panel's quad is, at `back` units toward the plane's centre (its spring).
    pub fn quad(&self, placed: &Placed, back: f32, near: f32) -> Quad {
        let c = placed.rect.center();
        let way = placed.zone.ring().map_or_else(
            || {
                let length = (c.x * c.x + c.y * c.y).sqrt().max(1.0);
                egui::vec2(c.x / length, c.y / length)
            },
            |ring| zones::polar(1.0, ring.middle()),
        );
        let (x, y) = (c.x - way.x * back, c.y - way.y * back);
        // The wing turns towards who looks about its inner edge, as VRChat's own side panels do (round 10's judges: flat beside an angled My Profile, it read as
        // pasted in front rather than a neighbour).
        if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare) {
            let side = if x < 0.0 { -1.0 } else { 1.0 };
            let hinge = side * WING_HINGE;
            let out = x - hinge;
            let (sin, cos) = WING_YAW.sin_cos();
            let at = space::offset(&self.frame, [(hinge + out * cos) * self.unit, -y * self.unit, near + out.abs() * sin * self.unit]);
            let (s, c) = (-side * WING_YAW).sin_cos();
            let turn = Matrix34 { m: [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]] };
            return Quad { transform: space::compose(&at, &turn), width: placed.rect.width() * self.unit, height: placed.rect.height() * self.unit };
        }
        Quad { transform: space::offset(&self.frame, [x * self.unit, -y * self.unit, near]), width: placed.rect.width() * self.unit, height: placed.rect.height() * self.unit }
    }
}

/// The plane of the page a code opened, over VRChat's camera: hinged on the camera's top edge and stood up as far as it can be towards upright, so that it reads as
/// a page however the camera is held, and lies over the camera and never in front of it (Enzo, F17). Upright already, the camera's own plane. Its units go from that
/// edge: a zone's place there is from the camera's middle, moved by [`zones::CAMERA_HALF`] (`on_camera_top`).
pub fn camera_top_plane(camera: &Plane) -> Plane {
    let (y, z) = (space::axis(&camera.frame, 1), space::axis(&camera.frame, 2));
    let up = [0.0, 1.0, 0.0];
    // A camera upside down keeps its own plane: a page flipped over it would read upside down.
    let turn = space::dot(z, up).atan2(space::dot(y, up)).clamp(-CAMERA_PAGE_STANDS, CAMERA_PAGE_STANDS);
    let (s, c) = turn.sin_cos();
    let edge = space::offset(&camera.frame, [0.0, zones::CAMERA_HALF[1] * camera.unit, 0.0]);
    let hinge = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]] };
    Plane { frame: space::compose(&edge, &hinge), unit: camera.unit }
}

/// How far the page over the camera turns up from the camera's plane: about upright from a camera lying flat, short of folding over one held upside down.
const CAMERA_PAGE_STANDS: f32 = 1.4;

/// The camera's column, and what it says under the camera, moved out by what the fit is unsure of beyond the 10 units its gap already allowed for it
/// (camera-core's clearance is measured from that older gap). The scanning corners and the page stay on the camera.
pub fn camera_column_out(places: &mut [Placed], clearance: f32, right: bool) {
    // On the right, VRChat's arrow beyond its row of buttons reaches past its picture (Request 18): the column stands clear of it too.
    let arrow = if right { (zones::VRCHAT_CAMERA_ROW[1] - zones::CAMERA_HALF[0] - zones::CAMERA_GAP + 8.0).max(0.0) } else { 0.0 };
    let out = ((clearance + 10.0 - zones::CAMERA_GAP).max(0.0) + arrow) * if right { 1.0 } else { -1.0 };
    for placed in places.iter_mut().filter(|p| matches!(p.zone, Zone::CameraTimer | Zone::CameraPeople | Zone::CameraWorld | Zone::CameraRecord | Zone::CameraQr | Zone::CameraTranslate | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare)) {
        placed.rect = placed.rect.translate(egui::vec2(out, 0.0));
    }
}

/// A sphere around the picture centre containing the camera controls on either
/// side, including the share caption, the extended page and the label lift.
pub(super) fn camera_tool_radius(unit: f32, clearance: f32) -> f32 {
    static REACH: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| {
        let mut reach = 0.0f32;
        for right in [false, true] {
            let mut places: Vec<_> = Zone::CAMERA.iter().map(|z| zones::in_units(*z)).collect();
            if right {
                for p in &mut places {
                    *p = p.mirrored();
                }
            }
            camera_column_out(&mut places, 0.0, right);
            zones::caption_under_share(&mut places, zones::CAMERA_SHARE[1] - zones::CAMERA_SHARE[0]);
            for p in places {
                let r = p.rect;
                reach = reach.max(r.min.x.abs().max(r.max.x.abs()).hypot(r.min.y.abs().max(r.max.y.abs())));
            }
        }
        reach
    });
    ((*REACH + clearance.max(0.0)) * unit).hypot(super::super::translate::CAMERA_LIFT_M)
}

/// A zone over the camera's top edge, in that edge's units ([`camera_top_plane`]).
pub fn on_camera_top(mut placed: Placed) -> Placed {
    placed.rect = placed.rect.translate(egui::vec2(0.0, zones::CAMERA_HALF[1]));
    placed
}

/// The wheel on the hand that opened it, turning with it as VRChat's does.
pub fn wheel_plane(grip: &Matrix34, hand: usize, tune: &Tune, size: f32) -> Plane {
    Plane { frame: space::compose(grip, &tune.wheel(hand)), unit: tune.wheel_radius * size / 100.0 }
}

/// The Quick Menu on the hand that opened it, the same way.
pub fn quick_menu_plane(grip: &Matrix34, hand: usize, tune: &Tune, size: f32) -> Plane {
    Plane { frame: space::compose(grip, &tune.quick_menu(hand)), unit: tune.qm_unit * size }
}

/// A sheet with no menu of VRChat's under it: before the eyes, where it opened.
pub fn sheet_plane(head: &Matrix34, size: f32) -> Plane {
    Plane { frame: space::before_eyes(head, SHEET_DISTANCE_M, SHEET_BELOW_M), unit: SHEET_UNIT_M * size }
}

/// One hand's laser on the panels: which, where in its units and its hit. The nearest wins, the wheel's bite is not on them.
/// A part as a pointer finds it.
fn seen_at(quad: Quad, place: &Placing, shown: bool) -> Quad {
    let transform = match place {
        Placing::Room => quad.transform,
        Placing::At(at) => *at,
    };
    if shown {
        Quad { transform, ..quad }
    } else {
        Quad { transform, width: 0.0, height: 0.0 }
    }
}

/// Hits nearer than this to each other are on one plane.
const SAME_PLANE_M: f32 = 0.0005;

fn laser_on(quads: &[(Quad, Placed)], origin: V3, direction: V3) -> Option<(usize, [f32; 2], space::Hit)> {
    let mut best: Option<(usize, [f32; 2], space::Hit)> = None;
    for (i, (quad, placed)) in quads.iter().enumerate() {
        let Some(hit) = quad.hit(origin, direction, 0.0) else { continue };
        let at = placed.rect.min + egui::vec2(hit.uv[0], hit.uv[1]) * placed.rect.size();
        // In one plane the later is in front (the page is the last part, over its back): a tie is not decided by rounding.
        if placed.contains(at) && best.is_none_or(|(_, _, b)| hit.distance < b.distance + SAME_PLANE_M) {
            best = Some((i, hit.uv, hit));
        }
    }
    best
}

/// How long the picture reader looks at VRChat's camera panel after it opened, to measure where it lies (Request 18). The tools show once it is measured,
/// at once where an earlier opening measured it, and after this at the latest (the reckoning's own guess): never at a place known wrong for long.
pub const MEASURE_FOR: Duration = Duration::from_millis(2500);
/// How long it is read at most: a measure that comes after the tools showed at the guess still lays them right, lying or held (batch 1129 J:
/// Enzo takes the camera about a second after it opens).
pub const LOOK_FOR: Duration = Duration::from_secs(8);

/// One opening's measuring of the panel by the picture (Request 18, batch 1129 J).
#[derive(Clone, Debug, Default)]
pub struct Measuring {
    /// When it opened, and VRChat's left wrist and the head then (without the wrist the controller laid it, and nothing is kept for the next
    /// openings).
    pub opened: Option<Instant>,
    pub wrist: Option<Matrix34>,
    pub head: Option<Matrix34>,
    /// Laid by a fit an earlier opening measured for the avatar worn: shown at once.
    pub kept: bool,
    /// That fit was the person's own lining up: the picture does not overrule it (round 2: it is only compared, [`Fits::disagreed`]).
    pub by_person: bool,
    /// The picture's disagreement with it was counted at this opening.
    pub disagreement_counted: bool,
    /// The avatar worn at the opening, whose fit a measure is kept as.
    pub avatar: Option<String>,
    /// Sightings turned into corrections.
    pub correcting: super::camera_reckon::Correcting,
    pub measured: bool,
}

impl Measuring {
    fn located_by_marks(&mut self, grip: Option<Instant>) {
        self.correcting.located_by_marks(grip);
        self.measured = true;
    }

    /// Whether the picture is still to be read for it.
    pub fn looking(&self) -> bool {
        !self.measured && self.opened.is_none_or(|at| at.elapsed() < LOOK_FOR)
    }

    /// Whether the tools show: laid by a kept fit, measured now, waited [`MEASURE_FOR`], or the panel taken by a hand (no more measuring then), or
    /// the picture cannot be read.
    pub fn shown(&self, taken: bool, unreadable: bool) -> bool {
        self.kept || self.measured || taken || unreadable || self.opened.is_some_and(|at| at.elapsed() >= MEASURE_FOR)
    }
}

pub struct Cx<'a, 'o> {
    pub overlay: &'a vr::Overlay<'o>,
    pub steamvr: &'a vr::Client,
    pub(in crate::overlay) presenter: &'a mut Presenter,
    pub snap: &'a Arc<Snapshot>,
    pub backend: &'a Ctl,
    pub actions: &'a mut Actions,
    pub input_read: bool,
    /// The touchpads and sticks as this turn's read has them, once someone asked: the loop's own, which it and the 3D view read too. Fourteen actions asked of SteamVR each
    /// time, and the same answer all through a turn (they change only at the loop's one `Actions::update`).
    pub pads: &'a mut Option<Option<orbiters_n4n0::input::Pads>>,
    pub dashboard: bool,
    /// VRChat has the scene.
    pub in_game: bool,
    /// How long a frame of the headset's is, in seconds.
    pub frame: f32,
    /// What the panel on the sheet shows of the 3D view, which lives with the overlay's own 3D worlds.
    pub(in crate::overlay) world_status: super::super::worlds::panel::Status,
    pub prediction: f32,
}

/// What a turn asks of the overlay's loop.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    /// A press happened (for the click's sound).
    pub clicked: bool,
    /// The hand holding VRChat's menu, whose grip means nothing to what lies in a panel's hole.
    pub menu_hand: Option<usize>,
    /// What the panel on the sheet asked of the 3D view. The sheet has its own panel, so nothing else opens beside it, and N4N0's menu stays out of this.
    pub(in crate::overlay) worlds: Vec<super::super::worlds::Relayed>,
    /// The menus up now: what a capture must not show over. None with no menu.
    pub(in crate::overlay) menus_up: Vec<super::super::worlds::stereo::MenuBox>,
    /// Those are only VRChat's camera and our tools round it: translating what the camera shows goes on then (batch 1130 M round 10).
    pub camera_only: bool,
    /// Where the sheet has a place for a capture standing small: the middle of its hole, its Z towards who looks, and how far it can reach there.
    pub(in crate::overlay) small_place: Option<(Matrix34, f32)>,
    /// That hole as the backdrop behind the capture needs it: its size, and the sheet's opaque picture around it (worlds/opening.rs).
    pub(in crate::overlay) small_opening: Option<super::super::worlds::opening::Opening>,
    /// What each hand's stick does where its laser is (left, right): moves in the capture lying in the page's hole, flips captures on its side panel, or nothing of ours.
    pub(in crate::overlay) stick_spots: [Option<super::super::worlds::panel::StickSpot>; 2],
}

/// How much of the eye VRChat's window shows, as worked back from Enzo's two pictures: its tiles were 1.4 times the panel's scale, and how far they were off grows with the place on the picture by that.
const WINDOW_SHARE: f32 = 0.716;
const WINDOW_MOVED: [f32; 2] = [0.0, 0.0];
fn settings_walk_left(snap: &Snapshot) -> bool {
    snap.settings.walk_boost.hand == orbiters_core::settings::Hand::Left
}

/// How far within the eye's view the tiles must lie, of its width: its very edge is not seen through the lens.
const CAMERA_VIEW_MARGIN: f32 = 0.1;
const CAMERA_LOOKS_TO_SHOW: u32 = 1;
/// Initial interval between motion-triggered lag measurements. Double after
/// unsuccessful opportunities, up to 32 seconds, until new evidence arrives.
const LAG_ASK_EVERY: Duration = Duration::from_secs(4);
const LAG_ASK_TURNING_DEG_S: f32 = 90.0;
/// Or moving this fast (m/s): a carry that speeds up or slows down shows the lag too (a steady straight one cannot, `camera_lag::solve`).
const LAG_ASK_SPEED_M_S: f32 = 0.3;

/// What became of the camera panel's looks, said in `vr-test.log` once a second while anything happens: every look that places no tiles says why,
/// so one read of the log explains a camera without tools (Enzo, 2026-11-13: "I don't see the camera overlay appear at all", with nothing in the log saying why).
#[derive(Default)]
struct CameraVerdicts {
    logged: super::super::vr_log::Every,
    accepted: [u32; 3],
    rejected: Vec<(&'static str, u32)>,
    stereo_unused: Vec<(&'static str, u32)>,
    glyphs_only: u32,
    before_reset: u32,
    no_head: u32,
    hidden: Vec<(String, u32)>,
}

impl CameraVerdicts {
    fn bump<K: PartialEq>(list: &mut Vec<(K, u32)>, key: K) {
        if let Some((_, n)) = list.iter_mut().find(|(k, _)| *k == key) { *n += 1; } else { list.push((key, 1)); }
    }
    fn verdict(&mut self, verdict: &camera_track::Verdict, perspective: bool) {
        match verdict.accepted {
            Ok(accepted) => self.accepted[accepted.width_from as usize] += 1,
            Err(_) if !perspective => self.glyphs_only += 1,
            Err(why) => Self::bump(&mut self.rejected, why),
        }
        if perspective {
            if let Some(why) = verdict.stereo { Self::bump(&mut self.stereo_unused, why); }
        }
    }
    fn hidden(&mut self, why: String) { Self::bump(&mut self.hidden, why); }
    /// A line once a second, if anything was counted; counting starts again after it.
    fn line(&mut self) -> Option<String> {
        let quiet = self.accepted == [0; 3] && self.rejected.is_empty() && self.glyphs_only == 0 && self.before_reset == 0 && self.no_head == 0 && self.hidden.is_empty();
        if quiet || !self.logged.due(Duration::from_secs(1)) { return None; }
        let said = format!("camera looks: placed {} (stereo {}, earlier stereo width {}, usual width {}), rejected {:?}, stereo not used {:?}, glyphs only {}, older than a tracking reset {}, no head pose then {}, tools hidden {:?}", // i18n: not shown (diagnostics)
            self.accepted.iter().sum::<u32>(), self.accepted[0], self.accepted[1], self.accepted[2], self.rejected, self.stereo_unused, self.glyphs_only, self.before_reset, self.no_head, self.hidden);
        *self = Self { logged: std::mem::take(&mut self.logged), ..Self::default() };
        Some(said)
    }
}

fn camera_takeover_view(turn: &mut Turn, menu_view: &mut bool, held: bool) {
    if *menu_view {
        *menu_view=false;
        if !held { turn.worlds.push(super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide)); }
    }
}

impl OrbitVr {
    /// Called for tracking-space resets and device-role changes, including while the camera is closed.
    pub fn invalidate_camera_tracking(&mut self) {
        self.camera_reopen.invalidate();
        self.camera_follow.clear();
        self.camera_exclusion.clear();
        self.camera_heads.clear();
        self.camera_seen=None;
        self.camera_looks=0;
        self.camera_measured_width=None;
        self.camera_stereo_at=None;
        self.camera_panel_seen_ns=None;
        self.camera_epoch=Instant::now();
    }

    fn camera_scale_measured(&self) -> bool {
        self.camera_measured_width.is_some()
    }
    fn camera_stereo_recent(&self) -> bool {
        self.camera_stereo_at.is_some_and(|at|at.elapsed()<Duration::from_secs(2))
    }
    /// The menus' state for a menu mismatch report ([`crate::mismatch`]): what the buttons take as open and why, the press under way, what
    /// of ours shows.
    /// What of ours shows around VRChat's menus, as the person saw it: the layout a "Wrong menu showing" report is about.
    fn layout_shown(&self) -> String {
        match self.panels.open_menu() {
            Some(menu) if self.last_shown => format!("{menu:?} on {:?}{}", self.buttons.open(), if self.panels.sheet_open() { ", a page up" } else { "" }), // i18n: not shown (a menu mismatch report's line)
            _ => "nothing".into(), // i18n: not shown (a menu mismatch report's line)
        }
    }

    /// A feedback button of the menu mismatch strip was pressed (batch 1130 L): after its report is taken, it helps at once. "Menu should be off" puts
    /// away everything of ours around VRChat's menus (the parts, a page, the camera's tools) and takes VRChat's state anew ([`MenuButtons::person_said_off`]);
    /// "Wrong menu showing" shows the other of the two menus' parts ([`MenuButtons::person_said_wrong`]). The others only report. Says what it did, for the log.
    pub fn feedback(&mut self, kind: crate::mismatch::Kind, snap: &Snapshot) -> String {
        use crate::mismatch::Kind;
        let main_menu_up = snap.vrchat.world.main_menu.up();
        let was = self.buttons.open();
        match kind {
            Kind::MenuShouldBeOff => {
                if self.panels.open_menu() == Some(Around::Camera) {
                    self.camera_said_off = Some(snap.camera_open_said);
                }
                self.buttons.person_said_off(main_menu_up);
                self.qm_check.stop();
                // The parts, a page with them, go at the next turn, all at once (`Panels::set_open` with nothing open, then `close`).
                format!("menu should be off: {was:?} -> Closed, VRChat's Main Menu taken as {}", if main_menu_up { "up" } else { "closed" }) // i18n: not shown (a log's line)
            }
            Kind::WrongMenu => {
                let now = self.buttons.person_said_wrong(main_menu_up);
                self.qm_check.stop();
                format!("wrong menu showing: {was:?} -> {now:?}") // i18n: not shown (a log's line)
            }
            Kind::WheelShouldBeOn | Kind::QuickMenuShouldBeOn => format!("{kind:?}: reported only"), // i18n: not shown (a log's line)
        }
    }

    pub fn mismatch_state(&self) -> Vec<(String, String)> {
        vec![
            ("taken as open".into(), format!("{:?}", self.buttons.open())), // i18n: not shown (a menu mismatch report's line)
            ("why".into(), self.buttons.why().into()),
            ("presses under way [left, right] (ms held, what VRChat had up, a double tap's second, opened a wheel, unseen)".into(), format!("{:?}", self.buttons.presses.map(|p| p.map(|p| (p.began.elapsed().as_millis(), p.found, p.second_tap, p.used, p.unseen))))), // i18n: not shown (a menu mismatch report's line)
            ("wheels taken as open [left, right]".into(), format!("{:?}", self.buttons.wheels())), // i18n: not shown (a menu mismatch report's line)
            ("Main Menu taken as up".into(), self.buttons.main_menu.to_string()), // i18n: not shown (a menu mismatch report's line)
            ("last hand".into(), format!("{:?}", self.buttons.last)), // i18n: not shown (a menu mismatch report's line)
            ("ours".into(), self.doing()),
            ("layout shown (ours)".into(), self.layout_shown()), // i18n: not shown (a menu mismatch report's line)
            ("Quick Menu check".into(), format!("{:?}", self.qm_check.why())), // i18n: not shown (a menu mismatch report's line)
        ]
    }

    /// What is up, for a note in the log when a turn took too long.
    pub fn doing(&self) -> String {
        format!("open {:?}, {}", self.panels.open_menu(), self.panels.doing()) // i18n: not shown (a note in the log)
    }

    /// Why the tiles around VRChat's camera cannot show, for its switch in Settings.
    fn camera_note(&self, snap: &Snapshot) -> Option<String> {
        let settings = &snap.settings;
        if !settings.orbit.camera_tiles || !snap.steamvr.running {
            return None;
        }
        if !settings.osc.enabled {
            return Some(orbiters_i18n::mark("OSC is off in these settings, so Orbiters cannot tell that the camera is open.").to_string());
        }
        if snap.vrchat.running && snap.camera_open_said.is_none() {
            return Some(orbiters_i18n::mark("VRChat does not say whether its camera is open: turn on OSC in its Action Menu.").to_string());
        }
        self.camera_watch.as_ref().and_then(|watch| watch.problem()).map(str::to_string)
    }

    /// Where VRChat's camera panel is now by VRChat's own rules (`camera_reckon`), with no picture read: laid by the left hand when it opens,
    /// carried by the hand that grips it, gone when a trigger presses its X. `sandbox`: each new sighting of the picture reader is written
    /// beside it to `camera-truth.jsonl`, the error of this prototype measured.
    fn camera_reckon_turn(&mut self, steamvr: &vr::Client, actions: &Actions, input_read: bool, prediction: f32, wanted: bool, sandbox: bool, avatar: Option<&str>) -> Option<Plane> {
        use super::camera_reckon::PANEL_WIDTH_M;
        if !wanted {
            // The camera's tools gone (its close among them): nothing is measured or kept, and the marks are no longer asked for (Astra
            // 2026-12-06: a close while keeping left the marks asked for).
            if self.camera_keeping || self.camera_reposition.is_measuring() {
                self.camera_keeping = false;
                self.camera_keeper.clear();
                self.camera_reposition.cancel();
                self.retire_looker();
            }
            return None;
        }
        // The hands where they are when this picture lights the headset's displays, as VRChat's own frame has them (SteamVR's poses for a
        // frame are predicted to that moment): to the next vsync and from it to the photons. Without the second part every grab and let-go
        // of a moving hand was laid where the hand had been that much earlier than where VRChat laid it (Virtual Desktop's controllers give
        // SteamVR their speed; the sandbox's do not, nor a vsync-to-photons time).
        let photons = steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| s.is_finite()).unwrap_or(0.0).clamp(0.0, 0.05);
        let prediction = (prediction + photons).min(0.1);
        let mut poses = [Pose::default(); MAX_DEVICES];
        let queried_at = Instant::now();
        steamvr.predicted_poses(Universe::Standing, prediction, &mut poses);
        let indices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid));
        let hands = indices.map(|d| d.map(|i| poses[i as usize].device_to_absolute));
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        // The controllers as SteamVR shows them, dated so (VRChat's lag is learnt against them), and VRChat's frame rate (its lag follows it).
        let shown_at = queried_at + Duration::from_secs_f32(prediction.max(0.0));
        self.camera_lag.pose(shown_at, hands);
        let timing = steamvr.compositor().ok().and_then(|c| {
            let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
            (c.frame_timings(&mut timings) == 1).then(|| (timings[0].system_time_s,timings[0].client_frame_interval_ms))
        });
        if let Some((_, interval)) = timing {
            self.camera_lag.frame_interval(interval);
            if (1.0..=500.0).contains(&interval) {
                self.camera_reposition.scene_interval_ms = Some(interval.max(1000.0 / self.camera_lag.fps().unwrap_or(60.0)));
            }
        }
        // One measure of VRChat's lag: Reposition puts a picture in the hand as it was this long before the picture's moment.
        self.camera_lag_turn(Instant::now());
        if !self.camera_reckon.opened() {
            // A new opening: what the last one's pictures told of the panel (its width, its way up) is not known of this one.
            self.camera_reposition.forget();
            // VRChat's grab as the binding VRChat uses clicks it, read anew at each opening (a binding changed in SteamVR's settings counts).
            let controller = [ControllerRole::RightHand, ControllerRole::LeftHand].into_iter().find_map(|role| steamvr.controller_index(role).and_then(|d| steamvr.string_property(d, vr::prop::CONTROLLER_TYPE)));
            let url = controller.as_ref().and_then(|c| std::ffi::CString::new(format!("{c}_250820_CurrentURL_steamvrinput")).ok()).and_then(|key| steamvr.setting_string(super::vrchat_grip::VRCHAT_APP_KEY, &key));
            let (clicks, from) = super::vrchat_grip::vrchat_grab(url.as_deref(), vr::runtime_dir().as_deref(), controller.as_deref().unwrap_or(""));
            if self.camera_grab_clicks != Some(clicks) {
                super::super::vr_log::line(&format!("camera reckon: VRChat's grab on {controller:?} from {from}: {clicks:?}, predicted {:.1} ms ahead ({:.1} of them vsync to photons)", prediction * 1000.0, photons * 1000.0)); // i18n: not shown (diagnostics)
            }
            self.camera_grab_clicks = Some(clicks);
            if let (Some(head), Some(left)) = (head, hands[0]) {
                use super::camera_reckon::{Fit, FitFrom, Fits};
                let wrist = super::camera_reckon::left_wrist(Duration::from_millis(500));
                // Read at each opening: what was measured for the avatar worn, else the latest measure, else the guess (the sandbox's in the
                // sandbox, a headset's measured on Enzo's pictures elsewhere).
                let found = Fits::load().for_avatar(avatar);
                let fit = found.map_or(guess_fit(sandbox), |(fit, _)| fit);
                let own = found.is_some_and(|(_, from)| from != FitFrom::Latest) && wrist.is_some();
                let panel = self.camera_reckon.open_fitted(&head, &left, wrist.as_ref(), &fit);
                let by_person = own && found.is_some_and(|(_, from)| from == FitFrom::Person);
                self.camera_measuring = Measuring { opened: Some(Instant::now()), wrist, head: Some(head), kept: own, by_person, avatar: avatar.map(str::to_string), ..Default::default() };
                let how = match found.map(|(_, from)| from) {
                    Some(FitFrom::Person) => "by the person's lining up for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Picture) => "by the picture's measure for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Latest) => "by the latest measure (another avatar), to be measured by the picture", // i18n: not shown (diagnostics)
                    None => "by the guess, to be measured by the picture", // i18n: not shown (diagnostics)
                };
                super::super::vr_log::line(&format!("camera reckon: opened by the left hand ({}), {how} {fit:?}, panel {panel:?}", if wrist.is_some() { "VRChat's wrist" } else { "controller" })); // i18n: not shown (diagnostics)
                crate::flight::event(if by_person { "opened_lined_up" } else if wrist.is_some() { "opened_wrist" } else { "opened_controller" }, None, None, None); // i18n: not shown (a record's field)
            }
        }
        let held = self.camera_reckon.held_hand();
        // Unknown input is not a release: the holding hand keeps it.
        let clicked: [bool; 2] = if input_read { let g = actions.grab_states(steamvr); std::array::from_fn(|i| g[i].unwrap_or(held == Some(i))) } else { std::array::from_fn(|i| held == Some(i)) };
        // Pulled as far as VRChat's own grab needs (`vrchat_grip`); our click where SteamVR gives no pull or VRChat's grab is not one.
        let pulls = if input_read { actions.grip_pulls(steamvr) } else { [None; 2] };
        let grips = self.camera_grips.step(pulls, self.camera_grab_clicks.unwrap_or([None; 2]), clicked);
        // As the tiles read them (`orbit_triggers`): `Actions::triggers` is only refreshed by the floating panel's input (sandbox m4: no press seen).
        let triggers = if input_read { actions.orbit_triggers(steamvr, self.block.blocked()) } else { [false; 2] };
        self.camera_measure();
        let (frame, mut happened) = self.camera_reckon.step_grips(queried_at, hands, grips);
        let stepped = frame;
        let frame = if self.camera_lining {
            frame
        } else if self.camera_reckon.waiting_on_receiver() {
            self.resync_eased(queried_at, frame)
        } else {
            self.camera_resync_turn(frame, hands, grips, &happened)
        };
        let frame = if self.camera_lining {
            // Lining up by hand: no marks asked for meanwhile (the keeper would put the copy against the person's own drag).
            self.camera_burst.cancel();
            frame
        } else {
            self.camera_holder_turn(frame, hands, grips, &happened)
        };
        let frame = if self.camera_reckon.waiting_on_receiver() {
            frame
        } else {
            self.camera_reposition_turn(steamvr, head, hands, frame, sandbox, (queried_at, prediction, timing.map(|t|t.0)))
        };
        // A manual Reposition and the sandbox's reference mode need the room
        // plane. In other cases keep the live device and grip for submission.
        let absolute = sandbox && {
            use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
            static ASKED_NS: AtomicU64 = AtomicU64::new(0);
            static ON: AtomicBool = AtomicBool::new(false);
            let now = orbiters_core::clock::now_ns();
            if now.saturating_sub(ASKED_NS.load(Ordering::Relaxed)) >= 1_000_000_000 {
                ASKED_NS.store(now, Ordering::Relaxed);
                ON.store(orbiters_core::paths::logs_dir().join("cf-absolute.on").exists(), Ordering::Relaxed);
            }
            ON.load(Ordering::Relaxed)
        };
        // Not only while Reposition shows its markers (the copy frozen in the room for them): a silent burst leaves the tools riding (round 2
        // placed them in the room every turn of every burst, 0.2-2 s after each take and pass).
        let devices = std::array::from_fn(|h| indices[h].zip(hands[h]));
        let room_fixed = self.camera_reposition.frozen().is_some() || absolute;
        let reach = camera_tool_radius(self.camera_reckon.unit(), self.camera_clearance);
        let (frame, rides) = camera_ride(&mut self.camera_lag, shown_at, frame, self.camera_reckon.held_hand(), devices, room_fixed, reach);
        // A tracked-device overlay is late-latched again while VRChat's rendered
        // camera remains in the scene image. On an established, uncompensated
        // grip use the render hand once for the plane, its hits and its labels.
        // Ownership and all grip edges still use the same live poll.
        let edge = happened.taken.is_some() || happened.let_go.is_some() || self.camera_reckon.waiting_on_receiver();
        let submission = self.camera_scene_hand.submit(queried_at, frame, rides, edge, self.camera_lag.current().is_some(), reach, |device| {
            let (id, standing, hand) = steamvr.compositor().ok()?.render_hand(device)?;
            Some((id, space::orthonormal(&space::compose(&standing, &hand))?))
        });
        let frame = submission.frame;
        self.camera_reckon.press_on(frame, hands, triggers, &mut happened);
        let frame = frame.filter(|_| !happened.closed);
        if happened.closed {
            self.camera_burst.cancel();
            self.camera_lag.clear_pictures();
            self.camera_keeping = false;
            self.camera_keeper.clear();
            self.camera_reposition.cancel();
            self.retire_looker();
            *orbiters_core::locks::Locked::locked(&CAMERA_PANEL) = None;
        }
        if crate::flight::on() {
            let h = &happened;
            // i18n: not shown (a record's fields)
            for (what, hand) in [("taken", h.taken), ("let_go", h.let_go), ("ignored", h.ignored), ("passed_from", h.passed_from), ("pressed", h.pressed.map(|p| p.0))] {
                if hand.is_some() {
                    crate::flight::event(what, hand, None, None);
                }
            }
            if h.closed {
                crate::flight::event("closed", None, None, None); // i18n: not shown (a record's field)
            }
            if h.taken.is_some() || h.let_go.is_some() {
                if let Ok(compositor) = steamvr.compositor() {
                    crate::flight::pictures(compositor.mirror_source(), steamvr.dxgi_adapter_index(), if h.passed_from.is_some() { "passed" } else if h.taken.is_some() { "taken" } else { "let_go" }); // i18n: not shown (a file's name)
                }
            }
            let _ = (head, pulls, triggers);
            crate::flight::push(crate::flight::Rec::Camera(Box::new(crate::flight::Camera {
                t: crate::flight::now(),
                hands,
                grips,
                held: self.camera_reckon.held_hand().map(|h| h as u8),
                copy: stepped,
                shown: frame,
                // The plane as shown (turned back) and its place on the controller as submitted.
                rides: submission.ride.zip(frame).map(|((h, d, pose), frame)| (h as u8, d, super::camera_reckon::then(&super::camera_reckon::undone(&pose), &frame))),
                scene_hand: submission.render_hand,
                source: submission.source,
                clearance: self.camera_clearance,
                unit: self.camera_reckon.unit(),
                right_side: self.camera_side == camera_track::Side::Right,
            })));
        }
        if happened != Default::default() {
            super::super::vr_log::line(&format!("camera reckon: {happened:?}, grips {grips:?}, pulls {pulls:?}, triggers {triggers:?}, predicted {:.1} ms", prediction * 1000.0)); // i18n: not shown (diagnostics)
            if sandbox {
                // When each take and let-go was seen, against the sandbox's commanded input times (same clock: QueryPerformanceCounter).
                let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "prediction_s": prediction, "taken": happened.taken, "let_go": happened.let_go, "ignored": happened.ignored, "passed_from": happened.passed_from, "grips": grips, "pulls": pulls, "hands": hands.map(|h| h.map(|h| h.m)), "panel": frame.map(|f| f.m) });
                if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-events.jsonl")) {
                    use std::io::Write;
                    let _ = writeln!(file, "{line}");
                }
            }
        }
        if sandbox {
            if let (Some((at, seen)), Some(now)) = (self.camera_sighting, frame) {
                if self.camera_reckon_logged.due(Duration::from_millis(200)) {
                    let apart = (0..3).map(|i| (seen.m[i][3] - now.m[i][3]).powi(2)).sum::<f32>().sqrt();
                    let trace: f32 = (0..3).map(|c| (0..3).map(|i| seen.m[i][c] * now.m[i][c]).sum::<f32>()).sum();
                    let turned = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
                    let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "sighting_age_ms": at.elapsed().as_secs_f32() * 1000.0, "error_mm": apart * 1000.0, "error_deg": turned, "held": self.camera_reckon.held_hand(), "reckon": now.m, "sighting": seen.m, "hands": hands.map(|h| h.map(|h| h.m)), "head": head.map(|h| h.m) });
                    let path = orbiters_core::paths::logs_dir().join("camera-truth.jsonl");
                    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        use std::io::Write;
                        let _ = writeln!(file, "{line}");
                    }
                }
            }
        }
        let frame = frame?;
        // Not shown at a place not known yet (Request 18: shown at the sandbox's guess, the tools stood beside nothing of VRChat's).
        let unreadable = self.camera_watch.as_ref().is_some_and(|watch| watch.problem().is_some());
        if !self.camera_measuring.shown(self.camera_reckon.taken_since_open(), unreadable) {
            return None;
        }
        let unit = self.camera_reckon.unit();
        self.camera_panel_seen_ns = Some(orbiters_core::clock::now_ns());
        self.camera_looks = self.camera_looks.max(CAMERA_LOOKS_TO_SHOW);
        self.camera_measured_width = Some(unit * camera_track::PANEL_SIZE[0]);
        let _ = PANEL_WIDTH_M;
        self.camera_rides = submission.ride.map(|(_,device,hand)| CameraMount::new(device,hand));
        // The camera's translations are drawn over the panel placed here too (batch 1207: only the eye-picture path published it, so with the
        // default reckoning, Enzo's, no translation ever showed on the camera: "camera labels: hidden: no fresh camera panel pose").
        publish_camera_panel(&frame, unit, self.camera_rides);
        Some(Plane { frame, unit })
    }

    /// Which hand really holds VRChat's panel (`camera_holder`): a pass, let-go or take decided otherwise than VRChat's frame decided it is
    /// corrected by the agreement of VRChat's turns with the hands' (no world needed); and on every take, pass and correction, or when VRChat's
    /// tilt says the grip is wrong, the avatar's marks are asked for a short burst so the keeper measures the grip. Returns where the copy is.
    fn camera_holder_turn(&mut self, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &super::camera_reckon::Happened) -> Option<Matrix34> {
        use super::camera_holder::{fixed_room, BurstSaid, Fix};
        let now = Instant::now();
        let marks = self.camera_worn_marks;
        self.camera_holder.turn(now, hands, grips, frame, self.camera_reckon.held_hand(), happened);
        self.camera_lag_grips = grips;
        if happened.taken.is_some() {
            self.camera_lag.clear_pictures();
            self.camera_lag_asks = 0;
            self.camera_lag_asked = None;
            if marks {
                self.camera_burst.due(now, if happened.passed_from.is_some() { "passed" } else { "taken" }); // i18n: not shown (diagnostics)
            }
        } else if happened.let_go.is_some() && self.camera_reckon.held_hand().is_none() {
            self.camera_lag.clear_pictures();
            if marks {
                self.camera_burst.due(now, "put down"); // i18n: not shown (diagnostics)
            } else {
                self.camera_burst.cancel();
            }
        }
        let mut frame = frame;
        let reach = camera_tool_radius(self.camera_reckon.unit(), self.camera_clearance);
        let changing = happened.taken.is_some() || happened.let_go.is_some() || happened.pending_from.is_some();
        if let (Some(room), Some(at)) = (frame.filter(|_| changing), self.camera_lag.poses.newest()) {
            // A transfer can interrupt a measured-grip ease. Include the
            // displayed offset exactly once, including while a receiver is hidden.
            let room = self.reposition_eased(now, room);
            self.camera_reposition_ease = None;
            self.camera_blend = None;
            // Carry forward the giver's evaluated ride, including its filtered
            // correction. A delayed receiving edge starts from the released plane.
            let giver = happened.pending_from.or(happened.passed_from).or(happened.let_go).filter(|_| !happened.from_rest);
            let drawn = giver.and_then(|h| hands[h].map(|pose| {
                let back = self.camera_lag.panel_back(h, at, pose, room, reach);
                camera_shown(&room, &pose, &back)
            })).unwrap_or(room);
            if let Some((h, hand)) = happened.taken.and_then(|h| Some((h,hands[h]?))) {
                let grip = self.camera_lag.take_at(h, hand, drawn, reach);
                let raw = super::camera_reckon::then(&hand, &grip);
                self.camera_reckon.put(Some(h), raw, Some(hand));
                frame = Some(raw);
            } else if happened.let_go.is_some() || happened.pending_from.is_some() {
                self.camera_reckon.put(None, drawn, None);
                frame = Some(drawn);
            }
        }
        if self.camera_reckon.waiting_on_receiver() {
            return frame;
        }
        // One confirmation of the hold for both silence rules (Astra, round 4): resync's for the holder's, the holder's agreement for resync's.
        let confirmed = self.camera_resync.confirmed;
        let fix = self.camera_holder.check(now, self.camera_resync.moving_now(now), self.camera_reposition.is_measuring(), confirmed);
        if fix.is_none() && self.camera_holder.hold_agreed() {
            self.camera_resync.confirmed = true;
        }
        if let Some(fix) = fix {
            if let Some((held, room, hand)) = fixed_room(&fix, hands) {
                let before = frame;
                self.camera_reckon.put(held, room, hand);
                self.camera_resync.corrected();
                frame = Some(room);
                if marks {
                    self.camera_burst.due(now, "holder corrected"); // i18n: not shown (diagnostics)
                }
                let why = match fix { Fix::Held { why, .. } | Fix::Lying { why, .. } => why };
                let by = before.map(|b| (0..3).map(|i| (b.m[i][3] - room.m[i][3]).powi(2)).sum::<f32>().sqrt());
                super::super::vr_log::line(&format!("camera holder: VRChat's turns say {} ({why}), the copy moved {:.0} mm ({} corrections)", match held { Some(0) => "the left hand holds it", Some(_) => "the right hand holds it", None => "it lies" }, by.unwrap_or(0.0) * 1000.0, self.camera_holder.fixes)); // i18n: not shown (diagnostics)
                crate::flight::event("holder_fix", held, by, Some(why.to_string())); // i18n: not shown (a record's field)
            }
        }
        if marks && self.camera_reckon.held_hand().is_some() && self.camera_burst.why().is_none() && self.camera_tilt_burst.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(3)) {
            if let Some(deg) = self.camera_holder.tilt_off(now, self.camera_reckon.changed_at()) {
                self.camera_tilt_burst = Some(now);
                self.camera_burst.due(now, "VRChat's tilt"); // i18n: not shown (diagnostics)
                super::super::vr_log::line(&format!("camera holder: VRChat's panel is tilted {deg:.1}° otherwise than the copy: the grip is measured again")); // i18n: not shown (diagnostics)
                crate::flight::event("tilt_off", self.camera_reckon.held_hand(), Some(deg), None); // i18n: not shown (a record's field)
            }
        }
        // VRChat's lag not known at its present frame rate: the marks asked while the hand turns (their pictures then show the lag), at most
        // once every few seconds, backing off during long uninformative carries.
        if let Some(h) = self.camera_reckon.held_hand() {
            let turning = self.camera_lag.poses.newest().and_then(|t| self.camera_lag.poses.turning(h, t)).unwrap_or(0.0);
            let speed = self.camera_lag.poses.newest().and_then(|t| self.camera_lag.poses.moving(h, t)).unwrap_or(0.0);
            if marks
                && self.camera_burst.why().is_none()
                && !self.camera_reposition.is_measuring()
                && self.camera_lag.wants_marks()
                && (turning >= LAG_ASK_TURNING_DEG_S || speed >= LAG_ASK_SPEED_M_S)
                && self.camera_lag_asked.is_none_or(|t| now.saturating_duration_since(t) >= LAG_ASK_EVERY * (1 << self.camera_lag_asks.saturating_sub(1).min(3)))
            {
                self.camera_lag_asked = Some(now);
                self.camera_lag_asks = self.camera_lag_asks.saturating_add(1);
                self.camera_burst.due(now, super::camera_holder::LAG_OBSERVATION);
            }
        }
        // The burst: a silent measure asked at once (its pictures are dated by SteamVR's frame clock, so a moving hand is measured too), again
        // after a miss, and again after a gap until one is applied.
        let (on, said) = self.camera_burst.turn(now, self.camera_burst_put);
        if let Some(said) = said {
            let (name, by) = match said {
                BurstSaid::Started(n) => ("burst_on", Some(n as f32)),
                BurstSaid::Confirmed(took) => ("burst_confirmed", Some(took.as_secs_f32() * 1000.0)),
                BurstSaid::TimedOut(n) => ("burst_timed_out", Some(n as f32)),
                BurstSaid::GaveUp => ("burst_gave_up", None),
            };
            if said == BurstSaid::GaveUp {
                self.camera_retry_in_view = true;
                super::super::vr_log::line("camera burst: waiting for the camera in view before retrying the grip"); // i18n: not shown (diagnostics)
            }
            if matches!(said, BurstSaid::Started(_)) && marks {
                self.ask_camera_measure();
                self.camera_burst_asked = Some(now);
            }
            super::super::vr_log::line(&format!("camera burst: {said:?} ({:?}), {} bursts, {} confirmed since the camera opened", self.camera_burst.why(), self.camera_burst.bursts, self.camera_burst.confirmed)); // i18n: not shown (diagnostics)
            crate::flight::event(name, self.camera_reckon.held_hand(), by, None); // i18n: not shown (a record's field)
        }
        // Asked again after a miss or a measure left aside, at most every [`super::camera_holder::BURST_ASK_AGAIN`] (the sandbox, 2026-12-06: a burst refused at
        // once, the copy having no pose that turn, was asked again every turn).
        let again = on && marks && self.camera_burst_asked.is_none_or(|t| now.saturating_duration_since(t) >= super::camera_holder::BURST_ASK_AGAIN);
        let mut ask_again = false;
        for measure in self.take_camera_measures() {
            match measure {
                super::camera_reposition::Measure::Put { number, at, held, hand, panel, room, unit, pictures, stereo, took, burst, rides } => {
                    if !burst {
                        // A press's is applied by Reposition itself: it sets the grip just the same.
                        self.camera_burst_put = Some(now);
                        self.camera_retry_in_view = false;
                        continue;
                    }
                    if let Some(f) = frame.and_then(|f| self.burst_put(now, at, held, hand, panel, room, unit, stereo, hands, f, rides)) {
                        frame = Some(f);
                        self.camera_burst_put = Some(now);
                        self.camera_retry_in_view = false;
                        crate::flight::event("burst_put", self.camera_reckon.held_hand(), None, Some(format!("burst {number}, {pictures} pictures ({stereo} stereo), {} ms", took.as_millis()))); // i18n: not shown (a record's field)
                    } else {
                        ask_again = true;
                    }
                }
                super::camera_reposition::Measure::Missed { number, why, burst } => {
                    crate::flight::event("burst_missed", self.camera_reckon.held_hand(), None, Some(format!("{number} {why:?} burst {burst}"))); // i18n: not shown (a record's field)
                    ask_again |= burst;
                }
            }
        }
        // A retry the throttle held back is kept until it may be asked (Astra, round 4: it was lost, and the burst waited for its timeout).
        self.camera_burst_retry = on && (self.camera_burst_retry || ask_again);
        if self.camera_burst_retry && again {
            self.camera_burst_retry = false;
            self.ask_camera_measure();
            self.camera_burst_asked = Some(now);
        }
        frame
    }

    /// A picture by N4N0's marks kept for a measure: VRChat's panel in the room at its moment, for the lag (`camera_lag`).
    fn camera_lag_picture(&mut self, now: Instant, m: &super::camera_reposition::Measured) {
        // The holder's hand, or, while taken for lying, the one hand gripping: whether the pictures ride it says if it holds it after all.
        let gripping = match self.camera_lag_grips { [true, false] => Some(0), [false, true] => Some(1), _ => None };
        let (Some(hand), Some(at)) = (self.camera_reposition.holder().or(gripping), self.camera_reposition.last_moment()) else { return };
        self.camera_lag.picture(at, m.frame, hand, self.camera_reposition.last_time_ms());
        crate::flight::event("lag_picture", Some(hand), Some(now.saturating_duration_since(at).as_secs_f32() * 1000.0), Some(format!("{:?}", crate::flight::pose(&m.frame)))); // i18n: not shown (a record's field)
    }

    /// The lag's turn: the lag applied kept, and said (logged and recorded) when it changed.
    fn camera_lag_turn(&mut self, now: Instant) {
        if let Some(said) = self.camera_lag.turn(now) {
            super::super::vr_log::line(&said);
            crate::flight::event("camera_lag", self.camera_reckon.held_hand(), self.camera_lag.current().map(|(ms, _)| ms), Some(said)); // i18n: not shown (a record's field)
        }
        self.camera_reposition.set_panel_lag(self.camera_lag.panel_lag_s());
    }

    /// Update the visual delay before deciding which pictures can locate the grip.
    fn camera_lag_measured(&mut self, now: Instant) {
        let Some((hand, solved)) = self.camera_lag.measure_done(now) else { return };
        match solved {
            Ok(s) => {
                super::super::vr_log::line(&format!("camera lag: the marks' {} pictures say {:.1} ms, within {:.1} ms ({:.1} by the fit, the pictures' moments within {:.1}); one grip within {:.1} mm then, {:.1} mm at none; the hand turned {:.0}°, VRChat {:?} fps", s.pictures, s.lag_ms, s.within_ms, s.fit_ms, s.within_ms - s.fit_ms, s.residual_mm, s.at_zero_mm, s.turned_deg, self.camera_lag.fps().map(|f| f.round()))); // i18n: not shown (diagnostics)
                crate::flight::event("lag_marks", Some(hand), Some(s.lag_ms), Some(format!("{} pictures, within {:.1} ms (fit {:.1}), {:.1} mm, {:.1} mm at none, {:.0} deg", s.pictures, s.within_ms, s.fit_ms, s.residual_mm, s.at_zero_mm, s.turned_deg))); // i18n: not shown (a record's field)
            }
            Err(why) => super::super::vr_log::line(&format!("camera lag: a measure's pictures show no lag: {why}")), // i18n: not shown (diagnostics)
        }
        self.camera_lag_turn(now);
    }

    /// Install the burst's validated grip only if it still belongs to this holder.
    #[allow(clippy::too_many_arguments)]
    fn burst_put(&mut self, now: Instant, at: Instant, held: Option<usize>, hand: Option<Matrix34>, panel: Matrix34, room: Matrix34, unit: f32, stereo: usize, hands: [Option<Matrix34>; 2], frame: Matrix34, rides: super::camera_reposition::Rides) -> Option<Matrix34> {
        use super::camera_reposition as rp;
        let believed = self.camera_reckon.held_hand();
        // The marks' own word on the holder (`Rides`): a measure whose pictures contradict the holder believed comes with theirs (the panel
        // moved rigidly with a hand believed not to hold it, or stayed put while the believed holder moved). The holder is corrected to it
        // (patterns-2's turn 3: a hold taken for lying stayed so for minutes and the next pass was never seen).
        let ours = super::camera_holder::burst_holder(believed, held, rides);
        if ours != believed {
            super::super::vr_log::line(&format!("camera holder: the marks say {rides:?} while the camera was believed {believed:?}: the holder is now {held:?}")); // i18n: not shown (diagnostics)
            crate::flight::event("holder_from_marks", held, None, Some(format!("{rides:?}, believed {believed:?}"))); // i18n: not shown (a record's field)
        }
        let (put_held, room_now, hand_now) = match super::camera_holder::burst_grip(ours, self.camera_reckon.changed_at(), at, held, hand, panel, room, hands) {
            Ok(put) => put,
            Err(why) => {
                super::super::vr_log::line(&format!("camera burst: {why} (measured {held:?}, ours {ours:?}): left aside, asked again")); // i18n: not shown (diagnostics)
                return None;
            }
        };
        if stereo > 0 {
            self.camera_reckon.shift([0.0; 3], Some(rp::width_m(unit)));
        }
        self.camera_reckon.put(put_held, room_now, hand_now);
        self.camera_measuring.located_by_marks(self.camera_reckon.changed_at());
        self.camera_resync.repositioned();
        self.camera_blend = None;
        let (by_m, deg) = (rp::apart_m(&room_now, &frame), rp::turned_deg(&room_now, &frame));
        self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&room_now), &frame), rp::KEEP_EASE));
        super::super::vr_log::line(&format!("camera burst: the grip set from N4N0's marks ({}), {:.1} mm and {:.2}° from where the tools were, the picture {} ms old", match put_held { Some(0) => "left hand", Some(_) => "right hand", None => "lying" }, by_m * 1000.0, deg, now.saturating_duration_since(at).as_millis())); // i18n: not shown (diagnostics)
        Some(room_now)
    }

    /// Reposition (batch 1206, `camera_reposition`): a press freezes the tools where they are, shows the markers there and reads the eyes' pictures
    /// until enough agree on where VRChat's panel is, then puts the copy there (in the hand that holds it, or lying) and eases the tools onto it.
    /// With an avatar whose N4N0 draws the camera marks, they are asked for and the panel is found by them first. While the camera's Translate or
    /// QR code page is up (`camera_keep_wanted`), the marks stay up and the copy is kept on the panel ([`super::camera_reposition::Keeper`]).
    /// Returns where the tools show this turn.
    fn camera_reposition_turn(&mut self, steamvr: &vr::Client, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], frame: Option<Matrix34>, sandbox: bool, pose_query: (Instant, f32, Option<f64>)) -> Option<Matrix34> {
        use super::camera_reposition::{self as rp, Outcome};
        let now = Instant::now();
        // The head and hands are SteamVR's for when this frame lights the displays (`prediction` ahead): kept dated so, as `camera_lag` dates them.
        self.camera_reposition.turn(pose_query.0, head, hands, self.camera_reckon.held_hand(), pose_query.2, Duration::from_secs_f32(pose_query.1.clamp(0.0, 0.1)));
        self.camera_lookers_retired.retain_mut(|looker| if looker.finished() { looker.finish(); false } else { true });
        let eye_to_head = [steamvr.eye_to_head(vr::compositor::Eye::Left), steamvr.eye_to_head(vr::compositor::Eye::Right)];
        let mirrors = [camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Left)), camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right))];
        let eyes_now = head.map(|h| [space::compose(&h, &eye_to_head[0]), space::compose(&h, &eye_to_head[1])]);
        // A press is refused only when VRChat says the avatar has no marks; while it has not said (OSCQuery slow, just after an avatar change)
        // the press looks for them, and says what it found.
        let no_marks = self.camera_worn_marks_said == Some(false);
        let marks = self.camera_worn_marks;
        // The sandbox's lab: a drift injected into the copy, and/or a press, as if by the button.
        let lab = rp::lab_ask(sandbox);
        if let Some(keep) = lab.and_then(|ask| ask.keep) {
            self.camera_keep_lab = keep;
            super::super::vr_log::line(&format!("camera reposition: the lab turned keeping {}", if keep { "on" } else { "off" })); // i18n: not shown (diagnostics)
        }
        let frame = match (lab, frame) {
            (Some(ask), Some(at)) if ask.by_mm != [0.0; 3] || ask.deg != [0.0; 3] => {
                let held = self.camera_reckon.held_hand();
                let moved = super::camera_reckon::then(&at, &rp::offset(ask.by_mm.map(|v| v / 1000.0), ask.deg));
                self.camera_reckon.put(held, moved, held.and_then(|h| hands[h]));
                super::super::vr_log::line(&format!("camera reposition: the lab moved the copy by {:?} mm and {:?}°", ask.by_mm, ask.deg)); // i18n: not shown (diagnostics)
                Some(moved)
            }
            _ => frame,
        };
        let pressed = self.panels.take_reposition() || lab.is_some_and(|ask| ask.press);
        if let Some(show) = lab.and_then(|ask| ask.markers) {
            rp::PRESS_MARKERS.store(show, std::sync::atomic::Ordering::Relaxed);
            super::super::vr_log::line(&format!("camera reposition: the lab says a press shows our markers: {show}")); // i18n: not shown (diagnostics)
        }
        let holder = self.camera_reckon.held_hand();
        let unit_now = self.camera_reckon.unit();
        // In view: the marks where the copy is believed, on either eye (an avatar not known to have them: our markers' corners on the left one).
        let marks_in_view = |at: &Matrix34| {
            eyes_now.is_some_and(|eyes| (0..2).any(|k| rp::marks_in_view(&eyes[k], &mirrors[k], [1000.0, 1000.0], at, unit_now)))
        };
        let idle = !self.camera_reposition.is_measuring();
        if self.camera_retry_in_view && idle && marks && !self.camera_capture_busy
            && frame.as_ref().is_some_and(marks_in_view)
            && self.camera_burst_asked.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(2)) {
            self.camera_retry_in_view = false;
            self.camera_burst.due(now, "camera back in view"); // i18n: not shown (diagnostics)
        }
        if pressed && self.camera_capture_busy {
            // A 3D picture or a recording runs (or counts down): the kit draws no marks into what it records, and none is asked for.
            self.camera_reposition.refuse(now, rp::Missed::Recording);
            super::super::vr_log::line("camera reposition: pressed while a 3D picture or a recording runs: told to wait for its end"); // i18n: not shown (diagnostics)
        } else if pressed && no_marks && idle {
            self.camera_reposition.no_marks(now);
            super::super::vr_log::line(&format!("camera reposition: pressed on an avatar without N4N0's camera marks (VRChat says {:?}): told to update N4N0", self.camera_worn_marks_said)); // i18n: not shown (diagnostics)
        } else if pressed && self.camera_reposition.is_burst() {
            self.camera_reposition.promote(now);
            super::super::vr_log::line(&format!("camera reposition: pressed while burst {} measures: it is the press now", self.camera_reposition.number())); // i18n: not shown (diagnostics)
        } else if pressed && idle {
            if let Some(at) = frame {
                // Our markers only while VRChat has not said the avatar has the marks (or the lab asks for them); Local User is not trusted
                // here: VRChat's echo of a change comes late (Enzo turns it on and presses within a second), so what a press finds says it.
                let markers = !self.camera_worn_marks || rp::PRESS_MARKERS.load(std::sync::atomic::Ordering::Relaxed);
                let in_view = if markers {
                    head.is_some_and(|h| rp::pattern_in_view(&space::compose(&h, &eye_to_head[0]), &mirrors[0], [1000.0, 1000.0], &rp::markers_in_room(&at, unit_now)).is_some())
                } else {
                    marks_in_view(&at)
                };
                self.camera_lag.clear_pictures();
                self.camera_reposition.press(now, at, unit_now, holder, in_view, markers);
                self.retire_looker();
                // The keeper (if it kept) starts again once the press is over.
                self.camera_keeping = false;
                if in_view {
                    if let Ok(compositor) = steamvr.compositor() {
                        // The sandbox's evidence: the first pair read with every marker, beside its eye pictures.
                        self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
                    }
                }
                super::super::vr_log::line(&format!("camera reposition: press {} {} ({}), N4N0's marks asked for, our markers {}, the copy at {:?} (unit {:.6}), head turning {:?}°/s, Local User said {:?}", self.camera_reposition.number(), if in_view { "measuring" } else { "the camera is not in view" }, match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, if markers { "shown" } else { "not shown" }, [at.m[0][3], at.m[1][3], at.m[2][3]], unit_now, self.camera_reposition.head_turning(), self.camera_local_user)); // i18n: not shown (diagnostics)
            }
        }
        // `camera-follow`'s bursts ([`Self::ask_camera_measure`]): a press without the button, nothing shown, the result given back.
        if std::mem::take(&mut self.camera_burst_wanted) {
            let refused = if no_marks {
                Some(rp::Missed::NoMarks)
            } else if self.camera_capture_busy {
                Some(rp::Missed::Recording)
            } else if frame.is_none() {
                Some(rp::Missed::NotInView)
            } else {
                None
            };
            let asked = match (refused, frame) {
                (Some(_), _) | (None, None) => Err(refused.unwrap_or(rp::Missed::NotInView)),
                (None, Some(at)) => {
                    let fresh = !self.camera_reposition.is_measuring();
                    let asked = self.camera_reposition.burst(now, at, unit_now, holder, marks_in_view(&at));
                    if asked.is_ok() && fresh {
                        self.camera_lag.clear_pictures();
                        self.retire_looker();
                        self.camera_keeping = false;
                        if let Ok(compositor) = steamvr.compositor() {
                            self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.dxgi_adapter_index(), None));
                        }
                        super::super::vr_log::line(&format!("camera reposition: burst {} measuring ({}), the copy at {:?}", self.camera_reposition.number(), match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, [at.m[0][3], at.m[1][3], at.m[2][3]])); // i18n: not shown (diagnostics)
                    }
                    asked
                }
            };
            if let Err(why) = asked {
                let number = self.camera_reposition.refused_number();
                self.camera_measures.push(rp::Measure::Missed { number, why, burst: true });
                super::super::vr_log::line(&format!("camera reposition: burst refused ({why:?})")); // i18n: not shown (diagnostics)
            }
        }
        if self.camera_reposition.is_measuring() {
            // Half the press gone with none of N4N0's marks: our markers too, to tell a camera out of view from an avatar that draws none.
            if self.camera_reposition.wants_markers(now) {
                if let Some(at) = frame {
                    self.camera_reposition.show_markers(at, unit_now);
                    super::super::vr_log::line(&format!("camera reposition: press {}: no mark found by half its time, our markers shown too", self.camera_reposition.number())); // i18n: not shown (diagnostics)
                }
            }
            let frozen = self.camera_reposition.frozen();
            if let (Some(looker), Some(eyes)) = (self.camera_looker.as_ref(), eyes_now) {
                // The marks looked for where the latest measure by them put the panel, else where the copy is; our markers stay where they are drawn.
                let copy = frozen.or(frame.map(|f| (f, unit_now)));
                let latest = self.camera_reposition.latest_marks(&self.camera_lag);
                let aim_at = match latest {
                    Some((panel, u, None)) => Some((panel, u)),
                    Some((panel, u, Some(h))) => hands[h].map(|hand| (super::camera_reckon::then(&hand, &panel), u)).or(copy),
                    None => copy,
                };
                if let Some(aim_at) = aim_at {
                    // Nothing measured the panel since the camera opened (the copy is the opening's guess): the whole eyes at once.
                    let wide = !self.camera_measuring.measured && latest.is_none();
                    looker.aim(rp::Aim { markers: frozen.map(|(p, u)| rp::markers_in_room(&p, u)), believed: Some(aim_at), eyes, eye_to_head, mirrors, width_m: rp::width_m(aim_at.1), every: if self.camera_reposition.waited_for_grip() { rp::KEEP_EVERY } else { Duration::ZERO }, hold: false, wide, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                }
                let number = self.camera_reposition.number();
                for look in looker.take() {
                    self.camera_reposition.looked(look.marks, look.markers[0], look.panel);
                    // Each look's line is the reader's own (the flight recorder); here, whether the measure kept it, and the hand it was put in.
                    if let Ok(m) = look.result {
                        match self.camera_reposition.measured(&m) {
                            Ok(()) => {
                                super::super::vr_log::line(&format!("camera reposition: {number} kept {}", self.camera_reposition.last_sample(now).unwrap_or_default())); // i18n: not shown (diagnostics)
                                self.camera_lag_picture(now, &m);
                            }
                            Err(why) => super::super::vr_log::line(&format!("camera reposition: {number} left a measure aside: {why}")), // i18n: not shown (diagnostics)
                        }
                    }
                }
            }
            let number = self.camera_reposition.number();
            let was_burst = self.camera_reposition.is_burst();
            let fit_ready = self.camera_lag.ready_to_fit();
            if fit_ready {
                self.camera_lag_measured(now);
            }
            // Timing observations do not recalibrate a grip. A lag-only request
            // takes one observation window; a take, pass or realign has its own
            // measurement and keeps the normal retry and put-down checks.
            let decided = self.camera_reposition.decide_grip(now, &self.camera_lag);
            let timing_only = was_burst
                && self.camera_measuring.correcting.marks_on(self.camera_reckon.changed_at())
                && self.camera_burst.timing_read_done(now, self.camera_lag.current().is_some(), holder, decided.as_ref());
            if timing_only {
                if !fit_ready {
                    self.camera_lag_measured(now);
                }
                self.camera_reposition.finish_burst();
                self.camera_burst.cancel();
                self.camera_burst_retry = false;
                self.retire_looker();
                crate::flight::event("timing_read_ended", holder, None, Some("kept the marked grip".into())); // i18n: not shown (flight recorder)
                return frame.map(|f| self.reposition_eased(now, f));
            }
            if decided.is_some() {
                self.camera_lag_measured(now);
            }
            match decided {
                Some(Outcome::Put { held, panel, unit: measured_unit, pictures, by, stereo, at: moment, hand: hand_then, burst, rides }) => {
                    self.retire_looker();
                    let took = self.camera_reposition.took(now);
                    let room_then = hand_then.map_or(panel, |h| super::camera_reckon::then(&h, &panel));
                    self.camera_measures.push(rp::Measure::Put { number, at: moment, held, hand: hand_then, panel, room: room_then, unit: measured_unit, pictures, stereo, took, burst, rides });
                    if held != holder {
                        // The pictures contradict the holder believed: the panel moved with a hand we believed did not hold it, or stayed put while
                        // the hand we believed held it moved (round 3: VRChat may stop saying the camera is held while it still is).
                        super::super::vr_log::line(&format!("camera reposition: {number}: the marks say {rides:?} while the camera was believed {}: measured {}", match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, match held { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                    }
                    // Where it is now: in the hand holding it now (the measure followed the camera into it), or where it lies.
                    let room = match held {
                        Some(h) => hands[h].map(|pose| super::camera_reckon::then(&pose, &panel)),
                        None => Some(panel),
                    };
                    let plane = frozen.map(|(p, _)| p).or(frame);
                    if burst {
                        let off = room.zip(plane).map(|(r, p)| (rp::apart_m(&r, &p) * 1000.0, rp::turned_deg(&r, &p)));
                        super::super::vr_log::line(&format!("camera reposition: burst {number} measured by {by:?}, {pictures} pictures agreeing ({stereo} by both eyes), the tools {off:?} (mm, °) off, given to the ride")); // i18n: not shown (diagnostics)
                    } else if let (Some(room), Some(plane)) = (room, plane) {
                        let (by_m, deg) = (rp::apart_m(&room, &plane), rp::turned_deg(&room, &plane));
                        // Exactly there, at its measured width. Nothing is kept for the avatar's next openings: what drifted since this
                        // opening is not where the camera opens (the sandbox, 2026-12-05: kept, an injected drift became the next opening's).
                        self.camera_reckon.shift([0.0; 3], Some(rp::width_m(measured_unit)));
                        self.camera_reckon.put(held, room, held.and_then(|h| hands[h]));
                        if by == rp::Method::Marks {
                            self.camera_measuring.located_by_marks(self.camera_reckon.changed_at());
                        }
                        self.camera_resync.repositioned();
                        self.camera_blend = None;
                        self.camera_measuring.measured = true;
                        self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&room), &plane), rp::EASE));
                        self.camera_reposition.done(now, by_m, deg, by);
                        let cost = self.camera_reposition_cost.take();
                        super::super::vr_log::line(&format!("camera reposition: press {number} put on VRChat's panel by {by:?}, {:.1} mm and {:.2}° from where the tools were, {pictures} pictures agreeing ({stereo} by both eyes), in {} ms, width {:.1} mm, held {held:?}; put at {:?}, x {:?}, z {:?}", by_m * 1000.0, deg, took.as_millis(), rp::width_m(measured_unit) * 1000.0, [room.m[0][3], room.m[1][3], room.m[2][3]], [room.m[0][0], room.m[1][0], room.m[2][0]], [room.m[0][2], room.m[1][2], room.m[2][2]])); // i18n: not shown (diagnostics)
                        if sandbox {
                            let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "press": number, "by_mm": by_m * 1000.0, "deg": deg, "pictures": pictures, "stereo": stereo, "ms": took.as_millis() as u64, "held": held, "before": plane.m, "after": room.m, "width_m": rp::width_m(measured_unit), "method": format!("{by:?}"), "look_ms": cost });
                            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-reposition.jsonl")) {
                                use std::io::Write;
                                let _ = writeln!(file, "{line}");
                            }
                        }
                    } else {
                        // Measured, but the hand holding it now is not tracked: nothing moved, and the line does not say it did.
                        self.camera_reposition.say_missed(now, rp::Missed::NotFound);
                        super::super::vr_log::line(&format!("camera reposition: press {number} measured, but the holding hand is not tracked now: nothing moved")); // i18n: not shown (diagnostics)
                    }
                }
                Some(Outcome::Missed(why)) => {
                    let (cost, looks) = self.camera_looker.as_ref().map(|l| l.cost()).unwrap_or_default();
                    let seen = self.camera_reposition.looks;
                    // What the line says, from what the looks saw and what VRChat says now (its Local User echo may have come during the press).
                    let why = match why {
                        rp::Missed::NotFound if self.camera_local_user == Some(false) => rp::Missed::LocalHidden,
                        // "Not drawn" (update the avatar) only when the pictures show VRChat's panel itself, uncovered where our markers say, with Local
                        // User known on and the avatar said to have the marks: else it is a camera out of view or covered (Astra 2026-12-06).
                        rp::Missed::NotFound if self.camera_worn_marks_said == Some(true) && self.camera_local_user == Some(true) && seen.markers_all > 0 && seen.panel_seen > 0 && seen.marks_any == 0 => rp::Missed::NotDrawn,
                        other => other,
                    };
                    let burst = was_burst;
                    if !burst {
                        self.camera_reposition.say_missed(now, why);
                        // The flight record of a press that missed: its last failed look's eye crops and geometry.
                        if let Some(looker) = self.camera_looker.as_ref() {
                            let stem = format!("{}-reposition-{number}", crate::controller::unix_ms());
                            if looker.write_failed(&orbiters_core::paths::logs_dir().join("flight"), &stem) {
                                super::super::vr_log::line(&format!("camera reposition: press {number}'s last failed look being written as flight/{stem}")); // i18n: not shown (diagnostics)
                            } else {
                                super::super::vr_log::line(&format!("camera reposition: press {number} left no failed look to keep (every look measured; the measures were left aside or disagreed)")); // i18n: not shown (diagnostics)
                            }
                        }
                    }
                    if self.camera_reposition.waited_for_grip() {
                        self.camera_retry_in_view = true;
                    }
                    self.camera_measures.push(rp::Measure::Missed { number, why, burst });
                    super::super::vr_log::line(&format!("camera reposition: {number}: {looks} looks, each read in {:.0} ms, found in {:.1} ms, solved in {:.1} ms on average; seen {seen:?}", cost[0], cost[1], cost[2])); // i18n: not shown (diagnostics)
                    self.retire_looker();
                    crate::flight::event("reposition_missed", None, None, Some(format!("{why:?} after {} ms", self.camera_reposition.took(now).as_millis()))); // i18n: not shown (a record's field)
                    super::super::vr_log::line(&format!("camera reposition: nothing put ({why:?}) after {} ms", self.camera_reposition.took(now).as_millis())); // i18n: not shown (diagnostics)
                }
                None => {}
            }
            let keep_from = self.camera_measures.len().saturating_sub(16);
            self.camera_measures.drain(..keep_from);
            // Our markers up: everything stays where it was frozen. Else the tools ride as they do, onto the panel once put.
            if let Some((plane, _)) = self.camera_reposition.frozen() {
                rp::PATTERN_UP.store(true, std::sync::atomic::Ordering::Relaxed);
                return Some(plane);
            }
            rp::PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
            if decided.is_some() || self.camera_reposition.is_measuring() {
                return self.camera_reckon.where_now(hands).or(frame).map(|f| self.reposition_eased(now, f));
            }
        }
        rp::PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
        // Kept on the panel by N4N0's marks while the camera's Translate or QR code page is up.
        let keeping = (self.camera_keep_wanted || self.camera_keep_lab) && marks && frame.is_some() && eyes_now.is_some();
        if keeping != self.camera_keeping {
            self.camera_keeping = keeping;
            self.camera_keeper.clear();
            self.retire_looker();
            if keeping {
                if let Ok(compositor) = steamvr.compositor() {
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
                }
            }
            super::super::vr_log::line(&format!("camera reposition: {} by N4N0's marks", if keeping { "kept on VRChat's panel" } else { "no longer kept" })); // i18n: not shown (diagnostics)
        }
        // The keeper's reader stopped (its graphics device lost, say) while keeping is wanted: started again, at most every 2 s doubling to
        // 30 s (Astra 2026-12-06: a reader that failed once left Translate uncorrected until the mode was turned off and on).
        if keeping && self.camera_looker.as_ref().is_none_or(|l| l.finished()) {
            let (next, wait) = self.camera_looker_retry;
            if next.is_none_or(|t| now >= t) {
                self.retire_looker();
                if let Ok(compositor) = steamvr.compositor() {
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.dxgi_adapter_index(), None));
                }
                let wait = if next.is_none() { Duration::from_secs(2) } else { (wait * 2).min(Duration::from_secs(30)) };
                self.camera_looker_retry = (Some(now + wait), wait);
                super::super::vr_log::line(&format!("camera keeper: its reader had stopped: started again (next try in {} s at the soonest)", wait.as_secs())); // i18n: not shown (diagnostics)
            }
        } else if !keeping {
            self.camera_looker_retry = (None, Duration::ZERO);
        }
        if let (true, Some(at), Some(eyes)) = (keeping, frame, eyes_now) {
            let unit = self.camera_reckon.unit();
            let held = self.camera_reckon.held_hand();
            // Without our markers the eye is SteamVR's for the picture's frame: only while the head turns slowly.
            let hold = self.camera_reposition.head_turning().is_none_or(|deg_s| deg_s > rp::KEEP_STILL_DEG_S);
            if let Some(looker) = self.camera_looker.as_ref() {
                looker.aim(rp::Aim { markers: None, believed: Some((at, unit)), eyes, eye_to_head, mirrors, width_m: rp::width_m(unit), every: rp::KEEP_EVERY, hold, wide: false, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                for look in looker.take() {
                    let kept = look.result.and_then(|m| self.camera_reposition.kept_measure(&mut self.camera_keeper, now, &m, held));
                    let tally = &mut self.camera_keep_tally;
                    match kept {
                        Ok(()) => tally.0 += 1,
                        Err(why) => {
                            tally.1 += 1;
                            tally.2 = Some(why);
                        }
                    }
                }
                // The flight recorder: what the keeper saw, every 2 s.
                if self.camera_keep_logged.due(Duration::from_secs(2)) {
                    let (cost, n) = looker.cost();
                    let (ok, not, why) = std::mem::take(&mut self.camera_keep_tally);
                    super::super::vr_log::line(&format!("camera keeper: {ok} measures kept, {not} not ({why:?}), held {held:?}, head turning {:?}°/s, looks read in {:.0} ms and found in {:.1} ms ({n})", self.camera_reposition.head_turning(), cost[0], cost[1])); // i18n: not shown (diagnostics)
                }
            }
            let hand = held.and_then(|h| hands[h]);
            let copy = match (held, hand) {
                (Some(_), Some(hand)) => Some(super::camera_reckon::then(&super::camera_reckon::undone(&hand), &at)),
                (Some(_), None) => None,
                (None, _) => Some(at),
            };
            let decided = copy.map(|copy| self.camera_keeper.decide_grip(now, &copy, unit, held, &self.camera_lag));
            if let Some((stereo, odd)) = self.camera_keeper.told.take() {
                self.camera_reposition.told(stereo, odd);
            }
            if let Some(Some((panel, kept_unit, by, stereo, to))) = decided {
                let believed = held;
                let (held, hand) = (to, to.and_then(|h| hands[h]));
                if held.is_some() && hand.is_none() {
                    self.camera_keep_tally.1 += 1;
                    self.camera_keep_tally.2 = Some("a put asked for, but the hand the marks say holds it is not tracked: not put"); // i18n: not shown (diagnostics)
                    return frame.map(|f| self.reposition_eased(now, f));
                }
                if to != believed {
                    super::super::vr_log::line(&format!("camera keeper: the marks say the panel is {} while it was believed {}: kept there", match to { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, match believed { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                }
                self.camera_keeper.applied();
                let room = hand.map_or(panel, |hand| super::camera_reckon::then(&hand, &panel));
                let (by_m, deg) = (rp::apart_m(&room, &at), rp::turned_deg(&room, &at));
                // Most measures by both eyes: their width too (one eye's is the width believed; Astra 2026-12-06: the kept unit was dropped).
                if stereo {
                    self.camera_reckon.shift([0.0; 3], Some(rp::width_m(kept_unit)));
                }
                self.camera_reckon.put(held, room, hand);
                if by == rp::Method::Marks {
                    self.camera_measuring.located_by_marks(self.camera_reckon.changed_at());
                }
                self.camera_resync.repositioned();
                self.camera_blend = None;
                self.camera_measuring.measured = true;
                self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&room), &at), rp::KEEP_EASE));
                super::super::vr_log::line(&format!("camera keeper: put back on VRChat's panel by {by:?}, {:.1} mm and {:.2}° off ({} puts)", by_m * 1000.0, deg, self.camera_keeper.puts)); // i18n: not shown (diagnostics)
                crate::flight::event("keeper_put", held, Some(by_m), Some(format!("{deg:.2} deg by {by:?}"))); // i18n: not shown (a record's field)
                if sandbox {
                    let line = serde_json::json!({ "ns": orbiters_core::clock::now_ns(), "kept": true, "by_mm": by_m * 1000.0, "deg": deg, "held": held, "before": at.m, "after": room.m, "method": format!("{by:?}"), "look_ms": self.camera_looker.as_ref().map(|l| l.cost()) });
                    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-reposition.jsonl")) {
                        use std::io::Write;
                        let _ = writeln!(file, "{line}");
                    }
                }
                return Some(self.reposition_eased(now, room));
            }
        }
        frame.map(|f| self.reposition_eased(now, f))
    }

    /// The tools eased from where they were onto what Reposition measured, over the ease's time ([`super::camera_reposition::EASE`] after a press,
    /// [`super::camera_reposition::KEEP_EASE`] when kept).
    fn reposition_eased(&mut self, now: Instant, frame: Matrix34) -> Matrix34 {
        let Some((at, before, over)) = self.camera_reposition_ease else { return frame };
        let left = 1.0 - now.saturating_duration_since(at).as_secs_f32() / over.as_secs_f32();
        if left <= 0.0 {
            self.camera_reposition_ease = None;
            return frame;
        }
        super::camera_reposition::eased(&frame, &before, left)
    }

    /// `camera-follow` (b1207/camera-follow-2): asks for a burst measure of VRChat's camera panel, at a take, a pass or a re-take. Safe to call
    /// as often as wanted: one runs at a time (asked while one runs, that one answers), it shows nothing of ours and moves nothing, and the
    /// avatar's marks flash only while it measures (about 0.1 to 0.3 s, 0.9 s at most). The answer comes through [`Self::take_camera_measures`].
    #[allow(dead_code)]
    pub(crate) fn ask_camera_measure(&mut self) {
        self.camera_burst_wanted = true;
    }

    /// Every press's and burst's result since the last call (oldest first): the panel in the hand that held it at its picture's moment, that
    /// hand's pose then and the moment, or why nothing was measured.
    #[allow(dead_code)]
    pub(crate) fn take_camera_measures(&mut self) -> Vec<super::camera_reposition::Measure> {
        std::mem::take(&mut self.camera_measures)
    }

    /// A press's (or the keeper's) reader stops; it is joined once finished (or at teardown).
    fn retire_looker(&mut self) {
        if let Some(looker) = self.camera_looker.take() {
            self.camera_reposition_cost = Some(looker.cost());
            looker.stop();
            self.camera_lookers_retired.push(looker);
        }
    }

    /// After each step of the copy: VRChat's own pose of its panel, whenever one came, puts the copy back on it (`camera_reckon::Resync`).
    /// VRChat's world learnt with an offset of the copy's own (where we laid it at the opening, carried since): moved by it and kept for the
    /// avatar, as a sighting would be, unless the person lined the tools up by hand (theirs wins: that offset is kept instead).
    fn camera_resync_turn(&mut self, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &super::camera_reckon::Happened) -> Option<Matrix34> {
        use super::camera_reckon::{camera_pose_since, Resynced};
        let now = Instant::now();
        self.camera_resync.turn(now, frame, hands, grips, happened);
        let mut done = Vec::new();
        if let Some((ns, pose, options)) = camera_pose_since(self.camera_pose_seen_ns) {
            self.camera_pose_seen_ns = ns;
            let received = now.checked_sub(Duration::from_nanos(orbiters_core::clock::now_ns().saturating_sub(ns))).unwrap_or(now);
            crate::flight::event("vrchat_pose_used", None, Some(now.saturating_duration_since(received).as_secs_f32() * 1000.0), Some(format!("{pose:?} smooth {:?} level {:?}", options.smooth, options.level))); // i18n: not shown (a record's field)
            self.camera_holder.heard(received, super::camera_reckon::unity_pose(pose), options.level, options.smooth);
            // Plain poses only (Smooth Movement and Auto Level both said off) time VRChat's turn (Astra, round 4: they were not passed).
            let plain = options.smooth == Some(false) && options.level == Some(false);
            self.camera_lag.heard(received, super::camera_reckon::unity_pose(pose), self.camera_reckon.held_hand(), self.camera_resync.moving_now(now), plain);
            done.extend(self.camera_resync.heard(received, pose, options, &mut self.camera_reckon));
        }
        done.extend(self.camera_resync.settle(now, &mut self.camera_reckon));
        // i18n: not shown (a record's fields)
        for what in &done {
            let (name, by, hand) = match *what {
                Resynced::Agreed => continue,
                Resynced::Learnt { residual_m, .. } => ("learnt", Some(residual_m), None),
                Resynced::Put { held, by_m } => ("put", Some(by_m), held),
                Resynced::Settled { by_m } => ("settled", Some(by_m), None),
                Resynced::WorldMoved => ("world_moved", None, None),
                Resynced::Silence => ("silence", None, None),
            };
            crate::flight::event(name, hand, by, None);
        }
        let world = self.camera_resync.world.as_ref().map(|w| format!("yaw {:.2}° scale {:.4} at {:?}", w.yaw.to_degrees(), w.scale, w.at)); // i18n: not shown (a record's field)
        if world != self.flight_world {
            crate::flight::event("world", None, None, world.clone()); // i18n: not shown (a record's field)
            self.flight_world = world;
        }
        // The flight record: the first refused world, then each time as many again have been (a held camera refuses one per pose).
        let (refused, said) = (self.camera_resync.unlearnt, self.camera_resync_unlearnt_said);
        if refused > said && (said == 0 || refused >= said * 2) {
            self.camera_resync_unlearnt_said = refused;
            if let Some((why, by_m, places)) = self.camera_resync.unlearnt_last {
                super::super::vr_log::line(&format!("camera resync: VRChat's world not learnt ({why}): it would have moved the copy {:.0} mm; the copy at {places} place(s) {:.0} cm apart; {refused} refused so far", by_m * 1000.0, super::camera_reckon::PLACE_APART_M * 100.0)); // i18n: not shown (diagnostics)
            }
        }
        let mut moved = false;
        for what in done {
            match what {
                Resynced::Agreed => {}
                Resynced::Learnt { offset, residual_m } => {
                    let by = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
                    super::super::vr_log::line(&format!("camera resync: VRChat's world learnt ({:.1} mm residual); the copy is {:?} mm from VRChat's panel in its frame", residual_m * 1000.0, offset.map(|v| (v * 1000.0).round()))); // i18n: not shown (diagnostics)
                    if by >= super::camera_reckon::CORRECTION_DEADBAND_M {
                        if self.camera_measuring.by_person {
                            self.camera_resync.keep_offset(offset);
                        } else {
                            self.camera_reckon.shift(offset, None);
                            self.camera_resync.shifted();
                            self.keep_camera_fit(false);
                            moved = true;
                        }
                    }
                }
                Resynced::Put { held, by_m } => {
                    super::super::vr_log::line(&format!("camera resync: put on VRChat's panel, {:.0} mm away, {}", by_m * 1000.0, match held { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" })); // i18n: not shown (diagnostics)
                    moved = true;
                }
                Resynced::Settled { by_m } => {
                    if by_m > 0.003 {
                        super::super::vr_log::line(&format!("camera resync: settled on VRChat's panel, {:.1} mm away", by_m * 1000.0)); // i18n: not shown (diagnostics)
                    }
                    moved = true;
                }
                Resynced::WorldMoved => {}
                Resynced::Silence => {
                    super::super::vr_log::line("camera resync: carried, and VRChat said nothing: its panel lies where it last said"); // i18n: not shown (diagnostics)
                    moved = true;
                }
            }
        }
        let now_frame = if moved { self.camera_reckon.where_now(hands) } else { frame };
        // A put of a centimetre or more slides over CAMERA_BLEND rather than jumping in one frame (batch 1201 G round 3): in a headset a
        // single-frame jump of something held is a pop the eye catches; a 50 ms slide reads as catching up, for 25 mm·ms more error.
        if moved {
            if let (Some(before), Some(after)) = (frame, now_frame) {
                let by: [f32; 3] = std::array::from_fn(|i| before.m[i][3] - after.m[i][3]);
                if (by[0] * by[0] + by[1] * by[1] + by[2] * by[2]).sqrt() >= 0.01 {
                    self.camera_blend = Some((now, by));
                }
            }
        }
        self.resync_eased(now, now_frame)
    }

    fn resync_eased(&mut self, now: Instant, frame: Option<Matrix34>) -> Option<Matrix34> {
        let left = self.camera_blend.map(|(at, by)| (1.0 - now.saturating_duration_since(at).as_secs_f32() / CAMERA_BLEND.as_secs_f32(), by));
        match (frame, left) {
            (Some(mut f), Some((share, by))) if share > 0.0 => {
                for i in 0..3 {
                    f.m[i][3] += by[i] * share;
                }
                Some(f)
            }
            _ => {
                self.camera_blend = None;
                frame
            }
        }
    }

    /// Each new sighting with both eyes measures how far VRChat's panel is from where the reckoning has it, lying or held (batch 1129 J); two that
    /// agree correct it, and the opening they imply is kept for the next openings of the avatar worn. Not while the person lines it up; over what
    /// the person lined up only compared (round 2: theirs wins until they reset it), and an opening where it is off is counted for Settings.
    fn camera_measure(&mut self) {
        let Some(seen) = self.camera_stereo_sighting.take() else { return };
        let m = &self.camera_measuring;
        if m.opened.is_none_or(|opened| seen.at <= opened) || self.camera_lining {
            return;
        }
        if m.by_person {
            let counted = m.disagreement_counted;
            if let Ok(Some(offset)) = self.camera_measuring.correcting.observe(&mut self.camera_reckon, &seen) {
                let by = offset.by.iter().map(|v| v * v).sum::<f32>().sqrt();
                if by > super::camera_reckon::DISAGREE_M && !counted {
                    use super::camera_reckon::Fits;
                    self.camera_measuring.disagreement_counted = true;
                    let mut fits = Fits::load();
                    fits.disagreed(self.camera_measuring.avatar.as_deref(), by);
                    fits.save();
                    super::super::vr_log::line(&format!("camera reckon: the picture sees VRChat's panel {:.0} mm from the person's lining up; theirs is kept", by * 1000.0)); // i18n: not shown (diagnostics)
                }
            }
            return;
        }
        let laid = self.camera_reckon.lying();
        match self.camera_measuring.correcting.sighting(&mut self.camera_reckon, &seen) {
            Err(why) => {
                if self.camera_reckon_logged.due(Duration::from_millis(500)) {
                    super::super::vr_log::line(&format!("camera reckon: a sighting left aside: {why}")); // i18n: not shown (diagnostics)
                }
            }
            Ok(None) => {}
            Ok(Some(offset)) => {
                super::super::vr_log::line(&format!("camera reckon: corrected by the picture: {:?} mm (its right, up, towards the eyes), {:.3} m wide; held {:?}, lying before {:?}", offset.by.map(|v| (v * 1000.0).round()), offset.width_m, self.camera_reckon.held_hand(), laid.is_some())); // i18n: not shown (diagnostics)
                self.camera_measuring.measured = true;
                self.keep_camera_fit(false);
            }
        }
    }

    /// The person reset their lining up (`forget`: from the tools; the window's Settings forgot it already): laid again by what was measured for
    /// the avatar worn (or the guess), at once, held or not.
    fn reset_camera_line_up(&mut self, forget: bool, sandbox: bool) {
        use super::camera_reckon::Fits;
        let mut fits = Fits::load();
        if forget && fits.forget_person(self.camera_measuring.avatar.as_deref()) {
            fits.save();
        }
        let m = &self.camera_measuring;
        let fit = fits.measured_for(m.avatar.as_deref()).map_or(guess_fit(sandbox), |(fit, _)| fit);
        if let (Some(head), Some(wrist)) = (m.head, m.wrist) {
            self.camera_reckon.relay(fit.opening(&head, &wrist), fit);
        }
        self.camera_measuring.by_person = false;
        self.camera_measuring.disagreement_counted = false;
        self.camera_measuring.correcting = Default::default();
        super::super::vr_log::line(&format!("camera reckon: the person's lining up reset; laid by {fit:?}")); // i18n: not shown (diagnostics)
    }

    /// What the window's Settings asked through the fits' file, read again only when it changed: a lining up to begin here, or the person's
    /// lining up forgotten there.
    fn camera_window_asked(&mut self, sandbox: bool) {
        use super::camera_reckon::Fits;
        let changed = Fits::changed_since();
        if changed == self.camera_fits_seen {
            return;
        }
        self.camera_fits_seen = changed;
        let mut fits = Fits::load();
        if fits.line_up_asked {
            fits.line_up_asked = false;
            fits.save();
            self.camera_fits_seen = Fits::changed_since();
            self.panels.start_line_up();
            super::super::vr_log::line("camera reckon: lining up asked from the window"); // i18n: not shown (diagnostics)
        }
        let avatar = self.camera_measuring.avatar.clone();
        if self.camera_measuring.by_person && avatar.as_deref().is_some_and(|id| !fits.people.contains_key(id)) {
            self.reset_camera_line_up(false, sandbox);
        }
    }

    /// Where the panel really opened, as corrected, kept for the next openings of the avatar worn (`by_person`: the person lined it up).
    fn keep_camera_fit(&mut self, by_person: bool) {
        use super::camera_reckon::Fits;
        let Some(fit) = self.camera_reckon.fit_now().map(|fit| super::camera_reckon::Fit { by_person, ..fit }) else {
            super::super::vr_log::line("camera reckon: corrected for this opening only: the controller laid it (VRChat said nothing of its wrist)"); // i18n: not shown (diagnostics)
            return;
        };
        let mut fits = Fits::load();
        fits.keep(self.camera_measuring.avatar.as_deref(), fit);
        fits.save();
        super::super::vr_log::line(&format!("camera reckon: kept for {}: {fit:?}", if self.camera_measuring.avatar.is_some() { "the avatar worn" } else { "any avatar (none said)" })); // i18n: not shown (diagnostics)
    }

    /// Where VRChat's camera panel is now, while it is being watched and was seen.
    /// `truth`: only the sandbox's ground truth for the reckoning (the person did not turn the picture on): every look searches the picture
    /// afresh, guided by nothing this tracking believes, so a wrong belief of its own cannot keep it from finding the panel again.
    fn camera_turn(&mut self, steamvr: &vr::Client, actions: &Actions, input_read: bool, prediction: f32, now: Instant, dt: f32, truth: bool) -> Option<Plane> {
        let watch = self.camera_watch.as_ref()?;
        let sampled=Instant::now();
        let mut poses = [Pose::default(); MAX_DEVICES];
        steamvr.predicted_poses(Universe::Standing, prediction, &mut poses);
        let device = |role| steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid).map(|d| (d,poses[d as usize].device_to_absolute));
        let hand_devices=[device(ControllerRole::LeftHand),device(ControllerRole::RightHand)];
        let hands=hand_devices.map(|hand|hand.map(|(_,pose)|pose));
        // Opening is a state signal, not a panel transform. Never submit a cached
        // or head-relative guess while waiting for an actual camera observation.
        if poses[0].pose_is_valid {
            // Where the head will be `prediction` from now, which is when this pose is for.
            self.camera_heads.push_back((sampled + Duration::from_secs_f32(prediction.max(0.0)), poses[0].device_to_absolute,hands));
            while self.camera_heads.len() > 180 {
                self.camera_heads.pop_front();
            }
        }
        let raw_grips=if input_read {actions.grab_states(steamvr)} else {[None;2]};
        let observed_grips=self.camera_follow.grip_samples(raw_grips);
        if let Some((baseline,size,mirror,eye))=self.camera_exclusion.first() {
            self.camera_follow.begin_image_grab(baseline,*size,*mirror,eye,hands,observed_grips);
        }
        let scene_hands=self.camera_follow.scene_age().and_then(|age| {
            let at=(sampled+Duration::from_secs_f32(prediction.max(0.0))).checked_sub(Duration::from_secs_f32(age))?;
            self.camera_heads.iter().min_by_key(|(t, ..)|if *t>at {*t-at} else {at-*t}).map(|(_,_,h)|*h)
        }).unwrap_or(hands);
        let scene_hands=std::array::from_fn(|i|hands[i].and(scene_hands[i]));
        let hint=self.camera_exclusion.first().and_then(|(_,size,mirror,_)|poses[0].pose_is_valid.then(|| self.camera_follow.search_hint(*size,*mirror,&space::compose(&poses[0].device_to_absolute,&steamvr.eye_to_head(vr::compositor::Eye::Left)),scene_hands)).flatten());
        let record_hint=self.camera_follow.panel_in_hands(scene_hands).and_then(|(frame,unit)| {
            let mut placed=zones::in_units(Zone::CameraRecord);
            if self.camera_side==camera_track::Side::Right {placed=placed.mirrored();}
            camera_column_out(std::slice::from_mut(&mut placed),self.camera_clearance,self.camera_side==camera_track::Side::Right);
            let quad=Plane{frame,unit}.camera_quad(&placed);
            let eye=space::compose(&poses[0].device_to_absolute,&steamvr.eye_to_head(vr::compositor::Eye::Left));
            let inverse=space::inverse(&eye);
            let v=space::compose(&inverse,&quad.transform);
            if v.m[2][3]>=-0.0001{return None;}
            let mirror=camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Left));
            let size=self.camera_exclusion.first()?.1;
            let tangent=[v.m[0][3]/-v.m[2][3],-v.m[1][3]/-v.m[2][3]];
            let pixel=std::array::from_fn(|i|(tangent[i]-mirror.from[i])/mirror.spans[i]*size[i]);
            let radius=(quad.width/-v.m[2][3]/mirror.spans[0]*size[0]*1.5).max(32.);
            Some((pixel,radius))
        });
        if truth { watch.guide(None,None); } else { watch.guide(hint,record_hint); }
        let taken=watch.take();
        if taken.is_some_and(|seen|seen.at<self.camera_epoch) { self.camera_verdicts.before_reset+=1; }
        if let Some(seen) = taken.filter(|seen|seen.at>=self.camera_epoch) {
            let age = if seen.source == Source::Eye { self.tune.camera_eye_age_ms } else { self.tune.camera_window_age_ms };
            let then = seen.at.checked_sub(Duration::from_secs_f32(age.max(0.0) / 1000.0)).unwrap_or(seen.at);
            let sample = self.camera_heads.iter().min_by_key(|(at, ..)| if *at > then { *at - then } else { then - *at }).map(|(_, h,hands)| (*h,*hands));
            if sample.is_none() { self.camera_verdicts.no_head+=1; }
            if let Some((head,captured_hands)) = sample {
                let eye_on_head = steamvr.eye_to_head(vr::compositor::Eye::Left);
                let raw = steamvr.projection_raw(vr::compositor::Eye::Left);
                let whole = camera_track::Mirror::whole_eye(raw);
                let mirror = match seen.source {
                    Source::Eye => whole,
                    Source::Window => camera_track::Mirror::window(raw, seen.size[0] / seen.size[1].max(1.0), self.tune.camera_window_share, self.tune.camera_window_moved),
                };
                // On the side with room in the eye's whole view, a little within it.
                let tangent_of = |u: [f32; 2]| {
                    let p = seen.found.at(u);
                    mirror.tangent(p[0] / seen.size[0], p[1] / seen.size[1])
                };
                let sides = camera_track::eye_sides(raw);
                let within = (sides[1] - sides[0]) * CAMERA_VIEW_MARGIN;
                let mut side=self.camera_side;
                if self.camera_seen.is_none() {
                    side = camera_track::side_with_room(tangent_of, [sides[0] + within, sides[1] - within, sides[2], sides[3]], side);
                }
                if !camera_track::side_projects(&seen.found,side) {
                    side = if side == camera_track::Side::Left { camera_track::Side::Right } else { camera_track::Side::Left };
                }
                let image_eye=space::compose(&head,&eye_on_head);
                let samples:Vec<_>=self.camera_heads.iter().filter_map(|(at,_,hands)|seen.at.checked_duration_since(*at).filter(|age|*age<=Duration::from_millis(200)).map(|age|(age.as_secs_f32(),*hands))).collect();
                if let Some(record)=seen.record {let still=self.camera_follow.record_still(&samples);self.camera_follow.calibrate_record(record,seen.size,mirror,&image_eye,captured_hands,still);}
                let matching=self.camera_follow.match_image_hands(&seen.found,seen.size,mirror,&image_eye,&samples);
                let captured_hands=matching.map(|(_,hands)|hands).unwrap_or(captured_hands);
                if let Some((age,record))=matching.map(|(age,_)|age).zip(seen.record) {
                    self.camera_follow.composited_clock(age,seen.found.x,record,seen.size,mirror,&image_eye,&samples,seen.at);
                }
                // Once a second: thirty lines a second rotated vr-test.log within a minute and lost the sandbox's evidence (camera3/m3).
                if crate::steamvr_start::sandbox_test_app() && self.camera_clock_logged.due(Duration::from_secs(1)) {
                    super::super::vr_log::line(&format!("camera compositor clock: ns={}, record {:?}, native_age {:?}, calibrated {}, delay {:?}",orbiters_core::clock::now_ns(),seen.record,matching.map(|(age,_)|age),self.camera_follow.record_ready(),self.camera_follow.scene_age())); // i18n: not shown (sandbox diagnostics)
                }
                if let Some(hand)=self.camera_follow.observe_image_grab(&seen.found,seen.size,mirror,&space::compose(&head,&eye_on_head),captured_hands,observed_grips) {
                    super::super::vr_log::line(&format!("camera grab verified by projected glyph motion: hand {hand}")); // i18n: not shown (diagnostics)
                }
                let _ = whole;
                let right_mirror=camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right));
                let right_on_head=steamvr.eye_to_head(vr::compositor::Eye::Right);
                let left_view=camera_track::EyeView{found:seen.found,size:seen.size,mirror,on_head:eye_on_head};
                let right_view=seen.right.map(|right|camera_track::EyeView{found:right.found,size:right.size,mirror:right_mirror,on_head:right_on_head});
                let verdict=camera_track::accept_sighting(&left_view,right_view.as_ref(),&head,self.camera_measured_width,self.tune.camera_panel_m,side);
                self.camera_verdicts.verdict(&verdict,seen.found.perspective.is_some());
                if let Ok(accepted) = verdict.accepted {
                let (frame,unit,stereo)=(accepted.frame,accepted.unit,accepted.stereo_rms);
                self.camera_side=accepted.side;
                if accepted.width_from==camera_track::WidthFrom::Stereo {
                    self.camera_measured_width=Some(unit*camera_track::PANEL_SIZE[0]);
                    self.camera_stereo_at=Some(now);
                }
                let gap = accepted.clearance*unit;
                self.camera_clearance=accepted.clearance;
                let depth=-(0..3).map(|i| head.m[i][2]*(frame.m[i][3]-head.m[i][3])).sum::<f32>();
                if self.camera_looks==0 || self.camera_pose_logged.due(Duration::from_secs(1)) {
                    super::super::vr_log::line(&format!("camera pose: ns={}, captured {:?}, accepted {:?}, depth {}, side {:?}, unit {}, gap {}, width from {:?}, stereo_rms {:?}, stereo not used because {:?}, measured_width {:?}, pose {:?}, landmarks {:?}", orbiters_core::clock::now_ns(), seen.at, now, depth, self.camera_side, unit, gap, accepted.width_from, stereo, verdict.stereo, self.camera_measured_width, frame, seen.found)); // i18n: not shown (diagnostics)
                }
                self.camera_exclusion = vec![(seen.found, seen.size, mirror, space::compose(&head,&eye_on_head))];
                if let Some(right) = seen.right.filter(|_|accepted.width_from==camera_track::WidthFrom::Stereo) { self.camera_exclusion.push((right.found, right.size, camera_track::Mirror::whole_eye(steamvr.projection_raw(vr::compositor::Eye::Right)), space::compose(&head,&steamvr.eye_to_head(vr::compositor::Eye::Right)))); }
                let adopted=if self.camera_looks<=CAMERA_LOOKS_TO_SHOW {
                    self.camera_follow.attach(frame,unit); true
                } else { self.camera_follow.seen_in_hands(frame,unit,captured_hands) };
                self.camera_panel_seen_ns = Some(orbiters_core::clock::now_ns());
                self.camera_seen = Some(now);
                self.camera_sighting = Some((seen.at, frame));
                if accepted.width_from == camera_track::WidthFrom::Stereo {
                    // With the hands as they were when the picture was made: a panel held is compared with the hand then, not now.
                    let still = self.camera_reckon.held_hand().is_none_or(|hand| hand_still(&self.camera_heads, then, hand));
                    self.camera_stereo_sighting = Some(super::camera_reckon::Sighting { at: then, frame, width_m: unit * camera_track::PANEL_SIZE[0], hands: captured_hands, still });
                }

                if self.camera_stereo_recent() {
                    if let Some(hand)=self.camera_follow.observe_grab(frame,unit,captured_hands,observed_grips) {
                        super::super::vr_log::line(&format!("camera grab verified by rigid motion: hand {hand}, grips {observed_grips:?}")); // i18n: not shown (diagnostics)
                    }
                }
                if adopted {
                    self.camera_looks = self.camera_looks.saturating_add(1);
                    self.camera_reopen.remember(frame,unit,self.camera_side,self.camera_clearance,&head,hand_devices,self.camera_follow.held_hand());
                }
                }
            }
        }
        // What tracking knows, and what grabs it. Only while it shows: a grip means nothing to it otherwise.

        // A grip near a viewfinder is not VRChat's grab acknowledgement. Only
        // observed rigid motion binds a hand; thereafter raw grips release it.
        let grips = if self.camera_follow.is_held() { observed_grips } else { [false; 2] };
        let was_held=self.camera_follow.held_hand();
        let scene_hands=self.camera_follow.scene_age().and_then(|age| {
            let at=(sampled+Duration::from_secs_f32(prediction.max(0.0))).checked_sub(Duration::from_secs_f32(age))?;
            self.camera_heads.iter().min_by_key(|(t, ..)|if *t>at {*t-at} else {at-*t}).map(|(_,_,h)|*h)
        }).unwrap_or(hands);
        let scene_hands=std::array::from_fn(|i|hands[i].and(scene_hands[i]));
        let mut placed = self.camera_follow.step(dt, scene_hands, grips, [None;2]);
        if was_held!=self.camera_follow.held_hand() {
            super::super::vr_log::line(&format!("camera hold changed: {:?} to {:?}, input_read {}, raw {:?}, hands valid {:?}",was_held,self.camera_follow.held_hand(),input_read,raw_grips,hands.map(|h|h.is_some()))); // i18n: not shown (diagnostics)
        }
        if let Some(said)=self.camera_verdicts.line() { super::super::vr_log::line(&said); }
        if self.camera_input_logged.due(Duration::from_secs(1)) {
            super::super::vr_log::line(&format!("camera follow: held {:?}, input_read {}, raw {:?}, grips {:?}, looks {}, measured {}, scene_delay {:?}, update_age_ms {}, placed {:?}",self.camera_follow.held_hand(),input_read,raw_grips,grips,self.camera_looks,self.camera_scale_measured(),self.camera_follow.scene_age(),sampled.saturating_duration_since(now).as_secs_f32()*1000.,placed)); // i18n: not shown (diagnostics)
        }
        // While a hand has it, it is known, seen or not.
        if self.camera_follow.is_held() {
            self.camera_seen = Some(now);
        }
        // A dropped camera remains at its measured Standing pose. An image miss
        // is not a camera-close event. OSC open/closed and tracking/world epoch
        // changes retire the attachment; images refine it rather than gate it.
        // Validate unheld display against the observed eyes. A verified holding
        // hand propagates the measured plane; old eye coordinates cannot guard
        // that new position against the panel's previous position.
        if !self.camera_follow.is_held() && !self.camera_exclusion.is_empty() {
            let clear = |frame: &Matrix34, unit| {
                if self.camera_exclusion.len()==2 { camera_track::binocular_clear(&self.camera_exclusion,frame,unit,self.camera_side,self.camera_clearance) }
                else { self.camera_exclusion.iter().all(|(found,size,mirror,eye)|camera_track::column_clear(found,*size,mirror,eye,frame,unit,self.camera_side,self.camera_clearance)) }
            };
            placed = self.camera_follow.safe_display(placed, clear);
        }
        if let Some((frame,unit))=placed.filter(|_|self.camera_panel_seen_ns.is_some() && self.camera_follow.settled() && poses[0].pose_is_valid) {
            self.camera_reopen.remember(frame,unit,self.camera_side,self.camera_clearance,&poses[0].device_to_absolute,hand_devices,self.camera_follow.held_hand());
        }
        if self.camera_looks < CAMERA_LOOKS_TO_SHOW {
            return None;
        }
        placed.map(|(frame, unit)| {
            self.camera_follow.record_submission(frame,unit,Instant::now());
            if !truth { publish_camera_panel(&frame, unit, None); }
            Plane { frame, unit }
        })
    }
}

/// How long a put of the copy of a centimetre or more slides in (`camera_resync_turn`).
const CAMERA_BLEND: Duration = Duration::from_millis(50);

/// What lays VRChat's panel before anything was measured: the sandbox's fit in the sandbox, a headset's ([`super::camera_reckon::HEADSET_NUDGE_M`]) elsewhere.
fn guess_fit(sandbox: bool) -> super::camera_reckon::Fit {
    if sandbox { super::camera_reckon::Fit::SANDBOX } else { super::camera_reckon::Fit::HEADSET }
}

/// Where a press on the corners while lining up resizes: near a corner (in the panel's units from its middle, y down), the opposite corner, which
/// stays; elsewhere nothing (the press moves them all).
fn line_up_corner(spot: [f32; 2]) -> Option<[f32; 2]> {
    let corner = [zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT, zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT];
    [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
        .into_iter()
        .map(|(x, y): (f32, f32)| [x * corner[0], y * corner[1]])
        .find(|c| (spot[0] - c[0]).hypot(spot[1] - c[1]) <= super::camera_reckon::LINE_UP_CORNER)
        .map(|c| [-c[0], -c[1]])
}

/// Whether `hand` moved less than [`super::camera_reckon::STILL_M`] and [`super::camera_reckon::STILL_DEG`] over the
/// [`super::camera_reckon::STILL_OVER`] up to `at`, as the poses kept each turn say (with none kept then, it is not known still).
fn hand_still(heads: &std::collections::VecDeque<(Instant, Matrix34, [Option<Matrix34>; 2])>, at: Instant, hand: usize) -> bool {
    use super::camera_reckon::{STILL_DEG, STILL_M, STILL_OVER};
    let from = at.checked_sub(STILL_OVER).unwrap_or(at);
    let poses: Vec<Matrix34> = heads.iter().filter(|(t, ..)| *t >= from && *t <= at + Duration::from_millis(15)).filter_map(|(_, _, hands)| hands[hand]).collect();
    let Some(last) = poses.last() else { return false };
    poses.iter().all(|pose| {
        let moved = space::length(space::sub(space::position(pose), space::position(last)));
        let trace: f32 = (0..3).map(|c| space::dot(space::axis(pose, c), space::axis(last, c))).sum();
        moved <= STILL_M && ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() <= STILL_DEG
    }) && poses.len() >= 2
}

/// A part's overlay, made the first time it shows. Its order is said to SteamVR and read back into the VR test log: Enzo's IMG2 had a pane of order 0 drawn over the
/// sheet's head (15) and page (16), which only an order by distance does, and the log says what SteamVR took.
/// One SteamVR refused (its slots all taken: `overlay::slots`) is not kept as 0 for good, as it was: it is asked for again a moment later.
/// `short`: set when SteamVR said its slots are all taken (the caller then makes room: [`make_room`]).
fn part_handle(handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, overlay: &vr::Overlay, key: &str, zone: Zone, short: &mut bool) -> vr::OverlayHandle {
    match part_made(handles, refused, overlay, key, zone, Instant::now()) {
        Ok((made, true)) => {
            let _ = overlay.set_flag(made, vr::overlay_flag::IS_PREMULTIPLIED, true);
            let order = SORT_ORDER + u32::from(zone == Zone::Takeover);
            let said = overlay.set_sort_order(made, order);
            super::super::vr_log::line(&format!("overlay {zone:?}: handle {made} sort order {order} set {said:?} read back {:?}", overlay.sort_order(made))); // i18n: not shown (a log's line)
            made
        }
        Ok((made, false)) => made,
        Err(Some(code)) => {
            *short |= code == super::super::slots::LIMIT_EXCEEDED;
            super::super::vr_log::line(&format!("overlay {zone:?}: SteamVR refused it (overlay error {code}); asked again in a moment")); // i18n: not shown (a log's line)
            0
        }
        Err(None) => 0,
    }
}

/// How long a part SteamVR refused waits before it is asked for again.
const REFUSED_WAITS: Duration = Duration::from_secs(1);

/// `zone`'s overlay, and whether it was made now; or SteamVR's refusal (`None`: refused a moment ago, not asked again yet).
fn part_made(
    handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, slots: &dyn super::super::slots::Slots, key: &str, zone: Zone, now: Instant,
) -> Result<(vr::OverlayHandle, bool), Option<i32>> {
    if let Some(h) = handles.get(&zone) {
        return Ok((*h, false));
    }
    if refused.get(&zone).is_some_and(|t| now.saturating_duration_since(*t) < REFUSED_WAITS) {
        return Err(None);
    }
    match super::super::slots::create(slots, &format!("{key}.{zone:?}"), &format!("Orbiters {zone:?}")) { // i18n: not shown (an overlay's name in SteamVR)
        Ok(made) => {
            refused.remove(&zone);
            handles.insert(zone, made);
            Ok((made, true))
        }
        Err(code) => {
            refused.insert(zone, now);
            Err(Some(code))
        }
    }
}

/// SteamVR's slots were all taken when a part that is up asked for one (Enzo, 2026-12-03: the camera's tools never showed, the pointer
/// stopping on buttons that were not there, until N4N0 was restarted; his log had 372 refusals, error 13, while 22 parts of ours, the wheel's,
/// the bloom's, the Quick Menu's, kept their slots hidden). The parts neither up nor seen give theirs back at once, and the refused ones ask
/// again next turn, not a second later. Returns the overlays to let go.
fn make_room(handles: &mut HashMap<Zone, vr::OverlayHandle>, refused: &mut HashMap<Zone, Instant>, up: &[Zone], visible: impl Fn(vr::OverlayHandle) -> bool) -> Vec<vr::OverlayHandle> {
    let gone = hidden_parts(handles, up, visible);
    if !gone.is_empty() {
        refused.clear();
    }
    gone
}

/// Whether SteamVR has an overlay to show part `zone` on (a page shows on its sheet's back). A part refused one is not seen, so no laser
/// stops on it (Enzo, 2026-12-03: the pointer hit the camera's buttons, which were not there).
fn has_overlay(handles: &HashMap<Zone, vr::OverlayHandle>, zone: Zone) -> bool {
    handles.contains_key(&zone) || (zone == Zone::Takeover && handles.contains_key(&Zone::SheetBack))
}

/// The parts whose overlays are neither up (`up`) nor seen: taken out of `handles`, to be let go. Each is made again when it next shows, and
/// a part that comes back is painted whole (`Panel::wake`, a new part), so nothing shows blank.
fn hidden_parts(handles: &mut HashMap<Zone, vr::OverlayHandle>, up: &[Zone], visible: impl Fn(vr::OverlayHandle) -> bool) -> Vec<vr::OverlayHandle> {
    let zones: Vec<Zone> = handles.iter().filter(|(zone, h)| !up.contains(zone) && !visible(**h)).map(|(zone, _)| *zone).collect();
    zones.iter().filter_map(|zone| handles.remove(zone)).collect()
}

/// The pointer's hand this turn from last turn's (`active`), which hands' lasers meet a part (`on`), their triggers now and
/// last turn; and the hand that was the pointer and lets go now off every part, whose up is delivered before another hand
/// takes the pointer (else its release was never seen, OVERLAY-25).
///
/// The other hand pulling its trigger on a part while the pointer's hand holds nothing takes the pointer, and its press is the
/// one delivered (OVL2-1: it was blocked from VRChat and given to nobody). `blocked`: the hands blocked before this turn, as a
/// press must have begun blocked. A hand mid-press is never left.
fn pointer_hand(active: Option<usize>, on: [bool; 2], triggers: [bool; 2], was: [bool; 2], blocked: [bool; 2]) -> (Option<usize>, Option<usize>) {
    if let Some(a) = active.filter(|&a| !triggers[a]) {
        let b = 1 - a;
        if on[b] && triggers[b] && !was[b] && blocked[b] {
            return (Some(b), Some(a).filter(|&a| was[a]));
        }
    }
    if active.is_some_and(|h| on[h] || triggers[h]) {
        return (active, None);
    }
    let let_go = active.filter(|&h| was[h] && !triggers[h]);
    ([1, 0].into_iter().find(|&i| on[i]), let_go)
}

/// After handing the sheet's picture over: whether it is still not shown, the damage `changed` kept in `pending` when it was not.
fn sheet_unshown_after(shown: bool, changed: [u32; 4], pending: &mut Option<[u32; 4]>) -> bool {
    if !shown {
        *pending = Some(pending.map_or(changed, |c| [c[0].min(changed[0]), c[1].min(changed[1]), c[2].max(changed[2]), c[3].max(changed[3])]));
    }
    !shown
}

/// Whether a laser on `zone` may point at and press it: not the sheet while its picture is not shown.
fn sheet_pressable(zone: Zone, sheet_unshown: bool) -> bool {
    !(sheet_unshown && matches!(zone, Zone::SheetBack | Zone::Takeover | Zone::SheetPeek | Zone::SheetCorner))
}

/// Where the `i`-th part of this turn's snapshot goes, and its quad; `None` past the snapshot (never an index out of bounds).
fn placed_at<'a>(quads: &'a [(Quad, Placed)], placing: &[Placing], i: usize) -> Option<(Matrix34, &'a Quad)> {
    let quad = &quads.get(i)?.0;
    let frame = match placing.get(i)? {
        Placing::At(m) => *m,
        Placing::Room => quad.transform,
    };
    Some((frame, quad))
}

/// Where the 3D capture shows small on the Worlds sheet's `hole`, from the parts as they were when `quads` and `placing` were
/// made (`zones`): `None` for a turn whose snapshot has no sheet page yet. A press that opened the sheet later in the same turn
/// made the page one part more than the snapshot, and indexing by the parts of now crashed the overlay (REL-2, 2026-11-13);
/// the next turn has the page.
fn small_place_in(zones: &[Zone], quads: &[(Quad, Placed)], placing: &[Placing], hole: egui::Rect) -> Option<(Matrix34, f32)> {
    let i = zones.iter().position(|z| *z == Zone::Takeover)?;
    let (frame, quad) = placed_at(quads, placing, i)?;
    let (x, y) = ((hole.center().x / 1024.0 - 0.5) * quad.width, (0.5 - hole.center().y / 576.0) * quad.height);
    let there = Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, 0.0]] };
    Some((space::compose(&frame, &there), hole.width() / 1024.0 * quad.width / 2.0 * super::super::worlds::SMALL_FILLS_HOLE))
}

/// The last value told to SteamVR for one property of one overlay, compared bit for bit: telling it the same again changes
/// nothing SteamVR shows, so it is not told (LIGHT-VR-5). A call SteamVR refused is told again next turn, as before.
#[derive(Clone, Copy, Debug)]
struct Told<T>(Option<T>);

impl<T> Default for Told<T> {
    fn default() -> Self {
        Told(None)
    }
}

/// Two values SteamVR would take as the same: equal bit for bit (0.0 and -0.0 differ, as two calls would).
trait Same: Copy {
    fn same(&self, other: &Self) -> bool;
}

impl Same for f32 {
    fn same(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
}

impl Same for bool {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl Same for Matrix34 {
    fn same(&self, other: &Self) -> bool {
        self.m.iter().flatten().zip(other.m.iter().flatten()).all(|(a, b)| a.same(b))
    }
}

impl<T: Same> Told<T> {
    /// Calls `tell` with `value` unless it is what was last told successfully; returns whether it called.
    fn send<E>(&mut self, value: T, tell: impl FnOnce(T) -> Result<(), E>) -> bool {
        if self.0.is_some_and(|last| last.same(&value)) {
            return false;
        }
        self.0 = tell(value).is_ok().then_some(value);
        true
    }
}

/// What one part's overlay was last told. Shown or hidden is told as the rest is (DOV-27): SteamVR keeps it until this process
/// says otherwise, so it is not asked back each turn (`IsOverlayVisible`, a call into SteamVR's process for each part and each
/// overlay not up, every turn). Nothing else shows or hides these overlays; a show or hide SteamVR refused is told again.
#[derive(Clone, Copy, Debug, Default)]
struct Sent1 {
    handle: vr::OverlayHandle,
    width: Told<f32>,
    alpha: Told<f32>,
    transform: Told<Placement>,
    shown: Told<bool>,
}

/// What each part's overlay was last told, by part. An overlay made anew (a new handle for the part, or one given back and made
/// again, `forget`) starts with nothing told, so everything is told to it.
#[derive(Default)]
struct Sent(HashMap<Zone, Sent1>);

impl Sent {
    fn to(&mut self, zone: Zone, handle: vr::OverlayHandle) -> &mut Sent1 {
        let told = self.0.entry(zone).or_default();
        if told.handle != handle {
            *told = Sent1 { handle, ..Sent1::default() };
        }
        told
    }

    /// `handle` was let go: whatever overlay is made next (whatever handle SteamVR gives it) is told everything.
    fn forget(&mut self, handle: vr::OverlayHandle) {
        self.0.retain(|_, told| told.handle != handle);
    }
}

/// What a part's overlay is to be this turn: hidden, or shown that wide, there, that opaque.
#[derive(Clone, Copy, Debug)]
enum Wanted {
    Hidden,
    /// `device`: placed in that tracked device's frame (it rides it), else in the room.
    Shown { width: f32, transform: Matrix34, alpha: f32, device: Option<u32> },
}

/// Where an overlay was told to be: in the room, or on a tracked device.
#[derive(Clone, Copy, Debug)]
struct Placement {
    device: Option<u32>,
    m: Matrix34,
}

impl Same for Placement {
    fn same(&self, other: &Self) -> bool {
        self.device == other.device && self.m.same(&other.m)
    }
}

/// What [`tell_part`] says to SteamVR: [`vr::Overlay`], or a recorder in tests.
trait Tell {
    fn show(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn hide(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn width(&self, handle: vr::OverlayHandle, width: f32) -> Result<(), i32>;
    fn transform(&self, handle: vr::OverlayHandle, device: Option<u32>, transform: &Matrix34) -> Result<(), i32>;
    fn alpha(&self, handle: vr::OverlayHandle, alpha: f32) -> Result<(), i32>;
}

impl Tell for vr::Overlay<'_> {
    fn show(&self, handle: vr::OverlayHandle) -> Result<(), i32> {
        vr::Overlay::show(self, handle)
    }
    fn hide(&self, handle: vr::OverlayHandle) -> Result<(), i32> {
        vr::Overlay::hide(self, handle)
    }
    fn width(&self, handle: vr::OverlayHandle, width: f32) -> Result<(), i32> {
        self.set_width_in_meters(handle, width)
    }
    fn transform(&self, handle: vr::OverlayHandle, device: Option<u32>, transform: &Matrix34) -> Result<(), i32> {
        match device {
            Some(device) => self.set_transform_device_relative(handle, device, transform),
            None => self.set_transform_absolute(handle, transform),
        }
    }
    fn alpha(&self, handle: vr::OverlayHandle, alpha: f32) -> Result<(), i32> {
        self.set_alpha(handle, alpha)
    }
}

/// Tells every part's overlay what it is to be this turn: `parts` those up now (the sheet's page, in its back's picture, is not one of
/// its own), every other overlay hidden. Returns the parts shown now that were not up before.
fn tell_parts(tell: &dyn Tell, sent: &mut Sent, handles: &HashMap<Zone, vr::OverlayHandle>, parts: impl Iterator<Item = (Zone, Wanted)>) -> Vec<Zone> {
    let mut up = Vec::with_capacity(handles.len());
    let mut shown_now = Vec::new();
    for (zone, wanted) in parts.filter(|(zone, _)| *zone != Zone::Takeover) {
        up.push(zone);
        if let Some(handle) = handles.get(&zone) {
            if tell_part(tell, sent, zone, *handle, wanted) {
                shown_now.push(zone);
            }
        }
    }
    for (zone, handle) in handles {
        if !up.contains(zone) {
            tell_part(tell, sent, *zone, *handle, Wanted::Hidden);
        }
    }
    shown_now
}

/// Tells part `zone`'s overlay `handle` what it is to be, only what differs from what it was last told. Returns whether it was
/// shown now (it was not, or not known to be, up before).
fn tell_part(tell: &dyn Tell, sent: &mut Sent, zone: Zone, handle: vr::OverlayHandle, wanted: Wanted) -> bool {
    let told = sent.to(zone, handle);
    match wanted {
        Wanted::Hidden => {
            told.shown.send(false, |_| tell.hide(handle));
            false
        }
        Wanted::Shown { width, transform, alpha, device } => {
            told.width.send(width, |w| tell.width(handle, w));
            told.transform.send(Placement { device, m: transform }, |t| tell.transform(handle, t.device, &t.m));
            told.alpha.send(alpha, |a| tell.alpha(handle, a));
            told.shown.send(true, |_| tell.show(handle))
        }
    }
}

/// Whether a part's SteamVR overlay is up: it has a picture and is to be seen. A sheet keeps the page it showed until the next page's first picture comes (I-pageflash).
pub(super) fn part_shows(panel: &super::Panel) -> bool {
    panel.painted && panel.shown
}

/// Where a sheet's page lies on its back's picture, in rows from its top: one picture only where they are of one width and the page lies whole inside it.
pub fn page_row(back: &super::Panel, page: &super::Panel) -> Option<u32> {
    let rows_a_unit = back.px[1] as f32 / back.placed.rect.height();
    let top = ((page.placed.rect.top() - back.placed.rect.top()) * rows_a_unit).round();
    let fits = back.px[0] == page.px[0] && (page.placed.rect.left() - back.placed.rect.left()).abs() < 0.01 && top >= 0.0 && top as u32 + page.px[1] <= back.px[1];
    fits.then_some(top as u32)
}

/// The sheet as SteamVR is given it: the back's picture (its head, its foot, its hole) with the page's over it in its place, premultiplied. The back is cut where the page
/// is (a capture's hole) and the page to the back's corners ([`super::panels::page_mask`]): one shape.
#[derive(Default)]
pub struct SheetPicture {
    pub pixels: Vec<u8>,
    complete_pixels: Option<super::page_painter::Pixels>,
    pub px: [u32; 2],
    /// What each part last gave: the back's whole picture, and the page's with where it lies.
    under: Vec<u8>,
    over: Vec<u8>,
    page_px: [u32; 2],
    top: u32,
    /// The page is in it.
    pub(super) page: bool,
    /// The number of the worker's picture its overlay was last handed, with what `changed` still has to be of it; 0 where it shows something else.
    holds: u64,
    /// What changed since it was last shown.
    pub(super) changed: Option<[u32; 4]>,
}

impl SheetPicture {
    pub fn pixels(&self) -> &[u8] { self.complete_pixels.as_ref().map_or(self.pixels.as_slice(), |p| p.as_slice()) }
    /// Accept the worker's complete picture without compositing or copying pixels on input.
    pub(super) fn adopt(&mut self, picture: super::page_painter::CompleteSheet) {
        let super::page_painter::CompleteSheet { pixels, px, top, change } = picture;
        // Only what the picture held lacks of it; all of it where that is not the one it was painted from.
        let holds = if self.complete_pixels.is_some() && self.px == px { self.holds } else { 0 };
        let part = change.to_hand_on(holds, px);
        self.complete_pixels = Some(pixels); self.px = px; self.top = top; self.page = true; self.holds = change.number;
        self.changed = super::page_painter::either(self.changed, part);
    }
    /// Its overlay shows something else, or nothing: the next picture is handed on whole.
    pub(super) fn leave(&mut self) {
        self.page = false;
        self.holds = 0;
    }
    /// The whole again in `rect` (x0, y0, x1, y1 of the back's pixels), and it is to be shown.
    fn redo(&mut self, rect: [u32; 4]) {
        let page_px = if self.page { self.page_px } else { [self.px[0], 0] };
        compose_part(&mut self.pixels, &self.under, self.px, &self.over, page_px, self.top, rect);
        self.changed = Some(self.changed.map_or(rect, |c| [c[0].min(rect[0]), c[1].min(rect[1]), c[2].max(rect[2]), c[3].max(rect[3])]));
    }

    /// The back's picture changed in `changed`.
    pub fn back(&mut self, back: &[u8], px: [u32; 2], page_top: u32, changed: [u32; 4]) {
        self.holds = 0;
        if self.complete_pixels.take().is_some() || self.px != px {
            self.px = px;
            self.pixels = vec![0; back.len()];
            self.under = vec![0; back.len()];
            self.page = false;
        }
        self.top = page_top;
        let w = px[0] as usize;
        for y in changed[1]..changed[3].min(px[1]) {
            let (a, b) = ((y as usize * w + changed[0] as usize) * 4, (y as usize * w + changed[2].min(px[0]) as usize) * 4);
            self.under[a..b].copy_from_slice(&back[a..b]);
        }
        self.redo(changed);
    }

    /// The page's picture changed in `changed`; it lies `top` rows down the back's.
    pub fn page(&mut self, page: &[u8], px: [u32; 2], top: u32, changed: [u32; 4]) {
        if self.px[0] != px[0] || top + px[1] > self.px[1] {
            return;
        }
        // The first picture of a page goes in whole.
        let changed = if self.page && self.page_px == px && self.top == top { changed } else { [0, 0, px[0], px[1]] };
        if self.over.len() != page.len() {
            self.over = vec![0; page.len()];
        }
        (self.page, self.page_px, self.top) = (true, px, top);
        let w = px[0] as usize;
        for y in changed[1]..changed[3].min(px[1]) {
            let (a, b) = ((y as usize * w + changed[0] as usize) * 4, (y as usize * w + changed[2].min(px[0]) as usize) * 4);
            self.over[a..b].copy_from_slice(&page[a..b]);
        }
        self.redo([changed[0], changed[1] + top, changed[2], changed[3] + top]);
    }
}

/// `rect` (x0, y0, x1, y1 of the back's pixels) of the sheet's one picture written to `out`: its back with its page over it, `top` rows down, as wide as it.
pub(super) fn compose_part(out: &mut [u8], back: &[u8], px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32, rect: [u32; 4]) {
    let w = px[0] as usize;
    let page_rows = top..top + page_px[1];
    for y in rect[1]..rect[3].min(px[1]) {
        let (a, b) = ((y as usize * w + rect[0] as usize) * 4, (y as usize * w + rect[2].min(px[0]) as usize) * 4);
        if !page_rows.contains(&y) {
            out[a..b].copy_from_slice(&back[a..b]);
            continue;
        }
        let from = (y - top) as usize * w * 4 + rect[0] as usize * 4;
        for ((out, under), over) in out[a..b].chunks_exact_mut(4).zip(back[a..b].chunks_exact(4)).zip(page[from..from + (b - a)].chunks_exact(4)) {
            // Pages are opaque across almost all their area. Preserve the exact blend
            // at their cut corners and holes, and copy an opaque pixel directly.
            if over[3] == 255 { out.copy_from_slice(over); continue; }
            let left = 255 - over[3] as u32;
            for c in 0..4 {
                out[c] = (over[c] as u32 + (under[c] as u32 * left + 127) / 255).min(255) as u8;
            }
        }
    }
}

/// The whole sheet as one picture, from its back's and its page's: for the renders and the tests, as [`SheetPicture`] and the worker make it.
pub fn compose_sheet(back: &[u8], back_px: [u32; 2], page: &[u8], page_px: [u32; 2], top: u32) -> Vec<u8> {
    let mut pixels = back.to_vec();
    if back_px[0] != page_px[0] || top + page_px[1] > back_px[1] { return pixels; }
    compose_part(&mut pixels, back, back_px, page, page_px, top, [0, 0, back_px[0], back_px[1]]);
    pixels
}

pub struct OrbitVr {
    key: String,
    panels: Panels,
    tune: Tune,
    tune_seen: Option<std::time::SystemTime>,
    tune_read: Instant,
    /// VRChat opens its wheel on a held menu button, as its setting for the controllers in hand says (read with the tune, once a second).
    hold_opens_wheel: bool,
    /// The rule of the menu button last written to the log.
    rule_noted: Option<(Duration, bool, bool)>,
    /// VRChat opens its Main Menu on a double tap of the menu button, as its setting says (read with the tune, once a second).
    double_tap: bool,
    /// "Menu should be off" pressed while our camera tools showed: they stay away while VRChat's camera stays as OSC said then (batch 1130 L).
    camera_said_off: Option<Option<bool>>,
    /// The count of VRChat's Main Menu's changes its log said last ([`orbiters_core::vrchat_log::MainMenu::changes`]).
    main_menu_changes: Option<u64>,
    aligning: Option<Aligning>,
    /// Each part on its spring.
    jelly: HashMap<Zone, Jelly>,
    /// The hand holding the menu, smoothed; when this began, for the springs' changing characters; whether this asked for a capture in 3D, which goes when the menu goes; whether the camera
    /// was open.
    smooth: Option<(usize, Smooth)>,
    born: Instant,
    showed_view: bool,
    camera_was: Option<bool>,
    /// Since when the left stick has been pushed far enough to walk.
    walking_since: Option<Instant>,
    buttons: MenuButtons,
    /// What was last noted for the menu mismatch reports, to note only changes ([`crate::mismatch::note_change`]).
    noted: Noted,
    block: Block,
    /// The grips taken from VRChat on the standalone menu, by the trigger's rules (batch 1202 round 4), and each grip as last read.
    grip_block: Block,
    grip_was: [bool; 2],
    /// The standalone menu (batch 1202 round 3): asked by the wrist's N4N0 button, fixed in the play space ([`super::standalone`]).
    standalone: super::standalone::Standalone,
    standalone_ask: Option<super::standalone::Ask>,
    stuck: Stuck,
    lasers: Lasers,
    handles: HashMap<Zone, vr::OverlayHandle>,
    /// What each part's overlay was last told (width, alpha), so an unchanged value is not told again (LIGHT-VR-5).
    sent: Sent,
    /// Parts SteamVR refused an overlay, and when.
    refused: HashMap<Zone, Instant>,
    /// Where the Quick Menu opened; where a page opened from the wheel goes.
    plane: Option<Plane>,
    takeover_plane: Option<Plane>,
    /// VRChat's camera panel: what reads its window while its camera is open, where it was last seen, and how many looks in a row saw it.
    camera_watch: Option<CameraWatch>,
    camera_retired: Vec<CameraWatch>,
    camera_panel_seen_ns: Option<u64>,
    camera_measured_width: Option<f32>,
    camera_clearance: f32,
    camera_exclusion: Vec<(camera_track::Found, [f32;2], camera_track::Mirror, Matrix34)>,
    camera_stereo_at: Option<Instant>,
    camera_follow: super::camera_track::Follow,
    camera_reopen: camera_track::Reopen,
    /// VRChat's camera panel by VRChat's own rules, with no picture read (the default; `OrbitSettings::camera_pattern` off).
    camera_reckon: super::camera_reckon::Reckon,
    /// Keeps `camera_reckon` on VRChat's own pose of its panel (batch 1201 G), and the newest pose of it already used (the shared clock's ns).
    camera_resync: super::camera_reckon::Resync,
    /// How many of the resync's unlearnt worlds the log has said.
    camera_resync_unlearnt_said: u32,
    camera_pose_seen_ns: u64,
    /// Which hand really holds VRChat's panel, by the agreement of its turns with the hands' (batch 1207, round 2: `camera_holder`).
    camera_holder: super::camera_holder::Holder,
    /// N4N0's marks asked for a moment on every take, pass and correction, so the keeper measures the panel on the holding hand.
    camera_burst: super::camera_holder::Burst,
    /// When a measure of VRChat's panel (a burst's or a press's) last set the grip.
    camera_burst_put: Option<Instant>,
    /// When the holder's burst last asked for a measure.
    camera_burst_asked: Option<Instant>,
    /// A burst's retry asked while [`super::camera_holder::BURST_ASK_AGAIN`] held it back: asked when it may be.
    camera_burst_retry: bool,
    camera_retry_in_view: bool,
    /// When VRChat's tilt last asked for a burst.
    camera_tilt_burst: Option<Instant>,
    /// VRChat's world as last written to the flight recorder.
    flight_world: Option<String>,
    /// Device and reference pose for a controller-relative submission. A plane
    /// placed on the scene-render hand is already in standing space.
    camera_rides: Option<CameraMount>,
    camera_scene_hand: SceneHand,
    /// VRChat's lag behind the controller, learnt live (`camera_lag`), and when the holder last asked the marks to learn it (asks this hold).
    camera_lag: super::camera_lag::Lag,
    camera_lag_asked: Option<Instant>,
    camera_lag_asks: u32,
    /// The grips as the holder last saw them: a lying copy's pictures are kept for the one hand gripping (`camera_lag_picture`).
    camera_lag_grips: [bool; 2],
    /// A put of the copy being slid in: when it began, and how far it was from where it went (room metres).
    camera_blend: Option<(Instant, [f32; 3])>,
    /// Reposition (batch 1206): a press measuring, the reader of its pictures (and those stopping), and the ease onto what it measured (when it
    /// began, and where the tools were in the new place's frame).
    camera_reposition: super::camera_reposition::Reposition,
    camera_looker: Option<super::camera_reposition::Looker>,
    camera_lookers_retired: Vec<super::camera_reposition::Looker>,
    camera_reposition_ease: Option<(Instant, Matrix34, Duration)>,
    /// The last reader's cost (milliseconds: reading, finding, solving; how many looks), said with the press's result.
    camera_reposition_cost: Option<([f32; 3], usize)>,
    /// When the keeper's stopped reader may be started again, and the wait before that try.
    camera_looker_retry: (Option<Instant>, Duration),
    /// The worn avatar's N4N0 draws the camera marks (`Snapshot::worn_marks`), and the copy is to be kept on the panel by them (the camera's
    /// Translate or QR code page is up, its tools show): both as of the last turn.
    camera_worn_marks: bool,
    camera_keep_wanted: bool,
    /// The sandbox's lab wants keeping as if Translate were on (debug builds in the VR sandbox only).
    camera_keep_lab: bool,
    /// The keeper's measures since its last line: kept, not, and the last reason why not.
    camera_keep_tally: (u32, u32, Option<&'static str>),
    /// What VRChat's tree said of the marks (`Snapshot::worn_marks`), for the log.
    camera_worn_marks_said: Option<bool>,
    /// VRChat's camera mask Local User (`Snapshot::camera_local_user`): off, a press says to turn it on.
    camera_local_user: Option<bool>,
    /// Keeping now: its reader is `camera_looker`, its measures `camera_keeper`.
    camera_keeping: bool,
    camera_keeper: super::camera_reposition::Keeper,
    /// A 3D picture or a recording runs or counts down: no press, no marks asked for (the kit draws none into what it records).
    camera_capture_busy: bool,
    /// What kept every panel of ours off at the last turn, as last logged (batch 1207: a sandbox turn showed nothing and no line said why).
    gate_said: Option<[bool; 6]>,
    /// `camera-follow` asked for a burst measure ([`OrbitVr::ask_camera_measure`]), taken at the next turn.
    camera_burst_wanted: bool,
    /// Every press's and burst's result since `camera-follow` last took them ([`OrbitVr::take_camera_measures`]); at most the last 16.
    camera_measures: Vec<super::camera_reposition::Measure>,
    camera_keep_logged: super::super::vr_log::Every,
    /// The newest `vrchat_world_moved_ns` already told to `camera_resync`.
    camera_world_moved_seen_ns: u64,
    /// VRChat's grab on each hand's grip pull, as its binding has it (read when the camera opens), and each grip as it decides it.
    camera_grab_clicks: Option<[Option<super::vrchat_grip::Click>; 2]>,
    camera_grips: super::vrchat_grip::Grips,
    camera_reckon_logged: super::super::vr_log::Every,
    /// The last panel the picture reader placed, and when: in the sandbox, what the reckoning is checked against.
    camera_sighting: Option<(Instant, Matrix34)>,
    /// The last one placed with both eyes (its width measured), not yet used: what measures the panel (Request 18, batch 1129 J).
    camera_stereo_sighting: Option<super::camera_reckon::Sighting>,
    /// This opening's measuring.
    camera_measuring: Measuring,
    /// The laser dragging the camera's tools onto VRChat's camera while the person lines them up: its hand, the point of the panel it took (units
    /// from the middle, y down), and the corner that stays when it took a corner (batch 1129 J).
    camera_drag: Option<(usize, [f32; 2], Option<[f32; 2]>)>,
    camera_lining: bool,
    /// When the fits' file was last read for what the window asked, and how often it is looked at (round 2).
    camera_fits_seen: Option<std::time::SystemTime>,
    camera_fits_looked: super::super::vr_log::Every,
    camera_epoch: Instant,
    camera_side: camera_track::Side,
    hole_logged: super::super::vr_log::Every,
    /// What the headset shows, kept when asked (`ORBITERS_VR_PICTURES`).
    moments: super::super::eye_picture::Moments,
    /// VRChat's Quick Menu taken away by one of its own buttons (I-qm-leave): the clicks VRChat gets (no overlay, no trigger taken), and looks at its tabs in the eye's
    /// picture after one ([`super::qm_buttons`]).
    qm_clicks: super::qm_buttons::ClickWatch,
    qm_check: super::qm_buttons::QmCheck,
    qm_sight: Option<super::qm_buttons::Sight>,
    qm_taken: Open,
    /// The buttons' releases when looks were last planned ([`MenuButtons::releases`]).
    qm_releases: u32,
    camera_seen: Option<Instant>,
    camera_looks: u32,
    camera_input_logged:super::super::vr_log::Every,
    /// What became of the camera's looks since the last line about them in `vr-test.log`.
    camera_verdicts: CameraVerdicts,
    camera_pose_logged: super::super::vr_log::Every,
    camera_clock_logged: super::super::vr_log::Every,
    /// The head lately, for where it was when a look's frame was taken.
    camera_heads: std::collections::VecDeque<(Instant, Matrix34,[Option<Matrix34>;2])>,
    trigger_was: [bool; 2],
    pointing_since: Instant,
    /// When the eye's picture was last looked at because nothing was touched ([`idle_step`]).
    idle_looked: Option<Instant>,
    /// When where a laser is on the camera's parts was last noted.
    laser_said: super::super::vr_log::Every,
    last_turn: Instant,
    instance: Option<String>,
    told: Option<OrbitStatus>,
    /// Where the hands last pointed.
    pointers: [Option<vr::Matrix34>; 2],
    overrides_asked: bool,
    /// The hand whose laser moves the pointer.
    active: Option<usize>,
    last_shown: bool,
    /// The sheet as one picture: its back with its head, its page on it.
    sheet: SheetPicture,
    /// The sheet's last picture was not taken by SteamVR: its controls are not pressable until one is.
    sheet_unshown: bool,
}

impl Drop for OrbitVr {
    fn drop(&mut self) {
        // Teardown owns this OrbitVr while borrowing the live SteamVR Client. Normal camera
        // closing only retires readers; shutdown joins before Client::drop cleans its interfaces.
        if let Some(watch) = self.camera_watch.as_mut() { watch.finish(); }
        for watch in &mut self.camera_retired { watch.finish(); }
        if let Some(looker) = self.camera_looker.as_mut() { looker.finish(); }
        for looker in &mut self.camera_lookers_retired { looker.finish(); }
    }
}

impl OrbitVr {
    pub fn new(overlay: &vr::Overlay, key: &str, backend: Ctl) -> anyhow::Result<Self> {
        let now = Instant::now();
        Ok(Self {
            key: format!("{key}.orbit"),
            panels: Panels::new(backend, 2.0, true).with_page_worker(),
            tune: Tune::read().unwrap_or_default(),
            tune_seen: None,
            tune_read: now,
            hold_opens_wheel: true,
            rule_noted: None,
            double_tap: false,
            camera_said_off: None,
            main_menu_changes: None,
            aligning: None,
            jelly: HashMap::new(),
            smooth: None,
            born: now,
            showed_view: false,
            camera_was: None,
            walking_since: None,
            buttons: MenuButtons::default(),
            noted: Noted::default(),
            block: Block::default(),
            grip_block: Block::default(),
            grip_was: [false; 2],
            standalone: Default::default(),
            standalone_ask: None,
            stuck: Stuck::start(),
            lasers: Lasers::new(overlay, &format!("{key}.orbit"))?,
            handles: HashMap::new(),
            sent: Sent::default(),
            refused: HashMap::new(),
            plane: None,
            takeover_plane: None,
            camera_watch: None,
            camera_retired: Vec::new(),
            camera_panel_seen_ns: None,
            camera_measured_width: None,
            camera_clearance: 0.,
            camera_exclusion: Vec::new(),
            camera_stereo_at: None,
            pointers: [None; 2],
            camera_follow: Default::default(),
            camera_reopen: Default::default(),
            camera_reckon: Default::default(),
            camera_resync: Default::default(),
            camera_resync_unlearnt_said: 0,
            camera_pose_seen_ns: 0,
            camera_holder: Default::default(),
            camera_burst: Default::default(),
            camera_burst_put: None,
            camera_burst_asked: None,
            camera_burst_retry: false,
            camera_retry_in_view: false,
            camera_tilt_burst: None,
            flight_world: None,
            camera_rides: None,
            camera_scene_hand: SceneHand::default(),
            camera_lag: Default::default(),
            camera_lag_asked: None,
            camera_lag_asks: 0,
            camera_lag_grips: [false; 2],
            camera_blend: None,
            camera_reposition: Default::default(),
            camera_looker: None,
            camera_lookers_retired: Vec::new(),
            camera_reposition_ease: None,
            camera_reposition_cost: None,
            camera_looker_retry: (None, Duration::ZERO),
            camera_worn_marks: false,
            camera_keep_wanted: false,
            camera_keep_lab: false,
            camera_keep_tally: (0, 0, None),
            camera_worn_marks_said: None,
            camera_local_user: None,
            camera_capture_busy: false,
            gate_said: None,
            camera_burst_wanted: false,
            camera_measures: Vec::new(),
            camera_keeping: false,
            camera_keeper: Default::default(),
            camera_keep_logged: Default::default(),
            camera_world_moved_seen_ns: 0,
            camera_grab_clicks: None,
            camera_grips: Default::default(),
            camera_reckon_logged: Default::default(),
            camera_sighting: None,
            camera_stereo_sighting: None,
            camera_measuring: Measuring::default(),
            camera_drag: None,
            camera_lining: false,
            camera_fits_seen: None,
            camera_fits_looked: Default::default(),
            camera_epoch: now,
            camera_side: Default::default(),
            hole_logged: Default::default(),
            moments: Default::default(),
            qm_clicks: Default::default(),
            qm_check: Default::default(),
            qm_sight: None,
            qm_taken: Open::Closed,
            qm_releases: 0,
            camera_seen: None,
            camera_looks: 0,
            camera_input_logged:Default::default(),
            camera_verdicts:Default::default(),
            camera_pose_logged:Default::default(),
            camera_clock_logged:Default::default(),
            camera_heads: Default::default(),
            trigger_was: [true; 2],
            pointing_since: now,
            idle_looked: None,
            laser_said: Default::default(),
            last_turn: now,
            instance: None,
            told: None,
            overrides_asked: false,
            active: None,
            last_shown: false,
            sheet: SheetPicture::default(),
            sheet_unshown: false,
        })
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        for handle in self.handles.values() {
            let _ = overlay.destroy(*handle);
        }
        self.lasers.destroy(overlay);
    }

    /// SteamVR's overlay slots are all taken and the 3D view needs some: the overlays of the parts not up now go back (the wheel's, the
    /// camera's, a page's, while they are away). Says how many.
    pub fn give_back_hidden(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) -> usize {
        let up: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();
        let gone = make_room(&mut self.handles, &mut self.refused, &up, |h| overlay.is_visible(h));
        for h in &gone {
            let _ = overlay.destroy(*h);
            presenter.forget(*h);
            self.sent.forget(*h);
        }
        gone.len()
    }

    /// Says to Settings whether the block can work. SteamVR's own setting is turned on here once, as the panels are wanted; that it can be turned off again in SteamVR is the person's.
    fn overrides(&mut self, cx: &Cx<'_, '_>) {
        let mut on = cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY);
        if on != Some(true) && !self.overrides_asked {
            self.overrides_asked = true;
            if cx.steamvr.set_setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY, true) {
                on = cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY);
            }
        }
        let status = OrbitStatus {
            note: (on != Some(true)).then(|| mark("SteamVR's \"Experimental overlay input overrides\" (Settings, Developer) is off: pointing at a panel still presses in VRChat too.").to_string()),
            needs: None,
            pointing: None,
            steamvr_overrides: on,
            camera_note: self.camera_note(cx.snap),
            camera_provisional: self.camera_watch.is_some() && (self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured()),
            camera_panel_seen_ns: self.camera_panel_seen_ns,
            camera_scale_measured: self.camera_scale_measured(),
            camera_marks: (self.camera_reposition.wants_marks() || self.camera_keeping) && !self.camera_capture_busy,
        };
        if self.told.as_ref() != Some(&status) {
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
        }
    }

    /// The headset came off (SteamVR's proximity sensor): nothing is taken as open any more.
    pub fn headset_off(&mut self) {
        crate::mismatch::note("vr: the headset came off", String::new); // i18n: not shown (a menu mismatch report's line)
        self.buttons.headset_off();
        self.standalone.close();
    }

    /// The wrist's N4N0 button, N4N0's menu button or the service's request: the standalone menu toggles or opens at the next turn.
    pub fn ask_standalone(&mut self, ask: super::standalone::Ask) {
        self.standalone_ask = Some(ask);
    }

    /// The standalone menu is up.
    pub fn standalone_open(&self) -> bool {
        self.standalone.is_open()
    }

    /// With [`Tune::align`]: the free hand's grip holds the plane; letting go saves where it lies on the hand that holds the menu.
    fn align(&mut self, open: Open, grips: [bool; 2], devices: &[Option<u32>; 2], poses: &[Pose; MAX_DEVICES], size: f32) {
        let hand = match open {
            Open::Wheel(hand) | Open::QuickMenu(hand) => hand,
            Open::Closed => {
                self.aligning = None;
                return;
            }
        };
        let (Some(holder), Some(free)) = (devices[hand], devices[1 - hand]) else { return };
        let (holder, free) = (poses[holder as usize].device_to_absolute, poses[free as usize].device_to_absolute);
        let wheel = matches!(open, Open::Wheel(_));
        match self.aligning {
            None if grips[1 - hand] => {
                if let Some(plane) = self.plane {
                    self.aligning = Some(Aligning { held: space::compose(&space::inverse(&free), &plane.frame), scaling: None });
                }
            }
            Some(mut aligning) if grips[1 - hand] => {
                let apart = space::length(space::sub(space::position(&free), space::position(&holder)));
                if grips[hand] {
                    let from = aligning.scaling.get_or_insert((apart.max(0.01), if wheel { self.tune.wheel_radius } else { self.tune.qm_unit }));
                    let scaled = from.1 * apart / from.0;
                    if wheel {
                        self.tune.wheel_radius = scaled;
                    } else {
                        self.tune.qm_unit = scaled;
                    }
                } else {
                    aligning.scaling = None;
                }
                self.aligning = Some(aligning);
                let unit = if wheel { self.tune.wheel_radius / 100.0 } else { self.tune.qm_unit };
                self.plane = Some(Plane { frame: space::compose(&free, &aligning.held), unit: unit * size });
            }
            Some(aligning) => {
                self.aligning = None;
                let on_hand = to_saved(&space::compose(&space::inverse(&holder), &space::compose(&free, &aligning.held)));
                if wheel {
                    self.tune.wheel_on[hand] = Some(on_hand);
                } else {
                    self.tune.qm_on[hand] = Some(on_hand);
                }
                self.tune.write();
                self.tune_seen = std::fs::metadata(Tune::file()).and_then(|m| m.modified()).ok();
            }
            None => {}
        }
    }

    /// A turn of the overlay's loop.
    /// What its caches hold, in bytes ([`super::super::held_bytes`]).
    pub fn held_bytes(&self) -> Vec<(&'static str, u64)> {
        self.panels.held_bytes()
    }

    /// The page painter panicked too often: the session is to end (verify2).
    /// Whether the camera's own QR code scan is on (the flight recorder notes when it starts).
    pub fn qr_scanning(&self) -> bool {
        self.panels.facts.camera.qr != super::panels::CameraQr::Off
    }

    pub fn painter_failed(&self) -> bool {
        self.panels.stage.painter.fatal()
    }

    pub fn update(&mut self, cx: Cx<'_, '_>) -> Turn {
        let camera_opened=cx.snap.camera_open_said==Some(true) && self.camera_was!=Some(true);
        let held=cx.world_status.small_taken;
        let mut turn=self.update_inner(cx);
        if camera_opened { camera_takeover_view(&mut turn,&mut self.showed_view,held); }
        turn
    }

    fn update_inner(&mut self, mut cx: Cx<'_, '_>) -> Turn {
        let now = Instant::now();
        // A let-go that earned an action runs it at this turn, whatever became of the menus since (verify-vr).
        self.panels.run_pending(cx.snap);
        let dt = now.duration_since(self.last_turn).as_secs_f32();
        self.last_turn = now;
        if self.camera_reopen.context(cx.snap.vrchat.world.world_id.as_deref(),cx.snap.vrchat.world.instance.as_deref(),cx.snap.vrchat.world.in_world && cx.snap.vrchat.running,cx.snap.vrchat.pid) {
            self.invalidate_camera_tracking();
        }
        let settings = cx.snap.settings.orbit;
        // The page's size chosen in Settings, in a headset (batch 1202 round 3).
        let page = settings.page_size(false);
        let wanted = settings.any() && cx.snap.vrchat.running;
        // The parts of menus that closed are kept for a while; with no menu up nothing else comes by to let them go.
        self.panels.let_go(now);
        let gate = [settings.any(), cx.snap.vrchat.running, cx.snap.vrchat.world.in_world, cx.in_game, cx.dashboard, wanted && cx.in_game && !cx.dashboard];
        if self.gate_said != Some(gate) {
            self.gate_said = Some(gate);
            super::super::vr_log::line(&format!(
                "panels: {} (menus on in Settings {}, VRChat running {} as {:?}, in a world {}, its scene in front {}, SteamVR's dashboard up {})", // i18n: not shown (diagnostics)
                if gate[5] { "may show" } else { "all off" }, // i18n: not shown (diagnostics)
                gate[0],
                gate[1],
                cx.snap.vrchat.pid,
                gate[2],
                gate[3],
                gate[4]
            )); // i18n: not shown (a log's line)
        }
        if !wanted || !cx.in_game || cx.dashboard {
            self.standalone.close();
            self.standalone_ask = None;
            // Free at once, whatever is held.
            if self.last_shown || self.block.blocked() != [false; 2] || self.grip_block.blocked() != [false; 2] {
                self.close(&mut cx);
            }
            self.buttons.reset_because(if !wanted { "turned off, or VRChat not running" } else if cx.dashboard { "SteamVR's dashboard is up" } else { "VRChat shows no scene (loading)" }); // i18n: not shown (a menu mismatch report's line)
            crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (self.buttons.open(), self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
            self.stuck.beat(false);
            return Turn::default();
        }
        if self.told.is_none() || !self.overrides_asked {
            self.overrides(&cx);
        }
        // A new instance: whatever was open went with the last.
        let instance = cx.snap.vrchat.world.instance.clone();
        if instance != self.instance {
            crate::mismatch::note("vrchat: instance changed", || format!("world {:?}", instance.as_deref().map(|i| i.split(':').next().unwrap_or_default()))); // i18n: not shown (a menu mismatch report's line)
            self.instance = instance;
            self.buttons.reset_because("a new instance"); // i18n: not shown (a menu mismatch report's line)
        }
        if now.duration_since(self.tune_read) >= Duration::from_secs(1) {
            self.tune_read = now;
            let seen = std::fs::metadata(Tune::file()).and_then(|m| m.modified()).ok();
            if seen != self.tune_seen {
                self.tune_seen = seen;
                self.tune = Tune::read().unwrap_or_default();
            }
            // VRChat's own switch for its wheel on a held menu button, for the controllers in hand (read as its turning setting is).
            let controller = [ControllerRole::RightHand, ControllerRole::LeftHand].into_iter().find_map(|role| cx.steamvr.controller_index(role).and_then(|d| cx.steamvr.string_property(d, vr::prop::CONTROLLER_TYPE)));
            self.hold_opens_wheel = controller.as_deref().and_then(vrchat_hold_opens_wheel).unwrap_or(true);
            self.double_tap = vrchat_double_tap_main_menu().unwrap_or(false);
            // The headset's frame: two presses within one are one to VRChat, which renders at its rate.
            if let Some(hz) = cx.steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY) {
                self.buttons.set_frame(hz);
            }
        }
        let rule = (settings.wheel_hold(), self.hold_opens_wheel, self.double_tap);
        if self.rule_noted != Some(rule) {
            self.rule_noted = Some(rule);
            super::super::vr_log::line(&format!("buttons: the wheel after {} ms held, VRChat opens it on a hold: {}, its Main Menu on a double tap: {}", rule.0.as_millis(), rule.1, rule.2)); // i18n: not shown (a log's line)
        }
        self.buttons.set_rule(rule.0, rule.1, rule.2);
        // VRChat's Main Menu, as its log says (a Quick Menu button, a double press, a binding of its own opened it): the Quick Menu is not what shows.
        let said = &cx.snap.vrchat.world.main_menu;
        if self.main_menu_changes != Some(said.changes) {
            let first = self.main_menu_changes.is_none();
            self.main_menu_changes = Some(said.changes);
            // Its line's second, as an instant of this clock: the end of that second, as the line says no better.
            let until = said.at.and_then(|at| std::time::UNIX_EPOCH.checked_add(Duration::from_secs(at + 1))).map_or(now, |end| match end.duration_since(std::time::SystemTime::now()) {
                Ok(ahead) => now + ahead,
                Err(behind) => now.checked_sub(behind.duration()).unwrap_or(now),
            });
            crate::mismatch::note("vrchat: Main Menu up (its log)", || format!("{} {}", said.up(), if first { "(as found)" } else { "" })); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says its Main Menu is {}, taken as {:?}", if said.up() { "up" } else { "closed" }, self.buttons.open())); // i18n: not shown (a log's line)
            self.buttons.main_menu_said(said.up(), until);
        }
        let read = if cx.input_read { cx.actions.orbit_menu_buttons(cx.steamvr) } else { [(false, 0.0); 2] };
        let reads = read.map(|(down, update)| ButtonRead::from_steamvr(down, update, now));
        let down = read.map(|(down, _)| down);
        if cx.input_read {
            crate::mismatch::note_change("input: menu buttons [left, right]", &mut self.noted.down, down); // i18n: not shown (a menu mismatch report's line)
            crate::mismatch::note_change("input: triggers [left, right]", &mut self.noted.triggers, cx.actions.triggers()); // i18n: not shown (a menu mismatch report's line)
            self.buttons.step_read(reads, now);
            // Walking closes VRChat's Quick Menu. A moment's touch of the stick does not; laying the parts on it is not walking.
            // A left stick taken from VRChat (moving in a 3D capture) walks nowhere.
            let taken = cx.actions.sticks_taken()[0];
            let stick = cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)).filter(|_| !taken).map_or(0.0, |pads| pads.sticks[0].x.hypot(pads.sticks[0].y));
            self.walking_since = (stick >= WALKS_AT && self.aligning.is_none()).then(|| self.walking_since.unwrap_or(now));
            if self.walking_since.is_some_and(|since| now.duration_since(since) >= WALKS_AFTER) {
                self.buttons.walking();
            }
            crate::mismatch::note_change("input: left stick pushed (quarters, walks at 2)", &mut self.noted.stick, (stick * 4.0).round() as i32); // i18n: not shown (a menu mismatch report's line)
        }
        // VRChat's wheel goes when its camera opens.
        let camera = cx.snap.camera_open_said;
        crate::mismatch::note_change("vrchat: camera open (OSC)", &mut self.noted.camera, camera); // i18n: not shown (a menu mismatch report's line)
        let camera_just_opened = camera == Some(true) && self.camera_was != Some(true);
        if camera_just_opened {
            self.buttons.camera_opened();
            self.panels.close_sheet();
        }
        self.camera_was = camera;
        // What the person put away with "Menu should be off" around VRChat's camera comes back when OSC says another thing of its camera.
        if self.camera_said_off.is_some_and(|said| said != camera) {
            self.camera_said_off = None;
        }
        if settings.around_quick_menu() {
            self.quick_menu_looks(&cx, now);
        }
        let open = self.buttons.open();
        crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (open, self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
        // VRChat's camera panel, seen on its window while it says its camera is open, with neither of its menus up.
        // Looked for even with a menu up: VRChat's camera is opened from one, and what follows the buttons may still say it is open.
        let camera_wanted = settings.camera_tiles && camera == Some(true);
        // The picture is read only when the person turned that on; in the sandbox it is read anyway, as the ground truth the reckoning is
        // measured against (camera-truth.jsonl), and the reckoning still places the tools.
        let camera_sandbox = crate::steamvr_start::sandbox_test_app();
        if !camera_wanted || camera_just_opened {
            self.camera_measuring = Measuring::default();
            self.camera_stereo_sighting = None;
            // Lining up ends with the camera, and nothing of it is kept (Done keeps it).
            self.camera_drag = None;
            self.camera_lining = false;
            self.panels.end_line_up();
            self.camera_reposition.cancel();
            self.camera_reposition_ease = None;
            self.camera_keeping = false;
            self.camera_keeper.clear();
            self.retire_looker();
        }
        // At each opening the picture is read a moment, to measure where VRChat laid its panel (Request 18).
        let camera_measure = camera_wanted && !settings.camera_pattern && self.camera_measuring.looking();
        let camera_read = camera_wanted && (settings.camera_pattern || camera_sandbox || camera_measure);
        self.camera_retired.retain_mut(|watch| {
            if watch.finished() { watch.finish(); false } else { true }
        });
        // VRChat's wrists, from the controller's process, while they are fresh.
        for hand in 0..2 {
            if let Some(pose) = cx.snap.vrchat_wrists[hand].filter(|_| orbiters_core::clock::now_ns().saturating_sub(cx.snap.vrchat_wrists_ns[hand]) < 500_000_000) {
                super::camera_reckon::wrist_said(hand, pose);
            }
        }
        // VRChat's pose of its camera, from the controller's process (`camera_reckon::Resync`).
        super::camera_reckon::camera_pose_said(cx.snap.vrchat_camera_pose, cx.snap.vrchat_camera_pose_ns, super::camera_reckon::PoseOptions { smooth: cx.snap.vrchat_camera_smooth, level: cx.snap.vrchat_camera_level });
        if camera_wanted && self.camera_reckon.opened() && cx.input_read {
            // A stick pushed may move VRChat's world under the room (walking, turning): what was learnt of how it lies is no longer sure.
            let pushed = cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)).is_some_and(|pads| pads.sticks.iter().any(|s| s.x.hypot(s.y) > 0.2));
            // VRChat's own word that its player moves (`Velocity*`, `AngularY`), from the controller's process.
            let said = cx.snap.vrchat_world_moved_ns > self.camera_world_moved_seen_ns && orbiters_core::clock::now_ns().saturating_sub(cx.snap.vrchat_world_moved_ns) < 500_000_000;
            self.camera_world_moved_seen_ns = self.camera_world_moved_seen_ns.max(cx.snap.vrchat_world_moved_ns);
            if pushed || said {
                self.camera_resync.world_moving(Instant::now() + Duration::from_millis(400));
                crate::flight::event(if said { "vrchat_moves" } else { "stick" }, None, None, None); // i18n: not shown (a record's field)
            }
            if let Some(height) = cx.snap.vrchat_eye_height {
                self.camera_resync.eye_height(height, Instant::now());
            }
        }
        if !camera_wanted || camera_just_opened {
            self.camera_reckon.clear();
            self.camera_resync = Default::default();
            self.camera_resync_unlearnt_said = 0;
            self.camera_holder.clear();
            self.camera_burst = Default::default();
            self.camera_retry_in_view = false;
            self.camera_lag.clear_pictures();
            self.camera_lag.let_go();
            self.camera_burst_put = None;
            self.camera_burst_asked = None;
            // A sighting from before this opening says nothing of this panel (camera4/m2 compared against one 2 minutes old).
            self.camera_sighting = None;
        }
        if camera_read != self.camera_watch.is_some() {
            if let Some(watch) = self.camera_watch.take() {
                watch.stop();
                self.camera_retired.push(watch);
            }
            self.camera_watch = camera_read.then(|| {
                let mirror = if self.tune.camera_use_window { None } else { cx.steamvr.compositor().ok().map(|c| c.mirror_source()) };
                CameraWatch::start(super::camera_frames::From { mirror, adapter: cx.steamvr.dxgi_adapter_index(), keep_frames: self.tune.camera_keep_frames })
            });
            self.camera_follow.clear();
            self.camera_exclusion.clear();
            self.camera_measured_width=None;
            self.camera_epoch=now;
            self.camera_seen = None;
            self.camera_looks = 0;
            self.camera_side = camera_track::Side::Left;
            self.camera_panel_seen_ns = None;
            self.camera_stereo_at = None;
        }
        self.camera_rides = None;
        let camera_plane = if settings.camera_pattern {
            self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, false)
        } else {
            if camera_sandbox || camera_measure {
                // Read for its sightings only: the side and the gap of the tools stay the reckoning's.
                let (side, clearance) = (self.camera_side, self.camera_clearance);
                let _ = self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, true);
                if !camera_sandbox {
                    (self.camera_side, self.camera_clearance) = (side, clearance);
                }
            }
            self.camera_reckon_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, camera_wanted, camera_sandbox, cx.snap.n4n0.avatar_id.as_deref())
        };
        // Camera status changes independently of SteamVR's one-time input override setup.
        let mut status=self.told.clone().unwrap_or_default();
        status.camera_note=self.camera_note(cx.snap);
        status.camera_provisional=camera_wanted && (self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured());
        status.camera_panel_seen_ns=self.camera_panel_seen_ns;
        status.camera_scale_measured=self.camera_scale_measured();
        status.camera_marks=(self.camera_reposition.wants_marks() || self.camera_keeping) && !self.camera_capture_busy;
        if self.told.as_ref()!=Some(&status) {
            cx.backend.orbit_status(status.clone());
            self.told=Some(status);
        }
        // How far the head and the hands go while a 3D picture's camera flies, said at its end (Enzo 2026-12-03: hold still for the whole capture). Read
        // whatever is up, since the camera's tools may not show during the flight.
        let flying = cx.snap.capture.photo_3d && !matches!(cx.snap.capture.state, crate::state::CaptureState::Idle);
        if flying || self.panels.stillness.during() {
            let mut tracked = [Pose::default(); MAX_DEVICES];
            cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut tracked);
            let at = |d: Option<u32>| d.filter(|&d| (d as usize) < MAX_DEVICES && tracked[d as usize].pose_is_valid).map(|d| {
                let m = &tracked[d as usize].device_to_absolute.m;
                [m[0][3], m[1][3], m[2][3]]
            });
            let points = [at(Some(0)), at(cx.steamvr.controller_index(ControllerRole::LeftHand)), at(cx.steamvr.controller_index(ControllerRole::RightHand))];
            self.panels.stillness.see(flying, points, cx.snap.vrchat_world_moved_ns);
        }
        // The standalone menu (batch 1202 round 3): placed from the head when asked, then fixed in the play space; placed again when far or
        // behind. While it is up, VRChat's own menus do not move it and nothing is laid around them as well.
        if self.standalone_ask.is_some() || self.standalone.is_open() {
            let mut eyes = [Pose::default(); MAX_DEVICES];
            cx.steamvr.predicted_poses(Universe::Standing, cx.prediction, &mut eyes);
            if eyes[0].pose_is_valid {
                let head = eyes[0].device_to_absolute;
                if let Some(ask) = self.standalone_ask.take() {
                    let opened = self.standalone.ask(ask, &head);
                    super::super::vr_log::line(&format!("standalone menu: {ask:?} -> {}", if opened { "opened" } else if self.standalone.is_open() { "kept" } else { "closed" })); // i18n: not shown (a log's line)
                }
                // Held by a hand (batch 1202 round 4): where the controller carries it this frame, as predicted for the same moment as the head, nothing smoothed.
                let pose = |role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && eyes[d as usize].pose_is_valid).map(|d| eyes[d as usize].device_to_absolute);
                self.standalone.carry([pose(ControllerRole::LeftHand), pose(ControllerRole::RightHand)], &head);
                if self.standalone.follow(&head) {
                    super::super::vr_log::line("standalone menu: placed again in front (far, or behind)"); // i18n: not shown (a log's line)
                }
            }
        }
        let standalone = self.standalone.is_open();
        let menu = match open {
            _ if standalone => Some(Around::QuickMenu),
            Open::QuickMenu(_) if settings.around_quick_menu() => Some(Around::QuickMenu),
            Open::Wheel(_) if settings.around_wheel() => Some(Around::Wheel),
            Open::Closed if camera_plane.is_some() && self.camera_said_off.is_none() => Some(Around::Camera),
            _ => None,
        };
        if camera_plane.is_some() && menu != Some(Around::Camera) {
            self.camera_verdicts.hidden(format!("{open:?} is up")); // i18n: not shown (diagnostics)
        }
        if menu.is_none() && self.panels.is_empty() {
            if self.last_shown {
                self.close(&mut cx);
            }
            self.stuck.beat(false);
            // A capture shown from these menus goes with them (Enzo). One shown from N4N0's own menu is not theirs to hide.
            let mut turn = Turn::default();
            // One taken in a hand is out of the menu's: it stays until Hide 3D.
            if self.showed_view && !cx.world_status.small_taken {
                self.showed_view = false;
                turn.worlds.push(super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide));
            }
            return turn;
        }
        let mut poses = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, cx.prediction, &mut poses);
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        let device = |role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid);
        let devices = [device(ControllerRole::LeftHand), device(ControllerRole::RightHand)];
        let Some(head) = head else {
            // Lost the headset's pose: nothing to place by, nothing shown.
            self.close(&mut cx);
            self.stuck.beat(false);
            return Turn::default();
        };
        // The planes: the wheel rides its hand, the Quick Menu stays where it opened.
        if self.panels.open_menu() != menu {
            self.plane = None;
            self.takeover_plane = None;
            self.pointing_since = now;
        }
        let plane = match (menu, open) {
            _ if standalone => self.standalone.frame().map(|frame| Plane { frame, unit: super::standalone::UNIT_M * settings.vr_size }),
            (Some(Around::Wheel), Open::Wheel(hand)) => devices[hand].map(|d| wheel_plane(&poses[d as usize].device_to_absolute, hand, &self.tune, settings.vr_size)),
            // Where the camera is: camera-core's Follow settles a jump itself, every step checked clear of the camera's picture (Enzo, F19).
            (Some(Around::Camera), _) => camera_plane,
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) => devices[hand].map(|d| quick_menu_plane(&poses[d as usize].device_to_absolute, hand, &self.tune, settings.vr_size)),
            _ => None,
        };
        // A hand out of tracking for a moment: the parts stay where it was.
        self.plane = plane.or(self.plane);
        let grips = if self.tune.align && cx.input_read { cx.actions.grabs(cx.steamvr) } else { [false; 2] };
        if !standalone {
            self.align(open, grips, &devices, &poses, settings.vr_size);
        }
        // The Quick Menu's side tiles (wing or strip) are laid here whether or not a page is up: OWNER DECISION, they stay with a page open (Enzo, repeatedly, latest
        // 2026-11-13; AGENTS.md, "Owner decisions"). Do not filter them out for a sheet here or in `Panels::set_open`.
        let mut places: Vec<Placed> = match (menu, open) {
            // As around the right hand's Quick Menu: the wing on its right.
            _ if standalone => quick_menu_places(1),
            (Some(Around::QuickMenu), Open::QuickMenu(_)) if settings.layout == orbiters_core::settings::OrbitLayout::Strip => strip_places(),
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) => quick_menu_places(hand),
            (Some(Around::Camera), _) if self.camera_side == camera_track::Side::Right => Zone::CAMERA.iter().map(|z| zones::in_units(*z).mirrored()).collect(),
            (Some(Around::Wheel), _) => Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect(),
            (Some(m), _) => Zone::around(m).iter().map(|z| zones::in_units(*z)).collect(),
            (None, _) => Vec::new(),
        };
        // Here VRChat's wheel can close unseen: the ring has its own close.
        if menu == Some(Around::Wheel) && !self.panels.sheet_open() {
            places.push(wheel_place(Zone::WheelHide));
        }
        // What the camera's tiles say lines up on their side; they say where the camera is not seen yet; the column stands off by what the fit is unsure of.
        // "Finding" only until a look placed them: a width measured by one eye is enough to stand beside it.
        self.panels.camera_tracking(self.camera_side == camera_track::Side::Right,self.camera_watch.is_some() && self.camera_panel_seen_ns.is_none());
        // Lining the tools up by hand (batch 1129 J): offered while where they are is a guess (nothing measured it at this opening, and the person
        // has not lined them up for the avatar worn); Done keeps where they are for that avatar.
        if self.panels.take_line_up_done() {
            self.camera_drag = None;
            self.keep_camera_fit(true);
            self.camera_measuring.by_person = true;
            self.camera_fits_seen = super::camera_reckon::Fits::changed_since();
            super::super::vr_log::line("camera reckon: lined up by the person"); // i18n: not shown (diagnostics)
        }
        if self.panels.take_line_up_reset() {
            self.camera_drag = None;
            self.reset_camera_line_up(true, camera_sandbox);
        }
        let tools_shown = menu == Some(Around::Camera) && !settings.camera_pattern;
        if tools_shown && self.camera_fits_looked.due(Duration::from_secs(1)) {
            self.camera_window_asked(camera_sandbox);
        }
        // Round 2: always in reach while the tools show; offered in full while where they are is a guess.
        let guess = !self.camera_measuring.by_person && !self.camera_measuring.measured;
        self.panels.camera_line_up_state(guess, tools_shown);
        self.camera_lining = self.panels.lining_up() && menu == Some(Around::Camera);
        // Reposition where the eye's picture can be read (SteamVR's compositor gives it), not while lining up by hand.
        let reposition_offered = tools_shown && !self.camera_lining && !self.tune.camera_use_window && cx.steamvr.compositor().is_ok();
        if !reposition_offered && self.camera_reposition.is_measuring() {
            self.camera_reposition.cancel();
            self.retire_looker();
        }
        // Kept on the panel by the avatar's marks while what stands on the copy must stay on the panel: the camera's translations, a code's page.
        self.camera_worn_marks = cx.snap.worn_marks == Some(true);
        self.camera_local_user = cx.snap.camera_local_user;
        self.camera_capture_busy = !matches!(cx.snap.capture.state, crate::state::CaptureState::Idle) || cx.snap.n4n0.photo_countdown.is_some();
        if self.camera_worn_marks_said != cx.snap.worn_marks {
            super::super::vr_log::line(&format!("camera reposition: VRChat says the avatar worn has N4N0's camera marks: {:?}", cx.snap.worn_marks)); // i18n: not shown (diagnostics)
            self.camera_worn_marks_said = cx.snap.worn_marks;
        }
        // Without N4N0's camera marks on the avatar worn the button says to update it (VRChat's outline alone failed every press on the owner's
        // computer, 2026-12-05): never a press that cannot work.
        let shown = self.camera_reposition.shown(now);
        let shown = if cx.snap.worn_marks == Some(false) && shown == super::camera_reposition::Shown::Idle { super::camera_reposition::Shown::NoMarks } else { shown };
        self.panels.camera_reposition_state(reposition_offered.then_some(shown));
        // The QR code mode from its turning on, while it looks for a code (Astra 2026-12-06: only its decoded page asked for keeping, so the
        // camera carried while the code was looked for was not kept).
        let qr_looking = !matches!(cx.snap.camera_tools.qr, crate::controller::camera_tools::Qr::Off);
        self.camera_keep_wanted = super::camera_reposition::keep_wanted(reposition_offered, cx.snap.settings.translate.camera, self.panels.camera_page_up(), qr_looking);
        if !self.camera_lining {
            self.camera_drag = None;
        }
        if menu == Some(Around::Camera) {
            camera_column_out(&mut places, self.camera_clearance, self.camera_side == camera_track::Side::Right);
            // While Reposition shows our markers, they and the line saying so only: the column would cover a marker. A press or burst by the
            // avatar's marks alone hides nothing.
            if self.camera_reposition.frozen().is_some() {
                places.retain(|p| matches!(p.zone, Zone::CameraPattern | Zone::CameraAct | Zone::CameraCaption));
            }
            if let Some(row) = self.panels.share_row_up() {
                zones::caption_under_share(&mut places, row);
            }
        }
        // Hidden: only the way back, and nothing else, whatever VRChat's menu does.
        self.panels.way_back(menu, &mut places);
        self.panels.takeover_place = Some(sheet_place_at(Zone::Takeover, page));
        self.panels.back_place = Some(sheet_place_at(Zone::SheetBack, page));
        self.panels.view_taken = cx.world_status.small_taken;
        self.panels.set_open(menu, places, cx.snap);
        // The standalone menu opens on All tools, and its page closed closes it (its close, Back from All tools).
        if standalone {
            if !self.standalone.homed {
                self.panels.open_all_tools(cx.snap);
                self.standalone.homed = true;
            } else if !self.panels.sheet_open() {
                self.standalone.close();
                super::super::vr_log::line("standalone menu: its page closed, it closes"); // i18n: not shown (a log's line)
            }
        }
        if self.panels.is_empty() {
            self.close(&mut cx);
            self.stuck.beat(false);
            // A capture held in a hand with every menu down is a moment of its own.
            let held = if cx.world_status.small_taken { "no-menu small-taken" } else { "no-menu" };
            self.moments.see(cx.steamvr, held.to_string());
            return Turn::default();
        }
        self.panels.follow(cx.snap, cx.backend.library_version());
        self.panels.serve_assistant(cx.snap);
        self.panels.serve_avatar_gun(cx.snap);
        self.panels.menu_turn(cx.snap);
        self.panels.step_springs(dt);

        // Where everything is this turn.
        let Some(plane) = self.plane else {
            self.stuck.beat(false);
            return Turn::default();
        };
        // On the Quick Menu's hand a sheet rides with it, as the Quick Menu does. From the wheel it has nothing to ride.
        if self.panels.takeover.is_some() && self.takeover_plane.is_none() && menu == Some(Around::Wheel) {
            self.takeover_plane = Some(sheet_plane(&head, settings.vr_size * page));
        }
        // From the camera, beside it: a code is read through it, so it must stay in view.
        if self.panels.takeover.is_some() && self.takeover_plane.is_none() && menu == Some(Around::Camera) {
            let sheet = sheet_plane(&head, settings.vr_size * page);
            let left = -(301.0 * plane.unit + 360.0 * sheet.unit);
            let beside = Matrix34 { m: [[1.0, 0.0, 0.0, left], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
            self.takeover_plane = Some(Plane { frame: space::compose(&plane.frame, &beside), unit: sheet.unit });
        }
        if self.panels.takeover.is_none() || !matches!(menu, Some(Around::Wheel | Around::Camera)) {
            self.takeover_plane = None;
        }
        let sheet_up = self.panels.takeover.is_some();
        let quads: Vec<(Quad, Placed)> = self
            .panels
            .all()
            .map(|p| {
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // The page a code opened, and its bar: stood up on the camera's top edge.
                if matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser) {
                    return (camera_top_plane(&plane).camera_quad_facing(&on_camera_top(p.placed), &head), p.placed);
                }
                let on = if sheet { self.takeover_plane.unwrap_or(plane) } else { plane };
                let near = near(p.zone, sheet_up);
                let placed = clear_of_sheet_at(p.placed, sheet_up, page);
                // Camera tools lie in the fitted panel's own plane, with no spring or depth (camera-core).
                let quad = if menu == Some(Around::Camera) && !sheet { on.camera_quad_facing(&placed, &head) } else { on.quad(&placed, -p.outward(), near) };
                (quad, p.placed)
            })
            .collect();
        // Which part each of `quads` (and `placing`) is: the parts as they are now, before a press later in this turn can open a
        // sheet and add one (REL-2).
        let turn_zones: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();

        // How the parts on the hand follow it (Enzo: "both options"). The pose asked for lies ahead of now by what placing an overlay in the room takes to show, so that with no smoothing nothing
        // trails, and every move of the slider is then that much softer, with no jitter: what is told to SteamVR is where it lies, and it goes there at the next frame.
        // Nothing of the standalone menu rides a hand: it lies where it was placed.
        let hand_now = match open {
            _ if standalone => None,
            Open::Wheel(hand) | Open::QuickMenu(hand) => devices[hand].map(|d| (hand, d)),
            Open::Closed => None,
        };
        let on_this_hand = hand_now.map(|(hand, _)| if menu == Some(Around::Wheel) { (self.tune.wheel(hand), self.tune.wheel_radius * settings.vr_size / 100.0) } else { (self.tune.quick_menu(hand), self.tune.qm_unit * settings.vr_size) });
        let springy = settings.vr_motion == VrMotion::Springy && !cx.snap.settings.reduce_motion;
        let seconds = now.duration_since(self.born).as_secs_f32();
        let mut ahead = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, cx.prediction + 2.0 * cx.frame, &mut ahead);
        // The hand holding the menu, where it is shown from.
        let hand_shown = hand_now.map(|(hand, device)| {
            let pose = ahead[device as usize].device_to_absolute;
            let smooth = match &mut self.smooth {
                Some((was, smooth)) if *was == hand => smooth,
                held => &mut held.insert((hand, Smooth::at(&pose))).1,
            };
            let ms = if menu == Some(Around::Wheel) { settings.vr_smoothing_wheel_ms } else { settings.vr_smoothing_quick_menu_ms };
            (pose, smooth.step(&pose, ms.max(0.0) / 1000.0, dt))
        });
        let jelly = &mut self.jelly;
        let aligning = self.aligning.is_some();
        let from_wheel = self.takeover_plane.is_some();
        let placing: Vec<Placing> = self
            .panels
            .all()
            .zip(&quads)
            .map(|(p, _)| {
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // A sheet from the wheel stays in the room. What is being laid on VRChat's menu goes with the other hand.
                if aligning || (sheet && from_wheel) {
                    return Placing::Room;
                }
                let (Some((sharp, smooth)), Some((frame, unit))) = (hand_shown, on_this_hand) else { return Placing::Room };
                let near = near(p.zone, sheet_up);
                let on_hand = Plane { frame, unit }.quad(&clear_of_sheet_at(p.placed, sheet_up, page), -p.outward(), near).transform;
                // What lies in front of VRChat's menu keeps with it. What lies around it can dance (Enzo).
                if springy && !sheet {
                    let target = space::compose(&sharp, &on_hand);
                    let c = p.placed.rect.center();
                    let soft = (c.x.hypot(c.y) * unit / 0.25).min(1.0);
                    let state = jelly.entry(p.zone).or_insert_with(|| Jelly::at(&target));
                    return Placing::At(state.step(&target, soft, character(p.zone, seconds), dt));
                }
                Placing::At(space::compose(&smooth, &on_hand))
            })
            .collect();
        if hand_now.is_none() || !springy {
            self.jelly.clear();
        }
        if hand_now.is_none() {
            self.smooth = None;
        }

        // Who points at what.
        // A read that failed is not a hand gone: dropping the hover for it paints twice and shows it late.
        if cx.input_read {
            self.pointers = cx.actions.lasers(cx.steamvr, cx.prediction);
        }
        let lasers = self.pointers;
        let triggers = cx.actions.orbit_triggers(cx.steamvr, self.block.blocked());
        // Where each part is seen, smoothed or on its spring, and not where it is going: a pointer on what it sees is on it.
        let where_seen: Vec<(Quad, Placed)> = quads.iter().zip(self.panels.all()).zip(&placing).map(|((q, p), place)| (seen_at(q.0, place, p.shown && has_overlay(&self.handles, p.zone)), q.1)).collect();
        // VRChat's camera panel, while our tools stand around it: a laser by its X is VRChat's alone (`camera_reckon::by_the_close`).
        let camera_panel = self.plane.filter(|_| menu == Some(Around::Camera));
        let mut by_the_x = [false; 2];
        let sheet_unshown = self.sheet_unshown;
        let hits: [Option<(usize, [f32; 2], space::Hit)>; 2] = std::array::from_fn(|i| {
            // The hand that holds the menu points at nothing.
            if matches!(open, Open::Wheel(h) | Open::QuickMenu(h) if h == i) {
                return None;
            }
            lasers[i].and_then(|tip| {
                let (o, d) = space::ray(&tip);
                let hit = laser_on(&where_seen, o, d)?;
                if !sheet_pressable(where_seen[hit.0].1.zone, sheet_unshown) {
                    return None;
                }
                // The line under VRChat's buttons is ours only where its button is: the line-up button is narrower than it (batch 1129 J).
                if where_seen[hit.0].1.zone == Zone::CameraAct && self.panels.all().nth(hit.0).is_some_and(|p| super::panels::hit(&p.items, p.to_logical(hit.1)).is_none()) {
                    return None;
                }
                if camera_panel.is_some_and(|c| Zone::CAMERA.contains(&where_seen[hit.0].1.zone) && super::camera_reckon::by_the_close(&c.frame, c.unit, o, d)) {
                    by_the_x[i] = true;
                    return None;
                }
                Some(hit)
            })
        });
        for hand in 0..2 {
            if by_the_x[hand] && triggers[hand] != self.trigger_was[hand] && triggers[hand] {
                super::super::vr_log::line(&format!("laser: {} pressed by VRChat's camera X, left to VRChat (our camera tools took nothing)", if hand == 0 { "left" } else { "right" })); // i18n: not shown (a log's line)
            }
        }
        // What each hand's stick does where its laser is: moves in the 3D capture lying in the page's hole, or flips the captures on its side panel (K-small-stick, K-carousel).
        let stick_spots: [Option<super::super::worlds::panel::StickSpot>; 2] = std::array::from_fn(|i| hits[i].and_then(|(panel, uv, _)| self.panels.stick_spot(panel, uv)));
        let hands: [HandNow; 2] = std::array::from_fn(|i| HandNow { on_panel: hits[i].is_some(), trigger: triggers[i] });
        let blocked_before = self.block.blocked();
        let blocked = self.block.step(hands, true);
        cx.actions.set_block(blocked);
        // The standalone menu taken by a grip (batch 1202 round 4): that hand's grip is taken from VRChat while its laser is on the menu and while it
        // holds it, by the trigger's rules (one held when the laser came stays VRChat's; one begun on it stays ours until let go); a grip pulled on it
        // with the grip already taken takes it.
        let grips = if cx.input_read { cx.actions.orbit_grips(cx.steamvr, self.grip_block.blocked()) } else { self.grip_was };
        let grip_taken_before = self.grip_block.blocked();
        let grip_hands: [HandNow; 2] = std::array::from_fn(|i| HandNow { on_panel: standalone && (hits[i].is_some() || self.standalone.held() == Some(i)), trigger: grips[i] });
        let grip_taken = self.grip_block.step(grip_hands, standalone);
        cx.actions.set_grip_block(grip_taken);
        if standalone {
            let took: [bool; 2] = std::array::from_fn(|i| grips[i] && !self.grip_was[i] && grip_taken_before[i] && hits[i].is_some());
            let held_hands: [Option<Matrix34>; 2] = std::array::from_fn(|i| devices[i].map(|d| poses[d as usize].device_to_absolute));
            if let Some(grabbed) = self.standalone.grip(took, grips, held_hands, &head) {
                super::super::vr_log::line(&format!("standalone menu: {grabbed:?}")); // i18n: not shown (a log's line)
            }
        }
        self.grip_was = grips;
        self.stuck.beat(blocked != [false; 2] || grip_taken != [false; 2]);
        if hits.iter().any(Option::is_some) {
            self.pointing_since = now;
        }
        let quick_menu = matches!(self.buttons.open(), Open::QuickMenu(_));
        match idle_step(now.duration_since(self.pointing_since), quick_menu, self.idle_looked.map(|t| now.duration_since(t))) {
            IdleStep::Stay => {}
            IdleStep::Look => {
                self.idle_looked = Some(now);
                self.qm_check.idle(now);
            }
            IdleStep::LetGo if quick_menu => {
                self.buttons.reset_because("no press, no laser on our parts and VRChat's Quick Menu not seen for IDLE_UNSEEN (300 s)"); // i18n: not shown (a menu mismatch report's line)
            }
            IdleStep::LetGo => {
                self.buttons.reset_because("no press, no laser on our parts and nothing seen of VRChat's menu for IDLE_OPEN (60 s)"); // i18n: not shown (a menu mismatch report's line)
            }
        }
        // The pointer: the hand that pressed stays; else the right, else the left. A hand that lets go off every part is
        // the pointer until its up is delivered, where it last was (OVERLAY-25: a slider stayed held).
        let (active, let_go) = pointer_hand(self.active, hits.map(|h| h.is_some()), triggers, self.trigger_was, blocked_before);
        if let_go.is_some() {
            self.panels.release();
        }
        self.active = active;
        let pointer = self.active.and_then(|h| hits[h]).map(|(panel, uv, _)| {
            let logical: Pos2 = self.panels.all().nth(panel).map_or(Pos2::ZERO, |p| p.to_logical(uv));
            (panel, logical)
        });
        self.panels.hover(pointer);
        // Where a laser is on the camera's parts, and what a press there hit: a headset's session says what a press did.
        if let Some((zone, at)) = pointer.and_then(|(panel, at)| self.panels.all().nth(panel).map(|p| (p.zone, at))).filter(|(zone, _)| Zone::CAMERA.contains(zone)) {
            let pressing = self.active.is_some_and(|h| triggers[h] != self.trigger_was[h]);
            if pressing || self.laser_said.due(Duration::from_millis(500)) {
                super::super::vr_log::line(&format!("laser: {} on {zone:?} at ({:.0}, {:.0}){}", if self.active == Some(0) { "left" } else { "right" }, at.x, at.y, if pressing { ", trigger changed" } else { "" })); // i18n: not shown (a log's line)
            }
        }
        let mut turn = Turn::default();
        turn.stick_spots = stick_spots;
        // A stick taken on the carousel flips its captures, side to side (its up and down does nothing there).
        if cx.input_read {
            let taken = cx.actions.sticks_taken();
            let flipping = (0..2).find(|&h| taken[h] && stick_spots[h] == Some(super::super::worlds::panel::StickSpot::Flip));
            let x = flipping.and_then(|h| cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)).map(|pads| pads.sticks[h].x)).unwrap_or(0.0);
            turn.clicked |= self.panels.flip_stick(x);
        }
        // Lining up: the corners follow the laser that took them while its trigger is held, wherever it points (its press stays ours until let go).
        if let (Some((hand, grabbed, fixed)), Some(panel)) = (self.camera_drag, camera_panel.filter(|_| self.camera_lining)) {
            match lasers[hand].filter(|_| triggers[hand]) {
                Some(tip) => {
                    let (o, d) = space::ray(&tip);
                    if let Some(now) = super::camera_reckon::laser_spot(&panel.frame, panel.unit, o, d) {
                        match fixed {
                            Some(fixed) => self.camera_reckon.resize_to(fixed, grabbed, now),
                            None => self.camera_reckon.drag_to(grabbed, now),
                        }
                    }
                }
                None => self.camera_drag = None,
            }
        }
        if let Some(h) = self.active {
            let (down, was) = (triggers[h], self.trigger_was[h]);
            let on_line_up = hits[h].is_some_and(|(panel, _, _)| where_seen.get(panel).is_some_and(|(_, p)| p.zone == Zone::CameraLineUp));
            // Only a press that began blocked is the panels'.
            if down && !was && blocked_before[h] && on_line_up && self.camera_lining {
                // On the corners while lining up: a drag, of all of them or, near one, of that corner (the opposite one stays).
                let spot = camera_panel.zip(lasers[h]).and_then(|(panel, tip)| {
                    let (o, d) = space::ray(&tip);
                    super::camera_reckon::laser_spot(&panel.frame, panel.unit, o, d)
                });
                if let Some(spot) = spot {
                    self.camera_drag = Some((h, spot, line_up_corner(spot)));
                    turn.clicked = true;
                }
            } else if down && !was && blocked_before[h] {
                let pressed = self.panels.press(cx.snap);
                turn.clicked |= pressed.clicked;
            } else if !down && was && let_go.is_none() {
                self.panels.release();
            }
        }
        self.trigger_was = triggers;

        // Beams, from the tip to where they end.
        for hand in 0..2 {
            let beam = hits[hand].zip(lasers[hand]).zip(devices[hand]).map(|(((panel, _, hit), tip), device)| laser::Laser {
                device,
                grip: poses[device as usize].device_to_absolute,
                tip,
                eyes: space::position(&head),
                end: hit.point,
                surface: where_seen[panel].0.transform,
                pressed: triggers[hand],
            });
            self.lasers.update(cx.overlay, cx.presenter, hand, beam);
        }

        turn.worlds = self.panels.world_relay(cx.world_status.clone());
        for asked in &turn.worlds {
            match asked {
                super::super::worlds::Relayed::Show(_) | super::super::worlds::Relayed::ShowLocal { .. } => self.showed_view = true,
                super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide) => self.showed_view = false,
                super::super::worlds::Relayed::View(_) => {}
                super::super::worlds::Relayed::Prepare(_) => {}
            }
        }
        // VRChat's own menu, as far as it reaches round its plane, and each part of ours that shows. What is in a sheet's hole is told apart where it is used.
        turn.menus_up = quads.iter().zip(self.panels.all()).filter(|(_, p)| p.shown).map(|((q, _), _)| super::super::worlds::stereo::MenuBox { place: q.transform, width: q.width, height: q.height }).collect();
        if let Some(plane) = self.plane.as_ref() {
            let (width, height) = match menu {
                Some(Around::Wheel) => (218.0, 218.0),
                Some(Around::Camera) => (super::camera_track::PANEL_SIZE[0], super::camera_track::PANEL_SIZE[1]),
                _ => (704.0, 524.0),
            };
            turn.menus_up.push(super::super::worlds::stereo::MenuBox { place: plane.frame, width: width * plane.unit, height: height * plane.unit });
        }
        turn.camera_only = menu == Some(Around::Camera) && self.panels.all().all(|p| !p.shown || Zone::CAMERA.contains(&p.zone));
        turn.small_place = self.panels.small_place_on_sheet().and_then(|hole| small_place_in(&turn_zones, &quads, &placing, hole));
        // Our layer between the capture and VRChat's menu (G1): drawn behind the capture in its own pictures, through the hole and under the sheet round it.
        turn.small_opening = turn.small_place.zip(self.panels.small_place_on_sheet()).and_then(|((at, radius), hole)| {
            use super::super::worlds::opening::{self, Look, Opening};
            let page = turn_zones.iter().position(|z| *z == Zone::Takeover)?;
            let (_, page_quad) = placed_at(&quads, &placing, page)?;
            let half = [hole.width() / 1024.0 * page_quad.width / 2.0, hole.height() / 576.0 * page_quad.height / 2.0];
            let sheet = turn_zones.iter().position(|z| *z == Zone::SheetBack).unwrap_or(page);
            let (sheet_frame, sheet_quad) = placed_at(&quads, &placing, sheet)?;
            let sheet = opening::rect_from(&at, &sheet_frame, sheet_quad.width, sheet_quad.height);
            let accent = super::panels::look::accent();
            Some(Opening::in_sheet(at, half, sheet, radius, Look::ours([accent.r(), accent.g(), accent.b()], super::panels::look::retro())))
        });
        // The stick's up and down scrolls what is on the sheet, unless a hand holds what shows small: that is zoomed with it. The stick that does not walk, as VRChat's turning one.
        // Nor a stick taken to move in the capture or to flip captures: that is what it does then.
        let scrolling = if settings_walk_left(cx.snap) { 1 } else { 0 };
        if (self.panels.sheet_open() || self.panels.web_pointed()) && !cx.world_status.small_held && cx.input_read && !(cx.actions.sticks_taken()[scrolling] && turn.stick_spots[scrolling].is_some()) {
            let hand = scrolling;
            if let Some(pads) = *cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)) {
                self.panels.stick(pads.sticks[hand].y, dt, cx.snap);
            }
        }
        turn.menu_hand = match open {
            Open::Wheel(hand) | Open::QuickMenu(hand) => Some(hand),
            Open::Closed => None,
        };
        if self.hole_logged.due(Duration::from_secs(1)) && cx.world_status.small {
            super::super::vr_log::line(&format!("panel: {} small place {:?} world panel status small {} docked {} shown {} stage {:?}", self.panels.hole_report(), turn.small_place.map(|(at, r)| ([at.m[0][3], at.m[1][3], at.m[2][3]], r)), cx.world_status.small, cx.world_status.small_docked, cx.world_status.shown, cx.world_status.stage)); // i18n: not shown (a log's line)
        }
        // Pictures, then each overlay where it goes.
        // Only the camera's tools ride its hand (`show`).
        if menu != Some(Around::Camera) {
            self.camera_rides = None;
        }
        self.show(&mut cx, &quads, &placing);
        self.last_shown = true;
        let facts = &self.panels.facts;
        let small = if cx.world_status.small_taken { "small-taken" } else if cx.world_status.small_docked { "small-in-its-hole" } else if cx.world_status.small { "small" } else { "" };
        self.moments.see(cx.steamvr, format!("{menu:?} {:?} {:?} {small}", facts.sheet, facts.pointed)); // i18n: not shown (a file's name)
        turn
    }

    /// Whether VRChat's Quick Menu is where the buttons say (I-qm-leave, Enzo 2026-11-13): after a click VRChat got while it is taken as open (one of its own buttons
    /// may have opened its Main Menu in its place), and after the menu button, its row of tabs is looked for in the eye's picture where Orbiters' plane is seen.
    fn quick_menu_looks(&mut self, cx: &Cx<'_, '_>, now: Instant) {
        use super::qm_buttons::{Ask, Sight, Verdict};
        let open = self.buttons.open();
        if open != self.qm_taken {
            self.qm_clicks.reset();
            match open {
                // A wheel taken as open: looks for VRChat's Quick Menu go on, at the last hand's (round 2: ours a ring, VRChat its Quick Menu).
                Open::Wheel(_) => self.qm_check.taken(false, now),
                _ => self.qm_check.taken(matches!(open, Open::QuickMenu(_)), now),
            }
            self.qm_taken = open;
        } else if self.buttons.releases() != self.qm_releases {
            // A press that changed nothing here (round 2: both buttons together left ours closed while VRChat opened its Quick Menu): look as well.
            match open {
                Open::QuickMenu(_) => self.qm_check.taken(true, now),
                _ => self.qm_check.pressed(now),
            }
        }
        self.qm_releases = self.buttons.releases();
        if cx.input_read {
            if let Open::QuickMenu(hand) = open {
                let triggers = cx.actions.orbit_triggers(cx.steamvr, self.block.blocked());
                let pointing = std::array::from_fn(|i| i != hand);
                if self.qm_clicks.step(self.block.blocked(), triggers, pointing) {
                    super::super::vr_log::line("quick menu: VRChat got a click: looking whether its Quick Menu is still there"); // i18n: not shown (a log's line)
                    self.qm_check.clicked(now);
                    // Someone is at VRChat's menu: not a menu forgotten (IDLE_OPEN).
                    self.pointing_since = now;
                }
            }
        }
        if let Some(found) = self.qm_sight.as_mut().and_then(|s| s.take()) {
            if matches!(open, Open::QuickMenu(_)) && found.is_some_and(|n| n >= super::qm_buttons::SEEN_AT_LEAST) {
                // Seen there: what is taken as open is so (IDLE_OPEN).
                self.pointing_since = now;
            }
            let verdict = self.qm_check.found(found, matches!(open, Open::QuickMenu(_)));
            super::super::vr_log::line(&format!("quick menu: tabs found {found:?} in the eye's picture, taken as {open:?}, looked after {:?}, verdict {verdict:?}", self.qm_check.why())); // i18n: not shown (a log's line)
            match (verdict, open) {
                (Some(Verdict::Gone), Open::QuickMenu(_)) => self.buttons.main_menu_opened(),
                (Some(Verdict::NeverOpened), Open::QuickMenu(_)) => self.buttons.not_opened(),
                (Some(Verdict::IdleGone), Open::QuickMenu(_)) => {
                    self.buttons.reset_because("nothing touched for IDLE_OPEN (60 s) and VRChat's Quick Menu seen gone by two looks"); // i18n: not shown (a menu mismatch report's line)
                }
                (Some(Verdict::There), Open::Closed | Open::Wheel(_)) => {
                    if let Some(hand) = self.buttons.last_hand() {
                        self.buttons.seen_open(hand);
                    }
                }
                _ => {}
            }
        }
        let hand = match open {
            Open::QuickMenu(hand) => Some(hand),
            Open::Closed | Open::Wheel(_) => self.buttons.last_hand(),
        };
        if !self.qm_check.look_now(now) {
            return;
        }
        let Some(hand) = hand else { return };
        let mut poses = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
        let role = if hand == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        let Some(device) = cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid) else { return };
        if !poses[0].pose_is_valid {
            return;
        }
        let plane = quick_menu_plane(&poses[device as usize].device_to_absolute, hand, &self.tune, cx.snap.settings.orbit.vr_size);
        let eye = space::compose(&poses[0].device_to_absolute, &cx.steamvr.eye_to_head(vr::compositor::Eye::Left));
        let raw = cx.steamvr.projection_raw(vr::compositor::Eye::Left);
        if self.qm_sight.is_none() {
            let Ok(compositor) = cx.steamvr.compositor() else { return };
            self.qm_sight = Some(Sight::start(compositor.mirror_source(), cx.steamvr.dxgi_adapter_index()));
        }
        if let Some(sight) = self.qm_sight.as_mut() {
            sight.ask(Ask { eye, raw, plane });
        }
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, quads: &[(Quad, Placed)], placing: &[Placing]) {
        let (overlay, presenter) = (cx.overlay, &mut *cx.presenter);
        let (handles, refused, key) = (&mut self.handles, &mut self.refused, &self.key);
        // The sheet's back and its page are one picture, shown by the back's overlay.
        let page_at = self.panels.all().find(|p| p.zone == Zone::SheetBack).zip(self.panels.takeover.as_ref()).and_then(|(back, page)| page_row(back, page));
        let worker_sheet = self.panels.stage.async_pages && page_at.is_some();
        let sheet = &mut self.sheet;
        if page_at.is_none() {
            sheet.leave();
        }
        let mut not_shown = Vec::new();
        let mut short = false;
        self.panels.paint(cx.snap, |panel, changed| {
            if let (Some(top), Zone::SheetBack | Zone::Takeover) = (page_at, panel.zone) {
                if worker_sheet { return; }
                match panel.zone {
                    Zone::SheetBack => sheet.back(panel.pixels(), panel.px, top, changed),
                    _ => sheet.page(panel.pixels(), panel.px, top, changed),
                }
                return;
            }
            // A newly opened sheet gets its back on the next layout turn; wait for that
            // rather than submitting its page as a second, overlapping overlay.
            if panel.zone == Zone::Takeover { return; }
            let handle = part_handle(&mut *handles, &mut *refused, overlay, key, panel.zone, &mut short);
            if handle == 0 || !presenter.show_part(overlay, handle, panel.pixels(), panel.px[0], panel.px[1], changed) {
                not_shown.push(panel.zone);
            }
        });
        self.panels.not_presented(&not_shown);
        if worker_sheet { if let Some(picture) = self.panels.take_sheet_picture() { self.sheet.adopt(picture); } }
        if let Some(top) = page_at.filter(|_| !worker_sheet) {
            if !self.sheet.page {
                if let Some(page) = self.panels.takeover.as_ref().filter(|p| p.painted) {
                    self.sheet.page(page.pixels(), page.px, top, [0, 0, page.px[0], page.px[1]]);
                }
            }
        }
        if let Some(changed) = self.sheet.changed.take() {
            let handle = part_handle(&mut self.handles, &mut self.refused, overlay, &self.key, Zone::SheetBack, &mut short);
            let shown = handle != 0 && presenter.show_part(overlay, handle, self.sheet.pixels(), self.sheet.px[0], self.sheet.px[1], changed);
            // Not taken: what changed is kept and handed over again next turn, and until it shows the sheet takes no press (its
            // controls are the new picture's, what shows is the old one: verify2).
            self.sheet_unshown = sheet_unshown_after(shown, changed, &mut self.sheet.changed);
        }
        if short {
            let gone = self.give_back_hidden(overlay, presenter);
            super::super::vr_log::line(&format!("overlay: SteamVR's slots are all taken; {gone} hidden parts of ours gave theirs back")); // i18n: not shown (a log's line)
        }
        // Width, place, alpha and whether it shows told only when they differ from what this overlay was last told (SteamVR keeps
        // them, hidden or not: LIGHT-VR-5, DOV-27).
        // Around a held camera every part rides the holding controller: in its frame, R = H⁻¹ × T, where T is where it was laid in the room this
        // turn by the hand's pose H. As T = H × G × part, R = G × part: the same each turn while nothing on the camera changes, and the compositor
        // shows it at its own pose of the controller for each frame (batch 1207: placed in the room every 11 ms from a 30 ms prediction, the tools
        // trailed and overshot the panel at a normal pace, "drifting like crazy").
        // The plane laid is already the one shown (turned back by VRChat's lag, [`camera_shown`]): on the controller, hand⁻¹ × part.
        let mount = self.camera_rides;
        let parts = quads.iter().zip(self.panels.all()).zip(placing).map(|(((quad, _), panel), place)| {
            let wanted = if part_shows(panel) {
                let (transform, device) = match place {
                    Placing::At(transform) => (*transform, None),
                    Placing::Room => CameraMount::placement(mount, quad.transform),
                };
                Wanted::Shown { width: quad.width, transform, alpha: panel.appear.alpha(), device }
            } else {
                Wanted::Hidden
            };
            (panel.zone, wanted)
        });
        for zone in tell_parts(cx.overlay, &mut self.sent, &self.handles, parts) {
            if matches!(zone, Zone::CameraPeople | Zone::CameraWorld | Zone::CameraQr) {
                super::super::vr_log::line(&format!("camera first shown: ns={}, zone={:?}, provisional={}", orbiters_core::clock::now_ns(), zone, self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured())); // i18n: not shown (diagnostics)
            }
        }
    }

    /// Everything down and the trigger free, at once.
    fn close(&mut self, cx: &mut Cx<'_, '_>) {
        self.sheet.leave();
        self.block.release();
        cx.actions.set_block([false; 2]);
        self.grip_block.release();
        cx.actions.set_grip_block([false; 2]);
        self.grip_was = [false; 2];
        self.panels.set_open(None, Vec::new(), cx.snap);
        self.panels.menu_turn(cx.snap);
        tell_parts(cx.overlay, &mut self.sent, &self.handles, std::iter::empty());
        for hand in 0..2 {
            self.lasers.update(cx.overlay, cx.presenter, hand, None);
        }
        self.plane = None;
        self.takeover_plane = None;
        self.jelly.clear();
        self.active = None;
        self.trigger_was = [true; 2];
        self.last_shown = false;
    }
}

#[cfg(test)]
mod tests {
    // Two complete opposite strokes from pair6's head-2329 recordings. Each row
    // is (microseconds from the first acceleration, commanded phase, cl, s).
    // The old recorder had no render hand. Feed the preceding *real* poll as
    // that input; its independently recorded room panel is the expected output.
    // This checks the submission, not the age of SteamVR's live render hand.
    fn replay_camera_scene(file: &str, phases: &[&str]) {
        #[derive(serde::Deserialize)]
        struct Clip { grip: [i32; 7], polls: Vec<(i64, String, [i32; 7], [i32; 7])> }
        let clip: Clip = serde_json::from_str(file).unwrap();
        let pose = |p: &[i32; 7]| crate::flight::unpose(p).unwrap();
        let grip = pose(&clip.grip);
        let start = std::time::Instant::now();
        let mut scene = super::SceneHand::default();
        let mut covered = std::collections::BTreeSet::new();
        let mut motion = std::collections::BTreeMap::<&str, f32>::new();
        let reach = super::camera_tool_radius(0.28 / 410.0, 0.0);
        for (i, pair) in clip.polls.windows(2).enumerate() {
            let (before, now) = (&pair[0], &pair[1]);
            let at = start + std::time::Duration::from_micros((now.0 - clip.polls[0].0) as u64);
            let live = pose(&now.2);
            let raw = super::space::compose(&live, &grip);
            let out = scene.submit(at, Some(raw), Some((0, 1, live)), false, false, reach,
                |_| Some((i as u32, pose(&before.2))));
            if i == 0 {
                assert!(out.ride.is_some());
                continue;
            }
            assert!(out.ride.is_none(), "{} {}: {}", now.1, now.0, out.source);
            let expected = pose(&before.3);
            let distance = |p| super::super::camera_lag::corner_distance(&p, &expected, 0.56);
            let shown = out.frame.unwrap();
            let rp = &super::super::camera_reposition::turned_deg;
            let travel = |p| super::super::camera_reposition::apart_m(&raw, &p)
                + 2.0 * reach * (rp(&raw, &p).to_radians() * 0.5).sin();
            if travel(expected) > 0.06025 {
                assert!(distance(shown) < distance(raw) && (0.0597..=0.0601).contains(&travel(shown)), "{}", now.1);
            } else {
                assert!(distance(shown) < 0.00030, "{} {}: recorded corner", now.1, now.0);
            }
            covered.insert(now.1.as_str());
            let max = motion.entry(&now.1).or_default();
            *max = max.max(distance(raw));
        }
        for &phase in phases {
            assert!(covered.contains(phase), "missing {phase}");
            assert!(motion[phase] > 0.00025, "{phase} must distinguish a late latch from the scene");
        }
    }

    #[test]
    fn camera_recorded_carry_brake_and_first_stop_use_the_render_hand() {
        replay_camera_scene(include_str!("../../../tests/fixtures/camera-follow/carry-07.json"), &["carry_0.7_brake", "stop_first"]);
    }

    #[test]
    fn camera_recorded_roll_cruise_and_brake_use_the_render_orientation() {
        replay_camera_scene(include_str!("../../../tests/fixtures/camera-follow/turn-roll.json"), &["turn_300", "turn_300_brake"]);
    }

    #[test]
    fn camera_recorded_fast_carry_uses_the_render_hand() {
        replay_camera_scene(include_str!("../../../tests/fixtures/camera-follow/carry-12.json"), &["carry_1.2"]);
    }

    #[test]
    fn camera_scene_hand_expires_recovers_and_never_owns_a_transfer() {
        let mut scene = super::SceneHand::default();
        let start = std::time::Instant::now();
        let hand = super::Matrix34::IDENTITY;
        let mut place = |ms, id: Option<u32>, d, edge, calibrated| scene.submit(start + std::time::Duration::from_millis(ms),
            Some(hand), Some((0, d, hand)), edge, calibrated, 0.4, |_| {
                assert!(!edge && !calibrated);
                id.map(|id| (id, hand))
            }).ride.is_some();
        assert!(place(0, Some(40), 1, false, false));
        assert!(!place(10, Some(41), 1, false, false));
        assert!(place(80, Some(41), 1, false, false));
        assert!(!place(90, Some(42), 1, false, false));
        assert!(place(91, Some(42), 2, true, false));
        assert!(place(92, Some(42), 2, false, false));
        assert!(!place(105, Some(43), 2, false, false));
        assert!(place(110, None, 2, false, false));
        assert!(place(120, Some(44), 2, false, true));
    }

    /// Batch 1207's cause: the camera's translations are placed on the pose the camera tools publish ([`super::CAMERA_PANEL`]); the
    /// default placement (the reckoning) never published it, so the labels hid for good ("no fresh camera panel pose"). Both
    /// placements publish through one function: the pose as laid, and the viewfinder's picture (410 glyph units wide, 16:9).
    #[test]
    fn the_camera_tools_publish_where_the_picture_is() {
        let unit = 0.001;
        let size = super::camera_picture_size(unit);
        assert!((size[0] - 0.41).abs() < 1e-6, "{size:?}");
        assert!((size[1] / size[0] - 9.0 / 16.0).abs() < 1e-6, "16:9, as VRChat's stream: {size:?}");
        let mut frame = super::Matrix34::IDENTITY;
        frame.m[0][3] = 0.37;
        frame.m[1][3] = 1.21;
        super::publish_camera_panel(&frame, unit, None);
        let got = *orbiters_core::locks::Locked::locked(&super::CAMERA_PANEL);
        let super::CameraPanel { at, size: published, .. } = got.expect("published");
        assert!(at.elapsed() < std::time::Duration::from_secs(5), "fresh");
        assert_eq!(published, size);
    }

    /// Batch 1201 C (Enzo: "I've let the quick menu open for a while and suddenly the quick menu overlay disappeared"; his report of 13:27 showed the parts let
    /// go by IDLE_OPEN with All tools up): the Quick Menu left alone is looked for every 10 s instead of let go at 60 s, and goes untouched and unconfirmed only
    /// after IDLE_UNSEEN; a wheel still goes at IDLE_OPEN.
    #[test]
    fn a_quick_menu_left_open_is_looked_at_rather_than_let_go() {
        use super::{idle_step, IdleStep, IDLE_LOOK_EVERY, IDLE_OPEN, IDLE_UNSEEN};
        use std::time::Duration;
        let s = Duration::from_secs;
        assert_eq!(idle_step(s(59), true, None), IdleStep::Stay);
        assert_eq!(idle_step(IDLE_OPEN, true, None), IdleStep::Look);
        assert_eq!(idle_step(s(65), true, Some(s(5))), IdleStep::Stay, "a look not long ago");
        assert_eq!(idle_step(s(75), true, Some(IDLE_LOOK_EVERY)), IdleStep::Look);
        assert_eq!(idle_step(s(299), true, Some(s(10))), IdleStep::Look, "still looked for, not let go");
        assert_eq!(idle_step(IDLE_UNSEEN, true, Some(s(1))), IdleStep::LetGo);
        assert_eq!(idle_step(IDLE_OPEN, false, None), IdleStep::LetGo, "a wheel goes as before");
        assert_eq!(idle_step(s(30), false, None), IdleStep::Stay);
    }

    /// OVL2-1: both lasers on our parts, the right the pointer with nothing held: the left's pull takes the pointer and is the
    /// press delivered; with the right's trigger held, the left takes nothing.
    #[test]
    fn the_other_hand_s_press_is_not_lost() {
        use super::pointer_hand;
        let both = [true, true];
        assert_eq!(pointer_hand(Some(1), both, [true, false], [false, false], [true, true]), (Some(0), None), "the left's pull: its press");
        assert_eq!(pointer_hand(Some(1), both, [true, true], [false, true], [true, true]), (Some(1), None), "the right mid-press keeps it");
        assert_eq!(pointer_hand(Some(1), both, [true, false], [false, true], [true, true]), (Some(0), Some(1)), "the right let go the same turn: its up first");
        assert_eq!(pointer_hand(Some(1), both, [true, false], [false, false], [false, true]), (Some(1), None), "a pull not begun blocked is VRChat's");
        assert_eq!(pointer_hand(Some(1), [false, true], [true, false], [false, false], [true, true]), (Some(1), None), "the left off our parts");
    }

    /// OVERLAY-25: right presses on a slider, both lasers leave every part while it is held, the right lets go there while
    /// the left points at a part: exactly one release, delivered before the left takes the pointer; coming back without a
    /// press releases nothing more.
    #[test]
    fn a_release_off_every_part_is_delivered_once_before_the_other_hand_points() {
        use super::pointer_hand;
        // (laser on a part [left, right], triggers [left, right])
        let turns = [
            ([false, true], [false, false]),
            ([false, true], [false, true]),  // the right presses on the slider
            ([false, false], [false, true]), // both off every part, the right still held
            ([true, false], [false, false]), // the right lets go off every part, the left points
            ([true, true], [false, false]),  // back, no press
            ([true, true], [false, false]),
        ];
        let (mut active, mut was, mut releases, mut pointers) = (None, [false; 2], 0, Vec::new());
        for (on, triggers) in turns {
            let (now, let_go) = pointer_hand(active, on, triggers, was, [false; 2]);
            if let_go.is_some() {
                releases += 1;
            }
            active = now;
            // As the turn does after it: the pointer's own up, unless delivered above.
            if let Some(h) = active {
                if !triggers[h] && was[h] && let_go.is_none() {
                    releases += 1;
                }
            }
            pointers.push(active);
            was = triggers;
        }
        assert_eq!(releases, 1);
        assert_eq!(pointers, [Some(1), Some(1), Some(1), Some(0), Some(0), Some(0)], "the left keeps the pointer it took");
        // A hand still held off every part stays the pointer; one that points keeps it as before.
        assert_eq!(pointer_hand(Some(1), [true, false], [false, true], [false, true], [false; 2]), (Some(1), None));
        assert_eq!(pointer_hand(Some(0), [true, true], [false, false], [false, false], [false; 2]), (Some(0), None));
        assert_eq!(pointer_hand(None, [true, true], [false, false], [false, false], [false; 2]), (Some(1), None));
        assert_eq!(pointer_hand(Some(0), [false, false], [false, false], [false, false], [false; 2]), (None, None), "no press, nothing to let go");
    }

    /// verify2: a sheet picture SteamVR did not take keeps its damage for the next turn, and the sheet takes no press until a picture
    /// is shown; the tiles beside it stay pressable.
    #[test]
    fn an_unshown_sheet_keeps_its_damage_and_takes_no_press() {
        use super::{sheet_pressable, sheet_unshown_after, Zone};
        let mut pending = None;
        assert!(sheet_unshown_after(false, [10, 10, 50, 50], &mut pending));
        assert_eq!(pending, Some([10, 10, 50, 50]));
        assert!(sheet_unshown_after(false, [0, 20, 30, 80], &mut pending));
        assert_eq!(pending, Some([0, 10, 50, 80]), "both kept");
        assert!(!sheet_pressable(Zone::Takeover, true) && !sheet_pressable(Zone::SheetBack, true));
        assert!(sheet_pressable(Zone::WingWorlds, true), "the side tiles stay pressable");
        let mut pending = None;
        assert!(!sheet_unshown_after(true, [0, 0, 1, 1], &mut pending));
        assert_eq!(pending, None);
        assert!(sheet_pressable(Zone::Takeover, false));
    }

    /// REL-2: the panels as they were at the top of the turn (nine wing parts, the "len is 9" of the panic) and a press that
    /// opened the Worlds sheet since: no small place this turn, no panic; with the page in the snapshot, the place as before.
    #[test]
    fn a_sheet_opened_by_a_press_this_turn_is_not_indexed_past_the_snapshot() {
        use super::{placed_at, small_place_in, Placing, Quad, Zone};
        use crate::overlay::orbit::zones::Placed;
        let part = |zone| {
            let quad = Quad { transform: super::Matrix34::IDENTITY, width: 1.0, height: 0.5625 };
            (quad, Placed { zone, rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0)), center: egui::pos2(0.0, 0.0), unit: 1.0 })
        };
        let wing = [
            Zone::WingYouTube, Zone::WingWorlds, Zone::WingInstances, Zone::WingName, Zone::WingAll, Zone::QmCaption, Zone::WingTalk, Zone::WingPictures,
            Zone::WingPlaying,
        ];
        let quads: Vec<_> = wing.iter().map(|z| part(*z)).collect();
        let placing = vec![Placing::Room; quads.len()];
        let hole = egui::Rect::from_min_size(egui::pos2(312.0, 88.0), egui::vec2(400.0, 400.0));
        // The parts of now: the sheet's back and page added by the press.
        let now: Vec<Zone> = wing.iter().copied().chain([Zone::SheetBack, Zone::Takeover]).collect();
        assert_eq!(now.iter().position(|z| *z == Zone::Takeover), Some(10), "what the old code indexed `quads` with");
        assert_eq!(small_place_in(&wing, &quads, &placing, hole), None);
        assert!(placed_at(&quads, &placing, 9).is_none() && placed_at(&quads, &placing, usize::MAX).is_none());
        // Next turn: the snapshot has the page.
        let quads: Vec<_> = now.iter().map(|z| part(*z)).collect();
        let mut placing = vec![Placing::Room; quads.len()];
        let (at, radius) = small_place_in(&now, &quads, &placing, hole).expect("the page is in the snapshot");
        assert_eq!(at.m[0][3], 0.0, "the hole's centre is the page's");
        assert!(radius > 0.0);
        let mut moved = super::Matrix34::IDENTITY;
        moved.m[1][3] = 2.0;
        placing[10] = Placing::At(moved);
        assert_eq!(small_place_in(&now, &quads, &placing, hole).unwrap().0.m[1][3], 2.0, "where the page is placed");
    }

    /// LIGHT-VR-5: a part's width and alpha are told to SteamVR when they change, and only then; an overlay made anew
    /// (even under a handle SteamVR used before) and a call SteamVR refused are told again.
    #[test]
    fn unchanged_overlay_properties_are_not_told_again() {
        use super::{Sent, Zone};
        let mut sent = Sent::default();
        let mut calls = Vec::new();
        let turn = |sent: &mut Sent, zone: Zone, handle: u64, width: f32, alpha: f32, calls: &mut Vec<&'static str>| {
            let told = sent.to(zone, handle);
            told.width.send(width, |_| {
                calls.push("width");
                Ok::<(), i32>(())
            });
            told.alpha.send(alpha, |_| {
                calls.push("alpha");
                Ok::<(), i32>(())
            });
        };
        turn(&mut sent, Zone::WingWorlds, 7, 0.2, 1.0, &mut calls);
        assert_eq!(calls, ["width", "alpha"], "a new overlay is told everything");
        calls.clear();
        for _ in 0..10 {
            turn(&mut sent, Zone::WingWorlds, 7, 0.2, 1.0, &mut calls);
        }
        assert!(calls.is_empty(), "nothing changed, nothing told: {calls:?}");
        turn(&mut sent, Zone::WingWorlds, 7, 0.2, 1.000_001, &mut calls);
        assert_eq!(calls, ["alpha"], "the smallest change is told");
        calls.clear();
        turn(&mut sent, Zone::WingWorlds, 7, 0.2, -0.0, &mut calls);
        turn(&mut sent, Zone::WingWorlds, 7, 0.2, 0.0, &mut calls);
        assert_eq!(calls, ["alpha", "alpha"], "compared bit for bit");
        calls.clear();
        // Given back and made again under the same handle value: told everything again.
        sent.forget(7);
        turn(&mut sent, Zone::WingWorlds, 7, 0.2, 0.0, &mut calls);
        assert_eq!(calls, ["width", "alpha"]);
        calls.clear();
        // Another handle for the part: told everything.
        turn(&mut sent, Zone::WingWorlds, 8, 0.2, 0.0, &mut calls);
        assert_eq!(calls, ["width", "alpha"]);
        calls.clear();
        // Another part keeps its own.
        turn(&mut sent, Zone::SheetBack, 9, 0.2, 0.0, &mut calls);
        assert_eq!(calls, ["width", "alpha"]);
        // A refused call is told again next turn.
        let mut tries = 0;
        let told = sent.to(Zone::SheetBack, 9);
        assert!(told.alpha.send(0.5, |_| {
            tries += 1;
            Err(1)
        }));
        assert!(told.alpha.send(0.5, |_| {
            tries += 1;
            Ok::<(), i32>(())
        }));
        assert!(!told.alpha.send(0.5, |_| Ok::<(), i32>(())));
        assert_eq!(tries, 2);
    }

    /// DOV-27: at rest SteamVR is told nothing of the parts: not whether they show (it was asked back for every part and every
    /// overlay not up, each turn), not the place they keep, not to hide again what is hidden. What changes is told once; a refused
    /// show and an overlay made anew are told again; closing hides what is up, once.
    #[test]
    fn resting_parts_tell_steamvr_nothing() {
        use super::{tell_parts, Sent, Tell, Wanted, Zone};
        use std::cell::{Cell, RefCell};
        #[derive(Default)]
        struct Recorder {
            calls: RefCell<Vec<(&'static str, u64)>>,
            refuse_show: Cell<bool>,
        }
        impl Tell for Recorder {
            fn show(&self, h: u64) -> Result<(), i32> {
                self.calls.borrow_mut().push(("show", h));
                if self.refuse_show.get() { Err(1) } else { Ok(()) }
            }
            fn hide(&self, h: u64) -> Result<(), i32> {
                self.calls.borrow_mut().push(("hide", h));
                Ok(())
            }
            fn width(&self, h: u64, _: f32) -> Result<(), i32> {
                self.calls.borrow_mut().push(("width", h));
                Ok(())
            }
            fn transform(&self, h: u64, _: Option<u32>, _: &super::Matrix34) -> Result<(), i32> {
                self.calls.borrow_mut().push(("transform", h));
                Ok(())
            }
            fn alpha(&self, h: u64, _: f32) -> Result<(), i32> {
                self.calls.borrow_mut().push(("alpha", h));
                Ok(())
            }
        }
        let at = |x: f32| {
            let mut m = super::Matrix34::IDENTITY;
            m.m[0][3] = x;
            m
        };
        let up = [Zone::WingWorlds, Zone::WingAll, Zone::QmCaption, Zone::SheetBack];
        // Parts up, and three overlays of parts that were up once (the wheel's, the camera's) and are not now.
        let mut handles: HashMap<Zone, u64> = up.iter().copied().zip(1..).collect();
        handles.extend([(Zone::WheelWorlds, 5), (Zone::WheelAll, 6), (Zone::CameraQr, 7)]);
        let wanted = |i: usize, x: f32| Wanted::Shown { width: 0.1 + i as f32 / 100.0, transform: at(x + i as f32), alpha: 1.0, device: None };
        fn told(tell: &Recorder, sent: &mut Sent, handles: &HashMap<Zone, u64>, parts: Vec<(Zone, Wanted)>) -> (Vec<(&'static str, u64)>, Vec<Zone>) {
            let shown = tell_parts(tell, sent, handles, parts.into_iter());
            (std::mem::take(&mut *tell.calls.borrow_mut()), shown)
        }
        let (tell, mut sent) = (Recorder::default(), Sent::default());
        macro_rules! turn {
            ($parts:expr) => {
                told(&tell, &mut sent, &handles, $parts)
            };
        }
        let resting = || up.iter().enumerate().map(|(i, z)| (*z, wanted(i, 0.0))).collect::<Vec<_>>();
        // The menu opens: each part up is told everything and shown, each other overlay hidden. Then a hundred turns at rest.
        let (opening, shown) = turn!(resting());
        let mut at_rest = 0;
        for _ in 0..100 {
            let (calls, shown) = turn!(resting());
            at_rest += calls.len();
            assert!(shown.is_empty());
        }
        println!("SteamVR calls with {} parts up and 3 other overlays: {} as the menu opens, {at_rest} in 100 turns at rest", up.len(), opening.len());
        assert_eq!(at_rest, 0, "calls in 100 resting turns");
        assert_eq!(opening.len(), up.len() * 4 + 3, "{opening:?}");
        assert_eq!(shown, up);
        // The hand moves one part: its place alone.
        let mut moved = resting();
        moved[1].1 = wanted(1, 0.5);
        assert_eq!(turn!(moved.clone()).0, [("transform", 2)]);
        assert!(turn!(moved.clone()).0.is_empty());
        // A part not up any more (no picture yet, or faded away) is hidden once, and stays so with nothing told.
        moved[2].1 = Wanted::Hidden;
        assert_eq!(turn!(moved.clone()).0, [("hide", 3)]);
        for _ in 0..10 {
            assert!(turn!(moved.clone()).0.is_empty());
        }
        // Up again where it was: shown, nothing else (SteamVR kept its width, place and alpha).
        let (calls, shown) = turn!(resting());
        assert_eq!((calls, shown), (vec![("transform", 2), ("show", 3)], vec![Zone::QmCaption]));
        // Closed: what is up is hidden once; turn after turn with nothing up tells nothing.
        let (mut calls, _) = turn!(Vec::new());
        let closed: usize = (0..100).map(|_| turn!(Vec::new()).0.len()).sum();
        println!("closing: {} calls, then {closed} in 100 turns closed", calls.len());
        calls.sort();
        assert_eq!(calls, [("hide", 1), ("hide", 2), ("hide", 3), ("hide", 4)]);
        assert_eq!(closed, 0);
        // A show SteamVR refused is told again next turn, until it takes.
        tell.refuse_show.set(true);
        let one = vec![(Zone::WingWorlds, wanted(0, 0.0))];
        assert_eq!(turn!(one.clone()).0, [("show", 1)]);
        assert_eq!(turn!(one.clone()).0, [("show", 1)]);
        tell.refuse_show.set(false);
        assert_eq!(turn!(one.clone()).0, [("show", 1)]);
        assert!(turn!(one.clone()).0.is_empty());
        // An overlay given back and made again (or another handle for the part) is told everything.
        sent.forget(1);
        assert_eq!(turn!(one.clone()).0.len(), 4);
        handles.insert(Zone::WingWorlds, 9);
        assert_eq!(turn!(one).0, [("width", 9), ("transform", 9), ("alpha", 9), ("show", 9)]);
    }

    /// Batch 1207: around a held camera a part rides the holding controller. What SteamVR is told is its place on that controller, which
    /// stays the part's place on the panel's hand-frame (G × part) however fast the hand goes or turns, so the compositor alone moves it,
    /// by its own pose of the controller at each frame; a pass tells it on the other controller, a let-go back in the room.
    #[test]
    fn camera_tools_ride_the_holding_controller() {
        use super::{space, tell_parts, Sent, Tell, Wanted, Zone};
        use std::cell::RefCell;
        #[derive(Default)]
        struct Recorder(RefCell<Vec<(u64, Option<u32>, super::Matrix34)>>);
        impl Tell for Recorder {
            fn show(&self, _: u64) -> Result<(), i32> { Ok(()) }
            fn hide(&self, _: u64) -> Result<(), i32> { Ok(()) }
            fn width(&self, _: u64, _: f32) -> Result<(), i32> { Ok(()) }
            fn alpha(&self, _: u64, _: f32) -> Result<(), i32> { Ok(()) }
            fn transform(&self, h: u64, device: Option<u32>, m: &super::Matrix34) -> Result<(), i32> {
                self.0.borrow_mut().push((h, device, *m));
                Ok(())
            }
        }
        let turned = |deg: [f32; 3], at: [f32; 3]| {
            let (a, b, c) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
            let x = super::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, a.cos(), -a.sin(), 0.0], [0.0, a.sin(), a.cos(), 0.0]] };
            let y = super::Matrix34 { m: [[b.cos(), 0.0, b.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-b.sin(), 0.0, b.cos(), 0.0]] };
            let z = super::Matrix34 { m: [[c.cos(), -c.sin(), 0.0, 0.0], [c.sin(), c.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
            let mut m = space::compose(&space::compose(&x, &y), &z);
            for i in 0..3 {
                m.m[i][3] = at[i];
            }
            m
        };
        // The panel in the left hand's frame and a tool beside it on the panel (G × part), and a hand at 1.5 m/s turning 350°/s.
        let on_hand = turned([-20.0, 10.0, 5.0], [0.02, 0.08, -0.06]);
        let hand = |t: f32| turned([350.0 * t, 120.0 * (t * 9.0).sin(), 40.0 * (t * 7.0).cos()], [-0.2 + 1.5 * t, 1.2 + 0.1 * (t * 8.0).sin(), -0.3]);
        let handles: HashMap<Zone, u64> = [(Zone::CameraQr, 7)].into_iter().collect();
        let (tell, mut sent) = (Recorder::default(), Sent::default());
        let mut turn = |h: &super::Matrix34, device: Option<u32>| {
            let room = space::compose(h, &on_hand); // where the layout lays it this turn (T = H × G × part)
            let transform = match device {
                Some(_) => space::compose(&space::inverse(h), &room),
                None => room,
            };
            tell_parts(&tell, &mut sent, &handles, std::iter::once((Zone::CameraQr, Wanted::Shown { width: 0.05, transform, alpha: 1.0, device })));
        };
        for k in 0..60 {
            turn(&hand(k as f32 * 0.011), Some(3));
        }
        let near = |a: &super::Matrix34, b: &super::Matrix34| a.m.iter().flatten().zip(b.m.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-4);
        let told = std::mem::take(&mut *tell.0.borrow_mut());
        assert!(!told.is_empty());
        for (h, device, m) in &told {
            assert_eq!((*h, *device), (7, Some(3)));
            assert!(near(m, &on_hand), "told {m:?}, on the hand {on_hand:?}");
        }
        // Passed to the right controller (device 4): told there at once. Let go: back in the room where it was.
        turn(&hand(0.7), Some(4));
        assert_eq!(tell.0.borrow().last().map(|t| t.1), Some(Some(4)));
        let last = hand(0.71);
        turn(&last, None);
        let (_, device, m) = *tell.0.borrow().last().unwrap();
        assert_eq!(device, None);
        assert!(near(&m, &space::compose(&last, &on_hand)));
    }

    #[test]
    fn camera_takeover_preserves_held_and_independent_views() {
        let mut turn=super::Turn::default();
        let mut borrowed=true;
        super::camera_takeover_view(&mut turn,&mut borrowed,false);
        assert!(!borrowed);
        assert!(matches!(turn.worlds.as_slice(),[super::super::super::worlds::Relayed::View(super::super::super::worlds::panel::Action::Hide)]));
        let mut turn=super::Turn::default();
        let mut borrowed=true;
        super::camera_takeover_view(&mut turn,&mut borrowed,true);
        assert!(turn.worlds.is_empty() && !borrowed);
        super::camera_takeover_view(&mut turn,&mut borrowed,false);
        assert!(turn.worlds.is_empty(), "taking the view gave it independent ownership");
    }
    use super::*;
    use orbiters_core::settings::OrbitSettings;

    /// Enzo, 2026-11-14: the 3D view found SteamVR's 128 overlay slots taken. A part refused is asked for again (it was kept as 0 for good,
    /// never to show), and the parts not up give their slots back for the view, to be made again, whole, when they next show.
    #[test]
    fn parts_give_their_slots_back_and_a_refused_part_is_made_once_there_is_room() {
        use crate::overlay::slots::fake::{Process, World, ALL};
        use crate::overlay::slots::Slots as _;
        let world = std::cell::RefCell::new(World::default());
        let (others, us) = (Process { world: &world, id: 1 }, Process { world: &world, id: 2 });
        let (mut handles, mut refused) = (HashMap::new(), HashMap::new());
        let t0 = Instant::now();
        let key = "cc.orbiters.desktop.orbit";
        // The wheel and the camera's tiles were up once; Enzo is on a page now.
        let wheel = [Zone::WheelWorlds, Zone::WheelAll, Zone::WheelCaption, Zone::CameraQr, Zone::CameraRecord];
        for zone in wheel.into_iter().chain([Zone::WingWorlds, Zone::SheetBack]) {
            assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Ok((_, true))));
        }
        let taken = world.borrow().overlays.len();
        others.take(ALL - taken);
        // No room: refused, not kept, not asked again at once, asked again a moment later.
        assert_eq!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0), Err(Some(crate::overlay::slots::LIMIT_EXCEEDED)));
        assert!(!handles.contains_key(&Zone::WheelPictures));
        assert_eq!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0 + Duration::from_millis(100)), Err(None));
        // The view needs room: what is not up goes back, what is up stays.
        let gone = hidden_parts(&mut handles, &[Zone::WingWorlds, Zone::SheetBack], |_| false);
        for h in &gone {
            us.destroy(*h).unwrap();
        }
        assert_eq!(gone.len(), wheel.len());
        assert_eq!(world.borrow().free(), wheel.len());
        assert!(handles.contains_key(&Zone::WingWorlds) && handles.contains_key(&Zone::SheetBack));
        // A part seen is never taken away, up or not.
        let seen = *handles.get(&Zone::WingWorlds).unwrap();
        assert!(hidden_parts(&mut handles, &[], |h| h == seen).iter().all(|h| *h != seen));
        // The refused one comes once room is there and its moment passed; one given back is made again (no key left in use).
        assert!(matches!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelPictures, t0 + REFUSED_WAITS), Ok((_, true))));
        assert!(matches!(part_made(&mut handles, &mut refused, &us, key, Zone::WheelWorlds, t0 + REFUSED_WAITS), Ok((_, true))));
    }

    /// Enzo, 2026-12-03 (0.3.13-dev.65, his headset): the camera's tools never showed, the pointer stopping on buttons that were not there,
    /// until N4N0 was restarted: SteamVR's slots were all taken (error 13 ×372 in his log) while the wheel's and the Quick Menu's parts kept
    /// theirs, hidden. Now a part refused for want of room makes room at once and shows the next turn, without a restart; and until it has
    /// an overlay no laser stops on it.
    #[test]
    fn the_camera_s_tools_show_when_slots_run_out_and_are_never_pressed_unseen() {
        use crate::overlay::slots::fake::{Process, World, ALL};
        use crate::overlay::slots::Slots as _;
        let world = std::cell::RefCell::new(World::default());
        let (others, us) = (Process { world: &world, id: 1 }, Process { world: &world, id: 2 });
        let (mut handles, mut refused) = (HashMap::new(), HashMap::new());
        let t0 = Instant::now();
        let key = "cc.orbiters.desktop.orbit";
        // The wheel, its bloom and the Quick Menu's tiles were up earlier; other programs took the rest.
        let earlier = [Zone::WheelWorlds, Zone::WheelAll, Zone::WheelCaption, Zone::WingWorlds];
        for zone in earlier {
            assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Ok((_, true))));
        }
        let taken = world.borrow().overlays.len();
        others.take(ALL - taken);
        // The camera opens: its tiles are refused, and are seen nowhere (a laser passes through).
        let camera = [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraQr];
        for zone in camera {
            assert_eq!(part_made(&mut handles, &mut refused, &us, key, zone, t0), Err(Some(crate::overlay::slots::LIMIT_EXCEEDED)));
            assert!(!has_overlay(&handles, zone));
            let quad = Quad { transform: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, -0.5]] }, width: 0.1, height: 0.1 };
            assert_eq!(seen_at(quad, &Placing::Room, has_overlay(&handles, zone)).width, 0.0);
        }
        // Room is made from the hidden parts at once; the same turn's refusal does not hold the camera's tiles back a second.
        let gone = make_room(&mut handles, &mut refused, &camera, |_| false);
        for h in &gone {
            us.destroy(*h).unwrap();
        }
        assert_eq!(gone.len(), earlier.len());
        for zone in camera {
            assert!(matches!(part_made(&mut handles, &mut refused, &us, key, zone, t0 + Duration::from_millis(11)), Ok((_, true))), "{zone:?}");
            assert!(has_overlay(&handles, zone));
        }
        // A page shows on its sheet's back.
        assert!(!has_overlay(&handles, Zone::Takeover));
        handles.insert(Zone::SheetBack, 99);
        assert!(has_overlay(&handles, Zone::Takeover));
    }

    /// Round 5's judges: the wing's tiles ran into a sheet's right edge. It moves away, and only with a sheet up.
    #[test]
    fn a_wing_stands_off_a_sheet_and_only_a_wing() {
        let place = |zone, x: f32| Placed { zone, rect: egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(80.0, 80.0)), center: egui::Pos2::ZERO, unit: 1.0 };
        let right = place(Zone::WingWorlds, 400.0);
        let (with, without) = (clear_of_sheet(right, true).rect.left(), clear_of_sheet(right, false).rect.left());
        assert!(with > without && without >= 400.0 + 6.0, "at least a tile's gap: {with} {without}");
        assert!(clear_of_sheet(place(Zone::WingWorlds, -480.0), true).rect.left() < -480.0);
        let sheet = place(Zone::Takeover, 0.0);
        assert_eq!(clear_of_sheet(sheet, true).rect.left(), sheet.rect.left());
        assert!(clear_of_sheet(sheet, true).rect.top() < sheet.rect.top(), "clear of VRChat's tab row");
    }

    /// OWNER DECISION (Enzo, repeatedly; latest 2026-11-13): the Quick Menu's side tiles stay while a page is open. Where a headset has them then, on either hand's
    /// side and in the strip, each is clear of the page and its head, and of the other tiles. Do not remove: see AGENTS.md, "Owner decisions".
    #[test]
    fn the_page_grows_from_its_foot_and_the_side_tiles_stay_beside_it_at_every_size() {
        use orbiters_core::settings::OrbitSettings;
        for page in OrbitSettings::PAGE_SIZES_VR {
            let laid = [Zone::SheetBack, Zone::Takeover].map(|z| clear_of_sheet_at(sheet_place_at(z, page), true, page).rect);
            let (back, take) = (laid[0], laid[1]);
            // The same shape at every size: what is painted on it is the same picture, only larger or smaller.
            let plain = sheet_place(Zone::Takeover).rect;
            assert!((take.aspect_ratio() - plain.aspect_ratio()).abs() < 1e-3, "{page}");
            assert!((take.width() / plain.width() - page).abs() < 1e-3, "{page}");
            // Its foot stays where it is (never further over VRChat's tab row), its head on top of it.
            assert!((take.bottom() - clear_of_sheet(sheet_place(Zone::Takeover), true).rect.bottom()).abs() < 1e-3, "{page}");
            // Its backing and head round it as at today's size, only scaled.
            let plain_back = clear_of_sheet(sheet_place(Zone::SheetBack), true).rect;
            let plain_take = clear_of_sheet(sheet_place(Zone::Takeover), true).rect;
            assert!(((back.top() - take.top()) - (plain_back.top() - plain_take.top()) * page).abs() < 1e-2 && back.contains_rect(take), "{page}: {back:?} {take:?}");
            // The side tiles beside it, whole, never under it.
            for hand in 0..2 {
                for p in quick_menu_places(hand).into_iter().filter(|p| Zone::WING.contains(&p.zone)) {
                    let at = clear_of_sheet_at(p, true, page).rect;
                    assert!(!at.intersects(take) && !at.intersects(back), "{page} {:?}: {at:?} on {take:?}", p.zone);
                }
            }
        }
    }

    #[test]
    fn side_tiles_stay_beside_a_page() {
        let page = [Zone::SheetBack, Zone::Takeover].map(|z| clear_of_sheet(sheet_place(z), true).rect);
        for (layout, places) in [("right hand", quick_menu_places(0)), ("left hand", quick_menu_places(1)), ("strip", strip_places())] {
            let laid: Vec<Placed> = places.iter().map(|p| clear_of_sheet(*p, true)).collect();
            if layout != "strip" {
                assert!(Zone::WING.iter().all(|z| laid.iter().any(|p| p.zone == *z)), "{layout}: the whole wing");
            }
            for a in &laid {
                assert!(page.iter().all(|r| !r.intersects(a.rect)), "{layout}: {:?} {:?} over the page {page:?}", a.zone, a.rect);
            }
        }
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// Runs presses (hand, from, to) in ms and says what is open at the end.
    fn run(buttons: &mut MenuButtons, t0: Instant, presses: &[(usize, u64, u64)], until: u64) -> Open {
        let mut open = buttons.open();
        for ms in (0..=until).step_by(11) {
            let down = std::array::from_fn(|hand| presses.iter().any(|&(h, a, b)| h == hand && (a..b).contains(&ms)));
            open = buttons.step(down, at(t0, ms));
        }
        open
    }

    /// [`run`] from `from` ms on, so that a press under way at `from` goes on.
    fn run_span(buttons: &mut MenuButtons, t0: Instant, presses: &[(usize, u64, u64)], from: u64, until: u64) -> Open {
        let mut open = buttons.open();
        for ms in (from..=until).step_by(11) {
            let down = std::array::from_fn(|hand| presses.iter().any(|&(h, a, b)| h == hand && (a..b).contains(&ms)));
            open = buttons.step(down, at(t0, ms));
        }
        open
    }

    fn fresh(t0: Instant) -> MenuButtons {
        let mut b = MenuButtons::default();
        b.step([false; 2], t0);
        b
    }

    #[test]
    fn a_short_press_is_the_quick_menu_and_a_long_one_the_wheel_on_that_hand() {
        let t0 = Instant::now();
        assert_eq!(run(&mut fresh(t0), t0, &[(1, 100, 250)], 400), Open::QuickMenu(1), "on the hand that opened it");
        assert_eq!(run(&mut fresh(t0), t0, &[(0, 100, 250)], 400), Open::QuickMenu(0));
        assert_eq!(run(&mut fresh(t0), t0, &[(0, 100, 900)], 700), Open::Wheel(0), "while still held");
        assert_eq!(run(&mut fresh(t0), t0, &[(1, 100, 900)], 1000), Open::Wheel(1), "and after it");
    }

    /// What Enzo saw: the Quick Menu's parts going when it opened and coming when it closed.
    #[test]
    fn opening_the_other_menu_takes_the_first_s_place_and_never_turns_it_inside_out() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        // A held press of the other hand over the Quick Menu: VRChat does nothing at all (sandbox, 2026-11-30), and neither do these; its own hand's
        // short press closes it.
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        assert_eq!(run(&mut b, t0, &[(0, 400, 1100)], 1200), Open::QuickMenu(1));
        assert_eq!(run(&mut b, t0, &[(1, 1300, 1400)], 1500), Open::Closed);
        // Then the Quick Menu opens with its first press, and closes with its second.
        assert_eq!(run(&mut b, t0, &[(1, 1600, 1700)], 1800), Open::QuickMenu(1));
        assert_eq!(run(&mut b, t0, &[(1, 1900, 2000)], 2100), Open::Closed);
        // A tap with a wheel open closes it on its own hand (Enzo), and it takes another for the Quick Menu; on the other hand, it closes the wheel and opens
        // the Quick Menu on that hand at once (sandbox, 2026-11-30: shots/L/campaign/sheet-35-otherhand-wheel).
        assert_eq!(run(&mut b, t0, &[(0, 2200, 2900)], 3000), Open::Wheel(0));
        assert_eq!(run(&mut b, t0, &[(0, 3100, 3200)], 3300), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(0, 3310, 3390)], 3400), Open::QuickMenu(0));
        assert_eq!(run(&mut b, t0, &[(0, 3405, 3480)], 3490), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(0, 3800, 4500)], 4600), Open::Wheel(0), "then a hold: the wheel");
        assert_eq!(run(&mut b, t0, &[(1, 4700, 4800)], 4900), Open::QuickMenu(1), "the other hand's tap: the Quick Menu there");
        assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::Closed);
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 3310, 3390)], 3400), Open::QuickMenu(1));
        // Enzo: a Quick Menu opened on the other hand closes the first, and is the one open: the next press there closes it.
        assert_eq!(run(&mut b, t0, &[(0, 3400, 3500)], 3600), Open::QuickMenu(0));
        assert_eq!(run(&mut b, t0, &[(1, 3700, 3800)], 3900), Open::QuickMenu(1));
        assert_eq!(run(&mut b, t0, &[(1, 4000, 4100)], 4200), Open::Closed);
        // A wheel on the other hand takes the place of the first.
        assert_eq!(run(&mut b, t0, &[(0, 4300, 5000)], 5100), Open::Wheel(0));
        assert_eq!(run(&mut b, t0, &[(1, 5200, 5900)], 6000), Open::Wheel(1));
    }

    /// Enzo: walking closes VRChat's menu, and left the parts inside out.
    #[test]
    fn walking_closes_the_quick_menu_and_the_next_press_opens_it() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        b.walking();
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 400, 500)], 600), Open::QuickMenu(1), "open with the next press, not inside out");
        // The wheel stays: its stick is what picks its slices.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 900)], 1000), Open::Wheel(0));
        b.walking();
        assert_eq!(b.open(), Open::Wheel(0));
    }

    #[test]
    fn a_button_already_held_when_this_starts_presses_nothing() {
        let t0 = Instant::now();
        let mut b = MenuButtons::default();
        assert_eq!(b.step([true, false], t0), Open::Closed);
        assert_eq!(b.step([true, false], at(t0, 900)), Open::Closed);
        assert_eq!(b.step([false, false], at(t0, 950)), Open::Closed);
        assert_eq!(b.step([true, false], at(t0, 1000)), Open::Closed, "a new press");
        assert_eq!(b.step([false, false], at(t0, 1100)), Open::QuickMenu(0));
    }

    /// When a menu closed some way that cannot be seen, the parts' close puts it right, in one press and for good.
    #[test]
    fn the_close_button_says_nothing_is_open_and_the_next_press_opens() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        b.reset();
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 400, 500)], 600), Open::QuickMenu(1), "open with the next press, not inside out");
    }

    fn turned(grip: &Matrix34, degrees: f32) -> Matrix34 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turn = |v: [f32; 3]| [v[0] * cos + v[2] * sin, v[1], -v[0] * sin + v[2] * cos];
        space::from_axes(turn(space::axis(grip, 0)), turn(space::axis(grip, 1)), turn(space::axis(grip, 2)), space::position(grip))
    }

    fn grip() -> Matrix34 {
        space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.3, 1.2, -0.4])
    }

    #[test]
    fn the_wheel_and_the_quick_menu_turn_with_the_hand_that_opened_them() {
        let tune = Tune::default();
        for plane_of in [wheel_plane as fn(&Matrix34, usize, &Tune, f32) -> Plane, quick_menu_plane] {
            let (a, b) = (plane_of(&grip(), 1, &tune, 1.0), plane_of(&turned(&grip(), 90.0), 1, &tune, 1.0));
            // Turning the hand turns the plane just as much: seen from the hand, nothing moved.
            let seen = |p: &Plane, g: &Matrix34| space::compose(&space::inverse(g), &p.frame);
            let (from_a, from_b) = (seen(&a, &grip()), seen(&b, &turned(&grip(), 90.0)));
            for i in 0..3 {
                for j in 0..4 {
                    assert!((from_a.m[i][j] - from_b.m[i][j]).abs() < 0.001, "it turned with the hand");
                }
            }
            // And it stays as far from the hand, wherever the hand is.
            let distance = |p: &Plane, g: &Matrix34| space::length(space::sub(space::position(&p.frame), space::position(g)));
            assert!((distance(&a, &grip()) - distance(&b, &turned(&grip(), 90.0))).abs() < 0.001);
            // A proper frame: its axes square, its +Z what they make.
            let (x, y, z) = (space::axis(&a.frame, 0), space::axis(&a.frame, 1), space::axis(&a.frame, 2));
            assert!(space::dot(x, y).abs() < 0.01 && space::dot(y, z).abs() < 0.01);
            assert!(space::length(space::sub(space::cross(x, y), z)) < 0.01, "right-handed: not a mirror image");
        }
    }

    #[test]
    fn a_plane_keeps_its_share_of_the_wheel_and_grip_holding_undoes_it() {
        let tune = Tune::default();
        let plane = wheel_plane(&grip(), 1, &tune, 1.0);
        let top = plane.quad(&zones::in_units(Zone::WheelWorlds), 0.0, NEAR_M);
        let up = space::dot(space::sub(space::position(&top.transform), space::position(&plane.frame)), space::axis(&plane.frame, 1));
        assert!(up > 0.0, "the first cell is toward the picture's top");
        assert!((top.width / tune.wheel_radius - zones::Zone::WheelWorlds.units().width() / 100.0).abs() < 0.01);
        let large = wheel_plane(&grip(), 1, &tune, 1.25).quad(&zones::in_units(Zone::WheelWorlds), 0.0, 0.0).width;
        assert!((large / top.width - 1.25).abs() < 0.01);
        assert!(OrbitSettings::VR_SIZES.contains(&1.25));
        let back = grip_holding(&plane.frame, &tune.wheel(1));
        assert!(space::length(space::sub(space::position(&back), space::position(&grip()))) < 0.001);
        assert!(space::dot(space::axis(&back, 1), space::axis(&grip(), 1)) > 0.999);
    }

    /// What is laid on one hand: exact on that hand, mirrored on the other until it has its own.
    #[test]
    fn a_plane_laid_on_a_hand_is_kept_and_mirrored_on_the_other() {
        let laid = space::from_axes([0.6, 0.0, 0.8], [0.0, 1.0, 0.0], [-0.8, 0.0, 0.6], [0.05, 0.1, -0.2]);
        let mut tune = Tune { wheel_on: [None; 2], ..Tune::default() };
        tune.wheel_on[1] = Some(to_saved(&laid));
        let right = tune.wheel(1);
        assert_eq!(right.m, laid.m);
        let left = tune.wheel(0);
        assert!((space::position(&left)[0] + 0.05).abs() < 0.001, "the other side of the controller");
        assert!((space::position(&left)[1] - 0.1).abs() < 0.001);
        let (x, y, z) = (space::axis(&left, 0), space::axis(&left, 1), space::axis(&left, 2));
        assert!(space::length(space::sub(space::cross(x, y), z)) < 0.001, "still not a mirror image of a picture");
        // The measured Quick Menus are nearly each other's mirror image, as they should be.
        let (qm_left, qm_right) = (Tune::default().quick_menu(0), mirrored(&Tune::default().quick_menu(1)));
        assert!(space::length(space::sub(space::position(&qm_left), space::position(&qm_right))) < 0.01);
        for axis in 0..3 {
            assert!(space::dot(space::axis(&qm_left, axis), space::axis(&qm_right, axis)) > 0.99, "{axis}");
        }
        // Its own, once it has one; and the Quick Menu is apart from all this.
        tune.wheel_on[0] = Some(to_saved(&laid));
        assert_eq!(tune.wheel(0).m, laid.m);
        assert_eq!(tune.quick_menu(1).m, Tune::default().quick_menu(1).m);
    }

    fn moved(m: &Matrix34, by: f32) -> Matrix34 {
        space::from_axes(space::axis(m, 0), space::axis(m, 1), space::axis(m, 2), space::add(space::position(m), [by, 0.0, 0.0]))
    }

    #[test]
    fn a_tile_on_its_spring_trails_the_hand_goes_past_a_little_and_settles() {
        let start = grip();
        let mut tile = Jelly::at(&start);
        // At rest it stays exactly there.
        let still = tile.step(&start, 0.5, 0.0, 0.011);
        assert!(space::length(space::sub(space::position(&still), space::position(&start))) < 0.0001);
        // The hand jumps 3 cm: it trails, then passes it a little, then settles.
        let to = moved(&start, 0.03);
        let first = space::position(&tile.step(&to, 0.5, 0.0, 0.011))[0] - space::position(&start)[0];
        assert!(first > 0.0 && first < 0.03, "it trails: {first}");
        let (mut most, mut end) = (first, first);
        for _ in 0..120 {
            end = space::position(&tile.step(&to, 0.5, 0.0, 0.011))[0] - space::position(&start)[0];
            most = most.max(end);
        }
        assert!(most > 0.03, "a little bounce: {most}");
        assert!(most < 0.042, "a little: {most}");
        assert!((end - 0.03).abs() < 0.0005, "settled: {end}");
    }

    #[test]
    fn a_hand_flung_about_does_not_leave_a_tile_behind_and_far_tiles_are_looser() {
        let start = grip();
        let (mut firm, mut loose) = (Jelly::at(&start), Jelly::at(&start));
        let to = moved(&start, 2.0);
        let trail = |at: &Matrix34| space::length(space::sub(space::position(at), space::position(&to)));
        let (mut a, mut b) = (0.0, 0.0);
        for _ in 0..3 {
            a = trail(&firm.step(&to, 0.0, 0.0, 0.011));
            b = trail(&loose.step(&to, 1.0, 0.0, 0.011));
        }
        assert!(a <= JELLY_REACH_M + 0.0001 && b <= JELLY_REACH_M + 0.0001, "{a} {b}");
        // A hand's small move, to see the difference within reach.
        let near = moved(&start, 0.02);
        let (mut firm, mut loose) = (Jelly::at(&start), Jelly::at(&start));
        let (x, y) = (space::position(&firm.step(&near, 0.0, 0.0, 0.02))[0], space::position(&loose.step(&near, 1.0, 0.0, 0.02))[0]);
        assert!(x > y, "{x} {y}");
    }

    /// Enzo: "the vrchat one might actually have some smoothing to it".
    #[test]
    fn a_rigid_part_follows_the_hand_softly_and_a_shake_is_no_jitter() {
        let start = grip();
        // No smoothing: where the hand is.
        let mut none = Smooth::at(&start);
        let to = moved(&start, 0.03);
        assert!(space::length(space::sub(space::position(&none.step(&to, 0.0, 0.011)), space::position(&to))) < 0.0001);
        // Smoothing: on the way there, and there in the end, never past it.
        let mut soft = Smooth::at(&start);
        let first = space::position(&soft.step(&to, 0.03, 0.011))[0] - space::position(&start)[0];
        assert!(first > 0.0 && first < 0.03, "{first}");
        let mut most = first;
        for _ in 0..100 {
            most = most.max(space::position(&soft.step(&to, 0.03, 0.011))[0] - space::position(&start)[0]);
        }
        assert!((most - 0.03).abs() < 0.0005 && most <= 0.03 + 0.0001, "{most}");
        // A hand shaking 1 cm at 15 Hz moves it far less than that.
        let mut shaken = Smooth::at(&start);
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for i in 0..200 {
            let t = i as f32 * 0.011;
            let x = space::position(&shaken.step(&moved(&start, 0.01 * (t * 15.0 * std::f32::consts::TAU).sin()), 0.03, 0.011))[0];
            if i > 100 {
                (low, high) = (low.min(x), high.max(x));
            }
        }
        assert!(high - low < 0.008, "{}", high - low);
        // A longer constant, softer still.
        let (mut a, mut b) = (Smooth::at(&start), Smooth::at(&start));
        let (x, y) = (space::position(&a.step(&to, 0.02, 0.011))[0], space::position(&b.step(&to, 0.1, 0.011))[0]);
        assert!(x > y);
    }

    /// Enzo: "constantly vary so [...] we don't start to spot the individual springyness of each tile".
    #[test]
    fn a_tile_s_springiness_keeps_changing_and_differs_from_its_neighbours() {
        let at = |zone: Zone, t: f32| character(zone, t);
        for zone in Zone::WING {
            let values: Vec<f32> = (0..200).map(|i| at(zone, i as f32 * 0.25)).collect();
            assert!(values.iter().all(|v| v.abs() <= 1.0));
            let (low, high) = values.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(high - low > 0.8, "{zone:?} changes: {low} {high}");
        }
        for t in [0.0, 3.0, 17.0] {
            for (i, a) in Zone::WING.iter().enumerate() {
                for b in &Zone::WING[i + 1..] {
                    assert!((at(*a, t) - at(*b, t)).abs() > 0.0001, "{a:?} {b:?} at {t}");
                }
            }
        }
    }

    /// A press read with SteamVR's times: `(hand, down at, up at)` in ms, the turns at `turns` (ms) and SteamVR telling each change at its own time.
    fn run_read(buttons: &mut MenuButtons, t0: Instant, press: (usize, u64, u64), turns: &[u64]) -> Open {
        let (hand, from, to) = press;
        let mut open = buttons.open();
        for &ms in turns {
            let read: [ButtonRead; 2] = std::array::from_fn(|h| {
                let down = h == hand && (from..to).contains(&ms);
                // The last change at or before this turn: SteamVR's `fUpdateTime`, as the age the read gives.
                let changed = if h != hand || ms < from { 0 } else if ms < to { from } else { to };
                let update = -((ms - changed) as f32) / 1000.0;
                ButtonRead::from_steamvr(down, update, at(t0, ms))
            });
            open = buttons.step_read(read, at(t0, ms));
        }
        open
    }

    /// Enzo (2026-11-29): "I often get the Quick Menu's overlay when I wanted the wheel". The press is timed on SteamVR's own times of its press and its release,
    /// not on the turns that saw them: a turn late by a frame or a stall changes nothing, either side of the hold.
    #[test]
    fn a_press_is_timed_on_steamvrs_times_not_on_late_turns() {
        let t0 = Instant::now();
        let hold = HOLD.as_millis() as u64;
        // At 72 Hz, turns every 14 ms; a press either side of the hold by 15 ms.
        let frames: Vec<u64> = (0..200).map(|k| k * 14).collect();
        assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 100 + hold - 15), &frames), Open::QuickMenu(1));
        assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 100 + hold + 15), &frames), Open::Wheel(1));
        // A busy turn: the release (20 ms before the hold) is seen 300 ms late. By the turns it was long; by SteamVR it was short, the Quick Menu.
        let late = [0, 14, 100, 114, 100 + hold + 280, 100 + hold + 300];
        assert_eq!(run_read(&mut fresh(t0), t0, (0, 100, 100 + hold - 20), &late), Open::QuickMenu(0));
        let mut by_turns = fresh(t0);
        assert_eq!(run(&mut by_turns, t0, &[], 0), Open::Closed);
        for ms in late {
            by_turns.step([(100..100 + hold - 20).contains(&ms), false], at(t0, ms));
        }
        assert_eq!(by_turns.open(), Open::Wheel(0), "what timing by the turns made of it");
        // The press itself seen late (a stall when it began): the hold counts from SteamVR's time of it, and the wheel comes when VRChat's did.
        let stalled = [0, 14, 100 + 250, 100 + hold + 5];
        let mut b = fresh(t0);
        assert_eq!(run_read(&mut b, t0, (1, 100, 5000), &stalled), Open::Wheel(1), "held past the hold from its own press");
        // A press both begun and let go between two turns that saw it: still the Quick Menu, at once.
        assert_eq!(run_read(&mut fresh(t0), t0, (1, 100, 220), &[0, 99, 150, 400]), Open::QuickMenu(1));
    }

    #[test]
    fn steamvrs_time_of_a_change_is_believed_within_reason() {
        let read = Instant::now() + Duration::from_secs(10);
        let ago = read - ButtonRead::from_steamvr(true, -0.05, read).since;
        assert!(ago.abs_diff(Duration::from_millis(50)) < Duration::from_micros(1), "{ago:?}");
        for nonsense in [0.0, 0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(ButtonRead::from_steamvr(true, nonsense, read).since, read, "{nonsense}");
        }
        assert_eq!(ButtonRead::from_steamvr(false, -40.0, read).since, read - ButtonRead::FURTHEST);
    }

    /// Settings' hold time, and VRChat's own switch: with "Hold Quick Menu for Action Menu" off, a held button is the Quick Menu's, and nothing is closed
    /// ahead of a wheel that will not come.
    #[test]
    fn the_hold_is_the_settings_and_vrchats_switch_is_followed() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        b.set_rule(Duration::from_millis(600), true, false);
        assert_eq!(run(&mut b, t0, &[(1, 100, 650)], 800), Open::QuickMenu(1), "550 ms is short at 600");
        assert_eq!(run(&mut b, t0, &[(1, 900, 950)], 1000), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 1100, 1720)], 1800), Open::Wheel(1));
        let mut b = fresh(t0);
        b.set_rule(HOLD, false, false);
        assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
        assert_eq!(run(&mut b, t0, &[(1, 400, 1400)], 1500), Open::QuickMenu(1), "a second held: still the Quick Menu, on that hand");
        // Settings' value is held within its range.
        let mut settings = orbiters_core::settings::OrbitSettings::default();
        assert_eq!(settings.wheel_hold(), HOLD);
        settings.vr_wheel_hold_ms = 5;
        assert_eq!(settings.wheel_hold(), Duration::from_millis(150));
        assert_eq!(hold_qm_value("oculus_touch"), Some("VRC_BINDING_STEAMVR_TOUCH_HOLD_QM_h2199240096"));
        assert_eq!(hold_qm_value("vive_controller"), None, "no such switch: VRChat's default");
        assert_eq!(vrchat_hold_opens_wheel("oculus_touch"), None, "tests read no registry");
    }

    /// Enzo's report of 2026-11-28 02:04 (menu should be off, ours taken as the Quick Menu): the Quick Menu opened by a 136 ms press, a click in it, and
    /// VRChat's log 3 s later: `VP MainMenuWorlds OnPageShown()`. Nothing took the Quick Menu's parts away; its Main Menu stood there with them over it.
    #[test]
    fn the_main_menu_in_vrchats_log_takes_the_quick_menus_parts_away() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 236)], 300), Open::QuickMenu(0));
        // The log's line, read a second after its own second.
        b.main_menu_said(true, at(t0, 3300));
        assert_eq!(b.open(), Open::Closed, "the Quick Menu is not what shows");
        // The menu button now closes VRChat's Main Menu and opens nothing; the press after opens the Quick Menu.
        assert_eq!(run(&mut b, t0, &[(0, 5000, 5100)], 5200), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(0, 5300, 5400)], 5500), Open::QuickMenu(0));
        // Closed by its own X instead: the log says so, and the next press opens the Quick Menu (not taken as closing a Main Menu long gone).
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        b.main_menu_said(true, at(t0, 1300));
        b.main_menu_said(false, at(t0, 4000));
        assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::QuickMenu(1));
        // Opened straight by a double press: the second press closed ours, and the log only says it is so.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 260, 340)], 400), Open::Closed);
        b.main_menu_said(true, at(t0, 1400));
        assert_eq!(run(&mut b, t0, &[(0, 2000, 2100)], 2200), Open::Closed, "closes the Main Menu");
        // A line older than the last press says nothing of what that press did.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 2500, 2600)], 2700), Open::QuickMenu(1));
        b.main_menu_said(true, at(t0, 2000));
        assert_eq!(b.open(), Open::QuickMenu(1), "a Main Menu of before that press");
        // While a press is under way, its own release decides.
        let mut b = fresh(t0);
        b.step([false, true], at(t0, 3000));
        b.main_menu_said(true, at(t0, 3500));
        assert_eq!(b.step([false, false], at(t0, 3100)), Open::QuickMenu(1));
    }

    #[test]
    fn the_headset_coming_off_closes_what_was_taken_as_open() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
        b.headset_off();
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(0, 400, 500)], 600), Open::QuickMenu(0), "the next press opens it, not inside out");
    }

    /// Batch 1130 L, item 1 (Enzo: "with VRChat's quick menu or big menu open, a long press of the menu button shows our wheel overlay. It must not"). What
    /// VRChat itself did in the SteamVR sandbox on 2026-11-30, with nothing of ours sending it anything (shots/L/campaign/sheet-12-A-noapp, 13-B, 18-CD, 25-E):
    /// its Quick Menu up on a hand, a 1.5 s hold of that hand's button showed nothing new while held and closed the Quick Menu at the release, no wheel; a hold of
    /// the other hand did nothing at all; its Main Menu up, a hold of either hand did nothing at all. These do the same: in no case does the wheel's ring come
    /// over an open menu. Before, the wheel came at the hold over every one of them (and an OSC toggle was sent to VRChat to close its Quick Menu ahead).
    #[test]
    fn a_held_press_over_an_open_menu_opens_no_wheel_as_vrchat_does() {
        let t0 = Instant::now();
        for (qm, held) in [(1, 1), (1, 0), (0, 0), (0, 1)] {
            let mut b = fresh(t0);
            assert_eq!(run(&mut b, t0, &[(qm, 0, 120)], 300), Open::QuickMenu(qm));
            let hold = &[(held, 1500, 3000)];
            assert_eq!(run_span(&mut b, t0, hold, 1400, 1500 + HOLD.as_millis() as u64 + 20), Open::QuickMenu(qm), "Quick Menu on {qm}, {held} held past the hold: no wheel");
            assert_eq!(run_span(&mut b, t0, hold, 1500 + HOLD.as_millis() as u64 + 31, 2900), Open::QuickMenu(qm), "nor later while held");
            let after = run_span(&mut b, t0, hold, 2911, 3300);
            if qm == held {
                assert_eq!(after, Open::Closed, "its own hand: closed at the release, no wheel");
            } else {
                assert_eq!(after, Open::QuickMenu(qm), "the other hand: nothing at all");
            }
        }
        // The Main Menu (as VRChat's log says), a hold of either hand: nothing; then a tap closes it and opens nothing; the next tap is the Quick Menu.
        let mut b = fresh(t0);
        b.main_menu_said(true, t0);
        assert_eq!(run_span(&mut b, t0, &[(1, 1000, 2500)], 900, 2400), Open::Closed, "no wheel over the Main Menu while held");
        assert_eq!(run_span(&mut b, t0, &[(1, 1000, 2500)], 2411, 2700), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(0, 3000, 4500)], 4700), Open::Closed, "nor with the other hand");
        assert!(b.main_menu(), "the Main Menu is still up");
        assert_eq!(run(&mut b, t0, &[(1, 5000, 5100)], 5200), Open::Closed, "a tap closes it");
        assert_eq!(run(&mut b, t0, &[(1, 5400, 5500)], 5600), Open::QuickMenu(1));
        // With nothing up, a hold is the wheel, and it stays after the release, as VRChat's does.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 1600)], 1800), Open::Wheel(0));
    }

    /// Batch 1130 L: VRChat's own hold, measured in the SteamVR sandbox (Touch controllers, presses timed by the sandbox's controller): 225 and 230 ms always its
    /// Quick Menu, 235 ms once in four its wheel, 240 ms and longer always its wheel. The campaign's `holds-around-threshold` case (200, 260, 330 ms) showed the
    /// earlier default of 400 ms taking 260 and 330 ms holds for the Quick Menu while VRChat opened its wheel: Enzo's "I often get the Quick Menu's overlay
    /// when I wanted the wheel".
    #[test]
    fn the_default_hold_is_vrchats_measured_one() {
        let t0 = Instant::now();
        let settings = orbiters_core::settings::OrbitSettings::default();
        let mut by = |hold: Duration, ms: u64| {
            let mut b = fresh(t0);
            b.set_rule(hold, true, false);
            run_read(&mut b, t0, (1, 100, 100 + ms), &(0..200).map(|k| k * 14).collect::<Vec<_>>())
        };
        for (ms, vrchat) in [(200, Open::QuickMenu(1)), (225, Open::QuickMenu(1)), (230, Open::QuickMenu(1)), (240, Open::Wheel(1)), (260, Open::Wheel(1)), (330, Open::Wheel(1)), (520, Open::Wheel(1))] {
            assert_eq!(by(settings.wheel_hold(), ms), vrchat, "{ms} ms with the default hold");
        }
        let earlier = Duration::from_millis(u64::from(orbiters_core::settings::OrbitSettings::EARLIER_WHEEL_HOLD_MS));
        assert_eq!(by(earlier, 260), Open::QuickMenu(1), "what the earlier default made of 260 ms, while VRChat showed its wheel");
        assert_eq!(by(earlier, 330), Open::QuickMenu(1));
    }

    /// Batch 1130 L: with VRChat's double tap on (Enzo's `VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2` is 1), a second tap within about 155 ms of the first's release opens
    /// its Main Menu: the first tap's Quick Menu shows for a moment and the Main Menu takes its place (sandbox: 115 to 160 ms after the release opened it, 157 to
    /// 169 ms did not). Ours: the Quick Menu's parts go at the second release, not a second or two later when the log says so; the next tap closes the Main Menu.
    #[test]
    fn a_double_tap_is_vrchats_main_menu_at_once() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        b.set_rule(HOLD, true, true);
        assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380)], 500), Open::Closed);
        assert!(b.main_menu(), "the Main Menu, at once");
        b.seen_open(1);
        assert_eq!(b.open(), Open::Closed, "its Quick Menu's tabs seen for a moment as it turns into the Main Menu are not it");
        assert_eq!(run(&mut b, t0, &[(1, 1000, 1100)], 1200), Open::Closed, "the next tap closes the Main Menu, nothing opens");
        assert!(!b.main_menu());
        assert_eq!(run(&mut b, t0, &[(1, 1500, 1600)], 1700), Open::QuickMenu(1));
        // Further apart, two taps: open, then closed. Off in VRChat: the same.
        assert_eq!(run(&mut b, t0, &[(1, 2000, 2080)], 2200), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 2500, 2580), (1, 2760, 2840)], 3000), Open::Closed);
        assert!(!b.main_menu(), "180 ms after the release: two taps");
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380)], 500), Open::Closed);
        assert!(!b.main_menu(), "VRChat's double tap off: two taps");
        // A third tap right after a double tap is a first again.
        let mut b = fresh(t0);
        b.set_rule(HOLD, true, true);
        assert_eq!(run(&mut b, t0, &[(1, 100, 180), (1, 300, 380), (1, 500, 580)], 700), Open::Closed);
        assert!(!b.main_menu(), "the third tap closed the Main Menu");
        assert_eq!(run(&mut b, t0, &[(1, 700, 780)], 800), Open::QuickMenu(1), "and the fourth, right after, is a first tap again: the Quick Menu");
        // A log line of that second, read after the taps, says nothing of the last one.
        b.main_menu_said(true, at(t0, 1500));
        assert_eq!(b.open(), Open::QuickMenu(1));
    }

    /// Batch 1130 L, campaign case `both-hands-at-once`: both buttons pressed together (2 and 6 ms apart, the right first), VRChat's menu came on the right
    /// both times; ours took the left (the first hand looked at). Now: the one SteamVR has first, the right on a tie.
    #[test]
    fn both_buttons_together_are_the_first_pressed_or_the_right() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        b.step_read([ButtonRead { down: true, since: at(t0, 100) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 110));
        assert_eq!(b.step_read([ButtonRead { down: false, since: at(t0, 210) }, ButtonRead { down: false, since: at(t0, 210) }], at(t0, 220)), Open::QuickMenu(1), "a tie: the right");
        let mut b = fresh(t0);
        b.step_read([ButtonRead { down: true, since: at(t0, 100) }, ButtonRead { down: true, since: at(t0, 106) }], at(t0, 110));
        assert_eq!(b.step_read([ButtonRead { down: false, since: at(t0, 210) }, ButtonRead { down: false, since: at(t0, 210) }], at(t0, 220)), Open::QuickMenu(0), "the left first by 6 ms: the left");
        let mut b = fresh(t0);
        b.step_read([ButtonRead { down: true, since: at(t0, 106) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 110));
        assert_eq!(b.step_read([ButtonRead { down: true, since: at(t0, 106) }, ButtonRead { down: true, since: at(t0, 100) }], at(t0, 100 + HOLD.as_millis() as u64 + 20)), Open::Wheel(1), "held 362 ms, the right first: VRChat's wheel on the right");
    }

    /// Batch 1130 L, item 4: the campaign's recordings in the SteamVR sandbox (`testdata/menu-campaign-1130.json`: the menu buttons' edges as sent, the stick's
    /// walking, and what VRChat showed at moments read from timed eye frames), fed to the buttons as SteamVR gives them, a turn every 11 ms: at each of those
    /// moments, what is taken as open is what VRChat showed. The same kinds of moments went wrong live with 0.3.13-dev.1 (the campaign's "before" run: our ring
    /// over VRChat's Main Menu and beside its Quick Menu, the Quick Menu's parts around its wheel after 260 and 330 ms holds, both buttons together taken as the
    /// left's, the other hand's tap over the wheel taken as closing it only, the Quick Menu's parts over the Main Menu a second after a double tap).
    #[test]
    fn the_campaigns_recorded_timelines_follow_vrchat() {
        let data: serde_json::Value = serde_json::from_str(include_str!("testdata/menu-campaign-1130.json")).expect("the recordings");
        let t0 = Instant::now() + Duration::from_secs(10);
        let at_ms = |ms: i64| if ms >= 0 { t0 + Duration::from_millis(ms as u64) } else { t0 - Duration::from_millis(ms.unsigned_abs()) };
        let mut wrong = Vec::new();
        let cases = data["cases"].as_array().expect("cases");
        assert!(cases.len() >= 13);
        for case in cases {
            let name = case["name"].as_str().unwrap_or_default();
            let edges: Vec<(i64, usize, bool)> = case["edges"].as_array().unwrap().iter().map(|e| (e[0].as_i64().unwrap(), e[1].as_u64().unwrap() as usize, e[2].as_bool().unwrap())).collect();
            let walks: Vec<(i64, i64)> = case["walks"].as_array().map(|w| w.iter().map(|w| (w[0].as_i64().unwrap(), w[1].as_i64().unwrap())).collect()).unwrap_or_default();
            let vrchat: Vec<(i64, String)> = case["vrchat"].as_array().unwrap().iter().map(|v| (v[0].as_i64().unwrap(), v[1].as_str().unwrap().to_owned())).collect();
            let from = edges[0].0 - 100;
            let until = vrchat.last().unwrap().0 + 50;
            let mut b = fresh(at_ms(from - 11));
            b.set_rule(HOLD, true, case["double_tap"].as_bool().unwrap_or(false));
            let mut checks = vrchat.iter().peekable();
            let mut walking_since: Option<i64> = None;
            let mut ms = from;
            while ms <= until {
                let read: [ButtonRead; 2] = std::array::from_fn(|h| {
                    let last = edges.iter().filter(|e| e.1 == h && e.0 <= ms).last();
                    ButtonRead { down: last.is_some_and(|e| e.2), since: at_ms(last.map_or(from, |e| e.0)) }
                });
                b.step_read(read, at_ms(ms));
                walking_since = walks.iter().any(|(a, z)| (*a..*z).contains(&ms)).then(|| walking_since.unwrap_or(ms));
                if walking_since.is_some_and(|since| ms - since >= WALKS_AFTER.as_millis() as i64) {
                    b.walking();
                }
                while let Some((t, shows)) = checks.peek() {
                    if *t > ms {
                        break;
                    }
                    let ours = match b.open() {
                        Open::Wheel(_) if b.wheels() == [true, true] => "wheels".to_owned(),
                        Open::QuickMenu(h) => format!("qm{h}"),
                        Open::Wheel(h) => format!("wheel{h}"),
                        Open::Closed if b.main_menu() => "main".to_owned(),
                        Open::Closed => "none".to_owned(),
                    };
                    if ours != *shows {
                        wrong.push(format!("{name} at {t} ms: VRChat showed {shows}, taken as {ours} ({})", b.why()));
                    }
                    checks.next();
                }
                ms += 11;
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("
"));
    }

    /// Round 2 of batch 1130 L, the "opposite forever" state: our app started while VRChat's wheel was up on the right (ours took nothing as open). A tap closes
    /// VRChat's wheel and ours took it as opening the Quick Menu; from then on each tap kept them opposite. With the trusted looks (`qm_buttons`), the look after
    /// that opening finds nothing and ours closes: the very next tap is in step. The other way (ours a wheel VRChat does not have): its tap opens VRChat's Quick
    /// Menu, ours closes, and the look after it finds the tabs.
    #[test]
    fn a_disagreement_does_not_outlive_the_next_tap() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        // VRChat: wheel on the right. Ours: nothing. A tap: VRChat closes its wheel; ours opens the Quick Menu.
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        // The looks after that opening find nothing (VRChat has nothing up): not opened.
        b.not_opened();
        assert_eq!(b.open(), Open::Closed, "in step with VRChat again");
        assert_eq!(run(&mut b, t0, &[(1, 1000, 1100)], 1200), Open::QuickMenu(1), "the next tap opens both");
        // Ours a wheel that VRChat does not have: the tap closes ours and opens VRChat's Quick Menu, which the look after the press finds.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 600)], 700), Open::Wheel(0));
        assert_eq!(run(&mut b, t0, &[(0, 800, 900)], 1000), Open::Closed);
        b.seen_open(0);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // Not over a press under way: its own rules decide.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        b.step([false, true], at(t0, 400));
        b.not_opened();
        assert_eq!(b.open(), Open::QuickMenu(1));
    }

    /// Batch 1130 L, item 2: "Menu should be off" closes ours at once, and VRChat's state is taken anew so that nothing comes back wrongly: a look at the eye's
    /// picture does not bring the Quick Menu's parts back before the next press, and with VRChat's Main Menu up (its log) the next press closes it and opens
    /// nothing of ours, as VRChat does.
    #[test]
    fn menu_should_be_off_closes_ours_and_takes_vrchats_state_anew() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 200)], 300), Open::QuickMenu(0));
        b.person_said_off(true);
        assert_eq!(b.open(), Open::Closed);
        b.seen_open(0);
        assert_eq!(b.open(), Open::Closed, "a look does not overrule the person");
        assert_eq!(run(&mut b, t0, &[(0, 1000, 1100)], 1200), Open::Closed, "VRChat's Main Menu was up: this press closes it, nothing of ours opens");
        assert_eq!(run(&mut b, t0, &[(0, 1400, 1500)], 1600), Open::QuickMenu(0));
        // With nothing up in VRChat, the next press opens the Quick Menu; a press under way is forgotten (its release opens nothing).
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 900)], 1000), Open::Wheel(1));
        b.step([false, true], at(t0, 1100));
        b.person_said_off(false);
        assert_eq!(b.step([false, false], at(t0, 1200)), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 1400, 1500)], 1600), Open::QuickMenu(1));
    }

    /// Batch 1130 L, item 3: "Wrong menu showing" shows the other of the two menus' parts on the same hand, and the next presses go on from there as VRChat's do;
    /// over the Quick Menu's parts with VRChat's Main Menu up, ours go.
    #[test]
    fn wrong_menu_shows_the_other_menus_parts() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        assert_eq!(b.person_said_wrong(false), Open::Wheel(1));
        assert_eq!(run(&mut b, t0, &[(1, 500, 600)], 700), Open::Closed, "a tap closes VRChat's wheel, and ours with it");
        assert_eq!(run(&mut b, t0, &[(0, 800, 1600)], 1700), Open::Wheel(0));
        assert_eq!(b.person_said_wrong(false), Open::QuickMenu(0));
        assert_eq!(b.person_said_wrong(true), Open::Closed, "VRChat's Main Menu: none of ours");
        assert!(b.main_menu());
        assert_eq!(b.person_said_wrong(false), Open::Closed, "nothing of ours: nothing to change");
    }

    /// Enzo: "when I open the camera, the wheel menu disappears".
    #[test]
    fn the_camera_opening_closes_both_companion_menus() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 900)], 1000), Open::Wheel(1));
        b.camera_opened();
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 1100, 1200)], 1300), Open::QuickMenu(1), "and the next press is the Quick Menu's");
        b.camera_opened();
        assert_eq!(b.open(), Open::Closed);
        b.step([false,true],t0+Duration::from_millis(1500));
        assert_eq!(b.step([false,true],t0+Duration::from_millis(2000)),Open::Wheel(1));
        b.camera_opened();
        assert_eq!(b.step([false,true],t0+Duration::from_millis(2100)),Open::Closed,"the held press must not reopen the wheel over the camera");
        assert_eq!(b.step([false,false],t0+Duration::from_millis(2200)),Open::Closed,"its release must not reopen a companion either");
    }

    /// As Enzo laid them.
    #[test]
    fn the_wheel_lies_flat_on_the_controller_and_the_wing_on_the_side_away_from_the_hand() {
        let wheel = Tune::default().wheel(1);
        assert!(space::axis(&wheel, 2)[1] > 0.99, "its face is the controller's top");
        assert!(space::axis(&wheel, 1)[2] < -0.99, "its first slice toward where it points");
        let wheel_left = Tune::default().wheel(0);
        assert!(space::axis(&wheel_left, 2)[1] > 0.99 && space::axis(&wheel_left, 1)[2] < -0.99, "the same on the other hand");
        let tile = |hand: usize, zone: Zone| quick_menu_places(hand).into_iter().find(|p| p.zone == zone).unwrap().rect;
        for zone in Zone::WING {
            assert!(tile(0, zone).left() > 0.0 && tile(1, zone).right() < 0.0, "{zone:?}");
            assert!((tile(0, zone).size() - tile(1, zone).size()).length() < 1e-3, "{zone:?}");
        }
        // The same order on both: it reads the same, on the other side.
        assert!(tile(1, Zone::WingWorlds).left() < tile(1, Zone::WingYouTube).left());
        // The sheet is not moved: it stays on the menu, whichever hand.
        assert!(quick_menu_places(1).iter().all(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek)));
    }

    #[test]
    fn the_tune_file_changes_what_it_names_keeps_what_was_laid_and_only_that() {
        let tune: Tune = serde_json::from_str(r#"{ "wheel_tilt": 70.0, "align": true }"#).unwrap();
        assert_eq!(tune.wheel_tilt, 70.0);
        assert!(tune.align);
        assert_eq!(tune.qm_ahead, Tune::default().qm_ahead);
        let mut laid = tune;
        laid.qm_on[0] = Some(to_saved(&grip()));
        let back: Tune = serde_json::from_str(&serde_json::to_string(&laid).unwrap()).unwrap();
        assert_eq!(back, laid);
    }

    #[test]
    fn a_laser_finds_the_nearest_panel_and_only_on_its_shape() {
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let plane = sheet_plane(&head, 1.0);
        let placed = zones::in_units(Zone::WheelPlaying);
        let quad = plane.quad(&placed, 0.0, 0.0);
        let quads = [(quad, placed)];
        let eyes = space::position(&head);
        let shoot = |uv: [f32; 2]| {
            let target = space::apply(&quad.transform, [(uv[0] - 0.5) * quad.width, (0.5 - uv[1]) * quad.height, 0.0]);
            laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap())
        };
        // Its middle is on it; of its rectangle's corners, one at least is off its arc.
        let anchor = placed.zone.ring().unwrap().anchor().to_pos2();
        let uv = (anchor - placed.rect.min) / placed.rect.size();
        assert!(shoot([uv.x, uv.y]).is_some());
        assert!([[0.02, 0.02], [0.98, 0.02], [0.02, 0.98], [0.98, 0.98]].iter().any(|c| shoot(*c).is_none()));
        assert!(shoot([1.2, 0.5]).is_none());
        // Whatever is nearer in front wins: the takeover over the panels.
        let front = zones::in_units(Zone::Takeover);
        let under = zones::in_units(Zone::WingPlaying);
        let back = zones::in_units(Zone::SheetBack);
        let quads = [(plane.quad(&under, 0.0, 0.0), under), (plane.quad(&back, 0.0, TAKEOVER_NEAR_M - 0.004), back), (plane.quad(&front, 0.0, TAKEOVER_NEAR_M), front)];
        let target = space::position(&quads[2].0.transform);
        assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap()).map(|h| h.0), Some(2));
        // In one plane, the page (the last) over its back: a tie is the page's, from either side of its middle.
        let page = sheet_place(Zone::Takeover);
        let back = sheet_place(Zone::SheetBack);
        let quads = [(plane.quad(&back, 0.0, near(Zone::SheetBack, true)), back), (plane.quad(&page, 0.0, near(Zone::Takeover, true)), page)];
        for at in [[0.1, 0.2], [0.5, 0.5], [0.9, 0.9]] {
            let target = space::apply(&quads[1].0.transform, [(at[0] - 0.5) * quads[1].0.width, (0.5 - at[1]) * quads[1].0.height, 0.0]);
            assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap()).map(|h| h.0), Some(1), "{at:?}");
        }
        // Its head is still its back's.
        let head = space::apply(&quads[0].0.transform, [0.0, quads[0].0.height / 2.0 - 0.01, 0.0]);
        assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(head, eyes)).unwrap()).map(|h| h.0), Some(0));
    }

    /// Enzo, 2026-11-11 (F1): the pages were "in the face", 1.25 times VRChat's Quick Menu since Nov 10. On the hand the sheet is the Quick Menu's own size again, 704 of its
    /// units (0.634 m at the calibrated unit), whichever hand and at every size setting; the wing's tiles keep their own scale; a sheet from the wheel is 0.70 m at 0.75 m.
    #[test]
    fn a_sheet_is_the_size_of_vrchat_s_quick_menu() {
        let tune = Tune::default();
        for hand in 0..2 {
            for size in OrbitSettings::VR_SIZES {
                let plane = quick_menu_plane(&grip(), hand, &tune, size);
                let page = plane.quad(&clear_of_sheet(sheet_place(Zone::Takeover), true), 0.0, near(Zone::Takeover, true));
                let back = plane.quad(&clear_of_sheet(sheet_place(Zone::SheetBack), true), 0.0, near(Zone::SheetBack, true));
                let menu = 704.0 * tune.qm_unit * size;
                assert!((page.width - menu).abs() < 1e-4 && (back.width - menu).abs() < 1e-4, "hand {hand} size {size}: page {} back {} menu {menu}", page.width, back.width);
                assert!((page.height - 396.0 * tune.qm_unit * size).abs() < 1e-4);
            }
        }
        assert!((tune.qm_unit * 704.0 - 0.6336).abs() < 1e-4, "the calibrated unit");
        assert_eq!(VR_SHEET_SCALE, 1.0);
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let alone = sheet_plane(&head, 1.0).quad(&sheet_place(Zone::Takeover), 0.0, near(Zone::Takeover, true));
        let degrees = 2.0 * (alone.width / 2.0 / SHEET_DISTANCE_M).atan().to_degrees();
        assert!((0.65..0.75).contains(&alone.width) && (45.0..55.0).contains(&degrees), "from the wheel: {} m, {degrees} degrees", alone.width);
    }

    /// Enzo's IMG6 (F25): the page floated 4 mm over its frame. The page, its back with its head and the way back to VRChat's menus lie in one plane, on the hand and
    /// before the eyes alike, and SteamVR is given them as one picture: the page's pixels over the back's, in their place, with nothing between them at any angle.
    #[test]
    fn a_sheet_and_its_page_are_one_flat_picture() {
        let tune = Tune::default();
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        for plane in [quick_menu_plane(&grip(), 0, &tune, 1.0), quick_menu_plane(&grip(), 1, &tune, 1.2), sheet_plane(&head, 1.0)] {
            let quad = |zone| plane.quad(&clear_of_sheet(sheet_place(zone), true), 0.0, near(zone, true));
            let (page, back, peek) = (quad(Zone::Takeover), quad(Zone::SheetBack), quad(Zone::SheetPeek));
            let normal = space::axis(&back.transform, 2);
            for other in [page, peek] {
                assert!(space::dot(space::axis(&other.transform, 2), normal) > 0.99999);
                let apart = space::dot(space::sub(space::position(&other.transform), space::position(&back.transform)), normal);
                assert!(apart.abs() < 1e-5, "{apart} m off the back's plane");
            }
        }
        // The pictures: the page lies whole on the back's, 44 of its units (the head) down, of its width.
        let page = super::super::Panel::new(clear_of_sheet(sheet_place(Zone::Takeover), true), 2.0, 0, false);
        let back = super::super::Panel::new(clear_of_sheet(sheet_place(Zone::SheetBack), true), 2.0, 0, false);
        assert_eq!(page_row(&back, &page), Some(88));
        let (bw, bh) = (back.px[0], back.px[1]);
        let mut back_pixels = vec![0u8; (bw * bh * 4) as usize];
        for y in 0..bh {
            for x in 0..bw {
                let i = ((y * bw + x) * 4) as usize;
                back_pixels[i..i + 4].copy_from_slice(&[10, 20, 30, 255]);
            }
        }
        let (pw, ph) = (page.px[0], page.px[1]);
        let mut page_pixels = vec![0u8; (pw * ph * 4) as usize];
        for (i, p) in page_pixels.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % pw, i as u32 / pw);
            // A hole through it, clear on the back too.
            let hole = (100..200).contains(&x) && (100..200).contains(&y);
            p.copy_from_slice(if hole { &[0, 0, 0, 0] } else { &[200, 100, 50, 255] });
            if hole {
                let j = (((y + 88) * bw + x) * 4) as usize;
                back_pixels[j..j + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
        let whole = compose_sheet(&back_pixels, back.px, &page_pixels, page.px, 88);
        let at = |x: u32, y: u32| &whole[((y * bw + x) * 4) as usize..((y * bw + x) * 4 + 4) as usize];
        assert_eq!(at(10, 10), &[10, 20, 30, 255], "its head");
        assert_eq!(at(10, 88 + 10), &[200, 100, 50, 255], "its page");
        assert_eq!(at(150, 88 + 150), &[0, 0, 0, 0], "its hole, through both");
        assert_eq!(at(10, bh - 2), &[10, 20, 30, 255], "its foot");
        // Changed a little later, only what changed moves, and the rest stays.
        let mut sheet = SheetPicture::default();
        sheet.back(&back_pixels, back.px, 88, [0, 0, bw, bh]);
        sheet.page(&page_pixels, page.px, 88, [0, 0, pw, ph]);
        sheet.changed = None;
        page_pixels[0..4].copy_from_slice(&[1, 2, 3, 255]);
        sheet.page(&page_pixels, page.px, 88, [0, 0, 1, 1]);
        assert_eq!(sheet.changed, Some([0, 88, 1, 89]));
        assert_eq!(&sheet.pixels[((88 * bw) * 4) as usize..((88 * bw) * 4 + 4) as usize], &[1, 2, 3, 255]);
        sheet.back(&back_pixels, back.px, 88, [0, 0, bw, 1]);
        assert_eq!(sheet.changed, Some([0, 0, bw, 89]), "one submission covers header and translated page damage");
        assert_eq!(&sheet.pixels[((88 * bw) * 4) as usize..((88 * bw) * 4 + 4) as usize], &[1, 2, 3, 255], "the page stays over a back painted again");
    }
    #[test]
    fn composed_opaque_and_translucent_pixels_match_the_scalar_reference() {
        let under = [17, 33, 61, 255].repeat(256 * 3);
        let mut page = Vec::new();
        let mut expected = under.clone();
        for y in 0..2 {
            for alpha in 0..=255u32 {
                let over = [(93 * alpha / 255) as u8, (47 * alpha / 255) as u8, (211 * alpha / 255) as u8, alpha as u8];
                page.extend_from_slice(&over);
                let at = ((y + 1) * 256 + alpha as usize) * 4;
                for c in 0..4 { expected[at + c] = (over[c] as u32 + (under[at + c] as u32 * (255 - alpha) + 127) / 255).min(255) as u8; }
            }
        }
        assert_eq!(compose_sheet(&under, [256, 3], &page, [256, 2], 1), expected);
    }

    /// A camera's plane: its middle at `at`, its picture's right along `x`, its up along `y`, facing along `x` cross `y`.
    fn camera_at(x: V3, y: V3, at: V3) -> Plane {
        Plane { frame: space::from_axes(x, y, space::cross(x, y), at), unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] }
    }

    #[test]
    fn camera_tiles_remain_visible_from_the_back_without_moving_their_hull() {
        let camera = camera_at([1.,0.,0.], [0.,1.,0.], [0.,1.2,-0.6]);
        for zone in [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraQr] {
            let placed = zones::in_units(zone);
            let original = camera.camera_quad(&placed);
            for z in [-1.2, 0.] {
                let head = space::from_axes([1.,0.,0.], [0.,1.,0.], [0.,0.,1.], [0.,1.6,z]);
                let visible = camera.camera_quad_facing(&placed, &head);
                let toward = std::array::from_fn(|i| head.m[i][3] - visible.transform.m[i][3]);
                assert!(space::dot(space::axis(&visible.transform,2),toward)>0.);
                assert_eq!(space::apply(&visible.transform,[0.;3]), space::apply(&original.transform,[0.;3]));
                assert_eq!((visible.width,visible.height),(original.width,original.height));
                for (u,v) in [(-0.5,-0.5),(0.5,-0.5),(-0.5,0.5),(0.5,0.5)] {
                    let corner = space::apply(&visible.transform,[u*visible.width,v*visible.height,0.]);
                    let inverse = space::apply(&space::inverse(&original.transform),corner);
                    assert!((inverse[0].abs()-visible.width/2.).abs()<1e-6);
                    assert!((inverse[1].abs()-visible.height/2.).abs()<1e-6);
                    assert!(inverse[2].abs()<1e-6);
                }
                if z < -0.6 {
                    assert!(space::dot(space::axis(&original.transform,2),toward)<0.,"the old submitted quad is backface culled");
                }
            }
        }
    }

    /// Request 18: however large VRChat's panel is in the room (it opens as large as the avatar worn against its person makes it: measured 0.22 to 0.36 m
    /// here) and however it is held, the camera's tools lie in its plane beside it, scaled with it, and none covers its picture or its row of buttons
    /// (Take Photo, Timed, Camera Mode... and its arrow), on either side.
    #[test]
    fn the_camera_tools_stand_beside_the_panel_at_every_size() {
        let picture = egui::Rect::from_min_max(egui::pos2(-zones::CAMERA_HALF[0], -zones::CAMERA_HALF[1]), egui::pos2(zones::CAMERA_HALF[0], zones::CAMERA_HALF[1]));
        let held = [
            ("upright", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.4]),
            ("flat", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, -0.4]),
            ("tilted back", [1.0, 0.0, 0.0], [0.0, 0.6, -0.8], [0.0, 1.1, -0.4]),
            ("rolled", [0.94, 0.34, 0.0], [-0.34, 0.94, 0.0], [0.3, 1.2, -0.4]),
            ("as Enzo opened it", [0.9633582, -0.0, 0.26821783], [0.18101123, 0.7379398, -0.6501382], [-1.0868047, 0.8105331, -0.49716535]),
        ];
        for width in [0.22, 0.26, super::super::camera_reckon::PANEL_WIDTH_M, 0.32, 0.36] {
            let unit = width / camera_track::PANEL_SIZE[0];
            for (name, x, y, at) in held {
                let plane = Plane { frame: space::from_axes(x, y, space::cross(x, y), at), unit };
                let back = space::inverse(&plane.frame);
                for right in [false, true] {
                    // VRChat's row of buttons under its picture and its arrow beyond it on the right, whichever side our tools are on.
                    let row = egui::Rect::from_min_max(egui::pos2(-zones::VRCHAT_CAMERA_ROW[0], zones::CAMERA_HALF[1]), egui::pos2(zones::VRCHAT_CAMERA_ROW[1], zones::VRCHAT_CAMERA_ROW[2]));
                    let mut places: Vec<Placed> = Zone::CAMERA.iter().map(|z| zones::in_units(*z)).map(|p| if right { p.mirrored() } else { p }).collect();
                    camera_column_out(&mut places, 10.0, right);
                    for placed in places.iter().filter(|p| !matches!(p.zone, Zone::CameraScan | Zone::CameraLineUp | Zone::CameraPattern | Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraShareDesk)) {
                        let quad = plane.camera_quad(placed);
                        assert!((quad.width - placed.rect.width() * unit).abs() < 1e-6 && (quad.height - placed.rect.height() * unit).abs() < 1e-6, "{name}: scales with the panel");
                        let corners: Vec<egui::Pos2> = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
                            .into_iter()
                            .map(|(u, v)| {
                                let local = space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]));
                                assert!(local[2].abs() < 1e-4, "{name}: {:?} out of the panel's plane", placed.zone);
                                egui::pos2(local[0] / unit, -local[1] / unit)
                            })
                            .collect();
                        let r = egui::Rect::from_points(&corners).shrink(0.01);
                        assert!(!r.intersects(picture), "{name}, {width} m, right {right}: {:?} covers the picture ({r:?})", placed.zone);
                        assert!(!r.intersects(row), "{name}, {width} m, right {right}: {:?} covers VRChat's row of buttons ({r:?})", placed.zone);
                    }
                }
            }
        }
    }

    /// Batch 1129 J, Enzo's picture of 2026-11-29: VRChat's camera held tilted, our corners 43 mm under its picture and 12 mm to its right, the tiles
    /// with them. Laid by the reckoning (the sandbox's fit, as on his headset: nothing had ever measured the avatar worn), taken by a hand at once,
    /// then two still looks with both eyes while held, as the picture reader gives them: wherever the camera is held (level, tilted as in his
    /// picture, rolled 90 degrees, upside down), in either hand, dropped in the room, and at a small and a large avatar's size, the corners land on
    /// the corners of VRChat's picture within 3 of its units (about 2 mm), and no tile covers its picture or its row of buttons. Before this change
    /// the looks were refused once a hand had taken the camera, and the corners stayed 45 mm off for as long as it was open (checked first here).
    #[test]
    fn the_camera_tools_land_on_vrchat_s_camera_however_it_is_held() {
        use super::super::camera_reckon::{moved_by, then, undone, Correcting, Fit, Reckon, Sighting, PANEL_WIDTH_M, SETTLE};
        fn posed(yaw: f32, pitch: f32, roll: f32, at: V3) -> Matrix34 {
            let (y, p, r) = (yaw.to_radians(), pitch.to_radians(), roll.to_radians());
            let ry = Matrix34 { m: [[y.cos(), 0.0, y.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-y.sin(), 0.0, y.cos(), 0.0]] };
            let rx = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, p.cos(), -p.sin(), 0.0], [0.0, p.sin(), p.cos(), 0.0]] };
            let rz = Matrix34 { m: [[r.cos(), -r.sin(), 0.0, 0.0], [r.sin(), r.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
            then(&moved_by(at), &then(&ry, &then(&rx, &rz)))
        }
        // Where VRChat's panel was against the sandbox's fit on his picture, in its own frame (camera_reckon::HEADSET_NUDGE_M's second measure).
        const ENZO: V3 = [-0.0122, 0.0435, 0.0];
        let head = posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]);
        let wrist = posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]);
        // Where the hand that took it goes (relative to where it took it), whether it then lets go, and how wide VRChat's panel is.
        let cases: [(&str, usize, Matrix34, bool, f32); 8] = [
            ("level", 1, posed(0.0, 0.0, 0.0, [0.02, 0.03, 0.0]), false, PANEL_WIDTH_M),
            ("tilted as on his picture", 0, posed(10.0, -15.0, 6.4, [0.05, -0.04, 0.03]), false, PANEL_WIDTH_M),
            ("rolled 90 degrees", 1, posed(0.0, 0.0, 90.0, [0.0, 0.1, 0.0]), false, PANEL_WIDTH_M),
            ("upside down", 0, posed(0.0, 0.0, 180.0, [0.0, 0.05, 0.05]), false, PANEL_WIDTH_M),
            ("in the left hand, turned away", 0, posed(60.0, 20.0, -10.0, [-0.1, 0.0, -0.1]), false, PANEL_WIDTH_M),
            ("dropped in the room", 1, posed(-30.0, 10.0, 15.0, [0.2, -0.1, -0.2]), true, PANEL_WIDTH_M),
            ("a small avatar's", 1, posed(5.0, -5.0, 3.0, [0.0, 0.0, 0.0]), false, 0.22),
            ("a large avatar's", 0, posed(-5.0, 5.0, -3.0, [0.0, 0.0, 0.0]), false, 0.36),
        ];
        let picture_corners = [[-1.0f32, -1.0f32], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].map(|[x, y]| [x * (zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT), y * (zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT)]);
        let picture = egui::Rect::from_min_max(egui::pos2(-zones::CAMERA_HALF[0], -zones::CAMERA_HALF[1]), egui::pos2(zones::CAMERA_HALF[0], zones::CAMERA_HALF[1]));
        let row = egui::Rect::from_min_max(egui::pos2(-zones::VRCHAT_CAMERA_ROW[0], zones::CAMERA_HALF[1]), egui::pos2(zones::VRCHAT_CAMERA_ROW[1], zones::VRCHAT_CAMERA_ROW[2]));
        for (name, hand, moved, drop, width) in cases {
            // VRChat's panel where it opened, and how wide; ours laid by the sandbox's fit at the sandbox's width.
            let truth_open = then(&Fit::SANDBOX.opening(&head, &wrist), &moved_by(ENZO));
            let true_unit = width / camera_track::PANEL_SIZE[0];
            let mut reckon = Reckon::default();
            reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::SANDBOX);
            // The hand takes it 6 cm in front of its middle, and moves.
            let grip = then(&truth_open, &posed(0.0, 0.0, 0.0, [0.0, -0.02, 0.06]));
            let mut hands = [None; 2];
            hands[hand] = Some(grip);
            reckon.step(hands, [false; 2], [false; 2]);
            let mut grips = [false; 2];
            grips[hand] = true;
            assert_eq!(reckon.step(hands, grips, [false; 2]).1.taken, Some(hand), "{name}");
            let now_hand = then(&grip, &moved);
            hands[hand] = Some(now_hand);
            let truth = then(&now_hand, &then(&undone(&grip), &truth_open));
            reckon.step(hands, grips, [false; 2]);
            if drop {
                assert_eq!(reckon.step(hands, [false; 2], [false; 2]).1.let_go, Some(hand), "{name}");
                hands[hand] = Some(posed(0.0, 0.0, 0.0, [0.0, 1.0, 0.0]));
            }
            let lay = |reckon: &Reckon, hands: [Option<Matrix34>; 2], right: bool| -> Vec<(Zone, Vec<egui::Pos2>)> {
                let mut r = *reckon;
                let (frame, _) = r.step(hands, if drop { [false; 2] } else { grips }, [false; 2]);
                let plane = Plane { frame: frame.unwrap(), unit: r.unit() };
                let back = space::inverse(&truth);
                let mut places: Vec<Placed> = Zone::CAMERA.iter().map(|z| zones::in_units(*z)).map(|p| if right { p.mirrored() } else { p }).collect();
                camera_column_out(&mut places, 10.0, right);
                places
                    .iter()
                    .filter(|p| !matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraShareDesk))
                    .map(|placed| {
                        let quad = plane.camera_quad(placed);
                        let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(u, v)| {
                            // Into VRChat's own panel, in its own units (y down).
                            let local = space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]));
                            assert!(local[2].abs() < 0.002, "{name}: {:?} off VRChat's plane by {:.1} mm", placed.zone, local[2] * 1000.0);
                            egui::pos2(local[0] / true_unit, -local[1] / true_unit)
                        });
                        (placed.zone, corners.to_vec())
                    })
                    .collect()
            };
            let corners_off = |laid: &[(Zone, Vec<egui::Pos2>)]| -> f32 {
                let scan = &laid.iter().find(|(z, _)| *z == Zone::CameraScan).unwrap().1;
                // Each corner of VRChat's picture to the nearest of ours (the quad's corners come in its own order).
                picture_corners.iter().map(|c| scan.iter().map(|p| (p.x - c[0]).hypot(p.y - c[1])).fold(f32::MAX, f32::min)).fold(0.0, f32::max)
            };
            // As it was: the corners well off VRChat's picture, however it is held.
            assert!(corners_off(&lay(&reckon, hands, false)) > 50.0, "{name}: the defect reproduces ({:.0} units)", corners_off(&lay(&reckon, hands, false)));
            // Two still looks with both eyes, as the picture reader gives them (the second 2 mm off, its noise), after the hand settled.
            let at = std::time::Instant::now() + SETTLE + Duration::from_millis(100);
            let mut correcting = Correcting::default();
            let seen = |frame: Matrix34| Sighting { at, frame, width_m: width, hands, still: true };
            assert_eq!(correcting.sighting(&mut reckon, &seen(truth)), Ok(None), "{name}");
            assert!(correcting.sighting(&mut reckon, &seen(then(&truth, &moved_by([0.0, 0.002, 0.0])))).unwrap().is_some(), "{name}: corrected");
            for right in [false, true] {
                let laid = lay(&reckon, hands, right);
                assert!(corners_off(&laid) <= 3.0, "{name}, right {right}: the corners {:.1} units off VRChat's picture", corners_off(&laid));
                for (zone, corners) in laid.iter().filter(|(z, _)| !matches!(z, Zone::CameraScan | Zone::CameraLineUp | Zone::CameraPattern)) {
                    let r = egui::Rect::from_points(corners).shrink(0.01);
                    assert!(!r.intersects(picture), "{name}, right {right}: {zone:?} covers VRChat's picture ({r:?})");
                    assert!(!r.intersects(row), "{name}, right {right}: {zone:?} covers VRChat's row of buttons ({r:?})");
                }
            }
        }
    }

    /// Lining up by hand: the press on the corners decides what is dragged.
    #[test]
    fn a_press_near_a_corner_resizes_and_elsewhere_moves() {
        let corner = [zones::CAMERA_HALF[0] + zones::CAMERA_SCAN_OUT, zones::CAMERA_HALF[1] + zones::CAMERA_SCAN_OUT];
        assert_eq!(line_up_corner([corner[0] - 10.0, corner[1] - 5.0]), Some([-corner[0], -corner[1]]), "the bottom right corner: the top left stays");
        assert_eq!(line_up_corner([-corner[0] + 3.0, corner[1]]), Some([corner[0], -corner[1]]));
        assert_eq!(line_up_corner([0.0, 0.0]), None, "the middle moves them all");
        assert_eq!(line_up_corner([0.0, corner[1]]), None, "the middle of an edge too");
    }

    /// While the camera is held, a look is compared with the hand where it was then only if it was still: a hand that moved within the last
    /// 120 ms is not.
    #[test]
    fn a_hand_is_still_when_its_last_poses_agree() {
        let now = Instant::now();
        let at = |x: f32| Some(space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.2, -0.3]));
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let kept = |xs: &[(u64, f32)]| xs.iter().map(|(ms, x)| (now + Duration::from_millis(*ms), head, [None, at(*x)])).collect::<std::collections::VecDeque<_>>();
        let still = kept(&[(0, 0.0), (40, 0.002), (80, 0.004), (120, 0.005)]);
        assert!(hand_still(&still, now + Duration::from_millis(120), 1));
        let moving = kept(&[(0, 0.0), (40, 0.01), (80, 0.02), (120, 0.03)]);
        assert!(!hand_still(&moving, now + Duration::from_millis(120), 1));
        assert!(!hand_still(&still, now + Duration::from_millis(120), 0), "the other hand: not tracked, not known still");
        assert!(!hand_still(&kept(&[(0, 0.0)]), now, 1), "one pose says nothing of a move");
    }

    /// Request 18: the tools show only where the panel is known: laid by a fit measured at an earlier opening (at once), measured now, or after
    /// [`MEASURE_FOR`] at the latest; a hand taking the panel ends the measuring.
    #[test]
    fn the_camera_tools_wait_for_the_panel_to_be_measured() {
        let now = Instant::now();
        let fresh = Measuring { opened: Some(now), wrist: Some(space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0])), ..Default::default() };
        assert!(fresh.looking() && !fresh.shown(false, false), "not shown at a guess");
        assert!(fresh.shown(true, false), "taken by a hand: shown where it goes");
        assert!(fresh.shown(false, true), "the picture cannot be read: shown at the guess");
        assert!(Measuring { kept: true, ..fresh.clone() }.shown(false, false), "a fit kept from an earlier opening: at once");
        let measured = Measuring { measured: true, ..fresh.clone() };
        assert!(measured.shown(false, false) && !measured.looking());
        let waited = Measuring { opened: now.checked_sub(MEASURE_FOR), ..fresh.clone() };
        assert!(waited.shown(false, false) && waited.looking(), "shown at the guess, still read to lay it right");
        let done = Measuring { opened: now.checked_sub(LOOK_FOR), ..fresh };
        assert!(!done.looking(), "the picture is read a few seconds at most");
    }

    /// Enzo (F17): the page a code opened lies over the camera's top edge and never in front of the camera: in its plane over a camera held upright, stood up over
    /// one lying flat, and over one tilted back.
    #[test]
    fn the_page_from_a_code_stands_on_the_camera_s_top_edge() {
        let held = [
            ("upright", camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.4])),
            ("flat", camera_at([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, -0.4])),
            ("tilted back", camera_at([1.0, 0.0, 0.0], [0.0, 0.6, -0.8], [0.0, 1.1, -0.4])),
            ("rolled", camera_at([0.94, 0.34, 0.0], [-0.34, 0.94, 0.0], [0.0, 1.2, -0.4])),
        ];
        for (name, camera) in held {
            let top = camera_top_plane(&camera);
            let edge = zones::CAMERA_HALF[1] * camera.unit;
            let to_camera = space::inverse(&camera.frame);
            for zone in [Zone::CameraWebBar, Zone::CameraWeb] {
                let quad = top.quad(&on_camera_top(zones::in_units(zone)), 0.0, NEAR_M);
                for (u, v) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
                    let corner = space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0]);
                    let local = space::apply(&to_camera, corner);
                    assert!(local[1] >= edge - 0.005, "{name}: {zone:?} reaches over the camera ({local:?})");
                    // Over the camera's top edge where it is, however the camera is rolled.
                    let edge_under = space::apply(&camera.frame, [local[0], edge, 0.0])[1];
                    assert!(corner[1] >= edge_under - 0.005, "{name}: {zone:?} hangs below the camera's top edge");
                }
            }
            let (page_up, camera_up) = (space::axis(&top.frame, 1), space::axis(&camera.frame, 1));
            match name {
                "upright" | "rolled" => assert!(space::dot(page_up, camera_up) > 0.999, "{name}: in the camera's own plane"),
                _ => assert!(page_up[1] > 0.95, "{name}: stood up ({page_up:?})"),
            }
            assert!(space::axis(&top.frame, 2)[2] > 0.5, "{name}: it faces the person");
        }
    }
}
