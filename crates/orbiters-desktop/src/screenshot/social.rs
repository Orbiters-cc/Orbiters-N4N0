//! `launcher-social-*` scenes (batch 1201 D): the Social tab over made-up people only (the launcher's sample, its pictures
//! painted by `super::launcher`): N4N0's conversation pinned first, a friend's conversation (boops, an invite, a request,
//! a friend alert, a message typed), their instances, the people in the instance. Named `launcher-…` so that the friends
//! list is staged as Home's scenes stage it.

use super::{Page, Scenario};
use crate::app::App;
use crate::controller::social::{History, Status};
use crate::pages::social::Conv;
use orbiters_core::social::{Entry, Kind, Read, SeenVideo, Seen, Visit, Way};
use std::collections::BTreeMap;

pub(super) const NAMES: [&str; 6] = ["launcher-social-n4n0", "launcher-social-friend", "launcher-social-friend-sending", "launcher-social-instances", "launcher-social-together", "launcher-social-room"];

const NOW: i64 = 1_795_000_000;
const ME: &str = "usr_00000000-0000-4000-8000-000000000999";

fn place(world: &str, name: &str, instance: &str) -> orbiters_core::launcher::Place {
    orbiters_core::launcher_feed::place(&format!("{world}:{instance}"), name).expect("a made-up place")
}

/// The made-up conversation with the list's first friend.
fn thread() -> Vec<Entry> {
    let e = |id: &str, ago: i64, way, kind| Entry { id: id.into(), at: NOW - ago, way, kind };
    vec![
        e("not_a", 26 * 3600, Way::In, Kind::Boop { emoji: None }),
        e("out-1", 26 * 3600 - 120, Way::Out, Kind::Boop { emoji: None }),
        e("alert-1", 5 * 3600, Way::In, Kind::Alert { text: "Nova is online".into() }), // i18n: not shown (made-up words)
        e("out-2", 5 * 3600 - 60, Way::Out, Kind::Request { message: "Room for one more?".into() }), // i18n: not shown (made-up words)
        e("not_b", 5 * 3600 - 300, Way::In, Kind::Invite { world: "Rooftop Lounge".into(), location: format!("wrld_00000000-0000-4000-8000-000000000101:4242~region(eu)"), message: "Come, sunset in 5".into() }), // i18n: not shown (made-up words)
        e("not_c", 40 * 60, Way::In, Kind::Request { message: "Can I join you?".into() }), // i18n: not shown (made-up words)
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // N4N0's conversation as the N4N0 page's scenes had it.
    let base = scenarios.iter().find(|s| s.name == "n4n0").map(|s| s.snapshot.clone()).unwrap_or_else(|| scenarios[0].snapshot.clone());
    for name in NAMES {
        let mut snapshot = base.clone();
        let mut data = super::launcher::data(name);
        data.source = orbiters_core::launcher::Source::SignedIn { user_id: ME.into(), name: "Sample Me".into() };
        let friend = data.friends[0].clone();
        let mut threads = BTreeMap::new();
        threads.insert(friend.id.clone(), thread());
        // In an instance with two friends and someone met there.
        let mut world = (*snapshot.vrchat.world).clone();
        world.world_id = Some("wrld_00000000-0000-4000-8000-000000000202".into());
        world.world_name = Some("Pixel Plaza".into());
        world.instance = Some("777~hidden(usr_00000000-0000-4000-8000-000000000999)~region(eu)".into());
        world.in_world = true;
        world.arrived = true;
        world.players = BTreeMap::from([
            (ME.to_string(), "Sample Me".to_string()),
            (data.friends[1].id.clone(), data.friends[1].name.clone()),
            (data.friends[2].id.clone(), data.friends[2].name.clone()),
            ("usr_00000000-0000-4000-8000-000000000555".to_string(), "Velvet Moth".to_string()),
        ]);
        snapshot.vrchat.world.set(world);
        snapshot.vrchat.running = true;
        let history = matches!(name, "launcher-social-instances" | "launcher-social-together").then(|| History {
            person: friend.id.clone(),
            visits: vec![
                Visit { at: NOW - 3 * 3600, place: place("wrld_00000000-0000-4000-8000-000000000101", "Rooftop Lounge", "4242~region(eu)"), together: true, seen: Seen::Met },
                Visit { at: NOW - 30 * 3600, place: place("wrld_00000000-0000-4000-8000-000000000303", "Chill House", "12~friends(usr_00000000-0000-4000-8000-000000000001)~region(us)"), together: false, seen: Seen::List },
                Visit { at: NOW - 3 * 86400, place: place("wrld_00000000-0000-4000-8000-000000000404", "Midnight Arcade", "9~region(jp)"), together: false, seen: Seen::Vrcx },
                Visit { at: NOW - 6 * 86400, place: place("wrld_00000000-0000-4000-8000-000000000101", "Rooftop Lounge", "77~hidden(usr_00000000-0000-4000-8000-000000000001)~region(eu)"), together: true, seen: Seen::Vrcx },
            ],
            read: Read { vrcx: true, vrcnext: false },
            loading: false,
            videos: vec![
                SeenVideo { at: NOW - 3 * 3600 + 600, url: "https://www.youtube.com/watch?v=sample00001".into(), world: "Rooftop Lounge".into(), exact: true },
                SeenVideo { at: NOW - 6 * 86400 + 900, url: "https://www.youtube.com/watch?v=sample00002".into(), world: "Rooftop Lounge".into(), exact: false },
            ],
        });
        snapshot.social.set(Status { account: Some(ME.into()), recent: vec![(friend.id.clone(), NOW - 40 * 60)], threads, names: BTreeMap::new(), history });
        *snapshot.launcher = data;
        scenarios.push(Scenario {
            name,
            page: Page::Social,
            snapshot,
            frames: 90,
            splash: false,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

/// The scene's conversation, on its first frame.
pub(super) fn stage(app: &mut App, name: &str, f: u32) {
    if f != 0 || !NAMES.contains(&name) {
        return;
    }
    let friend = super::launcher::data(name).friends[0].id.clone();
    // The list on show is the launcher scenes' own (handed in): their bio's links go in it.
    app.home_mut().launcher_mut().stand_in_profile_links(&friend, vec!["https://example.com/nova".into(), "https://example.org/gallery".into()]);
    let social = app.social_mut();
    match name {
        "launcher-social-friend" => social.stand_in(Conv::Person(friend), false, "See you at the rooftop?"), // i18n: not shown (made-up words)
        "launcher-social-friend-sending" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            social.stand_in_sending(&friend);
        }
        "launcher-social-instances" => social.stand_in(Conv::Person(friend), true, ""),
        "launcher-social-together" => {
            social.stand_in(Conv::Person(friend), false, "");
            social.stand_in_view(true);
        }
        "launcher-social-room" => social.stand_in(Conv::Room, false, ""),
        _ => social.stand_in(Conv::N4n0, false, "who's online?"), // i18n: not shown (made-up words)
    }
}
