//! What the computer's screen is held and set with: round buttons hanging free under it, there only while a laser is on the screen or on
//! them. In v1: smaller, the handle (a pull or a grip on it takes the screen), larger, and close. Each has the size of a laser's easy
//! mark wherever the screen is ([`scale_at`]).

use crate::overlay::floating::space::{self, Follow, Quad};
use crate::overlay::{presented::Presented, Canvas, Presenter, SharedCtx};
use egui::{pos2, vec2, Align2, Pos2, Rect};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::time::Instant;

pub const PX: [u32; 2] = [600, 104];
/// A button's disc, the space between two, and the wider one before Close.
const DISC: f32 = 88.0;
const GAP: f32 = 16.0;
const APART: f32 = 40.0;
const HANDLE_W: f32 = 200.0;
/// Metres of the play space for a pixel, a metre away: a disc is then about 2.5 degrees wide.
const METRES: f32 = 0.044 / DISC;
/// Over the screen (5), under Orbiters' menus (10 to 16).
const SORT_ORDER: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Smaller,
    Handle,
    Larger,
    Close,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Smaller, Part::Handle, Part::Larger, Part::Close];

    /// Its place in the bar's picture.
    pub fn rect(self) -> Rect {
        let whole = 3.0 * DISC + HANDLE_W + 2.0 * GAP + APART;
        let left = (PX[0] as f32 - whole) / 2.0;
        let (x, w) = match self {
            Part::Smaller => (0.0, DISC),
            Part::Handle => (DISC + GAP, HANDLE_W),
            Part::Larger => (DISC + 2.0 * GAP + HANDLE_W, DISC),
            Part::Close => (2.0 * DISC + 2.0 * GAP + HANDLE_W + APART, DISC),
        };
        Rect::from_min_size(pos2(left + x, (PX[1] as f32 - DISC) / 2.0), vec2(w, DISC))
    }

    /// What is at `uv` of the bar's picture. The space between two belongs to the nearer, so that a laser never falls between them.
    pub fn at([u, v]: [f32; 2]) -> Option<Part> {
        let p: Pos2 = pos2(u * PX[0] as f32, v * PX[1] as f32);
        Part::ALL.into_iter().filter(|part| part.rect().expand(GAP / 2.0).contains(p)).min_by(|a, b| a.rect().distance_to_pos(p).total_cmp(&b.rect().distance_to_pos(p)))
    }

    /// The same as parts of the whole (u0, v0, u1, v1).
    pub fn uv(self) -> [f32; 4] {
        let r = self.rect().expand(GAP / 2.0);
        [r.min.x / PX[0] as f32, r.min.y / PX[1] as f32, r.max.x / PX[0] as f32, r.max.y / PX[1] as f32]
    }
}

/// How large the bar is where the screen is `far` from the eyes: the same to them wherever it is, within reason.
pub fn scale_at(far: f32) -> f32 {
    far.clamp(0.5, 4.0)
}

/// The bar under a screen `quad`, `far` from the eyes.
pub fn under(quad: &Quad, far: f32) -> Quad {
    let k = METRES * scale_at(far);
    let (width, height) = (PX[0] as f32 * k, PX[1] as f32 * k);
    // A little before the screen, so that it is over it for the eyes too when it is looked at from above.
    let below = quad.height / 2.0 + height / 2.0 + 14.0 * k;
    Quad { transform: space::offset(&quad.transform, [0.0, -below, 0.01]), width, height }
}

pub struct Bar {
    handle: vr::OverlayHandle,
    canvas: Option<Canvas>,
    presented: Presented,
    fade: Follow,
    alpha: f32,
    visible: bool,
    told: Option<(Matrix34, f32)>,
    drawn: Option<Look>,
}

/// What its picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub hover: Option<Part>,
    /// The screen is held.
    pub held: bool,
    /// The screen cannot be captured now: said in the handle's place.
    pub failing: bool,
    pub language: orbiters_i18n::Language,
}

