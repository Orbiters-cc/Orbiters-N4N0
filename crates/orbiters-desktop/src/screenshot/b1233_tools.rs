//! Batch 1233 tools (appended to the scenario list), on a made-up SteamVR (no file of the computer is read):
//! - `b1233-tools-start`: Settings › App › Start: a tick put back over a switch found off in SteamVR, and a ticked tool that
//!   is not on the computer any more;
//! - `b1233-tools-uninstall`, `-steam`, `-own`, `-none`, `-waiting`, `-failed`: that card's dialog before N4N0's own copy, a
//!   Steam application, one with its own uninstaller and one with none are uninstalled, while Steam is waited for, and after
//!   it was cancelled there;
//! - `b1233-tools-home`: Home's Tools row with the same tools.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::launcher::vr_start::Read;
use orbiters_core::tool_origin::{Listed, Origin};
use orbiters_core::vr_start::{choose, Known, Maker, OwnTool, SteamVrApp};
use std::path::{Path, PathBuf};

const NAMES: [&str; 8] =
    ["b1233-tools-start", "b1233-tools-home", "b1233-tools-uninstall", "b1233-tools-uninstall-steam", "b1233-tools-uninstall-own", "b1233-tools-uninstall-none", "b1233-tools-uninstall-waiting", "b1233-tools-uninstall-failed"];

/// Where each made-up program came from.
fn from(name: &str) -> Origin {
    match name {
        "VRCVideoCacher" => Origin::Ours,
        "OVR Advanced Settings" => Origin::Steam(1_009_850),
        "VRCFaceTracking" => Origin::Uninstaller(Listed { name: "VRCFaceTracking 5.4".into(), command: "C:\\made-up\\unins000.exe".into(), ..Default::default() }),
        _ => Origin::Unknown,
    }
}

fn program(name: &str) -> PathBuf {
    PathBuf::from(format!("C:\\made-up\\{name}.exe"))
}

/// SteamVR's list with every switch off, as after its files were lost.
fn apps() -> Vec<SteamVrApp> {
    let app = |key: &str, name: &str| SteamVrApp { key: key.into(), name: name.into(), binary: Some(program(name)), arguments: String::new(), steam_app: None, autolaunch: false };
    vec![app("benaclejames.vrcft", "VRCFaceTracking"), app("steam.overlay.1009850", "OVR Advanced Settings"), app("steam.overlay.1068820", "OVR Toolkit")]
}

pub(super) fn fixture(name: &str) -> Option<Read> {
    // The dialog of the scene before stays with it.
    crate::pages::launcher::tool_uninstall::unstage();
    if !NAMES.contains(&name) {
        return None;
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    Some(Read {
        known: vec![Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec![], last_used: now - 3_600, virtual_desktop: true }],
        apps: apps(),
        listed: true,
        missing: vec![program("Body Tracker")],
        origins: apps().into_iter().map(|a| (a.key, from(&a.name))).chain([(OwnTool::at(&program("VRCVideoCacher"), vec![]).id, Origin::Ours)]).collect(),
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
    vr.tools = vec![OwnTool::at(Path::new("C:\\made-up\\Body Tracker.exe"), vec![]), OwnTool::at(&program("VRCVideoCacher"), vec![])];
    for name in NAMES {
        let page = if name == "b1233-tools-home" { Page::Home } else { Page::Settings };
        scenarios.push(Scenario { name, page, snapshot: base.clone(), frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// Settings on its Start card.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !NAMES.contains(&name) || name == "b1233-tools-home" {
        return false;
    }
    let (of, step) = match name.strip_prefix("b1233-tools-uninstall") {
        Some("") => ("VRCVideoCacher", 0),
        Some("-steam") => ("OVR Advanced Settings", 0),
        Some("-own") => ("VRCFaceTracking", 0),
        Some("-none") => ("OVR Toolkit", 0),
        Some("-waiting") => ("OVR Advanced Settings", 1),
        Some(_) => ("OVR Advanced Settings", 2),
        None => ("", 0),
    };
    if !of.is_empty() {
        crate::pages::launcher::tool_uninstall::stage(of, &program(of), from(of), step);
    }
    app.open_settings("app.vr-headset", now);
    true
}
