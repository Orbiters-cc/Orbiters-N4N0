//! What the window shows of the automations and what it asks of them (batch 1215's types, kept below the controller that
//! runs them so the state and the messages can carry them: `layers`, batch 1214).

use orbiters_n4n0_core::automations::{Acted, Person, Rule, Why};
use orbiters_n4n0_core::flows::also::Hook;
use orbiters_n4n0_core::flows::mine::Mine;
use orbiters_n4n0_core::flows::moves::{Hold, Move, Stage, Way};
use orbiters_n4n0_core::flows::{self, Flow, Parameter, Ran};
use serde::{Deserialize, Serialize};

/// What the window shows of the automations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account whose automations these are: the one signed in here, else the last one that was; empty: none ever was, and they are
    /// this computer's own. None: not read yet.
    pub account: Option<String>,
    /// How many automations that are on belong to other accounts that were signed in here: kept, and not run.
    #[serde(default)]
    pub others: usize,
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
    /// VRCNext's flows beside these (`controller/flows_moves.rs`); none: no VRCNext was found on this computer.
    #[serde(default)]
    pub vrcnext: Option<Vrcnext>,
    /// What moves between the two, and what moved.
    #[serde(default)]
    pub moves: Vec<Moving>,
    /// The list of moves could not be read: nothing moves, so that nothing is ever on in both.
    #[serde(default)]
    pub moves_lost: bool,
    /// ChatGPT and Orbiters' own steps (`controller/chatgpt.rs`).
    #[serde(default)]
    pub chatgpt: ChatGpt,
    /// The Discord channels the flows can post to: their numbers and names, never their addresses (`controller/flows_also.rs`).
    #[serde(default)]
    pub hooks: Vec<Hook>,
    /// The MIDI devices the flows that are on start by, that cannot be heard now.
    #[serde(default)]
    pub away: Vec<Device>,
    /// The ports the flows that are on ask to hear and cannot, and why.
    #[serde(default)]
    pub deaf: Vec<(u16, crate::osc_routes_view::State)>,
    /// The runs that are under way: between two rounds of a repeat, waiting, or waiting for a yes.
    #[serde(default)]
    pub running: Vec<Running>,
    /// The page's playground as the window kept it last ([`Command::Board`]): where each flow lies, what is drawn and not in a flow
    /// yet. The window's own words, read by it alone.
    #[serde(default)]
    pub board: Option<String>,
    /// Which of the account's own came from Orbiters, or were shared there (`controller/flows_shared.rs`).
    #[serde(default)]
    pub came: Vec<Came>,
    /// The person's own blocks (`controller/flows_mine.rs`), as every flow that uses them has them.
    #[serde(default)]
    pub mine: Vec<Mine>,
}

/// Where one of the account's own came from, or what it was shared as: the document on Orbiters it is of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Came {
    pub own: Own,
    /// When that was made ([`Flow::made_at`]): another one that took its number later is not it.
    #[serde(default)]
    pub made_at: i64,
    pub document: String,
    pub release: u64,
    /// Which of the document's flows it is.
    #[serde(default)]
    pub at: usize,
    /// Shared by the person themselves.
    #[serde(default)]
    pub mine: bool,
    /// Its number in the store, when it came from there or is published there.
    #[serde(default)]
    pub asset: Option<u64>,
    /// Who made it, when that is someone else.
    #[serde(default)]
    pub by: String,
    /// The flow as it was then, what is left open in it still open: what the person changed since is told apart by it, and what they
    /// chose goes on to a newer version.
    pub was: Box<Flow>,
}

impl Came {
    /// Whether `flow` does something else now than what came or was shared.
    pub fn changed(&self, flow: &Flow) -> bool {
        flows::document::shape(&self.was) != flows::document::shape(flow)
    }
}

/// A run under way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub flow: u64,
    /// The step it is at, numbered as a failure's is ([`Flow::step_at`]); none: between two rounds.
    pub step: Option<usize>,
    /// The repeats it is in, the outer ones first: the number of each, and its round.
    pub rounds: Vec<(usize, u32)>,
    /// When the wait it is at is over (Unix seconds).
    pub until: Option<i64>,
}

/// A MIDI device that is not heard: it is not connected, or (`held`) another program has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub held: bool,
}

/// A channel's address on its way from the window to where it is sealed: written nowhere.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address(pub String);

impl std::fmt::Debug for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Address(…)") // i18n: not shown
    }
}

/// ChatGPT, that may press the flows the person switched on for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatGpt {
    /// Orbiters has it for this member: without it the page shows nothing of it.
    pub allowed: bool,
    /// The person's switch, on this computer.
    pub on: bool,
    /// Orbiters can reach this computer for it now.
    pub connected: bool,
    /// What the steps on Orbiters can name, once the editor asked ([`Command::Orbiters`]); why it could not be read.
    pub choices: Option<Choices>,
    pub problem: Option<String>,
}

