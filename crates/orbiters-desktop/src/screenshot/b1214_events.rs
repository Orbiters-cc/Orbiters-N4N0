//! Batch 1214, items 18-19 (appended to the scenario list): Create event, from Events and from a group's page, on made-up
//! communities (nothing is asked of Orbiters, nothing is sent).
//! - `events-create-button`: Create event left of Search events;
//! - `events-create-form`: the form filled in, a world chosen among those found;
//! - `events-create-form-errors`: Publish pressed on an empty form, each problem at its field;
//! - `events-create-form-more`: two more steps, Auto Invites, the Discord announcement and VRChat's instance open;
//! - `events-create-confirm`: Publish's question, what is posted where;
//! - `events-create-saved`: the draft saved;
//! - `events-create-refused`: what the server said, in its words;
//! - `events-create-preview-vrchat`: the form filled in, its live preview on VRChat's side (the calendar card);
//! - `groups-create-event`: Create event at the end of the group's name row;
//! - `groups-create-event-form`: the form from the group's page, that group chosen.
//!
//! The forms are tall: render them with `--height 2400` to see every section at once.

use super::{App, Scenario};
use crate::pages::event_create::{Creator, Outcome};
use orbiters_core::event_form::{Channel, Channels, Communities, Community, DiscordRole, GroupRole, Saved, Section, World};
use serde_json::json;

const EVENTS: [&str; 8] = ["events-create-button", "events-create-form", "events-create-form-errors", "events-create-form-more", "events-create-confirm", "events-create-saved", "events-create-refused", "events-create-preview-vrchat"];
const GROUPS: [&str; 2] = ["groups-create-event", "groups-create-event-form"];

