//! Batch 1236, the forks of VRCX and VRCX-0 (appended to the scenario list):
//! - `b1236-writers`: Settings' card of the other VRChat tools, VRCX's file called by the fork that is installed, and VRCX-0-Nanashi with a
//!   switch and a copy of its own;
//! - `b1236-writers-import`: Home offers the import from the two, one of them under way.
//!
//! The smaller tools, which are only imported:
//! - `b1236-home-import`: Home offers VRCTimeline and VRC PhotoN next to VRCX's file, one of them being imported;
//! - `b1236-tools`: the settings' card with tools imported once, one from another computer, one not yet, one refused, and the file row;
//! - `b1236-tools-file`: no other tool here, only a file taken in, with meetings left out that had names only;
//! - `b1236-tools-refused`: a file refused, and why;
//! - `b1236-tools-none`: no other tool here, nothing imported;
//! - `b1236-tools-whose`: a tool's database and a picked file that do not say whose they are, both asked about;
//! - `b1236-tools-other`: another account came on show while the file window was open; rows that do not say whose they are stayed out;
//! - `b1236-tools-remove`: whether to remove what came from one of them; another's is being removed.

use super::{Page, Scenario};
use crate::app::App;
use crate::parts::db_import::{self as di, CameFrom, CardState, FileState, Imported, No, Once, Preview, Removing, Why};
use crate::parts::other_tools::{Row, Standing, Status, Tool};

/// 3 Mar 2023 and 10 Dec 2026, noon UTC.
const FIRST: i64 = 1_677_844_800;
const LAST: i64 = 1_796_904_000;

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut card = scenarios[0].snapshot.clone();
    let mut home = card.clone();
    card.settings.other_tools.vrcx = true;
    card.settings.other_tools.vrcx0nanashi = true;
    let row = |tool, standing, last, first| Row { tool, standing, last, first, newest: None, copies: 1_310_000_000, restored: None };
    card.other_tools = Status {
        rows: vec![
            row(Tool::Vrcx, Standing::UpToDate, Some((LAST, 23)), Some(LAST - 7_200)),
            row(Tool::Vrcx0, Standing::Off, None, None),
            row(Tool::Vrcx0Nanashi, Standing::Open, Some((LAST, 4)), Some(LAST - 7_200)),
        ],
        called: "VRCXF".into(),
    };
    scenarios.push(scene("b1236-writers", Page::Settings, card));
    let offer = CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people: 277, visits: 5_210, rows: 1_030_000, bytes: 710 << 20, ..Preview::default() }, room: true, needed: (710 << 20) / 4 + (1 << 30) };
    home.db_import = di::Status {
        looked: true,
        cards: vec![di::Card { tool: Tool::Vrcx0Nanashi, state: CardState::Importing { done: 42_000, total: 100_000 } }, di::Card { tool: Tool::Vrcx, state: offer }],
        called: "BetterVRCX".into(),
        ..di::Status::default()
    };
    scenarios.push(scene("b1236-writers-import", Page::Home, home));
    imports(scenarios);
}

fn small(people: u64, visits: u64) -> CardState {
    CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people, visits, rows: 9_000, bytes: 12 << 20, ..Preview::default() }, room: true, needed: 1 << 30 }
}

fn brought(people: u64, visits: u64, nameless: u64) -> Imported {
    Imported { at: LAST, first_at: FIRST, last_at: LAST, people, visits, rows: 9_000, nameless, ..Imported::default() }
}

fn once(tool: Tool, here: bool, imported: Option<Imported>, refused: Option<No>) -> Once {
    let came = imported.as_ref().map(|i| CameFrom { visits: i.visits, people: i.people, videos: 0, any: true }).unwrap_or_default();
    Once { here, imported, came, refused, ..Once::of(tool) }
}

