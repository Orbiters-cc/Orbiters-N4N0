//! VRChat menu-button state machine, hold/tap rules, idle timeout steps, and VRChat registry settings.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::backend::Ctl;
#[allow(unused_imports)]
use crate::overlay::actions::Actions;
#[allow(unused_imports)]
use crate::overlay::floating::laser::{self, Lasers};
#[allow(unused_imports)]
use crate::overlay::floating::space::{self, Quad, V3};
#[allow(unused_imports)]
use crate::overlay::orbit::block::{Block, HandNow, Stuck};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_frames::{CameraWatch, Source};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_track;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Around, Placed, Zone};
#[allow(unused_imports)]
use crate::overlay::orbit::Panels;
#[allow(unused_imports)]
use crate::overlay::Presenter;
#[allow(unused_imports)]
use crate::state::{OrbitStatus, Snapshot};
#[allow(unused_imports)]
use egui::Pos2;
#[allow(unused_imports)]
use orbiters_core::settings::VrMotion;
#[allow(unused_imports)]
use orbiters_i18n::mark;
#[allow(unused_imports)]
use orbiters_openvr::{self as vr, ControllerRole, Matrix34, Pose, Universe, MAX_DEVICES};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use std::time::{Duration, Instant};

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
pub(super) enum Found {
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
pub(super) struct Press {
    /// When it began, as SteamVR timed it.
    pub(super) began: Instant,
    pub(super) found: Found,
    /// It began within [`DOUBLE_TAP`] of the release of a tap on the same hand that opened the Quick Menu, with VRChat's double tap on: short, it is its Main Menu.
    pub(super) second_tap: bool,
    /// It opened a wheel while held: its release does nothing more.
    pub(super) used: bool,
    /// It began in the same frame of VRChat's as the other hand's press: VRChat saw only that one (both buttons together, twice in the sandbox).
    pub(super) unseen: bool,
    /// Taken as begun over nothing, and the eye's picture has VRChat's Quick Menu up on this hand: its release is over that menu. Until then nothing of
    /// ours comes up for it: it is about to go.
    pub(super) over: Option<usize>,
}

/// A short press began this soon after the release of a short press on the same hand is a double tap: with its setting on, VRChat opens its Main Menu
/// (sandbox, 2026-11-30, at 72 Hz: second presses 115 to 160 ms after the first's release opened it, 157 to 169 ms did not; the app's own edge times, a frame either way).
pub const DOUBLE_TAP: Duration = Duration::from_millis(155);

/// What changed what VRChat has up, kept in order for a while ([`KEPT_FOR_MOVES`]), so that a move its log tells late is put in its place and what
/// came after it is done again ([`MenuButtons::vrchat_moved_player`]; batch 1208 re-check: order, not windows).
#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
    /// A turn in which a menu button went down or up (or a held one opened a wheel), as read.
    Turn([ButtonRead; 2], Instant),
    Reset(&'static str),
    SaidOff(bool),
    SaidWrong(bool),
    MainMenuOpened,
    /// A press on a tile of VRChat's Quick Menu that opens its Main Menu ([`super::ghost`]).
    MainMenuPressed,
    /// VRChat's log, which tells of its Main Menu, says nothing of the one [`Event::MainMenuPressed`] or [`Event::MainMenuOpened`] took as opened.
    MainMenuDenied,
    NotOpened,
    SeenOpen(usize),
    Walking,
    WheelGone(usize),
    CameraOpened,
    MainMenuSaid(bool, Instant),
    HeadsetOff,
    /// VRChat moved the player: a room left or joined (`room`), or a Respawn from its Quick Menu.
    Moved { room: bool },
}

/// How long what changed what is up is kept to be done again: a move's line is read within a second or two of it, and one older than this is let be.
pub(super) const KEPT_FOR_MOVES: Duration = Duration::from_secs(30);
/// How far this clock's instants and the log's seconds may disagree (the log's stamp and the system clock against `Instant`).
pub(super) const LOG_SLACK: Duration = Duration::from_millis(150);
/// From a click on VRChat's Quick Menu (its trigger let go: Unity presses a button then) to the line of the Respawn it pressed. Measured: the one
/// Respawn of Enzo's that both logs saw (2026-12-08, `output_log_2026-12-08_03-27-47.txt` and the overlay's vr-test.log) has the click and the line
/// `Setting seated play mode: False` in the same second, 03:47:44 (02:47:44 UTC): under a second. Both logs say whole seconds; the rest is a guess
/// (VRChat respawns in the frame of the click, or a few frames after).
pub const CLICK_TO_LINE: Duration = Duration::from_millis(100);

/// From a click on VRChat's Quick Menu to the line that says it holds the player still for the Main Menu that click opened: the same second in the one
/// report that has both (batch 1235); the rest is room for a slow frame at the 17 to 38 frames a second he plays at.
pub(super) const CLICK_TO_HELD: Duration = Duration::from_millis(500);

/// A press on a tile that opens the Main Menu is in VRChat's log within this: its line is written in the frame it opens, and the log is read five times a
/// second ([`super::menu_log`]).
pub(super) const LOG_WOULD_SAY: Duration = Duration::from_millis(1500);

/// This long after the last press, what VRChat's log says of its Main Menu is from after that press: its lines say whole seconds, and the log is read
/// about once a second.
pub(super) const LOG_SETTLED: Duration = Duration::from_millis(2500);

/// One frame of VRChat's at the emulated headset's 72 Hz, where it was measured: two presses that begin within it are one to VRChat.
pub const FRAME_72: Duration = Duration::from_micros(13_889);

/// Losing the tab row, or a press on one of its tiles, can suggest the Main Menu but cannot establish it.
/// Only those decisions can be reversed, by fresh pictures of the tabs or by VRChat's log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MainMenu {
    Inferred,
    /// By a press on a tile that opens it, with the Quick Menu up on that hand.
    Pressed(usize),
    Confirmed,
}

