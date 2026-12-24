//! The menu mismatch strip (Settings › Beta feedback, [`crate::mismatch`]): a band of four buttons on the watch's wrist, just over the
//! watch as the eyes see it, facing them and its words right way up whatever way the wrist is turned ([`space::over_watch`]), "Menu should be off", "Wheel should be on", "Quick menu should be on", "Wrong menu showing". It is there whenever the switch is on, whatever
//! N4N0's menus or VRChat's do, since the moments it is for are the ones where those are wrong; it rides its controller as the watch does,
//! is pressed as the watch is (the other hand's laser on it, or its fingertip, and a pull of its trigger), and says "Noted" on the row
//! pressed for a moment. A press reports; "Menu should be off" and "Wrong menu showing" then also put it right ([`crate::mismatch::Kind::helps`]).
//! Over its rows (where Enzo drew it, img 08), pressed as a row, an X closes it for this VRChat session (batch 1216 [13], [`crate::mismatch::Closed`]), and the
//! arrow beside the X folds it into one small handle just over the watch, which unfolds it again (batch 1235, Enzo: "so I can have it without being too
//! annoying"); folded or not is remembered ([`orbiters_core::settings::MismatchSettings::folded`]), here and on the desktop alike. While VRChat's camera
//! is open it folds by itself ([`Folding`]): its rows lay over the camera's panel and our tools round it (batch 1235, seen in the VR sandbox).
//!
//! Why the wrist and not "a corner of the screen" as on the desktop: a headset has no corner that stays out of the way, a band fixed in
//! the view would be over the world all the time and in the way of VRChat's own menus, which open in front; the wrist is always one glance
//! away, is reached by the other hand in the same gesture as the watch, and needs nothing of N4N0's menus (they are what may be wrong).

use super::space::{self, Quad};
use crate::mismatch::Kind;
use crate::overlay::{Canvas, Presenter, SharedCtx};
use egui::{pos2, vec2, Align2, Rect};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::theme::{self, weight, Txt};
use std::time::{Duration, Instant};

/// Its size in the play space, and its picture's: rows 3 cm tall, as large as the watch, for a laser or a fingertip at arm's length (a row of
/// 95 pixels each, as many rows as kinds), under the band of its X ([`CLOSE`]).
pub const WIDTH_M: f32 = 0.18;
pub const PX: [u32; 2] = [560, 2 * PAD as u32 + CLOSE as u32 + ROW as u32 * Kind::ALL.len() as u32];
/// A row's height, and the band over the rows that holds the arrow and the X in its middle (in pixels: the X's round is 2 cm across, taken in a square of the
/// band's height and a little more, as a row is).
const ROW: f32 = 95.0;
pub const CLOSE: f32 = 64.0;
const CLOSE_W: f32 = 120.0;
/// The folded strip's handle: wide enough for its two marks.
const HANDLE_W: f32 = 132.0;
/// How far it stands from the watch's disc, and before the wrist towards the eyes, in metres.
pub const GAP_M: f32 = 0.015;
pub const LIFT_M: f32 = 0.03;
/// Moved less than this (metres, and 1 − cosine of a turn) since SteamVR was last told, it is not told again.
const STILL_M: f32 = 0.002;
const STILL_TURN: f32 = 0.0004;
/// Over the panel and its bar, under the lasers, as the watch.
const SORT_ORDER: u32 = 12;
/// How long a row says "Noted" after its press.
pub const NOTED: Duration = Duration::from_millis(1600);
/// A fingertip this near it is on it.
pub const TOUCH_M: f32 = 0.03;

pub fn height_m() -> f32 {
    WIDTH_M * PX[1] as f32 / PX[0] as f32
}

/// Where it lies on the controller of the `right` hand or the left whose pose is `grip`, the eyes at `head`: just over the watch as they
/// see it, facing them, its top their up (in the controller's space).
pub fn on_wrist(right: bool, grip: &Matrix34, head: Option<&Matrix34>) -> Matrix34 {
    let (eyes, up) = head.map_or_else(|| space::eyes_before_watch(right), |h| space::eyes_in(grip, h));
    space::over_watch(right, eyes, up, height_m(), GAP_M, LIFT_M)
}

/// What lies at a point of it (u from its left, v from its top, 0 to 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Row(Kind),
    Close,
    /// The arrow that folds it, or the handle that unfolds it.
    Fold,
}

/// The row at `v` (0 at its top, 1 at its bottom), as [`paint`] lays them.
pub fn row_at(v: f32) -> Option<Kind> {
    let y = v * PX[1] as f32 - PAD - CLOSE;
    if y < 0.0 || y >= ROW * Kind::ALL.len() as f32 {
        return None;
    }
    Kind::ALL.get((y / ROW).floor() as usize).copied()
}

/// The middle of row `i`'s height, as `v` (for tests and the sandbox's presses).
#[cfg(test)]
pub fn row_middle(i: usize) -> f32 {
    (PAD + CLOSE + (i as f32 + 0.5) * ROW) / PX[1] as f32
}

