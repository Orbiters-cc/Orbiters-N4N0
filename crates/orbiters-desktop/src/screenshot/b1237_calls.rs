//! Batch 1237, calls (appended to the scenario list): Settings › N4N0, the Calls card with its ring sounds.
//! - `b1237-call-ring`: on, at 60 %;
//! - `b1237-call-ring-off`: off.

use super::{Page, Scenario};
use crate::app::App;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut on = scenarios[0].snapshot.clone();
    on.settings.n4n0.calls = true;
    on.n4n0.calls.link = crate::state::CallLink::Off;
    let mut off = on.clone();
    off.settings.n4n0.call_ring = false;
    for (name, snapshot) in [("b1237-call-ring", on), ("b1237-call-ring-off", off)] {
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// Each scene on the card, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1237-call-ring") {
        return false;
    }
    app.open_settings("n4n0.call-ring", now);
    app.settings_mut().quietly();
    true
}
