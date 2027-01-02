//! Linking the VRChat account played here (controller/vrchat_link.rs): Home's section ("Link Nova to your Orbiters
//! account?" Yes / Not now / "Don't ask again for this account"), the other pages' popup once per account (the same question over the
//! game: [`crate::vrchat_link_ui`]), and Settings' list of the VRChat accounts linked (how each was linked, the primary,
//! Unlink). Owner 2026-12-16: one question and one Yes, "no further verification, we're not a bank".

use super::Cx;
use crate::backend::Ctl;
use crate::parts::vrchat_link::{Ask, Linked, Offer, Said, Status, Unread};
use orbiters_core::vrchat_links as links;
use egui::{pos2, vec2, Align2, Id, Order, Rect, Sense, Ui};
use orbiters_i18n::{fill, mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

pub use crate::vrchat_link_ui::{ELSEWHERE_BEFORE, LINKING, NEVER, NOT_NOW, SIGN_IN_WAITS, TITLE, WHY, WHY_SIGN_IN, YES};
pub const LINKED: &str = mark("{name} is linked to your Orbiters account.");
pub const ELSEWHERE: &str = mark("{name} is linked to another Orbiters account, so it stays there.");
pub const UNLINKED: &str = mark("{name} was unlinked.");
/// b1203 r3: "Report a problem with this link" (Settings' rows), a case for Orbiters staff.
pub const REPORT: &str = mark("Report a problem with this link");
/// b1220 item 5: second-click confirmation in Settings so one accidental click cannot open a moderation case.
pub const REPORT_SURE: &str = mark("Send report");
pub const REPORTED: &str = mark("Reported: Orbiters staff will look at the link of {name} and can undo a wrong one.");
pub const CARD: &str = mark("Linked VRChat accounts");
pub const PRIMARY: &str = mark("Primary");
pub const MAKE_PRIMARY: &str = mark("Make primary");
pub const UNLINK: &str = mark("Unlink");
pub const UNLINK_SURE: &str = mark("Unlink for good");
pub const NONE: &str = mark("No VRChat account is linked yet. Play VRChat with yours and Orbiters - N4N0 offers to link it.");
pub const ANOTHER: &str = mark("To link another account, play VRChat with it: Orbiters - N4N0 offers to link it.");
pub const PRIMARY_WHY: &str = mark("Orbiters uses your primary account for personalization.");
pub const SIGNED_OUT: &str = mark("Sign in to Orbiters to see the VRChat accounts linked to it.");
pub const LOADING: &str = mark("Reading your linked accounts…");
/// b1203: why the list is not shown, once a read failed (never a "Reading…" that stays: a read waits 10 s at most).
pub const NOT_OFFERED: &str = mark("Linked VRChat accounts aren't available on this Orbiters server yet. This card updates by itself once they are.");
pub const LIST_REFUSED: &str = mark("Orbiters refused to show your linked accounts: {reason}");
pub const LIST_UNREACHABLE: &str = mark("Orbiters could not be reached. Your linked accounts show here once it answers.");
pub const TRY_AGAIN: &str = mark("Try again");

/// What the card says while it has no list, once a read failed.
pub fn unread_line(unread: &Unread) -> String {
    match unread {
        Unread::NotOffered => tr(NOT_OFFERED).to_string(),
        Unread::Refused { message } => fill(tr(LIST_REFUSED), &[("reason", message)]),
        Unread::Unreachable => tr(LIST_UNREACHABLE).to_string(),
    }
}
pub const HOW_APP: &str = mark("Linked from Orbiters - N4N0");
pub const HOW_STAFF: &str = mark("Linked by Orbiters staff");
pub const HOW_GROUP: &str = mark("Imported from a VRChat group");
/// Linked by Orbiters to the member of the same name, not seen playing here yet.
pub const HOW_NAME: &str = mark("Linked by Orbiters: it has your name");
pub const MAX: &str = mark("{count} VRChat accounts at most: unlink one to link another.");

/// How a link was made, in words: older links made with a sign-in, a friend request or a code read as the app's.
pub fn how(account: &Linked) -> &'static str {
    let words = match account.how.as_str() {
        "staff" => HOW_STAFF,
        "group" => HOW_GROUP,
        links::NAME_MATCH => HOW_NAME,
        _ => HOW_APP,
    };
    tr(words)
}

