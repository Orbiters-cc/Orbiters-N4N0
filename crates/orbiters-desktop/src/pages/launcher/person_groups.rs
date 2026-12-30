//! The groups of a person, at the end of what scrolls in their window (batch 1239): a card a group, pressed for the group's
//! page. On the account's own profile a small cross on each one it does not own leaves it: a question first, which Enter
//! accepts, so that a press on a cross and Enter, over and over, leave one group after the other. What was asked for goes
//! behind (`controller/launcher/person.rs`), one at a time; a card whose group was left fades where it is, so that the next
//! cross stays under the pointer, and the cards close up once the pointer goes.

use super::modal::Entrance;
use super::person_card::Who;
use super::{Cx, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Event, Id, Key, Rect, Sense, Ui};
use orbiters_core::launcher::{Action, LeaveStep, Leaving, PersonGroup, PersonGroups, Source};
use orbiters_i18n::{tr, tr_n_grouped};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::feedback::shimmer;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Variant};
use orbiters_ui::paint;
use std::collections::{HashMap, HashSet};

const CAPTION_H: f32 = 30.0;
const CARD_H: f32 = 72.0;
const CARD_MIN_W: f32 = 236.0;
const GAP: f32 = 10.0;
const NOTE_H: f32 = 52.0;
const CROSS: f32 = 24.0;
/// A press shows as under way at once, this long at most before the service says what it does with it.
const SENT_FOR: f64 = 4.0;
/// Asked for once more when nothing came of it (the profile was opened again meanwhile).
const ASK_AGAIN: f64 = 5.0;

/// The section, for one opening of the window.
#[derive(Default)]
pub(super) struct Section {
    /// The questions: the one asked, and those closing.
    asks: Vec<Ask>,
    serial: u64,
    /// Groups asked to be left, and when, until the service says how it goes.
    sent: HashMap<String, f64>,
    /// Left, and their cards closed up.
    gone: HashSet<String>,
    /// The next cross, for who goes by the keyboard.
    focus: Option<String>,
    asked_more: Option<f64>,
}

/// "Leave this group?", grown out of its cross.
struct Ask {
    serial: u64,
    group: String,
    name: String,
    from: Rect,
    /// Enter was seen up since it opened: the press (or the key held) that opened it never accepts it.
    ready: bool,
    keyboard: bool,
    closing: bool,
}

impl Ask {
    fn id(&self) -> Id {
        Id::unique(("person-leave-group", self.serial))
    }
}

impl Section {
    /// Whether a question is up (Escape and Enter are its own).
    pub(super) fn asking(&self) -> bool {
        self.asks.iter().any(|a| !a.closing)
    }

    fn ask(&mut self, ctx: &egui::Context, group: &PersonGroup, from: Rect, keyboard: bool) {
        self.close(ctx);
        self.serial += 1;
        self.asks.push(Ask { serial: self.serial, group: group.id.clone(), name: group.name.clone(), from, ready: !ctx.input(|i| i.key_down(Key::Enter)), keyboard, closing: false });
    }

    /// The question asked now goes away; what it was about.
    fn close(&mut self, ctx: &egui::Context) -> Option<(String, bool)> {
        let ask = self.asks.iter_mut().find(|a| !a.closing)?;
        ask.closing = true;
        dialog::close(ctx, ask.id());
        Some((ask.group.clone(), ask.keyboard))
    }

