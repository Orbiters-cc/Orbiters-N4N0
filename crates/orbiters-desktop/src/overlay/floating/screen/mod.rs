//! This computer's screen in the headset (batch 1237): the button beside the watch opens and closes it. It hangs in the room, nothing round
//! it; a laser on it is the computer's mouse ([`mouse`], [`desk`]); a grip on it, or a pull on the handle under it ([`bar`]), takes it, and
//! held, the stick pushes, pulls and sizes it. Let go, it stays there, and opens there the next time. Its buttons also choose the monitor or
//! the window ([`source`]), open a keyboard ([`keys`]), bend it round the person and hang it on a hand.
//!
//! It closes with the closing effect of the menus ([`leaving`]), its buttons with it.
//!
//! It costs nothing while it is closed: no overlay, no texture, no capture. While nobody looks at it (behind the person, under a menu, the
//! headset taken off) no picture is taken, and after two seconds the capture ends; the last picture waits ([`capture`]).
//!
//! Only the person sees it: VRChat's pictures and streams are of VRChat's own cameras. What reads the headset's own picture would have it, so
//! it goes while a first-person video records, live translation leaves its place out ([`PLACED`]), and a report made with it up has no
//! picture.

pub mod bar;
#[cfg(windows)]
mod capture;
pub mod desk;
pub mod keys;
pub mod leaving;
pub mod mouse;
pub mod source;
pub mod stand_in;

use super::input::{Outcome, Target, PANEL};
use super::space::{self, Follow, Quad};
use crate::backend::Ctl;
pub use crate::computer_screen::OFFERED;
use crate::overlay::room::On;
use crate::overlay::{vr_log, Presenter, SharedCtx};
use bar::{Bar, Part, Under};
use orbiters_core::settings::{Hand, VrScreenSettings};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where it is while it shows (tracking space), for live translation to keep out of what it reads, as [`super::stop::PLACED`].
pub static PLACED: std::sync::Mutex<Option<Quad>> = std::sync::Mutex::new(None);

/// How far before the eyes it opens the first time, and how far under them its middle is.
const OPENS_M: f32 = 1.3;
const OPENS_BELOW_M: f32 = 0.05;
/// Held, how near and how far the stick takes it, and how fast: metres a second, and how much of its size a second.
pub const NEAREST_M: f32 = 0.3;
pub const FARTHEST_M: f32 = 5.0;
const PUSH: f32 = 1.6;
const GROW: f32 = 0.9;
/// The stick does something past this much.
const DEAD: f32 = 0.25;
/// Its buttons stay this long after the laser went, and this long once it opened.
const LINGER: Duration = Duration::from_millis(700);
const GREET: Duration = Duration::from_secs(4);
/// Why a press did nothing is said this long.
const SAYS: Duration = Duration::from_secs(5);
/// A press of a button changes its size this quickly.
const SIZING: Spring = Spring::SNAPPY;
/// Over the 3D view and the avatar's screen's picture (2 to 5), under Orbiters' menus and what floats beside them (10 to 16).
const SORT_ORDER: u32 = 5;
/// Its line in `vr-test.log` while it is open.
const SAID_EVERY: Duration = Duration::from_secs(30);

/// Whether it may show this turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum May {
    Show,
    /// Something it must not cover is up (a menu of VRChat's or ours, SteamVR's dashboard): it fades until that goes.
    GiveWay,
    /// The headset's own picture is being kept: it goes at once.
    Private,
}

/// How much of a full turn its width goes round, for each step of its button.
pub const BENDS: [f32; 3] = [0.0, 0.05, 0.1];
/// A picture this many pixels wide for a hundred percent of Windows' text size, opened this wide [`OPENS_M`] away, is read: the small letters of a page's
/// 16 pixel text are 6 of the pixels of a headset with 22 to a degree, and nine words of ten are made out where half are at 1.6 m and none at 1 m
/// (measured 2026-12-25 on made pictures, SteamVR's own smaller copies of a picture counted in).
const READ_PX_PER_M: f32 = 1280.0;
/// No taller than this when it opens, nor wider: past it the head turns for each line.
const FIRST_TALLEST_M: f32 = 1.3;
const FIRST_WIDEST_M: f32 = 2.5;
/// From this wide on it opens bent more: flat, its edges lean away from the eyes and their text is a third narrower.
const FIRST_BENT_M: f32 = 1.6;
/// On a hand it first hangs this far over the controller.
const OVER_HAND_M: f32 = 0.17;
/// What the keys type is read again this often while they show (another window, another language, Caps Lock).
const LABELS_EVERY: Duration = Duration::from_millis(400);

/// What SteamVR was last told of an overlay's place: in the room, or on a controller, which it then moves with the hand at the headset's
/// own rate.
#[derive(Clone, Copy, Debug, Default)]
pub struct Told(Option<(On, Matrix34, f32)>);

