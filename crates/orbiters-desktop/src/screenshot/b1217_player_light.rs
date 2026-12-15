//! Batch 1217 V5-V7 (appended to the scenario list): Settings > N4N0 > Hand player's two light switches.
//! - `b1217-player-light`: as they come (Light the room off, Match the light around on);
//! - `b1217-player-light-no-light`: Light the room on, the avatar's N4N0 has the hand player but no Light option;
//! - `b1217-player-light-strength`: Light the room on, its Light strength slider at 140 %;
//! - `b1217-player-light-strength-off`: the same slider at zero, said Off (the light goes out);
//! - `b1217-player-light-lamp`: Light the room on while N4N0's light is turned on by hand (it keeps its own colour; the
//!   strength slider waits, greyed).

use super::{Page, Scenario};
use crate::app::App;

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Settings, snapshot, frames: 90, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios.iter().find(|s| s.name == "n4n0-bot-hidden").unwrap_or(&scenarios[0]).snapshot.clone();
    base.settings.n4n0.enabled = true;
    base.n4n0.player = true;
    base.n4n0.avatar_read = true;
    base.n4n0.player_light = true;
    base.n4n0.light = Some(crate::state::N4n0Light { on: false, color: 1, level: 0.6 });
    scenarios.push(scene("b1217-player-light", base.clone()));
    let mut none = base.clone();
    none.settings.n4n0.player_room_light = true;
    none.n4n0.player_light = false;
    scenarios.push(scene("b1217-player-light-production", none.clone()));
    none.n4n0.light = None;
    scenarios.push(scene("b1217-player-light-no-light", none));
    let mut quiet = base.clone();
    quiet.vrchat.running = true;
    quiet.osc.enabled = true;
    quiet.osc.receiving = false;
    scenarios.push(scene("player-no-osc", quiet));
    let mut strong = base.clone();
    strong.settings.n4n0.player_room_light = true;
    strong.settings.n4n0.player_light_strength = 140;
    scenarios.push(scene("b1217-player-light-strength", strong.clone()));
    strong.settings.n4n0.player_light_strength = 0;
    scenarios.push(scene("b1217-player-light-strength-off", strong));
    let mut lamp = base;
    lamp.settings.n4n0.player_room_light = true;
    lamp.n4n0.light = Some(crate::state::N4n0Light { on: true, color: 1, level: 0.6 });
    scenarios.push(scene("b1217-player-light-lamp", lamp));
}

/// Each scene on the Hand player card, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if name == "player-no-osc" {
        app.open_settings("n4n0.menu-try", now);
        app.settings_mut().quietly();
        return true;
    }
    if !name.starts_with("b1217-player-light") {
        return false;
    }
    app.open_settings("n4n0.player-room-light", now);
    app.settings_mut().quietly();
    true
}
