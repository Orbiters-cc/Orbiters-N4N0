//! The launcher on Home (`pages/launcher`) over made-up people only (`orbiters_core::launcher::sample` and more of the
//! same, pictures painted here): the list, the database-only list, a row hovered with a boop and a request just sent,
//! a profile open, an invite, and (run with `--width 900`) the rail and its drawer.
use orbiters_core::locks::*;
use super::{Page, Scenario};
use crate::app::App;
use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureOptions};
use crate::pages::launcher::mine::Editing;
use orbiters_core::launcher::*;

const NOW: i64 = 1_795_000_000;

pub(super) const NAMES: [&str; 36] = [
    "launcher-list",
    "launcher-invite",
    "launcher-hover",
    "launcher-modal",
    "launcher-database",
    "launcher-starting",
    "launcher-no-engine",
    "launcher-not-installed",
    "launcher-engine-downloading",
    "launcher-engine-sign-in",
    "launcher-engine-game",
    "launcher-small",
    "launcher-small-drawer",
    "launcher-small-modal",
    // REQUEST15 7: the Play buttons with VRChat's profiles, the account's own profile changed where it shows.
    "launcher-running-one",
    "launcher-profiles",
    "launcher-profile-starting",
    "launcher-mine-status-text",
    "launcher-mine-bio",
    "launcher-mine-saved",
    "launcher-mine-failed",
    "launcher-mine-banner",
    "launcher-mine-icons",
    "launcher-mine-gallery",
    "launcher-small-profiles",
    "launcher-small-mine",
    // REQUEST15 third pass: signed out (or another account) with the old list still the data, a profile open before.
    "launcher-stale",
    "launcher-small-stale",
    // Request16 1: the status list open under its pill, each row's dot in its status's colour.
    "launcher-mine-status",
    // REQUEST18 1: every boop received is a row of the friends' one list, before the friends: six; thirty (and an invite
    // request), at the list's top ("launcher-boops-30-scrolled": the same list scrolled past them).
    "launcher-boops-6",
    "launcher-boops-30",
    // Batch 1203: "Dismiss all" just pressed on four boops (two left from another moment): its Undo at the list's top.
    "launcher-boops-2-undone",
    // REQUEST20 3: the friends in VRCNext's sections (favourites in the game by group, in game, on the website, offline):
    // some folded; one favourite group in the game (one Favourites section); a search across the sections; the same list
    // scrolled down to the website and offline ones ("launcher-sections-scrolled" below). "launcher-list" is all open.
    "launcher-sections-folded",
    "launcher-sections-one-group",
    "launcher-sections-search",
    "launcher-sections-copy",
];

/// Batch 1129 B: a signed-in account's list that does not follow VRChat, said at its head: waiting for Orbiters out of reach
/// (the list kept from two days before), VRChat not answering, the live updates cut, a moment of connecting (quiet), the
/// pointer on Try again; and a session VRChat ended (the list put away, said as that).
pub(super) const BEHIND: [&str; 7] = ["launcher-behind-away", "launcher-behind-orbiters", "launcher-behind-vrchat", "launcher-behind-live", "launcher-behind-connecting", "launcher-behind-hover", "launcher-session-ended"];

/// Stream V (sync 1130): no VRChat sign-in in N4N0, VRCX running and writing: connected through it (the friends live as its
/// files, one quiet line instead of the sign-in prompts); the same when N4N0's own session ended; VRCX closed 4 minutes
/// ago (its copy, said with its age); a row hovered (Request and Boop greyed, why on hover); Settings' VRChat account with
/// "Use my VRCX sign-in".
/// Round 2: the invites, request and boop VRCX recorded (Home's Where and the list), a friend's profile with Join and
/// Select, the reason on a private friend's greyed Request.
pub(super) const CONNECTED: [&str; 9] = [
    // Owner feedback on 0.3.13-dev.12: friends with no picture address at all (as VRCNext's cache gave them), their
    // pictures only kept here from a session before: each row shows it.
    "launcher-vrcx-kept-faces",
    "launcher-vrcx-connected",
    "launcher-vrcx-session-ended",
    "launcher-vrcx-stale",
    "launcher-vrcx-tooltip",
    "launcher-vrcx-settings",
    "launcher-vrcx-invites",
    "launcher-vrcx-modal",
    "launcher-vrcx-private-tooltip",
];

