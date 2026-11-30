//! My devices' state as the window and the service share it (stream F of 2026-11-30): where this app stands among the member's
//! devices, the other devices, and the presses of Settings, My devices. The service's side is `controller/devices.rs`.

use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

/// What the window shows of this app among the member's devices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// This device's id and name.
    pub this_id: String,
    pub this_name: String,
    /// The member's other devices.
    pub devices: Vec<Shown>,
    /// While this device waits for approval: each approved device's name and the code it shows.
    pub codes: Vec<(String, String)>,
    /// A press is being carried out.
    pub busy: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Off in Settings.
    #[default]
    Off,
    /// Nobody signed in to Orbiters here.
    SignedOut,
    Connecting,
    /// Waiting for one of the member's devices to approve this one.
    Pending,
    Ready,
    /// Orbiters could not be reached, or refused: why, in plain words.
    Unavailable(String),
}

/// Another device of the member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// ISO time it was last seen by Orbiters.
    pub last_seen: Option<String>,
    pub pending: bool,
    /// For a pending device: the code this device shows for it (the new device shows the same).
    pub code: Option<String>,
}

/// A press in Settings, My devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Rename(String),
    Approve(String),
    /// A pending device refused, or an approved one removed (the key changes for the others).
    Remove(String),
    StartOver,
    Retry,
}

/// This computer's kind, as the API names it.
pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows" // i18n: not shown (an API value)
    } else if cfg!(target_os = "macos") {
        "macos" // i18n: not shown (an API value)
    } else {
        "linux" // i18n: not shown (an API value)
    }
}

/// The name this device goes by: the one chosen, else the computer's.
pub fn name_of(chosen: &str) -> String {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return chosen.chars().take(64).collect();
    }
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr("This computer").to_string()).chars().take(64).collect() // i18n: not shown (variable names)
}

/// A platform as people say it.
pub fn platform_name(platform: &str) -> String {
    match platform {
        "windows" => "Windows".into(), // i18n: not shown (a product's name)
        "macos" => "macOS".into(), // i18n: not shown (a product's name)
        "linux" => "Linux".into(), // i18n: not shown (a product's name)
        "ios" => "iPhone".into(), // i18n: not shown (a product's name)
        "android" => "Android".into(), // i18n: not shown (a product's name)
        _ => tr("Browser").to_string(),
    }
}
