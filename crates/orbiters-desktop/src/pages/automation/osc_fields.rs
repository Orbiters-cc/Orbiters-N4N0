//! What changes the OSC of a flow's blocks (batch 1239): whom a message comes from or goes to, its address, and what it says.

use super::editor::{chips_row, clip, number_row, same_kind, writes};
use crate::osc_routes_view::State;
use crate::pages::auto_accept;
use crate::pages::Cx;
use egui::Ui;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::osc::{Arg, Ear, Heard, Mouth, ADDRESS_MOST, VALUES_MOST, WORDS_MOST};
use orbiters_n4n0_core::flows::{self, Check, Flow, Goes, More, Start, Step};
use orbiters_n4n0_core::routes::{From, Place};
use orbiters_ui::theme;
use orbiters_ui::widgets::{self, Chip, SegOption};
use orbiters_ui::icons;
use std::collections::HashMap;

/// What was typed in the block's fields, by the block and the field ([`super::editor`]); OSC's own are numbered from here on.
type Texts = HashMap<(u64, u8), String>;
const NUMBER: u8 = 100;
const VALUES: u8 = 120;
/// Ports offered at most.
const OFFERED: usize = 6;

/// The programs the person's flows and routes hear (`hears`) or speak to already: chosen again with one press.
fn known(cx: &Cx, hears: bool) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    let mut add = |p: Person| {
        if !p.id.is_empty() && !flows::document::is_blank(&p.id) && !out.iter().any(|o| o.id == p.id) {
            out.push(p);
        }
    };
    let ear = |from: &Ear| match from { Ear::Port { port, .. } => port.clone(), Ear::Avatar => Person::default() };
    for f in &cx.snap.automations.flows {
        if hears {
            if let Start::Osc { from, .. } = &f.start {
                add(ear(from));
            }
            f.checks().for_each(|c| if let Check::More(More::Osc { from, .. }) = c { add(ear(from)) });
        } else {
            f.all_steps().for_each(|s| if let Step::Osc { to: Mouth::Program { program }, .. } = s { add(program.clone()) });
        }
    }
    for r in &cx.snap.osc_routes.routes {
        match (&r.route.from, hears) {
            (From::Port { port, .. }, true) => add(Person::new(&port.to_string(), "")),
            (_, false) => r.route.to.iter().for_each(|t| match &t.place {
                Place::Port { port } => add(Person::new(&port.to_string(), "")),
                Place::Device { ip, port } => add(Person::new(&format!("{ip}:{port}"), "")),
                _ => {}
            }),
            _ => {}
        }
    }
    out.truncate(OFFERED);
    out
}

/// Where a program is, and what the person calls it.
fn program(ui: &mut Ui, salt: &str, p: &mut Person, hint: &str, all: &[Person]) {
    let width = ui.available_width();
    let mut at = if flows::document::is_blank(&p.id) { String::new() } else { p.id.clone() };
    let was = at.clone();
    writes(ui, |ui| widgets::text_field(ui, ("flow-osc-at", salt), &mut at, hint, width, false));
    if at != was {
        p.id = at.trim().chars().take(40).collect();
    }
    ui.add_space(8.0);
    writes(ui, |ui| widgets::text_field(ui, ("flow-osc-name", salt), &mut p.name, tr("What you call it, such as Lights"), width, false));
    clip(&mut p.name, 40);
    let others: Vec<&Person> = all.iter().filter(|o| o.id != p.id).collect();
    if p.id.is_empty() && !others.is_empty() {
        ui.add_space(8.0);
        let names: Vec<String> = others.iter().map(|o| Mouth::Program { program: (*o).clone() }.says()).collect();
        if let Some(i) = chips_row(ui, names.iter().map(|n| Chip::new(n).icon(icons::BROADCAST).id_salt(("flow-osc-known", salt, n.as_str()))).collect()) {
            *p = others[i].clone();
        }
    }
}

/// VRChat, or a program: true once it is another of the two.
fn vrchat_or(ui: &mut Ui, salt: &str, program: bool) -> bool {
    let mut now = program;
    widgets::segmented(ui, ("flow-osc-place", salt), &mut now, &[SegOption::new(false, tr("VRChat")), SegOption::new(true, tr("Another program"))], false);
    now != program
}

