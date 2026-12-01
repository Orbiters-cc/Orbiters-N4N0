//! `public-avatars*` scenes (batch 1201 E): Public Avatars in the window (Home's place, its lists, the avatar picked and
//! Equip in each of its states, a search with no database connected, signed out) and the menus' sheet (`--only
//! public-avatars`: beside the Quick Menu on a screen and as a headset lays it, browsing, picked, typing, searched, signed
//! out, All tools offering it). Made-up avatars, names, makers and pictures only; nothing is asked of anyone.

use super::{Page, Scenario};
use crate::app::App;
use crate::controller::public_avatars::{Equip, EquipState, Why};
use crate::public_avatars::{sample, Checked, Kind, Load, Section};
use orbiters_core::avatar_search::{Platform, Rank};

const FEATURED: [&str; 14] = ["Neon Fox", "Paper Robot", "Mossy Golem", "Starlight Witch", "Tiny Dragon", "Glass Cat", "Retro Astronaut", "Moon Rabbit", "Cloud Whale", "Pixel Knight", "Velvet Moth", "Cactus Pal", "Paper Crane", "Neon Jelly"]; // i18n: not shown (made-up avatars)
const FAVORITES: [&str; 5] = ["Rubber Duck", "Walking Toaster", "A Very Long Avatar Name That Goes On And On", "Sunset Kitsune", "Copper Owl"]; // i18n: not shown (made-up avatars)
const FOUND: [&str; 7] = ["Paper Fox", "Fox Hoodie", "Arctic Fox", "Fennec Explorer", "Neon Fox", "Fox Spirit", "Desert Fox"]; // i18n: not shown (made-up avatars)

fn featured() -> Section {
    Section { kind: Kind::Featured, avatars: sample(&FEATURED, 0), load: Load::Ready { more: true }, note: None }
}
fn favorites() -> Section {
    Section { kind: Kind::Favorites, avatars: sample(&FAVORITES, 40), load: Load::Ready { more: false }, note: None }
}
fn found(note: bool) -> Section {
    let mut avatars = sample(&FOUND, 60);
    if note {
        // No database connected: only the names known here (featured, favourites) are found.
        avatars = sample(&["Neon Fox"], 0);
    }
    Section { kind: Kind::Found, avatars, load: Load::Ready { more: !note }, note: note.then(|| orbiters_i18n::tr(crate::public_avatars::NO_DATABASE).to_string()) }
}

/// The avatar a scene has picked (the second featured one) as VRChat said it.
fn picked() -> (String, Checked) {
    let a = sample(&FEATURED, 0).remove(1);
    (a.id.clone(), Checked::Public(a))
}

/// What a window scene shows: the query, the found list, the avatar picked, the Equip state.
fn staged(name: &str) -> Option<(&'static str, Option<Section>, bool)> {
    Some(match name {
        "public-avatars" | "public-avatars-equipping" | "public-avatars-worn" | "public-avatars-other-account" | "public-avatars-not-running" => ("", None, true),
        "public-avatars-browse" => ("", None, false),
        "public-avatars-search" => ("fox", Some(found(false)), true),
        "public-avatars-no-database" => ("neon", Some(found(true)), false),
        "public-avatars-signed-out" => ("", None, false),
        _ => return None,
    })
}

/// The scene's first frame: Home's Public Avatars open, its made-up lists and pictures.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    let Some((query, found, pick)) = staged(name) else { return };
    let signed_out = name == "public-avatars-signed-out";
    let off = |kind| Section { kind, avatars: Vec::new(), load: Load::Off(orbiters_i18n::tr(crate::public_avatars::SIGN_IN_LISTS).to_string()), note: None };
    let (featured, favorites) = if signed_out { (off(Kind::Featured), off(Kind::Favorites)) } else { (featured(), favorites()) };
    let picked = picked();
    let selected = pick.then(|| (picked.0.as_str(), picked.1.clone()));
    app.home_mut().open_public_avatars().stage(ctx, query, found, featured, favorites, selected, &super::orbit::avatar_portrait);
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // The service keeps a VRChat session only for the Orbiters member it was recorded for: these scenes record it for theirs
    // (`vrchat_kept::member` stands that member in, as the kept-* scenes do).
    let mut snapshot = scenarios[0].snapshot.clone();
    snapshot.account.state = crate::state::AccountState::SignedIn { username: "tester".into() };
    snapshot.vrchat_login.allowed = true;
    snapshot.vrchat_login.user = serde_json::from_value(serde_json::json!({"id": "usr_00000000-0000-4000-8000-000000000009", "displayName": "SampleMember"})).ok();
    snapshot.vrchat_login.verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: Some("usr_00000000-0000-4000-8000-000000000009".into()) });
    snapshot.vrchat.running = true;
    snapshot.vrchat.world.local_player = Some("SampleMember".into());
    snapshot.vrchat.world.players.insert("usr_00000000-0000-4000-8000-000000000009".into(), "SampleMember".into());
    let scene = |name: &'static str, snapshot: crate::state::Snapshot| Scenario {
        name,
        page: Page::Home,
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
    };
    let id = picked().0;
    for name in ["public-avatars", "public-avatars-browse", "public-avatars-search", "public-avatars-no-database"] {
        scenarios.push(scene(name, snapshot.clone()));
    }
    let with = |state: EquipState| {
        let mut s = snapshot.clone();
        s.public_avatars.equip = Some(Equip { id: id.clone(), name: "Paper Robot".into(), state, serial: 1 }); // i18n: not shown (a made-up avatar)
        s
    };
    scenarios.push(scene("public-avatars-equipping", with(EquipState::Busy)));
    scenarios.push(scene("public-avatars-worn", with(EquipState::Worn)));
    scenarios.push(scene("public-avatars-other-account", with(EquipState::Failed(Why::OtherAccount))));
    let mut not_running = snapshot.clone();
    not_running.vrchat.running = false;
    scenarios.push(scene("public-avatars-not-running", not_running));
    let mut signed_out = snapshot.clone();
    signed_out.vrchat_login.user = None;
    scenarios.push(scene("public-avatars-signed-out", signed_out));
}

