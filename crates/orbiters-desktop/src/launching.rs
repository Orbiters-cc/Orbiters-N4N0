//! What is seen from the press on Play until VRChat shows its own picture (the owner, batch 1308: "a VRChat launching screen the second we
//! hit play … a bunch of already in cache 3D pictures show one after the other with cool transitions until VRChat starts to display stuff
//! in VR"). It is the headset's alone ([`crate::overlay::launching`]): N4N0's window shows none of it. This is its model and its card.
//!
//! It begins at the press itself where the press is made ([`pressed`]: this process knows before the service does), or with the
//! service's word of a start asked for elsewhere ([`orbiters_core::launcher::LastStart`]). It ends:
//! - when VRChat's own log of this start says that its person is in the world, which it writes as it lifts its black picture, and SteamVR has
//!   VRChat's picture in the headset ([`Facts::shows`]); without that second word a little later. SteamVR's word alone is not enough: it gives VRChat
//!   the scene for many seconds of loading and of black (the owner's starts of 2026-12-30, in the tests);
//! - when VRChat shows its picture for [`ASKS`] and goes to no world: it asks its person for something (to sign in);
//! - when the start failed, never came or was over before VRChat was ready: the pictures go, the card says why, with Try again;
//! - when the person hides it, for that start;
//! - when the start was given up, everything is being closed, it is turned off ([`switch_words`]), or after [`HARD`]: nobody is kept in it by a
//!   state that never ends.

use egui::{pos2, vec2, Align2, Painter, Pos2, Rect, Vec2};
use orbiters_core::launcher::{Game, LauncherState, LaunchMode, Notice, StartHeld};
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

pub const LOADING: &str = mark("VRChat is loading…");
pub const NOT_STARTED: &str = mark("VRChat did not start");
pub const NEVER_CAME: &str = mark("It was asked to start and did not come up.");
pub const CLOSED_EARLY: &str = mark("It closed before it was ready.");

/// The switch in VR settings (`vr_space.launching`): its name, what it is, and where it shows.
pub fn switch_words() -> (&'static str, &'static str, &'static str) {
    (tr("Launch screen"), tr("3D pictures while VRChat starts"), tr("All around you in the headset, until VRChat is there."))
}

/// The dark ground comes this fast: a press is answered at once, never with a flash.
pub const COMES: Duration = Duration::from_millis(220);
/// And goes this fast, once VRChat's picture is behind it.
pub const GOES: Duration = Duration::from_millis(600);
/// VRChat's picture has to stay this long: its first frames come with gaps.
const STEADY: Duration = Duration::from_millis(400);
/// VRChat's log has the person in the world this long: it goes, whatever SteamVR says of its picture.
const ARRIVED: Duration = Duration::from_secs(3);
/// VRChat shows its picture this long and its log names no world it goes to: its sign-in is there, or a question. Or there is no log to say more.
pub const ASKS: Duration = Duration::from_secs(20);
/// The service's word of a start that ended may follow what is seen of the game by this much: until then no reason of our own is said, and one
/// that was given up says none.
const REASON_WAITS: Duration = Duration::from_secs(2);
/// A press the service said nothing of within this was no start.
const PRESS_WAITS: Duration = Duration::from_secs(5);
/// A start older than this when it is first seen is not this moment's (the overlay came up beside a VRChat that waits).
const FRESH_MS: i64 = 90_000;
/// The longest one start is shown.
pub const HARD: Duration = Duration::from_secs(120);
/// How long a failure stays said.
const SAID_FOR: Duration = Duration::from_secs(30);

/// The press made in this process, until the service's word of it: when (Unix ms, 0: none) and how.
static PRESSED: AtomicI64 = AtomicI64::new(0);
static PRESSED_MODE: AtomicU8 = AtomicU8::new(0);

fn now_ms() -> i64 {
    crate::controller::unix_ms() as i64
}

/// Play was pressed here: what is seen of it does not wait for the service.
pub fn pressed(action: &orbiters_core::launcher::Action) {
    use orbiters_core::launcher::Action;
    let mode = match action {
        Action::Play { mode, .. } | Action::PlayOn { mode, .. } | Action::PlayAt { mode, .. } | Action::AcceptInvite { mode, .. } | Action::AcceptInviteOn { mode, .. } => *mode,
        _ => return,
    };
    PRESSED_MODE.store(u8::from(mode == LaunchMode::Vr), Ordering::Relaxed);
    PRESSED.store(now_ms(), Ordering::Release);
}

/// The last press made here.
pub fn last_press() -> Option<(i64, LaunchMode)> {
    let at = PRESSED.load(Ordering::Acquire);
    (at != 0).then(|| (at, if PRESSED_MODE.load(Ordering::Relaxed) == 1 { LaunchMode::Vr } else { LaunchMode::Desktop }))
}

