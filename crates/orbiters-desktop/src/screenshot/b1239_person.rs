//! Batch 1239, a person's window (appended to the scenario list), everyone and every group in it made up:
//! - `launcher-b1239-groups`: a friend's groups, at the end of what scrolls;
//! - `launcher-b1239-own-groups`: the account's own, two hundred of them, a cross on those it does not own;
//! - `launcher-b1239-leave`: the question before one is left;
//! - `launcher-b1239-leaving`: one left, one on its way, one behind it, one VRChat refused;
//! - `launcher-b1239-no-groups`, `-groups-reading`, `-groups-failed`;
//! - `launcher-b1239-stranger`: someone who is no friend;
//! - `launcher-b1239-worn-1`, `-2`, `-3`: a frame, a nameplate and an effect that move, three moments of them; `-still`: with
//!   nothing that moves;
//! - `launcher-b1239-own-worn`: the account's own window with a banner and all three; `launcher-b1239-plain`, `-own-plain`: a
//!   friend's and its own with none of it, no banner either;
//! - `launcher-b1239-own-elsewhere`: its own while VRChat is used through another computer: the crosses are greyed;
//! - `b1239-group-visitor`: the page of a group the account is not in; `-group-visitor-elsewhere`, `-group-elsewhere`: that
//!   one, and one the account manages (a member's roles open), through another computer: what acts is greyed.

use super::{App, Scenario};
use egui::{pos2, vec2, Rect, TextureOptions};
use image::{Rgba, RgbaImage};
use orbiters_core::launcher::*;
use std::collections::HashMap;

const NOVA: &str = "usr_00000000-0000-4000-8000-000000000001";
const RIVER: &str = "usr_00000000-0000-4000-8000-000000000919";
const OTHER: &str = "usr_00000000-0000-4000-8000-000000000777";

/// The frames a scene runs, and how far what is under the pointer is scrolled.
const SCENES: [(&str, u32, f32); 16] = [
    ("launcher-b1239-groups", 130, 4000.0),
    ("launcher-b1239-own-groups", 130, 700.0),
    ("launcher-b1239-leave", 130, 0.0),
    ("launcher-b1239-leaving", 130, 4000.0),
    ("launcher-b1239-no-groups", 130, 4000.0),
    ("launcher-b1239-groups-reading", 130, 4000.0),
    ("launcher-b1239-groups-failed", 130, 4000.0),
    ("launcher-b1239-stranger", 130, 0.0),
    ("launcher-b1239-worn-1", 130, 0.0),
    ("launcher-b1239-worn-2", 148, 0.0),
    ("launcher-b1239-worn-3", 166, 0.0),
    ("launcher-b1239-worn-still", 130, 0.0),
    ("launcher-b1239-own-worn", 130, 0.0),
    ("launcher-b1239-plain", 130, 0.0),
    ("launcher-b1239-own-plain", 130, 0.0),
    ("launcher-b1239-own-elsewhere", 130, 0.0),
];

/// The scenes of a group's page, and the scene of the groups' own each starts as.
/// (`-elsewhere`: through a computer that only reads for this one; `-through`: one that does what is pressed here.)
const GROUP_SCENES: [(&str, &str); 6] = [
    ("b1239-group-visitor", "groups-home-several"),
    ("b1239-group-visitor-elsewhere", "groups-home-several"),
    ("b1239-group-elsewhere", "groups-members-roles"),
    ("b1239-group-through", "groups-members-roles"),
    ("b1239-group-role-through", "groups-roles-edit-managing"),
    ("b1239-group-post-through", "groups-posts-group-photo"),
];

use crate::controller::vrchat_login::{Acts, Through};

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let find = |name: &str| scenarios.iter().find(|s| s.name == name).map(|s| (s.page, s.snapshot.clone(), s.scroll));
    let mut add = Vec::new();
    if let Some((page, snapshot, _)) = find("launcher-modal") {
        for (name, frames, scroll) in SCENES {
            let mut snapshot = snapshot.clone();
            *snapshot.launcher = super::launcher::data(name);
            add.push(Scenario { name, page, snapshot, frames, open_detail: false, toasts: vec![], pointer: (scroll != 0.0).then_some(pos2(800.0, 560.0)), scroll, world: None, home: None, library: None });
        }
    }
    for (name, from) in GROUP_SCENES {
        if let Some((page, mut snapshot, scroll)) = find(from) {
            let acts = name.ends_with("-through");
            if acts || name.ends_with("-elsewhere") {
                snapshot.vrchat_login.through = Some(Through { device: "made-up".into(), name: "Studio PC".into(), live: true, acts: if acts { Acts::Does } else { Acts::Reads } });
                // (Verified for the member the scene's service stands in as signed in: otherwise it takes the sign-in away.)
                let user = snapshot.vrchat_login.user.as_ref().map(|u| u.id.clone());
                snapshot.vrchat_login.verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user });
            }
            add.push(Scenario { name, page, snapshot, frames: 110, open_detail: false, toasts: vec![], pointer: (scroll != 0.0).then_some(pos2(800.0, 560.0)), scroll, world: None, home: None, library: None });
        }
    }
    scenarios.extend(add);
}

