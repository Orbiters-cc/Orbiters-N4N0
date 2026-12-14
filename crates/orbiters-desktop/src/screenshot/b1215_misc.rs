//! Batch 1215 (appended to the scenario list):
//! - `b1215-settings-db-backup`: Settings › Capture & storage › Database backup with a history store and three backups made
//!   in the run's private folders (never this computer's): the last one's date, the space a new one needs, the list;
//! - `gallery-b1215-size-large` / `gallery-b1215-size-small`: Photos & captures with its card size slider beside the layout
//!   picker, the cards larger (Masonry) and smaller (Rows) than the layout's own;
//! - `b1215-sidebar-dev`: the left pane against the development environment: "dev mode" beside the name, and Orbiters on
//!   Discord over the version line.
//!
//! The 3D worlds panel's "Not visited yet" filter and the Visited / Seen labels are with the panel's own pictures
//! (`--only worlds-overlay`: `panel-b1215-*.png`).

use super::{Page, Scenario};
use orbiters_core::settings::GalleryLayout;

pub(super) const NAMES: [&str; 4] = ["b1215-settings-db-backup", "gallery-b1215-size-large", "gallery-b1215-size-small", "b1215-sidebar-dev"];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 170, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    scenarios.push(scene(NAMES[0], Page::Settings, base.clone()));
    scenarios.push(scene(NAMES[1], Page::Sessions, base.clone()));
    scenarios.push(scene(NAMES[2], Page::Sessions, base.clone()));
    let mut dev = base;
    dev.settings.development = true;
    dev.account.development = true;
    scenarios.push(scene(NAMES[3], Page::Home, dev));
}

/// Before the first frame: a history store with a few rows, and three backups of it, in the run's private folders.
pub(super) fn prepare(name: &str) {
    if name != NAMES[0] {
        return;
    }
    use orbiters_core::{history_backup as backup, history_store as hs};
    let social = backup::social_dir();
    let root = backup::default_dir();
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&social);
    let store = social.join("history-b1215shot.sqlite3");
    let Ok(conn) = hs::open(&store) else { return };
    for (i, world) in ["wrld_a", "wrld_b", "wrld_c"].iter().enumerate() {
        let _ = hs::mark_seen(&conn, world, 1_797_000_000 + i as i64);
    }
    drop(conn);
    let stores = backup::stores(&social);
    // 12, 13 and 14 December 2026, evenings: fixed, so the pictures do not change from one run to the next.
    for at in [1_797_105_600i64, 1_797_193_800, 1_797_282_000] {
        let offset = orbiters_core::presence_history::local_utc_offset_secs(at);
        let Ok(t) = time::OffsetDateTime::from_unix_timestamp(at) else { continue };
        let _ = backup::create(&stores, &root, t.to_offset(time::UtcOffset::from_whole_seconds(offset).unwrap_or(time::UtcOffset::UTC)));
    }
}

/// What each Photos & captures scenario does on frame `f` (after the gallery's own staging).
pub(super) fn stage_gallery(gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    let (layout, size) = match name {
        "gallery-b1215-size-large" => (GalleryLayout::Masonry, 1.5),
        "gallery-b1215-size-small" => (GalleryLayout::Rows, 0.7),
        _ => return,
    };
    if f == 0 || f == 45 {
        gallery.stage_extra(super::gallery_layouts::entries(&orbiters_core::paths::stand_ins().join("gallery-fixture")));
        gallery.stage_layout(layout);
        gallery.stage_card_size(size);
    }
}
