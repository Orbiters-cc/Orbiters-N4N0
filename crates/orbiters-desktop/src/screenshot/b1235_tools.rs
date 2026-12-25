//! Batch 1235, databases (appended to the scenario list): Settings › Capture and storage, the other VRChat tools kept up to date.
//! - `b1235-other-tools`: one up to date, one open, one off as it starts;
//! - `b1235-other-tools-cannot`: two that cannot be written to, with why, and a backup put back;
//! - `b1235-other-tools-restore`: "Restore" pressed once with two copies: what it does, and a button for each;
//! - `b1235-other-tools-waits`: all in but what waits for its time, a first check that waits for VRChat, a database that is away;
//! - `b1235-other-tools-held`: one another program has open, one on a full drive.

use super::{Page, Scenario};
use crate::app::App;
use crate::parts::other_tools::{Restored, Row, Standing, Status, Tool, Wait, Why};

/// 10 Dec 2026, noon UTC.
const AT: i64 = 1_796_904_000;

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

fn row(tool: Tool, standing: Standing, last: Option<(i64, u64)>, backup: bool) -> Row {
    Row { tool, standing, last, first: backup.then_some(AT - 7_200), newest: None, copies: if backup { 1_310_000_000 } else { 0 }, restored: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.settings.other_tools.vrcx = true;
    base.settings.other_tools.vrcx0 = true;
    let mut on = base.clone();
    on.other_tools = Status { rows: vec![row(Tool::Vrcx, Standing::UpToDate, Some((AT, 23)), true), row(Tool::Vrcx0, Standing::Open, Some((AT, 4)), true), row(Tool::Vrcnext, Standing::Off, None, false)], ..Status::default() };
    let mut cannot = base;
    cannot.settings.other_tools.vrcnext = false;
    cannot.other_tools = Status {
        rows: vec![
            row(Tool::Vrcx, Standing::Cannot(Why::Layout), None, false),
            row(Tool::Vrcx0, Standing::Cannot(Why::Space { need: 3_400_000_000, free: 1_200_000_000 }), None, false),
            Row { restored: Some(Restored::Done), ..row(Tool::Vrcnext, Standing::Off, Some((AT, 12)), true) },
        ],
        ..Status::default()
    };
    scenarios.push(scene("b1235-other-tools", on.clone()));
    scenarios.push(scene("b1235-other-tools-cannot", cannot));
    let mut restore = on.clone();
    restore.other_tools.rows[0].newest = Some(AT + 5 * 86_400);
    restore.other_tools.rows[0].copies = 2_620_000_000;
    scenarios.push(scene("b1235-other-tools-restore", restore));
    let mut waits = on;
    waits.settings.other_tools.vrcnext = true;
    waits.other_tools = Status {
        rows: vec![
            Row { newest: Some(AT + 5 * 86_400), ..row(Tool::Vrcx, Standing::Waits(Wait::Reads), Some((AT, 23)), true) },
            row(Tool::Vrcx0, Standing::Cannot(Why::Playing), None, false),
            row(Tool::Vrcnext, Standing::Cannot(Why::Away), None, false),
        ],
        ..Status::default()
    };
    scenarios.push(scene("b1235-other-tools-waits", waits.clone()));
    let mut held = waits;
    held.other_tools = Status {
        rows: vec![
            row(Tool::Vrcx, Standing::Cannot(Why::Locked), Some((AT, 23)), true),
            row(Tool::Vrcx0, Standing::Cannot(Why::Full), Some((AT, 4)), true),
            row(Tool::Vrcnext, Standing::UpToDate, Some((AT, 1)), true),
        ],
        ..Status::default()
    };
    scenarios.push(scene("b1235-other-tools-held", held));
}

/// Each scene on the card, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1235-other-tools") {
        return false;
    }
    app.open_settings("storage.tool-vrcx0", now);
    app.settings_mut().quietly();
    if name.ends_with("-restore") {
        app.settings_mut().stand_in_restore(Tool::Vrcx);
    }
    true
}
