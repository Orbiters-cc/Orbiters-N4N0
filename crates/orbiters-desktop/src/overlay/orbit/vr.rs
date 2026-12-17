//! The panels in VR: a SteamVR overlay each, on a plane riding the hand that opened VRChat's menu (Enzo, on 2026-11-07: its wheel "follows the rotation of the hand", and its Quick Menu "is
//! attached to the hand that opened it, the same way"), pointed at with the other hand's laser ([`super::super::floating::laser`]) with the pointing hand's trigger taken from VRChat
//! ([`super::block`]).
//!
//! VRChat exposes no direct Quick Menu switch. Sample the buttons independently of drawing and verify its tab row in the eye. VRChat's own
//! bindings (`VRChat_Data/StreamingAssets/SteamVR`) put its `Menu` action on B (Index), Y and B (Touch and most others) and the application menu button (Vive, WMR), a short press being the
//! Quick Menu and a held one the wheel (timed on SteamVR's own times of the press, [`ButtonRead`], against Settings' hold time). What else is known: VRChat's log
//! names its Main Menu's pages as they show ([`MenuButtons::main_menu_said`]), its setting "Hold Quick Menu for Action Menu" ([`vrchat_hold_opens_wheel`]),
//! and SteamVR says when the headset comes off. The picture check in [`super::qm_buttons`] corrects missed opens and closes:
//! - only one menu is open at a time, and each thing known to close one closes it here too (Enzo, 2026-11-07: "walking, opening another menu"): the Quick Menu goes with the walking stick,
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

/// What changed what VRChat has up, kept in order for a while ([`KEPT_FOR_MOVES`]), so that a move its log tells late is put in its place and what
/// came after it is done again ([`MenuButtons::vrchat_moved_player`]; batch 1208 re-check: order, not windows).
#[derive(Clone, Copy, Debug)]
enum Event {
    /// A turn in which a menu button went down or up (or a held one opened a wheel), as read.
    Turn([ButtonRead; 2], Instant),
    Reset(&'static str),
    SaidOff(bool),
    SaidWrong(bool),
    MainMenuOpened,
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
const KEPT_FOR_MOVES: Duration = Duration::from_secs(30);
/// How far this clock's instants and the log's seconds may disagree (the log's stamp and the system clock against `Instant`).
const LOG_SLACK: Duration = Duration::from_millis(150);
/// From a click on VRChat's Quick Menu (its trigger let go: Unity presses a button then) to the line of the Respawn it pressed. Measured: the one
/// Respawn of Enzo's that both logs saw (2026-12-08, `output_log_2026-12-08_03-27-47.txt` and the overlay's vr-test.log) has the click and the line
/// `Setting seated play mode: False` in the same second, 03:47:44 (02:47:44 UTC): under a second. Both logs say whole seconds; the rest is a guess
/// (VRChat respawns in the frame of the click, or a few frames after).
pub const CLICK_TO_LINE: Duration = Duration::from_millis(100);

/// One frame of VRChat's at the emulated headset's 72 Hz, where it was measured: two presses that begin within it are one to VRChat.
pub const FRAME_72: Duration = Duration::from_micros(13_889);

/// Losing the tab row can suggest the Main Menu but cannot establish it.
/// Only the former decision can be reversed by fresh pictures of the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MainMenu {
    Inferred,
    Confirmed,
}

/// From the menu button of each hand to what VRChat should be showing, as VRChat has them: one Quick Menu or Main Menu, or a wheel on either hand or both.
#[derive(Clone, Debug)]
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
    main_menu: Option<MainMenu>,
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
    /// What changed what is up since `base`, in order, each at its time ([`Event`]), for [`KEPT_FOR_MOVES`].
    journal: Vec<(Instant, Event)>,
    /// What was up before the first of `journal`.
    base: Option<Box<MenuButtons>>,
    /// The latest turn's time: when what is said with no time of its own happened.
    last_turn: Option<Instant>,
    /// Clicks VRChat got with its laser on its Quick Menu's panel, as it would lie on that hand, in order ([`MenuButtons::quick_menu_activated`]).
    activations: Vec<(Instant, usize)>,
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
        self.record(self.said_at(), Event::Reset(why));
    }

    /// Nothing is open: the person said so with the parts' close, or VRChat is not where a menu can be (a world change, the dashboard, it closed), or nothing happened for a long time.
    pub fn reset(&mut self) {
        self.reset_because("reset");
    }

    fn clear(&mut self) {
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

    pub(super) fn check_after_change(&self, check: &mut super::qm_buttons::QmCheck, now: Instant) {
        // The walking axis must still dismiss immediately. Verify that
        // prediction before a following hold can be mistaken for a wheel.
        if self.main_menu == Some(MainMenu::Inferred) || matches!(self.journal.last(), Some((_, Event::Walking | Event::WheelGone(_)))) {
            check.recheck_loss(now);
        } else {
            check.taken(matches!(self.open, Open::QuickMenu(_)), now);
        }
    }

    /// The same decision path for the live eye reader and the recorded menu replay.
    pub(super) fn apply_look(&mut self, verdict: super::qm_buttons::Verdict) {
        use super::qm_buttons::Verdict;
        match (verdict, self.open) {
            (Verdict::Gone, Open::QuickMenu(_)) => self.main_menu_opened(),
            (Verdict::NeverOpened, Open::QuickMenu(_)) => self.not_opened(),
            (Verdict::IdleGone, Open::QuickMenu(_)) => {
                self.reset_because("two trusted looks found VRChat's Quick Menu gone"); // i18n: not shown (a menu mismatch report's line)
            }
            (Verdict::There, Open::Closed | Open::Wheel(_)) => {
                if let Some(hand) = self.last_hand() {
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

    pub(super) fn wheel_gone(&mut self, hand: usize) {
        self.record(self.said_at(), Event::WheelGone(hand));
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

    /// A native Quick Menu and any dialog on it are still in the game when
    /// proximity is lost. A wheel only lasts as long as its held press.
    fn headset_change(&mut self, worn: bool, check: &mut super::qm_buttons::QmCheck, now: Instant) {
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
    fn said_at(&self) -> Instant {
        self.last_turn.unwrap_or_else(Instant::now)
    }

    /// This without what is kept to be done again.
    fn bare(&self) -> MenuButtons {
        MenuButtons { journal: Vec::new(), base: None, activations: Vec::new(), ..self.clone() }
    }

    /// `event`, kept at `at` and done.
    fn record(&mut self, at: Instant, event: Event) {
        if self.base.is_none() {
            self.base = Some(Box::new(self.bare()));
        }
        self.journal.push((at, event));
        self.apply(event);
    }

    /// What was taken as open at `at`, as what is kept says now (a move told since put in its place).
    fn open_at(&self, at: Instant) -> Open {
        let Some(base) = self.base.as_deref() else { return self.open };
        let mut then = base.clone();
        for &(_, event) in self.journal.iter().take_while(|(t, _)| *t <= at) {
            then.apply(event);
        }
        then.open
    }

    /// What is up, done again from `base` through what is kept, the presses held now included.
    fn rebuild(&mut self, now: Instant) {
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
    fn forget_old(&mut self, now: Instant) {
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
    fn apply(&mut self, event: Event) {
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
            Event::NotOpened => {
                if matches!(self.open, Open::QuickMenu(_)) && !self.pressing() {
                    self.open = Open::Closed;
                    self.why = "the Quick Menu was taken as opened, and looks that see it at other openings saw nothing: VRChat had not opened it"; // i18n: not shown (a menu mismatch report's line)
                }
            }
            Event::SeenOpen(hand) => {
                if !(self.said_by_person || self.main_menu == Some(MainMenu::Confirmed) || self.pressing()) {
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
                if self.open == Open::Wheel(hand) && !self.said_by_person {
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
    fn found(&self, hand: usize) -> Found {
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
    fn turn(&mut self, read: [ButtonRead; 2], now: Instant) {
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
            let free = !matches!(self.open, Open::QuickMenu(_)) && !self.main_menu() && !self.wheel_on(hand);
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
    fn wheel(&mut self, hand: usize) {
        self.second_wheel = self.wheel_on(1 - hand);
        self.open = Open::Wheel(hand);
        self.main_menu = None;
        self.why = if self.second_wheel { "menu button held past the hold time with the other hand's wheel open: a second wheel, on this hand" } else { "menu button held past the hold time with nothing up: the wheel" }; // i18n: not shown (a menu mismatch report's line)
    }
}

/// The end of the second a line of VRChat's log names (Unix seconds), as an instant of this clock: its lines say no better. `None`
/// (a line with no time of its own) is now.
fn log_second_end(at: Option<u64>, now: Instant) -> Instant {
    at.and_then(|at| std::time::UNIX_EPOCH.checked_add(Duration::from_secs(at + 1))).map_or(now, |end| match end.duration_since(std::time::SystemTime::now()) {
        Ok(ahead) => now + ahead,
        Err(behind) => now.checked_sub(behind.duration()).unwrap_or(now),
    })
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

/// Unity stores these percentages as eight bytes of little-endian double even
/// though the registry type is REG_DWORD. A normal four-byte read loses both.
fn wheel_fraction(bytes: &[u8]) -> Option<f32> {
    let fraction = f64::from_le_bytes(bytes.try_into().ok()?);
    (0.0..=2.0).contains(&fraction).then_some(fraction as f32)
}

#[cfg(windows)]
fn action_menu_sizes() -> [Option<f32>; 2] {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_ANY};
    if cfg!(test) { return [None; 2]; }
    ["VRC_ACTION_MENU_L_MENU_SIZE_PERCENTAGE_h3874913549", "VRC_ACTION_MENU_R_MENU_SIZE_PERCENTAGE_h2895102035"].map(|name| {
        let mut bytes = [0u8; 8];
        let mut size = bytes.len() as u32;
        // SAFETY: size describes the writable array, both strings live through the call.
        let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\VRChat\\VRChat"), &HSTRING::from(name),
            RRF_RT_ANY, None, Some(bytes.as_mut_ptr().cast()), Some(&mut size)) };
        if !status.is_ok() || size != 8 { return None; }
        wheel_fraction(&bytes)
    })
}

#[cfg(not(windows))]
fn action_menu_sizes() -> [Option<f32>; 2] { [None; 2] }

/// The fitted radius was measured at the middle of the slider. Keep the inner
/// rim clear even when the user asks for smaller Orbiters controls.
fn wheel_scale(fraction: Option<f32>, size: f32) -> f32 {
    let Some(percent) = fraction else { return size };
    let clearance = 1.0 + (percent - 0.5) * 0.7;
    (size.max(1.0) * clearance).max(0.8)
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
    stick: Option<(usize, i32, bool)>,
    menu_axes: [Option<[f32; 2]>; 2],
    camera: Option<Option<bool>>,
    open: Option<(Open, &'static str)>,
}

/// A pose on a hand, as saved: three rows of a matrix.
pub type Saved = [f32; 12];

/// `at` against `now` in seconds (negative: before now), as SteamVR's pose query takes them: it answers for past moments from its history.
fn signed_s(at: Instant, now: Instant) -> f32 {
    if at >= now { at.duration_since(now).as_secs_f32() } else { -now.duration_since(at).as_secs_f32() }
}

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

/// `placed` at `size` times its own, about a point of its plane: what a sheet growing out of the tile pressed is on its way ([`super::Morph`]).
pub fn grown_about(mut placed: Placed, about: egui::Pos2, size: f32) -> Placed {
    placed.rect = egui::Rect::from_min_max(about + (placed.rect.min - about) * size, about + (placed.rect.max - about) * size);
    placed
}

/// Where a part lies in its plane this turn, and how far back toward the plane's centre its spring has it (`outward`, [`super::Panel::outward`]). A sheet a
/// press opened grows out of what was pressed instead, every part of it about that one point and none of it on the old spring. This one rectangle is what
/// is told to SteamVR and what a laser reaches, in the room and on a hand: made twice, the hand's had the sheet at its full size about its own middle
/// while its width shrank, and the page's target and the picture holding its rows scaled about different points (review of 2b8b3f69).
/// `own_plane`: the sheet lies in a plane of its own (beside the wheel, by the camera), which knows only its own middle.
pub fn lies_now(at_rest: Placed, appear: &super::Appear, outward: f32, sheet_up: bool, page: f32, own_plane: bool) -> (Placed, f32) {
    let placed = clear_of_sheet_at(at_rest, sheet_up, page);
    let sheet = matches!(at_rest.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
    match appear.morph().filter(|_| sheet) {
        Some((morph, size)) => {
            let about = if own_plane { morph.to + (placed.rect.min - at_rest.rect.min) } else { morph.from };
            (grown_about(placed, about, size), 0.0)
        }
        None => (placed, -outward),
    }
}

/// [`clear_of_sheet`] with the page at its size chosen: a larger page pushes the side tiles out as far as it grows, so they stay beside it.
pub fn clear_of_sheet_at(mut placed: Placed, sheet_up: bool, page: f32) -> Placed {
    if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare | Zone::QmQuit) {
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

impl Jelly {
    /// Where it is, kept `firm` (0 to 1) of the way to `target` this frame, its speed losing as much: at 1 it is on its place, rigid; easing
    /// in and out of it never jumps, and the spring goes on from where it was held.
    pub fn hold(&mut self, target: &Matrix34, firm: f32) -> Matrix34 {
        let firm = firm.clamp(0.0, 1.0);
        if firm > 0.0 {
            self.at = space::add(self.at, space::scale(space::sub(space::position(target), self.at), firm));
            self.speed = space::scale(self.speed, 1.0 - firm);
            for (i, axis) in self.axes.iter_mut().enumerate() {
                *axis = space::add(*axis, space::scale(space::sub(space::axis(target, i), *axis), firm));
            }
        }
        let frame = space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at);
        space::orthonormal(&frame).unwrap_or(*target)
    }
}

/// A tile's character now, from -1 to 1. It keeps changing, slowly, each tile on its own course, so that its springiness is never something to recognise (Enzo).
fn character(zone: Zone, seconds: f32) -> f32 {
    let order = Zone::WHEEL.iter().position(|z| *z == zone).or_else(|| Zone::QUICK_MENU.iter().position(|z| *z == zone)).or_else(|| Zone::CAMERA.iter().position(|z| *z == zone)).unwrap_or(0) as f32;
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
            // Quit everything in the beta chip's row, which goes up with the caption (batch 1214).
            if *zone == Zone::QmQuit {
                placed.rect = placed.rect.translate(egui::vec2(0.0, -zones::QM_CAPTION_OVER_THE_NAME));
            }
            if hand == 1 {
                let rect = placed.rect;
                // The wing as a whole, its tiles in the same order; the caption over it, and Quit everything at its outer end.
                placed.rect = if matches!(*zone, Zone::QmCaption | Zone::QmQuit) {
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
pub static CAMERA_PANEL: std::sync::Mutex<Option<(Instant, [[f32; 4]; 3], [f32; 2])>> = std::sync::Mutex::new(None);

/// The size of VRChat's camera's picture on its panel of `unit` metres per panel unit: 410 units wide (its viewfinder's border,
/// [`camera_track::PANEL_SIZE`]), 16:9 like its picture (the 220 units tall of the glyph grid squeezed the translations by 4 %).
pub(crate) fn camera_picture_size(unit: f32) -> [f32; 2] {
    let width = unit * camera_track::PANEL_SIZE[0];
    [width, width * 9.0 / 16.0]
}

/// Where the camera's tools were laid this frame, for its translations ([`CAMERA_PANEL`]): from either placement (the reckoning, the
/// default, or the eye pictures').
fn publish_camera_panel(frame: &Matrix34, unit: f32) {
    *orbiters_core::locks::Locked::locked(&CAMERA_PANEL) = Some((Instant::now(), frame.m, camera_picture_size(unit)));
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
        if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare | Zone::QmQuit) {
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
pub fn camera_column_out(places: &mut [Placed], clearance: f32, right: bool, on_hand: bool) {
    // On the right, VRChat's arrow beyond its row of buttons reaches past its picture (Request 18): the column stands clear of it too.
    let arrow = if right { (zones::VRCHAT_CAMERA_ROW[1] - zones::CAMERA_HALF[0] - zones::CAMERA_GAP + 8.0).max(0.0) } else { 0.0 };
    let out = ((clearance + 10.0 - zones::CAMERA_GAP).max(0.0) + arrow) * if right { 1.0 } else { -1.0 };
    // The cluster over the camera (batch 1206) stands up by the same, and its count with it; above a hand it is not on the camera at all.
    let up = (clearance + 10.0 - zones::CAMERA_CLUSTER_GAP).max(0.0);
    for placed in places.iter_mut() {
        if on_hand && on_the_hand(placed.zone) {
            continue;
        }
        if placed.zone.in_camera_cluster() || (placed.zone == Zone::CameraCount && !on_hand) {
            placed.rect = placed.rect.translate(egui::vec2(0.0, -up));
        } else if matches!(placed.zone, Zone::CameraRecord | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare) {
            placed.rect = placed.rect.translate(egui::vec2(out, 0.0));
        }
    }
}

/// The camera's parts in a headset (batch 1206), in the panel's units: the cluster over the camera, unmirrored (it is the same on either side),
/// what is under VRChat's row of buttons on the side with room (`right`: mirrored); or the cluster above a hand, with its own row and words, the
/// count then over the camera's top edge.
pub fn camera_places(right: bool, on: orbiters_core::settings::CameraToolsOn) -> Vec<Placed> {
    let hand = on.hand();
    let mut out: Vec<Placed> = Zone::CAMERA
        .iter()
        .filter(|z| hand.is_none() || !(on_the_hand(**z) || **z == Zone::CameraCount))
        .map(|z| {
            let placed = zones::in_units(*z);
            if right && !z.in_camera_cluster() { placed.mirrored() } else { placed }
        })
        .collect();
    if let Some(hand) = hand {
        out.extend(zones::camera_cluster_on_hand(hand));
        out.push(zones::camera_count_alone());
    }
    out
}

/// What floats above a hand with the cluster: its parts and what they say.
fn on_the_hand(zone: Zone) -> bool {
    zone.in_camera_cluster() || zone == Zone::CameraCaption
}

/// How high over the controller the cluster's foot floats when it rides a hand (batch 1206): clear of the hand and of what it holds.
pub const CAMERA_OVER_HAND_M: f32 = 0.07;

/// The cluster's plane above a hand: its foot [`CAMERA_OVER_HAND_M`] over the controller, facing the eyes, upright; in the camera's units, so
/// that the buttons are as large as over the camera.
pub fn camera_hand_plane(grip: &Matrix34, head: &Matrix34, unit: f32) -> Option<Plane> {
    let foot = space::add(space::position(grip), [0.0, CAMERA_OVER_HAND_M, 0.0]);
    let frame = space::facing(foot, space::position(head), [0.0, 1.0, 0.0])?;
    Some(Plane { frame: space::offset(&frame, [0.0, zones::CAMERA_CLUSTER_FOOT * unit, 0.0]), unit })
}

/// Where one of the camera's parts lies: on VRChat's camera's plane, facing the eyes; the page a code opened stood up on its top edge; above a
/// hand on that hand's plane.
pub fn camera_part_quad(placed: &Placed, camera: &Plane, hand: Option<&Plane>, head: &Matrix34, eyes: Option<[V3; 2]>) -> Quad {
    camera_part_quad_rolled(placed, camera, 0.0, hand, head, eyes)
}

/// Whether a part over the camera turns with [`CameraRoll`]'s quarter turns (batch 1218, the owner: the tools "always look upright"). What
/// lies on the picture (its corners, the markers) is the camera's own geometry and never turns; the page a code opened stands up on its own.
fn turns_upright(zone: Zone) -> bool {
    zone.in_camera_cluster() || matches!(zone, Zone::CameraCount | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare | Zone::CameraClose)
}

/// The camera's plane turned by `roll` about its normal, and `placed` moved out of the picture as it lies in that turned plane: held in
/// portrait, the picture reaches [`zones::CAMERA_HALF`]'s width up and down, so what lies over or under it moves out by the difference.
pub fn camera_rolled(placed: &Placed, camera: &Plane, roll: f32) -> (Plane, Placed) {
    if roll == 0.0 || !turns_upright(placed.zone) {
        return (*camera, *placed);
    }
    let (s, c) = roll.sin_cos();
    let turn = Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
    let [w, h] = zones::CAMERA_HALF;
    let reach = w * s.abs() + h * c.abs() - h;
    let way = if placed.rect.center().y < 0.0 { -1.0 } else { 1.0 };
    let moved = Placed { rect: placed.rect.translate(egui::vec2(0.0, way * reach)), ..*placed };
    (Plane { frame: space::compose(&camera.frame, &turn), unit: camera.unit }, moved)
}

/// [`camera_part_quad`] with the parts over the camera turned upright by `roll` ([`camera_rolled`]).
pub fn camera_part_quad_rolled(placed: &Placed, camera: &Plane, roll: f32, hand: Option<&Plane>, head: &Matrix34, eyes: Option<[V3; 2]>) -> Quad {
    if matches!(placed.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList) {
        return camera_top_plane(camera).camera_quad_facing(&on_camera_top(*placed), head);
    }
    let _ = eyes;
    match hand.filter(|_| on_the_hand(placed.zone)) {
        // Rigid on the hand's plane, as laid for that hand (batch 1213): never moved one by one out of the picture's view.
        Some(hand) => hand.camera_quad(placed),
        None => {
            let (camera, placed) = camera_rolled(placed, camera, roll);
            if placed.zone == Zone::CameraCaption { level_caption(&placed, &camera, head) } else { camera.camera_quad_facing(&placed, head) }
        }
    }
}

/// How much larger the words under VRChat's camera are drawn than the camera's own units make them (batch 1207: at the camera's size they
/// read small from arm's length).
const CAPTION_SCALE: f32 = 1.25;
/// Where the words under the camera may begin, in the panel's units (y down). Batch 1207 film 1207h (`caption-before-1207h.jpg`): VRChat's
/// lowest row (Take Photo, Timed…) ends about 190 under the picture's middle, and a guessed fit put our words about 60 higher than meant,
/// across its toggles. From 270 they clear both, and the Line up button (to 200).
const CAPTION_CLEAR_Y: f32 = 270.0;
/// How far the words may go from their line to stay clear as seen (in the panel's units, about 21 cm at its usual size), and how far a corner's
/// projection onto the camera's plane may stretch (as a multiple of the eyes' way to the corner) before the view counts as along the plane.
/// Past them the words keep the nearest place within reach: a projection nearly along the plane moved them tens of metres (Astra,
/// camera-layout-8 verify B).
const CAPTION_MOST_OFF: f32 = 300.0;
const CAPTION_MOST_STRETCH: f32 = 8.0;
/// Up to this stretch a corner's projection moves the words fully; from it to [`CAPTION_MOST_STRETCH`] the move fades to none, so the words
/// never snap back as the eyes come near the camera's plane (Astra, camera-layout-9 verify 3).
const CAPTION_FULL_STRETCH: f32 = 2.0;

/// The words of VRChat's camera in a headset (batch 1207): level for the reader (facing the eyes, upright as the head is) whatever the
/// camera's roll, a little larger than the camera's units, centred. Under the picture, seen from the eyes none of their corners comes above
/// [`CAPTION_CLEAR_Y`] (or the line `placed` begins at, if lower: under the share row) on the camera's plane: a rolled camera puts them
/// farther down, never on its buttons or its picture. Placed over the picture (lining up, [`zones::caption_over_cluster`]), none comes under
/// the line `placed` ends at: they rise off the cluster instead.
fn level_caption(placed: &Placed, camera: &Plane, head: &Matrix34) -> Quad {
    let (w, h) = (placed.rect.width(), placed.rect.height());
    // Which way away from the tools is: down (1) from the line under them, or up (-1) from the line over them.
    let (line, away) = if placed.rect.max.y < 0.0 { (placed.rect.max.y, -1.0) } else { (CAPTION_CLEAR_Y.max(placed.rect.min.y), 1.0) };
    let eye = space::position(head);
    let up = space::axis(head, 1);
    let pose = |off: f32| {
        let top = if away > 0.0 { line + off } else { line - off - h };
        let at = Placed { rect: egui::Rect::from_min_size(egui::pos2(-w / 2.0, top), egui::vec2(w, h)), ..*placed };
        let on_plane = camera.camera_quad(&at);
        let mut quad = Quad { transform: on_plane.transform, width: on_plane.width * CAPTION_SCALE, height: on_plane.height * CAPTION_SCALE };
        // Its edge by the tools stays where the camera's units put it: the larger words grow away from them.
        let centre = space::sub(space::position(&on_plane.transform), space::scale(space::axis(&on_plane.transform, 1), away * (quad.height - on_plane.height) / 2.0));
        if let Some(level) = space::facing(centre, eye, up) {
            quad.transform = level;
        }
        quad
    };
    // How far over the line toward the tools the nearest corner is seen on the camera's plane, in its units. Either face of the plane:
    // VRChat's camera reads from both sides, and its frame's +Z can face away from the eyes (sandbox 1207h).
    let local = space::inverse(&camera.frame);
    let eye_on = space::apply(&local, eye);
    let over = |quad: &Quad| {
        let mut nearest = f32::INFINITY;
        let mut trust = 1.0_f32;
        for (sx, sy) in [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            let corner = space::add(space::add(space::position(&quad.transform), space::scale(space::axis(&quad.transform, 0), sx * quad.width / 2.0)), space::scale(space::axis(&quad.transform, 1), sy * quad.height / 2.0));
            let way = space::sub(space::apply(&local, corner), eye_on);
            let t = -eye_on[2] / way[2];
            // Seen nearly along the camera's plane, a corner's projection runs away (Astra, camera-layout-8 verify B: an eye 2 cm off the plane
            // stretched one 200 times, 40 m): no correction from such a view, and less of it the nearer to that (no snap, verify 3).
            if way[2].abs() < 1e-6 || !(t > 0.0 && t < CAPTION_MOST_STRETCH) {
                return 0.0;
            }
            trust = trust.min(((CAPTION_MOST_STRETCH - t) / (CAPTION_MOST_STRETCH - CAPTION_FULL_STRETCH)).clamp(0.0, 1.0));
            let seen_y = -(eye_on[1] + way[1] * t) / camera.unit;
            nearest = nearest.min(away * seen_y);
        }
        (away * line - nearest).max(0.0) * trust
    };
    let mut off = 0.0;
    let mut quad = pose(off);
    for _ in 0..3 {
        let more = over(&quad);
        if more <= 0.5 {
            break;
        }
        off = (off + more).min(CAPTION_MOST_OFF);
        quad = pose(off);
        if off >= CAPTION_MOST_OFF {
            break;
        }
    }
    quad
}

mod camera_pick;
use camera_pick::camera_aim;
mod chip_squeeze;
mod flight_path;
pub(crate) mod hand_controls;
mod hand_eyes;
mod hand_screen;
mod hand_anchor;
mod hand_watch;
use flight_path::PicturePath;

/// How each of the camera's parts follows where it goes (batch 1206, Enzo: "the buttons all have independent spring effects like the quick menu
/// tiles by default, so it feels less attached to the vrchat camera UI"): the cluster's buttons on the Quick Menu's tiles' own spring ([`Jelly`]),
/// each with its own character, looser the farther from the cluster's foot; what marks VRChat's picture (its corners, the page on its edge, the
/// count, the words under its buttons) stays rigid on it. A laser finds each where it is seen ([`seen_at`]), so it presses what it sees.
///
/// While the tools fly to where they now float ([`Flight`]), a button goes there on its flight, and its spring takes it on from there.
#[allow(clippy::too_many_arguments)]
fn camera_placing(zone: Zone, placed: &Placed, quad: &Quad, springy: bool, unit: f32, jelly: &mut HashMap<Zone, Jelly>, flights: &mut HashMap<Zone, Flight>, seconds: f32, dt: f32, aim: Aimed, over_panel: bool, picture: Option<(&Plane, [V3; 2])>) -> Placing {
    if let Some(flight) = flights.get(&zone) {
        // A flight from or to a place in the picture's view (the hand's layout held in front of it: batch 1213 lays it as the hand puts it)
        // goes straight: kept clear on the way, the button would jump off its start or into its place at the end.
        let path = picture
            .map(|(p, eyes)| PicturePath::new(p, eyes, quad))
            .filter(|path| path.beyond(&flight.from) && (over_panel || path.beyond(&quad.transform)));
        match flight.pose_around(&quad.transform, seconds, path.as_ref().map(|p| (p, placed))) {
            Some(pose) => return Placing::At(path.as_ref().map_or(pose, |p| p.clear_pose(pose))),
            None => {
                flights.remove(&zone);
            }
        }
    }
    if !(springy && zone.in_camera_cluster()) {
        return Placing::Room;
    }
    // The round button pointed at comes up to meet the laser (its side facing the eyes is +Z).
    let target = if aim.lifted == Some(zone) { space::offset(&quad.transform, [0.0, 0.0, LIFT_M]) } else { quad.transform };
    if !over_panel {
        // Above a hand: rigid with it, every button on no spring of its own (batch 1213: the layout never deforms as the hand moves).
        jelly.remove(&zone);
        return if aim.lifted == Some(zone) { Placing::At(target) } else { Placing::Room };
    }
    let c = placed.rect.center();
    let soft = (c.x.hypot(c.y - zones::CAMERA_CLUSTER_FOOT) * unit / 0.25).min(1.0);
    let state = jelly.entry(zone).or_insert_with(|| Jelly::at(&target));
    // Turned round to face the eyes from the other side of the camera: there at once, never through edge-on.
    if space::dot(state.axes[2], space::axis(&target, 2)) < 0.0 {
        *state = Jelly::at(&target);
    }
    state.step(&target, soft, character(zone, seconds), dt);
    let held = state.hold(&target, aim.firm);
    let pose = if over_panel { above_the_panel(&held, &quad.transform, placed, unit) } else { held };
    // Over the camera, kept out of its picture as seen; above a hand, where the hand puts them (batch 1213: no button of the hand's layout
    // moves on its own).
    if let Some((panel, eyes)) = picture.filter(|_| over_panel) {
        let path = PicturePath::new(panel, eyes, quad);
        return Placing::At(path.clear_pose(pose));
    }
    Placing::At(pose)
}

/// `held` (a part of the cluster over VRChat's panel, on its spring) never lower than its place by more than what lies between it and the
/// panel's top edge (batch 1207: the cluster never covers the panel or its row of buttons as believed; the second row is
/// [`zones::CAMERA_CLUSTER_GAP`] over it). Up is the part's own +Y, as the panel's.
fn above_the_panel(held: &Matrix34, place: &Matrix34, placed: &Placed, unit: f32) -> Matrix34 {
    let clear = ((-zones::CAMERA_HALF[1] - placed.rect.bottom()) * unit).max(0.0);
    let up = space::axis(place, 1);
    let down = -space::dot(space::sub(space::position(held), space::position(place)), up);
    if down <= clear {
        return *held;
    }
    let mut out = *held;
    let lift = space::scale(up, down - clear);
    for (i, v) in lift.iter().enumerate() {
        out.m[i][3] += v;
    }
    out
}

/// While a laser is on the cluster (batch 1207): how firmly its buttons keep to their places, from 0 (on their springs) to 1 (rigid on the camera,
/// as VRChat's own buttons are), and which round button is pointed at. A button that swims under the laser is a bad button: aimed at, the
/// springs let go of their trail within [`FIRM_IN_S`]; [`FIRM_OUT_S`] after the laser left they are springs again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aimed {
    pub firm: f32,
    pub lifted: Option<Zone>,
}

pub const FIRM_IN_S: f32 = 0.12;
pub const FIRM_OUT_S: f32 = 0.4;
/// How far the pointed round button comes toward the eyes.
pub const LIFT_M: f32 = 0.008;

impl Aimed {
    /// `dt` on: firmer while `aimed`, looser after.
    pub fn step(&mut self, aimed: bool, lifted: Option<Zone>, dt: f32) {
        self.firm = if aimed { (self.firm + dt / FIRM_IN_S).min(1.0) } else { (self.firm - dt / FIRM_OUT_S).max(0.0) };
        self.lifted = lifted;
    }
}

/// A button of the camera's tools on its way from where it was to where the tools now float (batch 1206 round 2, Enzo: "when switching from
/// right / left hand to center (above the camera), I would like all the buttons to actually move from their old placement to the new one
/// individually, rather than disappearing and re-appearing on the new place"). Each leaves a little after the one before it and arrives on a
/// slight overshoot, the whole cluster within [`FLIGHTS_WITHIN_S`]; its target is where it goes *now* (the hand or the camera keeps moving).
/// In flight it takes no press; on arrival its spring takes it on from there, with no jump.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    from: Matrix34,
    start: f32,
}

/// One button's flight, and the maximum gap between two buttons leaving.
pub const FLIGHT_S: f32 = 0.26;
pub const FLIGHT_STAGGER_S: f32 = 0.012;
/// The cluster's flights all end within this.
pub const FLIGHTS_WITHIN_S: f32 = 0.4;

/// How often `camera tools: parts` is written while VRChat's camera is open (and at each landing). About 1.8 KB a line: once a second
/// it was 82 % of `vr-test.log`, which then rotated every ~9 minutes and took the session's start with it (sandbox 2026-12-06).
pub const PARTS_LINE_EVERY: Duration = Duration::from_secs(60);
/// Once a second in a build the VR sandbox started (`steamvr_start::sandbox_test_app`): its press script learns where each part is from it.
pub const PARTS_LINE_EVERY_SANDBOX: Duration = Duration::from_secs(1);

/// Where a build the VR sandbox started sends each frame's `parts` (batch 1207): the sandbox's press script listens on it. Nothing is sent by any
/// other build; a datagram nobody listens for is dropped.
pub const PARTS_FEED_PORT: u16 = 47631;

/// At 72 Hz this covers one missed frame. Only reuse a tip with the same tracked
/// controller, within 3 mm and half a degree of its observed pose. Apply even
/// that small motion to the tip before hit-testing the current part poses.
pub const LASER_HOLD: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, Default)]
struct LaserHold {
    last: [Option<(Matrix34, Option<(u32, Matrix34)>, Instant)>; 2],
}

impl LaserHold {
    fn step(&mut self, read: Option<[Option<Matrix34>; 2]>, hands: [Option<(u32, Matrix34)>; 2], now: Instant) -> [Option<(Matrix34, Duration)>; 2] {
        std::array::from_fn(|hand| {
            if let Some(tip) = read.and_then(|r| r[hand]) {
                self.last[hand] = Some((tip, hands[hand], now));
                return Some((tip, Duration::ZERO));
            }
            let (tip, previous, at) = self.last[hand].take()?;
            let age = now.saturating_duration_since(at);
            let (id, then) = previous?;
            let (current_id, current) = hands[hand]?;
            let delta = space::compose(&space::inverse(&then), &current);
            let trace = delta.m[0][0] + delta.m[1][1] + delta.m[2][2];
            if !(id == current_id && age <= LASER_HOLD && space::length(space::position(&delta)) <= 0.003
                && trace >= 1. + 2. * 0.5f32.to_radians().cos()) { return None; }
            self.last[hand] = Some((tip, previous, at));
            Some((space::compose(&current, &space::compose(&space::inverse(&then), &tip)), age))
        })
    }
}

fn parts_feed() -> Option<&'static std::net::UdpSocket> {
    static FEED: std::sync::OnceLock<Option<std::net::UdpSocket>> = std::sync::OnceLock::new();
    FEED.get_or_init(|| {
        crate::steamvr_start::sandbox_test_app().then(|| std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).ok()).flatten().inspect(|s| {
            let _ = s.set_nonblocking(true);
        })
    })
    .as_ref()
}

/// Where a build the VR sandbox started listens for presses (batch 1213): the sandbox's emulated laser cannot press our own parts
/// (b1212 ui-verify, about 30 aims), so a test names one instead. A datagram is an item's action as `{:?}` writes it (`Hide`,
/// `VideoDrop(0)`); a name not shown writes every shown part to `vr-test.log`. No other build binds it.
pub const SANDBOX_PRESS_PORT: u16 = 47632;

fn sandbox_press_asked() -> Option<String> {
    static INLET: std::sync::OnceLock<Option<std::net::UdpSocket>> = std::sync::OnceLock::new();
    let socket = INLET
        .get_or_init(|| {
            crate::steamvr_start::sandbox_test_app()
                .then(|| std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, SANDBOX_PRESS_PORT)).ok())
                .flatten()
                .inspect(|s| {
                    let _ = s.set_nonblocking(true);
                })
        })
        .as_ref()?;
    let mut buf = [0u8; 256];
    let (n, _) = socket.recv_from(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).trim().to_owned())
}

/// The VR sandbox's `notice <part>` (batch 1215): what a press on that part of the world notice up now asks, sent as the band sends it.
fn sandbox_notice(part: &str, snap: &Snapshot, backend: &crate::backend::Ctl) {
    use crate::world_notice::Part;
    let part = match part {
        "take" => Part::Take,
        "off" => Part::Off,
        "close" => Part::Close,
        _ => return super::super::vr_log::line(&format!("sandbox press: notice {part} not understood (take, off, close)")), // i18n: not shown (a log's line)
    };
    let now = crate::controller::explorer::now_ms();
    let command = snap.explorer.notice.as_ref().filter(|n| n.up(now)).and_then(|n| crate::world_notice::command(n, Some(part)));
    super::super::vr_log::line(&format!("sandbox press: notice {part:?} {command:?}")); // i18n: not shown (a log's line)
    if let Some(command) = command {
        backend.explorer(command);
    }
}

fn parts_line_every() -> Duration {
    static SANDBOX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SANDBOX.get_or_init(crate::steamvr_start::sandbox_test_app) { PARTS_LINE_EVERY_SANDBOX } else { PARTS_LINE_EVERY }
}

/// Where a flight goes when its straight way would cross VRChat's picture (batch 1207, Astra's review of 9671e28c). Returning from a hand
/// held low and to the side, a straight flight passed 5.6 cm in front of the picture, inside its outline, 100 ms after leaving.
/// - The way is a corner path. Beside the picture the part goes up or down; above it, at the higher end's height, it goes across.
/// - A low end under the picture first steps sideways out of its column.
/// - The test uses the part's footprint (`placed`, in the picture's units), the picture's outline, and [`zones::CAMERA_CLUSTER_GAP`] over
///   its top edge, all in the picture's own frame, which moves with the camera.
///
/// Returns the corners between `from` and `to`, or `None` when the straight way is clear or no end is above the picture.
fn around_the_picture(from: V3, to: V3, picture: &Plane, placed: &Placed) -> Option<Vec<V3>> {
    let unit = picture.unit.max(1e-6);
    let (centre, right, up) = (space::position(&picture.frame), space::axis(&picture.frame, 0), space::axis(&picture.frame, 1));
    // In the picture's units, y up.
    let at = |p: V3| {
        let rel = space::sub(p, centre);
        (space::dot(rel, right) / unit, space::dot(rel, up) / unit)
    };
    let (hw, hh) = (placed.rect.width() / 2.0, placed.rect.height() / 2.0);
    let [half_x, half_y] = zones::CAMERA_HALF;
    let side = half_x + hw;
    let over = |p: V3| {
        let (x, y) = at(p);
        x.abs() < side && y - hh < half_y + zones::CAMERA_CLUSTER_GAP && y + hh > -half_y
    };
    if !(0..=16).any(|k| over(space::add(from, space::scale(space::sub(to, from), k as f32 / 16.0)))) {
        return None;
    }
    let (from_high, (high, low)) = if at(from).1 >= at(to).1 { (true, (from, to)) } else { (false, (to, from)) };
    if at(high).1 < half_y + zones::CAMERA_CLUSTER_GAP + hh - 1e-3 {
        return None;
    }
    let rise = (at(high).1 - at(low).1) * unit;
    let (x_low, _) = at(low);
    let mut corners = Vec::new();
    let mut base = low;
    if x_low.abs() < side {
        let out = (if x_low < 0.0 { -1.0 } else { 1.0 }) * (side + 1.0) - x_low;
        base = space::add(low, space::scale(right, out * unit));
        corners.push(base);
    }
    corners.push(space::add(base, space::scale(up, rise)));
    if from_high {
        corners.reverse();
    }
    Some(corners)
}

/// The point `e` of the way along `points` (by length), past its end on its last leg's line when `e` is over 1.
fn along(points: &[V3], e: f32) -> V3 {
    let legs: Vec<f32> = points.windows(2).map(|w| space::length(space::sub(w[1], w[0]))).collect();
    let mut left = e * legs.iter().sum::<f32>();
    for (k, leg) in legs.iter().enumerate() {
        if left <= *leg || k == legs.len() - 1 {
            let dir = space::sub(points[k + 1], points[k]);
            return space::add(points[k], space::scale(dir, if *leg > 0.0 { left / leg } else { 1.0 }));
        }
        left -= leg;
    }
    points[0]
}

// Round a change of heading over the outer side of a corner. Endpoint
// tangents follow the two straight legs, so a moving button never turns on
// the spot. Sampling by travelled distance preserves the flight clock.
fn rounded_route(points: &[V3]) -> Vec<V3> {
    let mut out = vec![points[0]];
    for leg in points.windows(3) {
        let [before, corner, after] = [leg[0], leg[1], leg[2]];
        let incoming = space::sub(corner, before);
        let outgoing = space::sub(after, corner);
        let trim = (0.18 * space::length(incoming).min(space::length(outgoing))).min(0.035);
        let (Some(a), Some(b)) = (space::unit(incoming), space::unit(outgoing)) else { continue };
        let start = space::sub(corner, space::scale(a, trim));
        let p = space::add(corner, space::scale(a, trim * 0.5));
        let q = space::sub(corner, space::scale(b, trim * 0.5));
        let end = space::add(corner, space::scale(b, trim));
        for step in 0..=8 {
            let t = step as f32 / 8.;
            let u = 1. - t;
            let at = space::add(space::scale(start, u*u*u), space::scale(end, t*t*t));
            out.push(space::add(at, space::add(space::scale(p, 3.*u*u*t), space::scale(q, 3.*u*t*t))));
        }
    }
    out.push(*points.last().unwrap());
    out
}

fn flight_corners(flight: &Flight, target: &Matrix34, path: &PicturePath, placed: &Placed) -> Vec<V3> {
    let a = space::position(&flight.from);
    let b = space::position(target);
    path.route(&flight.from, target).unwrap_or_else(|| around_the_picture(a, b, path.picture, placed).unwrap_or_default())
}

impl Flight {
    /// Where it is at `seconds` on its way to `target`, or `None` once there.
    pub fn pose(&self, target: &Matrix34, seconds: f32) -> Option<Matrix34> {
        self.pose_around(target, seconds, None)
    }

    /// [`Flight::pose`], going round VRChat's picture when there is one ([`around_the_picture`]).
    fn pose_around(&self, target: &Matrix34, seconds: f32, picture: Option<(&PicturePath, &Placed)>) -> Option<Matrix34> {
        let t = (seconds - self.start) / FLIGHT_S;
        if t >= 1.0 {
            return None;
        }
        let t = t.max(0.0);
        // Eased in and out (never a jump: at most 1.8 times its mean speed), a slight overshoot near the end (under 1 % of the way), settled
        // with no speed left when it lands: the springs' character, on a fixed clock.
        let e = 6.0 * t * t - 8.0 * t * t * t + 3.0 * t * t * t * t + 1.5 * t * t * t * (1.0 - t) * (1.0 - t);
        let turn = 3.0 * t * t - 2.0 * t * t * t;
        let (a, b) = (space::position(&self.from), space::position(target));
        let corners = picture.map(|(path, placed)| flight_corners(self, target, path, placed)).unwrap_or_default();
        // The last waypoint certifies clearance up to the destination. Extending
        // its tangent past the target can take the part back over the picture.
        let points = [vec![a], corners, vec![b]].concat();
        let at = along(&rounded_route(&points), if picture.is_some() { e.min(1.0) } else { e });
        let axes: [V3; 3] = std::array::from_fn(|i| space::add(space::axis(&self.from, i), space::scale(space::sub(space::axis(target, i), space::axis(&self.from, i)), turn)));
        Some(space::orthonormal(&space::from_axes(axes[0], axes[1], axes[2], at)).unwrap_or_else(||
            space::from_axes(space::axis(target, 0), space::axis(target, 1), space::axis(target, 2), at)))
    }
}

/// The flights a change of where the tools float starts at `seconds`: each part that floats with the cluster from where it was seen last turn
/// (`seen`), one after the other in the cluster's order; a button that was not up (the hand's own, back over the camera) leaves from
/// Reposition's place, where Center was pressed.
pub fn flights_for(seen: &HashMap<Zone, Matrix34>, seconds: f32) -> HashMap<Zone, Flight> {
    let from_center = seen.get(&Zone::CameraReposition).copied();
    // The kit's two buttons (batch 1209) show only where the length cannot (no capture kit): they leave in its turn, and the cluster's
    // flights keep their time.
    let slot = |zone: Zone| if matches!(zone, Zone::CameraKitDemo | Zone::CameraKitAdd) { Zone::CameraLength } else { zone };
    let order: Vec<Zone> = Zone::CAMERA.iter().copied().filter(|z| on_the_hand(*z) && slot(*z) == *z).collect();
    // Keep every button's full flight, including Close. Fit the staggered
    // departures in the time left before the last button must take off.
    let gaps = order.len().saturating_sub(1).max(1);
    let stagger = FLIGHT_STAGGER_S.min((FLIGHTS_WITHIN_S - FLIGHT_S) / gaps as f32);
    Zone::CAMERA
        .iter()
        .filter(|z| on_the_hand(**z))
        .filter_map(|zone| {
            let k = order.iter().position(|z| *z == slot(*zone))?;
            let from = seen.get(zone).copied().or(from_center.filter(|_| zone.in_camera_cluster()))?;
            Some((*zone, Flight { from, start: seconds + k as f32 * stagger }))
        })
        .collect()
}

/// Whether a part of the camera's, as laid, lies over VRChat's Quick Menu or our parts beside it (`menu`: its plane, the side tiles' wings
/// included): within 10 cm of its plane and over its area.
pub fn over_the_quick_menu(quad: &Quad, menu: &Plane) -> bool {
    let back = space::inverse(&menu.frame);
    let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(u, v)| space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0])));
    let near = corners.iter().map(|c| c[2].abs()).fold(f32::MAX, f32::min) < 0.10;
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for c in &corners {
        let at = [c[0] / menu.unit, -c[1] / menu.unit];
        for i in 0..2 {
            lo[i] = lo[i].min(at[i]);
            hi[i] = hi[i].max(at[i]);
        }
    }
    let [x0, y0, x1, y1] = quick_menu_area();
    near && hi[0] > x0 && lo[0] < x1 && hi[1] > y0 && lo[1] < y1
}

/// VRChat's Quick Menu's panel in its plane's units (y down: left, top, right, foot), as Orbiters lays its parts round it: where a click is taken
/// as one on it ([`laser_on_quick_menu`]). Its buttons are not told apart (batch 1208 re-check asked for the Respawn button's own rectangle): the
/// plane was matched to VRChat's menu by eye, which leaves its depth free, and in the sandbox VRChat's laser pressed a button or two away from
/// where this plane put it (aimed at Avatars it pressed Shop: `qm_buttons`); Respawn's own spot is not in these numbers at all.
pub const QM_PANEL: [f32; 4] = [-352.0, -262.0, 352.0, 262.0];
/// Around [`QM_PANEL`] a click still counts as on it: about two of its buttons (the miss measured in the sandbox).
pub const QM_PANEL_MARGIN: f32 = 120.0;
/// A click farther than this along the laser is not on the Quick Menu (held at arm's length).
const QM_LASER_REACH_M: f32 = 2.0;

/// Whether `laser` (VRChat's, [`space::vrchat_touch_laser`]: its origin and its −Z) meets the Quick Menu's panel on `menu`, margin included.
pub fn laser_on_quick_menu(menu: &Plane, laser: &Matrix34) -> bool {
    let (origin, direction) = space::ray(laser);
    let back = space::inverse(&menu.frame);
    let (o, d) = (space::apply(&back, origin), space::rotate(&back, direction));
    if d[2].abs() < 1e-4 {
        return false;
    }
    let t = -o[2] / d[2];
    if !(0.0..=QM_LASER_REACH_M).contains(&t) {
        return false;
    }
    let hit = space::add(o, space::scale(d, t));
    let at = [hit[0] / menu.unit, -hit[1] / menu.unit];
    let [x0, y0, x1, y1] = QM_PANEL;
    (x0 - QM_PANEL_MARGIN..=x1 + QM_PANEL_MARGIN).contains(&at[0]) && (y0 - QM_PANEL_MARGIN..=y1 + QM_PANEL_MARGIN).contains(&at[1])
}

/// Whether the click VRChat just got from the hand that is not `hand` had its laser on its Quick Menu's panel, as that menu lies on `hand` now.
fn click_on_quick_menu(cx: &Cx<'_, '_>, hand: usize, tune: &Tune) -> bool {
    let mut poses = [Pose::default(); MAX_DEVICES];
    cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
    let pose = |h: usize| {
        let role = if h == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid).map(|d| poses[d as usize].device_to_absolute)
    };
    let (Some(grip), Some(pointer)) = (pose(hand), pose(1 - hand)) else { return false };
    let plane = quick_menu_plane(&grip, hand, tune, cx.snap.settings.orbit.vr_size);
    laser_on_quick_menu(&plane, &space::vrchat_touch_laser(&pointer))
}

/// The Quick Menu and every part of ours round it, either hand's wing or the strip, in its units (y down): left, top, right, foot.
fn quick_menu_area() -> [f32; 4] {
    static AREA: std::sync::OnceLock<[f32; 4]> = std::sync::OnceLock::new();
    *AREA.get_or_init(|| {
        let [x0, y0, x1, y1] = QM_PANEL;
        let menu = egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        let all = quick_menu_places(0)
            .into_iter()
            .chain(quick_menu_places(1))
            .chain(strip_places())
            .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner))
            .fold(menu, |area, p| area.union(p.rect));
        [all.min.x, all.min.y, all.max.x, all.max.y]
    })
}

/// The camera's parts with a SteamVR slot that are not up: they give it back.
fn camera_parts_to_give_back(handles: &HashMap<Zone, vr::OverlayHandle>, up: &[Zone]) -> Vec<Zone> {
    handles.keys().filter(|z| Zone::CAMERA.contains(z) && !up.contains(z)).copied().collect()
}

/// [`camera_parts_to_give_back`], and the wheel's parts not up as well when no hand's ring may show (Settings' Left/Right hand ring, batch 1210).
fn parts_to_give_back(handles: &HashMap<Zone, vr::OverlayHandle>, up: &[Zone], rings_off: bool) -> Vec<Zone> {
    let mut back = camera_parts_to_give_back(handles, up);
    if rings_off {
        back.extend(handles.keys().filter(|z| z.menu() == Around::Wheel && !up.contains(z)).copied());
    }
    back
}

/// Which of our menus shows this turn, from what VRChat is taken to show (`open`). Settings' Left/Right hand ring (batch 1210) only
/// hide our ring on that hand: VRChat's Action Menu, and how its menu button is read and followed ([`MenuButtons`]), stay exactly as they were,
/// so the other hand's ring and the Quick Menu's parts are decided as before.
pub(crate) fn menu_to_show(open: Open, standalone: bool, settings: &orbiters_core::settings::OrbitSettings, camera_available: bool) -> Option<Around> {
    match open {
        _ if standalone => Some(Around::QuickMenu),
        Open::QuickMenu(_) if settings.around_quick_menu() => Some(Around::QuickMenu),
        Open::Wheel(hand) if settings.wheel_on_hand(hand) => Some(Around::Wheel),
        Open::Closed if camera_available => Some(Around::Camera),
        _ => None,
    }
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

fn laser_on(quads: &[(Quad, Placed)], origin: V3, direction: V3, include: impl Fn(usize, Zone, [f32; 2]) -> bool) -> Option<(usize, [f32; 2], space::Hit)> {
    let mut best: Option<(usize, [f32; 2], space::Hit)> = None;
    for (i, (quad, placed)) in quads.iter().enumerate() {
        if quad.width <= 0. || quad.height <= 0. { continue; }
        let Some(hit) = quad.hit(origin, direction, 0.0) else { continue };
        if !include(i, placed.zone, hit.uv) { continue; }
        let at = placed.rect.min + egui::vec2(hit.uv[0], hit.uv[1]) * placed.rect.size();
        // In one plane the later is in front (the page is the last part, over its back): a tie is not decided by rounding.
        if placed.contains(at) && best.is_none_or(|(_, _, b)| hit.distance < b.distance + SAME_PLANE_M) {
            best = Some((i, hit.uv, hit));
        }
    }
    best
}

/// Use this frame's painted faces for both highlighting and dispatch. Choose the front
/// fill on overlapping faces. For a ray grazing a band, compare angles at its origin
/// (squared sine avoids the loss of precision of acos close to zero).
fn cluster_pick(quads: &[(Quad, Placed)], panels: &[&super::Panel], origin: V3, direction: V3, held: Option<(Zone, super::Action)>) -> Option<((usize, [f32; 2], space::Hit), (Zone, super::Action))> {
    use super::panels::camera_cluster::{face_pick, target};
    let mut best = None;
    for (i, ((q, placed), p)) in quads.iter().zip(panels).enumerate() {
        if !placed.zone.in_camera_cluster() || q.width <= 0.0 || q.height <= 0.0 { continue; }
        let Some(hit) = q.plane_hit(origin, direction) else { continue };
        let at = egui::pos2(hit.uv[0] * p.logical.x, hit.uv[1] * p.logical.y);
        let lit = held.filter(|(zone, _)| *zone == placed.zone).map(|(_, action)| action);
        let score = |c: Pos2| {
            let delta = space::rotate(&q.transform, [(c.x-at.x)*q.width/p.logical.x, (at.y-c.y)*q.height/p.logical.y, 0.]);
            let from_eye = space::add(space::sub(hit.point, origin), delta);
            let across = space::cross(delta, direction);
            space::dot(across, across) / space::dot(from_eye, from_eye).max(1e-12)
        };
        let painted_name = || {
            // The name beneath a round button is pressable wherever its submitted
            // texture has ink. Transparent corners of the label row pass through.
            let [item] = p.items.as_slice() else { return None };
            if !matches!(item.look, super::panels::Look::CameraOrb(_)) || !p.painted || !item.rect.contains(at) { return None; }
            let (c, radius) = target(item)?;
            if at.y < c.y + radius { return None; }
            let [w, h] = p.px;
            let (x, y) = ((hit.uv[0] * w as f32) as usize, (hit.uv[1] * h as f32) as usize);
            if x >= w as usize || y >= h as usize { return None; }
            p.pixels().get((y * w as usize + x) * 4 + 3).filter(|&&alpha| alpha > 0).map(|_| (0, 0))
        };
        let Some((k, tier)) = face_pick(placed.zone, &p.items, p.logical, at, lit, score).or_else(painted_name) else { continue };
        let key = (tier, hit.distance, lit != Some(p.items[k].action));
        if best.as_ref().is_none_or(|(prior, _)| key < *prior) {
            let (c, _) = target(&p.items[k])?;
            best = Some((key, ((i, [c.x/p.logical.x, c.y/p.logical.y], hit), (placed.zone, p.items[k].action))));
        }
    }
    best.map(|(_, hit)| hit)
}

/// The sheets as SteamVR overlays in the VR sandbox, run by hand (`#[ignore]`d): see its comment.
#[cfg(all(test, windows))]
mod live;

/// Shared-plane reference for the grazing-angle regression.
#[cfg(test)]
fn cluster_flat(parts: impl Iterator<Item = Matrix34>) -> Option<(V3, f32)> {
    let mut facing: Option<V3> = None;
    let (mut sum, mut n) = (0.0f32, 0usize);
    for at in parts {
        let f = *facing.get_or_insert_with(|| space::axis(&at, 2));
        sum += space::dot(space::position(&at), f);
        n += 1;
    }
    let facing = space::unit(facing?)?;
    Some((facing, sum / n as f32))
}

/// Where a laser meets a cluster part read on the cluster's one plane ([`cluster_flat`]): the point on that plane, taken square onto the part (its
/// spring's depth left out), and the beam's end back on the part's own face. A part turned away from the plane (over 18 degrees) is read on its own.
#[cfg(test)]
fn flat_hit(quad: &Quad, flat: Option<(V3, f32)>, origin: V3, direction: V3) -> Option<space::Hit> {
    let Some((facing, depth)) = flat.filter(|(facing, _)| space::dot(space::unit(space::axis(&quad.transform, 2)).unwrap_or(*facing), *facing) > 0.95) else {
        return quad.plane_hit(origin, direction);
    };
    let shift = depth - space::dot(space::position(&quad.transform), facing);
    let mut laid = *quad;
    for (row, v) in space::scale(facing, shift).iter().enumerate() {
        laid.transform.m[row][3] += v;
    }
    let hit = laid.plane_hit(origin, direction)?;
    Some(space::Hit { point: space::sub(hit.point, space::scale(facing, shift)), ..hit })
}

/// How long the picture reader looks at VRChat's camera panel after it opened, to measure where it lies (Request 18). The tools show once it is measured,
/// at once where an earlier opening measured it, and after this at the latest (the reckoning's own guess): never at a place known wrong for long.
pub const MEASURE_FOR: Duration = Duration::from_millis(2500);
/// How long it is read at most: a measure that comes after the tools showed at the guess still lays them right, lying or held (batch 1129 J:
/// Enzo takes the camera about a second after it opens).
pub const LOOK_FOR: Duration = Duration::from_secs(8);
/// With N4N0's camera marks on the avatar worn, how long the tools wait at an opening for the marks to place them on VRChat's panel before they
/// show where the opening's fit lays them (batch 1213, the owner: "when spawning the camera the overlay position is a bit off right out of the
/// gate"): his nightly.48 openings laid them 17 to 35 mm and about 5° off, which only a reading of the marks put right. A reading takes about
/// 0.15 to 0.6 s from the marks being asked for (his presses: 146 to 563 ms).
pub const SPAWN_MARKS_FOR: Duration = Duration::from_millis(1200);

/// A handheld photo uses the same camera mode as the preview. Stop requesting marks
/// on the free trigger's initial travel, before the click. VRChat gives no end event
/// for a delayed or repeated shutter, so releasing it must not relight the marks.
#[derive(Default)]
struct Shutter {
    latched: bool,
    pulling: [bool; 2],
    armed: [bool; 2],
}

impl Shutter {
    fn observe(&mut self, pulls: [Option<f32>; 2], down: [Option<bool>; 2]) {
        for h in 0..2 {
            if down[h].is_some() || pulls[h].is_some() {
                // The click that opened the camera can still be down. Keep
                // the marks dark while held, then allow the initial alignment.
                let click = down[h].unwrap_or_else(|| pulls[h].is_some_and(|p| p >= 0.8));
                self.pulling[h] = click || pulls[h].is_some_and(|p| p >= 0.1);
                self.latched |= self.armed[h] && click;
                self.armed[h] |= !click;
            }
        }
    }

    fn quiet(&self) -> bool { self.latched || self.pulling.contains(&true) }
}

/// Rotation about the panel normal, in radians. Keep the chosen quarter turn
/// across the diagonal and when a panel lying flat has no stable vertical.
#[derive(Default)]
struct CameraRoll {
    target: f32,
    angle: f32,
}

impl CameraRoll {
    fn step(&mut self, frame: &Matrix34, dt: f32, instant: bool) -> f32 {
        let [x, y, _, _] = frame.m[1];
        let quarter = std::f32::consts::FRAC_PI_2;
        if x.hypot(y) > 0.2 {
            let error = -x.atan2(y) - self.target;
            let delta = error.sin().atan2(error.cos());
            if delta.abs() > 52.0_f32.to_radians() {
                self.target += (delta / quarter).round() * quarter;
            }
        }
        let step = quarter * dt.max(0.0) / 0.14;
        self.angle += if instant { self.target - self.angle } else { (self.target - self.angle).clamp(-step, step) };
        self.angle
    }
}

#[cfg(test)]
mod camera_motion_tests {
    use super::*;
    #[test]
    fn camera_opening_press_allows_alignment_on_release_then_a_new_pull_can_shoot() {
        let mut s = Shutter::default();
        for _ in 0..3 {
            s.observe([Some(1.0), None], [Some(true), None]);
            assert!(s.quiet());
        }
        s.observe([Some(0.0), None], [Some(false), None]);
        assert!(!s.quiet());
        s.observe([Some(0.9), None], [None; 2]);
        s.observe([Some(0.0), None], [None; 2]);
        assert!(s.quiet());
    }

    #[test]
    fn camera_shutter_release_does_not_relight_during_a_timer_or_burst() {
        for h in 0..2 {
            let mut s = Shutter::default();
            let mut pulls = [Some(0.0); 2];
            pulls[h] = Some(0.13);
            s.observe(pulls, [Some(false); 2]);
            assert!(s.quiet());
            s.observe([None; 2], [None; 2]);
            assert!(s.quiet());
            let mut pressed = [Some(false); 2];
            pressed[h] = Some(true);
            s.observe([None; 2], pressed);
            s.observe([Some(0.0); 2], [Some(false); 2]);
            assert!(s.quiet());
            assert!(!Shutter::default().quiet());
        }
    }

    /// Batch 1218: turned a quarter (portrait, either way, either face), the tools over the camera are laid in a plane whose +Y is the
    /// world's up, and none of them lies on the picture, which is then as tall as it was wide; held level nothing moves. What lies on the
    /// picture (its corners, the markers) keeps the camera's own plane.
    #[test]
    fn camera_tools_turn_upright_and_clear_of_a_portrait_picture() {
        use orbiters_core::settings::CameraToolsOn;
        let [w, h] = zones::CAMERA_HALF;
        let portrait = egui::Rect::from_min_max(egui::pos2(-h, -w), egui::pos2(h, w));
        for roll_deg in [90.0_f32, -90.0] {
            for flipped in [false, true] {
                let (s, c) = roll_deg.to_radians().sin_cos();
                // Rolled by `roll_deg` about its normal, facing +Z or (flipped, VRChat's camera seen from its back) -Z.
                let frame = if flipped {
                    Matrix34 { m: [[-c, -s, 0.0, 0.0], [-s, c, 0.0, 1.2], [0.0, 0.0, -1.0, -0.5]] }
                } else {
                    Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] }
                };
                let camera = Plane { frame, unit: 0.0007 };
                let mut roll = CameraRoll::default();
                let correction = roll.step(&camera.frame, 0.0, true);
                let places = camera_places(false, CameraToolsOn::Camera);
                // What lies apart held level lies apart turned: words and buttons move together, over the picture or under it.
                for a in &places {
                    for b in &places {
                        if a.zone != b.zone && turns_upright(a.zone) && turns_upright(b.zone) && !a.rect.intersects(b.rect) {
                            assert!(!camera_rolled(a, &camera, correction).1.rect.intersects(camera_rolled(b, &camera, correction).1.rect), "{:?} meets {:?}", a.zone, b.zone);
                        }
                    }
                }
                for placed in places {
                    let (plane, moved) = camera_rolled(&placed, &camera, correction);
                    if !turns_upright(placed.zone) {
                        assert_eq!((plane, moved), (camera, placed), "{:?} keeps the camera's own plane", placed.zone);
                        continue;
                    }
                    let up = space::axis(&plane.frame, 1);
                    assert!((up[1] - 1.0).abs() < 1e-4, "{:?} {roll_deg} {flipped}: up {up:?}", placed.zone);
                    assert!(!moved.rect.intersects(portrait), "{:?} {roll_deg} {flipped}: {:?} on the portrait picture", placed.zone, moved.rect);
                }
            }
        }
        let level = Plane { frame: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] }, unit: 0.0007 };
        assert_eq!(CameraRoll::default().step(&level.frame, 0.0, true), 0.0);
        for placed in camera_places(true, CameraToolsOn::Camera) {
            assert_eq!(camera_rolled(&placed, &level, 0.0), (level, placed));
        }
    }

    /// Batch 1218's review pictures: the cluster over the camera held level and turned a quarter (portrait), with the "3D" on both 3D
    /// pictures and the Close button, in English and French; the portrait one without the capture kit. Written in `pages::cache_root`, or
    /// in `ORBITERS_CAMERA_SHOTS` when it is set (a work folder, never a real one of the person's).
    #[test]
    fn camera_cluster_upright_review_pictures() {
        use super::super::panels::{needed, paint, CameraNow, Facts};
        use orbiters_core::settings::CameraToolsOn;
        use orbiters_i18n::{in_language, Language};
        let [w, h] = zones::CAMERA_HALF;
        let out = std::env::var_os("ORBITERS_CAMERA_SHOTS").map(std::path::PathBuf::from).unwrap_or_else(crate::pages::cache_root);
        std::fs::create_dir_all(&out).unwrap();
        let level = Plane { frame: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }, unit: 1.0 };
        let kit = Facts { desktop: false, vr_close: true, camera: CameraNow { kit: Some(true), ..Default::default() }, ..Facts::default() };
        let no_kit = Facts { no_kit: true, camera: CameraNow { kit: Some(false), demo: Some(super::super::panels::DemoSwitch::Offered), ..Default::default() }, ..kit.clone() };
        for (language, tag) in [(Language::En, "en"), (Language::Fr, "fr")] {
            in_language(language, || {
                let (cw, ch) = (1700u32, 1250u32);
                let mut picture = image::RgbaImage::from_pixel(cw, ch, image::Rgba([46, 40, 38, 255]));
                for (left, roll, facts) in [(425.0_f32, 0.0_f32, &kit), (1275.0, -std::f32::consts::FRAC_PI_2, &no_kit)] {
                    let origin = egui::pos2(left, 640.0);
                    let photo = if roll == 0.0 { egui::Rect::from_min_max(egui::pos2(-w, -h), egui::pos2(w, h)) } else { egui::Rect::from_min_max(egui::pos2(-h, -w), egui::pos2(h, w)) };
                    let photo = photo.translate(origin.to_vec2());
                    for y in photo.top() as u32..photo.bottom() as u32 {
                        for x in photo.left() as u32..photo.right() as u32 {
                            picture.put_pixel(x, y, image::Rgba([92, 104, 120, 255]));
                        }
                    }
                    for placed in camera_places(false, CameraToolsOn::Camera).into_iter().filter(|p| p.zone.in_camera_cluster() && needed(p.zone, facts)) {
                        let moved = camera_rolled(&placed, &level, roll).1;
                        let rect = moved.rect.translate(origin.to_vec2());
                        let (pw, ph) = (rect.width().ceil() as u32, rect.height().ceil() as u32);
                        let mut canvas = crate::overlay::Canvas::zoomed(pw, ph, 1.0);
                        let rgba = canvas.paint(0., |painter| paint(painter, placed.zone, rect.size(), facts, None, None)).to_vec();
                        let tile = image::RgbaImage::from_raw(pw, ph, rgba).unwrap();
                        image::imageops::overlay(&mut picture, &tile, rect.left().round() as i64, rect.top().round() as i64);
                    }
                }
                let path = out.join(format!("camera-upright-{tag}.png"));
                picture.save(&path).unwrap();
                println!("{}", path.display());
            });
        }
    }

    #[test]
    fn camera_quarter_turns_keep_upright_across_the_diagonal_and_wrap() {
        let mut roll = CameraRoll::default();
        let mut turn = |deg: f32, dt| {
            let (s, c) = deg.to_radians().sin_cos();
            let frame = Matrix34 { m: [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]] };
            roll.step(&frame, dt, false).to_degrees().round() as i32
        };
        assert_eq!(turn(49., 0.2), 0);
        assert_eq!(turn(55., 0.07), -45);
        assert_eq!(turn(42., 0.1), -90);
        assert_eq!(turn(37., 0.2), 0);
        for (pose, correction) in [(90., -90), (179., -180), (-179., -180), (-90., -270), (0., -360)] {
            assert_eq!(turn(pose, 0.2), correction);
        }
    }
}

