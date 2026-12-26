//! The page's ChatGPT tab (batch 1237 slice 5): the one switch that lets ChatGPT ask on this computer, the flows it may press, what it
//! sees, and the way to where it is connected. Shown only to a member Orbiters has it for (`controller/chatgpt.rs`).

use super::{entry, ready_cards, Do, Row};
use crate::automations_view::{ChatGpt, Command, Status};
use crate::pages::auto_accept::para;
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::account::Server;
use orbiters_core::launcher::Status as Dot;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::flows::asked::Takes;
use orbiters_n4n0_core::flows::{Flow, Start, Step};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};

/// The two cards at the foot stand side by side from this width on.
const BESIDE: f32 = 700.0;
const GAP: f32 = 12.0;

/// What ChatGPT may press now, in the page's head.
pub(super) fn says(st: &ChatGpt, list: &[Row]) -> String {
    let on = list.iter().filter(|r| r.flow.start.asked() && r.flow.on).count();
    if !st.on || on == 0 {
        return tr("ChatGPT may press nothing").into();
    }
    crate::controller::chatgpt::says(on)
}

/// The line of a flow it may press: whether it asks first, and what ChatGPT may say with it.
pub(super) fn how(flow: &Flow, st: &ChatGpt) -> Vec<String> {
    let Start::Asked { takes, .. } = &flow.start else { return Vec::new() };
    if !flow.on {
        return vec![tr("Off: ChatGPT does not know it exists").into()];
    }
    if !st.on {
        return vec![tr("Waits: ChatGPT may not press flows on this computer").into()];
    }
    let asks = flow.all_steps().any(|s| flow.asks(s));
    let mut out = vec![match asks {
        true if cfg!(target_os = "macos") => tr("Asks you first, on this computer").to_string(),
        true => tr("Asks you first, in the headset or on this computer").to_string(),
        false => tr("Runs at once").to_string(),
    }];
    match takes {
        Some(Takes::Status) => out.push(tr("It names one of the four statuses, never a text").into()),
        Some(Takes::Friend) => out.push(tr("It names a friend, looked for on this computer").into()),
        None => {}
    }
    out
}

