//! What lies over the surface: a stack's name and switch, the bar, the card beside a block, what waits for a yes, and how to begin.

use super::super::draw::{self, Tint};
use super::super::editor::{step_note, Field, UNNAMED};
use super::super::feel_fields;
use super::super::share::To;
use super::super::{failed, meta, needs_sign_in, waiting, Do, Row};
use super::layout::{TOP, W};
use super::surface::{letters, Act};
use super::*;
use crate::automations_view::Ask;
use crate::controller::shared_inbox::{Automations, Newest};
use crate::pages::launcher;
use crate::parts::social_notice::AutoInviteStatus;
use egui::{Align2, Color32, CursorIcon, Order, PointerButton, Sense, Stroke, UiBuilder};
use orbiters_i18n::{tr_ctx, tr_n};
use orbiters_n4n0_core::flows;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::widgets::{Button, IconButton, Size, Variant};
use orbiters_ui::{icons, theme};

/// The bar's height, and the width of the card beside a block.
pub(super) const BAR: f32 = 48.0;
const CARD: f32 = 400.0;

impl Play {
    /// Over a stack: its name, how it is, and its switch, always in sight while any of it is.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn over_stack(&self, ui: &mut Ui, cx: &Cx, cam: &Cam, sight: Rect, key: Key, row: Option<&Row>, as_kept: bool, locked: bool, now_s: i64, acts: &mut Vec<Act>) {
        let Some(s) = self.doc.stack(key) else { return };
        let ctx = ui.ctx().clone();
        // Smaller letters than these are no use: it shrinks less than the blocks.
        let h = cam.view.zoom.clamp(0.72, 1.1);
        let corner = cam.screen(pos2(s.at[0], s.at[1]));
        let width = (W * cam.view.zoom).max(150.0 * h);
        let bottom = corner.y - 8.0 * cam.view.zoom;
        let left = corner.x + 2.0;
        // The switch is at the stack's right end, or at the edge of what is in sight.
        let right = (corner.x + width).min(sight.right()).max(left + 150.0 * h);
        let (first, second) = (bottom - 38.0 * h, bottom - 11.0 * h);
        let p = ui.painter().clone();
        let id = Id::unique(("play-over", key));
        let press = matches!(s.start, Some((_, Start::Press)));
        let whole = self.flow_of(s).map(|_| ());
        let run = running(cx, s.of);
        let ask = matches!(s.of, Some(Own::Flow(f)) if cx.snap.automations.asks.iter().any(|a| a.flow == f && a.until > now_s));
        let waits = self.waits_for_update(s);
        let on = row.is_some_and(|r| r.flow.on);
        let out = row.is_some_and(|r| needs_sign_in(cx.snap, &r.flow));

        let mut x1 = right;
        if s.start.is_some() && !locked && press {
            let label = tr_ctx("flow", "Run");
            let w = pill_width(ui, label, true, h);
            let r = Rect::from_min_size(pos2(x1 - w, first - 12.0 * h), vec2(w, 24.0 * h));
            if pill(ui, id.with("run"), r, label, Some(icons::PLAY), Pill::Quiet, s.of.is_some() && whole.is_ok() && run.is_none() && !out, h) {
                acts.push(Act::Run(key));
            }
            x1 = r.left() - 8.0;
        } else if s.start.is_some() && !locked {
            let r = Rect::from_min_size(pos2(x1 - 38.0 * h, first - 11.0 * h), vec2(38.0, 22.0) * h);
            // One that is not whole can only be turned off.
            if switch(ui, id.with("on"), r, on, on || whole.is_ok()) {
                acts.push(Act::Turn(key, !on));
            }
            x1 = r.left() - 8.0;
        }
        let mut x2 = right;
        if run.is_some() {
            let label = tr("Stop");
            let w = pill_width(ui, label, false, h);
            let r = Rect::from_min_size(pos2(x2 - w, second - 11.0 * h), vec2(w, 22.0 * h));
            if pill(ui, id.with("stop"), r, label, None, Pill::Stop, true, h) {
                acts.push(Act::Stop(key));
            }
            x2 = r.left() - 8.0;
        } else if waits && !locked {
            for (update, label, kind, able) in [(true, tr("Update"), Pill::Go, whole.is_ok()), (false, tr("Undo"), Pill::Quiet, true)] {
                // What cannot be kept yet says why in its place.
                if !able {
                    continue;
                }
                let w = pill_width(ui, label, false, h);
                let r = Rect::from_min_size(pos2(x2 - w, second - 11.0 * h), vec2(w, 22.0 * h));
                if pill(ui, id.with(("draft", update)), r, label, None, kind, able, h) {
                    acts.push(if update { Act::Update(key) } else { Act::AsKept(key) });
                }
                x2 = r.left() - 6.0;
            }
        }

