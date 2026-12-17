//! Quit everything's feedback in the headset (batch 1202, Enzo after trying it in VR: "use the SteamVR overlay to darken everything
//! with a message (quitting VR) until everything is stopped"). From the confirmed press until it is over, the whole view darkens
//! smoothly and a card says what goes on: "Quitting VR…", then the step ("Closing VRChat…", "Closing SteamVR…"), and how to cancel
//! while that still can be done (the menu button). A program that does not close lifts the darkening at once and says so plainly:
//! nobody is left in the dark in a headset with a program stuck.
//!
//! **Our own two overlays, not the compositor's fade.** SteamVR's `FadeToColor` is the compositor's state for the scene: nothing
//! says it goes back when the process that asked for it ends, and a fade left on is a blind headset. Overlays are owned by the
//! connection that made them: SteamVR takes them down when this process ends however it ends (a crash, a kill), when SteamVR itself
//! goes down, and the overlay's teardown destroys them on every other exit (a quit, the service's link lost, an error, a panic). They
//! sit on top of everything, held to the headset: a black veil (85 %: the world stays faintly there, which is calmer than a void) at
//! 1.6 m, 10 m wide (about 145° either way), and the card in front of it at 1 m. While VRChat closes the veil covers its last frames
//! and SteamVR's own grey room that follows; when SteamVR goes down everything goes with it, ours too, and the headset shows its own
//! home (Virtual Desktop's), which nothing of ours can cover.
//!
//! It cannot stay: the veil is lifted when the quit is over (at once for anything but "everything closed"), when the service's state
//! says no quit is under way (a service started again), and after [`HARD`] by this overlay's own clock, whatever the service says.

use orbiters_i18n::{mark, tr};
use std::time::{Duration, Instant};

use crate::controller::quit_all::{Ended, State, Status};

/// How dark the view goes: the world stays faintly there.
pub const DARK: f32 = 0.85;
/// A fade's length, in or out: never a flash.
pub const FADE: Duration = Duration::from_millis(300);
/// The longest the view stays dark for one quit, by this overlay's own clock: the service's waits and its grace, and some.
pub const HARD: Duration = Duration::from_secs(40 + 25 + 2 + 20);
/// How long a result stays said once the view is back.
pub const RESULT_FOR: Duration = Duration::from_secs(8);
/// "Everything closed" holds the dark this long (SteamVR is going: what is left of it is not worth showing).
pub const CLOSED_HOLD: Duration = Duration::from_secs(3);

pub const QUITTING: &str = mark("Quitting VR…");
pub const TO_CANCEL: &str = mark("Press the menu button to cancel");
pub const VRCHAT_OPEN: &str = mark("VRChat is still open: close it yourself");
pub const STEAMVR_OPEN: &str = mark("SteamVR is still open: close it yourself");
pub const CANCELLED: &str = mark("Quitting cancelled");
pub const CLOSED: &str = mark("VR closed");
pub const TOO_LONG: &str = mark("Quitting is taking too long");
pub const VIEW_BACK: &str = mark("The view is back. Look at your computer's screen.");

/// What the card says.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: String,
    pub line: Option<String>,
    pub hint: Option<String>,
    /// Under way (a spinner), or a result that needs the person (a warning sign).
    pub busy: bool,
    pub warn: bool,
}

/// The card while it runs.
fn busy(state: State) -> Card {
    let line = match state {
        State::ClosingVrchat => Some(tr("Closing VRChat…").to_string()),
        State::ClosingVirtualDesktop => Some(tr("Closing Virtual Desktop…").to_string()),
        State::ClosingSteamVr => Some(tr("Closing SteamVR…").to_string()),
        _ => None,
    };
    Card { title: tr(QUITTING).to_string(), line, hint: state.can_cancel().then(|| tr(TO_CANCEL).to_string()), busy: true, warn: false }
}