/// From the menu button of each hand to what VRChat should be showing, as VRChat has them: one Quick Menu or Main Menu, or a wheel on either hand or both.
#[derive(Clone, Debug)]
pub struct MenuButtons {
    /// What shows, with the newest wheel when there are two.
    pub(super) open: Open,
    /// With a wheel taken as open: the other hand's wheel is open too (VRChat keeps both; ours have a ring for the one in `open`).
    pub(super) second_wheel: bool,
    pub(super) down: [bool; 2],
    /// Each hand's press under way.
    pub(super) presses: [Option<Press>; 2],
    /// VRChat's Main Menu is up (a button of its Quick Menu, a double tap, a binding opened it): a short press of the menu button closes it and opens
    /// nothing, a held one does nothing (seen in the SteamVR sandbox).
    pub(super) main_menu: Option<MainMenu>,
    /// The hand of the last press.
    pub(super) last: Option<usize>,
    /// When the last press began, as SteamVR timed it.
    pub(super) began: Option<Instant>,
    /// The last tap that opened the Quick Menu: its hand and its release (for VRChat's double tap).
    pub(super) last_short: Option<(usize, Instant)>,
    /// How long a press is held to be the wheel's ([`HOLD`] unless Settings says otherwise).
    pub(super) hold: Duration,
    /// VRChat opens its wheel on a held menu button (its setting "Hold Quick Menu for Action Menu", on unless turned off): off, a press of any length is the
    /// Quick Menu's.
    pub(super) hold_opens_wheel: bool,
    /// VRChat opens its Main Menu on a double tap of the menu button (its setting, read like the one above; off unless it says on).
    pub(super) double_tap: bool,
    /// One frame of the headset's (VRChat renders at its rate): presses of both hands within it are one press to VRChat.
    pub(super) frame: Duration,
    /// The person said what shows with a feedback button: a look at the eye's picture does not overrule that until the next press.
    pub(super) said_by_person: bool,
    /// Presses let go so far (that VRChat saw): each asks for looks at the eye's picture, also when it changed nothing here.
    pub(super) releases: u32,
    /// Why `open` is what it is: the rule that last changed it (for the menu mismatch reports, [`crate::mismatch`]).
    pub(super) why: &'static str,
    /// What changed what is up since `base`, in order, each at its time ([`Event`]), for [`KEPT_FOR_MOVES`].
    pub(super) journal: Vec<(Instant, Event)>,
    /// What was up before the first of `journal`.
    pub(super) base: Option<Box<MenuButtons>>,
    /// The latest turn's time: when what is said with no time of its own happened.
    pub(super) last_turn: Option<Instant>,
    /// Clicks VRChat got with its laser on its Quick Menu's panel, as it would lie on that hand, in order ([`MenuButtons::quick_menu_activated`]).
    pub(super) activations: Vec<(Instant, usize)>,
    /// The last click VRChat got with its Quick Menu taken as open, wherever on it ([`MenuButtons::vrchat_got_a_click`]).
    pub(super) clicked: Option<Instant>,
    /// VRChat holds the player still for its Main Menu: from the line that says so to the one that lets go ([`MenuButtons::held_still_said`]).
    pub(super) held_for_menu: bool,
    /// The last press taken as opening VRChat's Main Menu ([`MenuButtons::main_menu_pressed`]).
    pub(super) pressed_at: Option<Instant>,
}

