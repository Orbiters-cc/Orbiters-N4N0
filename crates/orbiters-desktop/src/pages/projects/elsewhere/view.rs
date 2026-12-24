//! The projects of the other computers as they are drawn: their cards among the person's own, the mark on the card of a
//! project that is on several computers, the panel that gets one here, and the lines of the ordinary panel about the
//! other computers.

use super::super::art;
use super::super::panel::{column, under, GUTTER};
use super::super::state::{Outcome, State as PageState};
use super::super::ui::{badge_within, entrance, section_title, GAP};
use super::words::{self, Act, Around, Choice, Said, Tone};
use super::{Link, LinkKind, Remote};
use crate::pages::header::Placed;
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{tr, tr_n};
use orbiters_project_sync::{Command, Key, Project as Row, Reason, State as RowState};
use orbiters_projects::discovery::{self, Project};
use orbiters_ui::anim::{self, ease, Spring};
use orbiters_ui::layout::Split;
use orbiters_ui::paint::{self, Gradient};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use orbiters_ui::{feedback, format, icons};
use std::path::Path;
use std::sync::Arc;

fn now() -> u64 {
    discovery::now()
}

/// What is around a project that is only on another computer.
fn away<'a>(cx: &'a Cx, device: &'a str) -> Around<'a> {
    let paused = cx.snap.devices.projects.as_ref().is_some_and(|p| p.error.is_some());
    Around { device, this: &cx.snap.devices.this_id, here: false, twin: None, sibling: false, later: false, playing: cx.snap.vrchat.running, unity: false, paused }
}

/// What `link` says in the panel and on the card of `project`, which is here.
fn say(cx: &Cx, page: &PageState, link: &Link, project: &Path, unity: bool) -> Said {
    words::said(&link.row, &linked(cx, page.elsewhere.name(&link.row.key.device), link, project, unity, page.elsewhere.later.contains(&super::tag(&link.row.key))))
}

fn linked<'a>(cx: &'a Cx, device: &'a str, link: &Link, project: &'a Path, unity: bool, later: bool) -> Around<'a> {
    Around { here: true, later, twin: (link.kind == LinkKind::Twin).then_some(project), sibling: link.kind == LinkKind::Sibling, unity, ..away(cx, device) }
}

/// A card's or a panel's picture: the one the other computer sent, its kind's icon without one.
fn cover(p: &egui::Painter, page: &mut PageState, remote: &Remote, rect: Rect, radii: [f32; 4], zoom: f32) {
    if let Some(picture) = page.elsewhere.picture(p.ctx(), remote.cover) {
        let k = feedback::loaded(p.ctx(), Id::unique(("project-elsewhere-picture", remote.cover)), true);
        feedback::fill_corners(p, rect, radii, theme::ink_800());
        feedback::cover(p, rect, radii, &picture, zoom, k);
        return;
    }
    let (tint, glyph) = kind_look(&remote.row);
    feedback::fill_corners(p, rect, radii, theme::mix(theme::ink_800(), tint, 0.08));
    let s = (rect.height() * 0.34).clamp(20.0, 64.0);
    art::tile(p, Rect::from_center_size(rect.center(), vec2(s, s)), glyph, tint);
}

fn kind_look(row: &Row) -> (Color32, &'static str) {
    art::kind_look(&Project { kind: row.kind, ..Default::default() })
}