/// What a look goes by.
#[derive(Clone, Debug)]
pub struct Facts<'a> {
    /// What the service says: the start it made last, the game, and why a press starts nothing.
    pub launcher: &'a LauncherState,
    pub press: Option<(i64, LaunchMode)>,
    /// It is wanted at all (`vr_space.launching`).
    pub on: bool,
    /// VRChat is what SteamVR has in the headset, with no loading of its own. (A picture may still be black, or a loading one.)
    pub shows: bool,
    /// A VRChat runs on this computer.
    pub process: bool,
    /// VRChat's log that is read, and what it says: a world is being gone to, and the person is in it. The moment VRChat comes up that is still the
    /// log of the time before, which ended in a world.
    pub log: Option<&'a std::path::Path>,
    pub joins: bool,
    pub arrived: bool,
    /// Everything is being closed.
    pub quitting: bool,
    pub now: Instant,
    pub now_ms: i64,
}

impl<'a> Facts<'a> {
    /// As it is now. `shows`: SteamVR has VRChat's picture.
    pub fn of(snap: &'a crate::state::Snapshot, shows: bool, now: Instant) -> Self {
        let vrchat = &snap.vrchat;
        Self {
            launcher: &snap.launcher,
            press: last_press(),
            on: snap.settings.vr_space.launching,
            shows,
            process: vrchat.running && !vrchat.remote || !vrchat.runs.is_empty(),
            log: vrchat.world.log_file.as_deref().filter(|_| !vrchat.remote),
            joins: vrchat.world.in_world,
            arrived: vrchat.world.in_world && vrchat.world.arrived,
            quitting: snap.quit_all.state.under_way(),
            now,
            now_ms: now_ms(),
        }
    }
}

/// What the service says to a press that starts nothing, or not yet: why not, a wait (Easy Anti-Cheat's), or something to be set up first.
/// Each has its own place on the page, which the show must not cover.
#[derive(Clone, Debug, Default, PartialEq)]
struct Instead {
    why: Option<Notice>,
    held: Option<StartHeld>,
    setup: bool,
}

impl Instead {
    fn of(l: &LauncherState) -> Self {
        Self { why: l.notice.clone().filter(|n| matches!(n, Notice::Error(_))), held: l.start_held.clone(), setup: l.engine_setup.is_some() || l.start_trouble.is_some() || l.engine_trouble.is_some() }
    }

    /// Whether `self` says something `before` did not.
    fn since(&self, before: &Self) -> bool {
        self.why.is_some() && self.why != before.why || self.held.is_some() && self.held != before.held || self.setup && !before.setup
    }
}

/// What is said while it is up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Says {
    Starting,
    Loading,
    /// It did not happen, and why.
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Off,
    On,
    Failed { until: Instant },
}

/// What one look gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// How much of the ground is there (0: nothing of it).
    pub ground: f32,
    /// The pictures may come and go on.
    pub pictures: bool,
    pub says: Option<Says>,
    /// Which one it is (a card pressed is pressed for this one only).
    pub id: u64,
}

pub struct Show {
    place: LaunchMode,
    phase: Phase,
    /// The press or the start it is of: what says "this one was already seen".
    of: i64,
    /// The last press looked at.
    press: i64,
    /// What its card goes by: it stays where it came when the service's word follows the press.
    card: i64,
    began: Option<Instant>,
    /// The service said this start.
    known: bool,
    /// VRChat itself was seen running for it.
    ran: bool,
    started: bool,
    /// Its process was seen: from then on it is what says whether VRChat is there.
    process: bool,
    /// VRChat's log when it began, with no VRChat running: what that one says is of the time before.
    log_before: Option<std::path::PathBuf>,
    /// It is gone without having shown its picture: since when.
    gone: Option<Instant>,
    /// What stood on the page when it was pressed.
    before: Instead,
    /// Hidden before the service said the start: its word of it brings nothing back.
    put_by: bool,
    shows_since: Option<Instant>,
    arrived_since: Option<Instant>,
    says: Option<Says>,
    ground: (f32, f32, Option<Instant>),
}

impl Show {
    /// The show of the starts of one kind: a headset's are [`LaunchMode::Vr`].
    pub fn new(place: LaunchMode) -> Self {
        Self { place, phase: Phase::Off, of: 0, press: 0, card: 0, began: None, known: false, ran: false, started: false, process: false, log_before: None, gone: None, before: Instead::default(), put_by: false, shows_since: None, arrived_since: None, says: None, ground: (0.0, 0.0, None) }
    }

    fn ground_at(&self, now: Instant) -> f32 {
        let (from, to, Some(since)) = self.ground else { return self.ground.1 };
        let whole = if to > from { COMES } else { GOES };
        let t = (now.saturating_duration_since(since).as_secs_f32() / whole.as_secs_f32()).clamp(0.0, 1.0);
        from + (to - from) * t * t * (3.0 - 2.0 * t)
    }

