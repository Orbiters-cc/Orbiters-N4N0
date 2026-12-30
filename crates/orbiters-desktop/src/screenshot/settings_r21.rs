//! `--only r21`: Settings in sub-tabs with its search (REQUEST21 2), on made-up data: each sub-tab, a search and its
//! results, a setting the search opened (brought into view and lit), no result, and the N4N0 page with what is left of it.
//! Run with `--width 900 --height 700` for the narrow window, `--language fr` / `ja` for those languages. Also: which
//! setting each older Settings scene shows now that Settings has sub-tabs.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::settings_registry::Group;

/// The older Settings scenes, each on the setting it was made for (brought into view without being lit).
fn older(name: &str) -> Option<&'static str> {
    Some(match name {
        "settings" | "settings-signed-out" | "settings-signing-in" => "account",
        "settings-explorer" | "settings-explorer-negative" => "account.explorer-points",
        "settings-booster" => "vrchat.booster",
        "settings-translate" | "settings-translate-orbiters" => "translate.on",
        "settings-perf-report" => "vrchat.perf-report",
        "settings-walk" | "settings-walk-trackers" => "vr.walk",
        // Batch 1237: how the OSC routes are found (b1237_automation.rs makes the scene).
        "settings-osc-routes" => "capture.osc-routes",
        "settings-start" => "app.start-windows",
        "settings-watch" => "vr.watch",
        // Batch 1304: where N4N0 shows (b1304_where.rs makes the scenes).
        n if n.starts_with("settings-where-") => "vr.wheel",
        "settings-vr-audio" => "vr.audio-output",
        "settings-diagnostics" => "privacy.diagnostics",
        // b1203: the VRChat accounts linked (screenshot.rs makes the scene).
        n if n.starts_with("settings-vrchat-links") => "account.vrchat-links",
        // REQUEST21: the smoothing's Reset, the values moved off the measured ones (photos_capture.rs makes the scene).
        "settings-smoothing-reset" => "vr.smoothing-reset",
        // Batch 1237: a page over the Quick Menu on the hand's controller (photos_capture.rs makes the scene).
        "settings-pages-on-hand" => "vr.pages-on-hand",
        // Batch 2026-11-29 C: the hold time of VRChat's menu button, at its default (photos_capture.rs makes the scene).
        "settings-wheel-hold" => "vr.wheel-hold",
        // Batch 2026-11-29 J round 2: the camera's lining up (photos_capture.rs makes the scene).
        "settings-camera-line-up" => "vr.camera-line-up",
        "network-settings" => "vrchat.network",
        "vrchat-bridge" => "vrchat.bridge",
        // A build without the add-on, an account without it, and the card as it was made for.
        n if n.starts_with("settings-experimental-absent") => "vrchat.bridge-absent",
        "settings-experimental-member" => "vrchat",
        n if n.starts_with("settings-experimental") => "vrchat.bridge",
        n if n.starts_with("vrchat-login") || n.starts_with("launcher-") || n.starts_with("settings-vrchat-") && !n.starts_with("settings-vrchat-links") => "account.vrchat",
        _ => return None,
    })
}

/// What a Settings (or N4N0) scene does on its first frame; true when it shows a setting of its own (so its old wheel
/// scroll is not needed).
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if let Some(group) = name.strip_prefix("r21-").and_then(Group::of_id) {
        app.open_settings(group.id(), now);
        return true;
    }
    match name {
        "r21-search" => {
            app.open_settings("account", now);
            app.settings_mut().stage_search(search_words());
            true
        }
        "r21-no-results" => {
            app.open_settings("account", now);
            app.settings_mut().stage_search("zzqx");
            true
        }
        "r21-jump" => {
            // As if the first result of the search had been chosen.
            let first = crate::pages::settings_registry::search(search_words(), &crate::pages::settings_registry::Open::default());
            let id = first.first().map_or("voice.mic", |f| f.entry.id);
            app.open_settings(id, now);
            app.settings_mut().stage_found(id);
            true
        }
        _ => match older(name) {
            Some(target) => {
                app.open_settings(target, now);
                app.settings_mut().quietly();
                true
            }
            None => false,
        },
    }
}

/// What the search scenes type: a word of the language, an accent left out in French.
fn search_words() -> &'static str {
    match orbiters_i18n::language() {
        orbiters_i18n::Language::Fr => "demarrage",
        orbiters_i18n::Language::Ja => "マイク",
        orbiters_i18n::Language::Es => "micro",
        orbiters_i18n::Language::PtBr => "micro",
        orbiters_i18n::Language::Ko => "마이크",
        orbiters_i18n::Language::Pl => "mikro",
        orbiters_i18n::Language::ZhHans => "麦克风",
        orbiters_i18n::Language::Ru => "микро",
        orbiters_i18n::Language::De => "mikro",
        orbiters_i18n::Language::En | orbiters_i18n::Language::EnFurry => "micro",
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut snapshot = scenarios[0].snapshot.clone();
    snapshot.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    snapshot.vrchat_login.allowed = true;
    snapshot.settings.n4n0.calls = true;
    snapshot.settings.walk_boost.enabled = true;
    let scene = |name: &'static str, page: Page, frames: u32| Scenario {
        name,
        page,
        snapshot: snapshot.clone(),
        frames,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    };
    for name in ["r21-account", "r21-n4n0", "r21-voice", "r21-vr", "r21-capture", "r21-vrchat", "r21-language", "r21-privacy", "r21-app"] {
        scenarios.push(scene(name, Page::Settings, 90));
    }
    scenarios.push(scene("r21-search", Page::Settings, 90));
    scenarios.push(scene("r21-no-results", Page::Settings, 90));
    // Lit at its brightest: half a second after it was chosen.
    scenarios.push(scene("r21-jump", Page::Settings, 60));
    scenarios.push(scene("r21-n4n0-page", Page::Social, 90));
}