/// The cards of the other computers, in the grid of the person's own, after its `first` cards; `named`: how many of them are
/// drawn elsewhere on the page.
#[allow(clippy::too_many_arguments)]
pub(in crate::pages::projects) fn cards(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, list: &[Arc<Remote>], area: Rect, cols: usize, card: egui::Vec2, first: usize, named: usize) {
    let ctx = ui.ctx().clone();
    let mut opened = None;
    let mut pressed = None;
    for (n, remote) in list.iter().enumerate() {
        let i = first + n;
        let target = [(i % cols) as f32 * (card.x + GAP), (i / cols) as f32 * (card.y + GAP)];
        page.place_row(&remote.place, Rect::from_min_size(area.min + vec2(target[0], target[1]), card));
        let [x, y] = anim::spring(&ctx, Id::unique(("project-card-place", &remote.place)), target, Spring::SOFT);
        let rect = Rect::from_min_size(area.min + vec2(x, y), card);
        if !ui.is_rect_visible(rect.expand(12.0)) {
            continue;
        }
        page.anchors.insert(format!("elsewhere-card-{}", named + n), rect);
        let device = page.elsewhere.name(&remote.row.key.device).to_string();
        let said = words::said(&remote.row, &away(cx, &device));
        let resp = draw_card(ui, cx, page, remote, &said, i, rect);
        if widgets::activated(&resp) {
            opened = Some(remote.id.clone());
        }
        let items = || menu(&remote.row, &said);
        if let Some((_, act)) = popup::context_menu(ui, &resp, "project-elsewhere-card", items, |(item, _)| *item) {
            match act {
                Some(act) => pressed = Some((remote.row.clone(), act)),
                None => opened = Some(remote.id.clone()),
            }
        }
    }
    if let Some((row, act)) = pressed {
        press(&ctx, cx, page, &row, act, &[]);
    }
    if let Some(id) = opened {
        super::open(&ctx, page, &id);
    }
}

/// A right press on a card: what its panel offers, and the panel (`None`), where the size and the room are said.
fn menu<'a>(row: &Row, said: &'a Said) -> Vec<(Item<'a>, Option<Act>)> {
    let mut items = Vec::new();
    if row.state == RowState::Available {
        items.push((Item::new(tr("Get it here…")).icon(icons::DOWNLOAD_SIMPLE), None));
    } else {
        items.extend(said.acts.iter().map(|c| (Item::new(&c.label).icon(c.glyph), Some(c.act.clone()))));
        items.push((Item::new(tr("Details")).icon(icons::INFO), None));
    }
    items
}

/// The cards that came while the rows above them were in view, under those.
pub(in crate::pages::projects) fn late(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, list: &[Arc<Remote>], cols: usize, card: egui::Vec2, first: usize) {
    if list.is_empty() {
        return;
    }
    ui.add_space(32.0);
    let shown = list.iter().filter(|r| !r.row.hidden).count();
    section_title(ui, tr("On your other computers"), (shown > 0).then_some(shown), None);
    ui.add_space(6.0);
    let rows = list.len().div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (card.y + GAP) - GAP), Sense::hover());
    cards(ui, cx, page, list, area, cols, card, 0, first);
}

/// Whether its computer is there, as far as it is known: nothing is asked of it while VRChat runs, so "offline" would be a guess.
fn there(cx: &Cx, row: &Row) -> bool {
    row.online || cx.snap.vrchat.running
}

