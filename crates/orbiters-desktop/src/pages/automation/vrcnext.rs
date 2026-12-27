//! The page's VRCNext tab: what runs in N4N0 and what runs in VRCNext side by side, one button a flow to move it (batch 1237, Enzo: "make
//! sure it's removed from VRCNext so the actions are not made 2 times"). The service does it (`controller/flows_moves.rs`); here is only
//! what it says. On show, it asks every few seconds how things are there; off show, nothing does.

use super::draw::{self, Tint};
use super::{Do, Kept, Row};
use crate::automations_view::{Command, Moving, Own, Reads, Theirs, Vrcnext};
use crate::pages::launcher;
use crate::pages::Cx;
use egui::{pos2, vec2, Color32, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::flows::moves::{Hold, Stage, Way};
use orbiters_n4n0_core::flows::vrcnext::FLOWS_MOST;
use orbiters_n4n0_core::flows::{self, Flow};
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};

/// How often it is asked again, on show.
const AGAIN: f64 = 5.0;
/// Side by side from this width on, and the gap between the two.
const BESIDE: f32 = 780.0;
const GAP: f32 = 12.0;
const TEXT_X: f32 = draw::PAIR_W + 14.0;
const BUTTON_H: f32 = 36.0;

/// A flow of either side.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Theirs(String),
    Ours(Own),
}

#[derive(Default)]
pub struct Tab {
    /// When it was asked last.
    asked: Option<f64>,
    /// The flow whose Move was pressed though another uses its switch: it asks once more, in its row.
    sure: Option<Which>,
}

impl Tab {
    /// As its Move was just pressed (screenshots, tests).
    pub fn stage(&mut self, which: Which) {
        self.sure = Some(which);
    }

    pub fn left(&mut self) {
        *self = Tab::default();
    }
}

/// What is under a flow, and its button.
struct Foot {
    says: String,
    color: Color32,
    /// `(what it does, its label, its picture, how it stands out)`, the last at the right.
    buttons: Vec<(Press, &'static str, Option<&'static str>, Variant)>,
}

enum Press {
    Do(Command),
    Sure,
    NotSure,
}

pub(super) fn show(ui: &mut Ui, cx: &Cx, launcher: &mut launcher::State, mut index: usize, list: &[Row], tab: &mut Tab, now: i64, todo: &mut Vec<Do>) {
    let ctx = ui.ctx().clone();
    let st = &cx.snap.automations;
    let Some(there) = &st.vrcnext else { return };
    let t = anim::time(&ctx);
    if tab.asked.is_none_or(|at| t - at >= AGAIN || t < at) {
        tab.asked = Some(t);
        todo.push(Do::Ask(Command::Vrcnext));
    }
    crate::pages::frame_in(&ctx, AGAIN - (t - tab.asked.unwrap_or(t)));

    if let Some((head, says)) = state_says(there, st.moves_lost) {
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
            ui.add_space(-6.0);
            let (dot, _) = ui.allocate_exact_size(vec2(0.0, 0.0), Sense::hover());
            ui.painter().circle_filled(pos2(dot.left() + 5.0, dot.top() + 10.0), 4.5, theme::WARN);
            let width = ui.available_width() - 22.0;
            let pieces = [(head.to_string(), true), (format!("  {says}"), false)];
            let g = ui.painter().layout_job(widgets::pieces_job(&pieces, 14.0, 20.0, [theme::fg(), theme::fg_2()], width, 4));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(r.min + vec2(22.0, 0.0), g, theme::fg());
            ui.add_space(2.0);
        });
        index += 1;
    }
    let both: Vec<&Moving> = st.moves.iter().filter(|m| m.stage == Stage::Both).collect();
    if !both.is_empty() {
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
            for (n, m) in both.iter().enumerate() {
                if n > 0 {
                    ui.add_space(14.0);
                }
                which_stays(ui, m, todo);
            }
        });
        index += 1;
    }
    if matches!(there.file, Reads::Known) {
        let width = ui.available_width();
        if width >= BESIDE {
            let w = (width - GAP) * 0.5;
            let at = ui.cursor().min;
            let mut h: f32 = 0.0;
            for side in 0..2 {
                let x = at.x + side as f32 * (w + GAP);
                let mut half = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, at.y), vec2(w, 100_000.0))).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(("vrcnext-side", side)));
                column(&mut half, cx, launcher, index + side, side == 1, there, list, tab, todo);
                h = h.max(half.min_rect().height());
            }
            ui.allocate_exact_size(vec2(width, h), Sense::hover());
        } else {
            column(ui, cx, launcher, index, false, there, list, tab, todo);
            column(ui, cx, launcher, index + 1, true, there, list, tab, todo);
        }
        index += 2;
    }
    let mut done: Vec<&Moving> = st.moves.iter().filter(|m| m.stage == Stage::Done || (m.open() && !in_a_row(m, there, list))).collect();
    done.sort_by_key(|m| std::cmp::Reverse((m.open(), m.at, m.id)));
    if !done.is_empty() {
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
            heading(ui, tr("What moved"), tr("Undo puts a flow back where it was, as it was."));
            for (n, m) in done.iter().enumerate() {
                moved(ui, m, n > 0, there, now, todo);
            }
            ui.add_space(-4.0);
        });
    }
}

