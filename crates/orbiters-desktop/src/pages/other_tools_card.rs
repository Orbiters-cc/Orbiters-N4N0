//! Settings' "Other VRChat tools" card (batch 1235): one switch for each of VRCX, VRCX-0 and VRCNext found on this computer, off until
//! turned on, that lets N4N0 write what the tool missed while it was closed into its database, with where it stands and the way back to the
//! copy made before. The work is the service's (`controller/other_tools.rs`); nothing here opens a database.

use super::db_backup_card::when;
use super::{section, Cx};
use crate::parts::other_tools::{Ask, Restored, Row, Standing, Tool, Why};
use egui::Ui;
use orbiters_core::settings::Settings;
use orbiters_i18n::{mark, tr, tr_n};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{format, icons};

pub const CARD: &str = mark("Other VRChat tools");
/// The tools' names, as Settings' search lists them.
pub const NAMES: [&str; 3] = [mark("VRCX"), mark("VRCX-0"), mark("VRCNext")];
pub const RESTORE: &str = mark("Restore the backup");

#[derive(Default)]
pub struct State {
    /// The visit the tools were last looked for.
    looked: Option<u64>,
    /// The tool whose "Restore" waits for its second press.
    pub(super) confirm: Option<Tool>,
}

fn name(tool: Tool) -> &'static str {
    match tool {
        Tool::Vrcx => NAMES[0],
        Tool::Vrcx0 => NAMES[1],
        _ => NAMES[2],
    }
}

/// Why nothing is written.
fn reason(app: &str, why: Why) -> String {
    match why {
        Why::CannotTell => tr!("Not written: this computer does not say whether {app} is running", app = app),
        Why::Network => tr("Not written: its database is on a network drive").into(),
        Why::Synced => tr("Not written: its database is in a folder that a cloud app syncs").into(),
        Why::Layout => tr!("Not written: N4N0 does not know this version of {app} yet", app = app),
        Why::Damaged => tr("Not written: its database is damaged").into(),
        Why::NoAccount => tr!("Not written: {app} was never signed in to this VRChat account", app = app),
        Why::Locked => tr("Not written yet: another program is using its database").into(),
        Why::Space { need, free } => tr!("Not written: its backup needs {need} free, the drive has {free}", need = format::bytes(need as f64), free = format::bytes(free as f64)),
        Why::NoBackup => tr("Not written: its backup could not be made").into(),
        Why::Failed => tr("Not written: its database could not be opened or changed").into(),
        Why::Started => tr!("Waits until {app} is closed", app = app),
    }
}

/// What a tool's row says under its name.
fn line(app: &str, on: bool, r: &Row) -> String {
    if !on {
        return tr!("Adds the friends' activity, visits, people met, videos and invites {app} missed to its database. A backup is made first.", app = app);
    }
    match (&r.standing, r.last) {
        (Standing::Off, _) => tr("Checking its database…").into(),
        (Standing::Open, _) => tr!("Waits until {app} is closed", app = app),
        (Standing::Cannot(why), _) => reason(app, *why),
        (Standing::UpToDate, None) => tr("Up to date: it has missed nothing so far").into(),
        (Standing::UpToDate, Some((at, n))) => tr_n("Up to date. Last written {when}: {count} entry", "Up to date. Last written {when}: {count} entries", n).replace("{when}", &when(at)),
    }
}

/// What the backup's row says.
fn backup_line(app: &str, r: &Row, asks: bool) -> String {
    let Some((at, bytes)) = r.backup else { return String::new() };
    match r.restored {
        Some(Restored::Running) => tr("Restoring…").into(),
        _ if asks => tr!("{app}'s database goes back to {when}: what was added since is taken out, and this switch turns off. A copy of it as it is now is kept.", app = app, when = when(at)),
        Some(Restored::Done) => tr!("Restored. {app} is not kept up to date until you turn it on again.", app = app),
        Some(Restored::Failed(Why::Started)) => tr!("Not restored: close {app} first", app = app),
        Some(Restored::Failed(Why::Space { need, free })) => tr!("Not restored: it needs {need} free, the drive has {free}", need = format::bytes(need as f64), free = format::bytes(free as f64)),
        Some(Restored::Failed(Why::NoBackup)) => tr("Not restored: the backup could not be read").into(),
        Some(Restored::Failed(_)) => tr("Not restored: its database could not be changed").into(),
        None if r.standing == Standing::Open => tr!("From {when}. Close {app} to restore it.", when = when(at), app = app),
        None => tr!("From {when}, before N4N0 wrote to it. The backups take {size}.", when = when(at), size = format::bytes(bytes as f64)),
    }
}

/// Asks once a visit which tools are here: the card shows when there is one.
pub fn look(cx: &Cx, state: &mut State) {
    if state.looked != Some(cx.visit) {
        // Another visit: what was asked on the last one is not waiting any more.
        if state.looked.replace(cx.visit).is_some() {
            state.confirm = None;
        }
        cx.ctl.other_tools(Ask::Look);
    }
}

/// The card; whether `draft` changed.
pub fn card(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State, draft: &mut Settings) -> bool {
    let mut apply = false;
    let about = tr("Kept up to date while they are closed, as long as N4N0 is open");
    section(ui, cx, index, icons::ARROW_CLOCKWISE, tr(CARD), Some(about), |ui| {
        for (i, r) in cx.snap.other_tools.rows.iter().enumerate() {
            if i > 0 {
                widgets::separator(ui);
            }
            let app = name(r.tool);
            let mut on = draft.other_tools.of(r.tool);
            widgets::field(ui, tr(app), Some(&line(app, on, r)), 60.0, |ui| {
                let salt = match r.tool {
                    Tool::Vrcx => "other-tools-vrcx",
                    Tool::Vrcx0 => "other-tools-vrcx0",
                    _ => "other-tools-vrcnext",
                };
                if widgets::toggle(ui, salt, &mut on) {
                    draft.other_tools.set(r.tool, on);
                    apply = true;
                }
            });
            if r.backup.is_none() {
                continue;
            }
            let asks = state.confirm == Some(r.tool);
            let can = r.standing != Standing::Open && r.restored != Some(Restored::Running);
            widgets::field(ui, tr(RESTORE), Some(&backup_line(app, r, asks && can)), if asks { 210.0 } else { 120.0 }, |ui| {
                let restore = Button::new(tr("Restore")).icon(icons::CLOCK_COUNTER_CLOCKWISE).size(Size::Sm).enabled(can).id_salt(("other-tools-restore", r.tool.key()));
                if asks && can {
                    if restore.variant(Variant::Danger).confirm(ui) {
                        state.confirm = None;
                        // The page's own copy of the switch too, or its next change would turn it on again.
                        draft.other_tools.set(r.tool, false);
                        apply = true;
                        cx.ctl.other_tools(Ask::Restore(r.tool));
                    }
                    ui.add_space(8.0);
                    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt(("other-tools-keep", r.tool.key())).show(ui).clicked() {
                        state.confirm = None;
                    }
                } else if restore.variant(Variant::Secondary).confirm(ui) && can {
                    state.confirm = Some(r.tool);
                }
            });
        }
    });
    apply
}
