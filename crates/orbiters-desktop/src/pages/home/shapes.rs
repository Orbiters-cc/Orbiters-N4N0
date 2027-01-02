//! "Body shapes", a group of "Customize" ([`super::clothes`], batch 1317): the avatar's blend shapes, each a slider, but for those a
//! face moves. They are read from the avatar's project when the group is opened, and shown on the avatar on Home as they are moved
//! (`crate::home_character::sliders`). Nothing of the project or of the avatar in VRChat changes.
//!
//! An avatar has a hundred of them, and some have hundreds: they are part of the panel's one list, and only those in sight are drawn. The
//! panel's search finds them with the rest.

use crate::home_character::sliders::{Row, Shown};
use crate::home_character::Host;
use egui::{pos2, vec2, Align2, CursorIcon, Rect, Sense, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, IconButton};

pub const TITLE: &str = mark("Body shapes");
pub const ONLY_HERE: &str = mark("Only changes how N4N0 shows your avatar, not how VRChat does.");
pub const LATER: &str = mark("Your avatar changes once you let go of the slider.");
const READING: &str = mark("Reading the shapes from your Unity project…");
const NOWHERE: &str = mark("This avatar's Unity project isn't on this computer, so its shapes can't be changed here.");
const FAILED: &str = mark("The shapes couldn't be read from the Unity project.");
const NONE: &str = mark("This avatar has no shapes you can change.");
const UNDO: &str = mark("Undo this change");

const HEAD: f32 = 40.0;
const ROW: f32 = 60.0;
const GAP: f32 = 4.0;

#[derive(Default)]
pub struct State {
    pub open: bool,
    /// The rows in the order they are shown in, and for what that was: it does not change under a slider that is moved.
    order: Vec<usize>,
    of: Option<(String, usize)>,
}

/// Those that are found, changed ones first; each group by name, as the rows are.
fn order(rows: &[Row], find: &str, is_changed: impl Fn(&Row) -> bool) -> Vec<usize> {
    let find = find.trim().to_lowercase();
    let mut all: Vec<usize> = (0..rows.len()).filter(|i| rows[*i].name.to_lowercase().contains(&find)).collect();
    all.sort_by_key(|i| !is_changed(&rows[*i]));
    all
}

/// Which of `n` rows are in sight between `top` and `bottom` of their block, and one more on each side.
fn in_sight(n: usize, top: f32, bottom: f32) -> std::ops::Range<usize> {
    let row = |y: f32| (y / (ROW + GAP)).floor().max(0.0) as usize;
    row(top).saturating_sub(1).min(n)..(row(bottom) + 2).min(n)
}

pub(super) fn says(ui: &mut Ui, words: &str) {
    says_one_of(ui, words, words);
}

/// The same, as tall as it would be with `other`: nothing below moves when that is said instead.
pub(super) fn says_one_of(ui: &mut Ui, words: &str, other: &str) {
    let laid = |words: &str| ui.painter().layout_job(Txt::new(words, 12.5).color(theme::fg_3()).job(ui.available_width() - 4.0));
    let galley = laid(words);
    let tall = galley.size().y.max(laid(other).size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
    ui.painter().galley(rect.min + vec2(2.0, 0.0), galley, theme::fg_3());
}

/// A line with a turning circle: it is being read.
pub(super) fn reading(ui: &mut Ui, words: &str) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    orbiters_ui::feedback::spinner(ui.painter(), pos2(line.left() + 10.0, line.center().y), 7.0, 2.0, theme::fg_3());
    let words = Txt::new(words, 12.5).color(theme::fg_3());
    widgets::text_truncated(ui.painter(), pos2(line.left() + 28.0, line.center().y), Align2::LEFT_CENTER, &words, line.width() - 30.0);
}

/// The name of a group, which opens it, and how many are in it where that is known. Whether it was pressed.
pub(super) fn head(ui: &mut Ui, title: &str, count: Option<usize>, open: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::click());
    let ctx = ui.ctx().clone();
    widgets::note_control(&ctx, title, rect, true);
    let lit = resp.hovered() || resp.has_focus();
    let hover = anim::toggle(&ctx, resp.id.with("hover"), lit, Spring::SNAPPY).clamp(0.0, 1.0);
    widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.30 + 0.5 * hover));
    let mut right = rect.right() - 32.0;
    if let Some(n) = count.filter(|n| *n > 0) {
        let n = Txt::new(n.to_string(), 12.5).color(theme::fg_3());
        right = widgets::text(ui.painter(), pos2(right, rect.center().y), Align2::RIGHT_CENTER, &n).left() - 8.0;
    }
    let words = Txt::new(title, 13.5).weight(weight::MEDIUM);
    widgets::text_truncated(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, &words, right - rect.left() - 16.0);
    widgets::icon(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), if open { icons::CARET_DOWN } else { icons::CARET_RIGHT }, 13.0, theme::fg_3());
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::PointingHand);
    pressed
}

impl State {
    pub fn show(&mut self, ui: &mut Ui, host: &mut Host) {
        let count = if let Shown::There(rows) = host.shapes() { Some(rows.len()) } else { None };
        if head(ui, tr(TITLE), count, self.open) {
            self.open = !self.open;
            self.of = None;
            ui.ctx().request_repaint();
        }
        if !self.open {
            return;
        }
        ui.add_space(8.0);
        match host.shapes() {
            // (Known from the next frame on.)
            Shown::Closed => return,
            Shown::Reading => return reading(ui, tr(READING)),
            Shown::Nowhere => return says(ui, tr(NOWHERE)),
            Shown::Failed => return says(ui, tr(FAILED)),
            Shown::There([]) => return says(ui, tr(NONE)),
            Shown::There(_) => {}
        }
        // (Which of the two can change with the slider in the hand, which stays under it.)
        let (words, other) = if host.shapes_follow_later() { (LATER, ONLY_HERE) } else { (ONLY_HERE, LATER) };
        says_one_of(ui, tr(words), tr(other));
        ui.add_space(8.0);
        self.rows(ui, host, "");
    }