/// What stands in the way, in its card over the lists.
fn state_says(there: &Vrcnext, lost: bool) -> Option<(&'static str, &'static str)> {
    if lost {
        return Some((tr("Nothing can move now"), tr("The list of moves could not be read on this computer, so nothing is moved.")));
    }
    match there.file {
        Reads::Strange => Some((tr("This VRCNext is not known here yet"), tr("It keeps its flows in a way N4N0 does not know, so N4N0 leaves its file alone. Nothing in it was changed."))),
        Reads::Failed => Some((tr("VRCNext’s flows could not be read"), tr("N4N0 looks again while this page is open."))),
        _ if there.open => Some((tr("VRCNext is open"), tr("It would overwrite a change made now, so moves finish when you close it."))),
        _ => None,
    }
}

fn in_a_row(m: &Moving, there: &Vrcnext, list: &[Row]) -> bool {
    match m.way {
        Way::Here => there.theirs.iter().any(|t| t.id == m.theirs),
        Way::There => list.iter().any(|r| matches!(r.kept, Kept::Flow(id) if m.ours.contains(&id))),
    }
}

fn heading(ui: &mut Ui, text: &str, says: &str) {
    let width = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    widgets::text_truncated(ui.painter(), r.left_center(), egui::Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(text), 16.0).weight(weight::SEMIBOLD), width);
    crate::pages::auto_accept::para(ui, says, 13.0, theme::fg_3());
    ui.add_space(8.0);
}

/// One of the two lists.
#[allow(clippy::too_many_arguments)]
fn column(ui: &mut Ui, cx: &Cx, launcher: &mut launcher::State, index: usize, theirs: bool, there: &Vrcnext, list: &[Row], tab: &mut Tab, todo: &mut Vec<Do>) {
    let moves = &cx.snap.automations.moves;
    let lost = cx.snap.automations.moves_lost;
    crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
        if theirs {
            let n = there.theirs.len();
            let count = tr_n("{count} flow", "{count} flows", n as u64);
            let says = format!("{count} · {}", orbiters_i18n::tr!("it holds {count} at most", count = FLOWS_MOST));
            heading(ui, tr("Runs in VRCNext"), &says);
            for (i, t) in there.theirs.iter().enumerate() {
                let which = Which::Theirs(t.id.clone());
                let going = moves.iter().find(|m| m.theirs == t.id && m.stage != Stage::Done);
                let foot = going.map(waits).unwrap_or_else(|| their_foot(t, tab.sure.as_ref() == Some(&which), lost));
                let of = t.flows.first();
                // What it is called there says it to who made it; what it does, below.
                let does = match t.flows.as_slice() {
                    [] => None,
                    [one] => Some(flows::pieces(&one.sentence())),
                    more => Some(vec![(tr_n("Becomes {count} flow here", "Becomes {count} flows here, one for each thing that starts it", more.len() as u64), false)]),
                };
                let name = if t.name.trim().is_empty() { tr("A flow without a name").to_string() } else { t.name.trim().to_string() };
                entry(ui, launcher, &which, i > 0, of, t.on, vec![(name, true)], does, foot, tab, todo);
            }
        } else {
            heading(ui, tr("Runs in N4N0"), &tr_n("{count} flow", "{count} flows", list.len() as u64));
            for (i, row) in list.iter().enumerate() {
                let own = match row.kept {
                    Kept::Flow(id) => Own::Flow(id),
                    Kept::Rule(id) => Own::Rule(id),
                    Kept::Alert(id) => Own::Watch(id),
                };
                let which = Which::Ours(own);
                let going = moves.iter().find(|m| m.stage != Stage::Done && matches!(own, Own::Flow(id) if m.ours.contains(&id)));
                let fits = there.ours.iter().find(|o| o.own == own);
                let foot = going.map(waits).unwrap_or_else(|| match fits {
                    Some(fits) if fits.full.is_some() => Foot { says: fits.full.clone().unwrap_or_default(), color: theme::fg_3(), buttons: Vec::new() },
                    Some(fits) => foot(Command::Give { own }, Way::There, &fits.not, &fits.shared, tab.sure.as_ref() == Some(&which), None, lost),
                    // Made a moment ago: the next look says whether it fits.
                    None => Foot { says: String::new(), color: theme::fg_3(), buttons: Vec::new() },
                });
                entry(ui, launcher, &which, i > 0, Some(&row.flow), row.flow.on, flows::pieces(&row.flow.sentence()), None, foot, tab, todo);
            }
        }
        ui.add_space(-4.0);
    });
}