/// What a press came to, in words; none for what needs no line.
pub fn said(said: &Said) -> String {
    match said {
        Said::Linked { name, .. } => fill(tr(LINKED), &[("name", name)]),
        Said::Elsewhere { name } => fill(tr(ELSEWHERE), &[("name", name)]),
        Said::Unlinked { name } => fill(tr(UNLINKED), &[("name", name)]),
        Said::Reported { name } => fill(tr(REPORTED), &[("name", name)]),
        Said::Failed { message } => message.clone(),
    }
}

/// The line under the question: a refused Yes's words (`failed`), else that another Orbiters account holds it, else what the link is for
/// (`why`: what is true of it on this server); none otherwise.
fn line(offer: &Offer, failed: Option<String>, why: Option<&'static str>) -> Option<String> {
    failed.or_else(|| offer.elsewhere.then(|| fill(tr(ELSEWHERE_BEFORE), &[("name", &offer.display_name)]))).or_else(|| why.map(|w| tr(w).to_string()))
}

/// The account's picture in a circle of `d` points at `c`, or a person on the accent's ground (no picture, or not loaded yet).
fn avatar(p: &egui::Painter, c: egui::Pos2, d: f32, picture: Option<egui::TextureId>) {
    let rect = Rect::from_center_size(c, vec2(d, d));
    match picture {
        Some(id) => orbiters_ui::paint::circle_texture(p, rect, id, crate::avatar_gun_ui::cover_uv(rect.size(), 1.0), egui::Color32::WHITE),
        None => {
            p.circle_filled(c, d / 2.0, theme::alpha(theme::accent(), 0.16));
            widgets::icon_fill(p, c, icons::USER, d * 0.42, theme::accent());
        }
    }
}

/// The offer's picture in the window (the VRChat pictures' own cache, by its account), none while it loads or without one.
pub fn picture(ctx: &egui::Context, pictures: &mut crate::worlds::Pictures, snap: &crate::state::Snapshot, offer: &Offer) -> Option<egui::TextureId> {
    if offer.image_url.is_empty() {
        return None;
    }
    let scope = crate::controller::vrchat_data::Scope::of(snap);
    pictures.get(ctx, &crate::worlds::Picture::Profile { scope, url: offer.image_url.clone(), user: Some(offer.vrchat_id.clone()) }).map(|t| t.id())
}

/// Words wrapped to `width` at `at`; their height.
fn words(p: &egui::Painter, at: egui::Pos2, text: &str, size: f32, color: egui::Color32, width: f32) -> f32 {
    let galley = p.layout_job(Txt::new(text, size).color(color).line_height(size + 5.0).job(width));
    let h = galley.size().y;
    p.galley(at, galley, color);
    h
}

fn picture_id() -> Id {
    Id::unique("orbiters-vrchat-link-picture")
}

/// The offer's picture for Home's section and the popup, as the window found it this frame ([`picture`], app.rs).
pub fn keep_picture(ctx: &egui::Context, offer: Option<&Offer>, picture: Option<egui::TextureId>) {
    ctx.data_mut(|d| match (offer, picture) {
        (Some(o), Some(t)) => {
            d.insert_temp(picture_id(), (o.vrchat_id.clone(), t));
        }
        _ => d.remove::<(String, egui::TextureId)>(picture_id()),
    });
}

fn kept_picture(ctx: &egui::Context, offer: &Offer) -> Option<egui::TextureId> {
    ctx.data(|d| d.get_temp::<(String, egui::TextureId)>(picture_id())).filter(|(id, _)| *id == offer.vrchat_id).map(|(_, t)| t)
}

fn on_home_id() -> Id {
    Id::unique("orbiters-vrchat-link-on-home")
}

