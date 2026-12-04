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

pub(super) const NAMES: [&str; 34] = [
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
];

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
        data.source = orbiters_core::launcher::Source::SignedIn { user_id: ME.into(), name: "Sample Me".into() };
        let friend = data.friends[0].clone();
        // VRChat Plus on the made-up account, but for the scene of its hint.
        if let Some(me) = data.me.as_mut() {
            me.look.supporter = name != "launcher-social-picture-noplus";
        }
        let mut threads = BTreeMap::new();
        threads.insert(friend.id.clone(), if name == "launcher-social-photos" { photo_thread() } else { thread() });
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
        let mut reports = BTreeMap::new();
        if name == "launcher-social-reported" {
            reports.insert("not_c".to_string(), crate::parts::social::ReportState::Sent);
        }
        snapshot.social.set(Status { reports_open: Some(true), reports, account: Some(ME.into()), recent: vec![(friend.id.clone(), NOW - 40 * 60)], threads, names: BTreeMap::new(), history });
        *snapshot.launcher = data;
        scenarios.push(Scenario {
            name,
            page: if name.starts_with("launcher-switch-social") { Page::Home } else { Page::Social },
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
        let anchor = if name != "launcher-social-own-profile-status" { egui::Rect::from_min_size(egui::pos2(1012.0, 212.0), egui::vec2(140.0, 20.0)) } else { egui::Rect::from_min_size(egui::pos2(490.0, 332.0), egui::vec2(108.0, 32.0)) };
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
            use crate::parts::social::{ReportKind};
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
        _ => social.stand_in(Conv::N4n0, false, "who's online?"), // i18n: not shown (made-up words)
    }
}