impl Bar {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.computer-screen.bar"), "Orbiters computer screen's buttons").map_err(|c| crate::overlay::slots::failed("the computer screen's buttons: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        let _ = overlay.set_alpha(handle, 0.0);
        Ok(Self { handle, canvas: None, presented: Default::default(), fade: Follow::at(0.0), alpha: 0.0, visible: false, told: None, drawn: None })
    }

    pub(in crate::overlay) fn destroy(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) {
        let _ = overlay.hide(self.handle);
        let _ = overlay.destroy(self.handle);
        if let Some(presenter) = presenter {
            presenter.forget(self.handle);
        }
    }

    /// Where it is this turn; `shown` fades it in or out (`live` false: at once). Returns it as a target once it can be read.
    pub fn place(&mut self, overlay: &vr::Overlay, at: Quad, shown: bool, dt: f32, live: bool) -> Option<Quad> {
        let to = if shown { 1.0 } else { 0.0 };
        if live {
            self.fade.step(to, dt, Spring::SNAPPY);
        } else {
            self.fade = Follow::at(to);
        }
        let alpha = if self.fade.value < 0.01 { 0.0 } else { self.fade.value.min(1.0) };
        if alpha > 0.0 && !self.told.is_some_and(|(t, w)| w == at.width && space::near(&t, &at.transform, 0.0005, 0.0001)) {
            let _ = overlay.set_width_in_meters(self.handle, at.width);
            if overlay.set_transform_absolute(self.handle, &at.transform).is_ok() {
                self.told = Some((at.transform, at.width));
            }
        }
        if (alpha - self.alpha).abs() >= 0.01 || (alpha == 0.0) != (self.alpha == 0.0) {
            let _ = overlay.set_alpha(self.handle, alpha);
            self.alpha = alpha;
        }
        if (alpha > 0.0) != self.visible {
            let _ = if alpha > 0.0 { overlay.show(self.handle) } else { overlay.hide(self.handle) };
            self.visible = alpha > 0.0;
        }
        (shown && alpha > 0.4 && self.presented.current()).then_some(at)
    }

    /// Its picture, painted when what it shows changed.
    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, look: Look) {
        if !self.visible {
            return;
        }
        if let Some(canvas) = self.canvas.as_ref().filter(|c| !c.pixels().is_empty()) {
            self.presented.hand_over(None, Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), PX[0], PX[1], r));
        }
        if self.drawn == Some(look) {
            return;
        }
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, PX[0], PX[1], 1.0));
        for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
            canvas.paint(0.0, |p| paint(p, &look));
        }
        let changed = if self.drawn.is_none() { Some([0, 0, PX[0], PX[1]]) } else { canvas.damage() };
        self.presented.hand_over(changed, Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), PX[0], PX[1], r));
        self.drawn = Some(look);
    }
}

/// Its buttons, as every free one of Orbiters': discs of the theme's darkest ink, lighter under a laser.
pub fn paint(p: &egui::Painter, look: &Look) {
    let ground = |on: bool| if on { theme::mix(theme::ink_950(), theme::fg(), 0.2) } else { theme::alpha(theme::ink_950(), 0.9) };
    for part in Part::ALL {
        let (r, on) = (part.rect(), look.hover == Some(part));
        let ink = if on { theme::fg() } else { theme::fg_2() };
        let glyph = match part {
            Part::Handle => {
                p.rect_filled(r, r.height() / 2.0, ground(on || look.held));
                if look.failing {
                    let words = orbiters_i18n::tr("No picture yet");
                    let room = r.width() - 36.0;
                    let size = crate::mismatch::fitting(p, words, &[26.0, 24.0, 22.0, 20.0, 18.0], room);
                    widgets::text_truncated(p, r.center(), Align2::CENTER_CENTER, &Txt::new(words, size).weight(weight::SEMIBOLD).color(theme::fg_2()), room);
                } else {
                    let grip = Rect::from_center_size(r.center(), vec2(104.0, 10.0));
                    p.rect_filled(grip, 5.0, if look.held { theme::accent() } else { ink });
                }
                continue;
            }
            Part::Smaller => icons::MINUS,
            Part::Larger => icons::PLUS,
            Part::Close => icons::X,
        };
        p.circle_filled(r.center(), DISC / 2.0, ground(on));
        widgets::icon(p, r.center(), glyph, 40.0, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_whole_and_met_where_it_is_painted() {
        let all = Rect::from_min_size(Pos2::ZERO, vec2(PX[0] as f32, PX[1] as f32));
        for (i, a) in Part::ALL.into_iter().enumerate() {
            assert!(all.contains_rect(a.rect()), "{a:?}");
            let c = a.rect().center();
            assert_eq!(Part::at([c.x / PX[0] as f32, c.y / PX[1] as f32]), Some(a));
            for b in Part::ALL.into_iter().skip(i + 1) {
                assert!(!a.rect().intersects(b.rect()), "{a:?} {b:?}");
            }
        }
        assert_eq!(Part::at([0.001, 0.5]), None);
        // Close stands apart: a laser that slips off Larger is on nothing before it is on it.
        let between = (Part::Larger.rect().max.x + Part::Close.rect().min.x) / 2.0;
        assert_eq!(Part::at([between / PX[0] as f32, 0.5]), None);
    }

    #[test]
    fn the_buttons_are_as_large_to_the_eyes_near_and_far() {
        let quad = |far: f32| Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.5, -far]), width: 1.0, height: 0.56 };
        for far in [0.6, 1.3, 3.0] {
            let bar = under(&quad(far), far);
            let degrees = (bar.width / PX[0] as f32 * DISC / far).to_degrees();
            assert!((degrees - 2.52).abs() < 0.1, "{far} m: {degrees}");
            assert!(space::position(&bar.transform)[1] + bar.height / 2.0 < 1.5 - 0.28, "clear of the screen");
        }
    }
}
