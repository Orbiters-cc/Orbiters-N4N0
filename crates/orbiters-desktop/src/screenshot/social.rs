//! `launcher-social-*` scenes (batch 1201 D): the Social tab over made-up people only (the launcher's sample, its pictures
//! painted by `super::launcher`): N4N0's conversation pinned first, a friend's conversation (boops, an invite, a request,
//! a friend alert, a message typed), their instances, the people in the instance. Named `launcher-…` so that the friends
//! list is staged as Home's scenes stage it.

use super::{Page, Scenario};
use crate::app::App;
use crate::controller::social::{History, Status};
use crate::pages::social::Conv;
use orbiters_core::social::{Entry, Kind, Read, SeenVideo, Seen, Visit, Way};
use crate::pages::social_composer::Way as Way3;
use std::collections::BTreeMap;

pub(super) const NAMES: [&str; 47] = [
    "launcher-social-n4n0",
    "launcher-social-friend",
    "launcher-social-friend-sending",
    "launcher-social-instances",
    "launcher-social-together",
    "launcher-social-room",
    // Round 3: the composer (the design kept of three), its states, a message's report and its acknowledgement; a picture
    // chosen, the hint without VRChat Plus, the picker of the app's pictures, bubbles that carried a picture.
    "launcher-social-composer",
    "launcher-social-composer-boop",
    "launcher-social-composer-limit",
    "launcher-social-composer-failed",
    "launcher-social-report",
    "launcher-social-reported",
    "launcher-social-picture",
    "launcher-social-picture-noplus",
    "launcher-social-picker",
    "launcher-social-photos",
    // Round 4: the account's own row (its status menu, its own profile, the menu opened from there), and the switch from
    // Home to Social and back at 0, 25, 50, 75 and 100 % of the tab's transition (the N4N0 field becoming the N4N0 row, the
    // friends column only moving).
    "launcher-social-status-menu",
    "launcher-social-own-profile",
    "launcher-social-own-profile-status",
    "launcher-switch-social-000",
    "launcher-switch-social-025",
    "launcher-switch-social-050",
    "launcher-switch-social-075",
    "launcher-switch-social-100",
    "launcher-switch-home-000",
    "launcher-switch-home-025",
    "launcher-switch-home-050",
    "launcher-switch-home-075",
    "launcher-switch-home-100",
    // Round 5: every window's four corners over a busy background (the app's picture background), and his bio written in
    // his own profile.
    "launcher-social-busy-profile",
    "launcher-social-busy-own-bio",
    "launcher-social-busy-report",
    "launcher-social-busy-status",
    "launcher-social-own-bio",
    // Batch 1204: Orbiters messages. With a friend who has N4N0 too (one on its way), with a friend who cannot get them,
    // what came in while the app was closed (unread on the tab, one not sent with Retry and Discard), the report of one,
    // and an Orbiters message being written.
    "launcher-social-orbiters",
    "launcher-social-orbiters-other",
    "launcher-social-orbiters-offline",
    "launcher-social-orbiters-report",
    "launcher-social-orbiters-typing",
    // Batch 1211: "Want to play with you" button states (off/lit/fading), profile modal, grid + hover cross, and desktop notifications.
    "launcher-social-play-off",
    "launcher-social-play-lit",
    "launcher-social-play-fading",
    "launcher-social-play-modal",
    "launcher-social-group-photo-notice",
    "launcher-social-play-early", "launcher-social-play-notice",
    // Batch 1211 review: the poster's auto-invite pill on a page other than the group's (whole words, Stop).
    "launcher-social-auto-invite-pill",
];

/// The scenes of Orbiters messages.
fn orbiters_scene(name: &str) -> bool {
    name.starts_with("launcher-social-orbiters")
}

