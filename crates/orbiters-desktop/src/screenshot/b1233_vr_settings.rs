//! Batch 1233: VR settings. In the window: All tools' tile, the page in the calibration's states, the space drag on and moved.
//! In the headset: the same on its sheet (`--only b1233-vr-sheet`). Made-up states only.

use super::{orbit, HomeShot, MenuPage, Page, Scenario};
use crate::overlay::orbit::panels::{Facts, Sheet, SpaceFacts, SpacePage};
use crate::vr_space::{Advice, Buttons, Calibration, Follow, SpaceStatus, Stuck};
use std::path::Path;

/// Asked for in the headset, they opened on the computer.
const BUTTONS: &str = "b1233-vr-buttons";
/// Pulled, and nothing moved.
const STUCK: &str = "b1233-vr-stuck";

const STATES: [(&str, Calibration, bool, bool); 18] = [
    ("b1233-vr-plain", Calibration::Absent, false, false),
    ("b1233-vr-plain-moved", Calibration::Absent, false, true),
    ("b1233-vr-start", Calibration::Ready, false, false),
    ("b1233-vr-looking", Calibration::Looking, false, false),
    ("b1233-vr-moving", Calibration::Measuring { done: 0.62, within_mm: Some(4), advice: Advice::GoOn }, false, false),
    ("b1233-vr-slower", Calibration::Measuring { done: 0.31, within_mm: Some(11), advice: Advice::Slower }, false, false),
    ("b1233-vr-done", Calibration::Lined { within_mm: 3 }, true, false),
    ("b1233-vr-lined", Calibration::Lined { within_mm: 3 }, true, true),
    ("b1233-vr-following", Calibration::Following(Follow::Steady { within_mm: 2 }), true, true),
    ("b1233-vr-slipped", Calibration::Following(Follow::Slipped), true, false),
    ("b1233-vr-none-fixed", Calibration::Following(Follow::NoneFixed), true, false),
    ("b1233-vr-restart", Calibration::Restart, false, false),
    ("b1233-vr-no-tracker", Calibration::NoTracker, false, false),
    ("b1233-vr-other", Calibration::OtherCalibrator, false, false),
    ("b1233-vr-failed", Calibration::Failed, false, false),
    (STUCK, Calibration::OneSystem, false, false),
    (BUTTONS, Calibration::Lined { within_mm: 3 }, true, false),
    ("b1233-vr-off", Calibration::SteamVrOff, false, false),
];

fn status(name: &str, calibration: &Calibration, undo: bool, moved: bool) -> SpaceStatus {
    SpaceStatus { calibration: calibration.clone(), undo, moved: moved.then_some((1.4, 30.0)), stuck: (name == STUCK).then_some(Stuck::Refused), buttons: (name == BUTTONS).then_some(Buttons::OnDesktop), ..Default::default() }
}

/// On, not used yet, in one state: what is said of the grip then.
fn drags(calibration: &Calibration, moved: bool) -> bool {
    moved || matches!(calibration, Calibration::Ready | Calibration::OneSystem)
}

fn follows(calibration: &Calibration) -> bool {
    matches!(calibration, Calibration::Following(_))
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = scenarios.iter().find(|s| s.name == "home-tracking").map(|s| s.snapshot.clone()) else { return };
    let mut scene = |name: &'static str, snapshot: crate::state::Snapshot, home: Option<HomeShot>| {
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home, library: None });
    };
    for (name, calibration, undo, moved) in &STATES {
        let mut snap = base.clone();
        snap.steamvr.running = *calibration != Calibration::SteamVrOff;
        snap.steamvr.overlay = snap.steamvr.running;
        snap.steamvr.space = status(name, calibration, *undo, *moved);
        snap.settings.vr_space.drag = drags(calibration, *moved);
        snap.settings.vr_space.follow = follows(calibration);
        scene(name, snap, Some(HomeShot { page: MenuPage::Tracking, samples: true }));
    }
    scene("b1233-vr-all-tools", base, None);
}

pub(super) fn sheets(out: &Path) -> anyhow::Result<()> {
    for (language, tag) in orbiters_i18n::Language::ALL.map(|l| (l, l.tag())) {
        orbiters_i18n::set_language(language);
        let page = |page, space| Facts {
            sheet: Some(Sheet::Tracking),
            sheet_title: crate::vr_space::TITLE.into(),
            tracking: Some((true, [0, 35, 78], String::new())),
            beside_wing: true,
            space: SpaceFacts { page, ..space },
            ..Default::default()
        };
        let hd = egui::vec2(1920.0, 1080.0);
        for (name, calibration, undo, moved) in &STATES {
            let settings = orbiters_core::settings::VrSpaceSettings { drag: drags(calibration, *moved), follow: follows(calibration), ..Default::default() };
            let space = SpaceFacts { status: status(name, calibration, *undo, *moved), settings, ..Default::default() };
            orbit::qm_scene(&format!("{name}-sheet-{tag}"), out, hd, &page(SpacePage::Cards, space), None, Some(Sheet::Tracking))?;
        }
        orbit::qm_scene(&format!("b1233-vr-strengths-sheet-{tag}"), out, hd, &page(SpacePage::Strengths, SpaceFacts::default()), None, Some(Sheet::Tracking))?;
        let all = Facts { sheet: Some(Sheet::All), sheet_title: "All tools".into(), can_light: true, can_states: true, beside_wing: true, ..Default::default() };
        orbit::qm_scene(&format!("b1233-vr-all-sheet-{tag}"), out, hd, &all, None, Some(Sheet::All))?;
    }
    Ok(())
}
