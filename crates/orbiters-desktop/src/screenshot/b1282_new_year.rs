//! Batch 1282, New Year's Day (`--only new-year`): its switches as an owner of Orbiters has them before the day, off and on, with Reduce motion,
//! and on the day itself; and Home with the fireworks over some backgrounds.

use super::{Page, Scenario};
use crate::app::App;
use orbiters_core::appearance::{Background, BackgroundStyle};

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut add = |name: &'static str, trial: bool, change: &dyn Fn(&mut orbiters_core::settings::Settings)| {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.new_year_trial = true;
        snapshot.settings.new_year.trial = trial;
        rests(&mut snapshot);
        change(&mut snapshot.settings);
        let page = if name.starts_with("new-year-settings") { Page::Settings } else { Page::Home };
        scenarios.push(Scenario { name, page, snapshot, frames: 260, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    };
    add("new-year-settings", false, &|_| {});
    add("new-year-settings-on", true, &|_| {});
    add("new-year-settings-still", true, &|s| s.reduce_motion = true);
    add("new-year-home", true, &|_| {});
    add("new-year-home-ascii", true, &|s| s.appearance.background_style = Some(BackgroundStyle::Ascii));
    add("new-year-home-pixels", true, &|s| (s.appearance.background, s.appearance.background_style) = (Background::AeroShards, Some(BackgroundStyle::PixelArt)));
    if let Some(picture) = super::appearance::sample_picture() {
        add("new-year-home-picture", true, &|s| (s.appearance.background, s.appearance.picture) = (Background::Picture, picture.clone()));
    }
}

/// `ORBITERS_SHOT_NEW_YEAR=<seconds>`: any scene on that day, the evening's show begun at that moment of it.
pub(super) fn over_any(scenarios: &mut [Scenario]) {
    let Some(at) = std::env::var("ORBITERS_SHOT_NEW_YEAR").ok().and_then(|v| v.parse().ok()) else { return };
    orbiters_ui::background::begin_at(at);
    for s in scenarios {
        s.snapshot.new_year_trial = true;
        s.snapshot.settings.new_year.trial = true;
        rests(&mut s.snapshot);
    }
}

/// No game runs beside the window: backgrounds stand still for one, and fireworks end.
fn rests(snapshot: &mut crate::state::Snapshot) {
    snapshot.vrchat.running = false;
    snapshot.steamvr.running = false;
}

/// The settings open on the day's card.
pub(super) fn stage(app: &mut App, name: &str, f: u32, t: f64) {
    if name.starts_with("new-year-settings") && f == 10 {
        app.open_settings("appearance.new-year", t);
        app.settings_mut().quietly();
    }
}
