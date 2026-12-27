//! `b1246-update-stop` and `b1246-update-stopped`: Settings › App & updates while a version downloads, its Stop beside its progress, and
//! after a press of it.

use super::{Page, Scenario};
use crate::state::UpdateState;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut coming = scenarios[0].snapshot.clone();
    coming.update.enabled = true;
    coming.update.channel = orbiters_update::STABLE.into();
    coming.update.chosen = true;
    coming.update.checked = Some(1_797_135_120);
    coming.update.state = UpdateState::Downloading { version: "0.3.19".into(), fraction: 0.42 };
    let mut stopped = coming.clone();
    stopped.update.state = UpdateState::Failed { message: orbiters_i18n::tr!("The download of version {version} was stopped. Look now starts it again.", version = "0.3.19") };
    for (name, snapshot) in [("b1246-update-stop", coming), ("b1246-update-stopped", stopped)] {
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 170, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(app: &mut crate::app::App, name: &str, f: u32, t: f64) {
    if name.starts_with("b1246-update") && f == 10 {
        app.settings_mut().open("app.updates", t);
        app.settings_mut().quietly();
    }
}
