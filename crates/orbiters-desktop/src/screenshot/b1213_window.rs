//! Batch 1213, the desktop window (appended to the scenario list):
//! - `title-free-space-rest`, `title-free-space-hover`: the title bar's Free space shortcut at rest (quieter) and under the pointer;
//! - `projects-card-updates`, `-updating`, `-update-failed`, `-updated`: a project card's Update (one asset, two), under way with its
//!   dialog closed, stopped with its reason and Try again, done;
//! - `projects-thumbshoot-pending`, `-nudge`: the studio's Save and Discard where its X was, with a change not saved, and after Esc.

use super::{Page, Scenario};
use crate::state::AccountState;

/// The Free space shortcut's middle in the 1280-point window (`vrchat_cache_card::shortcut_rect`).
const SHORTCUT: egui::Pos2 = egui::pos2(1086.0, 20.0);

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot, pointer: Option<egui::Pos2>) -> Scenario {
    Scenario { name, page, snapshot, frames: 100, splash: false, open_detail: false, toasts: vec![], pointer, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let clean = scenarios.iter().find(|s| s.name == "title-free-space-popup").map(|s| s.snapshot.clone()).unwrap_or_else(|| base.clone());
    scenarios.push(scene("title-free-space-rest", Page::Settings, clean.clone(), None));
    scenarios.push(scene("title-free-space-hover", Page::Settings, clean, Some(SHORTCUT)));
    for name in ["projects-card-updates", "projects-card-updating", "projects-card-update-failed", "projects-card-updated"] {
        scenarios.push(scene(name, Page::Projects, base.clone(), None));
    }
    for name in ["projects-thumbshoot-pending", "projects-thumbshoot-nudge"] {
        let mut snapshot = base.clone();
        snapshot.account.state = AccountState::SignedIn { username: "Desktop Tester".into() };
        snapshot.vrchat_login = crate::controller::vrchat_login::Status {
            allowed: true,
            user: Some(orbiters_core::vrchat_api::User { id: "usr_screenshot".into(), display_name: "Desktop Tester".into(), ..Default::default() }),
            verified_for: Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: Some("usr_screenshot".into()) }),
            ..Default::default()
        };
        scenarios.push(scene(name, Page::Projects, snapshot, None));
    }
}