/// `--only public-avatars`: the menus' sheet in each of its states, on a screen (`-desk`) and in a headset (`-vr`), and All
/// tools offering it. The language is the run's (`--language`).
pub(super) fn sheet_shots(out: &std::path::Path) -> anyhow::Result<()> {
    use crate::overlay::orbit::panels::{public_avatars_sheet, Action, Facts, Sheet};
    use orbiters_core::avatar_search::Filters;
    use orbiters_n4n0_core::menu::KeyboardLayout;
    let lang = orbiters_i18n::language().tag();
    let hd = egui::vec2(1280.0, 720.0);
    let desk = Facts { n4n0: true, desktop: true, beside_wing: true, ..Default::default() };
    let vr = Facts { desktop: false, vr_close: true, beside_wing: false, ..desk.clone() };
    let mut snap = crate::state::Snapshot::new(Default::default());
    snap.vrchat_login.allowed = true;
    snap.vrchat_login.user = serde_json::from_value(serde_json::json!({"id": "usr_00000000-0000-4000-8000-000000000009", "displayName": "SampleMember"})).ok();
    snap.vrchat.running = true;
    snap.vrchat.world.local_player = Some("SampleMember".into());
    snap.vrchat.world.players.insert("usr_00000000-0000-4000-8000-000000000009".into(), "SampleMember".into());
    let (id, checked) = picked();
    let facts_with = |query: &str, found: Option<Section>, signed_in: bool, pick: bool, typing: bool, snap: &crate::state::Snapshot, filters: Filters| {
        let mut g = crate::public_avatars::Gallery::default();
        g.filters = filters;
        let off = |kind| Section { kind, avatars: Vec::new(), load: Load::Off(orbiters_i18n::tr(crate::public_avatars::SIGN_IN_LISTS).to_string()), note: None };
        let (featured, favorites) = if signed_in { (featured(), favorites()) } else { (off(Kind::Featured), off(Kind::Favorites)) };
        g.stand_in(query, found, featured, favorites, pick.then(|| (id.as_str(), checked.clone())));
        public_avatars_sheet::facts(&g, snap, typing, KeyboardLayout::Qwerty)
    };
    let facts_of = |query: &str, found: Option<Section>, signed_in: bool, pick: bool, typing: bool, snap: &crate::state::Snapshot| facts_with(query, found, signed_in, pick, typing, snap, Filters::default());
    let mut filtered_snap = snap.clone();
    filtered_snap.public_avatars.equip = Some(Equip { id: id.clone(), name: "Paper Robot".into(), state: EquipState::Busy, serial: 1 }); // i18n: not shown (a made-up avatar)
    let mut signed_out = snap.clone();
    signed_out.vrchat_login.user = None;
    let mut not_public = facts_of("", None, true, true, false, &snap);
    if let Some(sel) = not_public.selected.as_mut() {
        sel.1 = Checked::NotPublic;
    }
    not_public.equip = not_public.selected.as_ref().map(|(a, c, _)| crate::public_avatars::equip_view(&snap, &a.id, c, None));
    let quest = facts_with("", None, true, true, false, &snap, Filters { platform: Some(Platform::Android), at_least: Some(Rank::Good) });
    let scenes: Vec<(&str, public_avatars_sheet::AvatarsFacts, f32, Option<Action>)> = vec![
        ("browse", facts_of("", None, true, false, false, &snap), 0.0, Some(Action::PublicAvatarPick(4))),
        ("picked", facts_of("", None, true, true, false, &snap), 0.0, Some(Action::PublicAvatarEquip)),
        ("scrolled", facts_of("", None, true, true, false, &snap), 560.0, None),
        ("typing", facts_of("fox", Some(found(false)), true, false, true, &snap), 0.0, Some(Action::PublicAvatarKey('x'))),
        ("searched", facts_of("fox", Some(found(false)), true, true, false, &snap), 0.0, None),
        ("no-database", facts_of("neon", Some(found(true)), true, false, false, &snap), 0.0, None),
        ("equipping", facts_of("", None, true, true, false, &filtered_snap), 0.0, None),
        ("not-public", not_public, 0.0, None),
        ("filters", quest, 0.0, Some(Action::PublicAvatarPlatform)),
        ("signed-out", facts_of("", None, false, false, false, &signed_out), 0.0, Some(Action::ConnectVrchat)),
    ];
    for (form, base) in [("desk", &desk), ("vr", &vr)] {
        for (state, f, scroll, pointed) in &scenes {
            let page = Facts { sheet: Some(Sheet::PublicAvatars), sheet_title: "Public Avatars".into(), public_avatars: f.clone(), gallery_scroll: *scroll, pointed: *pointed, ..base.clone() }; // i18n: not shown (the sheet's title as the run staged it)
            super::orbit::public_avatars_scene(&format!("public-avatars-sheet-{state}-{form}-{lang}"), out, hd, &page, *pointed)?;
        }
        let all = Facts { sheet: Some(Sheet::All), sheet_title: "All tools".into(), pointed: Some(Action::PublicAvatars), ..base.clone() }; // i18n: not shown (the sheet's title as the run staged it)
        super::orbit::public_avatars_all_tools(&format!("public-avatars-all-tools-{form}-{lang}"), out, hd, &all)?;
    }
    Ok(())
}