/// Where its X is pressed, in its pixels: right of the band's middle (wider than the X's round, for a laser held at arm's length).
pub fn close_rect() -> Rect {
    Rect::from_min_size(pos2(PX[0] as f32 / 2.0, 0.0), vec2(CLOSE_W, PAD + CLOSE))
}

/// Where the arrow that folds it is pressed: as large, left of the band's middle.
pub fn fold_rect() -> Rect {
    close_rect().translate(vec2(-CLOSE_W, 0.0))
}

/// The handle it is while folded: at its foot, next to the watch.
pub fn handle_rect() -> Rect {
    Rect::from_center_size(pos2(PX[0] as f32 / 2.0, PX[1] as f32 - PAD - CLOSE / 2.0), vec2(HANDLE_W, CLOSE))
}

/// The handle alone as a target, folded, the whole strip at `whole`: the empty picture above it stops no laser on its way to what lies behind.
pub fn handle_quad(whole: &Quad) -> Quad {
    let (r, unit) = (handle_reach(), WIDTH_M / PX[0] as f32);
    let (c, middle) = (r.center(), pos2(PX[0] as f32 / 2.0, PX[1] as f32 / 2.0));
    let to = [(c.x - middle.x) * unit, (middle.y - c.y) * unit, 0.0];
    Quad { transform: space::offset(&whole.transform, to), width: r.width() * unit, height: r.height() * unit }
}

/// A point of [`handle_quad`] (0 to 1 from its top left) as one of the whole strip's.
pub fn from_handle(uv: [f32; 2]) -> [f32; 2] {
    let r = handle_reach();
    [(r.left() + uv[0] * r.width()) / PX[0] as f32, (r.top() + uv[1] * r.height()) / PX[1] as f32]
}

/// Where the handle is pressed: a little wider than it is painted, as a row's place is.
fn handle_reach() -> Rect {
    handle_rect().expand2(vec2(20.0, PAD))
}

/// Whether the strip is folded now. As chosen, except while VRChat's camera is open: it is folded then, and its handle unfolds it for as long as the camera
/// stays, without a word to the settings; the camera gone, it is as it was chosen again.
#[derive(Debug, Default)]
pub struct Folding {
    camera: Option<Instant>,
    /// Unfolded by the person since this camera opened.
    unfolded: bool,
}

/// The camera said closed for less than this is the same camera: opened again at once, what the person unfolded stays so.
const SAME_CAMERA: Duration = Duration::from_millis(1500);

impl Folding {
    /// This turn's answer: `chosen` as the settings have it, `camera` VRChat's camera is open.
    pub fn step(&mut self, chosen: bool, camera: bool, now: Instant) -> bool {
        if camera {
            self.camera = Some(now);
        } else if self.camera.is_some_and(|t| now.saturating_duration_since(t) >= SAME_CAMERA) {
            *self = Self::default();
        }
        if self.camera.is_some() { !self.unfolded } else { chosen }
    }

    /// The arrow or the handle was pressed while it was `folded`: what to keep in the settings, nothing while the camera is open.
    pub fn press(&mut self, folded: bool) -> Option<bool> {
        if self.camera.is_some() {
            self.unfolded = folded;
            return None;
        }
        Some(!folded)
    }
}

/// Its X's middle, as (u, v).
#[cfg(test)]
pub fn close_middle() -> [f32; 2] {
    let c = close_dot();
    [c.x / PX[0] as f32, c.y / PX[1] as f32]
}

/// The round in the middle of a place of the band's.
fn dot_of(place: Rect) -> egui::Pos2 {
    pos2(place.center().x, PAD + CLOSE / 2.0 - 4.0)
}

fn close_dot() -> egui::Pos2 {
    dot_of(close_rect())
}

/// What lies at `uv`: a row, its X, its arrow, or nothing; `folded`, its handle or nothing.
pub fn hit_at(uv: [f32; 2], folded: bool) -> Option<Hit> {
    let at = pos2(uv[0] * PX[0] as f32, uv[1] * PX[1] as f32);
    if folded {
        return handle_reach().contains(at).then_some(Hit::Fold);
    }
    if close_rect().contains(at) {
        return Some(Hit::Close);
    }
    if fold_rect().contains(at) {
        return Some(Hit::Fold);
    }
    (PAD..PX[0] as f32 - PAD).contains(&at.x).then(|| row_at(uv[1]).map(Hit::Row)).flatten()
}

const PAD: f32 = 10.0;

pub struct Strip {
    handle: vr::OverlayHandle,
    canvas: Option<Canvas>,
    presented: crate::overlay::presented::Presented,
    /// The controller it is on, and where on it SteamVR was last told.
    on: Option<(u32, Matrix34)>,
    visible: bool,
    /// What its picture shows: what is under a laser, the row that says Noted, folded or not, the language.
    drawn: Option<(Option<Hit>, Option<Kind>, bool, orbiters_i18n::Language)>,
    noted: Option<(Kind, Instant)>,
}

