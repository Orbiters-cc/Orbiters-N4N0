//! `people-*` scenes (batch 1260, the people of the friends list): friends in one instance standing together (`people-list`), a row
//! pointed at with its note (`-note-mark`), the search that found words of a note and of a bio (`-search-note`, `-search-bio`), a
//! note being written (`-note`) and one VRChat refused (`-note-refused`), a profile with its note (`-profile`) and without one
//! (`-profile-add`), an instance of its history looked at inside it (`-visit`; `-visit-alone`: nothing known of who else was there),
//! and a world's page with the friends who are in it (`-world`, someone's profile over it: `-world-person`).
//! Made-up people, worlds and words only.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::world_detail::Fixture;
use egui::{pos2, vec2, Rect, TextureOptions};
use orbiters_core::friend_bios::Bios;
use orbiters_core::launcher::{InstanceAccess, LauncherState, Source, Whereabouts};
use orbiters_core::social::shared::Present;
use orbiters_core::vrchat_api::{WorldInstance, WorldInstances};

const NAMES: [&str; 26] = [
    "people-list",
    "people-note-mark",
    "people-search-note",
    "people-search-bio",
    "people-note",
    "people-note-refused",
    "people-profile",
    "people-profile-add",
    "people-visit",
    "people-visit-alone",
    "people-world",
    "people-world-person",
    "people-channel",
    "people-channel-typed",
    "people-channel-none",
    "people-explorer",
    "people-explorer-empty",
    "people-explorer-failed",
    "people-explorer-rank",
    "people-where",
    "people-where-hover",
    "people-sign-in",
    "people-sign-in-card",
    "people-sign-in-vrcx",
    "people-sign-in-code",
    "people-sign-in-qr",
];
const NOW: f64 = 1_795_000_000.0;

fn usr(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}

/// The made-up list with four friends in one instance (one of them a favourite), two favourites in another.
fn list() -> LauncherState {
    let mut data = super::launcher::data("launcher-list");
    data.source = Source::SignedIn { user_id: usr(0), name: "Sample Me".into() };
    let place = |data: &LauncherState, n: u32| match &data.friend(&usr(n)).unwrap().whereabouts {
        Whereabouts::World(p) => p.clone(),
        other => panic!("{other:?}"),
    };
    let mut rooftop = place(&data, 101);
    rooftop.instance_id = format!("48210~friends({})~region(us)", usr(101));
    rooftop.access = InstanceAccess::Friends;
    let lounge = place(&data, 100);
    for (n, at) in [(101, &rooftop), (106, &rooftop), (111, &rooftop), (116, &rooftop), (105, &lounge)] {
        data.friends.iter_mut().find(|f| f.id == usr(n)).unwrap().whereabouts = Whereabouts::World(at.clone());
    }
    for (n, note) in [(100, "Met at the harbour meetup, plays the violin. Ask about the lighthouse world!"), (106, "Knows everything about shaders"), (102, "The one with the lighthouse avatar")] {
        data.friends.iter_mut().find(|f| f.id == usr(n)).unwrap().note = note.into();
    }
    data
}

