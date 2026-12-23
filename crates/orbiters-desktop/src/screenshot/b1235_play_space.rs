//! Batch 1235: the play space's buttons, in the window and on the headset's sheet (`--only b1235-space-sheet`). Made-up states only.

use super::{orbit, HomeShot, MenuPage, Page, Scenario};
use crate::overlay::orbit::panels::{Facts, Sheet, SpaceFacts, SpacePage};
use crate::vr_space::buttons::{Pads, Preset, Which};
use crate::vr_space::{Calibration, SpaceStatus};
use orbiters_core::settings::{SpaceButton, SpaceHand, SpacePress, VrSpaceSettings};
use std::path::Path;

fn with(preset: Preset) -> VrSpaceSettings {
    let (grab, turn) = preset.presses();
    VrSpaceSettings { drag: true, grab, turn, ..Default::default() }
}

/// Both on buttons VRChat has a use for.
fn clashing() -> VrSpaceSettings {
    VrSpaceSettings { drag: true, grab: SpacePress::new(SpaceButton::Lower, false, SpaceHand::Either), turn: Some(SpacePress::new(SpaceButton::Upper, true, SpaceHand::Right)), ..Default::default() }
}

fn buttons() -> Vec<(&'static str, VrSpaceSettings, SpaceStatus)> {
    let status = SpaceStatus { calibration: Calibration::Ready, ..Default::default() };
    vec![
        ("b1235-buttons-grips", with(Preset::Grips), status.clone()),
        ("b1235-buttons-stick", with(Preset::GripAndStick), status.clone()),
        ("b1235-buttons-each", with(Preset::HandEach), status.clone()),
        ("b1235-buttons-clash", clashing(), status.clone()),
        ("b1235-buttons-wand", with(Preset::GripAndStick), SpaceStatus { pads: Pads::Wand, ..status.clone() }),
        ("b1235-buttons-one-hand", VrSpaceSettings { turn: None, ..with(Preset::HandEach) }, status.clone()),
        ("b1235-buttons-listening", with(Preset::GripAndStick), SpaceStatus { listening: Some(Which::Turn), ..status }),
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = scenarios.iter().find(|s| s.name == "home-tracking").map(|s| s.snapshot.clone()) else { return };
    for (name, settings, status) in buttons() {
        let mut snapshot = base.clone();
        (snapshot.steamvr.running, snapshot.steamvr.overlay) = (true, true);
        snapshot.steamvr.space = status;
        snapshot.settings.vr_space = settings;
        let home = Some(HomeShot { page: MenuPage::Tracking, samples: true });
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home, library: None });
    }
}

pub(super) fn sheets(out: &Path) -> anyhow::Result<()> {
    let hd = egui::vec2(1920.0, 1080.0);
    for (language, tag) in orbiters_i18n::Language::ALL.map(|l| (l, l.tag())) {
        orbiters_i18n::set_language(language);
        let page = |page, settings: &VrSpaceSettings, status: &SpaceStatus| Facts {
            sheet: Some(Sheet::Tracking),
            sheet_title: crate::vr_space::TITLE.into(),
            tracking: Some((true, [0, 35, 78], String::new())),
            beside_wing: true,
            space: SpaceFacts { page, settings: settings.clone(), status: status.clone() },
            ..Default::default()
        };
        for (name, settings, status) in buttons() {
            orbit::qm_scene(&format!("{name}-sheet-{tag}"), out, hd, &page(SpacePage::Buttons, &settings, &status), None, Some(Sheet::Tracking))?;
            if name != "b1235-buttons-listening" {
                orbit::qm_scene(&format!("{name}-cards-{tag}"), out, hd, &page(SpacePage::Cards, &settings, &status), None, Some(Sheet::Tracking))?;
            }
        }
    }
    Ok(())
}