fn ear(ui: &mut Ui, cx: &Cx, from: &mut Ear) {
    if vrchat_or(ui, "from", *from != Ear::Avatar) {
        *from = if *from == Ear::Avatar { Ear::Port { port: Person::default(), others: false } } else { Ear::Avatar };
    }
    let number = from.port();
    let Ear::Port { port, others } = from else { return };
    ui.add_space(10.0);
    program(ui, "from", port, tr("The port it sends to, such as 9010"), &known(cx, true));
    ui.add_space(8.0);
    widgets::segmented(ui, "flow-osc-others", others, &[SegOption::new(false, tr("From this computer")), SegOption::new(true, tr("From my network too"))], false);
    if let Some((_, state)) = cx.snap.automations.deaf.iter().find(|(p, _)| Some(*p) == number) {
        ui.add_space(8.0);
        auto_accept::para(ui, &deaf(state), 12.5, theme::DANGER);
    }
}

/// Why nothing is heard at a port.
pub(super) fn deaf(state: &State) -> String {
    match state {
        State::Taken { port, program, .. } => orbiters_i18n::tr!("Port {port} is already used by {program}", port = port, program = crate::osc_routes_view::holder(program)),
        State::Refused { port } => orbiters_i18n::tr!("This computer did not let N4N0 listen on port {port}", port = port),
        State::Not(no) => no.says(),
        _ => String::new(),
    }
}

fn address(ui: &mut Ui, salt: &str, text: &mut String, any: bool) {
    let width = ui.available_width();
    let was = text.clone();
    writes(ui, |ui| widgets::text_field(ui, ("flow-osc-address", salt), text, tr("Its address, such as /lamp/on"), width, false));
    if *text != was {
        // Written without its slash, or with a space at an end.
        let mut now: String = text.trim().chars().take(ADDRESS_MOST).collect();
        if !now.is_empty() && !now.starts_with(['/', '*']) {
            now.insert(0, '/');
        }
        *text = now;
    }
    if any && text.is_empty() {
        ui.add_space(6.0);
        auto_accept::para(ui, tr("A * stands for anything: /lamp/* is every message about the lamp."), 12.5, theme::fg_3());
    }
}

fn says(ui: &mut Ui, texts: &mut Texts, key: u64, is: &mut Heard, not: Option<&mut bool>) {
    let n = match is { Heard::Number { is: Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } } => *n, _ => flows::ONE / 2 };
    let words = match is { Heard::Text { text } => text.clone(), _ => String::new() };
    let number = |is: Goes| Heard::Number { is };
    let mut ways: Vec<(Heard, &str)> = match &not {
        None => vec![
            (Heard::Any, tr("Any message")),
            (number(Goes::On), tr("Turns on")),
            (number(Goes::Off), tr("Turns off")),
            (number(Goes::Equal { to: n }), tr("Becomes")),
            (number(Goes::Above { than: n }), tr("Goes above")),
            (number(Goes::Below { than: n }), tr("Goes below")),
            (number(Goes::Changes), tr("Changes")),
        ],
        Some(_) => vec![
            (number(Goes::On), tr("Is on")),
            (number(Goes::Off), tr("Is off")),
            (number(Goes::Equal { to: n }), tr("Is the number")),
            (number(Goes::Above { than: n }), tr("Is above")),
            (number(Goes::Below { than: n }), tr("Is below")),
        ],
    };
    ways.push((Heard::Text { text: words }, tr("Says a text")));
    let same = |a: &Heard, b: &Heard| match (a, b) { (Heard::Number { is: a }, Heard::Number { is: b }) => same_kind(a, b), (a, b) => same_kind(a, b) };
    let chips = ways.iter().map(|(w, l)| Chip::new(l).selected(same(w, is)).id_salt(("flow-osc-says", *l))).collect();
    if let Some(at) = chips_row(ui, chips) {
        *is = ways.swap_remove(at).0;
    }
    match is {
        Heard::Number { is: Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } } => {
            ui.add_space(10.0);
            number_row(ui, texts, (key, NUMBER), n, 1e6);
        }
        Heard::Text { text } => {
            ui.add_space(10.0);
            let width = ui.available_width();
            writes(ui, |ui| widgets::text_field(ui, "flow-osc-text", text, tr("The text, exactly"), width, false));
            clip(text, WORDS_MOST);
        }
        _ => {}
    }
    if let Some(not) = not {
        match is {
            Heard::Number { is: Goes::On | Goes::Off } => *not = false,
            _ => {
                ui.add_space(10.0);
                widgets::segmented(ui, "flow-osc-not", not, &[SegOption::new(false, tr("When it is")), SegOption::new(true, tr("When it is not"))], false);
            }
        }
    }
}