fn imports(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    // Signed in to both, as the settings ask before a file is taken.
    let me = "usr_00000000-0000-4000-8000-000000001236";
    let verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b36".into(), user: Some(me.into()) });
    let user = orbiters_core::vrchat_api::User { id: me.into(), display_name: "Sample Me".into(), ..Default::default() };
    base.vrchat_login = crate::controller::vrchat_login::Status { allowed: true, user: Some(user), verified_for: verified_for.clone(), ..Default::default() };
    base.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: me.into(), name: "Sample Me".into() };
    base.launcher.verified_for = verified_for;
    base.db_import = di::Status { looked: true, called: "VRCXF".into(), ..di::Status::default() };
    let mut home = base.clone();
    home.db_import.cards = vec![
        di::Card { tool: Tool::Vrcx, state: small(277, 5_210) },
        di::Card { tool: Tool::Timeline, state: small(0, 1_204) },
        di::Card { tool: Tool::PhotoN, state: CardState::Importing { done: 42_000, total: 100_000 } },
    ];
    scenarios.push(scene("b1236-home-import", Page::Home, home));
    let mut tools = base.clone();
    tools.settings.other_tools.vrcx = true;
    let row = |tool, standing, last| Row { tool, standing, last, first: None, newest: None, copies: 0, restored: None };
    tools.other_tools = Status { rows: vec![row(Tool::Vrcx, Standing::UpToDate, Some((LAST, 23))), row(Tool::Vrcx0Nanashi, Standing::Off, None)], called: "VRCXF".into() };
    tools.db_import.cards = vec![di::Card { tool: Tool::Timeline, state: small(0, 1_204) }];
    tools.db_import.once = vec![
        once(Tool::Vrcm, true, Some(brought(96, 0, 0)), None),
        Once { came: CameFrom { visits: 0, people: 41, videos: 0, any: true }, ..Once::of(Tool::Vrcaa) },
        once(Tool::Timeline, true, None, None),
        once(Tool::Albums, true, None, Some(No::OtherAccount)),
    ];
    scenarios.push(scene("b1236-tools", Page::Settings, tools.clone()));
    let mut file = base.clone();
    file.db_import.file = Some(FileState::Done { tool: Tool::ActivityTools, imported: brought(0, 812, 340) });
    file.db_import.once = vec![once(Tool::ActivityTools, false, Some(brought(0, 812, 340)), None)];
    scenarios.push(scene("b1236-tools-file", Page::Settings, file));
    scenarios.push(scene("b1236-tools-none", Page::Settings, base.clone()));
    let mut refused = base.clone();
    refused.db_import.file = Some(FileState::Failed { why: Why::Refused(No::NamesOnly) });
    scenarios.push(scene("b1236-tools-refused", Page::Settings, refused));
    let mut whose = base.clone();
    whose.db_import.once = vec![Once { asks: Some("a".into()), ..once(Tool::Timeline, true, None, None) }];
    whose.db_import.file = Some(FileState::Whose { tool: Tool::ActivityTools, id: "b".into(), account: me.into() });
    scenarios.push(scene("b1236-tools-whose", Page::Settings, whose));
    let mut other = base.clone();
    other.db_import.once = vec![once(Tool::Timeline, false, Some(Imported { unsaid: 12, ..brought(0, 812, 0) }), None)];
    other.db_import.file = Some(FileState::Failed { why: Why::OtherShown });
    scenarios.push(scene("b1236-tools-other", Page::Settings, other));
    let mut remove = base;
    let mut photon = once(Tool::PhotoN, true, Some(brought(1_310, 812, 0)), None);
    photon.came.videos = 96;
    remove.db_import.once = vec![Once { removing: Some(Removing::Running), ..once(Tool::Vrcm, true, Some(brought(96, 0, 0)), None) }, photon];
    scenarios.push(scene("b1236-tools-remove", Page::Settings, remove));
}

/// The scenes' own rows stay: the service's look for the tools of this computer does not run.
pub(super) fn before(name: &str) {
    if name.starts_with("b1236-") {
        crate::controller::db_import::never_looks();
        crate::controller::other_tools::never_looks();
    }
}

/// The card, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if name.starts_with("b1236-tools") {
        app.open_settings("storage.tool-import", now);
        app.settings_mut().quietly();
        if name == "b1236-tools-remove" {
            app.settings_mut().stand_in_remove(Tool::PhotoN);
        }
        return true;
    }
    if name != "b1236-writers" {
        return false;
    }
    app.open_settings("storage.tool-vrcx0", now);
    app.settings_mut().quietly();
    true
}
