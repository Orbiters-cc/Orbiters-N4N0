//! Batch 1229, measure (appended to the scenario list): Settings › In the headset, the 3D picture timings' switch beside the
//! calibration check.
//! - `b1229-3d-picture-timings`: off, as it starts;
//! - `b1229-3d-picture-timings-on`: on, with its file and Show in folder.

use super::{Page, Scenario};
use crate::app::App;

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 90, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut on = base.clone();
    on.settings.splat_timings = true;
    scenarios.push(scene("b1229-3d-picture-timings", base));
    scenarios.push(scene("b1229-3d-picture-timings-on", on));
}

/// Each scene on the timings' row, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1229-3d-picture-timings") {
        return false;
    }
    app.open_settings("vr.3d-picture-timings", now);
    app.settings_mut().quietly();
    true
}