/// Home's section: the question while there is one, then what Yes came to (until the account played changes). It has its place in the page,
/// under Play, and the page makes room for it: floating over Home it covered Play in Desktop in a small window (batch 1331). Answers
/// whether there was something to draw.
pub fn card(ui: &mut Ui, cx: &mut Cx, index: usize) -> bool {
    let status = cx.snap.vrchat_link.clone();
    if let Some(offer) = &status.offer {
        question(ui, cx, index, &status, offer);
        return true;
    }
    // (That another Orbiters account holds it is said, and reported, in Settings alone: the owner, 2026-12-31.)
    let Some(outcome) = status.said.as_ref().filter(|s| !matches!(s, Said::Unlinked { .. } | Said::Elsewhere { .. })).map(said) else { return false };
    let w = ui.available_width();
    let text_w = (w - 64.0 - 24.0).max(160.0);
    let measured = ui.painter().layout_job(Txt::new(&outcome, 12.5).line_height(17.5).job(text_w)).size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(w, (20.0 + measured + 18.0).max(64.0)), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, rect, 14.0, theme::surface());
    let chip = Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 16.0), vec2(32.0, 32.0));
    p.rect_filled(chip, theme::radius(10.0), theme::alpha(theme::accent(), 0.14));
    widgets::icon(&p, chip.center(), icons::LINK_SIMPLE, 15.0, theme::accent());
    words(&p, pos2(chip.right() + 14.0, rect.top() + 22.0), &outcome, 12.5, theme::fg_2(), text_w);
    true
}

/// The question in one row: the account's picture, the words, the answers at the right, or under the words where the page is too narrow for
/// both; then what it is for. "Don't ask again" is in words, as a way to end a question is not to be searched for; its sign alone, with the
/// words as its hint, only where a page is too narrow for the three answers in a row.
fn question(ui: &mut Ui, cx: &mut Cx, index: usize, status: &Status, offer: &Offer) {
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(on_home_id(), pass));
    let busy = status.busy.is_some();
    let failed = crate::vrchat_link_ui::failed(status, &offer.vrchat_id);
    let warn = failed.is_some();
    let why = match status.sign_in {
        // (A Yes whose browser was closed shows the question again, with its Yes.)
        true if status.about.as_ref() == Some(&offer.vrchat_id) && cx.snap.account.state == crate::state::AccountState::SigningIn => Some(SIGN_IN_WAITS),
        true => Some(WHY_SIGN_IN),
        false => status.friends_on_claim.then_some(WHY),
    };
    let line = line(offer, failed, why);
    let mut yes = Button::new(tr(if busy { LINKING } else { YES })).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-yes");
    if status.sign_in {
        yes = yes.hint(tr(super::sign_in_words::IN_BROWSER));
    }
    let later = Button::new(tr(NOT_NOW)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-not-now");
    let mut never = Button::new(tr(NEVER)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-never");

    let w = ui.available_width();
    let (left, right) = (60.0, 14.0);
    let whole = (w - left - right).max(120.0);
    let mut widths = [yes.desired_width(ui), later.desired_width(ui), never.desired_width(ui)];
    let signed = widths.iter().sum::<f32>() + 8.0 + 4.0 > whole;
    if signed {
        never = Button::new("").icon(icons::EYE_SLASH).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).hint(tr(NEVER)).id_salt("home-vrchat-link-never");
        widths[2] = 32.0;
    }
    let answers = widths.iter().sum::<f32>() + 8.0 + 4.0;
    let beside = whole - answers - 16.0 >= ASKED_MIN;
    let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
    let title = ui.painter().layout_job(Txt::new(title, 14.0).weight(weight::SEMIBOLD).line_height(19.0).job(if beside { whole - answers - 16.0 } else { whole }));
    let why = line.map(|l| ui.painter().layout_job(Txt::new(l, 12.5).color(if warn { theme::WARN } else { theme::fg_2() }).line_height(17.0).job(whole)));
    let pad = if beside && why.is_none() { 16.0 } else { 12.0 };
    // (Under the words, and over what it is for: the answers stay in sight in the smallest window, where Play is near its foot.)
    let row = if beside { title.size().y.max(32.0) } else { title.size().y + 6.0 + 32.0 };
    let height = pad + row + why.as_ref().map_or(0.0, |g| 4.0 + g.size().y) + pad;
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, rect, 14.0, theme::surface());
    avatar(&p, pos2(rect.left() + 14.0 + 16.0, rect.top() + pad + 16.0), 32.0, kept_picture(&ctx, offer));
    let (x, top) = (rect.left() + left, rect.top() + pad);
    p.galley(pos2(x, if beside { top + (row - title.size().y) / 2.0 } else { top }), title, theme::fg());
    if let Some(why) = why {
        p.galley(pos2(x, top + row + 4.0), why, theme::fg_2());
    }
    let mut at = if beside { pos2(rect.right() - right - answers, top + (row - 32.0) / 2.0) } else { pos2(x, top + row - 32.0) };
    let mut ask = None;
    let id = || offer.vrchat_id.clone();
    for (button, width, gap, asks) in [(yes, widths[0], 8.0, Ask::Link { vrchat_id: id() }), (later, widths[1], 4.0, Ask::NotNow { vrchat_id: id() }), (never, widths[2], 0.0, Ask::Never { vrchat_id: id() })] {
        let place = Rect::from_min_size(at, vec2(width, 32.0));
        if signed && matches!(asks, Ask::Never { .. }) {
            widgets::note_control(&ctx, NEVER, place, !busy);
        }
        if button.show_at(ui, place).clicked() {
            ask = Some(asks);
        }
        at.x += width + gap;
    }
    if let Some(ask) = ask {
        cx.ctl.vrchat_link(ask);
    }
}

