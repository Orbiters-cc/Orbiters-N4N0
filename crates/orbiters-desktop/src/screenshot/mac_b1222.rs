//! The apps that start with VRChat on a Mac (batch 1222), appended at the end of `scenarios`, on a Mac alone; two of macOS' own apps
//! stand for a person's, a third is not on the computer any more:
//! - `mac-b1222-tools-home`: Home's Tools row under Play, one app off;
//! - `mac-b1222-tools-empty`: the same before any was added: its "+" alone;
//! - `mac-b1222-tools-start`: Settings › App › Start, the same list.

use super::{Page, Scenario};
use crate::pages::launcher::vr_start::Read;
use orbiters_core::vr_start::OwnTool;
use std::path::{Path, PathBuf};

const NAMES: [&str; 3] = ["mac-b1222-tools-home", "mac-b1222-tools-empty", "mac-b1222-tools-start"];
const GONE: &str = "/Applications/Face Tracker.app";

pub(super) fn fixture(name: &str) -> Option<Read> {
    NAMES.contains(&name).then(|| Read { missing: vec![PathBuf::from(GONE)], ..Default::default() })
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut base = scenarios[0].snapshot.clone();
    *base.launcher = super::launcher::data("launcher-where");
    for name in NAMES {
        let mut snapshot = base.clone();
        if name != "mac-b1222-tools-empty" {
            let app = |path: &str| OwnTool::at(Path::new(path), vec![]);
            snapshot.settings.vr_start.tools = vec![
                OwnTool { close_with_vrchat: true, ..app(GONE) },
                OwnTool { off: true, ..app("/System/Applications/Preview.app") },
                app("/System/Applications/Music.app"),
            ];
        }
        let page = if name == "mac-b1222-tools-start" { Page::Settings } else { Page::Home };
        scenarios.push(Scenario { name, page, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// Settings on its Start card.
pub(super) fn stage(app: &mut crate::app::App, name: &str, now: f64) -> bool {
    if name != "mac-b1222-tools-start" {
        return false;
    }
    app.open_settings("app.vr-tools", now);
    true
}