    /// Enter and Escape, before anything else of the window sees them: whether the question was accepted. An Enter held down
    /// accepts one question at most, and none it was held for already.
    fn keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|a| !a.closing) else { return false };
        let (accept, up) = ctx.input_mut(|i| {
            let fresh = i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Enter, pressed: true, repeat: false, .. }));
            // (Nothing under the question has them.)
            i.events.retain(|e| !matches!(e, Event::Key { key: Key::Enter, pressed: true, .. }));
            (fresh && ask.ready, !fresh && !i.key_down(Key::Enter))
        });
        ask.ready |= up;
        if !accept && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.close(ctx);
        }
        accept
    }

    /// How far leaving `group` is, as this window knows it.
    fn step<'a>(&self, leaving: &'a [Leaving], group: &str, clock: f64) -> Option<std::borrow::Cow<'a, LeaveStep>> {
        use std::borrow::Cow;
        let said = leaving.iter().find(|l| l.group == group).map(|l| &l.step);
        match (said, self.sent.get(group)) {
            (Some(LeaveStep::Refused(_)) | None, Some(at)) if clock - at < SENT_FOR => Some(Cow::Owned(LeaveStep::Waiting)),
            (said, _) => said.map(Cow::Borrowed),
        }
    }
}

/// What `state` shows of the groups of `person`.
fn groups_of<'a>(data: &'a orbiters_core::launcher::LauncherState, person: &str) -> &'a PersonGroups {
    data.profile.as_ref().filter(|p| p.friend.id == person).map_or(&PersonGroups::Unread, |p| &p.groups)
}

impl State {
    /// Screenshots: the question about leaving `group`, as if its cross was pressed.
    pub(crate) fn stand_in_leaving(&mut self, ctx: &egui::Context, group: &PersonGroup) {
        if let Some(m) = self.modal.as_mut() {
            m.groups.ask(ctx, group, Rect::from_center_size(pos2(900.0, 560.0), vec2(CROSS, CROSS)), false);
        }
    }
}

/// Asks for what only the window shows, once the profile itself is there.
pub(super) fn ask_more(cx: &mut Cx, state: &mut State, person: &str, clock: f64) {
    let due = matches!(state.data.source, Source::SignedIn { .. })
        && !state.stale()
        && !state.held()
        && state.data.profile.as_ref().is_some_and(|p| p.friend.id == person && !p.loading && p.groups == PersonGroups::Unread)
        && state.modal.as_ref().is_some_and(|m| m.groups.asked_more.is_none_or(|at| clock - at > ASK_AGAIN));
    if due {
        if let Some(m) = state.modal.as_mut() {
            m.groups.asked_more = Some(clock);
        }
        state.act(cx, clock, Action::ProfileMore { id: person.into() });
    }
}

/// Enter and Escape of a question that is up, at the window's start; whether one is still up after them.
pub(super) fn keys(ctx: &egui::Context, cx: &mut Cx, state: &mut State, clock: f64) -> bool {
    let Some(m) = state.modal.as_mut() else { return false };
    if !m.groups.asking() {
        return false;
    }
    if m.groups.keys(ctx) {
        accept(ctx, cx, state, clock);
    }
    // (The Escape that closed it was its own.)
    true
}

/// The question up now is accepted: gone at once, the group asked to be left behind it.
fn accept(ctx: &egui::Context, cx: &mut Cx, state: &mut State, clock: f64) {
    let Some(m) = state.modal.as_mut() else { return };
    let Some((group, keyboard)) = m.groups.close(ctx) else { return };
    m.groups.sent.insert(group.clone(), clock);
    let me = m.id.clone();
    if let (true, PersonGroups::Shown(list)) = (keyboard, groups_of(&state.data, &me)) {
        // The next one that may be left, after this one, else before it.
        let at = list.iter().position(|g| g.id == group).unwrap_or(0);
        let next = list[at..].iter().chain(list[..at].iter().rev()).find(|g| g.id != group && g.leavable(&me) && !m.groups.sent.contains_key(&g.id) && !m.groups.gone.contains(&g.id));
        m.groups.focus = next.map(|g| g.id.clone());
    }
    state.act(cx, clock, Action::LeaveGroup { group });
}