fn their_foot(t: &Theirs, sure: bool, lost: bool) -> Foot {
    let mut notes: Vec<&str> = Vec::new();
    if t.asks {
        notes.push(tr("N4N0 will ask you first, every time"));
    }
    if t.loose {
        notes.push(tr("Blocks that nothing starts stay behind"));
    }
    foot(Command::Bring { theirs: t.id.clone() }, Way::Here, &t.not, &t.shared, sure, (!notes.is_empty()).then(|| notes.join(" · ")), lost)
}

/// Whether it can go, and its button.
fn foot(go: Command, way: Way, not: &[String], shared: &[String], sure: bool, note: Option<String>, lost: bool) -> Foot {
    if !not.is_empty() {
        let blocks = not.join(", ");
        let says = match way {
            Way::Here => orbiters_i18n::tr!("Stays in VRCNext. Not in N4N0: {blocks}", blocks = blocks),
            Way::There => orbiters_i18n::tr!("Stays in N4N0. Not in VRCNext: {blocks}", blocks = blocks),
        };
        return Foot { says, color: theme::fg_3(), buttons: Vec::new() };
    }
    if sure && !shared.is_empty() {
        let names = shared.iter().map(|n| orbiters_i18n::tr!("“{words}”", words = n)).collect::<Vec<_>>().join(", ");
        let says = orbiters_i18n::tr!("Another flow uses {switches} too. Once they are in two apps, each app turns its own.", switches = names);
        return Foot { says, color: theme::fg_2(), buttons: vec![(Press::NotSure, tr("Cancel"), None, Variant::Secondary), (Press::Do(go), tr("Move anyway"), None, Variant::Primary)] };
    }
    let (label, icon) = match way {
        Way::Here => (tr("Move to N4N0"), icons::ARROW_LEFT),
        Way::There => (tr("Move to VRCNext"), icons::ARROW_RIGHT),
    };
    let press = if shared.is_empty() { Press::Do(go) } else { Press::Sure };
    let buttons = if lost { Vec::new() } else { vec![(press, label, Some(icon), Variant::Secondary)] };
    Foot { says: note.unwrap_or_else(|| tr("Fits whole").into()), color: theme::fg_3(), buttons }
}

/// A flow that moves, or that is on in both.
fn waits(m: &Moving) -> Foot {
    let says = match (m.stage, m.hold, m.way) {
        (Stage::Both, ..) => tr("On in both: choose above which one stays"),
        (_, Some(Hold::Unread), _) => tr("Waits: VRCNext’s file cannot be read now"),
        (Stage::Going, ..) => tr("Finishes when you close VRCNext"),
        (_, None, _) => tr("Moving…"),
        (_, _, Way::Here) => tr("Moves here when you close VRCNext"),
        (_, _, Way::There) => tr("Moves there when you close VRCNext"),
    };
    let buttons = if m.stage == Stage::Waiting { vec![(Press::Do(Command::MoveStop { id: m.id }), tr("Cancel"), Some(icons::X), Variant::Secondary)] } else { Vec::new() };
    Foot { says: says.into(), color: theme::WARN, buttons }
}

