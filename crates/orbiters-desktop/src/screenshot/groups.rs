//! VRChat groups (REQUEST22 1) over made-up groups, members and art only (painted here): Home's Groups section in each of
//! its states, the group page's four tabs (an owner's and a moderator's), the banner studio for each target, each
//! confirmation and each write's outcome, in English, French and Japanese. Nothing is asked of the service.
use super::{Page, Scenario};
use crate::app::App;
use crate::controller::groups::{Done, Entry, Evidence, Key, Kind, Outcome, Page as GroupPage, Sealed, State as Stands, Target as Aim, Write};
use crate::controller::vrchat_data::Scope;
use crate::controller::vrchat_login::Status;
use crate::pages::groups::{art::{Crop, Target}, stage};
use crate::state::{AccountState, Snapshot};
use egui::{pos2, vec2, Color32, ColorImage, Rect};
use orbiters_core::group_events::CalendarEvent;
use orbiters_core::groups::*;
use orbiters_core::vrchat_api::User;

pub(super) const NAMES: [&str; 61] = [
    "groups-home-several",
    "groups-home-one",
    "groups-home-none",
    "groups-home-failed",
    "groups-home-connecting",
    "groups-look",
    "groups-look-moderator",
    "groups-look-uploaded",
    "groups-members",
    "groups-members-roles",
    "groups-members-search",
    "groups-members-moderator",
    "groups-roles",
    "groups-roles-edit",
    "groups-roles-edit-managing",
    "groups-roles-moderator",
    "groups-posts",
    "groups-posts-compose",
    "groups-posts-moderator",
    "groups-studio-empty",
    "groups-studio-banner",
    "groups-studio-anchored",
    "groups-studio-centered",
    "groups-studio-exported",
    "groups-confirm-give-role",
    "groups-confirm-take-role",
    "groups-confirm-new-role",
    "groups-confirm-edit-role",
    "groups-confirm-delete-role",
    "groups-confirm-post",
    "groups-confirm-delete-post",
    "groups-confirm-upload",
    "groups-confirm-apply",
    "groups-outcome-done",
    "groups-outcome-refused",
    "groups-outcome-unknown",
    "groups-outcome-not-shown",
    "groups-outcome-unreadable",
    "groups-outcome-moved",
    "groups-confirm-put-back",
    "groups-home-several-fr",
    "groups-studio-anchored-ja",
    "groups-confirm-post-ja",
    "groups-edit-banner",
    "groups-edit-icon",
    "groups-edit-icons",
    "groups-events",
    "groups-events-orbiters",
    "groups-events-member",
    "groups-outcome-refused-role",
    "groups-events-past",
    "groups-events-empty",
    "groups-events-failed",
    "groups-confirm-two-factor",
    // Batch 1211: Group photo announcement composer option (+14 char counter, auto-invite) & confirm dialog.
    "groups-posts-group-photo",
    "groups-confirm-group-photo",
    // Batch 1239: the page read, not read, and with nothing in it, at any width.
    "groups-page-loading",
    "groups-page-failed",
    "groups-members-none",
    "groups-posts-none",
    "groups-roles-new",
];
/// Also in French or Japanese (the name and a language).
const TRANSLATED: [(&str, &str, &str); 18] = [
    ("groups-look-fr", "groups-look", "fr"),
    ("groups-outcome-unknown-fr", "groups-outcome-unknown", "fr"),
    ("groups-outcome-not-shown-ja", "groups-outcome-not-shown", "ja"),
    ("groups-outcome-moved-fr", "groups-outcome-moved", "fr"),
    ("groups-posts-fr", "groups-posts", "fr"),
    ("groups-roles-edit-fr", "groups-roles-edit", "fr"),
    ("groups-members-roles-ja", "groups-members-roles", "ja"),
    ("groups-posts-compose-ja", "groups-posts-compose", "ja"),
    ("groups-studio-centered-fr", "groups-studio-centered", "fr"),
    ("groups-events-fr", "groups-events", "fr"),
    ("groups-events-ja", "groups-events", "ja"),
    ("groups-events-orbiters-fr", "groups-events-orbiters", "fr"),
    ("groups-outcome-refused-role-fr", "groups-outcome-refused-role", "fr"),
    ("groups-outcome-refused-role-ja", "groups-outcome-refused-role", "ja"),
    ("groups-events-orbiters-ja", "groups-events-orbiters", "ja"),
    ("groups-edit-banner-fr", "groups-edit-banner", "fr"),
    ("groups-members-roles-fr", "groups-members-roles", "fr"),
    ("groups-confirm-two-factor-ja", "groups-confirm-two-factor", "ja"),
];

const ME: &str = "usr_00000000-0000-4000-8000-00000000e001";
pub(super) const G1: &str = "grp_00000000-0000-4000-8000-00000000a001";

