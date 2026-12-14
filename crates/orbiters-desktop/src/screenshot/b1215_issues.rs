//! Batch 1215, production issues cycle 2 (appended to the scenario list): Settings, About, Updates
//! - `b1215-update-blocked`: Windows refused to run the update's setup (Smart App Control or a policy: os 4551): the row
//!   says so, what it means and what can be done, with Restart to update to try again;
//! - `b1215-update-ready`: the same update ready as usual, to compare.

use super::{Page, Scenario};

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 170, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.update.enabled = true;
    base.update.channel = orbiters_update::channels::NIGHTLY.into();
    base.update.chosen = true;
    base.update.checked = Some(1_797_135_120);
    let ready = |blocked| crate::state::UpdateState::Ready { version: "0.3.14-nightly.81".into(), notes: String::new(), older: false, blocked };
    let mut blocked = base.clone();
    blocked.update.state = ready(true);
    scenarios.push(scene("b1215-update-blocked", blocked));
    let mut usual = base;
    usual.update.state = ready(false);
    scenarios.push(scene("b1215-update-ready", usual));
}
