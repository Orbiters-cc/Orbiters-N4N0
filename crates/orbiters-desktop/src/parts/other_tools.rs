//! `controller::other_tools`' part of the state, and what a surface asks of it (below the service: `layers`): the other VRChat tools on this
//! computer (VRCX, VRCX-0, VRCNext) whose databases N4N0 keeps up to date while they are closed (batch 1235).

pub use orbiters_core::other_tools::{Standing, Tool, Why};
use serde::{Deserialize, Serialize};

/// What the last press of "Restore the backup" came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Restored {
    Running,
    Done,
    Failed(Why),
}

/// A tool found on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub tool: Tool,
    pub standing: Standing,
    /// The last write: when (Unix seconds) and how many entries.
    pub last: Option<(i64, u64)>,
    /// The newest copy: when it was made (Unix seconds), and what all of them take.
    pub backup: Option<(i64, u64)>,
    pub restored: Option<Restored>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub rows: Vec<Row>,
}

/// A surface's press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Look for the tools (the settings show: once a visit).
    Look,
    /// Put the newest copy back as this tool's database, and turn its switch off.
    Restore(Tool),
}
