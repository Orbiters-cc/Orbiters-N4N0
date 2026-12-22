//! Settings, Start: a program that starts with VRChat uninstalled (batch 1233). Its row's bin opens a dialog that says who
//! removes it, what goes and what stays, before anything happens; what comes back is what is on the disk then. Whose a
//! program is: [`orbiters_core::tool_origin`]; the work: [`crate::vr_tool_uninstall`].

use super::vr_start::{Read, Tool};
use crate::pages::auto_accept::para;
use crate::pages::{Cx, Job};
use crate::vr_tool_uninstall::{self as work, Failure};
use egui::{Id, Rect, Ui};
use orbiters_core::locks::*;
use orbiters_core::tool_origin::Origin;
use orbiters_core::vr_start as core;
use orbiters_i18n::tr;
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme;
use orbiters_ui::widgets::{self, Button, Variant};
use std::path::PathBuf;
use std::sync::Mutex;

/// Steam's number of VRCVideoCacher.
pub const CACHER: u32 = 4_296_960;

enum Step {
    Ask,
    Working(Job<Result<(), Failure>>),
    /// A picture's.
    Shown,
    Done(Result<(), Failure>),
}

struct Asked {
    tool: Tool,
    origin: Origin,
    libraries: Vec<PathBuf>,
    from: Rect,
    serial: u64,
    /// The dialog is on screen (it can be closed while Steam or an uninstaller works).
    open: bool,
    step: Step,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

pub fn ask(tool: &Tool, read: &Read, from: Rect) {
    let mut asked = ASKED.locked();
    if asked.as_ref().is_some_and(|a| matches!(a.step, Step::Working(_))) {
        // One at a time: the one under way shows again.
        if let Some(a) = asked.as_mut() {
            (a.open, a.serial) = (true, a.serial + 1);
        }
        return;
    }
    let serial = asked.as_ref().map_or(1, |a| a.serial + 1);
    *asked = Some(Asked { tool: tool.clone(), origin: read.origin(&tool.key), libraries: read.libraries.clone(), from, serial, open: true, step: Step::Ask });
}

/// A picture's dialog: `step` 0 asks, 1 waits, 2 failed.
pub fn stage(name: &str, program: &std::path::Path, origin: Origin, step: u8) {
    let tool = Tool { key: name.into(), name: name.into(), icon: None, on: true, steamvr: false, binary: true, vr: true, desktop: true, close: false, own: false, missing: false, restored: false, program: Some(program.to_path_buf()) };
    let step = match step {
        0 => Step::Ask,
        1 => Step::Shown,
        _ => Step::Done(Err(Failure::StillThere)),
    };
    *ASKED.locked() = Some(Asked { tool, origin, libraries: vec![], from: Rect::from_min_size(egui::pos2(900.0, 500.0), egui::vec2(30.0, 30.0)), serial: 1, open: true, step });
}

pub fn unstage() {
    *ASKED.locked() = None;
}

/// Whether `key` is being uninstalled now.
pub fn under_way(key: &str) -> bool {
    ASKED.locked().as_ref().is_some_and(|a| a.tool.key == key && matches!(a.step, Step::Working(_) | Step::Shown))
}

/// Where a program came from, for its row.
pub fn from_words(origin: &Origin) -> Option<String> {
    match origin {
        Origin::Ours => Some(tr("Installed by Orbiters - N4N0 from its publisher's GitHub.").to_string()),
        Origin::Steam(_) => Some(tr("Installed by Steam.").to_string()),
        _ => None,
    }
}

/// What happens and what goes, then what stays; before anything is done.
fn words(a: &Asked) -> (String, Option<String>) {
    let name = &a.tool.name;
    let steams_too = orbiters_core::tool_origin::steam_has(&a.libraries, CACHER);
    match &a.origin {
        Origin::Ours if steams_too => (
            tr("Orbiters - N4N0 installed this copy and deletes it: its program, and its start with VRChat. It is closed first.").to_string(),
            Some(tr("The copy from Steam stays, with its settings and its videos.").to_string()),
        ),
        Origin::Ours => (
            tr("Orbiters - N4N0 installed it and deletes it: its program, the videos it kept, and its start with VRChat and SteamVR. It is closed first.").to_string(),
            Some(tr("Its own settings stay on this computer.").to_string()),
        ),
        Origin::Steam(_) => (
            tr("Steam installed it, so Steam removes it: confirm in the window Steam opens. It then leaves this list.").to_string(),
            Some(orbiters_i18n::tr!("Orbiters - N4N0 deletes no file of {name}: its own settings stay unless Steam removes them.", name = name)),
        ),
        Origin::Uninstaller(l) => (
            orbiters_i18n::tr!("Its own uninstaller opens ({listed}): follow it. It then leaves this list.", listed = l.name),
            Some(orbiters_i18n::tr!("Orbiters - N4N0 deletes no file of {name}: its own settings stay unless its uninstaller removes them.", name = name)),
        ),
        Origin::Unknown => (tr("Orbiters - N4N0 did not install it and found no uninstaller for it, so it cannot remove it. To remove it yourself, close it and delete its folder.").to_string(), None),
    }
}

fn waiting(origin: &Origin) -> &'static str {
    match origin {
        Origin::Steam(_) => tr("Waiting for Steam: confirm in its window."),
        Origin::Uninstaller(_) => tr("Waiting for its uninstaller."),
        _ => tr("Uninstalling…"),
    }
}