/// What a start hears.
pub(super) fn start(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, start: &mut Start) {
    let Start::Osc { from, address: at, is } = start else { return };
    ear(ui, cx, from);
    ui.add_space(12.0);
    address(ui, "start", at, true);
    ui.add_space(12.0);
    says(ui, texts, key, is, None);
    if matches!(is, Heard::Any | Heard::Number { is: Goes::Changes }) {
        ui.add_space(8.0);
        auto_accept::para(ui, tr("Messages that follow each other without a pause start it once."), 12.5, theme::fg_3());
    }
}

/// What a check looks at.
pub(super) fn check(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, more: &mut More) {
    let More::Osc { from, address: at, is, not } = more else { return };
    ear(ui, cx, from);
    ui.add_space(12.0);
    address(ui, "check", at, false);
    ui.add_space(12.0);
    says(ui, texts, key, is, Some(not));
    ui.add_space(8.0);
    auto_accept::para(ui, tr("It looks at the last value that came. Before one did, it does not hold."), 12.5, theme::fg_3());
}

/// What a step sends. `brings`: something comes with what starts the flow, that can be sent on.
pub(super) fn step(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, step: &mut Step, brings: bool) {
    let Step::Osc { to, address: at, values } = step else { return };
    if vrchat_or(ui, "to", *to != Mouth::Avatar) {
        *to = if *to == Mouth::Avatar { Mouth::Program { program: Person::default() } } else { Mouth::Avatar };
    }
    if let Mouth::Program { program: p } = to {
        ui.add_space(10.0);
        program(ui, "to", p, tr("Its port, such as 9010, or 192.168.1.20:9010"), &known(cx, false));
    }
    ui.add_space(12.0);
    address(ui, "step", at, false);
    ui.add_space(12.0);
    let mut gone = None;
    for (i, v) in values.iter_mut().enumerate() {
        let field = (key, VALUES + i as u8);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if *v == Arg::Came {
                ui.add_sized([200.0, 36.0], egui::Label::new(egui::RichText::new(tr("What came")).color(theme::fg()).font(theme::font(13.5, theme::weight::MEDIUM))));
            } else {
                let text = texts.entry(field).or_insert_with(|| written(v));
                let resp = writes(ui, |ui| widgets::text_field(ui, ("flow-osc-value", i), text, tr("A value"), 200.0, false));
                if resp.changed() {
                    clip(text, WORDS_MOST);
                    *v = read(text);
                }
                ui.add_sized([110.0, 36.0], egui::Label::new(egui::RichText::new(kind(v)).color(theme::fg_3()).font(theme::font(12.5, theme::weight::REGULAR))));
            }
            if widgets::activated(&widgets::IconButton::new(icons::X, tr("Remove")).size(32.0, 13.0).id_salt(("flow-osc-less", i)).show(ui)) {
                gone = Some(i);
            }
        });
        ui.add_space(6.0);
    }
    if let Some(i) = gone {
        values.remove(i);
        // Those after it moved up, with what is typed in them.
        texts.retain(|(k, n), _| *k != key || *n < VALUES);
    }
    if values.len() < VALUES_MOST {
        let mut chips = vec![Chip::new(tr("Add a value")).icon(icons::PLUS).id_salt("flow-osc-more")];
        if brings && !values.contains(&Arg::Came) {
            chips.push(Chip::new(tr("What came")).icon(icons::PLUS).id_salt("flow-osc-came"));
        }
        match chips_row(ui, chips) {
            Some(0) => values.push(Arg::Whole { to: 1 }),
            Some(_) => values.push(Arg::Came),
            None => {}
        }
    }
    if !values.is_empty() {
        ui.add_space(8.0);
        auto_accept::para(ui, tr("Write 1 for a whole number, 1.0 for a decimal one, on or off, or any text. In quotes it stays a text."), 12.5, theme::fg_3());
    }
}

