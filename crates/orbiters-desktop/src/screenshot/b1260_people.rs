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

const NAMES: [&str; 12] = [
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
    for name in NAMES {
        scenarios.push(scene(name, home.clone()));
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    let Some(what) = name.strip_prefix("people-") else { return };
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