/// The questions, over the window.
pub(super) fn dialogs(ctx: &egui::Context, cx: &mut Cx, state: &mut State, clock: f64) {
    let Some(m) = state.modal.as_mut() else { return };
    let (mut go, mut over) = (false, Vec::new());
    for ask in &mut m.groups.asks {
        let id = ask.id();
        let title = orbiters_i18n::tr!("Leave {group}?", group = ask.name);
        let open = !ask.closing;
        let mut keep = false;
        let response = Dialog::new(id, ask.from, &title).glyph(icons::SIGN_OUT).width(460.0).footer(true).show(ctx, |ui, part| match part {
            Part::Body => {
                para(ui, tr("You lose your roles in it, and coming back may take an invite or a request."), 13.0, theme::fg_2());
                para(ui, tr("Enter leaves it, Escape keeps it."), 12.0, theme::fg_3());
            }
            Part::Footer => {
                if widgets::activated_fresh(&Button::new(tr("Leave")).icon(icons::SIGN_OUT).variant(Variant::Danger).id_salt("person-leave-group-go").show(ui)) && open {
                    go = true;
                }
                ui.add_space(8.0);
                if Button::new(tr("Stay in it")).variant(Variant::Ghost).id_salt("person-leave-group-keep").show(ui).clicked() {
                    keep = true;
                }
            }
        });
        if keep {
            dialog::close(ctx, id);
        }
        ask.closing |= keep || response.closing;
        if response.closed {
            over.push(ask.serial);
        }
    }
    m.groups.asks.retain(|a| !over.contains(&a.serial));
    if go {
        accept(ctx, cx, state, clock);
    }
}