impl Strip {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.mismatch"), "Orbiters menu mismatch").map_err(|c| crate::overlay::slots::failed("mismatch strip: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_width_in_meters(handle, WIDTH_M);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        Ok(Self { handle, canvas: None, presented: Default::default(), on: None, visible: false, drawn: None, noted: None })
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        let _ = overlay.destroy(self.handle);
    }

    pub(in crate::overlay) fn evict(&mut self, presenter: &mut Presenter) {
        if self.canvas.take().is_some() || self.drawn.is_some() {
            presenter.forget(self.handle);
            self.drawn = None;
            self.presented = Default::default();
        }
    }

    /// Where it is this turn: on controller `device` of the `right` hand or the left, whose pose is `grip`, turned to the eyes at `head`;
    /// `None` hides it. It rides the controller (SteamVR moves it with the hand at the headset's rate) and turns to the eyes each turn.
    /// Returns it as a target.
    pub fn place(&mut self, overlay: &vr::Overlay, at: Option<(u32, bool, Matrix34)>, head: Option<&Matrix34>) -> Option<Quad> {
        let Some((device, right, grip)) = at else {
            self.on = None;
            if self.visible {
                let _ = overlay.hide(self.handle);
                self.visible = false;
            }
            return None;
        };
        let relative = on_wrist(right, &grip, head);
        if !self.on.is_some_and(|(d, told)| d == device && space::near(&told, &relative, STILL_M, STILL_TURN)) {
            let _ = overlay.set_transform_device_relative(self.handle, device, &relative);
            self.on = Some((device, relative));
        }
        if !self.visible {
            let _ = overlay.set_alpha(self.handle, 0.94);
            let _ = overlay.show(self.handle);
            self.visible = true;
        }
        Some(Quad { transform: space::compose(&grip, &relative), width: WIDTH_M, height: height_m() })
    }

    /// A row was pressed: it says Noted for a moment.
    pub fn pressed(&mut self, kind: Kind, now: Instant) {
        self.noted = Some((kind, now));
    }

    /// Its picture for what is under a laser (`hover`), painted when what it shows changed.
    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, hover: Option<Hit>, folded: bool, now: Instant) {
        if !self.visible {
            if self.canvas.is_some() {
                self.evict(presenter);
            }
            return;
        }
        if let Some(canvas) = self.canvas.as_ref() {
            if !canvas.pixels().is_empty() {
                self.presented.hand_over(None, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), PX[0], PX[1], r));
            }
        }
        let noted = self.noted.filter(|(_, at)| now.duration_since(*at) < NOTED).map(|(k, _)| k);
        let look = (hover, noted, folded, orbiters_i18n::language());
        if self.drawn == Some(look) {
            return;
        }
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, PX[0], PX[1], 1.0));
        for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
            canvas.paint(0.0, |p| paint(p, hover, noted, folded));
        }
        let changed = if self.drawn.is_none() { Some([0, 0, PX[0], PX[1]]) } else { canvas.damage() };
        self.presented.hand_over(changed, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), PX[0], PX[1], r));
        self.drawn = Some(look);
    }

    /// The strip's picture that shows is of its current rows (they may be pressed).
    pub fn current(&self) -> bool {
        self.presented.current()
    }
}

/// The strip's face: its arrow and its X over the rows, then a row a kind, the hovered one lighter, the one just pressed saying Noted with a tick. No
/// frame round them: each is its own round shape over the world. `folded`: its handle alone.
pub fn paint(p: &egui::Painter, hover: Option<Hit>, noted: Option<Kind>, folded: bool) {
    if folded {
        handle_mark(p, handle_rect(), hover == Some(Hit::Fold), 1.0);
        return;
    }
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(PX[0] as f32, PX[1] as f32));
    close_mark(p, close_dot(), CLOSE / 2.0 - 6.0, hover == Some(Hit::Close), 1.0);
    fold_mark(p, dot_of(fold_rect()), CLOSE / 2.0 - 6.0, hover == Some(Hit::Fold), 1.0);
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(PAD, PAD + CLOSE + i as f32 * ROW), vec2(all.width() - 2.0 * PAD, ROW)).shrink2(vec2(0.0, 5.0));
        let is_noted = noted == Some(kind);
        let fill = if is_noted {
            theme::mix(theme::ink_950(), theme::accent(), 0.35)
        } else if hover == Some(Hit::Row(kind)) {
            theme::mix(theme::ink_950(), theme::fg(), 0.18)
        } else {
            theme::alpha(theme::ink_950(), 0.92)
        };
        p.rect_filled(r, r.height() / 2.0, fill);
        p.rect_stroke(r, r.height() / 2.0, egui::Stroke::new(3.0, if is_noted { theme::accent() } else { theme::white(0.16) }), egui::StrokeKind::Inside);
        let (words, colour) = if is_noted { (orbiters_i18n::tr(crate::mismatch::NOTED_WORDS), theme::accent()) } else { (orbiters_i18n::tr(kind.words()), theme::fg()) };
        // A mark of what it says: a struck circle for "off", a filled one for "on".
        let dot = pos2(r.left() + r.height() / 2.0 + 4.0, r.center().y);
        if is_noted {
            p.line_segment([dot + vec2(-11.0, 0.0), dot + vec2(-3.0, 9.0)], egui::Stroke::new(5.0, colour));
            p.line_segment([dot + vec2(-3.0, 9.0), dot + vec2(13.0, -10.0)], egui::Stroke::new(5.0, colour));
        } else if kind == Kind::MenuShouldBeOff {
            p.circle_stroke(dot, 13.0, egui::Stroke::new(4.0, theme::fg_3()));
            p.line_segment([dot + vec2(-9.0, 9.0), dot + vec2(9.0, -9.0)], egui::Stroke::new(4.0, theme::fg_3()));
        } else if kind == Kind::WrongMenu {
            swap_mark(p, dot, 13.0, egui::Stroke::new(4.0, theme::accent()));
        } else {
            p.circle_filled(dot, 13.0, theme::accent());
        }
        // Every language's words whole: the size comes down until they fit (pt-BR and French are the longest).
        let room = r.right() - dot.x - 44.0;
        let size = crate::mismatch::fitting(p, words, &[30.0, 28.0, 26.0, 24.0, 22.0], room);
        let text = Txt::new(words, size).weight(weight::SEMIBOLD).color(colour);
        orbiters_ui::widgets::text_truncated(p, pos2(dot.x + 26.0, r.center().y), Align2::LEFT_CENTER, &text, room + 4.0);
    }
}