/// The made-up conversation of the Orbiters messages scenes: what VRChat carried (with its icon) beside Orbiters messages
/// (text alone). `offline`: three came in overnight.
fn orbiters_thread(offline: bool) -> Vec<Entry> {
    let e = |id: &str, ago: i64, way, kind| Entry { id: id.into(), at: NOW - ago, way, kind };
    let m = |t: &str| Kind::Message { text: t.into() };
    let mut out = vec![
        e("not_a", 26 * 3600, Way::In, Kind::Boop { emoji: None }),
        e("out-2", 5 * 3600 - 60, Way::Out, Kind::Request { message: "Room for one more?".into(), photo: None }), // i18n: not shown (made-up words)
        e("orb-AAAAAAAAAAAAAAAAAAAAA1", 50 * 60, Way::In, m("Saw your 3D picture of the rooftop, it looks unreal")), // i18n: not shown (made-up words)
        e("orb-AAAAAAAAAAAAAAAAAAAAA2", 45 * 60, Way::Out, m("Thanks! It took three tries to get the lights right")), // i18n: not shown (made-up words)
        e("orb-AAAAAAAAAAAAAAAAAAAAA3", 10 * 60, Way::In, m("Are you around tonight? Movie night at nine in my home world, bring whoever you like")), // i18n: not shown (made-up words)
    ];
    if offline {
        out.push(e("orb-AAAAAAAAAAAAAAAAAAAAA4", 7 * 60, Way::In, m("Starting with the first one, the sequel after"))); // i18n: not shown (made-up words)
        out.push(e("orb-AAAAAAAAAAAAAAAAAAAAA5", 3 * 60, Way::In, m("Saved you a seat on the left couch"))); // i18n: not shown (made-up words)
    }
    out
}

/// The switch scenes: the page switched to, and how many frames before the scene's last (its picture) the switch was.
fn switch_of(name: &str) -> Option<(Page, u32)> {
    let (to, pct) = match (name.strip_prefix("launcher-switch-social-"), name.strip_prefix("launcher-switch-home-")) {
        (Some(pct), _) => (Page::Social, pct),
        (_, Some(pct)) => (Page::Home, pct),
        _ => return None,
    };
    // The tab's spring (SOFT) is a quarter of the way after about 4 frames, half after 8, three quarters after 12, at rest
    // after half a second.
    Some((to, match pct { "000" => 2, "025" => 6, "050" => 10, "075" => 14, _ => 45 }))
}

/// The made-up picture a received photo invite carried (an address of the form VRChat's servers give).
const THEIR_PHOTO: &str = "https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-0000000000aa/1/file";
/// The made-up copy of a picture sent, and one chosen (never read: their pictures are painted, by these keys).
const SENT_PHOTO: &str = "C:/sample/orbiters/sent-rooftop.png";
const CHOSEN_PHOTO: &str = "C:/sample/pictures/VRChat_2026-11-30_21-04-11.532_1920x1080.png";

/// A made-up picture: a soft sky over a horizon, its colours from `seed`.
fn painted(ctx: &egui::Context, key: &str, seed: u8, w: usize, h: usize) -> egui::TextureHandle {
    let top = [40 + seed / 3, 60 + seed / 2, 140u8.saturating_add(seed / 2)];
    let low = [230u8, 140u8.saturating_add(seed / 4), 90 + seed / 5];
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let t = y as f32 / h as f32;
            let horizon = (h as f32 * (0.62 + 0.05 * ((x as f32 / w as f32) * 6.0 + seed as f32).sin())) as usize;
            let c = if y > horizon { [22u8, 26, 40] } else { [0, 1, 2].map(|i| (top[i] as f32 * (1.0 - t) + low[i] as f32 * t) as u8) };
            pixels.push(egui::Color32::from_rgb(c[0], c[1], c[2]));
        }
    }
    ctx.load_texture(key, egui::ColorImage::new([w, h], pixels), egui::TextureOptions::LINEAR)
}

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
        e("out-2", 5 * 3600 - 60, Way::Out, Kind::Request { message: "Room for one more?".into(), photo: None }), // i18n: not shown (made-up words)
        e("not_b", 5 * 3600 - 300, Way::In, Kind::Invite { world: "Rooftop Lounge".into(), location: format!("wrld_00000000-0000-4000-8000-000000000101:4242~region(eu)"), message: "Come, sunset in 5".into(), photo: None }), // i18n: not shown (made-up words)
        e("not_c", 40 * 60, Way::In, Kind::Request { message: "Can I join you?".into(), photo: None }), // i18n: not shown (made-up words)
    ]
}

