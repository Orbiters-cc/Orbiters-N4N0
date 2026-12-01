//! Settings, Account, My devices (stream F of 2026-11-30, protocol v2): this app among the member's other Orbiters apps. The
//! switch; the first device or a start over, confirmed with a code sent by email; joining from this device with a code both
//! devices show and two confirmations (Same code here, Add there); the devices asking to join and the member's devices; a
//! start over waiting its 24 hours with "This was not me"; the history-mismatch stop; and in plain words what Orbiters can and
//! cannot read. Absent (not drawn at all) where this computer cannot keep the key safely or Orbiters does not offer it.

use super::{section, Cx};
use crate::devices::{name_of, platform_name, spaced, Action, CodeOp, Command, Request, Shown, State, Status};
use egui::Ui;
use orbiters_i18n::{fill, mark, tr, tr_n};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// What the card holds between frames: what is typed, and what asks before it is done.
#[derive(Default)]
pub struct DevicesUi {
    name: Option<String>,
    code: String,
    /// The device whose Remove was pressed once.
    confirm_remove: Option<String>,
    confirm_leave: bool,
    confirm_forget: bool,
    confirm_start_over: bool,
}

pub const TITLE: &str = mark("My devices");
pub const WHAT_SERVER_READS: &str = mark("What one device puts away or receives shows on your others. Orbiters passes it along encrypted with keys only your devices have: it sees which devices you have, never what they send each other. Your pictures never go through Orbiters.");
const NO_RECOVERY: &str = mark("Start over when you no longer have any of your other devices: this one makes new keys, what your devices kept at Orbiters is dropped, and each other device must be added again. Your devices are told and can say it was not you; unless one of them accepts it, it takes effect after 24 hours.");
/// The switch for hiding at VRChat what was dismissed on another device (round 6: off by default).
pub const HIDE_AT_VRCHAT: &str = mark("Off: what you dismiss on another of your devices is hidden in Orbiters here, and nothing is sent to VRChat from this computer. On: this computer also hides it at VRChat, once, for the VRChat account it was shown under.");
/// A second copy of this computer's devices key writes too (round 7, A33).
const CLONED: &str = mark("Another copy of this computer uses the same keys for your devices (a copied disk, or a backup running on another computer), so this one stopped writing to keep your changes from getting lost. Set this computer up again: Start again on this device, then add it from one of your other devices.");
const FIRST: &str = mark("Make this computer your first device: it holds the keys your other devices will use. A code is sent to your account's email to confirm it is you.");
const JOIN: &str = mark("Ask to join from here, then open Settings, My devices on one of your devices: it shows this one and compares a code with it.");
const MISMATCH: &str = mark("Your devices' history on Orbiters does not match this device's, so it stopped syncing. Nothing was lost here. If you did not change your devices, someone may have; leave and start again on this device, then add it from one of your devices.");
const REPLACED: &str = mark("Your devices were reset from another device, so this one stopped syncing. Nothing was lost here. If that was not you, change your Orbiters password; then start again on this device to join the new set.");
const REMOVED: &str = mark("This device is no longer among your devices: it keeps what it already had and gets nothing newer. Start again on this device to ask to join once more.");

/// The refused changes said one by one, at most.
const PARKED_SHOWN: usize = 4;

/// What a change not sent is, as the person reads it.
fn parked_what(kind: &str) -> String {
    match kind {
        "dismissed" => tr("a put-away boop"),
        "invite" => tr("an invite"),
        "alert" => tr("a friend alert"),
        "device" => tr("this device's name"),
        "link" | "dial" => tr("the direct link's address"),
        _ => tr("a change"),
    }
    .to_string()
}

/// Why Orbiters refused it.
fn parked_why(why: &str) -> String {
    match why {
        "mailbox_full" => tr("Your devices' mailbox on Orbiters is full: it is sent as soon as there is room."),
        "item_too_large" => tr("It is too large to send."),
        "restored" => tr("This computer's copy of your devices was restored from an earlier one: this change may already have been made. Make it again if it is missing."),
        _ => tr("Orbiters refused it."),
    }
    .to_string()
}