/// The card once it is over.
fn result(status: &Status) -> Option<Card> {
    let ended = status.ended?;
    let said = status.said.clone();
    let (title, warn) = match ended {
        Ended::Done => (tr(CLOSED), false),
        Ended::VrchatStayed | Ended::VrchatOnlyStayed => (tr(VRCHAT_OPEN), true),
        Ended::VirtualDesktopStayed => return said.map(|title| Card { title, line: None, hint: None, busy: false, warn: true }),
        Ended::SteamVrStayed => (tr(STEAMVR_OPEN), true),
        Ended::Cancelled | Ended::CancelledSteamVrStays => (tr(CANCELLED), false),
        Ended::Nothing | Ended::NotStarted => return said.map(|said| Card { title: said, line: None, hint: None, busy: false, warn: ended == Ended::NotStarted }),
    };
    Some(Card { title: title.to_string(), line: said, hint: None, busy: false, warn })
}

/// A fade from one darkness to another, eased at both ends.
#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Fade {
    fn at(&self, now: Instant) -> f32 {
        let Some(since) = self.since else { return self.to };
        let t = (now.saturating_duration_since(since).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        self.from + (self.to - self.from) * eased
    }

    fn to(&mut self, to: f32, now: Instant) {
        if self.to != to {
            *self = Fade { from: self.at(now), to, since: Some(now) };
        }
    }
}

/// What one look gives: how dark the view is now, the card, and whether this turn's menu press cancels the quit.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub dark: f32,
    pub card: Option<Card>,
    pub cancel: bool,
}

/// The darkening's model, from the service's state and this overlay's own clock.
#[derive(Default)]
pub struct Veil {
    /// The quit shown: when its darkening began.
    began: Option<Instant>,
    fade: Fade,
    /// Given up on by [`HARD`]: lifted, and not darkened again for this quit.
    timed_out: bool,
    /// The result card, and until when.
    result: Option<(Card, Instant)>,
    /// Dark until then, then lifted ("everything closed").
    hold: Option<Instant>,
    /// Each hand's menu button at the last look.
    menu_down: [bool; 2],
}

impl Veil {
    /// One look: `status` the service's, `menu` each hand's menu button held now.
    pub fn step(&mut self, status: &Status, menu: [bool; 2], now: Instant) -> Frame {
        let pressed = menu.iter().zip(self.menu_down).any(|(now, before)| *now && !before);
        self.menu_down = menu;
        let under = status.state.under_way();
        if under {
            if self.began.is_none() && !self.timed_out {
                self.began = Some(now);
                self.result = None;
                self.hold = None;
                self.fade.to(DARK, now);
            }
            if self.began.is_some_and(|b| now.saturating_duration_since(b) > HARD) {
                // The overlay's own limit: the view comes back whatever the service says.
                self.began = None;
                self.timed_out = true;
                self.fade.to(0.0, now);
                let card = Card { title: tr(TOO_LONG).to_string(), line: Some(tr(VIEW_BACK).to_string()), hint: None, busy: false, warn: true };
                self.result = Some((card, now + RESULT_FOR));
            }
        } else {
            self.timed_out = false;
            if self.began.take().is_some() {
                let card = result(status);
                if status.ended == Some(Ended::Done) {
                    self.hold = Some(now + CLOSED_HOLD);
                } else {
                    // Anything that leaves a program running, a cancel, or no quit at all any more: the view comes back now.
                    self.fade.to(0.0, now);
                }
                let until = if status.ended == Some(Ended::Done) { now + CLOSED_HOLD } else { now + RESULT_FOR };
                self.result = card.map(|card| (card, until));
            }
        }
        if self.hold.is_some_and(|h| now >= h) {
            self.hold = None;
            self.fade.to(0.0, now);
        }
        if self.result.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.result = None;
        }
        let live = under && self.began.is_some();
        let card = if live { Some(busy(status.state)) } else { self.result.as_ref().map(|(card, _)| card.clone()) };
        let dark = self.fade.at(now);
        Frame { dark: if dark < 0.005 { 0.0 } else { dark }, card, cancel: live && pressed && status.state.can_cancel() }
    }

    /// Whether anything of it is to be seen.
    pub fn idle(&self, now: Instant) -> bool {
        self.began.is_none() && self.result.is_none() && self.hold.is_none() && self.fade.at(now) <= 0.0
    }
}

