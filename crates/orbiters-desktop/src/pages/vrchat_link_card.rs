//! Linking the VRChat account played here (b1203, controller/vrchat_link.rs): Home's section ("Link Nova to your Orbiters
//! account?" Yes / Not now), its popup once per account (with "Don't ask again for this account"), and Settings' list of
//! the VRChat accounts linked (how each was linked, the primary, Confirm, Unlink).

use super::Cx;
use crate::backend::Ctl;
use crate::parts::vrchat_link::{Ask, Linked, Offer, Said, Status, Unread};
use egui::{pos2, vec2, Align2, Id, Order, Rect, Sense, Ui};
use orbiters_i18n::{fill, mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

pub const TITLE: &str = mark("Link {name} to your Orbiters account?");
pub const PLAYING: &str = mark("You're playing VRChat as {name}. Linking takes effect at once: your avatars, events and the app's features use it right away.");
pub const PLAYING_SESSION: &str = mark("You're playing VRChat as {name}, and Orbiters - N4N0 is signed in to VRChat with it: Link also confirms it's yours, with a friend request from it to Orbiters' VRChat account.");
pub const LATER: &str = mark("Shared 3D pictures, calls and age verification wait until it's confirmed: sign in to VRChat with it in Settings › VRChat account, then press Confirm.");
pub const YES: &str = mark("Yes, link it");
pub const NOT_NOW: &str = mark("Not now");
pub const NEVER: &str = mark("Don't ask again for this account");
pub const LINKED: &str = mark("{name} is linked to your Orbiters account.");
pub const LINKED_PROVEN: &str = mark("{name} is linked to your Orbiters account and confirmed.");
pub const ELSEWHERE: &str = mark("{name} is linked to another Orbiters account. Sign in to VRChat with it in Settings › VRChat account to prove it's yours: it then moves here.");
pub const UNLINKED: &str = mark("{name} was unlinked.");
/// b1203 r3: "Report a problem with this link" (Home's outcome, Settings' rows), a case for Orbiters staff.
pub const REPORT: &str = mark("Report a problem with this link");
pub const REPORTED: &str = mark("Reported: Orbiters staff will look at the link of {name} and can undo a wrong one.");
pub const CARD: &str = mark("Linked VRChat accounts");
pub const PRIMARY: &str = mark("Primary");
pub const MAKE_PRIMARY: &str = mark("Make primary");
pub const CONFIRM: &str = mark("Confirm");
pub const UNLINK: &str = mark("Unlink");
pub const UNLINK_SURE: &str = mark("Unlink for good");
pub const NONE: &str = mark("No VRChat account is linked yet. Play VRChat with yours and Orbiters - N4N0 offers to link it.");
pub const ANOTHER: &str = mark("To link another account, play VRChat with it: Orbiters - N4N0 offers to link it. The Orbiters website links accounts too, in Account › Connections.");
pub const PRIMARY_WHY: &str = mark("The primary account is the one Orbiters invites to events and uses where one account is needed.");
pub const SIGNED_OUT: &str = mark("Sign in to Orbiters to see the VRChat accounts linked to it.");
pub const LOADING: &str = mark("Reading your linked accounts…");
/// b1203: why the list is not shown, once a read failed (never a "Reading…" that stays: a read waits 10 s at most).
pub const NOT_OFFERED: &str = mark("Linked VRChat accounts aren't available on this Orbiters server yet. This card updates by itself once they are.");
pub const LIST_SIGNED_OUT: &str = mark("Orbiters no longer accepts this sign-in. Sign in to Orbiters again to see your linked accounts.");
pub const LIST_REFUSED: &str = mark("Orbiters refused to show your linked accounts: {reason}");
pub const LIST_UNREACHABLE: &str = mark("Orbiters could not be reached. Your linked accounts show here once it answers.");
pub const TRY_AGAIN: &str = mark("Try again");

/// What the card says while it has no list, once a read failed.
pub fn unread_line(unread: &Unread) -> String {
    match unread {
        Unread::NotOffered => tr(NOT_OFFERED).to_string(),
        Unread::SignedOut => tr(LIST_SIGNED_OUT).to_string(),
        Unread::Refused { message } => fill(tr(LIST_REFUSED), &[("reason", message)]),
        Unread::Unreachable => tr(LIST_UNREACHABLE).to_string(),
    }
}
pub const HOW_CLAIMED: &str = mark("Linked from Orbiters - N4N0, not confirmed yet");
pub const HOW_SESSION: &str = mark("Confirmed with your VRChat sign-in");
pub const HOW_FRIEND: &str = mark("Confirmed by friend request");
pub const HOW_CODE: &str = mark("Confirmed with a code in its VRChat bio");
pub const SESSION_TITLE: &str = mark("Link {name}, signed in to VRChat here?");
pub const SESSION_BODY: &str = mark("Orbiters - N4N0 is signed in to VRChat as {name}. Linking it also confirms it's yours, with a friend request from it to Orbiters' VRChat account.");
pub const SESSION_LINK: &str = mark("Link this account");
pub const HOW_STAFF: &str = mark("Confirmed by Orbiters staff");
pub const HOW_GROUP: &str = mark("Imported from a VRChat group");
pub const MAX: &str = mark("{count} VRChat accounts at most: unlink one to link another.");

/// How a link was made, in words.
pub fn how(account: &Linked) -> &'static str {
    let words = match account.how.as_str() {
        "claimed" => HOW_CLAIMED,
        "session" => HOW_SESSION,
        "code" => HOW_CODE,
        "staff" => HOW_STAFF,
        "group" => HOW_GROUP,
        _ => HOW_FRIEND,
    };
    tr(words)
}

