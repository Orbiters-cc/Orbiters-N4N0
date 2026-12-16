//! Batch 1219 (social-player) desktop screenshots:
//! - `b1219-world-detail`: dedicated desktop World view opened from Social (Item 8)
//! - `b1219-social-friends`: desktop Social page showing plain friend-list world names + clickable chat header world name (Item 7)
//! - `b1219-home-no-n4n0`: desktop Home YouTube results when worn avatar lacks N4N0 (Play grayed/disabled, Drop hidden — Item 5)
//! - `b1219-home-with-n4n0`: desktop Home YouTube results when worn avatar has N4N0 (Play enabled, Drop visible — Item 5)

use super::{HomeShot, Page, Scenario};
use crate::app::App;
use crate::pages::social::Conv;
use crate::pages::world_detail::Fixture;
use orbiters_core::launcher::{Friend, Place, Presence, Source, Status, Whereabouts};
use orbiters_core::vrchat_api::{InstanceAccess, WorldInstance, WorldInstances};
use orbiters_n4n0_core::feedback::{CommentRow, LabelCount, WorldFeedback};
use orbiters_n4n0_core::menu::Page as MenuPage;

const SAMPLE_FRIEND_ID: &str = "usr_00000000-0000-4000-8000-0000000000a1";

fn social_with_friends(base: &crate::state::Snapshot) -> crate::state::Snapshot {
    let mut s = base.clone();
    s.launcher.source = Source::SignedIn { user_id: "usr_00000000-0000-4000-8000-0000000000ff".into(), name: "Desktop Tester".into() };
    s.launcher.friends = vec![
        Friend {
            id: SAMPLE_FRIEND_ID.into(),
            name: "Kana".into(),
            status: Status::JoinMe,
            presence: Presence::InGame,
            whereabouts: Whereabouts::World(Place {
                world_id: "wrld_00000000-0000-4000-8000-000000000088".into(),
                world_name: "PokoPoko Farm".into(),
                world_picture: String::new(),
                instance_id: "48210~region(eu)".into(),
                access: InstanceAccess::Public,
                region: "eu".into(),
            }),
            ..Default::default()
        },
        Friend {
            id: "usr_00000000-0000-4000-8000-0000000000a2".into(),
            name: "Milo".into(),
            status: Status::Active,
            presence: Presence::InGame,
            whereabouts: Whereabouts::World(Place {
                world_id: "wrld_00000000-0000-4000-8000-000000000099".into(),
                world_name: "Midnight Rooftop".into(),
                world_picture: String::new(),
                instance_id: "91044~friends(usr_a)~region(us)".into(),
                access: InstanceAccess::FriendsPlus,
                region: "us".into(),
            }),
            ..Default::default()
        },
        Friend {
            id: "usr_00000000-0000-4000-8000-0000000000a3".into(),
            name: "Sora".into(),
            status: Status::AskMe,
            presence: Presence::InGame,
            whereabouts: Whereabouts::Private,
            ..Default::default()
        },
    ]
    .into();
    s
}

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot, home: Option<HomeShot>) -> Scenario {
    Scenario {
        name,
        page,
        snapshot,
        frames: 90,
        splash: false,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home,
        library: None,
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let social_snap = scenarios.iter().find(|s| s.name == "social").unwrap_or(&scenarios[0]).snapshot.clone();
    let friends_snap = social_with_friends(&social_snap);
    scenarios.push(scene("b1219-world-detail", Page::Social, friends_snap.clone(), None));
    scenarios.push(scene("b1219-social-friends", Page::Social, friends_snap, None));

    let results_snap = scenarios.iter().find(|s| s.name == "home-results").unwrap_or(&scenarios[0]).snapshot.clone();
    let mut no_n4n0 = results_snap.clone();
    no_n4n0.vrchat.running = true;
    no_n4n0.n4n0.avatar_id = Some("avtr_00000000-0000-4000-8000-000000000001".into());
    no_n4n0.n4n0.avatar_read = true;
    no_n4n0.n4n0.prop_sync = None;
    no_n4n0.n4n0.player = false;
    no_n4n0.n4n0.can_drop = false;
    scenarios.push(scene("b1219-home-no-n4n0", Page::Home, no_n4n0, Some(HomeShot { page: MenuPage::Results, samples: true })));

    let mut with_n4n0 = results_snap;
    with_n4n0.vrchat.running = true;
    with_n4n0.n4n0.avatar_id = Some("avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into());
    with_n4n0.n4n0.avatar_read = true;
    with_n4n0.n4n0.prop_sync = Some(8);
    with_n4n0.n4n0.player = true;
    with_n4n0.n4n0.can_drop = true;
    scenarios.push(scene("b1219-home-with-n4n0", Page::Home, with_n4n0, Some(HomeShot { page: MenuPage::Results, samples: true })));
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    if name == "b1219-social-friends" {
        app.social_mut().pick(Conv::Person(SAMPLE_FRIEND_ID.into()));
        return;
    }
    if name != "b1219-world-detail" {
        return;
    }
    let world_id = "wrld_00000000-0000-4000-8000-000000000088";
    let fixture = Fixture {
        page: orbiters_core::maps::WorldPage {
            world: orbiters_core::maps::World {
                world_id: world_id.into(),
                name: "PokoPoko Farm".into(),
                author_name: Some("Satania".into()),
                description: Some("A cozy harvest farm world with gardening, cozy cabins, and evening lanterns.".into()),
                capacity: Some(32),
                visits: Some(184_500),
                favorites: Some(14_200),
                ..Default::default()
            },
            previews: 2,
            ..Default::default()
        },
        feedback: WorldFeedback {
            world: world_id.into(),
            likes: 47,
            liked: true,
            labels: vec![
                LabelCount { id: "cozy".into(), count: 14, mine: true },
                LabelCount { id: "mirror".into(), count: 9, mine: false },
                LabelCount { id: "video-player".into(), count: 6, mine: false },
            ],
            comment_count: 2,
            comments: vec![
                CommentRow { id: 101, by: "Kana".into(), text: "Super peaceful at night with the lanterns.".into(), at: 1_797_300_000, mine: false },
                CommentRow { id: 102, by: "You".into(), text: "Great spot for hanging out with friends.".into(), at: 1_797_350_000, mine: true },
            ],
            ..Default::default()
        },
        signed_in_orbiters: true,
        signed_in_vrchat: true,
        instances: Some(WorldInstances {
            items: vec![
                WorldInstance {
                    world: world_id.into(),
                    id: "48210~region(eu)".into(),
                    access: InstanceAccess::Public,
                    region: "eu".into(),
                    occupants: 14,
                    capacity: Some(32),
                    friends: Some(2),
                    full: false,
                    closed: false,
                    can_join: true,
                },
                WorldInstance {
                    world: world_id.into(),
                    id: "91044~friends(usr_a)~region(us)".into(),
                    access: InstanceAccess::FriendsPlus,
                    region: "us".into(),
                    occupants: 6,
                    capacity: Some(32),
                    friends: Some(1),
                    full: false,
                    closed: false,
                    can_join: true,
                },
            ],
            unavailable: 0,
            remaining: Vec::new(),
        }),
        gone: None,
    };
    app.open_friend_world_fixture(ctx, fixture);
}
