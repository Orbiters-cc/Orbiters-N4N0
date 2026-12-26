//! Settings, About: "Uninstall Orbiters - N4N0…" (batch 1203 A).
//!
//! On Windows it opens a dialog that offers, never requires, what only the running app can do before it goes: sign out of
//! VRChat on Orbiters' side (VRChat ends this computer's session; a sign-in shared with the member's other devices is only
//! forgotten here, as Settings' "Sign out here only") and leave My devices through its normal route. Then it starts the
//! uninstaller kept in the install folder (`orbiters-setup.exe --uninstall --from-app`), whose window asks what to remove and
//! closes the app when the person confirms there: the app runs on until then, and a Cancel there changes nothing.
//!
//! On a Mac there is no uninstaller: the app is dragged from Applications to the Trash. The dialog says so, and its "Remove
//! Orbiters' data and quit" quits the app and has `--remove-data-after` (`crate::remove_data`) take away the login item, the
//! VRChat bridge's entries in other tools and the app's own folders once it has quit. The person's captures in their own
//! folders stay, as does a Unity cache a project's Library may lead to.
//!
//! Linux has neither yet: the row draws nothing there.
#![cfg_attr(not(any(windows, target_os = "macos")), allow(unused))]

use crate::backend::Ctl;
use crate::state::Snapshot;
use egui::{pos2, vec2, Id, Rect, Sense, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The row in Settings, About, as the settings' registry names it (`app.uninstall`): Windows' uninstaller, a Mac's data.
pub const TITLE: &str = if cfg!(target_os = "macos") { mark("Remove Orbiters - N4N0") } else { mark("Uninstall Orbiters - N4N0") };
pub const ABOUT: &str = if cfg!(target_os = "macos") {
    mark("Drag Orbiters - N4N0 from Applications to the Trash. This removes what it keeps elsewhere: its login item, settings, caches and downloads.")
} else {
    mark("Removes the program, its shortcuts and its starts with Windows and SteamVR. You choose what else goes: settings, caches, speech models, your captures.")
};
/// Its button (a control of Settings is known by its label).
pub const BUTTON: &str = if cfg!(target_os = "macos") { mark("Remove its data…") } else { mark("Uninstall…") };

/// How long the sign-outs get before the uninstaller starts anyway (they are an offer, never a condition).
const SIGN_OUT_PATIENCE: Duration = Duration::from_secs(20);

static OPENED: AtomicU64 = AtomicU64::new(0);

/// Where the uninstall stands in the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Ask,
    /// Signing out first, since then.
    SigningOut,
    /// The uninstaller was started: its window takes it from here.
    Started,
    Failed(String),
}

/// The open dialog.
pub struct Offer {
    id: Id,
    origin: Rect,
    /// Sign out of VRChat first (offered when signed in).
    vrchat: bool,
    /// Leave My devices first (offered when this computer is one of them).
    devices: bool,
    step: Step,
    since: Option<Instant>,
    /// The VRChat session and the devices' generation the sign-outs were asked for.
    asked: Option<(bool, bool)>,
}

/// What the app may offer to do before it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offers {
    pub vrchat: bool,
    pub devices: bool,
}

/// What can be signed out of now: VRChat when signed in, My devices when this computer is one of them.
pub fn offers(snap: &Snapshot) -> Offers {
    Offers { vrchat: snap.vrchat_login.own_user().is_some(), devices: snap.devices.state == crate::devices::State::Member }
}

/// Whether what was asked is done: VRChat signed out, this computer out of My devices.
pub fn signed_out(snap: &Snapshot, vrchat: bool, devices: bool) -> bool {
    let now = offers(snap);
    (!vrchat || (!now.vrchat && !snap.vrchat_login.busy)) && (!devices || (!now.devices && !snap.devices.busy))
}

/// Whether the uninstaller starts now: the sign-outs are done, or had their time.
pub fn may_start(done: bool, waited: Duration) -> bool {
    done || waited >= SIGN_OUT_PATIENCE
}

impl Offer {
    pub fn new(origin: Rect, snap: &Snapshot) -> Self {
        let offers = offers(snap);
        Self {
            id: Id::unique(("uninstall-offer", OPENED.fetch_add(1, Ordering::Relaxed))),
            origin,
            vrchat: offers.vrchat,
            devices: offers.devices,
            step: Step::Ask,
            since: None,
            asked: None,
        }
    }
}

/// This install's folder and uninstaller, when the setup installed this very program.
#[cfg(windows)]
fn uninstaller() -> Option<std::path::PathBuf> {
    let (dir, _) = orbiters_update::InstallRecord::of_this_program()?;
    Some(dir.join(orbiters_update::SETUP_EXE)).filter(|p| p.is_file())
}