fn bios() -> Bios {
    [(1, "I draw foxes and build quiet worlds.\nCommissions open, DM me."), (104, "Slow mornings, long walks, and a lot of foxes.")].map(|(n, bio)| (usr(n), bio.to_string())).into()
}

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    let pointer = (name == "people-note-mark").then_some(pos2(1100.0, 708.0));
    Scenario { name, page: Page::Home, snapshot, frames: 130, open_detail: false, toasts: vec![], pointer, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut home = scenarios.iter().find(|s| s.name == "launcher-b1217-together").unwrap_or(&scenarios[0]).snapshot.clone();
    *home.launcher = list();
    let events = scenarios.iter().find(|s| s.name == "events").map(|s| s.snapshot.clone()).unwrap_or_else(|| home.clone());
    for name in NAMES {
        let mut sc = scene(name, home.clone());
        let what = name.strip_prefix("people-").unwrap_or_default();
        if what.starts_with("channel") {
            (sc.page, sc.snapshot, sc.frames) = (Page::Events, events.clone(), 220);
        }
        if what.starts_with("explorer") {
            sc.snapshot = super::with_explorer_points(&home, 62.5);
            if what == "explorer-rank" {
                // Made up: Orbiters does not say it yet.
                sc.snapshot.explorer.points.as_mut().unwrap().rank = Some(orbiters_core::explorer::Rank { place: 12, of: 340 });
            }
        }
        if what.starts_with("where") {
            let pin = |n: u32, name: &str| orbiters_core::settings::PinnedWorld { id: format!("wrld_00000000-0000-4000-8000-{:012}", 300 + n), name: name.into() };
            sc.snapshot.settings.home.worlds = vec![pin(3, "Movie Night Hall"), pin(1, "Lantern Garden")];
            sc.pointer = (what == "where-hover").then_some(pos2(600.0, 400.0));
        }
        if what.starts_with("sign-in") {
            sign_in(&mut sc.snapshot, what);
        }
        scenarios.push(sc);
    }
}

/// Signed in to Orbiters, nobody signed in to VRChat: nothing known of friends, or VRCX's copy of them (its sign-in offered), or
/// VRChat at its second step, or showing a QR code.
fn sign_in(snapshot: &mut crate::state::Snapshot, what: &str) {
    use crate::controller::vrchat_login::{QrLogin, QrState, Status};
    use orbiters_core::vrchat_api::TwoFactor;
    snapshot.account.state = crate::state::AccountState::SignedIn { username: "Desktop Tester".into() };
    // For the made-up member the scene's service stands in as (`vrchat_kept::member`).
    let verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: None });
    snapshot.vrchat_login = Status { allowed: true, verified_for, ..Default::default() };
    match what {
        "sign-in-vrcx" => {
            snapshot.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: NOW as i64 - 60, following: true, account: usr(0) };
            snapshot.launcher.possible = orbiters_core::launcher::Possible { play: true, ..Default::default() };
        }
        _ => *snapshot.launcher = super::launcher::data("launcher-where-signed-out"),
    }
    match what {
        "sign-in-code" => snapshot.vrchat_login.methods = vec![TwoFactor::Totp, TwoFactor::Recovery],
        "sign-in-qr" => snapshot.vrchat_login.qr = Some(QrLogin { state: QrState::Waiting { url: "https://vrchat.com/home/device?userCode=DEMO-QR00".into() }, expires_at: Some(272) }),
        _ => {}
    }
}

/// The control a scene presses on frame `f`, where it was drawn: the "Sign in" of Where, of the friends column's line or of the
/// profile card.
pub(super) fn press(ctx: &egui::Context, name: &str, f: u32) -> Option<egui::Pos2> {
    let what = name.strip_prefix("people-").filter(|w| w.starts_with("sign-in"))?;
    if f == 0 {
        orbiters_ui::widgets::watch_controls();
    }
    if f != 50 {
        return None;
    }
    let labels: &[&str] = if what == "sign-in-card" { &["Sign in to VRChat"] } else { &["Sign in", "Sign in to VRChat"] };
    let found = labels.iter().find_map(|l| orbiters_ui::widgets::control(ctx, orbiters_i18n::tr(l)));
    if found.is_none() {
        eprintln!("{name}: no sign-in was drawn");
    }
    found.map(|(r, _)| r.center())
}

