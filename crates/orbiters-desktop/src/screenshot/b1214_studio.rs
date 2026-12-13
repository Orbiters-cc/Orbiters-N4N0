//! Batch 1214, the thumbnail studio's saves (appended to the scenario list):
//! - `projects-thumbshoot-saved-rest-pending`: the studio kept open after its ref sheet was saved, its other change not saved
//!   (the save says what it kept; Save and Discard stay for the rest).

use super::{Page, Scenario};

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 100, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // Signed in as the studio's other scenes are (`b1213_window`).
    let signed = scenarios.iter().find(|s| s.name == "projects-thumbshoot-pending").map(|s| s.snapshot.clone()).unwrap_or_else(|| scenarios[0].snapshot.clone());
    scenarios.push(scene("projects-thumbshoot-saved-rest-pending", Page::Projects, signed));
}