/// `n` made-up groups: the first represented, every fifth the person's own (`owner`), every third shared.
fn groups(n: usize, owner: &str) -> Vec<PersonGroup> {
    const NAMES: [&str; 12] = ["Lantern Garden", "Moth & Moon", "Night Builders", "Pixel Foxes", "Quiet Rooftops", "Sunday Dancers", "The Long Name of a Group That Meets Every Second Friday", "Tiny Trains", "Tea at Four", "Harbor Lights", "Cloud Climbers", "Paper Boats"];
    (0..n)
        .map(|i| PersonGroup {
            id: format!("grp_00000000-0000-4000-8000-{i:012}"),
            name: if i < NAMES.len() { NAMES[i].into() } else { format!("{} {}", NAMES[i % NAMES.len()], i / NAMES.len() + 1) },
            short_code: format!("MADE{i}"),
            discriminator: "0001".into(),
            icon: format!("sample://icon/{}", 20 + i % 14),
            banner: if i % 4 == 3 { String::new() } else { format!("sample://world/{}", i % 6) },
            members: Some([12, 1, 4_310, 86, 230, 57, 19_400, 7][i % 8]),
            owner: if i % 5 == 1 { owner.into() } else { OTHER.into() },
            represented: i == 0,
            shared: i % 3 == 2,
        })
        .collect()
}

/// What the scenes' data says beside everyone's of the launcher's pictures.
pub(super) fn dress(name: &str, s: &mut LauncherState) {
    // (The scenes of batch 1217 with someone met in a room: read, no friend, no groups.)
    if matches!(name, "launcher-b1217-together-loading" | "launcher-b1217-together-failed" | "launcher-b1217-together-met") {
        s.profile = Some(Profile { friend: Friend { id: RIVER.into(), name: "River".into(), ..Default::default() }, stranger: true, groups: PersonGroups::Shown(Vec::new()), ..Default::default() });
    }
    let Some(scene) = name.strip_prefix("launcher-b1239-") else { return };
    s.invites.clear();
    s.boops.clear();
    let mut me = s.me.clone().unwrap_or_default();
    // What is worn, moving or still.
    let all = |moves: bool| {
        let worn = |what: &str| Decoration { still: format!("sample://worn/{what}/still"), moving: if moves { format!("sample://worn/{what}") } else { String::new() }, ..Default::default() };
        Worn { icon_frame: Some(worn("ring")), nameplate: Some(Decoration { colours: Some([[24, 60, 92], [150, 84, 190]]), ..worn("plate") }), effect: Some(worn("effect")) }
    };
    let bare = |look: &mut Look| *look = Look { icon: look.icon.clone(), rank: look.rank, ..Default::default() };
    match scene {
        "own-worn" | "own-plain" => {
            bare(&mut me.look);
            let worn = scene == "own-worn";
            if worn {
                me.look.banner = "sample://world/2".into();
            }
            let shown = groups(9, &me.id);
            s.profile = Some(Profile { friend: me, bio: "Made-up account for drawing the page.".into(), date_joined: "2021-04-01".into(), groups: PersonGroups::Shown(shown), worn: if worn { all(true) } else { Worn::default() }, ..Default::default() });
        }
        "own-groups" | "leave" | "leaving" | "own-elsewhere" => {
            s.elsewhere = scene == "own-elsewhere";
            let n = if scene == "own-groups" { 200 } else { 9 };
            let shown = groups(n, &me.id);
            if scene == "leaving" {
                let to = |i: usize, step: LeaveStep| Leaving { group: shown[i].id.clone(), step };
                s.leaving = vec![to(0, LeaveStep::Left), to(2, LeaveStep::Refused(orbiters_i18n::tr("VRChat did not let you leave this group.").into())), to(3, LeaveStep::Sending), to(4, LeaveStep::Waiting)];
            }
            s.profile = Some(Profile { friend: me, bio: "Made-up account for drawing the page.".into(), date_joined: "2021-04-01".into(), groups: PersonGroups::Shown(shown), ..Default::default() });
        }
        "stranger" => {
            let friend = Friend { id: RIVER.into(), name: "River".into(), status_text: "Wandering between worlds".into(), look: Look { icon: "sample://icon/33".into(), banner: "sample://portrait/4".into(), rank: Rank::KnownUser, ..Default::default() }, ..Default::default() };
            s.profile = Some(Profile { friend, bio: "Made-up person for drawing the page. Takes the last train and the first picture.".into(), languages: vec!["eng".into(), "jpn".into()], date_joined: "2019-08-12".into(), stranger: true, groups: PersonGroups::Shown(groups(5, OTHER)), ..Default::default() });
        }
        _ => {
            let Some(p) = s.profile.as_mut() else { return };
            p.loading = false;
            p.groups = match scene {
                "no-groups" => PersonGroups::Shown(Vec::new()),
                "groups-reading" => PersonGroups::Reading,
                "groups-failed" => PersonGroups::Failed(orbiters_i18n::tr!("VRChat is rate limiting requests. Try again in {seconds} seconds.", seconds = 30)),
                _ => PersonGroups::Shown(groups(24, OTHER)),
            };
            if scene.starts_with("worn") {
                p.worn = all(scene != "worn-still");
            }
            if scene == "plain" {
                bare(&mut p.friend.look);
                p.picture = String::new();
                p.worn = Worn::default();
            }
        }
    }
}

