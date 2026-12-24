//! This computer's screen in the headset (batch 1237): the button beside the watch opens and closes it. It hangs in the room, nothing round
//! it; a laser on it is the computer's mouse ([`mouse`], [`desk`]); a grip on it, or a pull on the handle under it ([`bar`]), takes it, and
//! held, the stick pushes, pulls and sizes it. Let go, it stays there, and opens there the next time.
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
pub mod mouse;

use super::input::{Outcome, Target, PANEL};
use super::space::{self, Follow, Quad};
use crate::backend::Ctl;
use crate::overlay::{vr_log, Presenter, SharedCtx};
use bar::{Bar, Part};
use orbiters_core::settings::VrScreenSettings;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use std::time::{Duration, Instant};

/// It is there to be opened: its capture and its mouse are Windows'.
pub const OFFERED: bool = cfg!(windows);

/// What Settings calls its button on the wrist, and says of it.
pub const TITLE: &str = orbiters_i18n::mark("Computer screen button");
pub const WHY: &str = orbiters_i18n::mark("A second button beside the watch shows this computer's screen before you in VR. Your laser is its mouse: pull the trigger to click, hold it still for a right click, push the stick to scroll. Grip the screen to move it; while you hold it, the stick brings it nearer, sends it away and sizes it. Only you see it.");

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
/// A press of a button changes its size this quickly.
const SIZING: Spring = Spring::SNAPPY;
/// Over the 3D view and the avatar's screen's picture (2 to 5), under Orbiters' menus and what floats beside them (10 to 16).
const SORT_ORDER: u32 = 5;
/// Its line in `vr-test.log` while it is open.
const SAID_EVERY: Duration = Duration::from_secs(30);

/// Whether it may show this turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    Show,
    /// Something it must not cover is up (a menu of VRChat's or ours, SteamVR's dashboard): it fades until that goes.
    GiveWay,
    /// The headset's own picture is being kept: it goes at once.
    Private,
}

