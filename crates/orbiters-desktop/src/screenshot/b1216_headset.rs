//! Batch 1216, items 20-22 (appended to the scenario list): the row under Home's Play buttons and its Settings list, on a
//! made-up SteamVR (no file of the computer is read):
//! - `b1216-headset-row`: a Meta Quest Pro (through Virtual Desktop, the favourite) and a Valve Index, then the tools:
//!   VRCFaceTracking on, OVR Advanced Settings and OVR Toolkit off, a program added; Play in VR names the headset;
//! - `b1216-headset-none`: the same headsets with no favourite (SteamVR decides), Play in VR as usual;
//! - `b1216-headset-settings`: Settings › App › Start, the same choices as a list.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::launcher::vr_start::Read;
use orbiters_core::vr_start::{Known, Maker, OwnTool, SteamVrApp};
use std::path::{Path, PathBuf};

pub(super) const NAMES: [&str; 4] = ["b1216-headset-row", "b1216-headset-none", "b1216-headset-settings", "b1217-headset-running"];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

/// What the scenes' SteamVR says: two headsets seen, four startup applications.
pub(super) fn fixture(name: &str) -> Option<Read> {
    if !NAMES.contains(&name) {
        return None;
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    let app = |key: &str, name: &str, on: bool| SteamVrApp { key: key.into(), name: name.into(), binary: Some(PathBuf::from(format!("C:\\made-up\\{name}.exe"))), arguments: String::new(), steam_app: None, autolaunch: on };
    let mut read = Read {
        known: vec![
            Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec!["Meta Quest Pro".into()], last_used: now - 3_600, virtual_desktop: true },
            Known { driver: "lighthouse".into(), maker: Maker::Valve, model: "Valve Index".into(), models: vec!["Valve Index".into()], last_used: now - 9 * 86_400, virtual_desktop: false },
        ],
        apps: vec![app("benaclejames.vrcft", "VRCFaceTracking", true), app("steam.overlay.1009850", "OVR Advanced Settings", false), app("steam.overlay.1068820", "OVR Toolkit", false)],
        face: None,
        forced: None,
        steam: None,
        ..Default::default()
    };
    if name == "b1217-headset-running" {
        read.known.push(Known { driver: "pico".into(), maker: Maker::Pico, model: "Pico 4".into(), models: vec![], last_used: 0, virtual_desktop: false });
        for (i, label) in ["Space Calibrator", "SlimeVR", "VRCOSC", "LIV", "fpsVR", "XSOverlay", "Standable", "SmoothTracking", "Video Cacher"].iter().enumerate() {
            read.apps.push(app(&format!("overlay.{i}"), label, i < 3));
        }
    }
    Some(read)
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    // Home with its Play buttons: the launcher's made-up list (as the Where scenes have it).
    *base.launcher = super::launcher::data("launcher-where");
    let mut chosen = base.clone();
    chosen.settings.vr_start.favourite = Some("oculus".into());
    let mut added = OwnTool::at(Path::new("C:\\made-up\\Body Tracker.exe"), vec![]);
    (added.vr, added.desktop) = (true, false);
    chosen.settings.vr_start.tools = vec![added];
    scenarios.push(scene("b1216-headset-row", Page::Home, chosen.clone()));
    scenarios.push(scene("b1216-headset-none", Page::Home, base));
    scenarios.push(scene("b1216-headset-settings", Page::Settings, chosen.clone()));
    *chosen.launcher = super::launcher::data("launcher-profile-starting");
    for profile in &mut chosen.launcher.profiles {
        profile.starting = None;
    }
    scenarios.push(scene("b1217-headset-running", Page::Home, chosen));
}

/// The Settings scene on its list.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if name != "b1216-headset-settings" {
        return false;
    }
    app.open_settings("app.vr-headset", now);
    true
}
