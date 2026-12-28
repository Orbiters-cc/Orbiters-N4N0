//! `public-avatars*` scenes (batch 1201 E): Public Avatars in the window (Home's place, its lists, the avatar picked with
//! all VRChat says of it and Equip in each of its states, a search with no database connected, a maker's list, the avatars
//! worn, the filters, few and many results down to the window's foot, signed out) and the menus' sheet (`--only
//! public-avatars`: beside the Quick Menu on a screen and as a headset lays it, the same states, All tools offering it).
//! Made-up avatars, names, makers and pictures only; nothing is asked of anyone.

use super::{Page, Scenario};
use crate::app::App;
use crate::controller::public_avatars::{Equip, EquipState, FavoriteGroup, Favorites, Why, Worn};
use crate::public_avatars::{sample, sample_details, Checked, Kind, Load, Section, Staged};
use orbiters_core::avatar_search::{Author, Filters, Platform, Platforms, Rank, Sort};

const FEATURED: [&str; 14] = ["Neon Fox", "Paper Robot", "Mossy Golem", "Starlight Witch", "Tiny Dragon", "Glass Cat", "Retro Astronaut", "Moon Rabbit", "Cloud Whale", "Pixel Knight", "Velvet Moth", "Cactus Pal", "Paper Crane", "Neon Jelly"]; // i18n: not shown (made-up avatars)
const WORN: [&str; 5] = ["Copper Owl", "Sunset Kitsune", "Rubber Duck", "Walking Toaster", "A Very Long Avatar Name That Goes On And On"]; // i18n: not shown (made-up avatars)
const FAVORITES: [&str; 4] = ["Glass Cat", "Frost Lynx", "Ink Hare", "Bubble Golem"]; // i18n: not shown (made-up avatars)
const FOUND: [&str; 7] = ["Paper Fox", "Fox Hoodie", "Arctic Fox", "Fennec Explorer", "Neon Fox", "Fox Spirit", "Desert Fox"]; // i18n: not shown (made-up avatars)

fn ready(kind: Kind, avatars: Vec<orbiters_core::avatar_search::PublicAvatar>, more: bool) -> Section {
    Section { kind, avatars, load: Load::Ready { more }, note: None }
}

/// The avatar a scene picks (the second featured one), with all VRChat would say of it.
fn picked() -> (String, Checked) {
    let a = sample(&FEATURED, 0).remove(1);
    (a.id.clone(), Checked::Public(Box::new(sample_details(&a))))
}

pub(super) fn picked_id() -> String {
    picked().0
}

/// The page with that avatar picked, for somebody signed out of VRChat (batch 1260).
pub(super) fn stage_picked(ctx: &egui::Context, app: &mut App) {
    app.home_mut().open_public_avatars().stage(ctx, staged("picked", false), &super::orbit::avatar_portrait);
}

/// The maker of the featured ones at 0 and 4 (Maker Of Foxes).
fn maker() -> Author {
    let a = sample(&FEATURED, 0).remove(0);
    Author { id: a.author_id, name: a.author }
}

