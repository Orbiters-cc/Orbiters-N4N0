//! A choice among many found by typing its name (batch 1260, owner: "Make the discord room selection drop down an autocomplete
//! dropdown, so the user can find it easier by starting to type the name of the room"): at rest the field says what is chosen;
//! pressed, or typed in, the names that match stand under it, in the form's own flow (they push what is below down: no list
//! over the form, no scroll of its own). The best match is lit: the arrow keys move it, Enter takes it, Escape puts the field
//! back as it was. More than [`FIRST`] matches show the first ones and a row that shows the rest.

use egui::{pos2, vec2, Align2, CursorIcon, Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{fill, tr, tr_n};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, retro, widgets};

/// The matches shown before "Show all".
pub const FIRST: usize = 8;
const FIELD_H: f32 = 36.0;
const ROW_H: f32 = 34.0;
const PAD: f32 = 6.0;
const RADIUS: f32 = 14.0;

/// What is typed, while the field is open.
#[derive(Clone, Debug, Default, PartialEq)]
struct Typing {
    open: bool,
    text: String,
    /// The lit match, among those that match now.
    at: usize,
    all: bool,
    /// The lit row is to be brought into view (it opened, or a key moved it).
    follow: bool,
}

/// `text` as it is compared: small letters, and one space for whatever stands between its words ("event-news", "📢・event_news").
fn plain(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    spaced.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The places in `names` of those `typed` finds, best first: the names that start with it, then those with a word that does,
/// then those that have it anywhere; each kind in the order given. Every word typed must be there. All of them when nothing
/// was typed.
pub fn matches(names: &[&str], typed: &str) -> Vec<usize> {
    let typed = plain(typed);
    if typed.is_empty() {
        return (0..names.len()).collect();
    }
    let words: Vec<&str> = typed.split(' ').collect();
    let mut found: Vec<(u8, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(i, name)| {
            let name = plain(name);
            if name.starts_with(&typed) {
                return Some((0, i));
            }
            let has = |word: &str| name.contains(word);
            let starts = |word: &str| name.split(' ').any(|w| w.starts_with(word));
            words.iter().all(|w| starts(w)).then_some((1, i)).or_else(|| words.iter().all(|w| has(w)).then_some((2, i)))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, i)| i).collect()
}

/// What a key did to the lit match among `found`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Up,
    Down,
}

/// The lit match after `step`: from the last to the first and back.
fn stepped(at: usize, found: usize, step: Step) -> usize {
    if found == 0 {
        return 0;
    }
    let at = at.min(found - 1);
    match step {
        Step::Down => (at + 1) % found,
        Step::Up => (at + found - 1) % found,
    }
}

/// Screenshots: the field `id` open with `text` typed, its `at`th match lit.
pub fn stand_in(ctx: &egui::Context, id: Id, text: &str, at: usize) {
    ctx.data_mut(|d| d.insert_temp(id, Typing { open: true, text: text.into(), at, all: false, follow: true }));
}

