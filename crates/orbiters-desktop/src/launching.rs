//! What is seen from the press on Play until VRChat shows its own picture (the owner, batch 1308: "a VRChat launching screen the second we
//! hit play … a bunch of already in cache 3D pictures show one after the other with cool transitions until VRChat starts to display stuff
//! in VR"). This is its model and its card, the same for a headset ([`crate::overlay::launching`]) and N4N0's window.
//!
//! It begins at the press itself where the press is made ([`pressed`]: this process knows before the service does), or with the
//! service's word of a start asked for elsewhere ([`orbiters_core::launcher::LastStart`]). It ends:
//! - when VRChat shows its own picture ([`Facts::shows`]), after it did so for a moment: a short fade;
//! - when the start failed, never came or was over before VRChat was ready: the pictures go, the card says why, with Try again;
//! - when the person hides it, for that start;
//! - when the start was given up, everything is being closed, or after [`HARD`]: nobody is kept in it by a state that never ends.

use egui::{pos2, vec2, Align2, Painter, Pos2, Rect, Vec2};
use orbiters_core::launcher::{Game, LastStart, LaunchMode};
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

pub const LOADING: &str = mark("VRChat is loading…");
pub const NOT_STARTED: &str = mark("VRChat did not start");
pub const NEVER_CAME: &str = mark("It was asked to start and did not come up.");
pub const CLOSED_EARLY: &str = mark("It closed before it was ready.");

/// The dark ground comes this fast: a press is answered at once, never with a flash.
pub const COMES: Duration = Duration::from_millis(220);
/// And goes this fast, once VRChat's picture is behind it.
pub const GOES: Duration = Duration::from_millis(600);
/// VRChat's picture has to stay this long: its first frames come with gaps.
const STEADY: Duration = Duration::from_millis(400);
/// A press the service said nothing of within this was no start (it said why in its own place).
const PRESS_WAITS: Duration = Duration::from_secs(5);
/// A start older than this when it is first seen is not this moment's (the overlay came up beside a VRChat that waits).
const FRESH_MS: i64 = 90_000;
/// The longest one start is shown.
pub const HARD: Duration = Duration::from_secs(240);
/// How long a failure stays said.
const SAID_FOR: Duration = Duration::from_secs(30);

/// The press made in this process, until the service's word of it: when (Unix ms, 0: none) and how.
static PRESSED: AtomicI64 = AtomicI64::new(0);
static PRESSED_MODE: AtomicU8 = AtomicU8::new(0);

/// Play was pressed here: what is seen of it does not wait for the service.
pub fn pressed(action: &orbiters_core::launcher::Action) {
    use orbiters_core::launcher::Action;
    let mode = match action {
        Action::Play { mode, .. } | Action::PlayOn { mode, .. } | Action::PlayAt { mode, .. } | Action::AcceptInvite { mode, .. } | Action::AcceptInviteOn { mode, .. } => *mode,
        _ => return,
    };
    PRESSED_MODE.store(u8::from(mode == LaunchMode::Vr), Ordering::Relaxed);
    PRESSED.store(crate::controller::unix_ms(), Ordering::Release);
}

/// The last press made here.
pub fn last_press() -> Option<(i64, LaunchMode)> {
    let at = PRESSED.load(Ordering::Acquire);
    (at != 0).then(|| (at, if PRESSED_MODE.load(Ordering::Relaxed) == 1 { LaunchMode::Vr } else { LaunchMode::Desktop }))
}

/// What a look goes by.
#[derive(Clone, Debug)]
pub struct Facts<'a> {
    pub start: Option<&'a LastStart>,
    pub press: Option<(i64, LaunchMode)>,
    pub game: &'a Game,
    /// VRChat shows its own picture where this one is.
    pub shows: bool,
    /// Everything is being closed.
    pub quitting: bool,
    pub now: Instant,
    pub now_ms: i64,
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
    /// What its card goes by: it stays where it came when the service's word follows the press.
    card: i64,
    began: Option<Instant>,
    /// The service said this start.
    known: bool,
    /// VRChat itself was seen running for it.
    ran: bool,
    started: bool,
    shows_since: Option<Instant>,
    says: Option<Says>,
    ground: (f32, f32, Option<Instant>),
}