/// What a scene shows (window or sheet), by the scene's state.
fn staged(state: &str, signed_in: bool) -> Staged {
    let off = |kind| Section { kind, avatars: Vec::new(), load: Load::Off(orbiters_i18n::tr(crate::public_avatars::SIGN_IN_LISTS).to_string()), note: None };
    let browse = |featured: usize| Staged {
        featured: Some(if signed_in { ready(Kind::Featured, sample(&FEATURED[..featured], 0), featured == FEATURED.len()) } else { off(Kind::Featured) }),
        worn: Some(ready(Kind::Worn, sample(&WORN, 20), false)),
        favorites: Some(if signed_in { ready(Kind::Favorites, sample(&FAVORITES, 40), false) } else { off(Kind::Favorites) }),
        ..Staged::default()
    };
    let pick = || Some(picked());
    match state {
        "browse" => browse(FEATURED.len()),
        "few" => Staged { featured: Some(ready(Kind::Featured, sample(&FEATURED[..2], 0), false)), worn: Some(ready(Kind::Worn, Vec::new(), false)), favorites: Some(ready(Kind::Favorites, sample(&FAVORITES[..1], 40), false)), selected: pick(), ..Staged::default() },
        "search" => Staged { query: "fox".into(), found: Some(ready(Kind::Found, sample(&FOUND, 60), true)), selected: pick(), ..browse(FEATURED.len()) },
        "no-database" => Staged {
            query: "neon".into(),
            found: Some(Section { note: Some(orbiters_i18n::tr(crate::public_avatars::NO_DATABASE).to_string()), ..ready(Kind::Found, sample(&["Neon Fox"], 0), false) }),
            ..browse(FEATURED.len())
        },
        "maker" => {
            let mut s = browse(FEATURED.len());
            s.author = Some((maker(), Section { note: Some(orbiters_i18n::tr(crate::public_avatars::AUTHOR_LIMITED).to_string()), ..ready(Kind::Author, sample(&["Arctic Fox", "Paper Fox"], 100), false) }));
            s.selected = pick();
            s
        }
        "filters" => Staged { filters: Filters { platforms: Platforms { pc: true, android: true, ..Default::default() }, at_least: Some(Rank::Good), updated_within: Some(365), style: Some("Furry".into()), sort: Sort::Updated, ..Default::default() }, selected: pick(), ..browse(FEATURED.len()) },
        "signed-out" => browse(FEATURED.len()),
        // Picked, in each of Equip's states.
        _ => Staged { selected: pick(), ..browse(FEATURED.len()) },
    }
}

/// The window scenes: their names and states.
const WINDOW: [(&str, &str); 19] = [
    ("public-avatars", "picked"),
    ("public-avatars-browse", "browse"),
    ("public-avatars-few", "few"),
    ("public-avatars-search", "search"),
    ("public-avatars-no-database", "no-database"),
    ("public-avatars-maker", "maker"),
    ("public-avatars-filters", "filters"),
    ("public-avatars-equipping", "picked"),
    ("public-avatars-worn", "picked"),
    ("public-avatars-other-account", "picked"),
    ("public-avatars-not-running", "picked"),
    ("public-avatars-signed-out", "signed-out"),
    ("public-avatars-scrolled", "browse"),
    // Batch 1216 [14] [15]: worn at VRChat's next start (several profiles: the account named), Undo, gone back, the
    // favourites (the star, its list open, a card's badge).
    ("public-avatars-not-running-several", "picked"),
    ("public-avatars-chosen", "picked"),
    ("public-avatars-undone", "picked"),
    ("public-avatars-favorite", "picked"),
    ("public-avatars-favorite-list", "picked"),
    // Signed out with an avatar picked: Wear it leads to the sign-in and says so.
    ("public-avatars-signed-out-picked", "picked"),
];

/// The account's avatar favourites as read (made up): four lists, one full, one past what the account may use; the picked
/// avatar in "Party" when `picked_in`, the favourites' list and a featured one in it either way.
fn favorites(picked_in: bool) -> Favorites {
    use orbiters_core::vrchat_api::AvatarFavorite;
    let user = "usr_00000000-0000-4000-8000-000000000009";
    let group = |tag: &str, name: &str, usable| FavoriteGroup { tag: tag.into(), name: name.into(), usable };
    let mut avatars: Vec<AvatarFavorite> = sample(&FAVORITES, 40).into_iter().chain(sample(&FEATURED[4..5], 4)).enumerate().map(|(n, a)| AvatarFavorite { id: format!("fvrt_{n:04}"), avatar: a.id, group: "avatars1".into() }).collect();
    avatars.extend((0..50).map(|n| AvatarFavorite { id: format!("fvrt_full{n:04}"), avatar: format!("avtr_00000000-0000-4000-8000-{:012}", 700 + n), group: "avatars2".into() }));
    if picked_in {
        avatars.push(AvatarFavorite { id: "fvrt_picked".into(), avatar: picked().0, group: "avatars1".into() });
    }
    Favorites {
        user: Some(user.into()),
        groups: vec![group("avatars1", "Party", true), group("avatars2", "Cozy nights", true), group("avatars3", "Favorites 3", true), group("avatars4", "Old VRC+ list", false)], // i18n: not shown (made-up list names)
        avatars,
        per_group: 50,
        read: true,
        ..Favorites::default()
    }
}