/// What of it can be pointed at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placed {
    pub screen: Option<Quad>,
    pub bar: Option<Quad>,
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
    /// Where it was left the last time.
    left_at: Option<Matrix34>,
    width: Follow,
    /// The width its buttons ask for.
    width_to: f32,
    /// Its height for a width of one.
    tall: f32,
    /// How far from the eyes it is.
    far: f32,
    fade: Follow,
    alpha: f32,
    visible: bool,
    told: Option<(Matrix34, f32)>,
    published: Option<Quad>,
    held: bool,
    closing: bool,
    /// Its buttons show until then.
    bar_until: Option<Instant>,
    greeted: bool,
    hover: Option<Part>,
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
        let width = settings.width();
        Ok(Self {
            handle,
            bar,
            feed: Default::default(),
            at: None,
            left_at: settings.placement.map(|m| Matrix34 { m }).and_then(|m| space::orthonormal(&m)),
            width: Follow::at(width),
            width_to: width,
            tall: 9.0 / 16.0,
            far: OPENS_M,
            fade: Follow::at(0.0),
            alpha: 0.0,
            visible: false,
            told: None,
            published: None,
            held: false,
            closing: false,
            bar_until: None,
            greeted: false,
            hover: None,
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
        self.closing = false;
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
        self.bar.destroy(overlay, presenter);
        vr_log::line(&format!("computer screen: closed, {} pictures in all", self.feed.counts().0)); // i18n: not shown (a log's line)
    }

    fn quad(&self, at: Matrix34) -> Quad {
        Quad { transform: at, width: self.width.value, height: self.width.value * self.tall }
    }

    /// One turn, the eyes at `head`, `worn` the headset on the face: its newest picture, where it is, how much of it shows.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay) fn place(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, head: Option<&Matrix34>, may: May, worn: bool, dt: f32, live: bool, now: Instant) -> Placed {
        if let (None, Some(head)) = (self.at, head) {
            self.at = Some(self.left_at.filter(|at| space::in_view(at, head)).unwrap_or_else(|| space::before_eyes(head, OPENS_M, OPENS_BELOW_M)));
        }
        if live {
            self.width.step(self.width_to, dt, SIZING);
        } else {
            self.width = Follow::at(self.width_to);
        }
        let Some(at) = self.at else { return Placed::default() };
        if let Some(place) = self.feed.place() {
            self.tall = place.height as f32 / place.width as f32;
        }
        let quad = self.quad(at);
        if let Some(head) = head {
            self.far = space::length(space::sub(space::position(&at), space::position(head)));
        }
        let shows = may == May::Show && !self.closing;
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
        if alpha > 0.0 && !self.told.is_some_and(|(t, w)| w == quad.width && space::near(&t, &at, 0.0003, 0.00002)) {
            let _ = overlay.set_width_in_meters(self.handle, quad.width);
            if overlay.set_transform_absolute(self.handle, &at).is_ok() {
                self.told = Some((at, quad.width));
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

        let wanted = shows && (self.held || self.feed.failing() || self.bar_until.is_some_and(|until| now < until));
        let bar = self.bar.place(overlay, bar::under(&quad, self.far), wanted, dt, live && may != May::Private);
        Placed { screen: (shows && self.alpha > 0.5).then_some(quad), bar }
    }

    /// What the lasers do on it, `sticks` the sticks of the hands that have it, `dt` seconds after the last turn. Returns whether one of
    /// its buttons was pressed.
    pub fn act(&mut self, backend: &Ctl, outcome: &Outcome, held_by: Option<usize>, sticks: [[f32; 2]; 2], dt: f32, now: Instant) -> bool {
        let on = |i: usize| matches!(outcome.lasers[i], Some((Target::Surface(PANEL) | Target::Bar, _)));
        let let_go = std::mem::replace(&mut self.held, held_by.is_some()) && held_by.is_none();
        if self.held || on(0) || on(1) {
            self.bar_until = Some(self.bar_until.map_or(now + LINGER, |until| until.max(now + LINGER)));
        }
        if let Some(at) = outcome.moved[PANEL] {
            self.at = Some(at);
        }
        if let Some(hand) = held_by {
            let [x, _] = resting(sticks[hand]);
            if x != 0.0 {
                let [least, .., most] = VrScreenSettings::WIDTHS;
                self.width_to = (self.width.value * (x * GROW * dt).exp()).clamp(least, most);
                self.width = Follow::at(self.width_to);
            }
        }
        self.hover = outcome.bar_hover.and_then(Part::at);
        let pressed = outcome.bar_press.and_then(Part::at);
        match pressed {
            Some(Part::Smaller) => self.width_to = stepped(self.width_to, false),
            Some(Part::Larger) => self.width_to = stepped(self.width_to, true),
            Some(Part::Close) => self.close(),
            Some(Part::Handle) | None => {}
        }
        if let_go || matches!(pressed, Some(Part::Smaller | Part::Larger)) {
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
        if let Some(place) = self.feed.place() {
            self.hand.act(&place, &self.acts);
        }
        pressed.is_some()
    }

    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>) {
        let look = bar::Look { hover: self.hover, held: self.held, failing: self.feed.failing() && !self.feed.shown(), language: orbiters_i18n::language() };
        self.bar.paint(overlay, presenter, shared, look);
    }

    /// The hands whose trigger, grip and stick are the screen's this turn: a laser on it or on its buttons, or the screen held.
    pub fn hands(outcome: &Outcome, held_by: Option<usize>) -> [bool; 2] {
        std::array::from_fn(|i| held_by == Some(i) || matches!(outcome.lasers[i], Some((Target::Surface(PANEL) | Target::Bar, _))))
    }

    fn save(&self, backend: &Ctl) {
        if let Some(at) = self.at {
            backend.patch_settings(serde_json::json!({"floating": {"screen": {"placement": at.m, "width_m": self.width_to}}}));
        }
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

/// The stick past its rest, along the way it is pushed more: pushing the screen away does not size it too.
fn resting([x, y]: [f32; 2]) -> [f32; 2] {
    let past = |v: f32| if v.is_finite() && v.abs() > DEAD { v.signum() * (v.abs() - DEAD) / (1.0 - DEAD) } else { 0.0 };
    if x.abs() > y.abs() { [past(x), 0.0] } else { [0.0, past(y)] }
}

/// The next of its sizes from `width`.
fn stepped(width: f32, larger: bool) -> f32 {
    let all = VrScreenSettings::WIDTHS;
    let next = if larger { all.into_iter().find(|w| *w > width * 1.02) } else { all.into_iter().rev().find(|w| *w < width * 0.98) };
    next.unwrap_or(width.clamp(all[0], all[all.len() - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_sizes_go_up_and_down_and_end() {
        let mut width = VrScreenSettings::default().width();
        for _ in 0..12 {
            let next = stepped(width, true);
            assert!(next >= width);
            width = next;
        }
        assert_eq!(width, VrScreenSettings::WIDTHS[8]);
        assert_eq!(stepped(1.1, false), 1.0, "from between two of them");
        assert_eq!(stepped(0.4, false), 0.4);
    }

    #[test]
    fn the_stick_pushes_or_sizes_and_never_both() {
        assert_eq!(resting([0.2, -0.2]), [0.0, 0.0]);
        assert_eq!(resting([0.4, 1.0]), [0.0, 1.0]);
        assert_eq!(resting([-1.0, 0.6]), [-1.0, 0.0]);
        assert!(pushed([0.0, 1.0], 0.5) <= PUSH * 0.1, "a slow turn is no leap");
    }
}