/// The kind a value goes out as.
fn kind(v: &Arg) -> &'static str {
    match v {
        Arg::OnOff { .. } => tr("On or off"),
        Arg::Whole { .. } => tr("Whole number"),
        Arg::Decimal { .. } => tr("Decimal number"),
        Arg::Text { .. } => tr_ctx("osc value", "Text"),
        Arg::Came => "",
    }
}

/// `v` as it is typed.
fn written(v: &Arg) -> String {
    match v {
        Arg::Decimal { to } if to % flows::ONE == 0 => format!("{}.0", flows::number(*to)),
        Arg::Text { to } if !matches!(read(to), Arg::Text { .. }) || to.starts_with('"') => format!("\"{to}\""),
        v => v.says(),
    }
}

/// What was typed: a number, on or off in the person's language or in English, else a text.
fn read(text: &str) -> Arg {
    let t = text.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        return Arg::Text { to: inner.into() };
    }
    let low = t.to_lowercase();
    let is = |on: bool| low == Arg::OnOff { to: on }.says().to_lowercase();
    if is(true) || low == "on" || low == "true" { // i18n: not shown (what may be typed)
        return Arg::OnOff { to: true };
    }
    if is(false) || low == "off" || low == "false" { // i18n: not shown (what may be typed)
        return Arg::OnOff { to: false };
    }
    if let Ok(to) = t.parse::<i32>() {
        return Arg::Whole { to };
    }
    let digits = t.bytes().any(|b| b.is_ascii_digit()) && t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b','));
    match t.replace(',', ".").parse::<f64>() {
        Ok(n) if digits && n.abs() < 1e12 => Arg::Decimal { to: (n * flows::ONE as f64).round() as i64 },
        _ => Arg::Text { to: text.into() },
    }
}

/// Why `flow` hears nothing now: a port of its own it cannot listen on.
pub(super) fn not_heard(flow: &Flow, deaf_at: &[(u16, State)]) -> Option<String> {
    if !flow.on || deaf_at.is_empty() {
        return None;
    }
    let start = match &flow.start { Start::Osc { from, .. } => from.port(), _ => None };
    let checks = flow.checks().filter_map(|c| match c { Check::More(More::Osc { from, .. }) => from.port(), _ => None });
    let found = start.into_iter().chain(checks).find_map(|port| deaf_at.iter().find(|(p, _)| *p == port))?;
    Some(deaf(&found.1))
}

/// The pictures of the blocks.
pub(super) const HEARS: &str = icons::BROADCAST;
pub(super) const SENDS: &str = icons::PAPER_PLANE_TILT;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_what_it_looks_like() {
        let all = [
            ("1", Arg::Whole { to: 1 }),
            ("-3", Arg::Whole { to: -3 }),
            ("0.5", Arg::Decimal { to: 500 }),
            ("0,25", Arg::Decimal { to: 250 }),
            ("1.0", Arg::Decimal { to: 1_000 }),
            ("on", Arg::OnOff { to: true }),
            ("False", Arg::OnOff { to: false }),
            ("hello there", Arg::Text { to: "hello there".into() }),
            ("\"1\"", Arg::Text { to: "1".into() }),
            ("infinity", Arg::Text { to: "infinity".into() }),
            ("1e5", Arg::Text { to: "1e5".into() }),
            ("", Arg::Text { to: String::new() }),
        ];
        for (typed, is) in all {
            assert_eq!(read(typed), is, "{typed}");
            assert_eq!(read(&written(&is)), is, "{typed}, shown again as {}", written(&is));
        }
    }
}