/// Made-up captures of the member on Orbiters, with the made-up worlds' pictures.
fn uploads(ctx: &egui::Context) -> (Vec<orbiters_core::shares::Item>, std::collections::HashMap<u64, egui::TextureHandle>) {
    let names = ["Lantern Garden", "Midnight Rooftop", "Movie Night Hall", "Pixel Arcade", "Boat Valley", "Harbour Lights"];
    let items = (0u64..6)
        .map(|n| {
            serde_json::from_value(serde_json::json!({
                "type": "capture", "id": n + 1, "world": { "id": format!("wrld_00000000-0000-4000-8000-{:012}", 300 + n), "name": names[n as usize] }, "owner": { "id": 1, "username": "Desktop Tester" },
                "takenAt": format!("2026-11-{:02}T18:00:00.000Z", 10 + n), "createdAt": format!("2026-11-{:02}T20:00:00.000Z", 10 + n), "public": true, "mine": true, "canShare": true, "explicit": false
            }))
            .unwrap()
        })
        .collect();
    let pictures = (0u64..6)
        .map(|n| {
            let url = format!("sample://world/{}", (n + 2) % 8);
            (n + 1, ctx.load_texture(url.clone(), super::launcher::picture(&url), TextureOptions::LINEAR))
        })
        .collect();
    (items, pictures)
}

/// The announcement's channel in Create event, among the many of a made-up server.
fn stage_channel(ctx: &egui::Context, app: &mut App, what: &str, f: u32) {
    let state = app.events_mut();
    match f {
        1 => state.create_access.stage(super::b1214_events::communities()),
        60 => state.stage_create = true,
        62 => {
            let Some(c) = state.creator.as_mut() else { return };
            super::b1214_events::prepare(c, "events-create-form-more");
            let names = ["welcome", "rules", "announcements", "events", "invites", "general", "introductions", "event-ideas", "photo-walks", "world-links", "avatar-help", "music", "movie-night", "staff-only", "bot-commands", "off-topic", "event-recaps"];
            let items = names.iter().enumerate().map(|(n, name)| orbiters_core::event_form::Channel { id: format!("1000000000000000{:02}", n + 9), name: (*name).into() }).collect();
            c.form.set_announcement("channelId", serde_json::json!("100000000000000011"));
            c.stage(Vec::new(), Some(orbiters_core::event_form::Channels { items, ..super::b1214_events::channels() }));
        }
        // (Once the form has landed.)
        130 => {
            let Some(c) = state.creator.as_mut() else { return };
            let (text, at) = match what {
                "channel-typed" => ("even", 1),
                "channel-none" => ("karaoke", 0),
                _ => ("", 0),
            };
            c.stage_channel_typed(ctx, text, at);
        }
        _ => {}
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    let Some(what) = name.strip_prefix("people-") else { return };
    if what.starts_with("channel") {
        return stage_channel(ctx, app, what, f);
    }
    if what.starts_with("sign-in") {
        if f == 0 && what != "sign-in-vrcx" {
            super::launcher::stand_in(ctx, app, super::launcher::data("launcher-where-signed-out"));
            super::launcher::stage_where(ctx, app.home_mut().launcher_mut(), "launcher-where-signed-out", orbiters_ui::anim::time(ctx));
        }
        if f == 0 && what == "sign-in-vrcx" {
            let mut data = list();
            data.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: NOW as i64 - 60, following: true, account: usr(0) };
            data.possible = orbiters_core::launcher::Possible { play: true, ..Default::default() };
            super::launcher::stand_in(ctx, app, data);
            super::launcher::stage_where(ctx, app.home_mut().launcher_mut(), "launcher-where-signed-out", orbiters_ui::anim::time(ctx));
        }
        if f == 60 && what == "sign-in-card" {
            app.vrchat_sign_in_mut().stand_in_typed();
        }
        return;
    }
    if what.starts_with("explorer") && f == 30 {
        let (items, pictures) = uploads(ctx);
        let window = app.explorer_window_mut();
        match what {
            "explorer-empty" => window.stand_in(Some(Vec::new()), Default::default()),
            "explorer-failed" => window.stand_in(None, Default::default()),
            _ => window.stand_in(Some(items), pictures),
        }
        window.pressed(Rect::from_min_size(pos2(900.0, 7.0), vec2(130.0, 30.0)));
    }
    let row = Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0));
    let clock = orbiters_ui::anim::time(ctx);
    if f == 0 {
        super::launcher::stand_in(ctx, app, list());
        let state = app.home_mut().launcher_mut();
        for n in 0..5 {
            let url = format!("sample://world/{n}");
            state.provide_picture(&url, ctx.load_texture(url.clone(), super::launcher::picture(&url), TextureOptions::LINEAR));
        }
        state.places.stand_in(Some(Default::default()), Vec::new(), None, true);
        state.stand_in_bios(bios());
        if what.starts_with("where") {
            super::launcher::stage_where(ctx, state, "launcher-where", NOW);
        }
        match what {
            "search-note" => state.stand_in(NOW as i64, "lighthouse"),
            "search-bio" => state.stand_in(NOW as i64, "foxes"),
            _ => {}
        }
        if what.starts_with("world") {
            app.open_friend_world_fixture(ctx, world());
        }
        return;
    }
    if f != 30 {
        return;
    }
    let state = app.home_mut().launcher_mut();
    let profile = |state: &mut crate::pages::launcher::State, n: u32| {
        state.open_profile(ctx, &usr(n), row);
        state.stand_in_heatmap(orbiters_core::presence_history::sample_heatmap(&usr(n), orbiters_core::presence_history::Period::Days90, NOW as i64));
        state.stand_in_shared(super::launcher::shared_visits());
    };
    match what {
        "note" => crate::pages::friend_note::open(ctx, &usr(100), "Velvet Static", "Met at the harbour meetup, plays the violin. Ask about the lighthouse world!", pos2(960.0, 420.0)),
        "note-refused" => crate::pages::friend_note::stand_in_refused(ctx, &usr(100), "Velvet Static", "Met at the harbour meetup", pos2(960.0, 420.0)),
        "profile" => profile(state, 100),
        "profile-add" | "world-person" => profile(state, 101),
        "visit" | "visit-alone" => {
            profile(state, 100);
            let mut stay = super::launcher::shared_visits()[1].clone();
            let mut people: Vec<Present> = [(101, 7_900), (106, 5_400), (2, 4_000), (116, 900)].map(|(n, seconds)| Present { id: usr(n), name: String::new(), seconds }).into();
            people.extend((0..31).map(|i| Present { id: usr(7_000 + i), name: format!("{} {}", ["River", "Tansy", "Quill", "Bramble", "Onyx", "Saffron", "Wren"][i as usize % 7], ["Vale", "Hollow", "Reed", "Storm", "Ash"][i as usize % 5]), seconds: 8_000 - i64::from(i) * 230 }));
            if what == "visit-alone" {
                (stay.end, stay.seconds) = (None, None);
                people.clear();
            }
            state.stand_in_visit(stay, people, clock);
        }
        _ => {}
    }
}