        if s.start.is_none() {
            let says = Txt::new(tr("Not part of a flow, so it never runs"), letters(12.0, h)).color(theme::fg_3());
            widgets::text_truncated(&p, pos2(left, second), Align2::LEFT_CENTER, &says, x2 - left);
            return;
        }
        // Its name, or its sentence: pressed, its own settings and what it did.
        let name = match s.name.trim() {
            "" => s.drawn().onto(&Flow::new(Start::Press, Vec::new())).map(|f| flows::plain(&f.sentence())).unwrap_or_default(),
            name => name.to_string(),
        };
        let r = Rect::from_min_max(pos2(left - 4.0, first - 12.0 * h), pos2(x1.min(x2), second + 11.0 * h));
        let resp = ui.interact(r, id.with("name"), Sense::click_and_drag());
        widgets::note_control(&ctx, &name, r, true);
        let lit = anim::toggle(&ctx, id.with("name-hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
        let ink = if on || press { theme::fg() } else { theme::fg_2() };
        let title = Txt::new(&name, letters(13.5, h)).weight(weight::SEMIBOLD).color(theme::mix(ink, theme::fg(), lit));
        let drawn = widgets::text_truncated(&p, pos2(left, first), Align2::LEFT_CENTER, &title, x1 - left - 20.0 * h);
        widgets::icon(&p, pos2(drawn.right() + 11.0 * h, first), icons::CARET_DOWN, 10.0 * h, theme::mix(theme::fg_3(), theme::fg(), lit));
        if resp.drag_started_by(PointerButton::Primary) {
            acts.push(Act::Lift { key, rest: true });
        } else if resp.clicked() {
            acts.push(if locked { Act::Moves } else { Act::Card(key, Of::Flow, !resp.clicked_by(PointerButton::Primary)) });
        }
        let choices = || if locked { Vec::new() } else { flow_menu(whole.is_ok(), self.store) };
        let picked = popup::context_menu(ui, &resp, "play-flow-menu", choices, |(_, name, glyph)| {
            let item = Item::new(name).icon(glyph);
            if *glyph == icons::TRASH { item.danger() } else { item }
        });
        match picked.map(|p| p.0) {
            Some(0) => acts.push(Act::Card(key, Of::Flow, false)),
            Some(1) => acts.push(Act::Try(key)),
            Some(2) => acts.push(Act::Duplicate(key)),
            Some(4) => acts.push(Act::Leave { key, at: r, to: To::File }),
            Some(5) => acts.push(Act::Leave { key, at: r, to: To::Friends }),
            Some(6) => acts.push(Act::Leave { key, at: r, to: To::Store }),
            Some(_) => acts.push(Act::Remove(key)),
            None => {}
        }
        resp.on_hover_cursor(CursorIcon::PointingHand);

        let of_row = |row: &Row| meta(&ctx, row, cx.snap, now_s, false);
        let (says, ink) = match (row, whole) {
            _ if ask => (tr("Waits for your yes").to_string(), theme::accent()),
            (Some(row), _) if locked => (of_row(row), theme::WARN),
            // What is drawn and not kept yet has its Update beside this.
            (Some(row), Ok(())) if out && on && !row.flow.stopped => (of_row(row), theme::WARN),
            _ if run.is_some() => (run.map(|r| runs(&ctx, r, now_s)).unwrap_or_default(), theme::accent()),
            (Some(_), Err(why)) if waits => (why.to_string(), theme::WARN),
            (Some(_), Ok(())) if waits => (tr("Still runs as it was").to_string(), theme::fg_2()),
            (_, Err(why)) => (why.to_string(), theme::WARN),
            (Some(row), _) if as_kept => (of_row(row), if failed(&row.flow) { theme::DANGER } else { theme::fg_3() }),
            // Not kept yet: its switch opens the microphone all the same.
            _ => {
                let opens = self.flow_of(s).ok().and_then(|f| feel_fields::of_row(cx.snap, &Flow { on: false, ..f }));
                (opens.map_or_else(|| tr("Off").to_string(), |l| l.says), theme::fg_3())
            }
        };
        let says_txt = Txt::new(&says, letters(12.0, h)).color(ink);
        widgets::text_truncated(&p, pos2(left, second), Align2::LEFT_CENTER, &says_txt, x2 - left);
        let full = match whole {
            Err(why) if waits && row.is_some() && !locked && run.is_none() && !ask => tr!("Still runs as it was. {why}", why = why),
            _ => says.clone(),
        };
        if full != says || widgets::text_size(ui, &says_txt).x > x2 - left {
            ui.interact(Rect::from_min_max(pos2(left, second - 9.0 * h), pos2(x2, second + 9.0 * h)), id.with("says"), Sense::hover()).on_hover_text(&full);
        }
    }

    /// Nothing on the surface: how to begin, and the ready-made ones.
    pub(super) fn nothing_yet(&mut self, ui: &mut Ui, cx: &Cx, sight: Rect, now: f64) {
        let all = super::super::ready_made(super::super::default_who(cx.snap));
        let w = sight.width().min(720.0);
        let gap = 10.0;
        let columns = if w >= 600.0 { 3 } else { 2 };
        let each = (w - gap * (columns as f32 - 1.0)) / columns as f32;
        let texts: Vec<_> = all.iter().map(|(title, ..)| ui.painter().layout_job(Txt::new(*title, 13.5).weight(weight::SEMIBOLD).line_height(18.0).job(each - 28.0))).collect();
        let h = 72.0 + texts.iter().map(|t| t.size().y).fold(0.0, f32::max);
        let tall = 64.0 + all.len().div_ceil(columns) as f32 * (h + gap);
        let top = pos2(sight.center().x - w * 0.5, (sight.center().y - tall * 0.5).max(sight.top() + 8.0));
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(sight.center().x, top.y + 10.0), Align2::CENTER_CENTER, &Txt::new(tr("Drag a block here, or press one"), 17.0).weight(weight::SEMIBOLD), w);
        widgets::text_truncated(&p, pos2(sight.center().x, top.y + 36.0), Align2::CENTER_CENTER, &Txt::new(tr("Or start with one of these"), 13.0).color(theme::fg_3()), w);
        for (i, ((title, _, flow), g)) in all.into_iter().zip(texts).enumerate() {
            let r = Rect::from_min_size(top + vec2((i % columns) as f32 * (each + gap), 64.0 + (i / columns) as f32 * (h + gap)), vec2(each, h));
            let id = Id::unique(("play-ready", i));
            let resp = ui.interact(r, id, Sense::click());
            widgets::note_control(ui.ctx(), title, r, true);
            let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
            widgets::frame(&p, r, 16.0, theme::mix(theme::ink_800(), theme::ink_700(), hover * 0.7));
            let tiles = [(draw::start_glyph(&flow.start), Tint::Accent), (flow.steps.first().map_or(icons::MAGIC_WAND, draw::step_glyph), Tint::Plain)];
            for (n, (glyph, tint)) in tiles.into_iter().enumerate() {
                draw::tile(&p, Rect::from_min_size(r.min + vec2(14.0 + n as f32 * 38.0, 14.0), vec2(32.0, 32.0)), glyph, tint);
            }
            p.galley(r.min + vec2(14.0, 58.0), g, theme::fg());
            if resp.clicked() {
                self.mark();
                let key = self.doc.add(None, [0.0, 0.0], Drawn::of(&flow));
                let start = self.doc.stack(key).map_or(key, Stack::head);
                (self.sel, self.focus) = (Some(start), Some(start));
                self.stamp += 1;
                self.view = Some(View { at: -(sight.min + vec2(28.0, 24.0 + TOP) - self.origin), zoom: 1.0 });
                if let Some(field) = palette::start_asks(&flow.start) {
                    self.open(start, Of::Start(field), !resp.clicked_by(PointerButton::Primary));
                }
                self.touch(now);
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
        }
    }

    /// The small bar: back, again, the zoom, everything in sight, a try of what is chosen.
    pub(super) fn bar(&mut self, ui: &mut Ui, cx: &Cx, area: Rect, sight: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        let only = match self.doc.stacks.as_slice() {
            [one] => Some(one),
            _ => None,
        };
        let chosen = self.sel.and_then(|k| self.doc.stack_of(k)).or(only).filter(|s| s.mine.is_none()).map(|s| self.flow_of(s).map(|_| s.key));
        let able = chosen.and_then(Result::ok);
        let try_b = Button::new(tr("Try it now")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).enabled(able.is_some()).id_salt("play-try");
        let try_w = try_b.desired_width(ui);
        let w = 8.0 + 72.0 + 13.0 + 156.0 + 13.0 + try_w + 8.0;
        let r = Rect::from_min_size(pos2(area.right() - 14.0 - w, area.bottom() - 14.0 - BAR), vec2(w, BAR));
        ui.interact(r, Id::unique("play-bar"), Sense::click_and_drag());
        let p = ui.painter().clone();
        orbiters_ui::surface::cover(&p, r, BAR * 0.5, theme::ink_800());
        p.rect_stroke(r, theme::radius(BAR * 0.5), theme::hairline(), egui::StrokeKind::Inside);
        let rule = |x: f32| {
            p.vline(x + 6.5, (r.center().y - 9.0)..=(r.center().y + 9.0), Stroke::new(1.0, theme::white(0.1)));
        };
        let mut x = r.left() + 8.0;
        for (n, glyph, label, able) in [(0, icons::ARROW_U_UP_LEFT, tr("Undo"), !self.undo.is_empty()), (1, icons::ARROW_U_UP_RIGHT, tr("Redo"), !self.redo.is_empty())] {
            let at = Rect::from_min_size(pos2(x, r.center().y - 18.0), vec2(36.0, 36.0));
            x += 36.0;
            let mut bu = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("play-back", n)));
            if !able {
                bu.disable();
            }
            if widgets::activated(&IconButton::new(glyph, label).size(36.0, 16.0).id_salt(("play-back", n)).show_at(&mut bu, at)) && able {
                self.step_back(cx, n == 1, now);
            }
        }
        rule(x);
        x += 13.0;
        for (n, glyph, label) in [(0, icons::MINUS, tr("Smaller")), (1, "", ""), (2, icons::PLUS, tr("Larger")), (3, icons::CORNERS_OUT, tr("Show everything"))] {
            let w = if n == 1 { 48.0 } else { 36.0 };
            let at = Rect::from_min_size(pos2(x, r.center().y - 18.0), vec2(w, 36.0));
            x += w;
            if n == 1 {
                let resp = ui.interact(at, Id::unique("play-hundred"), Sense::click());
                let zoom = self.view.map_or(1.0, |v| v.zoom);
                let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
                let says = format!("{}%", (zoom * 100.0).round() as i32); // i18n: not shown (a number)
                widgets::text(&p, at.center(), Align2::CENTER_CENTER, &Txt::new(&says, 12.5).weight(weight::MEDIUM).color(theme::mix(theme::fg_2(), theme::fg(), hover)));
                if widgets::activated(&resp) {
                    self.zoom_by(&ctx, 0.0, sight);
                }
                resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Back to 100%"));
            } else if widgets::activated(&IconButton::new(glyph, label).size(36.0, 16.0).id_salt(("play-zoom", n)).show_at(ui, at)) {
                match n {
                    0 => self.zoom_by(&ctx, 0.8, sight),
                    2 => self.zoom_by(&ctx, 1.25, sight),
                    _ => self.fit(ui, sight),
                }
            }
        }
        rule(x);
        let at = Rect::from_min_size(pos2(r.right() - 8.0 - try_w, r.center().y - 16.0), vec2(try_w, 32.0));
        let resp = try_b.show_at(ui, at);
        if able.is_none() {
            let why = chosen.and_then(Result::err).unwrap_or_else(|| tr("Choose a flow to try it"));
            ui.interact(at, Id::unique("play-try-not"), Sense::hover()).on_hover_text(why);
        }
        if let (true, Some(key)) = (widgets::activated_fresh(&resp), able) {
            self.try_it(cx, key);
        }
    }

    /// Tries a stack as it is drawn, and shows how that went.
    pub(super) fn try_it(&mut self, cx: &Cx, key: Key) {
        let Some(flow) = self.doc.stack(key).and_then(|s| self.flow_of(s).ok()) else { return };
        self.token = crate::controller::unix_ms().max(self.token + 1);
        self.tried.insert(key, self.token);
        cx.ctl.automations(Command::Try { flow: Box::new(flow), token: self.token });
        self.open(key, Of::Flow, false);
    }

    /// The card beside a block, and the one that goes back into its own.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cards(&mut self, ui: &Ui, cx: &Cx, cam: &Cam, area: Rect, sight: Rect, now: f64, acts: &mut Vec<Act>) {
        if let Some(mut card) = self.closing.take() {
            if self.card_shown(ui, cx, cam, area, sight, &mut card) {
                self.closing = Some(card);
            }
        }
        if let Some(mut card) = self.card.take() {
            let stays = self.card_shown(ui, cx, cam, area, sight, &mut card);
            acts.extend(card.wants.take().map(|w| Act::Does(card.key, w)));
            self.card = Some(card);
            self.write_back(now);
            if !stays {
                self.close();
            }
        }
    }

    /// One card. Whether it stays.
    fn card_shown(&mut self, ui: &Ui, cx: &Cx, cam: &Cam, area: Rect, sight: Rect, card: &mut Card) -> bool {
        let ctx = ui.ctx().clone();
        let Some(stack) = self.doc.stack_of(card.key) else { return false };
        let (key, at, of) = (stack.key, cam.screen(pos2(stack.at[0], stack.at[1])), stack.of);
        let z = cam.view.zoom;
        // The value it changes, or the stack's name.
        let anchor = match card.of {
            Of::Mine if self.doc.block(card.key).is_some() => {
                let laid = self.laid(ui, key, None);
                let Some(l) = laid.of(card.key) else { return false };
                Rect::from_min_size(at + l.rect.min.to_vec2() * z, vec2(l.rect.width(), l.head) * z)
            }
            Of::Flow | Of::Mine => {
                let h = 46.0 * z.clamp(0.72, 1.1);
                Rect::from_min_size(at - vec2(0.0, h), vec2(W * z, h - 6.0))
            }
            Of::Start(f) | Of::Step(f) => {
                let laid = self.laid(ui, key, None);
                let Some(l) = laid.of(card.key) else { return false };
                let line = Rect::from_min_size(at + l.rect.min.to_vec2() * z, vec2(l.rect.width(), l.head) * z);
                l.pieces.iter().find(|p| p.field == Some(f)).map_or(line, |p| Rect::from_min_size(line.min + p.rect.min.to_vec2() * z, p.rect.size() * z))
            }
        };
        let id = Id::unique(("play-card", card.serial));
        let width = CARD.min(sight.width());
        let high = ctx.data(|d| d.get_temp::<f32>(id.with("h"))).unwrap_or(180.0).min(area.height() - 24.0);
        let h = anim::spring(&ctx, id.with("spring"), [high], Spring::SNAPPY)[0].max(60.0);
        let size = vec2(width, h);
        // Under it where there is room, else over it, else beside the stack; never past the surface.
        let most = (sight.right() - width).max(sight.left());
        let x = (anchor.left() - 16.0).clamp(sight.left(), most);
        let base = if anchor.bottom() + 8.0 + h <= area.bottom() - 12.0 {
            Rect::from_min_size(pos2(x, anchor.bottom() + 8.0), size)
        } else if anchor.top() - 8.0 - h >= area.top() + 8.0 {
            Rect::from_min_size(pos2(x, anchor.top() - 8.0 - h), size)
        } else {
            let beside = at.x + W * z + 10.0;
            let x = if beside <= most { beside } else { (at.x - 10.0 - width).clamp(sight.left(), most) };
            let low = (area.bottom() - 12.0 - h).max(area.top() + 12.0);
            Rect::from_min_size(pos2(x, (anchor.top() - 20.0).clamp(area.top() + 12.0, low)), size)
        };
        let pop = popup::popover(&ctx, id, anchor.intersect(area), base, !card.closing);
        if pop.gone {
            return false;
        }
        let rect = pop.rect;
        let mut done = false;
        let asks = card.of;
        ctx.data_mut(|d| d.remove::<Id>(Id::new(UNNAMED)));
        let shown = orbiters_ui::front::area(&ctx, id, Order::Foreground, false).fixed_pos(rect.min).interactable(!card.closing).show(&ctx, |ui| {
            ui.set_min_size(rect.size());
            ui.multiply_opacity(pop.opacity);
            if card.closing {
                ui.disable();
            }
            let painter = ui.painter().clone();
            widgets::panel(&painter, rect, 18.0);
            let mut iu = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 0.0))).id_salt("play-card-in"));
            iu.set_clip_rect(rect.shrink(1.0));
            let out = egui::ScrollArea::vertical().id_salt("play-card").auto_shrink([false, true]).max_height(rect.height()).show(&mut iu, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.add_space(16.0);
                match card.of {
                    Of::Start(f) => done = card.editor.card_value(ui, cx, true, f),
                    Of::Step(f) => {
                        let before = card.editor.checks_held();
                        let settled = card.editor.card_value(ui, cx, false, f);
                        if settled && f == Field::More && card.editor.checks_held() > before {
                            // The check chosen is asked for its own value next.
                            card.of = Of::Step(Field::Check(before));
                        } else {
                            done = settled;
                        }
                        self.card_note(ui, card, of);
                    }
                    Of::Mine => done = self.mine_card(ui, card),
                    Of::Flow => {
                        let old = match of {
                            Some(Own::Rule(id)) => Some(Old::Rule(id)),
                            Some(Own::Watch(id)) => Some(Old::Watch(id)),
                            _ => None,
                        };
                        card.editor.card_flow(ui, cx, old, self.tried.get(&key).copied());
                    }
                }
                ui.add_space(16.0);
            });
            ctx.data_mut(|d| d.insert_temp(id.with("h"), out.content_size.y));
        });
        // The press that chose the block in the palette is not one beside the card it opened.
        let shown_before = std::mem::replace(&mut card.shown, card.of == asks);
        if let Some(name) = ctx.data(|d| d.get_temp::<Id>(Id::new(UNNAMED))).filter(|_| !shown_before && !card.closing) {
            ctx.memory_mut(|m| m.request_focus(name));
        }
        card.closing || !(done || shown_before && shown.response.clicked_elsewhere() && !popup::any_open(&ctx))
    }

    /// Under a step's values: whether it asks first, and who else sees it.
    fn card_note(&self, ui: &mut Ui, card: &Card, of: Option<Own>) {
        let Some(step) = card.editor.flow.steps.first() else { return };
        let flow = of.and_then(|o| self.based.get(&o)).unwrap_or(&card.editor.flow);
        let Some((glyph, says)) = step_note(flow, step) else { return };
        ui.add_space(12.0);
        let g = ui.painter().layout_job(Txt::new(says, 12.5).color(theme::fg_3()).line_height(17.0).job(ui.available_width() - 22.0));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
        widgets::icon(ui.painter(), pos2(r.left() + 7.0, r.top() + 8.5), glyph, 13.0, theme::fg_3());
        ui.painter().galley(r.min + vec2(22.0, 0.0), g, theme::fg_3());
    }
}