/// The three to start with: what it says, its line, the flow.
pub(super) fn ready_made() -> Vec<(&'static str, &'static str, Flow)> {
    let asked = |name: &str, takes| Start::Asked { name: name.into(), takes };
    vec![
        (tr("Set my status by asking"), tr("ChatGPT says which of the four."), Flow::new(asked(tr("My status"), Some(Takes::Status)), vec![Step::StatusAsked])),
        (tr("Ask a friend over"), tr("You say whom to ChatGPT, then yes on this computer."), Flow::new(asked(tr("Invite a friend"), Some(Takes::Friend)), vec![Step::Invite])),
        (tr("Say good night"), tr("One word, and your status and your music follow."), Flow::new(asked(tr("Good night"), None), vec![Step::Status { status: Dot::Busy }, Step::Music { music: orbiters_n4n0_core::flows::Music::Pause }])),
    ]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(ui: &mut Ui, cx: &Cx, launcher: &mut crate::pages::launcher::State, mut index: usize, list: &[Row], st: &Status, now: i64, store: bool, todo: &mut Vec<Do>) {
    let ctx = ui.ctx().clone();
    let may = &st.chatgpt;
    let flows: Vec<(usize, &Row)> = list.iter().enumerate().filter(|(_, r)| r.flow.start.asked()).collect();
    crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
        let width = ui.available_width();
        let room = width - 48.0 - 24.0;
        let title = ui.painter().layout_job(Txt::new(tr("Let ChatGPT press my flows"), 16.0).weight(weight::SEMIBOLD).line_height(22.0).job(room));
        let sub = ui.painter().layout_job(Txt::new(tr("Only those switched on below, on this computer, while N4N0 runs."), 13.0).color(theme::fg_3()).line_height(18.0).job(room));
        let h = title.size().y + 2.0 + sub.size().y;
        let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let under = r.top() + title.size().y + 2.0;
        ui.painter().galley(r.min, title, theme::fg());
        ui.painter().galley(pos2(r.left(), under), sub, theme::fg_3());
        let mut su = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() - 48.0, r.center().y - 14.0), vec2(48.0, 28.0))));
        let mut on = may.on;
        widgets::note_control(&ctx, tr("Let ChatGPT press my flows"), r, true);
        if widgets::toggle(&mut su, "chatgpt-on", &mut on) {
            todo.push(Do::Ask(Command::ChatGptOn { on }));
        }
        if may.on && !may.connected {
            ui.add_space(12.0);
            let words = tr("Orbiters does not reach this computer yet. It needs your VRChat account linked on Orbiters, and a moment after the start.");
            let g = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_2()).line_height(18.0).job(width - 22.0));
            let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
            ui.painter().circle_filled(pos2(r.left() + 5.0, r.top() + 9.0), 4.5, theme::WARN);
            ui.painter().galley(r.min + vec2(22.0, 0.0), g, theme::fg_2());
        }
        if !flows.is_empty() {
            ui.add_space(8.0);
            for (i, row) in &flows {
                entry(ui, &ctx, launcher, *i, row, st, super::feel_fields::of_row(cx.snap, &row.flow), now, store, todo);
            }
            ui.add_space(-8.0);
        }
    });
    index += 1;
    if flows.is_empty() {
        let all: Vec<_> = ready_made().into_iter().map(|(title, sub, flow)| (title.to_string(), sub.to_string(), super::draw::start_glyph(&flow.start), super::draw::step_glyph(&flow.steps[0]))).collect();
        ready_cards(ui, cx, index, tr("Start with one of these"), tr("Press one, look at it, and turn it on."), &all, |i, at| todo.push(Do::ReadyAsked(i, at)));
        index += 1;
    }
    let sees = |ui: &mut Ui| {
        head(ui, icons::EYE, tr("What it sees"));
        para(ui, tr("The names of the flows switched on, whether this computer is on, and “done” or why not. Never your friends list, messages, files or where you are."), 13.0, theme::fg_2());
    };
    let mut manage = false;
    let mut connects = |ui: &mut Ui| {
        head(ui, icons::LINK_SIMPLE, tr("Through your Orbiters account"));
        para(ui, tr("Connect ChatGPT on Orbiters and allow “Your computer” there. Disconnect it there at any time."), 13.0, theme::fg_2());
        ui.add_space(12.0);
        let b = Button::new(tr("Manage on Orbiters")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).id_salt("chatgpt-manage");
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let w = b.desired_width(ui).min(r.width());
        manage |= widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(r.min, vec2(w, 38.0))));
    };
    let width = ui.available_width();
    if width >= BESIDE {
        let w = (width - GAP) * 0.5;
        let at = ui.cursor().min;
        let mut h: f32 = 0.0;
        // Both as tall as the taller one was.
        let tall = egui::Id::new("chatgpt-side-heights");
        let was: [f32; 2] = ctx.data(|d| d.get_temp(tall)).unwrap_or_default();
        let mut own = was;
        let mut half = |ui: &mut Ui, side: usize, body: &mut dyn FnMut(&mut Ui)| {
            let r = Rect::from_min_size(pos2(at.x + side as f32 * (w + GAP), at.y), vec2(w, 100_000.0));
            let mut su = ui.new_child(UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(("chatgpt-side", side)));
            crate::pages::card_up_to(&mut su, cx, f32::INFINITY, index + side, |ui| {
                body(ui);
                own[side] = ui.min_rect().height();
                ui.add_space((was[1 - side] - own[side]).max(0.0));
            });
            h = h.max(su.min_rect().height());
        };
        half(ui, 0, &mut |ui| sees(ui));
        half(ui, 1, &mut |ui| connects(ui));
        if own != was {
            ctx.data_mut(|d| d.insert_temp(tall, own));
            ctx.request_repaint();
        }
        ui.allocate_exact_size(vec2(width, h), Sense::hover());
    } else {
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index, sees);
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index + 1, |ui| connects(ui));
    }
    if manage {
        let server = if cx.snap.settings.development { Server::Development } else { Server::Production };
        let _ = crate::controller::open_url(&format!("{}account?tab=connections", server.website()));
    }
}

fn head(ui: &mut Ui, glyph: &str, title: &str) {
    let width = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 9.0, r.center().y), glyph, 16.0, theme::accent());
    widgets::text_truncated(ui.painter(), pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(title, 15.0).weight(weight::SEMIBOLD), width - 28.0);
    ui.add_space(6.0);
}

/// The tab's name, as every language writes it.
pub(super) const NAME: &str = "ChatGPT"; // i18n: not shown (another program's name)

/// What the button over the list makes: a flow it starts, named by the person.
pub(super) fn blank() -> Flow {
    Flow::new(Start::Asked { name: String::new(), takes: None }, Vec::new())
}

/// The word of a start or of a pill for what ChatGPT may say with it.
pub(super) fn takes_name(takes: Option<Takes>) -> &'static str {
    match takes {
        None => tr_ctx("chatgpt may name", "Nothing"),
        Some(Takes::Status) => tr_ctx("chatgpt may name", "A status"),
        Some(Takes::Friend) => tr_ctx("chatgpt may name", "A friend"),
    }
}