fn note(ui: &mut Ui, text: &str, color: egui::Color32) {
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(color).line_height(18.0).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    ui.painter().galley(r.min, g, color);
}

fn glyph(platform: &str) -> &'static str {
    match platform {
        "ios" | "android" => icons::DEVICE_MOBILE,
        _ => icons::DESKTOP,
    }
}

/// A time as people read it ("2026-12-01 14:05"), from Unix ms.
fn when(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm), UTC.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rest / 3600, rest % 3600 / 60) // i18n: not shown (a date's digits)
}

/// Whether the card shows (besides `HERE.devices`, which the page's gate asks): Orbiters offers it to the account, or the switch
/// is on — so a switch turned on can always be turned off, whatever Orbiters says later (F14).
pub fn offered_or_on(status: &Status, sync: bool) -> bool {
    status.offered == Some(true) || sync
}

pub fn card(ui: &mut Ui, cx: &Cx, index: usize, ui_state: &mut DevicesUi) {
    let status: &Status = &cx.snap.devices;
    let on = cx.snap.settings.devices.sync;
    // Not offered and switched off: nothing of it shows. Switched on, it always shows, so it can be turned off (F14).
    if status.state == State::Absent && !on {
        return;
    }
    let sub = match &status.state {
        State::Off => tr("Your Orbiters apps on other computers, and later your phone"),
        State::Absent => tr("Not offered for your account right now"),
        State::SignedOut => tr("Sign in to Orbiters to use your devices together"),
        State::Connecting => tr("Connecting…"),
        State::NoLog => tr("No devices yet: this can be the first"),
        State::Outside => tr("Not among your devices yet"),
        State::Member => tr("Working as one with your other devices"),
        State::Removed => tr("No longer among your devices"),
        State::Mismatch => tr("Stopped: the history does not match"),
        State::Replaced => tr("Stopped: your devices were reset"),
        State::Cloned => tr("Stopped: another copy of this computer"),
        State::Unavailable(why) => why.as_str(),
    };
    section(ui, cx, index, icons::DESKTOP, tr(TITLE), Some(sub), |ui| {
        let mut sync = on;
        widgets::field(ui, tr("Use my devices together"), Some(tr(WHAT_SERVER_READS)), 48.0, |ui| {
            if widgets::toggle(ui, "devices-sync", &mut sync) {
                cx.ctl.patch_settings(serde_json::json!({ "devices": { "sync": sync } }));
            }
        });
        if !on {
            return;
        }
        let send = |action: Action| cx.ctl.devices(Command { generation: status.generation, action });
        match &status.state {
            // Not offered (or not known): asked again on a press, the cached answer dropped (B5).
            State::Unavailable(_) | State::Absent => {
                widgets::separator(ui);
                widgets::field(ui, tr("Ask Orbiters again"), None, 110.0, |ui| {
                    if Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        send(Action::Retry);
                    }
                });
            }
            State::NoLog => {
                widgets::separator(ui);
                code_row(ui, status, ui_state, CodeOp::Genesis, tr("Make this the first device"), tr(FIRST), &send);
            }
            State::Outside => {
                joining(ui, status, &send);
                widgets::separator(ui);
                start_over(ui, status, ui_state, &send);
            }
            State::Member => {
                member(ui, cx, status, ui_state, &send);
                super::settings_device_pictures::rows(ui, cx, status, &send);
            }
            State::Removed => stopped(ui, status, ui_state, tr("No longer among your devices"), tr(REMOVED), &send),
            State::Mismatch => stopped(ui, status, ui_state, tr("The history does not match"), tr(MISMATCH), &send),
            State::Replaced => stopped(ui, status, ui_state, tr("Your devices were reset"), tr(REPLACED), &send),
            State::Cloned => stopped(ui, status, ui_state, tr("Another copy of this computer writes"), tr(CLONED), &send),
            State::Off | State::SignedOut | State::Connecting => {}
        }
        if status.state == State::Absent {
            widgets::separator(ui);
            note(ui, tr("Orbiters does not offer My devices to your account right now. Nothing of it is kept on this computer; you can turn it off."), theme::fg_3());
        }
        if status.checking {
            // One row: what is happening, and the press that asks again (it also recovers by itself).
            widgets::separator(ui);
            widgets::field(ui, tr("Checking with Orbiters"), Some(tr("Checking that Orbiters still offers My devices: nothing new is applied here until it answers.")), 110.0, |ui| {
                if Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-checking-retry").show(ui).clicked() {
                    send(Action::Retry);
                }
            });
        }
        if status.unsaved {
            ui.add_space(4.0);
            note(ui, tr("This computer could not keep your devices' file: changes are not kept for your other devices until it can. Free some space."), theme::fg_3());
        }
        if status.not_synced > 0 {
            ui.add_space(4.0);
            note(ui, &tr_n("Not synced yet: {count} change waits to reach your other devices.", "Not synced yet: {count} changes wait to reach your other devices.", status.not_synced as u64), theme::fg_3());
        }
        // What Orbiters refused, each said with what it is (B8): a few lines, then how many more (no list of its own to scroll).
        for p in status.parked.iter().take(PARKED_SHOWN) {
            let line = if p.about.is_empty() {
                fill(&tr("Not sent: {what}. {why}"), &[("what", &parked_what(&p.kind)), ("why", &parked_why(&p.why))])
            } else {
                fill(&tr("Not sent: {what} ({about}). {why}"), &[("what", &parked_what(&p.kind)), ("about", &p.about), ("why", &parked_why(&p.why))])
            };
            note(ui, &line, theme::fg_3());
        }
        if status.parked.len() > PARKED_SHOWN {
            note(ui, &fill(&tr("And {count} more not sent."), &[("count", &(status.parked.len() - PARKED_SHOWN).to_string())]), theme::fg_3());
        }
        if status.held_back > 0 {
            ui.add_space(4.0);
            note(ui, &tr_n("{count} change from your other devices waits to be applied here.", "{count} changes from your other devices wait to be applied here.", status.held_back as u64), theme::fg_3());
        }
        ui.add_space(8.0);
    });
}

