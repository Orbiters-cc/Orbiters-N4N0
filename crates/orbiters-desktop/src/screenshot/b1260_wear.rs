//! `b1260-wear-*` scenes (batch 1260): nobody signed in to VRChat here while it plays, so that an avatar is put on over OSC alone: under
//! Home's Wearing, and in Public Avatars, why VRChat did not switch (its OSC off, known to be on, not known). Made-up avatars only.

use super::{b1252_home, public_avatars, Page, Scenario};
use crate::app::App;
use crate::controller::public_avatars::{Equip, EquipState, Why};
use crate::osc_off::OscOff;

const HOME: [&str; 3] = ["b1260-wear-osc-off", "b1260-wear-not-followed", "b1260-wear-not-known"];
const PUBLIC: [&str; 4] = ["b1260-wear-public", "b1260-wear-public-osc-off", "b1260-wear-public-not-followed", "b1260-wear-public-not-known"];

fn why(name: &str) -> Option<Why> {
    match name.trim_start_matches("b1260-wear-").trim_start_matches("public-") {
        "osc-off" => Some(Why::OscOff(OscOff::Vrchat)),
        "not-followed" => Some(Why::NotFollowedByOsc { heard: true, sign_in: true }),
        "not-known" => Some(Why::NotFollowedByOsc { heard: false, sign_in: true }),
        _ => None,
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    if HOME.contains(&name) {
        b1252_home::wearing(ctx, app, why(name));
    } else if PUBLIC.contains(&name) {
        public_avatars::stage_picked(ctx, app);
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut game = scenarios.iter().find(|s| s.name == "public-avatars-signed-out-picked").unwrap_or(&scenarios[0]).snapshot.clone();
    game.vrchat.running = true;
    game.n4n0.avatar_id = Some(b1252_home::id(0));
    for name in HOME.into_iter().chain(PUBLIC) {
        let mut snapshot = game.clone();
        snapshot.osc.vrchat_silent = name.ends_with("osc-off");
        if PUBLIC.contains(&name) {
            snapshot.public_avatars.equip = why(name).map(|why| Equip { id: public_avatars::picked_id(), name: "Paper Robot".into(), state: EquipState::Failed(why), serial: 1, previous: None, undo_of: None, account: None });
        }
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
