//! What a flow is to someone who sees it for the first time (batch 1239): its blocks, and all that others notice of it. The window that
//! shares one, the one that says what arrived and the store's own page of one show it alike.

use super::draw;
use super::editor::step_note;
use super::play::still::Still;
use crate::pages::auto_accept::{heading, para};
use crate::pages::launcher;
use egui::{pos2, vec2, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::tr;
use orbiters_n4n0_core::flows::osc::Mouth;
use orbiters_n4n0_core::flows::{self, Flow, Start, Step};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The room the blocks take beside the words, and between the two.
pub const LEFT: f32 = 292.0;
pub const GAP: f32 = 28.0;
/// The blocks a little smaller than on the playground.
const ZOOM: f32 = 0.84;
const PAD: f32 = 14.0;

/// Something others notice, or that leaves this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub glyph: &'static str,
    /// "set my status to Ask me".
    pub says: String,
    /// Who sees it, or that it is asked about first.
    pub note: Option<&'static str>,
}

/// Everything of `flow` that others notice or that leaves this computer, each once, in the order it is done.
pub fn noticed(flow: &Flow) -> Vec<Notice> {
    let mut out: Vec<Notice> = Vec::new();
    for step in flow.all_steps().filter(|s| leaves(s)) {
        let note = match step {
            Step::Osc { to: Mouth::Program { .. }, .. } => Some(tr("Another program gets it")),
            _ => step_note(flow, step).map(|n| n.1).filter(|n| *n != tr("Others see it")),
        };
        let one = Notice { glyph: draw::step_glyph(step), says: flows::plain(&step.says()), note };
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

fn leaves(step: &Step) -> bool {
    step.held().iter().all(|l| l.is_empty()) && (step.seen() || step.on_orbiters() || matches!(step, Step::Osc { .. }))
}

/// Two columns that are as high as the higher one: the window scrolls, nothing in it does.
pub struct Sides {
    all: Rect,
    left: f32,
    bottom: f32,
}

impl Sides {
    pub fn new(ui: &Ui, left: f32) -> Sides {
        let all = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 10.0));
        Sides { all, left, bottom: all.top() }
    }

    fn side(&mut self, ui: &mut Ui, r: Rect, salt: &str, f: impl FnOnce(&mut Ui)) {
        let mut su = ui.new_child(UiBuilder::new().max_rect(r).id_salt(salt));
        su.spacing_mut().item_spacing = vec2(0.0, 0.0);
        f(&mut su);
        self.bottom = self.bottom.max(su.min_rect().bottom());
    }

    pub fn left(&mut self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
        self.side(ui, self.all.with_max_x(self.all.left() + self.left), "look-left", f);
    }

    pub fn right(&mut self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
        self.side(ui, self.all.with_min_x(self.all.left() + self.left + GAP), "look-right", f);
    }

    pub fn done(self, ui: &mut Ui) {
        ui.allocate_exact_size(vec2(self.all.width(), self.bottom - self.all.top()), Sense::hover());
    }
}

/// The blocks of flows, laid out once and again when they change.
#[derive(Default)]
pub struct Blocks {
    key: u64,
    all: Vec<Still>,
}

impl Blocks {
    /// Draws them in a panel as wide as there is room. `key`: another one is of other flows.
    pub fn show(&mut self, ui: &mut Ui, launcher: &mut launcher::State, key: impl Hash, flows: impl FnOnce() -> Vec<Flow>) {
        let width = ui.available_width();
        let mut hash = DefaultHasher::new();
        (key, width.to_bits(), ui.ctx().pixels_per_point().to_bits(), orbiters_i18n::language().tag(), orbiters_ui::faces::generation()).hash(&mut hash);
        let key = hash.finish();
        if self.key != key || self.all.is_empty() {
            self.key = key;
            self.all = flows().iter().map(|f| Still::of(ui, f, (width - 2.0 * PAD) / ZOOM)).collect();
        }
        let high = self.all.iter().map(|s| s.size().y * ZOOM).sum::<f32>() + PAD * (self.all.len() as f32 + 1.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
        widgets::frame(ui.painter(), r, 18.0, theme::ink_950());
        let mut at = r.min + vec2(PAD, PAD);
        for still in &self.all {
            still.paint(ui.painter(), launcher, at, ZOOM);
            at.y += still.size().y * ZOOM + PAD;
        }
    }
}

/// That `flow` listens, and when it does so where nobody would expect it: muted in VRChat, or with VRChat closed.
pub fn listens_says(flow: &Flow) -> Option<&'static str> {
    let Start::Said { while_muted, without_vrchat, .. } = &flow.start else { return None };
    Some(match (while_muted, without_vrchat) {
        (false, false) => tr("It listens to your microphone while it is on"),
        (true, false) => tr("It listens to your microphone while it is on, even while you are muted in VRChat"),
        (false, true) => tr("It listens to your microphone while it is on, even with VRChat closed"),
        (true, true) => tr("It listens to your microphone while it is on, even while you are muted in VRChat or VRChat is closed"),
    })
}