/// The emailed code's two steps: send it, then type it. `op` names what it confirms.
fn code_row(ui: &mut Ui, status: &Status, ui_state: &mut DevicesUi, op: CodeOp, label: &str, desc: &str, send: &dyn Fn(Action)) {
    if status.code_for == Some(op) {
        let desc = fill(&tr("Type the 6-digit code sent to your account's email. It works once, for 15 minutes. {what}"), &[("what", &desc)]);
        widgets::field(ui, label, Some(&desc), 250.0, |ui| {
            let typed = ui_state.code.trim().to_string();
            let ok = typed.len() == 6 && typed.chars().all(|c| c.is_ascii_digit());
            if Button::new(tr("Confirm")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-confirm-code", op as u8)).enabled(ok && !status.busy).confirm(ui) {
                send(Action::EnterCode(op, typed));
                ui_state.code.clear();
            }
            ui.add_space(8.0);
            widgets::text_field(ui, "devices-code", &mut ui_state.code, "123456", 110.0, false); // i18n: not shown (digits as a hint)
        });
        return;
    }
    widgets::field(ui, label, Some(desc), 200.0, |ui| {
        if Button::new(tr("Send the code")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-send-code", op as u8)).enabled(!status.busy).confirm(ui) {
            send(Action::RequestCode(op));
        }
    });
}

