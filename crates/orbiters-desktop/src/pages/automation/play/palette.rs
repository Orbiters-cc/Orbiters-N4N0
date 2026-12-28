//! The palette beside the surface: every block there is, by what it is for, and a search. A press puts one after what is chosen, a
//! drag anywhere. Folded, it is its pictures alone; it opens by itself while something is searched.

use super::super::draw::{self, Tint};
use super::super::editor::{capital, start_choices, step_choices, Choice, Field};
use super::surface::Act;
use super::{mine, Cam, Drag, Play};
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::flows::mine::Mine;
use orbiters_n4n0_core::flows::walk::{How, MINUTES};
use orbiters_n4n0_core::flows::{Start, Step, Who};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::popup;
use orbiters_ui::widgets::{self, IconButton};
use orbiters_ui::icons;

pub(super) const WIDE: f32 = 216.0;
pub(super) const NARROW: f32 = 60.0;
const ROW: f32 = 40.0;
const NAME: f32 = 28.0;
const TOP: f32 = 56.0;
const SIDES: f32 = 44.0;

/// A block of the palette.
#[derive(Clone)]
pub(super) enum Thing {
    Start(Start),
    Step(Step),
}

/// A block of the palette, as it stands there.
struct Offer {
    group: &'static str,
    glyph: &'static str,
    label: String,
    thing: Thing,
    /// The block of the person's own that it is.
    mine: Option<String>,
}

impl Offer {
    fn of((c, thing): (Choice, Thing)) -> Offer {
        Offer { group: c.group, glyph: c.glyph, label: capital(c.label), thing, mine: None }
    }
}

/// The value a start still needs, asked for as it is put down.
pub(super) fn start_asks(start: &Start) -> Option<Field> {
    match start {
        Start::Friend { contains: Some(words), .. } if words.is_empty() => Some(Field::State),
        Start::At { .. } => Some(Field::Time),
        Start::Every { .. } => Some(Field::Every),
        Start::MyStatus { .. } => Some(Field::State),
        Start::Parameter { .. } | Start::Asked { .. } | Start::Midi { .. } | Start::Osc { .. } => Some(Field::Value),
        Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Pose { .. } | Start::Said { .. } => Some(Field::Value),
        _ => None,
    }
}

/// The same of a step: what is told, and which sound, is well as it is.
pub(super) fn step_asks(step: &Step) -> Option<Field> {
    match step {
        Step::Tell { .. } | Step::Sound { .. } | Step::SoundFile { .. } | Step::Invite | Step::Picture | Step::StatusAsked | Step::Close | Step::Stop | Step::Home { .. } | Step::Group { .. } => None,
        Step::Loop { how: How::Times { .. }, .. } => Some(Field::Times),
        Step::Loop { .. } | Step::If { .. } => Some(Field::More),
        _ => Some(Field::Value),
    }
}

fn pieces(cx: &Cx, mine: &[Mine]) -> (Vec<Offer>, usize) {
    let (all, starts) = blocks(&super::super::default_who(cx.snap), cx.snap.automations.chatgpt.allowed);
    let own_blocks = mine.iter().map(|m| {
        let step = m.step();
        Offer { group: tr("My blocks"), glyph: draw::step_glyph(&step), label: m.name.clone(), thing: Thing::Step(step), mine: Some(m.id.clone()) }
    });
    let mut all: Vec<Offer> = all.into_iter().map(Offer::of).collect();
    all.splice(starts..starts, own_blocks);
    (all, starts)
}

/// Every block there is but the person's own, and how many of them start a flow (those come first).
pub(super) fn blocks(who: &Who, chatgpt: bool) -> (Vec<(Choice, Thing)>, usize) {
    let mut all: Vec<(Choice, Thing)> = start_choices(who, chatgpt).into_iter().map(|(c, s)| (c, Thing::Start(s))).collect();
    let starts = all.len();
    let (repeat, decide) = (tr("Repeat"), tr("Conditions and waits"));
    let own = |group: &'static str, label: &'static str, step: Step| (Choice { group, glyph: draw::step_glyph(&step), label }, Thing::Step(step));
    let (until, wait): (Vec<_>, Vec<_>) = step_choices(&Start::InviteRequest { who: Who::Anyone }, chatgpt).into_iter().partition(|(_, s)| !matches!(s, Step::Wait { .. } | Step::Until { .. }));
    all.extend([
        own(repeat, tr("Repeat a number of times"), Step::Loop { how: How::Times { times: 3 }, steps: Vec::new() }),
        own(repeat, tr("Repeat until…"), Step::Loop { how: How::Until { checks: Vec::new(), minutes: MINUTES }, steps: Vec::new() }),
        own(repeat, tr("Repeat while…"), Step::Loop { how: How::While { checks: Vec::new(), minutes: MINUTES }, steps: Vec::new() }),
        own(repeat, tr("Stop repeating"), Step::Stop),
        own(decide, tr("Only if…"), Step::If { only_if: Vec::new(), steps: Vec::new(), otherwise: Vec::new() }),
    ]);
    all.extend(wait.into_iter().map(|(c, s)| (Choice { group: decide, ..c }, Thing::Step(s))));
    all.extend(until.into_iter().map(|(c, s)| (c, Thing::Step(s))));
    (all, starts)
}