fn para(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let job = Txt::new(text, size).color(color).line_height(size + 6.0).job(ui.available_width());
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

fn columns(width: f32) -> usize {
    (((width + GAP) / (CARD_MIN_W + GAP)).floor() as usize).clamp(1, 4)
}

/// The section, at the end of what scrolls. Nothing without a session to read it with.
pub(super) fn section(ui: &mut Ui, cx: &mut Cx, state: &mut State, person: &str, who: Who, entrance: &mut Entrance, clock: f64) {
    if who == Who::Met || !matches!(state.data.source, Source::SignedIn { .. }) {
        return;
    }
    let data = state.data.clone();
    let Some(mut s) = state.modal.as_mut().map(|m| std::mem::take(&mut m.groups)) else { return };
    let groups = groups_of(&data, person);
    let list: Vec<&PersonGroup> = match groups {
        PersonGroups::Shown(list) => list.iter().filter(|g| !s.gone.contains(&g.id)).collect(),
        _ => Vec::new(),
    };
    let body = match groups {
        PersonGroups::Shown(_) if !list.is_empty() => {
            let rows = list.len().div_ceil(columns(ui.available_width()));
            rows as f32 * (CARD_H + GAP) - GAP
        }
        PersonGroups::Unread | PersonGroups::Reading => CARD_H,
        _ => NOTE_H,
    };
    entrance.section(ui, CAPTION_H + body, &mut |ui, r| {
        let p = ui.painter().clone();
        let caption = widgets::text(&p, pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Groups")), 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
        if !list.is_empty() {
            widgets::text(&p, pos2(caption.right() + 8.0, r.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(list.len().to_string(), 13.0).color(theme::fg_3()));
        }
        let area = Rect::from_min_max(pos2(r.left(), r.top() + CAPTION_H), r.max);
        match groups {
            PersonGroups::Unread | PersonGroups::Reading => coming(&p, area),
            PersonGroups::Failed(why) => {
                note(ui, person, area, icons::WARNING_CIRCLE, why, theme::WARN, 130.0);
                let b = Button::new(tr("Try again")).variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("person-groups-again");
                let w = b.desired_width(ui);
                if b.show_at(ui, Rect::from_min_size(pos2(area.right() - w - 10.0, area.top() + NOTE_H * 0.5 - 16.0), vec2(w, 32.0))).clicked() {
                    state.act(cx, clock, Action::ProfileMore { id: person.into() });
                }
            }
            PersonGroups::Shown(_) if list.is_empty() => {
                let said = if who == Who::Own { tr("You are in no group.") } else { tr("No groups to show: they are in none, or keep theirs to themselves.") };
                note(ui, person, area, icons::USERS_THREE, said, theme::fg_3(), 0.0);
            }
            PersonGroups::Shown(_) => {
                if let Some(g) = grid(ui, state, &mut s, &data.leaving, area, &list, person, who, clock) {
                    let card = orbiters_core::groups::GroupCard {
                        id: g.id.clone(),
                        name: g.name.clone(),
                        short_code: g.short_code.clone(),
                        discriminator: g.discriminator.clone(),
                        icon_url: g.icon.clone(),
                        banner_url: g.banner.clone(),
                        member_count: g.members,
                        owner: who == Who::Own && g.owner == person,
                        named: true,
                        ..Default::default()
                    };
                    cx.go = Some(super::super::Go::Group { card: Box::new(card), member: who == Who::Own || g.shared });
                }
            }
        }
    });
    // The cards of the groups left close up once nobody points at them, nor answers a question about the next.
    let left: Vec<&PersonGroup> = list.iter().filter(|g| matches!(s.step(&data.leaving, &g.id, clock).as_deref(), Some(LeaveStep::Left))).copied().collect();
    if !left.is_empty() {
        let at = ui.min_rect();
        let near = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| at.contains(p) && ui.clip_rect().contains(p));
        if !near && !s.asking() {
            s.gone.extend(left.iter().map(|g| g.id.clone()));
            ui.ctx().request_repaint();
        }
    }
    s.sent.retain(|id, at| clock - *at < SENT_FOR && !matches!(data.leaving.iter().find(|l| l.group == *id).map(|l| &l.step), Some(LeaveStep::Waiting | LeaveStep::Sending | LeaveStep::Left)));
    if !s.sent.is_empty() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    if let Some(m) = state.modal.as_mut() {
        m.groups = s;
    }
}

/// A row of cards still being read, in the place and shape of the ones coming.
fn coming(p: &egui::Painter, area: Rect) {
    let cols = columns(area.width());
    let w = (area.width() - GAP * (cols - 1) as f32) / cols as f32;
    for i in 0..cols {
        let r = Rect::from_min_size(area.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, CARD_H));
        widgets::frame(p, r, 14.0, theme::surface_soft());
        let piece = |x: f32, y: f32, w: f32, h: f32| shimmer(p, Rect::from_min_size(r.min + vec2(x, y), vec2(w, h)), h * 0.5);
        p.circle_filled(pos2(r.left() + 34.0, r.center().y), 22.0, theme::white(0.05));
        piece(68.0, 20.0, w * 0.4, 12.0);
        piece(68.0, 42.0, w * 0.24, 9.0);
    }
}

fn note(ui: &mut Ui, person: &str, area: Rect, glyph: &str, text: &str, color: Color32, less: f32) {
    let p = ui.painter().clone();
    let r = Rect::from_min_size(area.min, vec2(area.width(), NOTE_H));
    widgets::frame(&p, r, 12.0, if color == theme::WARN { theme::alpha(theme::WARN, 0.08) } else { theme::white(0.035) });
    widgets::icon(&p, pos2(r.left() + 20.0, r.center().y), glyph, 15.0, color);
    let txt = Txt::new(text, 13.0).color(color);
    let room = r.width() - 52.0 - less;
    let said = widgets::text_truncated(&p, pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, &txt, room);
    if widgets::text_size(ui, &txt).x > room {
        ui.interact(said, Id::unique(("person-groups-note", person)), Sense::hover()).on_hover_text(text);
    }
}

/// The cards in view; the one pressed.
#[allow(clippy::too_many_arguments)]
fn grid<'a>(ui: &mut Ui, state: &mut State, s: &mut Section, leaving: &[Leaving], area: Rect, list: &[&'a PersonGroup], person: &str, who: Who, clock: f64) -> Option<&'a PersonGroup> {
    let ctx = ui.ctx().clone();
    let cols = columns(area.width());
    let w = (area.width() - GAP * (cols - 1) as f32) / cols as f32;
    // One row more at both ends, so that Tab finds the next one there.
    let view = ui.clip_rect().expand2(vec2(0.0, CARD_H + GAP));
    let first = (((view.top() - area.top()) / (CARD_H + GAP)).floor().max(0.0) as usize) * cols;
    let last = (((view.bottom() - area.top()) / (CARD_H + GAP)).ceil().max(0.0) as usize * cols).min(list.len());
    let shown = list.get(first.min(last)..last).unwrap_or_default();
    // (What is asked for last comes first: the icons, small and telling, before the banners.)
    let banners: Vec<_> = shown.iter().map(|g| state.wide_picture(&g.banner)).collect();
    let icons_: Vec<_> = shown.iter().map(|g| state.picture(&g.icon)).collect();
    // (VRChat used through another of the member's computers, which only reads for this one.)
    let blocked = state.data.elsewhere.then(|| if state.data.checking { state.data.elsewhere_why() } else { crate::controller::groups::older_there() });
    let mut pressed = None;
    // The cards glide when their list changes, and stand still when the window's width does.
    let still = area.width().to_bits();
    for (i, g) in shown.iter().enumerate() {
        let n = first + i;
        let to = [(n % cols) as f32 * (w + GAP), (n / cols) as f32 * (CARD_H + GAP)];
        let at = anim::spring_from(&ctx, Id::unique(("person-group-at", person, &g.id, still)), to, to, Spring::SNAPPY);
        let r = Rect::from_min_size(area.min + vec2(at[0], at[1]), vec2(w, CARD_H));
        let step = s.step(leaving, &g.id, clock).map(std::borrow::Cow::into_owned);
        let leavable = who == Who::Own && g.leavable(person) && !matches!(step, Some(LeaveStep::Waiting | LeaveStep::Sending | LeaveStep::Left));
        match card(ui, person, r, g, who, step.as_ref(), leavable, blocked, banners[i].as_ref(), icons_[i].as_ref(), s.focus.as_deref() == Some(g.id.as_str())) {
            Press::Open => pressed = Some(*g),
            Press::Leave { from, keyboard } => s.ask(&ctx, g, from, keyboard),
            Press::Focused => s.focus = None,
            Press::None => {}
        }
    }
    pressed
}