/// The least width the question's words keep beside its answers.
const ASKED_MIN: f32 = 220.0;

fn popup_id() -> Id {
    Id::unique("orbiters-vrchat-link-popup")
}

/// The popup, once per account, on every page but Home, which has the question in its own place ([`card`]): at the page's foot, until
/// answered or closed. `picture`: the account's ([`picture`]).
pub fn popup(ui: &mut Ui, ctl: &Ctl, status: &Status, page: Rect, picture: Option<egui::TextureId>) {
    let Some(offer) = status.offer.as_ref().filter(|o| o.popup) else { return };
    let ctx = ui.ctx().clone();
    let on_home = ctx.data(|d| d.get_temp::<u64>(on_home_id()));
    if on_home == Some(ctx.cumulative_pass_nr()) {
        return;
    }
    let id = popup_id();
    let enter = anim::spring_from(&ctx, id.with("enter"), [0.0], [1.0], Spring::SOFT)[0];
    let pad = 20.0;
    let face = 48.0;
    let width = (page.width() - 48.0).clamp(340.0, 560.0);
    let text_w = width - pad * 2.0 - face - 14.0 - 36.0;
    let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
    let failed = crate::vrchat_link_ui::failed(status, &offer.vrchat_id);
    let warn = failed.is_some();
    let text = line(offer, failed, status.friends_on_claim.then_some(WHY));
    let tg = ui.painter().layout_job(Txt::new(&title, 15.0).weight(weight::SEMIBOLD).line_height(21.0).job(text_w));
    let bg = text.as_ref().map(|t| ui.painter().layout_job(Txt::new(t, 12.5).line_height(18.0).job(text_w)));
    let words_h = tg.size().y + bg.as_ref().map_or(0.0, |g| 6.0 + g.size().y);
    let h = pad + words_h.max(face) + 16.0 + 32.0 + pad;
    let base = Rect::from_min_size(pos2(page.right() - 24.0 - width, page.bottom() - 24.0 - h), vec2(width, h));
    let rect = base.translate(vec2(0.0, 30.0 * (1.0 - enter)));
    let busy = status.busy.is_some();
    orbiters_ui::front::area(&ctx, id, Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.multiply_opacity(enter.clamp(0.0, 1.0));
        ui.interact(rect, id.with("card"), Sense::click());
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 18.0);
        avatar(&p, rect.min + vec2(pad + face / 2.0, pad + face / 2.0), face, picture);
        let x = rect.left() + pad + face + 14.0;
        let mut y = rect.top() + pad + ((face - words_h) / 2.0).max(0.0);
        p.galley(pos2(x, y), tg.clone(), theme::fg());
        y += tg.size().y;
        if let Some(g) = &bg {
            y += 6.0;
            p.galley(pos2(x, y), g.clone(), if warn { theme::WARN } else { theme::fg_2() });
        }
        let y = rect.top() + pad + words_h.max(face) + 16.0;
        let mut at = x;
        let mut button = |ui: &mut Ui, b: Button, ask: Ask| {
            let bw = b.desired_width(ui);
            if b.show_at(ui, Rect::from_min_size(pos2(at, y), vec2(bw, 32.0))).clicked() {
                ctl.vrchat_link(ask);
            }
            at += bw + 8.0;
        };
        let vrchat_id = offer.vrchat_id.clone();
        button(ui, Button::new(tr(if busy { LINKING } else { YES })).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-yes"), Ask::Link { vrchat_id: vrchat_id.clone() });
        button(ui, Button::new(tr(NOT_NOW)).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-not-now"), Ask::NotNow { vrchat_id: vrchat_id.clone() });
        button(ui, Button::new(tr(NEVER)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-never"), Ask::Never { vrchat_id: vrchat_id.clone() });
        let close = Rect::from_min_size(pos2(rect.right() - pad - 28.0, rect.top() + pad - 4.0), vec2(28.0, 28.0));
        let closed = Button::new("").icon(icons::X).variant(Variant::Ghost).size(Size::Sm).id_salt("popup-vrchat-link-close").hint(tr(NOT_NOW)).show_at(ui, close).clicked();
        if closed || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctl.vrchat_link(Ask::PopupClosed { vrchat_id: vrchat_id.clone() });
        }
    });
}

/// Which two-step confirmation is currently armed in Settings › Linked VRChat accounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    Unlink(String),
    Report(String),
    ReportElsewhere(String),
}