/// What a press came to, in words; none for what needs no line.
pub fn said(said: &Said) -> String {
    match said {
        Said::Linked { name, proven: true } => fill(tr(LINKED_PROVEN), &[("name", name)]),
        Said::Linked { name, .. } => fill(tr(LINKED), &[("name", name)]),
        Said::Elsewhere { name } => fill(tr(ELSEWHERE), &[("name", name)]),
        Said::Unlinked { name } => fill(tr(UNLINKED), &[("name", name)]),
        Said::Reported { name } => fill(tr(REPORTED), &[("name", name)]),
        Said::Failed { message } => message.clone(),
    }
}

fn body(offer: &Offer) -> String {
    let first = fill(tr(if offer.session { PLAYING_SESSION } else { PLAYING }), &[("name", &offer.display_name)]);
    if offer.session { first } else { format!("{first} {}", tr(LATER)) }
}

/// Words wrapped to `width` at `at`; their height.
fn words(p: &egui::Painter, at: egui::Pos2, text: &str, size: f32, color: egui::Color32, width: f32) -> f32 {
    let galley = p.layout_job(Txt::new(text, size).color(color).line_height(size + 5.0).job(width));
    let h = galley.size().y;
    p.galley(at, galley, color);
    h
}

/// Home's section: the offer while there is one, then what Yes came to (until the account played changes).
pub fn card(ui: &mut Ui, cx: &mut Cx, index: usize) {
    let status = cx.snap.vrchat_link.clone();
    let offer = status.offer.clone();
    let outcome = status.said.as_ref().filter(|s| !matches!(s, Said::Unlinked { .. })).map(said);
    if offer.is_none() && outcome.is_none() {
        return;
    }
    let w = ui.available_width();
    let text_w = (w - 64.0 - 24.0).max(160.0);
    let line = offer.as_ref().map(body).or(outcome.clone()).unwrap_or_default();
    let measured = ui.painter().layout_job(Txt::new(&line, 12.5).line_height(17.5).job(text_w)).size().y;
    // After a Yes or Confirm: the link can be reported from here (b1203 r3).
    let report = (offer.is_none() && matches!(status.said, Some(Said::Linked { .. } | Said::Elsewhere { .. }))).then_some(status.about.clone()).flatten();
    let height = 20.0 + if offer.is_some() { 24.0 } else { 0.0 } + measured + if offer.is_some() { 48.0 } else { 18.0 } + if report.is_some() { 42.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, rect, 14.0, theme::surface());
    let chip = Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 16.0), vec2(32.0, 32.0));
    p.rect_filled(chip, theme::radius(10.0), theme::alpha(theme::accent(), 0.14));
    widgets::icon(&p, chip.center(), icons::LINK_SIMPLE, 15.0, theme::accent());
    let x = chip.right() + 14.0;
    let mut y = rect.top() + 18.0;
    let busy = status.busy.is_some();
    match offer {
        Some(offer) => {
            let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
            widgets::text_truncated(&p, pos2(x, y + 8.0), Align2::LEFT_CENTER, &Txt::new(title, 14.0).weight(weight::SEMIBOLD), text_w);
            y += 24.0;
            y += words(&p, pos2(x, y), &line, 12.5, theme::fg_2(), text_w) + 10.0;
            let yes = Button::new(tr(YES)).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-yes");
            let yw = yes.desired_width(ui);
            if yes.show_at(ui, Rect::from_min_size(pos2(x, y), vec2(yw, 32.0))).clicked() {
                cx.ctl.vrchat_link(Ask::Link { vrchat_id: offer.vrchat_id.clone() });
            }
            let later = Button::new(tr(NOT_NOW)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-not-now");
            let lw = later.desired_width(ui);
            if later.show_at(ui, Rect::from_min_size(pos2(x + yw + 8.0, y), vec2(lw, 32.0))).clicked() {
                cx.ctl.vrchat_link(Ask::NotNow { vrchat_id: offer.vrchat_id.clone() });
            }
        }
        None => {
            y += words(&p, pos2(x, y + 4.0), &line, 12.5, theme::fg_2(), text_w) + 14.0;
            if let Some(vrchat_id) = report {
                let b = Button::new(tr(REPORT)).icon(icons::WARNING_CIRCLE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-link-report");
                let bw = b.desired_width(ui);
                if b.show_at(ui, Rect::from_min_size(pos2(x - 8.0, y), vec2(bw, 32.0))).clicked() {
                    cx.ctl.vrchat_link(Ask::Report { vrchat_id });
                }
            }
        }
    }
}

fn popup_id() -> Id {
    Id::unique("orbiters-vrchat-link-popup")
}

/// The popup, once per account: at the page's foot, over nothing that matters, until answered or closed.
pub fn popup(ui: &mut Ui, ctl: &Ctl, status: &Status, page: Rect) {
    let Some(offer) = status.offer.as_ref().filter(|o| o.popup) else { return };
    let ctx = ui.ctx().clone();
    let id = popup_id();
    let enter = anim::spring_from(&ctx, id.with("enter"), [0.0], [1.0], Spring::SOFT)[0];
    let pad = 20.0;
    let width = (page.width() - 48.0).clamp(320.0, 620.0);
    let text_w = width - pad * 2.0 - 40.0;
    let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
    let text = body(offer);
    let tg = ui.painter().layout_job(Txt::new(&title, 15.0).weight(weight::SEMIBOLD).line_height(21.0).job(text_w));
    let bg = ui.painter().layout_job(Txt::new(&text, 12.5).line_height(18.0).job(text_w));
    let h = pad + tg.size().y + 8.0 + bg.size().y + 16.0 + 32.0 + pad;
    let base = Rect::from_min_size(pos2(page.right() - 24.0 - width, page.bottom() - 24.0 - h), vec2(width, h));
    let rect = base.translate(vec2(0.0, 30.0 * (1.0 - enter)));
    let busy = status.busy.is_some();
    orbiters_ui::front::area(&ctx, id, Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.multiply_opacity(enter.clamp(0.0, 1.0));
        ui.interact(rect, id.with("card"), Sense::click());
        let p = ui.painter().clone();
        widgets::panel(&p, rect, 18.0);
        let chip = Rect::from_min_size(rect.min + vec2(pad, pad), vec2(28.0, 28.0));
        p.rect_filled(chip, theme::radius(9.0), theme::alpha(theme::accent(), 0.16));
        widgets::icon(&p, chip.center(), icons::LINK_SIMPLE, 15.0, theme::accent());
        let x = chip.right() + 12.0;
        let mut y = rect.top() + pad;
        p.galley(pos2(x, y), tg.clone(), theme::fg());
        y += tg.size().y + 8.0;
        p.galley(pos2(x, y), bg.clone(), theme::fg_2());
        y += bg.size().y + 16.0;
        let mut at = x;
        let mut button = |ui: &mut Ui, b: Button, ask: Ask| {
            let bw = b.desired_width(ui);
            if b.show_at(ui, Rect::from_min_size(pos2(at, y), vec2(bw, 32.0))).clicked() {
                ctl.vrchat_link(ask);
            }
            at += bw + 8.0;
        };
        let vrchat_id = offer.vrchat_id.clone();
        button(ui, Button::new(tr(YES)).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-yes"), Ask::Link { vrchat_id: vrchat_id.clone() });
        button(ui, Button::new(tr(NOT_NOW)).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-not-now"), Ask::NotNow { vrchat_id: vrchat_id.clone() });
        button(ui, Button::new(tr(NEVER)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("popup-vrchat-link-never"), Ask::Never { vrchat_id: vrchat_id.clone() });
        let close = Rect::from_min_size(pos2(rect.right() - pad - 28.0, rect.top() + pad - 4.0), vec2(28.0, 28.0));
        let closed = Button::new("").icon(icons::X).variant(Variant::Ghost).size(Size::Sm).id_salt("popup-vrchat-link-close").hint(tr(NOT_NOW)).show_at(ui, close).clicked();
        if closed || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctl.vrchat_link(Ask::PopupClosed { vrchat_id: vrchat_id.clone() });
        }
    });
}

/// Settings › Orbiters account's card of linked VRChat accounts. `unlinking`: the account whose Unlink waits for its
/// second press.
pub fn settings_card(ui: &mut Ui, cx: &Cx, unlinking: &mut Option<String>) {
    let status = &cx.snap.vrchat_link;
    let signed_in = matches!(cx.snap.account.state, crate::state::AccountState::SignedIn { .. } | crate::state::AccountState::Offline { username: Some(_) });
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
                if unlinking.as_deref() == Some(account.vrchat_id.as_str()) {
                    if Button::new(tr(UNLINK_SURE)).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-unlink-sure", account.vrchat_id.as_str())).show(ui).clicked() {
                        cx.ctl.vrchat_link(Ask::Unlink { vrchat_id: account.vrchat_id.clone() });
                        *unlinking = None;
                    }
                    return;
                }
                if status.can_confirm(&account.vrchat_id) && Button::new(tr(CONFIRM)).icon(icons::SEAL_CHECK).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-confirm", account.vrchat_id.as_str())).show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Confirm { vrchat_id: account.vrchat_id.clone() });
                }
                if !account.primary && Button::new(tr(MAKE_PRIMARY)).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-primary", account.vrchat_id.as_str())).show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Primary { vrchat_id: account.vrchat_id.clone() });
                }
                if Button::new(tr(UNLINK)).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(("vrchat-link-unlink", account.vrchat_id.as_str())).show(ui).clicked() {
                    *unlinking = Some(account.vrchat_id.clone());
                }
                // An icon with its words as the hint: a row already holds up to three buttons.
                if Button::new("").icon(icons::WARNING_CIRCLE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).hint(tr(REPORT)).id_salt(("vrchat-link-report", account.vrchat_id.as_str())).show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Report { vrchat_id: account.vrchat_id.clone() });
                }
            });
        }
        if let Some(offer) = &status.offer {
            let title = fill(tr(TITLE), &[("name", &offer.display_name)]);
            widgets::field(ui, &title, Some(&body(offer)), 160.0, |ui| {
                if Button::new(tr(YES)).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-yes").show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Link { vrchat_id: offer.vrchat_id.clone() });
                }
            });
        }
        if let Some(offer) = &status.session_offer {
            let title = fill(tr(SESSION_TITLE), &[("name", &offer.display_name)]);
            let body = fill(tr(SESSION_BODY), &[("name", &offer.display_name)]);
            widgets::field(ui, &title, Some(&body), 160.0, |ui| {
                if Button::new(tr(SESSION_LINK)).icon(icons::LINK_SIMPLE).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-session").show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::LinkSession { vrchat_id: offer.vrchat_id.clone() });
                }
            });
        }
        if status.offer.is_none() && status.session_offer.is_none() {
            if status.max > 0 && status.accounts.len() >= status.max {
                note(ui, &fill(tr(MAX), &[("count", &status.max.to_string())]));
            } else if !status.accounts.is_empty() {
                note(ui, tr(ANOTHER));
            }
        }
        if let Some(said) = &status.said {
            note(ui, &self::said(said));
            // An account linked to another Orbiters account, after Yes: reported from here too.
            if let (Said::Elsewhere { .. }, Some(vrchat_id)) = (said, &status.about) {
                if Button::new(tr(REPORT)).icon(icons::WARNING_CIRCLE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("settings-vrchat-link-report").show(ui).clicked() {
                    cx.ctl.vrchat_link(Ask::Report { vrchat_id: vrchat_id.clone() });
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