    /// Those that `find` finds, under their heading.
    pub fn found(&mut self, ui: &mut Ui, host: &mut Host, find: &str, heading: impl FnOnce(&mut Ui)) -> Found {
        match host.shapes() {
            Shown::Closed | Shown::Reading => Found::Reading,
            Shown::There(rows) if rows.iter().any(|r| r.name.to_lowercase().contains(&find.trim().to_lowercase())) => {
                heading(ui);
                self.rows(ui, host, find);
                Found::Some
            }
            _ => Found::None,
        }
    }

    fn rows(&mut self, ui: &mut Ui, host: &mut Host, find: &str) {
        let Shown::There(rows) = host.shapes() else { return };
        let of = (find.to_string(), rows.len());
        if self.of.as_ref() != Some(&of) {
            self.order = order(rows, find, |r| host.shape(r).1);
            self.of = Some(of);
        }
        let n = self.order.len();
        let (block, _) = ui.allocate_exact_size(vec2(ui.available_width(), (n as f32 * (ROW + GAP) - GAP).max(0.0)), Sense::hover());
        let seen = ui.clip_rect();
        let mut set = None;
        for k in in_sight(n, seen.top() - block.top(), seen.bottom() - block.top()) {
            let Some((i, r)) = self.order.get(k).and_then(|i| Some((*i, rows.get(*i)?))) else { continue };
            let rect = Rect::from_min_size(pos2(block.left(), block.top() + k as f32 * (ROW + GAP)), vec2(block.width(), ROW));
            let (value, changed) = host.shape(r);
            if let Some(to) = row(ui, rect, ("home-shape", i), &r.name, r.of.as_deref(), value, changed) {
                set = Some((i, to));
            }
        }
        let held = ui.input(|i| i.pointer.any_down());
        match set {
            Some((i, to)) => {
                host.set_shape(i, to, held && to.is_some());
                ui.ctx().request_repaint();
            }
            None if !held => host.let_go_of_shape(),
            None => {}
        }
    }
}

/// What a search has found in one group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Found {
    None,
    Some,
    /// It is not known yet.
    Reading,
}

/// How tall one is.
pub(super) const SLIDER: f32 = ROW;

/// One of them: its name, how much of it is on, and its slider under both. What it is set to; none in it: as in the game. `of`: what it
/// belongs to, where that is not plain.
pub(super) fn row(ui: &mut Ui, rect: Rect, salt: (&str, usize), name: &str, of: Option<&str>, value: f32, changed: bool) -> Option<Option<f32>> {
    widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.30));
    let line = rect.top() + 19.0;
    let mut set = None;
    let mut right = rect.right() - 16.0;
    let percent = Txt::new(format!("{}%", (value * 100.0).round() as i32), 12.5).color(if changed { theme::fg() } else { theme::fg_3() }); // i18n: not shown (a number)
    right = widgets::text(ui.painter(), pos2(right, line), Align2::RIGHT_CENTER, &percent).left().min(rect.right() - 16.0 - 34.0) - 8.0;
    if changed {
        let at = Rect::from_center_size(pos2(right - 12.0, line), vec2(24.0, 24.0));
        if widgets::activated(&IconButton::new(icons::ARROW_COUNTER_CLOCKWISE, UNDO).size(24.0, 12.0).id_salt((salt, "undo")).show_at(ui, at)) {
            set = Some(None);
        }
        right = at.left() - 6.0;
    }
    let left = rect.left() + 16.0;
    let name = Txt::new(name.trim(), 13.5).weight(weight::MEDIUM).color(if changed { theme::fg() } else { theme::fg_2() });
    let end = widgets::text_truncated(ui.painter(), pos2(left, line), Align2::LEFT_CENTER, &name, (right - left) * if of.is_some() { 0.62 } else { 1.0 }).right();
    if let Some(of) = of {
        let of = Txt::new(of.trim(), 12.0).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(end + 8.0, line), Align2::LEFT_CENTER, &of, right - end - 8.0);
    }
    let bar = Rect::from_min_max(pos2(left, rect.top() + 30.0), pos2(rect.right() - 16.0, rect.bottom() - 2.0));
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(bar).id_salt(salt));
    let mut to = value.clamp(0.0, 1.0);
    if widgets::slider_in(&mut inside, salt, &mut to, 0.0..=1.0, 0.01, bar.width(), 0.0, |_| String::new()) {
        set = Some(Some(to));
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Row {
        Row { name: name.into(), of: None, own: 0.0, all: vec![] }
    }

    #[test]
    fn changed_ones_come_first_and_a_search_finds_any_part_of_a_name() {
        let rows = ["Belly", "Hips", "Long nails", "Short nails"].map(named);
        assert_eq!(order(&rows, "", |r| r.name == "Long nails"), [2, 0, 1, 3]);
        assert_eq!(order(&rows, " NAIL", |r| r.name == "Short nails"), [3, 2]);
        assert!(order(&rows, "tail", |_| false).is_empty());
    }

    #[test]
    fn of_hundreds_only_those_in_sight_are_drawn() {
        assert_eq!(in_sight(600, -300.0, 200.0), 0..5);
        assert_eq!(in_sight(600, 6400.0, 6900.0), 99..109);
        assert_eq!(in_sight(600, 38400.0, 39000.0), 599..600);
        assert_eq!(in_sight(3, -900.0, -500.0), 0..2);
        assert_eq!(in_sight(0, 0.0, 500.0), 0..0);
    }
}
