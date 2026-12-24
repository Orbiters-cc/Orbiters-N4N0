//! `controller::db_import`'s part of the state, and what a surface asks of it (below the service: `layers`).
//!
//! Home's "Import database" cards (batch 1214): one card for each recorder found on this computer (VRCX, VRCX-0,
//! VRCNext, and the smaller tools of `orbiters_core::foreign`) whose history of the followed VRChat account is not in the app's own yet, or grew
//! a lot since it was imported. Settings' card of the other VRChat tools says of each of the smaller ones what became of it, and takes a file.

pub use orbiters_core::foreign::No;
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
    /// Nothing of it can be imported, and why.
    Refused(No),
    /// Another account came on show while the file window was open.
    OtherShown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub tool: Tool,
    pub state: CardState,
}

/// A tool whose database is only imported, never written: one found on this computer, or imported once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Once {
    pub tool: Tool,
    /// Its database is on this computer, in the tool's own place.
    pub here: bool,
    pub imported: Option<Imported>,
    /// Why nothing of the one here can be imported.
    pub refused: Option<No>,
}

/// The file picked last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileState {
    /// Rows written, of all (0: it waits, or is being read).
    Reading { done: u64, total: u64 },
    Done { tool: Tool, imported: Imported },
    Failed { why: Why },
    /// Nothing in it says whose it is: `account`, on show when it was picked, is asked whether it is theirs.
    Whose { tool: Tool, path: std::path::PathBuf, account: String },
}

/// The cards, VRCX-0 first, then VRCX and VRCNext, then the smaller tools.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Whether the recorders were looked for since the app started.
    pub looked: bool,
    pub cards: Vec<Card>,
    #[serde(default)]
    pub once: Vec<Once>,
    #[serde(default)]
    pub file: Option<FileState>,
    /// The VRChat account all this is of.
    #[serde(default)]
    pub whose: String,
    /// What the program is called that VRCX's file here is of: VRCX or a fork of it (empty: not looked for yet).
    #[serde(default)]
    pub called: String,
}

impl Status {
    /// The tool's name as this computer has it.
    pub fn name(&self, tool: Tool) -> &str {
        match tool {
            Tool::Vrcx if !self.called.is_empty() => &self.called,
            _ => orbiters_core::history_import::app_name(tool),
        }
    }
}

/// A surface's press.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Look for the recorders (Home shows: once a window; the settings: once a visit).
    Look,
    /// Import this one's history.
    Import(Tool),
    /// Import this file, of whichever of the smaller tools it is, into the history of `account`, on show when it was asked for. `mine`: they
    /// said that it is theirs, when nothing in it does.
    File { path: std::path::PathBuf, account: String, mine: bool },
    /// The same for the database `tool` has on this computer, which does not say whose it is: it is `account`'s.
    Mine { tool: Tool, account: String },
    /// The finished card is closed: it does not come back until the database grows notably.
    Close(Tool),
}