/// This device asking to join: the pairing's progress, its code and Same code.
fn joining(ui: &mut Ui, status: &Status, send: &dyn Fn(Action)) {
    widgets::separator(ui);
    let live = status.joining.as_ref().filter(|j| !j.broken);
    let Some(j) = live else {
        let desc = if status.joining.is_some() { tr("The last pairing stopped (it changed, was cancelled or took too long). Ask again to start a new one.") } else { tr(JOIN) };
        let paused = status.paused.then(|| tr("Too many pairings stopped this hour. Wait a while before trying again."));
        widgets::field(ui, tr("Ask to join"), Some(paused.unwrap_or(desc)), 160.0, |ui| {
            if Button::new(tr("Ask to join")).icon(icons::PLUS).variant(Variant::Primary).size(Size::Sm).id_salt("devices-join").enabled(!status.busy && !status.paused).confirm(ui) {
                send(Action::Join);
            }
        });
        return;
    };
    let cancel = |ui: &mut Ui| {
        if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("devices-cancel-join").enabled(!status.busy).show(ui).clicked() {
            send(Action::Cancel(j.sid.clone()));
        }
    };
    match (&j.code, &j.approver) {
        (Some(code), Some(approver)) if j.confirmed => {
            let desc = fill(&tr("Same code confirmed here. Now press Add beside this device on {device}."), &[("device", approver)]);
            widgets::field(ui, &fill(&tr("{device} must show {code}"), &[("device", approver), ("code", &spaced(code))]), Some(&desc), 100.0, cancel);
        }
        (Some(code), Some(approver)) => {
            let desc = fill(&tr("Press Same code only if {device} shows exactly this code. Then press Add there: this device joins only after both."), &[("device", approver)]);
            widgets::field(ui, &fill(&tr("{device} must show {code}"), &[("device", approver), ("code", &spaced(code))]), Some(&desc), 220.0, |ui| {
                if Button::new(tr("Same code")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt("devices-same").enabled(!status.busy).confirm(ui) {
                    send(Action::SameCode { sid: j.sid.clone(), code: code.clone() });
                }
                ui.add_space(8.0);
                cancel(ui);
            });
        }
        (_, Some(approver)) => {
            widgets::field(ui, tr("Comparing codes…"), Some(&fill(&tr("{device} is comparing codes with this device. Keep this page open."), &[("device", approver)])), 100.0, cancel);
        }
        _ => {
            widgets::field(ui, tr("Waiting for one of your devices"), Some(tr("Open Settings, My devices on one of your devices and press Compare codes beside this one.")), 100.0, cancel);
        }
    }
}

/// Start over from this device (with the emailed code), after a press that asks first.
fn start_over(ui: &mut Ui, status: &Status, ui_state: &mut DevicesUi, send: &dyn Fn(Action)) {
    if status.code_for == Some(CodeOp::Reset) || ui_state.confirm_start_over {
        code_row(ui, status, ui_state, CodeOp::Reset, tr("Start over"), tr(NO_RECOVERY), send);
        return;
    }
    widgets::field(ui, tr("Start over"), Some(tr(NO_RECOVERY)), 160.0, |ui| {
        if Button::new(tr("Start over")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-start-over").enabled(!status.busy).confirm(ui) {
            ui_state.confirm_start_over = true;
        }
    });
}

/// A stopped or removed device: what happened, and the one way on (a new start here, with a new key).
fn stopped(ui: &mut Ui, status: &Status, ui_state: &mut DevicesUi, label: &str, desc: &str, send: &dyn Fn(Action)) {
    widgets::separator(ui);
    widgets::field(ui, label, Some(desc), 300.0, |ui| {
        if ui_state.confirm_forget {
            if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("devices-forget-cancel").show(ui).clicked() {
                ui_state.confirm_forget = false;
            }
            ui.add_space(8.0);
            if Button::new(tr("Start again here")).variant(Variant::Danger).size(Size::Sm).id_salt("devices-forget-it").enabled(!status.busy).confirm(ui) {
                ui_state.confirm_forget = false;
                send(Action::Forget);
            }
        } else if Button::new(tr("Start again on this device")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-forget").enabled(!status.busy).confirm(ui) {
            ui_state.confirm_forget = true;
        }
    });
}

fn member(ui: &mut Ui, cx: &Cx, status: &Status, ui_state: &mut DevicesUi, send: &dyn Fn(Action)) {
    // A start over waiting: said first, with the answer.
    if let Some(reset) = &status.reset {
        widgets::separator(ui);
        let who = if reset.name.is_empty() { reset.short_id.clone() } else { format!("{} ({})", reset.name, reset.short_id) };
        if reset.own {
            widgets::field(ui, tr("Starting over"), Some(&fill(&tr("This device asked to start over. It takes effect on {when} unless one of your devices answers sooner."), &[("when", &when(reset.effective_at))])), 0.0, |_| {});
        } else {
            let desc = fill(&tr("{device} asked to reset your devices. On {when} your devices stop sharing with this one, unless you answer. If that was not you, press This was not me and change your Orbiters password."), &[("device", &who), ("when", &when(reset.effective_at))]);
            widgets::field(ui, tr("Someone asked to reset your devices"), Some(&desc), 280.0, |ui| {
                if Button::new(tr("It was me")).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-reset-accept").enabled(!status.busy).confirm(ui) {
                    send(Action::AnswerReset { accept: true, genesis: reset.genesis.clone() });
                }
                ui.add_space(8.0);
                if Button::new(tr("This was not me")).icon(icons::WARNING).variant(Variant::Danger).size(Size::Sm).id_salt("devices-reset-refuse").enabled(!status.busy).confirm(ui) {
                    send(Action::AnswerReset { accept: false, genesis: reset.genesis.clone() });
                }
            });
        }
    }
    // Sync 1130 S: devices asking to use this one's VRChat sign-in, each answered here (and told in the tray).
    for ask in &status.vrchat_asks {
        widgets::separator(ui);
        vrchat_ask_row(ui, status, ask, send);
    }
    // The store of what other devices may use cannot be read: said plainly, with the way out (round 3 S06).
    if let Some(trouble) = &status.vrchat_trouble {
        widgets::separator(ui);
        widgets::field(ui, tr("Your VRChat sign-in on your devices"), Some(trouble), 260.0, |ui| {
            if Button::new(tr("Reset")).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-reset").enabled(!status.busy).confirm(ui) {
                send(Action::VrchatReset);
            }
        });
    }
    // This device's name.
    widgets::separator(ui);
    let saved = if status.this_name.is_empty() { name_of(&cx.snap.settings.devices.name) } else { status.this_name.clone() };
    let typed = ui_state.name.get_or_insert_with(|| saved.clone());
    // This device's code, which the others show beside its name (sync 1130 S).
    let about_code = if status.this_code.is_empty() { String::new() } else { format!("
{}", fill(&tr("This device's code: {code}"), &[("code", &status.this_code)])) };
    let about = match status.this_link {
        Some(line) => format!("{}
{}", tr("How your other devices call this one."), line.text()),
        None => tr("How your other devices call this one.").to_string(),
    };
    let about = format!("{about}{about_code}");
    widgets::field(ui, tr("This device's name"), Some(&about), 300.0, |ui| {
        let changed = !typed.trim().is_empty() && typed.trim() != saved;
        if Button::new(tr("Save")).variant(Variant::Secondary).size(Size::Sm).enabled(changed && !status.busy).show(ui).clicked() {
            let name = typed.trim().to_string();
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "name": name } }));
            send(Action::Rename(name));
        }
        ui.add_space(8.0);
        widgets::text_field(ui, "devices-name", typed, &saved, 200.0, false);
    });
    // Hiding at VRChat what was dismissed on another device: the person's choice, off by default (nothing is sent to VRChat
    // from a computer where nobody acted unless they say so).
    widgets::separator(ui);
    let mut hide = cx.snap.settings.devices.hide_at_vrchat;
    widgets::field(ui, tr("Also hide at VRChat what I dismiss on my other devices"), Some(tr(HIDE_AT_VRCHAT)), 48.0, |ui| {
        if widgets::toggle(ui, "devices-hide-at-vrchat", &mut hide) {
            cx.ctl.patch_settings(serde_json::json!({ "devices": { "hide_at_vrchat": hide } }));
        }
    });
    for request in &status.requests {
        widgets::separator(ui);
        request_row(ui, status, request, send);
    }
    for device in &status.devices {
        widgets::separator(ui);
        device_row(ui, status, device, ui_state, send);
    }
    // Leaving, from this device.
    widgets::separator(ui);
    widgets::field(ui, tr("Leave"), Some(tr("This device leaves your devices: it forgets the keys, and the others make new ones. It keeps what it already had.")), 260.0, |ui| {
        if ui_state.confirm_leave {
            if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("devices-leave-cancel").show(ui).clicked() {
                ui_state.confirm_leave = false;
            }
            ui.add_space(8.0);
            if Button::new(tr("Leave now")).variant(Variant::Danger).size(Size::Sm).id_salt("devices-leave-it").enabled(!status.busy).confirm(ui) {
                ui_state.confirm_leave = false;
                send(Action::Leave);
            }
        } else if Button::new(tr("Leave")).variant(Variant::Secondary).size(Size::Sm).id_salt("devices-leave").enabled(!status.busy).confirm(ui) {
            ui_state.confirm_leave = true;
        }
    });
    ui.add_space(4.0);
    note(ui, tr("Removing a device makes new keys for the others: the removed one keeps what it already had and cannot read what they send next."), theme::fg_3());
}

