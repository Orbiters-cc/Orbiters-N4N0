//! Batch 1222 desktop-ux-trim screenshot scenes (appended at the end of `scenarios`):
//! - `b1222-desktop-notify`: three of the desktop's cards in their corner, over a dark desktop (drawn by `b1310_popup`);
//! - `b1222-video-trim`: Video viewer with the Trim panel open (no crop) showing the updated fast lossless copy.

use super::{Page, Scenario};

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for (name, page, frames) in [
        ("b1222-desktop-notify", Page::Home, 40),
        ("b1222-video-trim", Page::Sessions, 110),
    ] {
        scenarios.push(Scenario {
            name,
            page,
            snapshot: base.clone(),
            frames,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

pub(super) fn stage_gallery(ctx: &egui::Context, gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if name == "b1222-video-trim" && f == 70 {
        gallery.stage_video_viewer(ctx, true, orbiters_core::video::FramingGuide::None);
    }
}
