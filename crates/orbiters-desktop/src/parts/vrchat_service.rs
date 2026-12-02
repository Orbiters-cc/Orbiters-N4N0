//! `controller::vrchat_service`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};

/// VRChat's service as its status page says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Health {
    /// Not read yet, or not readable.
    #[default]
    Unknown,
    Operational,
    /// Maintenance under way (a planned one, not an incident).
    Maintenance,
    Minor,
    Major,
    Critical,
}

impl Health {
    /// What the window and the menus say of it, in a word or two.
    pub fn says(self) -> &'static str {
        tr(match self {
            Health::Unknown => mark("Status unknown"),
            Health::Operational => mark("Servers working"),
            Health::Maintenance => mark("Maintenance under way"),
            Health::Minor => mark("Some problems"),
            Health::Major => mark("Major outage"),
            Health::Critical => mark("Servers down"),
        })
    }

    /// Whether something is wrong (read again sooner).
    pub fn troubled(self) -> bool {
        !matches!(self, Health::Unknown | Health::Operational)
    }
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub health: Health,
    /// The incidents not resolved and the maintenance under way, by their names on the status page (VRChat's words).
    pub incidents: Vec<String>,
}
