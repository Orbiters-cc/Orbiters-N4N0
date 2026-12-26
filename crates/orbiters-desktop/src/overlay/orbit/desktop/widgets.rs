//! Lightweight desktop overlay widgets (`Corner`, `Pill`, `VideoBadge`) sharing one lazy `egui::Context`
//! (`WidgetCtx`) and releasing their `Canvas`/window buffers when hidden or idle, plus mismatch screenshot compositing.

use super::input::alt_held;
use super::window::{stack, PanelWindow};
use super::super::detect::{Seen, Watcher};
use super::super::zones::{self, Around, Zone};
use crate::state::Snapshot;
use egui::{pos2, vec2, Pos2, Vec2};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetWindowPos, HWND_TOPMOST, SM_CXSCREEN, SWP_NOACTIVATE, SWP_NOSIZE,
};

/// Shared lazy `egui::Context` (font atlas + style) reused across `Corner`, `Pill`, `VideoBadge`,
/// and all 7 `desk_notice::Card` overlays instead of allocating up to 10 separate font atlases.
#[derive(Default)]
pub(crate) struct WidgetCtx(Option<crate::overlay::SharedCtx>);

impl WidgetCtx {
    pub(crate) fn get_or_init(&mut self) -> crate::overlay::SharedCtx {
        self.0.get_or_insert_with(crate::overlay::SharedCtx::new).clone()
    }

    pub(crate) fn evict(&mut self) {
        self.0 = None;
    }

    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        self.0.is_some()
    }
}

// --------------------------------------------------------------------------------------------- the menu mismatch corner

#[derive(Default)]
pub(crate) struct Corner {
    pub(super) window: Option<PanelWindow>,
    /// Where it was last laid: for the window's size and what it keeps off ([`Corner::place`]), its place and zoom.
    laid: Option<(Vec2, Vec<egui::Rect>, bool, egui::Rect, f32)>,
    /// Folded into its handle ([`crate::mismatch::folded`]).
    pub(super) folded: bool,
    canvas: Option<crate::overlay::Canvas>,
    px: [u32; 2],
    zoom: f32,
    /// What its picture shows: the row that says Noted, folded or not, and the language.
    drawn: Option<(Option<crate::mismatch::Kind>, bool, orbiters_i18n::Language)>,
    noted: Option<(crate::mismatch::Kind, Instant)>,
    keys: [bool; 4],
}

impl Corner {
    pub(crate) const SIZE: Vec2 = vec2(300.0, Self::TOP + crate::mismatch::Kind::ALL.len() as f32 * (Self::ROW + Self::GAP) - Self::GAP);
    const ROW: f32 = 30.0;
    const GAP: f32 = 5.0;
    pub(in crate::overlay::orbit) const MARGIN: f32 = 14.0;
    const TOP: f32 = 30.0;
    const CLOSE_R: f32 = 12.0;
    /// Its size folded: the handle alone.
    pub(crate) const HANDLE: Vec2 = vec2(54.0, 26.0);

    pub(crate) fn close_middle() -> Pos2 {
        pos2(Self::SIZE.x / 2.0 + Self::CLOSE_R + 4.0, Self::CLOSE_R)
    }

    /// The middle of the arrow that folds it, left of the X.
    pub(crate) fn fold_middle() -> Pos2 {
        pos2(Self::SIZE.x / 2.0 - Self::CLOSE_R - 4.0, Self::CLOSE_R)
    }

    #[cfg(test)]
    pub(crate) fn row_middle(i: usize) -> Pos2 {
        pos2(Self::SIZE.x / 2.0, Self::TOP + i as f32 * (Self::ROW + Self::GAP) + Self::ROW / 2.0)
    }

    pub(crate) fn rect(client: Vec2) -> (egui::Rect, f32) {
        Self::place(client, &[])
    }

    pub(crate) fn place(client: Vec2, keep_off: &[egui::Rect]) -> (egui::Rect, f32) {
        Self::place_of(Self::SIZE, client, keep_off)
    }

