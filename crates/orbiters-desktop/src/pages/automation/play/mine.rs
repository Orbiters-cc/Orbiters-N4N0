//! Blocks of the person's own on the playground (batch 1239): made of blocks that lie there, one line in every flow that uses them, opened
//! as a stack of their own. What is changed in one there waits for Update, which says beforehand how many flows it changes; the service
//! changes them all at once (`controller/flows_mine.rs`).

use super::super::editor::{clip, writes};
use super::around::{pill, pill_width, Pill};
use super::layout::W;
use super::surface::{letters, Act};
use super::*;
use egui::{Align2, CursorIcon, PointerButton, Sense, UiBuilder};
use orbiters_i18n::{tr_ctx, tr_n};
use orbiters_n4n0_core::flows::mine::{self, Mine};
use orbiters_n4n0_core::flows::NAME_MOST;
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{icons, theme};

/// What was pressed in the card of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wants {
    Open,
    Apart,
}

/// One that is asked about before it goes.
pub(super) struct Going {
    id: String,
    name: String,
    /// In how many flows it is.
    flows: usize,
    from: Rect,
    serial: u64,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// "In 3 flows".
fn in_flows(n: usize) -> String {
    if n == 0 { tr("In no flow yet").into() } else { tr_n("In {count} flow", "In {count} flows", n as u64) }
}

impl Play {
    /// The person's own blocks as they are here: what was sent and not answered yet is already so.
    pub(super) fn own_blocks(&self) -> &[Mine] {
        &self.mine
    }

    pub(super) fn own_block(&self, id: &str) -> Option<&Mine> {
        self.mine.iter().find(|m| m.id == id)
    }

