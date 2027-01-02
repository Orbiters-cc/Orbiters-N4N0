//! "Your avatar's own menu" and "Movement", two groups of "Customize" ([`super::clothes`], batch 1329): the switches, choices and sliders
//! the avatar's maker gave it for VRChat's menu, and what of it swings by itself. Both are read from the avatar itself
//! (`crate::home_character::menu`, `orbiters_character::swings`), and change nothing of it in VRChat, which the first says.

use super::shapes::{self, Found};
use crate::home_character::menu::{Is, Item, Row, Shown};
use crate::home_character::Host;
use egui::{pos2, vec2, Align2, Rect, Sense, Ui};
use orbiters_character::swings::Swing;
use orbiters_i18n::{mark, tr};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

pub const MENU: &str = mark("Your avatar's own menu");
pub const MOVEMENT: &str = mark("Movement");
const READING: &str = mark("Reading the menu from your Unity project…");
const NOWHERE: &str = mark("This avatar's Unity project isn't on this computer, so its menu can't be used here.");
const FAILED: &str = mark("The menu couldn't be read from the Unity project.");
const NONE: &str = mark("This avatar's menu has nothing that changes how it looks.");
const NOT_ALL: &str = mark("Switches that N4N0 can't show yet are not in this list.");
const PARTLY: &str = mark("only partly shown here");
const SWINGS: &str = mark("What swings by itself as your avatar moves. Switch off what misbehaves: it then stays as it was posed.");
const ALL_MOVEMENT: &str = mark("All movement");
/// What the clothes' switch is for.
const CLOTHES_ARE: &str = mark("skirt, straps");

const GAP: f32 = 4.0;

#[derive(Default)]
pub struct State {
    pub menu: bool,
    pub moves: bool,
}

/// What a person calls it.
fn called(what: Swing) -> &'static str {
    tr(match what {
        Swing::Tail => mark("Tail"),
        Swing::Ears => mark("Ears"),
        Swing::Hair => mark("Hair"),
        Swing::Clothes => mark("Clothes"),
        Swing::Body => mark("Body"),
        Swing::Other => mark("Everything else"),
    })
}

impl State {
    /// The avatar's own menu, folded up or open.
    pub fn menu(&mut self, ui: &mut Ui, host: &mut Host) {
        if shapes::head(ui, tr(MENU), None, self.menu) {
            self.menu = !self.menu;
            ui.ctx().request_repaint();
        }
        if !self.menu {
            return;
        }
        ui.add_space(8.0);
        let (rows, more) = match host.menu() {
            Shown::Closed => return,
            Shown::Reading => return shapes::reading(ui, tr(READING)),
            Shown::Nowhere => return shapes::says(ui, tr(NOWHERE)),
            Shown::Failed => return shapes::says(ui, tr(FAILED)),
            Shown::There([], _) => return shapes::says(ui, tr(NONE)),
            Shown::There(rows, more) => (rows.to_vec(), more),
        };
        shapes::says(ui, tr(shapes::ONLY_HERE));
        later(ui, rows.iter());
        ui.add_space(4.0);
        let mut under = "";
        let mut set = None;
        for (i, r) in rows.iter().enumerate() {
            if r.under != under {
                super::clothes::heading(ui, &r.under);
                under = &r.under;
            } else {
                ui.add_space(GAP);
            }
            set = row(ui, host, i, r, None).or(set);
        }
        apply(ui, host, set);
        if more {
            ui.add_space(8.0);
            shapes::says(ui, tr(NOT_ALL));
        }
    }

    /// What of it a search for these (small) letters finds.
    pub fn found(&self, ui: &mut Ui, host: &mut Host, find: &str) -> Found {
        let rows: Vec<(usize, Row)> = match host.menu() {
            Shown::Closed | Shown::Reading => return Found::Reading,
            Shown::There(rows, _) => rows.iter().cloned().enumerate().filter(|r| r.1.found(find)).collect(),
            _ => vec![],
        };
        if rows.is_empty() {
            return Found::None;
        }
        super::clothes::heading(ui, tr(MENU));
        later(ui, rows.iter().map(|r| &r.1));
        let mut set = None;
        for (k, (i, r)) in rows.iter().enumerate() {
            if k > 0 {
                ui.add_space(GAP);
            }
            set = row(ui, host, *i, r, Some(r.menu()).filter(|m| !m.is_empty())).or(set);
        }
        apply(ui, host, set);
        Found::Some
    }

    /// What swings, folded up or open.
    pub fn moves(&mut self, ui: &mut Ui, host: &mut Host) {
        if shapes::head(ui, tr(MOVEMENT), None, self.moves) {
            self.moves = !self.moves;
            ui.ctx().request_repaint();
        }
        if !self.moves {
            return;
        }
        ui.add_space(8.0);
        shapes::says(ui, tr(SWINGS));
        ui.add_space(8.0);
        let all: Vec<Swing> = host.swings().into_iter().map(|s| s.0).collect();
        if all.len() > 1 {
            let on = all.iter().any(|w| !host.is_still(*w));
            if super::clothes::switch_row(ui, ("home-moves", usize::MAX), tr(ALL_MOVEMENT), None, on) {
                host.hold_still(&all, on);
            }
            ui.add_space(GAP);
        }
        swings(ui, host, &all);
    }