/// What changes in SteamVR this turn: the veil's darkness (0 hides it), the card (none hides it). Only changes, so that a fake sees
/// every call SteamVR would get.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Dark(f32),
    Card(Option<Card>),
}

/// The model and what was last put in SteamVR, turned into [`Op`]s.
#[derive(Default)]
pub struct Driver {
    pub veil: Veil,
    dark: f32,
    card: Option<Card>,
}

impl Driver {
    /// One turn: the changes to make, and whether a press cancelled the quit.
    pub fn turn(&mut self, status: &Status, menu: [bool; 2], now: Instant) -> (Vec<Op>, bool) {
        let frame = self.veil.step(status, menu, now);
        let mut ops = Vec::new();
        if (frame.dark - self.dark).abs() > 0.004 || (frame.dark == 0.0) != (self.dark == 0.0) {
            self.dark = frame.dark;
            ops.push(Op::Dark(frame.dark));
        }
        if frame.card != self.card {
            self.card = frame.card.clone();
            ops.push(Op::Card(frame.card));
        }
        (ops, frame.cancel)
    }

    /// Everything taken down (the overlay's teardown): what SteamVR must get so that nothing of it stays.
    pub fn release(&mut self) -> Vec<Op> {
        let mut ops = Vec::new();
        if self.dark != 0.0 {
            ops.push(Op::Dark(0.0));
        }
        if self.card.is_some() {
            ops.push(Op::Card(None));
        }
        *self = Driver::default();
        ops
    }

    /// Whether SteamVR shows anything of it now.
    pub fn showing(&self) -> bool {
        self.dark != 0.0 || self.card.is_some()
    }
}

/// The card painted: a dark card with the title, the step under way with a spinner (or a warning sign), and how to cancel.
pub fn paint_card(ui: &mut egui::Ui, rect: egui::Rect, card: &Card) {
    use egui::{pos2, Align2};
    use orbiters_ui::theme::{self, Txt};
    use orbiters_ui::widgets;
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 36.0, theme::ink_950());
    let cx = rect.center().x;
    let mut y = rect.top() + 78.0;
    widgets::text(&p, pos2(cx, y), Align2::CENTER_CENTER, &Txt::new(card.title.clone(), 44.0).color(theme::fg()));
    y += 70.0;
    if let Some(line) = &card.line {
        let galley = p.layout(line.clone(), egui::FontId::proportional(30.0), theme::fg_2(), rect.width() - 160.0);
        let w = galley.size().x;
        let lead = if card.busy || card.warn { 44.0 } else { 0.0 };
        let left = cx - (w + lead) / 2.0;
        if card.busy {
            orbiters_ui::feedback::spinner(&p, pos2(left + 14.0, y + 17.0), 13.0, 3.0, theme::accent());
        } else if card.warn {
            widgets::icon(&p, pos2(left + 14.0, y + 17.0), orbiters_ui::icons::WARNING_CIRCLE, 28.0, theme::WARN);
        }
        let h = galley.size().y;
        p.galley(pos2(left + lead, y), galley, theme::fg_2());
        y += h + 30.0;
    }
    if let Some(hint) = &card.hint {
        widgets::text(&p, pos2(cx, rect.bottom() - 46.0), Align2::CENTER_CENTER, &Txt::new(hint.clone(), 24.0).color(theme::fg_3()));
    }
    let _ = y;
}

/// In SteamVR: the veil and the card, made at the first quit and kept until the overlay ends.
pub use host::QuitVeil;

mod host {
    use super::*;
    use crate::overlay::{Canvas, Presenter, KEY};
    use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