/// The sign-in as each of [`BEHIND`] has it.
fn behind_login(s: &mut crate::state::Snapshot, name: &str) {
    use crate::controller::vrchat_login::Status;
    let me = orbiters_core::vrchat_api::User { id: "usr_00000000-0000-4000-8000-000000000000".into(), display_name: "Sample Me".into(), ..Default::default() };
    // Verified for a made-up member, whom the scenario's service stands in as signed in to Orbiters (`vrchat_kept::member`).
    let verified_for = Some(VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: Some(me.id.clone()) });
    s.vrchat_login = match name {
        "launcher-behind-orbiters" | "launcher-behind-hover" => Status { waiting: true, restoring: true, known: Some(me), verified_for, ..Status::default() },
        "launcher-behind-connecting" => Status { restoring: true, known: Some(me), verified_for, ..Status::default() },
        "launcher-session-ended" => Status { known: Some(me.clone()), error: Some(orbiters_i18n::tr!("VRChat ended the session of {name}. Sign in again to use it here.", name = me.display_name)), verified_for, ..Status::default() },
        _ => Status { allowed: true, user: Some(me), verified_for, ..Status::default() },
    };
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for name in CONNECTED {
        let mut snapshot = base.clone();
        // Signed out of VRChat for certain (Settings: the sign-in allowed, its card shown), for the made-up member the
        // scenario's service stands in as signed in to Orbiters (`vrchat_kept::member`).
        let verified_for = Some(VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: None });
        snapshot.vrchat_login = crate::controller::vrchat_login::Status { allowed: name == "launcher-vrcx-settings", verified_for, ..Default::default() };
        if name == "launcher-vrcx-session-ended" {
            behind_login(&mut snapshot, "launcher-session-ended");
        }
        // The status area reads the service's list.
        *snapshot.launcher = data(name);
        let settings = name == "launcher-vrcx-settings";
        scenarios.push(Scenario {
            name,
            page: if settings { Page::Settings } else { Page::Home },
            snapshot,
            frames: 100,
            open_detail: false,
            toasts: vec![],
            // On the greyed Request pill of the first row: its reason on hover.
            // On the first row's Select or greyed Request; on Pixel Fox's (a private instance) greyed Request: the reason.
            pointer: match name {
                "launcher-vrcx-tooltip" => Some(pos2(1205.0, 366.0)),
                "launcher-vrcx-private-tooltip" => Some(pos2(1205.0, 598.0)),
                _ => None,
            },
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    for name in BEHIND {
        let mut snapshot = base.clone();
        behind_login(&mut snapshot, name);
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: (name == "launcher-behind-hover").then_some(pos2(1025.0, 311.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Settings' Play VRChat card (its launch options), scrolled to.
    // REQUEST15 4: the FPS booster's slider in Settings (scrolled down to its card).
    for (name, scroll) in [("launcher-settings", 1500.0), ("launcher-settings-2", 2000.0), ("launcher-settings-booster", 820.0)] {
        scenarios.push(Scenario {
            name,
            page: Page::Settings,
            snapshot: base.clone(),
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll,
            world: None,
            home: None,
            library: None,
        });
    }
    // Request15 10: Home beside the launcher (its compact features) for an account without N4N0 calls: Call greyed out,
    // "Coming soon", a press told (run with --width 1040 --height 700 too).
    scenarios.push(Scenario {
        name: "launcher-calls-soon",
        page: Page::Home,
        snapshot: super::without_calls(&base),
        frames: 100,
        open_detail: false,
        toasts: vec![(super::toast::Kind::Info, "Calls are coming soon to Orbiters - N4N0. They aren't open for your account yet.")],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    // Request16 3: scrollbars show only while scrolling. Home and the friends list half a second after a turn of the wheel over each (their bars up); run with
    // `--extend 90 --sequence 90` to see them fade once the wheel stops. "launcher-list" is the same page at rest, no bar.
    // REQUEST18 1: the friends' list with thirty boops at its top, scrolled past them by one turn of the wheel over it.
    for (name, pointer, scroll) in [
        ("launcher-scrolled", pos2(560.0, 520.0), 400.0),
        ("launcher-friends-scrolled", pos2(1100.0, 560.0), 400.0),
        ("launcher-boops-30-scrolled", pos2(1100.0, 560.0), 1720.0),
        ("launcher-sections-scrolled", pos2(1100.0, 560.0), 1300.0),
    ] {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot: base.clone(),
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: Some(pointer),
            scroll,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1201 C: the side's VRChat servers row (an incident, made up), Home's VRChat cache card (sizes made up; VRChat closed,
    // then running), and a friend row's right-press menu (`-right-click`: a right press where the pointer is).
    {
        use crate::controller::vrchat_cache::{Kind, State, Status as Cache};
        use crate::controller::vrchat_service::{Health, Status as Service};
        let sizes = vec![(Kind::WorldsAndAvatars, 31_800_000_000), (Kind::Pictures, 1_150_000_000), (Kind::Web, 4_000_000)];
        let mut closed = base.clone();
        closed.vrchat_service = Service { health: Health::Major, incidents: vec!["Login issues".into()], ..Default::default() };
        closed.vrchat_cache = Cache { state: State::Measured, sizes: sizes.clone(), said: None, cleaned: false, plan: 1 };
        closed.vrchat.running = false;
        let mut running = base.clone();
        running.vrchat_service = Service { health: Health::Operational, incidents: vec![], ..Default::default() };
        running.vrchat_cache = Cache { state: State::Measured, sizes, said: None, cleaned: false, plan: 1 };
        running.vrchat.running = true;
        let mut cleaned = closed.clone();
        cleaned.vrchat_service = Service { health: Health::Maintenance, incidents: vec!["Database Maintenance".into()], ..Default::default() };
        cleaned.vrchat_cache = Cache { state: State::Measured, sizes: vec![(Kind::WorldsAndAvatars, 0), (Kind::Pictures, 0), (Kind::Web, 0)], said: Some("32.9 GB freed. VRChat downloads again what it needs.".into()), cleaned: true, plan: 2 };
        for (name, snapshot, pointer, scroll) in [
            ("launcher-b1201c-service", closed.clone(), None, 0.0),
            ("launcher-b1201c-cache", closed.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c-cache-running", running.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c-cache-cleaned", cleaned, Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c-right-click", running.clone(), Some(pos2(1100.0, 436.0)), 0.0),
            ("launcher-b1201c-signed-right-click", {
                let mut s = running;
                s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_sample".into(), name: "Sample Me".into() };
                s
            }, Some(pos2(1100.0, 436.0)), 0.0),
        ] {
            scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer, scroll, world: None, home: None, library: None });
        }
        // Round 4: the status unfolded (made-up services, an incident, a maintenance, the day's graphs); Home's Free space tile, its
        // Quick clean dialog (made-up captures, one kept) and its Move dialog.
        let mut unfolded = closed.clone();
        unfolded.settings.status_details_open = true;
        unfolded.vrchat_service = status_details();
        let mut quick = closed.clone();
        quick.quick_clean = quick_clean_sample();
        quick.settings.picture_folders = vec!["D:/Pictures/VRChat archive".into(), "E:/Backups/VRChat".into()];
        let mut chosen = quick.clone();
        chosen.settings.quick_clean_choice = Some(orbiters_core::settings::QuickCleanChoice { ticked: vec!["vrchat-downloads".into(), "recordings".into(), "avatar-search".into(), "old-logs".into()], age_days: 30 });
        let after = quick_clean_after(&quick);
        for (name, snapshot, pointer, scroll) in [
            ("launcher-b1201c4-status-folded", closed.clone(), None, 0.0),
            ("launcher-b1201c4-status-unfolded", unfolded, None, 0.0),
            ("launcher-b1201c4-home", quick.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c4-clean-dialog", quick.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c4-move-dialog", quick.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            // Round 6: the checklist as it opens (the defaults), with the captures shown and a choice made, and after a clean.
            ("launcher-b1201c6-clean", quick.clone(), Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c6-clean-open", chosen, Some(pos2(560.0, 520.0)), 3000.0),
            ("launcher-b1201c6-clean-after", after, Some(pos2(560.0, 520.0)), 3000.0),
        ] {
            scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer, scroll, world: None, home: None, library: None });
        }
        // Round 5: the graphs as they come (two read, one being read, one that could not be, its Retry), and nothing read yet.
        let mut coming = closed.clone();
        coming.settings.status_details_open = true;
        coming.vrchat_service = status_details();
        {
            let metrics = &mut coming.vrchat_service.details.metrics;
            metrics[2] = crate::parts::vrchat_service::Metric { kind: metrics[2].kind, loading: true, ..Default::default() };
            metrics[3] = crate::parts::vrchat_service::Metric { kind: metrics[3].kind, failed: true, ..Default::default() };
        }
        let mut first = closed.clone();
        first.settings.status_details_open = true;
        first.vrchat_service.details.loading = true;
        first.vrchat_service.details.metrics = crate::parts::vrchat_service::MetricKind::ALL.iter().map(|k| crate::parts::vrchat_service::Metric { kind: *k, loading: true, ..Default::default() }).collect();
        // Round 5's glitches: status.vrchat.com's own answers recorded on 2026-12-02 (tests/fixtures/vrchat-status), as they draw.
        let mut live = closed.clone();
        live.settings.status_details_open = true;
        live.vrchat_service = status_live();
        for (name, snapshot) in [("launcher-b1201c5-status-coming", coming), ("launcher-b1201c5-status-first", first), ("launcher-b1201c5-status-live", live)] {
            scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
        }
    }
    // Batch 1205: Orbiters' and Furality's VRChat accounts (the built-in service accounts) among the made-up friends, one of
    // them in a world ([`data`]): listed last, under Offline, in "Service accounts", not counted online; then a friend row's
    // menu with Copy link, Copy name and Copy ID (`-right-click`).
    for (name, pointer, scroll) in [("launcher-b1205-service", Some(pos2(1100.0, 520.0)), 3000.0), ("launcher-b1205-copy-right-click", Some(pos2(1100.0, 436.0)), 0.0)] {
        let mut snapshot = base.clone();
        *snapshot.launcher = data(name);
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer, scroll, world: None, home: None, library: None });
    }
    // Batch 1201 C round 3: three friend alerts on made-up friends (one with a state, one on status words, one with both, switched
    // off): their rows' bells and the header's count, the Notifications list, the "Notify when…" editor; on Home and on Social.
    for (name, page) in [
        ("launcher-b1201c3-bells", Page::Home),
        ("launcher-b1201c3-list", Page::Home),
        ("launcher-b1201c3-editor", Page::Home),
        ("launcher-b1201c3-social-list", Page::Social),
    ] {
        scenarios.push(Scenario { name, page, snapshot: with_alerts(&base, name), frames: 100, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // b1217 [D1] [D3]: a friend's profile with the instances shared with them (an invite asked of them 12 minutes ago,
    // under Request invite), the same scrolled to the stays, one with none yet; the list's rows with two invites asked
    // within the hour (12 and 48 minutes ago) and the alerts' count ([D4]).
    for (name, pointer, scroll) in [
        ("launcher-b1217-together", None, 0.0),
        ("launcher-b1217-together-scrolled", Some(pos2(640.0, 560.0)), 420.0),
        ("launcher-b1217-together-empty", None, 0.0),
        ("launcher-b1217-together-met", None, 0.0),
        ("launcher-b1217-together-loading", None, 0.0),
        ("launcher-b1217-together-failed", None, 0.0),
        // Batch 1239: VRChat used through another of the person's computers: its line on Home, and an invite asked for through it.
        ("launcher-through", None, 0.0),
        ("launcher-through-asked", None, 0.0),
        // That computer did not say yet whether it does what is pressed here.
        ("launcher-through-checking", None, 0.0),
        ("launcher-b1217-asked-rows", None, 0.0),
    ] {
        let mut snapshot = with_alerts(&base, name);
        let me = match &snapshot.launcher.source {
            Source::SignedIn { user_id, .. } => user_id.clone(),
            _ => String::new(),
        };
        snapshot.social.account = Some(me);
        snapshot.social.requested.insert("usr_00000000-0000-4000-8000-000000000002".into(), NOW - 12 * 60);
        snapshot.social.requested.insert("usr_00000000-0000-4000-8000-000000000005".into(), NOW - 48 * 60);
        if name.starts_with("launcher-through") {
            snapshot.vrchat_login.through = Some(crate::controller::vrchat_login::Through { device: "made-up".into(), name: "Studio PC".into(), live: true, acts: crate::controller::vrchat_login::Acts::Does });
        }
        if name == "launcher-through-checking" {
            snapshot.vrchat_login.through.as_mut().unwrap().acts = crate::controller::vrchat_login::Acts::Unknown;
        }
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer, scroll, world: None, home: None, library: None });
    }
    // REQUEST17: the list's pictures are VRChat addresses (made up) kept on this computer from an earlier run: read from
    // that cache by the loader, no network, on screen within frames of being asked (the frames are printed).
    scenarios.push(Scenario {
        name: "launcher-pictures-cached",
        page: Page::Home,
        snapshot: base.clone(),
        frames: 100,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    // REQUEST19 1: the member's Explorer points on Home's profile card (made-up standings): a title on the way to the next,
    // none yet, the top title, Orbiters not said yet, and signed out of Orbiters (no chip). Run with --width 1040 and
    // --width 900 too, and --language fr / ja.
    let signed_out = super::with_account(&base, crate::state::AccountState::SignedOut, None);
    for (name, snapshot) in [
        ("launcher-points", super::with_explorer_points(&base, 12.5)),
        ("launcher-points-zero", super::with_explorer_points(&base, 0.0)),
        ("launcher-points-top", super::with_explorer_points(&base, 1200.0)),
        ("launcher-points-waiting", base.clone()),
        ("launcher-points-signed-out", signed_out),
        ("launcher-small-points", super::with_explorer_points(&base, 12.5)),
    ] {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // b1203: Home's "Your VRChat profile" card without a VRChat session, by state: not signed in to Orbiters (the Orbiters
    // sign-in, said as such), its sign-in waiting in the browser, Orbiters said no, and signed in (Sign in to VRChat).
    for (name, account, refused) in [
        ("launcher-vrchat-sign-in-orbiters", crate::state::AccountState::SignedOut, false),
        ("launcher-vrchat-sign-in-finish", crate::state::AccountState::SigningIn, false),
        ("launcher-vrchat-sign-in-not-open", base.account.state.clone(), true),
        ("launcher-vrchat-sign-in", base.account.state.clone(), false),
    ] {
        let mut snapshot = super::with_account(&base, account, None);
        (snapshot.vrchat_login.allowed, snapshot.vrchat_login.refused, snapshot.vrchat_login.user) = (false, refused, None);
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // REQUEST20 2: Where, above Home's Play buttons (made-up places only). Run with --width 1040 --height 700 and
    // --width 900 too, and --language fr / ja. REQUEST21 6 and 7: All tools, Where's previous instances.
    for name in WHERE.into_iter().chain(PREVIOUS).chain(SELECT) {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot: base.clone(),
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: match name {
                "launcher-select-row" => Some(pos2(1100.0, 495.0)),
                "launcher-request-row" => Some(pos2(1100.0, 669.0)),
                _ => None,
            },
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1129 D: Previous instances' stars, signed in to VRChat: worlds in a favorite list filled, the others outlined; a star's
    // list of favorite lists open (a full one dim, saying so); a filled star's one way out; its hover (the list it is in).
    for name in STARS {
        let mut snapshot = with_favorites(&base);
        if name == "launcher-where-previous-star-hover" {
            snapshot.world_favorites.busy = None;
        }
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: (name == "launcher-where-previous-star-hover").then_some(pos2(948.0, 362.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1129 E1/E2: Home's launch options (the dialog; options of the profile's own, with the button's dot; what cannot be
    // given) and Customize under the pointer.
    let mut chosen = base.clone();
    chosen.settings.launch.choose(
        0,
        orbiters_core::vrchat_launch::LaunchOptions {
            fps: Some(144),
            monitor: Some(2),
            fullscreen: Some(true),
            watch_worlds: true,
            debug_gui: true,
            video_decoding: Some(orbiters_core::vrchat_launch::VideoDecoding::Hardware),
            extra: "--sample-flag".into(),
            ..Default::default()
        },
    );
    for (name, snapshot, pointer) in [
        ("launcher-options", base.clone(), None),
        ("launcher-options-changed", chosen.clone(), None),
        ("launcher-options-problem", base.clone(), None),
        ("launcher-options-dot", chosen, None),
        ("launcher-customize", base.clone(), Some(OPTIONS_CUSTOMIZE)),
    ] {
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer, scroll: 0.0, world: None, home: None, library: None });
    }
    for name in NAMES {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot: base.clone(),
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: (name == "launcher-hover").then_some(pos2(1150.0, 377.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1211: friend presence heatmap + common presence inside the desktop user modal (full, scrolled, short history, empty).
    for (name, pointer, scroll) in [
        ("launcher-modal-heatmap", None, 0.0),
        ("launcher-modal-heatmap-scrolled", Some(pos2(765.0, 625.0)), 340.0),
        ("launcher-modal-heatmap-short", None, 0.0),
        ("launcher-modal-heatmap-empty", None, 0.0),
    ] {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot: base.clone(),
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer,
            scroll,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1329: what the profile says of the friend's N4N0, in each state, and the question with what the link is for.
    for name in N4N0_LINE {
        let snapshot = with_n4n0_line(&base, name);
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// Batch 1329: the friend's profile with its line on N4N0 (and "Want to play with you" where they have it), and the question on Home.
pub(super) const N4N0_LINE: [&str; 9] = [
    "launcher-modal-n4n0-signed-out",
    "launcher-modal-n4n0-codes-off",
    "launcher-modal-n4n0-unverified",
    "launcher-modal-n4n0-unlinked",
    "launcher-modal-n4n0-not-seen-verified",
    "launcher-modal-n4n0-not-seen",
    "launcher-modal-n4n0-has",
    "launcher-n4n0-question-why",
    "launcher-n4n0-question-signed-out",
];

/// Made-up account and links for [`N4N0_LINE`].
fn with_n4n0_line(base: &crate::state::Snapshot, name: &str) -> crate::state::Snapshot {
    use crate::parts::vrchat_link::{Linked, Offer, Status};
    let mut s = base.clone();
    let me = "usr_00000000-0000-4000-8000-000000000000";
    let state = name.trim_start_matches("launcher-modal-n4n0-");
    s.account.state = if state == "signed-out" { crate::state::AccountState::SignedOut } else { crate::state::AccountState::SignedIn { username: "Desktop Tester".into() } };
    s.settings.consent.friends = state != "codes-off";
    let question = name == "launcher-n4n0-question-why";
    let offer = (question || state == "unlinked").then(|| Offer { vrchat_id: me.into(), display_name: "Nova Alt".into(), popup: question, ..Default::default() });
    let linked = Linked { vrchat_id: me.into(), display_name: "Nova Alt".into(), how: if state == "not-seen-verified" { "staff" } else { "claimed" }.into(), proven: state == "not-seen-verified", primary: true, ..Default::default() };
    s.vrchat_link = Status {
        read: true,
        open: true,
        max: 5,
        accounts: if offer.is_some() { vec![] } else { vec![linked] },
        friends_on_claim: question || matches!(state, "unlinked" | "not-seen" | "has"),
        offer,
        ..Default::default()
    };
    // Batch 1332: nobody signed in to Orbiters: the same question, whose Yes opens the sign-in.
    if name == "launcher-n4n0-question-signed-out" {
        s.account.state = crate::state::AccountState::SignedOut;
        s.vrchat_link = Status { sign_in: true, offer: Some(Offer { vrchat_id: me.into(), display_name: "Nova Alt".into(), ..Default::default() }), ..Default::default() };
    }
    let mut social = (*s.social).clone();
    social.account = Some(me.into());
    social.play_intents.open = matches!(state, "not-seen" | "not-seen-verified" | "has");
    if state == "has" {
        social.play_intents.eligible.insert("usr_00000000-0000-4000-8000-000000000001".into());
    }
    s.social.set(social);
    s
}

/// The heatmap the heatmap scenes show: the made-up sample, or a view the live read wrote
/// (`examples/presence_live.rs --dump`, from copies of a real VRCX history) when `ORBITERS_SHOT_HEATMAP` names its file.
/// Such pictures show real people's habits: they stay on the computer that made them.
pub(super) fn shown_heatmap(
    person: &str,
    sample: impl FnOnce() -> orbiters_core::presence_history::PresenceHeatmap,
) -> orbiters_core::presence_history::PresenceHeatmap {
    let read = std::env::var_os("ORBITERS_SHOT_HEATMAP")
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<orbiters_core::presence_history::PresenceHeatmap>(&bytes).ok());
    match read {
        Some(mut hm) => {
            hm.person = person.to_string();
            hm
        }
        None => sample(),
    }
}

/// Where the pointer is for Home's Customize (its hint), in a 1440 × 900 window.
const OPTIONS_CUSTOMIZE: egui::Pos2 = egui::Pos2 { x: 960.0, y: 92.0 };

/// REQUEST20 2's pictures: Where with an invite, an event, the last instance and the places visited most
/// ("launcher-where"; its second page; a card chosen; a new instance's kind changed and its list open; one being
/// made), only places visited, nothing visited yet, the history still read, signed out of VRChat, no pictures
/// (offline), a chosen card gone, an event waiting for its invite, and a profile of another account chosen.
pub(super) const WHERE: [&str; 20] = [
    "launcher-where",
    "launcher-where-page-2",
    "launcher-where-selected",
    "launcher-where-kind",
    "launcher-where-kind-list",
    "launcher-where-making",
    "launcher-where-frequent",
    "launcher-where-nothing",
    "launcher-where-loading",
    "launcher-where-signed-out",
    "launcher-where-offline",
    "launcher-where-expired",
    "launcher-where-waiting",
    "launcher-where-other-profile",
    "launcher-where-unknown-profile",
    "launcher-joining",
    "launcher-joining-failed",
    "launcher-where-no-log",
    "launcher-small-where",
    // Batch 1215 events: the invite card says the invite's age (five minutes old).
    "launcher-where-invite-age",
];

/// REQUEST21 6 and 7: Home's All tools; Where's Previous instances, its sheet over Home (forty made-up instances), searched,
/// empty, a row being asked about, one VRChat said is closed (New instance of this world offered, its kind), one
/// chosen (the sheet put away: Where's selected card), a closed one taken as a new instance, and signed out of VRChat.
pub(super) const PREVIOUS: [&str; 10] = [
    "launcher-all-tools",
    "launcher-where-previous",
    "launcher-where-previous-search",
    "launcher-where-previous-empty",
    "launcher-where-previous-asking",
    "launcher-where-previous-closed",
    "launcher-where-previous-kind-list",
    "launcher-where-previous-selected",
    "launcher-where-previous-new",
    "launcher-where-previous-signed-out",
];

/// Batch 1129 D: Previous instances' stars ([`with_favorites`]).
pub(super) const STARS: [&str; 4] = ["launcher-where-previous-stars", "launcher-where-previous-star-list", "launcher-where-previous-star-remove", "launcher-where-previous-star-hover"];

/// Made-up world favorites of the sample's VRChat account: two of the history's worlds in "Cozy spots", a list that is full, two more.
fn with_favorites(base: &crate::state::Snapshot) -> crate::state::Snapshot {
    use orbiters_core::vrchat_api::WorldFavorite;
    let mut s = base.clone();
    let world = |n: u64| format!("wrld_00000000-0000-4000-8000-{:012}", n);
    let mut worlds: Vec<WorldFavorite> = [401u64, 404].iter().map(|&n| WorldFavorite { id: format!("fvrt_{n}"), world: world(n), group: "worlds1".into() }).collect();
    worlds.extend((0..orbiters_core::vrchat_api::WORLD_GROUP_MOST as u64).map(|n| WorldFavorite { id: format!("fvrt_full{n}"), world: world(900 + n), group: "worlds3".into() }));
    s.world_favorites = crate::controller::world_favorites::Status {
        // The account the sheet's stars are staged for ([`stage_previous`]).
        user: Some("usr_00000000-0000-4000-8000-000000000000".into()),
        groups: vec![("worlds1".into(), "Cozy spots".into()), ("worlds2".into(), "Games night".into()), ("worlds3".into(), "Archive".into()), ("worlds4".into(), "worlds4".into())],
        worlds,
        read: true,
        // A press under way on one more.
        busy: Some(world(402)),
        ..Default::default()
    };
    s
}

/// REQUEST23: Select in Request's place on a friend whose instance takes the account without asking: their row under
/// the pointer, beside one that keeps Request; their profile, and one that keeps Request invite; Home while VRChat is
/// asked whether it is open, once VRChat said it is closed, and once chosen.
pub(super) const SELECT: [&str; 8] =
    ["launcher-select-row", "launcher-request-row", "launcher-select-modal", "launcher-request-modal", "launcher-select-asking", "launcher-select-closed", "launcher-select-picture", "launcher-select-home"];

/// Made-up instances of the history, newest first: world names of the sample, every kind, several regions.
fn previous_rows() -> Vec<crate::pages::launcher::previous::Visit> {
    const NAMES: [&str; 20] = [
        "Lantern Garden", "Midnight Rooftop", "Movie Night Hall", "Pixel Arcade", "Boat Valley", "Cloud Library", "Neon Alley", "Sunset Pier", "Quiet Forest Camp",
        "Starlight Observatory", "Retro Diner", "Crystal Caves", "Harbor Market", "Snowy Cabin", "Lofi Study Room", "Garden Teahouse", "Rainy Station", "Sky Island",
        "Moonlit Shrine", "Paper Lantern Street",
    ]; // i18n: not shown (made-up world names of the pictures)
    let kinds = ["~hidden(usr_00000000-0000-4000-8000-000000000004)", "~friends(usr_00000000-0000-4000-8000-000000000005)", "", "~private(usr_00000000-0000-4000-8000-0000000000ff)~canRequestInvite", "~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(public)"];
    let regions = ["eu", "us", "jp", "use"];
    (0..40u64)
        .map(|n| crate::pages::launcher::previous::Visit {
            world_id: format!("wrld_00000000-0000-4000-8000-{:012}", 400 + n % 20),
            instance: format!("{}{}~region({})", 10_000 + n * 37, kinds[n as usize % kinds.len()], regions[n as usize % regions.len()]),
            name: NAMES[n as usize % NAMES.len()].into(),
            at: NOW as u64 - 1_800 - n * 5 * 3_600,
        })
        .collect()
}

/// Where's previous instances for a scenario (nothing read, nothing asked of VRChat).
fn stage_previous(ctx: &egui::Context, state: &mut crate::pages::launcher::State, name: &str) {
    use crate::pages::launcher::selection::{Origin, Verified};
    let rows = previous_rows();
    let previous = &mut state.places.previous;
    match name {
        "launcher-where-previous-search" => previous.stand_in(rows.clone(), "Garden"),
        "launcher-where-previous-empty" => previous.stand_in(Vec::new(), ""),
        _ => previous.stand_in(rows.clone(), ""),
    }
    let checking = Verified::Checking { generation: 0, since: std::time::Instant::now() };
    let open = Verified::Open { at: std::time::Instant::now(), by: Default::default() };
    let mut stand = |n: usize, verified: Verified, new: bool| state.places.stand_in_instance(rows[n].clone(), Origin::Previous, verified, new);
    match name {
        "launcher-where-previous-asking" => stand(1, checking, false),
        "launcher-where-previous-closed" | "launcher-where-previous-kind-list" => stand(0, Verified::Closed, false),
        "launcher-where-previous-selected" => {
            stand(1, open, false);
            state.places.previous.stand_in_close();
        }
        "launcher-where-previous-new" => stand(0, Verified::Unverified, true),
        "launcher-where-previous-signed-out" => stand(2, Verified::Unverified, true),
        _ => {}
    }
    if STARS.contains(&name) {
        state.places.previous.stand_in_account("usr_00000000-0000-4000-8000-000000000000");
    }
    let _ = ctx;
}

/// Where's made-up places for a scenario, handed to the page (nothing is read).
pub(super) fn stage_where(ctx: &egui::Context, state: &mut crate::pages::launcher::State, name: &str, t: f64) {
    use crate::pages::launcher::destinations::{EventSoon, Frequent, HistoryView, LastVisit};
    use orbiters_core::vrchat_api::CreateAccess;
    let offline = name == "launcher-where-offline";
    if !offline {
        for n in 0..8 {
            let url = format!("sample://world/{n}");
            let texture = ctx.load_texture(url.clone(), picture(&url), TextureOptions::LINEAR);
            state.provide_picture(&url, texture);
        }
    }
    let world = |n: u32| format!("wrld_00000000-0000-4000-8000-{:012}", 300 + n);
    let pic = |n: u32| (!offline).then(|| format!("sample://world/{n}"));
    let day = 86_400u64;
    let now = NOW as u64;
    let often = |n: u32, name: &str, visits: u32, score: f64, p: u32| Frequent { world_id: world(n), name: name.into(), visits, score, last: now - day, picture: pic(p) };
    let history = HistoryView {
        frequent: vec![often(1, "Lantern Garden", 14, 9.1, 4), often(2, "Midnight Rooftop", 9, 6.2, 1), often(3, "Movie Night Hall", 6, 3.4, 5), often(4, "Pixel Arcade", 4, 2.0, 0)],
        last: Some(LastVisit {
            world_id: world(5),
            instance: "48213~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)~nonce(0a1b2c3d-0000-4000-8000-000000000000)".into(),
            name: "Boat Valley".into(),
            at: now - 3 * 3600,
            picture: pic(3),
        }),
    };
    let event = |location: bool| EventSoon {
        id: "00000000-0000-4000-8000-0000000000e1".into(),
        title: "Sample Build Night".into(),
        starts_at: NOW + 12 * 60,
        ends_at: Some(NOW + 2 * 3600),
        world_id: Some(world(7)),
        picture: pic(7),
        location: location.then(|| format!("{}:31337~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(public)~region(eu)", world(7))),
    };
    match name {
        "launcher-where-frequent" => state.places.stand_in(Some(history), Vec::new(), Some(false), true),
        "launcher-where-nothing" => state.places.stand_in(Some(HistoryView::default()), Vec::new(), None, true),
        "launcher-where-loading" => state.places.stand_in(None, Vec::new(), None, true),
        "launcher-where-signed-out" => state.places.stand_in(Some(history), Vec::new(), None, false),
        "launcher-where-waiting" => {
            state.places.stand_in(Some(history), vec![event(false)], Some(true), true);
            state.places.stand_in_choose("event:00000000-0000-4000-8000-0000000000e1", "Sample Build Night", false);
        }
        _ => state.places.stand_in(Some(history), vec![event(true)], Some(true), true),
    }
    match name {
        "launcher-where-page-2" => state.places.stand_in_page(1),
        "launcher-where-selected" | "launcher-small-where" => state.places.stand_in_choose("invite:not_00000000-0000-4000-8000-000000000001", "Chill House", true),
        "launcher-where-kind" | "launcher-where-kind-list" | "launcher-where-making" => {
            let key = format!("often:{}", world(1));
            state.places.stand_in_choose(&key, "Lantern Garden", false);
            if name == "launcher-where-kind" {
                state.places.stand_in_kind(&world(1), CreateAccess::Friends);
            }
            if name == "launcher-where-making" {
                state.places.stand_in_making(LaunchMode::Vr);
            }
            // Its card is on the second page of three at the usual width.
            state.places.stand_in_page(1);
        }
        "launcher-where-expired" => {
            let line = orbiters_i18n::tr!("{name} is no longer available: Play starts VRChat at home.", name = "Chill House");
            state.places.stand_in_notice(&line, t);
        }
        _ => {}
    }
}

/// Made-up people beyond the sample's seven, so the list looks lived in.
fn more_people(state: &mut LauncherState) {
    const FIRST: [&str; 12] = ["Velvet", "Byte", "Sunny", "Neon", "Cosmo", "Pebble", "Static", "Juniper", "Echo", "Tofu", "Glimmer", "Marble"];
    const LAST: [&str; 9] = ["Comet", "Wolf", "Static", "Otter", "Lynx", "Moth", "Kitsune", "Drake", "Finch"];
    const WORLDS: [(&str, &str); 5] = [("Sample Lounge", "eu"), ("Midnight Rooftop", "us"), ("Quiet Café", "jp"), ("Lantern Garden", "use"), ("Movie Night Hall", "eu")];
    const TEXTS: [&str; 8] = ["working on avatars", "", "afk, back soon", "dm for commissions", "chilling", "", "learning Japanese", "new world tonight!"];
    let accesses = [InstanceAccess::Public, InstanceAccess::Friends, InstanceAccess::FriendsPlus, InstanceAccess::InvitePlus, InstanceAccess::GroupPublic];
    let statuses = [Status::Active, Status::JoinMe, Status::AskMe, Status::Busy, Status::Active];
    let ranks = [Rank::TrustedUser, Rank::KnownUser, Rank::User, Rank::TrustedUser, Rank::NewUser];
    for n in 0..34u32 {
        let name = format!("{} {}", FIRST[n as usize % FIRST.len()], LAST[(n as usize * 5 + 2) % LAST.len()]);
        let (presence, whereabouts, status) = match n % 5 {
            0 | 1 => {
                let (world, region) = WORLDS[n as usize % WORLDS.len()];
                let access = accesses[n as usize % accesses.len()];
                let place = Place {
                    world_id: format!("wrld_00000000-0000-4000-8000-{:012}", 100 + n % 5),
                    world_name: world.into(),
                    world_picture: format!("sample://world/{}", n % 5),
                    instance_id: format!("{}~region({region})", 1000 + n),
                    access,
                    region: region.into(),
                };
                (Presence::InGame, Whereabouts::World(place), statuses[n as usize % statuses.len()])
            }
            2 => (Presence::InGame, Whereabouts::Private, Status::AskMe),
            3 if n < 20 => (Presence::Website, Whereabouts::Website, Status::Active),
            _ => (Presence::Offline, Whereabouts::Offline, Status::Offline),
        };
        let id = format!("usr_00000000-0000-4000-8000-{:012}", 100 + n);
        let favourite = match n {
            0 | 5 | 11 => vec!["group_0".to_string()],
            3 | 9 => vec!["group_1".to_string()],
            _ => vec![],
        };
        state.friends.push(Friend {
            id: id.clone(),
            name,
            look: Look {
                // Nameplates on some, banners on others, a banner colour on the rest.
                banner: if n % 3 == 0 { format!("sample://banner/{}", n % 7) } else { String::new() },
                nameplate: if n % 3 == 1 { format!("sample://banner/{}", (n + 3) % 7) } else { String::new() },
                banner_colour: (n % 3 == 2).then_some([(40 + n * 23 % 160) as u8, 60, (180 - n * 17 % 120) as u8]),
                icon_frame: if n % 7 == 3 { format!("sample://frame/{}", n % 3) } else { String::new() },
                icon: format!("sample://icon/{n}"),
                rank: ranks[n as usize % ranks.len()],
                supporter: n % 4 == 0,
            },
            status,
            status_text: TEXTS[n as usize % TEXTS.len()].into(),
            presence,
            whereabouts,
            platform: if n % 4 == 1 { Platform::Android } else { Platform::Pc },
            last_seen: Some(NOW - i64::from(n) * 5_400),
            note: String::new(),
            favourite_groups: favourite.clone(),
            boop_ready_at: None,
            request_ready_at: None,
            only_listed: false,
        });
        for g in &favourite {
            if let Some(group) = state.groups.iter_mut().find(|x| &x.id == g) {
                group.members.push(id.clone());
            }
        }
        let section = match presence {
            Presence::InGame => "in-game",
            Presence::Website => "website",
            Presence::Offline => "offline",
        };
        state.groups.iter_mut().find(|x| x.id == section).unwrap().members.push(id);
    }
    // The sample's own seven get pictures and worlds too.
    for (i, f) in state.friends.iter_mut().enumerate().take(7) {
        f.look.icon = format!("sample://icon/{}", 50 + i);
        if i != 2 {
            f.look.banner = format!("sample://banner/{}", i % 7);
        }
        if let Whereabouts::World(place) = &mut f.whereabouts {
            place.world_picture = format!("sample://world/{}", i % 5);
        }
    }
    if let Some(me) = state.me.as_mut() {
        me.look.icon = "sample://icon/60".into();
        me.look.banner = "sample://banner/3".into();
    }
    for invite in &mut state.invites {
        invite.from_icon = state.friends.iter().find(|f| f.id == invite.from_id).map(|f| f.look.icon.clone()).unwrap_or_default();
        if let Some(place) = invite.place.as_mut() {
            place.world_picture = "sample://world/2".into();
        }
    }
    for boop in &mut state.boops {
        boop.from_icon = state.friends.iter().find(|f| f.id == boop.from_id).map(|f| f.look.icon.clone()).unwrap_or_default();
    }
    // Sorted as the app sorts a list it read (VRCNext's order).
    let groups: Vec<(String, String)> = state.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
    orbiters_core::launcher_feed::regroup(state, &groups);
    if let Some(profile) = state.profile.as_mut() {
        profile.friend = state.friends[0].clone();
        // A profile someone dressed up: a picture of their avatar, a frame, a nameplate, badges of every kind.
        let look = &mut profile.friend.look;
        (look.banner, look.nameplate, look.icon_frame, look.supporter) = ("sample://portrait/2".into(), "sample://banner/5".into(), "sample://frame/1".into(), true);
        profile.friend.note = "Met on the rooftop, knows a lot about shaders. Ask about the lanterns next time.".into(); // i18n: not shown (made-up words)
        profile.adult = true;
        profile.bio = "Made-up person for drawing the page. Likes quiet worlds, rooftop sunsets and long talks about shaders.\nAlways up for a boop.".into();
        profile.links = vec!["https://example.com/nova".into(), "https://example.org/gallery".into()];
        profile.languages = vec!["eng".into(), "fra".into(), "jpn".into()];
        profile.badges.push(Badge { id: "bdg_sample2".into(), name: "Early supporter".into(), description: "Another made-up badge".into(), picture: String::new() });
        profile.badges.extend((3..14).map(|n| Badge { id: format!("bdg_sample{n}"), name: format!("Badge {n}"), description: "A made-up badge".into(), picture: format!("sample://badge/{n}") })); // i18n: not shown (made-up words)
    }
}

/// The page's data for a scenario.
/// VRChat's status as the page could say it (made up): services in two groups, an incident with its update, a maintenance, graphs.
fn status_details() -> crate::controller::vrchat_service::Status {
    use crate::controller::vrchat_service::*;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let service = |group: &str, name: &str, state| Service { group: group.into(), name: name.into(), state };
    Status {
        health: Health::Minor,
        incidents: vec!["Friends list slow".into()],
        details: Details {
            services: vec![
                service("API / Website", "Authentication / Login", ServiceState::Operational),
                service("API / Website", "Social / Friends List", ServiceState::Degraded),
                service("API / Website", "SDK Asset Uploads", ServiceState::Operational),
                service("API / Website", "Realtime Player State Changes", ServiceState::Operational),
                service("Realtime Networking", "USA, West (San José)", ServiceState::Operational),
                service("Realtime Networking", "USA, East (Washington D.C.)", ServiceState::Operational),
                service("Realtime Networking", "Europe (Amsterdam)", ServiceState::Operational),
                service("Realtime Networking", "Japan (Tokyo)", ServiceState::Operational),
            ],
            events: vec![
                Event { name: "Friends list slow".into(), maintenance: false, status: "identified".into(), update: "We found the cause and are rolling out a fix. Friends lists may load slowly meanwhile.".into(), at: now - 1200, from: None, until: None },
                Event { name: "Database Maintenance".into(), maintenance: true, status: "scheduled".into(), update: "Logins may fail for a few minutes during this window.".into(), at: now - 86_400, from: Some(now + 20 * 3600), until: Some(now + 23 * 3600) },
            ],
            metrics: status_live().details.metrics,
            read_at: now - 60,
            ..Default::default()
        },
    }
}

/// VRChat's status as status.vrchat.com answered on 2026-12-02 (the recorded summary and the day's four graphs, its last minute the read time).
pub(super) fn status_live() -> crate::controller::vrchat_service::Status {
    use crate::controller::vrchat_service::*;
    let end = 1_796_251_260;
    let mut s = Status::default();
    apply(&mut s, Piece::Summary(parse(include_str!("../../tests/fixtures/vrchat-status/summary.json"))), end);
    for (kind, json) in [
        (MetricKind::OnlineUsers, include_str!("../../tests/fixtures/vrchat-status/visits.json")),
        (MetricKind::ApiLatency, include_str!("../../tests/fixtures/vrchat-status/apilatency.json")),
        (MetricKind::ApiRequests, include_str!("../../tests/fixtures/vrchat-status/apirequests.json")),
        (MetricKind::ApiErrors, include_str!("../../tests/fixtures/vrchat-status/apierrors.json")),
    ] {
        apply(&mut s, Piece::Graph(kind, series(json, end, STEPS)), end);
    }
    s
}

/// Quick clean measured (made up): VRChat's three parts, three reconstructed captures (one kept) of different ages, Orbiters'
/// own caches.
fn quick_clean_sample() -> crate::parts::quick_clean::Status {
    use crate::controller::quick_clean::rows_of;
    use crate::controller::vrchat_cache::Kind;
    use crate::parts::quick_clean::{Capture, State, Status};
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let c = |title: &str, gb: f64, kept, days: i64| Capture { dir: format!("C:/Orbiters/Sessions/{title}").into(), title: title.into(), bytes: (gb * 1e9) as u64, kept, made_at: now - days * 86_400 };
    let captures = vec![c("Sunset Cove", 1.8, false, 41), c("Midnight Rooftop", 2.4, false, 9), c("Quiet Café", 0.9, true, 2)];
    let sizes = [212_000_000u64, 380_000_000, 96_000_000, 1_400_000_000, 31_000_000];
    let parts: Vec<(&str, &str, &str, u64)> = crate::controller::cleanable::PARTS.iter().zip(sizes).map(|(p, b)| (p.id(), p.title(), p.cost(), b)).collect();
    let rows = rows_of(Some(&[(Kind::WorldsAndAvatars, 27_100_000_000), (Kind::Pictures, 640_000_000), (Kind::Web, 120_000_000)]), &captures, &parts);
    Status { state: State::Measured, cache_plan: 1, rows, captures, vrchat_running: false, said: None, cleaned: false, ..Default::default() }
}

/// The same after a clean while VRChat ran: its rows left and saying why, the recordings and a cache freed.
fn quick_clean_after(base: &crate::state::Snapshot) -> crate::state::Snapshot {
    use crate::parts::quick_clean::Outcome;
    let mut s = base.clone();
    let q = &mut s.quick_clean;
    q.vrchat_running = true;
    let said = |id: &str, freed: u64, said: &str, whole: bool| (id.to_string(), Outcome { freed, said: said.into(), whole });
    let outcomes = [
        said("vrchat-downloads", 0, orbiters_i18n::tr(crate::controller::quick_clean::RUNNING), false),
        said("recordings", 4_200_000_000, "3.9 GB freed.", true),
        said("old-logs", 31_000_000, "30 MB freed.", true),
    ];
    for row in &mut q.rows {
        row.outcome = outcomes.iter().find(|(id, _)| *id == row.id).map(|(_, o)| o.clone());
        if row.id == "recordings" || row.id == "old-logs" {
            row.bytes = 0;
        }
    }
    q.said = Some("3.9 GB freed in all; some rows left things as they were.".into());
    // The freed captures' recordings are gone: only the kept one is left to choose.
    q.captures.retain(|c| c.kept);
    s.settings.quick_clean_choice = Some(orbiters_core::settings::QuickCleanChoice { ticked: vec!["vrchat-downloads".into(), "recordings".into(), "old-logs".into()], age_days: 0 });
    s
}

/// Made-up stays shared with a friend (b1217 [D1]), the newest first: one an hour ago, yesterday's, this week's, older
/// ones; one whose length was not recorded.
pub(super) fn shared_visits() -> Vec<orbiters_core::social::shared::SharedVisit> {
    const H: i64 = 3600;
    let stay = |n: u32, name: &str, access, region: &str, ago: i64, seconds: Option<i64>| orbiters_core::social::shared::SharedVisit {
        place: Place {
            world_id: format!("wrld_00000000-0000-4000-8000-{:012}", 900 + n),
            world_name: name.into(),
            world_picture: format!("sample://world/{}", n % 5),
            instance_id: {
                let mode = match access {
                    InstanceAccess::FriendsPlus => "~hidden(usr_00000000-0000-4000-8000-000000000002)",
                    InstanceAccess::Friends => "~friends(usr_00000000-0000-4000-8000-000000000002)",
                    InstanceAccess::InvitePlus => "~private(usr_00000000-0000-4000-8000-000000000002)~canRequestInvite",
                    InstanceAccess::GroupPublic => "~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(public)",
                    _ => "",
                };
                format!("{}{mode}~region({region})", 10_000 + n)
            },
            access,
            region: region.into(),
        },
        start: NOW - ago,
        end: seconds.map(|s| NOW - ago + s),
        seconds,
    };
    vec![
        stay(1, "Chill House", InstanceAccess::FriendsPlus, "eu", H, Some(52 * 60)),
        stay(2, "Midnight Rooftop Café", InstanceAccess::Friends, "eu", 26 * H, Some(2 * H + 15 * 60)),
        stay(3, "Harbor Lights", InstanceAccess::Public, "use", 3 * 24 * H, None),
        stay(4, "Lantern Garden", InstanceAccess::InvitePlus, "jp", 9 * 24 * H, Some(40 * 60)),
        stay(5, "Pixel Arcade", InstanceAccess::GroupPublic, "us", 20 * 24 * H, Some(H + 5 * 60)),
        stay(6, "Movie Night Theatre", InstanceAccess::Friends, "eu", 41 * 24 * H, Some(3 * H)),
    ]
}

/// The list of `name`, signed in, with three alerts on its first friends (batch 1201 C round 3).
fn with_alerts(base: &crate::state::Snapshot, name: &str) -> crate::state::Snapshot {
    use orbiters_n4n0_core::watches::{Watch, When};
    let mut s = base.clone();
    *s.launcher = data(name);
    // The list's own account (the page shows the list it stages).
    let me = match &s.launcher.source {
        Source::SignedIn { user_id, .. } => user_id.clone(),
        _ => String::new(),
    };
    let ids: Vec<(String, String)> = s.launcher.friends.iter().take(3).map(|f| (f.id.clone(), f.name.clone())).collect();
    let watch = |id: u64, (friend, who): &(String, String), when, contains: Option<&str>, every, on| Watch { by: Default::default(), id, account: me.clone(), friend: friend.clone(), name: who.clone(), when, every, made_at: 0, armed: true, fired: 0, contains: contains.map(str::to_string), on };
    s.friend_watch.watches = vec![
        watch(1, &ids[0], When::JoinMe, None, false, true),
        watch(2, &ids[1], When::Any, Some("gaming"), true, true),
        watch(3, &ids[2], When::Online, Some("late"), true, false),
    ];
    s
}

pub(super) fn data(name: &str) -> LauncherState {
    let mut s = sample();
    more_people(&mut s);
    if name == "launcher-through-checking" {
        s.only_shows(true);
    }
    // REQUEST20 2: the invite's world is the sketch's "Chill House"; signed out of VRChat, Play alone and no list's places.
    if WHERE.contains(&name) || PREVIOUS.contains(&name) || STARS.contains(&name) {
        if let Some(place) = s.invites.iter_mut().find(|i| i.kind == InviteKind::Invite).and_then(|i| i.place.as_mut()) {
            place.world_name = "Chill House".into();
        }
        if name == "launcher-where-invite-age" {
            if let Some(i) = s.invites.iter_mut().find(|i| i.kind == InviteKind::Invite) {
                i.received_at -= 5 * 60;
            }
        }
        if name == "launcher-where-signed-out" || name == "launcher-where-previous-signed-out" {
            s.source = Source::Nothing;
            s.possible = Possible { play: true, ..Default::default() };
            s.invites.clear();
            s.boops.clear();
        }
    }
    if let Some(n) = name.strip_prefix("launcher-boops-").and_then(|n| n.split('-').next()).and_then(|n| n.parse::<usize>().ok()) {
        // Made-up people of the list, newest first, a few minutes apart.
        s.boops = (0..n)
            .map(|i| {
                let f = &s.friends[(i * 7 + 3) % s.friends.len()];
                orbiters_core::launcher::Boop { id: format!("not_boop_{i:02}"), from_id: f.id.clone(), from_name: f.name.clone(), from_icon: f.look.icon.clone(), emoji: None, received_at: NOW - 40 - i as i64 * 170 }
            })
            .collect();
        if n < 10 {
            s.invites.retain(|i| i.kind != InviteKind::Request);
        }
    }
    // Batch 1205: the two built-in service accounts are friends too, one in a world (made-up looks, no picture).
    if name.starts_with("launcher-b1205") {
        for (n, (id, label)) in orbiters_core::service_accounts::BUILT_IN.iter().enumerate() {
            let mut bot = s.friends[n].clone();
            bot.id = id.to_string();
            bot.name = label.to_string();
            bot.status_text = String::new();
            bot.favourite_groups.clear();
            s.friends.push(bot);
        }
        let favourites: Vec<(String, String)> = s.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
        orbiters_core::launcher_feed::regroup(&mut s, &favourites);
    }
    // b1203: nobody signed in to VRChat here, Play alone (Home's "Your VRChat profile" card asks for a sign-in).
    if name.starts_with("launcher-vrchat-sign-in") {
        s.source = Source::Nothing;
        s.possible = Possible { play: true, ..Default::default() };
        s.invites.clear();
        s.boops.clear();
    }
    if name == "launcher-starting" {
        // A Mac has the desktop game alone (its one button says that Obelisk is open).
        s.game = Game::Starting(if orbiters_core::vrchat_launch::VR_HERE { LaunchMode::Vr } else { LaunchMode::Desktop });
        s.invites.clear();
    }
    // What a Mac says while Obelisk, or VRChat in it, is missing (the line of a PC without VRChat elsewhere).
    if name == "launcher-no-engine" {
        s.game = Game::NoEngine;
    }
    if name == "launcher-not-installed" {
        s.game = Game::NotInstalled;
    }
    // A Mac's set-up under way: the download, the Steam sign-in, VRChat's own download.
    if name == "launcher-engine-downloading" {
        s.game = Game::NoEngine;
        s.engine_setup = Some(orbiters_core::launcher::EngineSetup::Downloading { percent: 43 });
    }
    if name == "launcher-engine-sign-in" {
        s.game = Game::NotInstalled;
        s.engine_setup = Some(orbiters_core::launcher::EngineSetup::SignIn { qr_url: "https://s.team/q/1/1234567890123456789".into() });
    }
    if name == "launcher-engine-game" {
        s.game = Game::NotInstalled;
        s.engine_setup = Some(orbiters_core::launcher::EngineSetup::Game { game: true, percent: Some(62) });
    }
    // VRChat's profiles (REQUEST15 7a): one running, or a second account beside it.
    let profile = |profile: u32, account: &str, running: Option<LaunchMode>, starting: Option<LaunchMode>| GameProfile { profile, account: Some(account.into()), running, starting, assistant: false };
    // A Mac has the desktop game alone, one at a time: the same choice, none startable beside it.
    let mode = if orbiters_core::vrchat_launch::VR_HERE { LaunchMode::Vr } else { LaunchMode::Desktop };
    match name {
        "launcher-running-one" => {
            s.game = Game::Running(mode);
            s.profiles = vec![profile(0, "Sample Me", Some(mode), None)];
        }
        "launcher-profiles" | "launcher-small-profiles" | "launcher-where-other-profile" => {
            s.game = Game::Running(mode);
            s.profiles = vec![profile(0, "Sample Me", Some(mode), None), profile(1, "Sample Alt", None, None), profile(2, "Sample Builder", None, None)];
        }
        "launcher-where-unknown-profile" => {
            s.profiles = vec![profile(0, "Sample Me", None, None), GameProfile { profile: 1, ..GameProfile::default() }];
        }
        // A private place in two steps, and why it was not delivered; VRChat's log that cannot be read.
        "launcher-joining" | "launcher-joining-failed" => {
            use orbiters_core::launcher::{JoinFailure, JoinStep, Joining};
            let failed = name == "launcher-joining-failed";
            s.profiles = vec![profile(0, "Sample Me", None, None), profile(1, "Sample Alt", failed.then_some(mode), (!failed).then_some(mode))];
            s.game = if failed { Game::Running(mode) } else { Game::Starting(mode) };
            s.joining = Some(Joining { world: "Lantern Garden".into(), step: if failed { JoinStep::Failed(JoinFailure::OtherAccount) } else { JoinStep::Starting } });
        }
        "launcher-where-no-log" => {
            s.profiles = vec![profile(0, "Sample Me", None, None), profile(1, "Sample Alt", None, None)];
            s.log_trouble = Some(orbiters_core::launcher::LogTrouble::NotWritten);
        }
        "launcher-profile-starting" if orbiters_core::vrchat_launch::SEVERAL_HERE => {
            s.game = Game::Running(LaunchMode::Vr);
            s.profiles = vec![profile(0, "Sample Me", Some(LaunchMode::Vr), None), profile(1, "Sample Alt", None, Some(LaunchMode::Desktop))];
        }
        "launcher-profile-starting" => {
            s.game = Game::Starting(mode);
            s.profiles = vec![profile(0, "Sample Me", None, None), profile(1, "Sample Alt", None, Some(mode))];
        }
        _ => {}
    }
    s.several_profiles = s.profiles.len() > 1;
    // The account's own profile (REQUEST15 7b): pictures to choose among, what VRChat answered.
    if let Some(mine) = s.mine.as_mut() {
        mine.avatar_picture = "sample://icon/60".into();
        mine.icons = Some((70..76).map(|n| OwnPicture { id: format!("file_{n}"), url: format!("sample://icon/{n}") }).collect());
        mine.gallery = Some((0..5).map(|n| OwnPicture { id: format!("file_g{n}"), url: format!("sample://world/{n}") }).collect());
        match name {
            "launcher-mine-saved" => {
                mine.saving = Some(Saving::Saved(ProfilePart::Bio));
                mine.answered = 1;
            }
            "launcher-mine-failed" => {
                mine.saving = Some(Saving::Failed(ProfilePart::StatusText, orbiters_i18n::tr!("VRChat is rate limiting requests. Try again in {seconds} seconds.", seconds = 30)));
                mine.answered = 1;
            }
            _ => {}
        }
    }
    if name.starts_with("launcher-mine") || name == "launcher-small-mine" {
        s.invites.clear();
    }
    if name == "launcher-sections-one-group" {
        // Nobody of the second group in the game now.
        for f in s.friends.iter_mut().filter(|f| f.favourite_groups.first().is_some_and(|g| g == "group_1") && !f.favourite_groups.contains(&"group_0".to_string())) {
            f.presence = Presence::Website;
            f.whereabouts = Whereabouts::Website;
        }
        let groups: Vec<(String, String)> = s.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
        orbiters_core::launcher_feed::regroup(&mut s, &groups);
    }
    // Batch 1129 B: what the service says of a list that does not follow VRChat.
    let behind = |since: i64, why: BehindWhy| Some(Behind { since: Some(since), why });
    match name {
        "launcher-behind-orbiters" | "launcher-behind-hover" => {
            s.kept = Some(NOW - 2 * 86_400 - 3_000);
            s.behind = behind(NOW - 2 * 86_400 - 3_000, BehindWhy::Orbiters);
        }
        "launcher-behind-vrchat" => s.behind = behind(NOW - 3 * 3_600, BehindWhy::Vrchat(orbiters_core::vrchat_api::Error::Unavailable.to_string())),
        "launcher-behind-away" => (s.behind, s.elsewhere) = (behind(NOW - 14 * 60, BehindWhy::Away("Studio PC".into())), true),
        "launcher-behind-live" => s.behind = behind(NOW - 14 * 60, BehindWhy::Live),
        "launcher-behind-connecting" => {
            s.kept = Some(NOW - 40 * 60);
            s.behind = behind(NOW - 40 * 60, BehindWhy::Connecting);
        }
        // VRChat ended the session: its list was put away (nobody's), Play alone.
        "launcher-session-ended" => {
            s = LauncherState { possible: Possible { play: true, ..Default::default() }, ..LauncherState::default() };
        }
        _ => {}
    }
    if CONNECTED.contains(&name) {
        // VRCX's copy with who is in game where, as its own log last wrote it (stream V): live while VRCX writes.
        let stale = name == "launcher-vrcx-stale";
        s.source = Source::Database { app: DatabaseApp::Vrcx, read_at: if stale { NOW - 4 * 60 } else { NOW - 20 }, following: !stale, account: "usr_00000000-0000-4000-8000-000000000000".into() };
        s.possible = Possible { play: true, ..Default::default() };
        if name != "launcher-vrcx-invites" {
            s.invites.clear();
            s.boops.clear();
        }
        // The profile as the copy gives it (stream V round 2): no loading bars, its bio from VRCX's own table.
        s.profile = (name == "launcher-vrcx-modal").then(|| s.friend("usr_00000000-0000-4000-8000-000000000001").cloned()).flatten().map(|friend| Profile {
            friend,
            bio: "Made-up person for drawing the page. Builds cosy rooftops, mostly at night.".into(),
            links: vec!["https://example.com/sample".into()],
            loading: false,
            ..Profile::default()
        });
        s.me = None;
        s.mine = None;
    }
    if name == "launcher-database" || name == "launcher-sections-copy" {
        // A VRCX copy: who and what was last known, nothing live.
        s.source = Source::Database { app: DatabaseApp::Vrcx, read_at: NOW - 420, following: false, account: String::new() };
        s.possible = Possible { play: true, ..Default::default() };
        s.invites.clear();
        s.boops.clear();
        s.profile = None;
        for f in &mut s.friends {
            f.presence = Presence::Offline;
            f.whereabouts = Whereabouts::Unknown;
            f.status = Status::Offline;
        }
        let all: Vec<String> = s.friends.iter().map(|f| f.id.clone()).collect();
        for g in &mut s.groups {
            match g.kind {
                GroupKind::Offline => g.members = all.clone(),
                GroupKind::InGame | GroupKind::Website => g.members.clear(),
                GroupKind::Favourite | GroupKind::Service => {}
            }
        }
    }
    super::b1239_person::dress(name, &mut s);
    s
}

/// A made-up picture for a `sample://` URL: a round-headed creature on its colour, a banner of soft lights, a world.
pub(super) fn picture(url: &str) -> ColorImage {
    let seed: u32 = url.rsplit('/').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let hue = (seed as f32 * 0.137).fract();
    let rgb = |h: f32, s: f32, v: f32| -> [f32; 3] {
        let i = (h * 6.0).floor();
        let f = h * 6.0 - i;
        let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
        match i as i32 % 6 {
            0 => [v, t, p],
            1 => [q, v, p],
            2 => [p, v, t],
            3 => [p, q, v],
            4 => [t, p, v],
            _ => [v, p, q],
        }
    };
    let px = |c: [f32; 3]| Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
    if url.contains("/frame/") {
        // A ring with little studs, transparent inside and out.
        let n = 128usize;
        let ring = rgb((hue + 0.1).fract(), 0.6, 0.95);
        let mut pixels = Vec::with_capacity(n * n);
        for y in 0..n {
            for x in 0..n {
                let (dx, dy) = (x as f32 / n as f32 - 0.5, y as f32 / n as f32 - 0.5);
                let d = (dx * dx + dy * dy).sqrt();
                let a = dy.atan2(dx);
                let stud = (a * 6.0 / std::f32::consts::PI).fract().abs() < 0.18 && (0.43..0.5).contains(&d);
                let band = (0.435..0.47).contains(&d);
                pixels.push(if band || stud { px([ring[0] * (0.8 + 0.4 * dy.abs()), ring[1], ring[2] * 0.7]) } else { Color32::TRANSPARENT });
            }
        }
        return ColorImage::new([n, n], pixels);
    }
    if url.contains("/icon/") {
        let n = 96usize;
        let bg = rgb(hue, 0.45, 0.55);
        let fur = rgb((hue + 0.5).fract(), 0.25, 0.92);
        let mut pixels = Vec::with_capacity(n * n);
        for y in 0..n {
            for x in 0..n {
                let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
                let head = (fx - 0.5).powi(2) + ((fy - 0.56) * 1.1).powi(2) < 0.09;
                let ear = |cx: f32| fy > 0.14 && fy < 0.42 && (fx - cx).abs() < (fy - 0.14) * 0.55;
                let eye = ((fx - 0.4).powi(2) + (fy - 0.55).powi(2) < 0.0012) || ((fx - 0.6).powi(2) + (fy - 0.55).powi(2) < 0.0012);
                let shade = 1.0 - 0.25 * fy;
                let c = if eye {
                    [0.08, 0.08, 0.1]
                } else if head || ear(0.32) || ear(0.68) {
                    [fur[0] * shade, fur[1] * shade, fur[2] * shade]
                } else {
                    [bg[0] * (1.1 - fy * 0.5), bg[1] * (1.1 - fy * 0.5), bg[2] * (1.1 - fy * 0.5)]
                };
                pixels.push(px(c));
            }
        }
        return ColorImage::new([n, n], pixels);
    }
    if url.contains("/badge/") {
        // A gem on nothing.
        let n = 64usize;
        let ink = rgb(hue, 0.55, 0.95);
        let pixels = (0..n * n).map(|i| {
            let (dx, dy) = ((i % n) as f32 / n as f32 - 0.5, (i / n) as f32 / n as f32 - 0.5);
            let d = dx.abs() + dy.abs();
            let shade = if dx + dy < 0.0 { 1.0 } else { 0.72 } * if d < 0.26 { 1.0 } else { 0.8 };
            if d < 0.46 { px([ink[0] * shade, ink[1] * shade, ink[2] * shade]) } else { Color32::TRANSPARENT }
        });
        return ColorImage::new([n, n], pixels.collect());
    }
    // An avatar's picture: the creature in front of its world, 4:3 as VRChat makes them.
    let portrait = url.contains("/portrait/");
    let (w, h) = if portrait { (640usize, 480usize) } else if url.contains("/world/") { (320usize, 180usize) } else { (360usize, 120usize) };
    let a = rgb(hue, 0.7, 0.55);
    let b = rgb((hue + 0.18).fract(), 0.8, 0.35);
    let lights: Vec<(f32, f32, f32)> = (0..9).map(|k| {
        let k = k as f32 + seed as f32 * 3.1;
        ((k * 0.618).fract(), (k * 0.414 + 0.2).fract(), 0.05 + (k * 0.27).fract() * 0.1)
    }).collect();
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let t = (fx * 0.6 + fy * 0.4).clamp(0.0, 1.0);
            let mut c = [a[0] * (1.0 - t) + b[0] * t, a[1] * (1.0 - t) + b[1] * t, a[2] * (1.0 - t) + b[2] * t];
            if url.contains("/world/") {
                // A horizon and a few buildings.
                let ground = fy > 0.68 + 0.04 * (fx * 9.0 + seed as f32).sin();
                let tower = ((fx * 7.0 + seed as f32 * 0.3).fract() < 0.18) && fy > 0.42 + 0.2 * ((fx * 7.0).floor() * 1.7).sin().abs();
                if ground || tower {
                    c = [c[0] * 0.25, c[1] * 0.25, c[2] * 0.3];
                }
            }
            for (lx, ly, r) in &lights {
                let d = ((fx - lx) * (w as f32 / h as f32)).powi(2) + (fy - ly).powi(2);
                let g = (1.0 - d / (r * r)).max(0.0) * 0.5;
                c = [c[0] + g, c[1] + g * 0.9, c[2] + g * 0.8];
            }
            if portrait {
                let fur = rgb((hue + 0.5).fract(), 0.25, 0.92);
                let (cx, top) = (0.62, 0.22);
                let head = ((fx - cx) * 1.3).powi(2) + ((fy - top - 0.2) * 1.1).powi(2) < 0.024;
                let ear = |ex: f32| fy > top - 0.04 && fy < top + 0.16 && (fx - ex).abs() < (fy - top + 0.04) * 0.24;
                let torso = fy > top + 0.3 && (fx - cx).abs() < 0.07 + (fy - top - 0.3) * 0.32;
                let eye = [cx - 0.045, cx + 0.045].iter().any(|ex| ((fx - ex) * 1.33).powi(2) + (fy - top - 0.19).powi(2) < 0.0005);
                let shade = 1.05 - 0.35 * fy;
                if eye {
                    c = [0.08, 0.08, 0.1];
                } else if head || ear(cx - 0.075) || ear(cx + 0.075) {
                    c = fur.map(|v| v * shade);
                } else if torso {
                    c = a.map(|v| v * 0.45 * shade + 0.08);
                }
            }
            pixels.push(px([c[0].min(1.0), c[1].min(1.0), c[2].min(1.0)]));
        }
    }
    ColorImage::new([w, h], pixels)
}

/// A made-up VRChat address for a `sample://icon/N` picture.
fn vrchat_address(sample: &str) -> String {
    let n: u64 = sample.rsplit('/').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    format!("https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-{:012}/1/file", 7000 + n)
}

/// The people's pictures become VRChat addresses, each kept in this run's cache folder (as a run before would have left
/// it): the page reads them from there.
fn keep_pictures(data: &mut LauncherState) {
    let keep = |sample: &str, user: &str| -> String {
        let url = vrchat_address(sample);
        let c = picture(sample);
        let rgba: Vec<u8> = c.pixels.iter().flat_map(|p| p.to_array()).collect();
        let image = image::RgbaImage::from_raw(c.size[0] as u32, c.size[1] as u32, rgba).expect("a made-up picture");
        crate::worlds::profile_pictures::Profiles::of(None).keep(&url, Some(user), &image);
        url
    };
    for f in data.friends.iter_mut().chain(data.me.iter_mut()) {
        if f.look.icon.starts_with("sample://icon/") {
            f.look.icon = keep(&f.look.icon, &f.id);
        }
    }
    for i in &mut data.invites {
        if i.from_icon.starts_with("sample://icon/") {
            i.from_icon = keep(&i.from_icon, &i.from_id);
        }
    }
    for b in &mut data.boops {
        if b.from_icon.starts_with("sample://icon/") {
            b.from_icon = keep(&b.from_icon, &b.from_id);
        }
    }
}

/// Says (once) from which frame the page asked for pictures and on which frame every one was on screen, and how long
/// that took in real time.
fn pictures_on_screen(state: &crate::pages::launcher::State, f: u32) {
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<(Option<(u32, std::time::Instant)>, bool)>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Mutex::default).locked();
    let loading = state.stand_in_pictures_loading();
    if loading && seen.0.is_none() {
        seen.0 = Some((f, std::time::Instant::now()));
    }
    if let (Some((asked, at)), false, false) = (seen.0, seen.1, loading) {
        seen.1 = true;
        println!("launcher-pictures-cached: pictures asked on frame {asked}, every one on screen on frame {f} ({} ms later)", at.elapsed().as_millis());
    }
}

/// `data` stood in on Home with everyone's made-up picture (another file's scenes, on their first frame).
pub(crate) fn stand_in(ctx: &egui::Context, app: &mut App, data: LauncherState) {
    stand_in_home(ctx, app.home_mut(), data);
}

/// The same on a Home that is not the window's.
pub(super) fn stand_in_home(ctx: &egui::Context, home: &mut crate::pages::home::State, data: LauncherState) {
    let state = home.launcher_mut();
    let looks = data.friends.iter().chain(data.me.iter()).flat_map(|f| {
        let place = if let Whereabouts::World(p) = &f.whereabouts { p.world_picture.clone() } else { String::new() };
        [f.look.icon.clone(), f.look.banner.clone(), f.look.nameplate.clone(), f.look.icon_frame.clone(), place]
    });
    let urls: std::collections::BTreeSet<String> = looks.filter(|u| u.starts_with("sample://")).collect();
    for url in urls {
        let texture = ctx.load_texture(url.clone(), picture(&url), TextureOptions::LINEAR);
        state.provide_picture(&url, texture);
    }
    state.set_data(std::sync::Arc::new(data));
    state.stand_in(NOW, "");
}

/// What happens on frame `f` (of `frames`) of a launcher scenario.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32, frames: u32, t: f64) {
    if !name.starts_with("launcher-") && name != "b1233-vr-all-tools" {
        return;
    }
    if (name == "launcher-all-tools" || name == "b1233-vr-all-tools") && f == 0 {
        app.home_mut().open_all_tools();
    }
    // Round 4: Home's Free space dialogs.
    if f == 85 && name.starts_with("launcher-b1201c6-clean") {
        crate::pages::vrchat_cache_card::open(ctx, false);
        if name == "launcher-b1201c6-clean-open" {
            crate::pages::vrchat_cache_card::show_captures(ctx);
        }
    }
    if f == 85 && name == "launcher-b1201c4-clean-dialog" {
        crate::pages::vrchat_cache_card::open(ctx, false);
    }
    if f == 85 && name == "launcher-b1201c4-move-dialog" {
        crate::pages::vrchat_cache_card::open(ctx, true);
    }
    // Batch 1201 C round 3: the Notifications list under the header's bell, the editor at a row's right press.
    if f == 3 && name.ends_with("-list") && name.starts_with("launcher-b1201c3") {
        crate::pages::friend_alerts::open_list(ctx, Rect::from_center_size(pos2(1197.0, 88.0), egui::vec2(32.0, 32.0)));
    }
    if f == 3 && name == "launcher-b1201c3-editor" {
        let first = data(name).friends.first().cloned().unwrap_or_default();
        crate::pages::friend_alerts::open_editor(ctx, &first, pos2(1100.0, 436.0));
    }
    let state = app.home_mut().launcher_mut();
    if name == "launcher-pictures-cached" && f > 0 {
        pictures_on_screen(state, f);
    }
    if f == 0 {
        let mut data = data(name);
        if name == "launcher-pictures-cached" {
            keep_pictures(&mut data);
        }
        if name == "launcher-vrcx-kept-faces" {
            keep_pictures(&mut data);
            for f in &mut data.friends {
                f.look.icon.clear();
            }
        }
        let mut urls: Vec<String> = Vec::new();
        for fr in data.friends.iter().chain(data.me.iter()).chain(data.profile.iter().map(|p| &p.friend)) {
            urls.extend([fr.look.icon.clone(), fr.look.banner.clone(), fr.look.nameplate.clone(), fr.look.icon_frame.clone()]);
            if let Whereabouts::World(p) = &fr.whereabouts {
                urls.push(p.world_picture.clone());
            }
        }
        urls.extend(data.profile.iter().flat_map(|p| p.badges.iter().map(|b| b.picture.clone())));
        if let Some(mine) = &data.mine {
            urls.push(mine.avatar_picture.clone());
            urls.extend(mine.icons.iter().flatten().chain(mine.gallery.iter().flatten()).map(|p| p.url.clone()));
        }
        urls.push("sample://world/2".into());
        urls.sort();
        urls.dedup();
        for url in urls.into_iter().filter(|u| u.starts_with("sample://")) {
            let texture = ctx.load_texture(url.clone(), picture(&url), TextureOptions::LINEAR);
            state.provide_picture(&url, texture);
        }
        let invites: Vec<String> = data.invites.iter().filter(|i| i.kind == InviteKind::Invite).map(|i| i.id.clone()).collect();
        state.set_data(std::sync::Arc::new(data));
        state.stand_in(NOW, if name == "launcher-sections-search" { "moth" } else { "" });
        match name {
            "launcher-sections-folded" => state.stand_in_folded(&["group_1", "in-game", "offline"]),
            // In game folded, Offline opened (it starts folded): the website's and the offline ones, by name.
            "launcher-sections-scrolled" => state.stand_in_folded(&["in-game"]),
            _ => {}
        }
        // Where (REQUEST20 2) reads nothing in pictures: its own places, or none.
        if WHERE.contains(&name) || PREVIOUS.contains(&name) || SELECT.contains(&name) || STARS.contains(&name) {
            stage_where(ctx, state, name, t);
            if name.starts_with("launcher-where-previous") {
                stage_previous(ctx, state, name);
            }
        } else {
            state.places.stand_in(Some(Default::default()), Vec::new(), None, true);
        }
        let keep_invite = name == "launcher-invite" || name == "launcher-vrcx-invites" || (WHERE.contains(&name) && !matches!(name, "launcher-where-frequent" | "launcher-where-nothing" | "launcher-where-signed-out" | "launcher-where-expired"));
        if !keep_invite {
            for id in invites {
                state.stand_in_dismiss(&id);
            }
        }
        if name.ends_with("-undone") {
            state.stand_in_undone(4);
        }
    }
    let nova = "usr_00000000-0000-4000-8000-000000000001";
    match name {
        // Their profile, and one whose instance is asked for.
        "launcher-select-modal" if f == 30 => state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0))),
        "launcher-request-modal" if f == 30 => state.open_profile(ctx, "usr_00000000-0000-4000-8000-000000000002", Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0))),
        // Home once Select was pressed on them, VRChat having said it is open.
        "launcher-select-home" | "launcher-select-asking" | "launcher-select-closed" | "launcher-select-picture" if f == 1 => {
            use crate::pages::launcher::previous::Visit;
            use crate::pages::launcher::selection::{Origin, Verified};
            let friend = data(name).friend(nova).cloned();
            if let Some((friend, Whereabouts::World(place))) = friend.map(|f| (f.name.clone(), f.whereabouts)) {
                let picture = (!place.world_picture.is_empty()).then_some(place.world_picture);
                let visit = Visit { world_id: place.world_id, instance: place.instance_id, name: place.world_name, at: NOW as u64 };
                let verified = match name {
                    "launcher-select-asking" => Verified::Checking { generation: 0, since: std::time::Instant::now() },
                    "launcher-select-closed" => Verified::Closed,
                    _ => Verified::Open { at: std::time::Instant::now(), by: Default::default() },
                };
                // Its picture on its way.
                let picture = picture.filter(|_| name != "launcher-select-picture");
                state.places.stand_in_instance(visit, Origin::Friend { id: nova.into(), name: friend, picture }, verified, false);
                if name == "launcher-select-picture" {
                    state.places.stand_in_picture_loading();
                }
            }
        }
        "launcher-hover" => {
            // Pixel Fox was asked for an invite a second ago; Mochi Byte booped a third of a second ago.
            if f + 60 == frames {
                state.stand_in_request("usr_00000000-0000-4000-8000-000000000002", t);
            }
            if f + 20 == frames {
                state.stand_in_boop("usr_00000000-0000-4000-8000-000000000003", t, None);
            }
        }
        n if n.starts_with("launcher-modal-n4n0-") && f == 30 => {
            state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
        }
        "launcher-modal" | "launcher-small-modal" | "launcher-vrcx-modal" if f == 30 => {
            state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_heatmap(orbiters_core::presence_history::sample_heatmap(nova, orbiters_core::presence_history::Period::Days90, NOW));
        }
        "launcher-modal-heatmap" | "launcher-modal-heatmap-scrolled" if f == 30 => {
            state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_heatmap(shown_heatmap(nova, || {
                orbiters_core::presence_history::sample_heatmap(nova, orbiters_core::presence_history::Period::Days90, NOW)
            }));
        }
        "launcher-modal-heatmap-short" if f == 30 => {
            state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_heatmap(orbiters_core::presence_history::sample_short_heatmap(
                nova,
                orbiters_core::presence_history::Period::Days90,
                NOW,
            ));
        }
        "launcher-modal-heatmap-empty" if f == 30 => {
            state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            let raw = orbiters_core::presence_history::PersonPresenceRaw {
                friend_observed: vec![orbiters_core::presence_history::Interval::new(NOW - 2 * 86_400, NOW)],
                earliest_known: Some(NOW - 2 * 86_400),
                sources: orbiters_core::presence_history::Sources { n4n0: true, ..Default::default() },
                ..Default::default()
            };
            state.stand_in_heatmap(orbiters_core::presence_history::aggregate_with_tz(
                nova,
                &raw,
                orbiters_core::presence_history::Period::Days90,
                NOW,
                &|_| 0,
            ));
        }
        "launcher-b1217-together-loading" | "launcher-b1217-together-failed" if f == 30 => {
            state.open_met_profile(ctx, "usr_00000000-0000-4000-8000-000000000919", "River", Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_shared_read(name.ends_with("-failed"));
        }
        "launcher-b1217-together-met" if f == 30 => {
            state.open_met_profile(ctx, "usr_00000000-0000-4000-8000-000000000919", "River", Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_shared(shared_visits());
        }
        "launcher-through-asked" | "launcher-b1217-together" | "launcher-b1217-together-scrolled" | "launcher-b1217-together-empty" if f == 30 => {
            let pixel = "usr_00000000-0000-4000-8000-000000000002";
            let who = if name == "launcher-b1217-together-empty" { "usr_00000000-0000-4000-8000-000000000003" } else { pixel };
            state.open_profile(ctx, who, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0)));
            state.stand_in_heatmap(orbiters_core::presence_history::sample_heatmap(who, orbiters_core::presence_history::Period::Days90, NOW));
            state.stand_in_shared(if name == "launcher-b1217-together-empty" { Vec::new() } else { shared_visits() });
        }
        "launcher-small-drawer" if f == 30 => state.open_drawer(ctx),
        "launcher-options" | "launcher-options-changed" if f == 30 => state.stand_in_options(None),
        "launcher-options-problem" if f == 30 => state.stand_in_options(Some("--sample-flag --profile=2")),
        "launcher-profiles" | "launcher-small-profiles" | "launcher-profile-starting" | "launcher-where-unknown-profile" if f == 1 => state.stand_in_profile(1),
        "launcher-stale" | "launcher-small-stale" if f == 10 => state.open_profile(ctx, nova, Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0))),
        "launcher-stale" | "launcher-small-stale" if f == 40 => state.stand_in_login(None),
        "launcher-mine-status-text" if f == 1 => state.mine.stand_in_editing(Editing::StatusText("building a new world tonight".into())),
        "launcher-mine-bio" | "launcher-small-mine" if f == 1 => state.mine.stand_in_editing(Editing::Bio("Made-up account for drawing the page.\nBuilds quiet worlds, mostly at night. Say hi!".into())),
        "launcher-mine-failed" if f == 1 => state.mine.stand_in_last(ProfileEdit::StatusText("afk".into())),
        "launcher-mine-banner" if f == 30 => state.mine.stand_in_picker(true, false, Rect::NOTHING, t),
        "launcher-mine-gallery" if f == 30 => state.mine.stand_in_picker(true, true, Rect::NOTHING, t),
        "launcher-mine-status" if f == 30 => state.mine.stand_in_status_list(ctx),
        "launcher-mine-icons" if f == 30 => state.mine.stand_in_picker(false, false, Rect::NOTHING, t),
        "launcher-where-kind-list" if f == 30 => state.places.stand_in_kind_list(ctx, &format!("often:wrld_00000000-0000-4000-8000-{:012}", 301)),
        // The star of the first row (a world in no list), and of the second (in "Cozy spots"), opened.
        "launcher-where-previous-star-list" if f == 40 => {
            orbiters_ui::popup::open(ctx, egui::Id::unique(("where-previous-star", previous_rows()[0].world_id.as_str())).with("list"));
        }
        "launcher-where-previous-star-remove" if f == 40 => {
            orbiters_ui::popup::open(ctx, egui::Id::unique(("where-previous-star", previous_rows()[1].world_id.as_str())).with("list"));
        }
        "launcher-where-previous-kind-list" if f == 40 => {
            let first = &previous_rows()[0];
            orbiters_ui::popup::open(ctx, egui::Id::unique(("where-previous-kind", first.location())).with("list"));
        }
        // A notice is said for ten seconds: said again near the end so it shows.
        "launcher-where-expired" if f + 5 == frames => {
            let line = orbiters_i18n::tr!("{name} is no longer available: Play starts VRChat at home.", name = "Chill House");
            state.places.stand_in_notice(&line, t);
        }
        _ => {}
    }
}

