//! Batch 1236, the forks of VRCX and VRCX-0 (appended to the scenario list):
//! - `b1236-writers`: Settings' card of the other VRChat tools, VRCX's file called by the fork that is installed, and VRCX-0-Nanashi with a
//!   switch and a copy of its own;
//! - `b1236-writers-import`: Home offers the import from the two, one of them under way.

use super::{Page, Scenario};
use crate::app::App;
use crate::parts::db_import::{self as di, CardState, Preview};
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
    let offer = CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people: 277, visits: 5_210, rows: 1_030_000, bytes: 710 << 20 }, room: true, needed: (710 << 20) / 4 + (1 << 30) };
    home.db_import = di::Status {
        looked: true,
        cards: vec![di::Card { tool: Tool::Vrcx0Nanashi, state: CardState::Importing { done: 42_000, total: 100_000 } }, di::Card { tool: Tool::Vrcx, state: offer }],
        called: "BetterVRCX".into(),
    };
    scenarios.push(scene("b1236-writers-import", Page::Home, home));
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
    if name != "b1236-writers" {
        return false;
    }
    app.open_settings("storage.tool-vrcx0", now);
    app.settings_mut().quietly();
    true
}
