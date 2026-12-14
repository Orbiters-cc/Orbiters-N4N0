//! Batch 1215, events (appended to the scenario list), on made-up groups and events (nothing is asked of VRChat):
//! - `events-live-instances`: a group's event under way, its window listing the group's live instances (a Group+ one with a
//!   friend inside, a public one, a members-only one), VRChat not started: Select for launch;
//! - `events-live-invite`: the same while VRChat runs: Invite me, one pressed and sent;
//! - `events-join-now`: the Events tab's "Join now" filter on: only the event with an instance open to the person;
//! - `events-join-now-signed-out`: the same filter signed out of VRChat: it asks for the sign-in, nothing is counted;
//! - `events-create-corner`: Create event's form with its live preview, whose top right corner is rounded (render with
//!   `--scale 2` to look at it closely).
//!
//! Home's invite card with its age: `launcher-where-invite-age` (launcher.rs, five minutes old) and `launcher-where` (just now).

use super::{App, Scenario};
use crate::pages::Page;
use orbiters_core::launcher::{Game, LaunchMode, Presence};

pub(super) const LIVE: [&str; 5] = ["events-live-instances", "events-live-invite", "events-join-now", "events-create-corner", "events-join-now-signed-out"];

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(events) = scenarios.iter().position(|s| s.name == "events") else { return };
    for name in LIVE {
        let mut snapshot = scenarios[events].snapshot.clone();
        if !matches!(name, "events-create-corner" | "events-join-now-signed-out") {
            snapshot.vrchat_login = crate::controller::vrchat_login::Status {
                allowed: true,
                user: Some(orbiters_core::vrchat_api::User { id: "usr_00000000-0000-4000-8000-000000000000".into(), display_name: "Sample Me".into(), ..Default::default() }),
                // Verified for the made-up member the scene's service stands in as (`vrchat_kept::member`): a sign-in
                // verified for nobody is not shown to the pages.
                verified_for: Some(orbiters_core::launcher::VerifiedFor {
                    epoch: 1,
                    member: "00000000000000000000000000000b29".into(),
                    user: Some("usr_00000000-0000-4000-8000-000000000000".into()),
                }),
                ..Default::default()
            };
            let mut list = super::launcher::data("launcher-where");
            // A friend in the event's Group+ instance (it lets the person in).
            if let Some(f) = list.friends.first_mut() {
                f.presence = Presence::InGame;
                f.whereabouts = orbiters_core::launcher_feed::whereabouts(&format!(
                    "wrld_00000000-0000-4000-8000-000000001215:31415~group({})~groupAccessType(plus)~region(eu)",
                    crate::pages::events::LIVE_GROUP
                ));
            }
            list.game = if name == "events-live-invite" { Game::Running(LaunchMode::Desktop) } else { Game::NotRunning };
            *snapshot.launcher = list;
        }
        scenarios.push(Scenario { name, page: Page::Events, snapshot, frames: 150, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !LIVE.contains(&name) {
        return;
    }
    if name == "events-create-corner" {
        // Create event's own staging (batch 1214), the form filled in.
        super::b1214_events::stage(app, "events-create-form", f);
        return;
    }
    let state = app.events_mut();
    if f == 1 {
        state.stage_live(name.starts_with("events-join-now"));
    }
    if f == 60 && !name.starts_with("events-join-now") {
        let n = state.index_of("vrchat-cal_live1").unwrap_or(0);
        state.open_card(ctx, n, &[], false, false);
    }
    if f == 62 && name == "events-live-invite" {
        state.stage_live_press("27182~group(grp_00000000-0000-4000-8000-0000000a1215)~groupAccessType(public)~region(us)", Some(Ok(orbiters_i18n::tr("Invite sent: look at your VRChat notifications").to_string())));
    }
}