    fn ground_to(&mut self, to: f32, now: Instant) {
        if self.ground.1 != to {
            self.ground = (self.ground_at(now), to, Some(now));
        }
    }

    fn begin(&mut self, of: i64, known: bool, f: &Facts) {
        let now = f.now;
        *self = Self { phase: Phase::On, of, press: self.press, card: of, began: Some(now), known, before: Instead::of(f.launcher), log_before: f.log.filter(|_| !f.process).map(Into::into), says: Some(Says::Starting), ground: self.ground, ..Self::new(self.place) };
        self.ground_to(1.0, now);
    }

    fn leave(&mut self, now: Instant) {
        self.phase = Phase::Off;
        self.says = None;
        self.ground_to(0.0, now);
    }

    fn fail(&mut self, why: String, now: Instant) {
        self.phase = Phase::Failed { until: now + SAID_FOR };
        self.says = Some(Says::Failed(why));
        self.ground_to(0.0, now);
    }

    /// One look.
    pub fn step(&mut self, f: &Facts) -> Frame {
        let now = f.now;
        let idle = !matches!(f.launcher.game, Game::Running(_));
        // Turned off: what is asked for meanwhile is seen, so that turning it on begins nothing of an earlier start.
        if !f.on {
            self.of = f.launcher.last_start.as_ref().map_or(self.of, |s| self.of.max(s.at_ms));
            self.press = f.press.map_or(self.press, |(at, _)| self.press.max(at));
            if self.phase != Phase::Off {
                self.leave(now);
            }
        }
        // A start of the service's, never seen here; the press made here a moment ago is the same one.
        if let Some(start) = f.launcher.last_start.as_ref().filter(|s| s.mode == self.place && s.at_ms > self.of && f.now_ms - s.at_ms < FRESH_MS && (s.failed.is_none() || self.phase == Phase::On && !self.known)) {
            if self.phase == Phase::On && !self.known {
                (self.of, self.known) = (start.at_ms, true);
            } else if f.shows || self.put_by && start.at_ms - self.of < PRESS_WAITS.as_millis() as i64 {
                (self.of, self.put_by) = (start.at_ms, false);
            } else {
                self.begin(start.at_ms, true, f);
            }
        } else if let Some((at, _)) = f.press.filter(|(at, mode)| *mode == self.place && *at > self.of.max(self.press) && f.now_ms - at < 2_000) {
            self.press = at;
            // (While VRChat runs a press goes into that game, and one more while it starts changes nothing.)
            if idle && !f.shows && self.phase != Phase::On {
                self.begin(at, false, f);
            }
        }
        match self.phase {
            Phase::Off => {}
            Phase::Failed { until } => {
                if now >= until || f.quitting || f.shows || !idle {
                    self.leave(now);
                }
            }
            Phase::On => self.go_on(f),
        }
        let ground = self.ground_at(now);
        Frame { ground: if ground < 0.004 { 0.0 } else { ground }, pictures: self.phase == Phase::On, says: self.says.clone(), id: self.card as u64 }
    }

    fn go_on(&mut self, f: &Facts) {
        let now = f.now;
        let age = self.began.map_or(Duration::ZERO, |b| now.saturating_duration_since(b));
        let held = |since: Option<Instant>, least: Duration| since.is_some_and(|s| now.saturating_duration_since(s) >= least);
        self.shows_since = f.shows.then(|| self.shows_since.unwrap_or(now));
        let log = f.log.is_some() && f.log != self.log_before.as_deref();
        self.arrived_since = (log && f.arrived).then(|| self.arrived_since.unwrap_or(now));
        self.process |= f.process;
        let there = held(self.shows_since, STEADY) && self.arrived_since.is_some() || held(self.arrived_since, ARRIVED);
        let asks = held(self.shows_since, ASKS) && !(log && f.joins);
        if there || asks || f.quitting || age >= HARD || !self.known && (age >= PRESS_WAITS || Instead::of(f.launcher).since(&self.before)) {
            return self.leave(now);
        }
        let failed = f.launcher.last_start.as_ref().filter(|s| self.known && s.at_ms == self.of).and_then(|s| s.failed.clone());
        if let Some(why) = failed {
            return if why.is_empty() { self.leave(now) } else { self.fail(why, now) };
        }
        // (Its process ended is VRChat gone, though the launcher still says that it starts or runs.)
        let there = if self.process { f.process } else { matches!(f.launcher.game, Game::Running(_)) };
        match f.launcher.game {
            _ if there => {
                (self.ran, self.gone) = (true, None);
                self.says = Some(Says::Loading);
            }
            Game::Starting(_) if !self.process => (self.started, self.gone) = (true, None),
            _ if self.ran || self.started => {
                if now.saturating_duration_since(*self.gone.get_or_insert(now)) >= REASON_WAITS {
                    self.fail(tr(if self.ran { CLOSED_EARLY } else { NEVER_CAME }).to_string(), now);
                }
            }
            _ => {}
        }
    }

