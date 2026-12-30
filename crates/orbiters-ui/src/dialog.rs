//! A dialog that grows out of what opened it (a button, a card) into the middle of the window and shrinks back into it
//! when it closes, its height following its content with a spring when that changes (another step of the same flow).
//! The page under it dims and takes no clicks; a click there, Escape or its × closes it. It is what was pressed that
//! changes shape ([`crate::shared`]): a [`widgets::Button`]'s outline, icon and label become the dialog's outline, icon and
//! title, and again the button's when it closes, wherever that is by then. Something drawn otherwise says the same in a
//! line for each part (`shared::source`, named [`shared::ICON`] and [`shared::TITLE`]).
//!
//! The caller keeps the dialog while [`Response::closed`] is false: [`close`] (or the person) starts the closing
//! morph, and `closed` comes once it landed. [`reopen`] turns a closing dialog back from where it is (its button
//! pressed again); a new `id` (a serial) opens a new dialog.

use crate::anim::{self, Spring};
use crate::theme::{self, weight, Txt};
use crate::widgets;
use crate::{glass, icons, morph, popup, shared};
use egui::{pos2, vec2, Align2, Id, Order, Rect, Sense, Ui, UiBuilder};

/// Which part of the dialog the contents closure is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The scrolling body.
    Body,
    /// The row of buttons at the bottom (right to left), when the dialog has one.
    Footer,
}

/// What became of a dialog this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Response {
    /// Closing (the morph back runs).
    pub closing: bool,
    /// Closed: the morph back ended, drop the dialog.
    pub closed: bool,
}

pub struct Dialog<'a> {
    id: Id,
    origin: Rect,
    width: f32,
    glyph: Option<&'a str>,
    title: &'a str,
    sentence: &'a [(String, bool)],
    least: f32,
    subtitle: Option<&'a str>,
    footer: bool,
    busy: bool,
    origin_fill: egui::Color32,
    order: Order,
}

fn window_id(id: Id) -> Id {
    id.with("dialog-window")
}

fn closing_id(id: Id) -> Id {
    id.with("dialog-closing")
}

/// Starts the closing morph of the dialog `id`.
pub fn close(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(closing_id(id), true));
}

/// Turns the closing dialog `id` back open from where its morph is.
pub fn reopen(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove_temp::<bool>(closing_id(id)));
}

/// How much of what the dialog `id` grew out of shows: none while it is out, all of it from the hand-over on (it lands
/// over its origin, which then bounces). A page that hides its button while the dialog is out shows it this much.
pub fn source_alpha(ctx: &egui::Context, id: Id) -> f32 {
    // (One that draws itself for it is away by itself.)
    if shared::is_bound(ctx, window_id(id)) {
        return 1.0;
    }
    morph::source_alpha_by(ctx.data(|d| d.get_temp::<f32>(id.with("dialog-t"))).unwrap_or(0.0), morph::HANDOVER_LATE)
}

pub fn is_closing(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(closing_id(id))).unwrap_or(false)
}

/// Space between the dialog and the window's edges.
const MARGIN: f32 = 40.0;
const PAD: f32 = 24.0;
const HEAD_H: f32 = 44.0;
const FOOT_H: f32 = 40.0;
/// Room around the body's content inside its scroll.
const BODY_ROOM: i8 = 6;
/// More of it on the right, reaching into the dialog's padding: egui's bar sits at the scroll area's own right edge, and
/// there it runs beside the content and not over what reaches its edge (a count at the end of a heading, a button).
const BAR_GUTTER: i8 = 10;

impl<'a> Dialog<'a> {
    /// A dialog `id` titled `title` that grows out of `origin`.
    pub fn new(id: Id, origin: Rect, title: &'a str) -> Self {
        Self { id, origin, width: 640.0, glyph: None, title, sentence: &[], least: 40.0, subtitle: None, footer: false, busy: false, origin_fill: theme::surface_strong(), order: Order::Foreground }
    }