impl Told {
    pub(in crate::overlay) fn tell(&mut self, overlay: &vr::Overlay, handle: vr::OverlayHandle, quad: &Quad, on: Option<(u32, Matrix34)>) {
        self.tell_on(overlay, handle, quad, on.map_or(On::Standing, |(device, pose)| On::Device(device, pose)));
    }

    /// [`Told::tell`], in the person's room or wherever `on` says.
    pub(in crate::overlay) fn tell_on(&mut self, overlay: &vr::Overlay, handle: vr::OverlayHandle, quad: &Quad, on: On) {
        let at = on.told(&quad.transform);
        if self.0.is_some_and(|(was, t, w)| was.like(&on) && w == quad.width && space::near(&t, &at, 0.0003, 0.00002)) {
            return;
        }
        let _ = overlay.set_width_in_meters(handle, quad.width);
        self.0 = on.tell(overlay, handle, &at).is_ok().then_some((on, at, quad.width));
    }
}

/// What of it can be pointed at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placed {
    pub screen: Option<Quad>,
    pub bar: Option<Quad>,
    /// The bar's handle, as [`super::input::Targets::handle`].
    pub handle: Option<([f32; 4], space::V3)>,
    /// How much the screen is bent, and the hand it hangs on.
    pub bend: f32,
    pub on_hand: Option<usize>,
}

/// Off Windows nothing is captured ([`OFFERED`]).
#[cfg(not(windows))]
mod capture {
    use super::desk::Place;
    use crate::overlay::Presenter;
    use orbiters_openvr as vr;

    #[derive(Default)]
    pub struct Feed;

    impl Feed {
        pub fn source(&self) -> super::source::Source {
            super::source::Source::Main
        }
        pub fn show(&mut self, _source: super::source::Source) {}
        pub fn place(&self) -> Option<Place> {
            None
        }
        pub fn shown(&self) -> bool {
            false
        }
        pub fn failing(&self) -> bool {
            true
        }
        pub fn counts(&self) -> (u64, usize) {
            (0, 0)
        }
        pub fn going(&self) -> bool {
            false
        }
        pub(in crate::overlay) fn turn(&mut self, _overlay: &vr::Overlay, _presenter: &mut Presenter, _handle: vr::OverlayHandle, _seen: bool, _now: std::time::Instant) {}
    }
}

pub struct Screen {
    handle: vr::OverlayHandle,
    bar: Bar,
    feed: capture::Feed,
    /// Where it is, once the eyes' place is known.
    at: Option<Matrix34>,
    /// Where it was left in the room, and on a hand (in the controller's space).
    left_at: Option<Matrix34>,
    hand_at: Option<Matrix34>,
    /// The hand it hangs on, and both controllers as of this turn.
    on_hand: Option<usize>,
    /// The hand that holds it now, and it in that hand's space.
    held_on: Option<(usize, Matrix34)>,
    grips: [Option<(u32, Matrix34)>; 2],
    head: Option<Matrix34>,
    bend: usize,
    /// The person chose its size in the room, and how it is bent. Until then both are what its page is read best with ([`first_size`]), worked out for
    /// a picture of these pixels.
    sized: bool,
    curved: bool,
    first_for: Option<[i32; 2]>,
    /// The curvature SteamVR was last told.
    bent: f32,
    under: Arc<Under>,
    labelled: Option<Instant>,
    /// Until when it says why a press did nothing, and what was open under its buttons before.
    refused: Option<(Instant, Arc<Under>)>,
    /// The key held down: the hand that holds it, which, and when it types again.
    key: Option<(usize, usize, Instant)>,
    width: Follow,
    /// The width its buttons ask for, and the one it has in the other place (on a hand, or in the room).
    width_to: f32,
    other_width: f32,
    /// Its height for a width of one.
    tall: f32,
    /// How far from the eyes it is.
    far: f32,
    fade: Follow,
    alpha: f32,
    visible: bool,
    told: Told,
    published: Option<Quad>,
    held: bool,
    closing: bool,
    /// Closed, it stands as it was until its closing effect's first picture is there ([`leaving`]).
    leaving: bool,
    /// Its buttons show until then.
    bar_until: Option<Instant>,
    greeted: bool,
    hover: [Option<Part>; 2],
    mouse: mouse::Mouse,
    hand: desk::Hand,
    acts: Vec<mouse::Act>,
    going: bool,
    said: (Instant, u64),
}

