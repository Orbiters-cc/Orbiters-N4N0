//! The bridge as the app starts it: the app's add-on ([`crate::addon`]), on what the app gives it ([`Host`]).

use super::game::Game;
use super::keeper::Keeper;
use super::real_game::{RealFeedback, RealFlag, RealProjectsHost};
use super::real_publish::RealPublish;
use super::Bridge;
use crate::addon::host::{Host, Standing};
use crate::addon::shown::Command;
use crate::addon::{AddOn, Published};
use std::sync::Arc;

impl AddOn for Arc<Keeper> {
    fn command(&self, command: Command, word: Standing) {
        Keeper::command(self, command, word);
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
    let bridge = wired(game, Some(exe.clone()), &host);
    // A Mac's roster is the engine's (real_mac.rs); Windows' opener counts VRChat.exe and probes Easy Anti-Cheat.
    #[cfg(target_os = "macos")]
    bridge.set_opener(Arc::new(super::real_mac::MacOpener::new(host.clone())));
    #[cfg(not(target_os = "macos"))]
    bridge.set_opener(Arc::new(super::real_side::RealOpener::new(host.clone(), exe)));
    bridge.keep_journal(&super::journal::Journal::file());
    bridge.keep_maps(orbiters_core::paths::config_dir().join("bridge-maps"));
    let keeper = Keeper::for_service(bridge, Arc::new(RealFlag(host)), published);
    keeper.start();
    Some(Arc::new(keeper))
}

/// A bridge that plays `game`, with all that it asks of the app asked of `host`.
fn wired(game: Arc<dyn Game>, exe: Option<std::path::PathBuf>, host: &Arc<dyn Host>) -> Arc<Bridge> {
    let bridge = Bridge::new(game, exe);
    bridge.set_feedback(Arc::new(RealFeedback(host.clone())));
    bridge.set_publish(Arc::new(RealPublish::new(host.clone())));
    bridge.projects.set_host(Arc::new(RealProjectsHost(host.clone())));
    let pausing = host.clone();
    bridge.set_pause(Arc::new(move || pausing.pause_pressed()));
    bridge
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::host::fake::Fake;
    use crate::bridge::person::Heard;

    /// verify4-r24, Major 3: the pause key of the bridge the app starts is the app's own Pause: the host is told of each press, and
    /// what it says is what holds.
    #[test]
    fn the_pause_key_reaches_the_host() {
        let dir = std::env::temp_dir().join(format!("orbiters-bridge-service-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = Arc::new(Fake::default());
        let host: Arc<dyn Host> = fake.clone();
        let bridge = wired(crate::bridge::lab::LabGame::new(&dir, None), None, &host);
        bridge.heard(Heard::Hotkey);
        assert_eq!((fake.asked.lock().unwrap().as_slice(), *fake.held.lock().unwrap()), (["pause_pressed".to_string()].as_slice(), true));
        assert!(bridge.presence.lock().unwrap().held());
        bridge.heard(Heard::Hotkey);
        assert_eq!((fake.asked.lock().unwrap().len(), *fake.held.lock().unwrap(), bridge.presence.lock().unwrap().held()), (2, false, false));
        let _ = std::fs::remove_dir_all(dir);
    }
}