/// A flow of either list: its two tiles, what it is, and under them whether it can go and its button.
#[allow(clippy::too_many_arguments)]
fn entry(ui: &mut Ui, launcher: &mut launcher::State, which: &Which, line: bool, flow: Option<&Flow>, on: bool, title: Vec<(String, bool)>, does: Option<Vec<(String, bool)>>, foot: Foot, tab: &mut Tab, todo: &mut Vec<Do>) {
    let width = ui.available_width();
    let text_w = (width - TEXT_X).max(80.0);
    let inks = if on { [theme::fg(), theme::fg_2()] } else { [theme::fg_3(), theme::fg_3()] };
    let head = ui.painter().layout_job(widgets::pieces_job(&title, 14.5, 21.0, inks, text_w, 3));
    let does = does.map(|d| ui.painter().layout_job(widgets::pieces_job(&d, 13.0, 19.0, [inks[1], theme::fg_3()], text_w, 3)));
    let text_h = head.size().y + does.as_ref().map_or(0.0, |d| d.size().y + 2.0);
    let top_h = text_h.max(draw::TILE);
    let buttons: Vec<Button> = foot
        .buttons
        .iter()
        .enumerate()
        .map(|(n, (_, label, icon, variant))| {
            let b = Button::new(label).variant(*variant).id_salt(("vrcnext-move", which, n));
            match icon { Some(i) => b.icon(i), None => b }
        })
        .collect();
    let widths: Vec<f32> = buttons.iter().map(|b| b.desired_width(ui)).collect();
    let buttons_w = widths.iter().sum::<f32>() + 8.0 * (widths.len().max(1) - 1) as f32;
    // What is said goes beside its button where there is room for it, else above.
    let quiet = foot.color == theme::fg_3() && !foot.says.is_empty();
    let says = if on || !quiet { foot.says } else { format!("{} · {}", tr("Off"), foot.says) };
    let says_txt = |w: f32| Txt::new(says.as_str(), 12.5).color(foot.color).line_height(18.0).job(w);
    let beside = width - buttons_w - 16.0;
    let is_beside = !buttons.is_empty() && widgets::text_size(ui, &Txt::new(says.as_str(), 12.5)).x <= beside * if beside > 180.0 { 2.0 } else { 1.0 };
    let note = ui.painter().layout_job(says_txt(if is_beside { beside } else { width }));
    let foot_h = match (buttons.is_empty(), is_beside) {
        (true, _) => note.size().y,
        (_, true) => note.size().y.max(BUTTON_H),
        _ => note.size().y + 8.0 + BUTTON_H,
    };
    let (r, _) = ui.allocate_exact_size(vec2(width, 14.0 + top_h + 10.0 + foot_h + 14.0), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter().clone();
    if line {
        p.hline(r.x_range(), r.top(), egui::Stroke::new(1.0, theme::white(0.05)));
    }
    let top = r.top() + 14.0;
    let tints = if on && flow.is_some() { [Tint::Accent, Tint::Plain] } else { [Tint::Off, Tint::Off] };
    let people: Vec<(&str, &str)> = flow.and_then(|f| f.start.who()).map(|w| w.people().iter().map(|p| (p.id.as_str(), p.name.as_str())).collect()).unwrap_or_default();
    let start = |at: Rect| {
        if !people.is_empty() {
            launcher::people_picture(&p, at, launcher, &people, icons::USERS, on);
        }
        !people.is_empty()
    };
    let glyphs = flow.map_or((icons::LOCK_SIMPLE, icons::MAGIC_WAND), |f| (draw::start_glyph(&f.start), f.steps.first().map_or(icons::MAGIC_WAND, draw::step_glyph)));
    let tiles_y = if text_h > draw::TILE + 6.0 { top + draw::TILE * 0.5 } else { top + top_h * 0.5 };
    draw::pair(&p, pos2(r.left(), tiles_y), start, glyphs.0, glyphs.1, tints);
    let at = pos2(r.left() + TEXT_X, top + (top_h - text_h) * 0.5);
    let below = at + vec2(0.0, head.size().y + 2.0);
    p.galley(at, head, theme::fg());
    if let Some(does) = does {
        p.galley(below, does, theme::fg_3());
    }
    let foot_top = top + top_h + 10.0;
    let note_y = if is_beside { foot_top + (foot_h - note.size().y) * 0.5 } else { foot_top };
    p.galley(pos2(r.left(), note_y), note, foot.color);
    let y = foot_top + foot_h - BUTTON_H;
    let mut x = r.right() - buttons_w;
    for ((b, w), (press, ..)) in buttons.into_iter().zip(widths).zip(foot.buttons) {
        let hit = widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(x, y), vec2(w, BUTTON_H))));
        x += w + 8.0;
        if !hit {
            continue;
        }
        match press {
            Press::Sure => tab.sure = Some(which.clone()),
            Press::NotSure => tab.sure = None,
            Press::Do(c) => {
                tab.sure = None;
                todo.push(Do::Ask(c));
            }
        }
    }
}