/// The scene's first frame: Home's Public Avatars open, its made-up lists and pictures.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    let Some((_, state)) = WINDOW.iter().find(|(n, _)| *n == name) else { return };
    let staged = staged(state, !name.starts_with("public-avatars-signed-out"));
    app.home_mut().open_public_avatars().stage(ctx, staged, &super::orbit::avatar_portrait);
    if name == "public-avatars-favorite-list" {
        orbiters_ui::popup::open(ctx, egui::Id::new(("public-avatar-favorite-list", &picked().0)));
    }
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
    let id = picked().0;
    for (name, _) in WINDOW {
        let mut s = snapshot.clone();
        let equip = |state: EquipState| Some(Equip { id: id.clone(), name: "Paper Robot".into(), state, serial: 1, previous: Some(Worn { id: sample(&WORN, 20)[0].id.clone(), name: WORN[0].into() }), undo_of: None, account: None }); // i18n: not shown (a made-up avatar)
        match name {
            "public-avatars-equipping" => s.public_avatars.equip = equip(EquipState::Busy),
            "public-avatars-worn" => s.public_avatars.equip = equip(EquipState::Worn),
            "public-avatars-other-account" => s.public_avatars.equip = equip(EquipState::Failed(Why::OtherAccount)),
            "public-avatars-not-running" => s.vrchat.running = false,
            // (With VRChat closed the sign-in is asked for; in the game OSC does: the `osc-wear-*` scenes.)
            "public-avatars-signed-out" | "public-avatars-signed-out-picked" => (s.vrchat_login.user, s.vrchat.running) = (None, false),
            "public-avatars-not-running-several" => {
                s.vrchat.running = false;
                s.settings.launch.profiles.insert(0, "usr_00000000-0000-4000-8000-000000000009".into());
                s.settings.launch.profiles.insert(1, "usr_00000000-0000-4000-8000-000000000010".into());
            }
            "public-avatars-chosen" => {
                s.vrchat.running = false;
                s.public_avatars.equip = equip(EquipState::Chosen);
            }
            "public-avatars-undone" => {
                s.vrchat.running = false;
                s.public_avatars.equip = Some(Equip { id: sample(&WORN, 20)[0].id.clone(), name: WORN[0].into(), state: EquipState::Chosen, serial: 2, previous: None, undo_of: Some(id.clone()), account: None });
            }
            "public-avatars-favorite" | "public-avatars-favorite-list" => s.public_avatars.favorites = favorites(name == "public-avatars-favorite"),
            _ => {}
        }
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot: s,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            // Scrolled to the grid's foot: what the window's edge does to the last row.
            scroll: if name == "public-avatars-scrolled" { 4000.0 } else { 0.0 },
            world: None,
            home: None,
            library: None,
        });
    }
}

