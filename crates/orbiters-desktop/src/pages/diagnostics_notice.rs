//! The one notice about diagnostics reports (`orbiters_core::diagnostics`, docs/diagnostics.md): a compact card at the foot of
//! the window's page, like the usage statistics' notice and after it, until it is answered. Reporting is on from the start (Enzo,
//! 2026-12-02), but nothing is sent before this card was answered or the switch in Settings was moved: until then reports wait,
//! bounded, on this computer. "What is sent?" unfolds the card with what Settings says; "Turn off" turns reporting off from the
//! card itself. It never stops anything: the page under it works as it does.

use egui::{pos2, vec2, Id, Order, Rect, Sense, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};

/// At most this wide: a short card, lower than the usage statistics' one.
pub const WIDTH: f32 = 640.0;

pub const TITLE: &str = mark("Error reports are on");
pub const LINE: &str = mark("Errors and what led to them go to the Orbiters team, without names, links or folders.");
/// The switch in Settings, Privacy, and its description: also what "What is sent?" unfolds.
pub const SETTING: &str = mark("Send diagnostics to Orbiters");
pub const DETAIL: &str = mark("The app's errors and warnings, crashes, the log lines just before each, a few milestones (a sign-in, an update, a capture finished or failed), the app's version and your system. People's and worlds' names, links, folders, IDs, keys and passwords are removed before anything is sent. When you are signed in, it is linked to your Orbiters account. Only the Orbiters team sees it, to fix problems. Turned off, nothing more is sent and what was waiting is deleted.");

/// What the person did with the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Closed: reports go from now on.
    Understood,
    /// Reporting turned off (and the card closed).
    TurnOff,
}

/// Shows the card in `page` (the page's area, right of the sidebar) while `told` is false.
pub fn show(ui: &mut Ui, page: Rect, told: bool) -> Option<Answer> {
    if told {
        return None;
    }
    let ctx = ui.ctx().clone();
    let id = Id::unique("orbiters-diagnostics-notice");
    let open_id = id.with("open");
    let open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let enter = anim::spring_from(&ctx, id.with("enter"), [0.0], [1.0], Spring::SOFT)[0];
    let unfold = anim::toggle(&ctx, id.with("unfold"), open, Spring::SOFT).clamp(0.0, 1.2);
    let pad = 16.0;
    let chip_w = 28.0;
    let width = (page.width() - 48.0).clamp(320.0, WIDTH);
    let text_w = width - pad * 2.0 - chip_w - 12.0;
    let title = Txt::new(tr(TITLE), 14.0).weight(weight::SEMIBOLD).color(theme::fg()).line_height(20.0);
    let line = Txt::new(tr(LINE), 12.5).color(theme::fg_2()).line_height(18.0);
    let detail = Txt::new(tr(DETAIL), 12.0).color(theme::fg_3()).line_height(17.0);
    let tg = ui.painter().layout_job(title.job(text_w));
    let lg = ui.painter().layout_job(line.job(text_w));
    let dg = ui.painter().layout_job(detail.job(text_w));
    let buttons_h = 30.0;
    let detail_h = (dg.size().y + 8.0) * unfold.clamp(0.0, 1.0);
    let h = pad + tg.size().y + 4.0 + lg.size().y + detail_h + 12.0 + buttons_h + pad;
    // At the page's foot from its left, growing upwards as it unfolds.
    let base = Rect::from_min_size(pos2(page.left() + 24.0, page.bottom() - 24.0 - h), vec2(width, h));
    let rect = base.translate(vec2(0.0, 30.0 * (1.0 - enter)));
    let mut answer = None;
    // The page under it keeps its wheel and its keys; N4N0's chat alone stands aside.
    orbiters_ui::front::hold(&ctx, id);
    orbiters_ui::front::area(&ctx, id, Order::Foreground, false).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.multiply_opacity(enter.clamp(0.0, 1.0));
        // The card itself takes the pointer: nothing under it is pressed through it. (The pointer alone: Tab passes it by.)
        ui.interact(rect, id.with("card"), Sense::CLICK);
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 16.0);
        let chip = Rect::from_min_size(rect.min + vec2(pad, pad), vec2(chip_w, chip_w));
        p.rect_filled(chip, theme::radius(9.0), theme::alpha(theme::accent(), 0.16));
        widgets::icon(&p, chip.center(), icons::SHIELD_CHECK, 16.0, theme::accent());
        let x = chip.right() + 12.0;
        let mut y = rect.top() + pad;
        p.galley(pos2(x, y), tg.clone(), theme::fg());
        y += tg.size().y + 4.0;
        p.galley(pos2(x, y), lg.clone(), theme::fg_2());
        y += lg.size().y;
        if detail_h > 0.5 {
            // Unfolding: the detail fades in as its room opens, clipped to it.
            let room = Rect::from_min_size(pos2(x, y + 8.0), vec2(text_w, (detail_h - 8.0).max(0.0)));
            let clipped = p.with_clip_rect(room.intersect(rect));
            clipped.galley(pos2(x, y + 8.0), dg.clone(), theme::alpha(theme::fg_3(), unfold.clamp(0.0, 1.0)));
        }
        y += detail_h + 12.0;
        use widgets::{Button, Size, Variant};
        let ok = Button::new(tr("Got it")).variant(Variant::Primary).size(Size::Sm);
        let ok_w = ok.desired_width(ui);
        let ok = ok.show_at(ui, Rect::from_min_size(pos2(x, y), vec2(ok_w, buttons_h)));
        super::usage_notice::first_to_tab(&ctx, &ok);
        if ok.clicked() {
            answer = Some(Answer::Understood);
        }
        let what = Button::new(if open { tr("Hide details") } else { tr("What is sent?") }).variant(Variant::Ghost).size(Size::Sm).id_salt("diagnostics-what");
        let what_w = what.desired_width(ui);
        if what.show_at(ui, Rect::from_min_size(pos2(x + ok_w + 6.0, y), vec2(what_w, buttons_h))).clicked() {
            ctx.data_mut(|d| d.insert_temp(open_id, !open));
        }
        let off = Button::new(tr("Turn off")).variant(Variant::Ghost).size(Size::Sm);
        let off_w = off.desired_width(ui);
        if off.show_at(ui, Rect::from_min_size(pos2(x + ok_w + 6.0 + what_w + 6.0, y), vec2(off_w, buttons_h))).clicked() {
            answer = Some(Answer::TurnOff);
        }
    });
    answer
}