    /// Where it lies at `size` (whole, or its handle).
    pub(crate) fn place_of(size: Vec2, client: Vec2, keep_off: &[egui::Rect]) -> (egui::Rect, f32) {
        let zoom = (client.y / 720.0).min(client.x / 1050.0).clamp(0.75, 2.0);
        let parts: Vec<egui::Rect> = if keep_off.is_empty() {
            [zones::layout_as(Around::QuickMenu, client, true), zones::layout(Around::QuickMenu, client), zones::layout(Around::Wheel, client)]
                .concat()
                .into_iter()
                .chain(zones::place(Zone::SheetHint, client))
                .map(|p| p.rect)
                .collect()
        } else {
            keep_off.to_vec()
        };
        let mut z = zoom;
        loop {
            if let Some(r) = Self::free_at(size, client, &parts, z) {
                return (r, z);
            }
            if z <= 0.75 {
                break;
            }
            z = (z - 0.05).max(0.75);
        }
        let (first, places) = Self::places(size, client, zoom);
        let covered = Self::covered(&parts, zoom);
        let r = places.fold((first, covered(&first)), |best, r| {
            let c = covered(&r);
            if c < best.1 { (r, c) } else { best }
        });
        (r.0, zoom)
    }

    fn covered(parts: &[egui::Rect], zoom: f32) -> impl Fn(&egui::Rect) -> f32 + '_ {
        move |r| parts.iter().map(|p| p.intersect(r.expand(4.0 * zoom))).filter(|i| i.is_positive()).map(|i| i.area()).sum::<f32>()
    }

    fn places(size: Vec2, client: Vec2, zoom: f32) -> (egui::Rect, impl Iterator<Item = egui::Rect>) {
        let size = size * zoom;
        let (left, right) = (Self::MARGIN * zoom, (client.x - Self::MARGIN * zoom - size.x).max(Self::MARGIN * zoom));
        let first = egui::Rect::from_min_size(pos2(left, client.y - Self::MARGIN * zoom - size.y), size);
        let step = 4.0 * zoom;
        let across = (right - left) / (16.0 * zoom);
        let xs: Vec<f32> = [left, right].into_iter().chain((1..across.ceil() as usize).map(|k| left + k as f32 * 16.0 * zoom)).collect();
        let places = xs.into_iter().flat_map(move |x| {
            (0..).map(move |i| first.translate(vec2(x - left, -(i as f32) * step))).take_while(move |r| r.top() >= client.y * 0.3)
        });
        (first, places)
    }

    fn free_at(size: Vec2, client: Vec2, parts: &[egui::Rect], zoom: f32) -> Option<egui::Rect> {
        let covered = Self::covered(parts, zoom);
        Self::places(size, client, zoom).1.find(|r| covered(r) == 0.0)
    }

    fn laid(&mut self, client: Vec2, keep_off: &[egui::Rect]) -> (egui::Rect, f32) {
        match &self.laid {
            Some((c, k, folded, rect, zoom)) if *c == client && *folded == self.folded && k.as_slice() == keep_off => (*rect, *zoom),
            _ => {
                let (rect, zoom) = Self::place_of(if self.folded { Self::HANDLE } else { Self::SIZE }, client, keep_off);
                self.laid = Some((client, keep_off.to_vec(), self.folded, rect, zoom));
                (rect, zoom)
            }
        }
    }

    pub(super) fn shown_at(&self) -> Option<egui::Rect> {
        self.window.as_ref().filter(|w| w.shown).and(self.laid.as_ref()).map(|l| l.3)
    }

    pub(super) fn showing(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.shown)
    }

    pub(in crate::overlay::orbit) fn row_at(p: Pos2) -> Option<crate::mismatch::Kind> {
        if p.x < 0.0 || p.x > Self::SIZE.x {
            return None;
        }
        crate::mismatch::Kind::ALL.into_iter().enumerate().find_map(|(i, k)| {
            let top = Self::TOP + i as f32 * (Self::ROW + Self::GAP);
            (p.y >= top && p.y < top + Self::ROW).then_some(k)
        })
    }

    pub(in crate::overlay::orbit) fn close_at(p: Pos2) -> bool {
        p.distance(Self::close_middle()) <= Self::CLOSE_R + 3.0
    }

    /// The arrow that folds it; `folded`, its handle.
    pub(in crate::overlay::orbit) fn fold_at(p: Pos2, folded: bool) -> bool {
        if folded { egui::Rect::from_min_size(pos2(0.0, 0.0), Self::HANDLE).contains(p) } else { p.distance(Self::fold_middle()) <= Self::CLOSE_R + 3.0 }
    }

    pub(super) fn owns(&self, hwnd: HWND) -> bool {
        self.window.as_ref().is_some_and(|w| w.hwnd == hwnd)
    }

    pub(super) fn evict(&mut self) {
        if !self.showing() {
            self.window = None;
            self.canvas = None;
            self.px = [0, 0];
            self.drawn = None;
        }
    }

    pub(super) fn show(&mut self, on: bool, origin: Pos2, client: Vec2, keep_off: &[egui::Rect], now: Instant, ctx: &mut WidgetCtx) {
        if !on {
            if let Some(w) = self.window.as_mut() {
                w.hide();
            }
            self.canvas = None;
            self.drawn = None;
            return;
        }
        let (rect, zoom) = self.laid(client, keep_off);
        let px = [rect.width().ceil() as u32, rect.height().ceil() as u32];
        if self.px != px || self.window.is_none() || self.canvas.is_none() {
            if self.px != px || self.window.is_none() {
                self.window = PanelWindow::new(px[0], px[1], true).map_err(|e| log_warn!("mismatch corner window: {e}", e = e)).ok(); // i18n: not shown (a menu mismatch report's line)
            }
            self.canvas = Some(crate::overlay::Canvas::with_shared(ctx.get_or_init(), px[0], px[1], zoom));
            self.px = px;
            self.zoom = zoom;
            self.drawn = None;
        }
        let (Some(window), Some(canvas)) = (self.window.as_mut(), self.canvas.as_mut()) else { return };
        let noted = self.noted.filter(|(_, at)| now.duration_since(*at) < Duration::from_millis(1600)).map(|(k, _)| k);
        let folded = self.folded;
        let look = (noted, folded, orbiters_i18n::language());
        if self.drawn != Some(look) {
            for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
                canvas.paint(0.0, |p| paint_corner(p, noted, folded));
            }
            window.picture(canvas.pixels(), [0, 0, px[0], px[1]]);
            self.drawn = Some(look);
        }
        let at = POINT { x: (origin.x + rect.min.x) as i32, y: (origin.y + rect.min.y) as i32 };
        if window.stale || !window.shown || window.at.x != at.x || window.at.y != at.y {
            window.place(at, 255);
        }
    }

    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.shown) {
            w.raise();
        }
    }

    pub(super) fn clicked(&self, screen: (i32, i32)) -> Option<crate::mismatch::Kind> {
        let w = self.window.as_ref().filter(|w| w.shown && !self.folded)?;
        Self::row_at(pos2((screen.0 - w.at.x) as f32 / self.zoom, (screen.1 - w.at.y) as f32 / self.zoom))
    }

    pub(super) fn fold_clicked(&self, screen: (i32, i32)) -> bool {
        self.window
            .as_ref()
            .filter(|w| w.shown)
            .is_some_and(|w| Self::fold_at(pos2((screen.0 - w.at.x) as f32 / self.zoom, (screen.1 - w.at.y) as f32 / self.zoom), self.folded))
    }

    pub(super) fn close_clicked(&self, screen: (i32, i32)) -> bool {
        self.window
            .as_ref()
            .filter(|w| w.shown && !self.folded)
            .is_some_and(|w| Self::close_at(pos2((screen.0 - w.at.x) as f32 / self.zoom, (screen.1 - w.at.y) as f32 / self.zoom)))
    }

    pub(super) fn keyed(&mut self) -> Option<crate::mismatch::Kind> {
        let alt = alt_held();
        let mut pressed = None;
        for (i, kind) in crate::mismatch::Kind::ALL.into_iter().enumerate().take(self.keys.len()) {
            // SAFETY: a plain query. VK_F1 is 0x70.
            let down = unsafe { GetAsyncKeyState(0x70 + kind.function_key() as i32 - 1) } as u16 & 0x8000 != 0;
            if alt && down && !self.keys[i] {
                pressed = pressed.or(Some(kind));
            }
            self.keys[i] = down;
        }
        pressed
    }

    pub(super) fn pressed(&mut self, kind: crate::mismatch::Kind, now: Instant) {
        self.noted = Some((kind, now));
    }
}

