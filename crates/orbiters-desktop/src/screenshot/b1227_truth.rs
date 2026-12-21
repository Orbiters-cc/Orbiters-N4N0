//! Batch 1227, calibration truth (appended to the scenario list): Settings › In the headset, the calibration check's switch.
//! - `b1227-calibration-check`: off, its last file listed with Show in folder;
//! - `b1227-calibration-check-on`: recording (the switch on), the line that says to follow the headset's card;
//! - `b1227-calibration-check-first`: off before any recording (no file line);
//! - `b1227-frame-clock-off` / `-on`: frame clock 2's switch, "Follow VRChat's frame timing", beside the check, off (the default) and on.

use super::{Page, Scenario};
use crate::app::App;

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut last = base.clone();
    last.settings.calibration_check_last = Some(orbiters_core::paths::logs_dir().join("calibration").join("001766112000000.jsonl"));
    scenarios.push(scene("b1227-calibration-check", last.clone()));
    let mut on = last;
    on.settings.calibration_check = true;
    scenarios.push(scene("b1227-calibration-check-on", on));
    scenarios.push(scene("b1227-calibration-check-first", base.clone()));
    // Batch 1227 D round 3: the whole Advanced calibration card (lining the camera's tools up, Reposition on grab, finding the camera, the check).
    scenarios.push(scene("b1227-advanced-calibration", base.clone()));
    let mut clock = base;
    clock.settings.orbit.camera_tiles = true;
    scenarios.push(scene("b1227-frame-clock-off", clock.clone()));
    clock.settings.orbit.camera_frame_clock = true;
    scenarios.push(scene("b1227-frame-clock-on", clock));
}

/// Each scene on the calibration check's row, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    let at = match name {
        "b1227-advanced-calibration" => "vr.camera-line-up",
        "b1227-frame-clock-off" | "b1227-frame-clock-on" => "vr.frame-clock",
        _ if name.starts_with("b1227-calibration-check") => "vr.calibration-check",
        _ => return false,
    };
    app.open_settings(at, now);
    app.settings_mut().quietly();
    true
}