fn draw_card(ui: &mut Ui, cx: &Cx, page: &mut PageState, remote: &Remote, said: &Said, i: usize, rect: Rect) -> egui::Response {
    let ctx = ui.ctx().clone();
    let row = &remote.row;
    let id = Id::unique(("project-card", &remote.place));
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let enter = entrance(&ctx, cx, id, i);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.contains_pointer(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let selected = page.elsewhere.selected.as_ref() == Some(&remote.id) && !page.panel_closing;
    let scale = (0.97 + 0.03 * enter) * (1.0 - 0.035 * press);
    let r = Rect::from_center_size(rect.center() + vec2(0.0, 18.0 * (1.0 - enter) - 3.0 * hover), rect.size() * scale);
    let mut pt = ui.painter().clone();
    pt.multiply_opacity(enter.clamp(0.0, 1.0));
    if row.hidden {
        pt.multiply_opacity(0.5 + 0.25 * hover.clamp(0.0, 1.0));
    }
    let sel = art::selection(&pt, id.with("selected"), r, theme::CARD_RADIUS, selected);
    widgets::frame(&pt, r, theme::CARD_RADIUS, theme::mix(theme::surface(), theme::ink_800(), hover.max(sel * 0.6)));
    let picture = Rect::from_min_size(r.min, vec2(r.width(), (r.width() * 0.5625).round()));
    let corners = [theme::CARD_RADIUS, theme::CARD_RADIUS, 0.0, 0.0];
    cover(&pt, page, remote, picture, corners, 1.0 + 0.05 * ease::out_cubic(hover));
    // Not here yet: its picture a little back from the person's own.
    feedback::fill_corners(&pt, picture, corners, theme::black(0.22 - 0.1 * hover.clamp(0.0, 1.0)));
    let (tint, glyph) = kind_look(row);
    badge_within(&pt, ui, picture.min + vec2(12.0, 12.0), Some(glyph), row.kind.label(), theme::black(0.6), tint, false, f32::INFINITY);
    if row.hidden {
        badge_within(&pt, ui, pos2(picture.right() - 12.0, picture.top() + 12.0), Some(icons::EYE_SLASH), tr("Hidden"), theme::black(0.6), theme::fg_2(), true, f32::INFINITY);
    }
    let device = page.elsewhere.name(&row.key.device);
    let online = there(cx, row);
    let place = if remote.devices.len() > 1 { tr_n("On {count} other computer", "On {count} other computers", remote.devices.len() as u64) } else { words::on(device, online) };
    let color = if online { theme::fg() } else { theme::fg_4() };
    badge_within(&pt, ui, pos2(picture.left() + 12.0, picture.bottom() - 34.0), Some(icons::DESKTOP), &place, theme::black(0.6), color, false, picture.width() - 24.0);

    let x = r.left() + 16.0;
    let width = r.width() - 32.0;
    widgets::text_truncated(&pt, pos2(x, picture.bottom() + 22.0), Align2::LEFT_CENTER, &Txt::new(&row.name, 15.0).weight(weight::SEMIBOLD), width);
    let y = picture.bottom() + 43.0;
    if matches!(row.state, RowState::Available | RowState::Following) {
        let edited = tr!("Edited {when}", when = crate::pages::ago(&ctx, row.modified, now()));
        widgets::text_truncated(&pt, pos2(x, y), Align2::LEFT_CENTER, &Txt::new(edited, 12.0).color(theme::fg_3()), width);
    } else {
        state_line(&pt, pos2(x, y), said, width);
    }
    if let Some(part) = said.bar {
        let track = Rect::from_min_size(pos2(x, picture.bottom() + 66.0), vec2(width, 4.0));
        bar(&pt, id.with("bar"), track, part);
    } else {
        let mut px = x;
        let py = picture.bottom() + 70.0;
        for (glyph, label) in [(icons::CUBE, row.unity.clone()), (icons::HARD_DRIVE, row.bytes.map(|b| format::bytes(b as f64)).unwrap_or_default())] {
            if !label.is_empty() {
                px += widgets::pill_at(&pt, ui, pos2(px, py), Some(glyph), &label) + 6.0;
            }
        }
    }
    resp
}

/// A state in one line with its icon (or its spinner while it works).
fn state_line(p: &egui::Painter, at: egui::Pos2, said: &Said, width: f32) {
    let color = said.tone.color();
    if said.tone == Tone::Working {
        feedback::spinner(p, pos2(at.x + 5.0, at.y), 5.0, 1.6, color);
    } else {
        widgets::icon(p, pos2(at.x + 6.0, at.y), said.glyph, 13.0, color);
    }
    widgets::text_truncated(p, pos2(at.x + 18.0, at.y), Align2::LEFT_CENTER, &Txt::new(said.title.as_str(), 12.0).color(color), width - 18.0);
}

fn bar(p: &egui::Painter, id: Id, track: Rect, part: f32) {
    p.rect_filled(track, theme::radius(track.height() * 0.5), theme::white(0.08));
    let part = anim::value(p.ctx(), id, part, Spring::SOFT).clamp(0.0, 1.0);
    let filled = Rect::from_min_size(track.min, vec2((track.width() * part).max(track.height()), track.height()));
    p.rect_filled(filled, theme::radius(track.height() * 0.5), theme::accent());
}

/// Kept the same, without a change that waits for a yes.
fn same(row: &Row) -> bool {
    super::follows(row) && !matches!(row.state, RowState::Confirm { .. })
}

/// What the card of a project that is here says of the other computers: where else it is, or what waits for the person.
pub(in crate::pages::projects) fn mark(p: &egui::Painter, ui: &Ui, cx: &Cx, page: &PageState, project: &Path, picture: Rect) {
    // One that computer does not have any more says nothing on the card (its panel does).
    let links = || page.elsewhere.links(project).iter().filter(|l| l.row.state != RowState::Error(Reason::Missing));
    let Some(first) = links().next() else { return };
    let unity = page.session(project).open();
    let name = |link: &Link| page.elsewhere.name(&link.row.key.device);
    let loudest = links().map(|l| say(cx, page, l, project, unity)).max_by_key(|s| s.tone);
    let count = links().count();
    let mut versions: Vec<_> = links().filter(|l| l.kind == LinkKind::Same && l.row.state == RowState::Conflict).map(|l| &l.row.conflict).collect();
    versions.dedup();
    let (glyph, label, color) = match loudest {
        Some(said) if said.tone == Tone::Asks && versions.len() > 1 => (said.glyph, tr("Changed on several computers").to_string(), said.tone.color()),
        Some(said) if said.tone > Tone::Calm => (said.glyph, said.title, said.tone.color()),
        _ if count > 1 && links().all(|l| same(&l.row)) => (icons::DESKTOP, tr_n("Same as on {count} computer", "Same as on {count} computers", count as u64), theme::fg_2()),
        _ if count > 1 => (icons::DESKTOP, tr_n("Also on {count} computer", "Also on {count} computers", count as u64), theme::fg_2()),
        _ if same(&first.row) => (icons::DESKTOP, tr!("Same as on {device}", device = name(first)), theme::fg_2()),
        _ => (icons::DESKTOP, tr!("Also on {device}", device = name(first)), theme::fg_2()),
    };
    badge_within(p, ui, pos2(picture.left() + 12.0, picture.bottom() - 34.0), Some(glyph), &label, theme::black(0.6), color, false, picture.width() - 24.0);
}

/// `keys`: the rows it is for, when it is not only `row`.
fn press(ctx: &egui::Context, cx: &mut Cx, page: &mut PageState, row: &Row, act: Act, keys: &[Key]) {
    match &act {
        Act::Show(path) => {
            // As this computer's list spells it.
            let known = page.scan.projects.iter().find(|p| discovery::key(&p.path) == discovery::key(path)).map(|p| p.path.clone());
            match known {
                Some(path) => page.open(ctx, path),
                None => reveal(ctx, page, path),
            }
        }
        Act::Folder(path) => reveal(ctx, page, path),
        Act::Later => {
            page.elsewhere.later.insert(super::tag(&row.key));
        }
        _ => {
            let keys = if keys.is_empty() { std::slice::from_ref(&row.key) } else { keys };
            for command in keys.iter().filter_map(|key| act.command(key.clone())) {
                page.elsewhere.asked = Some((row.key.clone(), row.state.clone(), ctx.input(|i| i.time)));
                super::send(cx, command);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(super::ANSWER + 0.05));
            }
        }
    }
}