enum Press {
    None,
    Open,
    Leave { from: Rect, keyboard: bool },
    /// Its cross took the focus it was to have.
    Focused,
}

#[allow(clippy::too_many_arguments)]
fn card(ui: &mut Ui, person: &str, r: Rect, g: &PersonGroup, who: Who, step: Option<&LeaveStep>, leavable: bool, blocked: Option<&str>, banner: Option<&egui::TextureHandle>, icon: Option<&egui::TextureHandle>, focus: bool) -> Press {
    let ctx = ui.ctx().clone();
    let id = Id::unique(("person-group", person, &g.id));
    let left = step == Some(&LeaveStep::Left);
    let resp = ui.interact(r, id, if left { Sense::hover() } else { Sense::click() });
    widgets::note_control(&ctx, &g.name, r, !left);
    let hover = anim::toggle(&ctx, id.with("hover"), !left && (resp.hovered() || resp.has_focus()), Spring::SNAPPY);
    let alpha = anim::spring(&ctx, id.with("alpha"), [if left { 0.3 } else if step.is_some_and(LeaveStep::under_way) { 0.6 } else { 1.0 }], Spring::SOFT)[0];
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(id));
    c.multiply_opacity(alpha.clamp(0.0, 1.0));
    let p = c.painter().clone();
    let ground = theme::surface_soft();
    widgets::frame(&p, r, 14.0, ground);
    if let Some(t) = banner {
        super::banner(&p, r, 14.0, t, ground, 0.05, 0.85 + 0.15 * hover);
    }
    paint::stroke_squircle(&p, r, theme::squircle(14.0), egui::Stroke::new(theme::hairline().width, theme::mix(theme::hairline().color, theme::white(0.22), hover)));
    let ir = Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 22.0), vec2(44.0, 44.0));
    p.circle_filled(ir.center(), 24.0, theme::black(0.3));
    widgets::avatar(&p, ir, icon, &g.name);
    let x = ir.right() + 12.0;
    let room = r.right() - 12.0 - x;
    let name = Txt::new(&g.name, 14.0).weight(weight::SEMIBOLD);
    let name_room = room - if leavable { CROSS } else { 0.0 };
    widgets::text_truncated(&p, pos2(x, r.center().y - 10.0), Align2::LEFT_CENTER, &name, name_room);
    let line = pos2(x, r.center().y + 11.0);
    let mut tip = if widgets::text_size(&c, &name).x > name_room { g.name.clone() } else { String::new() };
    let mut also = |s: &str| {
        if !tip.is_empty() {
            tip.push('\n');
        }
        tip.push_str(s);
    };
    match step {
        Some(LeaveStep::Refused(why)) => {
            widgets::text_truncated(&p, line, Align2::LEFT_CENTER, &Txt::new(why, 12.0).color(theme::WARN), room);
            also(why);
        }
        Some(step) => {
            let said = if *step == LeaveStep::Left { tr("You left it") } else { tr("Leaving…") };
            widgets::text_truncated(&p, line, Align2::LEFT_CENTER, &Txt::new(said, 12.0).color(theme::fg_2()), room);
        }
        None => {
            let mut lx = x;
            if let Some(n) = g.members {
                let said = Txt::new(tr_n_grouped("{count} member", "{count} members", u64::from(n)), 12.0).color(theme::fg_2());
                lx = widgets::text_truncated(&p, line, Align2::LEFT_CENTER, &said, room).right() + 8.0;
            }
            let mark = if g.represented {
                also(if who == Who::Own { tr("The group you represent in VRChat") } else { tr("The group they represent in VRChat") });
                Some((tr("Represented"), theme::accent()))
            } else if g.shared && who != Who::Own {
                Some((tr("You're in it"), theme::OK))
            } else {
                None
            };
            if let Some((word, ink)) = mark {
                let txt = Txt::new(word, 11.0).weight(weight::SEMIBOLD).color(ink);
                let chip = Rect::from_min_size(pos2(lx, line.y - 9.0), vec2(widgets::text_size(&c, &txt).x + 14.0, 18.0));
                if chip.right() <= r.right() - 10.0 {
                    p.rect_filled(chip, theme::radius(9.0), theme::mix(theme::black(0.35), theme::alpha(ink, 0.35), 0.4));
                    widgets::text(&p, chip.center(), Align2::CENTER_CENTER, &txt);
                }
            }
        }
    }
    let mut out = Press::None;
    if leavable {
        let label = orbiters_i18n::tr!("Leave {group}", group = g.name);
        let cr = Rect::from_min_size(pos2(r.right() - CROSS - 6.0, r.top() + 6.0), vec2(CROSS, CROSS));
        let cross = IconButton::new(icons::X, &label).size(CROSS, 11.0).backdrop(theme::black(0.45)).blocked(blocked).id_salt(("person-group-leave", g.id.as_str())).show_at(&mut c, cr);
        if blocked.is_some() {
            // (No press on it is the card's.)
            if cross.contains_pointer() {
                return out;
            }
        } else if focus {
            cross.request_focus();
            cross.scroll_to_me(None);
            out = Press::Focused;
        } else if cross.gained_focus() {
            cross.scroll_to_me(None);
        }
        if blocked.is_none() && widgets::activated_fresh(&cross) {
            let keyboard = !cross.clicked_by(egui::PointerButton::Primary);
            return Press::Leave { from: cr, keyboard };
        }
        if cross.hovered() {
            return out;
        }
    }
    if left {
        return out;
    }
    if widgets::activated(&resp) {
        out = Press::Open;
    }
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !tip.is_empty() {
        resp.on_hover_text(tip);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, events: Vec<Event>, f: impl FnOnce(&egui::Context) -> bool) -> bool {
        let mut said = false;
        let mut f = Some(f);
        let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            if let Some(f) = f.take() {
                said = f(ui.ctx());
            }
        });
        out.textures_delta.clear();
        said
    }

    fn enter(pressed: bool) -> Event {
        Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() }
    }

    fn group(n: u32) -> PersonGroup {
        PersonGroup { id: format!("grp_{n}"), name: format!("Group {n}"), ..Default::default() }
    }

    /// Opened by a press on the cross: the first Enter accepts, as fast as it comes; held on, it accepts nothing more, not even
    /// the next question opened under it; let go and pressed again, it does.
    #[test]
    fn enter_accepts_one_question_a_press() {
        let ctx = egui::Context::default();
        let mut s = Section::default();
        frame(&ctx, vec![], |ctx| { s.ask(ctx, &group(1), Rect::ZERO, false); false });
        assert!(frame(&ctx, vec![enter(true)], |ctx| s.keys(ctx)));
        frame(&ctx, vec![], |ctx| { assert_eq!(s.close(ctx), Some(("grp_1".into(), false))); false });
        assert!(!s.asking() && s.asks.len() == 1, "it fades, and takes no key any more");
        // Enter is still down (its repeats come as presses): the next question, opened meanwhile, waits for a press of its own.
        assert!(!frame(&ctx, vec![enter(true)], |ctx| { s.ask(ctx, &group(2), Rect::ZERO, true); s.keys(ctx) }));
        for _ in 0..5 {
            assert!(!frame(&ctx, vec![enter(true)], |ctx| s.keys(ctx)), "a held key");
        }
        assert!(!frame(&ctx, vec![enter(false)], |ctx| s.keys(ctx)));
        assert!(frame(&ctx, vec![enter(true)], |ctx| s.keys(ctx)));
    }

    #[test]
    fn escape_keeps_the_group_and_nothing_else_sees_the_keys() {
        let ctx = egui::Context::default();
        let mut s = Section::default();
        frame(&ctx, vec![], |ctx| { s.ask(ctx, &group(1), Rect::ZERO, false); false });
        let escape = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let seen = frame(&ctx, vec![escape], |ctx| {
            assert!(!s.keys(ctx));
            ctx.input(|i| i.key_pressed(Key::Escape))
        });
        assert!(!seen && !s.asking());
        // With no question up, Enter is the window's.
        assert!(frame(&ctx, vec![enter(true)], |ctx| !s.keys(ctx) && ctx.input(|i| i.key_pressed(Key::Enter))));
    }

    /// A press shows at once; what the service says replaces it, a refusal of before does not.
    #[test]
    fn a_press_shows_before_the_service_answers() {
        let mut s = Section::default();
        let refused = [Leaving { group: "grp_1".into(), step: LeaveStep::Refused("no".into()) }];
        assert!(matches!(s.step(&refused, "grp_1", 10.0).as_deref(), Some(LeaveStep::Refused(_))));
        s.sent.insert("grp_1".into(), 10.0);
        assert_eq!(s.step(&refused, "grp_1", 11.0).as_deref(), Some(&LeaveStep::Waiting));
        assert_eq!(s.step(&[], "grp_1", 11.0).as_deref(), Some(&LeaveStep::Waiting));
        assert!(matches!(s.step(&refused, "grp_1", 15.0).as_deref(), Some(LeaveStep::Refused(_))));
        let left = [Leaving { group: "grp_1".into(), step: LeaveStep::Left }];
        assert_eq!(s.step(&left, "grp_1", 11.0).as_deref(), Some(&LeaveStep::Left));
    }

    #[test]
    fn as_many_columns_as_fit() {
        assert_eq!([300.0, 481.0, 482.0, 784.0, 1200.0].map(columns), [1, 1, 2, 3, 4]);
    }
}