    pub fn found_moves(&self, ui: &mut Ui, host: &mut Host, find: &str) -> Found {
        let all: Vec<Swing> = host.swings().into_iter().map(|s| s.0).filter(|w| called(*w).to_lowercase().contains(find)).collect();
        if all.is_empty() {
            return Found::None;
        }
        super::clothes::heading(ui, tr(MOVEMENT));
        swings(ui, host, &all);
        Found::Some
    }
}

fn swings(ui: &mut Ui, host: &mut Host, all: &[Swing]) {
    for (k, what) in all.iter().enumerate() {
        if k > 0 {
            ui.add_space(GAP);
        }
        let still = host.is_still(*what);
        if super::clothes::switch_row(ui, ("home-moves", *what as usize), called(*what), (*what == Swing::Clothes).then(|| tr(CLOTHES_ARE)), !still) {
            host.hold_still(&[*what], !still);
            ui.ctx().request_repaint();
        }
    }
}

/// That the avatar does not follow a slider of its menu while it moves: it is read again with where it was let go of.
fn later<'a>(ui: &mut Ui, mut rows: impl Iterator<Item = &'a Row>) {
    if rows.any(|r| matches!(r.is, Is::Slider(_))) {
        shapes::says(ui, tr(shapes::LATER));
        ui.add_space(4.0);
    }
}

/// What is set to what (none: as in the game), and whether by a slider.
type Set = (Item, Option<f32>, bool);

fn apply(ui: &Ui, host: &mut Host, set: Option<Set>) {
    let held = ui.input(|i| i.pointer.any_down());
    match set {
        Some((item, to, slides)) => {
            host.set_param(&item, to, held && to.is_some() && slides);
            ui.ctx().request_repaint();
        }
        None if !held => host.let_go_of_menu(),
        None => {}
    }
}

fn is_on(now: f32, item: &Item) -> bool {
    (now - item.value).abs() < 1e-3
}

/// One row of the menu: what it is to be set to, where it was pressed. `of`: the menu it is in, where no heading says so.
fn row(ui: &mut Ui, host: &Host, i: usize, r: &Row, of: Option<&str>) -> Option<Set> {
    match &r.is {
        Is::Switch(item) => {
            let on = is_on(host.param(item).0, item);
            let beside = if r.partly { Some(tr(PARTLY)) } else { of };
            super::clothes::switch_row(ui, ("home-menu", i), &r.name, beside, on).then(|| (item.clone(), Some(if on { 0.0 } else { item.value }), false))
        }
        Is::Slider(item) => {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), shapes::SLIDER), Sense::hover());
            if !ui.is_rect_visible(rect) {
                return None;
            }
            let (now, changed) = host.param(item);
            let beside = if r.partly { Some(tr(PARTLY)) } else { of };
            let to = shapes::row(ui, rect, ("home-menu", i), &r.name, beside, now, changed)?;
            Some((item.clone(), to, true))
        }
        Is::Choice(all) => choice(ui, host, i, r, all, of),
    }
}

/// A choice: its name, and under it one chip for each. The one that is on is off once it is pressed again, as in the game.
fn choice(ui: &mut Ui, host: &Host, i: usize, r: &Row, all: &[Item], of: Option<&str>) -> Option<Set> {
    const PAD: f32 = 16.0;
    let at = ui.painter().add(egui::Shape::Noop);
    let whole = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0));
    ui.add_space(12.0);
    let (line, _) = ui.allocate_exact_size(vec2(whole.width(), 18.0), Sense::hover());
    let name = Txt::new(r.name.as_str(), 13.5).weight(weight::MEDIUM).color(theme::fg_2());
    let beside = if r.partly { Some(tr(PARTLY)) } else { of };
    let room = line.width() - 2.0 * PAD;
    let end = widgets::text_truncated(ui.painter(), pos2(line.left() + PAD, line.center().y), Align2::LEFT_CENTER, &name, room * if beside.is_some() { 0.62 } else { 1.0 }).right();
    if let Some(words) = beside {
        let words = Txt::new(words, 12.0).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(end + 8.0, line.center().y), Align2::LEFT_CENTER, &words, line.right() - PAD - end - 8.0);
    }
    ui.add_space(8.0);
    let chips: Vec<(Option<&str>, &str, bool)> = all.iter().map(|c| (None, c.name.as_str(), is_on(host.param(c).0, c))).collect();
    let room = Rect::from_min_size(pos2(whole.left() + PAD, ui.cursor().top()), vec2(whole.width() - 2.0 * PAD, 0.0));
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt(("home-menu", i)));
    let pressed = super::feedback::chips(&mut inside, "home-menu-choice", &chips);
    let bottom = inside.min_rect().bottom();
    ui.add_space(bottom - room.top() + 12.0);
    widgets::frame_at(ui.painter(), at, Rect::from_min_max(whole.min, pos2(whole.right(), bottom + 12.0)), 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.30));
    pressed.map(|k| (all[k].clone(), Some(if chips[k].2 { 0.0 } else { all[k].value }), false))
}
