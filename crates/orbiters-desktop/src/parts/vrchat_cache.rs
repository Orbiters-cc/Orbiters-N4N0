//! `controller::vrchat_cache`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_i18n::{tr, tr_ctx};
use serde::{Deserialize, Serialize};

/// What a cache folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    WorldsAndAvatars,
    Pictures,
    Web,
}

impl Kind {
    pub fn says(self) -> &'static str {
        match self {
            Kind::WorldsAndAvatars => tr("Worlds and avatars"),
            Kind::Pictures => tr_ctx("vrchat cache", "Pictures"),
            Kind::Web => tr_ctx("vrchat cache", "Web"),
        }
    }
}

/// Where it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Not measured yet.
    #[default]
    Unknown,
    Measuring,
    Measured,
    Cleaning,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// Each kind's size in bytes, as last measured.
    pub sizes: Vec<(Kind, u64)>,
    /// What the last clean or measure came to, in words (none: nothing to say).
    pub said: Option<String>,
    /// The last clean went well.
    pub cleaned: bool,
    /// The measure a clean confirms (0: none to confirm): a surface sends it back with its Clean.
    #[serde(default)]
    pub plan: u64,
}

impl Status {
    pub fn total(&self) -> u64 {
        self.sizes.iter().map(|s| s.1).sum()
    }
}