/// The status told with the camera's marks no longer asked for, when they were (CT1); else nothing to tell.
pub fn camera_marks_withdrawn(told: Option<&OrbitStatus>) -> Option<OrbitStatus> {
    told.filter(|t| t.camera_marks).map(|t| OrbitStatus { camera_marks: false, ..t.clone() })
}

/// Whether the camera's grips go through the verification by the marks ([`super::camera_reckon::Reckon::camera_step`]): Reposition on grab on, the
/// avatar not said to lack the marks, and the eyes' pictures readable for the camera (`readable`), or the person lining the tools up. Whether the
/// tools show is no part of it (CT2).
pub fn grips_verified(grab_reposition: bool, marks_said: Option<bool>, readable: bool, lining: bool) -> bool {
    grab_reposition && marks_said != Some(false) && (readable || lining)
}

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
    /// The avatar worn has N4N0's camera marks and the eyes' pictures can be read: the marks are read at the opening and the tools wait for
    /// them ([`SPAWN_MARKS_FOR`] at most), so that they first show on VRChat's panel, not at the fit's guess (batch 1213).
    pub awaiting_marks: bool,
    /// The tools showed at this opening: a reading after that eases them over; before, they appear where it put them.
    pub shown_once: bool,
    /// What placed the panel at this opening, if anything did: a reading of the marks (or of our markers at a press), or VRChat's outline (CT3).
    pub placed_by: Option<PlacedBy>,
}

/// What placed the camera's panel at an opening ([`Measuring::placed_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedBy {
    /// A reading of the marks: N4N0's on the avatar, or our markers at a press.
    Marks,
    /// Two agreeing sightings of VRChat's panel outline.
    Outline,
}

impl Measuring {
    /// A reading of the marks placed the panel.
    pub fn marks_placed(&mut self) {
        self.measured = true;
        self.placed_by = Some(PlacedBy::Marks);
    }

    /// VRChat's outline placed the panel. While the marks are awaited it does not end the wait (CT3: two outline sightings before three marks
    /// votes showed the tools early and logged them as placed by the marks): its correction stays for the timeout, the marks still decide.
    pub fn outline_placed(&mut self) {
        if self.placed_by != Some(PlacedBy::Marks) {
            self.placed_by = Some(PlacedBy::Outline);
        }
        if !self.awaiting_marks {
            self.measured = true;
        }
    }

    /// VRChat said only now that the avatar worn has N4N0's marks (OSCQuery's answer came after the opening, CT3): the rest of the opening's
    /// window is read by them, once. What the tools showed stays shown. True when it armed.
    pub fn marks_answered_late(&mut self, now: Instant) -> bool {
        let within = self.opened.is_some_and(|at| now.saturating_duration_since(at) < super::camera_reposition::AFTER_RELEASE);
        if self.awaiting_marks || !within || self.placed_by == Some(PlacedBy::Marks) {
            return false;
        }
        self.awaiting_marks = true;
        self.measured = false;
        true
    }

    /// The overlay was paused (SteamVR's dashboard, a loading screen, the menus off) with the camera open, and is back (CT1): with the marks
    /// readable, the panel is read again as at an opening, since it may have moved meanwhile; else as it was.
    pub fn resumed(&self, now: Instant, awaiting_marks: bool) -> Self {
        if !awaiting_marks {
            return self.clone();
        }
        Measuring { opened: Some(now), awaiting_marks, measured: false, shown_once: false, placed_by: None, correcting: Default::default(), ..self.clone() }
    }

    fn reads_outline(&self, seen: Instant, lining: bool, on_marks: bool) -> bool {
        self.opened.is_some_and(|t| seen > t) && !lining && (self.by_person || !on_marks)
    }

    /// Whether the picture is still to be read for it.
    pub fn looking(&self) -> bool {
        !self.measured && self.placed_by.is_none() && self.opened.is_none_or(|at| at.elapsed() < LOOK_FOR)
    }

    /// Whether the tools show: laid by a kept fit, measured now, waited [`MEASURE_FOR`], or the panel taken by a hand (no more measuring then), or
    /// the picture cannot be read.
    pub fn shown(&self, taken: bool, unreadable: bool) -> bool {
        self.shown_at(Instant::now(), taken, unreadable)
    }

    /// [`Self::shown`] at `now`. With the marks awaited, a fit kept for the avatar does not show them at once: the marks do, or
    /// [`SPAWN_MARKS_FOR`].
    pub fn shown_at(&self, now: Instant, taken: bool, unreadable: bool) -> bool {
        let waited = if self.awaiting_marks { SPAWN_MARKS_FOR } else { MEASURE_FOR };
        // Once shown at an opening they stay (a late answer that the marks are there, CT3, reads on without hiding them).
        self.shown_once || (self.kept && !self.awaiting_marks) || self.measured || taken || unreadable || self.opened.is_some_and(|at| now.saturating_duration_since(at) >= waited)
    }

    /// The marks are read for this opening's first placing now: the tools wait for it.
    pub fn reading_marks(&self, now: Instant) -> bool {
        self.awaiting_marks && !self.measured && self.opened.is_some_and(|at| now.saturating_duration_since(at) < SPAWN_MARKS_FOR)
    }

    /// The opening's own reading of the marks runs (the keeper's, as after a release): [`super::camera_reposition::AFTER_RELEASE`] from it.
    pub fn spawn_window(&self, now: Instant) -> bool {
        self.awaiting_marks && self.opened.is_some_and(|at| now.saturating_duration_since(at) < super::camera_reposition::AFTER_RELEASE)
    }
}

/// The keeper found the copy already on VRChat's panel by N4N0's marks: that is a placing by the marks for the opening's wait, also when the copy
/// was put there before (live check 2, batch 1214: back from a pause the marks confirmed the copy 330 ms in, but the copy was already on the
/// marks from before the pause, so the confirmation did not count and the tools showed only at the 1.2 s limit, said to be at the fit's place).
pub fn marks_confirmed(measuring: &mut Measuring, resync: &mut super::camera_reckon::Resync) {
    if !resync.on_marks() {
        resync.repositioned();
    }
    measuring.marks_placed();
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
    /// Paint-to-present duration whenever the sheet overlay was updated this turn (for Live performance telemetry).
    pub sheet_presented: Option<Duration>,
}

/// How much of the eye VRChat's window shows, as worked back from Enzo's two pictures: its tiles were 1.4 times the panel's scale, and how far they were off grows with the place on the picture by that.
const WINDOW_SHARE: f32 = 0.716;
const WINDOW_MOVED: [f32; 2] = [0.0, 0.0];
/// Resolve once per frame. A page scroll never uses the walking hand.
pub(super) fn menu_sticks(hand: orbiters_core::settings::Hand) -> (usize, usize) {
    let walk = usize::from(hand != orbiters_core::settings::Hand::Left);
    (walk, 1 - walk)
}

/// How far within the eye's view the tiles must lie, of its width: its very edge is not seen through the lens.
const CAMERA_VIEW_MARGIN: f32 = 0.1;
const CAMERA_LOOKS_TO_SHOW: u32 = 1;

/// A short search can only be extended by a fresh stereo measurement.
/// A hand grip or a predicted pose must never extend the evidence.
#[derive(Default)]
pub(super) struct CameraSearch {
    since: Option<Instant>,
    until: Option<Instant>,
}

impl CameraSearch {
    pub fn begin(&mut self, now: Instant) {
        self.since = Some(now);
        self.until = Some(now + Duration::from_secs(3));
    }

    pub fn active(&self, now: Instant) -> bool {
        self.until.is_some_and(|end| now < end)
    }