fn scene(name: &'static str, from: &Scenario, frames: u32) -> Scenario {
    Scenario { name, page: from.page, snapshot: from.snapshot.clone(), frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(events) = scenarios.iter().position(|s| s.name == "events") else { return };
    for name in EVENTS {
        let sc = scene(name, &scenarios[events], if name == "events-create-button" { 140 } else { 150 });
        scenarios.push(sc);
    }
    let Some(look) = scenarios.iter().position(|s| s.name == "groups-look") else { return };
    for name in GROUPS {
        let sc = scene(name, &scenarios[look], 150);
        scenarios.push(sc);
    }
}

pub(super) fn communities() -> Communities {
    let c = |id: &str, provider: &str, target: &str, name: &str, roles: Vec<GroupRole>| Community { id: id.into(), provider: provider.into(), target_id: target.into(), name: name.into(), icon_url: None, roles };
    let role = |id: &str, name: &str| GroupRole { id: id.into(), name: name.into() };
    Communities {
        items: vec![
            c("00000000-0000-4000-8000-0000000000d1", "discord", "100000000000000001", "Made-up Makers Lounge", vec![]),
            c("00000000-0000-4000-8000-0000000000c1", "vrchat", super::groups::G1, "Made-up Makers", vec![role("grol_staff", "Staff"), role("grol_artist", "Artists"), role("grol_regular", "Regulars")]),
            c("00000000-0000-4000-8000-0000000000c2", "vrchat", "grp_00000000-0000-4000-8000-00000000a0ff", "Night Owls Club", vec![]),
        ],
    }
}

fn worlds() -> Vec<World> {
    [("wrld_00000000-0000-4000-8000-0000000000w1", "Moonlit Gallery", "Made-up Builder"), ("wrld_00000000-0000-4000-8000-0000000000w2", "Club Orbit", "Night Owl"), ("wrld_00000000-0000-4000-8000-0000000000w3", "Harbour Lights", "Sea Glass"), ("wrld_00000000-0000-4000-8000-0000000000w4", "The Little Cinema", "Reel Maker"), ("wrld_00000000-0000-4000-8000-0000000000w5", "Rooftop Garden", "Green Thumb"), ("wrld_00000000-0000-4000-8000-0000000000w6", "Pixel Arcade", "Retro Fan")]
        .into_iter()
        .map(|(id, name, author)| World { id: id.into(), name: name.into(), author_name: author.into(), image_url: String::new() })
        .collect()
}

pub(super) fn channels() -> Channels {
    Channels {
        items: vec![Channel { id: "100000000000000011".into(), name: "announcements".into() }, Channel { id: "100000000000000012".into(), name: "events".into() }, Channel { id: "100000000000000013".into(), name: "invites".into() }],
        roles: vec![DiscordRole { id: "100000000000000021".into(), name: "Event pings".into(), color: None }, DiscordRole { id: "100000000000000022".into(), name: "Members".into(), color: None }],
        bot: None,
    }
}

fn fill(c: &mut Creator) {
    c.form.set("title", json!("Friday Night Photo Walk"));
    c.form.set("description", json!("A slow walk through three worlds with cameras out. Bring a friend, we share the best shots at the end."));
    c.form.set("longDescription", json!("Meet at the spawn. We stay together and stop at every lookout.\n\nThe best pictures go to the group's gallery."));
    c.form.set("worldId", json!("wrld_00000000-0000-4000-8000-0000000000w1"));
}

pub(super) fn prepare(c: &mut Creator, name: &str) {
    c.stage(worlds(), Some(channels()));
    match name {
        "events-create-form-errors" => {
            c.form.set("worldId", json!(""));
            c.stage_attempted();
        }
        "events-create-form-more" => {
            fill(c);
            c.form.add_step("00000000-0000-4000-8000-0000000005e2".into());
            c.form.add_step("00000000-0000-4000-8000-0000000005e3".into());
            c.form.set_step("00000000-0000-4000-8000-0000000005e2", "title", json!("Harbour at dusk"));
            c.form.set_step("00000000-0000-4000-8000-0000000005e2", "worldId", json!("wrld_00000000-0000-4000-8000-0000000000w3"));
            c.form.set_first_step_title("Gallery warm-up");
            c.form.set_invites(true);
            c.form.set_invite("channelId", json!("100000000000000013"));
            c.form.toggle_announcement(true);
            c.form.set_announcement("channelId", json!("100000000000000011"));
            c.form.set_announcement("message", json!("Cameras ready: Friday's photo walk starts at the Moonlit Gallery."));
            c.form.set_announcement("mentionRoleIds", json!(["100000000000000021"]));
            c.stage_open(Section::Discord);
            c.stage_open(Section::Vrchat);
        }
        "events-create-confirm" => {
            fill(c);
            c.stage_confirm();
        }
        "events-create-saved" => {
            fill(c);
            c.stage_outcome(Some(Outcome::Draft(Saved { id: "00000000-0000-4000-8000-00000000e001".into(), status: "draft".into(), revision: 1 })), None);
        }
        "events-create-refused" => {
            fill(c);
            c.stage_outcome(None, Some("You can no longer create events for this VRChat group. Reconnect it in Community.".into()));
        }
        "events-create-preview-vrchat" => {
            fill(c);
            c.stage_vrchat_preview();
        }
        "events-create-form" | "groups-create-event-form" => fill(c),
        _ => {}
    }
}

pub(super) fn stage(app: &mut App, name: &str, f: u32) {
    let events = EVENTS.contains(&name);
    if !events && !GROUPS.contains(&name) {
        return;
    }
    let opens = !matches!(name, "events-create-button" | "groups-create-event");
    if events {
        let state = app.events_mut();
        if f == 1 {
            state.create_access.stage(communities());
        }
        if f == 60 && opens {
            state.stage_create = true;
        }
        if f == 62 {
            if let Some(c) = state.creator.as_mut() {
                prepare(c, name);
            }
        }
    } else {
        let state = app.home_mut().groups_mut();
        if f == 1 {
            state.create_access.stage(communities());
        }
        if f == 60 && opens {
            state.stage_create = true;
        }
        if f == 62 {
            if let Some(c) = state.creator.as_mut() {
                prepare(c, name);
            }
        }
    }
}
