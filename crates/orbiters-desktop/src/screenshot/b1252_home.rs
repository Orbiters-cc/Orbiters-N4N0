//! `b1252-*` scenes (batch 1252): Wearing above Where on Home (a few avatars, many, pinned ones, one just pressed, one VRChat
//! refused, one that can no longer be worn, being read, none yet, signed out), and the avatar worn standing beside the content
//! (a made-up figure in its place: the content aside, the name and "Change animation", the gallery of animations). Run them at any
//! size (`--width`, `--height`, `--scale`), in Retro (`--appearance`) and in any language. Made-up avatars and pictures only.

use super::{Page, Scenario};
use crate::app::App;
use crate::controller::public_avatars::{Equip, EquipState, Why};
use crate::home_character::view::Lane;
use crate::parts::public_avatars::Wears;
use egui::{pos2, Color32, Rect};
use orbiters_core::avatar_history::WornAvatar;
use orbiters_core::settings::{AccountPins, PinnedAvatar};

const NAMES: [&str; 14] = ["Copper Owl", "Sunset Kitsune", "Rubber Duck", "Moss Fox (winter coat)", "Walking Toaster", "Paper Crane", "Tiny Dragon", "Glass Cat", "Retro Astronaut", "Moon Rabbit", "Cloud Whale", "Pixel Knight", "Velvet Moth", "Cactus Pal"]; // i18n: not shown (made-up avatars)
const ME: &str = "usr_00000000-0000-4000-8000-000000000009";

const SCENES: [&str; 22] = [
    "b1252-wearing",
    "b1252-wearing-few",
    "b1252-wearing-pinned",
    "b1252-wearing-refused",
    "b1252-wearing-gone",
    "b1252-wearing-none",
    "b1252-wearing-signed-out",
    "b1252-wearing-nothing",
    "b1252-wearing-hover",
    "b1252-wearing-in-game",
    "b1252-lane",
    "b1252-lane-gallery",
    "b1252-lane-scrolled",
    "b1252-lane-alone",
    // Pressed, and VRChat has not answered: its name and its mark in the row are the new one's.
    "b1252-lane-pressed",
    // The renderer's own picture: the made-up avatar of `orbiters_character::made_up`, or on this computer alone the one of a file
    // the reader wrote (`ORBITERS_SHOW_CHARACTER`, `orbiters-projects`' example `character`).
    "b1252-real",
    "b1252-real-headphones",
    "b1252-real-gallery",
    "b1252-setting",
    // An avatar pressed was not put on (batch 1316): the warning over Home, over another page, and signed out.
    "b1252-not-worn",
    "b1252-not-worn-elsewhere",
    "b1252-not-worn-signed-out",
];

fn real() -> std::sync::Arc<orbiters_character::format::Character> {
    crate::home_character::from_file().unwrap_or_else(|| std::sync::Arc::new(orbiters_character::made_up::character(orbiters_character::made_up::Build { fine: 3, ..orbiters_character::made_up::Build::DIGITIGRADE })))
}

/// Before frame `f` of a scene with the renderer: its worker is waited for.
pub(super) fn wait(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if (name.starts_with("b1252-real") || name.starts_with("b1252-figure-gallery") || name.starts_with("b1252-figure-own")) && (2..400).contains(&f) && !app.home_mut().character_mut().ready() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    super::b1252_figure::own(ctx, app, name, f);
    // (It opens beside a character that stands there.)
    if (name == "b1252-real-gallery" || name.starts_with("b1252-figure-gallery")) && f == 400 {
        crate::pages::home::figure::open(ctx, true);
    }
}

pub(super) fn id(n: usize) -> String {
    format!("avtr_00000000-0000-4000-8000-{n:012}")
}

fn avatars(count: usize) -> Vec<WornAvatar> {
    (0..count).map(|n| WornAvatar { id: id(n), name: NAMES[n % NAMES.len()].into(), picture: if n % 6 == 4 { String::new() } else { "made up".into() }, at: 1000 - n as i64, known: true, own: n % 2 == 0, gone: false }).collect()
}

/// Wearing as for somebody signed out of VRChat, the last press refused for `why` (batch 1260).
pub(super) fn wearing(ctx: &egui::Context, app: &mut App, why: Option<Why>) {
    app.home_mut().wearing_mut().stage(ctx, avatars(14), &super::orbit::avatar_portrait, why.map(|why| (NAMES[1].to_string(), why)));
}

/// Friends, places and avatars on a Home that is not the window's.
pub(super) fn people(ctx: &egui::Context, home: &mut crate::pages::home::State) {
    super::launcher::stand_in_home(ctx, home, super::launcher::data("launcher-list"));
    home.wearing_mut().stage(ctx, avatars(14), &super::orbit::avatar_portrait, None);
}

