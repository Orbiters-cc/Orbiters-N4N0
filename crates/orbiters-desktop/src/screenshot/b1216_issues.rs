//! Batch 1216, production issues cycle 3 (appended to the scenario list): parts of the app Windows blocks (os 4551)
//! - `b1216-blocked-settings`: Windows refused the capture worker: the toast of the moment it was found, the button beside
//!   the name, and Settings, About's row (what goes without it, what can be done);
//! - `b1216-blocked-home`: the capture worker and N4N0's ears both blocked, seen from Home: the button stays beside the name.

use super::{Page, Scenario};
use crate::state::BlockedPart;
use orbiters_ui::toast;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.update.enabled = true;
    base.update.channel = orbiters_update::channels::NIGHTLY.into();
    base.update.chosen = true;
    base.update.checked = Some(1_797_135_120);
    base.update.state = crate::state::UpdateState::Idle;
    let mut settings = base.clone();
    settings.update.blocked_parts = vec![BlockedPart::Capture];
    settings.worker.error = Some(BlockedPart::Capture.notice());
    let said: &'static str = Box::leak(BlockedPart::Capture.notice().into_boxed_str());
    scenarios.push(Scenario {
        name: "b1216-blocked-settings",
        page: Page::Settings,
        snapshot: settings,
        frames: 170,
        splash: false,
        open_detail: false,
        toasts: vec![(toast::Kind::Warning, said)],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    let mut home = base;
    home.update.blocked_parts = vec![BlockedPart::Capture, BlockedPart::Voice];
    scenarios.push(Scenario { name: "b1216-blocked-home", page: Page::Home, snapshot: home, frames: 120, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
}
