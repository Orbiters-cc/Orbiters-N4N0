//! `controller::db_import`'s part of the state, and what a surface asks of it (below the service: `layers`).
//!
//! Home's "Import database" cards (batch 1214): one card for each recorder found on this computer (VRCX, VRCX-0,
//! VRCX-0-Nanashi, VRCNext) whose history of the followed VRChat account is not in the app's own yet, or grew a lot since it was imported.

pub use orbiters_core::history_import::{Imported, Preview};
pub use orbiters_core::history_store::Source as Tool;
use serde::{Deserialize, Serialize};

/// What one card shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardState {
    /// What its database holds; `room`: free space enough on the history's drive (else `needed` bytes are wanted).
    Offer { preview: Preview, room: bool, needed: u64 },
    /// Rows written, of all.
    Importing { done: u64, total: u64 },
    /// What came in: said once, the card goes away when closed.
    Done { imported: Imported },
    /// It stopped: what was written stays, the next press goes on from there.
    Failed { why: Why },
}

/// Why an import stopped, as the card says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// `needed` bytes of free space are wanted on the history's drive.
    NoRoom(u64),
    /// Its database could not be read (its app holds it and no copy fits).
    Unreadable,
    /// The app's own history could not be written.
    Store,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub tool: Tool,
    pub state: CardState,
}

/// The cards, in the order VRCX-0, VRCX-0-Nanashi, VRCX, VRCNext.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Whether the recorders were looked for since the app started.
    pub looked: bool,
    pub cards: Vec<Card>,
    /// What the program is called that VRCX's file here is of ([`super::other_tools::name`]).
    #[serde(default)]
    pub called: String,
}

/// A surface's press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Look for the recorders (Home shows: once a window).
    Look,
    /// Import this one's history.
    Import(Tool),
    /// The finished card is closed: it does not come back until the database grows notably.
    Close(Tool),
}
