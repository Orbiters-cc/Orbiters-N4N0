//! Batch 1234 screenshot scenes (appended to the end of `scenarios`):
//! - `b1234-select`, `b1234-select-late`: Select pressed on Social, Home a second and two later: at its top, the instance
//!   chosen lit in Where, then as it stays;
//! - `b1234-automation`: the Automation tab, each row with the picture of who it is about (two people, one, one switched off).

use super::{Page, Scenario};
use crate::app::App;

const SELECT: [(&str, u32); 2] = [("b1234-select", 110), ("b1234-select-late", 230)];
/// When Select is pressed.
const PRESSED: u32 = 45;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let like = |name: &str| scenarios.iter().find(|s| s.name == name).map(|s| s.snapshot.clone());
    let made = |name: &'static str, page: Page, snapshot: crate::state::Snapshot, frames: u32| Scenario { name, page, snapshot, frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None };
    let mut out = Vec::new();
    if let Some(home) = like("launcher-select-home") {
        out.extend(SELECT.map(|(name, frames)| made(name, Page::Social, home.clone(), frames)));
    }
    if let Some(automation) = like("b1215-automation") {
        out.push(made("b1234-automation", Page::Automation, automation, 110));
    }
    scenarios.extend(out);
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32, t: f64) {
    if SELECT.iter().any(|(name, _)| *name == sc.name) {
        super::launcher::stage(ctx, app, "launcher-select-home", f, sc.frames, t);
        if f == PRESSED {
            app.home_mut().launcher_mut().places.stand_in_brought();
        }
    } else if sc.name == "b1234-automation" && f == 0 {
        super::launcher::stand_in(ctx, app, (*sc.snapshot.launcher).clone());
    }
}