/// The same as a line of its own, where a flow is looked over: before anything else is said of it.
pub fn listens(ui: &mut Ui, flow: &Flow) {
    if let Some(says) = listens_says(flow) {
        line(ui, icons::MICROPHONE, says, Some((tr("What you say stays on this computer."), theme::fg_3())), theme::fg());
        ui.add_space(6.0);
    }
}

/// All that others notice of `flow`, a line each, or that they notice nothing.
pub fn notices(ui: &mut Ui, flow: &Flow) {
    let all = noticed(flow);
    if all.is_empty() {
        line(ui, icons::EYE_SLASH, tr("Nobody else notices it"), None, theme::fg_2());
        return;
    }
    heading(ui, tr("Others notice it"));
    for n in &all {
        line(ui, n.glyph, &super::editor::capital(&n.says), n.note.map(|t| (t, theme::fg_3())), theme::fg());
    }
}

/// A picture and a text whole, on as many lines as it takes; `under`: said under it, in its colour.
pub fn line(ui: &mut Ui, glyph: &str, text: &str, under: Option<(&str, egui::Color32)>, ink: egui::Color32) {
    let width = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 13.5).color(ink).line_height(19.0).job(width - 30.0));
    let below = under.map(|(t, c)| ui.painter().layout_job(Txt::new(t, 12.0).color(c).line_height(17.0).job(width - 30.0)));
    let h = g.size().y + below.as_ref().map_or(0.0, |b| b.size().y + 1.0) + 10.0;
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let mark = under.filter(|u| u.1 != theme::fg_3()).map_or(theme::fg_3(), |u| u.1);
    widgets::icon(ui.painter(), pos2(r.left() + 10.0, r.top() + 14.5), glyph, 15.0, mark);
    let next = r.top() + 6.0 + g.size().y;
    ui.painter().galley(pos2(r.left() + 30.0, r.top() + 5.0), g, ink);
    if let Some(b) = below {
        ui.painter().galley(pos2(r.left() + 30.0, next), b, ink);
    }
}

/// A flow in plain sentences: what it does, what must hold, what it does otherwise.
pub fn sentences(ui: &mut Ui, flow: &Flow) {
    let width = ui.available_width();
    let g = ui.painter().layout_job(widgets::pieces_job(&flows::pieces(&flow.sentence()), 14.5, 21.0, [theme::fg(), theme::fg_2()], width, usize::MAX));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg());
    for part in [flow.checks_say(), flow.otherwise_says()].into_iter().flatten() {
        ui.add_space(4.0);
        para(ui, &flows::plain(&part), 12.5, theme::fg_3());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Status;
    use orbiters_n4n0_core::automations::Person;
    use orbiters_n4n0_core::flows::also::Hook;
    use orbiters_n4n0_core::flows::walk::How;
    use orbiters_n4n0_core::flows::{Sound, Start};

    #[test]
    fn everything_that_leaves_is_named_once_wherever_it_stands() {
        let post = Step::Discord { hook: Hook { id: "h".into(), name: "Crew".into() }, text: "Hi".into(), card: false };
        let flow = Flow::new(Start::World, vec![
            Step::Sound { sound: Sound::Notice },
            Step::Status { status: Status::AskMe },
            Step::Loop { how: How::Times { times: 2 }, steps: vec![post.clone(), Step::Invite, Step::Wait { seconds: 5 }] },
            post,
            Step::Osc { to: Mouth::Program { program: Person::new("", "Lights") }, address: "/on".into(), values: Vec::new() },
        ]);
        let all = noticed(&flow);
        assert_eq!(all.len(), 4, "{all:?}");
        assert_eq!(all[3].note, Some(tr("Another program gets it")));
        assert_eq!(all.iter().filter(|n| n.note == Some(tr("Asks you first, every time"))).count(), 2);
        assert!(noticed(&Flow::new(Start::Press, vec![Step::Sound { sound: Sound::Notice }])).is_empty());
    }
}
