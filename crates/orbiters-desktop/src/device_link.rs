//! The tray service's end of the direct link between this member's own devices (`orbiters-link`, its `LINK.md`).
//!
//! Behind `experimental.device_link`, off and not shown in Settings: the device list, its approval and the mailbox
//! (sync stream F, `orbiters-sync`) are not wired to it yet. Until they are, the link runs on an identity made for this
//! run only, with an empty device list, so it admits nobody and dials nobody, and its address goes nowhere (a mailbox in
//! memory). What it does run is the real endpoint, so its footprint and its behaviour on this computer's network can be
//! seen.

use orbiters_core::settings::Settings;
use orbiters_link::memory::{MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{Background, Bind, Config, Handlers, Inbound, LinkError, NetworkCost};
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
    // Whether the firewall lets the others call this computer: if not, the link calls out only (and says so).
    config.inbound = Arc::new(inbound);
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

/// Whether Windows' firewall lets incoming UDP reach this program on `port`: asked of the firewall's own manager
/// (`INetFwMgr::IsPortAllowed`, read-only: no rule is added, nothing is shown, no elevation). A program the person never
/// allowed (or blocked at Windows' prompt) is `Blocked`, and the link runs outbound-only.
#[cfg(windows)]
fn inbound(port: u16) -> Inbound {
    use windows::core::BSTR;
    use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwMgr, NetFwMgr, NET_FW_IP_PROTOCOL_UDP, NET_FW_IP_VERSION_ANY};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::VARIANT;
    let Ok(exe) = std::env::current_exe() else { return Inbound::Unknown };
    // SAFETY: COM is initialised on this (blocking-pool) thread for the call and released after; the interface and the
    // VARIANTs live only inside it.
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let asked = (|| -> windows::core::Result<bool> {
            let firewall: INetFwMgr = CoCreateInstance(&NetFwMgr, None, CLSCTX_INPROC_SERVER)?;
            let (mut allowed, mut restricted) = (VARIANT::default(), VARIANT::default());
            let image = BSTR::from(exe.to_string_lossy().as_ref());
            firewall.IsPortAllowed(&image, NET_FW_IP_VERSION_ANY, i32::from(port), &BSTR::new(), NET_FW_IP_PROTOCOL_UDP, &mut allowed, &mut restricted)?;
            bool::try_from(&allowed)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        match asked {
            Ok(true) => Inbound::Allowed,
            Ok(false) => Inbound::Blocked,
            Err(_) => Inbound::Unknown,
        }
    }
}

/// macOS's application firewall and Linux' are not asked yet: not known (treated as allowed).
#[cfg(not(windows))]
fn inbound(_port: u16) -> Inbound {
    Inbound::Unknown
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

    /// Read-only: whatever the answer, the question is asked without a prompt or a change to the firewall.
    #[test]
    fn the_firewall_can_be_asked_about_a_port() {
        let answer = inbound(9);
        #[cfg(windows)]
        assert_ne!(answer, Inbound::Unknown, "Windows' firewall manager answers");
        let _ = answer;
    }
}