/// The buttons' X (on the desktop's corner too): a dark round as the rows, its stroke as theirs (`unit` of it: 1 in VR's pixels), an X in it,
/// lighter under a laser or the mouse.
pub(crate) fn close_mark(p: &egui::Painter, at: egui::Pos2, r: f32, hover: bool, unit: f32) {
    let stroke = round(p, at, r, hover, unit);
    let k = r * 0.36;
    p.line_segment([at + vec2(-k, -k), at + vec2(k, k)], stroke);
    p.line_segment([at + vec2(-k, k), at + vec2(k, -k)], stroke);
}

/// A dark round as the rows, lighter under a laser or the mouse; what is drawn in it is in the stroke given back.
fn round(p: &egui::Painter, at: egui::Pos2, r: f32, hover: bool, unit: f32) -> egui::Stroke {
    let fill = if hover { theme::mix(theme::ink_950(), theme::fg(), 0.18) } else { theme::alpha(theme::ink_950(), 0.92) };
    p.circle_filled(at, r, fill);
    p.circle_stroke(at, r - 1.5 * unit, egui::Stroke::new(3.0 * unit, theme::white(0.16)));
    egui::Stroke::new(4.0 * unit, if hover { theme::fg() } else { theme::fg_2() })
}

/// An arrow `k` to each side of `at`: down, what it does folds the buttons; up, it unfolds them.
fn arrow(p: &egui::Painter, at: egui::Pos2, k: f32, up: bool, stroke: egui::Stroke) {
    let h = if up { -k * 0.5 } else { k * 0.5 };
    p.add(egui::Shape::line(vec![at + vec2(-k, -h), at + vec2(0.0, h), at + vec2(k, -h)], stroke));
}

/// The arrow that folds the buttons, in the X's round beside it.
pub(crate) fn fold_mark(p: &egui::Painter, at: egui::Pos2, r: f32, hover: bool, unit: f32) {
    let stroke = round(p, at, r, hover, unit);
    arrow(p, at, r * 0.4, false, stroke);
}

/// The buttons folded: one small handle, "off"'s struck circle to know them by and the arrow that unfolds them.
pub(crate) fn handle_mark(p: &egui::Painter, r: Rect, hover: bool, unit: f32) {
    let fill = if hover { theme::mix(theme::ink_950(), theme::fg(), 0.18) } else { theme::alpha(theme::ink_950(), 0.92) };
    p.rect_filled(r, r.height() / 2.0, fill);
    p.rect_stroke(r, r.height() / 2.0, egui::Stroke::new(3.0 * unit, theme::white(0.16)), egui::StrokeKind::Inside);
    let stroke = egui::Stroke::new(4.0 * unit, if hover { theme::fg() } else { theme::fg_2() });
    let (dot, k) = (pos2(r.left() + r.width() * 0.31, r.center().y), r.height() * 0.2);
    p.circle_stroke(dot, k, stroke);
    p.line_segment([dot + vec2(-k, k) * 0.7, dot + vec2(k, -k) * 0.7], stroke);
    arrow(p, pos2(r.right() - r.width() * 0.31, r.center().y), r.height() * 0.2, true, stroke);
}