/// A figure of plain shapes where the character stands: as tall, its feet on the ground, wider than the lane as a tail is.
pub(super) fn figure(p: &egui::Painter, lane: Lane) {
    let (mid, tall) = ((lane.left + lane.right) * 0.5, lane.height);
    let at = |x: f32, y: f32| pos2(mid + x * tall, lane.floor - y * tall);
    let (dark, light) = (Color32::from_rgb(66, 74, 92), Color32::from_rgb(142, 156, 184));
    p.circle_filled(at(-0.26, 0.30), 0.085 * tall, dark);
    p.line_segment([at(-0.05, 0.42), at(-0.26, 0.30)], egui::Stroke::new(0.06 * tall, dark));
    for side in [-1.0, 1.0] {
        p.line_segment([at(0.05 * side, 0.46), at(0.07 * side, 0.015)], egui::Stroke::new(0.075 * tall, dark));
        p.line_segment([at(0.11 * side, 0.74), at(0.17 * side, 0.46)], egui::Stroke::new(0.05 * tall, dark));
        p.add(egui::Shape::convex_polygon(vec![at(0.03 * side, 0.97), at(0.10 * side, 0.93), at(0.12 * side, 1.08)], dark, egui::Stroke::NONE));
    }
    p.rect_filled(Rect::from_min_max(at(-0.11, 0.80), at(0.11, 0.42)), 0.06 * tall, light);
    p.circle_filled(at(0.0, 0.90), 0.10 * tall, light);
    for side in [-1.0, 1.0] {
        p.circle_filled(at(0.035 * side, 0.91), 0.013 * tall, Color32::BLACK);
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    if name == "b1252-setting" {
        return app.open_settings("appearance.home-avatar", 0.0);
    }
    if name == "b1252-not-worn-elsewhere" {
        return;
    }
    // The friends and Where, as for somebody signed in; without them (signed out, "alone"), the content has their room.
    if !matches!(name, "b1252-wearing-signed-out" | "b1252-wearing-nothing" | "b1252-lane-alone") {
        super::launcher::stand_in(ctx, app, super::launcher::data("launcher-list"));
    }
    let home = app.home_mut();
    let list = match name {
        "b1252-wearing-few" => avatars(2),
        "b1252-wearing-none" | "b1252-wearing-nothing" => Vec::new(),
        "b1252-wearing-gone" => {
            let mut list = avatars(9);
            list[1].gone = true;
            list[4].gone = true;
            list
        }
        _ => avatars(14),
    };
    let refused = (name == "b1252-wearing-refused").then(|| (NAMES[2].to_string(), Why::NotAllowed)).or_else(|| (name == "b1252-wearing-signed-out").then(|| (NAMES[1].to_string(), Why::SignIn)));
    home.wearing_mut().stage(ctx, list, &super::orbit::avatar_portrait, refused);
    if name.starts_with("b1252-lane") {
        home.character_mut().stand_in(figure, "nose-boop");
    }
    if name.starts_with("b1252-real") {
        home.character_mut().give(ctx, real(), if name.ends_with("headphones") { "headphones-on" } else { "stroll-in" });
    }
    if name == "b1252-lane-gallery" {
        crate::pages::home::figure::open(ctx, true);
    }
}

/// Why the avatar pressed was not put on, in the scenes that warn of it.
fn not_worn(name: &str) -> Option<Why> {
    match name {
        "b1252-not-worn" | "b1252-not-worn-elsewhere" => Some(Why::DidNotFollow),
        "b1252-not-worn-signed-out" => Some(Why::SignIn),
        _ => None,
    }
}

/// Home of somebody made up who is signed in and wears an avatar.
pub(crate) fn signed_in(home: &mut crate::state::Snapshot) {
    home.account.state = crate::state::AccountState::SignedIn { username: "tester".into() };
    home.vrchat.running = false;
    home.vrchat_login.allowed = true;
    home.vrchat_login.user = serde_json::from_value(serde_json::json!({"id": ME, "displayName": "SampleMember"})).ok();
    home.vrchat_login.verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: Some(ME.into()) });
    home.public_avatars.wears = Some(Wears { user: None, avatar: id(0) });
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut home = scenarios.iter().find(|s| s.name == "home").map(|s| s.snapshot.clone()).unwrap_or_else(|| scenarios[0].snapshot.clone());
    signed_in(&mut home);
    for name in SCENES {
        let mut s = home.clone();
        let mut pointer = None;
        match name {
            "b1252-wearing-pinned" => {
                let pin = |n: usize| PinnedAvatar { id: id(n), name: NAMES[n].into(), picture: String::new() };
                s.settings.home.pins = vec![AccountPins { account: ME.into(), avatars: vec![pin(6), pin(3)] }];
            }
            "b1252-lane-pressed" => s.public_avatars.equip = Some(Equip { id: id(2), name: NAMES[2].into(), state: EquipState::Busy, serial: 1, previous: None, undo_of: None, account: None }),
            "b1252-wearing-none" => s.public_avatars.wears = None,
            "b1252-wearing-signed-out" | "b1252-wearing-nothing" | "b1252-not-worn-signed-out" => s.vrchat_login.user = None,
            "b1252-wearing-in-game" => {
                s.vrchat.running = true;
                s.n4n0.avatar_id = Some(id(2));
            }
            "b1252-wearing-hover" => pointer = Some(pos2(420.0, 190.0)),
            _ => {}
        }
        if let Some(why) = not_worn(name) {
            use crate::controller::avatar_gun::{Card, CardKind, Helps, Hint, NotWorn};
            let ten_minutes = 600_000;
            let helps = Some(if why.signs_in() { Helps::SignIn } else { Helps::TryAgain });
            let kind = CardKind::NotWorn(NotWorn { why: why.says_short(), worn: NAMES[0].into(), helps });
            s.avatar_gun.card = Some(Card { id: 1, kind, from: String::new(), avatar_id: id(2), avatar: NAMES[2].into(), thumbnail: String::new(), until_ms: crate::controller::unix_ms() + ten_minutes, for_ms: 2 * ten_minutes, hint: Hint::None });
        }
        scenarios.push(Scenario {
            name,
            page: if matches!(name, "b1252-setting" | "b1252-not-worn-elsewhere") { Page::Settings } else { Page::Home },
            snapshot: s,
            frames: if name.starts_with("b1252-real") { 480 } else { 90 },
            open_detail: false,
            toasts: vec![],
            pointer,
            scroll: if name == "b1252-lane-scrolled" { 420.0 } else { 0.0 },
            world: None,
            home: None,
            library: None,
        });
    }
}