pub(in crate::overlay::orbit) fn feedback(
    kind: crate::mismatch::Kind,
    open: Option<Around>,
    seen: Seen,
    camera: Option<bool>,
    watcher: &mut Watcher,
    swapped: &mut Option<(Seen, Around)>,
    camera_said_off: &mut Option<Option<bool>>,
) -> Option<Around> {
    use crate::mismatch::Kind;
    match (kind, open) {
        (Kind::MenuShouldBeOff, _) => {
            if open == Some(Around::Camera) {
                *camera_said_off = Some(camera);
            }
            watcher.reset();
            *swapped = None;
            None
        }
        (Kind::WrongMenu, Some(menu @ (Around::Wheel | Around::QuickMenu))) => {
            let other = if menu == Around::Wheel { Around::QuickMenu } else { Around::Wheel };
            *swapped = Some((seen, other));
            Some(other)
        }
        _ => open,
    }
}

pub(crate) fn paint_corner(p: &egui::Painter, noted: Option<crate::mismatch::Kind>, folded: bool) {
    use orbiters_ui::theme::{self, weight, Txt};
    if folded {
        crate::overlay::floating::strip::handle_mark(p, egui::Rect::from_min_size(pos2(0.0, 0.0), Corner::HANDLE), false, 0.4);
        return;
    }
    crate::overlay::floating::strip::fold_mark(p, Corner::fold_middle(), Corner::CLOSE_R, false, 0.4);
    crate::overlay::floating::strip::close_mark(p, Corner::close_middle(), Corner::CLOSE_R, false, 0.4);
    for (i, kind) in crate::mismatch::Kind::ALL.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(pos2(0.0, Corner::TOP + i as f32 * (Corner::ROW + Corner::GAP)), vec2(Corner::SIZE.x, Corner::ROW));
        let is_noted = noted == Some(kind);
        p.rect_filled(r, r.height() / 2.0, if is_noted { theme::mix(theme::ink_950(), theme::accent(), 0.35) } else { theme::alpha(theme::ink_950(), 0.9) });
        p.rect_stroke(r, r.height() / 2.0, egui::Stroke::new(1.0, if is_noted { theme::accent() } else { theme::white(0.16) }), egui::StrokeKind::Inside);
        let dot = pos2(r.left() + 15.0, r.center().y);
        if is_noted {
            p.line_segment([dot + vec2(-5.0, 0.0), dot + vec2(-1.5, 4.0)], egui::Stroke::new(2.2, theme::accent()));
            p.line_segment([dot + vec2(-1.5, 4.0), dot + vec2(6.0, -4.5)], egui::Stroke::new(2.2, theme::accent()));
        } else if kind == crate::mismatch::Kind::MenuShouldBeOff {
            p.circle_stroke(dot, 5.5, egui::Stroke::new(1.6, theme::fg_3()));
            p.line_segment([dot + vec2(-4.0, 4.0), dot + vec2(4.0, -4.0)], egui::Stroke::new(1.6, theme::fg_3()));
        } else if kind == crate::mismatch::Kind::WrongMenu {
            crate::overlay::floating::strip::swap_mark(p, dot, 5.5, egui::Stroke::new(1.6, theme::accent()));
        } else {
            p.circle_filled(dot, 5.5, theme::accent());
        }
        let keys = format!("Alt+F{}", kind.function_key());
        let caps = orbiters_ui::widgets::text(p, pos2(r.right() - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, &Txt::new(&keys, 10.5).color(theme::fg_3()));
        let (words, colour) = if is_noted { (orbiters_i18n::tr(crate::mismatch::NOTED_WORDS), theme::accent()) } else { (orbiters_i18n::tr(kind.words()), theme::fg()) };
        let room = caps.left() - dot.x - 20.0;
        let size = crate::mismatch::fitting(p, words, &[13.0, 12.5, 12.0, 11.5, 11.0], room);
        orbiters_ui::widgets::text_truncated(p, pos2(dot.x + 13.0, r.center().y), egui::Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::SEMIBOLD).color(colour), room + 2.0);
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn report_picture(window: HWND, origin: Pos2, client: Vec2, ours: &[&PanelWindow]) -> Option<crate::mismatch::Picture> {
    report_picture_with_extra(window, origin, client, ours, None)
}

pub(super) fn report_picture_with_extra(
    window: HWND,
    origin: Pos2,
    client: Vec2,
    ours: &[&PanelWindow],
    extra: Option<&(POINT, [u32; 2], Vec<u8>)>,
) -> Option<crate::mismatch::Picture> {
    let size = [client.x.max(0.0) as u32, client.y.max(0.0) as u32];
    let frame = super::super::desk_translate::frame_of(window, size, Duration::from_millis(500))?;
    composed_with_extra(frame, size, ours, extra, origin)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn composed(rgba: Vec<u8>, size: [u32; 2], ours: &[&PanelWindow], origin: Pos2) -> Option<crate::mismatch::Picture> {
    composed_with_extra(rgba, size, ours, None, origin)
}

pub(super) fn composed_with_extra(
    mut rgba: Vec<u8>,
    size: [u32; 2],
    ours: &[&PanelWindow],
    extra: Option<&(POINT, [u32; 2], Vec<u8>)>,
    origin: Pos2,
) -> Option<crate::mismatch::Picture> {
    for w in ours.iter().filter(|w| w.shown) {
        lay_over(&mut rgba, size, w, origin);
    }
    if let Some((at, extra_size, bgra)) = extra {
        lay_over_bgra(&mut rgba, size, *at, *extra_size, 255, bgra, origin);
    }
    crate::mismatch::Picture::small(size[0], size[1], &rgba)
}

pub(super) fn lay_over(rgba: &mut [u8], size: [u32; 2], w: &PanelWindow, origin: Pos2) {
    let [ww, wh] = w.size();
    let (sx0, sy0) = (w.src.x.max(0) as u32, w.src.y.max(0) as u32);
    let visible = [(w.visible_size.cx.max(0) as u32).min(ww.saturating_sub(sx0)), (w.visible_size.cy.max(0) as u32).min(wh.saturating_sub(sy0))];
    lay_over_part(rgba, size, w.at, w.size(), [sx0, sy0], visible, w.alpha, w.bgra(), origin);
}

fn lay_over_bgra(rgba: &mut [u8], size: [u32; 2], at: POINT, wsize: [u32; 2], alpha: u8, bgra: &[u8], origin: Pos2) {
    lay_over_part(rgba, size, at, wsize, [0, 0], wsize, alpha, bgra, origin);
}

#[allow(clippy::too_many_arguments)]
fn lay_over_part(rgba: &mut [u8], size: [u32; 2], at: POINT, wsize: [u32; 2], src: [u32; 2], visible: [u32; 2], alpha: u8, bgra: &[u8], origin: Pos2) {
    let [ww, _] = wsize;
    let [sx0, sy0] = src;
    let [vw, vh] = visible;
    let (ox, oy) = (at.x - origin.x as i32, at.y - origin.y as i32);
    let alpha = alpha as u32;
    for y in 0..vh as i32 {
        let ty = oy + y;
        if ty < 0 || ty >= size[1] as i32 {
            continue;
        }
        for x in 0..vw as i32 {
            let tx = ox + x;
            if tx < 0 || tx >= size[0] as i32 {
                continue;
            }
            let s = (((sy0 + y as u32) * ww + (sx0 + x as u32)) * 4) as usize;
            let d = ((ty as u32 * size[0] + tx as u32) * 4) as usize;
            let a = bgra[s + 3] as u32 * alpha / 255;
            for (c, from) in [(0usize, 2usize), (1, 1), (2, 0)] {
                let src = bgra[s + from] as u32 * alpha / 255;
                rgba[d + c] = (src + rgba[d + c] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
}

pub(crate) fn camera_keep_off(panel: egui::Rect, client: Vec2, shown: impl Fn(Zone) -> bool) -> Vec<egui::Rect> {
    let k = panel.height() / zones::CAMERA_PANEL_TALL;
    let buttons = egui::Rect::from_min_max(panel.min, pos2(panel.max.x, panel.max.y + (zones::DESK_CAMERA_BUTTONS[0] + 8.0) * k));
    let opens = [Zone::CameraFramingPicker, Zone::CameraShareDesk, Zone::CameraLinkList];
    std::iter::once(buttons)
        .chain(zones::camera_on_screen(panel, client).into_iter().filter(|p| !opens.contains(&p.zone) || shown(p.zone)).map(|p| p.rect))
        .collect()
}

#[derive(Default)]
pub(super) struct MismatchNoted {
    pub(super) front: Option<Option<(i32, i32, bool)>>,
    pub(super) alt: Option<bool>,
    pub(super) look: Option<(Option<Around>, bool)>,
    pub(super) seen: Option<Seen>,
    pub(super) open: Option<Option<Around>>,
    pub(super) camera: Option<Option<bool>>,
}

// --------------------------------------------------------------------------------------------- the pill with no menu up

#[derive(Default)]
pub(super) struct Pill {
    pub(super) window: Option<PanelWindow>,
    canvas: Option<crate::overlay::Canvas>,
    words: Option<(String, String)>,
    px: [u32; 2],
}

impl Pill {
    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.shown) {
            w.raise();
        }
    }

    pub(super) fn showing(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.shown)
    }

    pub(super) fn evict(&mut self) {
        if !self.showing() {
            self.window = None;
            self.canvas = None;
            self.words = None;
            self.px = [0, 0];
        }
    }

    const SIZE: Vec2 = vec2(560.0, 56.0);
    const TOP: f32 = 96.0;

    pub(super) fn show(&mut self, words: Option<(String, String)>, origin: Pos2, client: Vec2, ctx: &mut WidgetCtx) {
        let Some(said) = words else {
            if let Some(window) = self.window.as_mut() {
                window.hide();
            }
            self.canvas = None;
            self.words = None;
            return;
        };
        let zoom = (client.y / 720.0).max(0.5);
        let px = [(Self::SIZE.x * zoom).ceil() as u32, (Self::SIZE.y * zoom).ceil() as u32];
        if self.px != px || self.window.is_none() || self.canvas.is_none() {
            if self.px != px || self.window.is_none() {
                self.window = PanelWindow::new(px[0], px[1], false).map_err(|e| log_warn!("pill window: {e}", e = e)).ok();
            }
            self.canvas = Some(crate::overlay::Canvas::with_shared(ctx.get_or_init(), px[0], px[1], zoom));
            self.px = px;
            self.words = None;
        }
        let (Some(window), Some(canvas)) = (self.window.as_mut(), self.canvas.as_mut()) else { return };
        if self.words.as_ref() != Some(&said) {
            let pixels = canvas.paint(0.0, |p| super::super::panels::draw_words(p, egui::Rect::from_min_size(pos2(0.0, 0.0), Self::SIZE), &said.0, &said.1));
            window.picture(pixels, [0, 0, px[0], px[1]]);
            self.words = Some(said);
        }
        let at = POINT { x: (origin.x + (client.x - px[0] as f32) / 2.0) as i32, y: (origin.y + Self::TOP * zoom) as i32 };
        if window.stale || !window.shown || window.at.x != at.x || window.at.y != at.y {
            window.place(at, 255);
        }
    }
}

/// That the microphone is open for a flow's phrases ([`crate::overlay::ear_mark`]), at the top of VRChat's window: its words under where the
/// recording's badge and "Stop translating" lie, its mark beside them. The mouse goes through it.
#[derive(Default)]
pub(super) struct EarMark {
    pub(super) window: Option<PanelWindow>,
    driver: crate::overlay::ear_mark::Driver,
    drawn: Option<(crate::overlay::ear_mark::Form, orbiters_i18n::Language, [u32; 2])>,
}

impl EarMark {
    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.shown) {
            w.raise();
        }
    }

    pub(super) fn showing(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.shown)
    }

    pub(super) fn evict(&mut self) {
        if !self.showing() {
            (self.window, self.drawn) = (None, None);
        }
    }

    /// `on`: it is open; `game`: VRChat's window, when it is on the screen.
    pub(super) fn show(&mut self, on: bool, game: Option<(Pos2, Vec2)>, now: Instant, ctx: &mut WidgetCtx) {
        use crate::overlay::ear_mark::{paint, Form};
        let form = self.driver.step(on, now);
        let (Some(form), Some((origin, client))) = (form, game) else {
            if let Some(w) = self.window.as_mut() {
                w.hide();
            }
            return;
        };
        let zoom = (client.y / 720.0).clamp(0.75, 1.4);
        let px = [(form.size().x * zoom).ceil() as u32, (form.size().y * zoom).ceil() as u32];
        let look = (form, orbiters_i18n::language(), px);
        if self.drawn != Some(look) || self.window.is_none() {
            // Another size is another window, and a picture that changes twice keeps no canvas.
            self.window = PanelWindow::new(px[0], px[1], false).map_err(|e| log_warn!("ear mark window: {e}", e = e)).ok(); // i18n: not shown (a log's line)
            self.drawn = Some(look);
            if let Some(window) = self.window.as_mut() {
                let mut canvas = crate::overlay::Canvas::with_shared(ctx.get_or_init(), px[0], px[1], zoom);
                let pixels = canvas.paint(0.0, |p| paint(p, egui::Rect::from_min_size(Pos2::ZERO, form.size()).shrink(0.5), form));
                window.picture(pixels, [0, 0, px[0], px[1]]);
            }
        }
        let Some(window) = self.window.as_mut() else { return };
        let (x, y) = match form {
            Form::Words => ((client.x - px[0] as f32) / 2.0, 58.0 * zoom),
            Form::Mark => (client.x / 2.0 + (VideoBadge::SIZE.x / 2.0 + 12.0) * zoom, 22.0 * zoom),
        };
        let at = POINT { x: (origin.x + x) as i32, y: (origin.y + y) as i32 };
        if window.stale || !window.shown || window.at.x != at.x || window.at.y != at.y {
            window.place(at, 255);
        }
    }
}

