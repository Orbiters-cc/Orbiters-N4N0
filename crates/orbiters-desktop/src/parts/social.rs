//! `controller::social`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_core::social::{Entry, Read, SeenVideo, Visit};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the Social tab and the overlay's Social window read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account it is of.
    pub account: Option<String>,
    /// Each person's newest entries, oldest first.
    pub threads: BTreeMap<String, Vec<Entry>>,
    /// The people with an entry, the newest conversation first, and its time.
    pub recent: Vec<(String, i64)>,
    /// Names of people met who are not in the friends list.
    pub names: BTreeMap<String, String>,
    /// The instances history asked for.
    pub history: Option<History>,
}

/// Someone's instances history, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub person: String,
    pub visits: Vec<Visit>,
    /// Which apps' logs were read.
    pub read: Read,
    /// The videos seen together, newest first (what the app saw in the room, and the video history's plays matched to the
    /// visits together).
    #[serde(default)]
    pub videos: Vec<SeenVideo>,
    /// Still being read.
    pub loading: bool,
}