impl Show {
    /// The show of one place: a headset's ([`LaunchMode::Vr`]) or the window's.
    pub fn new(place: LaunchMode) -> Self {
        Self { place, phase: Phase::Off, of: 0, card: 0, began: None, known: false, ran: false, started: false, shows_since: None, says: None, ground: (0.0, 0.0, None) }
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

    fn begin(&mut self, of: i64, known: bool, now: Instant) {
        *self = Self { phase: Phase::On, of, card: of, began: Some(now), known, says: Some(Says::Starting), ground: self.ground, ..Self::new(self.place) };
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
        let idle = !matches!(f.game, Game::Running(_));
        // A start of the service's, never seen here; the press made here a moment ago is the same one.
        if let Some(start) = f.start.filter(|s| s.mode == self.place && s.at_ms > self.of && f.now_ms - s.at_ms < FRESH_MS && (s.failed.is_none() || self.phase == Phase::On && !self.known)) {
            if self.phase == Phase::On && !self.known {
                (self.of, self.known) = (start.at_ms, true);
            } else if !f.shows {
                self.begin(start.at_ms, true, now);
            } else {
                self.of = start.at_ms;
            }
        } else if let Some((at, _)) = f.press.filter(|(at, mode)| *mode == self.place && *at > self.of && f.now_ms - at < 2_000) {
            // (While VRChat runs a press goes into that game.)
            if idle && !f.shows && self.phase != Phase::On {
                self.begin(at, false, now);
            } else {
                self.of = at;
            }
        }
        match self.phase {
            Phase::Off => {}
            Phase::Failed { until } => {
                if now >= until || f.quitting || f.shows || matches!(f.game, Game::Running(_)) {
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
        self.shows_since = f.shows.then(|| self.shows_since.unwrap_or(now));
        if self.shows_since.is_some_and(|s| now.saturating_duration_since(s) >= STEADY) || f.quitting || age >= HARD || (!self.known && age >= PRESS_WAITS) {
            return self.leave(now);
        }
        let failed = f.start.filter(|s| self.known && s.at_ms == self.of).and_then(|s| s.failed.clone());
        if let Some(why) = failed {
            return if why.is_empty() { self.leave(now) } else { self.fail(why, now) };
        }
        match f.game {
            Game::Running(_) => {
                self.ran = true;
                self.says = Some(Says::Loading);
            }
            Game::Starting(_) => self.started = true,
            _ if self.ran => self.fail(tr(CLOSED_EARLY).to_string(), now),
            _ if self.started => self.fail(tr(NEVER_CAME).to_string(), now),
            _ => {}
        }
    }

    /// Hidden by the person, or the failure read: not shown again for this start.
    pub fn hide(&mut self, now: Instant) {
        self.leave(now);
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
pub const VR_WIDTH_M: f32 = 0.42;
/// Before the eyes and low: under the picture that is looked at.
pub const VR_SPOT: (f32, f32, f32) = (0.8, 0.34, 0.0);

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

    const T0: i64 = 1_800_000_000_000;

    struct World {
        t: Instant,
        ms: i64,
        start: Option<LastStart>,
        press: Option<(i64, LaunchMode)>,
        game: Game,
        shows: bool,
        quitting: bool,
        show: Show,
    }

    impl World {
        fn new() -> Self {
            Self { t: Instant::now(), ms: T0, start: None, press: None, game: Game::NotRunning, shows: false, quitting: false, show: Show::new(LaunchMode::Vr) }
        }

        fn look(&mut self, after_ms: u64) -> Frame {
            self.t += Duration::from_millis(after_ms);
            self.ms += after_ms as i64;
            self.show.step(&Facts { start: self.start.as_ref(), press: self.press, game: &self.game, shows: self.shows, quitting: self.quitting, now: self.t, now_ms: self.ms })
        }

        fn asked(&mut self, mode: LaunchMode) {
            self.start = Some(LastStart { at_ms: self.ms, mode, profile: 0, failed: None });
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
        w.game = Game::Starting(LaunchMode::Vr);
        let f = w.look(10);
        assert!(f.ground == 1.0 && f.pictures, "goes on: {f:?}");
        assert!(w.look(6_000).pictures, "a press the service answered does not run out");
        w.game = Game::Running(LaunchMode::Vr);
        assert_eq!(w.look(10).says, Some(Says::Loading));
        // VRChat's picture, first with a gap.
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
        w.start = Some(LastStart { at_ms: w.ms, mode: LaunchMode::Vr, profile: 0, failed: Some("Made-up reason".into()) });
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
        w.game = Game::Running(LaunchMode::Vr);
        w.press = Some((w.ms, LaunchMode::Vr));
        assert!(!w.look(10).pictures);
    }

    #[test]
    fn a_failure_gives_the_view_back_and_says_why_and_giving_up_says_nothing() {
        let mut w = World::new();
        w.asked(LaunchMode::Vr);
        w.look(300);
        w.start.as_mut().unwrap().failed = Some("Made-up reason".into());
        let f = w.look(10);
        assert_eq!((f.pictures, f.says), (false, Some(Says::Failed("Made-up reason".into()))));
        assert_eq!(w.look(700).ground, 0.0);
        assert!(w.look(20_000).says.is_some());
        assert!(w.look(10_000).says.is_none());
        // Tried again: a new start, a new show.
        w.asked(LaunchMode::Vr);
        assert!(w.look(10).pictures);
        w.start.as_mut().unwrap().failed = Some(String::new());
        let f = w.look(10);
        assert!(!f.pictures && f.says.is_none());
    }

    #[test]
    fn one_that_never_comes_or_closes_early_ends_it_with_the_reason() {
        for (seen, why) in [(Game::Starting(LaunchMode::Vr), NEVER_CAME), (Game::Running(LaunchMode::Vr), CLOSED_EARLY)] {
            let mut w = World::new();
            w.asked(LaunchMode::Vr);
            assert!(w.look(10).pictures, "not running yet is no failure");
            w.game = seen;
            w.look(1_000);
            w.game = Game::NotRunning;
            assert_eq!(w.look(10).says, Some(Says::Failed(tr(why).to_string())));
        }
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
        w.game = Game::Running(LaunchMode::Vr);
        w.look(10);
        assert!(w.look(HARD.as_millis() as u64 - 1).pictures);
        assert!(!w.look(1).pictures);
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
                for words in [LOADING, NOT_STARTED, NEVER_CAME, CLOSED_EARLY] {
                    assert_ne!(tr(words), words, "{language:?}: {words}");
                }
            });
        }
    }
}