/// Settings › Orbiters account's card of linked VRChat accounts. `confirm`: the account whose Unlink or Report waits for
/// its second press.
pub fn settings_card(ui: &mut Ui, cx: &Cx, confirm: &mut Option<Confirm>) {
    let status = &cx.snap.vrchat_link;
    let signed_in = matches!(cx.snap.account.state, crate::state::AccountState::SignedIn { .. } | crate::state::AccountState::Offline { username: Some(_) });
    if confirm.is_some() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        *confirm = None;
    }
    let sub = match (&status.unread, status.read) {
        _ if !signed_in => tr(SIGNED_OUT).to_string(),
        // A read failed: why, in its own words (b1203).
        (Some(unread), false) => unread_line(unread),
        (None, false) => tr(LOADING).to_string(),
        _ if status.accounts.len() > 1 => tr(PRIMARY_WHY).to_string(),
        _ => String::new(),
    };
    super::section(ui, cx, 3, icons::LINK_SIMPLE, tr(CARD), (!sub.is_empty()).then_some(sub.as_str()), |ui| {
        if !signed_in || !status.read {
            // Not reached, or refused: asked again now on a press (it is asked again by itself as well).
            if signed_in && matches!(status.unread, Some(Unread::Unreachable | Unread::Refused { .. })) && Button::new(tr(TRY_AGAIN)).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-links-try-again").show(ui).clicked() {
                cx.ctl.vrchat_link(Ask::Refresh);
            }
            return;
        }
        if status.accounts.is_empty() {
            note(ui, tr(NONE));
        }
        let busy = status.busy.is_some();
        for account in &status.accounts {
            let name = if account.display_name.is_empty() { account.vrchat_id.clone() } else { account.display_name.clone() };
            let label = if account.primary && status.accounts.len() > 1 { format!("{name} · {}", tr(PRIMARY)) } else { name };
            widgets::field(ui, &label, Some(how(account)), 300.0, |ui| {
                if matches!(confirm, Some(Confirm::Unlink(id)) if id == &account.vrchat_id) {
                    // It unlinks for good (Orbiters is told at once): a press of its own, never a held key's or the Unlink before it.
                    if widgets::activated_fresh(&Button::new(tr(UNLINK_SURE)).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-unlink-sure", account.vrchat_id.as_str())).show(ui)) {
                        cx.ctl.vrchat_link(Ask::Unlink { vrchat_id: account.vrchat_id.clone() });
                        *confirm = None;
                    }
                    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-unlink-cancel", account.vrchat_id.as_str())).show(ui).clicked() {
                        *confirm = None;
                    }
                    return;
                }
                if matches!(confirm, Some(Confirm::Report(id)) if id == &account.vrchat_id) {
                    // Opening a moderation report takes an explicit second press so one stray click never files a case.
                    if widgets::activated_fresh(&Button::new(tr(REPORT_SURE)).icon(icons::WARNING_CIRCLE).variant(Variant::Danger).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-report-sure", account.vrchat_id.as_str())).show(ui)) {
                        cx.ctl.vrchat_link(Ask::Report { vrchat_id: account.vrchat_id.clone() });
                        *confirm = None;
                    }
                    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-report-cancel", account.vrchat_id.as_str())).show(ui).clicked() {
                        *confirm = None;
                    }
                    return;
                }
                if !account.primary && Button::new(tr(MAKE_PRIMARY)).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-primary", account.vrchat_id.as_str())).show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Primary { vrchat_id: account.vrchat_id.clone() });
                }
                if Button::new(tr(UNLINK)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-unlink", account.vrchat_id.as_str())).show(ui).clicked() {
                    *confirm = Some(Confirm::Unlink(account.vrchat_id.clone()));
                }
                // An icon with its words as the hint: a row already holds two buttons; first click arms confirmation.
                let report_resp = Button::new("").icon(icons::WARNING_CIRCLE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).hint(tr(REPORT)).id_salt(("vrchat-link-report", account.vrchat_id.as_str())).show(ui);
                widgets::note_control(ui.ctx(), tr(REPORT), report_resp.rect, !busy);
                if report_resp.clicked() {
                    *confirm = Some(Confirm::Report(account.vrchat_id.clone()));
                }
            });
        }
        // The account played here, also after Not now or Don't ask again: linked from here on a press.
        let offer = status.offer.as_ref().or(status.manual_offer.as_ref());
        if let Some(offer) = offer {
            let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
            let sub = line(offer, crate::vrchat_link_ui::failed(status, &offer.vrchat_id), status.friends_on_claim.then_some(WHY));
            widgets::field(ui, &title, sub.as_deref(), 160.0, |ui| {
                if Button::new(tr(if busy { LINKING } else { YES })).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-yes").show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Link { vrchat_id: offer.vrchat_id.clone() });
                }
            });
        } else if status.max > 0 && status.accounts.len() >= status.max {
            note(ui, &fill(tr(MAX), &[("count", &status.max.to_string())]));
        } else if !status.accounts.is_empty() {
            note(ui, tr(ANOTHER));
        }
        // A refused Yes is said on the offer's row already.
        let on_row = offer.is_some_and(|o| crate::vrchat_link_ui::failed(status, &o.vrchat_id).is_some());
        if let Some(said) = status.said.as_ref().filter(|_| !on_row) {
            note(ui, &self::said(said));
            // An account linked to another Orbiters account, after Yes: reported from here too (with second-click confirm).
            if let (Said::Elsewhere { .. }, Some(vrchat_id)) = (said, &status.about) {
                if matches!(confirm, Some(Confirm::ReportElsewhere(id)) if id == vrchat_id) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                        if widgets::activated_fresh(&Button::new(tr(REPORT_SURE)).icon(icons::WARNING_CIRCLE).variant(Variant::Danger).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-report-sure").show(ui)) {
                            cx.ctl.vrchat_link(Ask::Report { vrchat_id: vrchat_id.clone() });
                            *confirm = None;
                        }
                        if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-report-cancel").show(ui).clicked() {
                            *confirm = None;
                        }
                    });
                } else if Button::new(tr(REPORT)).icon(icons::WARNING_CIRCLE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-report").show(ui).clicked() {
                    *confirm = Some(Confirm::ReportElsewhere(vrchat_id.clone()));
                }
            }
        }
    });
}

fn note(ui: &mut Ui, text: &str) {
    let g = ui.painter().layout_job(Txt::new(text, 12.5).color(theme::fg_3()).line_height(17.5).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(g.size() + vec2(0.0, 8.0), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg_3());
}