fn reveal(ctx: &egui::Context, page: &mut PageState, path: &Path) {
    let path = path.to_path_buf();
    page.task(ctx, tr("Opening the folder…"), move || {
        orbiters_projects::reveal(&path)?;
        Ok(Outcome::Picked(None))
    });
}

fn para(ui: &mut Ui, txt: Txt) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(txt.job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    ui.painter().galley(r.min, galley, theme::fg());
}

fn body(text: impl Into<String>) -> Txt {
    Txt::new(text.into(), 12.5).color(theme::fg_2()).line_height(18.0)
}

/// Buttons in a row, on more lines when they do not fit; the one pressed. Those that need explaining are one under the other,
/// each with what it does.
fn buttons(ui: &mut Ui, page: &mut PageState, salt: &str, acts: &[Choice], first: Variant, on: bool) -> Option<Choice> {
    if acts.is_empty() {
        return None;
    }
    let button = |i: usize| Button::new(&acts[i].label).icon(acts[i].glyph).size(Size::Sm).variant(if i == 0 { first } else { Variant::Secondary }).enabled(on).id_salt((salt, i));
    let widths: Vec<f32> = (0..acts.len()).map(|i| button(i).desired_width(ui).min(ui.available_width())).collect();
    let mut pressed = None;
    let mut show = |ui: &mut Ui, i: usize, rect: Rect| {
        page.anchors.insert(format!("{salt}-{i}"), rect);
        // A decision is a press of its own, never the end of another one.
        if widgets::pressed_fresh(&button(i).show_at(ui, rect)) {
            pressed = Some(acts[i].clone());
        }
    };
    if acts.iter().any(|c| !c.why.is_empty()) {
        for (i, c) in acts.iter().enumerate() {
            // Closer to its own words than to those of the choice before.
            ui.add_space(if i == 0 { 4.0 } else { 10.0 });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            show(ui, i, Rect::from_min_size(r.min, vec2(widths[i], 32.0)));
            if !c.why.is_empty() {
                para(ui, body(c.why.as_str()).color(theme::fg_3()));
            }
        }
    } else {
        let (spots, h) = widgets::flow(&widths, ui.available_width(), 32.0, 8.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        for (i, at) in spots.into_iter().enumerate() {
            show(ui, i, Rect::from_min_size(r.min + at, vec2(widths[i], 32.0)));
        }
    }
    pressed
}

/// A state's card in a panel: its title (with the switch when it has one), its sentence, how far it is, its actions.
fn notice(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, salt: &str, row: &Arc<Row>, said: &Said, kept: Vec<words::Kept>) {
    let ctx = ui.ctx().clone();
    let time = ctx.input(|i| i.time);
    let id = Id::unique(("project-elsewhere-notice", salt));
    let w = ui.available_width();
    let top_left = ui.cursor().min;
    let ground = ui.painter().add(egui::Shape::Noop);
    let right = if said.switch { 48.0 + 28.0 } else { 16.0 };
    let title_w = w - 44.0 - right;
    let inner = Rect::from_min_size(top_left + vec2(44.0, 14.0), vec2(w - 44.0 - 16.0, 100_000.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
    cu.spacing_mut().item_spacing = vec2(8.0, 6.0);
    {
        let galley = cu.painter().layout_job(Txt::new(said.title.as_str(), 13.5).weight(weight::SEMIBOLD).line_height(19.0).job(title_w));
        // As tall as the switch beside it, which never moves with the words under them.
        let h = galley.size().y.max(if said.switch { 22.0 } else { 0.0 });
        let (r, _) = cu.allocate_exact_size(vec2(cu.available_width(), h), Sense::hover());
        cu.painter().galley(pos2(r.left(), r.top() + if galley.size().y < 20.0 { (h - galley.size().y) * 0.5 } else { 0.0 }), galley, theme::fg());
    }
    if !said.words.is_empty() {
        para(&mut cu, body(said.words.as_str()));
    }
    if let Some(item) = &said.item {
        let (r, _) = cu.allocate_exact_size(vec2(cu.available_width(), 18.0), Sense::hover());
        widgets::text_truncated(cu.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::new(item.as_str(), 12.0).color(theme::fg_3()), r.width());
    }
    if let Some(part) = said.bar.filter(|_| !said.switch) {
        let (r, _) = cu.allocate_exact_size(vec2(cu.available_width(), 6.0), Sense::hover());
        bar(cu.painter(), id.with("bar"), r, part);
        cu.add_space(2.0);
    }
    let free = !page.elsewhere.answering(row, time);
    // Stopping and giving up are never the bright one, and of several versions none is.
    let quiet = said.acts.first().is_some_and(|c| matches!(c.act, Act::Stop | Act::Rescue) || !c.why.is_empty());
    let first = if quiet { Variant::Secondary } else { Variant::Primary };
    let mut pressed = None;
    // The news first: above a question it is about.
    for (i, kept) in kept.into_iter().enumerate() {
        let salt = format!("elsewhere-{salt}-kept{i}");
        if kept.closes {
            let full = cu.available_width();
            let galley = cu.painter().layout_job(body(kept.words).color(theme::fg_3()).job(full - 34.0));
            let (r, _) = cu.allocate_exact_size(vec2(full, galley.size().y.max(24.0)), Sense::hover());
            cu.painter().galley(r.min, galley, theme::fg());
            let close = Rect::from_center_size(pos2(r.right() - 12.0, r.top() + 9.0), vec2(24.0, 24.0));
            page.anchors.insert(format!("{salt}-close"), close);
            if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(24.0, 12.0).id_salt((&salt, "close")).show_at(&mut cu, close)) {
                pressed = pressed.or(Some(Choice { label: String::new(), glyph: icons::X, act: Act::Dismiss, why: String::new(), keys: vec![] }));
            }
        } else {
            para(&mut cu, body(kept.words).color(theme::fg_3()));
        }
        pressed = pressed.or(buttons(&mut cu, page, &salt, &kept.acts, Variant::Secondary, free));
    }
    pressed = pressed.or(buttons(&mut cu, page, &format!("elsewhere-{salt}"), &said.acts, first, free));
    if let Some(note) = &said.note {
        para(&mut cu, body(note.as_str()).color(theme::fg_3()));
    }
    let h = cu.min_rect().height() + 14.0 * 2.0;
    let rect = Rect::from_min_size(top_left, vec2(w, h));
    page.anchors.insert(format!("elsewhere-{salt}"), rect);
    let fill = if said.tone == Tone::Calm { theme::surface() } else { theme::mix(theme::ink_900(), said.tone.color(), 0.12) };
    let p = ui.painter();
    p.set(ground, egui::Shape::mesh(paint::squircle_mesh(rect, theme::squircle(14.0), fill, 1.0 / ctx.pixels_per_point())));
    let icon_at = pos2(rect.left() + 24.0, rect.top() + 25.0);
    if said.tone == Tone::Working {
        feedback::spinner(p, icon_at, 7.0, 2.0, theme::accent());
    } else {
        widgets::icon(p, icon_at, said.glyph, 16.0, said.tone.color());
    }
    if said.switch {
        let at = Rect::from_min_size(pos2(rect.right() - 16.0 - 48.0, rect.top() + 11.0), vec2(48.0, 28.0));
        page.anchors.insert(format!("elsewhere-{salt}-switch"), at);
        let mut su = ui.new_child(UiBuilder::new().max_rect(at).id_salt(id.with("switch")));
        let mut on = page.elsewhere.follows(row, time);
        if widgets::toggle(&mut su, "project-elsewhere-follow", &mut on) {
            page.elsewhere.switched = Some((row.key.clone(), on, time));
            super::send(cx, Command::Follow(row.key.clone(), on));
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(super::ANSWER + 0.05));
        }
    }
    // In the card's lower edge: an update that begins or ends moves nothing under it.
    if let Some(part) = said.bar.filter(|_| said.switch) {
        bar(ui.painter(), id.with("bar"), Rect::from_min_size(pos2(inner.left(), rect.bottom() - 10.0), vec2(inner.width(), 4.0)), part);
    }
    ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if let Some(choice) = pressed {
        press(&ctx, cx, page, row, choice.act, &choice.keys);
    }
}

/// The lines of an ordinary panel about the other computers that have this project, one for each.
pub(in crate::pages::projects) fn follow(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, project: &Project) {
    let now = ui.input(|i| i.time);
    let links = page.elsewhere.lines(&project.path, page.switches, cx.visit, now);
    if links.is_empty() {
        return;
    }
    let unity = page.session(&project.path).open();
    // One question for all the computers that ask it.
    let asking = |state: fn(&RowState) -> bool| links.iter().filter(|l| l.kind == LinkKind::Same && state(&l.row.state)).collect::<Vec<_>>();
    let changed = asking(|s| *s == RowState::Conflict);
    let restored = asking(|s| *s == RowState::RestoreChoice);
    let keeper = page.elsewhere.lists.keepers.get(&project.path).map(|d| tr!("Packages kept up to date by {device}", device = page.elsewhere.name(d)));
    let mut said: Vec<(&Link, Said)> = Vec::new();
    for link in &links {
        let device = page.elsewhere.name(&link.row.key.device);
        let around = linked(cx, device, link, &project.path, unity, page.elsewhere.later.contains(&super::tag(&link.row.key)));
        let group = [&changed, &restored].into_iter().find(|g| g.len() > 1 && g.iter().any(|l| std::ptr::eq(*l, link)));
        let what = match group {
            Some(group) if !std::ptr::eq(group[0], link) => continue,
            Some(group) => {
                let rows: Vec<(&Row, &str)> = group.iter().map(|l| (&*l.row, page.elsewhere.name(&l.row.key.device))).collect();
                if link.row.state == RowState::Conflict { words::conflict(&rows, &around) } else { words::restored(&rows, &around) }
            }
            None => words::said(&link.row, &around),
        };
        said.push((link, what));
    }
    if let Some((_, last)) = said.last_mut() {
        last.note = keeper;
    }
    for (i, (link, said)) in said.into_iter().enumerate() {
        let mut kept = Vec::new();
        if link.kind == LinkKind::Same {
            // Once for the project, whatever the number of computers.
            if let Some(device) = link.row.choice_ended.as_ref().filter(|_| i == 0) {
                kept.push(words::ended(page.elsewhere.name(device)));
            }
            // Below a question or a problem, only that.
            kept.extend(words::kept(&link.row).filter(|_| said.acts.is_empty()));
        }
        notice(ui, cx, page, &format!("follow-{i}"), &link.row, &said, kept);
    }
}

/// The panel of a project that is only on other computers.
#[allow(clippy::too_many_arguments)]
pub(in crate::pages::projects) fn panel(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, bounds: Rect, header: &Placed, split: Split, dock: f32, panel_w: f32, beside: Option<f32>) {
    let ctx = ui.ctx().clone();
    let Some(remote) = page.elsewhere.selected.as_ref().and_then(|id| page.elsewhere.remote(id)).cloned() else { return };
    let Some((rect, content_top)) = column(ui, cx, page, bounds, header, split, dock, panel_w) else { return };
    let k = anim::spring_from(&ctx, Id::unique(("project-panel-content", page.switches)), [0.0], [1.0], Spring::SOFT)[0];
    let area = rect.with_max_x(rect.right() + GUTTER);
    let mut pu = ui.new_child(UiBuilder::new().max_rect(area).id_salt("project-panel-elsewhere"));
    pu.set_clip_rect(area.expand2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
    let bar = Rect::from_min_max(pos2(rect.right() + GUTTER - 10.0, content_top), pos2(rect.right() + GUTTER, rect.bottom() - 8.0));
    let own = orbiters_ui::blur::next_shape(ui);
    let out = egui::ScrollArea::vertical().id_salt(("project-panel-elsewhere-scroll", &remote.id)).auto_shrink([false, false]).scroll_bar_rect(bar).show(&mut pu, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { right: GUTTER as i8, ..Default::default() }).show(ui, |ui| {
            ui.multiply_opacity(k.clamp(0.0, 1.0));
            ui.add_space(content_top - bounds.top() + 10.0 * (1.0 - k).max(0.0));
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
            contents(ui, cx, page, &remote, !split.docked);
            ui.add_space(20.0);
        });
    });
    let bottom = if split.docked { header.band_bottom } else { content_top };
    under(ui, cx, bounds, rect, bottom, own, beside, out.state.clamped_offset().y, 0.0);
}

