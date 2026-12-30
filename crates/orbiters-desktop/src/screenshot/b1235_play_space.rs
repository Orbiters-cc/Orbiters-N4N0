//! Batch 1235: the play space's buttons, in the window and on the headset's sheet (`--only b1235-space-sheet`). Made-up states only.

use super::{orbit, HomeShot, MenuPage, Page, Scenario};
use crate::overlay::orbit::panels::{Facts, Sheet, SpaceFacts, SpacePage};
use crate::vr_space::buttons::{Pads, Preset, Which};
use crate::vr_space::shaking::{Jumped, Shaken, Shaking};
use crate::vr_space::{Calibration, Other, SpaceStatus};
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

/// The calibration by shaking, and a jump put right.
fn shakes() -> Vec<(&'static str, VrSpaceSettings, SpaceStatus)> {
    let settings = VrSpaceSettings { drag: true, ..Default::default() };
    let trackers = |waist| vec![("waist".to_string(), waist), ("left_foot".to_string(), false), ("right_foot".to_string(), false)];
    let shaking = |s| SpaceStatus { calibration: Calibration::Shaking(s), ..Default::default() };
    let lined = SpaceStatus { calibration: Calibration::Lined { within_mm: 4 }, undo: true, ..Default::default() };
    let jumped = |cm| SpaceStatus { jumped: Some(Jumped { n: 1, cm }), ..lined.clone() };
    vec![
        ("b1235-shake-start", settings.clone(), SpaceStatus { calibration: Calibration::Ready, ..Default::default() }),
        ("b1235-shake-first", settings.clone(), shaking(Shaking { trackers: trackers(false), ..Default::default() })),
        ("b1235-shake-held", settings.clone(), shaking(Shaking { trackers: trackers(false), held: Some("waist".into()), done: 0.6, so_far_mm: Some(34), ..Default::default() })),
        ("b1235-shake-loose", settings.clone(), shaking(Shaking { trackers: trackers(false), held: Some("waist".into()), done: 0.3, loose: true, ..Default::default() })),
        ("b1235-shake-next", settings.clone(), shaking(Shaking { trackers: trackers(true), last: Some(Shaken::Good), within_mm: Some(9), ..Default::default() })),
        ("b1235-shake-lost", settings.clone(), shaking(Shaking { trackers: trackers(false), last: Some(Shaken::Lost), quick: true, ..Default::default() })),
        ("b1235-shake-lined", settings.clone(), lined.clone()),
        ("b1235-jumped", settings.clone(), SpaceStatus { moved: Some((1.4, 30.0)), ..jumped(Some(63)) }),
        ("b1235-adrift", settings.clone(), jumped(None)),
        ("b1235-other", settings.clone(), SpaceStatus { calibration: Calibration::OtherCalibrator, other: Other::On, ..Default::default() }),
        ("b1235-other-refused", settings.clone(), SpaceStatus { calibration: Calibration::OtherCalibrator, other: Other::Refused, ..Default::default() }),
        ("b1235-other-settling", settings.clone(), SpaceStatus { calibration: Calibration::Settling, other: Other::On, undo: true, ..Default::default() }),
        ("b1235-other-trying", settings.clone(), SpaceStatus { calibration: Calibration::Trying { within_mm: 6, kept: false }, other: Other::On, undo: true, ..Default::default() }),
        ("b1311-other-kept", settings.clone(), SpaceStatus { calibration: Calibration::Trying { within_mm: 6, kept: true }, other: Other::On, undo: true, ..Default::default() }),
        ("b1235-other-changing", settings.clone(), SpaceStatus { calibration: Calibration::OtherMoves, other: Other::On, ..Default::default() }),
        ("b1235-other-off", settings.clone(), SpaceStatus { other: Other::Off, ..lined.clone() }),
        ("b1235-other-waits", settings, SpaceStatus { other: Other::Waits, ..lined.clone() }),
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = scenarios.iter().find(|s| s.name == "home-tracking").map(|s| s.snapshot.clone()) else { return };
    for (name, settings, status) in buttons().into_iter().chain(shakes()) {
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
            space: SpaceFacts { page, settings: settings.clone(), status: status.clone(), ..Default::default() },
            ..Default::default()
        };
        for (name, settings, status) in buttons() {
            orbit::qm_scene(&format!("{name}-sheet-{tag}"), out, hd, &page(SpacePage::Buttons, &settings, &status), None, Some(Sheet::Tracking))?;
            if name != "b1235-buttons-listening" {
                orbit::qm_scene(&format!("{name}-cards-{tag}"), out, hd, &page(SpacePage::Cards, &settings, &status), None, Some(Sheet::Tracking))?;
            }
        }
        for (name, settings, status) in shakes() {
            orbit::qm_scene(&format!("{name}-sheet-{tag}"), out, hd, &page(SpacePage::Cards, &settings, &status), None, Some(Sheet::Tracking))?;
        }
    }
    Ok(())
}