    /// Hidden by the person, or the failure read: not shown again for this start.
    pub fn hide(&mut self, now: Instant) {
        self.put_by = self.phase == Phase::On && !self.known;
        self.leave(now);
    }

    /// The start pressed here, once the service made it one: until then what is said instead has its place where the press was made.
    pub fn starts_here(&self) -> Option<u64> {
        (self.phase == Phase::On && self.known && self.press != 0 && self.card == self.press).then_some(self.card as u64)
    }

    /// Pressed, and the service said nothing of it yet.
    pub fn asking(&self) -> bool {
        self.phase == Phase::On && !self.known
    }

    /// Nothing of it is up, and nothing of it is going.
    pub fn idle(&self, now: Instant) -> bool {
        self.phase == Phase::Off && self.ground_at(now) <= 0.004
    }
}

/// The card: what goes on, the world whose picture shows, and a way out of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Card {
    pub id: u64,
    pub says: Says,
    /// The world of the picture around the person.
    pub world: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Hide,
    Again,
    Close,
}

pub const CARD: Vec2 = vec2(420.0, 84.0);
pub const CARD_FAILED: Vec2 = vec2(420.0, 146.0);
const PAD: f32 = 20.0;
const WORDS_X: f32 = PAD + 34.0;
const PILL_H: f32 = 32.0;
const HIDE_W: f32 = 104.0;

pub const VR_S: f32 = 2.2;
pub const VR_PX: [u32; 2] = [924, 185];
pub const VR_FAILED_PX: [u32; 2] = [924, 322];
pub const VR_WIDTH_M: f32 = 0.72;
/// Straight ahead, where one reads with ease, and a little under the eyes: the pictures are seen all around it. It stands still there.
pub const VR_SPOT: (f32, f32, f32) = (1.5, 0.2, 0.0);
/// While our menu stands before the person: over it.
pub const VR_OVER_MENU: (f32, f32, f32) = (1.5, -0.7, 0.0);

impl Card {
    pub fn failed(&self) -> bool {
        matches!(self.says, Says::Failed(_))
    }

    pub fn size(&self) -> Vec2 {
        if self.failed() { CARD_FAILED } else { CARD }
    }

    pub fn parts(&self) -> Vec<(Part, Rect)> {
        let size = self.size();
        if self.failed() {
            let (y, w) = (size.y - PAD + 2.0 - PILL_H, (size.x - WORDS_X - PAD - 10.0) / 2.0);
            vec![(Part::Again, Rect::from_min_size(pos2(WORDS_X, y), vec2(w, PILL_H))), (Part::Close, Rect::from_min_size(pos2(WORDS_X + w + 10.0, y), vec2(w, PILL_H)))]
        } else {
            vec![(Part::Hide, Rect::from_min_size(pos2(size.x - PAD - HIDE_W + 4.0, (size.y - PILL_H) / 2.0), vec2(HIDE_W, PILL_H)))]
        }
    }

    pub fn part_at(&self, p: Pos2) -> Option<Part> {
        self.parts().into_iter().find(|(_, r)| r.expand(6.0).contains(p)).map(|(part, _)| part)
    }

    pub fn part_at_uv(&self, uv: [f32; 2]) -> Option<Part> {
        let size = self.size();
        self.part_at(pos2(uv[0] * size.x, uv[1] * size.y))
    }

    /// What a part's button says.
    pub fn part_name(&self, part: Part) -> &'static str {
        match part {
            Part::Hide => tr("Hide"),
            Part::Again => tr("Try again"),
            Part::Close => tr("Close"),
        }
    }

    pub fn title(&self) -> &'static str {
        match self.says {
            Says::Starting => tr("Starting VRChat…"),
            Says::Loading => tr(LOADING),
            Says::Failed(_) => tr(NOT_STARTED),
        }
    }
}

