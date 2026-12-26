//! `controller::other_tools`' part of the state, and what a surface asks of it (below the service: `layers`): the other VRChat tools on this
//! computer (VRCX and its forks, VRCX-0, VRCX-0-Nanashi, VRCNext) whose databases N4N0 keeps up to date while they are closed (batch 1235).

pub use orbiters_core::other_tools::{Standing, Tool, Wait, Why};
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
    /// The copy from before N4N0 first wrote to it, and the newest of a later day: when each was made (Unix seconds).
    pub first: Option<i64>,
    pub newest: Option<i64>,
    /// What all copies take, those a restored one replaced too.
    pub copies: u64,
    pub restored: Option<Restored>,
}

impl Row {
    pub fn has_copy(&self) -> bool {
        self.first.or(self.newest).is_some()
    }
}

/// Which copy to put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Which {
    /// From before N4N0 first wrote to it.
    First,
    Newest,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub rows: Vec<Row>,
    /// What the program is called that VRCX's file here is of ([`name`]).
    #[serde(default)]
    pub called: String,
}

/// A tool's name as this computer has it: `called` is VRCX, or the fork of it that is installed (empty: not looked for yet).
pub fn name(called: &str, tool: Tool) -> &str {
    match tool {
        Tool::Vrcx if !called.is_empty() => called,
        _ => orbiters_core::history_import::app_name(tool),
    }
}

/// A surface's press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Look for the tools (the settings show: once a visit).
    Look,
    /// Put a copy back as this tool's database, and turn its switch off.
    Restore(Tool, Which),
}
