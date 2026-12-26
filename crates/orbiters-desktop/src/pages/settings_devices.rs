//! Settings for automatic device sync, connection status and removal.

use super::{section, Cx};
use crate::devices::{name_of, platform_name, Action, Command, HandOver, NotTaken, Shown, State, Status};
use egui::Ui;
use orbiters_i18n::{fill, mark, tr, tr_n};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// What the card holds between frames: what is typed, and what asks before it is done.
#[derive(Default)]
pub struct DevicesUi {
    name: Option<String>,
    /// The device whose Remove was pressed once.
    pub(super) confirm_remove: Option<String>,
    confirm_leave: bool,
    confirm_forget: bool,
    /// Everything done for the other computers is on show, not only the newest.
    pub(super) all_deeds: bool,
}

pub const STOP_SHARING: &str = mark("Stop sharing sign-in");
pub const STOP_THROUGH: &str = mark("Stop sharing VRChat");
pub const SHARE_AGAIN: &str = mark("Share VRChat again");
pub const TITLE: &str = mark("My devices");
pub const WHAT_SERVER_READS: &str = mark("Devices signed in to your Orbiters account join automatically. They can share your history, media and VRChat sign-in directly with each other.");
/// The switch for hiding at VRChat what was dismissed on another device (round 6: off by default).
pub const HIDE_AT_VRCHAT: &str = mark("Off: what you dismiss on another of your devices is hidden in Orbiters here, and nothing is sent to VRChat from this computer. On: this computer also hides it at VRChat, once, for the VRChat account it was shown under.");
/// A second copy of this computer's devices key writes too (round 7, A33).
const CLONED: &str = mark("Another copy of this computer uses the same keys for your devices (a copied disk, or a backup running on another computer), so this one stopped writing to keep your changes from getting lost. Set this computer up again: Start again on this device, then add it from one of your other devices.");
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

/// A default-on preference never exposes a private rollout before the server offers it.
pub fn offered(status: &Status) -> bool {
    status.offered == Some(true)
}