/// The card from `at`, `s` points a unit; `turn` turns its busy mark (seconds).
pub fn paint(p: &Painter, at: Pos2, s: f32, ground: f32, card: &Card, hover: Option<Part>) {
    use crate::social_notice_ui::{paint_pill, paint_wrapped, PillLook};
    let size = card.size();
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    widgets::frame(p, Rect::from_min_size(at, size * s), theme::CARD_RADIUS * s, theme::alpha(theme::ink_950(), ground));
    let parts = card.parts();
    let right = if card.failed() { size.x - PAD } else { parts[0].1.left() - 12.0 };
    let room = (right - WORDS_X) * s;
    let title = card.title();
    if let Says::Failed(why) = &card.says {
        widgets::icon(p, u(PAD + 9.0, 27.0), icons::WARNING_CIRCLE, 20.0 * s, theme::WARN);
        let font = crate::mismatch::fitting(p, title, &[16.0 * s, 15.0 * s, 14.0 * s], room);
        widgets::text_truncated(p, u(WORDS_X, 27.0), Align2::LEFT_CENTER, &Txt::new(title, font).weight(weight::SEMIBOLD), room);
        paint_wrapped(p, u(WORDS_X, 43.0), why, &[13.0 * s, 12.5 * s, 12.0 * s, 11.5 * s], room, 2, false, theme::fg_2());
    } else {
        let busy = u(PAD + 9.0, size.y / 2.0);
        orbiters_ui::feedback::spinner(p, busy, 9.0 * s, 2.2 * s, theme::accent());
        let middle = if card.world.is_some() { size.y / 2.0 - 11.0 } else { size.y / 2.0 };
        let font = crate::mismatch::fitting(p, title, &[16.0 * s, 15.0 * s, 14.0 * s, 13.0 * s], room);
        widgets::text_truncated(p, u(WORDS_X, middle), Align2::LEFT_CENTER, &Txt::new(title, font).weight(weight::SEMIBOLD), room);
        if let Some(world) = &card.world {
            widgets::text_truncated(p, u(WORDS_X, size.y / 2.0 + 12.0), Align2::LEFT_CENTER, &Txt::new(world, 12.5 * s).color(theme::fg_2()), room);
        }
    }
    for (part, r) in parts {
        let r = Rect::from_min_max(u(r.min.x, r.min.y), u(r.max.x, r.max.y));
        let (glyph, look) = match part {
            Part::Hide => (icons::EYE_SLASH, PillLook::Quiet),
            Part::Again => (icons::ARROW_CLOCKWISE, PillLook::Primary),
            Part::Close => (icons::X, PillLook::Quiet),
        };
        paint_pill(p, r, card.part_name(part), glyph, look, hover == Some(part), s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::LastStart;

    const T0: i64 = 1_800_000_000_000;

    struct World {
        t: Instant,
        ms: i64,
        launcher: LauncherState,
        press: Option<(i64, LaunchMode)>,
        on: bool,
        shows: bool,
        process: bool,
        log: &'static str,
        joins: bool,
        arrived: bool,
        quitting: bool,
        show: Show,
    }

    impl World {
        fn new() -> Self {
            Self { t: Instant::now(), ms: T0, launcher: LauncherState::default(), press: None, on: true, shows: false, process: false, log: "before", joins: false, arrived: false, quitting: false, show: Show::new(LaunchMode::Vr) }
        }

        fn look(&mut self, after_ms: u64) -> Frame {
            self.t += Duration::from_millis(after_ms);
            self.ms += after_ms as i64;
            self.show.step(&Facts { launcher: &self.launcher, press: self.press, on: self.on, shows: self.shows, process: self.process, log: Some(self.log.as_ref()), joins: self.joins, arrived: self.arrived, quitting: self.quitting, now: self.t, now_ms: self.ms })
        }

        fn asked(&mut self, mode: LaunchMode) {
            self.launcher.last_start = Some(LastStart { at_ms: self.ms, mode, profile: 0, failed: None });
        }

        fn fails(&mut self, why: &str) {
            self.launcher.last_start.as_mut().unwrap().failed = Some(why.into());
        }
    }

    /// "The second we hit play": the press made here brings the dark ground at the very next look, before the service said anything, and its word of the
    /// same start does not begin it anew.
    #[test]
    fn the_press_brings_the_ground_at_once_and_the_service_s_word_goes_on_with_it() {
        let mut w = World::new();
        assert_eq!(w.look(10), Frame { ground: 0.0, pictures: false, says: None, id: 0 });
        w.press = Some((w.ms, LaunchMode::Vr));
        assert!(w.look(1).pictures);
        let f = w.look(60);
        assert!(f.ground > 0.05 && f.says == Some(Says::Starting), "{f:?}");
        assert_eq!(w.look(200).ground, 1.0);
        w.asked(LaunchMode::Vr);
        w.launcher.game = Game::Starting(LaunchMode::Vr);
        let f = w.look(10);
        assert!(f.ground == 1.0 && f.pictures, "goes on: {f:?}");
        assert!(w.look(6_000).pictures, "a press the service answered does not run out");
        w.launcher.game = Game::Running(LaunchMode::Vr);
        assert_eq!(w.look(10).says, Some(Says::Loading));
        // VRChat's picture, first with a gap.
        (w.log, w.joins, w.shows) = ("now", true, true);
        assert!(w.look(10).pictures && w.look(5_000).pictures, "its loading, or black");
        w.arrived = true;
        w.shows = false;
        w.look(10);
        w.shows = true;
        assert!(w.look(10).pictures);
        w.shows = false;
        assert!(w.look(300).pictures);
        w.shows = true;
        assert!(w.look(200).pictures && w.look(399).pictures);
        let f = w.look(2);
        assert!(!f.pictures && f.says.is_none() && f.ground == 1.0, "it goes from here: {f:?}");
        assert!(w.look(300).ground < 1.0);
        assert_eq!(w.look(400).ground, 0.0);
        assert!(w.show.idle(w.t));
        // Nothing of that start comes back, whatever VRChat does.
        w.shows = false;
        assert!(!w.look(1_000).pictures);
    }

    /// The start that failed before this process saw it begin is the one pressed here a moment ago.
    #[test]
    fn a_press_whose_start_failed_at_once_says_why() {
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        w.look(10);
        w.launcher.last_start = Some(LastStart { at_ms: w.ms, mode: LaunchMode::Vr, profile: 0, failed: Some("Made-up reason".into()) });
        assert_eq!(w.look(10).says, Some(Says::Failed("Made-up reason".into())));
    }

    #[test]
    fn a_start_asked_for_elsewhere_shows_and_a_desktop_or_an_old_one_does_not() {
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        assert!(w.look(100).pictures);
        let mut w = World::new();
        w.asked(LaunchMode::Desktop);
        assert!(!w.look(100).pictures);
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        assert!(!w.look(FRESH_MS as u64 + 1).pictures, "the overlay came up long after it");
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.shows = true;
        assert!(!w.look(10).pictures, "VRChat shows already");
    }

    #[test]
    fn a_press_that_starts_nothing_goes_by_itself_and_one_into_the_running_game_shows_nothing() {
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        assert!(w.look(10).pictures && w.look(4_900).pictures);
        assert!(!w.look(100).pictures);
        let mut w = World::new();
        w.launcher.game = Game::Running(LaunchMode::Vr);
        w.press = Some((w.ms, LaunchMode::Vr));
        assert!(!w.look(10).pictures);
    }

    #[test]
    fn a_failure_gives_the_view_back_and_says_why_and_giving_up_says_nothing() {
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.look(300);
        w.fails("Made-up reason");
        let f = w.look(10);
        assert_eq!((f.pictures, f.says), (false, Some(Says::Failed("Made-up reason".into()))));
        assert_eq!(w.look(700).ground, 0.0);
        assert!(w.look(20_000).says.is_some());
        assert!(w.look(10_000).says.is_none());
        // Tried again: a new start, a new show.
        w.asked(LaunchMode::Vr);
        assert!(w.look(10).pictures);
        w.fails("");
        let f = w.look(10);
        assert!(!f.pictures && f.says.is_none());
    }

    #[test]
    fn one_that_never_comes_or_closes_early_ends_it_with_the_reason() {
        for (seen, why) in [(Game::Starting(LaunchMode::Vr), NEVER_CAME), (Game::Running(LaunchMode::Vr), CLOSED_EARLY)] {
            let mut w = World::new();
            w.asked(LaunchMode::Vr);
            assert!(w.look(10).pictures, "not running yet is no failure");
            w.launcher.game = seen;
            w.look(1_000);
            w.launcher.game = Game::NotRunning;
            assert!(w.look(10).pictures && w.look(1_900).pictures, "the service may have its reason to say");
            assert_eq!(w.look(200).says, Some(Says::Failed(tr(why).to_string())));
        }
    }

    /// The game is seen to be gone a moment before the service says why: its own words are said, and one given up says nothing.
    #[test]
    fn the_service_s_reason_is_the_one_said_though_the_game_is_seen_gone_first() {
        for (why, says) in [("Made-up reason", Some(Says::Failed("Made-up reason".into()))), ("", None)] {
            let mut w = World::new();
            w.asked(LaunchMode::Vr);
            w.launcher.game = Game::Starting(LaunchMode::Vr);
            w.look(1_000);
            w.launcher.game = Game::NotRunning;
            w.look(300);
            w.fails(why);
            let f = w.look(100);
            assert_eq!((f.pictures, f.says), (false, says));
        }
        // And VRChat missing from one look is not gone.
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        for game in [Game::Running(LaunchMode::Vr), Game::NotRunning, Game::Running(LaunchMode::Vr), Game::NotRunning] {
            w.launcher.game = game;
            assert!(w.look(1_500).pictures);
        }
    }

    /// A press that starts nothing, or not yet: what the page says of it (a reason, Easy Anti-Cheat's wait) is not covered. What stood there from before
    /// says nothing of this press.
    #[test]
    fn what_the_page_says_instead_of_a_start_is_not_covered() {
        let wait = |at| Some(StartHeld { why: None, starts_at: Some(at) });
        let mut w = World::new();
        (w.launcher.notice, w.launcher.start_held) = (Some(Notice::Error("Made-up, from before".into())), wait(1));
        w.press = Some((w.ms, LaunchMode::Vr));
        assert!(w.look(10).pictures && w.look(300).pictures);
        w.launcher.start_held = wait(2);
        let f = w.look(10);
        assert!(!f.pictures && f.says.is_none());
        // Made by itself after the wait: a start as any other.
        w.look(30_000);
        w.launcher.start_held = None;
        w.asked(LaunchMode::Vr);
        assert!(w.look(10).pictures);
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        w.look(10);
        w.launcher.notice = Some(Notice::Error("Made-up".into()));
        assert!(!w.look(10).pictures);
    }

    /// Hidden so soon that the service had not said the start: its word of it brings nothing back. A second press while it starts takes nothing from it.
    #[test]
    fn hidden_before_the_service_s_word_it_stays_hidden_and_a_second_press_changes_nothing() {
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        w.look(50);
        let t = w.t;
        w.show.hide(t);
        w.look(700);
        w.asked(LaunchMode::Vr);
        assert!(!w.look(10).pictures && !w.look(5_000).pictures);
        // The next one is one again.
        w.asked(LaunchMode::Vr);
        assert!(w.look(10).pictures);
        w.ms += 1;
        w.press = Some((w.ms, LaunchMode::Vr));
        let id = w.look(10).id;
        assert_eq!(w.look(10).id, id);
        w.fails("Made-up reason");
        assert_eq!(w.look(10).says, Some(Says::Failed("Made-up reason".into())));
    }

    #[test]
    fn hidden_quit_or_too_long_it_goes_for_this_start() {
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.look(10);
        let t = w.t;
        w.show.hide(t);
        assert!(!w.look(10).pictures && w.look(700).ground == 0.0);
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.look(10);
        w.quitting = true;
        assert!(!w.look(10).pictures);
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.launcher.game = Game::Running(LaunchMode::Vr);
        w.look(10);
        assert!(HARD <= Duration::from_secs(120));
        assert!(w.look(HARD.as_millis() as u64 - 1).pictures);
        assert!(!w.look(1).pictures);
    }

    /// VRChat runs, and one of the two signs is never said, or is no sign of this start: the dark goes all the same, and none of it is a failure.
    #[test]
    fn it_ends_without_the_one_sign_that_vrchat_shows_its_picture() {
        let running = || {
            let mut w = World::new();
            w.asked(LaunchMode::Vr);
            w.look(300);
            (w.launcher.game, w.process) = (Game::Running(LaunchMode::Vr), true);
            assert!(w.look(5_000).pictures);
            w
        };
        // SteamVR never says it.
        let mut w = running();
        (w.log, w.joins, w.arrived) = ("now", true, true);
        assert!(w.look(10).pictures && w.look(ARRIVED.as_millis() as u64 - 1).pictures);
        let f = w.look(1);
        assert_eq!((f.pictures, f.says), (false, None));
        assert_eq!(w.look(700).ground, 0.0);
        // No world is gone to: it asks its person to sign in; the same where there is no log of this start.
        for log in ["now", "before"] {
            let mut w = running();
            (w.log, w.shows) = (log, true);
            assert!(w.look(10).pictures && w.look(ASKS.as_millis() as u64 - 1).pictures);
            assert!(!w.look(1).pictures, "{log}");
        }
        // A world that takes long to load: not there yet.
        let mut w = running();
        (w.log, w.joins, w.shows) = ("now", true, true);
        assert!(w.look(10).pictures && w.look(60_000).pictures);
    }

    /// The owner's two starts of 2026-12-30, second by second from the press, as our log and VRChat's have them: when its process came (and with it, for
    /// some seconds, what the log of the time before had said: in a world), when its own log began, when it went to a world, when SteamVR had its picture,
    /// and when it lifted its black one. Both ended with its process, 24 and 39 s too early. In the second SteamVR gave it the scene for 17 s of loading.
    #[test]
    fn the_owner_s_two_starts_end_when_vrchat_is_seen() {
        struct Start {
            process: u64,
            log: u64,
            joins: u64,
            shows: &'static [std::ops::Range<u64>],
            there: u64,
        }
        let first = Start { process: 6, log: 9, joins: 18, shows: &[30..200], there: 31 };
        let second = Start { process: 4, log: 9, joins: 15, shows: &[16..33, 43..200], there: 43 };
        for start in [first, second] {
            let mut w = World::new();
            w.press = Some((w.ms, LaunchMode::Vr));
            w.look(10);
            w.asked(LaunchMode::Vr);
            for tenth in 0..500 {
                let s = tenth / 10;
                w.process = s >= start.process;
                w.launcher.game = if w.process { Game::Running(LaunchMode::Vr) } else { Game::Starting(LaunchMode::Vr) };
                w.log = if s >= start.log { "now" } else { "before" };
                // (Nothing is said of a world while no VRChat runs.)
                w.joins = w.process && (s < start.log || s >= start.joins);
                w.arrived = w.process && (s < start.log || s >= start.there);
                w.shows = start.shows.iter().any(|r| r.contains(&s));
                let f = w.look(100);
                assert!(f.pictures || s >= start.there, "gone after {s} s of {}", start.there);
                assert!(!f.pictures || s <= start.there + 1, "still there after {s} s");
            }
        }
    }

    /// A press made here has the room once the service made it a start; one it answers otherwise never has, nor has a start asked for elsewhere.
    #[test]
    fn the_menu_it_was_pressed_in_goes_once_it_is_a_start() {
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        w.look(10);
        assert_eq!((w.show.asking(), w.show.starts_here()), (true, None));
        w.asked(LaunchMode::Vr);
        let id = w.look(10).id;
        assert_eq!((w.show.asking(), w.show.starts_here()), (false, Some(id)));
        let mut w = World::new();
        w.press = Some((w.ms, LaunchMode::Vr));
        w.look(10);
        w.launcher.start_held = Some(StartHeld { why: None, starts_at: None });
        w.look(10);
        assert_eq!((w.show.asking(), w.show.starts_here()), (false, None));
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.look(10);
        assert_eq!((w.show.asking(), w.show.starts_here()), (false, None));
    }

    /// VRChat's process ended: the dark goes though the launcher still says that it starts or runs.
    #[test]
    fn the_end_of_its_process_ends_it_whatever_the_launcher_says() {
        for says in [Game::Starting(LaunchMode::Vr), Game::Running(LaunchMode::Vr)] {
            let mut w = World::new();
            w.asked(LaunchMode::Vr);
            w.launcher.game = says;
            w.look(1_000);
            w.process = true;
            assert_eq!(w.look(1_000).says, Some(Says::Loading));
            w.process = false;
            assert!(w.look(10).pictures && w.look(1_900).pictures, "the service may have its reason to say");
            let f = w.look(200);
            assert_eq!((f.pictures, f.says), (false, Some(Says::Failed(tr(CLOSED_EARLY).to_string()))));
        }
    }

    /// On until it is turned off; off, neither a press nor a start shows anything, one that is up goes, and turning it on begins nothing of an earlier start.
    #[test]
    fn turned_off_it_shows_nothing_and_goes_at_once() {
        assert!(orbiters_core::settings::Settings::default().vr_space.launching, "on unless turned off");
        let mut w = World::new();
        w.on = false;
        w.press = Some((w.ms, LaunchMode::Vr));
        assert_eq!(w.look(10), Frame { ground: 0.0, pictures: false, says: None, id: 0 });
        w.asked(LaunchMode::Vr);
        assert_eq!(w.look(10).says, None);
        w.fails("Made-up reason");
        assert_eq!(w.look(10).says, None);
        w.on = true;
        assert!(!w.look(10).pictures, "that start was before");
        w.asked(LaunchMode::Vr);
        assert!(w.look(300).pictures, "the next one shows");
        w.on = false;
        let f = w.look(10);
        assert!(!f.pictures && f.says.is_none());
        assert_eq!(w.look(700).ground, 0.0);
        // A failure being said goes with it.
        w.on = true;
        w.asked(LaunchMode::Vr);
        w.look(10);
        w.fails("Made-up reason");
        assert!(w.look(10).says.is_some());
        w.on = false;
        assert!(w.look(10).says.is_none());
    }

    #[test]
    fn the_card_s_parts_are_where_they_are_painted_and_its_pictures_hold_it() {
        let busy = Card { id: 1, says: Says::Starting, world: Some("Made-up world".into()) };
        let failed = Card { id: 1, says: Says::Failed("Made-up reason".into()), world: None };
        for (card, px, parts) in [(&busy, VR_PX, vec![Part::Hide]), (&failed, VR_FAILED_PX, vec![Part::Again, Part::Close])] {
            let size = card.size();
            assert!((px[0] as f32 - size.x * VR_S).abs() <= 1.0 && (px[1] as f32 - size.y * VR_S).abs() <= 1.0);
            assert_eq!(card.parts().iter().map(|p| p.0).collect::<Vec<_>>(), parts);
            for (part, r) in card.parts() {
                assert_eq!(card.part_at_uv([r.center().x / size.x, r.center().y / size.y]), Some(part));
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(r));
            }
            assert_eq!(card.part_at(pos2(4.0, 4.0)), None);
        }
    }

    #[test]
    fn the_card_paints_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for words in [LOADING, NOT_STARTED, NEVER_CAME, CLOSED_EARLY, "Launch screen", "3D pictures while VRChat starts", "All around you in the headset, until VRChat is there."] {
                    assert_ne!(tr(words), words, "{language:?}: {words}");
                }
            });
        }
    }
}
