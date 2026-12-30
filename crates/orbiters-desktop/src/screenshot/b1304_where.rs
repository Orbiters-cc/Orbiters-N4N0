//! Batch 1304: where N4N0 shows. In the window, Settings' card with some of the eight ways of having it (`--only settings-where`); in the headset the VR
//! settings with the way there, and the page itself in all eight (`--only b1304-where-sheet`, every language).

use super::{orbit, Page, Scenario};
use crate::overlay::orbit::panels::{Facts, Sheet, SpaceFacts, SpacePage};
use crate::vr_space::{Calibration, SpaceStatus};
use crate::where_shown::Shown;
use orbiters_core::settings::Settings;
use std::path::Path;

/// `[wheel, Quick Menu, wrist]`.
fn with(settings: &mut Settings, [wheel, quick_menu, wrist]: [bool; 3]) {
    (settings.orbit.wheel, settings.orbit.quick_menu, settings.floating.watch) = (wheel, quick_menu, wrist);
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = scenarios.iter().find(|s| s.name == "settings-wheel-hold").map(|s| s.snapshot.clone()) else { return };
    for (name, on, hands) in [
        ("settings-where-all", [true; 3], [true; 2]),
        ("settings-where-wrist", [false, false, true], [true; 2]),
        ("settings-where-none", [false; 3], [true; 2]),
        ("settings-where-no-hand", [true, false, true], [false; 2]),
    ] {
        let mut snapshot = base.clone();
        with(&mut snapshot.settings, on);
        [snapshot.settings.orbit.wheel_left, snapshot.settings.orbit.wheel_right] = hands;
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 120, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn sheets(out: &Path) -> anyhow::Result<()> {
    let hd = egui::vec2(1920.0, 1080.0);
    for (language, tag) in orbiters_i18n::Language::ALL.map(|l| (l, l.tag())) {
        orbiters_i18n::set_language(language);
        let page = |page, calibration, settings: &Settings| Facts {
            sheet: Some(Sheet::Tracking),
            sheet_title: crate::vr_space::TITLE.into(),
            tracking: Some((true, [0, 35, 78], String::new())),
            beside_wing: true,
            orbit: settings.orbit,
            space: SpaceFacts { page, status: SpaceStatus { calibration, ..Default::default() }, shown: Shown::of(settings), ..Default::default() },
            ..Default::default()
        };
        for n in 0..8u8 {
            let mut settings = Settings::default();
            with(&mut settings, [n & 1 != 0, n & 2 != 0, n & 4 != 0]);
            if n == 7 {
                // Batch 1311: the avatar in SteamVR and the launch screen, on, and the avatar off.
                for (name, avatar) in [("on", true), ("off", false)] {
                    let mut facts = page(SpacePage::Avatar, Calibration::Ready, &settings);
                    facts.space.avatar = [avatar, true];
                    orbit::qm_scene(&format!("b1311-avatar-{name}-{tag}"), out, hd, &facts, None, Some(Sheet::Tracking))?;
                }
            }
            orbit::qm_scene(&format!("b1304-where-{n}-{tag}"), out, hd, &page(SpacePage::Shows, Calibration::Ready, &settings), None, Some(Sheet::Tracking))?;
        }
        for (name, calibration) in [("ready", Calibration::Ready), ("absent", Calibration::Absent)] {
            orbit::qm_scene(&format!("b1304-where-way-{name}-{tag}"), out, hd, &page(SpacePage::Cards, calibration, &Settings::default()), None, Some(Sheet::Tracking))?;
        }
    }
    Ok(())
}