    pub fn confirm(&mut self, now: Instant, stereo: Option<Instant>, settled: bool) -> bool {
        if !self.active(now) || !settled { return false; }
        let (Some(since), Some(until), Some(at)) = (self.since, self.until, stereo) else { return false };
        if at < since || now.saturating_duration_since(at) >= Duration::from_millis(600) { return false; }
        self.until = Some(until.max(at + Duration::from_secs(2)));
        true
    }
}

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
    /// A press of the VR sandbox's inlet ([`SANDBOX_PRESS_PORT`]): the first shown item whose action reads `name`, at its middle.
    fn sandbox_press(&mut self, name: &str, snap: &Snapshot) -> bool {
        // `hand <control>`: the hand player's controls, as a laser on them would press it.
        if let Some(words) = name.strip_prefix("hand ") {
            let asked = self.hand.sandbox_ask(words);
            super::super::vr_log::line(&format!("sandbox press: hand {words} {}", if asked { "asked" } else { "not understood" })); // i18n: not shown (a log's line)
            return asked;
        }
        // `type <words>`: a search on N4N0's YouTube page, as its keyboard's letters then Search ask for it. (Not the panel's
        // `Action::Page`: that opens a page by its target, so each letter left the search for All tools.)
        if let Some(words) = name.strip_prefix("type ") {
            let asked = self.panels.sandbox_search(words, snap);
            super::super::vr_log::line(&format!("sandbox press: search {words:?} {}", if asked { "asked" } else { "not asked: no page of the menu is up" })); // i18n: not shown (a log's line)
            return asked;
        }
        // `world <target>`: a target of the Worlds in 3D sheet (`Card(0)`, `ShowSmall`, `Back`), where it is now.
        if let Some(target) = name.strip_prefix("world ") {
            let sheet = self.panels.list.len();
            let Some((x, y)) = self.panels.stage.worlds.as_ref().and_then(|w| w.target_spot(target)) else {
                super::super::vr_log::line(&format!("sandbox press: world {target} is not shown")); // i18n: not shown (a log's line)
                return false;
            };
            self.panels.hover(Some((sheet, Pos2::new(x, y))));
            let pressed = self.panels.press(snap);
            self.panels.release();
            super::super::vr_log::line(&format!("sandbox press: world {target} at ({x:.0}, {y:.0}), {}", if pressed.clicked { "taken" } else { "nothing under it" })); // i18n: not shown (a log's line)
            return pressed.clicked;
        }
        let found = self.panels.all().enumerate().find_map(|(i, p)| {
            p.items.iter().find(|item| format!("{:?}", item.action) == name).map(|item| (i, p.zone, item.rect.center()))
        });
        let Some((panel, zone, at)) = found else {
            let shown: Vec<String> = self.panels.all().flat_map(|p| p.items.iter().map(move |item| format!("{:?}:{:?}", p.zone, item.action))).collect();
            super::super::vr_log::line(&format!("sandbox press: {name} is not shown; shown: {}", shown.join(" "))); // i18n: not shown (a log's line)
            return false;
        };
        self.panels.hover(Some((panel, at)));
        let pressed = self.panels.press(snap);
        self.panels.release();
        super::super::vr_log::line(&format!("sandbox press: {name} on {zone:?} at ({:.0}, {:.0}), {}", at.x, at.y, if pressed.clicked { "taken" } else { "nothing under it" })); // i18n: not shown (a log's line)
        pressed.clicked
    }

    /// Called for tracking-space resets and device-role changes, including while the camera is closed.
    pub fn player_following(&self) -> bool {
        self.hand.open()
    }

    pub fn player_motion(&mut self, now: Instant, tracking: Matrix34) {
        self.hand.anchor.advance(now, tracking);
    }

    pub fn invalidate_camera_tracking(&mut self) {
        self.hand.anchor.recenter(Instant::now());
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
                if self.panels.camera_tools_up() {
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
            ("Main Menu taken as up".into(), self.buttons.main_menu().to_string()), // i18n: not shown (a menu mismatch report's line)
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
            self.camera_paused = false;
            return None;
        }
        // The hands where they are when this picture lights the headset's displays, as VRChat's own frame has them (SteamVR's poses for a
        // frame are predicted to that moment): to the next vsync and from it to the photons. Without the second part every grab and let-go
        // of a moving hand was laid where the hand had been that much earlier than where VRChat laid it (Virtual Desktop's controllers give
        // SteamVR their speed; the sandbox's do not, nor a vsync-to-photons time).
        let photons = steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| s.is_finite()).unwrap_or(0.0).clamp(0.0, 0.05);
        let prediction = (prediction + photons).min(0.1);
        let mut poses = [Pose::default(); MAX_DEVICES];
        steamvr.predicted_poses(Universe::Standing, prediction, &mut poses);
        let sampled = crate::flight::now();
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        let tracked = |d: u32| poses.get(d as usize).filter(|p| p.pose_is_valid);
        let hands = devices.map(|d| d.and_then(tracked).map(|p| p.device_to_absolute));
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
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
                // Read at each opening: what was lined up or measured for the avatar worn, else the guess (the sandbox's in the sandbox, a
                // headset's measured on Enzo's pictures elsewhere); never another avatar's measure (batch 1207).
                let found = Fits::load().for_avatar(avatar);
                let fit = found.map_or(guess_fit(sandbox), |(fit, _)| fit);
                let own = found.is_some_and(|(_, from)| from != FitFrom::Latest) && wrist.is_some();
                let panel = self.camera_reckon.open_fitted(&head, &left, wrist.as_ref(), &fit);
                let by_person = own && found.is_some_and(|(_, from)| from == FitFrom::Person);
                // N4N0's marks on the avatar worn, and the eyes' pictures readable: the opening is read by them (batch 1213).
                let awaiting_marks = self.camera_worn_marks && !self.tune.camera_use_window && steamvr.compositor().is_ok();
                self.camera_measuring = Measuring { opened: Some(Instant::now()), wrist, head: Some(head), kept: own, by_person, avatar: avatar.map(str::to_string), awaiting_marks, ..Default::default() };
                let how = match found.map(|(_, from)| from) {
                    Some(FitFrom::Person) => "by the person's lining up for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Picture) => "by the picture's measure for this avatar", // i18n: not shown (diagnostics)
                    Some(FitFrom::Latest) => "by the latest measure (another avatar), to be measured by the picture", // i18n: not shown (diagnostics)
                    None => "by the guess, to be measured by the picture", // i18n: not shown (diagnostics)
                };
                super::super::vr_log::line(&format!("camera reckon: opened by the left hand ({}), {how} {fit:?}, panel {panel:?}{}", if wrist.is_some() { "VRChat's wrist" } else { "controller" }, if awaiting_marks { ", N4N0's marks read before the tools show" } else { "" })); // i18n: not shown (diagnostics)
                self.camera_session.event(Instant::now(), if by_person { "opened_lined_up" } else if wrist.is_some() { "opened_wrist" } else { "opened_controller" }, None, None); // i18n: not shown (a record's field)
            }
        }
        // The marks readable now: the eyes' pictures can be read and VRChat says the avatar worn has them.
        let marks_readable = self.camera_worn_marks && !self.tune.camera_use_window && steamvr.compositor().is_ok();
        if std::mem::take(&mut self.camera_paused) && self.camera_reckon.opened() {
            // Back from a pause with the camera still open (CT1): the panel is read again as at an opening.
            self.camera_measuring = self.camera_measuring.resumed(Instant::now(), marks_readable);
            super::super::vr_log::line(&format!("camera reckon: the overlay is back with the camera open{}", if marks_readable { ", N4N0's marks read again before the tools show" } else { "" })); // i18n: not shown (diagnostics)
        } else if marks_readable && self.camera_measuring.marks_answered_late(Instant::now()) {
            // VRChat said the avatar has the marks only after the opening (CT3).
            super::super::vr_log::line("camera reckon: VRChat said after the opening that the avatar worn has N4N0's marks: the rest of the opening is read by them"); // i18n: not shown (diagnostics)
        }
        let held = self.camera_reckon.held_hand();
        // Unknown input is not a release: the holding hand keeps it.
        let clicks = if input_read { actions.grab_states(steamvr) } else { [None; 2] };
        let clicked = std::array::from_fn(|i| clicks[i].unwrap_or(held == Some(i)));
        // Pulled as far as VRChat's own grab needs (`vrchat_grip`); our click where SteamVR gives no pull or VRChat's grab is not one.
        let pulls = if input_read { actions.grip_pulls(steamvr) } else { [None; 2] };
        let grips = self.camera_grips.step(pulls, self.camera_grab_clicks.unwrap_or([None; 2]), clicked);
        let samples = if input_read { actions.camera_trigger_samples(steamvr) } else { [None; 2] };
        let triggers = std::array::from_fn(|h| self.camera_triggers[h].scene_press(samples[h]));
        self.camera_measure();
        let now = Instant::now();
        let viewer = head.as_ref().map(space::position);
        // Whether a grip is verified by the marks before the tools follow it: from the camera, the setting and whether the eyes can be read, never from
        // whether the tools show now (CT2: a grip before the first showing, or with the wheel up, took the camera by nearness alone and the tools
        // followed an empty hand). The keeper's reading is offered alike, so that a real pickup is proven then too.
        self.camera_keep_offered = wanted && !self.camera_lining && !self.tune.camera_use_window && steamvr.compositor().is_ok();
        let (frame, happened) = if grips_verified(self.camera_grab_reposition && !self.shutter.quiet(), self.camera_worn_marks_said, self.camera_keep_offered, self.camera_lining) {
            // Only lining up by hand owns the grips. A menu or a panel of ours under the hand no longer consumes a grip (b1209: rel5's three
            // real 275 mm pickups had no take): a grip moves nothing before VRChat's camera is seen going with the hand, so it needs no mask.
            let occupied = [self.camera_lining; 2];
            if held.is_some_and(|h| occupied[h] && grips[h]) {
                self.camera_grab_window = Default::default();
            }
            self.camera_reckon.camera_step(now, hands, grips, triggers, viewer, occupied)
        } else {
            if self.camera_reckon.marks_control {
                if self.shutter.quiet() && !self.camera_lining {
                    self.camera_reckon.follow_through_shutter(grips);
                } else {
                    self.camera_reckon.end_verification();
                }
            }
            self.camera_reckon.step_viewed_at(now, hands, grips, triggers, viewer)
        };
        if let Some((before, after)) = self.camera_reckon.rollback_from.take().zip(frame) {
            super::super::vr_log::line(&format!("camera reckon: unconfirmed carry timed out or rolled back to anchor (carry_probes {}, kept {}, not {}, last_why {:?})", self.camera_keeper.carry_probe_count(), self.camera_keep_tally.0, self.camera_keep_tally.1, self.camera_keep_tally.2)); // i18n: not shown (diagnostics)
            self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&after), &before), Duration::from_millis(120)));
        }
        // A pickup just proven: the tools glide from where they waited onto the carrying hand, never jump (b1209).
        if let Some((before, after)) = self.camera_reckon.glide_from.take().zip(frame) {
            self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&after), &before), super::camera_reposition::GRAB_GLIDE));
        }
        let stepped = frame;
        let frame = if self.camera_lining { frame } else { self.camera_resync_turn(frame, hands, grips, &happened, prediction) };
        let frame = self.camera_reposition_turn(steamvr, head, hands, grips, frame, sandbox, prediction);
        if crate::flight::on() {
            use crate::flight::{self, Device, Rec, Turn};
            let device = |p: &Pose| Device { pose: p.device_to_absolute, velocity: p.velocity, angular: p.angular_velocity };
            flight::push(Rec::Turn(Turn {
                t: sampled, prediction_s: prediction, head: tracked(0).map(device),
                hands: devices.map(|d| d.and_then(tracked).map(device)), devices,
                grips: clicks, pulls, triggers, sticks: None,
            }));
            for (name, hand) in [("taken", happened.taken), ("let_go", happened.let_go), ("ignored", happened.ignored), ("passed_from", happened.passed_from), ("pressed", happened.pressed.map(|p| p.0))] {
                if hand.is_some() { flight::event(name, hand, None, None); }
            }
            if happened.closed { flight::event("closed", None, None, None); } // i18n: not shown (flight recorder)
        }
        if self.camera_session.on() {
            let now = Instant::now();
            let h = &happened;
            // i18n: not shown (a record's fields)
            for (what, hand) in [("taken", h.taken), ("let_go", h.let_go), ("ignored", h.ignored), ("passed_from", h.passed_from), ("pressed", h.pressed.map(|p| p.0))] {
                if hand.is_some() {
                    self.camera_session.event(now, what, None, hand);
                }
            }
            if h.closed {
                self.camera_session.event(now, "closed", None, None); // i18n: not shown (a record's field)
            }
            self.camera_session.turn(now, head, hands, grips, pulls, triggers, stepped, frame, prediction);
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
        // A missing frame short-circuits the watch check as it did before.
        let shown = frame.filter(|_| {
            let unreadable = self.camera_watch.as_ref().is_some_and(|watch| watch.problem().is_some());
            self.camera_measuring.shown(self.camera_reckon.taken_since_open(), unreadable)
        });
        if shown.is_some() && !self.camera_measuring.shown_once {
            self.camera_measuring.shown_once = true;
            if let Some(opened) = self.camera_measuring.opened.filter(|_| self.camera_measuring.awaiting_marks) {
                let how = match self.camera_measuring.placed_by {
                    Some(PlacedBy::Marks) => "placed by N4N0's marks", // i18n: not shown (diagnostics)
                    Some(PlacedBy::Outline) => "no reading of the marks yet: where VRChat's outline put it", // i18n: not shown (diagnostics)
                    None => "no reading of the marks yet: at the fit's place", // i18n: not shown (diagnostics)
                };
                super::super::vr_log::line(&format!("camera reckon: the tools show {} ms after the opening, {how}", opened.elapsed().as_millis())); // i18n: not shown (diagnostics)
            }
        }
        if crate::flight::on() {
            crate::flight::push(crate::flight::Rec::Camera(crate::flight::Camera {
                t: crate::flight::now(), hands, grips, held: self.camera_reckon.held_hand().map(|h| h as u8),
                copy: stepped, shown, unit: self.camera_reckon.unit(),
                right_side: self.camera_side == camera_track::Side::Right, clearance: self.camera_clearance,
            }));
        }
        let frame = shown?;
        let unit = self.camera_reckon.unit();
        self.camera_panel_seen_ns = Some(orbiters_core::clock::now_ns());
        self.camera_looks = self.camera_looks.max(CAMERA_LOOKS_TO_SHOW);
        self.camera_measured_width = Some(unit * camera_track::PANEL_SIZE[0]);
        let _ = PANEL_WIDTH_M;
        // The camera's translations are drawn over the panel placed here too (batch 1207: only the eye-picture path published it, so with the
        // default reckoning, Enzo's, no translation ever showed on the camera: "camera labels: hidden: no fresh camera panel pose").
        publish_camera_panel(&frame, unit);
        Some(Plane { frame, unit })
    }

    /// Reposition (batch 1206, `camera_reposition`): a press freezes the tools where they are, shows the markers there and reads the eyes' pictures
    /// until enough agree on where VRChat's panel is, then puts the copy there (in the hand that holds it, or lying) and eases the tools onto it.
    /// With an avatar whose N4N0 draws the camera marks, they are asked for and the panel is found by them first. While the camera's Translate or
    /// QR code page is up (`camera_keep_wanted`), the marks stay up and the copy is kept on the panel ([`super::camera_reposition::Keeper`]).
    /// Returns where the tools show this turn.
    fn camera_reposition_turn(&mut self, steamvr: &vr::Client, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], frame: Option<Matrix34>, sandbox: bool, prediction: f32) -> Option<Matrix34> {
        use super::camera_reposition::{self as rp, Outcome};
        let now = Instant::now();
        // SteamVR's clock at its newest frame (the last of the timings it keeps), to date the eyes' pictures by.
        let frame_clock = steamvr.compositor().ok().and_then(|c| {
            let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
            (c.frame_timings(&mut timings) == 1).then(|| (timings[0].system_time_s, timings[0].frame_index))
        });
        // The head and hands are SteamVR's for when this frame lights the displays (`prediction` ahead): kept dated so, as `camera_lag` dates them.
        let ahead = Duration::from_secs_f32(prediction.clamp(0.0, 0.1));
        // A stalled turn leaves the hands' moments since the last kept pose unseen, and a vote over them unknown (turn13's press 15: every
        // vote so, the hand still). SteamVR keeps its own pose history: asked for those moments, it fills them (seconds before now).
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        for h in 0..2 {
            if devices[h] != self.camera_history_devices[h] {
                self.camera_reposition.forget_history_device(h);
                if let Some((_, said)) = &mut self.camera_history_said { said[h + 1] = None; }
            }
        }
        self.camera_history_devices = devices;
        let missing = self.camera_reposition.missing_moments(now + ahead, now);
        if !missing.is_empty() {
            let mut kept = 0;
            for at in &missing {
                let mut past = [Pose::default(); MAX_DEVICES];
                let asked = Instant::now();
                steamvr.predicted_poses(Universe::Standing, signed_s(*at, asked), &mut past);
                let tracked = |d: u32| past.get(d as usize).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
                self.camera_reposition.historical_head(*at, asked, tracked(0));
                kept += self.camera_reposition.fill(*at, devices.map(|d| d.and_then(tracked))) as u32;
            }
            if sandbox {
                super::super::vr_log::line(&format!("camera reposition: a stalled turn's {} moments asked of SteamVR's history, {kept} kept ({} in all)", missing.len(), self.camera_reposition.filled())); // i18n: not shown (diagnostics)
            }
        }
        self.camera_reposition.pending_anchor = self.camera_reckon.pending_anchor();
        let interrupted = self.camera_reposition.turn(now, head, hands, self.camera_reckon.held_hand(), frame_clock.map(|v| v.0), ahead);
        self.camera_history_turns = self.camera_history_turns.wrapping_add(1);
        if self.camera_history_turns % 6 == 0 {
            self.camera_history_check(steamvr);
        }
        if sandbox && self.camera_history_turns % 20 == 0 {
            self.camera_history_probe(steamvr, now, ahead);
        }
        self.camera_reposition.observe_frame(frame_clock.map(|v| v.1));
        self.camera_reposition.gripped(grips);
        if interrupted {
            // Votes cannot cross a tracking gap or holder change. When tracking was not lost,
            // keep `previous_mark` so post-carry marks can still establish transport via `rides`.
            if self.camera_reposition.is_tracking_lost() {
                let reader = self.camera_keeper.grab_reader.clone();
                self.camera_keeper.clear();
                if reader.is_aligned() { self.camera_keeper.grab_reader = reader; }
            } else {
                self.camera_keeper.clear_for_holder();
            }
        }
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
        let mut frame = match (lab, frame) {
            (Some(ask), Some(at)) if ask.by_mm != [0.0; 3] || ask.deg != [0.0; 3] => {
                let moved = super::camera_reckon::then(&at, &rp::offset(ask.by_mm.map(|v| v / 1000.0), ask.deg));
                self.camera_reckon.move_copy(moved, hands);
                super::super::vr_log::line(&format!("camera reposition: the lab moved the copy by {:?} mm and {:?}°", ask.by_mm, ask.deg)); // i18n: not shown (diagnostics)
                Some(moved)
            }
            _ => frame,
        };
        let pressed = self.panels.take_reposition() || lab.is_some_and(|ask| ask.press);
        if let Some(stall) = lab.and_then(|ask| ask.stall) {
            self.camera_lab_stall = (stall[0] > 0 && stall[1] > 0).then_some(stall);
            super::super::vr_log::line(&format!("camera reposition: the lab stalls the overlay {} ms every {} turns", stall[0], stall[1])); // i18n: not shown (diagnostics)
        }
        if let Some([ms, every]) = self.camera_lab_stall.filter(|_| sandbox) {
            if self.camera_history_turns % every == 0 {
                std::thread::sleep(Duration::from_millis(ms as u64));
            }
        }
        if let Some(show) = lab.and_then(|ask| ask.markers) {
            rp::PRESS_MARKERS.store(show, std::sync::atomic::Ordering::Relaxed);
            super::super::vr_log::line(&format!("camera reposition: the lab says a press shows our markers: {show}")); // i18n: not shown (diagnostics)
        }
        let holder = self.camera_reckon.held_hand();
        // The opening is read as a release is (batch 1213): the tools first show on VRChat's panel, whatever Reposition on grab says.
        let grab_window = (self.camera_grab_reposition && self.camera_grab_window.active(now, holder.is_some())) || self.camera_measuring.spawn_window(now);
        let unit_now = self.camera_reckon.unit();
        // The predicted avatar marks guide burst scheduling and the manual reader's choice of crop.
        let marks_in_view = |at: &Matrix34| {
            eyes_now.is_some_and(|eyes| (0..2).any(|k| rp::marks_in_view(&eyes[k], &mirrors[k], [1000.0, 1000.0], at, unit_now)))
        };
        // A press started before VRChat said whether the avatar has the marks, told now that it has none: ended with what to do.
        if self.camera_reposition.marks_answered(now, self.camera_worn_marks_said) {
            self.retire_looker();
            self.camera_press_trace = None;
            super::super::vr_log::line(&format!("camera reposition: press {} ended: VRChat now says the avatar has no N4N0 camera marks; told to update N4N0", self.camera_reposition.number())); // i18n: not shown (diagnostics)
        }
        let idle = !self.camera_reposition.is_measuring();
        let gate = pressed.then(|| rp::press_gate(self.camera_capture_busy, self.camera_worn_marks_said, idle, self.camera_reposition.is_burst()));
        if gate == Some(rp::PressGate::Recording) {
            // A 3D picture or a recording runs (or counts down): the kit draws no marks into what it records, and none is asked for.
            self.camera_reposition.refuse(now, rp::Missed::Recording);
            super::super::vr_log::line("camera reposition: pressed while a 3D picture or a recording runs: told to wait for its end"); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::NoMarks) {
            self.camera_reposition.no_marks(now);
            super::super::vr_log::line(&format!("camera reposition: pressed on an avatar without N4N0's camera marks (VRChat says {:?}): told to update N4N0", self.camera_worn_marks_said)); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::Promote) {
            self.camera_reposition.promote(now);
            self.camera_press_trace = Some(rp::PressTrace::new(self.camera_reposition.number()));
            super::super::vr_log::line(&format!("camera reposition: pressed while burst {} measures: it is the press now", self.camera_reposition.number())); // i18n: not shown (diagnostics)
        } else if gate == Some(rp::PressGate::Measure) {
            if let Some(at) = frame {
                // Our markers only while VRChat has not said the avatar has the marks (or the lab asks for them); Local User is not trusted
                // here: VRChat's echo of a change comes late (Enzo turns it on and presses within a second), so what a press finds says it.
                let markers = !self.camera_worn_marks || rp::PRESS_MARKERS.load(std::sync::atomic::Ordering::Relaxed);
                let in_view = if markers {
                    head.is_some_and(|h| rp::pattern_in_view(&space::compose(&h, &eye_to_head[0]), &mirrors[0], [1000.0, 1000.0], &rp::markers_in_room(&at, unit_now)).is_some())
                } else {
                    eyes_now.is_some()
                };
                self.camera_reposition.press(now, at, unit_now, holder, in_view, markers);
                let measuring = self.camera_reposition.is_measuring();
                // During a grab the marks are already drawn and the mirror reader is warm.
                // A manual press changes its aim and cadence this turn. Test-room presses
                // request a new diagnostic image pair, which belongs to that press alone.
                let reuse = measuring && self.camera_keeping && !sandbox && self.camera_looker.as_ref().is_some_and(|l| !l.finished());
                if !reuse { self.retire_looker(); }
                self.camera_keeping = false;
                if measuring {
                    let mut trace = rp::PressTrace::new(self.camera_reposition.number());
                    let (now_ns, now_at) = (orbiters_core::clock::now_ns(), Instant::now());
                    trace.push(serde_json::json!({ "kind": "press", "ns": now_ns, "copy": at.m, "unit": unit_now, "holder": holder, "markers": markers, "local_user": self.camera_local_user, "known": [self.camera_reposition.known().width, self.camera_reposition.known().way_up], "generation": self.camera_reposition.generation(), "kept": self.camera_reposition.kept_record(now_at, now_ns) }));
                    self.camera_press_trace = Some(trace);
                    if let Some(compositor) = (!reuse).then(|| steamvr.compositor().ok()).flatten() {
                        // The sandbox's evidence: the first pair read with every marker, beside its eye pictures.
                        self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
                    }
                }
                super::super::vr_log::line(&format!("camera reposition: press {} {} ({}), N4N0's marks asked for, our markers {}, the copy at {:?} (unit {:.6}), head turning {:?}°/s, Local User said {:?}", self.camera_reposition.number(), if measuring { "measuring" } else { "the camera is not in view" }, match holder { Some(0) => "in the left hand", Some(_) => "in the right hand", None => "lying" }, if markers { "shown" } else { "not shown" }, [at.m[0][3], at.m[1][3], at.m[2][3]], unit_now, self.camera_reposition.head_turning(), self.camera_local_user)); // i18n: not shown (diagnostics)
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
                        self.retire_looker();
                        self.camera_keeping = false;
                        if let Ok(compositor) = steamvr.compositor() {
                            self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), None));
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
            self.camera_reposition.cover_head_gaps(now, |at| {
                let asked = Instant::now();
                if asked.saturating_duration_since(at) > rp::HISTORY_REACH { return None; }
                let mut sample = [Pose::default(); MAX_DEVICES];
                steamvr.predicted_poses(Universe::Standing, signed_s(at, asked), &mut sample);
                sample[0].pose_is_valid.then_some(sample[0].device_to_absolute)
            });
            // Every turn's head and hands as dated for the press (`turn`: now + prediction), with SteamVR's clock and frame then.
            let generation = self.camera_reposition.generation();
            if let Some(trace) = self.camera_press_trace.as_mut() {
                trace.push(serde_json::json!({
                    "kind": "turn", "ns": orbiters_core::clock::now_ns(), "prediction_s": prediction,
                    "frame_clock": frame_clock, "head": head.map(|h| h.m), "hands": hands.map(|h| h.map(|p| p.m)),
                    "holder": holder, "generation": generation,
                }));
            }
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
                let aim_at = match self.camera_reposition.latest_marks() {
                    Some((panel, u, None)) => Some((panel, u)),
                    Some((panel, u, Some(h))) => hands[h].map(|hand| (super::camera_reckon::then(&hand, &panel), u)).or(copy),
                    None => self.camera_reposition.carried_aim(hands).or_else(|| self.camera_reckon.search_aim(hands).map(|p| (p, unit_now))).or(copy),
                };
                if let Some(aim_at) = aim_at {
                    // Start with the believed panel whenever it projects into view, including on the first press.
                    let wide = !marks_in_view(&aim_at.0);
                    looker.aim(rp::Aim { record_grab: false, trace_press: self.camera_press_trace.as_ref().map(|t| t.number), markers: frozen.map(|(p, u)| rp::markers_in_room(&p, u)), believed: Some(aim_at), guided: self.panels.facts.camera.framing.is_active(), eyes, eye_to_head, mirrors, width_m: self.camera_reposition.width_or(aim_at.1), every: Duration::ZERO, wide, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                }
                let number = self.camera_reposition.number();
                for look in looker.take(&mut self.camera_reposition, now + ahead) {
                    // A keeper read in flight at the press still returns. Only reads
                    // started for this press may vote in it.
                    if self.camera_press_trace.is_some() && look.trace.as_ref().and_then(|v| v["press"].as_u64()) != Some(number as u64) { continue; }
                    self.camera_reposition.looked(look.marks, look.markers[0], look.panel);
                    if let (Some(trace), Some(line)) = (self.camera_press_trace.as_mut(), look.trace) {
                        trace.push(line);
                    }
                    // Each look's line is the reader's own (the flight recorder); here, whether the measure kept it, and the hand it was put in.
                    if let Ok(m) = look.result {
                        let vote = self.camera_reposition.measured(&m);
                        let record = match vote {
                            Ok(()) => serde_json::json!({ "kind": "vote", "ns": orbiters_core::clock::now_ns(), "frame_index": m.frame_index, "kept": self.camera_reposition.last_sample_record(now, orbiters_core::clock::now_ns()) }),
                            Err(why) => serde_json::json!({ "kind": "vote", "ns": orbiters_core::clock::now_ns(), "frame_index": m.frame_index, "aside": why }),
                        };
                        if let Some(trace) = self.camera_press_trace.as_mut() {
                            trace.push(record);
                        }
                        match vote {
                            Ok(()) => super::super::vr_log::line(&format!("camera reposition: {number} kept {}", self.camera_reposition.last_sample(now).unwrap_or_default())), // i18n: not shown (diagnostics)
                            Err(why) => super::super::vr_log::line(&format!("camera reposition: {number} left a measure aside: {why}")), // i18n: not shown (diagnostics)
                        }
                    }
                }
            }
            let number = self.camera_reposition.number();
            let was_burst = self.camera_reposition.is_burst();
            let decided = self.camera_reposition.decide(now);
            if let Some(outcome) = decided {
                // The press's record ends with its outcome and is written ([`rp::PressTrace`]); a burst keeps none.
                if let Some(short) = self.camera_reposition.tally().and_then(|t| t.short()) {
                    super::super::vr_log::line(&format!("camera reposition: {number} ended {short}")); // i18n: not shown (diagnostics)
                }
                // Kept only while the VR motion recorder is on in Settings (off by default).
                if let Some(mut trace) = self.camera_press_trace.take().filter(|_| !was_burst && crate::flight::on()) {
                    trace.push(serde_json::json!({ "kind": "outcome", "ns": orbiters_core::clock::now_ns(), "outcome": format!("{outcome:?}"), "votes": self.camera_reposition.tally_record(), "took_ms": self.camera_reposition.took(now).as_millis() as u64, "hands_now": hands.map(|h| h.map(|p| p.m)), "copy_now": frame.map(|f| f.m) }));
                    trace.write(orbiters_core::paths::logs_dir().join("flight"));
                }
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
                        // A burst's result moves nothing here: its way up is not kept.
                        self.camera_reposition.placement_dropped();
                        let off = room.zip(plane).map(|(r, p)| (rp::apart_m(&r, &p) * 1000.0, rp::turned_deg(&r, &p)));
                        super::super::vr_log::line(&format!("camera reposition: burst {number} measured by {by:?}, {pictures} pictures agreeing ({stereo} by both eyes), the tools {off:?} (mm, °) off, given to the ride")); // i18n: not shown (diagnostics)
                    } else if let (Some(room), Some(plane)) = (room, plane) {
                        // Measured in no hand where a grip press we judged out of reach (against the panel as we believed it) reaches it:
                        // VRChat gave it that hand (turn11's press 44). Put in it.
                        let retaken = if held.is_none() { self.camera_reckon.retake(&room, hands) } else { None };
                        let held = match retaken {
                            Some(h) => {
                                super::super::vr_log::line(&format!("camera reposition: press {number} measured in no hand, but the {} hand's grip press, judged out of reach of where the tools were, reaches the panel measured: put in that hand", if h == 0 { "left" } else { "right" })); // i18n: not shown (diagnostics)
                                Some(h)
                            }
                            None => held,
                        };
                        let (by_m, deg) = (rp::apart_m(&room, &plane), rp::turned_deg(&room, &plane));
                        // Exactly there, at its measured width. Nothing is kept for the avatar's next openings: what drifted since this
                        // opening is not where the camera opens (the sandbox, 2026-12-05: kept, an injected drift became the next opening's).
                        self.camera_reckon.shift([0.0; 3], Some(rp::width_m(measured_unit)));
                        if self.camera_grab_reposition {
                            self.camera_reckon.put_marks(held, room, hands, match rides { rp::Rides::Hand(h) => Some(h), _ => None });
                        } else {
                            self.camera_reckon.put(held, room, held.and_then(|h| hands[h]));
                        }
                        self.camera_resync.repositioned();
                        self.camera_blend = None;
                        self.camera_measuring.marks_placed();
                        self.camera_reposition_ease = Some((now, super::camera_reckon::then(&super::camera_reckon::undone(&room), &plane), rp::EASE));
                        crate::flight::event("reposition", held, Some(by_m), None); // i18n: not shown (flight recorder)
                        self.camera_reposition.done(now, by_m, deg, by);
                        self.camera_reposition.placement_applied();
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
                        self.camera_reposition.placement_dropped();
                        self.camera_reposition.say_missed(now, rp::Missed::NotFound);
                        super::super::vr_log::line(&format!("camera reposition: press {number} measured, but the holding hand is not tracked now: nothing moved")); // i18n: not shown (diagnostics)
                    }
                }
                Some(Outcome::Missed(why)) => {
                    let (cost, looks) = self.camera_looker.as_ref().map(|l| l.cost()).unwrap_or_default();
                    let seen = self.camera_reposition.looks;
                    let why = rp::missed_said(why, self.camera_local_user, self.camera_worn_marks_said, &seen);
                    let burst = was_burst;
                    if !burst {
                        self.camera_reposition.say_missed(now, why);
                        // The flight record of a press that missed: its last failed look's eye crops and geometry.
                        // Its eye crops are pictures of what the headset showed: kept in the VR sandbox only, never by the motion
                        // recorder of Settings, which keeps motion alone (batch 1215).
                        if let Some(looker) = self.camera_looker.as_ref().filter(|_| sandbox) {
                            let stem = format!("{}-reposition-{number}", crate::controller::unix_ms());
                            if looker.write_failed(&orbiters_core::paths::logs_dir().join("flight"), &stem) {
                                super::super::vr_log::line(&format!("camera reposition: press {number}'s last failed look being written as flight/{stem}")); // i18n: not shown (diagnostics)
                            } else {
                                super::super::vr_log::line(&format!("camera reposition: press {number} left no failed look to keep (every look measured; the measures were left aside or disagreed)")); // i18n: not shown (diagnostics)
                            }
                        }
                    }
                    self.camera_measures.push(rp::Measure::Missed { number, why, burst });
                    super::super::vr_log::line(&format!("camera reposition: {number}: {looks} looks, each read in {:.0} ms, found in {:.1} ms, solved in {:.1} ms on average; seen {seen:?}", cost[0], cost[1], cost[2])); // i18n: not shown (diagnostics)
                    self.retire_looker();
                    super::super::vr_log::line(&format!("camera reposition: {} {number}: nothing put ({why:?}) after {} ms", if burst { "burst" } else { "press" }, self.camera_reposition.took(now).as_millis())); // i18n: not shown (diagnostics)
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
            if self.camera_reposition.is_measuring() {
                return self.camera_reckon.where_now(hands).or(frame).map(|f| self.reposition_eased(now, f));
            }
            if decided.is_some() {
                frame = self.camera_reckon.where_now(hands).or(frame);
            }
        }
        rp::PATTERN_UP.store(false, std::sync::atomic::Ordering::Relaxed);
        // Kept on the panel by N4N0's marks while the camera's Translate or QR code page is up.
        // The opening's reading runs before the tools show (batch 1213): offered then by the opening itself (`awaiting_marks` needs the eyes'
        // pictures readable), not by the tools shown.
        let spawn_offered = self.camera_measuring.reading_marks(now) && !self.camera_lining;
        let keeping = (self.camera_keep_wanted || self.camera_keep_lab || (grab_window && (self.camera_keep_offered || spawn_offered)))
            && !self.camera_capture_busy && !self.panels.lining_up() && marks && frame.is_some() && eyes_now.is_some();
        if keeping != self.camera_keeping {
            self.camera_keeping = keeping;
            self.camera_keep_frame_time = Duration::ZERO;
            self.camera_keep_interval = Some(now);
            self.camera_keep_tally = (0, 0, None);
            self.camera_keeper.clear_for_keep_toggle();
            self.retire_looker();
            if keeping {
                if let Ok(compositor) = steamvr.compositor() {
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), rp::lab_shots(sandbox)));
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
                    self.camera_looker = Some(rp::Looker::start(compositor.mirror_source(), steamvr.head_pose_source(), steamvr.dxgi_adapter_index(), None));
                }
                let wait = if next.is_none() { Duration::from_secs(2) } else { (wait * 2).min(Duration::from_secs(30)) };
                self.camera_looker_retry = (Some(now + wait), wait);
                super::super::vr_log::line(&format!("camera keeper: its reader had stopped: started again (next try in {} s at the soonest)", wait.as_secs())); // i18n: not shown (diagnostics)
            }
        } else if !keeping {
            self.camera_looker_retry = (None, Duration::ZERO);
        }
        if let (true, Some(at), Some(eyes)) = (keeping, frame, eyes_now) {
            let validating = Instant::now();
            let unit = self.camera_reckon.unit();
            let held = self.camera_reckon.held_hand();
            let hand = held.and_then(|h| hands[h]);
            let copy = match (held, hand) {
                (Some(_), Some(hand)) => Some(super::camera_reckon::then(&super::camera_reckon::undone(&hand), &at)),
                (Some(_), None) => None,
                (None, _) => Some(at),
            };
            let grab_only = grab_window && !self.camera_keep_wanted && !self.camera_keep_lab;
            let view = copy.zip(head).map(|(copy, head)| rp::GrabView { held, copy, unit, head, hands });
            let looking = !grab_only || view.is_some_and(|v| self.camera_keeper.grab_reader.looking(now, v));
            let every = if grab_only { rp::GRAB_EVERY } else { rp::KEEP_EVERY };
            let mut fresh = false;
            if let Some(looker) = self.camera_looker.as_ref() {
                if looking {
                    let aim = self.camera_keeper.marks_aim(now, held, hands).unwrap_or_else(|| (self.camera_reckon.search_aim(hands).unwrap_or(at), unit));
                    looker.aim(rp::Aim { record_grab: sandbox && grab_only, trace_press: None, markers: None, believed: Some(aim), guided: self.panels.facts.camera.framing.is_active(), eyes, eye_to_head, mirrors, width_m: self.camera_reposition.width_or(aim.1), every, wide: false, known: self.camera_reposition.known(), generation: self.camera_reposition.generation() });
                    for look in looker.take(&mut self.camera_reposition, now + ahead) {
                        let is_marks = look.result.as_ref().is_ok_and(|m| m.method == rp::Method::Marks);
                        let kept = look.result.and_then(|m| {
                            if self.camera_reckon.marks_control && m.method != rp::Method::Marks {
                                return Err("only the camera marks can confirm this placement"); // i18n: not shown (diagnostics)
                            }
                            self.camera_reposition.kept_measure(&mut self.camera_keeper, now, &m, held)
                        });
                        if let Some(optics) = look.trace {
                            crate::flight::push(crate::flight::Rec::GrabLook { t: crate::flight::now(), optics, held, refused: kept.err() });
                        }
                        let tally = &mut self.camera_keep_tally;
                        match kept {
                            Ok(()) => {
                                fresh = true;
                                tally.0 += 1;
                            }
                            Err(why) => {
                                tally.1 += 1;
                                tally.2 = Some(why);
                            }
                        }
                        if is_marks && self.camera_reckon.pending_anchor().is_some()
                            && held.is_some_and(|h| self.camera_keeper.marks_ride_hand(&self.camera_reposition, h))
                        {
                            self.camera_reckon.confirmed_transport();
                            super::super::vr_log::line(&format!("camera reckon: grab confirmed by N4N0's marks (hand {held:?})")); // i18n: not shown (diagnostics)
                        }
                    }
                } else {
                    looker.rest();
                }
                self.camera_keep_frame_time += validating.elapsed();
                // Readback, disc finding and the optical fit are on the reader. Measure the
                // overlay thread separately, including polls that did not deliver a picture.
                if self.camera_keep_interval.is_some_and(|t| now.duration_since(t) >= Duration::from_secs(2)) {
                    let (cost, n) = looker.cost();
                    let (ok, not, why) = std::mem::take(&mut self.camera_keep_tally);
                    let since = self.camera_keep_interval.replace(now).unwrap_or(now);
                    let frame_ms_s = std::mem::take(&mut self.camera_keep_frame_time).as_secs_f32() * 1000.0 / now.duration_since(since).as_secs_f32();
                    let why = why.or(self.camera_keeper.waiting_for_hand.then_some(rp::HANDS_UNRESOLVED));
                    super::super::vr_log::line(&format!("camera keeper: {ok} measures kept, {not} not ({why:?}), held {held:?}, head turning {:?}°/s, looks read in {:.0} ms and found in {:.1} ms ({n}), checks on the overlay {frame_ms_s:.2} ms/s, reading {looking}", self.camera_reposition.head_turning(), cost[0], cost[1])); // i18n: not shown (diagnostics)
                }
            }
            if !fresh { return frame.map(|f| self.reposition_eased(now, f)); }
            let validating = Instant::now();
            let decided = copy.map(|copy| self.camera_keeper.decide(&self.camera_reposition, now, &copy, unit, held));
            self.camera_keep_frame_time += validating.elapsed();
            if matches!(decided, Some(None)) && self.camera_keeper.confirmed == Some((now, rp::Method::Marks)) {
                if self.camera_reckon.pending_anchor().is_some() {
                    self.camera_reckon.put_marks(held, at, hands, self.camera_keeper.carrier);
                }
                if grab_only {
                    if let Some(v) = view { self.camera_keeper.grab_reader.aligned(v); }
                }
                marks_confirmed(&mut self.camera_measuring, &mut self.camera_resync);
            }

            if let Some((at, panel)) = self.camera_keeper.oriented.take() {
                self.camera_reposition.set_direction(at, panel);
            }
            if let Some(unit) = self.camera_keeper.measured_unit.take() {
                self.camera_reposition.width_measured(unit);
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
                if self.camera_grab_reposition {
                    self.camera_reckon.put_marks(held, room, hands, self.camera_keeper.carrier);
                } else {
                    self.camera_reckon.put(held, room, held.and_then(|h| hands[h]));
                }
                if grab_only && by == rp::Method::Marks {
                    if let Some(v) = view {
                        self.camera_keeper.grab_reader.aligned(rp::GrabView { held, copy: panel, unit: self.camera_reckon.unit(), ..v });
                    }
                }
                self.camera_resync.repositioned();
                self.camera_blend = None;
                self.camera_measuring.marks_placed();
                // Not shown yet at this opening (its marks awaited): they first appear where the marks put them, no ease from the guess.
                self.camera_reposition_ease = self.camera_measuring.shown_once.then(|| (now, super::camera_reckon::then(&super::camera_reckon::undone(&room), &at), rp::KEEP_EASE));
                super::super::vr_log::line(&format!("camera keeper: put back on VRChat's panel by {by:?}, {:.1} mm and {:.2}° off ({} puts){}", by_m * 1000.0, deg, self.camera_keeper.puts, if self.camera_measuring.shown_once { "" } else { ", before the tools showed at this opening" })); // i18n: not shown (diagnostics)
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

    /// Every 6th turn: SteamVR's pose as it said it for the moment of the previous check (asked with no prediction then), beside what its
    /// history says for that moment now and what it says for now ([`super::camera_reposition::Reposition::history_checked`]); the fill of
    /// stalled turns runs only once the history is seen to answer for the past. Not against the poses kept for the votes: those are dated
    /// at their prediction's target, and where SteamVR predicts no motion (turn14's sandbox controllers report no velocity) they lag that
    /// dating by the prediction (22 ms measured), which turned every check of a moving hand against a right history.
    fn camera_history_check(&mut self, steamvr: &vr::Client) {
        let devices = self.camera_history_devices;
        let ask = |seconds: f32| {
            let mut poses = [Pose::default(); MAX_DEVICES];
            steamvr.predicted_poses(Universe::Standing, seconds, &mut poses);
            let tracked = |d: Option<u32>| d.and_then(|d| poses.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            [tracked(Some(0)), tracked(devices[0]), tracked(devices[1])]
        };
        let now = Instant::now();
        let current = ask(0.0);
        let Some((at, then_said)) = self.camera_history_said.replace((now, current)) else { return };
        if now.saturating_duration_since(at) > Duration::from_millis(150) {
            return;
        }
        // Compare with the local linear and angular speed at the date being checked. Express the
        // 10 ms uncertainty as actual motion in those 10 ms on either side, also near a stop or reversal.
        let margin = Duration::from_millis(10);
        let past = ask(signed_s(at, Instant::now()));
        let around = [at - margin, at + margin].map(|t| ask(signed_s(t, Instant::now())));
        let was = self.camera_reposition.history_record();
        self.camera_reposition.history_checked(then_said, past, current, around);
        let record = self.camera_reposition.history_record();
        for (i, device) in ["head", "left hand", "right hand"].into_iter().enumerate() { // i18n: not shown (history diagnostic)
            if (record[i].0 >= 3) != (was[i].0 >= 3) {
                super::super::vr_log::line(&format!("camera reposition: {device} pose history {} ({:?} checks), [error mm, deg, allowed mm, deg] {:?}", if record[i].0 >= 3 { "trusted" } else { "untrusted" }, record[i], self.camera_reposition.history_delta[i])); // i18n: not shown (diagnostics)
            }
        }
    }

    /// The sandbox's proof that SteamVR's pose history answers for past moments (the fill of [`super::camera_reposition::Reposition::fill`]):
    /// every 20th turn, the poses this overlay kept at moments 0-500 ms back, beside what SteamVR's history says for the same moments, and
    /// what each ask cost. One line per moment in `camera-history.jsonl`.
    fn camera_history_probe(&mut self, steamvr: &vr::Client, now: Instant, ahead: Duration) {
        use super::camera_reposition::{apart_m, turned_deg};
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|role| steamvr.controller_index(role));
        let now_ns = orbiters_core::clock::now_ns();
        let mut lines = String::new();
        for age_ms in [0u64, 12, 25, 50, 75, 100, 130, 160, 200, 300, 500] {
            let Some(wanted) = (now + ahead).checked_sub(Duration::from_millis(age_ms)) else { continue };
            let Some((at, head, hands, speeds)) = self.camera_reposition.kept_before(wanted) else { continue };
            let mut past = [Pose::default(); MAX_DEVICES];
            let asked = Instant::now();
            steamvr.predicted_poses(Universe::Standing, signed_s(at, now), &mut past);
            let cost_us = asked.elapsed().as_secs_f32() * 1e6;
            let tracked = |d: Option<u32>| d.and_then(|d| past.get(d as usize)).filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
            let past_head = past[0].pose_is_valid.then_some(past[0].device_to_absolute);
            let past_hands = devices.map(tracked);
            let diff = |a: Option<Matrix34>, b: Option<Matrix34>| a.zip(b).map(|(a, b)| [apart_m(&a, &b) * 1000.0, turned_deg(&a, &b)]);
            let ns = if at >= now { now_ns.saturating_add(at.duration_since(now).as_nanos() as u64) } else { now_ns.saturating_sub(now.duration_since(at).as_nanos() as u64) };
            let line = serde_json::json!({
                "ns": now_ns, "at_ns": ns, "age_ms": age_ms, "back_s": signed_s(at, now), "cost_us": cost_us, "turn": self.camera_history_turns,
                "head_mm_deg": diff(Some(head), past_head), "hands_mm_deg": [diff(hands[0], past_hands[0]), diff(hands[1], past_hands[1])],
                "speeds_mps": speeds, "kept": { "head": head.m, "hands": hands.map(|h| h.map(|h| h.m)) },
                "past": { "head": past_head.map(|h| h.m), "hands": past_hands.map(|h| h.map(|h| h.m)) }, "filled": self.camera_reposition.filled(),
            });
            lines.push_str(&line.to_string());
            lines.push('\n');
        }
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(orbiters_core::paths::logs_dir().join("camera-history.jsonl")) {
            let _ = file.write_all(lines.as_bytes());
        }
    }

    /// A press's (or the keeper's) reader stops; it is joined once finished (or at teardown).
    /// The overlay paused (SteamVR's dashboard up, VRChat loading, the menus turned off or VRChat gone), even before the tools first showed (CT1):
    /// nothing of the camera is read or asked for until it is back. The press or reading under way ends, the keeper and the grab's verification
    /// are let go, the marks reader and the outline watch stop, and the marks are no longer asked of the avatar. A close said meanwhile is taken
    /// at once. The panel itself (where the camera lies, held or not) is kept: at the return it is read again ([`Measuring::resumed`]).
    fn camera_pause(&mut self, cx: &mut Cx<'_, '_>) {
        let reading = self.camera_keeping || self.camera_looker.is_some() || self.camera_reposition.is_measuring() || self.camera_watch.is_some();
        if reading || (!self.camera_paused && self.camera_reckon.opened()) {
            self.camera_grab_window = Default::default();
            self.camera_stereo_sighting = None;
            self.camera_reposition.cancel();
            self.camera_reposition_ease = None;
            self.camera_keeping = false;
            self.camera_keeper.clear();
            self.retire_looker();
            if self.camera_reckon.marks_control || self.camera_reckon.pending_anchor().is_some() {
                self.camera_reckon.end_verification();
            }
            if let Some(watch) = self.camera_watch.take() {
                watch.stop();
                self.camera_retired.push(watch);
            }
            self.camera_paused = self.camera_reckon.opened();
            if reading {
                super::super::vr_log::line("camera reckon: the overlay is paused: the camera's reading stops and the marks are no longer asked for"); // i18n: not shown (diagnostics)
            }
        }
        // VRChat's camera closed while paused: closed now, not at the return (and a new opening then is one).
        let camera = cx.snap.camera_open_said;
        if camera != Some(true) && self.camera_was == Some(true) {
            self.camera_was = camera;
            self.camera_reckon.clear();
            self.camera_resync = Default::default();
            self.camera_sighting = None;
            self.camera_measuring = Measuring::default();
            self.camera_drag = None;
            self.camera_lining = false;
            self.panels.end_line_up();
            self.camera_paused = false;
        }
        if let Some(status) = camera_marks_withdrawn(self.told.as_ref()) {
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
        }
    }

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
    fn camera_resync_turn(&mut self, frame: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &super::camera_reckon::Happened, prediction_s: f32) -> Option<Matrix34> {
        use super::camera_reckon::{camera_pose_since, Resynced};
        let now = Instant::now();
        let ahead = Duration::from_secs_f32(prediction_s.clamp(0.0, 0.1));
        let prediction = if self.camera_reckon.pending_anchor().is_some() {
            self.camera_reckon.search_aim(hands).or(frame)
        } else { frame };
        self.camera_resync.turn(now, prediction, hands, grips, happened);
        let mut done = Vec::new();
        if let Some((ns, pose, options)) = camera_pose_since(self.camera_pose_seen_ns) {
            self.camera_pose_seen_ns = ns;
            let consumed = orbiters_core::clock::now_ns();
            let received = now.checked_sub(Duration::from_nanos(consumed.saturating_sub(ns))).unwrap_or(now);
            crate::flight::push(crate::flight::Rec::CameraPose { t: consumed, received: ns, pose, smooth: options.smooth, level: options.level });
            self.camera_session.vrchat(now, received, pose, options.smooth, options.level);
            if self.camera_reckon.pending_anchor().is_some() && now.saturating_duration_since(received) < Duration::from_millis(90) {
                if let Some(predicted) = self.camera_resync.pickup_prediction_at(received, ahead) {
                    if self.camera_reckon.camera_motion_options(received, pose, predicted, self.camera_resync.world.as_ref().map(|w| w.scale), options) {
                        super::super::vr_log::line(&format!("camera reckon: grab confirmed by VRChat's camera pose (hand {:?}, smooth {:?}, level {:?})", self.camera_reckon.held_hand(), options.smooth, options.level)); // i18n: not shown (diagnostics)
                    }
                }
            }
            if !self.camera_reckon.marks_control {
                done.extend(self.camera_resync.heard(received, pose, options, &mut self.camera_reckon));
            }
        }
        if self.camera_reckon.marks_control { return frame; }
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
            self.camera_session.event(now, name, by, hand);
        }
        self.camera_session.world(now, self.camera_resync.world.as_ref());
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
                    super::super::vr_log::line(&format!("camera resync: VRChat's world learnt ({:.1} mm residual); the copy is {:?} mm from VRChat's panel in its frame", residual_m * 1000.0, offset.map(|v| (v * 1000.0).round()))); // i18n: not shown (diagnostics)
                    if self.camera_resync.apply_learnt_offset(offset, self.camera_measuring.by_person) {
                        self.camera_reckon.shift(offset, None);
                        self.keep_measured_camera_fit();
                        moved = true;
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
        let left = self.camera_blend.map(|(at, by)| (1.0 - now.saturating_duration_since(at).as_secs_f32() / CAMERA_BLEND.as_secs_f32(), by));
        match (now_frame, left) {
            (Some(mut f), Some((share, by))) if share > 0.0 => {
                for i in 0..3 {
                    f.m[i][3] += by[i] * share;
                }
                Some(f)
            }
            _ => {
                self.camera_blend = None;
                now_frame
            }
        }
    }

    /// Each new sighting with both eyes measures how far VRChat's panel is from where the reckoning has it, lying or held (batch 1129 J); two that
    /// agree correct it, and the opening they imply is kept for the next openings of the avatar worn. Not while the person lines it up; over what
    /// the person lined up only compared (round 2: theirs wins until they reset it), and an opening where it is off is counted for Settings.
    fn camera_measure(&mut self) {
        let Some(seen) = self.camera_stereo_sighting.take() else { return };
        let m = &self.camera_measuring;
        if self.camera_reckon.marks_control || !m.reads_outline(seen.at, self.camera_lining, self.camera_resync.on_marks()) {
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
                self.camera_measuring.outline_placed();
                self.keep_measured_camera_fit();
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

    /// Keep the fit measured from the camera picture for this avatar's next openings.
    fn keep_measured_camera_fit(&mut self) -> super::panels::LineUpResult {
        let candidate = match self.camera_reckon.line_up_candidate() {
            Ok(candidate) => candidate,
            Err(reason) => {
                super::super::vr_log::line(&format!("camera reckon: {reason:?}, adjustment {:?}", self.camera_reckon.adjustment())); // i18n: not shown (diagnostics)
                return reason;
            }
        };
        Self::save_camera_fit(self.camera_measuring.avatar.as_deref(), candidate, false)
    }

    fn save_camera_fit(avatar: Option<&str>, candidate: Option<super::camera_reckon::Fit>, by_person: bool) -> super::panels::LineUpResult {
        use super::{camera_reckon::Fits, panels::LineUpResult};
        let Some(mut fit) = candidate else { return LineUpResult::ThisOpeningOnly };
        if by_person && avatar.is_none() {
            return LineUpResult::ThisOpeningOnly;
        }
        fit.by_person = by_person;
        let mut fits = Fits::load();
        fits.keep(avatar, fit);
        if !fits.save() {
            return LineUpResult::NotSavedWriteFailed;
        }
        super::super::vr_log::line(&format!("camera reckon: kept for {avatar:?}: {fit:?}")); // i18n: not shown (diagnostics)
        LineUpResult::Saved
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
        // Our Record tile, as seen in the eye, times the compositor (camera_track's clock). Batch 1206: in a headset it is behind the timer's "…"
        // (not in Enzo's drawing), so the clock is only read while a Record tile shows; without it the follow pairs looks with the hands now.
        let record_up=self.panels.all().any(|p| p.zone==Zone::CameraRecord && p.shown);
        let record_hint=self.camera_follow.panel_in_hands(scene_hands).filter(|_| record_up).and_then(|(frame,unit)| {
            let mut placed=zones::in_units(Zone::CameraRecord);
            if self.camera_side==camera_track::Side::Right {placed=placed.mirrored();}
            camera_column_out(std::slice::from_mut(&mut placed),self.camera_clearance,self.camera_side==camera_track::Side::Right,false);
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
                    self.camera_stereo_at=Some(seen.at);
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
        if self.camera_search.active(now) && !self.camera_search.confirm(now, self.camera_stereo_at, self.camera_follow.settled()) {
            return None;
        }
        if self.camera_looks < CAMERA_LOOKS_TO_SHOW {
            return None;
        }
        placed.map(|(frame, unit)| {
            self.camera_follow.record_submission(frame,unit,Instant::now());
            publish_camera_panel(&frame, unit);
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

/// Which hands' triggers read from the set that takes them this turn: the set SteamVR acknowledged (`acknowledged`), but if this turn's input
/// update failed, the hands asked to be taken (`asked`), as nightly.10 read them. A failed update says nothing of the trigger: read as not
/// taken, a hand held on a Quick Menu slider fell back to its unblocked level (false under the binding that takes it), which committed the
/// slider while still held, and the next good read was a second press (Astra, camera-layout-8 2; 6b40321b). The read itself keeps its last
/// state for a while when it cannot be made (`actions::trigger_reading`).
fn trigger_read_from(input_read: bool, acknowledged: [bool; 2], asked: [bool; 2]) -> [bool; 2] {
    if input_read { acknowledged } else { asked }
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

/// What the pointer's routing keeps from turn to turn ([`route_pointer`]).
struct PointerState<'a> {
    camera_triggers: &'a mut [super::block::CameraTrigger; 2],
    block: &'a mut super::block::Block,
    /// Each hand's press a panel other than the camera's took, until that hand's own read says it let go.
    panel_press: &'a mut [bool; 2],
    active: Option<usize>,
    trigger_was: [bool; 2],
}

/// What [`route_pointer`] decided this turn.
struct PointerTurn {
    blocked: [bool; 2],
    press_allowed: [bool; 2],
    /// Each hand's trigger last turn, as this turn's press and let-go edges are read from.
    was: [bool; 2],
    active: Option<usize>,
    let_go: Option<usize>,
}

/// A press the pointer dispatched (`zone`: where it was): one off the camera's parts is that panel's until let go ([`route_pointer`]).
fn note_press(panel_press: &mut [bool; 2], hand: usize, zone: Option<Zone>) {
    panel_press[hand] = zone.is_some_and(|zone| !Zone::CAMERA.contains(&zone));
}

/// One turn of the hands' triggers after the hits: the panels' block, the camera's own routing for hands near its parts
/// ([`super::block::route_camera_triggers`]), and the pointer with its let-go. `triggers` comes in as the panels' read and goes out as the
/// press levels the pointer sees. `near_camera`: each hand's laser on a camera part (or its squeeze waiting).
///
/// A press a panel other than the camera's took stays that panel's until this hand's own read says let go: a laser held from it across a
/// camera part neither takes it into the camera's routing (which read it as the game's, dropped the block and let the pointer see a let-go on
/// leaving into empty space, committing a held Quick Menu slider early: Astra, camera-layout-8 verify A.2) nor drops its block.
fn route_pointer(
    state: PointerState<'_>, on: [bool; 2], near_camera: [bool; 2], triggers: &mut [bool; 2], aim: impl Fn(usize) -> (bool, bool),
    active_block: [bool; 2], readings: [Option<super::block::TriggerSample>; 2],
    update: impl FnMut([bool; 2]) -> [Option<super::block::TriggerSample>; 2],
) -> PointerTurn {
    let PointerState { camera_triggers, block, panel_press, active, trigger_was } = state;
    for h in 0..2 {
        if !triggers[h] {
            panel_press[h] = false;
        }
    }
    let mut press_allowed = block.blocked();
    let camera_input: [bool; 2] = std::array::from_fn(|h| {
        !panel_press[h] && (near_camera[h] || camera_triggers[h].held() || camera_triggers[h].reserved())
    });
    // A panel's press ends at that hand's up wherever it is read (Astra, camera-layout-9 verify 2): in this turn's sample, in a resample the
    // other hand's handover makes, or as a changed down under the same block (the up between went unread). Its release is delivered once, now,
    // and the camera's reader sees the up, so a dated down on its parts next is that hand's new press, not the panel's hold.
    let owned: [bool; 2] = std::array::from_fn(|h| panel_press[h] && triggers[h]);
    let mut ended: [Option<super::block::TriggerSample>; 2] =
        std::array::from_fn(|h| readings[h].filter(|s| owned[h] && (!s.down || s.changed_after_block)));
    let mut update = update;
    let update = |wanted: [bool; 2]| {
        let read = update(wanted);
        for h in 0..2 {
            if let Some(s) = read[h].filter(|s| owned[h] && !s.down) {
                ended[h].get_or_insert(s);
            }
        }
        read
    };
    let mut blocked = block.step(std::array::from_fn(|h| HandNow { on_panel: on[h], trigger: triggers[h] }), true);
    if camera_input.contains(&true) {
        let edges = super::block::route_camera_triggers(camera_triggers, camera_input, aim, active_block, &mut blocked, readings, update);
        for h in 0..2 {
            if camera_input[h] {
                (triggers[h], press_allowed[h]) = edges[h];
                block.set(h, blocked[h]);
            }
        }
    }
    for h in 0..2 {
        if let Some(seen) = ended[h] {
            triggers[h] = false;
            panel_press[h] = false;
            camera_triggers[h].read(false, Some(super::block::TriggerSample { down: false, ..seen }));
        }
    }
    // A hand that lets go off every part is the pointer until its up is delivered, where it last was (OVERLAY-25: a slider stayed held). A
    // release and a new protected down can both be observed during a handover: the classified edge counts even if last turn ended held.
    let was = std::array::from_fn(|h| trigger_was[h] && !(camera_input[h] && press_allowed[h]));
    let pointing = std::array::from_fn(|h| triggers[h] && !(camera_triggers[h].held() && !camera_triggers[h].captured()));
    let (active, let_go) = pointer_hand(active, on, pointing, was, press_allowed);
    PointerTurn { blocked, press_allowed, was, active, let_go }
}

/// The pointer's hand this turn from last turn's (`active`), which hands' lasers meet a part (`on`), their triggers now and
/// last turn; and the hand that was the pointer and lets go now off every part, whose up is delivered before another hand
/// takes the pointer (else its release was never seen, OVERLAY-25).
///
/// The other hand pulling its trigger on a part while the pointer's hand holds nothing takes the pointer, and its press is the
/// one delivered (OVL2-1: it was blocked from VRChat and given to nobody). `blocked`: the hands blocked before this turn, as a
/// press must have begun blocked. A hand mid-press is never left.
fn pointer_hand(active: Option<usize>, on: [bool; 2], triggers: [bool; 2], was: [bool; 2], blocked: [bool; 2]) -> (Option<usize>, Option<usize>) {
    if active.is_none() {
        if let Some(hand) = [1, 0].into_iter().find(|&h| on[h] && triggers[h] && !was[h] && blocked[h]) {
            return (Some(hand), None);
        }
    }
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
    transform: Told<Matrix34>,
    shown: Told<bool>,
}

/// What each part's overlay was last told, by part. An overlay made anew (a new handle for the part, or one given back and made
/// again, `forget`) starts with nothing told, so everything is told to it.
#[derive(Default)]
struct Sent(HashMap<Zone, Sent1>);

impl Sent {
    /// The page is part of its back's texture, never an overlay of its own.
    fn accepts_input(&self, zone: Zone) -> bool {
        let surface = if zone == Zone::Takeover { Zone::SheetBack } else { zone };
        self.0.get(&surface).is_some_and(|s| s.handle != 0 && s.shown.0 == Some(true)
            && s.alpha.0.is_some_and(|a| a > 0.) && s.width.0.is_some_and(|w| w > 0.) && s.transform.0.is_some())
    }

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

/// Keep the submitted pose and physical width through the down frame. The laser
/// is fresh and may select any chip at this pose. Sampling the next spring step
/// before SteamVR has shown it magnifies a 2 mm depth change at grazing angles.
fn submitted_on_edge(quad: &mut Quad, place: &mut Placing, sent: Option<&Sent1>) {
    let shown = presented_camera_quad(*quad, sent, true);
    if shown.width > 0. {
        *quad = shown;
        *place = Placing::At(shown.transform);
    }
}

/// Geometry SteamVR acknowledged for the visible overlay. Both the laser and
/// the parts feed read this, including while the next texture is being painted.
fn presented_camera_quad(mut q: Quad, sent: Option<&Sent1>, available: bool) -> Quad {
    if let Some(s) = sent.filter(|s| available && s.shown.0 == Some(true) && s.alpha.0.is_some_and(|a| a > 0.)) {
        if let (Some(at), Some(width)) = (s.transform.0, s.width.0) {
            if q.width > 0. && width > 0. {
                q.height *= width / q.width;
                q.width = width;
                q.transform = at;
                return q;
            }
        }
    }
    q.width = 0.;
    q.height = 0.;
    q
}

// Update the pose of an already-visible control before sampling its hover.
// On a down the caller has retained its submitted pose. Later painting reads
// this same geometry; unchanged width/transform calls are coalesced by Told.
fn camera_input_quad(tell: &dyn Tell, q: Quad, place: &Placing, sent: Option<&mut Sent1>, available: bool) -> Quad {
    if let Some(s) = sent {
        if available && s.shown.0 == Some(true) {
            let at = match place { Placing::At(at) => *at, Placing::Room => q.transform };
            s.geometry(tell,q.width,at);
        }
        presented_camera_quad(q,Some(s),available)
    } else {
        presented_camera_quad(q,None,false)
    }
}

impl Sent1 {
    fn geometry(&mut self, tell: &dyn Tell, width: f32, at: Matrix34) {
        self.width.send(width, |w| tell.width(self.handle,w));
        self.transform.send(at, |m| tell.transform(self.handle,&m));
    }
}

/// What a part's overlay is to be this turn: hidden, or shown that wide, there, that opaque.
#[derive(Clone, Copy, Debug)]
enum Wanted {
    Hidden,
    Shown { width: f32, transform: Matrix34, alpha: f32 },
}

/// What [`tell_part`] says to SteamVR: [`vr::Overlay`], or a recorder in tests.
trait Tell {
    fn show(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn hide(&self, handle: vr::OverlayHandle) -> Result<(), i32>;
    fn width(&self, handle: vr::OverlayHandle, width: f32) -> Result<(), i32>;
    fn transform(&self, handle: vr::OverlayHandle, transform: &Matrix34) -> Result<(), i32>;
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
    fn transform(&self, handle: vr::OverlayHandle, transform: &Matrix34) -> Result<(), i32> {
        self.set_transform_absolute(handle, transform)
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
        Wanted::Shown { width, transform, alpha } => {
            told.geometry(tell,width,transform);
            told.alpha.send(alpha, |a| tell.alpha(handle, a));
            told.shown.send(true, |_| tell.show(handle))
        }
    }
}

/// A picture of part `zone` was handed to SteamVR this turn, if it took it (`shown`): the usage records count what reached SteamVR, never a hand-over
/// it refused or one with no overlay to take it (review of nightly.64, R7: all four ways counted before they knew, and the records said menus were drawn
/// with no panel of ours to be seen).
fn count_handed(handed: &mut HashMap<Zone, u32>, zone: Zone, shown: bool) {
    if shown {
        *handed.entry(zone).or_default() += 1;
    }
}

/// Whether an overlay of ours is up: one SteamVR took the show of, and was not told to hide since. VRChat's own menu, or a part whose show it
/// refused, is not (R7: what the records called "menu panels up" was the list of what a capture must not cover, VRChat's menu with it).
fn ours_up(sent: &Sent) -> bool {
    sent.0.values().any(|told| told.handle != 0 && told.shown.0 == Some(true))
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

    /// Drops CPU pixel staging buffers once menus stay closed so idle RAM stays near zero.
    pub(super) fn release(&mut self) {
        self.pixels = Vec::new();
        self.complete_pixels = None;
        self.under = Vec::new();
        self.over = Vec::new();
        self.px = [0, 0];
        self.page_px = [0, 0];
        self.page = false;
        self.holds = 0;
        self.changed = None;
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
    /// The pictures each part handed SteamVR since the performance record last took them ([`OrbitVr::take_drawn`]).
    handed: HashMap<Zone, u32>,
    tune: Tune,
    tune_seen: Option<std::time::SystemTime>,
    tune_read: Instant,
    wheel_fractions: [Option<f32>; 2],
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
    /// The place of the last of VRChat's moves of the player taken from its log ([`orbiters_core::vrchat_log::PlayerMove::n`]).
    moves_seen: Option<u64>,
    aligning: Option<Aligning>,
    /// Each part on its spring.
    jelly: HashMap<Zone, Jelly>,
    /// The camera's buttons, each on a spring of its own (batch 1206); the plane of VRChat's camera while its tools are up (alone, or beside the
    /// Quick Menu); where the tools floated last turn (a change starts their springs anew).
    camera_jelly: HashMap<Zone, Jelly>,
    /// A laser on the cluster: its springs held, the pointed round button lifted (batch 1207).
    camera_aimed: Aimed,
    /// The cluster's part each hand pointed at last frame: it stays pointed a little past its cell (one logical unit of boundary hysteresis).
    cluster_held: [Option<(Zone, super::Action)>; 2],
    camera_plane_now: Option<Plane>,
    camera_tools_were: Option<orbiters_core::settings::CameraToolsOn>,
    /// Where each part floating with the camera's tools was seen last turn, and their flights to where the tools float now ([`Flight`]).
    camera_parts_seen: HashMap<Zone, Matrix34>,
    camera_flights: HashMap<Zone, Flight>,
    /// The hand holding the menu, smoothed; when this began, for the springs' changing characters; whether this asked for a capture in 3D, which goes when the menu goes; whether the camera
    /// was open.
    smooth: Option<(usize, Smooth)>,
    born: Instant,
    showed_view: bool,
    camera_was: Option<bool>,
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
    /// The page the standalone menu opens on, when not All tools (the hand player's YouTube, batch 1216).
    standalone_page: Option<orbiters_n4n0_core::menu::Target>,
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
    /// A real session's record of the camera's copy (dev builds: `camera_session`).
    camera_session: super::camera_session::Recorder,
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
    camera_keep_offered: bool,
    /// The overlay was paused with the camera's reading stopped ([`OrbitVr::camera_pause`]): at its return the panel is read again (CT1).
    camera_paused: bool,
    /// Settings › Reposition on grab (`OrbitSettings::camera_grab_reposition`): a grip that picks VRChat's camera up re-aligns the tools on it.
    camera_grab_reposition: bool,
    camera_grab_window: super::camera_reposition::GrabWindow,
    /// The sandbox's lab wants keeping as if Translate were on (debug builds in the VR sandbox only).
    camera_keep_lab: bool,
    /// The keeper's measures since its last line: kept, not, and the last reason why not.
    camera_keep_tally: (u32, u32, Option<&'static str>),
    /// The press under way's flight record ([`rp::PressTrace`]), written when it ends.
    camera_press_trace: Option<super::camera_reposition::PressTrace>,
    /// The sandbox's history probe ([`Self::camera_history_probe`]): turns counted; and the lab's stall of the overlay (ms, every so many turns).
    camera_history_turns: u32,
    camera_history_devices: [Option<u32>; 2],
    /// The hand player in the headset (batch 1214).
    hand: hand_screen::HandScreen,
    /// The hand players of the people around, followed (batch 1214, step 4).
    hand_watch: hand_watch::HandWatch,
    /// The eye's reader for both.
    hand_eyes: hand_eyes::Eyes,
    /// The hand player was open, or one around followed, at the last turn (one more turn after puts their lasers and their
    /// trigger block away).
    hand_beams: bool,
    /// A laser was drawn on one of them at the last turn (the next one without puts it away).
    hand_lasers_on: bool,
    camera_lab_stall: Option<[u32; 2]>,
    /// SteamVR's head and hands as it said them, unpredicted, at the last history check, and when.
    camera_history_said: Option<(Instant, [Option<Matrix34>; 3])>,
    /// What VRChat's tree said of the marks (`Snapshot::worn_marks`), for the log.
    camera_worn_marks_said: Option<bool>,
    /// The avatar worn when last looked (another one forgets the camera's way up).
    camera_avatar_seen: Option<String>,
    /// VRChat's camera mask Local User (`Snapshot::camera_local_user`): off, a press says to turn it on.
    camera_local_user: Option<bool>,
    /// Keeping now: its reader is `camera_looker`, its measures `camera_keeper`.
    camera_keeping: bool,
    camera_keeper: super::camera_reposition::Keeper,
    /// A 3D picture or a recording runs or counts down: no press, no marks asked for (the kit draws none into what it records).
    camera_capture_busy: bool,
    shutter: Shutter,
    camera_roll: CameraRoll,
    /// What kept every panel of ours off at the last turn, as last logged (batch 1207: a sandbox turn showed nothing and no line said why).
    gate_said: Option<[bool; 6]>,
    /// `camera-follow` asked for a burst measure ([`OrbitVr::ask_camera_measure`]), taken at the next turn.
    camera_burst_wanted: bool,
    /// Every press's and burst's result since `camera-follow` last took them ([`OrbitVr::take_camera_measures`]); at most the last 16.
    camera_measures: Vec<super::camera_reposition::Measure>,
    camera_keep_frame_time: Duration,
    camera_keep_interval: Option<Instant>,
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
    before_line_up: Option<([f32; 3], f32)>,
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
    /// Clicks VRChat gets beside the hand of its Quick Menu (or of the last press), whatever is taken as open: a Respawn's evidence when its laser
    /// was on that menu's panel ([`MenuButtons::quick_menu_activated`]).
    menu_clicks: super::qm_buttons::ClickWatch,
    qm_check: super::qm_buttons::QmCheck,
    wheel_check: super::qm_buttons::WheelCheck,
    camera_search: CameraSearch,
    qm_sight: Option<super::qm_buttons::Sight>,
    headset_worn: bool,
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
    /// When the camera's buttons' places were last written to the log, and whether a flight was under way then.
    camera_parts_said: super::super::vr_log::Every,
    camera_flying_said: bool,
    last_turn: Instant,
    instance: Option<String>,
    told: Option<OrbitStatus>,
    /// Where the hands last pointed.
    pointers: LaserHold,
    camera_triggers: [super::block::CameraTrigger; 2],
    /// Each hand's press a panel other than the camera's took, until that hand's own read says let go ([`route_pointer`]).
    panel_press: [bool; 2],
    trigger_owner: [Option<Zone>; 2],
    camera_squeezes: [chip_squeeze::Squeeze; 2],
    overrides_asked: bool,
    /// The hand whose laser moves the pointer.
    active: Option<usize>,
    last_shown: bool,
    /// The sheet as one picture: its back with its head, its page on it.
    sheet: SheetPicture,
    /// The sheet's last picture was not taken by SteamVR: its controls are not pressable until one is.
    sheet_unshown: bool,
    /// Hardware D3D11 sheet renderer bound to `Presenter`'s device (identified by raw COM pointer) so sheets
    /// render directly into SteamVR's double-buffered texture without CPU rasterization or PCIe uploads.
    #[cfg(windows)]
    gpu_sheet: Option<(usize, super::gpu_sheet::GpuSheetRenderer)>,
    #[cfg(windows)]
    gpu_sheet_failed: bool,
    /// The sheet went the GPU's way last turn.
    #[cfg(windows)]
    gpu_sheet_used: bool,
    /// When all menus/sheets/camera tools last closed, and whether idle VRAM/RAM eviction has run for this closed stretch.
    menus_closed_since: Option<Instant>,
    idle_evicted: bool,
}

impl Drop for OrbitVr {
    fn drop(&mut self) {
        // Teardown owns this OrbitVr while borrowing the live SteamVR Client. Normal camera
        // closing only retires readers; shutdown joins before Client::drop cleans its interfaces.
        if let Some(watch) = self.camera_watch.as_mut() { watch.finish(); }
        for watch in &mut self.camera_retired { watch.finish(); }
        if let Some(looker) = self.camera_looker.as_mut() { looker.finish(); }
        for looker in &mut self.camera_lookers_retired { looker.finish(); }
        self.hand_eyes.finish();
    }
}

impl OrbitVr {
    pub fn new(overlay: &vr::Overlay, key: &str, backend: Ctl) -> anyhow::Result<Self> {
        let now = Instant::now();
        Ok(Self {
            key: format!("{key}.orbit"),
            panels: Panels::new(backend, 2.0, true).with_page_worker(),
            handed: Default::default(),
            tune: Tune::read().unwrap_or_default(),
            tune_seen: None,
            tune_read: now,
            wheel_fractions: action_menu_sizes(),
            hold_opens_wheel: true,
            rule_noted: None,
            double_tap: false,
            camera_said_off: None,
            main_menu_changes: None,
            moves_seen: None,
            aligning: None,
            jelly: HashMap::new(),
            camera_jelly: HashMap::new(),
            camera_aimed: Aimed::default(),
            cluster_held: [None; 2],
            camera_plane_now: None,
            camera_tools_were: None,
            camera_parts_seen: HashMap::new(),
            camera_flights: HashMap::new(),
            smooth: None,
            born: now,
            showed_view: false,
            camera_was: None,
            buttons: MenuButtons::default(),
            noted: Noted::default(),
            block: Block::default(),
            grip_block: Block::default(),
            grip_was: [false; 2],
            standalone: Default::default(),
            standalone_ask: None,
            standalone_page: None,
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
            pointers: LaserHold::default(),
            camera_triggers: Default::default(),
            panel_press: [false; 2],
            trigger_owner: [None; 2],
            camera_squeezes: Default::default(),
            camera_follow: Default::default(),
            camera_reopen: Default::default(),
            camera_reckon: Default::default(),
            camera_resync: Default::default(),
            camera_resync_unlearnt_said: 0,
            camera_pose_seen_ns: 0,
            camera_session: super::camera_session::Recorder::for_app(),
            camera_blend: None,
            camera_reposition: Default::default(),
            camera_looker: None,
            camera_lookers_retired: Vec::new(),
            camera_reposition_ease: None,
            camera_reposition_cost: None,
            camera_looker_retry: (None, Duration::ZERO),
            camera_worn_marks: false,
            camera_keep_wanted: false,
            camera_keep_offered: false,
            camera_paused: false,
            camera_grab_reposition: false,
            camera_grab_window: Default::default(),
            camera_keep_lab: false,
            camera_keep_tally: (0, 0, None),
            camera_press_trace: None,
            camera_history_turns: 0,
            camera_history_devices: [None; 2],
            hand: hand_screen::HandScreen::new(),
            hand_watch: hand_watch::HandWatch::new(),
            hand_eyes: hand_eyes::Eyes::new(),
            hand_beams: false,
            hand_lasers_on: false,
            camera_lab_stall: None,
            camera_history_said: None,
            camera_worn_marks_said: None,
            camera_avatar_seen: None,
            camera_local_user: None,
            camera_capture_busy: false,
            shutter: Default::default(),
            camera_roll: Default::default(),
            gate_said: None,
            camera_burst_wanted: false,
            camera_measures: Vec::new(),
            camera_keeping: false,
            camera_keeper: Default::default(),
            camera_keep_frame_time: Duration::ZERO,
            camera_keep_interval: None,
            camera_world_moved_seen_ns: 0,
            camera_grab_clicks: None,
            camera_grips: Default::default(),
            camera_reckon_logged: Default::default(),
            camera_sighting: None,
            camera_stereo_sighting: None,
            camera_measuring: Measuring::default(),
            camera_drag: None,
            camera_lining: false,
            before_line_up: None,
            camera_fits_seen: None,
            camera_fits_looked: Default::default(),
            camera_epoch: now,
            camera_side: Default::default(),
            hole_logged: Default::default(),
            moments: Default::default(),
            qm_clicks: Default::default(),
            menu_clicks: Default::default(),
            qm_check: Default::default(),
            wheel_check: Default::default(),
            camera_search: Default::default(),
            qm_sight: None,
            headset_worn: true,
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
            camera_parts_said: Default::default(),
            camera_flying_said: false,
            last_turn: now,
            instance: None,
            told: None,
            overrides_asked: false,
            active: None,
            last_shown: false,
            sheet: SheetPicture::default(),
            sheet_unshown: false,
            #[cfg(windows)]
            gpu_sheet: None,
            #[cfg(windows)]
            gpu_sheet_failed: false,
            #[cfg(windows)]
            gpu_sheet_used: false,
            menus_closed_since: None,
            idle_evicted: false,
        })
    }

    /// Once menus stay closed for `IDLE_EVICT`, drops rested panels, sheet caches, hidden SteamVR overlay handles +
    /// D3D11 textures, and GPU sheet texture banks so idle VR RAM/VRAM drops near zero.
    fn maybe_evict_idle(&mut self, cx: &mut Cx<'_, '_>, now: Instant) {
        const IDLE_EVICT: Duration = Duration::from_secs(20);
        if self.idle_evicted {
            return;
        }
        let since = *self.menus_closed_since.get_or_insert(now);
        if now.saturating_duration_since(since) < IDLE_EVICT {
            return;
        }
        self.idle_evicted = true;
        self.panels.evict_idle_caches(cx.world_status.small || cx.world_status.shown);
        self.give_back_hidden(cx.overlay, cx.presenter);
        #[cfg(windows)]
        if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
            gpu.clear_all_textures();
        }
        self.sheet.release();
        cx.presenter.trim();
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        for handle in self.handles.values() {
            let _ = overlay.destroy(*handle);
        }
        self.lasers.destroy(overlay);
        self.hand.destroy(overlay);
        self.hand_watch.destroy(overlay);
    }

    /// SteamVR's overlay slots are all taken and the 3D view needs some: the overlays of the parts not up now go back (the wheel's, the
    /// camera's, a page's, while they are away). Says how many.
    /// The camera's parts not up give their SteamVR slots back at once (batch 1206: the cluster has more parts than the column had, and with the
    /// Quick Menu's beside it more are up together; slots all taken made tools invisible before, `slots.rs`). Each is made again when it shows.
    /// With both hands' rings off in Settings (batch 1210), the wheel's parts not up give theirs back too: they never show again until a ring is on.
    fn give_back_camera_parts(&mut self, cx: &mut Cx<'_, '_>, up: &[Zone]) {
        let rings_off = !cx.snap.settings.orbit.around_wheel_in_vr();
        for zone in parts_to_give_back(&self.handles, up, rings_off) {
            if let Some(h) = self.handles.remove(&zone) {
                let _ = cx.overlay.destroy(h);
                cx.presenter.forget(h);
                self.sent.forget(h);
            }
        }
    }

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
            #[cfg(target_os = "macos")]
            recording_windows: None,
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

    /// Losing proximity dismisses our own controls. It says nothing about a
    /// Quick Menu or its confirmation dialog in VRChat. Keep tracking that
    /// menu until a press, a world change or a new look says it closed.
    pub fn headset(&mut self, worn: bool) {
        if self.headset_worn == worn { return; }
        self.headset_worn = worn;
        super::super::vr_log::line(&format!("headset worn={worn}, menu={:?}, main={}", self.buttons.open(), self.buttons.main_menu())); // i18n: not shown (headset diagnostics)
        if !worn { self.standalone.close(); }
        self.buttons.headset_change(worn, &mut self.qm_check, Instant::now());
    }

    /// The wrist's N4N0 button, N4N0's menu button or the service's request: the standalone menu toggles or opens at the next turn.
    pub fn ask_standalone(&mut self, ask: super::standalone::Ask) {
        self.standalone_ask = Some(ask);
    }

    /// The standalone menu is up.
    pub fn standalone_open(&self) -> bool {
        self.standalone.is_open()
    }

    /// True while a sheet list, tab pill slide, or panel appear spring is actively animating.
    pub fn animating(&self) -> bool {
        self.panels.animating()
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

    /// Whether the camera scanner is active for this turn.
    pub fn qr_scanning(&self) -> bool {
        self.panels.facts.camera.qr != super::panels::CameraQr::Off
    }

    /// What was drawn since the last take, for the performance record: the egui passes of the parts and pages, and each part that handed SteamVR a
    /// new picture with how many. Both nothing while what shows is at rest.
    /// Whether an overlay of ours is up now, as SteamVR took it ([`ours_up`]).
    pub fn ours_up(&self) -> bool {
        ours_up(&self.sent)
    }

    pub fn take_drawn(&mut self) -> (u64, Vec<(String, u32)>) {
        let mut zones: Vec<(String, u32)> = std::mem::take(&mut self.handed).into_iter().map(|(zone, n)| (format!("{zone:?}"), n)).collect();
        zones.sort();
        (self.panels.drawn.take(), zones)
    }

    /// The page painter panicked too often: the session is to end (verify2).
    pub fn painter_failed(&self) -> bool {
        self.panels.stage.painter.fatal()
    }

    pub(crate) fn input_reconnected(&mut self) {
        // A release belonging to the previous runtime must never open the Quick Menu.
        self.buttons = MenuButtons::default();
    }

    pub fn update(&mut self, cx: Cx<'_, '_>) -> Turn {
        let camera_opened=cx.snap.camera_open_said==Some(true) && self.camera_was!=Some(true);
        let held=cx.world_status.small_taken;
        let social = |vr: &Self| vr.last_shown && vr.panels.facts.sheet == Some(super::panels::Sheet::Social);
        let was_social = social(self);
        let before = (self.last_shown, self.panels.open_menu(), self.standalone.is_open(), self.buttons.open(), self.buttons.main_menu());
        let focus = (cx.in_game, cx.dashboard, self.headset_worn);
        let input = (cx.input_read, cx.actions.triggers(), self.block.blocked(), cx.actions.sticks_taken());
        let (walk, scroll) = menu_sticks(cx.snap.settings.walk_boost.hand);
        self.noted.menu_axes = [None; 2];
        let mut turn=self.update_inner(cx, walk, scroll);
        let after = (self.last_shown, self.panels.open_menu(), self.standalone.is_open(), self.buttons.open(), self.buttons.main_menu());
        if before != after {
            crate::mismatch::menu_event(&format!(
                "VR menu {before:?} -> {after:?} game/dashboard/worn {focus:?} down(L,R) {:?} hand {:?} age_ms {:?} {}", // i18n: not shown (diagnostics)
                self.buttons.down, self.buttons.last, self.buttons.began.map(|t| t.elapsed().as_millis()), self.buttons.why()
            ));
        }
        if was_social != social(self) && !cfg!(test) {
            // Distinguish a disappearing sheet from a dead process without logging a friend, world or message.
            super::super::vr_log::append("overlay-exits.log", Some(super::super::vr_log::ROTATE_AT),
                format!("{} Social visible={} panels={} sheet={:?} painter_failed={} menu={:?}->{:?} game/dashboard/worn={focus:?} read/triggers/blocked/taken={input:?} walk={walk} scroll={scroll} axesLR={:?} menu_downLR={:?} last_press_ms={:?} last_menu_reason={}\n", // i18n: not shown (local exit journal)
                    orbiters_core::now_utc_iso(), social(self), self.last_shown, self.panels.facts.sheet, self.painter_failed(),
                    before.3, after.3, self.noted.menu_axes, self.buttons.down, self.buttons.began.map(|t| t.elapsed().as_millis()), self.buttons.why()));
        }
        if camera_opened { camera_takeover_view(&mut turn,&mut self.showed_view,held); }
        turn
    }

    // Run once per turn after resolving the menus. The session, including its
    // end notification, still advances behind a dialog or while unworn.
    fn hand_players(&mut self, cx: &mut Cx<'_, '_>, menus: bool) {
        let mut aims: Vec<hand_eyes::Aim> = self.hand.aim(cx.snap).into_iter().collect();
        if !self.hand.open() {
            // Other broadcasts cannot play while ours is open. Do not keep
            // reading the game at video rate just because one is listed.
            aims.extend(self.hand_watch.aims(cx.snap));
        }
        self.hand_eyes.turn(cx, &aims, self.tune.camera_window_share, self.tune.camera_window_moved, !self.hand.open());
        let around = cx.snap.n4n0.around.as_ref().is_some_and(|a| !a.nearby.is_empty());
        if self.hand.open() || self.hand_beams || around || self.hand_watch.active() {
            let key = self.key.clone();
            // SteamVR cannot put a texture behind a dialog drawn in the game.
            let view = hand_screen::View::current(self.headset_worn, &self.buttons, menus, cx.dashboard);
            let menus_up = !view.clear();
            let ours = self.hand.open();
            let mine = self.hand.turn(cx, &key, &self.hand_eyes, view);
            let theirs = if ours && !self.hand_watch.active() { [None, None] }
                else { self.hand_watch.turn(cx, &key, &self.hand_eyes, ours, menus_up) };
            let beams = if ours { mine } else { theirs };
            // Orbiters' menus up, the lasers are theirs.
            let any = beams.iter().any(Option::is_some);
            if !menus_up && (any || self.hand_lasers_on) {
                for hand in 0..2 {
                    self.lasers.update(cx.overlay, cx.presenter, hand, beams[hand]);
                }
            }
            self.hand_lasers_on = any && !menus_up;
            self.hand_beams = self.hand.open() || self.hand_watch.active();
        }
        // YouTube on the hand player's controls (batch 1216, Enzo: "the youtube overlay page in world fixed mode (the one we open
        // from the wrist trigger)"): the standalone menu, fixed in the play space, on N4N0's YouTube page.
        if self.hand.take_youtube() {
            super::super::vr_log::line("hand player: YouTube pressed, the standalone menu opens on N4N0's YouTube page"); // i18n: not shown (a log's line)
            crate::mismatch::menu_event("menu request source hand player"); // i18n: not shown (diagnostics)
            self.standalone_ask = Some(super::standalone::Ask::Open);
            self.standalone_page = Some(orbiters_n4n0_core::menu::Target::YouTube);
        }
    }

    fn update_inner(&mut self, mut cx: Cx<'_, '_>, walk: usize, scroll: usize) -> Turn {
        // Drain even on a dashboard or loading frame. Its presses must never appear after returning.
        let menu_reads = cx.actions.menu_reads();
        let now = Instant::now();
        // A let-go that earned an action runs it at this turn, whatever became of the menus since (verify-vr).
        self.panels.run_pending(cx.snap);
        // The hand player (batch 1214): asked from the menus, it plays here whether they are up or not.
        if let Some(instance) = self.hand.reconcile(cx.snap, cx.overlay, cx.backend) {
            self.hand_eyes.invalidate();
            if instance { self.hand_watch.reset(cx.overlay, cx.backend); }
        }
        if let Some((id, title)) = self.panels.hand_asked.take() {
            self.hand.play(&id, &title);
        }
        if self.panels.hand_close_asked {
            self.panels.hand_close_asked = false;
            self.hand.close(cx.overlay, cx.backend);
        }
        self.hand.sync_external(cx.snap);
        // Our card and those of the people around who play one: the eye looks for them all at once.
        // The VR sandbox's press inlet while Orbiters' menus are down (with them up, their turn reads it).
        if !self.last_shown {
            if let Some(name) = sandbox_press_asked() {
                // `notice <part>` (batch 1215): the world notice's `take`, `off` ("Don't show again") or `close`, as a laser let go on it
                // asks; the sandbox's laser cannot press the band either.
                match name.strip_prefix("notice ") {
                    Some(part) => sandbox_notice(part, cx.snap, cx.backend),
                    None => {
                        self.sandbox_press(&name, cx.snap);
                    }
                }
            }
        }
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
            crate::mismatch::menu_event(&format!("VR menu focus game {} dashboard {} worn {} enabled {}", cx.in_game, cx.dashboard, self.headset_worn, wanted)); // i18n: not shown (diagnostics)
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
        if !self.headset_worn || !wanted || !cx.in_game || cx.dashboard {
            self.hand_players(&mut cx, self.last_shown);
            self.standalone.close();
            let suspended = wanted && cx.in_game && (!self.headset_worn || cx.dashboard);
            if !suspended { self.qm_check.stop(); }
            if let Some(held) = menu_reads.levels() {
                self.buttons.down = held;
            }
            self.standalone_ask = None;
            self.standalone_page = None;
            // Free at once, whatever is held.
            if self.last_shown || self.block.blocked() != [false; 2] || self.grip_block.blocked() != [false; 2] {
                self.close(&mut cx);
            }
            self.camera_search = CameraSearch::default();
            self.camera_pause(&mut cx);
            if !suspended {
                self.buttons.reset_because(if !wanted { "turned off, or VRChat not running" } else if cx.dashboard { "SteamVR's dashboard is up" } else { "VRChat shows no scene (loading)" }); // i18n: not shown (a menu mismatch report's line)
            }
            crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (self.buttons.open(), self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
            self.stuck.beat(false);
            self.maybe_evict_idle(&mut cx, now);
            return Turn::default();
        }
        if self.told.is_none() || !self.overrides_asked {
            self.overrides(&cx);
        }
        // A new instance: whatever was open went with the last.
        if cx.snap.vrchat.world.instance.as_deref() != self.instance.as_deref() {
            let instance = cx.snap.vrchat.world.instance.clone();
            crate::mismatch::note("vrchat: instance changed", || format!("world {:?}", instance.as_deref().map(|i| i.split(':').next().unwrap_or_default()))); // i18n: not shown (a menu mismatch report's line)
            self.instance = instance;
            self.camera_search = CameraSearch::default();
            self.buttons.reset_because("a new instance"); // i18n: not shown (a menu mismatch report's line)
        }
        if now.duration_since(self.tune_read) >= Duration::from_secs(5) {
            self.tune_read = now;
            self.wheel_fractions = action_menu_sizes();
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
            let until = log_second_end(said.at, now);
            crate::mismatch::note("vrchat: Main Menu up (its log)", || format!("{} {}", said.up(), if first { "(as found)" } else { "" })); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says its Main Menu is {}, taken as {:?}", if said.up() { "up" } else { "closed" }, self.buttons.open())); // i18n: not shown (a log's line)
            self.buttons.main_menu_said(said.up(), until);
        }
        let free = self.aligning.is_none() && !cx.actions.sticks_taken()[walk];
        self.noted.menu_axes = menu_reads.apply(&mut self.buttons, free.then_some(walk), |down| {
            crate::mismatch::note_change("input: menu buttons [left, right]", &mut self.noted.down, down); // i18n: not shown (a menu mismatch report's line)
        });
        if cx.input_read {
            if crate::mismatch::on() {
                crate::mismatch::note_change("input: triggers [left, right]", &mut self.noted.triggers, cx.actions.triggers()); // i18n: not shown (a menu mismatch report's line)
            }
            let qm_needs_stick = settings.around_quick_menu() && matches!(self.buttons.open(), Open::QuickMenu(_))
                && !self.buttons.said_by_person && !self.buttons.pressing() && self.aligning.is_none();
            if crate::mismatch::on() || qm_needs_stick {
                let pads = *cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr));
                let stick = pads.map_or(0.0, |pads| pads.sticks[walk].x.hypot(pads.sticks[walk].y));
                if crate::mismatch::on() {
                    crate::mismatch::note_change("input: walking stick (hand, twentieths, free)", &mut self.noted.stick, (walk, (stick * 20.0).round() as i32, free)); // i18n: not shown (a menu mismatch report's line)
                }
                // Turning, a very light push, or speed reported over OSC (including a jump)
                // need not mean the menu closed. Check its tabs rather than guessing.
                if qm_needs_stick {
                    let turning = !cx.actions.sticks_taken()[scroll] && pads.is_some_and(|p| p.sticks[scroll].x.abs() > 0.5);
                    let moving = cx.snap.osc.receiving && cx.snap.vrchat.motion.is_some_and(|m| m.speed > 0.15 && m.speed_at_ms.is_some());
                    self.qm_check.motion(now, turning || moving || (free && stick > orbiters_translate::motion::STICK_REST));
                }
            }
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
        if settings.around_quick_menu() || matches!(self.buttons.open(), Open::Wheel(_)) || matches!(self.qm_taken, Open::Wheel(_)) {
            if dt >= 0.1 && !self.buttons.said_by_person && !self.buttons.main_menu() && !self.buttons.pressing() && self.buttons.last_hand().is_some() {
                self.qm_check.after_hitch(now, matches!(self.buttons.open(), Open::QuickMenu(_)));
            }
            self.quick_menu_looks(&cx, now);
        }
        // VRChat moved the player by itself (Go Home, a join, a rejoin; a Respawn from its Quick Menu, a seat): each in its log's order, at its own time,
        // after this turn's presses and clicks (MenuButtons::vrchat_moved_player).
        let moves = &cx.snap.vrchat.world.moves;
        let seen = match self.moves_seen {
            None => moves.count,
            // Another log (VRChat started again): all of its own.
            Some(n) if n > moves.count => 0,
            Some(n) => n,
        };
        for m in moves.after(seen) {
            let was = self.buttons.open();
            let taken = self.buttons.vrchat_moved_player(log_second_end(m.at, now), m.room, now);
            let what = if m.room { "left or joined a room" } else { "set its seated play mode (a Respawn, a spawn, a seat)" }; // i18n: not shown (a log's line)
            let how = match taken {
                Some(at) => format!("taken {} ms ago", now.saturating_duration_since(at).as_millis()), // i18n: not shown (a log's line)
                None if m.room => "older than what is kept: let be".to_owned(), // i18n: not shown (a log's line)
                None => "no click on VRChat's Quick Menu's panel before it: a seat or a spawn, let be".to_owned(), // i18n: not shown (a log's line)
            };
            crate::mismatch::note("vrchat: moved the player (its log)", || format!("{what}, {how}: {was:?} -> {:?}", self.buttons.open())); // i18n: not shown (a menu mismatch report's line)
            super::super::vr_log::line(&format!("buttons: VRChat's log says it {what}, {how}: {was:?} -> {:?} ({})", self.buttons.open(), self.buttons.why())); // i18n: not shown (a log's line)
        }
        self.moves_seen = Some(moves.count);
        let open = self.buttons.open();
        crate::mismatch::note_change("decide: taken as open, and why", &mut self.noted.open, (open, self.buttons.why())); // i18n: not shown (a menu mismatch report's line)
        // VRChat's camera panel, seen on its window while it says its camera is open, with neither of its menus up.
        // Looked for even with a menu up: VRChat's camera is opened from one, and what follows the buttons may still say it is open.
        if self.camera_grab_reposition != settings.camera_grab_reposition {
            self.camera_grab_reposition = settings.camera_grab_reposition;
            self.camera_grab_window = Default::default();
            self.camera_reckon.end_verification();
        }
        if self.panels.take_camera_dismissal() && (camera == Some(true) || self.camera_search.active(now)) && !camera_just_opened {
            self.camera_said_off = Some(camera);
            super::super::vr_log::line("camera tools dismissed until the next opening"); // i18n: not shown (diagnostics)
        }
        // A wheel may have closed because Camera was selected. A disappearing
        // wheel alone says nothing about that choice. With no OSC, briefly
        // look for the actual panel using the existing camera reader.
        let visible_wheel = matches!(open, Open::Wheel(_)) && (self.buttons.said_by_person || self.wheel_check.visible(now));
        if matches!(open, Open::Wheel(_)) && !visible_wheel && self.wheel_check.lost(now) {
            self.camera_search.begin(now);
        }
        if camera.is_some() || !settings.camera_tiles || self.camera_said_off.is_some() || self.buttons.main_menu() || visible_wheel {
            self.camera_search = CameraSearch::default();
        }
        let searching = self.camera_search.active(now);
        let camera_wanted = settings.camera_tiles && camera == Some(true) && self.camera_said_off.is_none();
        if !camera_wanted || camera_just_opened {
            self.shutter = Shutter::default();
            self.camera_roll = CameraRoll::default();
        }
        if camera_wanted && cx.input_read {
            let samples = cx.actions.camera_trigger_samples(cx.steamvr);
            let free = samples.map(|s| s.map(|s| s.down && s.since.is_none()));
            self.shutter.observe(cx.actions.shutter_pulls(cx.steamvr), free);
            if self.shutter.quiet() {
                if let Some(status) = camera_marks_withdrawn(self.told.as_ref()) {
                    cx.backend.orbit_status(status.clone());
                    self.told = Some(status);
                    super::super::vr_log::line("camera marks off for shutter"); // i18n: not shown (diagnostics)
                }
            }
        }
        self.camera_lookers_retired.retain(|looker| !looker.stopped());
        // The picture is read only when the person turned that on; in the sandbox it is read anyway, as the ground truth the reckoning is
        // measured against (camera-truth.jsonl), and the reckoning still places the tools.
        let camera_sandbox = crate::steamvr_start::sandbox_test_app();
        if !camera_wanted || camera_just_opened || (settings.camera_pattern && self.camera_keeping) {
            self.camera_grab_window = Default::default();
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
        let camera_read = searching || (camera_wanted && (settings.camera_pattern || camera_sandbox || camera_measure));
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
                self.camera_session.event(Instant::now(), if said { "vrchat_moves" } else { "stick" }, None, None); // i18n: not shown (a record's field)
            }
            if pushed {
                self.camera_resync.locomotion_moving(Instant::now() + Duration::from_millis(400));
            }
            if let Some(height) = cx.snap.vrchat_eye_height {
                self.camera_resync.eye_height(height, Instant::now());
            }
        }
        if !camera_wanted || camera_just_opened {
            self.camera_reckon.clear();
            self.camera_resync = Default::default();
            self.camera_resync_unlearnt_said = 0;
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
        self.camera_worn_marks = cx.snap.worn_marks == Some(true);
        self.camera_local_user = cx.snap.camera_local_user;
        // A deliberate request to line up again starts a fresh measurement.
        if self.panels.reposition_asked && !self.shutter.pulling.contains(&true) { self.shutter.latched = false; }
        self.camera_capture_busy = self.shutter.quiet() || !matches!(cx.snap.capture.state, crate::state::CaptureState::Idle) || cx.snap.n4n0.photo_countdown.is_some();
        // Another avatar worn while the camera is open: what the last one's marks told (its way up) says nothing of this one's.
        if self.camera_avatar_seen.as_deref() != cx.snap.n4n0.avatar_id.as_deref() {
            if self.camera_avatar_seen.is_some() {
                self.camera_reposition.forget();
                self.camera_keeper.clear();
            }
            self.camera_avatar_seen = cx.snap.n4n0.avatar_id.clone();
        }
        if self.camera_worn_marks_said != cx.snap.worn_marks {
            super::super::vr_log::line(&format!("camera reposition: VRChat says the avatar worn has N4N0's camera marks: {:?}", cx.snap.worn_marks)); // i18n: not shown (diagnostics)
            self.camera_worn_marks_said = cx.snap.worn_marks;
        }
        let camera_plane = if searching {
            // A settled fit, confirmed from both eyes. Never establish an OSC
            // camera state, send marks or place by dead reckoning from this.
            let plane = self.camera_turn(cx.steamvr, &*cx.actions, cx.input_read, cx.prediction, now, dt, false);
            if plane.is_some() {
                if let Open::Wheel(hand) = open {
                    self.buttons.wheel_gone(hand);
                }
            }
            plane
        } else if !camera_wanted { None } else if settings.camera_pattern {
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
        self.camera_paused = false;
        // Camera status changes independently of SteamVR's one-time input override setup (avoid cloning OrbitStatus every idle frame).
        let camera_provisional = camera_wanted && (self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured());
        let camera_scale_measured = self.camera_scale_measured();
        let camera_marks = (self.camera_reposition.wants_marks() || self.camera_keeping) && !self.camera_capture_busy;
        let camera_note = self.camera_note(cx.snap);
        let status_changed = match self.told.as_ref() {
            Some(prev) => {
                prev.camera_note != camera_note
                    || prev.camera_provisional != camera_provisional
                    || prev.camera_panel_seen_ns != self.camera_panel_seen_ns
                    || prev.camera_scale_measured != camera_scale_measured
                    || prev.camera_marks != camera_marks
            }
            None => true,
        };
        if status_changed {
            let mut status = self.told.clone().unwrap_or_default();
            status.camera_note = camera_note;
            status.camera_provisional = camera_provisional;
            status.camera_panel_seen_ns = self.camera_panel_seen_ns;
            status.camera_scale_measured = camera_scale_measured;
            status.camera_marks = camera_marks;
            cx.backend.orbit_status(status.clone());
            self.told = Some(status);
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
                    let prior = self.standalone.is_open();
                    let opened = self.standalone.ask(ask, &head);
                    crate::mismatch::menu_event(&format!("standalone menu {ask:?} prior {prior} opened {opened}")); // i18n: not shown (diagnostics)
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
        // A hold predicts which hand to inspect. Never put a ring or its
        // trigger targets around an empty hand while waiting for proof.
        let shown = match open {
            Open::Wheel(_) if !visible_wheel => Open::Closed,
            _ => open,
        };
        let menu = menu_to_show(shown, standalone, &settings, camera_plane.is_some() && self.camera_said_off.is_none());
        self.hand_players(&mut cx, menu.is_some() || self.last_shown);
        // VRChat shows its Quick Menu and its camera together, and so do we (batch 1206, Enzo: "vrchat allows displaying both at the same time"):
        // the camera's tools join the Quick Menu's parts, each on its own plane. The wheel still shows alone, as VRChat closes it for its camera.
        let camera_too = menu == Some(Around::QuickMenu) && camera_plane.is_some() && self.camera_said_off.is_none();
        let camera_on = menu == Some(Around::Camera) || camera_too;
        if camera_plane.is_some() && !camera_on {
            self.camera_verdicts.hidden(format!("{open:?} is up")); // i18n: not shown (diagnostics)
        }
        self.camera_plane_now = camera_plane.filter(|_| camera_on);
        // The tools over the camera turn by quarter turns to stay upright as it is turned (batch 1218); above a hand they are upright already.
        let camera_roll = match self.camera_plane_now {
            Some(camera) => self.camera_roll.step(&camera.frame, dt, cx.snap.settings.reduce_motion),
            None => 0.0,
        };
        // Where the camera's tools float (batch 1206): over the camera, or above a hand.
        let tools_on = self.panels.camera_tools_on(cx.snap);
        if self.camera_tools_were != Some(tools_on) {
            // Each button flies from where it was to its new place (none with Reduce motion, nor the first time they show).
            let fly = !cx.snap.settings.reduce_motion && self.camera_tools_were.is_some() && !self.camera_parts_seen.is_empty();
            self.camera_flights = if fly { flights_for(&self.camera_parts_seen, now.duration_since(self.born).as_secs_f32()) } else { HashMap::new() };
            super::super::vr_log::line(&format!("camera tools: from {:?} to {tools_on:?}, {} parts fly (within {} ms), the rest placed", self.camera_tools_were, self.camera_flights.len(), (FLIGHTS_WITHIN_S * 1000.0) as u32)); // i18n: not shown (a log's line)
            self.camera_jelly.clear();
            self.camera_tools_were = Some(tools_on);
        }
        if menu.is_none() && self.panels.is_empty() {
            if self.last_shown {
                self.close(&mut cx);
            }
            self.stuck.beat(false);
            self.maybe_evict_idle(&mut cx, now);
            // A capture shown from these menus goes with them (Enzo). One shown from N4N0's own menu is not theirs to hide.
            let mut turn = Turn::default();
            // One taken in a hand is out of the menu's: it stays until Hide 3D.
            if self.showed_view && !cx.world_status.small_taken {
                self.showed_view = false;
                turn.worlds.push(super::super::worlds::Relayed::View(super::super::worlds::panel::Action::Hide));
            }
            return turn;
        }
        self.menus_closed_since = None;
        self.idle_evicted = false;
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
        let menu_size = match (menu, open) {
            (Some(Around::Wheel), Open::Wheel(hand)) if !standalone => wheel_scale(self.wheel_fractions[hand], settings.vr_size),
            _ => settings.vr_size,
        };
        let plane = match (menu, open) {
            _ if standalone => self.standalone.frame().map(|frame| Plane { frame, unit: super::standalone::UNIT_M * settings.vr_size }),
            (Some(Around::Wheel), Open::Wheel(hand)) => devices[hand].map(|d| wheel_plane(&poses[d as usize].device_to_absolute, hand, &self.tune, menu_size)),
            // Where the camera is: camera-core's Follow settles a jump itself, every step checked clear of the camera's picture (Enzo, F19).
            (Some(Around::Camera), _) => camera_plane,
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) => devices[hand].map(|d| quick_menu_plane(&poses[d as usize].device_to_absolute, hand, &self.tune, settings.vr_size)),
            _ => None,
        };
        // A hand out of tracking for a moment: the parts stay where it was.
        self.plane = plane.or(self.plane);
        let grips = if self.tune.align && cx.input_read { cx.actions.grabs(cx.steamvr) } else { [false; 2] };
        if !standalone {
            self.align(open, grips, &devices, &poses, menu_size);
        }
        // The Quick Menu's side tiles (wing or strip) are laid here whether or not a page is up: OWNER DECISION, they stay with a page open (Enzo, repeatedly, latest
        // 2026-11-13; AGENTS.md, "Owner decisions"). Do not filter them out for a sheet here or in `Panels::set_open`.
        let mut places: Vec<Placed> = match (menu, open) {
            // As around the right hand's Quick Menu: the wing on its right.
            _ if standalone => quick_menu_places(1),
            (Some(Around::QuickMenu), Open::QuickMenu(_)) if settings.layout == orbiters_core::settings::OrbitLayout::Strip => strip_places(),
            (Some(Around::QuickMenu), Open::QuickMenu(hand)) => quick_menu_places(hand),
            (Some(Around::Camera), _) => camera_places(self.camera_side == camera_track::Side::Right, tools_on),
            (Some(Around::Wheel), _) => Zone::around(Around::Wheel).iter().map(|z| wheel_place(*z)).collect(),
            (Some(m), _) => Zone::around(m).iter().map(|z| zones::in_units(*z)).collect(),
            (None, _) => Vec::new(),
        };
        // Here VRChat's wheel can close unseen: the ring has its own close.
        if menu == Some(Around::Wheel) && !self.panels.sheet_open() {
            places.push(wheel_place(Zone::WheelHide));
        }
        if camera_too {
            places.extend(camera_places(self.camera_side == camera_track::Side::Right, tools_on));
        }
        // Above a hand (batch 1206): the cluster's plane rides that controller, facing the eyes; until the hand is seen, over the camera.
        let eye_positions = if self.camera_plane_now.is_none() { None } else {
            Some([vr::compositor::Eye::Left, vr::compositor::Eye::Right].map(|eye| space::position(&space::compose(&head, &cx.steamvr.eye_to_head(eye)))))
        };
        // One layout per hand, rigid above it (batch 1213, the owner: "the layout changes depending on the position of my hand ... it's
        // horrible to have the buttons jump everywhere"): no dock chosen by where the hand is against the camera's picture, no button pushed
        // out of the picture's view on its own.
        let hand_plane: Option<Plane> = tools_on.hand().zip(self.camera_plane_now).and_then(|(hand, camera)| {
            let device = devices[hand]?;
            camera_hand_plane(&poses[device as usize].device_to_absolute, &head, camera.unit)
        });
        // What the camera's tiles say lines up on their side; they say where the camera is not seen yet; the column stands off by what the fit is unsure of.
        // "Finding" only until a look placed them: a width measured by one eye is enough to stand beside it.
        self.panels.camera_tracking(self.camera_side == camera_track::Side::Right,self.camera_watch.is_some() && self.camera_panel_seen_ns.is_none());
        // Lining the tools up by hand (batch 1129 J): offered while where they are is a guess (nothing measured it at this opening, and the person
        // has not lined them up for the avatar worn); Done keeps where they are for that avatar.
        if self.panels.take_line_up_done() {
            self.camera_drag = None;
            use super::panels::LineUpResult;
            let avatar = self.camera_measuring.avatar.as_deref();
            let result = self.camera_reckon.finish_line_up(self.before_line_up.take(), |fit| Self::save_camera_fit(avatar, fit, true));
            if matches!(result, LineUpResult::Saved | LineUpResult::ThisOpeningOnly) {
                self.camera_measuring.by_person = true;
                self.camera_fits_seen = super::camera_reckon::Fits::changed_since();
            }
            self.panels.line_up_said(result);
            super::super::vr_log::line(&format!("camera reckon: manual Done {result:?}")); // i18n: not shown (diagnostics)
        }
        if self.panels.take_line_up_reset() {
            self.camera_drag = None;
            let entry = self.before_line_up.take();
            self.reset_camera_line_up(true, camera_sandbox);
            // Opened by the controller alone, there is nothing to lay the tools by again: what this lining up moved is undone (Astra,
            // camera-layout-8 8: the dragged place stayed on screen after Reset).
            if self.camera_measuring.head.is_none() || self.camera_measuring.wrist.is_none() {
                if let Some(entry) = entry {
                    self.camera_reckon.restore_adjustment(entry);
                }
            }
        }
        let tools_shown = camera_on && !settings.camera_pattern;
        if tools_shown && self.camera_fits_looked.due(Duration::from_secs(1)) {
            self.camera_window_asked(camera_sandbox);
        }
        // Round 2: always in reach while the tools show; offered in full while where they are is a guess.
        let guess = !self.camera_measuring.by_person && !self.camera_measuring.measured;
        self.panels.camera_line_up_state(guess, tools_shown);
        let lining = self.panels.lining_up() && camera_on;
        // Where lining up found the tools is kept while it is under way, also while the wheel hides them: back on the camera, Done and its limit
        // still measure from there, not from the dragged place it hid at (Astra, camera-layout-8 3).
        if lining && self.before_line_up.is_none() {
            self.before_line_up = Some(self.camera_reckon.adjustment());
        } else if !self.panels.lining_up() {
            self.before_line_up = None;
        }
        self.camera_lining = lining;
        // Reposition where the eye's picture can be read (SteamVR's compositor gives it), not while lining up by hand.
        let reposition_offered = tools_shown && !self.camera_lining && !self.tune.camera_use_window && cx.steamvr.compositor().is_ok();
        if !reposition_offered && self.camera_reposition.is_measuring() {
            self.camera_reposition.cancel();
            self.retire_looker();
        }
        // Kept on the panel by the avatar's marks while what stands on the copy must stay on the panel: the camera's translations, a code's page.
        // Without N4N0's camera marks on the avatar worn the button says to update it (VRChat's outline alone failed every press on the owner's
        // computer, 2026-12-05): never a press that cannot work.
        let shown = self.camera_reposition.shown(now);
        let shown = super::camera_reposition::shown_with_marks(shown, cx.snap.worn_marks);
        self.panels.camera_reposition_state(reposition_offered.then_some(shown));
        // The QR code mode from its turning on, while it looks for a code (Astra 2026-12-06: only its decoded page asked for keeping, so the
        // camera carried while the code was looked for was not kept).
        let qr_looking = !matches!(cx.snap.camera_tools.qr, crate::controller::camera_tools::Qr::Off);
        self.camera_keep_wanted = super::camera_reposition::keep_wanted(reposition_offered, cx.snap.settings.translate.camera, self.panels.camera_page_up(), qr_looking);
        if !self.camera_lining {
            self.camera_drag = None;
        }
        if camera_on {
            camera_column_out(&mut places, self.camera_clearance, self.camera_side == camera_track::Side::Right, hand_plane.is_some());
            // While Reposition shows our markers (rigid on the camera's plane, `camera_placing`), they and what says so only: the round
            // buttons would cover a marker. The Quick Menu's parts beside stay. A press or burst by the avatar's marks alone hides nothing.
            if self.camera_reposition.frozen().is_some() {
                places.retain(|p| !Zone::CAMERA.contains(&p.zone) || matches!(p.zone, Zone::CameraPattern | Zone::CameraCaption));
            }
            if hand_plane.is_none() && self.panels.line_up_words_shown() {
                zones::caption_over_cluster(&mut places);
            } else if let Some(row) = self.panels.share_row_up().filter(|_| hand_plane.is_none()) {
                zones::caption_under_share(&mut places, row);
            }
        }
        // Beside VRChat's Quick Menu, none of the camera's parts lies over it or our side tiles (batch 1206): a part that would steps away until the
        // camera or the menu moves off.
        if let (true, Some(camera), Some(menu_plane)) = (camera_too, self.camera_plane_now, self.plane) {
            // Above a hand, the hand's layout stays whole (batch 1213): the hand is moved off the menu, not its buttons one by one.
            places.retain(|p| !Zone::CAMERA.contains(&p.zone) || (hand_plane.is_some() && on_the_hand(p.zone)) || !over_the_quick_menu(&camera_part_quad_rolled(p, &camera, camera_roll, hand_plane.as_ref(), &head, eye_positions), &menu_plane));
        }
        // Explicit standalone request (watch or menu shortcut) leaves hidden mode before layout.
        if standalone && !self.standalone.homed {
            self.panels.unhide_for(menu);
        }
        // Hidden: only the way back, and nothing else, whatever VRChat's menu does.
        self.panels.way_back(menu, &mut places);
        self.panels.takeover_place = Some(sheet_place_at(Zone::Takeover, page));
        self.panels.back_place = Some(sheet_place_at(Zone::SheetBack, page));
        self.panels.view_taken = cx.world_status.small_taken;
        self.panels.set_open(menu, places, cx.snap);
        // The standalone menu opens on All tools, and its page closed closes it (its close, Back from All tools).
        if standalone {
            if let Some(target) = self.standalone_page.take() {
                self.panels.open_page(target, cx.snap);
                self.standalone.homed = true;
            } else if !self.standalone.homed {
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
        let camera_now = self.camera_plane_now;
        // Each part's rectangle in its plane this turn, once: the room's quad and the hand's are both made from it.
        let own_plane = self.takeover_plane.is_some();
        let lies: Vec<(Placed, f32)> = self.panels.all().map(|p| lies_now(p.placed, &p.appear, p.outward(), sheet_up, page, own_plane)).collect();
        let mut quads: Vec<(Quad, Placed)> = self
            .panels
            .all()
            .zip(&lies)
            .map(|(p, (lies, back))| {
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // The camera's parts lie in the fitted panel's own plane, with no depth (camera-core); the page a code opened stood up on its top
                // edge; the cluster above a hand on that hand's plane (batch 1206).
                if let Some(camera) = camera_now.filter(|_| Zone::CAMERA.contains(&p.zone)) {
                    return (camera_part_quad_rolled(&p.placed, &camera, camera_roll, hand_plane.as_ref(), &head, eye_positions), p.placed);
                }
                let on = if sheet { self.takeover_plane.unwrap_or(plane) } else { plane };
                let near = near(p.zone, sheet_up);
                let quad = if menu == Some(Around::Camera) && !sheet {
                    on.camera_quad_facing(&clear_of_sheet_at(p.placed, sheet_up, page), &head)
                } else {
                    // A sheet a press opened grows out of what was pressed, in its plane: only its overlay's place and width change, never its picture.
                    on.quad(lies, *back, near)
                };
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
        let on_this_hand = hand_now.map(|(hand, _)| if menu == Some(Around::Wheel) { (self.tune.wheel(hand), self.tune.wheel_radius * menu_size / 100.0) } else { (self.tune.quick_menu(hand), self.tune.qm_unit * settings.vr_size) });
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
        let camera_jelly = &mut self.camera_jelly;
        let camera_flights = &mut self.camera_flights;
        let camera_aimed = self.camera_aimed;
        // Over VRChat's panel (not above a hand, where the parts are laid on the hand's plane): kept clear of it ([`above_the_panel`]).
        let over_panel = tools_on.hand().is_none();
        let camera_unit = camera_now.map_or(super::camera_reckon::PANEL_WIDTH_M / camera_track::PANEL_SIZE[0], |c| c.unit);
        let aligning = self.aligning.is_some();
        let from_wheel = self.takeover_plane.is_some();
        let mut placing: Vec<Placing> = self
            .panels
            .all()
            .zip(&quads)
            .zip(&lies)
            .map(|((p, (quad, _)), (lies, back))| {
                if camera_now.is_some() && Zone::CAMERA.contains(&p.zone) {
                    return camera_placing(p.zone, &p.placed, quad, springy, camera_unit, camera_jelly, camera_flights, seconds, dt, camera_aimed, over_panel, camera_now.as_ref().zip(eye_positions));
                }
                let sheet = matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
                // A sheet from the wheel stays in the room. What is being laid on VRChat's menu goes with the other hand.
                if aligning || (sheet && from_wheel) {
                    return Placing::Room;
                }
                let (Some((sharp, smooth)), Some((frame, unit))) = (hand_shown, on_this_hand) else { return Placing::Room };
                let near = near(p.zone, sheet_up);
                let on_hand = Plane { frame, unit }.quad(lies, *back, near).transform;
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
        // A hand's own button disappears on arrival. It still finishes its clock
        // even when there was no destination panel to call camera_placing for it.
        self.camera_flights.retain(|_, flight| seconds - flight.start < FLIGHT_S);
        let trigger_samples = if cx.input_read && (camera_now.is_some() || self.camera_triggers.iter().any(|t| t.held())) {
            cx.actions.camera_trigger_samples(cx.steamvr)
        } else { [None; 2] };
        let trigger_edge = (0..2).any(|h| !self.trigger_was[h] && trigger_samples[h].is_some_and(|s| s.down));
        if trigger_edge {
            for ((q, placed), place) in quads.iter_mut().zip(&mut placing) {
                if !(placed.zone.in_camera_cluster() || placed.zone == Zone::CameraAct) || self.camera_flights.contains_key(&placed.zone) { continue; }
                let (mut frozen, mut pose) = (*q, *place);
                submitted_on_edge(&mut frozen, &mut pose, self.sent.0.get(&placed.zone));
                if let Placing::At(at) = pose {
                    if placed.zone == Zone::CameraAct || camera_now.as_ref().zip(eye_positions).is_none_or(|(pic, eyes)| PicturePath::new(pic, eyes, &frozen).beyond(&at)) {
                        (*q, *place) = (frozen, pose);
                    }
                }
            }
        }
        if hand_now.is_none() || !springy {
            self.jelly.clear();
        }
        if camera_now.is_none() || !springy {
            self.camera_jelly.clear();
        }
        if camera_now.is_none() { self.camera_flights.clear(); }
        if hand_now.is_none() {
            self.smooth = None;
        }

        // Who points at what.
        // A read that failed is not a hand gone: dropping the hover for it paints twice and shows it late; nor is one frame's pose read inactive.
        let hand_poses = devices.map(|d| d.map(|id| (id, poses[id as usize].device_to_absolute)));
        let laser_sampled = Instant::now();
        let laser_ages = self.pointers.step(cx.input_read.then(|| cx.actions.lasers(cx.steamvr, cx.prediction)), hand_poses, laser_sampled);
        let lasers = laser_ages.map(|l| l.map(|(m, _)| m));
        // Where each part is seen, smoothed or on its spring, and not where it is going: a pointer on what it sees is on it.
        // A button in flight takes no press: it is pressed where it lands ([`Flight`]).
        let where_seen: Vec<_> = quads.iter().zip(self.panels.all()).zip(&placing).map(|((q, p), place)| {
            let available = p.shown && has_overlay(&self.handles, p.zone) && !self.camera_flights.contains_key(&p.zone);
            let seen = if Zone::CAMERA.contains(&p.zone) {
                camera_input_quad(cx.overlay, q.0, place, self.sent.0.get_mut(&p.zone), available)
            } else { seen_at(q.0, place, available && self.sent.accepts_input(p.zone)) };
            (seen, q.1)
        }).collect();
        // VRChat's camera panel, while our tools stand around it: a laser by its X is VRChat's alone (`camera_reckon::by_the_close`).
        let camera_panel = self.camera_plane_now;
        let viewer = poses[0].pose_is_valid.then(|| space::position(&poses[0].device_to_absolute));
        let mut by_the_x = [false; 2];
        let sheet_unshown = self.sheet_unshown;
        let all_panels: Vec<&super::Panel> = self.panels.all().collect();
        let cluster_was = self.cluster_held;
        let trigger_was = self.trigger_was;
        let mut cluster_now: [Option<(Zone, super::Action)>; 2] = [None; 2];
        let mut hits: [Option<(usize, [f32; 2], space::Hit)>; 2] = std::array::from_fn(|i| {
            // Menu-hand exclusion applies to the menu it holds.
            let menu_hand = matches!(open, Open::Wheel(h) | Open::QuickMenu(h) if h == i);
            lasers[i].and_then(|tip| {
                let (o, d) = space::ray(&tip);
                // Choose between painted controls and other panels at their actual depths.
                let other = laser_on(&where_seen, o, d, |index, zone, uv| {
                    if zone.in_camera_cluster() || (menu_hand && !Zone::CAMERA.contains(&zone)) { return false; }
                    match zone {
                        // Text, countdown, framing guide and registration marks have no trigger action.
                        Zone::CameraCaption | Zone::CameraCount | Zone::CameraScan | Zone::CameraPattern | Zone::CameraGuide => false,
                        Zone::CameraAct => {
                            let p = all_panels[index];
                            super::panels::hit(&p.items,p.to_logical(uv)).is_some_and(|k| p.items[k].action != super::Action::Idle)
                        }
                        _ => true,
                    }
                });
                let cluster = camera_aim(&where_seen, &all_panels, o, d, cluster_was[i]);
                let hit = match cluster {
                    Some((hit, held)) if other.is_none_or(|(_, _, front)| hit.2.distance < front.distance - SAME_PLANE_M) => {
                        cluster_now[i] = Some(held);
                        hit
                    }
                    _ => {
                        let hit = other?;
                        let p = all_panels[hit.0];
                        if p.zone == Zone::CameraAct {
                            let k = super::panels::hit(&p.items, p.to_logical(hit.1))?;
                            cluster_now[i] = Some((p.zone,p.items[k].action));
                        }
                        hit
                    }
                };
                if !sheet_pressable(where_seen[hit.0].1.zone, sheet_unshown) {
                    return None;
                }
                // The cluster above this very hand is pointed at by the other (batch 1206).
                if hand_plane.is_some() && tools_on.hand() == Some(i) && on_the_hand(where_seen[hit.0].1.zone) {
                    return None;
                }
                // The line under VRChat's buttons is ours only where its button is: the line-up button is narrower than it (batch 1129 J).
                if where_seen[hit.0].1.zone == Zone::CameraAct && self.panels.all().nth(hit.0).is_some_and(|p| super::panels::hit(&p.items, p.to_logical(hit.1)).is_none()) {
                    return None;
                }
                if camera_panel.is_some_and(|c| Zone::CAMERA.contains(&where_seen[hit.0].1.zone) && super::camera_reckon::by_the_close(&c.frame, c.unit, viewer, o, d)) {
                    by_the_x[i] = true;
                    return None;
                }
                Some(hit)
            })
        });
        let geometric = cluster_now;
        let mut waiting_for_squeeze = [false; 2];
        let pulls = if cx.input_read && camera_now.is_some() { cx.actions.camera_trigger_pulls(cx.steamvr) } else { [None; 2] };
        for h in 0..2 {
            let chip = cluster_now[h].filter(|(z, _)| hits[h].is_some() && matches!(z, Zone::CameraTimer | Zone::CameraLength));
            let selectable = lasers[h].is_some_and(|tip| {
                let (o, d) = space::ray(&tip);
                !camera_panel.is_some_and(|c| super::camera_reckon::by_the_close(&c.frame, c.unit, viewer, o, d))
            }) && !(hand_plane.is_some() && tools_on.hand() == Some(h));
            if !selectable || (hits[h].is_some() && chip.is_none()) {
                self.camera_squeezes[h] = Default::default();
                continue;
            }
            let squeeze = &mut self.camera_squeezes[h];
            let captured = squeeze.step(laser_sampled, chip, pulls[h]);
            if let Some(held) = captured.or_else(|| squeeze.waiting(laser_sampled)).filter(|_| hits[h].is_none()) {
                let continuation = lasers[h].and_then(|tip| chip_squeeze::continuation(held, &where_seen, &all_panels, &tip));
                match continuation {
                    Some(hit) if captured.is_some() => {
                        hits[h] = Some(hit);
                        cluster_now[h] = Some(held);
                    }
                    Some(_) => waiting_for_squeeze[h] = true,
                    None => *squeeze = Default::default(),
                }
            }
        }
        for h in 0..2 {
            if hits[h].is_some_and(|(_, _, hit)| !super::super::actions::hit_in_view(cx.steamvr, &head, hit.point)) {
                hits[h] = None;
                self.camera_squeezes[h] = Default::default();
            }
        }
        self.cluster_held = std::array::from_fn(|i| cluster_now[i].filter(|_| hits[i].is_some()));
        let active_block = cx.actions.blocked_active();
        let mut triggers = cx.actions.orbit_triggers(cx.steamvr, trigger_read_from(cx.input_read, active_block, self.block.blocked()));
        let on = hits.map(|h| h.is_some());
        let near_camera: [bool; 2] = std::array::from_fn(|h| {
            hits[h].is_some_and(|(i, _, _)| Zone::CAMERA.contains(&where_seen[i].1.zone)) || cluster_was[h].is_some() || waiting_for_squeeze[h]
        });
        // Read once, and only if the camera's routing runs this turn (as before: SteamVR's live setting only on a trigger's edge).
        let overrides_read = std::cell::OnceCell::new();
        let told_overrides = self.told.as_ref().is_some_and(|s| s.steamvr_overrides == Some(true));
        let overrides = || *overrides_read.get_or_init(|| if trigger_edge {
            cx.steamvr.setting_bool(vr::STEAMVR_SECTION, vr::GLOBAL_PRIORITY_KEY) == Some(true)
        } else {
            told_overrides
        });
        let samples = |ok: bool, actions: &Actions| if ok { actions.camera_trigger_samples(cx.steamvr) } else { [None; 2] };
        let routed = route_pointer(
            PointerState { camera_triggers: &mut self.camera_triggers, block: &mut self.block, panel_press: &mut self.panel_press, active: self.active, trigger_was: self.trigger_was },
            on, near_camera, &mut triggers,
            |h| {
                let fresh = overrides() && laser_ages[h].is_some_and(|(_, age)| age.is_zero() || age + laser_sampled.elapsed() <= LASER_HOLD);
                (on[h] && fresh, waiting_for_squeeze[h] && fresh)
            },
            active_block, trigger_samples,
            |wanted| {
                cx.actions.set_block(wanted);
                let ok = cx.input_read && cx.actions.update(cx.steamvr);
                samples(ok, cx.actions)
            },
        );
        let (blocked, press_allowed, was) = (routed.blocked, routed.press_allowed, routed.was);
        cx.actions.set_block(blocked);
        for h in 0..2 {
            // Keep a drag with the surface where it began, even if its laser leaves.
            if !blocked[h] {
                self.trigger_owner[h] = None;
            } else if !triggers[h] || !was[h] {
                self.trigger_owner[h] = hits[h].map(|(i, _, _)| where_seen[i].1.zone).or(self.trigger_owner[h]);
            }
        }
        // Each trigger edge near the camera's tools, with what the laser was then: where a press went and why (batch 1207).
        for hand in 0..2 {
            if triggers[hand] == trigger_was[hand] || (camera_panel.is_none() && hits[hand].is_none() && cluster_was[hand].is_none()) {
                continue;
            }
            let ray = lasers[hand].map(|tip| space::ray(&tip));
            let on = hits[hand].and_then(|(panel, _, _)| where_seen.get(panel)).map(|(_, p)| p.zone);
            super::super::vr_log::line(&format!(
                "laser edge: {} {}, laser {}, ray {:?}, shown before {:?}, now {:?} on {:?}, geometric {:?}, pull {:?}, override active at initial sample {}, tool captured {}", // i18n: not shown (a log's line)
                if hand == 0 { "left" } else { "right" },
                if triggers[hand] { "down" } else { "up" },
                laser_ages[hand].map_or("none".to_owned(), |(_, age)| format!("{} ms old", age.as_millis())), // i18n: not shown (a log's line)
                ray.map(|(o, d)| (o.map(|v| (v * 1000.0).round() / 1000.0), d.map(|v| (v * 1000.0).round() / 1000.0))),
                cluster_was[hand],
                cluster_now[hand],
                on,
                geometric[hand], pulls[hand], active_block[hand], self.camera_triggers[hand].captured(),
            )); // i18n: not shown (a log's line)
        }
        for hand in 0..2 {
            if by_the_x[hand] && triggers[hand] != self.trigger_was[hand] && triggers[hand] && !active_block[hand] && !self.camera_triggers[hand].captured() {
                super::super::vr_log::line(&format!("laser: {} pressed by VRChat's camera X, left to VRChat (our camera tools took nothing)", if hand == 0 { "left" } else { "right" })); // i18n: not shown (a log's line)
            }
        }
        // What each hand's stick does where its laser is: moves in the 3D capture lying in the page's hole, or flips the captures on its side panel (K-small-stick, K-carousel).
        let stick_spots: [Option<super::super::worlds::panel::StickSpot>; 2] = std::array::from_fn(|i| hits[i].and_then(|(panel, uv, _)| self.panels.stick_spot(panel, uv)));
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
        // The pointer ([`route_pointer`]): the hand that pressed stays; else the right, else the left.
        let let_go = routed.let_go;
        if let_go.is_some() {
            self.panels.release();
        }
        self.active = routed.active;
        let pointer = self.active.and_then(|h| hits[h]).map(|(panel, uv, _)| {
            let logical: Pos2 = self.panels.all().nth(panel).map_or(Pos2::ZERO, |p| p.to_logical(uv));
            (panel, logical)
        });
        self.panels.hover(pointer);
        // A laser on the cluster holds its springs; the round button pointed at lifts (the next frame's places, batch 1207).
        let on_cluster = |h: &Option<(usize, [f32; 2], space::Hit)>| h.and_then(|(i, _, _)| where_seen.get(i)).map(|(_, p)| p.zone).filter(|z| z.in_camera_cluster());
        let lifted = self.active.and_then(|h| on_cluster(&hits[h])).filter(|z| !matches!(z, Zone::CameraTimer | Zone::CameraLength));
        self.camera_aimed.step(hits.iter().any(|h| on_cluster(h).is_some()), lifted, dt);
        // Where a laser is on the camera's parts, and what a press there hit: a headset's session says what a press did.
        if let Some((zone, at)) = pointer.and_then(|(panel, at)| self.panels.all().nth(panel).map(|p| (p.zone, at))).filter(|(zone, _)| Zone::CAMERA.contains(zone)) {
            let pressing = self.active.is_some_and(|h| triggers[h] != self.trigger_was[h]);
            if pressing || self.laser_said.due(Duration::from_millis(500)) {
                super::super::vr_log::line(&format!("laser: {} on {zone:?} at ({:.0}, {:.0}){}", if self.active == Some(0) { "left" } else { "right" }, at.x, at.y, if pressing { ", trigger changed" } else { "" })); // i18n: not shown (a log's line)
            }
        }
        let mut turn = Turn::default();
        turn.stick_spots = stick_spots;
        // The VR sandbox's press inlet (`SANDBOX_PRESS_PORT`): a part named by a datagram is pressed as a laser would.
        if let Some(name) = sandbox_press_asked() {
            turn.clicked |= self.sandbox_press(&name, cx.snap);
        }
        // A stick taken on the carousel flips its captures, side to side (its up and down does nothing there).
        if cx.input_read {
            let taken = cx.actions.sticks_taken();
            let flipping = (0..2).find(|&h| taken[h] && stick_spots[h] == Some(super::super::worlds::panel::StickSpot::Flip));
            let x = flipping.and_then(|h| cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)).map(|pads| pads.sticks[h].x)).unwrap_or(0.0);
            turn.clicked |= self.panels.flip_stick(x);
        }
        // Lining up: the corners follow the laser that took them while its trigger is held (its press stays ours until let go). Edge-on to
        // the panel, or far past it, the laser drags nothing (the drag pauses), and the tools never go farther than
        // [`camera_reckon::LINE_UP_REACH_M`] from where lining up found them: Done and Reset stay in reach (Astra, camera-layout-8 1).
        if let (Some((hand, grabbed, fixed)), Some(panel)) = (self.camera_drag, camera_panel.filter(|_| self.camera_lining)) {
            match lasers[hand].filter(|_| triggers[hand]) {
                Some(tip) => {
                    let (o, d) = space::ray(&tip);
                    if let Some(now) = super::camera_reckon::line_up_drag_spot(&panel.frame, panel.unit, o, d) {
                        match fixed {
                            Some(fixed) => self.camera_reckon.resize_to(fixed, grabbed, now),
                            None => self.camera_reckon.drag_to(grabbed, now),
                        }
                        if let Some((entry, _)) = self.before_line_up {
                            let (shift, width) = self.camera_reckon.adjustment();
                            let kept = super::camera_reckon::line_up_within_reach(entry, shift);
                            if kept != shift {
                                self.camera_reckon.restore_adjustment((kept, width));
                            }
                        }
                    }
                }
                None => self.camera_drag = None,
            }
        }
        if let Some(h) = self.active {
            let (down, was) = (triggers[h], was[h]);
            let on_line_up = hits[h].is_some_and(|(panel, _, _)| where_seen.get(panel).is_some_and(|(_, p)| p.zone == Zone::CameraLineUp));
            // Only a press that began blocked is the panels'.
            if down && !was && press_allowed[h] && on_line_up && self.camera_lining {
                // On the corners while lining up: a drag, of all of them or, near one, of that corner (the opposite one stays).
                let spot = camera_panel.zip(lasers[h]).and_then(|(panel, tip)| {
                    let (o, d) = space::ray(&tip);
                    super::camera_reckon::line_up_drag_spot(&panel.frame, panel.unit, o, d)
                });
                if let Some(spot) = spot {
                    self.camera_drag = Some((h, spot, line_up_corner(spot)));
                    turn.clicked = true;
                }
            } else if down && !was && press_allowed[h] {
                let zone = hits[h].and_then(|(panel, _, _)| where_seen.get(panel).map(|(_, p)| p.zone));
                let action = hits[h].and_then(|(panel, uv, _)| self.panels.all().nth(panel).and_then(|p| super::panels::hit(&p.items, p.to_logical(uv)).map(|i| p.items[i].action)));
                let pressed = self.panels.press(cx.snap);
                turn.clicked |= pressed.clicked;
                note_press(&mut self.panel_press, h, zone);
                if let Some(zone) = zone.filter(|zone| Zone::CAMERA.contains(zone)) {
                    super::super::vr_log::line(&format!("camera tools: press {zone:?} {action:?} by the {} hand, {} (ms {})", if h == 0 { "left" } else { "right" }, if pressed.clicked { "taken" } else { "nothing under it" }, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()))); // i18n: not shown (a log's line)
                }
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
        if let Some(camera) = self.camera_plane_now.filter(|_| camera_too) {
            turn.menus_up.push(super::super::worlds::stereo::MenuBox { place: camera.frame, width: camera_track::PANEL_SIZE[0] * camera.unit, height: camera_track::PANEL_SIZE[1] * camera.unit });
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
        if (self.panels.sheet_open() || self.panels.web_pointed()) && !cx.world_status.small_held && cx.input_read && !(cx.actions.sticks_taken()[scroll] && turn.stick_spots[scroll].is_some()) {
            if let Some(pads) = *cx.pads.get_or_insert_with(|| cx.actions.pads(cx.steamvr)) {
                self.panels.stick(pads.sticks[scroll].y, dt, cx.snap);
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
        turn.sheet_presented = self.show(&mut cx, &quads, &placing);
        for h in 0..2 {
            if let Some(zone) = self.trigger_owner[h].filter(|&z| !self.sent.accepts_input(z) || !sheet_pressable(z, self.sheet_unshown)) {
                super::super::vr_log::line(&format!("trigger release: hand {h}, {zone:?} hidden or not submitted")); // i18n: not shown (diagnostics)
                self.trigger_owner[h] = None;
                self.block.set(h, false);
                self.camera_triggers[h].leave();
                self.panel_press[h] = false;
                cx.actions.set_block(self.block.blocked());
            }
        }
        #[cfg(windows)]
        self.panels.video_visibility(cx.snap, true, self.sent.0.get(&Zone::CameraVideo).is_some_and(|p| p.shown.0 == Some(true) && p.alpha.0.is_some_and(|a| a > 0.)));
        self.camera_parts_seen.clear();
        if camera_now.is_some() {
            for (base, placed) in &quads {
                if on_the_hand(placed.zone) {
                    let actual = presented_camera_quad(*base, self.sent.0.get(&placed.zone), true);
                    if actual.width > 0. { self.camera_parts_seen.insert(placed.zone, actual.transform); }
                }
            }
        }
        // The flight recorder: each button's middle and size where it is seen, once a second while the tools show and when a change of
        // place has landed, so a press that missed in a headset can be laid against where the button was (and the sandbox aims from it).
        let landed = self.camera_flying_said && self.camera_flights.is_empty();
        self.camera_flying_said = !self.camera_flights.is_empty();
        // In a build the VR sandbox started, the same every frame to its press script (`PARTS_FEED_PORT`): it aims where each part is seen.
        let feed = parts_feed();
        let said = camera_now.is_some() && !self.camera_parts_seen.is_empty() && (landed || self.camera_parts_said.due(parts_line_every()));
        if let Some(camera) = camera_now.filter(|_| !self.camera_parts_seen.is_empty() && (said || feed.is_some())) {
            let mut parts = Vec::new();
            for (base, placed) in &quads {
                let Some(p) = self.panels.all().find(|p| p.zone == placed.zone && Zone::CAMERA.contains(&p.zone)) else { continue };
                let quad = presented_camera_quad(*base, self.sent.0.get(&placed.zone), p.shown);
                if quad.width <= 0. { continue; }
                let pose = quad.transform;
                for item in &p.items {
                    let r = item.rect;
                    // Where it is drawn (`camera_cluster::target`, what the generous hit measures from); what is not pressable, its rect.
                    let (c, radius) = super::panels::camera_cluster::target(item).unwrap_or((r.center(), r.width().min(r.height()) / 2.0));
                    let (cx, cy) = (c.x, c.y);
                    let (u, v) = (cx / p.logical.x.max(1.0), cy / p.logical.y.max(1.0));
                    let at = space::apply(&pose, [(u - 0.5) * quad.width, (0.5 - v) * quad.height, 0.0]);
                    parts.push(format!("{{\"zone\":\"{:?}\",\"action\":\"{:?}\",\"at\":[{:.4},{:.4},{:.4}],\"r\":{:.4}}}", p.zone, item.action, at[0], at[1], at[2], radius / p.logical.x.max(1.0) * quad.width));
                }
            }
            let m = camera.frame.m;
            let camera = (0..3).flat_map(|i| (0..4).map(move |j| format!("{:.4}", m[i][j]))).collect::<Vec<_>>().join(",");
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let held = self.camera_reckon.held_hand().map_or("null".to_owned(), |h| h.to_string());
            let body = format!("\"on\":\"{tools_on:?}\",\"held\":{held},\"landed\":{landed},\"camera\":[{camera}],\"parts\":[{}]", parts.join(","));
            if said {
                super::super::vr_log::line(&format!("camera tools: parts {{\"ms\":{ms},{body}}}")); // i18n: not shown (a log's line)
            }
            if let Some(socket) = feed {
                let aimed = self.camera_aimed;
                let lifted = aimed.lifted.map_or("null".to_owned(), |z| format!("\"{z:?}\""));
                // Report the item actually hovered by the active pointer, including Line up.
                let lit = self.panels.all().find_map(|p| {
                    let i = p.hover?;
                    let item = p.items.get(i)?;
                    (Zone::CAMERA.contains(&p.zone) && item.action != super::Action::Idle &&
                        self.sent.0.get(&p.zone).is_some_and(|s| s.shown.0 == Some(true)))
                        .then_some((p.zone, item.action))
                });
                let pointed: [String; 2] = std::array::from_fn(|h| lit.filter(|_| self.active == Some(h))
                    .map_or("null".to_owned(), |(zone,action)| format!("\"{zone:?}|{action:?}\"")));
                // The Quick Menu's tiles and a sheet's items where they are seen, so the sandbox's script reaches a sheet's slider with the
                // camera up (camera-layout-9: a slider held across the camera's parts). Each item's middle, half its width and the panel's across.
                let others: Vec<String> = quads.iter().filter(|(_, placed)| Zone::QUICK_MENU.contains(&placed.zone) || placed.zone == Zone::Takeover).filter_map(|(base, placed)| {
                    let p = self.panels.all().find(|p| p.zone == placed.zone)?;
                    // A sheet's page has no overlay of its own (it is drawn on its back's, `has_overlay`): where it was placed this turn.
                    let told = presented_camera_quad(*base, self.sent.0.get(&placed.zone), p.shown);
                    let quad = if told.width > 0. { told } else if p.shown { *base } else { told };
                    let across = space::unit(space::axis(&quad.transform, 0))?;
                    (quad.width > 0.).then(|| p.items.iter().filter(|item| item.action != super::Action::Idle).map(|item| {
                        let c = item.rect.center();
                        let (u, v) = (c.x / p.logical.x.max(1.0), c.y / p.logical.y.max(1.0));
                        let at = space::apply(&quad.transform, [(u - 0.5) * quad.width, (0.5 - v) * quad.height, 0.0]);
                        let half = item.rect.width() / 2.0 / p.logical.x.max(1.0) * quad.width;
                        let r = item.rect.width().min(item.rect.height()) / 2.0 / p.logical.x.max(1.0) * quad.width;
                        format!("{{\"zone\":\"{:?}\",\"action\":\"{:?}\",\"at\":[{:.4},{:.4},{:.4}],\"r\":{r:.4},\"half\":{half:.4},\"across\":[{:.4},{:.4},{:.4}]}}", p.zone, item.action, at[0], at[1], at[2], across[0], across[1], across[2])
                    }).collect::<Vec<_>>())
                }).flatten().collect();
                let datagram = format!("{{\"qpc_ns\":{},\"ms\":{ms},\"firm\":{:.3},\"lifted\":{lifted},\"flying\":{},\"pointed\":[{},{}],\"others\":[{}],{body}}}", orbiters_core::clock::now_ns(), aimed.firm, !self.camera_flights.is_empty(), pointed[0], pointed[1], others.join(","));
                let _ = socket.send_to(datagram.as_bytes(), (std::net::Ipv4Addr::LOCALHOST, PARTS_FEED_PORT));
            }
        }

        self.last_shown = true;
        let facts = &self.panels.facts;
        let small = if cx.world_status.small_taken { "small-taken" } else if cx.world_status.small_docked { "small-in-its-hole" } else if cx.world_status.small { "small" } else { "" };
        self.moments.see(cx.steamvr, format!("{menu:?} {:?} {:?} {small}", facts.sheet, facts.pointed)); // i18n: not shown (a file's name)
        turn
    }

    /// Whether VRChat's Quick Menu is where the buttons say (I-qm-leave, Enzo 2026-11-13): after a click VRChat got while it is taken as open (one of its own buttons
    /// may have opened its Main Menu in its place), and after the menu button, its row of tabs is looked for in the eye's picture where Orbiters' plane is seen.
    fn quick_menu_looks(&mut self, cx: &Cx<'_, '_>, now: Instant) {
        use super::qm_buttons::{Ask, Look, Sight, Verdict};
        let open = self.buttons.open();
        if open != self.qm_taken {
            // What VRChat's menu is taken as, and why, at each change: everything of ours follows it (batch 1213: our parts went away with the
            // wheel still up after a press on them, and nothing said why).
            super::super::vr_log::line(&format!("menu buttons: {:?} -> {open:?}: {}", self.qm_taken, self.buttons.why())); // i18n: not shown (a log's line)
            self.qm_clicks.reset();
            self.buttons.check_after_change(&mut self.qm_check, now);
            if matches!(open, Open::Wheel(_)) {
                self.wheel_check.start(now);
                self.pointing_since = now;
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
        let menu_hand = match open {
            Open::QuickMenu(hand) => Some(hand),
            Open::Closed | Open::Wheel(_) => self.buttons.last_hand(),
        };
        if let Some(hand) = menu_hand.filter(|_| cx.input_read) {
            let triggers = cx.actions.orbit_triggers(cx.steamvr, self.block.blocked());
            let pointing = std::array::from_fn(|i| i != hand);
            if matches!(open, Open::QuickMenu(_)) && self.qm_clicks.step(self.block.blocked(), triggers, pointing) {
                super::super::vr_log::line("quick menu: VRChat got a click: looking whether its Quick Menu is still there"); // i18n: not shown (a log's line)
                self.qm_check.clicked(now);
                // Someone is at VRChat's menu: not a menu forgotten (IDLE_OPEN).
                self.pointing_since = now;
            }
            // Where it landed, whatever is taken as open: on the Quick Menu's panel, it may be its Respawn.
            if self.menu_clicks.step(self.block.blocked(), triggers, pointing) && click_on_quick_menu(cx, hand, &self.tune) {
                super::super::vr_log::line(&format!("quick menu: VRChat got a click on its Quick Menu's panel (hand {hand}), taken as {open:?}")); // i18n: not shown (a log's line)
                self.buttons.quick_menu_activated(now, hand);
            }
        }
        let look = self.qm_sight.as_mut().and_then(|s| s.take());
        if let (Open::Wheel(hand), Some(Look::Wheel(at, found))) = (open, &look) {
            let visible = self.wheel_check.visible(now);
            if self.wheel_check.gone(now, *at, *found) && !self.buttons.said_by_person {
                self.buttons.wheel_gone(hand);
                if self.buttons.open() == Open::Closed {
                    self.camera_search.begin(now);
                }
                return;
            }
            if self.wheel_check.visible(now) {
                self.pointing_since = now;
            }
            if !visible && self.wheel_check.visible(now) {
                super::super::vr_log::line("menu buttons: wheel confirmed in the eye"); // i18n: not shown (diagnostics)
            }
        }
        let tabs = match look { Some(Look::Tabs(n)) => Some(n), _ => None };
        if let Some(found) = tabs.filter(|&found| self.qm_check.accept(now, found)) {
            if matches!(open, Open::QuickMenu(_)) && found.is_some_and(|n| n >= super::qm_buttons::SEEN_AT_LEAST) {
                // Seen there: what is taken as open is so (IDLE_OPEN).
                self.pointing_since = now;
            }
            let verdict = self.qm_check.found(found, matches!(open, Open::QuickMenu(_)));
            super::super::vr_log::line(&format!("quick menu: tabs found {found:?} in the eye's picture, taken as {open:?}, looked after {:?}, verdict {verdict:?}", self.qm_check.why())); // i18n: not shown (a log's line)
            if let Some(verdict) = verdict {
                self.buttons.apply_look(verdict);
                if verdict == Verdict::There {
                    let hand = self.buttons.last_hand();
                    let result = self.buttons.open();
                    crate::mismatch::menu_event(&format!("menu correction source eye hand {hand:?} tabs {found:?} prior {open:?} result {result:?}")); // i18n: not shown (diagnostics)
                }
            }
        }
        let hand = match open {
            Open::QuickMenu(hand) => Some(hand),
            Open::Closed | Open::Wheel(_) => self.buttons.last_hand(),
        };
        // Invisible predictions skip the normal rendered-menu idle path.
        if matches!(open, Open::Wheel(_)) && !self.buttons.said_by_person && !self.wheel_check.visible(now)
            && now.saturating_duration_since(self.pointing_since) >= IDLE_OPEN {
            self.buttons.reset_because("wheel out of sight for IDLE_OPEN"); // i18n: not shown (diagnostics)
            return;
        }
        if self.buttons.open() != open || self.qm_sight.as_ref().is_some_and(|s| s.busy) {
            return;
        }
        let tabs = cx.snap.settings.orbit.around_quick_menu() && self.qm_check.look_now(now);
        let (hand, wheel) = match open {
            Open::Wheel(h) if !tabs && self.wheel_check.due(now) => (h, Some(now)),
            _ if tabs => (match hand { Some(h) => h, None => return }, None),
            _ => return,
        };
        let mut poses = [Pose::default(); MAX_DEVICES];
        cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
        let role = if hand == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        let Some(device) = cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid) else { return };
        if !poses[0].pose_is_valid {
            return;
        }
        let grip = &poses[device as usize].device_to_absolute;
        let plane = if wheel.is_some() {
            self.wheel_check.ask(now);
            wheel_plane(grip, hand, &self.tune, wheel_scale(self.wheel_fractions[hand], 1.0))
        } else {
            quick_menu_plane(grip, hand, &self.tune, cx.snap.settings.orbit.vr_size)
        };
        let eye = space::compose(&poses[0].device_to_absolute, &cx.steamvr.eye_to_head(vr::compositor::Eye::Left));
        let raw = cx.steamvr.projection_raw(vr::compositor::Eye::Left);
        if self.qm_sight.is_none() {
            let Ok(compositor) = cx.steamvr.compositor() else { return };
            self.qm_sight = Some(Sight::start(compositor.mirror_source(), cx.steamvr.dxgi_adapter_index()));
        }
        if let Some(sight) = self.qm_sight.as_mut() {
            sight.ask(Ask { eye, raw, plane, wheel });
        }
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, quads: &[(Quad, Placed)], placing: &[Placing]) -> Option<Duration> {
        let (overlay, presenter) = (cx.overlay, &mut *cx.presenter);
        // The sheet's back and its page are one picture, shown by the back's overlay.
        let page_at = self.panels.all().find(|p| p.zone == Zone::SheetBack).zip(self.panels.takeover.as_ref()).and_then(|(back, page)| page_row(back, page));
        let mut short = false;
        let mut sheet_presented: Option<Duration> = None;
        if page_at.is_none() {
            self.sheet.leave();
            #[cfg(windows)]
            if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                gpu.clear_caches();
            }
        }

        let mut handled_by_gpu = false;
        // The GPU sheet is used only while SteamVR takes our textures from the presenter's device: while that device is lost or refused (raw
        // pixels for a while), or the GPU sheet is switched off, the sheet goes the processor's way, as before.
        #[cfg(windows)]
        let device_now = if page_at.is_some() && !self.gpu_sheet_failed && !super::gpu_sheet::switched_off() { presenter.d3d11() } else { None };
        #[cfg(windows)]
        {
            let on_gpu = device_now.is_some();
            if on_gpu != self.gpu_sheet_used {
                // From one way to the other: the way taken now paints the sheet whole (the other's picture of it is not this one's).
                self.gpu_sheet_used = on_gpu;
                self.sheet.leave();
                for p in self.panels.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                    p.dirty = true;
                    p.painted = false;
                }
                if let Some(p) = self.panels.takeover.as_mut() {
                    p.dirty = true;
                    p.painted = false;
                }
                if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                    gpu.clear_caches();
                }
            }
        }
        #[cfg(windows)]
        if let (Some(top), Some((dev, ctx))) = (page_at, device_now) {
            {
                {
                    let dev_id = windows::core::Interface::as_raw(&dev) as usize;
                    if self.gpu_sheet.as_ref().is_none_or(|(id, _)| *id != dev_id) {
                        match super::gpu_sheet::GpuSheetRenderer::new(dev.clone(), ctx.clone()) {
                            Ok(r) => self.gpu_sheet = Some((dev_id, r)),
                            Err(e) => {
                                super::super::vr_log::line(&format!("vr gpu sheet unavailable, falling back to CPU painter: {e}")); // i18n: not shown (a log's line)
                                self.gpu_sheet = None;
                                self.gpu_sheet_failed = true;
                            }
                        }
                    }
                }
            }
            if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
                let sheet_began = Instant::now();
                let mut not_shown = Vec::new();
                let (handles, refused, key, handed) = (&mut self.handles, &mut self.refused, &self.key, &mut self.handed);
                let painted = self.panels.paint_vr_gpu(
                    cx.snap,
                    top,
                    |panel, changed| {
                        if matches!(panel.zone, Zone::SheetBack | Zone::Takeover) {
                            return;
                        }
                        let handle = part_handle(&mut *handles, &mut *refused, overlay, key, panel.zone, &mut short);
                        let shown = handle != 0 && presenter.show_part(overlay, handle, panel.pixels(), panel.px[0], panel.px[1], changed);
                        count_handed(&mut *handed, panel.zone, shown);
                        if !shown {
                            not_shown.push(panel.zone);
                        }
                    },
                    gpu,
                );
                self.panels.not_presented(&not_shown);
                match painted {
                    Ok(updated) => {
                        let to_present = updated.or_else(|| {
                            if !self.sheet_unshown {
                                return None;
                            }
                            let back_px = self.panels.list.iter().find(|p| p.zone == Zone::SheetBack)?.px;
                            let page_px = self.panels.takeover.as_ref()?.px;
                            (gpu.has_back(back_px) && gpu.has_page(page_px)).then_some((top, back_px))
                        });
                        if let Some((compose_top, back_px)) = to_present {
                            let handle = part_handle(&mut self.handles, &mut self.refused, overlay, &self.key, Zone::SheetBack, &mut short);
                            let shown = handle != 0
                                && presenter.present_rendered(overlay, handle, back_px[0], back_px[1], |_, _, dst| {
                                    gpu.compose_vr_sheet(dst, compose_top)
                                }) == Some(true);
                            self.sheet_unshown = !shown;
                            count_handed(&mut self.handed, Zone::SheetBack, shown);
                            if shown {
                                sheet_presented = Some(sheet_began.elapsed());
                            }
                        }
                        handled_by_gpu = true;
                    }
                    Err(e) => {
                        super::super::vr_log::line(&format!("vr gpu sheet render failed, falling back to CPU painter: {e}")); // i18n: not shown (a log's line)
                        self.gpu_sheet = None;
                        self.gpu_sheet_failed = true;
                        for p in self.panels.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                            p.dirty = true;
                            p.painted = false;
                        }
                        if let Some(p) = self.panels.takeover.as_mut() {
                            p.dirty = true;
                            p.painted = false;
                        }
                    }
                }
            }
        }

        if !handled_by_gpu {
            let (handles, refused, key, handed) = (&mut self.handles, &mut self.refused, &self.key, &mut self.handed);
            let worker_sheet = self.panels.stage.async_pages && page_at.is_some();
            let sheet = &mut self.sheet;
            let mut not_shown = Vec::new();
            let sheet_began = Instant::now();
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
                let shown = handle != 0 && presenter.show_part(overlay, handle, panel.pixels(), panel.px[0], panel.px[1], changed);
                count_handed(&mut *handed, panel.zone, shown);
                if !shown {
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
                count_handed(&mut self.handed, Zone::SheetBack, shown);
                // Not taken: what changed is kept and handed over again next turn, and until it shows the sheet takes no press (its
                // controls are the new picture's, what shows is the old one: verify2).
                self.sheet_unshown = sheet_unshown_after(shown, changed, &mut self.sheet.changed);
                if shown {
                    sheet_presented = Some(sheet_began.elapsed());
                }
            }
        }
        if short {
            let gone = self.give_back_hidden(overlay, presenter);
            super::super::vr_log::line(&format!("overlay: SteamVR's slots are all taken; {gone} hidden parts of ours gave theirs back")); // i18n: not shown (a log's line)
        }
        // Width, place, alpha and whether it shows told only when they differ from what this overlay was last told (SteamVR keeps
        // them, hidden or not: LIGHT-VR-5, DOV-27).
        let parts = quads.iter().zip(placing).filter_map(|((quad, placed), place)| {
            let panel = self.panels.all().find(|p| p.zone == placed.zone)?;
            let wanted = if part_shows(panel) {
                let transform = match place {
                    Placing::At(transform) => *transform,
                    Placing::Room => quad.transform,
                };
                Wanted::Shown { width: quad.width, transform, alpha: panel.appear.alpha() }
            } else {
                Wanted::Hidden
            };
            Some((panel.zone, wanted))
        });
        for zone in tell_parts(cx.overlay, &mut self.sent, &self.handles, parts) {
            if matches!(zone, Zone::CameraPeople | Zone::CameraWorld | Zone::CameraQr) {
                super::super::vr_log::line(&format!("camera first shown: ns={}, zone={:?}, provisional={}", orbiters_core::clock::now_ns(), zone, self.camera_looks < CAMERA_LOOKS_TO_SHOW || self.camera_follow.awaiting_confirmation() || !self.camera_follow.settled() || !self.camera_scale_measured())); // i18n: not shown (diagnostics)
            }
        }
        let up: Vec<Zone> = self.panels.all().map(|p| p.zone).collect();
        self.give_back_camera_parts(cx, &up);
        sheet_presented
    }

    fn release_closed_triggers(&mut self, cx: &mut Cx<'_, '_>) {
        if self.camera_triggers.iter().any(|t| t.captured()) || self.panel_press.contains(&true) {
            super::super::vr_log::line(&format!("trigger release: closed during a press, hands {:?}", self.block.blocked())); // i18n: not shown (diagnostics)
        }
        self.camera_triggers = Default::default();
        self.panel_press = [false; 2];
        self.trigger_owner = [None; 2];
        self.block.release();
        cx.actions.set_block([false; 2]);
    }

    /// Everything down and the trigger free, at once.
    fn close(&mut self, cx: &mut Cx<'_, '_>) {
        #[cfg(windows)]
        self.panels.video_visibility(cx.snap, true, false);
        self.sheet.leave();
        #[cfg(windows)]
        if let Some((_, gpu)) = self.gpu_sheet.as_mut() {
            gpu.clear_caches();
        }
        self.camera_squeezes = Default::default();
        self.release_closed_triggers(cx);
        self.grip_block.release();
        cx.actions.set_grip_block([false; 2]);
        self.grip_was = [false; 2];
        self.panels.set_open(None, Vec::new(), cx.snap);
        self.panels.menu_turn(cx.snap);
        tell_parts(cx.overlay, &mut self.sent, &self.handles, std::iter::empty());
        self.give_back_camera_parts(cx, &[]);
        self.camera_jelly.clear();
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
    #[test]
    fn hidden_or_rejected_sheet_cannot_own_a_trigger_even_beside_live_tiles() {
        use super::{Sent, Zone};
        let mut sent = Sent::default();
        let back = sent.to(Zone::SheetBack, 7);
        back.shown.0 = Some(true);
        back.alpha.0 = Some(1.);
        back.width.0 = Some(0.4);
        back.transform.0 = Some(Default::default());
        assert!(sent.accepts_input(Zone::Takeover));
        sent.to(Zone::WingAll, 8).shown.0 = Some(true);
        sent.to(Zone::SheetBack, 7).alpha.0 = Some(0.);
        assert!(!sent.accepts_input(Zone::Takeover));
        sent.to(Zone::SheetBack, 7).alpha.0 = Some(1.);
        sent.to(Zone::SheetBack, 7).shown.0 = None;
        assert!(!sent.accepts_input(Zone::Takeover));
        sent.to(Zone::SheetBack, 7).shown.0 = Some(false);
        assert!(!sent.accepts_input(Zone::SheetBack));
    }

    /// Review of nightly.64, R7: the usage records say a part of ours was drawn or is up only where SteamVR took it. A hand-over with no overlay (all
    /// slots taken) or one SteamVR refused counts nothing; VRChat's own menu up with nothing of ours is not "our panels up"; a show SteamVR refused
    /// is not up either.
    #[test]
    fn the_records_count_what_steamvr_took_alone() {
        use super::{count_handed, ours_up, Sent, Zone};
        let mut handed = std::collections::HashMap::new();
        count_handed(&mut handed, Zone::SheetBack, false);
        count_handed(&mut handed, Zone::Takeover, false);
        assert!(handed.is_empty(), "nothing reached SteamVR: {handed:?}");
        count_handed(&mut handed, Zone::SheetBack, true);
        assert_eq!(handed.get(&Zone::SheetBack), Some(&1));
        let mut sent = Sent::default();
        assert!(!ours_up(&sent), "nothing of ours told: VRChat's menu alone");
        sent.to(Zone::SheetBack, 7).shown.send(true, |_| Err::<(), i32>(10));
        assert!(!ours_up(&sent), "a show SteamVR refused");
        sent.to(Zone::SheetBack, 7).shown.send(true, |_| Ok::<(), i32>(()));
        assert!(ours_up(&sent), "a show SteamVR took");
        sent.to(Zone::SheetBack, 7).shown.send(false, |_| Ok::<(), i32>(()));
        assert!(!ours_up(&sent), "hidden again");
    }

    /// Review of 2b8b3f69: on the hand-mounted Quick Menu a sheet out of a tile was told to SteamVR at its full size's place, on the old spring, with a
    /// shrunk width, and its page's laser target scaled about another point than the picture holding the page's rows. Every part of the sheet is one
    /// rectangle a turn, grown about the tile pressed, and the hand's quad and the room's are made from it: the page keeps its place on its back all the way.
    #[test]
    fn a_sheet_out_of_a_tile_is_one_rectangle_in_the_room_and_on_a_hand() {
        use super::{clear_of_sheet_at, lies_now, Plane, Zone};
        use crate::overlay::orbit::zones;
        let (back, page) = (zones::in_units(Zone::SheetBack), zones::in_units(Zone::Takeover));
        let tile = egui::pos2(-430.0, 70.0);
        let mut appear = crate::overlay::orbit::Appear::out_of(tile, back.rect.center());
        appear.step(0.022);
        let (_, size) = appear.morph().expect("on its way");
        assert!(size > crate::overlay::orbit::MORPH_FROM && size < 0.999, "between the tile and its place: {size}");
        // A spring's way out that a part of a morphing sheet must not take.
        let outward = -17.0;
        let near = |a: egui::Vec2, b: egui::Vec2| (a - b).length() < 1e-3;
        let mut grown = Vec::new();
        for part in [back, page] {
            let rest = clear_of_sheet_at(part, true, 1.0);
            let (lies, depth) = lies_now(part, &appear, outward, true, 1.0, false);
            assert_eq!(depth, 0.0, "{:?}: nothing of the old spring", part.zone);
            assert!(near(lies.rect.min - tile, (rest.rect.min - tile) * size) && near(lies.rect.max - tile, (rest.rect.max - tile) * size), "{:?}: every point as far from the tile as its size says", part.zone);
            grown.push((rest, lies));
        }
        let ((back_rest, back_now), (page_rest, page_now)) = (grown[0], grown[1]);
        assert!(near(page_now.rect.min - back_now.rect.min, (page_rest.rect.min - back_rest.rect.min) * size), "the page lies on its rows of the back's picture");
        // The room's plane and a hand's give the same quad of it, each in its own frame: its middle where the rectangle's is, its width the rectangle's.
        let mut frame = super::Matrix34::IDENTITY;
        frame.m[0][3] = 0.3;
        for plane in [Plane { frame: super::Matrix34::IDENTITY, unit: 0.001 }, Plane { frame, unit: 0.0012 }] {
            let (b, p) = (plane.quad(&back_now, 0.0, 0.0), plane.quad(&page_now, 0.0, 0.0));
            let between = [p.transform.m[0][3] - b.transform.m[0][3], p.transform.m[1][3] - b.transform.m[1][3]];
            let wanted = (page_now.rect.center() - back_now.rect.center()) * plane.unit;
            assert!((between[0] - wanted.x).abs() < 1e-6 && (between[1] + wanted.y).abs() < 1e-6, "{between:?} against {wanted:?}");
            assert!((p.width / b.width - page_rest.rect.width() / back_rest.rect.width()).abs() < 1e-5, "both as much smaller");
        }
        // In a plane of its own it grows about its own middle; at rest it is where it rests, on its spring's last step.
        let (own, _) = lies_now(back, &appear, outward, true, 1.0, true);
        assert!(near(own.rect.center() - egui::Pos2::ZERO, back_rest.rect.center() - egui::Pos2::ZERO));
        let rested = crate::overlay::orbit::Appear::new(0, false);
        assert_eq!(lies_now(page, &rested, 0.0, true, 1.0, false), (page_rest, 0.0));
        let side = zones::in_units(Zone::WING[0]);
        assert_eq!(lies_now(side, &appear, outward, true, 1.0, false), (clear_of_sheet_at(side, true, 1.0), -outward), "a side tile is no part of it");
    }

    #[test]
    fn camera_reposition_keeps_a_confirmed_panel_from_the_outline_and_learnt_offset() {
        use super::super::camera_reckon::Resync;
        use super::{Duration, Instant, Measuring};
        let opened = Instant::now();
        let later = opened + Duration::from_secs(8);
        let mut opening = Measuring { opened: Some(opened), ..Measuring::default() };
        let mut sync = Resync::default();
        let offset = [0.008, 0.0, 0.001];
        assert!(opening.reads_outline(later, false, sync.on_marks()));
        assert!(sync.apply_learnt_offset(offset, false));
        sync.repositioned();
        assert!(!opening.reads_outline(later, false, sync.on_marks()));
        assert!(!sync.apply_learnt_offset(offset, false));
        opening.by_person = true;
        assert!(opening.reads_outline(later, false, sync.on_marks()));
        assert!(!sync.apply_learnt_offset(offset, true));
        assert!(!opening.reads_outline(later, true, sync.on_marks()));
        assert!(!opening.reads_outline(opened, false, sync.on_marks()));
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
        super::publish_camera_panel(&frame, unit);
        let got = *orbiters_core::locks::Locked::locked(&super::CAMERA_PANEL);
        let (at, _, published) = got.expect("published");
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
            fn transform(&self, h: u64, _: &super::Matrix34) -> Result<(), i32> {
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
        let wanted = |i: usize, x: f32| Wanted::Shown { width: 0.1 + i as f32 / 100.0, transform: at(x + i as f32), alpha: 1.0 };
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
    fn action_menu_percentage_is_per_hand_and_the_rim_clears_the_game() {
        assert_eq!(action_menu_sizes(), [None; 2], "no real registry in tests");
        for bad in [f64::NAN, f64::INFINITY, -1.0, 100.0] {
            assert_eq!(wheel_fraction(&bad.to_le_bytes()), None);
        }
        assert_eq!(wheel_fraction(&[1, 0, 0, 0]), None);
        assert_eq!(wheel_scale(None, 1.25), 1.25);
        let tune = Tune::default();
        for hand in 0..2 {
            for (fraction, radius) in [(0.5f64, 0.1018), (0.75, 0.1196), (1.0, 0.1374)] {
                let setting = wheel_fraction(&fraction.to_le_bytes());
                assert_eq!(setting, Some(fraction as f32));
                for size in orbiters_core::settings::OrbitSettings::VR_SIZES {
                    let plane = wheel_plane(&grip(), hand, &tune, wheel_scale(setting, size));
                    for zone in Zone::WHEEL {
                        if let Some(ring) = zone.ring() {
                            assert!(ring.inner * plane.unit > radius, "{hand} {zone:?} {fraction} {size}");
                        }
                    }
                }
            }
        }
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

    /// A click on VRChat's Quick Menu's panel at `ms` (hand 1 pointing at hand 0's menu unless said).
    fn click(b: &mut MenuButtons, t0: Instant, ms: u64) {
        b.quick_menu_activated(at(t0, ms), 0);
    }

    /// A line of VRChat's stamped with the second from `second_ms` (whole seconds), read at `read`.
    fn line(b: &mut MenuButtons, t0: Instant, second_ms: u64, room: bool, read: u64) -> Option<Instant> {
        b.vrchat_moved_player(at(t0, second_ms + 1000), room, at(t0, read))
    }

    /// Enzo, 2026-12-08 (0.3.14-nightly.14): "When I click the button respawn in the quick menu it closes it but not the overlay menu." His session: the
    /// Quick Menu opened by a tap, VRChat got a click at 02:47:44, its log wrote `Setting seated play mode: False` in that very second, every look at the eye's
    /// picture said "row not in view", and ours stayed until his next press (which VRChat took as opening its menu again: out of step). A seat's line closes
    /// ours only after a click on the Quick Menu's panel (a seat may leave it up); a room left or joined closes it.
    #[test]
    fn vrchat_moving_the_player_closes_the_quick_menus_parts() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 236)], 300), Open::QuickMenu(0));
        // The nominal Respawn: its click at 2.5 s, the line names that second and is read a little after it.
        click(&mut b, t0, 2500);
        assert_eq!(line(&mut b, t0, 2000, false, 3200), Some(at(t0, 2600)), "taken CLICK_TO_LINE after the click");
        assert_eq!(b.open(), Open::Closed, "VRChat closed its Quick Menu: ours go");
        assert!(b.why().contains("Respawn"), "{}", b.why());
        assert_eq!(b.activations(), 0, "a click counts once");
        // The next tap opens it again, not taken as closing it.
        assert_eq!(run_span(&mut b, t0, &[(0, 4000, 4100)], 3300, 4200), Open::QuickMenu(0));
        // A seat with VRChat's Quick Menu up: the same line, no click on the menu. Ours stay.
        assert_eq!(line(&mut b, t0, 5000, false, 6200), None);
        assert_eq!(run_span(&mut b, t0, &[], 6200, 8400), Open::QuickMenu(0), "a station: VRChat's Quick Menu stays up");
        // A click that came after the line's second did not cause it.
        click(&mut b, t0, 9500);
        assert_eq!(line(&mut b, t0, 8000, false, 9600), None);
        assert_eq!(run_span(&mut b, t0, &[], 9600, 11800), Open::QuickMenu(0));
        // Go Home: a room left closes it, click seen or not.
        assert_eq!(line(&mut b, t0, 12000, true, 13100), Some(at(t0, 12000)), "no click: the start of its second");
        assert_eq!(b.open(), Open::Closed);
        assert!(b.why().contains("room"), "{}", b.why());
        // The join that follows a room left (a rejoin) has nothing more to close, and a tap during the load opens the Quick Menu.
        line(&mut b, t0, 13000, true, 14100);
        assert_eq!(run_span(&mut b, t0, &[(1, 15000, 15100)], 14100, 15200), Open::QuickMenu(1));
        // The world's arrival, a spawn's seated line with no click, leaves it.
        assert_eq!(line(&mut b, t0, 18000, false, 19100), None);
        assert_eq!(run_span(&mut b, t0, &[], 19100, 21300), Open::QuickMenu(1));
        // A rejoin's lines older than that tap say nothing of it: put before it, the tap opens what it closed.
        line(&mut b, t0, 13800, true, 21400);
        assert_eq!(b.open(), Open::QuickMenu(1), "a room from before the tap that opened it");
        // A wheel lives on its held button: a move does not take it.
        let mut b = fresh(t0);
        b.step([true, false], at(t0, 100));
        assert_eq!(b.step([true, false], at(t0, 100) + HOLD + Duration::from_millis(50)), Open::Wheel(0));
        assert_eq!(b.step([false, false], at(t0, 100) + HOLD + Duration::from_millis(100)), Open::Wheel(0), "let go: it stays");
        line(&mut b, t0, 2000, true, 3100);
        assert_eq!(b.open(), Open::Wheel(0));
    }

    /// The fast Respawn (verification of b1208, R2): the Quick Menu opened and its Respawn clicked within one second of the clock's, the line of that second
    /// read after. The click on the Quick Menu's panel, after the press, tells the move from the press.
    #[test]
    fn a_respawn_within_the_second_the_quick_menu_opened_closes_it() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 1100, 1180)], 1250), Open::QuickMenu(0));
        click(&mut b, t0, 1700);
        assert!(line(&mut b, t0, 1000, false, 2300).is_some());
        assert_eq!(b.open(), Open::Closed, "Respawn clicked 0.6 s after the opening tap");
        // A room left in the second of the tap that opened the Quick Menu, no click: the tap is taken as after it ("Menu should be off" clears it if not).
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 1100, 1180)], 1250), Open::QuickMenu(0));
        line(&mut b, t0, 1000, true, 2300);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // Read while the menu button is held: that press found VRChat's menu gone, and its release opens it.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 200)], 300), Open::QuickMenu(1));
        b.quick_menu_activated(at(t0, 1500), 1);
        b.step([false, true], at(t0, 3000));
        assert!(line(&mut b, t0, 1000, false, 3050).is_some());
        assert_eq!(b.open(), Open::Closed, "nothing up while the press is held");
        assert_eq!(b.step([false, false], at(t0, 3100)), Open::QuickMenu(1), "the Respawn had closed VRChat's menu: that tap opened it again");
    }

    /// The Respawn's line read after the tap that followed it (verification of b1208, R2, the other order): the tap was taken as closing the Quick Menu,
    /// VRChat had nothing up then and opened it. Once the line tells, ours open again.
    #[test]
    fn a_respawn_read_after_the_next_tap_reopens_the_quick_menu() {
        let t0 = Instant::now();
        for tap in [3500, 2900] {
            let mut b = fresh(t0);
            assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
            click(&mut b, t0, 2300);
            assert_eq!(run_span(&mut b, t0, &[(0, tap, tap + 80)], 250, tap + 200), Open::Closed, "taken as closing it");
            line(&mut b, t0, 2000, false, tap + 700);
            assert_eq!(b.open(), Open::QuickMenu(0), "the Respawn at 2.3 s closed VRChat's, the tap at {tap} ms opened it");
            // The next tap closes both.
            assert_eq!(run_span(&mut b, t0, &[(0, tap + 1000, tap + 1080)], tap + 800, tap + 1200), Open::Closed);
        }
        // Read before the tap: closed at once, the tap opens it.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
        click(&mut b, t0, 2300);
        line(&mut b, t0, 2000, false, 3100);
        assert_eq!(run_span(&mut b, t0, &[(0, 3500, 3580)], 3100, 3700), Open::QuickMenu(0));
        // A tap that closed the Quick Menu before a move that came later: the move had nothing to close.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
        assert_eq!(run_span(&mut b, t0, &[(0, 1000, 1080)], 250, 1200), Open::Closed);
        line(&mut b, t0, 2000, true, 3100);
        assert_eq!(b.open(), Open::Closed);
    }

    /// The re-check of 7085cb22 (b1208), a: a click counted as the Respawn's only where its laser was on VRChat's Quick Menu's panel, before the line,
    /// and not long before its second. VRChat's Quick Menu is up throughout each (a station or a seat leaves it): ours stay.
    #[test]
    fn only_a_click_on_the_quick_menu_before_the_line_is_a_respawn() {
        let t0 = Instant::now();
        let open = |t0| {
            let mut b = fresh(t0);
            assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
            b
        };
        // A click aimed away from the menu is no activation at all (laser_on_quick_menu): a station's line, second 2, read at 2.2, finds none.
        let mut b = open(t0);
        assert_eq!(line(&mut b, t0, 2000, false, 2200), None);
        // An unrelated click at 2.7, even on the menu's panel, after the line was read: it did not cause it, and the line is not judged again.
        click(&mut b, t0, 2700);
        assert_eq!(run_span(&mut b, t0, &[], 2700, 5000), Open::QuickMenu(0), "VRChat's menu stays up through the station");
        // A click elsewhere on the menu, a non-Respawn button, at 1.0, then sitting (the station's line, second 2): too long before.
        let mut b = open(t0);
        click(&mut b, t0, 1000);
        assert_eq!(line(&mut b, t0, 2000, false, 2400), None);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // A station entered with no click at all.
        let mut b = open(t0);
        assert_eq!(line(&mut b, t0, 2000, false, 2300), None);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // The clicks that count for a line of second 2: from CLICK_TO_LINE and the clocks' slack before it to the end of its second, and before the read.
        for (ms, counts) in [(1740, false), (1760, true), (2500, true), (3140, true), (3160, false)] {
            let mut b = open(t0);
            click(&mut b, t0, ms);
            assert_eq!(line(&mut b, t0, 2000, false, 3300).is_some(), counts, "a click at {ms} ms");
        }
        // Known: a click elsewhere on the menu within the line's own second cannot be told from the Respawn's (both logs say whole seconds).
        let mut b = open(t0);
        click(&mut b, t0, 2050);
        assert!(line(&mut b, t0, 2000, false, 2600).is_some());
        assert_eq!(b.open(), Open::Closed);
        // A click on the panel of a hand whose Quick Menu was not up then: no Respawn of that menu.
        let mut b = open(t0);
        b.quick_menu_activated(at(t0, 2500), 1);
        assert_eq!(line(&mut b, t0, 2000, false, 3200), None);
        assert_eq!(b.open(), Open::QuickMenu(0));
    }

    /// The re-check of 7085cb22 (b1208), b: the Respawn's line read after taps that followed it. What shows is what those taps did after the Respawn, in
    /// order; a late line reopens ours only where that replay says VRChat's menu is open now.
    #[test]
    fn taps_after_a_respawn_read_late_are_done_again_after_it() {
        let t0 = Instant::now();
        let open = |t0| {
            let mut b = fresh(t0);
            assert_eq!(run(&mut b, t0, &[(0, 100, 180)], 250), Open::QuickMenu(0));
            b
        };
        // Respawn click 2.300, reopening tap 2.450, log read 3.300: VRChat's menu is open, ours too.
        let mut b = open(t0);
        click(&mut b, t0, 2300);
        assert_eq!(run_span(&mut b, t0, &[(0, 2450, 2520)], 250, 3300), Open::Closed, "taken as closing it, until the line");
        line(&mut b, t0, 2000, false, 3300);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // Taps at 2.750 and 3.250 before the read: VRChat's opened again and closed again.
        let mut b = open(t0);
        click(&mut b, t0, 2300);
        assert_eq!(run_span(&mut b, t0, &[(0, 2750, 2820), (0, 3250, 3290)], 250, 3300), Open::QuickMenu(0));
        line(&mut b, t0, 2000, false, 3300);
        assert_eq!(b.open(), Open::Closed);
        // An ordinary click on the menu, a station, an intended close, then the late line: nothing reopens.
        let mut b = open(t0);
        click(&mut b, t0, 800);
        assert_eq!(run_span(&mut b, t0, &[(0, 2500, 2580)], 250, 3300), Open::Closed, "the intended close");
        assert_eq!(line(&mut b, t0, 2000, false, 3300), None);
        assert_eq!(b.open(), Open::Closed);
        // A tap in the time from the click to CLICK_TO_LINE after it is taken as before the Respawn; one later, after it.
        for (tap, after) in [(2350, false), (2450, true)] {
            let mut b = open(t0);
            click(&mut b, t0, 2300);
            run_span(&mut b, t0, &[(0, tap, tap + 30)], 250, 3300);
            line(&mut b, t0, 2000, false, 3300);
            assert_eq!(b.open(), if after { Open::QuickMenu(0) } else { Open::Closed }, "a tap at {tap} ms");
        }
        // Read long after (the reader was busy): no wait that runs out, the line takes its place among the taps.
        let mut b = open(t0);
        click(&mut b, t0, 2300);
        run_span(&mut b, t0, &[(0, 2600, 2680)], 250, 9000);
        line(&mut b, t0, 2000, false, 9000);
        assert_eq!(b.open(), Open::QuickMenu(0));
        // ... but not once older than what is kept.
        let mut b = open(t0);
        click(&mut b, t0, 2300);
        let late = 2300 + KEPT_FOR_MOVES.as_millis() as u64 + 2000;
        run_span(&mut b, t0, &[(0, 2600, 2680)], 250, late);
        assert_eq!(line(&mut b, t0, 2000, false, late), None);
        assert_eq!(b.open(), Open::Closed);
    }

    /// The re-check of 7085cb22 (b1208), c: two moves of one kind between two reads each keep their time, rooms and Respawns are taken in the log's order,
    /// and each goes where it happened among the taps.
    #[test]
    fn moves_read_together_each_take_their_own_place() {
        let t0 = Instant::now();
        // Two Respawns: clicks at 1.3 and 2.3, a tap after each (1.6, 2.6) opening VRChat's menu again; both lines read at 3.2. VRChat's is open.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 1600, 1680), (0, 2600, 2680)], 3200), Open::QuickMenu(0), "three taps, taken as open, close, open");
        click(&mut b, t0, 1300);
        click(&mut b, t0, 2300);
        assert_eq!(line(&mut b, t0, 1000, false, 3200), Some(at(t0, 1400)));
        assert_eq!(line(&mut b, t0, 2000, false, 3200), Some(at(t0, 2400)), "the second click counts: the first move's place shows its menu was up then");
        assert_eq!(b.open(), Open::QuickMenu(0));
        // A join (second 2) with the Quick Menu opened at 2.25 during it and an ordinary tab of it clicked at 2.75, read at 3.2: the join is placed at the
        // start of its second, the click is not its evidence, and our parts stay open with VRChat's menu (re-check of 113847bf).
        let mut b = fresh(t0);
        assert_eq!(run_span(&mut b, t0, &[(0, 2250, 2330)], 0, 3200), Open::QuickMenu(0));
        click(&mut b, t0, 2750);
        assert_eq!(line(&mut b, t0, 2000, true, 3200), Some(at(t0, 2000)));
        assert_eq!(b.open(), Open::QuickMenu(0));
        assert_eq!(b.activations(), 1, "the click is left for a seated line");
        // A room left (second 1) and a Respawn (click 2.3, second 2), taps at 2.1 and 2.6 between them, read together at 3.2: open.
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 2100, 2180), (0, 2600, 2680)], 3200), Open::QuickMenu(0));
        click(&mut b, t0, 2300);
        line(&mut b, t0, 1000, true, 3200);
        line(&mut b, t0, 2000, false, 3200);
        assert_eq!(b.open(), Open::QuickMenu(0), "room closed at 1.0, tap 2.1 opened, Respawn 2.4 closed, tap 2.6 opened");
        // Room left (second 3) with a tap in its second, taken as after it; joined (second 5), which closes again; the menu opened after the join stays
        // through the spawn's seated line (a join is logged 7 to 56 s before the spawn).
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(0, 100, 180), (0, 3500, 3580)], 3700), Open::Closed);
        line(&mut b, t0, 3000, true, 4100);
        assert_eq!(b.open(), Open::QuickMenu(0), "the tap in the room's second is taken as after it");
        line(&mut b, t0, 5000, true, 6100);
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run_span(&mut b, t0, &[(1, 6500, 6580)], 6100, 6700), Open::QuickMenu(1));
        assert_eq!(line(&mut b, t0, 30000, false, 30200), None);
        assert_eq!(run_span(&mut b, t0, &[], 30200, 30400), Open::QuickMenu(1));
    }

    /// The test of where a click lands: VRChat's laser on the Quick Menu's panel, margin included, and not beside it, away from it, or behind.
    #[test]
    fn a_click_is_on_the_quick_menu_where_vrchats_laser_meets_its_panel() {
        // The menu facing +Z, half a metre ahead of a laser at the origin pointing along −Z.
        let unit = 0.6336 / 704.0;
        let menu = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, -0.5]), unit };
        let laser = |x: f32, y: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.0 + y, 0.0]);
        assert!(laser_on_quick_menu(&menu, &laser(0.0, 0.0)), "its middle");
        assert!(laser_on_quick_menu(&menu, &laser((352.0 + QM_PANEL_MARGIN - 5.0) * unit, 0.0)), "within the margin");
        assert!(!laser_on_quick_menu(&menu, &laser((352.0 + QM_PANEL_MARGIN + 5.0) * unit, 0.0)), "beside it");
        assert!(!laser_on_quick_menu(&menu, &laser(0.0, -(262.0 + QM_PANEL_MARGIN + 5.0) * unit)), "below it");
        // Pointing sideways, or away from it.
        let sideways = space::from_axes([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(!laser_on_quick_menu(&menu, &sideways));
        let away = space::from_axes([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        assert!(!laser_on_quick_menu(&menu, &away));
        // VRChat's Touch laser points 40 degrees under the controller's −Z: a controller held level below the menu reaches it.
        let held = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0 + 0.5 * 40f32.to_radians().tan(), 0.0]);
        assert!(laser_on_quick_menu(&menu, &space::vrchat_touch_laser(&held)));
        assert!(!laser_on_quick_menu(&menu, &space::vrchat_touch_laser(&laser(0.0, 0.0))), "held level at its height: the laser goes under it");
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
            let mut ms = from;
            while ms <= until {
                let read: [ButtonRead; 2] = std::array::from_fn(|h| {
                    let last = edges.iter().filter(|e| e.1 == h && e.0 <= ms).last();
                    ButtonRead { down: last.is_some_and(|e| e.2), since: at_ms(last.map_or(from, |e| e.0)) }
                });
                b.step_read(read, at_ms(ms));
                if walks.iter().any(|(a, _)| ms - 11 < *a && *a <= ms) {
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
    fn the_camera_opening_closes_the_wheel_and_keeps_the_quick_menu() {
        let t0 = Instant::now();
        let mut b = fresh(t0);
        assert_eq!(run(&mut b, t0, &[(1, 100, 900)], 1000), Open::Wheel(1));
        b.camera_opened();
        assert_eq!(b.open(), Open::Closed);
        assert_eq!(run(&mut b, t0, &[(1, 1100, 1200)], 1300), Open::QuickMenu(1), "and the next press is the Quick Menu's");
        // Batch 1206: VRChat keeps its Quick Menu up with its camera (Enzo's picture), and so do we.
        b.camera_opened();
        assert_eq!(b.open(), Open::QuickMenu(1), "the Quick Menu stays with the camera");
        b.walking();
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
            laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true)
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
        assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(2));
        // In one plane, the page (the last) over its back: a tie is the page's, from either side of its middle.
        let page = sheet_place(Zone::Takeover);
        let back = sheet_place(Zone::SheetBack);
        let quads = [(plane.quad(&back, 0.0, near(Zone::SheetBack, true)), back), (plane.quad(&page, 0.0, near(Zone::Takeover, true)), page)];
        for at in [[0.1, 0.2], [0.5, 0.5], [0.9, 0.9]] {
            let target = space::apply(&quads[1].0.transform, [(at[0] - 0.5) * quads[1].0.width, (0.5 - at[1]) * quads[1].0.height, 0.0]);
            assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(target, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(1), "{at:?}");
        }
        // Its head is still its back's.
        let head = space::apply(&quads[0].0.transform, [0.0, quads[0].0.height / 2.0 - 0.01, 0.0]);
        assert_eq!(laser_on(&quads, eyes, space::unit(space::sub(head, eyes)).unwrap(), |_,_,_| true).map(|h| h.0), Some(0));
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
                    let mut places: Vec<Placed> = camera_places(right, orbiters_core::settings::CameraToolsOn::Camera);
                    camera_column_out(&mut places, 10.0, right, false);
                    for placed in places.iter().filter(|p| !matches!(p.zone, Zone::CameraScan | Zone::CameraGuide | Zone::CameraLineUp | Zone::CameraPattern | Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList | Zone::CameraShareDesk)) {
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
                let mut places: Vec<Placed> = camera_places(right, orbiters_core::settings::CameraToolsOn::Camera);
                camera_column_out(&mut places, 10.0, right, false);
                places
                    .iter()
                    .filter(|p| !matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList | Zone::CameraShareDesk))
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
                for (zone, corners) in laid.iter().filter(|(z, _)| !matches!(z, Zone::CameraScan | Zone::CameraGuide | Zone::CameraLineUp | Zone::CameraPattern)) {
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

    /// Batch 1206 (Enzo: "the buttons all have independent spring effects like the quick menu tiles by default"): each of the cluster's
    /// buttons follows on its own spring, what marks VRChat's picture stays rigid, and a laser presses a button where it is seen, mid-motion.
    #[test]
    fn the_camera_s_buttons_spring_on_their_own_and_are_pressed_where_seen() {
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let camera = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
        let moved = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.03, 1.2, -0.6]);
        let dt = 1.0 / 90.0;
        let mut jelly = HashMap::new();
        // Rigid: the caption, the corners, the count; and every part when springs are off.
        for zone in [Zone::CameraCaption, Zone::CameraScan, Zone::CameraCount, Zone::CameraWeb] {
            let placed = zones::in_units(zone);
            assert!(matches!(camera_placing(zone, &placed, &camera_part_quad(&placed, &camera, None, &head, None), true, camera.unit, &mut jelly, &mut HashMap::new(), 0.0, dt, Aimed::default(), true, None), Placing::Room), "{zone:?}");
        }
        let people = zones::in_units(Zone::CameraPeople);
        assert!(matches!(camera_placing(Zone::CameraPeople, &people, &camera_part_quad(&people, &camera, None, &head, None), false, camera.unit, &mut jelly, &mut HashMap::new(), 0.0, dt, Aimed::default(), true, None), Placing::Room));
        // Springy: each cluster button starts where it goes, then lags behind a jump of the camera, each by its own amount.
        let mut lags = Vec::new();
        let mut seen = Vec::new();
        for zone in Zone::CAMERA.into_iter().filter(|z| z.in_camera_cluster()) {
            let placed = zones::in_units(zone);
            let still = camera_part_quad(&placed, &camera, None, &head, None);
            let Placing::At(first) = camera_placing(zone, &placed, &still, true, camera.unit, &mut jelly, &mut HashMap::new(), 1.0, dt, Aimed::default(), true, None) else { panic!("{zone:?} has no spring") };
            assert!(space::length(space::sub(space::position(&first), space::position(&still.transform))) < 1e-4, "{zone:?} starts where it goes");
            let target = camera_part_quad(&placed, &moved, None, &head, None);
            let mut place = Placing::Room;
            for frame in 1..=3 {
                place = camera_placing(zone, &placed, &target, true, camera.unit, &mut jelly, &mut HashMap::new(), 1.0 + frame as f32 * dt, dt, Aimed::default(), true, None);
            }
            let Placing::At(at) = place else { panic!("{zone:?}") };
            let lag = space::length(space::sub(space::position(&target.transform), space::position(&at)));
            assert!(lag > 0.005 && lag < 0.03, "{zone:?} lags behind the move ({lag} m)");
            lags.push(lag);
            seen.push((zone, placed, target, place));
        }
        assert!(lags.windows(2).any(|w| (w[0] - w[1]).abs() > 1e-5), "each button has its own spring: {lags:?}");
        // The laser finds each where it is seen, not where it is going.
        let quads: Vec<(Quad, Placed)> = seen.iter().map(|(_, placed, target, place)| (seen_at(*target, place, true), *placed)).collect();
        let eyes = space::position(&head);
        for (i, (zone, _, target, place)) in seen.iter().enumerate() {
            let Placing::At(at) = place else { unreachable!() };
            let toward = |p: V3| space::unit(space::sub(p, eyes)).unwrap();
            let hit = laser_on(&quads, eyes, toward(space::position(at)), |_,_,_| true).unwrap_or_else(|| panic!("{zone:?} is not found where it is seen"));
            assert_eq!(hit.0, i, "{zone:?}: the laser at it found {:?}", seen[hit.0].0);
            let _ = target;
        }
        // A turn round to face the eyes from behind the camera puts it there at once, never edge-on.
        let behind = camera_at([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
        let back_head = space::from_axes([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.6, -1.2]);
        let target = camera_part_quad(&people, &behind, None, &back_head, None);
        let Placing::At(at) = camera_placing(Zone::CameraPeople, &people, &target, true, camera.unit, &mut jelly, &mut HashMap::new(), 2.0, dt, Aimed::default(), true, None) else { panic!() };
        assert!(space::dot(space::axis(&at, 2), space::axis(&target.transform, 2)) > 0.99);
    }

    /// Batch 1207: a button that swims under the laser is a bad button. Aimed at, the cluster's springs let go of their trail within
    /// FIRM_IN_S and the buttons ride the camera rigidly; the laser gone, they are springs again, and neither change jumps.
    /// Batch 1207: over VRChat's panel no part of the cluster sinks onto it, however its spring trails as the camera drops; above a hand
    /// nothing is held back, and a part higher on its spring is left as it is.
    #[test]
    fn the_cluster_never_sinks_onto_the_panel() {
        let places = camera_places(false, orbiters_core::settings::CameraToolsOn::Camera);
        let unit = super::super::camera_reckon::PANEL_WIDTH_M / camera_track::PANEL_SIZE[0];
        let dt = 1.0 / 90.0;
        for zone in [Zone::CameraQr, Zone::CameraLeftHand, Zone::CameraReposition, Zone::CameraRightHand, Zone::CameraTranslate, Zone::CameraLength] {
            let placed = places.iter().find(|p| p.zone == zone).copied().expect("laid over the camera");
            let clear = (-zones::CAMERA_HALF[1] - placed.rect.bottom()) * unit;
            assert!(clear >= zones::CAMERA_CLUSTER_GAP * unit - 1e-6, "{zone:?} clears the panel by {clear} m");
            let at = |y: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, y, -0.4]);
            let quad = |y: f32| Quad { transform: at(y), width: 0.05, height: 0.05 };
            let mut jelly = HashMap::new();
            let (mut y, mut lowest) = (1.2, 0.0_f32);
            // The camera raised at 1.5 m/s, then stopped: on its spring the part trails under its place, towards the panel.
            for frame in 0..90 {
                y += if frame < 45 { 1.5 * dt } else { 0.0 };
                let Placing::At(pose) = camera_placing(zone, &placed, &quad(y), true, unit, &mut jelly, &mut HashMap::new(), frame as f32 * dt, dt, Aimed::default(), true, None) else { panic!("{zone:?} placed") };
                lowest = lowest.max(y - space::position(&pose)[1]);
            }
            assert!(lowest <= clear + 1e-4, "{zone:?} sank {lowest} m under its place, {clear} m clear of the panel");
            // Held 2 cm lower than its clearance: lifted to it; held high: as it is.
            let low = space::offset(&at(1.2), [0.0, -(clear + 0.02), 0.0]);
            let lifted = above_the_panel(&low, &at(1.2), &placed, unit);
            assert!((1.2 - space::position(&lifted)[1] - clear).abs() < 1e-5);
            let high = space::offset(&at(1.2), [0.0, 0.03, 0.0]);
            assert_eq!(above_the_panel(&high, &at(1.2), &placed, unit), high);
        }
    }

    /// Batch 1207 sandbox: a hand at the hip points up at the cluster, 67 degrees off its facing, and one part rides its spring 1.5 cm toward
    /// the eyes.
    /// - The shared-plane comparison disagrees with the painted face by 1.8 cm.
    /// - A laser aimed through where the part is drawn reads its middle on its own face, at any angle.
    #[test]
    fn a_laser_from_below_reads_each_part_where_it_is_drawn() {
        let at = |p: V3| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p);
        let still = Quad { transform: at([0.0, 1.7, -0.4]), width: 0.05, height: 0.05 };
        let forward = Quad { transform: at([0.1, 1.7, -0.385]), width: 0.05, height: 0.05 };
        let flat = cluster_flat([still.transform, forward.transform].into_iter());
        let (facing, depth) = flat.expect("a plane");
        assert!((depth + 0.3925).abs() < 1e-6 && (facing[2] - 1.0).abs() < 1e-6);
        let hip = [0.1, 1.29, -0.22];
        let toward = space::unit(space::sub([0.1, 1.7, depth], hip)).unwrap();
        assert!(space::dot(toward, facing).abs() < 0.4, "a grazing laser");
        let own = forward.plane_hit(hip, toward).unwrap();
        assert!((own.uv[1] - 0.5).abs() * forward.height > 0.015, "on its own plane the hit slides: {:?}", own.uv);
        let read = flat_hit(&forward, flat, hip, toward).unwrap();
        assert!((read.uv[0] - 0.5).abs() < 1e-4 && (read.uv[1] - 0.5).abs() < 1e-4, "on the one plane it is the middle: {:?}", read.uv);
        assert!((read.point[2] + 0.385).abs() < 1e-5, "the beam ends on the part's face: {:?}", read.point);
        // A part turned away from the others is read on its own plane.
        let turned = Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 0.6, -0.8], [0.0, 0.8, 0.6], [0.0, 1.7, -0.4]), width: 0.05, height: 0.05 };
        assert_eq!(flat_hit(&turned, flat, hip, toward), turned.plane_hit(hip, toward));
        // Astra's review: the eye sees the part where it is drawn. A ray aimed from below through the drawn middle of the part sprung 1.5 cm
        // forward, 75 to 85 degrees off its facing, reads that middle on the part's own face, which is what the pick takes first. On the
        // one plane it lands more than a chip's radius (13.3 mm) away, so that reading only keeps the part already lit.
        for degrees in [75.0_f32, 80.0, 85.0] {
            let centre = space::position(&forward.transform);
            let (s, c) = degrees.to_radians().sin_cos();
            let from = space::sub(centre, space::scale([0.0, s, -c], 0.3));
            let aim = space::unit(space::sub(centre, from)).unwrap();
            assert!((space::dot(aim, facing).abs().acos().to_degrees() - degrees).abs() < 0.01);
            let own = forward.plane_hit(from, aim).unwrap();
            assert!((own.uv[0] - 0.5).abs() < 1e-3 && (own.uv[1] - 0.5).abs() < 1e-3, "{degrees}: its own face reads its middle: {:?}", own.uv);
            let on_flat = flat_hit(&forward, flat, from, aim).unwrap();
            assert!((on_flat.uv[1] - 0.5).abs() * forward.height > 0.0133, "{degrees}: the one plane is off by more than a chip: {:?}", on_flat.uv);
        }
    }

    /// Batch 1207: a frame whose pose read is inactive keeps the hand's last good laser for LASER_HOLD, with its age, so a press made then is
    /// pressed where the laser was and not left to VRChat; past that the hand has no laser; a read that failed whole keeps both as they were.
    #[test]
    fn a_frame_without_a_laser_keeps_the_last_good_one_a_moment() {
        let t0 = Instant::now();
        let at = |x: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.3, -0.2]);
        let hands = [Some((1, at(0.))), Some((2, at(0.)))];
        let mut hold = LaserHold::default();
        let first = hold.step(Some([None, Some(at(0.1))]), hands, t0);
        assert_eq!(first[1].map(|(m, age)| (m, age)), Some((at(0.1), Duration::ZERO)));
        assert!(first[0].is_none(), "a hand never read has none");
        // The trigger's edge falls in a frame whose pose read is inactive: the last good laser, 11 ms old.
        let edge = hold.step(Some([None, None]), hands, t0 + Duration::from_millis(11));
        assert_eq!(edge[1], Some((at(0.1), Duration::from_millis(11))));
        // A good read takes over at once.
        let back = hold.step(Some([None, Some(at(0.2))]), hands, t0 + Duration::from_millis(22));
        assert_eq!(back[1], Some((at(0.2), Duration::ZERO)));
        // Gone longer than LASER_HOLD: no laser.
        let gone = hold.step(Some([None, None]), hands, t0 + Duration::from_millis(22) + LASER_HOLD + Duration::from_millis(1));
        assert!(gone[1].is_none());
        // A failed read of the entire action set expires too.
        let mut kept = LaserHold::default();
        kept.step(Some([Some(at(0.0)), None]), hands, t0);
        assert_eq!(kept.step(None, hands, t0 + Duration::from_secs(1))[0].map(|(m, _)| m), None);
    }

    #[test]
    fn aimed_at_the_cluster_s_buttons_hold_still_on_the_camera() {
        let dt = 1.0 / 90.0;
        let at = |x: f32| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.2, -0.4]);
        let mut aim = Aimed::default();
        let mut jelly = Jelly::at(&at(0.0));
        // The camera carried at 1 m/s: on its spring the button trails.
        let mut x = 0.0;
        let mut last = space::position(&jelly.hold(&at(x), aim.firm));
        let mut trail = 0.0_f32;
        for _ in 0..45 {
            x += dt;
            jelly.step(&at(x), 1.0, 0.0, dt);
            let now = space::position(&jelly.hold(&at(x), aim.firm));
            trail = trail.max(x - now[0]);
            last = now;
        }
        assert!(trail > 0.01, "on its spring it trails ({trail} m)");
        // A laser comes onto the cluster: within FIRM_IN_S it is on its place, without a jump on the way.
        let mut frames = 0;
        while aim.firm < 1.0 {
            aim.step(true, Some(Zone::CameraWorld), dt);
            x += dt;
            jelly.step(&at(x), 1.0, 0.0, dt);
            let now = space::position(&jelly.hold(&at(x), aim.firm));
            assert!(space::length(space::sub(now, last)) < 0.025, "no jump: {:?} -> {:?}", last, now);
            last = now;
            frames += 1;
        }
        assert!(frames as f32 * dt <= FIRM_IN_S + dt, "held within FIRM_IN_S ({frames} frames)");
        for _ in 0..30 {
            x += dt;
            jelly.step(&at(x), 1.0, 0.0, dt);
            let now = jelly.hold(&at(x), aim.firm);
            assert!((space::position(&now)[0] - x).abs() < 1e-5, "rigid on the camera while aimed");
            last = space::position(&now);
        }
        assert_eq!(aim.lifted, Some(Zone::CameraWorld));
        // The laser leaves: springs again, eased, no jump.
        for _ in 0..60 {
            aim.step(false, None, dt);
            x += dt;
            jelly.step(&at(x), 1.0, 0.0, dt);
            let now = space::position(&jelly.hold(&at(x), aim.firm));
            assert!(space::length(space::sub(now, last)) < 0.025, "no jump letting go");
            last = now;
        }
        assert_eq!(aim.firm, 0.0);
        assert!(x - last[0] > 0.005, "a spring again: it trails");
    }

    /// The flight recorder keeps a session (sandbox 2026-12-06): written once a second, the parts line (~1.8 KB with the cluster's 18 parts)
    /// was 82 % of `vr-test.log`, which then rotated every ~9 minutes with the camera open, and only one old log is kept. Outside the sandbox an
    /// hour with the camera open (a landing a minute on top) stays under a quarter of the log.
    /// Batch 1213, item 2 (the owner: "when spawning the camera the overlay position is a bit off right out of the gate"): with N4N0's camera
    /// marks on the avatar worn, an opening reads them before the tools show, even where a fit kept for the avatar would have shown them at
    /// once at its guess (his nightly.48 openings: 17 to 35 mm and about 5° off); they show as soon as the marks placed them, at once when a hand
    /// takes the camera, and never later than [`SPAWN_MARKS_FOR`]. The reading runs as after a release ([`camera_reposition::AFTER_RELEASE`]).
    #[test]
    fn an_opening_with_n4n0_s_marks_shows_the_tools_where_the_marks_put_them() {
        use super::super::camera_reposition::AFTER_RELEASE;
        let t = Instant::now();
        let ms = Duration::from_millis;
        // Without the marks: as before, a kept fit shows them at once.
        let plain = Measuring { opened: Some(t), kept: true, ..Default::default() };
        assert!(plain.shown_at(t, false, false) && !plain.reading_marks(t) && !plain.spawn_window(t));
        // With them: not at the guess.
        let marks = Measuring { opened: Some(t), kept: true, awaiting_marks: true, ..Default::default() };
        assert!(!marks.shown_at(t + ms(300), false, false), "shown at the fit's guess while the marks are read");
        assert!(marks.reading_marks(t + ms(300)) && marks.spawn_window(t + ms(300)));
        // Placed by them: shown, and the reading goes on to the end of its window.
        let placed = Measuring { measured: true, ..marks.clone() };
        assert!(placed.shown_at(t + ms(300), false, false) && !placed.reading_marks(t + ms(300)) && placed.spawn_window(t + ms(2900)));
        // Taken by a hand meanwhile: at once. No reading: never later than SPAWN_MARKS_FOR.
        assert!(marks.shown_at(t + ms(100), true, false));
        assert!(!marks.shown_at(t + SPAWN_MARKS_FOR - ms(1), false, false) && marks.shown_at(t + SPAWN_MARKS_FOR, false, false));
        assert!(!marks.spawn_window(t + AFTER_RELEASE));
        assert!(SPAWN_MARKS_FOR < MEASURE_FOR && AFTER_RELEASE >= Duration::from_secs(3));
    }

    /// CT3 (review of the camera and overlay tools, batch 1214): with N4N0's marks awaited at an opening, VRChat's outline does not end the wait nor count as
    /// the marks; its correction is there for the timeout. Orderings: outline first then marks, timeout first, and VRChat's answer that the avatar has
    /// the marks coming after the opening (the rest of the opening read by them, once, the tools shown staying shown).
    #[test]
    fn the_outline_does_not_stand_for_n4n0_s_marks_at_an_opening() {
        use super::super::camera_reposition::AFTER_RELEASE;
        use super::PlacedBy;
        let t = Instant::now();
        let ms = Duration::from_millis;
        // Outline first: still waiting for the marks, still reading them.
        let mut m = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
        m.outline_placed();
        assert!(!m.measured && m.placed_by == Some(PlacedBy::Outline));
        assert!(!m.shown_at(t + ms(300), false, false), "the outline does not show the tools while the marks are awaited");
        assert!(m.reading_marks(t + ms(300)) && m.spawn_window(t + ms(300)), "the marks still read");
        // Then the marks: placed by them.
        m.marks_placed();
        assert!(m.shown_at(t + ms(400), false, false) && m.placed_by == Some(PlacedBy::Marks));
        // An outline after the marks says nothing more.
        m.outline_placed();
        assert_eq!(m.placed_by, Some(PlacedBy::Marks));
        // Timeout first: shown at SPAWN_MARKS_FOR, placed by nothing read.
        let timeout = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
        assert!(timeout.shown_at(t + SPAWN_MARKS_FOR, false, false) && timeout.placed_by.is_none());
        // Without the marks awaited, the outline places as before.
        let mut plain = Measuring { opened: Some(t), ..Default::default() };
        plain.outline_placed();
        assert!(plain.measured && plain.shown_at(t + ms(10), false, false));
        // The marks said late, 500 ms after the opening, the outline having placed it: read for the rest of the opening's window.
        let mut late = Measuring { opened: Some(t), ..Default::default() };
        late.outline_placed();
        late.shown_once = true;
        assert!(late.marks_answered_late(t + ms(500)), "armed");
        assert!(late.reading_marks(t + ms(600)) && late.spawn_window(t + ms(2900)) && !late.spawn_window(t + AFTER_RELEASE));
        assert!(late.shown_at(t + ms(600), false, false), "the tools shown stay shown");
        assert!(!late.marks_answered_late(t + ms(700)), "once");
        // Too late, or the marks already placed it: nothing armed.
        let mut after = Measuring { opened: Some(t), ..Default::default() };
        assert!(!after.marks_answered_late(t + AFTER_RELEASE));
        let mut placed = Measuring { opened: Some(t), ..Default::default() };
        placed.marks_placed();
        assert!(!placed.marks_answered_late(t + ms(500)));
    }

    /// CT1 (review of the camera and overlay tools, batch 1214): what a pause leaves and what its return reads. The marks are withdrawn once when they were
    /// asked for; at the return with the marks readable the panel is read again as at an opening (the tools wait for it, at most SPAWN_MARKS_FOR); without
    /// them nothing changes.
    #[test]
    fn a_pause_withdraws_the_marks_and_its_return_reads_the_panel_again() {
        use super::{camera_marks_withdrawn, PlacedBy};
        let asked = OrbitStatus { camera_marks: true, camera_note: Some("n".into()), ..Default::default() };
        let told = camera_marks_withdrawn(Some(&asked)).expect("withdrawn");
        assert!(!told.camera_marks && told.camera_note.as_deref() == Some("n"), "only the marks change");
        assert_eq!(camera_marks_withdrawn(Some(&told)), None, "once");
        assert_eq!(camera_marks_withdrawn(None), None);
        let t = Instant::now();
        let back = t + Duration::from_secs(20);
        let shown = Measuring { opened: Some(t), awaiting_marks: true, kept: true, avatar: Some("avtr_x".into()), shown_once: true, measured: true, placed_by: Some(PlacedBy::Marks), ..Default::default() };
        let again = shown.resumed(back, true);
        assert!(again.reading_marks(back + Duration::from_millis(100)) && again.spawn_window(back + Duration::from_millis(100)), "read again at the return");
        assert!(!again.shown_at(back + Duration::from_millis(100), false, false) && again.shown_at(back + SPAWN_MARKS_FOR, false, false));
        assert!(again.kept && again.avatar.as_deref() == Some("avtr_x"), "the opening's own facts kept");
        let plain = shown.resumed(back, false);
        assert!(plain.shown_at(back, false, false) && !plain.reading_marks(back), "without the marks: as it was");
    }

    /// CT1 follow-up (live check 2, batch 1214): back from a pause with the copy already on the marks (put before the pause), the marks
    /// confirming it place the tools at once, by the marks: not after the 1.2 s limit and said to be at the fit's place.
    #[test]
    fn a_return_after_a_pause_is_placed_by_the_marks_that_confirm_it() {
        use super::{marks_confirmed, PlacedBy};
        let t = Instant::now();
        let back = t + Duration::from_secs(25);
        let shown = Measuring { opened: Some(t), awaiting_marks: true, shown_once: true, measured: true, placed_by: Some(PlacedBy::Marks), ..Default::default() };
        let mut resync = crate::overlay::orbit::camera_reckon::Resync::default();
        resync.repositioned();
        assert!(resync.on_marks(), "the copy was put on the marks before the pause");
        let mut again = shown.resumed(back, true);
        let confirmed = back + Duration::from_millis(330);
        assert!(!again.shown_at(confirmed, false, false), "the return waits for the marks");
        marks_confirmed(&mut again, &mut resync);
        assert!(again.shown_at(confirmed, false, false) && !again.reading_marks(confirmed), "shown when the marks confirm, not at the limit");
        assert_eq!(again.placed_by, Some(PlacedBy::Marks));
        // A first confirmation at a fresh opening is still a placing too, and the copy is then on the marks.
        let mut fresh = Measuring { opened: Some(t), awaiting_marks: true, ..Default::default() };
        let mut new_resync = crate::overlay::orbit::camera_reckon::Resync::default();
        marks_confirmed(&mut fresh, &mut new_resync);
        assert!(new_resync.on_marks() && fresh.placed_by == Some(PlacedBy::Marks));
    }

    /// CT2 (review of the camera and overlay tools, batch 1214): a grip is verified by the marks whether or not the tools show (before their first showing at
    /// an opening, or with the wheel up).
    #[test]
    fn a_grip_before_the_tools_show_is_verified_and_an_empty_hand_carries_nothing() {
        use super::grips_verified;
        // The rule: Reposition on grab on, marks not said missing, the eyes readable; nothing of the tools shown.
        assert!(grips_verified(true, None, true, false) && grips_verified(true, Some(true), true, false));
        assert!(!grips_verified(false, Some(true), true, false) && !grips_verified(true, Some(false), true, false) && !grips_verified(true, Some(true), false, false));
        assert!(grips_verified(true, Some(true), false, true), "lining up");
        // Verified, a grip that misses the camera keeps the tools pinned where they lay until it is proven
        // (`camera_reckon::grip_replay::a_grip_that_misses_the_camera_carries_nothing_before_it_is_proven`).
    }

    #[test]
    fn the_parts_line_leaves_the_flight_recorder_its_session() {
        let line = 1_800u64;
        let hour = 3_600 / PARTS_LINE_EVERY.as_secs() + 60;
        assert!(hour * line < crate::overlay::vr_log::ROTATE_AT / 4, "{} KB an hour", hour * line / 1024);
        assert!(PARTS_LINE_EVERY_SANDBOX <= Duration::from_secs(1), "the sandbox's press script learns the parts from it (press.py learn)");
    }

    /// Batch 1206 round 2 (Enzo: "all the buttons actually move from their old placement to the new one individually, rather than
    /// disappearing and re-appearing"): from over the camera to above the left hand and back, every button leaves from where it was seen (no
    /// pop), each on its own clock, travels without a jump between two frames at 90 Hz, takes no press on the way, and is there (pressable,
    /// on its spring with no jump) within 0.4 s; the hand's own button comes back out of Center.
    #[test]
    fn the_camera_s_buttons_fly_to_their_new_place_one_by_one() {
        use orbiters_core::settings::CameraToolsOn;
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let camera = camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]);
        // Two hands: one beside the camera, whose tools lie inside the picture's outline as seen square to it; and Astra's, low and well to
        // the side, whose tools are clear of it, so that every flight between them is held to stay clear.
        for (grip_at, clear_ends) in [([-0.25, 1.0, -0.35], false), ([-0.45, 0.92, -0.35], true)] {
        let grip = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], grip_at);
        let hand = camera_hand_plane(&grip, &head, camera.unit).unwrap();
        let dt = 1.0 / 90.0;
        let eyes = [[-0.032, 1.6, 0.], [0.032, 1.6, 0.]];
        let lay = |on: CameraToolsOn| -> HashMap<Zone, Quad> {
            let hand = (on != CameraToolsOn::Camera).then_some(&hand);
            camera_places(false, on).into_iter().filter(|p| on_the_hand(p.zone)).map(|p| (p.zone, camera_part_quad(&p, &camera, hand, &head, Some(eyes)))).collect()
        };
        for (from, to) in [(CameraToolsOn::Camera, CameraToolsOn::LeftHand), (CameraToolsOn::LeftHand, CameraToolsOn::Camera)] {
            let (before, after) = (lay(from), lay(to));
            let seen: HashMap<Zone, Matrix34> = before.iter().map(|(z, q)| (*z, q.transform)).collect();
            let start = 5.0;
            let mut flights = flights_for(&seen, start);
            assert!(flights.contains_key(&Zone::CameraClose));
            for (zone, flight) in &flights {
                assert!(flight.start + FLIGHT_S <= start + FLIGHTS_WITHIN_S, "{zone:?} would land past the deadline");
            }
            let mut jelly = HashMap::new();
            let mut last: HashMap<Zone, V3> = HashMap::new();
            let mut arrived: HashMap<Zone, f32> = HashMap::new();
            let mut leaving = Vec::new();

            let mut crossed_checked = 0;
            let mut routed = 0;
            for frame in 0..=60 {
                let now = start + frame as f32 * dt;
                for (zone, target) in &after {
                    let placed = camera_places(false, to).into_iter().find(|p| p.zone == *zone).unwrap();
                    let flying = flights.contains_key(zone);
                    // Over the camera's panel only when the tools go back to it: on a hand they lie rigid on it (batch 1213).
                    let place = camera_placing(*zone, &placed, target, true, camera.unit, &mut jelly, &mut flights, now, dt, Aimed::default(), to == CameraToolsOn::Camera, Some((&camera, eyes)));
                    let at = match place {
                        Placing::At(m) => space::position(&m),
                        Placing::Room => space::position(&target.transform),
                    };
                    // Astra's review: no part in flight is over VRChat's picture (its outline, and the gap over its top edge), measured
                    // square to the picture. A flight whose own landing place lies there (a hand held beside the camera, here) cannot
                    // promise it: where the hand lays the tools is not this flight's to change.
                    let over = |p: V3| {
                        let rel = space::sub(p, space::position(&camera.frame));
                        let (x, y) = (space::dot(rel, space::axis(&camera.frame, 0)) / camera.unit, space::dot(rel, space::axis(&camera.frame, 1)) / camera.unit);
                        let (hw, hh) = (placed.rect.width() / 2.0, placed.rect.height() / 2.0);
                        (x.abs() < zones::CAMERA_HALF[0] + hw - 0.5 && y - hh < zones::CAMERA_HALF[1] + zones::CAMERA_CLUSTER_GAP - 0.5 && y + hh > -zones::CAMERA_HALF[1] + 0.5, x, y)
                    };
                    let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                    if flying && !over(space::position(&target.transform)).0 && !over(space::position(was)).0 {
                        let (o, x, y) = over(at);
                        assert!(!o, "{from:?} to {to:?}: {zone:?} over the picture at {now} ({x:.1}, {y:.1})");
                        crossed_checked += 1;
                    }
                    if frame == 0 {
                        let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                        routed += usize::from(around_the_picture(space::position(was), space::position(&target.transform), &camera, &placed).is_some());
                        assert!(space::length(space::sub(at, space::position(was))) < 1e-4, "{zone:?} pops at the start");
                        leaving.push(*zone);
                    }
                    if let Some(prev) = last.get(zone) {
                        // A slide, never a jump: no frame takes more than a tenth of the way (its flight has 23 frames at 90 Hz).
                        let was = seen.get(zone).or(seen.get(&Zone::CameraReposition)).unwrap();
                        // The way is the flight's own, round the picture where the straight one would cross it.
                        let (a, b) = (space::position(was), space::position(&target.transform));
                        let path = PicturePath::new(&camera, eyes, target);
                        let points = [vec![a], flight_corners(&Flight { from: *was, start }, &target.transform, &path, &placed), vec![b]].concat();
                        let way = points.windows(2).map(|w| space::length(space::sub(w[1], w[0]))).sum::<f32>().max(0.01);
                        assert!(space::length(space::sub(at, *prev)) < way * 0.1, "{zone:?} jumps {} m of {way} in a frame at {now}", space::length(space::sub(at, *prev)));
                    }
                    last.insert(*zone, at);
                    if !flights.contains_key(zone) && !arrived.contains_key(zone) {
                        arrived.insert(*zone, now - start);
                        assert!(space::length(space::sub(at, space::position(&target.transform))) < 0.006, "{zone:?} arrives off its place");
                    }
                    let _ = flying;
                }
            }
            assert_eq!(arrived.len(), after.len(), "{from:?} to {to:?}: every part arrives");
            if to == CameraToolsOn::Camera && clear_ends {
                assert!(crossed_checked > 50, "back over the camera every flight is checked clear of the picture ({crossed_checked} frames)");
                assert!(routed > 0, "the straight way back from the hand would cross the picture: some flights go round it");
            }
            assert!(arrived.values().all(|t| *t <= FLIGHTS_WITHIN_S + dt), "{from:?} to {to:?}: arrivals {arrived:?}");
            let mut times: Vec<f32> = arrived.values().copied().collect();
            times.sort_by(f32::total_cmp);
            times.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            assert!(times.len() >= 5, "one by one, not all at once: {times:?}");
            // Mid-flight a button takes no press: `seen_at` is given `shown && !flying` (`vr.rs`'s turn), shown here directly.
            let mut flights = flights_for(&seen, 0.0);
            let probe = *after.keys().find(|z| z.in_camera_cluster()).unwrap();
            assert!(flights.get(&probe).unwrap().pose(&after[&probe].transform, 0.1).is_some(), "{probe:?} is still on its way at 0.1 s");
            assert_eq!(seen_at(after[&probe], &Placing::Room, !flights.contains_key(&probe)).width, 0.0);
            flights.clear();
        }
        }
    }

    /// Batch 1206: the cluster over the camera is the same on either side, stands up from the camera's edge with the clearance (VRChat's row of
    /// buttons and the words under it go sideways as before), and above a hand brings its own Center and other hand, the count staying on
    /// the camera.
    #[test]
    fn the_camera_s_places_over_the_camera_and_above_a_hand() {
        use orbiters_core::settings::CameraToolsOn;
        let left = camera_places(false, CameraToolsOn::Camera);
        let right = camera_places(true, CameraToolsOn::Camera);
        for (l, r) in left.iter().zip(&right) {
            assert_eq!(l.zone, r.zone);
            if l.zone.in_camera_cluster() || l.zone == Zone::CameraCount {
                assert_eq!(l.rect, r.rect, "{:?} is not mirrored", l.zone);
            }
        }
        let mut out = left.clone();
        camera_column_out(&mut out, 30.0, false, false);
        for (before, after) in left.iter().zip(&out) {
            let moved = after.rect.center() - before.rect.center();
            if before.zone.in_camera_cluster() || before.zone == Zone::CameraCount {
                assert!(moved.x == 0.0 && moved.y < 0.0, "{:?} stands up ({moved:?})", before.zone);
            } else if matches!(before.zone, Zone::CameraRecord | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare) {
                assert!(moved.y == 0.0 && moved.x < 0.0, "{:?} goes aside ({moved:?})", before.zone);
            } else {
                assert_eq!(moved, egui::Vec2::ZERO, "{:?}", before.zone);
            }
        }
        for (on, hand) in [(CameraToolsOn::LeftHand, 0usize), (CameraToolsOn::RightHand, 1)] {
            let places = camera_places(false, on);
            let zones: Vec<Zone> = places.iter().map(|p| p.zone).collect();
            let mut unique = zones.clone();
            unique.sort_by_key(|z| format!("{z:?}"));
            unique.dedup();
            assert_eq!(unique.len(), zones.len(), "no part twice: {zones:?}");
            let own = if hand == 0 { Zone::CameraLeftHand } else { Zone::CameraRightHand };
            assert!(!zones.contains(&own), "the hand it floats above has no button");
            assert!(zones.contains(&Zone::CameraReposition), "Center");
            assert_eq!(places.iter().filter(|p| p.zone == Zone::CameraCount).count(), 1);
            // Above the hand, nothing moves sideways with VRChat's row, and the count stays over the camera's edge.
            let mut moved = places.clone();
            camera_column_out(&mut moved, 30.0, false, true);
            for (a, b) in places.iter().zip(&moved) {
                if on_the_hand(a.zone) {
                    assert_eq!(a.rect, b.rect, "{:?}", a.zone);
                }
            }
        }
        // The hand's plane: the cluster's foot over the controller, facing the eyes, upright, in the camera's units.
        let grip = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.2, 1.1, -0.4]);
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let unit = 0.0007;
        let plane = camera_hand_plane(&grip, &head, unit).unwrap();
        assert_eq!(plane.unit, unit);
        let foot = space::apply(&plane.frame, [0.0, -zones::CAMERA_CLUSTER_FOOT * unit, 0.0]);
        assert!(space::length(space::sub(foot, [0.2, 1.1 + CAMERA_OVER_HAND_M, -0.4])) < 1e-4, "{foot:?}");
        let toward_eyes = space::unit(space::sub(space::position(&head), foot)).unwrap();
        assert!(space::dot(space::axis(&plane.frame, 2), toward_eyes) > 0.99);
        assert!(space::axis(&plane.frame, 1)[1] > 0.7, "upright");
        let world = zones::camera_cluster_on_hand(0).into_iter().find(|p| p.zone == Zone::CameraWorld).unwrap();
        let quad = camera_part_quad(&world, &camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.2, -0.6]), Some(&plane), &head, Some([-0.032,0.032].map(|x| space::apply(&head,[x,0.,0.]))));
        assert!(space::position(&quad.transform)[1] > 1.1 + CAMERA_OVER_HAND_M, "the cluster floats above the hand");
    }

    /// Batch 1206 (Enzo: "the quick menu overlay doesn't display when the camera overlay is on ... vrchat allows displaying both at the same
    /// time"): the camera's tools show beside the Quick Menu, and none of them lies over it or our parts round it.
    #[test]
    fn the_camera_s_tools_show_beside_the_quick_menu_without_covering_it() {
        use orbiters_core::settings::CameraToolsOn;
        // The area kept clear holds VRChat's menu and every part of ours round it, either hand, wing or strip.
        let [x0, y0, x1, y1] = quick_menu_area();
        assert!(x0 <= -352.0 && x1 >= 352.0 && y0 <= -262.0 && y1 >= 262.0, "{:?}", quick_menu_area());
        assert!(x1 - x0 < 1600.0 && y1 - y0 < 1000.0, "not the whole room: {:?}", quick_menu_area());
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let menu = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.25, -0.45]), unit: Tune::default().qm_unit };
        let laid = |camera: &Plane| -> Vec<Zone> {
            camera_places(false, CameraToolsOn::Camera)
                .iter()
                .filter(|p| p.zone.in_camera_cluster())
                .filter(|p| !over_the_quick_menu(&camera_part_quad(p, camera, None, &head, None), &menu))
                .map(|p| p.zone)
                .collect()
        };
        let cluster = Zone::CAMERA.iter().filter(|z| z.in_camera_cluster()).count();
        // Held off to the side of the menu: all of it shows.
        assert_eq!(laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.75, 1.25, -0.45])).len(), cluster);
        // Held well in front of it (VRChat draws its camera there over the menu): all of it shows too.
        assert_eq!(laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, -0.25])).len(), cluster);
        // Held right over the menu, in its plane: what would cover it steps away.
        let over = laid(&camera_at([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.05, -0.46]));
        assert!(over.len() < cluster, "{over:?}");
        // The opening keeps the Quick Menu (the companion's state) - see the_camera_opening_closes_the_wheel_and_keeps_the_quick_menu.
    }

    /// Batch 1206: SteamVR has 128 overlay slots for everyone (slots.rs). The Quick Menu's parts, a page and the camera's all up together stay
    /// well under what N4N0 may take, and the camera's parts give their slots back as soon as they are not up.
    #[test]
    fn the_quick_menu_and_the_camera_together_fit_in_steamvr_s_slots() {
        use orbiters_core::settings::CameraToolsOn;
        let mut up: Vec<Zone> = quick_menu_places(1).into_iter().map(|p| p.zone).collect();
        up.extend([Zone::Takeover, Zone::SheetBack, Zone::SheetPeek, Zone::SheetCorner]);
        let camera: Vec<Zone> = camera_places(false, CameraToolsOn::Camera).into_iter().map(|p| p.zone).collect();
        let hand: Vec<Zone> = camera_places(false, CameraToolsOn::LeftHand).into_iter().map(|p| p.zone).collect();
        up.extend(camera.iter().chain(&hand).copied());
        up.sort_by_key(|z| format!("{z:?}"));
        up.dedup();
        // Every part a slot at most (the cluster takes one per button); a third of SteamVR's slots at most, so the 3D view, VRChat's and
        // other programs' overlays keep room.
        assert!(up.len() <= 48, "{} parts: {up:?}", up.len());
        assert!(camera.len() <= Zone::CAMERA.len() && hand.len() <= Zone::CAMERA.len());
        // Slots given back: every camera part with a slot that is not up, and nothing else.
        let mut handles: HashMap<Zone, vr::OverlayHandle> = HashMap::new();
        for (i, zone) in [Zone::CameraWorld, Zone::CameraPeople, Zone::CameraTimer, Zone::WingWorlds, Zone::QmCaption].into_iter().enumerate() {
            handles.insert(zone, i as u64 + 1);
        }
        let mut back = camera_parts_to_give_back(&handles, &[Zone::CameraWorld, Zone::WingWorlds]);
        back.sort_by_key(|z| format!("{z:?}"));
        assert_eq!(back, vec![Zone::CameraPeople, Zone::CameraTimer]);
    }

    /// Batch 1210, Settings' Left/Right hand ring: with both on (the default, and every settings file from before them) what shows is decided
    /// exactly as before them, for every menu VRChat can show, either hand, the standalone menu, the camera, and both master switches.
    #[test]
    fn both_hand_rings_on_show_exactly_what_showed_before_the_switches() {
        use orbiters_core::settings::OrbitSettings;
        // The decision as it was before the switches (0.3.14-nightly.31), word for word.
        let before = |open: Open, standalone: bool, settings: &OrbitSettings, camera: bool| match open {
            _ if standalone => Some(Around::QuickMenu),
            Open::QuickMenu(_) if settings.around_quick_menu() => Some(Around::QuickMenu),
            Open::Wheel(_) if settings.around_wheel() => Some(Around::Wheel),
            Open::Closed if camera => Some(Around::Camera),
            _ => None,
        };
        let saved: orbiters_core::settings::Settings = serde_json::from_value(serde_json::json!({ "orbit": { "wheel": true, "quick_menu": true } })).unwrap();
        assert!(saved.orbit.wheel_left && saved.orbit.wheel_right, "a settings file from before has both rings on");
        let mut cases = 0;
        for (wheel, quick_menu) in [(true, true), (true, false), (false, true), (false, false)] {
            let settings = OrbitSettings { wheel, quick_menu, ..saved.orbit };
            for open in [Open::Closed, Open::QuickMenu(0), Open::QuickMenu(1), Open::Wheel(0), Open::Wheel(1)] {
                for (standalone, camera) in [(false, false), (false, true), (true, false), (true, true)] {
                    assert_eq!(menu_to_show(open, standalone, &settings, camera), before(open, standalone, &settings, camera), "{open:?} {standalone} {camera} wheel {wheel} qm {quick_menu}");
                    cases += 1;
                }
            }
            // The slots given back: the camera's alone, as before.
            let handles: HashMap<Zone, vr::OverlayHandle> = [Zone::WheelWorlds, Zone::WheelHide, Zone::CameraPeople, Zone::WingWorlds].into_iter().zip(1..).collect();
            let mut back = parts_to_give_back(&handles, &[], !settings.around_wheel_in_vr());
            back.sort_by_key(|z| format!("{z:?}"));
            let expected = if wheel { vec![Zone::CameraPeople] } else { vec![Zone::CameraPeople, Zone::WheelHide, Zone::WheelWorlds] };
            assert_eq!(back, expected);
        }
        assert_eq!(cases, 80);
    }

    /// A hand's ring off hides our ring on that hand and nothing else: VRChat's own menus on that hand are still followed press by press (its
    /// Action Menu opens and closes, its Quick Menu taps), so the other hand's ring still keeps VRChat's rule of no wheel over an open menu, and our
    /// Quick Menu parts still show on the hand whose ring is off.
    #[test]
    fn a_hand_ring_off_hides_only_our_ring_and_vrchat_s_menus_are_still_followed() {
        use orbiters_core::settings::OrbitSettings;
        let t0 = Instant::now();
        for quick_menu in [true, false] {
            let left_off = OrbitSettings { wheel_left: false, quick_menu, ..Default::default() };
            let shown = |open| menu_to_show(open, false, &left_off, false);
            let mut b = fresh(t0);
            // The left hold: VRChat's Action Menu, followed; our ring is not shown on that hand.
            assert_eq!(run(&mut b, t0, &[(0, 100, 900)], 1000), Open::Wheel(0));
            assert_eq!(shown(b.open()), None);
            // VRChat closes its Action Menu at the next tap of that hand, and the tap after is its Quick Menu, with our parts beside it.
            assert_eq!(run_span(&mut b, t0, &[(0, 1200, 1300)], 1100, 1500), Open::Closed);
            assert_eq!(run_span(&mut b, t0, &[(0, 1700, 1800)], 1600, 2000), Open::QuickMenu(0));
            assert_eq!(shown(b.open()), quick_menu.then_some(Around::QuickMenu));
            // A right hold over the left Quick Menu: VRChat opens no wheel, and neither do we (it was taken for a ring when the left presses were dropped).
            assert_eq!(run_span(&mut b, t0, &[(1, 2200, 3200)], 2100, 3100), Open::QuickMenu(0), "no ring over VRChat's open Quick Menu");
            assert_eq!(run_span(&mut b, t0, &[(1, 2200, 3200), (0, 3400, 3500)], 3111, 3700), Open::Closed);
            // The right hand's ring is untouched.
            assert_eq!(run_span(&mut b, t0, &[(1, 4000, 5000)], 3800, 5200), Open::Wheel(1));
            assert_eq!(shown(b.open()), Some(Around::Wheel));
            // Turned off while it shows: the next turn shows nothing of ours, and VRChat's wheel is still followed until it closes.
            let both_off = OrbitSettings { wheel_right: false, ..left_off };
            assert_eq!(menu_to_show(b.open(), false, &both_off, false), None);
            assert_eq!(run_span(&mut b, t0, &[(1, 5400, 5500)], 5300, 5700), Open::Closed);
        }
    }

    /// Turning the rings off and on a hundred times leaves no SteamVR overlay behind: one per part at most while they show, every one given
    /// back once both are off.
    #[test]
    fn hand_rings_toggled_a_hundred_times_leak_no_steamvr_overlay() {
        use crate::overlay::slots::fake::{Process, World, ALL};
        use crate::overlay::slots::Slots as _;
        use orbiters_core::settings::OrbitSettings;
        let world = std::cell::RefCell::new(World::default());
        let us = Process { world: &world, id: 2 };
        let (mut handles, mut refused) = (HashMap::new(), HashMap::new());
        let t0 = Instant::now();
        let key = "cc.orbiters.desktop.orbit";
        let ring: Vec<Zone> = Zone::around(Around::Wheel).iter().copied().chain([Zone::WheelHide]).collect();
        for k in 0..100u64 {
            let settings = OrbitSettings { wheel_left: k % 2 == 0, wheel_right: k % 3 == 0, ..Default::default() };
            let now = t0 + Duration::from_millis(k * 20);
            // A ring shows when it may (its parts made or kept), then closes.
            if menu_to_show(Open::Wheel(0), false, &settings, false).is_some() || menu_to_show(Open::Wheel(1), false, &settings, false).is_some() {
                for &zone in &ring {
                    assert!(part_made(&mut handles, &mut refused, &us, key, zone, now).is_ok());
                }
            }
            for zone in parts_to_give_back(&handles, &[], !settings.around_wheel_in_vr()) {
                us.destroy(handles.remove(&zone).unwrap()).unwrap();
            }
            assert!(ALL - world.borrow().free() <= ring.len(), "turn {k}: one overlay per part at most");
            assert_eq!(ALL - world.borrow().free(), handles.len());
        }
        let off = OrbitSettings { wheel_left: false, wheel_right: false, ..Default::default() };
        for zone in parts_to_give_back(&handles, &[], !off.around_wheel_in_vr()) {
            us.destroy(handles.remove(&zone).unwrap()).unwrap();
        }
        assert_eq!(world.borrow().free(), ALL, "both off: every overlay given back");
    }
}

#[cfg(test)]
mod camera_layout4;
#[cfg(test)]
mod camera_layout6;
#[cfg(test)]
mod camera_caption;
#[cfg(test)]
mod input_poll;