fn tint(thing: &Thing) -> Tint {
    match thing {
        Thing::Start(_) => Tint::Accent,
        Thing::Step(s) => draw::step_tint(s),
    }
}

impl Play {
    /// How wide the palette is now.
    pub(super) fn palette_width(&self, ctx: &egui::Context) -> f32 {
        let wide = !self.folded || self.find || !self.search.is_empty() || self.place.is_some() || self.begun;
        anim::value(ctx, Id::unique("play-palette-w"), if wide { WIDE } else { NARROW }, Spring::EXPAND)
    }

    /// The palette in `at`. `area`: what of the surface is in sight.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn palette(&mut self, ui: &mut Ui, cx: &Cx, at: Rect, cam: &Cam, area: Rect, now: f64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let wide = ((at.width() - NARROW) / (WIDE - NARROW)).clamp(0.0, 1.0);
        // What lies under it is not pressed through it.
        ui.interact(at, Id::unique("play-palette"), Sense::click_and_drag());
        let p = ui.painter().clone();
        let pane = orbiters_ui::glass::pane_over(&p, Id::unique("play-palette-glass"), at, 20.0, theme::ink_800());
        if pane.is_glass() {
            pane.outline(&p, at, theme::squircle(20.0));
        }
        let _words = theme::wear(&pane.tokens());
        let mut pu = ui.new_child(UiBuilder::new().max_rect(at).id_salt("play-palette"));
        pu.set_clip_rect(at.intersect(ui.clip_rect()));
        pu.spacing_mut().item_spacing = vec2(0.0, 0.0);

