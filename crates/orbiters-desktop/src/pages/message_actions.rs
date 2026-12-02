//! What can be done with any message of any conversation (batch 1201 D round 3, Enzo: "make it so I can copy any message
//! like in the N4N0 chat on the top bar"; "make it so any message in any chat can be reported and go through the orbiters
//! trust and safety pipeline"): the copy button beside a bubble (the top bar's chat's own, moved here so every conversation
//! has the same one), a right press's menu (Copy, Report…), the report's state on the bubble, and the report's dialog.
//!
//! The dialog shows exactly what is sent and sends nothing before its Send report: the message, who sent it and when, the
//! reason picked, the note typed, and the surrounding messages only when "Include the surrounding messages" is ticked. For a
//! message that came through VRChat it says plainly that Orbiters cannot act on a VRChat account, and offers VRChat's own
//! report (their profile on VRChat's website). Reports go to Orbiters' moderation pipeline through the service
//! (`controller/social.rs`, `POST /n4n0/message-reports`), and only while Orbiters says it takes them from this member.

use crate::ipc::SocialCommand;
use crate::parts::social::{MessageReport, ReportKind, ReportLine, ReportState};
use egui::{pos2, vec2, Align2, Id, Rect, Response, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Variant};
use orbiters_ui::{anim, icons, popup};

/// A message that can be copied and reported, as its conversation shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Its key in the app (a VRChat notification's id, `answer-<ms>`…): its report's state is kept under it.
    pub key: String,
    pub kind: ReportKind,
    /// Who sent it: their VRChat id, or the answer's id (`answer-<ms>`).
    pub from: String,
    /// Their name, as shown.
    pub from_name: String,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
    /// The messages around it in its conversation (a few each side), sent only if the person includes them.
    pub around: Vec<ReportLine>,
    /// The person's own message: copied, never reported (nobody reports themselves).
    pub own: bool,
}

/// The id an answer of N4N0's goes by (the app is not given the server's turn id; staff find the turn by member and time).
pub fn answer_id(at_ms: u64) -> String {
    format!("answer-{at_ms}")
}

/// The copy button at `at`, shown while `shown` or pointed at: copies `text`, and shows a tick for a moment. `key` tells
/// buttons apart; the tick is kept in egui's memory. Returns true when it was pressed this frame.
pub fn copy_button(ui: &mut Ui, key: u64, text: &str, at: Rect, shown: bool) -> bool {
    let id = Id::unique(("message-copy", key));
    let k = anim::toggle(ui.ctx(), id.with("shown"), shown || ui.rect_contains_pointer(at), anim::Spring::SNAPPY);
    if k < 0.01 {
        return false;
    }
    let now = anim::time(ui.ctx());
    let copied = ui.ctx().data(|d| d.get_temp::<f64>(id.with("copied")));
    let done = copied.is_some_and(|when| now - when < 1.6);
    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(at));
    cu.multiply_opacity(k);
    let glyph = if done { icons::CHECK } else { icons::COPY };
    let pressed = IconButton::new(glyph, mark("Copy")).size(26.0, 13.0).id_salt(id).show_at(&mut cu, at).clicked();
    if pressed {
        ui.ctx().copy_text(text.to_string());
        ui.ctx().data_mut(|d| d.insert_temp(id.with("copied"), now));
    }
    if done {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(400));
    }
    pressed
}

/// Asks the service whether Orbiters takes reports from this member, at most once a minute from this window (the service
/// asks Orbiters at most every ten minutes).
pub fn ask_open(ctx: &egui::Context, ctl: &crate::backend::Ctl) {
    let id = Id::unique("message-reports-asked");
    let now = anim::time(ctx);
    if ctx.data(|d| d.get_temp::<f64>(id)).is_some_and(|t| now - t < 60.0) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    ctl.social(SocialCommand::ReportsOpen);
}

/// A stable number for a message's key (its copy button's id).
pub fn key_number(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Copy,
    Report,
    Reported,
    /// Orbiters does not take reports yet (its route is off or not there): said, never offered.
    Unavailable,
}

/// What the menu and the dialog say while Orbiters takes no reports from this member.
pub fn unavailable_text() -> &'static str {
    crate::controller::social::reports_closed_text()
}

/// Report is offered: Orbiters takes reports from this member, it is not the person's own message, and not reported yet.
pub fn can_report(snap: &crate::state::Snapshot, m: &Message) -> bool {
    !m.own && snap.social.reports_open == Some(true) && !matches!(snap.social.reports.get(&m.key), Some(ReportState::Sending | ReportState::Sent | ReportState::AlreadySent))
}