    /// The colour of what it grows out of (a green button, a card), which it turns from into its own.
    pub fn origin_fill(mut self, c: egui::Color32) -> Self {
        self.origin_fill = c;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// The tinted icon tile beside the title.
    pub fn glyph(mut self, g: &'a str) -> Self {
        self.glyph = Some(g);
        self
    }

    /// A sentence in the title's place, in its pieces, each with whether it is drawn strong ([`widgets::pieces_job`]), over two
    /// lines at most: what the dialog makes, saying itself as it is made.
    pub fn sentence(mut self, pieces: &'a [(String, bool)]) -> Self {
        self.sentence = pieces;
        self
    }

    /// The least its body takes: one whose content opens and closes keeps still around it.
    pub fn least(mut self, h: f32) -> Self {
        self.least = h;
        self
    }

    pub fn subtitle(mut self, s: &'a str) -> Self {
        self.subtitle = Some(s);
        self
    }

    /// A row of buttons under the body ([`Part::Footer`]).
    pub fn footer(mut self, f: bool) -> Self {
        self.footer = f;
        self
    }

    /// Something runs that it shows: a click beside it or Escape does not close it (its × still does).
    pub fn busy(mut self, b: bool) -> Self {
        self.busy = b;
        self
    }

    /// The layer it is drawn in (the foreground, by default): one opened from what is drawn above it (a 3D view shown in
    /// the tooltip layer) goes there too, and is drawn over it as the newer area.
    pub fn order(mut self, order: Order) -> Self {
        self.order = order;
        self
    }

    /// Shows the dialog; `contents` is called for its body, then for its footer.
    pub fn show(self, ctx: &egui::Context, mut contents: impl FnMut(&mut Ui, Part)) -> Response {
        let id = self.id;
        let closing = is_closing(ctx, id);
        let screen = ctx.content_rect();
        let width = self.width.min(screen.width() - 2.0 * MARGIN).max(280.0);
        let max_h = (screen.height() - 2.0 * MARGIN).max(240.0);
        let foot = if self.footer { 16.0 + FOOT_H } else { 0.0 };
        let chrome = PAD + HEAD_H + 16.0 + foot + PAD;
        // The body as tall as its content (measured last frame), within the window. Laid out unseen before it sets off, it
        // has its height by then; from there on it follows with a spring.
        let measured = ctx.data(|d| d.get_temp::<f32>(id.with("content-h"))).unwrap_or(220.0);
        let body_target = measured.max(self.least).min(max_h - chrome).max(40.0);
        let body_h = match shared::opening(ctx, window_id(id)) {
            Some(n) => anim::spring(ctx, id.with(("body-h", n)), [body_target], Spring::SOFT)[0].max(40.0),
            None => body_target,
        };
        let fin = Rect::from_center_size(screen.center(), vec2(width, chrome + body_h));
        // It is what was pressed, on its way to its place and size, and back ([`shared`]).
        let frame = shared::window(ctx, window_id(id), self.origin, None, fin, 24.0, !closing).shadow(18.0, 40.0, 0.5);
        ctx.data_mut(|d| d.insert_temp(id.with("dialog-t"), frame.t));

        // egui fades new areas in: this one grows out of its origin instead. While it closes, the page under it takes
        // presses again (its button reopens it).
        crate::front::area(ctx, id.with("dialog-area"), self.order, !closing).fixed_pos(screen.min).fade_in(false).interactable(!closing).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let scrim = ui.interact(screen, id.with("scrim"), Sense::click());
            let page = glass::page(ui.painter(), id.with("glass"), screen, theme::black(0.55 * frame.dim), frame.dim);
            if !closing && !self.busy && widgets::pressed(&scrim) {
                close(ctx, id);
            }
            // (What draws nothing of itself for it gives it its colour at least.)
            let pane = frame.paint(ui.painter(), page, theme::ink_850(), Some(self.origin_fill));
            let _words = theme::wear(&pane.tokens());
            // (Its own material is laid where it lands: nothing of it while it flies.)
            glass::keep(ui.painter(), if frame.landed { pane.clone() } else { glass::Pane::Plain { fill: egui::Color32::TRANSPARENT, lined: true } });
            let _ = ui.interact(frame.rect, id.with("shape"), Sense::click());

            // The contents are laid out where the dialog lands and move with its middle, never scaled; what its source has
            // too (an icon, a label) comes from there.
            let at = fin.translate(frame.shift);
            let mut du = ui.new_child(UiBuilder::new().max_rect(at).id_salt(id.with("contents")));
            du.set_clip_rect(frame.rect.shrink(2.0));
            du.multiply_opacity(frame.content);
            let layer = du.layer_id();
            frame.flight().begin(ctx, layer);
            self.contents(&mut du, ctx, at, body_h, &mut contents);
            shared::Flight::end(ctx, layer);
            frame.finish(ui.painter());
            if !frame.landed {
                // Clicks wait until it landed.
                let _ = ui.interact(frame.rect.union(fin), id.with("flying"), Sense::click_and_drag());
            }
        });
        if frame.closed {
            // (Drawn once more on its source, which draws itself from the next frame on.)
            ctx.data_mut(|d| d.remove_temp::<bool>(closing_id(id)));
            return Response { closing: true, closed: true };
        }
        if !closing && !self.busy && !popup::any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close(ctx, id);
        }
        Response { closing: is_closing(ctx, id), closed: false }
    }

    /// The heading, the body and the footer, laid out in `fin`.
    fn contents(&self, du: &mut Ui, ctx: &egui::Context, fin: Rect, body_h: f32, contents: &mut impl FnMut(&mut Ui, Part)) {
        let id = self.id;
        let inner = fin.shrink(PAD);
        // Heading: icon tile, title and subtitle, the ×.
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_H));
        let mut x = head.left();
        let p = du.painter();
        let flight = shared::flight(p);
        if let Some(g) = self.glyph {
            let tile = Rect::from_min_size(pos2(x, head.center().y - 20.0), vec2(40.0, 40.0));
            p.rect_filled(tile, theme::radius(12.0), theme::alpha(theme::accent(), 0.12));
            let at = Rect::from_center_size(tile.center(), vec2(19.0, 19.0));
            flight.part(shared::ICON, p, |p| {
                widgets::icon(p, at.center(), g, 19.0, theme::accent());
                at
            });
            x = tile.right() + 14.0;
        }
        let title_w = head.right() - 48.0 - x;
        match self.subtitle {
            _ if !self.sentence.is_empty() => {
                let g = p.layout_job(widgets::pieces_job(self.sentence, 18.0, 23.0, [theme::fg(), theme::fg_3()], title_w, 2));
                let at = Rect::from_min_size(pos2(x, (head.center().y - g.size().y * 0.5).round()), g.size());
                flight.part(shared::TITLE, p, |p| {
                    p.galley(at.min, g, theme::fg());
                    at
                });
            }
            Some(sub) => {
                flight.text(shared::TITLE, p, pos2(x, head.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(self.title, 18.0).weight(weight::SEMIBOLD), title_w);
                widgets::text_truncated(p, pos2(x, head.center().y + 12.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), title_w);
            }
            None => {
                flight.text(shared::TITLE, p, pos2(x, head.center().y), Align2::LEFT_CENTER, &Txt::new(self.title, 18.0).weight(weight::SEMIBOLD), title_w);
            }
        }
        let close_r = Rect::from_center_size(pos2(head.right() - 16.0, head.center().y), vec2(32.0, 32.0));
        if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(32.0, 16.0).id_salt(id).show_at(du, close_r)) {
            close(ctx, id);
        }

        // Body, scrolling once it is taller than the window allows.
        let body = Rect::from_min_size(pos2(inner.left(), head.bottom() + 16.0), vec2(inner.width(), body_h));
        // A few points of room around the content (selection rings, a pressed tile) inside the scroll's clip.
        let mut room = body.expand(BODY_ROOM as f32);
        room.max.x += BAR_GUTTER as f32;
        let mut bu = du.new_child(UiBuilder::new().max_rect(room).id_salt(id.with("body")));
        bu.set_clip_rect(room.intersect(du.clip_rect()));
        // A body scrolling itself does it at once and for sure (the results of a search brought into view, a list held still
        // while something appears above it): egui's animated requests are dropped the moment the pointer is over the area,
        // which it is, having just pressed something there.
        let out = egui::ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .auto_shrink([false, false])
            .max_height(room.height())
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .animated(false)
            .show(&mut bu, |ui| {
                let room = egui::Margin { left: BODY_ROOM, right: BODY_ROOM + BAR_GUTTER, top: BODY_ROOM, bottom: BODY_ROOM };
                egui::Frame::NONE.inner_margin(room).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
                    contents(ui, Part::Body);
                });
            });
        ctx.data_mut(|d| d.insert_temp(id.with("content-h"), (out.content_size.y - 2.0 * BODY_ROOM as f32).ceil()));

        if self.footer {
            let footer = Rect::from_min_size(pos2(inner.left(), body.bottom() + 16.0), vec2(inner.width(), FOOT_H));
            let mut fu = du.new_child(UiBuilder::new().max_rect(footer).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt(id.with("footer")));
            fu.spacing_mut().item_spacing = vec2(8.0, 0.0);
            contents(&mut fu, Part::Footer);
        }
    }
}