/// The row in About: what it does, and its button.
pub fn row(ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, offer: &mut Option<Offer>) {
    let _ = ctl;
    #[cfg(windows)]
    {
        // Tests and the screenshots show the row of an installed app.
        let installed = cfg!(test) || crate::developer_run::screenshot_library().is_some() || uninstaller().is_some();
        let note = if installed {
            tr(ABOUT)
        } else {
            tr("This copy was not installed by Orbiters - N4N0's setup: there is nothing to uninstall.")
        };
        widgets::field(ui, tr(TITLE), Some(note), 160.0, |ui| {
            let b = Button::new(tr(BUTTON)).icon(icons::TRASH).variant(Variant::Secondary).size(Size::Sm).id_salt("uninstall-offer").enabled(installed);
            let resp = b.show(ui);
            if resp.clicked() {
                *offer = Some(Offer::new(resp.rect, snap));
            }
        });
    }
    #[cfg(target_os = "macos")]
    {
        widgets::field(ui, tr(TITLE), Some(tr(ABOUT)), 180.0, |ui| {
            let resp = Button::new(tr(BUTTON)).icon(icons::TRASH).variant(Variant::Secondary).size(Size::Sm).id_salt("uninstall-offer").show(ui);
            if resp.clicked() {
                *offer = Some(Offer::new(resp.rect, snap));
            }
        });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (snap, offer);
    }
}

/// The dialog, over the page while it is open.
pub fn show(ctx: &egui::Context, ctl: &Ctl, snap: &Snapshot, slot: &mut Option<Offer>) {
    let Some(offer) = slot.as_mut() else { return };
    // Waiting for the sign-outs: the uninstaller starts once they are done, or had their time.
    if offer.step == Step::SigningOut {
        let (vrchat, devices) = offer.asked.unwrap_or((false, false));
        let waited = offer.since.map_or(Duration::ZERO, |t| t.elapsed());
        if may_start(signed_out(snap, vrchat, devices), waited) {
            offer.step = start(ctl);
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
    let mac = cfg!(target_os = "macos");
    let title = if mac { tr("Remove Orbiters - N4N0's data?") } else { tr("Uninstall Orbiters - N4N0?") };
    let subtitle = if mac { tr("Then drag the app from Applications to the Trash") } else { tr("The uninstaller asks what to remove") };
    let mut go = false;
    let id = offer.id;
    let step = offer.step.clone();
    let (vrchat_offered, devices_offered) = { let o = offers(snap); (o.vrchat, o.devices) };
    let (mut vrchat, mut devices) = (offer.vrchat, offer.devices);
    let response = Dialog::new(id, offer.origin, title)
        .glyph(icons::TRASH)
        .subtitle(subtitle)
        .width(520.0)
        .footer(true)
        .busy(step == Step::SigningOut)
        .show(ctx, |ui, part| match part {
            Part::Body => body(ui, &step, mac, vrchat_offered, devices_offered, &mut vrchat, &mut devices),
            Part::Footer => go |= footer(ui, ctx, id, &step, mac, (vrchat && vrchat_offered) || (devices && devices_offered)),
        });
    offer.vrchat = vrchat && vrchat_offered;
    offer.devices = devices && devices_offered;
    if go && offer.step == Step::Ask {
        if mac {
            offer.step = start(ctl);
        } else {
            // What only the app can do, offered first; the uninstaller starts once it is done (or had its time).
            let snap_login = &snap.vrchat_login;
            if offer.vrchat {
                use crate::controller::vrchat_login::Command;
                // A sign-in shared with the member's other devices is forgotten here only: VRChat would end it on all of them.
                ctl.vrchat_login(if snap_login.shared { Command::SignOutHere { version: snap_login.session } } else { Command::SignOut });
            }
            if offer.devices {
                ctl.devices(crate::devices::Command { generation: snap.devices.generation, action: crate::devices::Action::Leave });
            }
            offer.asked = Some((offer.vrchat, offer.devices));
            offer.since = Some(Instant::now());
            offer.step = if offer.vrchat || offer.devices { Step::SigningOut } else { start(ctl) };
        }
    }
    if offer.step == Step::Started {
        dialog::close(ctx, id);
    }
    if response.closed {
        *slot = None;
    }
}

/// Starts the uninstaller (Windows), or the removal of the data after the app has quit (a Mac), and the app quits for the
/// latter. What failed, said in the dialog.
fn start(ctl: &Ctl) -> Step {
    #[cfg(windows)]
    {
        let _ = ctl;
        let Some(setup) = uninstaller() else { return Step::Failed(tr("The uninstaller is not in the install folder any more.").into()) };
        let started = crate::relaunch::start_detached(&setup, &["--uninstall".to_string(), "--from-app".to_string()]);
        match started {
            Ok(()) => Step::Started,
            Err(e) => Step::Failed(orbiters_i18n::tr!("The uninstaller could not start: {error}", error = e)),
        }
    }
    #[cfg(not(windows))]
    {
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(e) => return Step::Failed(e.to_string()),
        };
        match crate::relaunch::start_detached(&exe, &[crate::remove_data::ARGUMENT.to_string()]) {
            Ok(()) => {
                ctl.quit();
                Step::Started
            }
            Err(e) => Step::Failed(orbiters_i18n::tr!("The removal could not start: {error}", error = e)),
        }
    }
}

fn body(ui: &mut Ui, step: &Step, mac: bool, vrchat_offered: bool, devices_offered: bool, vrchat: &mut bool, devices: &mut bool) {
    let w = ui.available_width();
    let text = |ui: &mut Ui, s: &str, color| {
        let g = ui.painter().layout_job(Txt::new(s, 13.0).color(color).line_height(19.0).job(w));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 8.0), Sense::hover());
        ui.painter().galley(r.min, g, color);
    };
    if mac {
        text(ui, tr("Orbiters - N4N0 quits, then its login item, its settings and sign-ins, caches, speech models and logs are removed, with the VRChat bridge's entry in Claude Code and Codex."), theme::fg());
        text(ui, tr("Your captures and pictures in your own folders stay. A Unity cache that one of your projects' Library leads to stays too."), theme::fg_3());
    } else {
        text(ui, tr("The uninstaller opens and asks what to remove besides the program: settings and sign-ins, caches, speech models, and only if you say so twice, your captures. Orbiters - N4N0 closes when you confirm there."), theme::fg());
        if vrchat_offered || devices_offered {
            ui.add_space(6.0);
            text(ui, tr("Before it starts, this computer can also sign out on Orbiters' and VRChat's side. This is up to you: the sign-ins kept on this computer go with its settings either way."), theme::fg_3());
            let enabled = *step == Step::Ask;
            if vrchat_offered {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::field(ui, tr("Sign out of VRChat"), Some(tr("VRChat ends this computer's session. A sign-in shared with your other devices is only forgotten here.")), 48.0, |ui| {
                        widgets::toggle(ui, "uninstall-sign-out-vrchat", vrchat);
                    });
                });
            }
            if devices_offered {
                ui.add_enabled_ui(enabled, |ui| {
                    widgets::field(ui, tr("Leave My devices"), Some(tr("Your other devices stop sending this computer anything new.")), 48.0, |ui| {
                        widgets::toggle(ui, "uninstall-leave-devices", devices);
                    });
                });
            }
        }
    }
    match step {
        Step::SigningOut => {
            ui.add_space(6.0);
            text(ui, tr("Signing out…"), theme::fg_2());
        }
        Step::Failed(why) => {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.center().y), icons::WARNING, 15.0, theme::DANGER);
            let g = ui.painter().layout_job(Txt::new(why, 12.5).color(theme::DANGER).job(w - 28.0));
            ui.painter().galley(pos2(r.left() + 26.0, r.top() + 2.0), g, theme::DANGER);
        }
        _ => {}
    }
}

