//! The tray service's end of the direct link between this member's own devices (`orbiters-link`, its `LINK.md`).
//!
//! Behind `experimental.device_link`, off and not shown in Settings: the device list, its approval and the mailbox
//! (sync stream F, `orbiters-sync`) are not wired to it yet. Until they are, the link runs on an identity made for this
//! run only, with an empty device list, so it admits nobody and dials nobody, and its address goes nowhere (a mailbox in
//! memory). What it does run is the real endpoint, so its footprint and its behaviour on this computer's network can be
//! seen.

use orbiters_core::settings::Settings;
use orbiters_link::memory::{MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{Background, Bind, Config, Handlers, LinkError, NetworkCost};
use std::sync::Arc;

/// The link while it runs; dropping it closes it (at most a few seconds of the app's quit).
pub struct DeviceLink {
    running: Background,
}

/// Starts the link when the setting is on. A process told not to listen beyond this computer (the agents' test runs)
/// stays on loopback: no firewall prompt.
pub fn start_if_enabled(settings: &Settings) -> Option<DeviceLink> {
    let bind = if orbiters_core::osc::no_network_listening() { Bind::Loopback } else { Bind::Network };
    start(settings, bind)
}

fn start(settings: &Settings, bind: Bind) -> Option<DeviceLink> {
    if !settings.experimental.device_link {
        return None;
    }
    let secret = orbiters_link::new_secret_key();
    let me = orbiters_link::device_id_of(&secret);
    let mut config = Config::new(secret, orbiters_core::paths::local_data_root().join("link").join("blobs"));
    config.app_version = orbiters_version::get().to_string();
    config.bind = bind;
    // Nobody to reach until the device list is wired: no mapping asked of the router either.
    config.port_mapping = false;
    config.free_space = Arc::new(orbiters_core::disk::free_space);
    let started = Background::start(config, MemoryPeers::new([]), MemoryBoard::new().device(me), Arc::new(NoBlobs), Arc::new(SystemCost), Handlers::new());
    match started {
        Ok(running) => {
            orbiters_core::log_info!("the device link runs (nobody approved yet)");
            Some(DeviceLink { running })
        }
        // (The error's own text may carry addresses: only its kind is logged.)
        Err(LinkError::Start(_)) => {
            orbiters_core::log_warn!("the device link could not bind its endpoint");
            None
        }
        Err(_) => {
            orbiters_core::log_warn!("the device link could not start");
            None
        }
    }
}

/// Whether this computer's network costs by the byte, as the system says.
pub struct SystemCost;

impl NetworkCost for SystemCost {
    fn metered(&self) -> bool {
        metered()
    }
}

#[cfg(windows)]
fn metered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let Ok(cost) = NetworkInformation::GetInternetConnectionProfile().and_then(|p| p.GetConnectionCost()) else { return false };
    let kind = cost.NetworkCostType().unwrap_or(NetworkCostType::Unknown);
    kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable || cost.Roaming().unwrap_or(false) || cost.OverDataLimit().unwrap_or(false)
}

/// macOS and Linux do not tell a program like this one without more of their frameworks: never metered there yet.
#[cfg(not(windows))]
fn metered() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_off_unless_turned_on() {
        assert!(start(&Settings::default(), Bind::Loopback).is_none());
    }

    #[test]
    fn turned_on_it_runs_and_admits_nobody() {
        let _roots = orbiters_core::paths::test_roots();
        let mut settings = Settings::default();
        settings.experimental.device_link = true;
        let link = start(&settings, Bind::Loopback).expect("it starts");
        assert!(link.running.status().borrow().peers.is_empty());
        drop(link);
    }

    #[test]
    fn the_system_s_network_cost_can_be_read() {
        let _ = SystemCost.metered();
    }
}