/// One moment (`k` from 0 to 1) of a made-up decoration, `large` times its size.
fn worn(what: &str, k: f32, large: u32) -> RgbaImage {
    use std::f32::consts::TAU;
    let (w, h) = match what {
        "ring" => (256, 256),
        "plate" => (320, 96),
        _ => (280, 560),
    };
    let (w, h) = (w * large, h * large);
    RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let ink = |r: f32, g: f32, b: f32, a: f32| Rgba([r, g, b, a].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8));
        match what {
            // Eight lights going round a thin ring.
            "ring" => {
                let (dx, dy) = (fx - 0.5, fy - 0.5);
                let d = (dx * dx + dy * dy).sqrt();
                let around = (dy.atan2(dx) / TAU + 1.0 - k / 8.0).fract() * 8.0;
                let light = (1.0 - (around.fract() - 0.5).abs() * 4.0).max(0.0) * (1.0 - ((d - 0.45) / 0.045).abs()).max(0.0);
                let ring = (1.0 - ((d - 0.45) / 0.018).abs()).clamp(0.0, 1.0);
                ink(0.55 + 0.45 * light, 0.75 + 0.2 * light, 1.0, (0.8 * ring).max(light))
            }
            // Waves coming from the right.
            "plate" => {
                let wave = ((fx * 2.0 + k + fy * 0.6) * TAU).sin() * 0.5 + 0.5;
                ink(0.95, 0.8, 1.0, wave.powi(4) * 0.7 * fx)
            }
            // Petals falling at both sides.
            _ => {
                let mut a = 0.0f32;
                for n in 0..14u32 {
                    let side = if n % 2 == 0 { 0.09 } else { 0.91 };
                    let at = (n as f32 * 0.0731 + k).fract() * 1.1 - 0.05;
                    let sway = ((at * 2.0 + n as f32 * 0.3) * TAU).sin() * 0.06;
                    let (dx, dy) = ((fx - side - sway) / 0.028, (fy - (n as f32 * 0.37 + at).fract()) / 0.011);
                    a = a.max(1.0 - (dx * dx + dy * dy));
                }
                ink(1.0, 0.72, 0.84, a * 2.0)
            }
        }
    })
}

/// What moves, as the files VRChat has for it: 24 moments at 20 a second.
fn made(large: u32) -> HashMap<String, Vec<u8>> {
    const N: usize = 24;
    let file = |what: &str| crate::pages::launcher::decor::made::webp(&(0..N).map(|i| worn(what, i as f32 / N as f32, large)).collect::<Vec<_>>(), 50);
    ["ring", "plate", "effect"].into_iter().map(|what| (format!("sample://worn/{what}"), file(what))).collect()
}