/// A device asking to join: Compare codes, then its code and Add (written once it confirmed too), or Refuse.
fn request_row(ui: &mut Ui, status: &Status, r: &Request, send: &dyn Fn(Action)) {
    let label = format!("{}  {}", glyph(&r.platform), r.name);
    let desc = match (&r.code, r.comparing, r.added) {
        (Some(code), _, true) => fill(&tr("{platform} · code {code} · added here: it joins once it confirms the same code"), &[("platform", &platform_name(&r.platform)), ("code", &spaced(code))]),
        (Some(code), _, false) => fill(&tr("{platform} · asks to join · code {code}: add it only if {device} shows the same"), &[("platform", &platform_name(&r.platform)), ("code", &spaced(code)), ("device", &r.name)]),
        (None, true, _) => fill(&tr("{platform} · asks to join · waiting for it to answer the comparison…"), &[("platform", &platform_name(&r.platform))]),
        (None, false, _) => fill(&tr("{platform} · asks to join: compare codes first"), &[("platform", &platform_name(&r.platform))]),
    };
    widgets::field(ui, &label, Some(&desc), 250.0, |ui| {
        if r.code.is_some() && !r.added {
            if Button::new(tr("Add")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-add", &r.sid)).enabled(!status.busy).confirm(ui) {
                send(Action::Add { sid: r.sid.clone(), code: r.code.clone().unwrap_or_default() });
            }
        } else if r.code.is_none() && !r.comparing {
            let compare = Button::new(tr("Compare codes")).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-compare", &r.sid)).enabled(!status.busy && !status.paused);
            let compare = if status.paused { compare.hint(tr("Too many pairings stopped this hour. Wait a while before trying again.")) } else { compare };
            if compare.confirm(ui) {
                send(Action::Compare(r.sid.clone()));
            }
        }
        ui.add_space(8.0);
        if Button::new(tr("Refuse")).variant(Variant::Ghost).size(Size::Sm).id_salt(("devices-refuse", &r.sid)).enabled(!status.busy).confirm(ui) {
            send(Action::Cancel(r.sid.clone()));
        }
    });
}