/// `--only public-avatars`: the menus' sheet in each of its states, on a screen (`-desk`) and in a headset (`-vr`), and All
/// tools offering it. The language is the run's (`--language`).
pub(super) fn sheet_shots(out: &std::path::Path) -> anyhow::Result<()> {
    use crate::overlay::orbit::panels::{public_avatars_sheet, Action, Facts, Sheet};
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
    let (id, _) = picked();
    let facts_of = |state: &str, signed_in: bool, typing: bool, snap: &crate::state::Snapshot| {
        let mut g = crate::public_avatars::Gallery::default();
        g.stand_in(staged(state, signed_in));
        public_avatars_sheet::facts(&g, snap, typing, KeyboardLayout::Qwerty)
    };
    let mut busy = snap.clone();
    busy.public_avatars.equip = Some(Equip { id: id.clone(), name: "Paper Robot".into(), state: EquipState::Busy, serial: 1, previous: None, undo_of: None, account: None }); // i18n: not shown (a made-up avatar)
    let mut chosen = snap.clone();
    chosen.vrchat.running = false;
    chosen.public_avatars.equip = Some(Equip { id: id.clone(), name: "Paper Robot".into(), state: EquipState::Chosen, serial: 1, previous: Some(Worn { id: sample(&WORN, 20)[0].id.clone(), name: WORN[0].into() }), undo_of: None, account: None }); // i18n: not shown (a made-up avatar)
    let mut closed = snap.clone();
    closed.vrchat.running = false;
    let mut signed_out = snap.clone();
    (signed_out.vrchat_login.user, signed_out.vrchat.running) = (None, false);
    // Signed out in the game (batch 1260): over OSC alone, and why VRChat did not switch.
    let by_osc = |why: Option<Why>| {
        let mut s = snap.clone();
        s.vrchat_login.user = None;
        s.osc.vrchat_silent = matches!(why, Some(Why::OscOff(_)));
        s.public_avatars.equip = why.map(|why| Equip { id: id.clone(), name: "Paper Robot".into(), state: EquipState::Failed(why), serial: 1, previous: None, undo_of: None, account: None }); // i18n: not shown (a made-up avatar)
        facts_of("picked", false, false, &s)
    };
    let mut not_public = facts_of("picked", true, false, &snap);
    if let Some(sel) = not_public.selected.as_mut() {
        sel.1 = Checked::NotPublic;
    }
    not_public.equip = not_public.selected.as_ref().map(|(a, c, _)| crate::public_avatars::equip_view(&snap, &a.id, c, None));
    let scenes: Vec<(&str, public_avatars_sheet::AvatarsFacts, f32, Option<Action>)> = vec![
        ("browse", facts_of("browse", true, false, &snap), 0.0, Some(Action::PublicAvatarPick(4))),
        ("few", facts_of("few", true, false, &snap), 0.0, None),
        ("picked", facts_of("picked", true, false, &snap), 0.0, Some(Action::PublicAvatarEquip)),
        ("scrolled", facts_of("browse", true, false, &snap), 4000.0, None),
        ("typing", facts_of("search", true, true, &snap), 0.0, Some(Action::PublicAvatarKey('x'))),
        ("searched", facts_of("search", true, false, &snap), 0.0, None),
        ("no-database", facts_of("no-database", true, false, &snap), 0.0, None),
        ("maker", facts_of("maker", true, false, &snap), 0.0, Some(Action::PublicAvatarMakerClear)),
        ("filters", facts_of("filters", true, false, &snap), 0.0, Some(Action::PublicAvatarSort)),
        ("equipping", facts_of("picked", true, false, &busy), 0.0, None),
        ("not-public", not_public, 0.0, None),
        ("signed-out", facts_of("signed-out", false, false, &signed_out), 0.0, Some(Action::ConnectVrchat)),
        ("not-running", facts_of("picked", true, false, &closed), 0.0, Some(Action::PublicAvatarEquip)),
        ("chosen", facts_of("picked", true, false, &chosen), 0.0, Some(Action::PublicAvatarUndo)),
        ("signed-out-picked", facts_of("picked", false, false, &signed_out), 0.0, Some(Action::PublicAvatarEquip)),
        ("osc", by_osc(None), 0.0, Some(Action::PublicAvatarEquip)),
        ("osc-off", by_osc(Some(Why::OscOff(crate::osc_off::OscOff::Vrchat))), 0.0, None),
        ("osc-not-followed", by_osc(Some(Why::NotFollowedByOsc { heard: true, sign_in: true })), 0.0, None),
        ("osc-not-known", by_osc(Some(Why::NotFollowedByOsc { heard: false, sign_in: true })), 0.0, None),
    ];
    // Batch 1218 O3: the favourites from the sheet too. The star beside Wear it, the lists to choose (each with its name and
    // how full it is; a full one and one needing VRC+ said, not pressable), Remove when it is in one, while they are read,
    // when they could not be (Read again), many lists a page at a time, what a change said. Signed out: no star.
    let mut scenes = scenes;
    let with_favorites = |picked_in: bool, edit: &dyn Fn(&mut crate::controller::public_avatars::Favorites)| {
        let mut s = snap.clone();
        s.public_avatars.favorites = favorites(picked_in);
        edit(&mut s.public_avatars.favorites);
        s
    };
    let open = |mut f: public_avatars_sheet::AvatarsFacts, page: usize| {
        f.favorite_page = Some(page);
        f
    };
    let off = with_favorites(false, &|_| {});
    let on = with_favorites(true, &|_| {});
    let reading = with_favorites(false, &|f| {
        f.groups.clear();
        f.avatars.clear();
        f.read = false;
        f.reading = true;
    });
    let failed = with_favorites(false, &|f| {
        f.groups.clear();
        f.avatars.clear();
        f.read = false;
        f.failed = Some(orbiters_i18n::tr(crate::controller::public_avatars::FAV_SIGN_IN).into());
    });
    let many = with_favorites(false, &|f| {
        let names = ["Party", "Cozy nights", "Favorites 3", "Old VRC+ list", "Dance crew", "Photo shoots", "Spooky season", "Quest friendly"]; // i18n: not shown (made-up list names)
        f.groups = names.iter().enumerate().map(|(n, name)| crate::controller::public_avatars::FavoriteGroup { tag: format!("avatars{}", n + 1), name: (*name).into(), usable: n != 3 }).collect();
    });
    let (id, _) = picked();
    let said = |failed_said: bool| {
        with_favorites(!failed_said, &|f| {
            use crate::controller::public_avatars::{FAV_ADDED, FAV_FULL};
            let (message, name) = if failed_said { (FAV_FULL, "Cozy nights") } else { (FAV_ADDED, "Party") };
            let words = orbiters_i18n::fill(orbiters_i18n::tr(message), &[("group", &name)]);
            f.said = Some(crate::controller::public_avatars::FavoriteSaid { id: 1, avatar: id.clone(), words, failed: failed_said });
        })
    };
    let (added, refused) = (said(false), said(true));
    scenes.extend([
        ("favorite-star", facts_of("picked", true, false, &off), 0.0, Some(Action::PublicAvatarFavorites)),
        ("favorite-lists", open(facts_of("picked", true, false, &off), 0), 0.0, Some(Action::PublicAvatarFavorite(0))),
        ("favorite-in", facts_of("picked", true, false, &on), 0.0, Some(Action::PublicAvatarFavorites)),
        ("favorite-remove", open(facts_of("picked", true, false, &on), 0), 0.0, Some(Action::PublicAvatarFavorite(0))),
        ("favorite-reading", open(facts_of("picked", true, false, &reading), 0), 0.0, None),
        ("favorite-failed", open(facts_of("picked", true, false, &failed), 0), 0.0, Some(Action::PublicAvatarFavoritesRefresh)),
        ("favorite-pages", open(facts_of("picked", true, false, &many), 1), 0.0, Some(Action::PublicAvatarFavoritePage(false))),
        ("favorite-added", facts_of("picked", true, false, &added), 0.0, None),
        ("favorite-refused", open(facts_of("picked", true, false, &refused), 0), 0.0, Some(Action::PublicAvatarFavorite(1))),
        ("favorite-browse", facts_of("browse", true, false, &on), 0.0, None),
    ]);
    for (form, base) in [("desk", &desk), ("vr", &vr)] {
        for (state, f, scroll, pointed) in &scenes {
            // At most the list's end: as the sheet itself keeps it.
            let page = Facts { sheet: Some(Sheet::PublicAvatars), sheet_title: "Public Avatars".into(), public_avatars: f.clone(), pointed: *pointed, ..base.clone() }; // i18n: not shown (the sheet's title as the run staged it)
            let scroll = scroll.min(public_avatars_sheet::max_scroll(&page.public_avatars));
            let page = Facts { gallery_scroll: scroll, ..page };
            super::orbit::public_avatars_scene(&format!("public-avatars-sheet-{state}-{form}-{lang}"), out, hd, &page, *pointed)?;
        }
        let all = Facts { sheet: Some(Sheet::All), sheet_title: "All tools".into(), pointed: Some(Action::PublicAvatars), ..base.clone() }; // i18n: not shown (the sheet's title as the run staged it)
        super::orbit::public_avatars_all_tools(&format!("public-avatars-all-tools-{form}-{lang}"), out, hd, &all)?;
    }
    let _ = (Platform::Pc, Rank::Good);
    Ok(())
}
