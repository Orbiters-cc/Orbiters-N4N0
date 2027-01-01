//! Batch 1332, after the owner's round in the headset. `--only b1332-gallery`: the menus' gallery with several pictures of one world, each on its own, and Share on every
//! tile but a video's: at rest, scrolled, pointed at on a photo, a 3D picture and a recording, and on the opened ones, in a headset (`b1332-gallery-headset-*`) and on a screen (`b1332-gallery-screen-*`), and the longest words.
//! `--only b1332-free-space`: Free space as a widget of All tools, in one cell and in two, with an amount and with nothing to free, pointed at, in a headset and on a
//! screen; All tools as it comes and a page with nothing of it over its corner; its page; and the list to add from.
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
        ("After The Rain, Before The Long Night", RecentKind::Picture, "1 h"),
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
        page(&format!("b1332-gallery-{on}-scrolled"), &Facts { gallery_scroll: 30.0, ..all.clone() }, None)?;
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

pub(super) fn free_space_shots(out: &Path) -> anyhow::Result<()> {
    use super::b1314_home::{rich, tools, widget};
    let hd = vec2(1280.0, 720.0);
    let scene = |name: &str, facts: &Facts, sheet: Sheet, pointed: Option<Action>| -> anyhow::Result<()> {
        let at = pointed.and_then(|a| panels::sheet_items(sheet, facts).iter().position(|i| i.action == a));
        anyhow::ensure!(pointed.is_none() || at.is_some(), "{name}: {pointed:?} is not on the page");
        qm_scene_pointed(name, out, hd, &Facts { pointed, ..facts.clone() }, None, Some(sheet), at)
    };
    let corner = panels::Corner { cpu_percent: Some(3.0), gpu_percent: Some(4.0), ..Default::default() };
    for desktop in [false, true] {
        let on = if desktop { "screen" } else { "headset" };
        let with = |wide: bool, bytes: u64| {
            let mut page = rich();
            // In the clock's place, two cells wide, or in Fast walk's.
            let (kind, size) = if wide { ("clock", (2, 1)) } else { ("walk", (1, 1)) };
            let at = page.iter().position(|w| w.kind == kind).expect("it is there");
            page[at] = widget("free-space", "", size);
            Facts { desktop, vr_close: !desktop, free_space_bytes: bytes, corner: corner.clone(), ..tools(Sheet::All, page, true) }
        };
        scene(&format!("b1332-free-space-{on}-wide"), &with(true, 11_600_000_000), Sheet::All, Some(Action::FreeSpace))?;
        scene(&format!("b1332-free-space-{on}-small"), &with(false, 11_600_000_000), Sheet::All, None)?;
        scene(&format!("b1332-free-space-{on}-nothing"), &with(true, 0), Sheet::All, None)?;
        scene(&format!("b1332-free-space-{on}-nothing-small"), &with(false, 0), Sheet::All, None)?;
        scene(&format!("b1332-free-space-{on}-usual"), &Facts { widgets: None, hero_capture_names: vec![super::b1314_home::PICTURES.into()], ..with(true, 11_600_000_000) }, Sheet::All, None)?;
        let media = Facts { desktop, vr_close: !desktop, n4n0: true, free_space_bytes: 11_600_000_000, recent: gallery(), sheet: Some(Sheet::Pictures), sheet_title: "Media".into(), corner: corner.clone(), ..Default::default() };
        scene(&format!("b1332-free-space-{on}-media"), &media, Sheet::Pictures, None)?;
        for language in [Language::De, Language::Ru, Language::Ja] {
            orbiters_i18n::in_language(language, || {
                scene(&format!("b1332-free-space-{on}-wide-{}", language.tag()), &with(true, 11_600_000_000), Sheet::All, None)?;
                scene(&format!("b1332-free-space-{on}-small-{}", language.tag()), &with(false, 11_600_000_000), Sheet::All, None)
            })?;
        }
    }
    Ok(())
}