/// "Let <device> use your VRChat sign-in?" (sync 1130 S): No, This time or Always.
fn vrchat_ask_row(ui: &mut Ui, status: &Status, ask: &crate::devices::VrchatAsk, send: &dyn Fn(Action)) {
    use crate::devices::Consent;
    // Which device, beyond its name (its own text): its platform and its key's code, which that device shows as its own (S03).
    let label = fill(&tr("Let {device} use your VRChat sign-in?"), &[("device", &ask.name)]);
    let mut desc = fill(&tr("{platform} · code {code} · VRChat account {account}"), &[("platform", &platform_name(&ask.platform)), ("code", &ask.code), ("account", &ask.account)]);
    if ask.look_alike {
        desc.push('\n');
        desc.push_str(tr("Another of your devices has a similar name: check this code on the device that asks."));
    }
    desc.push('\n');
    if ask.conflict {
        // Two of the member's devices show this code: neither can be told apart, so neither is approved (round 3 S03).
        desc.push_str(tr("Two of your devices show this same code, so this one cannot be told apart and cannot be given your sign-in. Remove the device you do not recognise."));
    } else if ask.borrowed {
        desc.push_str(tr("It has no VRChat session and asks for this device's, which is VRCX's sign-in. It goes to that device alone, directly and encrypted for it. A sign-in given cannot be taken back from here: only signing out in VRCX ends it. Always: for this device and this VRChat account, it no longer asks."));
    } else {
        desc.push_str(tr("It has no VRChat session and asks for this device's, so you need not sign in there. It goes to that device alone, directly and encrypted for it. A sign-in given cannot be taken back, except by Sign out everywhere. Always: for this device and this VRChat account, it no longer asks."));
    }
    // A press names this very question and what it showed (round 3 S02).
    let press = |consent: Consent| Action::VrchatAnswer { question: ask.question.clone(), code: ask.code.clone(), account: ask.account.clone(), consent };
    widgets::field(ui, &label, Some(&desc), 300.0, |ui| {
        if !ask.conflict {
            if Button::new(tr("Always")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt(("vrchat-always", &ask.question)).enabled(!status.busy).confirm(ui) {
                send(press(Consent::Always));
            }
            ui.add_space(8.0);
            if Button::new(tr("This time")).variant(Variant::Secondary).size(Size::Sm).id_salt(("vrchat-once", &ask.question)).enabled(!status.busy).confirm(ui) {
                send(press(Consent::ThisTime));
            }
            ui.add_space(8.0);
        }
        if Button::new(tr("No")).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-no", &ask.question)).enabled(!status.busy).confirm(ui) {
            send(press(Consent::No));
        }
    });
}

