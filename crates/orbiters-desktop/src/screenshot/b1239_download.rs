//! `--only gallery-download-start,gallery-download-middle,gallery-download-waiting,gallery-download-opening,gallery-download-failed,gallery-download-unknown`:
//! (and `gallery-download-tall`, its details beside a tall picture, where there is the least room): a 3D capture shared with the member on its way here, at each step a download goes through (made-up numbers).
//! `--only gallery-saving,gallery-saving-failed`: a picture of Orbiters being saved on this computer, and one that could not be.

use super::{Page, Scenario};
use orbiters_core::transfer::{Ended, Left, Motion, Reading};

const SAVING: [&str; 2] = ["gallery-saving", "gallery-saving-failed"];

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios.iter().find(|s| s.name == "gallery-owner").map(|s| s.snapshot.clone()).expect("gallery-owner");
    let windows = ["gallery-download-start", "gallery-download-middle", "gallery-download-waiting", "gallery-download-opening", "gallery-download-failed", "gallery-download-unknown", "gallery-download-tall"];
    for name in windows.into_iter().chain(SAVING) {
        scenarios.push(Scenario { name, page: Page::Sessions, snapshot: base.clone(), frames: 140, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(ctx: &egui::Context, gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if f == 70 && SAVING.contains(&name) {
        let reading = Reading { done: 3_400_000, total: Some(9_100_000), left: Some(Left::Seconds(10)), motion: Motion::Moving, shows: true };
        gallery.stage_saving(ctx, if name == "gallery-saving" { Ok(reading) } else { Err(Ended::Lost { kept: false }.into()) });
    }
}
