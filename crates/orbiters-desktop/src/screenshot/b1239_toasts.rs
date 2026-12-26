//! A toast said again while it shows (batch 1239), appended at the end of `scenarios`: a short one said three times, a long
//! one said twice, and two with the same words and a button each, which keep their own cards.
//! - `toast-again`: at rest;
//! - `toast-again-pulse`: as the short one is said for the third time.

use super::Scenario;
use orbiters_i18n::tr;
use orbiters_ui::toast::Kind;

const NAMES: [(&str, u32); 2] = [("toast-again", 130), ("toast-again-pulse", 82)];

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    for (name, frames) in NAMES {
        let snapshot = scenarios[0].snapshot.clone();
        scenarios.push(Scenario { name, page: super::Page::Home, snapshot, frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut crate::app::App, name: &str, frame: u32) {
    if !NAMES.iter().any(|(n, _)| *n == name) {
        return;
    }
    let toasts = app.toasts_mut();
    match frame {
        36 | 40 => {
            let said = orbiters_i18n::tr!("Recording ended early. Saved {seconds} s of video.", seconds = 18);
            toasts.push_action(ctx, Kind::Success, said, tr("Open folder"), || {});
        }
        44 | 56 => toasts.push(ctx, Kind::Success, tr("It is your background now. Its filter and blur are in Settings, Appearance.")),
        48 | 62 | 75 => toasts.push(ctx, Kind::Info, tr("Link copied")),
        _ => {}
    }
}