fn failed(name: &str, why: Failure) -> String {
    use orbiters_i18n::tr;
    match why {
        Failure::Running => tr!("{name} is running and could not be closed, so nothing was removed. Close it and try again.", name = name),
        Failure::Locked => tr!("Windows did not let the program of {name} be deleted, so it is still there. Restart the computer and try again.", name = name),
        Failure::NotOpened => tr!("Its uninstaller did not open. {name} is still there.", name = name),
        Failure::StillThere => tr!("{name} is still on this computer: its removal was cancelled or did not finish. It stays in this list.", name = name),
    }
}

/// The program's traces taken out of the choices.
pub fn forget(cx: &Cx, read: &Read, tool: &Tool) {
    let next = core::forget(&cx.snap.settings.vr_start, &read.apps, &tool.key, tool.program.as_deref());
    cx.ctl.patch_settings(serde_json::json!({ "vr_start": { "tools": next.tools, "chosen": next.chosen, "steamvr_pending": next.steamvr_pending, "desktop_too": next.desktop_too, "restored": next.restored } }));
}

/// The dialog, and the end of a removal taken in: called once a frame by the page.
pub fn show(ui: &mut Ui, cx: &Cx, read: &Read) {
    let ctx = ui.ctx().clone();
    let mut guard = ASKED.locked();
    let Some(a) = guard.as_mut() else { return };
    if let Step::Working(job) = &mut a.step {
        let ended = job.poll().map(|r| *r).or_else(|| job.died().then_some(Err(Failure::StillThere)));
        if let Some(result) = ended {
            if result.is_ok() {
                forget(cx, read, &a.tool);
                super::vr_start::read_again();
            }
            // Closed meanwhile: it comes back to say how it ended.
            if !a.open {
                (a.open, a.serial) = (true, a.serial + 1);
            }
            a.step = Step::Done(result);
        }
    }
    if !a.open {
        return;
    }
    let id = Id::unique(("vr-tool-uninstall", a.serial));
    let title = match a.step {
        Step::Done(Ok(())) => orbiters_i18n::tr!("{name} is uninstalled", name = a.tool.name),
        _ => orbiters_i18n::tr!("Uninstall {name}?", name = a.tool.name),
    };
    let (mut start, mut close, mut drop_it, mut folder) = (false, false, false, false);
    let working = matches!(a.step, Step::Working(_) | Step::Shown);
    let known = a.origin != Origin::Unknown;
    let response = Dialog::new(id, a.from, &title).glyph(icons::TRASH).width(480.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            match &a.step {
                Step::Ask => {
                    let (does, stays) = words(a);
                    para(ui, &does, 13.0, theme::fg_2());
                    if let Some(stays) = stays {
                        ui.add_space(8.0);
                        para(ui, &stays, 13.0, theme::fg_2());
                    }
                }
                Step::Working(_) | Step::Shown => para(ui, waiting(&a.origin), 13.0, theme::fg_2()),
                Step::Done(Ok(())) => para(ui, tr("It does not start with VRChat any more."), 13.0, theme::fg_2()),
                Step::Done(Err(why)) => para(ui, &failed(&a.tool.name, *why), 13.0, theme::WARN),
            }
            ui.add_space(6.0);
        }
        Part::Footer => {
            let again = matches!(a.step, Step::Done(Err(_)));
            if known && (matches!(a.step, Step::Ask) || again) {
                let label = if again { tr("Try again") } else { tr("Uninstall") };
                if widgets::activated_fresh(&Button::new(label).icon(icons::TRASH).variant(Variant::Danger).id_salt("vr-tool-uninstall-go").show(ui)) {
                    start = true;
                }
                ui.add_space(8.0);
            }
            if !known && a.tool.own {
                if widgets::activated_fresh(&Button::new(tr("Remove from the list")).id_salt("vr-tool-uninstall-drop").show(ui)) {
                    drop_it = true;
                }
                ui.add_space(8.0);
            }
            if !known && a.tool.program.is_some() {
                if Button::new(tr("Show in folder")).id_salt("vr-tool-uninstall-folder").show(ui).clicked() {
                    folder = true;
                }
                ui.add_space(8.0);
            }
            let label = if matches!(a.step, Step::Ask) && known { tr("Cancel") } else { tr("Close") };
            if Button::new(label).variant(Variant::Ghost).id_salt("vr-tool-uninstall-close").show(ui).clicked() {
                close = true;
            }
        }
    });
    if start && !working {
        let (origin, program, libraries) = (a.origin.clone(), a.tool.program.clone(), a.libraries.clone());
        a.step = Step::Working(Job::spawn(&ctx, move || match (origin, program) {
            (Origin::Ours, Some(exe)) => work::ours(&exe, orbiters_core::tool_origin::steam_has(&libraries, CACHER)),
            (Origin::Steam(app), _) => work::steam(app, &libraries),
            (Origin::Uninstaller(l), Some(program)) => work::uninstaller(&l, &program),
            _ => Err(Failure::NotOpened),
        }));
    }
    if folder {
        if let Some(program) = &a.tool.program {
            let _ = crate::pages::editor::files::reveal(program);
        }
    }
    if drop_it {
        forget(cx, read, &a.tool);
    }
    if close || drop_it {
        dialog::close(&ctx, id);
    }
    if response.closed {
        a.open = false;
        if !working {
            *guard = None;
        }
    }
}
