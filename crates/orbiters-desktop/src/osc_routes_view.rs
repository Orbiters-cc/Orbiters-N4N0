//! What the window shows of the OSC routes and what it asks of them (batch 1237), below the controller that runs them
//! (`controller/osc_routes.rs`) so the state and the messages can carry them (`layers`).

use orbiters_i18n::tr;
use orbiters_n4n0_core::routes::{bring, engine::Live, No, Route};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The computer's routes, in the order the person made them.
    pub routes: Vec<Shown>,
    /// The number and name of those a newer version made: kept, not run.
    pub newer: Vec<(u64, String)>,
    /// Nothing is sent, whatever each route says.
    pub all_muted: bool,
    /// They could not be read or kept.
    pub problem: Option<String>,
    /// The last route kept, by the number of the press that sent it.
    pub saved: Option<Saved>,
    /// What the last file opened brought.
    pub brought: Option<Brought>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub route: Route,
    pub state: State,
}

/// How a route does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Off,
    /// It runs. `beside`: another program came to its port and may hear nothing while it does.
    Runs { beside: Option<String> },
    /// It cannot run as it is (said while it is off too).
    Not(No),
    /// A program holds its port (its name, when it can be known); `free`: one nobody holds.
    Taken { port: u16, program: Option<String>, free: Option<u16> },
    /// The computer did not let it listen.
    Refused { port: u16 },
}

impl State {
    pub fn runs(&self) -> bool {
        matches!(self, State::Runs { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub token: u64,
    pub id: u64,
}

/// What a file of OSCRouter's brought.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Brought {
    pub added: usize,
    /// Those that stay behind, and why.
    pub left: Vec<(String, bring::Left)>,
    /// Those that heard other devices and now hear this computer only.
    pub closed: Vec<String>,
    /// Nothing came of it.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// A route changed, or new (`id` 0).
    Save { route: Box<Route>, token: u64 },
    On { id: u64, on: bool },
    Mute { id: u64, muted: bool },
    MuteAll(bool),
    Remove(u64),
    /// The one removed last comes back where it was.
    Back,
    /// The file OSCRouter saved at this place.
    Bring(String),
    /// What it brought was read.
    BringSeen,
    /// The routes are on show: their values are handed out for the next moments.
    Watch,
}

/// The values on show, handed out only while a window shows them ([`Command::Watch`]).
pub type Values = Vec<Live>;

/// The name of a program that holds a port, or that there is one.
pub fn holder(program: &Option<String>) -> String {
    program.clone().unwrap_or_else(|| tr("another program").into())
}