fn base_name(name: &str) -> &str {
    TRANSLATED.iter().find(|t| t.0 == name).map(|t| t.1).unwrap_or(name.trim_end_matches("-fr").trim_end_matches("-ja"))
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for name in NAMES.into_iter().chain(TRANSLATED.iter().map(|t| t.0)) {
        let mut snapshot = signed_in(&base);
        if name == "groups-home-connecting" {
            snapshot.vrchat_login.known = snapshot.vrchat_login.user.take();
            snapshot.vrchat_login.restoring = true;
        }
        if base_name(name) == "groups-posts-group-photo" {
            snapshot.social_notice.auto_invite = Some(crate::parts::social_notice::AutoInviteStatus {
                group_id: G1.into(),
                group_name: "Made-up Makers".into(),
                until_ms: crate::controller::unix_ms() + 12 * 60_000,
                sent_count: 3,
            });
        }
        let language = TRANSLATED.iter().find(|t| t.0 == name).map(|t| t.2).or_else(|| name.strip_suffix("-fr").map(|_| "fr")).or_else(|| name.strip_suffix("-ja").map(|_| "ja"));
        snapshot.settings.language = language.map(str::to_string);
        let home = base_name(name).starts_with("groups-home");
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 110,
            open_detail: false,
            toasts: if base_name(name) == "groups-outcome-done" { vec![(orbiters_ui::toast::Kind::Success, "The member's roles are updated.")] } else { vec![] },
            pointer: None,
            scroll: if home { 6000.0 } else if base_name(name) == "groups-roles-edit" { 430.0 } else if base_name(name) == "groups-events-past" { 6000.0 } else if matches!(base_name(name), "groups-events-orbiters" | "groups-events-member") { 440.0 } else if base_name(name) == "groups-posts-group-photo" { 260.0 } else { 0.0 },
            world: None,
            home: None,
            library: None,
        });
    }
}

pub(super) fn signed_in(base: &Snapshot) -> Snapshot {
    let mut s = base.clone();
    s.account.state = AccountState::SignedIn { username: "Desktop Tester".into() };
    s.vrchat_login = Status { allowed: true, user: Some(User { id: ME.into(), display_name: "Desktop Tester".into(), ..Default::default() }), ..Default::default() };
    s
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Made-up art: a soft landscape, a sun, a few shapes; `seed` changes its colours.
pub(super) fn landscape(w: u32, h: u32, seed: u32) -> image::RgbaImage {
    let palettes = [([38, 24, 92], [255, 140, 110], [255, 214, 120]), ([10, 40, 70], [60, 190, 200], [210, 250, 220]), ([60, 20, 40], [230, 90, 140], [255, 200, 220]), ([20, 30, 30], [120, 200, 90], [240, 240, 160])];
    let (top, mid, sun) = palettes[(seed % 4) as usize];
    image::RgbaImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let mix = |a: [u8; 3], b: [u8; 3], t: f32| [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t.clamp(0.0, 1.0)) as u8);
        let mut c = mix(top, mid, v * 1.3);
        let (sx, sy) = (0.68 + 0.1 * (seed % 3) as f32, 0.38);
        let d = ((u - sx) * w as f32 / h as f32).hypot(v - sy);
        if d < 0.16 {
            c = mix(c, sun, 1.0 - d / 0.16 * 0.4);
        }
        let ridge = 0.62 + 0.08 * (u * 9.0 + seed as f32).sin() + 0.05 * (u * 23.0).sin();
        if v > ridge {
            c = mix(c, [12, 14, 28], 0.75 + (v - ridge));
        }
        let ridge2 = 0.78 + 0.05 * (u * 5.0 + 1.0 + seed as f32).cos();
        if v > ridge2 {
            c = mix(c, [5, 6, 14], 0.9);
        }
        // A round emblem on the left, as a logo would be.
        let e = ((u - 0.2) * w as f32 / h as f32).hypot(v - 0.42);
        if e < 0.14 && e > 0.1 {
            c = [250, 250, 255];
        }
        image::Rgba([c[0], c[1], c[2], 255])
    })
}