    /// Follows the service's list: one changed is changed wherever it is drawn, one gone leaves its blocks there.
    pub(super) fn follow_mine(&mut self, all: &[Mine], now: f64) {
        self.fresh.retain(|id, (m, at)| now - *at < ANSWERS && match m {
            Some(m) => !all.contains(m),
            None => all.iter().any(|a| a.id == *id),
        });
        let mut next: Vec<Mine> = all.iter().filter(|m| !self.fresh.contains_key(&m.id)).cloned().collect();
        next.extend(self.fresh.values().filter_map(|(m, _)| m.clone()));
        // One on its way is already so in the others that hold it.
        for (one, _) in self.fresh.values() {
            if let Some(one) = one {
                next.iter_mut().filter(|m| m.id != one.id).for_each(|m| drop(mine::put(&mut m.steps, one)));
            }
        }
        // (In the order they were made; those on their way last.)
        let place = |m: &Mine| all.iter().position(|a| a.id == m.id).unwrap_or(usize::MAX);
        next.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.name.cmp(&b.name)));
        if next == self.mine {
            return;
        }
        let before = std::mem::replace(&mut self.mine, next);
        // One that lies open is drawn anew, unless something in it waits for Update.
        for m in &self.mine {
            let was = before.iter().find(|b| b.id == m.id);
            let open = self.doc.stacks.iter().find(|s| s.mine.as_deref() == Some(&m.id));
            if let Some((key, true)) = open.map(|s| (s.key, was.is_some_and(|w| w != m && s.drawn().steps == w.steps))) {
                self.doc.redraw(key, Drawn { start: None, steps: m.steps.clone(), name: m.name.clone(), once: false, until: None, rest: 0 });
            }
        }
        self.doc.agree(&self.mine);
        for gone in before.iter().filter(|b| !self.mine.iter().any(|m| m.id == b.id)) {
            self.doc.stacks.retain(|s| s.mine.as_deref() != Some(&gone.id));
            self.doc.apart(&gone.id);
        }
        self.stamp += 1;
    }

    fn send_mine(&mut self, cx: &Cx, one: Mine, now: f64) {
        self.fresh.insert(one.id.clone(), (Some(one.clone()), now));
        cx.ctl.automations(Command::Mine { mine: one });
        self.follow_mine(&cx.snap.automations.mine, now);
    }

    /// In how many flows the block `id` is, as they are drawn or as they run.
    pub(super) fn flows_with(&self, id: &str) -> usize {
        let drawn = |s: &Stack| s.start.is_some() && mine::holds(&s.drawn().steps, id);
        self.doc.stacks.iter().filter(|s| drawn(s) || s.of.and_then(|o| self.based.get(&o)).is_some_and(|f| mine::uses(f, id))).count()
    }

    /// The blocks "Make one block" would take, `key` being pressed: those chosen together when it is among them, else it and all after it.
    pub(super) fn these(&self, key: Key) -> Option<(Spot, usize)> {
        if let Some((spot, n)) = self.chosen_together().filter(|(spot, n)| self.doc.spot_of(key).is_some_and(|s| (s.holder, s.other) == (spot.holder, spot.other) && (spot.at..spot.at + n).contains(&s.at))) {
            return Some((spot, n));
        }
        let spot = self.doc.spot_of(key)?;
        Some((spot, self.doc.list(spot.holder, spot.other)?.len() - spot.at))
    }

    /// The blocks chosen by Shift and a press: from which one, and how many; none when it is one alone.
    pub(super) fn chosen_together(&self) -> Option<(Spot, usize)> {
        let (from, to) = self.upto.filter(|(from, to)| self.sel == Some(*from) && from != to)?;
        let (a, b) = (self.doc.spot_of(from)?, self.doc.spot_of(to)?);
        ((a.holder, a.other) == (b.holder, b.other)).then(|| (Spot { at: a.at.min(b.at), ..a }, a.at.abs_diff(b.at) + 1))
    }

    /// Whether `key` is one of those chosen together.
    pub(super) fn is_among(&self, key: Key) -> bool {
        self.chosen_together().is_some_and(|(spot, n)| self.doc.list(spot.holder, spot.other).is_some_and(|l| l.iter().skip(spot.at).take(n).any(|b| b.key == key)))
    }

    /// Shift and a press: from the block chosen to this one, when both stand in the same list.
    pub(super) fn reach(&mut self, key: Key) {
        let same = self.sel.and_then(|s| Some((self.doc.spot_of(s)?, self.doc.spot_of(key)?))).is_some_and(|(a, b)| (a.holder, a.other) == (b.holder, b.other));
        match self.sel.filter(|_| same) {
            Some(from) => self.upto = Some((from, key)),
            None => (self.sel, self.upto) = (Some(key), None),
        }
        (self.place, self.begun) = (None, false);
        self.close();
    }

    /// Those chosen become one block of the person's own, named next.
    pub(super) fn make_one(&mut self, cx: &Cx, key: Key, now: f64) {
        let Some((spot, n)) = self.these(key) else { return };
        self.mark();
        let steps: Vec<Step> = self.doc.take_some(spot, n).iter().map(Block::whole).collect();
        let name = (1..).map(|n| orbiters_i18n::tr!("My block {number}", number = n)).find(|name| !self.mine.iter().any(|m| m.name == *name)).unwrap_or_default();
        let one = Mine { id: new_id(), name, steps };
        let block = self.doc.made(one.step());
        let key = block.key;
        self.doc.put(spot, vec![block]);
        self.made.push(one.id.clone());
        self.send_mine(cx, one, now);
        (self.sel, self.upto) = (Some(key), None);
        self.touch(now);
        self.open(key, Of::Mine, false);
    }

    /// Its own stack, beside where it was asked for; the one that lies there already is gone to.
    pub(super) fn open_mine(&mut self, ui: &Ui, id: &str, near: Option<Key>, sight: Rect, now: f64) {
        self.close();
        let there = self.doc.stacks.iter().find(|s| s.mine.as_deref() == Some(id)).map(|s| s.key);
        let key = match there {
            Some(key) => key,
            None => {
                let Some(one) = self.own_block(id).cloned().or_else(|| near.and_then(|k| self.doc.block(k)).and_then(|b| mine::held(std::slice::from_ref(&b.step)).into_iter().find(|m| m.id == id))) else { return };
                self.mark();
                let from = near.and_then(|k| self.doc.stack_of(k)).map(|s| pos2(s.at[0] + W + 44.0, s.at[1]));
                let from = from.or_else(|| self.view.map(|v| (v.at + (sight.min - self.origin) / v.zoom).to_pos2() + vec2(28.0, 28.0 + layout::TOP)));
                let key = self.doc.add(None, [0.0, 0.0], Drawn { start: None, steps: one.steps, name: one.name, once: false, until: None, rest: 0 });
                if let Some(s) = self.doc.stack_mut(key) {
                    s.mine = Some(id.into());
                }
                let size = self.laid(ui, key, None).size;
                let others = self.others(ui, Some(key));
                let at = layout::beside(from.unwrap_or_default(), size, &others);
                if let Some(s) = self.doc.stack_mut(key) {
                    s.at = [at.x, at.y];
                }
                self.touch(now);
                key
            }
        };
        let head = self.doc.stack(key).map_or(key, Stack::head);
        (self.sel, self.focus) = (Some(head), Some(head));
        self.reveal(ui, head, sight);
    }

    /// The blocks it holds in the place of this one block.
    fn put_back(&mut self, key: Key, now: f64) {
        let (Some(spot), Some(Step::Group { steps, .. })) = (self.doc.spot_of(key), self.doc.block(key).map(|b| b.step.clone())) else { return };
        self.mark();
        self.doc.take_some(spot, 1);
        let blocks = self.doc.made_all(steps);
        self.sel = blocks.first().map(|b| b.key);
        self.focus = self.sel;
        self.doc.put(spot, blocks);
        self.close();
        self.touch(now);
    }

    pub(super) fn does(&mut self, ui: &Ui, key: Key, wants: Wants, sight: Rect, now: f64) {
        match wants {
            Wants::Apart => self.put_back(key, now),
            Wants::Open => {
                if let Some(Step::Group { id, .. }) = self.doc.block(key).map(|b| b.step.clone()) {
                    self.open_mine(ui, &id, Some(key), sight, now);
                }
            }
        }
    }

    /// The one that is known by `key`: a block of a flow, or a stack that is open.
    pub(super) fn mine_at(&self, key: Key) -> Option<Step> {
        if let Some(id) = self.doc.stack(key).and_then(|s| s.mine.as_ref()) {
            return self.own_block(id).map(Mine::step);
        }
        self.doc.block(key).map(|b| &b.step).filter(|s| matches!(s, Step::Group { .. })).cloned()
    }

    /// Another name for it: at once, wherever it is. (What it does stays the same, so nothing waits for Update.)
    pub(super) fn call_mine(&mut self, id: &str, name: &str, now: f64) {
        let name = name.trim();
        let Some(one) = self.mine.iter_mut().find(|m| m.id == id).filter(|m| !name.is_empty() && m.name != name) else { return };
        one.name = name.into();
        let one = one.clone();
        self.doc.agree(std::slice::from_ref(&one));
        self.doc.stacks.iter_mut().filter(|s| s.mine.as_deref() == Some(id)).for_each(|s| s.name.clone_from(&one.name));
        self.named.push(one.id.clone());
        self.fresh.insert(one.id.clone(), (Some(one), now));
    }

    /// What of an open one is drawn otherwise than it is in the flows.
    fn mine_waits(&self, s: &Stack) -> bool {
        s.mine.as_deref().is_some_and(|id| self.own_block(id).is_none_or(|m| s.drawn().steps != m.steps))
    }

    /// The one an open stack would be, or what is missing.
    fn mine_of(&self, s: &Stack) -> Result<Mine, &'static str> {
        let one = Mine { id: s.mine.clone().unwrap_or_default(), name: s.name.trim().into(), steps: s.drawn().steps };
        one.valid().map(|()| one)
    }

    /// Keeps the names given, and what is drawn of those no flow uses.
    pub(super) fn keep_mine(&mut self, cx: &Cx, now: f64) {
        let mut named = std::mem::take(&mut self.named);
        named.dedup();
        for id in named {
            if let Some(one) = self.own_block(&id).cloned() {
                self.send_mine(cx, one, now);
            }
        }
        let free: Vec<Mine> = self.doc.stacks.iter().filter(|s| self.mine_waits(s)).filter_map(|s| self.mine_of(s).ok()).filter(|m| self.flows_with(&m.id) == 0).collect();
        for one in free {
            self.send_mine(cx, one, now);
        }
    }

    /// Update: every flow that uses it has it as it is drawn.
    pub(super) fn update_mine(&mut self, cx: &Cx, key: Key, now: f64) {
        let Some(Ok(one)) = self.doc.stack(key).map(|s| self.mine_of(s)) else { return };
        self.send_mine(cx, one, now);
        self.touch(now);
    }

    /// As it is in the flows, again.
    pub(super) fn mine_as_kept(&mut self, key: Key, now: f64) {
        let Some(one) = self.doc.stack(key).and_then(|s| s.mine.as_deref()).and_then(|id| self.own_block(id)).cloned() else { return };
        self.mark();
        self.doc.redraw(key, Drawn { start: None, steps: one.steps, name: one.name, once: false, until: None, rest: 0 });
        self.close();
        self.touch(now);
    }

    /// After Undo or its opposite: one that was only made here and is nowhere any more is gone, one that is there again is on the list again.
    pub(super) fn tie(&mut self, cx: &Cx, now: f64) {
        let drawn: Vec<Mine> = self.doc.stacks.iter().flat_map(|s| mine::held(&s.drawn().steps)).collect();
        for one in &drawn {
            if self.own_block(&one.id).is_none() {
                self.send_mine(cx, one.clone(), now);
            }
        }
        // (A flow that runs with it still has its blocks in its place then, and does the same.)
        let nowhere = |id: &String| {
            !drawn.iter().any(|m| m.id == *id) && !self.doc.stacks.iter().any(|s| s.mine.as_ref() == Some(id)) && !self.mine.iter().any(|m| m.id != *id && mine::holds(&m.steps, id))
        };
        let gone: Vec<String> = self.made.iter().filter(|id| self.own_block(id).is_some() && nowhere(id)).cloned().collect();
        for id in gone {
            self.let_go(cx, id, now);
        }
        // A step back is of the drawing: what they hold is as it is now.
        self.doc.agree(&self.mine);
        self.stamp += 1;
    }

    fn let_go(&mut self, cx: &Cx, id: String, now: f64) {
        self.fresh.insert(id.clone(), (None, now));
        cx.ctl.automations(Command::MineGone { id });
        self.follow_mine(&cx.snap.automations.mine, now);
    }

    /// Whether `blocks` cannot go into the stack of `holder`: one of the person's own does not hold itself.
    pub(super) fn holds_itself(&self, holder: Key, blocks: &[Block]) -> bool {
        let Some(id) = self.doc.stack_of(holder).and_then(|s| s.mine.as_deref()) else { return false };
        mine::holds(&blocks.iter().map(Block::whole).collect::<Vec<_>>(), id)
    }

    /// The card of one: its name, where it is, and what can be done with it.
    pub(super) fn mine_card(&self, ui: &mut Ui, card: &mut Card) -> bool {
        let block = self.doc.block(card.key).is_some();
        let Some(Step::Group { id, name, .. }) = card.editor.flow.steps.first_mut() else { return true };
        let width = ui.available_width();
        let field = writes(ui, |ui| widgets::text_field(ui, "play-mine-name", name, tr("Its name"), width, false));
        clip(name, NAME_MOST);
        // Just made, its name is what comes next.
        if !card.shown && self.made.last() == Some(id) && self.flows_with(id) <= 1 {
            field.request_focus();
        }
        let done = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(10.0);
        crate::pages::auto_accept::para(ui, &in_flows(self.flows_with(id)), 12.5, theme::fg_3());
        if block {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if widgets::activated_fresh(&Button::new(tr("See its blocks")).icon(icons::STACK).variant(Variant::Primary).size(Size::Sm).id_salt("play-mine-open").show(ui)) {
                    card.wants = Some(Wants::Open);
                }
                let apart = Button::new(tr("Put its blocks here")).variant(Variant::Secondary).size(Size::Sm).id_salt("play-mine-apart").show(ui);
                if widgets::activated_fresh(&apart) {
                    card.wants = Some(Wants::Apart);
                }
                apart.on_hover_text(tr("Here alone: the others keep the one block"));
            });
        }
        done || card.wants.is_some()
    }

    /// Over an open one: its name, in how many flows it is, and Update once something in it changed.
    pub(super) fn over_mine(&self, ui: &mut Ui, cam: &Cam, sight: Rect, key: Key, acts: &mut Vec<Act>) {
        let Some(s) = self.doc.stack(key) else { return };
        let Some(id) = s.mine.as_deref() else { return };
        let ctx = ui.ctx().clone();
        let h = cam.view.zoom.clamp(0.72, 1.1);
        let corner = cam.screen(pos2(s.at[0], s.at[1]));
        let bottom = corner.y - 8.0 * cam.view.zoom;
        let left = corner.x + 2.0;
        let right = (corner.x + (W * cam.view.zoom).max(150.0 * h)).min(sight.right()).max(left + 150.0 * h);
        let (first, second) = (bottom - 38.0 * h, bottom - 11.0 * h);
        let p = ui.painter().clone();
        let wid = Id::unique(("play-over", key));
        let flows = self.flows_with(id);
        let waits = self.mine_waits(s) && flows > 0;
        let whole = self.mine_of(s).map(|_| ());

        let close = Rect::from_center_size(pos2(right - 12.0 * h, first), vec2(24.0, 24.0) * h);
        let mut bu = ui.new_child(UiBuilder::new().max_rect(close).id_salt(("play-mine-close", key)));
        if widgets::activated(&widgets::IconButton::new(icons::X, tr("Close")).size(24.0 * h, 12.0 * h).id_salt(("play-mine-close", key)).show_at(&mut bu, close)) {
            acts.push(Act::Remove(key));
        }
        let mut x = right;
        if waits {
            for (update, label, kind) in [(true, tr("Update"), Pill::Go), (false, tr("Undo"), Pill::Quiet)] {
                if update && whole.is_err() {
                    continue;
                }
                let w = pill_width(ui, label, false, h);
                let r = Rect::from_min_size(pos2(x - w, second - 11.0 * h), vec2(w, 22.0 * h));
                if pill(ui, wid.with(("draft", update)), r, label, None, kind, true, h) {
                    acts.push(if update { Act::Update(key) } else { Act::AsKept(key) });
                }
                x = r.left() - 6.0;
            }
        }
        let r = Rect::from_min_max(pos2(left - 4.0, first - 12.0 * h), pos2((close.left() - 6.0).min(x), second + 11.0 * h));
        let resp = ui.interact(r, wid.with("name"), Sense::click_and_drag());
        widgets::note_control(&ctx, &s.name, r, true);
        let lit = anim::toggle(&ctx, wid.with("name-hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
        widgets::icon(&p, pos2(left + 8.0 * h, first), icons::STACK, 15.0 * h, theme::fg_2());
        let title = Txt::new(&s.name, letters(13.5, h)).weight(weight::SEMIBOLD);
        let drawn = widgets::text_truncated(&p, pos2(left + 22.0 * h, first), Align2::LEFT_CENTER, &title, close.left() - left - 44.0 * h);
        widgets::icon(&p, pos2(drawn.right() + 11.0 * h, first), icons::CARET_DOWN, 10.0 * h, theme::mix(theme::fg_3(), theme::fg(), lit));
        if resp.drag_started_by(PointerButton::Primary) {
            acts.push(Act::Lift { key, rest: true });
        } else if resp.clicked() {
            acts.push(Act::Card(key, Of::Mine, !resp.clicked_by(PointerButton::Primary)));
        }
        let picked = popup::context_menu(ui, &resp, "play-mine-menu", menu, item);
        self.picked(picked.map(|p| p.0), id, r, acts);
        resp.on_hover_cursor(CursorIcon::PointingHand);

        // What Update will do is said before it is pressed.
        let (says, ink) = match whole {
            Err(why) if self.mine_waits(s) => (why.to_string(), theme::WARN),
            _ if waits => (tr_n("Update changes {count} flow", "Update changes {count} flows", flows as u64), theme::fg_2()),
            _ => (in_flows(flows), theme::fg_3()),
        };
        let txt = Txt::new(&says, letters(12.0, h)).color(ink);
        widgets::text_truncated(&p, pos2(left, second), Align2::LEFT_CENTER, &txt, x - left);
        if widgets::text_size(ui, &txt).x > x - left {
            ui.interact(Rect::from_min_max(pos2(left, second - 9.0 * h), pos2(x, second + 9.0 * h)), wid.with("says"), Sense::hover()).on_hover_text(&says);
        }
    }

    /// What was picked in the menu of one, in the palette or over its stack.
    pub(super) fn picked(&self, what: Option<u8>, id: &str, from: Rect, acts: &mut Vec<Act>) {
        match what {
            Some(0) => acts.push(Act::OpenMine(id.into())),
            Some(_) => acts.push(Act::LetGo { id: id.into(), from }),
            None => {}
        }
    }

    pub(super) fn asks_to_go(&mut self, id: String, from: Rect) {
        let Some(name) = self.own_block(&id).map(|m| m.name.clone()) else { return };
        self.close();
        let serial = self.number();
        self.going = Some(Going { flows: self.flows_with(&id), id, name, from, serial });
    }

    /// The question before one goes.
    pub(super) fn going(&mut self, ctx: &egui::Context, cx: &Cx, now: f64) {
        let Some(going) = &self.going else { return };
        let id = Id::unique(("play-mine-going", going.serial));
        let title = orbiters_i18n::tr!("Remove “{name}”?", name = going.name);
        let says = match going.flows {
            0 => tr("No flow uses it.").to_string(),
            n => tr_n("It is in {count} flow. There, its blocks take its place, so the flow goes on doing the same.", "It is in {count} flows. There, its blocks take its place, so they go on doing the same.", n as u64),
        };
        let mut goes = None;
        let response = Dialog::new(id, going.from, &title).glyph(icons::STACK).width(460.0).footer(true).show(ctx, |ui, part| match part {
            Part::Body => crate::pages::auto_accept::para(ui, &says, 13.5, theme::fg_2()),
            Part::Footer => {
                if widgets::activated_fresh(&Button::new(tr("Remove")).variant(Variant::Danger).id_salt("play-mine-remove").show(ui)) {
                    goes = Some(true);
                }
                if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("play-mine-keep").show(ui)) {
                    goes = Some(false);
                }
            }
        });
        if goes.is_some() {
            dialog::close(ctx, id);
        }
        let gone = (goes == Some(true)).then(|| going.id.clone());
        if response.closed {
            self.going = None;
        }
        if let Some(id) = gone {
            self.let_go(cx, id, now);
        }
    }
}

/// The menu of one, in the palette and over its stack.
pub(super) fn menu() -> Vec<(u8, &'static str, &'static str)> {
    vec![(0, tr("See its blocks"), icons::STACK), (1, tr_ctx("my blocks", "Remove…"), icons::TRASH)]
}

pub(super) fn item<'a>((_, name, glyph): &'a (u8, &'static str, &'static str)) -> Item<'a> {
    let item = Item::new(name).icon(glyph);
    if *glyph == icons::TRASH { item.danger() } else { item }
}
