//! Settings, Account, My devices (stream F of 2026-11-30): this app among the member's other Orbiters apps. The switch, this
//! device's name, the other devices with their platform and when they were last seen, the approval of a new one with the code
//! both show, removal, "Start over", and in plain words what Orbiters can and cannot read.

use super::{section, Cx};
use crate::devices::{name_of, platform_name, Command, Shown, State, Status};
use egui::Ui;
use orbiters_i18n::{fill, mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// What the card holds between frames: the name as typed, and what asks before it is done.
#[derive(Default)]
pub struct DevicesUi {
    name: Option<String>,
    /// The device whose Remove was pressed once.
    confirm_remove: Option<String>,
    confirm_start_over: bool,
}

pub const TITLE: &str = mark("My devices");
pub const WHAT_SERVER_READS: &str = mark("What one device puts away or receives shows on your others. Orbiters passes it along encrypted with a key only your devices have: it sees your devices' names and when they were last seen, never what they send each other. Your pictures never go through Orbiters.");
const NO_RECOVERY: &str = mark("Start over when you no longer have any of your other devices: a new key is made here, everything your devices kept at Orbiters is dropped, and each other device must be added again. Orbiters cannot recover the old key, by design.");

fn note(ui: &mut Ui, text: &str, color: egui::Color32) {
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(color).line_height(18.0).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// "482913" as "482 913".
fn spaced(code: &str) -> String {
    format!("{} {}", code.get(..3).unwrap_or(""), code.get(3..).unwrap_or(""))
}

fn glyph(platform: &str) -> &'static str {
    match platform {
        "ios" | "android" => icons::DEVICE_MOBILE,
        _ => icons::DESKTOP,
    }
}

/// When a device was last seen, as people say it ("2026-11-30 14:05").
fn seen(iso: Option<&str>) -> String {
    match iso.and_then(|t| t.get(..16)) {
        Some(t) => fill(&tr("Last seen {when}"), &[("when", &t.replace('T', " "))]),
        None => tr("Not seen yet").to_string(),
    }
}

pub fn card(ui: &mut Ui, cx: &Cx, index: usize, ui_state: &mut DevicesUi) {
    let status: &Status = &cx.snap.devices;
    let on = cx.snap.settings.devices.sync;
    let sub = match &status.state {
        State::Off => tr("Your Orbiters apps on other computers, and later your phone"),
        State::SignedOut => tr("Sign in to Orbiters to use your devices together"),
        State::Connecting => tr("Connecting…"),
        State::Pending => tr("Waiting for one of your devices to add this one"),
        State::Ready => tr("Working as one with your other devices"),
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
        if let State::Unavailable(_) = status.state {
            widgets::separator(ui);
            widgets::field(ui, tr("Try again"), None, 110.0, |ui| {
                if Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.devices(Command::Retry);
                }
            });
            return;
        }
        if !matches!(status.state, State::Ready | State::Pending) {
            return;
        }
        // Reset by another device's Start over: said first, in plain words.
        if let Some(reset) = &status.reset {
            widgets::separator(ui);
            let when = reset.at.get(..16).map(|t| t.replace('T', " ")).unwrap_or_default();
            let desc = fill(&tr("{name} ({platform}) started over on {when}: this device shares nothing with your others until it is added again from there, after comparing codes. If that was not you, change your Orbiters password."), &[("name", &reset.name), ("platform", &platform_name(&reset.platform)), ("when", &when)]);
            widgets::field(ui, tr("Your devices were reset"), Some(&desc), 0.0, |_| {});
        }
        // This device's name.
        widgets::separator(ui);
        let saved = if status.this_name.is_empty() { name_of(&cx.snap.settings.devices.name) } else { status.this_name.clone() };
        let typed = ui_state.name.get_or_insert_with(|| saved.clone());
        widgets::field(ui, tr("This device's name"), Some(tr("How your other devices call this one.")), 300.0, |ui| {
            // (Laid out from the right: Save, then the field before it.)
            let changed = !typed.trim().is_empty() && typed.trim() != saved;
            if Button::new(tr("Save")).variant(Variant::Secondary).size(Size::Sm).enabled(changed && !status.busy).show(ui).clicked() {
                let name = typed.trim().to_string();
                cx.ctl.patch_settings(serde_json::json!({ "devices": { "name": name } }));
                cx.ctl.devices(Command::Rename(name));
            }
            ui.add_space(8.0);
            widgets::text_field(ui, "devices-name", typed, &saved, 200.0, false);
        });
        // Waiting to be added: the comparison of codes with the device that adds this one.
        if status.state == State::Pending {
            widgets::separator(ui);
            let any_approved = status.devices.iter().any(|d| !d.pending);
            let mut lines: Vec<String> = status.comparing_with.iter().map(|name| fill(&tr("Comparing with {device}…"), &[("device", name)])).collect();
            lines.extend(status.broken_with.iter().map(|name| fill(&tr("The comparison with {device} failed: don't let it add this device."), &[("device", name)])));
            let desc = if !lines.is_empty() {
                lines.join(" ")
            } else if !status.codes.is_empty() {
                tr("Compare the code below with the one the other device shows.").to_string()
            } else if any_approved {
                tr("On one of your other devices, open Settings, My devices, and press Compare codes beside this one.").to_string()
            } else {
                tr("None of your devices can add this one: none is approved. Start over below to make this one the first.").to_string()
            };
            widgets::field(ui, tr("Waiting to be added"), Some(&desc), 0.0, |_| {});
            // Each finished comparison: the code, and Same code, pressed here too (a key is taken only from a device confirmed here).
            for compared in &status.codes {
                widgets::separator(ui);
                let label = fill(&tr("{device} must show {code}"), &[("device", &compared.name), ("code", &spaced(&compared.code))]);
                let desc = if compared.confirmed {
                    fill(&tr("Same code confirmed: {device} can add this device now."), &[("device", &compared.name)])
                } else {
                    fill(&tr("Press Same code only if {device} shows exactly this code, then add this device there."), &[("device", &compared.name)])
                };
                widgets::field(ui, &label, Some(&desc), 130.0, |ui| {
                    if !compared.confirmed && Button::new(tr("Same code")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-same", &compared.id)).enabled(!status.busy).confirm(ui) {
                        cx.ctl.devices(Command::Confirm(compared.id.clone()));
                    }
                });
            }
        }
        // The other devices.
        for device in &status.devices {
            widgets::separator(ui);
            device_row(ui, cx, status, device, ui_state);
        }
        // Start over.
        widgets::separator(ui);
        widgets::field(ui, tr("Start over"), Some(tr(NO_RECOVERY)), 260.0, |ui| {
            if ui_state.confirm_start_over {
                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                    ui_state.confirm_start_over = false;
                }
                ui.add_space(8.0);
                if Button::new(tr("Start over here")).variant(Variant::Danger).size(Size::Sm).enabled(!status.busy).confirm(ui) {
                    ui_state.confirm_start_over = false;
                    cx.ctl.devices(Command::StartOver);
                }
            } else if Button::new(tr("Start over")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).enabled(!status.busy).confirm(ui) {
                ui_state.confirm_start_over = true;
            }
        });
        ui.add_space(4.0);
        note(ui, tr("Removing a device makes a new key for the others: the removed one cannot read what they send next."), theme::fg_3());
        ui.add_space(8.0);
    });
}

