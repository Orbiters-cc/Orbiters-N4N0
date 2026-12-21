//! Batch 1216 [6] [7] (appended to the scenario list): release notes in Markdown, with the real notes of 0.3.14 and 0.3.13.
//! - `b1216-whats-new`: What's new over Home at the first start of 0.3.14 (0.3.13's notes seen before);
//! - `b1216-whats-new-jump`: the same after a jump from 0.3.12: both versions' notes in the one dialog, newest first;
//! - `b1216-about-notes`: Settings > About with 0.3.14 ready: its first lines in Markdown, Read all notes, and What's new.

use super::{Page, Scenario};

const NOTES_14: &str = include_str!("../../../orbiters-ui/tests/notes-0.3.14.md");
const NOTES_13: &str = include_str!("../../../orbiters-ui/tests/notes-0.3.13.md");

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot, scroll: f32) -> Scenario {
    Scenario { name, page, snapshot, frames: 170, open_detail: false, toasts: vec![], pointer: None, scroll, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // The notes this computer kept, in the screenshots' own settings folder.
    let mut store = crate::release_notes::Store { seen: Some("0.3.12".into()), kept: Vec::new() };
    store.keep("0.3.13", "2026-12-04T14:30:00Z", NOTES_13);
    store.keep("0.3.14", "2026-12-14T03:50:00Z", NOTES_14);
    if let Err(e) = crate::release_notes::write_at(&crate::release_notes::file(), &store) {
        eprintln!("b1216: the release notes could not be written: {e}"); // i18n: not shown (the screenshot tool's output)
    }
    let base = scenarios[0].snapshot.clone();
    let mut one = base.clone();
    one.update.whats_new = vec!["0.3.14".into()];
    scenarios.push(scene("b1216-whats-new", Page::Home, one, 0.0));
    let mut jump = base.clone();
    jump.update.whats_new = vec!["0.3.14".into(), "0.3.13".into()];
    scenarios.push(scene("b1216-whats-new-jump", Page::Home, jump, 0.0));
    let mut about = base;
    about.update.enabled = true;
    about.update.channel = orbiters_update::STABLE.into();
    about.update.chosen = true;
    about.update.checked = Some(1_797_135_120);
    about.update.state = crate::state::UpdateState::Ready { version: "0.3.14".into(), notes: NOTES_14.into(), older: false, blocked: false };
    scenarios.push(scene("b1216-about-notes", Page::Settings, about, 0.0));
}

/// Settings opens on its first group now (one group at a time): About's notes are in App & updates, opened as the scene starts
/// (Mac pass of 2026-12-21; the scroll alone left the picture on Accounts).
pub(super) fn stage(app: &mut crate::app::App, name: &str, f: u32, t: f64) {
    if name == "b1216-about-notes" && f == 10 {
        app.settings_mut().open("app.updates", t);
        app.settings_mut().quietly();
    }
}