impl Default for MenuButtons {
    fn default() -> Self {
        // Buttons taken as held: one already down when this starts presses nothing.
        Self {
            open: Open::Closed,
            second_wheel: false,
            down: [true; 2],
            presses: [None; 2],
            main_menu: None,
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
            journal: Vec::new(),
            base: None,
            last_turn: None,
            activations: Vec::new(),
            clicked: None,
            held_for_menu: false,
            pressed_at: None,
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
        self.main_menu.is_some()
    }

    /// Whether VRChat has a wheel open on each hand, as taken.
    pub fn wheels(&self) -> [bool; 2] {
        std::array::from_fn(|h| self.wheel_on(h))
    }

    pub(super) fn wheel_on(&self, hand: usize) -> bool {
        self.open == Open::Wheel(hand) || (self.second_wheel && self.open == Open::Wheel(1 - hand))
    }

    /// Presses let go so far: a change asks for looks at the eye's picture.
    pub fn releases(&self) -> u32 {
        self.releases
    }

    /// A press under way on either hand.
    pub(super) fn pressing(&self) -> bool {
        self.presses.iter().any(Option::is_some)
    }

    /// [`MenuButtons::reset`], saying why.
    pub fn reset_because(&mut self, why: &'static str) {
        self.record(self.said_at(), Event::Reset(why));
    }

    /// Nothing is open: the person said so with the parts' close, or VRChat is not where a menu can be (a world change, the dashboard, it closed), or nothing happened for a long time.
    pub fn reset(&mut self) {
        self.reset_because("reset");
    }

    pub(super) fn clear(&mut self) {
        self.open = Open::Closed;
        self.second_wheel = false;
        self.presses = [None; 2];
        self.main_menu = None;
        self.last_short = None;
    }

    /// The person pressed "Menu should be off" (batch 1130 L): nothing of ours is to show, at once, and it is not to come back wrongly. What VRChat's log says
    /// of its Main Menu now (`main_menu_up`) is taken anew, so that the next press does what VRChat will do with it (with its Main Menu up, it closes it and opens
    /// nothing); the presses under way, if any, are forgotten (their release opens nothing of ours); and no look at the eye's picture reopens the Quick Menu's
    /// parts before the next press.
    pub fn person_said_off(&mut self, main_menu_up: bool) {
        self.record(self.said_at(), Event::SaidOff(main_menu_up));
    }

    /// The person pressed "Wrong menu showing" (batch 1130 L): what shows is the other of VRChat's two menus on the same hand, the Quick Menu's parts for the
    /// wheel's and the other way round; with VRChat's log saying its Main Menu is up, ours over it go (none of ours goes with its Main Menu). With nothing of ours
    /// up there is nothing to change. Says what is taken as open now.
    pub fn person_said_wrong(&mut self, main_menu_up: bool) -> Open {
        self.record(self.said_at(), Event::SaidWrong(main_menu_up));
        self.open
    }

    /// VRChat's Quick Menu was seen to go under a click of one of its buttons: its Main Menu took its place, most likely (`qm_buttons`).
    pub fn main_menu_opened(&mut self) {
        self.record(self.said_at(), Event::MainMenuOpened);
    }

    /// VRChat got a press on a tile of its Quick Menu that opens its Main Menu: ours go on the next turn. Its log and the looks say after whether it did.
    pub fn main_menu_pressed(&mut self) {
        if matches!(self.open, Open::QuickMenu(_)) {
            self.pressed_at = Some(self.said_at());
            self.record(self.said_at(), Event::MainMenuPressed);
        }
    }

    /// Each turn: whether VRChat's log would have said that its Main Menu came up (`tells`: it has told of it before, and the player is not held still by
    /// something else). With nothing said for [`LOG_WOULD_SAY`] after a press taken as opening it, it did not open: the Quick Menu the person opened is still
    /// there, and ours come back round it. What only the looks had suggested is let go, and nothing comes back.
    pub fn log_silent(&mut self, tells: bool, now: Instant) {
        let guessed = matches!(self.main_menu, Some(MainMenu::Pressed(_)));
        if guessed && tells && !self.pressing() && self.pressed_at.is_some_and(|at| now.saturating_duration_since(at) >= LOG_WOULD_SAY) {
            self.record(self.said_at(), Event::MainMenuDenied);
        }
    }

    /// VRChat's Quick Menu was not seen at all after these took it as opened, by a look that has seen it at earlier openings this session (round 2): VRChat did
    /// not open it (ours and VRChat's were out of step), so nothing is taken as open.
    pub fn not_opened(&mut self) {
        self.record(self.said_at(), Event::NotOpened);
    }

    /// VRChat's Quick Menu was seen up on `hand` while these took it as closed. Not over what the person said with a feedback button, nor over VRChat's Main
    /// Menu as its log has it (its tabs are seen for a moment while a double tap turns the Quick Menu into the Main Menu: sandbox, 2026-11-30).
    pub fn seen_open(&mut self, hand: usize) {
        self.record(self.said_at(), Event::SeenOpen(hand));
    }

    pub(in crate::overlay::orbit) fn check_after_change(&self, check: &mut crate::overlay::orbit::qm_buttons::QmCheck, now: Instant) {
        // The walking axis must still dismiss immediately. Verify that
        // prediction before a following hold can be mistaken for a wheel.
        if matches!(self.main_menu, Some(MainMenu::Inferred | MainMenu::Pressed(_))) || matches!(self.journal.last(), Some((_, Event::Walking | Event::WheelGone(_)))) {
            check.recheck_loss(now);
        } else {
            check.taken(matches!(self.open, Open::QuickMenu(_)), now);
        }
    }

    /// The same decision path for the live eye reader and the recorded menu replay.
    /// `hand`: where the look was, which a press begun since does not change.
    pub(in crate::overlay::orbit) fn apply_look(&mut self, verdict: crate::overlay::orbit::qm_buttons::Verdict, hand: Option<usize>) {
        use crate::overlay::orbit::qm_buttons::Verdict;
        match (verdict, self.open) {
            (Verdict::Gone, Open::QuickMenu(_)) => self.main_menu_opened(),
            (Verdict::NeverOpened, Open::QuickMenu(_)) => self.not_opened(),
            (Verdict::IdleGone, Open::QuickMenu(_)) => {
                self.reset_because("two trusted looks found VRChat's Quick Menu gone"); // i18n: not shown (a menu mismatch report's line)
            }
            (Verdict::There, Open::Closed | Open::Wheel(_)) => {
                if let Some(hand) = hand {
                    self.seen_open(hand);
                }
            }
            _ => {}
        }
    }

    /// The hand that last pressed the menu button.
    pub fn last_hand(&self) -> Option<usize> {
        self.last
    }

    /// Walking closes the Quick Menu. The wheel uses its stick to pick slices.
    pub fn walking(&mut self) {
        if matches!(self.open, Open::QuickMenu(_)) {
            self.record(self.said_at(), Event::Walking);
        }
    }

    pub(in crate::overlay::orbit) fn wheel_gone(&mut self, hand: usize) {
        self.record(self.said_at(), Event::WheelGone(hand));
    }

    /// A look at the eye's picture for the wheel on `hand`, asked at `at`, answered `found` ([`WheelCheck::gone`]): the wheel is taken as gone only
    /// when a look able to see it says so, also when the person said it was up with a feedback button (batch 1235: a ring put there by "Wrong menu
    /// showing" stayed over nothing for two and a half minutes; a look may always take ours away). True when it was taken as gone.
    pub(in crate::overlay::orbit) fn wheel_looked(&mut self, check: &mut crate::overlay::orbit::qm_buttons::WheelCheck, hand: usize, now: Instant, at: Instant, found: Option<bool>) -> bool {
        let gone = check.gone(now, at, found);
        if gone {
            self.wheel_gone(hand);
        }
        gone
    }

    /// VRChat's camera opened: its wheel goes then (Enzo). Its Quick Menu stays (batch 1206, Enzo's picture: the camera opened from the Quick
    /// Menu's camera icon, both up, "vrchat allows displaying both at the same time"), and our tools show beside both.
    pub fn camera_opened(&mut self) {
        self.record(self.said_at(), Event::CameraOpened);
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
        self.record(self.said_at(), Event::MainMenuSaid(up, until));
    }

    /// VRChat's log says it holds the player still (`still`), in the second ending at `until`, by something other than its camera flying: its Main Menu,
    /// when what opens it was just seen. That is a click VRChat got with its Quick Menu up, before the line and at most [`CLICK_TO_HELD`] before its
    /// second; a second tap; a page its log names; or the person saying nothing of ours should show. With none of those it may be a world's doing, and
    /// nothing is decided. Let go, that Main Menu closed. (Batch 1235: opened from the Quick Menu on Avatars, a page the log does not name, ours stayed over
    /// it for 13 s; and the press that closed it was taken as opening the Quick Menu, whose parts stood over nothing for 14 s.)
    ///
    /// Says whether its Main Menu is up by this.
    pub fn held_still_said(&mut self, still: bool, until: Instant, named: bool) -> bool {
        if !still {
            if std::mem::take(&mut self.held_for_menu) && !named {
                self.main_menu_said(false, until);
            }
            return false;
        }
        let from = until.checked_sub(Duration::from_secs(1)).unwrap_or(until);
        let click = self.clicked.filter(|&c| c + CLICK_TO_HELD >= from && c <= until + LOG_SLACK && self.began.is_none_or(|began| began <= c));
        self.held_for_menu = named || click.is_some() || self.main_menu();
        if self.held_for_menu {
            // A click after the last press: the line is of that click, and newer than the press, in whatever second.
            self.main_menu_said(true, click.map_or(until, |c| until.max(c + Duration::from_secs(1))));
        }
        self.held_for_menu
    }

    /// Whether VRChat holds the player still for its Main Menu, as last taken.
    pub fn held_for_menu(&self) -> bool {
        self.held_for_menu
    }

    /// VRChat holds the player still by something other than its camera, and its Main Menu is known to be up: by a page its log names, or by the person
    /// saying that the Quick Menu's parts do not belong there.
    pub fn held_still_by_word(&mut self) {
        self.held_for_menu = true;
    }

    /// VRChat got a click at `at` with its Quick Menu taken as open: one of its buttons may have opened its Main Menu.
    pub fn vrchat_got_a_click(&mut self, at: Instant) {
        self.clicked = Some(at);
    }

    /// What VRChat's log has said of its Main Menu and has not taken back (`up`), each turn: its word at the moment it came may have been passed over
    /// for a press in the same second, and with nothing pressed for [`LOG_SETTLED`] it is newer than all that was pressed. Up, the Quick Menu is not
    /// what shows, and the next short press closes it and opens nothing.
    pub fn main_menu_still(&mut self, up: bool, now: Instant) {
        let settled = self.began.is_none_or(|began| now.saturating_duration_since(began) >= LOG_SETTLED);
        if up && settled && self.main_menu != Some(MainMenu::Confirmed) && !self.pressing() && !matches!(self.open, Open::Wheel(_)) {
            self.record(self.said_at(), Event::MainMenuSaid(true, now + Duration::from_secs(1)));
        }
    }

    /// A native Quick Menu and any dialog on it are still in the game when
    /// proximity is lost. A wheel only lasts as long as its held press.
    pub(super) fn headset_change(&mut self, worn: bool, check: &mut crate::overlay::orbit::qm_buttons::QmCheck, now: Instant) {
        if matches!(self.open, Open::QuickMenu(_)) {
            if worn {
                check.resume(now);
            } else {
                self.presses = [None; 2];
                self.last_short = None;
            }
        } else if !worn {
            self.headset_off();
        }
    }

    /// Drop the button prediction and any held wheel.
    pub fn headset_off(&mut self) {
        if self.open != Open::Closed {
            self.record(self.said_at(), Event::HeadsetOff);
        }
    }

    /// VRChat's log said it moved the player by itself in the second ending at `until` (its lines carry whole seconds), read `now`: a room left or
    /// joined (`room`: Go Home, a join, a rejoin, a portal) or its seated play mode set (a Respawn, a spawn, a seat). VRChat closes its Quick Menu at a
    /// Respawn and for a load without the menu button, and says nothing of it (Enzo, 2026-12-08: "When I click the button respawn in the quick menu
    /// it closes it but not the overlay menu").
    ///
    /// The click that pressed it: one VRChat got with its laser on its Quick Menu's panel while that menu was up as now told
    /// ([`MenuButtons::quick_menu_activated`]), before the line was read and at most [`CLICK_TO_LINE`] (and the clocks' slack) before its second;
    /// each click counts once. The move is taken [`CLICK_TO_LINE`] after it, within its second: a press in that time is taken as before it, one
    /// later as after it. A seated line with no such click (a seat, a spawn; a Respawn by a controller binding, unseen) changes nothing. A room's
    /// line always closes it, at the start of its second, a press within that second taken as after it; a click is no evidence for it (an
    /// ordinary tab clicked on a menu opened during a join is not the join, batch 1208 re-check of 113847bf). That loses
    /// least: wrong, ours show over nothing, which "Menu should be off" clears; the other way round VRChat's menu would be up with ours closed, which
    /// only a look at the eye's picture could put right, and those do not see it in Enzo's headset (batch 1208).
    ///
    /// The move is put in its place among what changed what is up since ([`Event`]), all of which is done again from before it: what shows is what
    /// the presses after it did. Says when it was taken to happen, `None` when it was not taken (no such click; older than [`KEPT_FOR_MOVES`]).
    pub fn vrchat_moved_player(&mut self, until: Instant, room: bool, now: Instant) -> Option<Instant> {
        let from = until.checked_sub(Duration::from_secs(1)).unwrap_or(until);
        let at = if room {
            from
        } else {
            let click = self.activations.iter().rev().copied().find(|&(c, hand)| {
                c <= now && c + CLICK_TO_LINE + LOG_SLACK >= from && c <= until + LOG_SLACK && self.open_at(c) == Open::QuickMenu(hand)
            })?;
            self.activations.retain(|&a| a != click);
            (click.0 + CLICK_TO_LINE).clamp(from, until)
        };
        if now.checked_sub(KEPT_FOR_MOVES).is_some_and(|kept| at < kept) {
            return None;
        }
        if self.base.is_none() {
            self.base = Some(Box::new(self.bare()));
        }
        let place = self.journal.iter().rposition(|(t, _)| *t <= at).map_or(0, |i| i + 1);
        self.journal.insert(place, (at, Event::Moved { room }));
        self.rebuild(now);
        Some(at)
    }

    /// VRChat got a click at `at` with its laser on its Quick Menu's panel as it lies on `hand` (a trigger let go there, begun off our parts): what
    /// may be a Respawn ([`MenuButtons::vrchat_moved_player`]). Kept whatever is taken as open now: a move told late may show that menu was up then.
    pub fn quick_menu_activated(&mut self, at: Instant, hand: usize) {
        self.activations.push((at, hand));
    }

    /// Clicks on VRChat's Quick Menu's panel kept as a Respawn's evidence.
    pub fn activations(&self) -> usize {
        self.activations.len()
    }

    /// When what is said with no time of its own happened: the latest turn's.
    pub(super) fn said_at(&self) -> Instant {
        self.last_turn.unwrap_or_else(Instant::now)
    }

    /// This without what is kept to be done again.
    pub(super) fn bare(&self) -> MenuButtons {
        MenuButtons { journal: Vec::new(), base: None, activations: Vec::new(), ..self.clone() }
    }

    /// `event`, kept at `at` and done.
    pub(super) fn record(&mut self, at: Instant, event: Event) {
        if self.base.is_none() {
            self.base = Some(Box::new(self.bare()));
        }
        self.journal.push((at, event));
        self.apply(event);
    }

    /// What was taken as open at `at`, as what is kept says now (a move told since put in its place).
    pub(super) fn open_at(&self, at: Instant) -> Open {
        let Some(base) = self.base.as_deref() else { return self.open };
        let mut then = base.clone();
        for &(_, event) in self.journal.iter().take_while(|(t, _)| *t <= at) {
            then.apply(event);
        }
        then.open
    }

    /// What is up, done again from `base` through what is kept, the presses held now included.
    pub(super) fn rebuild(&mut self, now: Instant) {
        let Some(base) = self.base.as_deref() else { return };
        let mut again = base.clone();
        (again.hold, again.hold_opens_wheel, again.double_tap, again.frame) = (self.hold, self.hold_opens_wheel, self.double_tap, self.frame);
        for &(_, event) in &self.journal {
            again.apply(event);
        }
        // A press still held past the hold opens its wheel now.
        let down = self.down;
        again.turn(down.map(|down| ButtonRead { down, since: now }), now);
        self.open = again.open;
        self.second_wheel = again.second_wheel;
        self.down = again.down;
        self.presses = again.presses;
        self.main_menu = again.main_menu;
        self.last = again.last;
        self.began = again.began;
        self.last_short = again.last_short;
        self.said_by_person = again.said_by_person;
        self.why = again.why;
    }

    /// What is older than [`KEPT_FOR_MOVES`] goes into `base`.
    pub(super) fn forget_old(&mut self, now: Instant) {
        let Some(kept) = now.checked_sub(KEPT_FOR_MOVES) else { return };
        let old = self.journal.iter().take_while(|(t, _)| *t < kept).count();
        if old > 0 {
            if let Some(base) = self.base.as_mut() {
                for (_, event) in self.journal.drain(..old) {
                    base.apply(event);
                }
            }
        }
        if self.journal.is_empty() {
            self.base = None;
        }
        self.activations.retain(|&(c, _)| c >= kept);
    }

    /// What `event` does to what is up.
    pub(super) fn apply(&mut self, event: Event) {
        match event {
            Event::Turn(read, now) => self.turn(read, now),
            Event::Reset(why) => {
                self.clear();
                self.why = why;
            }
            Event::SaidOff(main_menu_up) => {
                self.open = Open::Closed;
                self.second_wheel = false;
                self.presses = [None; 2];
                self.main_menu = main_menu_up.then_some(MainMenu::Confirmed);
                self.last_short = None;
                self.said_by_person = true;
                self.why = "the person pressed \"Menu should be off\": nothing is taken as open, VRChat's Main Menu as its log says"; // i18n: not shown (a menu mismatch report's line)
            }
            Event::SaidWrong(main_menu_up) => {
                self.presses = [None; 2];
                self.last_short = None;
                self.second_wheel = false;
                self.said_by_person = true;
                (self.open, self.why) = match self.open {
                    Open::QuickMenu(_) if main_menu_up => {
                        self.main_menu = Some(MainMenu::Confirmed);
                        (Open::Closed, "the person pressed \"Wrong menu showing\" over the Quick Menu's parts with VRChat's Main Menu up: ours went") // i18n: not shown (a menu mismatch report's line)
                    }
                    Open::QuickMenu(hand) => (Open::Wheel(hand), "the person pressed \"Wrong menu showing\" over the Quick Menu's parts: the wheel's on that hand"), // i18n: not shown (a menu mismatch report's line)
                    Open::Wheel(hand) => (Open::QuickMenu(hand), "the person pressed \"Wrong menu showing\" over the wheel's parts: the Quick Menu's on that hand"), // i18n: not shown (a menu mismatch report's line)
                    Open::Closed => (Open::Closed, "the person pressed \"Wrong menu showing\" with nothing of ours taken as open: nothing to change"), // i18n: not shown (a menu mismatch report's line)
                };
                if matches!(self.open, Open::Wheel(_) | Open::QuickMenu(_)) {
                    self.main_menu = None;
                }
            }
            Event::MainMenuOpened => {
                self.clear();
                self.main_menu = Some(MainMenu::Inferred);
                self.why = "the Quick Menu's tabs were gone from the eye's picture after a click VRChat got: its Main Menu, most likely"; // i18n: not shown (a menu mismatch report's line)
            }
            Event::MainMenuPressed => {
                if let Open::QuickMenu(hand) = self.open {
                    self.clear();
                    self.main_menu = Some(MainMenu::Pressed(hand));
                    self.why = "VRChat got a press on a tile of its Quick Menu that opens its Main Menu"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::MainMenuDenied => {
                if let Some(MainMenu::Pressed(hand)) = self.main_menu {
                    self.main_menu = None;
                    self.open = Open::QuickMenu(hand);
                    self.why = "VRChat's log says nothing of a Main Menu after that press: its Quick Menu is still there"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::NotOpened => {
                if matches!(self.open, Open::QuickMenu(_)) && !self.pressing() {
                    self.open = Open::Closed;
                    self.why = "the Quick Menu was taken as opened, and looks that see it at other openings saw nothing: VRChat had not opened it"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::SeenOpen(hand) => {
                if self.said_by_person || self.main_menu == Some(MainMenu::Confirmed) {
                    return;
                }
                if self.pressing() {
                    // VRChat answers a tap at its release: what the picture shows was up before this press, and the press is on it. (60106: the
                    // correction was dropped for a press 3 ms old, whose release then opened ours as VRChat's closed, and every press after it.)
                    let over_nothing = self.open == Open::Closed && self.presses.iter().flatten().all(|p| p.found == Found::Nothing && !p.used && !p.second_tap);
                    if over_nothing {
                        for (h, press) in self.presses.iter_mut().enumerate() {
                            if let Some(press) = press {
                                (press.over, press.found) = (Some(hand), if h == hand { Found::QuickMenuHere } else { Found::QuickMenuThere });
                            }
                        }
                    }
                } else {
                    self.main_menu = None;
                    self.open = Open::QuickMenu(hand);
                    self.second_wheel = false;
                    self.why = "the Quick Menu's tabs were seen in the eye's picture while it was taken as closed"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::Walking => {
                if matches!(self.open, Open::QuickMenu(_)) {
                    self.open = Open::Closed;
                    self.why = "the walking stick moved beyond its dead zone"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::WheelGone(hand) => {
                if self.open == Open::Wheel(hand) {
                    self.close_wheel(hand);
                    self.why = "VRChat's wheel went away in the eye picture"; // i18n: not shown (diagnostics)
                }
            }
            Event::CameraOpened => {
                if !matches!(self.open, Open::QuickMenu(_)) {
                    self.open = Open::Closed;
                    self.why = "VRChat said its camera opened: its wheel goes then"; // i18n: not shown (a menu mismatch report's line)
                }
                self.second_wheel = false;
                self.presses = [None; 2];
            }
            Event::MainMenuSaid(up, until) => {
                if !up {
                    if self.main_menu.take().is_some() {
                        self.why = "VRChat's log said its Main Menu closed"; // i18n: not shown (a menu mismatch report's line)
                    }
                    return;
                }
                let second = until.checked_sub(Duration::from_secs(1)).unwrap_or(until);
                if self.began.is_some_and(|began| began > second) || self.pressing() {
                    return;
                }
                self.main_menu = Some(MainMenu::Confirmed);
                if matches!(self.open, Open::QuickMenu(_)) {
                    self.open = Open::Closed;
                    self.why = "VRChat's log said its Main Menu came up: the Quick Menu is not what shows"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::HeadsetOff => {
                if self.open != Open::Closed {
                    self.clear();
                    self.why = "the headset was taken off"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            // A wheel lives on its held button, whose release closes it; VRChat's Main Menu has its own lines.
            Event::Moved { room } => {
                if matches!(self.open, Open::QuickMenu(_)) {
                    self.open = Open::Closed;
                    self.last_short = None;
                    self.why = if room {
                        "VRChat's log said it left or joined a room (Go Home, a join, a portal): it closes its menus for the load" // i18n: not shown (a menu mismatch report's line)
                    } else {
                        "VRChat's log said it placed the player anew right after a click on its Quick Menu's panel (its Respawn): it closed that menu" // i18n: not shown (a menu mismatch report's line)
                    };
                }
            }
        }
    }

    /// [`MenuButtons::step_read`] with each button's change taken at this turn: what a turn without SteamVR's times has.
    pub fn step(&mut self, down: [bool; 2], now: Instant) -> Open {
        self.step_read(down.map(|down| ButtonRead { down, since: now }), now)
    }

    /// What VRChat has up for a press beginning on `hand`.
    pub(super) fn found(&self, hand: usize) -> Found {
        match self.open {
            Open::Wheel(_) if self.wheel_on(hand) => Found::WheelHere,
            Open::Wheel(_) => Found::WheelThere,
            Open::QuickMenu(h) if h == hand => Found::QuickMenuHere,
            Open::QuickMenu(_) => Found::QuickMenuThere,
            Open::Closed if self.main_menu() => Found::MainMenu,
            Open::Closed => Found::Nothing,
        }
    }

    /// One turn: each hand's menu button as read, with SteamVR's time of its last change. A press is timed from its own press to its own release, never from
    /// the turns that saw them: a turn late by a frame or a stall moves neither (VRChat times them on its own frames, independent of these). Each hand's
    /// press is its own, as VRChat's are; what it does is VRChat's own rule for what it found up when it began ([`Found`]) and for what is up when it acts:
    /// nothing here makes VRChat do anything.
    pub fn step_read(&mut self, read: [ButtonRead; 2], now: Instant) -> Open {
        self.last_turn = Some(now);
        let edge = (0..2).filter(|&h| read[h].down != self.down[h]).map(|h| read[h].since.min(now)).min();
        if let Some(at) = edge {
            self.record(at, Event::Turn(read, now));
        } else {
            let (was, before) = ((self.open, self.second_wheel), self.base.is_none().then(|| self.bare()));
            self.turn(read, now);
            // A held press that opened a wheel: kept as well, to open it at that time when what is up is done again.
            if (self.open, self.second_wheel) != was {
                if let Some(before) = before {
                    self.base = Some(Box::new(before));
                }
                self.journal.push((now, Event::Turn(read, now)));
            }
        }
        self.forget_old(now);
        self.open
    }

    /// One turn of [`MenuButtons::step_read`].
    pub(super) fn turn(&mut self, read: [ButtonRead; 2], now: Instant) {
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
                self.presses[hand] = Some(Press { began, found: self.found(hand), second_tap, used: false, unseen, over: None });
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
            let free = !matches!(self.open, Open::QuickMenu(_)) && !self.main_menu() && !self.wheel_on(hand);
            if read[hand].down && !press.unseen && !press.used && press.over.is_none() && matches!(press.found, Found::Nothing | Found::WheelThere | Found::QuickMenuThere) && free && now.saturating_duration_since(press.began) >= wheel_at {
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
                    if let Some(there) = press.over {
                        (self.open, self.second_wheel, self.main_menu) = (Open::QuickMenu(there), false, None);
                        self.presses.iter_mut().flatten().for_each(|p| p.over = None);
                    }
                    self.release(hand, press, long);
                }
                // Only a tap that found nothing up (it opened the Quick Menu) begins a double tap: seven quick taps in the sandbox gave the Quick Menu, its Main
                // Menu, closed, the Quick Menu, its Main Menu, closed, the Quick Menu (campaign case `fast-clicks`, 2026-11-30).
                self.last_short = (!long && !press.second_tap && press.found == Found::Nothing).then_some((hand, released));
            }
            self.presses[hand] = None;
        }
        self.down = read.map(|r| r.down);
    }

    /// The wheel on `hand` closes; the other hand's stays if it is open.
    pub(super) fn close_wheel(&mut self, hand: usize) {
        if self.open == Open::Wheel(hand) {
            self.open = if self.second_wheel { Open::Wheel(1 - hand) } else { Open::Closed };
        }
        self.second_wheel = false;
    }

    /// What VRChat does at the release of a press of `hand` that opened no wheel, held past the hold or not.
    pub(super) fn release(&mut self, hand: usize, press: Press, long: bool) {
        if press.second_tap && !long {
            (self.open, self.second_wheel, self.main_menu) = (Open::Closed, false, Some(MainMenu::Confirmed));
            self.why = "a second short press within the double tap: VRChat's Main Menu"; // i18n: not shown (a menu mismatch report's line)
            return;
        }
        if long {
            // Held past the hold and let go before a turn saw it held that long (a late turn): VRChat opened its wheel while it was held, if it could.
            let free = !matches!(self.open, Open::QuickMenu(_)) && !self.main_menu() && !self.wheel_on(hand);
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
                _ if self.main_menu() => {
                    self.main_menu = None;
                    (Open::Closed, "short press with VRChat's Main Menu taken as up: it closed, nothing opened") // i18n: not shown (a menu mismatch report's line)
                }
                _ => (Open::QuickMenu(hand), "short press (under the hold) let go: the Quick Menu on that hand"), // i18n: not shown (a menu mismatch report's line)
            };
        }
    }

    /// A held press of `hand` opens a wheel there: a second one when the other hand's is open.
    pub(super) fn wheel(&mut self, hand: usize) {
        self.second_wheel = self.wheel_on(1 - hand);
        self.open = Open::Wheel(hand);
        self.main_menu = None;
        self.why = if self.second_wheel { "menu button held past the hold time with the other hand's wheel open: a second wheel, on this hand" } else { "menu button held past the hold time with nothing up: the wheel" }; // i18n: not shown (a menu mismatch report's line)
    }
}

/// The end of the second a line of VRChat's log names (Unix seconds), as an instant of this clock: its lines say no better. `None`
/// (a line with no time of its own) is now.
pub(super) fn log_second_end(at: Option<u64>, now: Instant) -> Instant {
    at.and_then(|at| std::time::UNIX_EPOCH.checked_add(Duration::from_secs(at + 1))).map_or(now, |end| match end.duration_since(std::time::SystemTime::now()) {
        Ok(ahead) => now + ahead,
        Err(behind) => now.checked_sub(behind.duration()).unwrap_or(now),
    })
}

/// [`log_second_end`], known better when the log was read at `after` without the line: it was written since, give or take how long VRChat keeps its lines back
/// ([`LOG_KEPT_BACK`]). What is asked of it is the start of its second, a second before.
pub(super) fn log_line_end(at: Option<u64>, after: Option<Instant>, now: Instant) -> Instant {
    let second = log_second_end(at, now);
    let since = after.and_then(|t| t.checked_sub(LOG_KEPT_BACK)).map(|t| t + Duration::from_secs(1));
    since.map_or(second, |since| since.max(second).min(now + Duration::from_secs(1)))
}

/// How long after it says something VRChat's line of it is in the file, at most.
pub(super) const LOG_KEPT_BACK: Duration = Duration::from_millis(100);

/// VRChat's setting "Hold Quick Menu for Action Menu" for a SteamVR controller type (`VRC_BINDING_STEAMVR_<TOUCH|INDEX>_HOLD_QM`, Enzo's: 1 on both,
/// read 2026-11-29): off, a held menu button does not open VRChat's wheel. `None` where it has no such setting or it cannot be read: VRChat's default, on.
pub(super) fn vrchat_hold_opens_wheel(controller: &str) -> Option<bool> {
    let name = hold_qm_value(controller)?;
    vrchat_dword(name).map(|v| v != 0)
}

/// VRChat's setting "double tap the menu button for the Main Menu" in SteamVR (`VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2`, Enzo's: 1, read 2026-11-29). `None` where it
/// cannot be read: then a double tap is left to VRChat's log, a second or so late, rather than guessed.
pub(super) fn vrchat_double_tap_main_menu() -> Option<bool> {
    vrchat_dword("VRC_DOUBLE_TAP_MAIN_MENU_STEAMVR2_h2259292525").map(|v| v != 0) // i18n: not shown (a registry value name)
}

/// VRChat's setting that a flick of the stick chooses on its wheel. Off where it cannot be read.
pub(super) fn vrchat_flick_chooses() -> bool {
    vrchat_dword("VRC_ACTION_MENU_FLICK_SELECT_h2064861260").is_some_and(|v| v != 0) // i18n: not shown (a registry value name)
}

/// The registry value that holds it, by SteamVR's controller type.
pub(super) fn hold_qm_value(controller: &str) -> Option<&'static str> {
    match controller {
        "oculus_touch" => Some("VRC_BINDING_STEAMVR_TOUCH_HOLD_QM_h2199240096"), // i18n: not shown (a registry value name)
        "knuckles" => Some("VRC_BINDING_STEAMVR_INDEX_HOLD_QM_h3878045915"), // i18n: not shown (a registry value name)
        _ => None,
    }
}

/// Unity stores these percentages as eight bytes of little-endian double even
/// though the registry type is REG_DWORD. A normal four-byte read loses both.
pub(super) fn wheel_fraction(bytes: &[u8]) -> Option<f32> {
    let fraction = f64::from_le_bytes(bytes.try_into().ok()?);
    (0.0..=2.0).contains(&fraction).then_some(fraction as f32)
}

pub(super) fn action_menu_sizes() -> [Option<f32>; 2] {
    ["VRC_ACTION_MENU_L_MENU_SIZE_PERCENTAGE_h3874913549", "VRC_ACTION_MENU_R_MENU_SIZE_PERCENTAGE_h2895102035"].map(|name| wheel_fraction(&vrchat_eight(name)?)) // i18n: not shown (registry value names)
}

/// VRChat's own "On Hud" for its wheel (Action Menu, Options, Config), a switch per hand: the wheel is held before the eyes and no
/// longer on the hand. With it, what its "HUD Position" says: degrees down (VRChat's X) and degrees to the right (its Y).
pub(super) fn action_menu_huds() -> [Option<[f32; 2]>; 2] {
    // i18n: not shown (registry value names)
    const NAMES: [[&str; 3]; 2] = [
        ["VRC_ACTION_MENU_L_SHOW_ON_HUD_h4080424120", "VRC_ACTION_MENU_L_HUD_ANGLE_X_h672500291", "VRC_ACTION_MENU_L_HUD_ANGLE_Y_h672500290"],
        ["VRC_ACTION_MENU_R_SHOW_ON_HUD_h578424486", "VRC_ACTION_MENU_R_HUD_ANGLE_X_h214254173", "VRC_ACTION_MENU_R_HUD_ANGLE_Y_h214254172"],
    ];
    std::array::from_fn(|hand| {
        let [on, down, right] = NAMES[hand];
        on_hud(vrchat_dword(on), [down, right].map(vrchat_eight), HUD_UNMOVED[hand])
    })
}

/// Where VRChat holds each hand's wheel before the eyes until the person moves it, down and right in degrees.
pub(super) const HUD_UNMOVED: [[f32; 2]; 2] = [[10.0, -10.0], [10.0, 10.0]];

pub(super) fn on_hud(on: Option<u32>, at: [Option<[u8; 8]>; 2], unmoved: [f32; 2]) -> Option<[f32; 2]> {
    on.filter(|&on| on != 0)?;
    let read = |i: usize| at[i].map(f64::from_le_bytes).filter(|v| v.is_finite() && v.abs() <= 180.0).map_or(unmoved[i], |v| v as f32);
    Some([read(0), read(1)])
}

/// VRChat's settings that move and size its menus on a screen, as it keeps them: its field of view, and each hand's wheel's size. For the log.
#[cfg(windows)]
pub(in crate::overlay) fn menus_on_screen_settings() -> String {
    let fov = vrchat_eight("FIELD_OF_VIEW_h2031753091").map(f64::from_le_bytes); // i18n: not shown (a registry value name)
    format!("field of view {fov:?}, wheel sizes (left, right) {:?}", action_menu_sizes()) // i18n: not shown (the log)
}

/// One of VRChat's settings of eight bytes (see [`wheel_fraction`]).
#[cfg(windows)]
fn vrchat_eight(name: &str) -> Option<[u8; 8]> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_ANY};
    if cfg!(test) {
        // Tests never read the person's registry.
        return None;
    }
    let mut bytes = [0u8; 8];
    let mut size = bytes.len() as u32;
    // SAFETY: size describes the writable array, both strings live through the call.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\VRChat\\VRChat"), &HSTRING::from(name), RRF_RT_ANY, None, Some(bytes.as_mut_ptr().cast()), Some(&mut size)) };
    (status.is_ok() && size == 8).then_some(bytes)
}

#[cfg(not(windows))]
fn vrchat_eight(_name: &str) -> Option<[u8; 8]> {
    None
}

/// The fitted radius was measured at the middle of the slider. Keep the inner
/// rim clear even when the user asks for smaller Orbiters controls.
pub(super) fn wheel_scale(fraction: Option<f32>, size: f32) -> f32 {
    let Some(percent) = fraction else { return size };
    let clearance = 1.0 + (percent - 0.5) * 0.7;
    (size.max(1.0) * clearance).max(0.8)
}

#[cfg(windows)]
pub(in crate::overlay) fn vrchat_dword(name: &str) -> Option<u32> {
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
pub(super) fn vrchat_dword(name: &str) -> Option<u32> {
    if cfg!(test) {
        return None;
    }
    orbiters_core::proton::vrchat()?.prefix.vrchat_registry().u32(name)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn vrchat_dword(_name: &str) -> Option<u32> {
    None
}