fn device_row(ui: &mut Ui, cx: &Cx, status: &Status, device: &Shown, ui_state: &mut DevicesUi) {
    let ready = status.state == State::Ready;
    let label = format!("{}  {}", glyph(&device.platform), device.name);
    let desc = if device.pending {
        match (&device.code, device.comparing) {
            (Some(code), _) => fill(&tr("{platform} · asks to join · code {code}: add it only if {device} shows the same"), &[("platform", &platform_name(&device.platform)), ("code", &spaced(code)), ("device", &device.name)]),
            (None, true) => fill(&tr("{platform} · asks to join · waiting for it to answer the comparison…"), &[("platform", &platform_name(&device.platform))]),
            (None, false) => fill(&tr("{platform} · asks to join: compare codes first"), &[("platform", &platform_name(&device.platform))]),
        }
    } else {
        format!("{} · {}", platform_name(&device.platform), seen(device.last_seen.as_deref()))
    };
    let why_not = tr("Only an approved device can add or remove others.");
    widgets::field(ui, &label, Some(&desc), 250.0, |ui| {
        let confirming = ui_state.confirm_remove.as_deref() == Some(device.id.as_str());
        if confirming {
            if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt(("devices-cancel", &device.id)).show(ui).clicked() {
                ui_state.confirm_remove = None;
            }
            ui.add_space(8.0);
            if Button::new(tr("Remove it")).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).id_salt(("devices-remove-it", &device.id)).enabled(!status.busy).confirm(ui) {
                ui_state.confirm_remove = None;
                cx.ctl.devices(Command::Remove(device.id.clone()));
            }
            return;
        }
        if device.pending {
            // (From the right: Add — or Compare codes first — then Refuse before it.)
            if device.code.is_some() {
                let add = Button::new(tr("Add")).icon(icons::CHECK).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-add", &device.id)).enabled(ready && !status.busy);
                if (if ready { add } else { add.hint(&why_not) }).confirm(ui) {
                    cx.ctl.devices(Command::Approve(device.id.clone()));
                }
            } else {
                let can = ready && !status.busy && !device.comparing;
                let compare = Button::new(tr("Compare codes")).variant(Variant::Primary).size(Size::Sm).id_salt(("devices-compare", &device.id)).enabled(can);
                let compare = if !ready { compare.hint(&why_not) } else if device.comparing { compare.hint(tr("Waiting for the new device to answer: keep it open on My devices.")) } else { compare };
                if compare.confirm(ui) {
                    cx.ctl.devices(Command::Compare(device.id.clone()));
                }
            }
            ui.add_space(8.0);
            let refuse = Button::new(tr("Refuse")).variant(Variant::Ghost).size(Size::Sm).id_salt(("devices-refuse", &device.id)).enabled(ready && !status.busy);
            if (if ready { refuse } else { refuse.hint(&why_not) }).confirm(ui) {
                cx.ctl.devices(Command::Remove(device.id.clone()));
            }
        } else {
            let remove = Button::new(tr("Remove")).variant(Variant::Secondary).size(Size::Sm).id_salt(("devices-remove", &device.id)).enabled(ready && !status.busy);
            if (if ready { remove } else { remove.hint(&why_not) }).confirm(ui) {
                ui_state.confirm_remove = Some(device.id.clone());
            }
        }
    });
}
