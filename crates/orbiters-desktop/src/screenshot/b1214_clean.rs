//! Batch 1214, Quick clean in the desktop window (appended to the scenario list):
//! - `b1214-title-clean-in-world`: the title bar's Free space amount and its popup while VRChat runs: VRChat's downloads counted in the
//!   amount, each of its rows with its size and "Waits for VRChat to close";
//! - `b1214-home-cleaning`: Home's Quick clean dialog while it cleans: what it freed so far, of what it set out to free, on its bar.

use super::{Page, Scenario};
use crate::parts::quick_clean::State as CleanState;

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 110, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut in_world = base.clone();
    in_world.quick_clean = super::ui_window::sample_clean_status();
    in_world.quick_clean.vrchat_running = true;
    scenarios.push(scene("b1214-title-clean-in-world", Page::Settings, in_world));
    let mut cleaning = base;
    cleaning.quick_clean = super::ui_window::sample_clean_status();
    cleaning.quick_clean.state = CleanState::Cleaning;
    cleaning.quick_clean.to_free = 2_160_000_000;
    cleaning.quick_clean.freed = 870_000_000;
    scenarios.push(scene("b1214-home-cleaning", Page::Home, cleaning));
    // Review fixes (b1214/fix-clean): Move with how many of VRChat's pictures a press moves, as the look found them (C3).
    let mut moving = scenarios[0].snapshot.clone();
    moving.settings.picture_folders = vec![std::path::PathBuf::from("D:/Photos/VRChat archive")];
    moving.picture_move = crate::parts::move_pictures::Status { source: Some(std::path::PathBuf::from("C:/Users/Alex/Pictures")), ready: Some(37), ..Default::default() };
    scenarios.push(scene("b1214-fix-home-move", Page::Home, moving));
}

pub(super) fn stage_app(ctx: &egui::Context, name: &str, f: u32) {
    if name == "b1214-title-clean-in-world" && f == 45 {
        crate::pages::vrchat_cache_card::open_title_popup(ctx);
    }
    if name == "b1214-home-cleaning" && f == 45 {
        crate::pages::vrchat_cache_card::open(ctx, false);
    }
    if name == "b1214-fix-home-move" && f == 45 {
        crate::pages::vrchat_cache_card::open(ctx, true);
    }
}
