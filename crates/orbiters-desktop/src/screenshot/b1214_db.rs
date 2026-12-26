//! Batch 1214, the account's own history (appended to the scenario list): Home's "Import database" cards.
//! - `home-db-import-offer`: VRCX-0, VRCX and VRCNext found, each with what it holds;
//! - `home-db-import-progress`: one importing, one waiting its turn, one done;
//! - `home-db-import-stopped`: one without room on the drive, one stopped with its reason and Try again.

use super::{Page, Scenario};
use crate::parts::db_import::{Card, CardState, Imported, Preview, Status, Tool, Why};

fn scene(name: &'static str, snapshot: crate::state::Snapshot) -> Scenario {
    Scenario { name, page: Page::Home, snapshot, frames: 100, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

/// 3 Mar 2023 and 10 Dec 2026, noon UTC.
const FIRST: i64 = 1_677_844_800;
const LAST: i64 = 1_796_904_000;

fn offer(people: u64) -> CardState {
    CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people, visits: 5_210, rows: 1_030_000, bytes: 710 << 20, ..Preview::default() }, room: true, needed: (710 << 20) / 4 + (1 << 30) }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let with = |cards: Vec<Card>| {
        let mut s = base.clone();
        s.db_import = Status { looked: true, cards, ..Status::default() };
        s
    };
    scenarios.push(scene(
        "home-db-import-offer",
        with(vec![Card { tool: Tool::Vrcx0, state: offer(277) }, Card { tool: Tool::Vrcx, state: offer(277) }, Card { tool: Tool::Vrcnext, state: offer(276) }]),
    ));
    scenarios.push(scene(
        "home-db-import-progress",
        with(vec![
            Card { tool: Tool::Vrcx0, state: CardState::Done { imported: Imported { at: LAST, first_at: FIRST, last_at: LAST, people: 277, visits: 5_191, rows: 171_005, bytes: 437 << 20, millis: 9_000, ..Imported::default() } } },
            Card { tool: Tool::Vrcx, state: CardState::Importing { done: 42_000, total: 100_000 } },
            Card { tool: Tool::Vrcnext, state: CardState::Importing { done: 0, total: 0 } },
        ]),
    ));
    scenarios.push(scene(
        "home-db-import-stopped",
        with(vec![
            Card { tool: Tool::Vrcx, state: CardState::Offer { preview: Preview { first_at: FIRST, last_at: LAST, people: 277, visits: 5_210, rows: 1_030_000, bytes: 710 << 20, ..Preview::default() }, room: false, needed: (710 << 20) / 4 + (1 << 30) } },
            Card { tool: Tool::Vrcnext, state: CardState::Failed { why: Why::Unreadable } },
        ]),
    ));
}