    /// The card's pixels and size in the play space: 75 cm wide at 1 m, its title about 3.7 cm tall (2°), its lines 2.5 cm.
    const PX: [u32; 2] = [900, 340];
    const CARD_M: f32 = 0.75;
    const CARD_AT: f32 = 1.0;
    const VEIL_M: f32 = 10.0;
    const VEIL_AT: f32 = 1.6;
    /// Above every overlay of ours (theirs go to 30).
    const VEIL_ORDER: u32 = 1000;
    const CARD_ORDER: u32 = 1001;
    /// The card is painted again this often while its spinner turns.
    const FRAME: Duration = Duration::from_millis(80);

    fn ahead(distance: f32) -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -distance]] }
    }

    struct Made {
        veil: vr::OverlayHandle,
        card: vr::OverlayHandle,
        canvas: Canvas,
        presented: crate::overlay::presented::Presented,
        painted: Option<Instant>,
        veil_shown: bool,
        card_shown: bool,
    }

    #[derive(Default)]
    pub struct QuitVeil {
        driver: Driver,
        made: Option<Made>,
        /// SteamVR would not make them: tried once per quit (the tile still says the step).
        refused: bool,
    }

    impl QuitVeil {
        fn make(overlay: &vr::Overlay) -> Result<Made, i32> {
            let veil = crate::overlay::slots::create(overlay, &format!("{KEY}.quit-veil"), "Orbiters quitting")?; // i18n: not shown (a name for SteamVR)
            let card = match crate::overlay::slots::create(overlay, &format!("{KEY}.quit-card"), "Orbiters quitting") { // i18n: not shown (a name for SteamVR)
                Ok(card) => card,
                Err(code) => {
                    let _ = overlay.destroy(veil);
                    return Err(code);
                }
            };
            let _ = overlay.set_raw(veil, &[0, 0, 0, 255].repeat(16), 4, 4);
            let _ = overlay.set_width_in_meters(veil, VEIL_M);
            let _ = overlay.set_sort_order(veil, VEIL_ORDER);
            let _ = overlay.set_alpha(veil, 0.0);
            let _ = overlay.set_transform_device_relative(veil, 0, &ahead(VEIL_AT));
            let _ = overlay.set_width_in_meters(card, CARD_M);
            let _ = overlay.set_sort_order(card, CARD_ORDER);
            let _ = overlay.set_flag(card, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = overlay.set_transform_device_relative(card, 0, &ahead(CARD_AT));
            Ok(Made { veil, card, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), painted: None, veil_shown: false, card_shown: false })
        }

        /// Whether the quit veil is completely idle (no active quit, result card, or fade).
        pub(in crate::overlay) fn is_idle(&self) -> bool {
            self.made.is_none() && !self.driver.showing() && self.driver.veil.idle(Instant::now())
        }

        /// One turn of the overlay's loop. `menu`: each hand's menu button held now.
        pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, status: &Status, menu: [bool; 2], backend: &crate::backend::Ctl, time: f64) {
            let now = Instant::now();
            let (ops, cancel) = self.driver.turn(status, menu, now);
            if cancel {
                backend.cancel_quit();
            }
            if !status.state.under_way() && self.driver.veil.idle(now) {
                self.refused = false;
                if let Some(made) = self.made.take() {
                    let _ = overlay.destroy(made.card);
                    let _ = overlay.destroy(made.veil);
                    presenter.forget(made.card);
                    presenter.forget(made.veil);
                }
                return;
            }
            if self.made.is_none() && (self.refused || !self.driver.showing()) {
                return;
            }
            if self.made.is_none() {
                match Self::make(overlay) {
                    Ok(made) => self.made = Some(made),
                    Err(code) => {
                        self.refused = true;
                        crate::overlay::vr_log::line(&format!("quit veil: SteamVR would not make its overlays ({code}): the tile says the steps")); // i18n: not shown (a log's line)
                        return;
                    }
                }
            }
            let Some(made) = self.made.as_mut() else { return };
            for op in ops {
                match op {
                    Op::Dark(alpha) => {
                        let _ = overlay.set_alpha(made.veil, alpha);
                        if (alpha > 0.0) != made.veil_shown {
                            made.veil_shown = alpha > 0.0;
                            let _ = if made.veil_shown { overlay.show(made.veil) } else { overlay.hide(made.veil) };
                        }
                    }
                    Op::Card(None) => {
                        made.card_shown = false;
                        let _ = overlay.hide(made.card);
                    }
                    Op::Card(Some(_)) => made.painted = None,
                }
            }
            let card = self.driver.veil_card();
            if let Some(card) = card {
                let spins = card.busy && made.painted.is_none_or(|t| t.elapsed() >= FRAME);
                if made.painted.is_none() || spins {
                    made.painted = Some(Instant::now());
                    let size = egui::vec2(PX[0] as f32, PX[1] as f32);
                    made.canvas.paint_ui(time, |ui| paint_card(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), &card));
                    let damage = made.canvas.damage();
                    made.presented.hand_over(damage, Instant::now(), |r| presenter.show_part(overlay, made.card, made.canvas.pixels(), PX[0], PX[1], r));
                }
                if !made.card_shown {
                    made.card_shown = true;
                    let _ = overlay.show(made.card);
                }
            }
        }

        /// The overlay ends: both taken down (SteamVR would on this process's end too).
        pub fn destroy(&mut self, overlay: &vr::Overlay) {
            self.driver.release();
            if let Some(made) = self.made.take() {
                let _ = overlay.destroy(made.card);
                let _ = overlay.destroy(made.veil);
            }
        }
    }
}

