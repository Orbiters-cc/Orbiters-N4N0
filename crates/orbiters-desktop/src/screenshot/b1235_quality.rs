//! Batch 1235, 3D capture quality: Settings' switch for training on while nobody is there, a capture being improved (the
//! first of `--sessions`), and a capture without depth frames under the pointer. `--only b1235-quality` takes them all; what
//! "3D · improved" looks like needs a capture the worker's `--improve` really made better, in `sessions`.

use super::{App, Page, Scenario};
use egui::pos2;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let snapshot = |name: &str| scenarios.iter().find(|s| s.name == name).map(|s| s.snapshot.clone());
    let (Some(idle), Some(mut improving)) = (snapshot("session-detail"), snapshot("session-reconstructing")) else { return };
    if let Some(j) = improving.reconstruction.as_mut() {
        (j.improve, j.integrated) = (true, false);
    }
    for (name, page, snapshot, frames, open_detail, pointer) in [
        ("b1235-quality-switch", Page::Settings, idle.clone(), 90, false, None),
        ("b1235-quality-improving", Page::Sessions, improving.clone(), 90, false, None),
        ("b1235-quality-improving-detail", Page::Sessions, improving, 150, true, None),
        // Over Reconstruct, in a window 1280 wide.
        ("b1235-quality-no-depth-tooltip", Page::Sessions, idle, 240, true, Some(pos2(1072.0, 570.0))),
    ] {
        scenarios.push(Scenario { name, page, snapshot, frames, open_detail, toasts: vec![], pointer, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if name != "b1235-quality-switch" {
        return false;
    }
    app.open_settings("capture.improve-away", now);
    app.settings_mut().quietly();
    true
}
