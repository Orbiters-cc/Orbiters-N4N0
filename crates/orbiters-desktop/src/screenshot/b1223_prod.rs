//! Production issues of 2026-12-23 (appended to the scenario list): a full disk
//! - `b1223-disk-full`: Settings scrolled to About: an update that does not fit says what it needs, and the notice of a disk
//!   that is full names it.

use super::{Page, Scenario};
use orbiters_ui::toast;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut settings = scenarios[0].snapshot.clone();
    settings.update.enabled = true;
    settings.update.channel = orbiters_update::channels::NIGHTLY.into();
    settings.update.chosen = true;
    settings.update.checked = Some(1_797_135_120);
    settings.update.state = crate::state::UpdateState::Failed {
        message: orbiters_i18n::tr!(
            "Version {version} could not be downloaded: it needs {need} free on {disk}, and {free} is left. Free some space, then check for updates again.",
            version = "0.3.17-nightly.47", need = "321 MB", disk = "C:", free = "84 MB"
        ),
    };
    let said: &'static str =
        Box::leak(orbiters_i18n::tr!("Orbiters - N4N0 could not save everything: {disk} is full or nearly full. Free some space on it.", disk = "C:").into_boxed_str());
    scenarios.push(Scenario {
        name: "b1223-disk-full",
        page: Page::Settings,
        snapshot: settings,
        frames: 170,
        open_detail: false,
        toasts: vec![(toast::Kind::Warning, said)],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
}