pub fn card(ui: &mut Ui, cx: &Cx, index: usize, ui_state: &mut DevicesUi) {
    let status: &Status = &cx.snap.devices;
    let on = cx.snap.settings.devices.sync;
    if !offered(status) {
        return;
    }
    let sub = match &status.state {
        State::Off => tr("Your Orbiters apps on other computers, and later your phone"),
        State::Absent => tr("Not offered for your account right now"),
        State::SignedOut => tr("Sign in to Orbiters to use your devices together"),
        State::Connecting => tr("Connecting…"),
        State::NoLog => tr("Connecting…"),
        State::Outside => tr("Connecting…"),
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
                cx.ctl.patch_settings(serde_json::json!({ "devices": { "automatic_sync": sync } }));
            }
        });
        if !on {
            return;
        }
        // Closing the window quits there (no tray yet), and with it what the devices do together.
        if !orbiters_core::here::HERE.tray {
            note(ui, tr("On Linux your devices work together only while this window is open: closing it quits Orbiters - N4N0, which does not start with your session yet."), theme::fg_3());
            ui.add_space(12.0);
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
            State::NoLog => {}
            State::Outside => {
                widgets::separator(ui);
                note(ui, tr("Waiting for another device to come online. If none connects for 24 hours, this device starts a new group."), theme::fg_3());
                deeds(ui, status, ui_state);
            }
            State::Member => {
                member(ui, cx, status, ui_state, &send);
                super::settings_device_projects::row(ui, cx, status);
                super::settings_device_captures::rows(ui, cx, status);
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
    // It may tell why it stopped.
    deeds(ui, status, ui_state);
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
    // The store of what other devices may use cannot be read: said plainly, with the way out (round 3 S06).
    if let Some(trouble) = &status.vrchat_trouble {
        widgets::separator(ui);
        widgets::field(ui, tr("Your VRChat sign-in on your devices"), Some(trouble), 260.0, |ui| {
            if Button::new(tr("Reset")).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-reset").enabled(!status.busy).confirm(ui) {
                send(Action::VrchatReset);
            }
        });
    }
    if status.vrchat_borrowed {
        widgets::separator(ui);
        note(ui, tr("A VRChat sign-in borrowed from VRCX stays on this computer."), theme::fg_3());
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
    for device in &status.devices {
        widgets::separator(ui);
        device_row(ui, status, device, ui_state, send);
    }
    deeds(ui, status, ui_state);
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

fn history_line(ctx: &egui::Context, state: orbiters_records::HistoryState) -> String {
    use orbiters_records::HistoryState;
    match state {
        HistoryState::Synced(ms) => {
            let at = ms / 1000;
            let now = orbiters_core::diagnostics::now_ms() / 1000;
            let time = if orbiters_ui::format::relative_time_changes_in(at, now).is_some() {
                super::ago(ctx, at, now)
            } else {
                super::local_time_unix(at)
            };
            return fill(&tr("History last synced {time}"), &[("time", &time)]);
        }
        HistoryState::Connecting => tr("Waiting for a direct connection to sync history."),
        HistoryState::Account => tr("Sign in to the same VRChat account on both computers to sync history."),
        HistoryState::More => tr("Syncing history…"),
        HistoryState::Local => tr("This computer couldn’t read or save your history. It will try again."),
        HistoryState::Space => tr("Free up space on this computer to sync history."),
        HistoryState::Remote => tr("The other computer couldn’t send your history. It will try again."),
        HistoryState::Update => tr("Update N4N0 on both computers to sync history."),
        HistoryState::Link => tr("History sync paused until the devices reconnect."),
    }
    .to_string()
}

/// The newest lines on show before "Show all".
const DEEDS_SHOWN: usize = 3;

/// What this computer did at VRChat for the others: the newest few, or all that is kept.
fn deeds(ui: &mut Ui, status: &Status, ui_state: &mut DevicesUi) {
    if status.vrchat_deeds.is_empty() {
        return;
    }
    widgets::separator(ui);
    let count = status.vrchat_deeds.len();
    widgets::field(ui, tr("Done on VRChat for your other computers"), Some(tr("What was pressed there and sent from here, newest first. A computer you remove stays in this list.")), 160.0, |ui| {
        let label = if ui_state.all_deeds { tr("Show fewer").to_string() } else { orbiters_i18n::tr!("Show all {count}", count = count) };
        if count > DEEDS_SHOWN && Button::new(&label).variant(Variant::Ghost).size(Size::Sm).id_salt("vrchat-deeds-all").show(ui).clicked() {
            ui_state.all_deeds = !ui_state.all_deeds;
        }
    });
    for deed in status.vrchat_deeds.iter().take(if ui_state.all_deeds { count } else { DEEDS_SHOWN }) {
        note(ui, &deed_line(ui.ctx(), deed), theme::fg_3());
    }
    ui.add_space(12.0);
}

fn deed_line(ctx: &egui::Context, deed: &crate::devices::ThroughDeed) -> String {
    let now = orbiters_core::diagnostics::now_ms() / 1000;
    let when = if orbiters_ui::format::relative_time_changes_in(deed.at, now).is_some() { super::ago(ctx, deed.at, now) } else { super::local_time_unix(deed.at) };
    let line = format!("{} · {} · {when}", deed.what(), deed.by());
    let more = if deed.under_way { tr("Sending…") } else { tr("VRChat’s answer was lost") };
    if deed.sure { line } else { format!("{line} · {more}") }
}

/// A VRChat sign-in that was not taken, on either computer's row.
fn hand_over_line(not: HandOver) -> &'static str {
    match (not.here, not.why) {
        (true, NotTaken::Refused) => tr("VRChat didn’t accept that computer’s sign-in here. Sign in to VRChat on this computer."),
        (true, NotTaken::SecondStep) => tr("VRChat asked for a code here. Sign in to VRChat on this computer."),
        (true, NotTaken::Passing) => tr("This computer couldn’t use that VRChat sign-in yet. It will try again."),
        (false, NotTaken::Refused) => tr("VRChat didn’t accept your sign-in on that computer. Sign in to VRChat there."),
        (false, NotTaken::SecondStep) => tr("VRChat asked for a code on that computer. Sign in to VRChat there."),
        (false, NotTaken::Passing) => tr("That computer couldn’t use your VRChat sign-in yet. It will try again."),
    }
}

fn device_row(ui: &mut Ui, status: &Status, device: &Shown, ui_state: &mut DevicesUi, send: &dyn Fn(Action)) {
    let label = format!("{}  {}", glyph(&device.platform), device.name);
    let desc = if device.platform.is_empty() { tr("One of your devices").to_string() } else { platform_name(&device.platform) };
    // How the direct link reaches it: one quiet line, only while the link runs.
    let desc = match device.link {
        Some(line) => format!("{desc}
{}", line.text()),
        None => desc,
    };
    // Its key's code beside its name (S03); a look-alike name said; and whether it may use this device's VRChat sign-in without
    // asking (revocable here).
    let desc = if device.code.is_empty() { desc } else { format!("{desc} · {}", fill(&tr("code {code}"), &[("code", &device.code)])) };
    let desc = if device.conflict { format!("{desc}
{}", tr("Another of your devices shows this same code: remove the one you do not recognise.")) } else { desc };
    let desc = if device.look_alike { format!("{desc}
{}", tr("Another of your devices has a similar name: tell them apart by their codes.")) } else { desc };
    let desc = if device.vrchat_always { format!("{desc}
{}", tr("Uses your VRChat sign-in without asking")) } else { desc };
    let desc = if device.vrchat_through { format!("{desc}
{}", tr("Uses VRChat through this computer")) } else { desc };
    let desc = if device.vrchat_refused { format!("{desc}
{}", tr("Your VRChat is not shared with it")) } else { desc };
    let mut desc = desc;
    if let Some(not) = device.hand_over {
        desc.push('\n');
        desc.push_str(hand_over_line(not));
    }
    if let Some(state) = device.history {
        desc.push('\n');
        desc.push_str(&history_line(ui.ctx(), state));
    }
    let confirming = ui_state.confirm_remove.as_deref() == Some(device.id.as_str());
    if confirming {
        desc.push('\n');
        desc.push_str(tr("Removing this computer stops sync. If it’s lost, also sign it out of Orbiters."));
    }
    widgets::field(ui, &label, Some(&desc), 250.0, |ui| {
        if confirming {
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
            if device.hand_over.is_some_and(|h| h.here) {
                ui.add_space(8.0);
                if Button::new(tr("Try again")).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-again", &device.id)).enabled(!status.busy).show(ui).clicked() {
                    send(Action::VrchatTryAgain(device.id.clone()));
                }
            }
            if device.vrchat_refused {
                ui.add_space(8.0);
                if Button::new(tr(SHARE_AGAIN)).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-allow", &device.id)).enabled(!status.busy).confirm(ui) {
                    send(Action::VrchatAllow(device.id.clone()));
                }
            } else if device.vrchat_always || device.vrchat_through {
                ui.add_space(8.0);
                // One that only uses it through here has no sign-in to stop sharing.
                let stop = if device.vrchat_always { STOP_SHARING } else { STOP_THROUGH };
                if Button::new(tr(stop)).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-stop", &device.id)).enabled(!status.busy).confirm(ui) {
                    send(Action::VrchatStop(device.id.clone()));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_card_is_invisible_to_unlisted_members_even_with_default_sync() {
        use crate::devices::{State, Status};
        let not_offered = Status { state: State::Absent, offered: Some(false), ..Default::default() };
        assert!(!super::offered(&not_offered), "an unlisted account must see no device controls");
        assert!(!super::offered(&Status::default()), "no flash before the answer");
        assert!(super::offered(&Status { offered: Some(true), ..Default::default() }));
    }

    #[test]
    fn a_time_reads_as_its_utc_date() {
        assert_eq!(super::when(0), "1970-01-01 00:00 UTC");
        assert_eq!(super::when(1_764_510_300_000), "2025-11-30 13:45 UTC");
    }

    #[test]
    fn removal_and_sharing_explain_what_to_do_on_each_machine() {
        let source = include_str!("settings_devices.rs").split("#[cfg(test)]").next().unwrap();
        assert!(source.contains("sign it out of Orbiters"));
    }

    #[test]
    fn removal_and_sharing_explain_borrowed_sessions() {
        let source = include_str!("settings_devices.rs").split("#[cfg(test)]").next().unwrap();
        assert!(source.contains("VRCX"));
    }

    #[test]
    fn removal_and_sharing_show_history_results() {
        let source = include_str!("settings_devices.rs").split("#[cfg(test)]").next().unwrap();
        assert!(source.contains("History last synced"));
        assert!(source.contains("history") && source.contains("another device"));
    }

}

#[test]
fn recent_history_uses_the_same_relative_time_as_other_pages() {
    let now = orbiters_core::diagnostics::now_ms();
    let old = now / 1000 - 8 * 86400;
    let text = history_line(&egui::Context::default(), orbiters_records::HistoryState::Synced(old * 1000));
    assert!(text.contains(&super::local_time_unix(old)));
    for age in [0, 300] {
        let then = now / 1000 - age;
        let text = history_line(&egui::Context::default(), orbiters_records::HistoryState::Synced(then * 1000));
        assert!(text.contains(&orbiters_ui::format::relative_time(then, now / 1000)), "{text}");
    }
}