/// Right to left: true when the main button was pressed (always a press of its own). Red only when it removes or sends
/// something itself: a Mac's data, or a sign-out on VRChat's or Orbiters' side (`signs_out`). Only opening the uninstaller,
/// which asks again what to remove, is not.
fn footer(ui: &mut Ui, ctx: &egui::Context, id: Id, step: &Step, mac: bool, signs_out: bool) -> bool {
    let label = if mac { tr("Remove its data and quit") } else { tr("Open the uninstaller") };
    let (icon, variant) = match (mac, signs_out) {
        (true, _) => (icons::TRASH, Variant::Danger),
        (false, true) => (icons::SIGN_OUT, Variant::Danger),
        (false, false) => (icons::ARROW_SQUARE_OUT, Variant::Primary),
    };
    let go = widgets::activated_fresh(&Button::new(label).icon(icon).variant(variant).enabled(*step == Step::Ask).id_salt("uninstall-go").show(ui));
    if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("uninstall-cancel").show(ui)) {
        dialog::close(ctx, id);
    }
    go
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what can be signed out of is offered, and the uninstaller waits for it, never longer than its patience.
    #[test]
    fn sign_outs_are_offered_and_never_required() {
        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(offers(&snap), Offers { vrchat: false, devices: false });
        assert!(signed_out(&snap, false, false), "nothing asked: nothing to wait for");
        snap.devices.state = crate::devices::State::Member;
        assert_eq!(offers(&snap), Offers { vrchat: false, devices: true });
        assert!(!signed_out(&snap, false, true), "still a member");
        assert!(signed_out(&snap, false, false), "not asked: not waited for");
        snap.devices.state = crate::devices::State::Removed;
        assert!(signed_out(&snap, false, true), "left");
        assert!(!may_start(false, Duration::from_secs(1)));
        assert!(may_start(false, SIGN_OUT_PATIENCE), "never required: it starts after its time");
        assert!(may_start(true, Duration::ZERO));
    }
}
