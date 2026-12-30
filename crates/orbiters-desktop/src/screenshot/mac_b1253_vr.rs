//! Play in VR on a Mac (batch 1253), appended at the end of `scenarios`, on a Mac alone (`--appearance retro` draws them in the other look; `small` in a narrow window): Home's two Play
//! buttons, each step of the setup, what the line under them says of the headset, and Settings' switch with what it can take off again. No engine and no
//! headset is asked: what they would say is in each scene.

use super::{Page, Scenario};
use orbiters_core::launcher::{Game, GameProfile, LaunchMode};
use orbiters_core::mac_vr::{App, Headset, HeadsetSeen, MacVr, Pack, Stage, Tools, VrJob, VrRun, VrStatus};

const NAMES: [&str; 33] = [
    "mac-b1253-vr-buttons", "mac-b1253-vr-step-parts", "mac-b1253-vr-step-downloading", "mac-b1253-vr-step-plug", "mac-b1253-vr-step-developer", "mac-b1253-vr-step-allow",
    "mac-b1253-vr-step-app", "mac-b1253-vr-step-app-failed", "mac-b1253-vr-run-open", "mac-b1253-vr-run-connected", "mac-b1253-vr-run-lost",
    "mac-b1253-vr-small-buttons", "mac-b1253-vr-small-run-open", "mac-b1253-vr-settings", "mac-b1253-vr-settings-off", "mac-b1253-vr-step-update",
    // Beside the avatar that stands on Home, where the two buttons are narrower.
    "mac-b1253-vr-lane-buttons", "mac-b1253-vr-lane-run-open",
    // The guide from the press to the picture in the headset (batch 1263).
    "mac-b1253-vr-step-looking", "mac-b1253-vr-step-close", "mac-b1253-vr-step-wait", "mac-b1253-vr-step-connecting", "mac-b1253-vr-step-open", "mac-b1253-vr-step-connected",
    "mac-b1253-vr-step-drawing", "mac-b1253-vr-step-lost", "mac-b1253-vr-step-failed", "mac-b1253-vr-step-developer-unseen",
    // What VR needs is being downloaded.
    "mac-b1253-vr-getting", "mac-b1253-vr-lane-getting", "mac-b1253-vr-step-getting",
    // The newer engine is here.
    "mac-b1253-vr-engine-new", "mac-b1253-vr-lane-engine-new",
];

fn part(name: &str) -> &str {
    name.trim_start_matches("mac-b1253-vr-").trim_start_matches("small-").trim_start_matches("lane-")
}

fn vr(part: &str) -> MacVr {
    let there = !matches!(part, "step-parts" | "step-downloading");
    let state = match part {
        "step-parts" | "step-downloading" | "step-plug" | "step-developer" | "step-developer-unseen" => Headset::None,
        "step-allow" => Headset::Unauthorized,
        _ => Headset::Ready,
    };
    let ready = state == Headset::Ready;
    let installed = ready && !matches!(part, "step-app" | "step-app-failed");
    MacVr {
        offered: true,
        status: Some(VrStatus {
            pack: Pack { installed: there, version: there.then(|| "0.1.17".into()), update: part == "step-update", bytes: 61_000_000 },
            tools: Tools { installed: there, bytes: 16_000_000, terms: None },
            headset: HeadsetSeen { state, model: ready.then(|| "Quest Pro".into()), battery: ready.then_some(80), other_adb: false },
            app: ready.then(|| App { installed, version: installed.then(|| "1.3.0".into()), known: installed.then_some(true) }),
            running: false,
            wifi: Default::default(),
        }),
        looks: 1,
        engine: part.ends_with("getting").then_some(43),
        engine_new: part.ends_with("engine-new").then(|| "0.1.20".to_string()),
        job: (part == "step-downloading").then_some(VrJob::Install),
        percent: (part == "step-downloading").then_some(43),
        failed: (part == "step-app-failed").then(|| (VrJob::InstallApp, crate::controller::engine_words("no_space"))),
        run: match part {
            "step-connecting" => Some(VrRun { state: Stage::Starting, fps: None, rate: None }),
            "step-connected" => Some(VrRun { state: Stage::Connected, fps: None, rate: None }),
            "step-drawing" => Some(VrRun { state: Stage::Connected, fps: Some(36.0), rate: Some(72.0) }),
            "step-lost" => Some(VrRun { state: Stage::Lost, fps: None, rate: None }),
            "run-open" | "step-open" => Some(VrRun { state: Stage::OpenTheApp, fps: None, rate: None }),
            "run-connected" => Some(VrRun { state: Stage::Connected, fps: Some(36.0), rate: Some(72.0) }),
            "run-lost" => Some(VrRun { state: Stage::Lost, fps: None, rate: None }),
            _ => None,
        },
        waits: matches!(part, "run-open" | "step-open" | "step-connecting"),
        ..Default::default()
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut base = scenarios[0].snapshot.clone();
    *base.launcher = super::launcher::data("launcher-where");
    for name in NAMES {
        let part = part(name);
        let mut snapshot = base.clone();
        snapshot.launcher.vr = vr(part);
        snapshot.settings.launch.mac_vr = part != "settings-off";
        let run = |running, starting| vec![GameProfile { profile: 0, account: Some("Sample Me".into()), running, starting, assistant: false }];
        match part {
            "step-close" => {
                snapshot.launcher.game = Game::Running(LaunchMode::Desktop);
                snapshot.launcher.profiles = run(Some(LaunchMode::Desktop), None);
                snapshot.launcher.desktop_game = Some(42);
            }
            "run-open" | "step-connecting" | "step-open" | "step-connected" => {
                snapshot.launcher.game = Game::Starting(LaunchMode::Vr);
                snapshot.launcher.profiles = run(None, Some(LaunchMode::Vr));
            }
            "run-connected" | "run-lost" | "step-drawing" | "step-lost" => {
                snapshot.launcher.game = Game::Running(LaunchMode::Vr);
                snapshot.launcher.profiles = run(Some(LaunchMode::Vr), None);
                snapshot.launcher.desktop_game = Some(42);
            }
            _ => {}
        }
        let page = if part.starts_with("settings") { Page::Settings } else { Page::Home };
        scenarios.push(Scenario { name, page, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// The scene's dialog, or its card in Settings.
pub(super) fn stage(app: &mut crate::app::App, name: &str, f: u32, now: f64) {
    if !cfg!(target_os = "macos") || f != 0 {
        return;
    }
    let ours = NAMES.contains(&name);
    if name.starts_with("mac-b1253-vr-lane-") {
        app.home_mut().character_mut().stand_in(super::b1252_home::figure, "nose-boop");
    }
    if ours && part(name).starts_with("step-") {
        app.home_mut().launcher_mut().vr.stage(part(name));
    }
    if ours && part(name).starts_with("settings") {
        app.open_settings("vrchat.mac-vr", now);
    }
}