impl Driver {
    /// The card SteamVR shows now.
    pub fn veil_card(&self) -> Option<Card> {
        self.card.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: State) -> Status {
        Status { state, said: None, ended: None }
    }

    fn over(ended: Ended) -> Status {
        Status { state: State::Over, said: Some(ended.says().to_string()), ended: Some(ended) }
    }

    /// Turns of the overlay's loop every 50 ms from `t0` for `for_`, with `s` as the service's state; the ops SteamVR got.
    fn run(d: &mut Driver, s: &Status, t0: &mut Instant, for_: Duration, menu: [bool; 2]) -> (Vec<Op>, bool) {
        let mut ops = Vec::new();
        let mut cancel = false;
        let end = *t0 + for_;
        while *t0 < end {
            *t0 += Duration::from_millis(50);
            let (o, c) = d.turn(s, menu, *t0);
            ops.extend(o);
            cancel |= c;
        }
        (ops, cancel)
    }

    fn darks(ops: &[Op]) -> Vec<f32> {
        ops.iter().filter_map(|o| if let Op::Dark(a) = o { Some(*a) } else { None }).collect()
    }

    fn titles(ops: &[Op]) -> Vec<Option<String>> {
        ops.iter().filter_map(|o| if let Op::Card(c) = o { Some(c.as_ref().map(|c| format!("{} | {}", c.title, c.line.clone().unwrap_or_default()))) } else { None }).collect()
    }