/// The field, `width` wide, in the flow of `ui`: `names` are what can be chosen, `selected` the one that is, `hint` what stands
/// there while none is, `none` what is said when nothing matches what was `{typed}`. The one picked this frame.
#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, id: Id, width: f32, names: &[&str], selected: Option<usize>, hint: &str, none: &str, enabled: bool) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let edit = id.with("edit");
    let mut t: Typing = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let was = t.clone();
    let (rect, _) = ui.allocate_exact_size(vec2(width, FIELD_H), Sense::hover());
    widgets::mark_control("pick-field", "text-field", rect);
    let shown = selected.and_then(|i| names.get(i)).copied();
    widgets::note_control(&ctx, shown.unwrap_or(hint), rect, enabled);
    let mut picked = None;

    // The keys, before the text takes them.
    let focused = enabled && ui.memory(|m| m.has_focus(edit));
    let mut found = if t.open { matches(names, &t.text) } else { Vec::new() };
    if focused && t.open {
        ui.input_mut(|i| {
            for (key, step) in [(Key::ArrowDown, Step::Down), (Key::ArrowUp, Step::Up)] {
                while i.consume_key(Modifiers::NONE, key) {
                    t.at = stepped(t.at, found.len(), step);
                    t.follow = true;
                }
            }
        });
        // One past the first ones is reached by the keys too.
        t.all |= t.at >= FIRST;
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            picked = found.get(t.at).copied();
            t.open &= picked.is_none();
        }
        if !t.open {
            ui.memory_mut(|m| m.surrender_focus(edit));
        }
    } else if focused && !t.open && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::NONE, Key::Enter)) {
        t = Typing { open: true, follow: true, ..Default::default() };
    }

    // (Escape has taken the focus away already.)
    if t.open && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        t.open = false;
        ui.memory_mut(|m| m.surrender_focus(edit));
    }

    // The field: what is chosen at rest, what is typed while it is open.
    let hover = anim::toggle(&ctx, id.with("hover"), enabled && ui.rect_contains_pointer(rect), Spring::SNAPPY);
    let ring = anim::toggle(&ctx, id.with("ring"), focused && (t.open || was.open), Spring::SNAPPY);
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.45);
    }
    p.rect_filled(rect, theme::radius(12.0), theme::mix(theme::ink_750(), theme::ink_700(), hover * 0.6));
    if retro::on() {
        retro::field(&p, rect, 12.0, ring);
    } else if ring > 0.01 {
        p.rect_stroke(rect, theme::radius(12.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), 0.8 * ring)), egui::StrokeKind::Outside);
    }
    let glyph = match shown {
        _ if t.open => icons::MAGNIFYING_GLASS,
        Some(name) if !name.starts_with('#') => icons::PROHIBIT,
        _ => icons::HASH,
    };
    widgets::icon(&p, pos2(rect.left() + 18.0, rect.center().y), glyph, 14.0, theme::fg_4());
    let caret = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(28.0, 28.0));
    widgets::icon(&p, caret.center(), if t.open { icons::CARET_UP } else { icons::CARET_DOWN }, 12.0, theme::fg_3());
    let inner = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), pos2(caret.left(), rect.bottom()));
    let bare = |name: &str| name.trim_start_matches('#').to_string();
    let mut text = if t.open { t.text.clone() } else { shown.map(bare).unwrap_or_default() };
    let before = text.clone();
    // While it is open and nothing is typed, what is chosen stands behind, faint.
    let behind = if t.open { shown.map(bare).unwrap_or_else(|| hint.to_string()) } else { hint.to_string() };
    let font = theme::font(13.0, weight::REGULAR);
    let head = ui.interact(rect, id.with("head"), if enabled { Sense::click() } else { Sense::hover() });
    let mut typed_in = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id.with("text")));
    if !enabled {
        typed_in.disable();
    }
    let resp = typed_in.put(
        inner,
        egui::TextEdit::singleline(&mut text)
            .id(edit)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(behind).color(theme::fg_3()).font(font.clone()))
            .font(font)
            .text_color(theme::fg())
            .desired_width(inner.width())
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER),
    );
    let pressed = enabled && (widgets::pressed(&head) || widgets::pressed(&resp));
    if pressed && !t.open {
        t = Typing { open: true, follow: true, ..Default::default() };
        resp.request_focus();
    } else if pressed && caret.contains(ui.input(|i| i.pointer.interact_pos()).unwrap_or(rect.min)) {
        t.open = false;
        ui.memory_mut(|m| m.surrender_focus(edit));
    } else if enabled && text != before {
        // Typed: from what was at rest, only what was added is looked for.
        let typed = if t.open { text } else { added(&before, &text) };
        t = Typing { open: true, text: typed, follow: true, ..Default::default() };
    }

    // The matches, in the form's flow.
    if t.open || was.open {
        found = matches(names, &t.text);
    }
    t.at = t.at.min(found.len().saturating_sub(1));
    let rows = if t.all { found.len() } else { found.len().min(FIRST) };
    let rest = found.len() > rows;
    let lines = rows.max(1) + usize::from(rest);
    let open = anim::toggle(&ctx, id.with("open"), t.open, Spring::SNAPPY).clamp(0.0, 1.0);
    let mut on_list = false;
    if open > 0.01 && (t.open || !found.is_empty()) {
        let full = lines as f32 * ROW_H + 2.0 * PAD;
        // (Its gap grows with it, whatever the form keeps between its rows.)
        ui.add_space(6.0 * open - ui.spacing().item_spacing.y);
        let (list, _) = ui.allocate_exact_size(vec2(width, full * open), Sense::hover());
        on_list = ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| list.contains(at));
        let clip = ui.clip_rect().intersect(list.expand(2.0));
        let mut inside = ui.new_child(UiBuilder::new().max_rect(list).id_salt(id.with("list")));
        inside.set_clip_rect(clip);
        inside.multiply_opacity(open);
        let lp = inside.painter().clone();
        widgets::frame(&lp, list, RADIUS, theme::ink_800());
        let row = |n: usize| Rect::from_min_size(pos2(list.left() + PAD, list.top() + PAD + n as f32 * ROW_H), vec2(width - 2.0 * PAD, ROW_H));
        let inner_radius = orbiters_ui::looks::inner_radius(RADIUS, PAD, 9.0);
        if found.is_empty() {
            let words = fill(none, &[("typed", &t.text.trim())]);
            widgets::text_truncated(&lp, pos2(row(0).left() + 12.0, row(0).center().y), Align2::LEFT_CENTER, &Txt::new(words, 12.5).color(theme::fg_3()), row(0).width() - 24.0);
        }
        // What is brought into view: the field with everything under it, or the lit row where that is taller than the form shows.
        let whole = rect.union(list).expand(PAD);
        let aim = if whole.height() < ui.clip_rect().height() - 2.0 * PAD { whole } else { row(t.at) };
        if t.follow {
            ui.scroll_to_rect(aim, None);
        }
        let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        for (n, &i) in found.iter().take(rows).enumerate() {
            let r = row(n);
            if !clip.intersects(r) && !(t.follow && n == t.at) {
                continue;
            }
            let resp = inside.interact(r, id.with(("row", i)), if t.open { Sense::click() } else { Sense::hover() });
            // The pointer lights the row it moves onto; at rest it leaves the light to the keys.
            if resp.hovered() && moved {
                t.at = n;
            }
            let lit = anim::toggle(&ctx, id.with(("lit", i)), t.open && n == t.at, Spring::SNAPPY);
            if lit > 0.01 {
                lp.rect_filled(r, theme::radius(inner_radius), theme::alpha(theme::ink_600(), lit));
            }
            let chosen = selected == Some(i);
            let txt = Txt::new(names[i], 13.0).weight(if chosen { weight::SEMIBOLD } else { weight::MEDIUM }).color(if n == t.at || chosen { theme::fg() } else { theme::fg_2() });
            widgets::text_truncated(&lp, pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, &txt, r.width() - 44.0);
            if chosen {
                widgets::icon(&lp, pos2(r.right() - 16.0, r.center().y), icons::CHECK, 13.0, theme::accent());
            }
            widgets::note_control(&ctx, names[i], r, true);
            if widgets::pressed(&resp) {
                picked = Some(i);
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
        }
        if rest {
            let r = row(rows);
            let resp = inside.interact(r, id.with("rest"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let words = tr_n("Show the other one", "Show the {count} others", (found.len() - rows) as u64);
            widgets::text_truncated(&lp, pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(words, 12.5).weight(weight::MEDIUM).color(if resp.hovered() { theme::fg() } else { theme::accent() }), r.width() - 24.0);
            if widgets::pressed(&resp) {
                t.all = true;
            }
        }
        // Followed until it has its whole height and what is followed is in view; a wheel turned by then leads instead.
        let view = ui.clip_rect().y_range();
        let seen = view.contains(aim.top()) && view.contains(aim.bottom());
        t.follow &= (open < 0.99 || !seen) && ui.input(|i| i.smooth_scroll_delta.y == 0.0);
    }
    if picked.is_some() {
        t = Typing::default();
        ui.memory_mut(|m| m.surrender_focus(edit));
    } else if t.open && was.open && !pressed {
        // Left: a press elsewhere, or Tab. A press in the list keeps the keys in the field.
        let away = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at))) && !on_list;
        let tabbed = ui.input(|i| i.key_pressed(Key::Tab));
        if away || resp.lost_focus() && (tabbed || !on_list) {
            t.open = false;
        } else if !ui.memory(|m| m.has_focus(edit)) {
            resp.request_focus();
        }
    }
    if t.open {
        // Escape is the list's, not the dialog's around it.
        orbiters_ui::popup::note_open(&ctx);
    }
    if t != was {
        ctx.data_mut(|d| d.insert_temp(id, t));
        anim::wake(&ctx);
    }
    let head = head.on_hover_cursor(CursorIcon::Text);
    if !t_open(&ctx, id) && enabled {
        head.on_hover_text(tr("Type to find it"));
    }
    picked.filter(|i| Some(*i) != selected)
}