/// The page of the world four of them are in, one of its instances.
fn world() -> Fixture {
    let id = "wrld_00000000-0000-4000-8000-000000000101";
    let open = |instance: String, access, region: &str, occupants| WorldInstance { world: id.into(), id: instance, access, region: region.into(), occupants, capacity: Some(40), friends: None, full: false, closed: false, can_join: true };
    Fixture {
        page: orbiters_core::maps::WorldPage {
            world: orbiters_core::maps::World {
                world_id: id.into(),
                name: "Midnight Rooftop".into(),
                author_name: Some("Sample Author".into()),
                description: Some("A quiet roof over a city that never sleeps: warm lamps, a slow song, and room to sit.".into()),
                capacity: Some(40),
                visits: Some(84_500),
                favorites: Some(6_200),
                ..Default::default()
            },
            ..Default::default()
        },
        feedback: orbiters_n4n0_core::feedback::WorldFeedback { world: id.into(), likes: 12, ..Default::default() },
        signed_in_orbiters: true,
        signed_in_vrchat: true,
        instances: Some(WorldInstances {
            items: vec![open(format!("48210~friends({})~region(us)", usr(101)), InstanceAccess::Friends, "us", 11), open("5120~region(eu)".into(), InstanceAccess::Public, "eu", 23)],
            unavailable: 0,
            remaining: Vec::new(),
        }),
        gone: None,
    }
}
