//! Settings' "Other VRChat tools" card (batch 1235): one switch for each of VRCX, VRCX-0 and VRCNext found on this computer, off until
//! turned on, that lets N4N0 write what the tool missed while it was closed into its database, with where it stands and the way back to the
//! copy made before. The work is the service's (`controller/other_tools.rs`); nothing here opens a database.

use super::db_backup_card::when;
use super::{section, Cx};
use crate::parts::other_tools::{Ask, Restored, Row, Standing, Tool, Wait, Which, Why};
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
        Why::Mode => tr!("Not written: its database is not kept the way {app} does by default", app = app),
        Why::Away => tr("Not available now: its database is on a drive or in a folder that is not there").into(),
        Why::Playing => tr("Waits until VRChat is closed to check its database, once").into(),
        Why::Damaged => tr("Not written: its database is damaged").into(),
        Why::Full => tr("Not written: the drive its database is on is full").into(),
        Why::NoAccount => tr!("Not written: {app} was never signed in to this VRChat account", app = app),
        Why::Locked => tr("Not written yet: another program is using its database").into(),
        Why::Space { need, free } => tr!("Not written: its backup needs {need} free, the drive has {free}", need = format::bytes(need as f64), free = format::bytes(free as f64)),
        Why::NoBackup => tr("Not written: its backup could not be made").into(),
        Why::Failed => tr("Not written: its database could not be opened or changed").into(),
        Why::Started => open(app),
    }
}

/// These tools can start with the computer and stay without a window.
fn open(app: &str) -> String {
    tr!("Waits until {app} is closed. It can run without a window: look in the tray.", app = app)
}

/// What is not in yet, though all that could be written was.
fn waits(app: &str, wait: Wait) -> String {
    match wait {
        Wait::GameLogOff => tr!("Visits are left out: {app}'s game log is turned off.", app = app),
        Wait::Soon => tr("New activity is added in a few minutes.").into(),
        Wait::Visit => tr("A visit is added once it is surely over.").into(),
        Wait::Reads => tr!("{app} adds the last visits itself when it opens.", app = app),
        Wait::Invites => tr("Recent invites are added after a day.").into(),
    }
}

fn last_written(at: i64, n: u64) -> String {
    tr_n("Last written {when}: {count} entry", "Last written {when}: {count} entries", n).replace("{when}", &when(at))
}

/// What a tool's row says under its name.
fn line(app: &str, on: bool, r: &Row) -> String {
    if !on {
        return tr!("From the moment you turn it on, adds what {app} misses while closed: friends' activity, visits, people met, videos and invites. A backup is made first.", app = app);
    }
    match (&r.standing, r.last) {
        (Standing::Off, _) => tr("Checking its database…").into(),
        (Standing::Open, _) => open(app),
        (Standing::Cannot(why), _) => reason(app, *why),
        (Standing::Waits(wait), None) => waits(app, *wait),
        (Standing::Waits(wait), Some((at, n))) => format!("{} {}", waits(app, *wait), last_written(at, n)),
        (Standing::UpToDate, None) => tr("Up to date: it has missed nothing so far").into(),
        (Standing::UpToDate, Some((at, n))) => format!("{} {}", tr("Up to date."), last_written(at, n)),
    }
}

/// What the backup's row says.
fn backup_line(app: &str, r: &Row, asks: bool) -> String {
    let Some(at) = r.first.or(r.newest) else { return String::new() };
    let both = r.first.zip(r.newest);
    let size = || format::bytes(r.copies as f64);
    match r.restored {
        Some(Restored::Running) => tr("Restoring…").into(),
        _ if asks && both.is_some() => tr!("{app}'s database goes back to {first}, before N4N0, or to {newest}, the newest: what was added since is taken out, and this switch turns off. A copy of it as it is now is kept.", app = app, first = when(at), newest = when(r.newest.unwrap_or(at))),
        _ if asks => tr!("{app}'s database goes back to {when}: what was added since is taken out, and this switch turns off. A copy of it as it is now is kept.", app = app, when = when(at)),
        Some(Restored::Done) => tr!("Restored. {app} is not kept up to date until you turn it on again.", app = app),
        Some(Restored::Failed(Why::Started)) => tr!("Not restored: close {app} first, also in the tray", app = app),
        Some(Restored::Failed(Why::Space { need, free })) => tr!("Not restored: it needs {need} free, the drive has {free}", need = format::bytes(need as f64), free = format::bytes(free as f64)),
        Some(Restored::Failed(Why::NoBackup)) => tr("Not restored: the backup could not be read").into(),
        Some(Restored::Failed(_)) => tr("Not restored: its database could not be changed").into(),
        None if r.standing == Standing::Open => tr!("Close {app} to restore it, also in the tray. The backups take {size}.", app = app, size = size()),
        None => match (r.first, r.newest) {
            (Some(first), Some(newest)) => tr!("From {first}, before N4N0 first wrote to it, and from {newest}. The backups take {size}.", first = when(first), newest = when(newest), size = size()),
            (Some(first), None) => tr!("From {when}, before N4N0 first wrote to it. The backups take {size}.", when = when(first), size = size()),
            _ => tr!("From {when}. The backups take {size}.", when = when(at), size = size()),
        },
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
                    draft.other_tools.set(r.tool, on, crate::controller::unix_ms() as i64);
                    apply = true;
                }
            });
            if !r.has_copy() {
                continue;
            }
            let asks = state.confirm == Some(r.tool);
            let can = r.standing != Standing::Open && r.restored != Some(Restored::Running);
            let both = r.first.is_some() && r.newest.is_some();
            let wide = if !asks { 120.0 } else if both { 360.0 } else { 210.0 };
            widgets::field(ui, tr(RESTORE), Some(&backup_line(app, r, asks && can)), wide, |ui| {
                let button = |label: &'static str, salt: &'static str| Button::new(tr(label)).icon(icons::CLOCK_COUNTER_CLOCKWISE).size(Size::Sm).enabled(can).id_salt((salt, r.tool.key()));
                if !(asks && can) {
                    if button(mark("Restore"), "other-tools-restore").variant(Variant::Secondary).confirm(ui) && can {
                        state.confirm = Some(r.tool);
                    }
                    return;
                }
                // Each copy with a button of its own when there are two, from the right: the older one, which takes out more, is not where "Restore" was.
                let choices: &[(&'static str, &'static str, Which)] = match (r.first, r.newest) {
                    (Some(_), Some(_)) => &[(mark("The newest one"), "other-tools-newest", Which::Newest), (mark("Before N4N0"), "other-tools-first", Which::First)],
                    (Some(_), None) => &[(mark("Restore"), "other-tools-restore", Which::First)],
                    _ => &[(mark("Restore"), "other-tools-restore", Which::Newest)],
                };
                for (label, salt, which) in choices {
                    if button(label, salt).variant(Variant::Danger).confirm(ui) {
                        state.confirm = None;
                        // The page's own copy of the switch too, or its next change would turn it on again.
                        draft.other_tools.set(r.tool, false, 0);
                        apply = true;
                        cx.ctl.other_tools(Ask::Restore(r.tool, *which));
                    }
                    ui.add_space(8.0);
                }
                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt(("other-tools-keep", r.tool.key())).show(ui).clicked() {
                    state.confirm = None;
                }
            });
        }
    });
    apply
}