/// `base` with everyone of the scene `launcher-b1239-<scene>` (also the bench's, `--gpu-bench frametime --person`).
pub(crate) fn dressed(base: &crate::state::Snapshot, scene: &str) -> crate::state::Snapshot {
    let mut snapshot = base.clone();
    *snapshot.launcher = super::launcher::data(&format!("launcher-b1239-{scene}"));
    snapshot
}

/// The scene's staging before frame `f`, what moves `large` times its size: the bench's.
pub(crate) fn act(ctx: &egui::Context, app: &mut App, scene: &str, snapshot: &crate::state::Snapshot, f: u32, large: u32) {
    let name = format!("launcher-b1239-{scene}");
    super::launcher::stage(ctx, app, &name, f, 150, f64::from(f) / 60.0);
    stage(ctx, app, &name, snapshot, f);
    if f == 0 && large > 1 {
        app.home_mut().launcher_mut().provide_worn(made(large));
    }
}

/// Opens a friend's window as the scenes do at their 30th frame, now: the bench's.
pub(crate) fn open(ctx: &egui::Context, app: &mut App) {
    let state = app.home_mut().launcher_mut();
    state.open_profile(ctx, NOVA, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
    state.stand_in_heatmap(orbiters_core::presence_history::sample_heatmap(NOVA, orbiters_core::presence_history::Period::Days90, 1_795_000_000));
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &crate::state::Snapshot, f: u32) {
    if let Some((_, from)) = GROUP_SCENES.iter().find(|(scene, _)| *scene == name) {
        super::groups::stage(ctx, app, from, snapshot, f);
        if f == 0 && *from == "groups-home-several" {
            let state = app.home_mut().groups_mut();
            for url in ["sample://world/3", "sample://icon/25"] {
                crate::pages::groups::stage::picture(ctx, state, url, super::launcher::picture(url));
            }
            crate::pages::groups::stage::visitor(state, orbiters_core::group_explore::Found { id: "grp_00000000-0000-4000-8000-000000000301".into(), name: "Lantern Garden".into(), short_code: "MADE0".into(), discriminator: "0001".into(), description: "A made-up group for drawing the page. Lights by the water every Saturday, tea before, slow songs after. Newcomers are walked around by whoever is there first.".into(), icon_url: "sample://icon/25".into(), banner_url: "sample://world/3".into(), member_count: Some(4_310), online_count: Some(48), join_state: "request".into(), membership: String::new(), languages: vec!["eng".into(), "fra".into()] });
        }
        return;
    }
    let Some(scene) = name.strip_prefix("launcher-b1239-") else { return };
    let state = app.home_mut().launcher_mut();
    if f == 0 {
        for url in (0..6).map(|n| format!("sample://world/{n}")).chain((20..34).map(|n| format!("sample://icon/{n}"))).chain(["sample://portrait/4".to_string()]) {
            let texture = ctx.load_texture(url.clone(), super::launcher::picture(&url), TextureOptions::LINEAR);
            state.provide_picture(&url, texture);
        }
        if scene.contains("worn") {
            for what in ["ring", "plate", "effect"] {
                let still = worn(what, 0.0, 1);
                let image = egui::ColorImage::from_rgba_unmultiplied([still.width() as usize, still.height() as usize], still.as_raw());
                let url = format!("sample://worn/{what}/still");
                state.provide_picture(&url, ctx.load_texture(url.clone(), image, TextureOptions::LINEAR));
            }
            state.provide_worn(made(1));
        }
    }
    let from = Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0));
    if f == 30 {
        match scene {
            "own-groups" | "leave" | "leaving" | "own-worn" | "own-plain" | "own-elsewhere" => {
                let me = super::launcher::data(name).me.map(|m| m.id).unwrap_or_default();
                state.open_profile(ctx, &me, from);
            }
            "stranger" => {
                state.open_met_profile(ctx, RIVER, "River", from);
                state.stand_in_shared(super::launcher::shared_visits());
            }
            _ => {
                state.open_profile(ctx, NOVA, from);
                state.stand_in_heatmap(orbiters_core::presence_history::sample_heatmap(NOVA, orbiters_core::presence_history::Period::Days90, 1_795_000_000));
            }
        }
    }
    if scene == "leave" && f == 70 {
        state.stand_in_leaving(ctx, &groups(9, "")[2]);
    }
}
