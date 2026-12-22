//! Batch 1233 screenshot scenes (appended to the end of `scenarios`):
//! - `b1233-tools-list`: Home's Tools row with more programs than fit, the list of them open, each with its icon (or its letter);
//! - `b1233-profile-faces`: Home's VRChat profiles with their accounts' pictures (yours, a linked one's, a running one's, one not
//!   known), and how many people are where friends are, in the list;
//! - `b1233-people-profile`: the same number in a friend's profile;
//! - `b1233-profile-boop`: the boop emojis opened from a friend's profile, in front of it.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::launcher::vr_start::Read;
use orbiters_core::vr_start::{Known, Maker, SteamVrApp};
use orbiters_ui::popup;
use egui::{pos2, vec2, Id, Rect};
use std::path::PathBuf;

const NOVA: &str = "usr_00000000-0000-4000-8000-000000000001";

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Home, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

/// Programs of Windows itself stand in for their icons; the last ones have none.
pub(super) fn fixture(name: &str) -> Option<Read> {
    if name != "b1233-tools-list" {
        return None;
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    let app = |name: &str, program: &str, on: bool| SteamVrApp {
        key: format!("made-up.{}", name.to_lowercase().replace(' ', "-")),
        name: name.into(),
        binary: Some(PathBuf::from(program)),
        arguments: String::new(),
        steam_app: None,
        autolaunch: on,
    };
    let known = |driver: &str, maker, model: &str| Known { driver: driver.into(), maker, model: model.into(), models: vec![model.into()], last_used: now - 3_600, virtual_desktop: false };
    Some(Read {
        known: vec![known("oculus", Maker::Meta, "Meta Quest Pro"), known("lighthouse", Maker::Valve, "Valve Index")],
        apps: vec![
            app("Face tracking", "C:\\Windows\\System32\\mspaint.exe", true),
            app("Play space settings", "C:\\Windows\\System32\\control.exe", true),
            app("Captions", "C:\\Windows\\System32\\notepad.exe", false),
            app("Heart rate over OSC", "C:\\Windows\\System32\\perfmon.exe", true),
            app("Desktop windows in VR", "C:\\Windows\\explorer.exe", false),
            app("Voice changer", "C:\\Windows\\System32\\SndVol.exe", false),
            app("Wrist clock", "C:\\made-up\\clock.exe", true),
            app("Battery reminder", "C:\\made-up\\battery.exe", false),
            app("Room lights", "C:\\Windows\\System32\\calc.exe", false),
            app("Song on the wrist", "C:\\Windows\\System32\\charmap.exe", true),
            app("Notes in VR", "C:\\Windows\\System32\\write.exe", false),
            app("Posture check", "C:\\made-up\\posture.exe", false),
            app("Screen keyboard", "C:\\Windows\\System32\\osk.exe", false),
            app("Magnifier", "C:\\Windows\\System32\\magnify.exe", false),
        ],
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
    scenarios.push(scene("b1233-tools-list", home));
    for name in ["b1233-profile-faces", "b1233-people-profile"] {
        let mut snap = base.clone();
        let mut data = super::launcher::data("launcher-profiles");
        if let Some(p) = data.profiles.get_mut(1) {
            p.running = Some(orbiters_core::launcher::LaunchMode::Desktop);
        }
        let icon = data.friends.iter().map(|f| f.look.icon.clone()).filter(|i| !i.is_empty()).last().unwrap_or_default();
        snap.vrchat_link.accounts = vec![orbiters_core::vrchat_links::Linked {
            vrchat_id: "usr_00000000-0000-4000-8000-000000000777".into(),
            display_name: "Sample Alt".into(),
            image_url: icon,
            ..Default::default()
        }];
        let places: Vec<String> = data
            .friends
            .iter()
            .filter_map(|f| match &f.whereabouts {
                orbiters_core::launcher::Whereabouts::World(p) => Some(format!("{}:{}", p.world_id, p.instance_id)),
                _ => None,
            })
            .collect();
        // (One of them stays unknown: nothing is said there.)
        data.people = places.into_iter().skip(1).step_by(2).zip([12, 34, 5, 61, 2, 18]).collect();
        if name == "b1233-people-profile" {
            data.people = data.friends.iter().filter(|f| f.id == NOVA).filter_map(|f| match &f.whereabouts {
                orbiters_core::launcher::Whereabouts::World(p) => Some((format!("{}:{}", p.world_id, p.instance_id), 12)),
                _ => None,
            }).collect();
        }
        *snap.launcher = data;
        scenarios.push(scene(name, snap));
    }
    let mut profile = base;
    *profile.launcher = super::launcher::data("launcher-modal");
    scenarios.push(scene("b1233-profile-boop", profile));
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &crate::state::Snapshot, frame: u32) {
    if name.starts_with("b1233-") && frame == 0 {
        super::launcher::stand_in(ctx, app, (*snapshot.launcher).clone());
    }
    match (name, frame) {
        ("b1233-tools-list", 40) => popup::open(ctx, Id::unique("vr-start-more").with("list")),
        ("b1233-profile-boop" | "b1233-people-profile", 30) => {
            app.home_mut().launcher_mut().open_profile(ctx, NOVA, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
        }
        ("b1233-profile-boop", 70) => {
            let friend = snapshot.launcher.friends.iter().find(|f| f.id == NOVA).cloned();
            if let Some(friend) = friend {
                crate::pages::boop_picker::open(ctx, &friend, ctx.content_rect().center());
            }
        }
        _ => {}
    }
}
