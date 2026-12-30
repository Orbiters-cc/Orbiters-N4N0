//! Play in VR on a Mac over Wi-Fi (batch 1268), appended at the end of `scenarios`, on a Mac alone (`--only mac-b1268`; `--appearance retro` for the other look, `--lang de` and
//! `--size` for a narrow window): the choice, each step of the guide, the line under Play, and Settings. No engine, headset or network is asked: what they would say is in
//! each scene.

use super::{Page, Scenario};
use orbiters_core::launcher::{Game, GameProfile, LaunchMode};
use orbiters_core::mac_vr::{Link, MacVr, Pack, PairState, Paired, Pairing, Quality, Stage, VrJob, VrRun, VrStatus, Wifi};

const NAMES: [&str; 33] = [
    "mac-b1268-wifi-choose", "mac-b1268-wifi-gone", "mac-b1268-wifi-parts", "mac-b1268-wifi-downloading", "mac-b1268-wifi-app", "mac-b1268-wifi-pair", "mac-b1268-wifi-pair-failed",
    "mac-b1268-wifi-waiting", "mac-b1268-wifi-waiting-long", "mac-b1268-wifi-network", "mac-b1268-wifi-code", "mac-b1268-wifi-wrong", "mac-b1268-wifi-paired", "mac-b1268-wifi-connecting",
    "mac-b1268-wifi-open", "mac-b1268-wifi-allow", "mac-b1268-wifi-connected", "mac-b1268-wifi-drawing", "mac-b1268-wifi-lost", "mac-b1268-wifi-failed", "mac-b1268-wifi-cable",
    "mac-b1268-run-open", "mac-b1268-run-lost", "mac-b1268-settings", "mac-b1268-settings-cable",
    // The headset's picture, in Settings and in Home's launch options.
    "mac-b1268-settings-smooth", "mac-b1268-settings-sharp", "mac-b1268-options-picture",
    // The headset without a game: off, on, and why it ended.
    "mac-b1268-settings-home-off", "mac-b1268-settings-home-on", "mac-b1268-settings-home-failed",
    // With an engine that shows N4N0's overlay in the headset: its switch and what it brings back, and N4N0's menu.
    "mac-b1268-settings-overlay", "mac-b1268-settings-overlay-menu",
];

fn part(name: &str) -> &str {
    name.trim_start_matches("mac-b1268-")
}

fn vr(part: &str) -> MacVr {
    let there = !matches!(part, "wifi-parts" | "wifi-downloading" | "wifi-choose" | "wifi-cable");
    let pairing = |state, headset: bool| Some(Pairing { state, headset: headset.then(|| "Quest Pro".into()), answers: 1 });
    let pairing = match part {
        "wifi-waiting" | "wifi-waiting-long" => pairing(PairState::Waiting, false),
        "wifi-network" => pairing(PairState::AllowNetwork, false),
        "wifi-code" => pairing(PairState::EnterCode, true),
        "wifi-wrong" => pairing(PairState::WrongCode, true),
        "wifi-paired" => pairing(PairState::Paired, true),
        _ => None,
    };
    let paired = there && pairing.is_none() && !matches!(part, "wifi-app" | "wifi-pair" | "wifi-pair-failed" | "wifi-gone");
    let run = |state, fps: Option<f32>| Some(VrRun { state, fps, rate: fps.map(|_| 72.0) });
    let run = match part {
        "wifi-connecting" => run(Stage::Starting, None),
        "wifi-open" | "run-open" => run(Stage::OpenTheApp, None),
        "wifi-allow" => run(Stage::AllowNetwork, None),
        "wifi-connected" => run(Stage::Connected, None),
        "wifi-drawing" => run(Stage::Connected, Some(36.0)),
        "wifi-lost" | "run-lost" => run(Stage::Lost, None),
        _ => None,
    };
    MacVr {
        offered: true,
        knows_wifi: true,
        knows_quality: true,
        invitation: (part != "wifi-gone").then(|| "https://www.meta.com/s/sample".into()),
        invitation_known: true,
        status: Some(VrStatus {
            pack: Pack { installed: there, version: there.then(|| "0.2.0".into()), update: false, bytes: 61_000_000 },
            wifi: Wifi { paired: if paired { vec![Paired { id: "sample".into(), name: "Quest Pro".into() }] } else { Vec::new() } },
            ..Default::default()
        }),
        looks: 1,
        job: (part == "wifi-downloading").then_some(VrJob::InstallForWifi),
        percent: (part == "wifi-downloading").then_some(43),
        pairing,
        pair_failed: (part == "wifi-pair-failed").then(|| orbiters_i18n::tr("No headset was found.").into()),
        run,
        run_link: Link::Wifi,
        knows_panel: part.starts_with("settings-home"),
        knows_overlay: part.starts_with("settings-overlay"),
        lobby_failed: (part == "settings-home-failed").then(|| crate::controller::engine_words("vr_busy")),
        waits: matches!(part, "wifi-connecting" | "wifi-open" | "wifi-allow" | "run-open"),
        ..Default::default()
    }
}

/// `base` with the made-up Home of "mac-b1268-settings-home-on".
#[cfg(target_os = "macos")]
pub(super) fn home(mut base: crate::state::Snapshot) -> crate::state::Snapshot {
    *base.launcher = super::launcher::data("launcher-where");
    base.launcher.vr = vr("settings-home-on");
    (base.settings.launch.mac_vr, base.settings.launch.mac_vr_lobby, base.settings.launch.mac_vr_link) = (true, true, Some(Link::Wifi));
    base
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
        snapshot.settings.launch.mac_vr = true;
        snapshot.settings.launch.mac_vr_quality = match part {
            "settings-smooth" => Quality::Smooth,
            "settings-sharp" => Quality::Sharp,
            _ => Quality::Balanced,
        };
        snapshot.settings.launch.mac_vr_lobby = matches!(part, "settings-home-on" | "settings-home-failed");
        snapshot.settings.launch.mac_vr_link = match part {
            "wifi-choose" => None,
            "wifi-cable" | "settings-cable" => Some(Link::Cable),
            _ => Some(Link::Wifi),
        };
        let run = |running, starting| vec![GameProfile { profile: 0, account: Some("Sample Me".into()), running, starting, assistant: false }];
        match part {
            "wifi-connecting" | "wifi-open" | "wifi-allow" | "wifi-connected" | "run-open" => {
                snapshot.launcher.game = Game::Starting(LaunchMode::Vr);
                snapshot.launcher.profiles = run(None, Some(LaunchMode::Vr));
            }
            "wifi-drawing" | "wifi-lost" | "run-lost" => {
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
    orbiters_core::here::engine_shows_overlay(name.starts_with("mac-b1268-settings-overlay"));
    if !NAMES.contains(&name) {
        return;
    }
    if part(name).starts_with("wifi-") {
        app.home_mut().launcher_mut().vr.stage(part(name));
    }
    if part(name).starts_with("options") {
        app.home_mut().launcher_mut().stand_in_options(None);
    }
    if part(name).starts_with("settings") {
        let entry = match part(name) {
            "settings-overlay" => "vr.in-headset",
            "settings-overlay-menu" => "n4n0.menu-where",
            home if home.starts_with("settings-home") => "vrchat.mac-vr-lobby",
            _ => "vrchat.mac-vr-link",
        };
        app.open_settings(entry, now);
    }
}