/// The menu of a right press on a bubble (`response`): Copy, and Report… where it can be.
pub fn menu(ui: &Ui, response: &Response, snap: &crate::state::Snapshot, m: &Message) {
    let reported = matches!(snap.social.reports.get(&m.key), Some(ReportState::Sent | ReportState::AlreadySent));
    let rows = || {
        let mut out = vec![Pick::Copy];
        if can_report(snap, m) {
            out.push(Pick::Report);
        } else if reported {
            out.push(Pick::Reported);
        } else if !m.own && snap.social.reports_open != Some(true) {
            out.push(Pick::Unavailable);
        }
        out
    };
    fn item(p: &Pick) -> popup::Item<'_> {
        match p {
            Pick::Copy => popup::Item::new(tr("Copy")).icon(icons::COPY),
            Pick::Report => popup::Item::new(tr("Report…")).icon(icons::SHIELD_WARNING).danger(),
            Pick::Reported => popup::Item::new(tr("Reported")).icon(icons::CHECK).disabled(),
            Pick::Unavailable => popup::Item::new(tr("Report…")).icon(icons::SHIELD_WARNING).detail(unavailable_text()).disabled(),
        }
    }
    match popup::context_menu(ui, response, ("message-menu", m.key.as_str()), rows, item) {
        Some(Pick::Copy) => ui.ctx().copy_text(m.text.clone()),
        Some(Pick::Report) => open(ui.ctx(), m.clone(), response.rect),
        _ => {}
    }
}

/// What a bubble says of its report under it, at `at` (its foot's corner), or nothing.
pub fn ack(ui: &Ui, snap: &crate::state::Snapshot, key: &str, at: egui::Pos2, align: Align2) {
    let Some(state) = snap.social.reports.get(key) else { return };
    let (glyph, words, color) = match state {
        ReportState::Sending => (icons::CIRCLE_NOTCH, tr("Reporting…").to_string(), theme::fg_3()),
        ReportState::Sent | ReportState::AlreadySent => (icons::SHIELD_CHECK, tr("Reported to Orbiters").to_string(), theme::fg_3()),
        ReportState::Failed(why) => (icons::WARNING, tr!("Report not sent: {why}", why = why), theme::WARN),
    };
    let txt = Txt::new(words, 11.0).color(color);
    let w = widgets::text_size(ui, &txt).x.min(420.0) + 18.0;
    let left = if align == Align2::RIGHT_CENTER { at.x - w } else { at.x };
    let p = ui.painter();
    widgets::icon(p, pos2(left + 6.0, at.y), glyph, 11.0, color);
    widgets::text_truncated(p, pos2(left + 16.0, at.y), Align2::LEFT_CENTER, &txt, w - 18.0);
}

/// The dialog's state, kept in egui's memory while it is up.
#[derive(Clone, Debug)]
struct Open {
    id: Id,
    message: Message,
    origin: Rect,
    reason: Option<&'static str>,
    note: String,
    include: bool,
}

fn open_id() -> Id {
    Id::unique("message-report-dialog")
}

/// Opens the report dialog for `m`, grown out of `origin` (its bubble).
pub fn open(ctx: &egui::Context, m: Message, origin: Rect) {
    let serial = ctx.cumulative_pass_nr();
    let open = Open { id: Id::unique(("message-report", serial)), message: m, origin, reason: None, note: String::new(), include: false };
    ctx.data_mut(|d| d.insert_temp(open_id(), Some(open)));
}

/// Whether the report dialog is up (the page under it takes no keys).
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten().is_some()
}

/// The reasons offered for a kind of message, as the server takes them, with their words.
pub fn reasons(kind: ReportKind) -> Vec<(&'static str, &'static str)> {
    if kind == ReportKind::Answer {
        vec![
            ("assistant_feedback", tr("Wrong or unhelpful")),
            ("harassment", tr("Offensive")),
            ("personal_data", tr("Personal data")),
            ("illegal_content", tr("Illegal content")),
            ("other", tr("Something else")),
        ]
    } else {
        vec![
            ("harassment", tr("Harassment or threats")),
            ("scam", tr("Scam")),
            ("spam", tr("Spam")),
            ("personal_data", tr("Personal data")),
            ("illegal_content", tr("Illegal content")),
            ("other", tr("Something else")),
        ]
    }
}