/// The conversation of the photos scene: a picture received with a request, one sent with an invite.
fn photo_thread() -> Vec<Entry> {
    let e = |id: &str, ago: i64, way, kind| Entry { id: id.into(), at: NOW - ago, way, kind };
    vec![
        e("out-2", 5 * 3600 - 60, Way::Out, Kind::Request { message: "Room for one more?".into(), photo: None }), // i18n: not shown (made-up words)
        e("not_p", 50 * 60, Way::In, Kind::Request { message: "Look where we are!".into(), photo: Some(THEIR_PHOTO.into()) }), // i18n: not shown (made-up words)
        e("out-3", 30 * 60, Way::Out, Kind::Invite { world: "Pixel Plaza".into(), location: String::new(), message: "Sunset from up here".into(), photo: Some(SENT_PHOTO.into()) }), // i18n: not shown (made-up words)
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // N4N0's conversation as the N4N0 page's scenes had it.
    let base = scenarios.iter().find(|s| s.name == "n4n0").map(|s| s.snapshot.clone()).unwrap_or_else(|| scenarios[0].snapshot.clone());
    for name in NAMES {
        let mut snapshot = base.clone();
        if name.contains("-busy-") {
            snapshot.settings.appearance.background = orbiters_core::appearance::Background::Picture;
            snapshot.settings.appearance.picture = super::appearance::sample_picture().unwrap_or_default();
        }
        let mut data = super::launcher::data(name);
        // A live list requires a verified session. The two history scenes read
        // a kept list with no session, just as on a second computer.
        data.source = if matches!(name, "launcher-social-instances" | "launcher-social-together") {
            orbiters_core::launcher::Source::Database {
                app: orbiters_core::launcher::DatabaseApp::Vrcx,
                read_at: NOW,
                following: false,
                account: ME.into(),
            }
        } else {
            orbiters_core::launcher::Source::SignedIn { user_id: ME.into(), name: "Sample Me".into() }
        };
        let friend = data.friends[0].clone();
        // VRChat Plus on the made-up account, but for the scene of its hint.
        if let Some(me) = data.me.as_mut() {
            me.look.supporter = name != "launcher-social-picture-noplus";
        }
        let mut threads = BTreeMap::new();
        threads.insert(friend.id.clone(), if name == "launcher-social-photos" { photo_thread() } else if orbiters_scene(name) { orbiters_thread(name == "launcher-social-orbiters-offline") } else { thread() });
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
            read: Read { vrcx: true, vrcx0: false, vrcnext: false, others: 0 },
            loading: false,
            videos: vec![
                SeenVideo { at: NOW - 3 * 3600 + 600, url: "https://www.youtube.com/watch?v=sample00001".into(), world: "Rooftop Lounge".into(), exact: true },
                SeenVideo { at: NOW - 6 * 86400 + 900, url: "https://www.youtube.com/watch?v=sample00002".into(), world: "Rooftop Lounge".into(), exact: false },
            ],
        });
        let mut reports = BTreeMap::new();
        if name == "launcher-social-reported" {
            reports.insert("not_c".to_string(), crate::parts::social::ReportState::Sent);
        }
        // Orbiters messages (batch 1204): carried for this member; the list's first friend has N4N0 too.
        let mut orbiters = crate::parts::social::Orbiters::default();
        let mut unread = BTreeMap::new();
        if orbiters_scene(name) {
            orbiters.open = true;
            orbiters.reachable.insert(friend.id.clone());
            orbiters.reachable.insert(data.friends[2].id.clone());
            let pending = |text: &str, failed: Option<&str>| crate::parts::social::Pending { op: "BBBBBBBBBBBBBBBBBBBBB1".into(), to: friend.id.clone(), text: text.into(), at: NOW - 30, failed: failed.map(str::to_string) };
            match name {
                "launcher-social-orbiters" => orbiters.pending.push(pending("Sounds good, I'll bring the snacks", None)), // i18n: not shown (made-up words)
                "launcher-social-orbiters-offline" => {
                    orbiters.pending.push(pending("On my way!", Some(orbiters_i18n::tr("Orbiters couldn't be reached. Try again.")))); // i18n: not shown (made-up words)
                    unread.insert(friend.id.clone(), 3);
                    unread.insert(data.friends[2].id.clone(), 1);
                }
                _ => {}
            }
        }
        let mut play_intents = crate::parts::social::PlayIntents::default();
        // The friend's activity under their actions (heatmap merge): the modal shows both features whole.
        let heatmap_desktop = (name == "launcher-social-play-modal")
            .then(|| orbiters_core::presence_history::sample_heatmap(&friend.id, orbiters_core::presence_history::Period::Days90, NOW));
        if matches!(
            name,
            "launcher-social-play-off"
                | "launcher-social-play-lit"
                | "launcher-social-play-fading"
                | "launcher-social-play-modal"
                | "launcher-social-group-photo-notice"
                | "launcher-social-play-notice"
                | "launcher-social-play-early"
        ) {
            play_intents.open = true;
            for f in data.friends.iter().take(4) {
                play_intents.eligible.insert(f.id.clone());
            }
            // Received grid above the friend list: full bright (day 0 & day 3) + half faded (day 22) + late fade (day 31).
            play_intents.received = vec![
                crate::parts::social::PlayIntent::of(data.friends[0].id.clone(), NOW - 1800),
                crate::parts::social::PlayIntent::of(data.friends[1].id.clone(), NOW - 3 * 86_400),
                crate::parts::social::PlayIntent::of(data.friends[2].id.clone(), NOW - 22 * 86_400),
                crate::parts::social::PlayIntent::of(data.friends[3].id.clone(), NOW - 31 * 86_400),
            ];
            match name {
                // Batch 1292: two the friends list has not brought yet, one of whom nobody here can name.
                "launcher-social-play-early" => {
                    let new = |n: u32, name: &str| crate::parts::social::PlayIntent { name: name.into(), ..crate::parts::social::PlayIntent::of(format!("usr_00000000-0000-4000-8000-{n:012}"), NOW - i64::from(n % 100)) };
                    play_intents.received.splice(1.., [new(9001, "Wren"), new(9002, "")]);
                }
                "launcher-social-play-lit" | "launcher-social-play-modal" => {
                    play_intents.sent.push(crate::parts::social::PlayIntent::of(friend.id.clone(), NOW - 600));
                }
                "launcher-social-play-fading" => {
                    // Day 22 = 7 full days + 15 fade days -> 50% brightness.
                    play_intents.sent.push(crate::parts::social::PlayIntent::of(friend.id.clone(), NOW - 22 * 86_400));
                }
                _ => {}
            }
        }
        if name == "launcher-social-group-photo-notice" {
            let now_ms = crate::controller::unix_ms();
            snapshot.social_notice.group_photo = Some(crate::parts::social_notice::GroupPhotoCard {
                id: 1,
                notification_id: "not_gp_1".into(),
                group_id: "grp_00000000-0000-4000-8000-00000000a001".into(),
                group_name: "Made-up Makers".into(),
                group_icon: String::new(),
                title: "Rooftop sunset group photo".into(),
                message: "Everyone gather on the terrace in 5 minutes for the group picture!".into(),
                author_id: friend.id.clone(),
                author_name: friend.name.clone(),
                until_ms: now_ms + 600_000,
                for_ms: 1_200_000,
                action: crate::parts::social_notice::InviteAction::Idle,
            });
        }
        if name == "launcher-social-auto-invite-pill" {
            snapshot.social_notice.auto_invite = Some(crate::parts::social_notice::AutoInviteStatus {
                group_id: "grp_00000000-0000-4000-8000-00000000a001".into(),
                group_name: "Made-up Makers".into(),
                until_ms: crate::controller::unix_ms() + 12 * 60_000,
                sent_count: 3,
            });
        }
        if matches!(name, "launcher-social-play-notice" | "launcher-social-play-early") {
            let early = name.ends_with("-early");
            let now_ms = crate::controller::unix_ms();
            snapshot.social_notice.want_to_play = Some(crate::parts::social_notice::WantToPlayCard {
                id: 2,
                from_id: friend.id.clone(),
                from_name: if early { "Wren".into() } else { friend.name.clone() },
                from_icon: String::new(),
                subtitle: "Rooftop Lounge".into(),
                can_invite: true,
                action: crate::parts::social_notice::WantToPlayAction::Idle,
                until_ms: now_ms + 600_000,
                for_ms: 1_200_000,
            });
        }
        snapshot.social.set(Status { requested: Default::default(), reports_open: Some(true), reports, account: Some(ME.into()), recent: vec![(friend.id.clone(), NOW - 40 * 60)], threads, names: BTreeMap::new(), history, orbiters, unread, heatmap_desktop, heatmap_overlay: None, overlay_periods: Vec::new(), play_intents });
        *snapshot.launcher = data;
        scenarios.push(Scenario {
            name,
            page: if name.starts_with("launcher-switch-social") { Page::Home } else { Page::Social },
            snapshot,
            frames: 90,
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
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if let Some((to, before)) = switch_of(name) {
        if to == Page::Home && f == 1 {
            app.set_page(Page::Social, f as f64 / 60.0);
        }
        if f + before == 90 {
            app.set_page(to, f as f64 / 60.0);
        }
    }
    // The status menu, once the account on show is the row's (its first frame syncs it).
    // His bio being written, once the account on show is the row's (the first frame syncs it).
    if f == 30 && matches!(name, "launcher-social-busy-own-bio" | "launcher-social-own-bio") {
        let launcher = app.home_mut().launcher_mut();
            launcher.mine.stand_in_writing_bio("Made-up account for drawing the page.
Builds quiet worlds, mostly at night."); // i18n: not shown (made-up words)
    }
    if f == 30 && matches!(name, "launcher-social-status-menu" | "launcher-social-own-profile-status" | "launcher-social-busy-status") {
        let anchor = if name != "launcher-social-own-profile-status" { egui::Rect::from_min_size(egui::pos2(1012.0, 212.0), egui::vec2(140.0, 20.0)) } else { egui::Rect::from_min_size(egui::pos2(416.0, 82.0), egui::vec2(120.0, 32.0)) };
        app.home_mut().launcher_mut().mine.open_status(anchor, f as f64 / 60.0);
    }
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
        "launcher-social-composer" => {
            social.stand_in(Conv::Person(friend), false, "See you at the rooftop?"); // i18n: not shown (made-up words)
            social.stand_in_composer(Way3::Request);
        }
        "launcher-social-composer-boop" => {
            social.stand_in(Conv::Person(friend), false, "");
            social.stand_in_composer(Way3::Boop);
        }
        "launcher-social-picture" => {
            social.stand_in(Conv::Person(friend.clone()), false, "Sunset from up here"); // i18n: not shown (made-up words)
            social.stand_in_picture(&friend, CHOSEN_PHOTO.into());
            let tex = painted(ctx, "chosen", 40, 160, 90);
            app.home_mut().launcher_mut().provide_picture(CHOSEN_PHOTO, tex);
        }
        "launcher-social-picture-noplus" => {
            social.stand_in(Conv::Person(friend.clone()), false, "See you at the rooftop?"); // i18n: not shown (made-up words)
            crate::pages::social_composer::hint(ctx, &format!("social-{friend}"), orbiters_i18n::tr("Sending a picture with an invite needs VRChat Plus."));
        }
        "launcher-social-picker" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            let list: Vec<(std::path::PathBuf, u64)> = (0..8).map(|i| (std::path::PathBuf::from(format!("C:/sample/pictures/VRChat_2026-11-{:02}_21-04-11.532_1920x1080.png", 30 - i)), 1)).collect();
            social.stand_in_picker(&friend, list.clone());
            for (i, (path, _)) in list.iter().enumerate() {
                let tex = painted(ctx, &format!("pick-{i}"), (i as u8) * 30, 320, 180);
                app.home_mut().launcher_mut().provide_picture(&path.to_string_lossy(), tex);
            }
        }
        "launcher-social-busy-profile" => {
            social.stand_in(Conv::N4n0, false, "");
            app.home_mut().launcher_mut().open_profile(ctx, &friend, egui::Rect::from_min_size(egui::pos2(960.0, 600.0), egui::vec2(300.0, 60.0)));
        }
        "launcher-social-busy-own-bio" | "launcher-social-own-bio" => {
            social.stand_in(Conv::N4n0, false, "");
            let me = super::launcher::data(name).me.map(|m| m.id).unwrap_or_default();
            let launcher = app.home_mut().launcher_mut();
            launcher.open_profile(ctx, &me, egui::Rect::from_min_size(egui::pos2(960.0, 128.0), egui::vec2(300.0, 60.0)));
        }
        "launcher-social-busy-report" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            use crate::parts::social::ReportKind;
            let m = crate::pages::message_actions::Message { key: "not_c".into(), kind: ReportKind::Request, from: friend, from_name: "Nova Sample".into(), text: "Can I join you?".into(), at: NOW - 40 * 60, around: vec![], own: false }; // i18n: not shown (made-up words)
            crate::pages::message_actions::open(ctx, m, egui::Rect::from_center_size(egui::pos2(400.0, 540.0), egui::vec2(10.0, 10.0)));
        }
        "launcher-social-busy-status" => social.stand_in(Conv::N4n0, false, ""),
        "launcher-social-status-menu" | "launcher-social-own-profile" | "launcher-social-own-profile-status" => {
            social.stand_in(Conv::N4n0, false, "");
            let me = super::launcher::data(name).me.map(|m| m.id).unwrap_or_default();
            let launcher = app.home_mut().launcher_mut();
            if name != "launcher-social-status-menu" {
                launcher.open_profile(ctx, &me, egui::Rect::from_min_size(egui::pos2(960.0, 128.0), egui::vec2(300.0, 60.0)));
            }
        }
        "launcher-social-photos" => {
            social.stand_in(Conv::Person(friend), false, "");
            let (theirs, sent) = (painted(ctx, "theirs", 120, 480, 270), painted(ctx, "sent", 10, 480, 300));
            let launcher = app.home_mut().launcher_mut();
            launcher.provide_picture(THEIR_PHOTO, theirs);
            launcher.provide_picture(SENT_PHOTO, sent);
        }
        "launcher-social-orbiters" | "launcher-social-orbiters-offline" => social.stand_in(Conv::Person(friend), false, ""),
        "launcher-social-orbiters-typing" => social.stand_in(Conv::Person(friend), false, "Count me in, can I bring two friends from the rooftop?"), // i18n: not shown (made-up words)
        // A friend who cannot get Orbiters messages: the list's second (the first and third have N4N0 here).
        "launcher-social-orbiters-other" => {
            let other = super::launcher::data(name).friends[1].id.clone();
            social.stand_in(Conv::Person(other), false, "");
        }
        "launcher-social-orbiters-report" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            use crate::parts::social::{Party, ReportKind, ReportLine};
            let m = crate::pages::message_actions::Message {
                key: "orb-AAAAAAAAAAAAAAAAAAAAA3".into(),
                kind: ReportKind::Orbiters,
                from: friend,
                from_name: "Nova Sample".into(),
                text: "Are you around tonight? Movie night at nine in my home world, bring whoever you like".into(), // i18n: not shown (made-up words)
                at: NOW - 10 * 60,
                around: vec![ReportLine { from: Party::You, text: "Thanks! It took three tries to get the lights right".into(), at: NOW - 45 * 60 }], // i18n: not shown (made-up words)
                own: false,
            };
            crate::pages::message_actions::open(ctx, m, egui::Rect::from_center_size(egui::pos2(400.0, 540.0), egui::vec2(10.0, 10.0)));
        }
        "launcher-social-composer-limit" => social.stand_in(Conv::Person(friend), false, "Rooftop at nine, bring the snacks and the good camera too"), // i18n: not shown (made-up words)
        "launcher-social-composer-failed" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            social.stand_in_result(&friend, false, "VRChat lets each of your 12 saved messages change once an hour, and they all changed lately: try again in 23 min, or send it without a message."); // i18n: not shown (made-up words)
        }
        "launcher-social-report" | "launcher-social-reported" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            if name == "launcher-social-report" {
                use crate::parts::social::{Party, ReportKind, ReportLine};
                let m = crate::pages::message_actions::Message {
                    key: "not_c".into(),
                    kind: ReportKind::Request,
                    from: friend,
                    from_name: "Nova Sample".into(),
                    text: "Can I join you?".into(), // i18n: not shown (made-up words)
                    at: NOW - 40 * 60,
                    around: vec![ReportLine { from: Party::You, text: "Room for one more?".into(), at: NOW - 5 * 3600 + 60 }], // i18n: not shown (made-up words)
                    own: false,
                };
                crate::pages::message_actions::open(ctx, m, egui::Rect::from_center_size(egui::pos2(400.0, 540.0), egui::vec2(10.0, 10.0)));
            }
        }
        "launcher-social-play-off" | "launcher-social-play-lit" | "launcher-social-play-fading" | "launcher-social-group-photo-notice" | "launcher-social-play-notice" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            let launcher = app.home_mut().launcher_mut();
            launcher.stand_in(NOW, "");
            if name == "launcher-social-play-off" {
                launcher.stand_in_play_hover(Some(&friend));
            }
        }
        "launcher-social-play-modal" => {
            social.stand_in(Conv::Person(friend.clone()), false, "");
            let launcher = app.home_mut().launcher_mut();
            launcher.stand_in(NOW, "");
            launcher.open_profile(ctx, &friend, egui::Rect::from_min_size(egui::pos2(960.0, 260.0), egui::vec2(300.0, 60.0)));
        }
        _ => social.stand_in(Conv::N4n0, false, "who's online?"), // i18n: not shown (made-up words)
    }
}
