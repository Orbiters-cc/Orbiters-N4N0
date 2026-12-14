//! Batch 1215, optimizations (appended to the scenario list):
//! - `settings-flight-recorder`: Settings › In the headset, the "Record VR motion" switch off (its default);
//! - `settings-flight-recorder-on`: the same turned on.

use super::{Page, Scenario};

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 120, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    scenarios.push(scene("settings-flight-recorder", base.clone()));
    let mut on = base;
    on.settings.flight_recorder = true;
    scenarios.push(scene("settings-flight-recorder-on", on));
}
