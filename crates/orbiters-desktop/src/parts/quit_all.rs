//! `controller::quit_all`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    /// Confirmed, and nothing asked yet: a moment in which a press cancels it whole.
    Starting,
    ClosingVrchat,
    ClosingSteamVr,
    /// Over: what it came to is in [`Status::said`] and [`Status::ended`].
    Over,
}

impl State {
    /// Under way: from the confirmation until it is over.
    pub fn under_way(self) -> bool {
        matches!(self, State::Starting | State::ClosingVrchat | State::ClosingSteamVr)
    }

    /// Whether a press may still cancel it: before anything was asked (nothing closes), and while VRChat closes (SteamVR then stays).
    /// Once SteamVR is asked, it goes.
    pub fn can_cancel(self) -> bool {
        matches!(self, State::Starting | State::ClosingVrchat)
    }
}

/// What it came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ended {
    Done,
    Nothing,
    VrchatStayed,
    SteamVrStayed,
    /// Its thread could not start.
    NotStarted,
    /// Cancelled before anything was asked: nothing closed.
    Cancelled,
    /// Cancelled while VRChat closed: VRChat had been asked already; SteamVR was not.
    CancelledSteamVrStays,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub said: Option<String>,
    /// What it came to, once [`State::Over`].
    #[serde(default)]
    pub ended: Option<Ended>,
}