impl Screen {
    pub fn open(overlay: &vr::Overlay, key: &str, settings: &VrScreenSettings) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.computer-screen"), "Orbiters computer screen").map_err(|c| crate::overlay::slots::failed("the computer screen: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let bar = match Bar::new(overlay, key) {
            Ok(bar) => bar,
            Err(e) => {
                let _ = overlay.destroy(handle);
                return Err(e);
            }
        };
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        let _ = overlay.set_alpha(handle, 0.0);
        vr_log::line("computer screen: opened"); // i18n: not shown (a log's line)
        let on_hand = settings.hand.map(|h| usize::from(h == Hand::Right));
        let (width, other_width) = if on_hand.is_some() { (settings.hand_width(), settings.width()) } else { (settings.width(), settings.hand_width()) };
        let kept = |m: Option<[[f32; 4]; 3]>| m.map(|m| Matrix34 { m }).and_then(|m| space::orthonormal(&m));
        let mut feed = capture::Feed::default();
        feed.show(source::named(settings.monitor.as_deref()));
        Ok(Self {
            handle,
            bar,
            feed,
            at: None,
            left_at: kept(settings.placement),
            hand_at: kept(settings.hand_placement),
            on_hand,
            held_on: None,
            grips: [None; 2],
            head: None,
            bend: usize::from(settings.bend).min(BENDS.len() - 1),
            sized: settings.sized,
            curved: settings.curved,
            first_for: None,
            bent: 0.0,
            under: Arc::default(),
            labelled: None,
            refused: None,
            key: None,
            width: Follow::at(width),
            width_to: width,
            other_width,
            tall: 9.0 / 16.0,
            far: OPENS_M,
            fade: Follow::at(0.0),
            alpha: 0.0,
            visible: false,
            told: Told::default(),
            published: None,
            held: false,
            closing: false,
            leaving: false,
            bar_until: None,
            greeted: false,
            hover: [None; 2],
            mouse: mouse::Mouse::default(),
            hand: desk::Hand::default(),
            acts: Vec::new(),
            going: false,
            said: (Instant::now(), 0),
        })
    }

    /// It is to go: it fades, then [`Screen::gone`].
    pub fn close(&mut self) {
        self.closing = true;
    }

    /// Pressed again while it fades: it stays.
    pub fn stay(&mut self) {
        (self.closing, self.leaving) = (false, false);
    }

    /// Its closing effect begins: it waits for its first picture as it stands.
    fn leave(&mut self) {
        self.leaving = true;
    }

    fn leaving(&self) -> bool {
        self.leaving
    }

    /// Its effect does not come: it fades as ever.
    fn fades(&mut self) {
        self.leaving = false;
    }

    /// Its closing effect is there in its place: nothing of it shows any more.
    fn went(&mut self, overlay: &vr::Overlay) {
        let _ = overlay.hide(self.handle);
        (self.fade, self.alpha, self.visible, self.leaving) = (Follow::at(0.0), 0.0, false, false);
        self.bar.went(overlay);
        self.publish(None);
    }

    /// What of it closes, as it shows now: none while it does not.
    #[cfg(windows)]
    fn leaves(&self) -> Option<leaving::Leaves> {
        let quad = self.quad(self.at.filter(|_| self.visible && self.alpha >= 0.5)?);
        let on = self.held_on.map_or(self.on_hand, |(h, _)| Some(h)).and_then(|h| Some((h, self.grips[h]?)));
        let device = on.map(|(_, (device, _))| device);
        // (Cut into eight tiles where it is as wide as most: those of a page.)
        let pieces = crate::overlay::closing::pieces([], egui::vec2(760.0, 760.0 * self.tall));
        let screen = crate::overlay::closing::Part { handle: self.handle, at: quad.transform, width_m: quad.width, alpha: self.alpha, on: device, pieces };
        let given = crate::overlay::closing::Given { part: 0, bend: self.bent, most: leaving::sizes(quad.width).0, picture: self.feed.last()?.clone() };
        let parts = std::iter::once(screen).chain(self.bar.leaves(&quad, self.far, device)).collect();
        Some(leaving::Leaves { parts, given, quad, on: on.map(|(h, (_, grip))| (h, grip)) })
    }

    #[cfg(not(windows))]
    fn leaves(&self) -> Option<leaving::Leaves> {
        None
    }

    #[cfg(all(test, windows))]
    fn lend(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, px: [u32; 2]) {
        self.feed.lend(overlay, presenter, self.handle, px);
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Closed, and nothing of it shows any more.
    pub fn gone(&self) -> bool {
        self.closing && self.alpha == 0.0
    }

    /// A picture of it is before the eyes, or may be.
    pub fn showing(&self) -> bool {
        self.visible
    }

    pub(in crate::overlay) fn destroy(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) {
        self.publish(None);
        let _ = overlay.hide(self.handle);
        let _ = overlay.destroy(self.handle);
        #[cfg(windows)]
        let presenter = presenter.map(|p| {
            // Its pictures go with it, in a moment.
            p.released();
            p
        });
        self.bar.destroy(overlay, presenter);
        vr_log::line(&format!("computer screen: closed, {} pictures in all", self.feed.counts().0)); // i18n: not shown (a log's line)
    }

    fn quad(&self, at: Matrix34) -> Quad {
        Quad { transform: at, width: self.width.value, height: self.width.value * self.tall }
    }

    /// Its sizes where it is now.
    fn sizes(&self) -> [f32; 9] {
        if self.on_hand.is_some() { VrScreenSettings::HAND_WIDTHS } else { VrScreenSettings::WIDTHS }
    }

    /// One turn, the eyes at `head`, the controllers at `grips` (left, right), `worn` the headset on the face: its newest picture, where it is, how much of it shows.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay) fn place(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, head: Option<&Matrix34>, grips: [Option<(u32, Matrix34)>; 2], may: May, worn: bool, dt: f32, live: bool, now: Instant) -> Placed {
        if self.leaving {
            // (On a hand SteamVR moves it.)
            return Placed::default();
        }
        self.grips = grips;
        self.head = head.copied();
        // Held, it is on the hand that holds it: SteamVR moves it with that controller at the headset's own rate.
        let rides = self.held_on.map_or(self.on_hand, |(h, _)| Some(h)).and_then(|h| grips[h]);
        match (rides, head) {
            (Some((_, grip)), Some(head)) => {
                let on = match self.held_on {
                    Some((_, on)) => on,
                    None => *self.hand_at.get_or_insert_with(|| over_hand(&grip, head)),
                };
                self.at = Some(space::compose(&grip, &on));
            }
            (None, Some(head)) if self.at.is_none() && self.on_hand.is_none() => {
                self.at = Some(self.left_at.filter(|at| space::in_view(at, head)).unwrap_or_else(|| space::before_eyes(head, OPENS_M, OPENS_BELOW_M)));
            }
            _ => {}
        }
        if live {
            self.width.step(self.width_to, dt, SIZING);
        } else {
            self.width = Follow::at(self.width_to);
        }
        let Some(at) = self.at else { return Placed::default() };
        if let Some(place) = self.feed.place() {
            self.tall = place.height as f32 / place.width as f32;
            self.open_to_read([place.width, place.height]);
        }
        let quad = self.quad(at);
        if let Some(head) = head {
            self.far = space::length(space::sub(space::position(&at), space::position(head)));
        }
        // On a hand whose controller is lost it waits for it.
        let shows = may == May::Show && !self.closing && (self.on_hand.is_none() || self.held || rides.is_some());
        // Its pictures are taken only while they can be seen.
        let seen = shows && worn && head.is_some_and(|h| quad.in_sight(h));
        self.feed.turn(overlay, presenter, self.handle, seen, now);
        self.note(now);
        if shows && !self.greeted && self.feed.shown() {
            self.greeted = true;
            self.bar_until = Some(now + GREET);
        }

        let to = if shows && self.feed.shown() { 1.0 } else { 0.0 };
        if live && may != May::Private {
            self.fade.step(to, dt, Spring::SNAPPY);
        } else {
            self.fade = Follow::at(to);
        }
        let alpha = if self.fade.value < 0.01 || !self.feed.shown() { 0.0 } else { self.fade.value.min(1.0) };
        // On a hand it is small: flat.
        let bend = if self.on_hand.is_some() { 0.0 } else { BENDS[self.bend] };
        if alpha > 0.0 {
            self.told.tell(overlay, self.handle, &quad, rides);
            if self.bent != bend && overlay.set_curvature(self.handle, bend).is_ok() {
                self.bent = bend;
            }
        }
        if (alpha - self.alpha).abs() >= 0.01 || (alpha == 0.0) != (self.alpha == 0.0) || (alpha == 1.0) != (self.alpha == 1.0) {
            let _ = overlay.set_alpha(self.handle, alpha);
            self.alpha = alpha;
        }
        if (alpha > 0.0) != self.visible {
            let _ = if alpha > 0.0 { overlay.show(self.handle) } else { overlay.hide(self.handle) };
            self.visible = alpha > 0.0;
        }
        self.publish(self.visible.then_some(quad));

        // What cannot be captured now is said under the buttons, unless something else is open there.
        let no_picture = self.feed.failing() && !self.feed.shown();
        match *self.under {
            Under::Nothing if no_picture => self.under = Arc::new(Under::Failing),
            Under::Failing if !no_picture => self.under = Arc::default(),
            _ => {}
        }
        let wanted = shows && (self.held || self.feed.failing() || *self.under != Under::Nothing || self.bar_until.is_some_and(|until| now < until));
        let bar = self.bar.place(overlay, bar::under(&quad, self.far, self.under.px()), rides, wanted, dt, live && may != May::Private);
        Placed { screen: (shows && self.alpha > 0.5).then_some(quad), bar, handle: bar.map(|b| bar::handle(&b, &self.under)), bend, on_hand: self.on_hand }
    }

    /// What the lasers do on it, `sticks` the sticks of the hands that have it and `triggers` those held, `dt` seconds after the last turn.
    /// Returns whether one of its buttons was pressed.
    #[allow(clippy::too_many_arguments)]
    pub fn act(&mut self, backend: &Ctl, outcome: &Outcome, held_by: Option<usize>, sticks: [[f32; 2]; 2], triggers: [bool; 2], dt: f32, now: Instant) -> bool {
        let on = |i: usize| matches!(outcome.lasers[i], Some((Target::Surface(PANEL) | Target::Bar, _)));
        let let_go = std::mem::replace(&mut self.held, held_by.is_some()) && held_by.is_none();
        if self.held || on(0) || on(1) {
            self.bar_until = Some(self.bar_until.map_or(now + LINGER, |until| until.max(now + LINGER)));
        }
        if let Some(at) = outcome.moved[PANEL] {
            self.at = Some(at);
        }
        self.held_on = outcome.on_hand;
        if let Some(hand) = held_by {
            let [x, _] = resting(sticks[hand]);
            if x != 0.0 {
                let [least, .., most] = self.sizes();
                self.width_to = (self.width.value * (x * GROW * dt).exp()).clamp(least, most);
                self.width = Follow::at(self.width_to);
                self.sized |= self.on_hand.is_none();
            }
        }
        self.hover = std::array::from_fn(|i| match outcome.lasers[i] {
            Some((Target::Bar, hit)) => Part::at(hit.uv, &self.under),
            _ => None,
        });
        let pressed = outcome.bar_press.and_then(|uv| Part::at(uv, &self.under));
        if let Some(part) = pressed {
            self.press(part, now);
        }
        self.type_on(triggers, now);
        if let Some((_, before)) = self.refused.take_if(|(until, _)| now >= *until) {
            // Unless something else was opened there meanwhile.
            if *self.under == Under::Refused {
                self.under = before;
            }
        }
        if let_go {
            self.keep_place();
        }
        if let_go || matches!(pressed, Some(Part::Smaller | Part::Larger | Part::Bend | Part::Hand | Part::Choice(_))) {
            self.save(backend);
        }

        // The laser on the screen is the mouse of the monitor it shows.
        let pointing = (0..2).find_map(|i| match outcome.lasers[i] {
            Some((Target::Surface(PANEL), hit)) if outcome.pointer[PANEL].is_some_and(|_| held_by != Some(i)) => Some((i, hit)),
            _ => None,
        });
        if self.hand.taken_over() {
            self.mouse.taken_over();
        }
        self.acts.clear();
        let far = pointing.map_or(self.far, |(_, hit)| hit.distance).max(0.1);
        let laser = mouse::Laser {
            at: outcome.pointer[PANEL].filter(|_| pointing.is_some()),
            span: [self.width.value / far, self.width.value * self.tall / far],
            button: outcome.button[PANEL],
            stick: pointing.map_or([0.0; 2], |(i, _)| sticks[i]),
        };
        self.mouse.step(&laser, now, dt, &mut self.acts);
        if let Some(place) = self.feed.place().filter(|_| stand_in::allows(self.feed.source())) {
            if self.hand.act(self.feed.source(), &place, &self.acts) {
                self.say_refused(now);
            }
        } else {
            // What was shown is gone in the middle of a drag.
            self.hand.let_go();
        }
        pressed.is_some()
    }

    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>) {
        if self.leaving {
            return;
        }
        let look = bar::Look { hover: self.hover, held: self.held, bend: self.bend, on_hand: self.on_hand.is_some(), next_right: self.mouse.next_right, under: self.under.clone(), language: orbiters_i18n::language() };
        self.bar.paint(overlay, presenter, shared, look);
    }

    /// What hangs under its buttons.
    pub fn under(&self) -> &Under {
        &self.under
    }

    /// The hands whose trigger, grip and stick are the screen's this turn: a laser on it or on its buttons, or the screen held.
    pub fn hands(outcome: &Outcome, held_by: Option<usize>) -> [bool; 2] {
        std::array::from_fn(|i| held_by == Some(i) || matches!(outcome.lasers[i], Some((Target::Surface(PANEL) | Target::Bar, _))))
    }

    /// A button of the bar, a key or a choice pressed.
    fn press(&mut self, part: Part, now: Instant) {
        if stand_in::here() {
            vr_log::line(&format!("computer screen: pressed {part:?}")); // i18n: not shown (a log's line)
        }
        match part {
            Part::Smaller | Part::Larger => {
                self.width_to = stepped(self.width_to, part == Part::Larger, self.sizes());
                self.sized |= self.on_hand.is_none();
            }
            Part::Close => self.close(),
            Part::RightClick => self.mouse.next_right ^= true,
            Part::Bend => {
                self.bend = (self.bend + 1) % BENDS.len();
                self.curved = true;
            }
            Part::Hand => {
                // The hand that presses puts it on the other one.
                let other = self.hover.iter().position(|h| *h == Some(Part::Hand)).map_or(0, |presses| 1 - presses);
                self.on_hand = if self.on_hand.is_some() { None } else { Some(other) };
                std::mem::swap(&mut self.width_to, &mut self.other_width);
                self.width = Follow::at(self.width_to);
                match (self.on_hand.and_then(|h| self.grips[h]), self.head) {
                    // Kept from the other hand it may look away here: it hangs over this one anew.
                    (Some((_, grip)), Some(head)) => self.hand_at = self.hand_at.filter(|on| faces(&space::compose(&grip, on), &head)),
                    // Back in the room, where it was left. Without its controller it fades where it is, until that is back.
                    _ if self.on_hand.is_none() => self.at = None,
                    _ => {}
                }
            }
            Part::Which => {
                self.under = Arc::new(match *self.under {
                    Under::Choices { .. } => Under::Nothing,
                    _ => Under::Choices { all: source::choices(), now: source::exactly(self.feed.source()) },
                });
            }
            Part::Keyboard => {
                self.under = Arc::new(match *self.under {
                    Under::Keys { .. } => Under::Nothing,
                    _ => {
                        self.labelled = Some(now);
                        Under::Keys { labels: keys::labels(&Default::default()), waiting: Default::default() }
                    }
                });
            }
            Part::Choice(n) => {
                if let Under::Choices { all, .. } = &*self.under {
                    if let Some(choice) = all.get(n) {
                        // A window that is put away has no picture: it comes back, as when it is chosen on the taskbar.
                        if source::hidden(choice.source) {
                            source::bring(choice.source);
                        }
                        self.feed.show(choice.source);
                    }
                }
                self.under = Arc::default();
            }
            Part::Key(n) => {
                self.strike(n, now);
                let hand = self.hover.iter().position(|h| *h == Some(part)).unwrap_or(1);
                self.key = Some((hand, n, now + keys::REPEATS_AFTER));
            }
            Part::Handle => {}
        }
    }

    /// A key typed.
    fn strike(&mut self, n: usize, now: Instant) {
        let (Under::Keys { waiting, .. }, Some(key)) = (Arc::make_mut(&mut self.under), keys::key(n)) else { return };
        let before = *waiting;
        let typed = waiting.press(key);
        if *waiting != before || key == keys::CAPS {
            self.labelled = None;
        }
        if !typed.is_empty() && source::refuses(None) {
            self.say_refused(now);
        } else {
            if stand_in::allows(source::typed_into()) {
                keys::tell(&typed);
            }
        }
    }

    fn say_refused(&mut self, now: Instant) {
        if *self.under != Under::Refused {
            let before = std::mem::replace(&mut self.under, Arc::new(Under::Refused));
            self.refused = Some((now + SAYS, before));
        } else if let Some((until, _)) = self.refused.as_mut() {
            *until = now + SAYS;
        }
    }

    /// The key held types again, and the keys say what they type now.
    fn type_on(&mut self, triggers: [bool; 2], now: Instant) {
        if !matches!(*self.under, Under::Keys { .. }) {
            self.key = None;
            return;
        }
        if let Some((hand, n, at)) = self.key {
            if !triggers[hand] || self.hover[hand] != Some(Part::Key(n)) {
                self.key = None;
            } else if now >= at && !keys::key(n).is_some_and(|k| keys::HELD.contains(&k) || k == keys::CAPS) {
                self.strike(n, now);
                self.key = Some((hand, n, now + keys::REPEATS_EVERY));
            }
        }
        if self.labelled.is_none_or(|at| now.duration_since(at) >= LABELS_EVERY) {
            self.labelled = Some(now);
            let said = match &*self.under {
                Under::Keys { labels, waiting } => Some(keys::labels(waiting)).filter(|new| new != labels),
                _ => None,
            };
            if let Some(said) = said {
                if let Under::Keys { labels, .. } = Arc::make_mut(&mut self.under) {
                    *labels = said;
                }
            }
        }
    }

    /// The size and the curve what it shows is read best with, until the person chose them. `px`: its picture's pixels.
    fn open_to_read(&mut self, px: [i32; 2]) {
        if (self.sized && self.curved) || self.first_for == Some(px) {
            return;
        }
        let new = self.first_for.replace(px).is_none();
        let (width, bend) = first_size(px, source::text_size(self.feed.source()));
        if !self.sized {
            // (On a hand it has its own size: this one is for when it comes back to the room.)
            if self.on_hand.is_some() {
                self.other_width = width;
            } else {
                self.width_to = width;
                if new && !self.visible {
                    self.width = Follow::at(width);
                }
            }
        }
        if !self.curved {
            self.bend = bend;
        }
    }

    /// Let go: it stays there, in the room or on its hand.
    fn keep_place(&mut self) {
        let Some(at) = self.at else { return };
        match self.on_hand {
            Some(h) => {
                if let Some((_, grip)) = self.grips[h] {
                    self.hand_at = Some(space::compose(&space::inverse(&grip), &at));
                }
            }
            None => self.left_at = Some(at),
        }
    }

    fn save(&self, backend: &Ctl) {
        let (room, hand) = if self.on_hand.is_some() { (self.other_width, self.width_to) } else { (self.width_to, self.other_width) };
        backend.patch_settings(serde_json::json!({"floating": {"screen": {
            "placement": self.left_at.map(|at| at.m),
            "width_m": room,
            "bend": self.bend,
            "sized": self.sized,
            "curved": self.curved,
            "monitor": source::name_of(self.feed.source()),
            "hand": self.on_hand.map(|h| if h == 1 { Hand::Right } else { Hand::Left }),
            "hand_placement": self.hand_at.map(|at| at.m),
            "hand_width_m": hand,
        }}}));
    }

    fn publish(&mut self, quad: Option<Quad>) {
        if self.published != quad {
            self.published = quad;
            *orbiters_core::locks::Locked::locked(&PLACED) = quad;
        }
    }

    /// What it costs, in the log: when a capture starts and ends, and how many pictures went.
    fn note(&mut self, now: Instant) {
        let (pictures, textures) = self.feed.counts();
        if self.feed.going() != self.going {
            self.going = self.feed.going();
            let size = self.feed.place().unwrap_or_default();
            vr_log::line(&format!("computer screen: capture {} ({} by {}, {textures} textures)", if self.going { "started" } else { "ended" }, size.width, size.height)); // i18n: not shown (a log's line)
        }
        if now.duration_since(self.said.0) >= SAID_EVERY {
            vr_log::line(&format!("computer screen: {} pictures in {:.0} s, {textures} textures, shown {}", pictures - self.said.1, now.duration_since(self.said.0).as_secs_f32(), self.visible)); // i18n: not shown (a log's line)
            self.said = (now, pictures);
        }
    }
}