fn device_row(ui: &mut Ui, status: &Status, device: &Shown, ui_state: &mut DevicesUi, send: &dyn Fn(Action)) {
    let label = format!("{}  {}", glyph(&device.platform), device.name);
    let desc = if device.platform.is_empty() { tr("One of your devices").to_string() } else { platform_name(&device.platform) };
    // How the direct link (experimental) reaches it: one quiet line, only while the link runs.
    let desc = match device.link {
        Some(line) => format!("{desc}
{}", line.text()),
        None => desc,
    };
    // Its key's code beside its name (S03); a look-alike name said; and whether it may use this device's VRChat sign-in without
    // asking (taken back with Ask each time).
    let desc = if device.code.is_empty() { desc } else { format!("{desc} · {}", fill(&tr("code {code}"), &[("code", &device.code)])) };
    let desc = if device.conflict { format!("{desc}
{}", tr("Another of your devices shows this same code: remove the one you do not recognise.")) } else { desc };
    let desc = if device.look_alike { format!("{desc}
{}", tr("Another of your devices has a similar name: tell them apart by their codes.")) } else { desc };
    let desc = if device.vrchat_always { format!("{desc}
{}", tr("Uses your VRChat sign-in without asking")) } else { desc };
    widgets::field(ui, &label, Some(&desc), 250.0, |ui| {
        if ui_state.confirm_remove.as_deref() == Some(device.id.as_str()) {
            if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt(("devices-cancel", &device.id)).show(ui).clicked() {
                ui_state.confirm_remove = None;
            }
            ui.add_space(8.0);
            if Button::new(tr("Remove it")).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).id_salt(("devices-remove-it", &device.id)).enabled(!status.busy).confirm(ui) {
                ui_state.confirm_remove = None;
                send(Action::Remove(device.id.clone()));
            }
        } else {
            if Button::new(tr("Remove")).variant(Variant::Secondary).size(Size::Sm).id_salt(("devices-remove", &device.id)).enabled(!status.busy).confirm(ui) {
                ui_state.confirm_remove = Some(device.id.clone());
            }
            if device.vrchat_always {
                ui.add_space(8.0);
                if Button::new(tr("Ask each time")).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-stop", &device.id)).enabled(!status.busy).confirm(ui) {
                    send(Action::VrchatStop(device.id.clone()));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_card_shows_when_offered_or_switched_on_never_otherwise() {
        use crate::devices::{State, Status};
        let not_offered = Status { state: State::Absent, offered: Some(false), ..Default::default() };
        assert!(!super::offered_or_on(&not_offered, false), "gate off, switch off: nothing shows");
        assert!(super::offered_or_on(&not_offered, true), "switched on before: it stays, to be turned off");
        assert!(!super::offered_or_on(&Status::default(), false), "not known yet: nothing offered");
        assert!(super::offered_or_on(&Status { offered: Some(true), ..Default::default() }, false));
    }

    #[test]
    fn a_time_reads_as_its_utc_date() {
        assert_eq!(super::when(0), "1970-01-01 00:00 UTC");
        assert_eq!(super::when(1_764_510_300_000), "2025-11-30 13:45 UTC");
    }
}
