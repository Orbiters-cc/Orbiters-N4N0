//! What the window shows of the automations and what it asks of them (batch 1215's types, kept below the controller that
//! runs them so the state and the messages can carry them: `layers`, batch 1214).

use orbiters_n4n0_core::automations::{Acted, Rule};
use serde::{Deserialize, Serialize};

/// What the window shows of the automations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account whose rules these are (signed in here); none: none is.
    pub account: Option<String>,
    pub rules: Vec<Rule>,
    /// Newest first.
    pub history: Vec<Acted>,
    /// They could not be read or kept: said in the tab.
    pub problem: Option<String>,
}

/// A press in the tab, a friend's menu or the modal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// A new rule (`id` 0) or one edited (its id), for the account signed in.
    Save { rule: Rule },
    Pause { id: u64, paused: bool },
    Remove { id: u64 },
}
