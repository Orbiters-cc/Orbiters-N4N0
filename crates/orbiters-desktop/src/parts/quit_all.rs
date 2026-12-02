//! `controller::quit_all`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    ClosingVrchat,
    ClosingSteamVr,
    /// Over: what it came to is in [`Status::said`].
    Over,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub said: Option<String>,
}
