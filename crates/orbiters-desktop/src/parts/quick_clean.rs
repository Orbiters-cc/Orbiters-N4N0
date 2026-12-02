//! `controller::quick_clean`'s part of the state, and what a surface asks of it (below the service: `layers`).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Unknown,
    Measuring,
    Measured,
    Cleaning,
}

/// A reconstructed capture whose recording Quick clean frees.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub dir: PathBuf,
    pub title: String,
    pub bytes: u64,
    /// The person keeps it: not cleaned.
    pub kept: bool,
}

/// One of Orbiters' own caches (`controller::cleanable`): its own row and its own press, never in Quick clean's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    /// Its name in English (shown translated).
    pub title: String,
    pub bytes: u64,
    /// Being emptied.
    pub busy: bool,
    /// What its last emptying did.
    pub said: Option<String>,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// VRChat's worlds and avatars cache, its measure's plan (0: none).
    pub cache_bytes: u64,
    pub cache_plan: u64,
    pub captures: Vec<Capture>,
    /// VRChat ran when measured: its cache is left for when it is closed.
    pub vrchat_running: bool,
    pub said: Option<String>,
    pub cleaned: bool,
    /// Orbiters' own caches, each emptied on its own (not in [`Status::total`]).
    #[serde(default)]
    pub parts: Vec<Part>,
}

impl Status {
    /// What the press frees: the cache (unless VRChat runs) and the captures not kept.
    pub fn total(&self) -> u64 {
        (if self.vrchat_running { 0 } else { self.cache_bytes }) + self.capture_bytes()
    }

    pub fn capture_bytes(&self) -> u64 {
        self.captures.iter().filter(|c| !c.kept).map(|c| c.bytes).sum()
    }

    pub fn capture_count(&self) -> usize {
        self.captures.iter().filter(|c| !c.kept).count()
    }
}

/// What a surface asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Measure,
    /// Clean what the measure whose cache plan is `plan` showed.
    Clean { plan: u64 },
    /// The person keeps a capture's recording, or lets it go.
    Keep { dir: PathBuf, keep: bool },
    /// Empties one of Orbiters' own caches (`controller::cleanable`), on its own.
    EmptyPart { id: String },
}