/// What the person confirmed, as it is sent.
pub fn confirmed(m: &Message, reason: &str, note: &str, include: bool) -> MessageReport {
    MessageReport {
        key: m.key.clone(),
        kind: m.kind,
        from: m.from.clone(),
        text: m.text.clone(),
        at: m.at,
        context: if include { m.around.clone() } else { Vec::new() },
        reason: reason.to_string(),
        note: note.trim().chars().take(NOTE_MAX).collect(),
    }
}

/// The note's most characters (the server's).
pub const NOTE_MAX: usize = 1000;

/// The report dialog, when one is up: call each frame after the page.
pub fn show(ctx: &egui::Context, ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot) {
    let Some(mut open) = ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten() else { return };
    let vrchat = open.message.kind.vrchat();
    let mut send = false;
    let closed = snap.social.reports_open != Some(true);
    let id = open.id;
    let title = tr("Report this message");
    let sub = if vrchat { tr("To Orbiters' trust and safety team") } else { tr("Feedback on N4N0's assistant, to Orbiters' team") };
    let response = Dialog::new(id, open.origin, title).glyph(icons::SHIELD_WARNING).subtitle(sub).width(560.0).footer(true).show(ctx, |ui, part| match part {
        Part::Body => {
            // Reporting closed while the dialog was up (the gate turned off): said at its top, Send off.
            if closed {
                note(ui, unavailable_text(), theme::WARN);
            }
            body(ui, &mut open)
        }
        Part::Footer => {
            let ready = open.reason.is_some() && !closed;
            send |= widgets::activated(&Button::new(tr("Send report")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Warn).enabled(ready).id_salt("report-send").show(ui));
            if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("report-cancel").show(ui)) {
                dialog::close(ctx, id);
            }
        }
    });
    if send {
        if let Some(reason) = open.reason {
            ctl.social(SocialCommand::Report { report: confirmed(&open.message, reason, &open.note, open.include) });
        }
        dialog::close(ctx, id);
    }
    if response.closed {
        ctx.data_mut(|d| d.insert_temp::<Option<Open>>(open_id(), None));
    } else {
        ctx.data_mut(|d| d.insert_temp(open_id(), Some(open)));
    }
}

fn note(ui: &mut Ui, text: &str, color: egui::Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(color).line_height(18.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), egui::Sense::hover());
    ui.painter().galley(r.min, g, color);
}

fn caption(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), egui::Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.center().y + 3.0), Align2::LEFT_CENTER, &Txt::caps(text));
}

fn quote(ui: &mut Ui, who: &str, when: &str, text: &str, strong: bool) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 13.5).color(if strong { theme::fg() } else { theme::fg_2() }).line_height(19.0).job(w - 28.0));
    let h = g.size().y + 40.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
    let p = ui.painter();
    widgets::frame(p, r, 12.0, if strong { theme::ink_800() } else { theme::ink_900() });
    widgets::text_truncated(p, pos2(r.left() + 14.0, r.top() + 15.0), Align2::LEFT_CENTER, &Txt::new(format!("{who} · {when}"), 11.5).weight(weight::SEMIBOLD).color(theme::fg_3()), w - 28.0);
    p.galley(pos2(r.left() + 14.0, r.top() + 28.0), g, theme::fg());
}

fn local(at: i64) -> String {
    super::local_time_unix(at.max(0) as u64)
}

