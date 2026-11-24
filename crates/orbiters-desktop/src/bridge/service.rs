//! The bridge as the app starts it: the app's add-on ([`crate::addon`]), on what the app gives it ([`Host`]).

use super::game::Game;
use super::keeper::Keeper;
use super::real_game::{RealFeedback, RealFlag, RealProjectsHost};
use super::real_publish::RealPublish;
use super::Bridge;
use crate::addon::host::Host;
use crate::addon::shown::Command;
use crate::addon::{AddOn, Published};
use std::sync::Arc;

impl AddOn for Arc<Keeper> {
    fn command(&self, command: Command) {
        Keeper::command(self, command);
    }

    fn shutdown(&self) {
        Keeper::shutdown(self);
    }
}

/// Starts the bridge's keeper. Nothing listens until the server says yes for the account and Settings has it on.
pub fn start(host: Arc<dyn Host>, published: Published) -> Option<Arc<dyn AddOn>> {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("the VRChat bridge stays off: {e}");
            return None;
        }
    };
    // A Mac's VRChat runs under Obelisk's engine: its own game (real_mac.rs), everything else the same.
    #[cfg(target_os = "macos")]
    let game: Arc<dyn Game> = Arc::new(super::real_mac::MacGame::new(host.clone(), exe.clone()));
    #[cfg(not(target_os = "macos"))]
    let game: Arc<dyn Game> = Arc::new(super::real_game::RealGame::new(host.clone(), exe.clone()));
    let bridge = Bridge::new(game, Some(exe.clone()));
    // A Mac's roster is the engine's (real_mac.rs); Windows' opener counts VRChat.exe and probes Easy Anti-Cheat.
    #[cfg(target_os = "macos")]
    bridge.set_opener(Arc::new(super::real_mac::MacOpener::new(host.clone())));
    #[cfg(not(target_os = "macos"))]
    bridge.set_opener(Arc::new(super::real_side::RealOpener::new(host.clone(), exe)));
    bridge.set_feedback(Arc::new(RealFeedback(host.clone())));
    bridge.set_publish(Arc::new(RealPublish::new(host.clone())));
    bridge.keep_journal(&super::journal::Journal::file());
    bridge.keep_maps(orbiters_core::paths::config_dir().join("bridge-maps"));
    bridge.projects.set_host(Arc::new(RealProjectsHost(host.clone())));
    let pausing = host.clone();
    bridge.set_pause(Arc::new(move || pausing.pause_pressed()));
    let keeper = Keeper::for_service(bridge, Arc::new(RealFlag(host)), published);
    keeper.start();
    Some(Arc::new(keeper))
}

/// The bridge's helpers: a window's picture, what releases input if this app dies, and its lab.
pub fn run_as(argument: Option<&str>, args: &[String]) -> Option<anyhow::Result<()>> {
    match argument {
        Some("--bridge-shot") => Some(super::capture::run(args)),
        Some("--bridge-guard") => Some(super::guard::run()),
        Some("--bridge-lab") => Some(super::lab::run(args)),
        _ => None,
    }
}
