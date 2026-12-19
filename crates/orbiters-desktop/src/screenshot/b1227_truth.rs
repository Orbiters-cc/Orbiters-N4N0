//! Batch 1227, calibration truth (appended to the scenario list): Settings › In the headset, the calibration check's switch.
//! - `b1227-calibration-check`: off, its last file listed with Show in folder;
//! - `b1227-calibration-check-on`: recording (the switch on), the line that says to follow the headset's card;
//! - `b1227-calibration-check-first`: off before any recording (no file line).

use super::{Page, Scenario};
use crate::app::App;

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 90, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut last = base.clone();
    last.settings.calibration_check_last = Some(orbiters_core::paths::logs_dir().join("calibration").join("001766112000000.jsonl"));
    scenarios.push(scene("b1227-calibration-check", last.clone()));
    let mut on = last;
    on.settings.calibration_check = true;
    scenarios.push(scene("b1227-calibration-check-on", on));
    scenarios.push(scene("b1227-calibration-check-first", base));
}

/// Each scene on the calibration check's row, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1227-calibration-check") {
        return false;
    }
    app.open_settings("vr.calibration-check", now);
    app.settings_mut().quietly();
    true
}
