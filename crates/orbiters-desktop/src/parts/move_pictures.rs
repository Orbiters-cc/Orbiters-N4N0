//! `controller::move_pictures`'s part of the state (below the service: `layers`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    Moving,
    Over,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// Pictures moved so far, of how many found.
    pub done: u64,
    pub total: u64,
    pub said: Option<String>,
    /// A move stopped before it finished (the journal is there): the dialog offers to go on.
    #[serde(default)]
    pub unfinished: bool,
}