fn color_image(img: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

pub(super) fn icon(seed: u32) -> image::RgbaImage {
    let colours = [[0, 218, 109], [116, 102, 255], [255, 107, 122], [72, 230, 255], [245, 183, 79]];
    let c = colours[(seed % 5) as usize];
    image::RgbaImage::from_fn(128, 128, |x, y| {
        let (u, v) = (x as f32 / 128.0 - 0.5, y as f32 / 128.0 - 0.5);
        let r = u.hypot(v);
        let ring = (r - 0.26).abs() < 0.06;
        let k = if ring { 1.0 } else { 0.35 + 0.4 * (1.0 - r) };
        image::Rgba([(c[0] as f32 * k) as u8, (c[1] as f32 * k) as u8, (c[2] as f32 * k) as u8, 255])
    })
}

fn card(i: u32, name: &str, code: &str, owner: bool, rights: &[&str], members: u32) -> GroupCard {
    GroupCard {
        id: format!("grp_00000000-0000-4000-8000-00000000a{i:03}"),
        name: name.into(),
        short_code: code.into(),
        discriminator: format!("{:04}", 11 * i),
        icon_url: format!("https://api.vrchat.cloud/api/1/file/file_icon{i}/1/file"),
        banner_url: format!("https://api.vrchat.cloud/api/1/file/file_banner{i}/1/file"),
        member_count: Some(members),
        named: true,
        online_count: Some(members / 9),
        owner,
        permissions: s(rights),
        last_post: None,
    }
}

pub(super) fn cards() -> Vec<GroupCard> {
    vec![
        card(1, "Made-up Makers", "MAKE", true, &["*"], 1240),
        card(2, "Night Painters Club", "PAINT", false, &["group-roles-manage", "group-roles-assign", "group-members-manage", "group-announcement-manage"], 312),
        card(3, "Quiet Tea Lounge", "TEA", false, &["group-instance-moderate", "group-bans-manage"], 87),
        card(4, "Synth Wave Riders", "SYNTH", false, &["group-announcement-manage", "group-data-manage"], 2093),
        card(5, "Pixel Garden", "PIXEL", true, &["*"], 41),
    ]
}

fn roles() -> Vec<Role> {
    let r = |id: &str, name: &str, order: i64, perms: &[&str]| Role { id: id.into(), name: name.into(), order: Some(order), permissions: s(perms), known: true, whole: true, ..Default::default() };
    vec![
        Role { description: "Founded the group.".into(), ..r("grol_owner", "Owner", 0, &["*"]) },
        Role { management: true, description: "Keeps the group running: roles, posts and members.".into(), ..r("grol_admin", "Admins", 1, &["group-roles-manage", "group-roles-assign", "group-members-manage", "group-announcement-manage"]) },
        Role { management: true, description: "Looks after our instances.".into(), ..r("grol_mod", "Moderators", 2, &["group-instance-moderate", "group-bans-manage"]) },
        Role { description: "Members who made the art of the month.".into(), ..r("grol_artist", "Artists", 3, &[]) },
        Role { self_assignable: true, ..r("grol_events", "Event goers", 4, &[]) },
        Role { requires_two_factor: true, ..r("grol_staff", "Event staff", 5, &["group-instance-join"]) },
        // As an old group's role comes: without the rights it gives.
        Role { known: false, whole: false, ..r("grol_hosts", "Event hosts", 6, &[]) },
        Role { requires_purchase: true, ..r("grol_supporter", "Supporters", 7, &[]) },
        Role { default_role: true, ..r("grol_everyone", "Everyone", 9, &["group-instance-join"]) },
    ]
}

fn catalogue() -> Vec<PermissionInfo> {
    let p = |name: &str, display: &str, help: &str, add: bool, deps: &[&str]| PermissionInfo { name: name.into(), display_name: display.into(), help: help.into(), allowed_to_add: add, depends_on: s(deps), management: true };
    vec![
        p("group-announcement-manage", "Manage Group Announcement", "Lets the role write the group's posts.", true, &[]),
        p("group-members-manage", "Manage Group Member Data", "Lets the role manage members' data.", true, &[]),
        p("group-roles-assign", "Assign Group Roles", "Lets the role give and take back roles.", true, &["group-members-manage"]),
        p("group-roles-manage", "Manage Group Roles", "Lets the role create and change roles.", false, &[]),
        p("group-instance-moderate", "Moderate Group Instances", "Lets the role moderate the group's instances.", true, &[]),
        p("group-instance-join", "Join Group Instances", "Lets the role join the group's instances.", true, &[]),
    ]
}

pub(super) fn page(owner: bool) -> GroupPage {
    let c = &cards()[0];
    let (rights, mine) = if owner { (s(&["*"]), s(&["grol_owner"])) } else { (s(&["group-instance-moderate", "group-bans-manage"]), s(&["grol_mod"])) };
    GroupPage {
        group: Group {
            id: G1.into(),
            name: c.name.clone(),
            short_code: c.short_code.clone(),
            discriminator: c.discriminator.clone(),
            description: "We make worlds, avatars and props together, and show them every Saturday.".into(),
            rules: "Be kind. Credit artists. No reposting without asking.".into(),
            links: s(&["https://example.org/made-up-makers"]),
            icon_url: c.icon_url.clone(),
            banner_url: c.banner_url.clone(),
            member_count: c.member_count,
            banner_known: true,
            icon_known: true,
            online_count: c.online_count,
            owner_id: if owner { ME.into() } else { "usr_00000000-0000-4000-8000-00000000e0ff".into() },
            privacy: "default".into(),
            my_member: Some(MyMember { user_id: ME.into(), role_ids: mine, permissions: rights, status: "member".into(), membership_id: "gmem_me".into(), joined_at: Some("2024-06-12T18:00:00Z".into()), rights_known: true, roles_known: true, managed_known: true, ..Default::default() }),
            roles: Some(roles()),
            ..Default::default()
        },
        catalogue: owner.then(catalogue),
    }
}

pub(super) fn members() -> Vec<Member> {
    let names = [("Nova Lumen", &["grol_admin"][..]), ("Kite", &["grol_mod", "grol_artist"]), ("Sam Juniper", &[]), ("Sam Juniper", &["grol_events"]), ("Orla Finch", &["grol_artist"]), ("Pip", &[]), ("Teodor Vance", &["grol_events", "grol_staff"]), ("Maren Holt", &["grol_supporter"]), ("Juno Bell", &["grol_mod", "grol_staff", "grol_hosts", "grol_artist"]), ("Ash", &[]), ("Winter Okoye", &["grol_events"]), ("Lio", &["grol_hosts"]), ("Castor Reyes", &[]), ("Fern", &["grol_artist", "grol_supporter"])];
    names
        .iter()
        .enumerate()
        .map(|(i, (n, r))| Member {
            user_id: format!("usr_00000000-0000-4000-8000-00000000b{i:03}"),
            membership_id: format!("gmem_{i}"),
            display_name: Some(n.to_string()),
            icon_url: format!("https://api.vrchat.cloud/api/1/file/file_member{i}/1/file"),
            role_ids: s(r),
            joined_at: Some(format!("2025-{:02}-12T18:00:00Z", i % 12 + 1)),
            roles_known: true,
            group_id: None,
        })
        .collect()
}

pub(super) fn posts() -> Vec<Post> {
    vec![
        Post { id: "gpos_1".into(), title: "Saturday showcase".into(), text: "Bring what you made this week: worlds, avatars, props. We start at 20:00 in the gallery world.".into(), visibility: Visibility::Group, created_at: Some("2026-11-21T19:00:00Z".into()), complete: true, ..Default::default() },
        Post { id: "gpos_2".into(), title: "New role for artists".into(), text: "Artists of the month now get their own role and colour.".into(), visibility: Visibility::Public, created_at: Some("2026-11-18T10:30:00Z".into()), complete: true, ..Default::default() },
        Post { id: "gpos_3".into(), title: "Staff briefing".into(), text: "Event staff: meet ten minutes early.".into(), visibility: Visibility::Group, role_ids: s(&["grol_staff"]), created_at: Some("2026-11-15T09:00:00Z".into()), complete: true, ..Default::default() },
        Post { id: "gpos_4".into(), title: "World jam: the rules".into(), text: "Three evenings, one theme, any size of team. Upload before Sunday 18:00.\n\nWhat counts: one idea shown well. What does not: how many props there are. Ask in the workshop channel if you look for a team, there is always someone who needs a hand with lights or sound.".into(), visibility: Visibility::Public, created_at: Some("2026-11-12T17:00:00Z".into()), complete: true, ..Default::default() },
        Post { id: "gpos_5".into(), title: "The gallery is open again".into(), text: "New walls, new lights, and room for forty.".into(), visibility: Visibility::Group, created_at: Some("2026-11-09T20:15:00Z".into()), complete: true, ..Default::default() },
        Post { id: "gpos_6".into(), title: "Thank you".into(), text: "Twelve hundred of us. Thank you for every world, every picture and every patient answer to somebody's first question.".into(), visibility: Visibility::Public, created_at: Some("2026-11-02T12:00:00Z".into()), complete: true, ..Default::default() },
    ]
}

/// The calendar: what is under way and coming (one of them on Orbiters too), and what is over.
fn events() -> Vec<CalendarEvent> {
    let now = crate::pages::events::now();
    let iso = |t: i64| time::OffsetDateTime::from_unix_timestamp(t).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap();
    let e = |i: u32, title: &str, about: &str, start: i64, hours: i64| CalendarEvent {
        id: format!("cal_00000000-0000-4000-8000-00000000c{i:03}"),
        title: title.into(),
        description: about.into(),
        starts_at: Some(iso(now + start)),
        ends_at: Some(iso(now + start + hours * 3600)),
        access: "group".into(),
        category: "arts".into(),
        platforms: s(&["standalonewindows", "android"]),
        image_url: format!("https://api.vrchat.cloud/api/1/image/file_event{i}/1/1024"),
        ..Default::default()
    };
    let mut out = vec![
        CalendarEvent { access: "public".into(), category: "music".into(), interested: Some(48), featured: true, ..e(1, "Open decks in the greenhouse", "Anyone can play. Ask the hosts for a slot when you arrive.", -2400, 3) },
        CalendarEvent { interested: Some(31), following: Some(true), repeats: Some("weekly".into()), ..e(2, "Saturday showcase", "Bring what you made this week: worlds, avatars, props. Everyone gets five minutes on stage.", 3 * 86400 + 7200, 2) },
        CalendarEvent { role_ids: s(&["grol_artist", "grol_staff"]), interested: Some(6), image_url: String::new(), platforms: s(&["standalonewindows"]), ..e(3, "Sketch night", "Quiet company, pens ready.", 6 * 86400, 2) },
    ];
    let names = ["Halloween gallery", "Prop swap", "Saturday showcase", "World jam: results", "Sketch night", "Film evening", "Avatar clinic", "Saturday showcase", "Founders' picnic"];
    out.extend(names.iter().enumerate().map(|(i, n)| CalendarEvent { category: if i == 5 { "film_media" } else { "hangout" }.into(), interested: Some(9 + 7 * i as u32), ..e(10 + i as u32, n, "", -86400 * (4 + 6 * i as i64), 2) }));
    out
}

/// What Orbiters says of the second of them.
fn on_orbiters(e: &CalendarEvent) -> (orbiters_core::community::Card, orbiters_core::community::Overview, orbiters_core::community::Invites) {
    use orbiters_core::community::*;
    let id = "11111111-1111-4111-8111-111111111111".to_string();
    let host = |id: Option<&str>, name: &str| Host { id: id.map(str::to_string), name: name.into(), ..Default::default() };
    let at = |minutes: i64| time::OffsetDateTime::from_unix_timestamp(e.start().unwrap() + minutes * 60).unwrap().format(&time::format_description::well_known::Rfc3339).ok();
    let step = |id: &str, title: &str, minutes: i64, world: &str| Step { id: id.into(), title: title.into(), starts_at: at(minutes), world: Some(World { name: Some(world.into()), ..Default::default() }), ..Default::default() };
    let card = Card { id: id.clone(), title: e.title.clone(), starts_at: e.starts_at.clone(), ends_at: e.ends_at.clone(), calendar_id: Some(e.id.clone()), ..Default::default() };
    let page = Overview {
        id,
        title: "Saturday showcase: the winter edition".into(),
        description: e.description.clone(),
        long_description: "Winter edition: anything with **snow** in it gets its own wall. Uploads close an hour before; late ones go to next week's.".into(),
        status: "published".into(),
        starts_at: e.starts_at.clone(),
        ends_at: e.ends_at.clone(),
        access: Some("members".into()),
        community: Some(host(Some(G1), "Made-up Makers")),
        discord: Some(host(None, "Made-up Makers Workshop")),
        discord_event_url: Some("https://discord.com/events/1/2".into()),
        discord_announcement_url: Some("https://discord.com/channels/1/2/3".into()),
        signups: Some(23),
        calendar_id: Some(e.id.clone()),
        url: Some("https://orbiters.cc/events/11111111-1111-4111-8111-111111111111".into()),
        signed_up: Some(true),
        steps: vec![Step { invite_open: true, ..step("main", "Gallery walk", 0, "Snowfall Gallery") }, step("stage", "Five minutes each", 45, "The Small Stage")],
        details: Details { staff: vec![Staff { name: "Hosts".into(), people: vec![Person { username: "Nova Lumen".into() }, Person { username: "Kite".into() }] }], prizes: vec![Prize { place: Some("1st".into()), title: "Your work on the group's banner for a week".into() }] },
        ..Default::default()
    };
    (card, page, Invites { items: [("main".to_string(), "pending".to_string())].into(), ..Default::default() })
}

fn prepared(write: Write, role: Option<Role>) -> Sealed {
    let who = match &write {
        Write::MemberRole { user, .. } => members().into_iter().find(|m| m.user_id == *user),
        _ => None,
    };
    let art = match &write {
        Write::ApplyArt { file, .. } => Some(crate::controller::groups::SealedArt { file: Some(file.clone()), sha256: String::new(), size: 2_811_204, version: Some(1) }),
        Write::Upload { staged, .. } => Some(crate::controller::groups::SealedArt { file: None, sha256: String::new(), size: staged.size, version: None }),
        _ => None,
    };
    let labels = roles().into_iter().map(|r| (r.id, r.name)).chain(catalogue().into_iter().map(|p| (p.name, p.display_name))).collect();
    let mut s = Sealed::made_up(write, true);
    (s.group_name, s.role, s.member, s.art, s.labels) = ("Made-up Makers".into(), role, who, art, labels);
    s
}
/// A write of the ledger, as the service keeps it.
fn entry(scope: &Scope, op: &str, kind: Kind, state: Stands, made: Option<&str>) -> Option<Entry> {
    Some(Entry {
        v: 0,
        op: op.into(),
        key: Key::of(scope)?,
        group: G1.into(),
        kind,
        target: match kind {
            Kind::AssignRole => Aim { user: Some(members()[2].user_id.clone()), role: Some("grol_artist".into()), ..Default::default() },
            _ => Aim::default(),
        },
        payload: String::new(),
        same: String::new(),
        evidence: Evidence::default(),
        state,
        by: None,
        made: made.map(str::to_string),
        checked: true,
        answer: None,
        looked: false,
        closed: None,
        beside: Default::default(),
        prepared_at: 0,
        dispatched_at: Some(1_795_286_400_000),
        ended_at: None,
    })
}

/// Several groups on Home, with their pictures (another file's scenes).
pub(super) fn stand_in(ctx: &egui::Context, home: &mut crate::pages::home::State, snapshot: &Snapshot) {
    let state = home.groups_mut();
    stage::scope(state, Scope::of(snapshot));
    for (i, c) in cards().iter().enumerate() {
        stage::picture(ctx, state, &c.banner_url, color_image(&landscape(480, 270, i as u32)));
        stage::picture(ctx, state, &c.icon_url, color_image(&icon(i as u32)));
    }
    stage::groups(state, cards());
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !name.starts_with("groups-") || f != 0 {
        return;
    }
    let name = base_name(name);
    let state = app.home_mut().groups_mut();
    if name == "groups-home-connecting" {
        return;
    }
    stage::scope(state, Scope::of(snapshot));
    for (i, c) in cards().iter().enumerate() {
        stage::picture(ctx, state, &c.banner_url, color_image(&landscape(480, 270, i as u32)));
        stage::picture(ctx, state, &c.icon_url, color_image(&icon(i as u32)));
    }
    for (i, e) in events().iter().enumerate().filter(|(_, e)| !e.image_url.is_empty()) {
        stage::picture(ctx, state, &e.image_url, color_image(&landscape(480, 270, i as u32 + 1)));
    }
    for (i, m) in members().iter().enumerate() {
        stage::picture(ctx, state, &m.icon_url, color_image(&icon(i as u32 + 2)));
    }
    let owner = !name.ends_with("-moderator");
    match name {
        "groups-home-several" => stage::groups(state, cards()),
        "groups-home-one" => stage::groups(state, vec![cards()[0].clone()]),
        "groups-home-none" => stage::groups(state, vec![]),
        "groups-home-failed" => stage::failed(state, ctx),
        n if n.starts_with("groups-studio") => {
            let studio = stage::studio(state, cards()[0].clone(), landscape(2400, 1350, 0));
            studio.target = match n {
                "groups-studio-anchored" => Target::Anchored,
                "groups-studio-centered" => Target::Centered,
                _ => Target::GroupBanner,
            };
            studio.set_crop(Target::GroupBanner, Crop { zoom: 1.15, cx: 0.45, cy: 0.5, turns: 0 });
            studio.set_crop(Target::Anchored, Crop { zoom: 1.3, cx: 0.4, cy: 0.42, turns: 0 });
            studio.set_crop(Target::Centered, Crop { zoom: 1.2, cx: 0.5, cy: 0.4, turns: 0 });
            if n == "groups-studio-exported" {
                studio.exported = vec![(Target::GroupBanner, "Made-up Makers - group-banner.png".into(), 2_811_204), (Target::Anchored, "Made-up Makers - nameplate-anchored-2048x385.png".into(), 902_117), (Target::Centered, "Made-up Makers - nameplate-centered-2048x472.png".into(), 1_061_490)];
            }
            if n == "groups-studio-empty" {
                stage::studio_empty(state, cards()[0].clone());
            }
        }
        n => {
            let open = stage::open(state, cards()[0].clone(), page(owner));
            open.me_name = "Desktop Tester".into();
            open.me_id = ME.into();
            open.members.items = members();
            open.posts.items = posts();
            use crate::pages::groups::Tab as tab;
            open.tab = match n {
                n if n.starts_with("groups-members") => tab::Members,
                n if n.starts_with("groups-roles") => tab::Roles,
                n if n.starts_with("groups-events") => tab::Events,
                n if n.starts_with("groups-posts") => tab::Posts,
                n if n.starts_with("groups-confirm") && (n.contains("role") && !n.contains("give") && !n.contains("take")) => tab::Roles,
                n if n.starts_with("groups-confirm") && n.contains("post") => tab::Posts,
                n if n.starts_with("groups-confirm") || n.starts_with("groups-outcome") => tab::Members,
                _ => tab::Look,
            };
            match n {
                "groups-members-roles" => open.member_roles = Some(members()[1].membership_id.clone()),
                "groups-members-search" => {
                    open.members.query = "Sa".into();
                }
                "groups-roles-edit" | "groups-roles-edit-managing" => {
                    let managing = n == "groups-roles-edit-managing";
                    let r = roles()[if managing { 2 } else { 3 }].clone();
                    let edit = if managing { RoleEdit::of(&r) } else { RoleEdit { name: "Featured artists".into(), ..RoleEdit::of(&r) } };
                    open.role_editor = Some(crate::pages::groups::RoleEditor::of(r, edit));
                }
                "groups-posts-compose" => {
                    open.composer = Some(crate::pages::groups::Composer::new(PostDraft { title: "Saturday showcase".into(), text: "Bring what you made this week.\nWe start at 20:00.".into(), role_ids: s(&["grol_artist"]), ..Default::default() }));
                }
                "groups-posts-group-photo" => {
                    open.composer = Some(crate::pages::groups::Composer::new(PostDraft {
                        title: "Rooftop sunset group photo".into(),
                        text: "Everyone gather on the terrace in 5 minutes for the group picture!".into(),
                        send_notification: true,
                        group_photo: true,
                        auto_invite: true,
                        ..Default::default()
                    }));
                }
                "groups-events" | "groups-events-orbiters" | "groups-events-member" | "groups-events-past" => {
                    let all = events();
                    let (card, page, invites) = on_orbiters(&all[1]);
                    let page = if n == "groups-events-member" { orbiters_core::community::Overview { signups: None, discord_event_url: None, discord_announcement_url: None, ..page } } else { page };
                    open.events.told.pages.insert(card.id.clone(), (page, Some(invites)));
                    open.events.told.cards = vec![card];
                    open.events.stage(all);
                }
                "groups-page-loading" => open.stage_unread(None),
                "groups-page-failed" => open.stage_unread(Some(crate::controller::groups::Failure::Api(orbiters_core::vrchat_api::GroupFailure::Unavailable))),
                "groups-members-none" => {
                    open.members.stage_none("Nobody");
                }
                "groups-posts-none" => open.posts.stage_none(),
                "groups-roles-new" => open.role_editor = Some(crate::pages::groups::RoleEditor::new(RoleDraft { name: "Greeters".into(), ..Default::default() })),
                "groups-events-empty" => open.events.stage(vec![]),
                "groups-events-failed" => open.events.stage_failed(crate::controller::groups::Failure::Api(orbiters_core::vrchat_api::GroupFailure::Unavailable)),
                "groups-edit-icons" => {
                    let files = (0..6).map(|i| InventoryFile { id: format!("file_pick{i}"), url: format!("https://api.vrchat.cloud/api/1/file/file_member{i}/1/file") }).collect();
                    open.picker = Some(crate::pages::groups::Picker::staged(ArtSlot::Icon, files));
                }
                "groups-edit-banner" => stage::edit_open(ctx, "banner"),
                "groups-edit-icon" => stage::edit_open(ctx, "icon"),
                "groups-look-uploaded" => {}
                "groups-outcome-refused" => {}
                "groups-outcome-unknown" => {}
                "groups-outcome-done" => open.ended(None, Outcome::Done(Done::MemberRoles { user: members()[2].user_id.clone(), role_ids: s(&["grol_artist"]) })),
                _ => {}
            }
            let origin = Rect::from_min_size(pos2(700.0, 500.0), vec2(160.0, 36.0));
            let r = roles();
            let confirm = match n {
                "groups-confirm-give-role" => Some(prepared(Write::MemberRole { group: G1.into(), user: members()[0].user_id.clone(), membership: members()[0].membership().unwrap(), role: "grol_mod".into(), add: true }, Some(r[2].clone()))),
                "groups-confirm-two-factor" => Some(prepared(Write::MemberRole { group: G1.into(), user: members()[0].user_id.clone(), membership: members()[0].membership().unwrap(), role: "grol_staff".into(), add: true }, Some(r[5].clone()))),
                "groups-confirm-take-role" => Some(prepared(Write::MemberRole { group: G1.into(), user: members()[1].user_id.clone(), membership: members()[1].membership().unwrap(), role: "grol_artist".into(), add: false }, Some(r[3].clone()))),
                "groups-confirm-new-role" => Some(prepared(Write::CreateRole { group: G1.into(), draft: RoleDraft { name: "Greeters".into(), description: "Welcome new members.".into(), permissions: s(&["group-instance-join"]), self_assignable: true, ..Default::default() } }, None)),
                "groups-confirm-edit-role" => {
                    let edit = RoleEdit { name: "Featured artists".into(), requires_two_factor: true, ..RoleEdit::of(&r[3]) };
                    Some(prepared(Write::EditRole { group: G1.into(), baseline: r[3].clone(), edit, back: None }, Some(r[3].clone())))
                }
                "groups-confirm-delete-role" => Some(prepared(Write::DeleteRole { group: G1.into(), role: "grol_events".into() }, Some(r[4].clone()))),
                "groups-confirm-post" => Some(prepared(Write::CreatePost { group: G1.into(), draft: PostDraft { title: "Saturday showcase".into(), text: "Bring what you made this week. We start at 20:00 in the gallery world.".into(), role_ids: s(&["grol_artist", "grol_events"]), send_notification: true, ..Default::default() }, of: String::new() }, None)),
                "groups-confirm-group-photo" => Some(prepared(Write::CreatePost { group: G1.into(), draft: PostDraft { title: "Rooftop sunset group photo".into(), text: "Everyone gather on the terrace in 5 minutes for the group picture!".into(), send_notification: true, group_photo: true, auto_invite: true, ..Default::default() }, of: String::new() }, None)),
                "groups-confirm-delete-post" => Some(prepared(Write::DeletePost { group: G1.into(), post: posts()[2].clone() }, None)),
                "groups-confirm-upload" => Some(prepared(Write::Upload { tag: FileTag::Gallery, group: G1.into(), staged: crate::controller::groups::Staged { name: "00000000-0000-4000-8000-000000000000.png".into(), size: 2_811_204, sha256: String::new() }, art: None }, None)),
                "groups-confirm-put-back" => Some(prepared(Write::ApplyArt { group: G1.into(), slot: ArtSlot::Icon, file: "file_00000000-0000-4000-8000-0000000a11ce".into(), back: Some("op-moved".into()) }, None)),
                "groups-confirm-apply" => Some(prepared(Write::ApplyArt { group: G1.into(), slot: ArtSlot::Banner, file: "file_up".into(), back: None }, None)),
                _ => None,
            };
            stage::named(state, "Desktop Tester");
            // The page-level states that are the window's, not the page's (uncertain writes, refusals, uploads kept).
            match n {
                "groups-outcome-unknown" => {
                    if let Some(e) = entry(&Scope::of(snapshot), "op-unknown", Kind::CreatePost, Stands::Unknown, None) {
                        let list = vec![crate::controller::groups::Candidate { id: "gpos_1".into(), label: "Saturday showcase".into(), url: String::new(), at: Some("2026-11-21T19:00:00Z".into()), like: crate::controller::groups::Likeness::NotExactly }];
                        stage::entry(state, e, Some(crate::controller::groups::Observation::Candidates(list)));
                    }
                }
                "groups-outcome-not-shown" => {
                    if let Some(e) = entry(&Scope::of(snapshot), "op-role", Kind::AssignRole, Stands::Unknown, None) {
                        stage::entry(state, e, Some(crate::controller::groups::Observation::ShowsNot));
                    }
                    if let Some(e) = entry(&Scope::of(snapshot), "op-up", Kind::UploadGallery, Stands::Unknown, None) {
                        stage::picture(ctx, state, "https://api.vrchat.cloud/api/1/file/file_up/1/file", color_image(&landscape(480, 270, 1)));
                        let list = vec![crate::controller::groups::Candidate { id: "file_00000000-0000-4000-8000-0000000a11ce".into(), label: String::new(), url: "https://api.vrchat.cloud/api/1/file/file_up/1/file".into(), at: Some("2026-11-21T19:00:00Z".into()), like: crate::controller::groups::Likeness::Since }];
                        stage::entry(state, e, Some(crate::controller::groups::Observation::Candidates(list)));
                    }
                }
                "groups-outcome-moved" => {
                    if let Some(mut e) = entry(&Scope::of(snapshot), "op-moved", Kind::ApplyBanner, Stands::Done, None) {
                        e.beside = Beside { moved: vec![Part::Icon, Part::Nameplate, Part::Rules], unread: vec![Part::Links] };
                        stage::entry(state, e, None);
                        stage::back(state, "op-moved", Write::ApplyArt { group: G1.into(), slot: ArtSlot::Icon, file: "file_icon".into(), back: Some("op-moved".into()) });
                    }
                }
                "groups-outcome-unreadable" => {
                    stage::unreadable(state, 1);
                    if let Some(e) = entry(&Scope::of(snapshot), "op-post", Kind::DeletePost, Stands::Unknown, None) {
                        stage::entry(state, e, Some(crate::controller::groups::Observation::CannotTell(crate::controller::groups::Unclear::NotSeen)));
                    }
                }
                "groups-outcome-refused-role" => {
                    let give = prepared(Write::MemberRole { group: G1.into(), user: members()[0].user_id.clone(), membership: members()[0].membership().unwrap(), role: "grol_mod".into(), add: true }, Some(r[2].clone()));
                    let said = orbiters_core::vrchat_api::GroupRefusal { status: 403, words: "Made-up words: this is where VRChat's own answer shows".into() };
                    state.said = Some(crate::pages::groups::refused_text(Some(&give), crate::controller::groups::Failure::Api(orbiters_core::vrchat_api::GroupFailure::Forbidden), Some(&said)));
                }
                "groups-outcome-refused" => state.said = Some(crate::pages::groups::failure_text(crate::controller::groups::Failure::Api(orbiters_core::vrchat_api::GroupFailure::Forbidden))),
                "groups-look-uploaded" => {
                    stage::picture(ctx, state, "https://api.vrchat.cloud/api/1/file/file_up/1/file", color_image(&landscape(480, 270, 1)));
                    if let Some(e) = entry(&Scope::of(snapshot), "op-up", Kind::UploadGallery, Stands::Done, Some("file_up")) {
                        stage::entry(state, e, None);
                    }
                }
                _ => {}
            }
            if let Some(p) = confirm {
                let art = p.art.is_some().then(|| cards()[1].banner_url.clone());
                stage::confirming(state, p, origin, art.as_deref());
            }
        }
    }
    let _ = Color32::WHITE;
}