/// Floating recording indicator and clickable Stop pill for desktop window video recording (`window_mode`).
#[derive(Default)]
pub(super) struct VideoBadge {
    pub(super) window: Option<PanelWindow>,
    canvas: Option<crate::overlay::Canvas>,
    px: [u32; 2],
    rendered: Option<(u64, crate::state::VideoRecState, u64, bool, bool, bool)>,
    pub(super) displayed: Option<(u64, bool, crate::state::VideoRecState)>,
}

impl VideoBadge {
    const SIZE: Vec2 = vec2(264.0, 42.0);
    const TOP: f32 = 14.0;

    pub(super) fn owns(&self, id: isize) -> bool {
        self.window.as_ref().is_some_and(|w| w.id() == id)
    }

    pub(super) fn showing(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.shown)
    }

    pub(super) fn hide(&mut self) {
        if let Some(window) = self.window.as_mut() {
            window.hide();
        }
        self.canvas = None;
        self.rendered = None;
        self.displayed = None;
    }

    pub(super) fn evict(&mut self) {
        if !self.showing() {
            self.window = None;
            self.canvas = None;
            self.px = [0, 0];
            self.rendered = None;
            self.displayed = None;
        }
    }

    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.shown) {
            w.raise();
        }
    }

    pub(super) fn presented_for(&self, snap: &Snapshot) -> bool {
        let s = &snap.video_rec;
        self.displayed == Some((s.session, s.mic, s.state))
            && self.window.as_ref().is_some_and(|w| {
                let stop = POINT { x: w.at.x + w.size.cx * 85 / 100, y: w.at.y + w.size.cy / 2 };
                let timer = POINT { x: w.at.x + w.size.cx / 4, y: stop.y };
                w.presented() && [stop, timer].into_iter().all(|p| unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(p) } == w.hwnd)
            })
    }

    pub(super) fn show(&mut self, snap: &Snapshot, game_rect: Option<(Pos2, Vec2)>, ctx: &mut WidgetCtx) {
        use crate::state::VideoRecState;
        use orbiters_ui::theme::{self, weight};
        let s = &snap.video_rec;
        let zoom = game_rect.map_or(1.0, |(_, client)| (client.y / 720.0).clamp(0.75, 1.4));
        let px = [(Self::SIZE.x * zoom).ceil() as u32, (Self::SIZE.y * zoom).ceil() as u32];
        if self.px != px || self.window.is_none() || self.canvas.is_none() {
            if self.px != px || self.window.is_none() {
                self.window = PanelWindow::new(px[0], px[1], true).map_err(|e| log_warn!("video badge window: {e}", e = e)).ok(); // i18n: not shown (a log's line)
            }
            self.canvas = Some(crate::overlay::Canvas::with_shared(ctx.get_or_init(), px[0], px[1], zoom));
            self.px = px;
            self.rendered = None;
            self.displayed = None;
        }
        let (Some(window), Some(canvas)) = (self.window.as_mut(), self.canvas.as_mut()) else { return };
        let key = (s.session, s.state, s.seconds, s.mic, s.no_game_sound, s.picture_hidden);
        if self.rendered != Some(key) {
            let secs = s.seconds as u32;
            let label = match s.state {
                VideoRecState::Starting => orbiters_i18n::tr("Starting…").to_string(),
                VideoRecState::Stopping => orbiters_i18n::tr("Stopping…").to_string(),
                VideoRecState::Recording => format!("{:02}:{:02}", secs / 60, secs % 60),
                VideoRecState::Idle => String::new(),
            };
            let mic_tag = s.mic && matches!(s.state, VideoRecState::Starting | VideoRecState::Recording);
            let no_sound_tag = s.no_game_sound && s.state == VideoRecState::Recording;
            let hidden_tag = s.picture_hidden && s.state == VideoRecState::Recording;
            let stop_word = orbiters_i18n::tr_ctx("stop recording", "Stop").to_string();
            let can_stop = matches!(s.state, VideoRecState::Starting | VideoRecState::Recording);
            let pixels = canvas.paint(0.0, |p| {
                let rect = egui::Rect::from_min_size(pos2(0.0, 0.0), Self::SIZE).shrink(2.0);
                let r = rect.height() / 2.0;
                p.rect_filled(rect, r, theme::mix(egui::Color32::from_rgba_unmultiplied(18, 20, 26, 236), theme::REC, 0.22));
                p.rect_stroke(rect, r, egui::Stroke::new(1.5, theme::alpha(theme::REC, 0.85)), egui::StrokeKind::Inside);
                let cy = rect.center().y;
                p.circle_filled(pos2(rect.left() + 18.0, cy), 5.5, theme::REC);
                let text = if hidden_tag {
                    format!("{label} · {}", orbiters_i18n::tr("VRChat not in view"))
                } else if no_sound_tag {
                    format!("{label} · {}", orbiters_i18n::tr("No game sound"))
                } else if mic_tag {
                    format!("{label} · {}", orbiters_i18n::tr("Mic on"))
                } else {
                    label.clone()
                };
                p.text(
                    pos2(rect.left() + 32.0, cy),
                    egui::Align2::LEFT_CENTER,
                    text,
                    super::super::panels::look::font(if no_sound_tag || hidden_tag { 12.0 } else { 13.5 }, weight::BOLD),
                    egui::Color32::WHITE,
                );
                if can_stop {
                    let chip = egui::Rect::from_min_max(pos2(rect.right() - 74.0, rect.top() + 5.0), pos2(rect.right() - 6.0, rect.bottom() - 5.0));
                    p.rect_filled(chip, chip.height() / 2.0, theme::REC);
                    p.text(
                        chip.center(),
                        egui::Align2::CENTER_CENTER,
                        stop_word.clone(),
                        super::super::panels::look::font(12.5, weight::BOLD),
                        egui::Color32::WHITE,
                    );
                }
            });
            window.picture(pixels, [0, 0, px[0], px[1]]);
            self.rendered = Some(key);
        }
        let at = match game_rect {
            Some((origin, client)) => POINT {
                x: (origin.x + (client.x - px[0] as f32) / 2.0) as i32,
                y: (origin.y + Self::TOP * zoom) as i32,
            },
            None => {
                let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(px[0] as i32);
                POINT { x: (screen_w - px[0] as i32) / 2, y: 14 }
            }
        };
        if window.stale || !window.shown || window.at.x != at.x || window.at.y != at.y {
            window.place(at, 255);
        }
        if window.presented() {
            if !stack::topmost(window.hwnd) {
                let flags = SWP_NOACTIVATE | SWP_NOSIZE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE;
                let _ = unsafe { SetWindowPos(window.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
            }
            self.displayed = Some((s.session, s.mic, s.state));
        }
    }
}