/// The boards, the commissions the person works on and the communities they plan events for, by the ids the steps keep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    pub boards: Vec<Person>,
    pub commissions: Vec<Person>,
    pub communities: Vec<Person>,
}

/// VRCNext on this computer, as the page's tab asked for it last ([`Command::Vrcnext`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vrcnext {
    pub file: Reads,
    /// It is open, or whether it is cannot be told: what is to move waits.
    pub open: bool,
    pub theirs: Vec<Theirs>,
    /// What each of the account's own would lose there.
    pub ours: Vec<Ours>,
}

/// VRCNext's file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reads {
    /// Not looked at yet.
    #[default]
    Not,
    Known,
    /// Of a shape not known here: shown to be so, never written.
    Strange,
    /// It could not be read.
    Failed,
}

/// A flow of VRCNext's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theirs {
    pub id: String,
    pub name: String,
    pub on: bool,
    /// What it becomes here, one for each thing that starts it; none when something in it does not fit (`not` says what).
    pub flows: Vec<Flow>,
    pub not: Vec<String>,
    /// N4N0 will ask before an invite VRCNext sends by itself.
    pub asks: bool,
    /// Blocks lie in it that hang on nothing: they do not come along.
    pub loose: bool,
    /// The switches another of VRCNext's flows uses too.
    pub shared: Vec<String>,
}

/// One of the account's own, as VRCNext would have it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ours {
    pub own: Own,
    /// What of it does not fit there; none: it fits whole.
    pub not: Vec<String>,
    /// Why it cannot go now though it fits: VRCNext has no room for one more.
    pub full: Option<String>,
    /// The switches another of them uses too.
    pub shared: Vec<String>,
}

/// One of the account's own: a flow, an auto-accept rule or a friend alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Own {
    Flow(u64),
    Rule(u64),
    Watch(u64),
}

/// A move, without what is in the flow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moving {
    pub id: u64,
    pub way: Way,
    pub stage: Stage,
    pub name: String,
    pub at: i64,
    /// Its id in VRCNext's file, and its numbers here.
    pub theirs: String,
    pub ours: Vec<u64>,
    pub hold: Option<Hold>,
}

impl Moving {
    pub fn of(m: &Move) -> Moving {
        Moving { id: m.id, way: m.way, stage: m.stage, name: m.name.clone(), at: m.at, theirs: m.theirs.clone(), ours: m.ours.iter().map(|f| f.id).collect(), hold: m.hold }
    }

    /// Whether it is still to be finished.
    pub fn open(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Going)
    }
}

/// A flow that waits for the person's yes to the question `says`, about `people`, until `until` (Unix seconds); `yes`: the word of
/// the button that says so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: u64,
    pub flow: u64,
    pub people: Vec<Person>,
    pub says: String,
    pub yes: String,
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
    /// Stop: what this flow is doing now ends; the flow stays on.
    StopFlow { id: u64 },
    /// The page's playground, to be kept with the account ([`Status::board`]).
    Board { board: String },
    /// What one of the account's own is on Orbiters ([`Status::came`]).
    Came { came: Came },
    /// A block of the person's own, new or changed: changed in every flow that uses it. One taken away: its blocks stay where it was.
    Mine { mine: Mine },
    MineGone { id: String },
    /// Undo: the rule or the flow deleted last put back as it was, with what it did.
    Back { id: u64 },
    BackFlow { id: u64 },
    /// The editor offers the parameters of the avatar worn: read them now.
    Parameters,
    /// The page is on show: whether Orbiters lets this member have ChatGPT press flows. Its switch. What the steps on Orbiters can name.
    ChatGpt,
    ChatGptOn { on: bool },
    Orbiters,
    /// The page's VRCNext tab is on show: how things are there now.
    Vrcnext,
    /// The flow `theirs` of VRCNext's is to run here; one of the account's own there.
    Bring { theirs: String },
    Give { own: Own },
    /// Undo of a move that is done, Cancel of one that waits, and which one stays of a flow that is on in both.
    MoveBack { id: u64 },
    MoveStop { id: u64 },
    MoveKeep { id: u64, way: Way },
    /// Try it now: see [`Tried`].
    Try { flow: Box<Flow>, token: u64 },
    /// A Discord channel to post to, by its webhook's address; one there already gets this name. Taken away.
    HookAdd { address: Address, name: String },
    HookRemove { id: String },
    /// Yes or no to an [`Ask`].
    Answer { ask: u64, yes: bool },
}