        let fold = Rect::from_center_size(pos2(at.right() - 28.0, at.top() + 28.0), vec2(36.0, 36.0));
        if wide > 0.5 {
            let field = Rect::from_min_max(pos2(at.left() + 10.0, at.top() + 9.0), pos2(fold.left() - 4.0, at.top() + 47.0));
            let mut fu = pu.new_child(UiBuilder::new().max_rect(field).id_salt("play-find"));
            fu.multiply_opacity(((wide - 0.5) * 2.0).clamp(0.0, 1.0));
            let resp = widgets::search_field(&mut fu, "play-find", &mut self.search, tr("Find a block"), field.width());
            if std::mem::take(&mut self.find) {
                resp.request_focus();
            }
            if resp.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.search.clear();
            }
            if resp.lost_focus() && !self.search.trim().is_empty() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                let (all, starts) = pieces(cx, self.own_blocks());
                let upto = if self.begun { starts } else { all.len() };
                if let Some(Offer { thing, .. }) = all.into_iter().take(upto).find(|o| self.finds(o)) {
                    self.search.clear();
                    self.choose(&pu, thing, cam, area, now);
                    self.focus = self.sel.filter(|_| self.card.is_none());
                    return;
                }
            }
        }
        let folded = self.folded;
        let label = if folded { tr("Show the blocks’ names") } else { tr("Show the blocks’ pictures alone") };
        if widgets::activated(&IconButton::new(icons::SIDEBAR_SIMPLE, label).size(36.0, 17.0).id_salt("play-fold").show_at(&mut pu, fold)) {
            self.folded = !folded;
            self.search.clear();
            (self.place, self.begun) = (None, false);
            self.changed = Some(now);
        }

        let (all, starts) = pieces(cx, self.own_blocks());
        // What starts a flow, or what it does: one of the two, but both where something is searched and where they are pictures.
        let side = self.starts.unwrap_or(self.doc.stacks.is_empty()) || self.begun;
        let both = (!self.search.trim().is_empty() && !self.begun) || (self.folded && wide < 0.5);
        let shown: Vec<usize> = (0..all.len()).filter(|i| (both || (*i < starts) == side) && self.finds(&all[*i])).collect();
        let sides = SIDES * (wide * 2.0 - 1.0).clamp(0.0, 1.0) * f32::from(self.search.trim().is_empty());
        if sides > SIDES - 0.5 {
            let r = Rect::from_min_size(pos2(at.left() + 10.0, at.top() + TOP - 2.0), vec2(WIDE - 20.0, 36.0));
            let mut su = pu.new_child(UiBuilder::new().max_rect(r).id_salt("play-sides"));
            let mut to = side;
            let options = [widgets::SegOption::new(true, tr_ctx("automation blocks", "When")), widgets::SegOption::new(false, tr_ctx("automation blocks", "Then"))];
            if widgets::segmented(&mut su, "play-side", &mut to, &options, true) {
                (self.starts, self.begun) = (Some(to), false);
            }
        }
        let list = Rect::from_min_max(pos2(at.left(), at.top() + TOP + sides), pos2(at.right(), at.bottom() - 6.0));
        let mut lu = pu.new_child(UiBuilder::new().max_rect(list).id_salt("play-blocks"));
        let mut chosen = None;
        egui::ScrollArea::vertical().id_salt("play-blocks").auto_shrink([false, false]).show(&mut lu, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if (self.place.is_some() || self.begun) && wide > 0.5 {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), NAME), Sense::hover());
                widgets::text_truncated(ui.painter(), pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(if self.begun { tr("Choose what starts it") } else { tr("Choose what goes there") }, 12.5).weight(weight::SEMIBOLD).color(theme::accent()), WIDE - 32.0);
            }
            if shown.is_empty() {
                ui.add_space(8.0);
                let g = ui.painter().layout_job(Txt::new(tr("No block by that name"), 12.5).color(theme::fg_3()).job(WIDE - 32.0));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                ui.painter().galley(pos2(r.left() + 16.0, r.top()), g, theme::fg_3());
            }
            let mut group = "";
            for (n, i) in shown.iter().copied().enumerate() {
                let choice = &all[i];
                let thing = &choice.thing;
                if choice.group != group {
                    group = choice.group;
                    // Folded, a little room tells the groups apart.
                    let h = NAME * wide + 10.0 * (1.0 - wide) * f32::from(n > 0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    if wide > 0.3 {
                        let mut p = ui.painter().clone();
                        p.multiply_opacity(((wide - 0.3) / 0.7).clamp(0.0, 1.0));
                        widgets::text_truncated(&p, pos2(r.left() + 16.0, r.bottom() - 11.0), Align2::LEFT_CENTER, &Txt::new(group, 12.0).color(theme::fg_3()), WIDE - 30.0);
                    }
                }
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                // (One of the person's own keeps its place in what is pressed when another one goes.)
                let id = match &choice.mine { Some(own) => Id::unique(("play-piece", own)), None => Id::unique(("play-piece", choice.group, &choice.label)) };
                let resp = ui.interact(r, id, Sense::click_and_drag());
                let name = &choice.label;
                widgets::note_control(&ctx, name, r, true);
                let hover = anim::toggle(&ctx, id.with("hover"), (resp.hovered() || resp.has_focus()) && self.drag.is_none(), Spring::SNAPPY);
                let p = ui.painter();
                let ground = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 1.0), pos2(at.right() - 8.0, r.bottom() - 1.0));
                if hover > 0.01 {
                    widgets::frame(p, ground, 12.0, theme::white(0.06 * hover));
                }
                let tile = Rect::from_center_size(pos2(r.left() + 14.0 + 16.0, r.center().y), vec2(28.0, 28.0));
                draw::tile(p, tile, choice.glyph, tint(thing));
                if wide > 0.3 {
                    let mut p = p.clone();
                    p.multiply_opacity(((wide - 0.3) / 0.7).clamp(0.0, 1.0));
                    let room = WIDE - 14.0 - 32.0 - 10.0 - 14.0;
                    let mut job = Txt::new(name, 13.0).weight(weight::MEDIUM).line_height(16.0).job(room);
                    job.wrap.max_rows = 2;
                    let g = p.layout_job(job);
                    p.galley(pos2(tile.right() + 10.0, r.center().y - g.size().y * 0.5), g, theme::fg());
                }
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.drag_out(thing.clone(), now);
                } else if resp.clicked() {
                    chosen = Some((thing.clone(), !resp.clicked_by(egui::PointerButton::Primary)));
                }
                if let Some(own) = &choice.mine {
                    let picked = popup::context_menu(ui, &resp, "play-piece-menu", mine::menu, mine::item);
                    self.picked(picked.map(|p| p.0), own, r, acts);
                }
                let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
                if wide < 0.5 {
                    resp.on_hover_text(name);
                }
            }
            // How one's own are made, as long as there are none.
            if !side && !both && self.own_blocks().is_empty() && self.place.is_none() && wide > 0.9 {
                ui.add_space(14.0);
                let g = ui.painter().layout_job(Txt::new(tr("Right-click a block in a flow to make one of your own from it and those after it."), 12.5).color(theme::fg_3()).line_height(17.0).job(WIDE - 32.0));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                ui.painter().galley(pos2(r.left() + 16.0, r.top()), g, theme::fg_3());
            }
            ui.add_space(10.0);
        });
        if let Some((thing, by_key)) = chosen {
            self.search.clear();
            self.choose(ui, thing, cam, area, now);
            if by_key && self.card.is_none() {
                self.focus = self.sel;
            }
        }
    }

    fn finds(&self, c: &Offer) -> bool {
        let words = self.search.trim().to_lowercase();
        words.is_empty() || words.split_whitespace().all(|w| c.label.to_lowercase().contains(w) || c.group.to_lowercase().contains(w))
    }

    /// A block taken out of the palette by the pointer.
    fn drag_out(&mut self, thing: Thing, _now: f64) {
        let before = self.doc.stacks.clone();
        let (blocks, start) = match thing {
            Thing::Start(start) => (Vec::new(), Some((self.doc.key(), start))),
            Thing::Step(step) => (vec![self.doc.made(step)], None),
        };
        self.close();
        (self.place, self.begun) = (None, false);
        self.drag = Some(Drag { blocks, start, stack: None, grab: vec2(40.0, 24.0), before, spot: None, onto: None });
    }
}
