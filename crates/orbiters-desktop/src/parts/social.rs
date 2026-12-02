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
    /// Whether Orbiters takes reports of messages from this member (`GET /n4n0/message-reports`, behind its gate): the app
    /// offers Report only on `Some(true)` (batch 1201 D round 3).
    #[serde(default)]
    pub reports_open: Option<bool>,
    /// The reports of this run, by the reported message's key: what each bubble says of it.
    #[serde(default)]
    pub reports: BTreeMap<String, ReportState>,
}

/// What kind of message a report is about (contracts `Docs/n4n0-message-reports.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    /// A VRChat invite's message, from a VRChat user.
    Invite,
    /// A VRChat invite request's message.
    Request,
    /// A VRChat boop.
    Boop,
    /// An answer of N4N0's assistant.
    Answer,
}

impl ReportKind {
    /// Whether it came through VRChat (Orbiters cannot act on a VRChat account).
    pub fn vrchat(self) -> bool {
        self != ReportKind::Answer
    }
}

/// Who wrote a line of a report's surrounding messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Party {
    Them,
    You,
    N4n0,
}

/// One surrounding message a report includes (only when the person ticked it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportLine {
    pub from: Party,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
}

/// A report as the person confirmed it: exactly what goes to Orbiters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReport {
    /// The message's key in the app: its bubble shows the report's state.
    pub key: String,
    pub kind: ReportKind,
    /// Who sent it: their VRChat id (`usr_…`), or the answer's id (`answer-<ms>`).
    pub from: String,
    pub text: String,
    /// Unix seconds.
    pub at: i64,
    pub context: Vec<ReportLine>,
    /// One of the server's reasons for its kind.
    pub reason: String,
    pub note: String,
}

/// Where a report stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportState {
    Sending,
    /// Orbiters filed it (a new case).
    Sent,
    /// Orbiters already had this person's report of this message.
    AlreadySent,
    /// Not sent: why, in the person's language.
    Failed(String),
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
