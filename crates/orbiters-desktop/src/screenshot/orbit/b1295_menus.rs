//! `--only b1295-menus`: the row under our own Quick Menu with the VR settings in it, on Home's neighbours: All tools without their tile, the VR
//! settings with the two ways of calibrating at each of their states, and what "Calibrate trackers" opens. In English and German.

use super::b1264_menus::{quick_menu_with, wheel};
use super::*;
use crate::overlay::orbit::before::{Page, Pick, Shown, Worn};
use crate::overlay::orbit::panels::{Sheet, SpaceFacts, SpacePage};
use crate::vr_space::{Advice, Calibration, SpaceStatus};

pub fn shots(out: &Path) -> anyhow::Result<()> {
    let worn = Worn { avatar: true, mirror: false, trackers: true, calibrating: false };
    let facts = |worn: Worn, ways: bool, sheet: Sheet, title: &str| Facts {
        before: Some(Shown { worn, page: Page::First, lit: None, row: true, ways }),
        recent: recent(),
        n4n0: true,
        vr_close: true,
        can_states: true,
        sheet: Some(sheet),
        sheet_title: title.into(),
        ..Default::default()
    };
    let space = |calibration: Calibration, page: SpacePage| {
        let undo = matches!(calibration, Calibration::Lined { .. });
        let status = SpaceStatus { calibration, undo, ..Default::default() };
        Facts { space: SpaceFacts { status, page, ..Default::default() }, ..facts(worn, true, Sheet::Tracking, crate::vr_space::TITLE) }
    };
    for language in [orbiters_i18n::Language::En, orbiters_i18n::Language::De] {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            let tag = language.tag();
            let all = |worn, ways| facts(worn, ways, Sheet::All, "All tools");
            let of = |pick: Option<Pick>, facts: &Facts| pick.and_then(|pick| facts.before.as_ref().and_then(|b| b.row().iter().position(|p| *p == pick)));
            for (name, facts, pointed) in [
                ("all-tools", all(worn, true), Some(Pick::VrSettings)),
                ("all-tools-mirror-on", all(Worn { mirror: true, ..worn }, true), None),
                ("all-tools-one-system", all(worn, false), None),
                ("all-tools-no-trackers", Facts { can_states: false, ..all(Worn::default(), false) }, None),
                ("choice", space(Calibration::Ready, SpacePage::Ways), None),
                ("choice-lined", space(Calibration::Lined { within_mm: 4 }, SpacePage::Ways), None),
                ("ready", space(Calibration::Ready, SpacePage::Cards), None),
                ("eight-looking", space(Calibration::Looking, SpacePage::Cards), None),
                ("eight-measuring", space(Calibration::Measuring { done: 0.62, within_mm: Some(9), advice: Advice::Slower }, SpacePage::Cards), None),
                ("shaking", space(Calibration::Shaking(Default::default()), SpacePage::Cards), None),
                ("lined", space(Calibration::Lined { within_mm: 4 }, SpacePage::Cards), None),
                ("failed", space(Calibration::Failed, SpacePage::Cards), None),
            ] {
                quick_menu_with(out, &format!("b1295-{name}-{tag}"), &facts, 0, of(pointed, &facts), None)?;
            }
            // No avatar worn here: nothing to mirror and nothing to line up, the rest as ever.
            for (name, worn, page) in [("wheel-no-avatar", Worn::default(), Page::First), ("wheel-avatar", worn, Page::First)] {
                let facts = Facts { before: Some(Shown { worn, page, lit: None, row: false, ways: false }), recent: recent(), n4n0: true, vr_close: true, ..Default::default() };
                wheel(out, &format!("b1295-{name}-{tag}"), &facts, true, None)?;
            }
            let right = Facts { wing_on_the_left: true, ..all(worn, true) };
            quick_menu_with(out, &format!("b1295-all-tools-right-{tag}"), &right, 1, None, None)
        })?;
    }
    Ok(())
}