    /// The whole way, everything closing: it darkens over 0.3 s (never a jump), says each step and how to cancel while that can be
    /// done, holds the dark a moment once all closed, then lifts it and the card goes.
    #[test]
    fn it_darkens_smoothly_says_each_step_and_lifts_at_the_end() {
        let mut d = Driver::default();
        let mut t = Instant::now();
        let (ops, _) = run(&mut d, &status(State::Starting), &mut t, Duration::from_millis(500), [false; 2]);
        let up = darks(&ops);
        assert!(up.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.4), "smooth, never a flash: {up:?}");
        assert!(up.len() >= 4 && (up.last().unwrap() - DARK).abs() < 1e-3, "{up:?}");
        let (ops2, _) = run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_secs(1), [false; 2]);
        let (ops3, _) = run(&mut d, &status(State::ClosingSteamVr), &mut t, Duration::from_secs(1), [false; 2]);
        let said: Vec<_> = [titles(&ops), titles(&ops2), titles(&ops3)].concat();
        assert_eq!(said, [Some("Quitting VR… | ".to_string()), Some("Quitting VR… | Closing VRChat…".into()), Some("Quitting VR… | Closing SteamVR…".into())]);
        assert_eq!(d.veil_card().and_then(|c| c.hint), None, "nothing to cancel once SteamVR is asked");
        let (ops, _) = run(&mut d, &over(Ended::Done), &mut t, Duration::from_millis(1500), [false; 2]);
        assert!(darks(&ops).is_empty(), "still dark a moment: SteamVR is going");
        let (ops, _) = run(&mut d, &over(Ended::Done), &mut t, CLOSED_HOLD, [false; 2]);
        assert_eq!(darks(&ops).last(), Some(&0.0));
        assert!(!d.showing(), "nothing of it left");
    }

    /// A program that does not close: the dark lifts at once (within the fade), and the card says it plainly, then goes.
    #[test]
    fn a_program_that_stays_lifts_the_dark_at_once_and_says_so() {
        for (ended, title) in [(Ended::VrchatStayed, "VRChat is still open: close it yourself"), (Ended::SteamVrStayed, "SteamVR is still open: close it yourself"), (Ended::NotStarted, "Quit everything could not start. Try again.")] {
            let mut d = Driver::default();
            let mut t = Instant::now();
            run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_secs(2), [false; 2]);
            let (ops, _) = run(&mut d, &over(ended), &mut t, Duration::from_millis(400), [false; 2]);
            assert_eq!(darks(&ops).last(), Some(&0.0), "{ended:?}: lifted within the fade");
            assert!(darks(&ops).windows(2).all(|w| w[1] <= w[0]), "smoothly");
            let card = d.veil_card().unwrap();
            assert!(card.title == title && card.warn && !card.busy, "{card:?}");
            run(&mut d, &over(ended), &mut t, RESULT_FOR, [false; 2]);
            assert!(!d.showing());
        }
    }

    /// The menu button cancels while that can be done (a press, not a hold); the dark lifts as soon as the service says it is over.
    /// Once SteamVR is asked, a press does nothing.
    #[test]
    fn the_menu_button_cancels_while_it_can() {
        let mut d = Driver::default();
        let mut t = Instant::now();
        let (_, cancel) = run(&mut d, &status(State::Starting), &mut t, Duration::from_millis(300), [false; 2]);
        assert!(!cancel);
        let (_, cancel) = run(&mut d, &status(State::Starting), &mut t, Duration::from_millis(200), [false, true]);
        assert!(cancel, "a press of either hand's menu button");
        let (_, again) = run(&mut d, &status(State::Starting), &mut t, Duration::from_millis(200), [false, true]);
        assert!(!again, "held is not pressed again");
        let (ops, _) = run(&mut d, &over(Ended::Cancelled), &mut t, Duration::from_millis(400), [false; 2]);
        assert_eq!(darks(&ops).last(), Some(&0.0));
        assert_eq!(d.veil_card().map(|c| c.title), Some("Quitting cancelled".into()));
        // While VRChat closes: cancels (SteamVR stays). Once SteamVR is asked: nothing.
        let mut d = Driver::default();
        run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_millis(100), [false; 2]);
        assert!(run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_millis(100), [true, false]).1);
        let mut d = Driver::default();
        run(&mut d, &status(State::ClosingSteamVr), &mut t, Duration::from_millis(100), [false; 2]);
        assert!(!run(&mut d, &status(State::ClosingSteamVr), &mut t, Duration::from_millis(100), [true, true]).1);
    }

    /// Never stuck: a service that keeps saying "closing" (hung, or its word lost), a service whose state comes back with no quit
    /// (started again), and the overlay's own end, all leave nothing dark.
    #[test]
    fn every_exit_path_releases_the_dark() {
        // The overlay's own limit.
        let mut d = Driver::default();
        let mut t = Instant::now();
        run(&mut d, &status(State::ClosingVrchat), &mut t, HARD, [false; 2]);
        assert!((d.dark - DARK).abs() < 1e-3, "dark until the limit");
        let (ops, _) = run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_millis(500), [false; 2]);
        assert_eq!(darks(&ops).last(), Some(&0.0), "lifted past the limit, whatever the service says");
        let (_, cancel) = run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_millis(100), [true, false]);
        assert!(!cancel, "nothing to cancel on a veil given up");
        assert_eq!(d.veil_card().map(|c| c.title), Some("Quitting is taking too long".into()));
        run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_secs(20), [false; 2]);
        assert!(!d.showing(), "not darkened again for the same quit");
        // A next quit darkens again.
        run(&mut d, &status(State::Idle), &mut t, Duration::from_millis(100), [false; 2]);
        run(&mut d, &status(State::Starting), &mut t, Duration::from_millis(400), [false; 2]);
        assert!(d.showing());
        // The service started again: its state says no quit at all.
        let (ops, _) = run(&mut d, &status(State::Idle), &mut t, Duration::from_millis(400), [false; 2]);
        assert_eq!(darks(&ops).last(), Some(&0.0));
        assert!(!d.showing(), "no result to say: nothing left");
        // The overlay ends mid-quit (its teardown): SteamVR is told to take everything down.
        let mut d = Driver::default();
        run(&mut d, &status(State::ClosingVrchat), &mut t, Duration::from_secs(1), [false; 2]);
        assert_eq!(d.release(), [Op::Dark(0.0), Op::Card(None)]);
        assert!(!d.showing() && d.release().is_empty());
    }

    /// The card as it looks in the headset, over a world darkened 85 %, for a person to check:
    /// `ORBITERS_QUIT_SHOTS=<folder> cargo test -p orbiters-desktop --bin orbiters-desktop paints_the_card -- --ignored`.
    #[test]
    #[ignore]
    fn paints_the_card() {
        use egui::{pos2, vec2, Color32, Rect};
        let dir = std::env::var("ORBITERS_QUIT_SHOTS").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("orbiters-quit-shots"));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (1280u32, 720u32);
        let cases = [
            ("starting", busy(State::Starting)),
            ("closing-vrchat", busy(State::ClosingVrchat)),
            ("closing-steamvr", busy(State::ClosingSteamVr)),
            ("vrchat-stayed", result(&over(Ended::VrchatStayed)).unwrap()),
            ("cancelled", result(&over(Ended::CancelledSteamVrStays)).unwrap()),
            ("too-long", Card { title: tr(TOO_LONG).to_string(), line: Some(tr(VIEW_BACK).to_string()), hint: None, busy: false, warn: true }),
        ];
        for (name, card) in cases {
            let dark = if card.busy { DARK } else { 0.0 };
            let mut canvas = crate::overlay::Canvas::new(w, h);
            for k in 0..10 {
                canvas.paint_ui(k as f64 * 0.1, |ui| {
                    let p = ui.painter();
                    // A made-up world: sky, ground, a lit doorway.
                    p.rect_filled(Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, h as f32 * 0.55)), 0.0, Color32::from_rgb(92, 130, 190));
                    p.rect_filled(Rect::from_min_size(pos2(0.0, h as f32 * 0.55), vec2(w as f32, h as f32 * 0.45)), 0.0, Color32::from_rgb(70, 96, 60));
                    p.rect_filled(Rect::from_min_size(pos2(860.0, 220.0), vec2(160.0, 260.0)), 8.0, Color32::from_rgb(240, 200, 120));
                    p.rect_filled(Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, h as f32)), 0.0, Color32::from_black_alpha((dark * 255.0) as u8));
                    // The card in the middle, at its own pixels (in the headset it takes about a third of the view's width).
                    paint_card(ui, Rect::from_min_size(pos2(190.0, 190.0), vec2(900.0, 340.0)), &card);
                });
            }
            let path = dir.join(format!("quit-{name}.png"));
            crate::overlay::menu_pages::write_png(&path, w, h, canvas.pixels()).unwrap();
            println!("{}", path.display());
        }
    }
}