/// A flow that is on in both: the person says which one stays.
fn which_stays(ui: &mut Ui, m: &Moving, todo: &mut Vec<Do>) {
    let width = ui.available_width();
    let pieces = [(m.name.clone(), true), (format!(" {}", tr("is on in VRCNext again, so N4N0 paused it here. Which one stays?")), false)];
    let g = ui.painter().layout_job(widgets::pieces_job(&pieces, 14.5, 21.0, [theme::fg(), theme::fg_2()], width, 4));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y + 12.0 + 40.0), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg());
    let mut x = r.left();
    for (way, label, variant) in [(Way::Here, tr("The one in N4N0"), Variant::Primary), (Way::There, tr("The one in VRCNext"), Variant::Secondary)] {
        let b = Button::new(label).variant(variant).id_salt(("vrcnext-keep", m.id, way == Way::Here));
        let w = b.desired_width(ui);
        if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(x, r.bottom() - 40.0), vec2(w, 40.0)))) {
            todo.push(Do::Ask(Command::MoveKeep { id: m.id, way }));
        }
        x += w + 8.0;
    }
}

/// A line of "What moved".
fn moved(ui: &mut Ui, m: &Moving, line: bool, there: &Vrcnext, now: i64, todo: &mut Vec<Do>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter().clone();
    if line {
        p.hline(r.x_range(), r.top(), egui::Stroke::new(1.0, theme::white(0.05)));
    }
    let (label, icon, press) = if m.open() { (tr("Cancel"), icons::X, Command::MoveStop { id: m.id }) } else { (tr("Undo"), icons::ARROW_COUNTER_CLOCKWISE, Command::MoveBack { id: m.id }) };
    let b = Button::new(label).icon(icon).variant(Variant::Secondary).id_salt(("vrcnext-back", m.id));
    // One that began is finished; nothing else may touch a file not known here.
    let can = if m.open() { m.stage == Stage::Waiting } else { matches!(there.file, Reads::Known) };
    let w = if can { b.desired_width(ui) } else { 0.0 };
    let room = r.width() - w - 16.0;
    let says = if m.open() {
        waits(m).says
    } else {
        let when = crate::pages::ago(ui.ctx(), m.at.max(0) as u64, now.max(0) as u64);
        match m.way {
            Way::Here => orbiters_i18n::tr!("To N4N0 · {when}", when = when),
            Way::There => orbiters_i18n::tr!("To VRCNext · {when}", when = when),
        }
    };
    let name = if m.name.trim().is_empty() { tr("A flow without a name") } else { m.name.trim() };
    widgets::text_truncated(&p, pos2(r.left(), r.center().y - 10.0), egui::Align2::LEFT_CENTER, &Txt::new(name, 14.0), room);
    widgets::text_truncated(&p, pos2(r.left(), r.center().y + 10.0), egui::Align2::LEFT_CENTER, &Txt::new(says, 12.5).color(if m.open() { theme::WARN } else { theme::fg_3() }), room);
    if can && widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(r.right() - w, r.center().y - BUTTON_H * 0.5), vec2(w, BUTTON_H)))) {
        todo.push(Do::Ask(press));
    }
}