fn contents(ui: &mut Ui, cx: &mut Cx, page: &mut PageState, remote: &Remote, sheet: bool) {
    let ctx = ui.ctx().clone();
    let row = &remote.row;
    let device = page.elsewhere.name(&row.key.device).to_string();
    let said = words::said(row, &away(cx, &device));
    let w = ui.available_width();
    let top_left = ui.cursor().min;
    let ground = ui.painter().add(egui::Shape::Noop);
    let picture = Rect::from_min_size(top_left, vec2(w, (w * 0.42).clamp(132.0, 190.0)));
    let corners = [theme::CARD_RADIUS, theme::CARD_RADIUS, 0.0, 0.0];

    let inner = Rect::from_min_size(pos2(top_left.x + 16.0, picture.bottom() + 14.0), vec2(w - 32.0, 100_000.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("project-elsewhere-hero"));
    cu.spacing_mut().item_spacing = vec2(8.0, 8.0);
    fact(&mut cu, icons::DESKTOP, &words::on(&device, there(cx, row)));
    for other in remote.devices.iter().skip(1) {
        let name = page.elsewhere.name(other).to_string();
        fact(&mut cu, icons::DESKTOP, &tr!("Also on {device}", device = name));
    }
    fact(&mut cu, icons::CLOCK, &tr!("Edited {when}", when = crate::pages::ago(&ctx, row.modified, now())));
    if !row.unity.is_empty() {
        fact(&mut cu, icons::CUBE, &tr!("Unity {version}", version = row.unity));
    }
    let new = matches!(row.state, RowState::Available | RowState::Following);
    let paused = cx.snap.devices.projects.as_ref().is_some_and(|p| p.error.is_some());
    let space = match (row.bytes, row.free_bytes) {
        (Some(size), Some(free)) => tr!("{size}, and {free} free here", size = format::bytes(size as f64), free = format::bytes(free as f64)),
        (Some(size), None) => format::bytes(size as f64),
        (None, _) => tr("Its size isn't known yet").to_string(),
    };
    fact(&mut cu, icons::HARD_DRIVE, &space);
    if new {
        let folder = page.elsewhere.folder.display().to_string();
        if !folder.is_empty() {
            fact(&mut cu, icons::FOLDER, &tr!("Goes to {folder}", folder = folder));
        }
        para(&mut cu, body(words::stays(&row.excluded, &device)).color(theme::fg_3()));
        let refused = words::refused(row, paused);
        let free = !page.elsewhere.answering(row, ctx.input(|i| i.time));
        let (r, _) = cu.allocate_exact_size(vec2(cu.available_width(), 40.0), Sense::hover());
        page.anchors.insert("elsewhere-get".into(), r);
        let get = Button::new(tr("Get it here")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Primary).width(r.width()).enabled(refused.is_none() && free).id_salt("project-elsewhere-get");
        if widgets::activated(&get.show_at(&mut cu, r)) {
            press(&ctx, cx, page, row, Act::Get, &[]);
        }
        let under = refused.unwrap_or_else(|| {
            if cx.snap.vrchat.running {
                tr("It starts by itself once VRChat is closed.").to_string()
            } else if row.online {
                tr("Both stay the same afterwards: what you change on one goes to the other.").to_string()
            } else {
                tr!("{device} is offline. It starts by itself once it's back.", device = device)
            }
        });
        para(&mut cu, body(under).color(theme::fg_3()));
    }
    let h = picture.height() + 14.0 + cu.min_rect().height() + 16.0;
    let rect = Rect::from_min_size(top_left, vec2(w, h));
    let p = ui.painter().clone();
    p.set(ground, egui::Shape::mesh(paint::squircle_mesh(rect, theme::squircle(theme::CARD_RADIUS), theme::surface(), 1.0 / ctx.pixels_per_point())));
    cover(&p, page, remote, picture, corners, 1.0);
    let shade = Rect::from_min_max(pos2(picture.left(), picture.top() + picture.height() * 0.35), picture.max);
    paint::fill_gradient(&p, &paint::rounded_rect_points_corners(shade, [0.0; 4]), &Gradient::vertical(shade, &[(0.0, Color32::TRANSPARENT), (1.0, theme::alpha(theme::ink_950(), 0.82))]));
    let (tint, glyph) = kind_look(row);
    badge_within(&p, ui, picture.min + vec2(12.0, 12.0), Some(glyph), row.kind.label(), theme::black(0.6), tint, false, f32::INFINITY);
    widgets::text_truncated(&p, pos2(picture.left() + 16.0, picture.bottom() - 22.0), Align2::LEFT_CENTER, &Txt::new(row.name.as_str(), 21.0).weight(weight::SEMIBOLD).tracking(-0.01), w - 32.0);
    if sheet {
        let close = Rect::from_center_size(pos2(picture.right() - 26.0, picture.top() + 26.0), vec2(32.0, 32.0));
        if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(32.0, 15.0).backdrop(theme::black(0.55)).show_at(ui, close)) {
            page.panel_closing = true;
        }
    }
    page.anchors.insert("elsewhere-hero".into(), rect);
    ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if !new {
        // The switch belongs to a project that is here.
        let said = Said { switch: false, ..said };
        notice(ui, cx, page, "state", row, &said, vec![]);
    }
}

/// A line of what the project is: an icon and its words, on more lines when they are long.
fn fact(ui: &mut Ui, glyph: &str, text: &str) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(body(text).job(w - 24.0));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 7.0, r.top() + 9.0), glyph, 14.0, theme::fg_4());
    ui.painter().galley(pos2(r.left() + 24.0, r.top()), galley, theme::fg_2());
}