fn t_open(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<Typing>(id)).is_some_and(|t| t.open)
}

/// What `after` has that `before` had not, when letters were typed into a name at rest; else the whole of it.
fn added(before: &str, after: &str) -> String {
    let head = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).count();
    let tail = before.chars().rev().zip(after.chars().rev()).take_while(|(a, b)| a == b).count();
    let (long, short) = (after.chars().count(), before.chars().count());
    if long <= short {
        return String::new();
    }
    let tail = tail.min(short - head.min(short)).min(long - head);
    after.chars().skip(head).take(long - head - tail).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOMS: [&str; 6] = ["#general", "#📢・announcements", "#event-news", "#old-events", "#photo-prevent", "#meet_the_team"];

    fn found(typed: &str) -> Vec<&'static str> {
        matches(&ROOMS, typed).into_iter().map(|i| ROOMS[i]).collect()
    }

    /// The names that start with what is typed, then a word of theirs, then anywhere; whatever stands between the words, whatever
    /// the case, with or without the "#".
    #[test]
    fn typing_finds_the_room() {
        assert_eq!(found("").len(), ROOMS.len());
        assert_eq!(found("event"), ["#event-news", "#old-events", "#photo-prevent"]);
        assert_eq!(found("#EVENT news"), ["#event-news"]);
        assert_eq!(found("ann"), ["#📢・announcements"]);
        assert_eq!(found("team meet"), ["#meet_the_team"], "its words in any order");
        assert!(found("lighthouse").is_empty());
    }

    #[test]
    fn the_keys_go_round_the_matches() {
        assert_eq!(stepped(0, 3, Step::Down), 1);
        assert_eq!(stepped(2, 3, Step::Down), 0);
        assert_eq!(stepped(0, 3, Step::Up), 2);
        assert_eq!(stepped(9, 3, Step::Up), 1, "fewer match than before");
        assert_eq!(stepped(0, 0, Step::Down), 0);
    }

    #[test]
    fn letters_typed_into_a_name_at_rest_are_what_is_looked_for() {
        assert_eq!(added("general", "generale"), "e");
        assert_eq!(added("general", "egeneral"), "e");
        assert_eq!(added("general", "genera"), "");
        assert_eq!(added("", "eve"), "eve");
    }

    struct Host {
        ctx: egui::Context,
        n: u32,
        chosen: Option<usize>,
        below: f32,
    }

    impl Host {
        fn new() -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            Self { ctx, n: 0, chosen: Some(0), below: 0.0 }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Option<usize> {
            self.n += 1;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 700.0))), time: Some(self.n as f64 / 30.0), focused: true, events, ..Default::default() };
            let (mut picked, mut below) = (None, 0.0);
            let chosen = self.chosen;
            let mut out = self.ctx.run_ui(input, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                picked = show(ui, Id::unique("room"), 400.0, &ROOMS, chosen, "Choose a channel", "None: {typed}", true);
                below = ui.cursor().top();
            });
            out.textures_delta.clear();
            self.below = below;
            if picked.is_some() {
                self.chosen = picked;
            }
            picked
        }

        fn settle(&mut self) {
            for _ in 0..40 {
                self.frame(Vec::new());
            }
        }

        fn key(&mut self, key: Key) -> Option<usize> {
            let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            let picked = self.frame(vec![event(true)]);
            self.frame(vec![event(false)]).or(picked)
        }

        fn press(&mut self, at: egui::Pos2) -> Option<usize> {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            let picked = self.frame(vec![button(true)]);
            self.frame(vec![button(false)]).or(picked)
        }
    }

    /// Pressed, typed in, the arrows, Enter: the room is chosen by the keyboard alone; what is under the field moves down for the
    /// matches (no list over it, no scroll in it) and back.
    #[test]
    fn a_room_is_found_and_taken_by_the_keyboard() {
        let mut h = Host::new();
        h.settle();
        let rest = h.below;
        h.press(pos2(120.0, 20.0));
        h.settle();
        assert!(h.below > rest + ROOMS.len() as f32 * ROW_H, "the rooms stand under the field, in the flow");
        h.frame(vec![egui::Event::Text("event".into())]);
        h.settle();
        assert_eq!(h.key(Key::ArrowDown), None);
        assert_eq!(h.key(Key::Enter), Some(3), "#old-events, the second match");
        h.settle();
        assert!((h.below - rest).abs() < 1.0, "and back");
        // Escape leaves what was chosen; Enter on no match takes nothing.
        h.press(pos2(120.0, 20.0));
        h.frame(vec![egui::Event::Text("zzz".into())]);
        assert_eq!(h.key(Key::Enter), None);
        assert_eq!(h.key(Key::Escape), None);
        h.settle();
        assert_eq!(h.chosen, Some(3));
        assert!((h.below - rest).abs() < 1.0);
    }

    /// Far down a long form, as Create event's: the matches are brought into view as they open, and the lit one as the keys move it.
    #[test]
    fn the_matches_are_brought_into_view() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        widgets::watch_controls();
        let mut n = 0;
        let mut frame = |events: Vec<egui::Event>| {
            n += 1;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 400.0))), time: Some(n as f64 / 30.0), focused: true, events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                egui::ScrollArea::vertical().animated(false).auto_shrink([false, false]).show(ui, |ui| {
                    let top = ui.cursor().min;
                    let mut form = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(top, vec2(450.0, f32::INFINITY))));
                    form.add_space(3000.0);
                    show(&mut form, Id::unique("room"), 400.0, &ROOMS, None, "Choose a channel", "None: {typed}", true);
                    form.add_space(900.0);
                    let bottom = form.min_rect().bottom();
                    ui.allocate_rect(Rect::from_min_max(top, pos2(top.x + 450.0, bottom)), Sense::hover());
                });
            });
            out.textures_delta.clear();
        };
        for _ in 0..5 {
            frame(Vec::new());
        }
        stand_in(&ctx, Id::unique("room"), "event", 1);
        for _ in 0..40 {
            frame(Vec::new());
        }
        let lit = widgets::control(&ctx, "#old-events").expect("drawn").0;
        assert!(lit.top() > 0.0 && lit.bottom() < 400.0, "{lit:?}");
        // Near the foot of what is shown, all of them come into view, the field still over them.
        stand_in(&ctx, Id::unique("room"), "", 0);
        for _ in 0..40 {
            frame(Vec::new());
        }
        let (field, last) = (widgets::control(&ctx, "Choose a channel").expect("the field").0, widgets::control(&ctx, ROOMS[ROOMS.len() - 1]).expect("the last").0);
        assert!(field.top() > 0.0 && last.bottom() < 400.0, "{field:?} {last:?}");
    }

    #[test]
    fn a_press_on_a_match_takes_it_and_one_elsewhere_closes_the_field() {
        let mut h = Host::new();
        h.settle();
        let rest = h.below;
        h.press(pos2(120.0, 20.0));
        h.settle();
        let top = 8.0 + FIELD_H + 6.0 + PAD;
        assert_eq!(h.press(pos2(120.0, top + 2.5 * ROW_H)).or(h.chosen), Some(2));
        h.settle();
        assert!((h.below - rest).abs() < 1.0);
        h.press(pos2(120.0, 20.0));
        h.settle();
        h.press(pos2(460.0, 600.0));
        h.settle();
        assert!((h.below - rest).abs() < 1.0, "closed, nothing taken");
        assert_eq!(h.chosen, Some(2));
    }
}
