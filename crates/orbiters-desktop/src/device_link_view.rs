//! How each of the member's devices is reached by the direct link (`orbiters-link`), as Settings, My devices says it: one
//! quiet line a device, only while the experimental link runs. The service's side is `device_link.rs`.

use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkLine {
    /// Connected over the local network.
    Lan,
    /// Connected directly across the internet (an address the router mapped, or one reachable as it is).
    Internet,
    /// The last try found no direct way (or only a relay, which carries no pictures).
    NotPossible,
    /// That device's firewall lets nothing in: it calls when it needs to (on this device's own row: this one).
    CallsOutOnly,
    LocalDenied,
}

impl LinkLine {
    pub fn text(self) -> String {
        match self {
            LinkLine::Lan => tr("Direct connection: on your network"),
            LinkLine::Internet => tr("Direct connection: over the internet"),
            LinkLine::NotPossible => tr("Direct connection: not possible right now"),
            LinkLine::LocalDenied => tr("To connect on this network, allow Orbiters - N4N0 in System Settings › Privacy & Security › Local Network."),
            LinkLine::CallsOutOnly => tr("Direct connection: this device can only call out"),
        }
        .to_string()
    }
}
