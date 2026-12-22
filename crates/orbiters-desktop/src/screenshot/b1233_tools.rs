//! Batch 1233 tools (appended to the scenario list), on a made-up SteamVR (no file of the computer is read):
//! - `b1233-tools-start`: Settings › App › Start: a tick put back over a switch found off in SteamVR, and a ticked tool that
//!   is not on the computer any more;
//! - `b1233-tools-home`: Home's Tools row with the same tools.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::launcher::vr_start::Read;
use orbiters_core::vr_start::{choose, Known, Maker, OwnTool, SteamVrApp};
use std::path::{Path, PathBuf};

const NAMES: [&str; 2] = ["b1233-tools-start", "b1233-tools-home"];

fn program(name: &str) -> PathBuf {
    PathBuf::from(format!("C:\\made-up\\{name}.exe"))
}

/// SteamVR's list with every switch off, as after its files were lost.
fn apps() -> Vec<SteamVrApp> {
    let app = |key: &str, name: &str| SteamVrApp { key: key.into(), name: name.into(), binary: Some(program(name)), arguments: String::new(), steam_app: None, autolaunch: false };
    vec![app("benaclejames.vrcft", "VRCFaceTracking"), app("steam.overlay.1009850", "OVR Advanced Settings"), app("steam.overlay.1068820", "OVR Toolkit")]
}

pub(super) fn fixture(name: &str) -> Option<Read> {
    if !NAMES.contains(&name) {
        return None;
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    Some(Read {
        known: vec![Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec![], last_used: now - 3_600, virtual_desktop: true }],
        apps: apps(),
        listed: true,
        missing: vec![program("Body Tracker")],
        ..Default::default()
    })
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    *base.launcher = super::launcher::data("launcher-where");
    let vr = &mut base.settings.vr_start;
    vr.favourite = Some("oculus".into());
    for app in &apps()[..2] {
        vr.chosen = choose(&vr.chosen, app, true);
    }
    vr.restored = vec!["benaclejames.vrcft".into()];
    vr.tools = vec![OwnTool::at(Path::new("C:\\made-up\\Body Tracker.exe"), vec![])];
    for (name, page) in [("b1233-tools-start", Page::Settings), ("b1233-tools-home", Page::Home)] {
        scenarios.push(Scenario { name, page, snapshot: base.clone(), frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// Settings on its Start card.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if name != "b1233-tools-start" {
        return false;
    }
    app.open_settings("app.vr-headset", now);
    true
}