/// "Wrong menu showing"'s mark, in a round `r` across about `at`: two arrows going each the other way, one menu for the other.
pub(crate) fn swap_mark(p: &egui::Painter, at: egui::Pos2, r: f32, stroke: egui::Stroke) {
    let (w, h, head) = (r * 0.85, r * 0.42, r * 0.38);
    let top = [at + vec2(-w, -h), at + vec2(w, -h)];
    let bottom = [at + vec2(w, h), at + vec2(-w, h)];
    p.line_segment(top, stroke);
    p.line_segment([top[1], top[1] + vec2(-head, -head)], stroke);
    p.line_segment(bottom, stroke);
    p.line_segment([bottom[1], bottom[1] + vec2(head, head)], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_rows_are_found_where_they_are_painted() {
        let rows: Vec<Option<Kind>> = [0.01, 0.2, 0.4, 0.6, 0.85, 0.99].into_iter().map(row_at).collect();
        assert_eq!(rows, [None, Some(Kind::MenuShouldBeOff), Some(Kind::WheelShouldBeOn), Some(Kind::QuickMenuShouldBeOn), Some(Kind::WrongMenu), None]);
        let mut canvas = Canvas::new(PX[0], PX[1]);
        for _ in 0..2 {
            canvas.paint(0.0, |p| paint(p, None, None, false));
        }
        let px = canvas.pixels().to_vec();
        let alpha = |x: u32, y: u32| px[((y * PX[0] + x) * 4 + 3) as usize];
        for (i, _) in Kind::ALL.iter().enumerate() {
            let v = row_middle(i);
            assert_eq!(row_at(v), Some(Kind::ALL[i]));
            assert_eq!(hit_at([0.5, v], false), Some(Hit::Row(Kind::ALL[i])));
            assert_eq!(hit_at([0.5, v], true).is_some(), i + 1 == Kind::ALL.len(), "folded, the rows are gone; its handle is where the last one was");
            assert!(alpha(PX[0] / 2, (v * PX[1] as f32) as u32) > 200, "row {i} painted at its middle");
        }
        assert_eq!(alpha(2, 2), 0, "clear in its corner");
        // Batch 1216 [13]: the X over the rows, painted where it is pressed, apart from the first row; the rest of its band is clear (no frame).
        let [u, v] = close_middle();
        assert_eq!(hit_at([u, v], false), Some(Hit::Close));
        assert!(alpha((u * PX[0] as f32) as u32, (v * PX[1] as f32) as u32) > 200, "the X painted at its middle");
        assert_eq!(alpha(PX[0] / 8, (PAD + CLOSE / 2.0) as u32), 0, "nothing but the arrow and the X over the rows");
        assert_eq!(hit_at([0.125, (PAD + CLOSE / 2.0) / PX[1] as f32], false), None, "the band beside them is nothing");
        assert!(close_rect().max.y <= PAD + CLOSE && row_at(close_rect().max.y / PX[1] as f32 - 0.001).is_none(), "the X's place is not the first row's");
        // As large as a row is tall at least, for a laser: the round 2 cm across, its place wider.
        let mm = |px: f32| px * WIDTH_M / PX[0] as f32 * 1000.0;
        assert!(mm(CLOSE - 12.0) >= 16.0 && mm(close_rect().width()) >= 35.0, "{} mm, {} mm", mm(CLOSE - 12.0), mm(close_rect().width()));
    }

    /// Batch 1235 (Enzo: "Add a fold / unfold button on this element"): the arrow beside the X folds it, painted where it is pressed; folded, one small
    /// handle next to the watch is all that is painted and all that is pressed, and it unfolds it.
    #[test]
    fn it_folds_into_one_handle_that_unfolds_it() {
        let uv = |at: egui::Pos2| [at.x / PX[0] as f32, at.y / PX[1] as f32];
        let fold = dot_of(fold_rect());
        assert_eq!(hit_at(uv(fold), false), Some(Hit::Fold));
        assert!(!fold_rect().intersects(close_rect().shrink(0.5)), "each its own place");
        let handle = handle_rect();
        assert_eq!(hit_at(uv(handle.center()), true), Some(Hit::Fold));
        for gone in [close_dot(), fold, pos2(PX[0] as f32 / 2.0, PAD + CLOSE + ROW / 2.0)] {
            assert_eq!(hit_at(uv(gone), true), None, "{gone:?}");
        }
        let painted = |folded: bool| {
            let mut canvas = Canvas::new(PX[0], PX[1]);
            for _ in 0..2 {
                canvas.paint(0.0, |p| paint(p, None, None, folded));
            }
            canvas.pixels().to_vec()
        };
        let alpha = |px: &[u8], at: egui::Pos2| px[((at.y as u32 * PX[0] + at.x as u32) * 4 + 3) as usize];
        assert!(alpha(&painted(false), fold) > 200);
        let folded = painted(true);
        assert!(alpha(&folded, handle.center()) > 200);
        let all = folded.chunks_exact(4).filter(|p| p[3] > 0).count() as f32;
        assert!(all <= handle.width() * handle.height(), "nothing but the handle: {all}");
        assert!(all < 0.05 * (PX[0] * PX[1]) as f32, "small: {all}");
        let mm = |px: f32| px * WIDTH_M / PX[0] as f32 * 1000.0;
        assert!(mm(handle.height()) >= 20.0 && mm(handle.width()) >= 40.0, "large enough for a laser or a fingertip");
    }

    /// Batch 1235: the unfolded rows lay over VRChat's camera panel and our tools round it. The camera open, the strip is its handle; the person can
    /// still unfold it there, and neither that nor the camera changes what was chosen for afterwards.
    #[test]
    fn it_folds_by_itself_while_the_camera_is_open() {
        let (t, ms) = (Instant::now(), Duration::from_millis);
        for chosen in [false, true] {
            let mut f = Folding::default();
            assert_eq!(f.step(chosen, false, t), chosen);
            assert!(f.step(chosen, true, t + ms(10)), "the camera opened");
            assert_eq!(f.press(true), None, "nothing kept");
            assert!(!f.step(chosen, true, t + ms(20)), "unfolded by hand there");
            assert!(!f.step(chosen, false, t + ms(30)), "said closed for a moment: the same camera");
            assert!(!f.step(chosen, true, t + ms(40)));
            assert_eq!(f.press(false), None);
            assert!(f.step(chosen, true, t + ms(50)), "and folded by hand");
            assert_eq!(f.press(true), None);
            assert_eq!(f.step(chosen, false, t + ms(40 + 1600)), chosen, "the camera gone: as chosen");
            assert!(f.step(chosen, true, t + ms(3000)), "another camera folds it again");
        }
        let mut f = Folding::default();
        assert_eq!((f.press(false), f.press(true)), (Some(true), Some(false)), "without the camera a press is a choice");
    }

    /// Folded, a laser meets the handle and nothing of the empty picture over it, where the camera's own buttons may be.
    #[test]
    fn folded_only_its_handle_stops_a_laser() {
        let at = Matrix34 { m: [[1.0, 0.0, 0.0, 0.2], [0.0, 1.0, 0.0, 1.1], [0.0, 0.0, 1.0, -0.4]] };
        let whole = Quad { transform: at, width: WIDTH_M, height: height_m() };
        let small = handle_quad(&whole);
        let hit = |quad: &Quad, uv: [f32; 2]| {
            let on = space::apply(&whole.transform, [(uv[0] - 0.5) * whole.width, (0.5 - uv[1]) * whole.height, 0.0]);
            quad.hit(add(on, [0.0, 0.0, 0.5]), [0.0, 0.0, -1.0], 0.0)
        };
        let middle = handle_rect().center();
        let uv = [middle.x / PX[0] as f32, middle.y / PX[1] as f32];
        let back = from_handle(hit(&small, uv).expect("on its handle").uv);
        assert!((back[0] - uv[0]).abs() < 1e-3 && (back[1] - uv[1]).abs() < 1e-3, "{back:?} for {uv:?}");
        assert_eq!(hit_at(back, true), Some(Hit::Fold));
        for i in 0..Kind::ALL.len() - 1 {
            assert!(hit(&whole, [0.5, row_middle(i)]).is_some() && hit(&small, [0.5, row_middle(i)]).is_none(), "row {i}");
        }
    }

    use space::{add, axis, cross, dot, from_axes, position, scale, sub, unit, V3};

    /// A controller of the `right` hand or the left at `at`, pointing `forward` (its −Z), its palm towards `palm` (a left hand's palm is
    /// the controller's +X, a right hand's its −X; the thumb is its +Y).
    fn controller(at: V3, forward: V3, palm: V3, right: bool) -> Matrix34 {
        let z = unit(scale(forward, -1.0)).unwrap();
        let px = if right { scale(palm, -1.0) } else { palm };
        let x = unit(sub(px, scale(z, dot(px, z)))).unwrap();
        from_axes(x, cross(z, x), z, at)
    }

    /// Eyes at `eye` looking at `target`, the head level (its −Z towards the target).
    fn looking(eye: V3, target: V3) -> Matrix34 {
        let z = unit(sub(eye, target)).unwrap();
        let x = unit(cross([0.0, 1.0, 0.0], z)).unwrap();
        from_axes(x, cross(z, x), z, eye)
    }

    const EYE: V3 = [0.0, 1.6, 0.0];

    /// Enzo's pose in his pictures B and C (2026-11-16, Quest Pro): the left hand ahead, a little to the right, palm down, the forearm
    /// rising from the chest towards the hand at the upper right, the eyes on the watch.
    fn his_pose_c() -> (Matrix34, Matrix34) {
        let grip = controller([0.10, 1.12, -0.40], [0.55, 0.1, -0.83], [0.0, -1.0, 0.0], false);
        let head = looking(EYE, position(&space::compose(&grip, &space::on_wrist(false))));
        (grip, head)
    }

    /// Picture B: the forearm more across the body, the hand to the right.
    fn his_pose_b() -> (Matrix34, Matrix34) {
        let grip = controller([0.12, 1.15, -0.36], [0.9, 0.05, -0.42], [0.05, -1.0, 0.1], false);
        let head = looking(EYE, position(&space::compose(&grip, &space::on_wrist(false))));
        (grip, head)
    }

    /// The previous stream's sandbox pose: the arm ahead, thumb up, seen from behind.
    fn sandbox_pose() -> (Matrix34, Matrix34) {
        let grip = controller([-0.12, 1.2, -0.45], [0.05, 0.15, -1.0], [1.0, 0.0, 0.0], false);
        let head = looking(EYE, [0.0, 1.3, -0.6]);
        (grip, head)
    }

    /// Where the band was until 0.3.6-dev.10: in the watch's plane, its top the thumb's side, 10.5 cm along the forearm, 14 cm wide.
    fn before(right: bool) -> (Matrix34, f32) {
        let watch = space::on_wrist(right);
        (space::offset(&watch, [if right { -0.105 } else { 0.105 }, 0.0, 0.0]), 0.14)
    }

    /// How a quad reads from the eyes: its picture's right and top along the eyes' right and up (1 is right way up, −1 upside down).
    fn reading(quad: &Matrix34, head: &Matrix34) -> (f32, f32) {
        (dot(axis(quad, 0), axis(head, 0)), dot(axis(quad, 1), axis(head, 1)))
    }

    /// The cause, in his pose: the band (and the watch) took their top from the controller's +Y, the thumb's side. Palm down the thumb
    /// points at the chest, so both read upside down from his eyes, as in his pictures; the sandbox's arm was held thumb up, where the same
    /// rule reads right way up. Now both turn to the eyes.
    #[test]
    fn in_his_pose_it_was_upside_down_and_now_reads_right_way_up() {
        for (name, (grip, head)) in [("C", his_pose_c()), ("B", his_pose_b())] {
            let (old, _) = before(false);
            let (right, up) = reading(&space::compose(&grip, &old), &head);
            assert!(right < -0.5 && up < -0.3, "{name}: the old band read upside down ({right}, {up})");
            let (right, up) = reading(&space::compose(&grip, &space::on_wrist(false)), &head);
            assert!(right < -0.3 && up < -0.3, "{name}: the old watch too ({right}, {up})");
            let band = space::compose(&grip, &on_wrist(false, &grip, Some(&head)));
            let (right, up) = reading(&band, &head);
            assert!(right > 0.95 && up > 0.9, "{name}: the band right way up ({right}, {up})");
            let watch = space::compose(&grip, &space::watch_upright(false, space::eyes_in(&grip, &head).1));
            let (_, up) = reading(&watch, &head);
            assert!(up > 0.5, "{name}: the watch's top up ({up})");
            assert!((dot(axis(&watch, 2), axis(&space::compose(&grip, &space::on_wrist(false)), 2)) - 1.0).abs() < 1e-4, "the watch's face stays where it looks");
        }
        let (grip, head) = sandbox_pose();
        let (right, up) = reading(&space::compose(&grip, &before(false).0), &head);
        assert!(right > 0.3 && up > 0.3, "the sandbox's thumb-up arm read the old band right way up ({right}, {up})");
    }

    /// Whatever way either wrist is turned (palm down, in, up, towards the eyes; the arm ahead, across, raised), the band faces the eyes,
    /// reads right way up, is large enough for a laser and lies clear of the watch as the eyes see it.
    #[test]
    fn it_reads_right_way_up_and_stays_clear_of_the_watch_however_the_wrist_turns() {
        let mut cases = 0;
        for right in [false, true] {
            let side = if right { 1.0 } else { -1.0 };
            for forward in [[0.0, 0.0, -1.0], [-side * 0.8, 0.0, -0.6], [side * 0.3, 0.6, -0.7], [-side, 0.1, -0.1]] {
                for palm in [[0.0, -1.0, 0.0], [-side, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [side, 0.0, 0.0]] {
                    let at = [side * 0.15, 1.15, -0.38];
                    let Some(z) = unit(scale(forward, -1.0)) else { continue };
                    if unit(sub(palm, scale(z, dot(palm, z)))).is_none() {
                        continue;
                    }
                    let grip = controller(at, forward, palm, right);
                    let watch = space::compose(&grip, &space::on_wrist(right));
                    let head = looking(EYE, position(&watch));
                    let band = space::compose(&grip, &on_wrist(right, &grip, Some(&head)));
                    let what = format!("right {right} forward {forward:?} palm {palm:?}");
                    let to_eyes = unit(sub(EYE, position(&band))).unwrap();
                    assert!(dot(axis(&band, 2), to_eyes) > 0.999, "{what}: faces the eyes");
                    let (r, u) = reading(&band, &head);
                    assert!(r > 0.95 && u > 0.9, "{what}: right way up ({r}, {u})");
                    let quad = Quad { transform: band, width: WIDTH_M, height: height_m() };
                    for k in 0..24 {
                        let a = k as f32 / 24.0 * std::f32::consts::TAU;
                        let rim = space::apply(&watch, [a.cos() * super::super::watch::WIDTH_M / 2.0, a.sin() * super::super::watch::WIDTH_M / 2.0, 0.0]);
                        let d = unit(sub(rim, EYE)).unwrap();
                        assert!(quad.hit(EYE, d, 0.005).is_none(), "{what}: the watch's rim {k} is seen clear of the band");
                    }
                    // Each row at least 2.5 cm tall and the band within reach of the other hand: 12 cm from the watch at most.
                    assert!(ROW / PX[1] as f32 * height_m() > 0.025);
                    assert!(space::length(sub(position(&band), position(&watch))) < 0.12);
                    cases += 1;
                }
            }
        }
        assert!(cases >= 30, "{cases}");
        // No head pose from SteamVR: still over the watch, facing out of its face.
        let grip = controller([0.0, 1.1, -0.3], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0], false);
        let band = space::compose(&grip, &on_wrist(false, &grip, None));
        assert!(position(&band).iter().all(|v| v.is_finite()));
    }

    /// Renders his poses B and C and the sandbox's before and after (`ORBITERS_WRIST_RENDER=<folder>`; run with `--ignored`): the forearm
    /// and hand as grey capsules, the watch's and the band's real pictures where SteamVR would draw them (over the scene).
    #[test]
    #[ignore]
    fn render_his_poses_before_and_after() {
        let Some(dir) = std::env::var_os("ORBITERS_WRIST_RENDER").map(std::path::PathBuf::from) else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let picture = |w: u32, h: u32, paint_it: &dyn Fn(&egui::Painter)| {
            let mut canvas = Canvas::new(w, h);
            for _ in 0..2 {
                canvas.paint(0.0, |p| paint_it(p));
            }
            canvas.pixels().to_vec()
        };
        let watch_px = picture(super::super::watch::PX, super::super::watch::PX, &|p| super::super::watch::paint(p, false, false));
        let band_px = picture(PX[0], PX[1], &|p| paint(p, None, None, false));
        for (name, (grip, head)) in [("c", his_pose_c()), ("b", his_pose_b()), ("sandbox", sandbox_pose())] {
            for after in [false, true] {
                let (watch_rel, band_rel, band_w) = if after {
                    (space::watch_upright(false, space::eyes_in(&grip, &head).1), on_wrist(false, &grip, Some(&head)), WIDTH_M)
                } else {
                    let (b, w) = before(false);
                    (space::on_wrist(false), b, w)
                };
                let quads = [
                    (Quad { transform: space::compose(&grip, &watch_rel), width: super::super::watch::WIDTH_M, height: super::super::watch::WIDTH_M }, &watch_px, [super::super::watch::PX, super::super::watch::PX]),
                    (Quad { transform: space::compose(&grip, &band_rel), width: band_w, height: band_w * PX[1] as f32 / PX[0] as f32 }, &band_px, PX),
                ];
                let limb = |a: V3, b: V3| (space::apply(&grip, a), space::apply(&grip, b));
                let capsules = [(limb([0.0, -0.025, 0.12], [0.0, -0.05, 0.42]), 0.04), (limb([0.0, 0.0, 0.10], [0.0, 0.0, -0.06]), 0.045)];
                let rgba = render(&head, &quads, &capsules, [960, 540]);
                let file = dir.join(format!("{name}-{}.png", if after { "after" } else { "before" }));
                crate::overlay::menu_pages::write_png(&file, 960, 540, &rgba).unwrap();
            }
        }
    }

    /// A picture from `head` (100° across): the capsules lit grey, then the quads' pictures over them.
    fn render(head: &Matrix34, quads: &[(Quad, &Vec<u8>, [u32; 2])], capsules: &[((V3, V3), f32)], size: [u32; 2]) -> Vec<u8> {
        let (w, h) = (size[0] as usize, size[1] as usize);
        let tan = (50.0f32).to_radians().tan();
        let eye = position(head);
        let mut out = vec![0u8; w * h * 4];
        for py in 0..h {
            for px in 0..w {
                let u = (px as f32 + 0.5) / w as f32 * 2.0 - 1.0;
                let v = 1.0 - (py as f32 + 0.5) / h as f32 * 2.0;
                let d = unit(add(add(scale(axis(head, 2), -1.0), scale(axis(head, 0), u * tan)), scale(axis(head, 1), v * tan * h as f32 / w as f32))).unwrap();
                let mut c = [28.0f32, 20.0, 34.0];
                // The arm: the nearest capsule the ray meets (marched).
                let mut t = 0.05;
                while t < 2.0 {
                    let p = add(eye, scale(d, t));
                    let near = capsules
                        .iter()
                        .map(|((a, b), r)| {
                            let ab = sub(*b, *a);
                            let k = (dot(sub(p, *a), ab) / dot(ab, ab)).clamp(0.0, 1.0);
                            let q = add(*a, scale(ab, k));
                            (space::length(sub(p, q)) - r, q)
                        })
                        .fold((f32::MAX, [0.0; 3]), |m, x| if x.0 < m.0 { x } else { m });
                    if near.0 < 0.001 {
                        let n = unit(sub(p, near.1)).unwrap_or([0.0, 1.0, 0.0]);
                        let light = 0.35 + 0.65 * dot(n, unit([0.3, 1.0, 0.4]).unwrap()).max(0.0);
                        c = [70.0 * light + 20.0, 66.0 * light + 18.0, 72.0 * light + 22.0];
                        break;
                    }
                    t += near.0.max(0.0005);
                }
                // Overlays over the scene, the band over the watch as SteamVR sorts them alike, nearest last.
                for (quad, pixels, [qw, qh]) in quads {
                    if let Some(hit) = quad.hit(eye, d, 0.0) {
                        let x = ((hit.uv[0] * *qw as f32) as u32).min(qw - 1);
                        let y = ((hit.uv[1] * *qh as f32) as u32).min(qh - 1);
                        let i = ((y * qw + x) * 4) as usize;
                        let a = pixels[i + 3] as f32 / 255.0 * 0.94;
                        for k in 0..3 {
                            c[k] = pixels[i + k] as f32 * 0.94 + c[k] * (1.0 - a);
                        }
                    }
                }
                let o = (py * w + px) * 4;
                out[o..o + 4].copy_from_slice(&[c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8, 255]);
            }
        }
        out
    }
}
