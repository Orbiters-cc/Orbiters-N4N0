//! Batch 1236, more tools like VRCX (appended to the scenario list): both cards of the other VRChat tools.
//! - `b1236-home-import`: Home offers VRCTimeline and VRC PhotoN next to VRCX's file, which here is a fork's; one is being imported;
//! - `b1236-tools`: the settings' card with a fork of VRCX, VRCX-0-Nanashi, tools imported once, one not yet, one refused, and the file row;
//! - `b1236-tools-file`: no other tool here, only a file taken in, with meetings left out that had names only;
//! - `b1236-tools-refused`: a file refused, and why;
//! - `b1236-tools-none`: no other tool here, nothing imported;
//! - `b1236-tools-whose`: a tool's database and a picked file that do not say whose they are, both asked about;
//! - `b1236-tools-other`: another account came on show while the file window was open; a tool's rows that do not say whose they are stayed out.

use super::{Page, Scenario};
use crate::app::App;
use crate::parts::db_import::{Card, CardState, FileState, Imported, No, Once, Preview, Status, Tool, Why};
use crate::parts::other_tools as ot;

/// 3 Mar 2023 and 10 Dec 2026, noon UTC.
const FIRST: i64 = 1_677_844_800;
const LAST: i64 = 1_796_904_000;

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

fn offer(people: u64, visits: u64) -> CardState {
    CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people, visits, rows: 9_000, bytes: 12 << 20, ..Preview::default() }, room: true, needed: 1 << 30 }
}

fn came(people: u64, visits: u64, nameless: u64) -> Imported {
    Imported { at: LAST, first_at: FIRST, last_at: LAST, people, visits, rows: 9_000, nameless, ..Imported::default() }
}

fn once(tool: Tool, here: bool, imported: Option<Imported>, refused: Option<No>) -> Once {
    Once { tool, here, imported, refused }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    // Signed in to both, as the settings ask before a file is taken.
    let me = "usr_00000000-0000-4000-8000-000000001236";
    let verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b36".into(), user: Some(me.into()) });
    let user = orbiters_core::vrchat_api::User { id: me.into(), display_name: "Sample Me".into(), ..Default::default() };
    base.vrchat_login = crate::controller::vrchat_login::Status { allowed: true, user: Some(user), verified_for: verified_for.clone(), ..Default::default() };
    base.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: me.into(), name: "Sample Me".into() };
    base.launcher.verified_for = verified_for;
    base.db_import = Status { looked: true, called: "VRCXF".into(), ..Status::default() };
    let mut home = base.clone();
    home.db_import.cards = vec![
        Card { tool: Tool::Vrcx, state: offer(277, 5_210) },
        Card { tool: Tool::Timeline, state: offer(0, 1_204) },
        Card { tool: Tool::PhotoN, state: CardState::Importing { done: 42_000, total: 100_000 } },
    ];
    scenarios.push(scene("b1236-home-import", Page::Home, home));
    let mut tools = base.clone();
    tools.settings.other_tools.vrcx = true;
    let row = |tool, standing, last| ot::Row { tool, standing, last, first: None, newest: None, copies: 0, restored: None };
    tools.other_tools = ot::Status { rows: vec![row(ot::Tool::Vrcx, ot::Standing::UpToDate, Some((LAST, 23))), row(ot::Tool::Vrcx0Nanashi, ot::Standing::Off, None)] };
    tools.db_import.cards = vec![Card { tool: Tool::Timeline, state: offer(0, 1_204) }];
    tools.db_import.once = vec![
        once(Tool::Vrcm, true, Some(came(96, 0, 0)), None),
        once(Tool::Vrcaa, false, Some(came(41, 0, 0)), None),
        once(Tool::Timeline, true, None, None),
        once(Tool::Albums, true, None, Some(No::OtherAccount)),
    ];
    scenarios.push(scene("b1236-tools", Page::Settings, tools));
    let mut file = base.clone();
    file.db_import.file = Some(FileState::Done { tool: Tool::ActivityTools, imported: came(0, 812, 340) });
    file.db_import.once = vec![once(Tool::ActivityTools, false, Some(came(0, 812, 340)), None)];
    scenarios.push(scene("b1236-tools-file", Page::Settings, file));
    scenarios.push(scene("b1236-tools-none", Page::Settings, base.clone()));
    let mut refused = base.clone();
    refused.db_import.file = Some(FileState::Failed { why: Why::Refused(No::NamesOnly) });
    scenarios.push(scene("b1236-tools-refused", Page::Settings, refused));
    let mut whose = base.clone();
    whose.db_import.once = vec![once(Tool::Timeline, true, None, Some(No::Unsaid(Tool::Timeline)))];
    whose.db_import.file = Some(FileState::Whose { tool: Tool::ActivityTools, path: "sample.db".into(), account: me.into() });
    scenarios.push(scene("b1236-tools-whose", Page::Settings, whose));
    let mut other = base;
    other.db_import.once = vec![once(Tool::Timeline, false, Some(Imported { unsaid: 12, ..came(0, 812, 0) }), None)];
    other.db_import.file = Some(FileState::Failed { why: Why::OtherShown });
    scenarios.push(scene("b1236-tools-other", Page::Settings, other));
}

/// The scenes' own rows stay: the service's look for the tools of this computer does not run.
pub(super) fn before(name: &str) {
    if name.starts_with("b1236-") {
        crate::controller::db_import::never_looks();
        crate::controller::other_tools::never_looks();
    }
}

/// Each scene on the card, brought into view without being lit.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1236-tools") {
        return false;
    }
    app.open_settings("storage.tool-import", now);
    app.settings_mut().quietly();
    true
}
