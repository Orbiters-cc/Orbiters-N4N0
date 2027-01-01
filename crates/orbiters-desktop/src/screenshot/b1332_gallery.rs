//! Batch 1332, after the owner's round in the headset. `--only b1332-gallery`: the menus' gallery with several pictures of one world, each on its own, and Share on a
//! photo, a 3D picture and a recording, pointed at and opened, in a headset (`b1332-gallery-headset-*`) and on a screen (`b1332-gallery-screen-*`), and the longest words.
//! Made-up names and stand-in pictures only.

use super::orbit::qm_scene_pointed;
use crate::overlay::orbit::panels::{self, Action, Facts, Gallery, Recent, RecentKind, Sheet, TileAct};
use egui::vec2;
use orbiters_i18n::{tr, Language};
use std::path::{Path, PathBuf};

/// Newest first, as it is: four of them of one world.
fn gallery() -> Gallery {
    [
        ("Sky Dream", RecentKind::Picture, "2 min"),
        ("Sky Dream", RecentKind::Capture, "4 min"),
        ("Sky Dream", RecentKind::NoView, "9 min"),
        ("After The Rain", RecentKind::Picture, "1 h"),
        ("Sky Dream", RecentKind::Picture, "3 h"),
        ("Palm Bay", RecentKind::Video, "5 h"),
        ("After The Rain", RecentKind::Capture, "1 d"),
        ("Palm Bay", RecentKind::Picture, "1 d"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (title, kind, state))| Recent { dir: PathBuf::from(format!("{i}")), title: (*title).into(), state: (*state).into(), kind: *kind, ..Default::default() })
    .collect()
}

pub(super) fn shots(out: &Path) -> anyhow::Result<()> {
    let hd = vec2(1280.0, 720.0);
    let page = |name: &str, facts: &Facts, pointed: Option<Action>| -> anyhow::Result<()> {
        let at = pointed.and_then(|a| panels::sheet_items(Sheet::Pictures, facts).iter().position(|i| i.action == a));
        anyhow::ensure!(pointed.is_none() || at.is_some(), "{name}: {pointed:?} is not on the page");
        qm_scene_pointed(name, out, hd, &Facts { pointed, ..facts.clone() }, None, Some(Sheet::Pictures), at)
    };
    for desktop in [false, true] {
        let on = if desktop { "screen" } else { "headset" };
        let all = Facts { desktop, vr_close: !desktop, n4n0: true, recent: gallery(), sheet: Some(Sheet::Pictures), sheet_title: "Media".into(), ..Default::default() };
        let at = |n: usize| Facts { gallery_pointed: Some(n), ..all.clone() };
        page(&format!("b1332-gallery-{on}-all"), &all, None)?;
        page(&format!("b1332-gallery-{on}-photo"), &at(0), Some(Action::Tile(0, TileAct::Share)))?;
        page(&format!("b1332-gallery-{on}-3d"), &at(1), Some(Action::Tile(1, TileAct::Share)))?;
        page(&format!("b1332-gallery-{on}-recording"), &at(2), Some(Action::Tile(2, TileAct::Share)))?;
        page(&format!("b1332-gallery-{on}-opened-photo"), &Facts { opened: Some(0), ..all.clone() }, Some(Action::ShareOpened))?;
        page(&format!("b1332-gallery-{on}-opened-recording"), &Facts { opened: Some(2), ..all.clone() }, Some(Action::ShareOpened))?;
        for language in [Language::De, Language::Ru, Language::Ja] {
            orbiters_i18n::in_language(language, || {
                let tag = language.tag();
                let said = Facts { sheet_title: tr("Media").into(), ..at(0) };
                page(&format!("b1332-gallery-{on}-photo-{tag}"), &said, Some(Action::Tile(0, TileAct::Share)))?;
                page(&format!("b1332-gallery-{on}-opened-photo-{tag}"), &Facts { opened: Some(0), gallery_pointed: None, ..said }, Some(Action::ShareOpened))
            })?;
        }
    }
    Ok(())
}