fn body(ui: &mut Ui, open: &mut Open) {
    ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
    let m = open.message.clone();
    let shown = if m.kind == ReportKind::Boop && m.text.is_empty() { tr("A boop").to_string() } else { m.text.clone() };
    caption(ui, tr("The message"));
    quote(ui, &m.from_name, &local(m.at), &shown, true);
    caption(ui, tr("Why"));
    let options = reasons(m.kind);
    let widths: Vec<f32> = options.iter().map(|(_, label)| widgets::Chip::new(label).width(ui)).collect();
    let (places, h) = widgets::flow(&widths, ui.available_width(), 30.0, 8.0);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
    for (i, (code, label)) in options.iter().enumerate() {
        let r = Rect::from_min_size(area.min + places[i], vec2(widths[i], 30.0));
        if widgets::Chip::new(label).selected(open.reason == Some(*code)).id_salt(("report-reason", *code)).show_at(ui, r).pressed {
            open.reason = Some(code);
        }
    }
    caption(ui, tr("A note (optional)"));
    if open.note.chars().count() > NOTE_MAX {
        open.note = open.note.chars().take(NOTE_MAX).collect();
    }
    let w = ui.available_width();
    widgets::text_field(ui, "report-note", &mut open.note, tr("What happened, in a few words"), w, false);
    if !m.around.is_empty() {
        let mut include = open.include;
        widgets::field(ui, tr("Include the surrounding messages"), Some(tr("The messages just before and after it, so the team sees it in its conversation.")), 48.0, |ui| {
            widgets::toggle(ui, "report-include", &mut include);
        });
        open.include = include;
        if open.include {
            for line in &m.around {
                let who = match line.from {
                    crate::parts::social::Party::You => tr("You").to_string(),
                    crate::parts::social::Party::N4n0 => "N4N0".to_string(),
                    crate::parts::social::Party::Them => m.from_name.clone(),
                };
                quote(ui, &who, &local(line.at), &line.text, false);
            }
        }
    }
    // Exactly what goes, said before it does.
    let what = if open.include {
        tr("Sent to Orbiters: the message, who sent it and when, the surrounding messages above, the reason and your note, with your Orbiters account. Nothing else.")
    } else {
        tr("Sent to Orbiters: the message, who sent it and when, the reason and your note, with your Orbiters account. Nothing else.")
    };
    note(ui, what, theme::fg_3());
    note(ui, tr("By sending, you confirm this report is accurate and made in good faith."), theme::fg_4());
    if m.kind.vrchat() {
        ui.add_space(4.0);
        let w = ui.available_width();
        let g = ui.painter().layout_job(Txt::new(tr("This came through VRChat: Orbiters cannot act on a VRChat account. Your report still helps keep Orbiters safe. To report the account itself, use Report on their profile in VRChat or on VRChat's website."), 12.0).color(theme::fg_2()).line_height(18.0).job(w - 28.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 64.0), egui::Sense::hover());
        widgets::frame(ui.painter(), r, 12.0, theme::WARN.gamma_multiply(0.09));
        ui.painter().galley(pos2(r.left() + 14.0, r.top() + 12.0), g, theme::fg_2());
        let b = Button::new(tr("Open their VRChat profile")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("report-vrchat");
        let bw = b.desired_width(ui);
        if b.show_at(ui, Rect::from_min_size(pos2(r.left() + 14.0, r.bottom() - 42.0), vec2(bw, 30.0))).clicked() && orbiters_core::vrchat_accounts::is_user_id(&m.from) {
            let _ = crate::controller::open_url(&format!("https://vrchat.com/home/user/{}", m.from));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::social::Party;

    fn message() -> Message {
        Message {
            key: "not_9".into(),
            kind: ReportKind::Request,
            from: "usr_aaaaaaaa-1111-4222-8333-444444444444".into(),
            from_name: "Velvet Moth".into(),
            text: "send me your address".into(),
            at: 1_795_000_000,
            around: vec![ReportLine { from: Party::You, text: "who are you?".into(), at: 1_794_999_900 }],
            own: false,
        }
    }

    #[test]
    fn only_what_was_confirmed_goes() {
        let m = message();
        let r = confirmed(&m, "harassment", "  keeps asking  ", false);
        assert!(r.context.is_empty(), "the surrounding messages only when included");
        assert_eq!(r.note, "keeps asking");
        assert_eq!(r.reason, "harassment");
        assert_eq!(confirmed(&m, "harassment", &"x".repeat(1500), true).note.chars().count(), NOTE_MAX);
        assert_eq!(confirmed(&m, "other", "", true).context.len(), 1);
    }

    #[test]
    fn report_shows_only_where_orbiters_takes_it_and_never_on_one_s_own_message() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        let m = message();
        assert!(!can_report(&snap, &m), "not known to be open: hidden");
        let mut status = (*snap.social).clone();
        status.reports_open = Some(true);
        snap.social.set(status.clone());
        assert!(can_report(&snap, &m));
        assert!(!can_report(&snap, &Message { own: true, ..m.clone() }));
        status.reports.insert(m.key.clone(), ReportState::Sent);
        snap.social.set(status);
        assert!(!can_report(&snap, &m), "reported once: not again");
    }

    #[test]
    fn each_kind_offers_the_server_s_reasons() {
        let vrchat: Vec<&str> = reasons(ReportKind::Invite).into_iter().map(|r| r.0).collect();
        assert_eq!(vrchat, ["harassment", "scam", "spam", "personal_data", "illegal_content", "other"]);
        assert_eq!(reasons(ReportKind::Answer)[0].0, "assistant_feedback");
        assert_eq!(answer_id(12), "answer-12");
    }
}
