//! What the window shows of the automations and what it asks of them (batch 1215's types, kept below the controller that
//! runs them so the state and the messages can carry them: `layers`, batch 1214).

use orbiters_n4n0_core::automations::{Acted, Person, Rule, Why};
use orbiters_n4n0_core::flows::{Flow, Parameter, Ran};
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
    /// The account's flows (batch 1237, `controller/flows.rs`), in the order they run; the names of those a newer version of
    /// the app made, kept and not run; what the runs did, newest first; what waits for a yes; how the last try went.
    #[serde(default)]
    pub flows: Vec<Flow>,
    #[serde(default)]
    pub newer: Vec<(u64, String)>,
    #[serde(default)]
    pub ran: Vec<Ran>,
    #[serde(default)]
    pub asks: Vec<Ask>,
    #[serde(default)]
    pub tried: Option<Tried>,
    /// The last flow kept, by the number of the press that sent it.
    #[serde(default)]
    pub saved: Option<Saved>,
    /// The person's switches that are on ([`orbiters_n4n0_core::flows::Step::Switch`]).
    #[serde(default)]
    pub switches: Vec<String>,
    /// The parameters of the avatar worn, once the editor asked for them ([`Command::Parameters`]).
    #[serde(default)]
    pub parameters: Option<Vec<Parameter>>,
}

/// A flow that waits for the person's yes to invite `people`, until `until` (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: u64,
    pub flow: u64,
    pub people: Vec<Person>,
    pub until: i64,
}

/// A flow kept: the number of the press ([`Command::SaveFlow`]) and the flow's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub token: u64,
    pub id: u64,
}

/// How a try of a flow went: what only the person notices was done, the steps others would see were not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    /// The try's own number, as the window gave it.
    pub token: u64,
    /// Unix seconds.
    pub at: i64,
    /// Whom it was tried with, when it takes someone.
    pub with: Option<Person>,
    /// Why it would not have run just now.
    pub would_not: Option<Why>,
}

/// What a flow takes the place of: an auto-accept rule or a friend alert an edit made more than those hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Old {
    Rule(u64),
    Watch(u64),
}

/// A press in the tab, a friend's menu or the modal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// A new rule (`id` 0) or one edited (its id), for the account signed in.
    Save { rule: Rule },
    Pause { id: u64, paused: bool },
    Remove { id: u64 },
    /// A new flow (`id` 0) or one edited, on or off as it says; what it takes the place of goes once it is kept. `token`: the press's own
    /// number, told back with the flow's ([`Saved`]).
    SaveFlow { flow: Box<Flow>, instead_of: Option<Old>, token: u64 },
    FlowOn { id: u64, on: bool },
    RemoveFlow { id: u64 },
    /// A press on Run: a flow that starts by nothing else.
    RunFlow { id: u64 },
    /// Undo: the rule or the flow deleted last put back as it was, with what it did.
    Back { id: u64 },
    BackFlow { id: u64 },
    /// The editor offers the parameters of the avatar worn: read them now.
    Parameters,
    /// Try it now: see [`Tried`].
    Try { flow: Box<Flow>, token: u64 },
    /// Yes or no to an [`Ask`].
    Answer { ask: u64, yes: bool },
}