/// "Running, round 2", "Waits until 18:02".
fn runs(ctx: &egui::Context, run: &Running, now_s: i64) -> String {
    let round = run.rounds.last().map(|(_, n)| *n).filter(|n| *n > 0);
    match (run.until.filter(|u| *u > now_s + 2), round) {
        (Some(until), _) => {
            crate::pages::frame_in(ctx, (until - now_s) as f64);
            tr!("Waits until {time}", time = crate::words::local_clock(until.max(0) as u64))
        }
        (None, Some(n)) => tr_n("Running, round {count}", "Running, round {count}", u64::from(n)),
        (None, None) => tr("Running").into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pill {
    Quiet,
    Go,
    Stop,
}

pub(super) fn pill_width(ui: &Ui, label: &str, glyph: bool, h: f32) -> f32 {
    widgets::text_size(ui, &Txt::new(label, letters(12.0, h)).weight(weight::SEMIBOLD)).x + (22.0 + if glyph { 16.0 } else { 0.0 }) * h
}

/// A small button over a stack, as large as the stack is seen.
#[allow(clippy::too_many_arguments)]
pub(super) fn pill(ui: &mut Ui, id: Id, r: Rect, label: &str, glyph: Option<&str>, kind: Pill, able: bool, h: f32) -> bool {
    let resp = ui.interact(r, id, if able { Sense::click() } else { Sense::hover() });
    widgets::note_control(ui.ctx(), label, r, able);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), able && (resp.hovered() || resp.has_focus()), Spring::SNAPPY).clamp(0.0, 1.0);
    let (ground, lit, ink) = match kind {
        Pill::Quiet => (theme::ink_700(), theme::ink_600(), theme::fg()),
        Pill::Go => (theme::accent(), theme::accent_hover(), theme::on_accent()),
        // (There a danger is told by its box, which has to be seen to be of its colour.)
        Pill::Stop if orbiters_ui::retro::on() => (theme::alpha(theme::DANGER, 0.15), theme::alpha(theme::DANGER, 0.25), theme::DANGER),
        Pill::Stop => (theme::mix(theme::ink_900(), theme::DANGER, 0.22), theme::mix(theme::ink_900(), theme::DANGER, 0.36), theme::DANGER),
    };
    let mut p = ui.painter().clone();
    if !able {
        p.multiply_opacity(0.4);
    }
    p.rect_filled(r, theme::radius(r.height() * 0.5), theme::mix(ground, lit, hover));
    let mut c = r.center();
    if let Some(glyph) = glyph {
        widgets::icon(&p, pos2(r.left() + 15.0 * h, c.y), glyph, 11.0 * h, ink);
        c.x += 8.0 * h;
    }
    widgets::text(&p, c, Align2::CENTER_CENTER, &Txt::new(label, letters(12.0, h)).weight(weight::SEMIBOLD).color(ink));
    let pressed = able && widgets::activated_fresh(&resp);
    if able {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    pressed
}

/// A switch as large as the stack is seen. Whether it was pressed.
fn switch(ui: &mut Ui, id: Id, r: Rect, on: bool, able: bool) -> bool {
    let resp = ui.interact(r.expand(3.0), id, if able { Sense::click() } else { Sense::hover() });
    widgets::note_control(ui.ctx(), if on { tr("Turn off") } else { tr("Turn on") }, r, able);
    let k = anim::toggle(ui.ctx(), id.with("k"), on, Spring::BOUNCY);
    let mut p = ui.painter().clone();
    if !able {
        p.multiply_opacity(0.4);
    }
    if orbiters_ui::retro::on() {
        orbiters_ui::retro::switch(&p, r, k.clamp(0.0, 1.0), k.clamp(0.0, 1.0), resp.hovered());
    } else {
        p.rect_filled(r, theme::radius(r.height() * 0.5), theme::mix(theme::ink_600(), theme::accent(), k.clamp(0.0, 1.0)));
        let x = r.left() + r.height() * 0.5 + k * (r.width() - r.height());
        p.circle_filled(pos2(x, r.center().y), r.height() * 0.36, Color32::WHITE);
    }
    if resp.has_focus() {
        p.rect_stroke(r.expand(2.5), theme::radius(r.height()), Stroke::new(1.5, theme::white(0.6)), egui::StrokeKind::Inside);
    }
    let pressed = able && widgets::activated_fresh(&resp);
    if able {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    pressed
}

fn flow_menu(whole: bool, store: bool) -> Vec<(u8, &'static str, &'static str)> {
    let mut all = vec![(0, tr("Name and history"), icons::PENCIL_SIMPLE)];
    if whole {
        all.push((1, tr("Try it now"), icons::PLAY));
    }
    all.extend([(2, tr("Duplicate"), icons::COPY), (5, tr("Share…"), icons::PAPER_PLANE_TILT)]);
    if store {
        all.push((6, tr("Publish in the store…"), icons::STOREFRONT));
    }
    all.extend([(4, tr("Save to a file…"), icons::FLOPPY_DISK), (3, tr("Delete the flow"), icons::TRASH)]);
    all
}

/// The questions that wait for a yes, what runs for a while and what a friend has just shared, over the surface.
#[allow(clippy::too_many_arguments)]
pub(super) fn asks(ui: &mut Ui, launcher: &mut launcher::State, cx: &Cx, sight: Rect, now_s: i64, auto_invite: Option<&AutoInviteStatus>, arrived: Option<&Automations>, todo: &mut Vec<Do>) {
    let status = &cx.snap.automations;
    let asks: Vec<&Ask> = status.asks.iter().filter(|a| a.until > now_s).collect();
    let arrived = arrived.and_then(|a| Some((a.latest, a.newest.as_ref()?)));
    if asks.is_empty() && auto_invite.is_none() && arrived.is_none() {
        return;
    }
    let w = sight.width().min(640.0);
    let at = Rect::from_min_size(pos2(sight.center().x - w * 0.5, sight.top() + 4.0), vec2(w, 10.0));
    let ground = ui.painter().add(egui::Shape::Noop);
    let id = Id::unique("play-asks");
    // What lies under it is not pressed through it.
    let high = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    ui.interact(at.with_max_y(at.top() + high), id, Sense::click_and_drag());
    let mut au = ui.new_child(UiBuilder::new().max_rect(at.shrink2(vec2(16.0, 0.0))).id_salt("play-asks"));
    au.spacing_mut().item_spacing = vec2(0.0, 0.0);
    au.add_space(12.0);
    for (n, ask) in asks.iter().enumerate() {
        waiting(&mut au, launcher, status, ask, n > 0, todo);
        crate::pages::frame_in(ui.ctx(), (ask.until - now_s) as f64);
    }
    if let Some(running) = auto_invite {
        au.add_space(if asks.is_empty() { 0.0 } else { 10.0 });
        crate::social_notice_ui::auto_invite_banner(&mut au, cx.ctl, running);
    }
    if let Some((grant, newest)) = arrived {
        au.add_space(if asks.is_empty() && auto_invite.is_none() { 0.0 } else { 10.0 });
        arrival(&mut au, grant, newest, todo);
    }
    au.add_space(12.0);
    let r = at.with_max_y(au.min_rect().bottom());
    ui.ctx().data_mut(|d| d.insert_temp(id, r.height()));
    orbiters_ui::surface::cover_at(ui.painter(), ground, r, 20.0, theme::surface_strong());
}

/// "Pixel Fox shared “Karaoke night” with you": looked at now, or left on the list.
fn arrival(ui: &mut Ui, grant: u64, newest: &Newest, todo: &mut Vec<Do>) {
    let look = Button::new(tr("Take a look")).variant(Variant::Primary).id_salt("automation-arrived-look");
    let later = Button::new(tr("Not now")).variant(Variant::Secondary).id_salt("automation-arrived-later");
    let (look_w, later_w) = (look.desired_width(ui), later.desired_width(ui));
    let room = ui.available_width() - look_w - 8.0 - later_w - 16.0 - 54.0;
    let says = match newest.title.as_str() {
        "" => orbiters_i18n::tr!("{name} shared an automation with you", name = newest.by),
        title => orbiters_i18n::tr!("{name} shared “{title}” with you", name = newest.by, title = title),
    };
    let g = ui.painter().layout_job(Txt::new(says, 14.5).weight(weight::SEMIBOLD).line_height(20.0).job(room));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (g.size().y + 24.0).max(44.0)), Sense::hover());
    let tile = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(40.0, 40.0));
    draw::tile(ui.painter(), tile, icons::PAPER_PLANE_TILT, draw::Tint::Accent);
    let look_r = Rect::from_min_size(pos2(r.right() - look_w, r.center().y - 20.0), vec2(look_w, 40.0));
    let later_r = Rect::from_min_size(pos2(look_r.left() - 8.0 - later_w, look_r.top()), vec2(later_w, 40.0));
    let top = pos2(r.left() + 54.0, r.center().y - (g.size().y + 22.0) * 0.5);
    let under = top + vec2(0.0, g.size().y + 12.0);
    ui.painter().galley(top, g, theme::fg());
    widgets::text_truncated(ui.painter(), under, Align2::LEFT_CENTER, &Txt::new(tr("Nothing is added before you have seen it"), 12.5).color(theme::fg_3()), room);
    if widgets::activated_fresh(&look.show_at(ui, look_r)) {
        todo.push(Do::LookAt { item: newest.item, grant, at: tile });
    }
    if widgets::activated_fresh(&later.show_at(ui, later_r)) {
        todo.push(Do::NotNow(grant));
    }
}