/// How far the stick pushes what a hand holds away this turn (metres, nearer negative).
pub fn pushed(stick: [f32; 2], dt: f32) -> f32 {
    resting(stick)[1] * PUSH * dt.min(0.1)
}

/// How much larger the stick makes what a hand holds this turn (1: as it is).
pub fn sized(stick: [f32; 2], dt: f32) -> f32 {
    (resting(stick)[0] * GROW * dt.min(0.1)).exp()
}

/// The stick past its rest, along the way it is pushed more: pushing the screen away does not size it too.
fn resting([x, y]: [f32; 2]) -> [f32; 2] {
    let past = |v: f32| if v.is_finite() && v.abs() > DEAD { v.signum() * (v.abs() - DEAD) / (1.0 - DEAD) } else { 0.0 };
    if x.abs() > y.abs() { [past(x), 0.0] } else { [0.0, past(y)] }
}

/// Over the controller at `grip`, facing the eyes of `head`: in the controller's space.
fn over_hand(grip: &Matrix34, head: &Matrix34) -> Matrix34 {
    let at = space::add(space::position(grip), [0.0, OVER_HAND_M, 0.0]);
    let world = space::facing(at, space::position(head), [0.0, 1.0, 0.0]).unwrap_or_else(|| space::before_eyes(head, 0.5, 0.2));
    space::compose(&space::inverse(grip), &world)
}

