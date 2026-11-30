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
    /// While this device waits for approval: each approved device that compared codes with it, the code (both show it), and
    /// whether the person said here that it is the same.
    pub codes: Vec<Compared>,
    /// While this device waits: the devices whose comparison has begun but not finished, and those whose comparison failed (a
    /// reveal that did not open its commitment: do not let them add this one).
    #[serde(default)]
    pub comparing_with: Vec<String>,
    #[serde(default)]
    pub broken_with: Vec<String>,
    /// Another device started over and made this one pending: which, and when.
    #[serde(default)]
    pub reset: Option<Reset>,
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
    /// For a pending device: the code of the comparison this device started with it, once both values are known (the new device
    /// shows the same).
    pub code: Option<String>,
    /// For a pending device: a comparison started here is waiting for the new device's answer.
    #[serde(default)]
    pub comparing: bool,
}

/// A finished comparison of codes, as the new device shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compared {
    /// The approving device.
    pub id: String,
    pub name: String,
    pub code: String,
    /// The person pressed Same code here: a key is taken from that device, and from no other.
    pub confirmed: bool,
}

/// Who started over, and when (ISO).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reset {
    pub name: String,
    pub platform: String,
    pub at: String,
}

/// A press in Settings, My devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Rename(String),
    /// Start comparing codes with a pending device (commit-reveal, `orbiters_sync::pairing`).
    Compare(String),
    /// On the new device: the code the approving device shows is the same (`orbiters_sync::replica::Replica::confirm`).
    Confirm(String),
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
