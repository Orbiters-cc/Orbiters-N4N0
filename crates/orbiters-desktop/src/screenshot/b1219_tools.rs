//! Batch 1219 tools-ui screenshot scenes (appended to the end of `scenarios`):
//! - `b1219-home-close-cancel`: Desktop Home with Close all expanded + Cancel (`✕`) button left of `VRChat`;
//! - `b1219-home-cacher-downloading`, `-installing`, `-starting`, `-ready`: Home Tools row live VRCVideoCacher progress;
//! - `projects-update-all`, `projects-updating-all`: Unity projects `Your projects [N]` header row `Update all` & live progress.

use super::{Page, Scenario};
use crate::pages::launcher::vr_start::Read;
use crate::parts::quit_all::Selection;
use crate::parts::video_cacher::Status as Cacher;
use orbiters_core::vr_start::{Known, Maker, OwnTool, SteamVrApp};
use std::path::{Path, PathBuf};

pub(super) const HOME_NAMES: [&str; 5] = [
    "b1219-home-close-cancel",
    "b1219-home-cacher-downloading",
    "b1219-home-cacher-installing",
    "b1219-home-cacher-starting",
    "b1219-home-cacher-ready",
];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn fixture(name: &str) -> Option<Read> {
    if !HOME_NAMES.contains(&name) {
        return None;
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    let app = |key: &str, name: &str, on: bool| SteamVrApp {
        key: key.into(),
        name: name.into(),
        binary: Some(PathBuf::from(format!("C:\\made-up\\{name}.exe"))),
        arguments: String::new(),
        steam_app: None,
        autolaunch: on,
    };
    Some(Read {
        known: vec![
            Known { driver: "oculus".into(), maker: Maker::Meta, model: "Meta Quest Pro".into(), models: vec!["Meta Quest Pro".into()], last_used: now - 3_600, virtual_desktop: true },
            Known { driver: "lighthouse".into(), maker: Maker::Valve, model: "Valve Index".into(), models: vec!["Valve Index".into()], last_used: now - 9 * 86_400, virtual_desktop: false },
        ],
        apps: vec![app("benaclejames.vrcft", "VRCFaceTracking", true), app("steam.overlay.1009850", "OVR Advanced Settings", false)],
        face: None,
        forced: None,
        steam: None,
        ..Default::default()
    })
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut home = base.clone();
    *home.launcher = super::launcher::data("launcher-where");
    home.settings.vr_start.favourite = Some("oculus".into());
    home.virtual_desktop_active = true;

    scenarios.push(scene("b1219-home-close-cancel", Page::Home, home.clone()));

    for (name, status, with_tool) in [
        ("b1219-home-cacher-downloading", Cacher::Downloading { done: 44_588_477, total: 106_163_040 }, false),
        ("b1219-home-cacher-installing", Cacher::Installing, false),
        ("b1219-home-cacher-starting", Cacher::Starting, false),
        ("b1219-home-cacher-ready", Cacher::Ready, true),
    ] {
        let mut snap = home.clone();
        snap.video_cacher = status;
        if with_tool {
            snap.settings.vr_start.tools = vec![OwnTool::at(Path::new("C:\\made-up\\VRCVideoCacher.exe"), vec![])];
        }
        scenarios.push(scene(name, Page::Home, snap));
    }

    for name in ["projects-update-all", "projects-updating-all", "projects-update-all-kept", "projects-updates-kept", "projects-updates-kept-failed"] {
        scenarios.push(scene(name, Page::Projects, base.clone()));
    }
}

pub(super) fn stage(ctx: &egui::Context, name: &str, frame: u32) {
    if name == "b1219-home-close-cancel" && frame >= 1 {
        crate::pages::launcher::vr_start::arm_quit_for_fixture(ctx, u64::MAX, Selection::all(true));
    }
}