/// A screen at `at` shows its front to the eyes of `head`, well enough to be read.
fn faces(at: &Matrix34, head: &Matrix34) -> bool {
    space::unit(space::sub(space::position(head), space::position(at))).is_some_and(|to| space::dot(space::axis(at, 2), to) > 0.5)
}

/// How wide `px` pixels open, with Windows' text at `text` (1.5: 150 %), and how bent: one of the button's steps, the first its page is read at.
fn first_size([wide, tall]: [i32; 2], text: f32) -> (f32, usize) {
    let (wide, tall) = (wide.max(1) as f32, tall.max(1) as f32);
    let read = wide / text.clamp(1.0, 5.0) / READ_PX_PER_M;
    let most = FIRST_WIDEST_M.min(FIRST_TALLEST_M * wide / tall);
    let steps = VrScreenSettings::WIDTHS;
    let width = steps.into_iter().find(|w| *w >= read * 0.98).unwrap_or(steps[8]);
    let width = if width <= most { width } else { steps.into_iter().rev().find(|w| *w <= most).unwrap_or(steps[0]) };
    (width, if width >= FIRST_BENT_M { 2 } else { 1 })
}

/// The next of its sizes (`all`) from `width`.
fn stepped(width: f32, larger: bool, all: [f32; 9]) -> f32 {
    let next = if larger { all.into_iter().find(|w| *w > width * 1.02) } else { all.into_iter().rev().find(|w| *w < width * 0.98) };
    next.unwrap_or(width.clamp(all[0], all[all.len() - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_as_wide_as_its_text_is_read() {
        for (px, text, width, bend) in [
            ([2560, 1440], 1.0, 2.0, 2),
            // A 4K monitor at 150 % is the same page; at 100 % it would be taller than one looks at.
            ([3840, 2160], 1.5, 2.0, 2),
            ([3840, 2160], 1.0, 2.0, 2),
            ([2560, 1600], 1.0, 2.0, 2),
            ([1920, 1080], 1.0, 1.6, 2),
            ([1920, 1080], 1.25, 1.25, 1),
            ([3440, 1440], 1.0, 2.5, 2),
            ([5120, 1440], 1.0, 2.5, 2),
            // A tall window, a small one, and a size nothing has.
            ([1080, 1920], 1.0, 0.55, 1),
            ([400, 300], 1.0, 0.4, 1),
            ([0, 0], 0.0, 0.4, 1),
        ] {
            assert_eq!(first_size(px, text), (width, bend), "{px:?} at {text}");
        }
    }

    #[test]
    fn its_sizes_go_up_and_down_and_end() {
        let mut width = VrScreenSettings::default().width();
        for _ in 0..12 {
            let next = stepped(width, true, VrScreenSettings::WIDTHS);
            assert!(next >= width);
            width = next;
        }
        assert_eq!(width, VrScreenSettings::WIDTHS[8]);
        assert_eq!(stepped(1.1, false, VrScreenSettings::WIDTHS), 1.0, "from between two of them");
        assert_eq!(stepped(0.4, false, VrScreenSettings::WIDTHS), 0.4);
    }

    #[test]
    fn on_a_hand_it_hangs_over_it_and_faces_the_eyes() {
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0]);
        let grip = space::from_axes([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [-0.2, 1.1, -0.35]);
        let at = space::compose(&grip, &over_hand(&grip, &head));
        assert!((space::position(&at)[1] - 1.1 - OVER_HAND_M).abs() < 1e-4);
        let to_eyes = space::unit(space::sub(space::position(&head), space::position(&at))).unwrap();
        assert!(space::dot(space::axis(&at, 2), to_eyes) > 0.999);
        assert!(faces(&at, &head));
        let turned = space::from_axes([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], space::position(&at));
        assert!(!faces(&turned, &head), "its back to the eyes: it is hung anew");
    }

    #[test]
    fn the_stick_pushes_or_sizes_and_never_both() {
        assert_eq!(resting([0.2, -0.2]), [0.0, 0.0]);
        assert_eq!(resting([0.4, 1.0]), [0.0, 1.0]);
        assert_eq!(resting([-1.0, 0.6]), [-1.0, 0.0]);
        assert!(pushed([0.0, 1.0], 0.5) <= PUSH * 0.1, "a slow turn is no leap");
    }

    /// Graphics memory of this process on the overlay's card, in megabytes.
    /// (Not Windows' per-process counter: on Windows 11 23H2 it grows by one picture at every capture that ends, plain sessions too, while the card's own
    /// count stays where it was.)
    #[cfg(windows)]
    fn held(presenter: &mut Presenter) -> f64 {
        use windows::core::Interface;
        use windows::Win32::Graphics::Dxgi::{IDXGIAdapter3, IDXGIDevice, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
        let dxgi: IDXGIDevice = presenter.d3d11().unwrap().0.cast().unwrap();
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a live device's card, and a valid out parameter.
        unsafe { dxgi.GetAdapter().unwrap().cast::<IDXGIAdapter3>().unwrap().QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).unwrap() };
        info.CurrentUsage as f64 / 1e6
    }

    /// Batch 1237: each opening of the screen left one of its pictures on the graphics card.
    #[cfg(windows)]
    #[test]
    #[ignore = "captures the test's own window (`stand_in::TITLE`), which must be open"]
    fn what_a_closed_screen_leaves_on_the_graphics_card() {
        let client = vr::Client::connect_stand_in().unwrap();
        let overlay = client.overlay().unwrap();
        let mut presenter = Presenter { gpu: None, adapter: None, retry: Some(Instant::now()), refusals: 0 };
        let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.7], [0.0, 0.0, 1.0, 0.0]] };
        let mut shared = None;
        // A device's own part, made at its first use: not what a screen leaves.
        let before = held(&mut presenter);
        for how in ["its pictures", "it, its buttons unpainted", "all of it"] {
            let mut said = Vec::new();
            for _ in 0..3 {
                let window = source::Source::Window(source::titled(stand_in::TITLE).expect("the test's window"));
                let started = Instant::now();
                if how == "its pictures" {
                    let handle = overlay.create("cc.orbiters.test.pictures", "test").unwrap();
                    let mut feed = capture::Feed::default();
                    feed.show(window);
                    while started.elapsed().as_millis() < 2600 {
                        feed.turn(&overlay, &mut presenter, handle, true, Instant::now());
                        std::thread::sleep(std::time::Duration::from_millis(11));
                    }
                    let _ = overlay.destroy(handle);
                    drop(feed);
                    presenter.released();
                } else {
                    let mut screen = Screen::open(&overlay, "cc.orbiters.test", &VrScreenSettings::default()).unwrap();
                    screen.feed.show(window);
                    while !screen.gone() {
                        if started.elapsed().as_millis() > 2600 {
                            screen.close();
                        }
                        screen.place(&overlay, &mut presenter, Some(&head), [None; 2], May::Show, true, 0.011, true, Instant::now());
                        if how == "all of it" {
                            screen.paint(&overlay, &mut presenter, &mut shared);
                        }
                        presenter.settle(&overlay);
                        std::thread::sleep(std::time::Duration::from_millis(11));
                    }
                    screen.destroy(&overlay, Some(&mut presenter));
                }
                for _ in 0..110 {
                    presenter.settle(&overlay);
                    std::thread::sleep(std::time::Duration::from_millis(11));
                }
                said.push(held(&mut presenter).round());
            }
            eprintln!("{how}: {said:?} MB, {before:.0} before");
            // (Its buttons keep a picture for uploads: a few megabytes, once.)
            assert!(said.iter().all(|s| *s < before + 12.0) && said[2] <= said[0] + 1.0, "{how}: {said:?} MB, {before:.0} before");
        }
    }
}
