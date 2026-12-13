//! Batch 1214, review UP-13 (appended to the scenario list): Settings, About, Updates
//! - `b1214-updates-incomplete`: a look that could not read the nightly feed (a 503) while stable answered: the row says the
//!   look was incomplete, where "Up to date" sits otherwise;
//! - `b1214-updates-up-to-date`: the same row after a look that read every feed, to compare.

use super::{Page, Scenario};

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 170, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.update.enabled = true;
    base.update.channel = orbiters_update::channels::NIGHTLY.into();
    base.update.chosen = true;
    // 2026-12-13 05:12 local: a fixed moment, so the pictures do not change from one run to the next.
    base.update.checked = Some(1_797_135_120);
    let mut incomplete = base.clone();
    incomplete.update.state = crate::controller::update::stayed(Some("https://orbiters.cc/downloads/desktop/nightly.json: http status: 503".into()));
    scenarios.push(scene("b1214-updates-incomplete", incomplete));
    let mut up_to_date = base;
    up_to_date.update.state = crate::controller::update::stayed(None);
    scenarios.push(scene("b1214-updates-up-to-date", up_to_date));
}
