//! The bridge as the app starts it: a program whose standard input and output are the app's ([`orbiters_addon::wire`]), and its
//! helpers.

use super::game::Game;
use super::keeper::Keeper;
use super::real_game::{RealFeedback, RealProjectsHost};
use super::real_publish::RealPublish;
use super::Bridge;
use orbiters_addon::host::Host;
use orbiters_addon::wire::addon;
use std::path::PathBuf;
use std::sync::Arc;

/// Serves the app that started this program, until it is gone or says so.
fn serve() -> anyhow::Result<()> {
    let (from, out) = standard()?;
    let exe = std::env::current_exe()?;
    let met = addon::meet(from, out, env!("CARGO_PKG_VERSION"))?;
    orbiters_version::set(met.welcome.app.clone().leak());
    orbiters_i18n::add(super::words::CATALOGS);
    if let Some(language) = orbiters_i18n::normalize(&met.welcome.language) {
        orbiters_i18n::set_language(language);
    }
    let bridge = real(met.host(), exe);
    let saying = met.saying();
    let keeper = Keeper::new(bridge, met.welcome.word, Box::new(super::hear_person), Box::new(move |said| saying.say(said)));
    keeper.start()?;
    met.serve(keeper);
    Ok(())
}

/// The bridge that plays this computer's VRChat, with all that it asks of the app asked of `host`.
fn real(host: Arc<dyn Host>, exe: PathBuf) -> Arc<Bridge> {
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
    bridge.set_opener(Arc::new(super::real_side::RealOpener::new(host, exe)));
    bridge.keep_journal(&super::journal::Journal::file());
    bridge.keep_maps(orbiters_core::paths::config_dir().join("bridge-maps"));
    bridge
}

/// A bridge that plays `game`, with all that it asks of the app asked of `host`.
fn wired(game: Arc<dyn Game>, exe: Option<PathBuf>, host: &Arc<dyn Host>) -> Arc<Bridge> {
    let bridge = Bridge::new(game, exe);
    bridge.set_feedback(Arc::new(RealFeedback(host.clone())));
    bridge.set_publish(Arc::new(RealPublish::new(host.clone())));
    bridge.projects.set_host(Arc::new(RealProjectsHost(host.clone())));
    let pausing = host.clone();
    bridge.set_pause(Arc::new(move || pausing.pause_pressed()));
    bridge
}

type From = Box<dyn std::io::Read + Send>;
type To = Box<dyn std::io::Write + Send>;

/// This program's standard input and output, which are the app's, and no longer its own: nothing it starts has them, and nothing it
/// prints goes there.
#[cfg(windows)]
fn standard() -> anyhow::Result<(From, To)> {
    use std::os::windows::io::FromRawHandle;
    use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};
    use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    let take = |which| -> anyhow::Result<std::fs::File> {
        // SAFETY: the handle is this process's own, and taken out of its place before anything else can have it.
        unsafe {
            let handle = GetStdHandle(which)?;
            anyhow::ensure!(!handle.is_invalid() && !handle.0.is_null(), "the app starts this program"); // i18n: not shown (a program's end)
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))?;
            SetStdHandle(which, HANDLE::default())?;
            Ok(std::fs::File::from_raw_handle(handle.0))
        }
    };
    Ok((Box::new(take(STD_INPUT_HANDLE)?), Box::new(take(STD_OUTPUT_HANDLE)?)))
}

#[cfg(unix)]
fn standard() -> anyhow::Result<(From, To)> {
    use std::os::fd::FromRawFd;
    let null = std::fs::OpenOptions::new().read(true).write(true).open("/dev/null")?;
    let take = |fd: i32| -> anyhow::Result<std::fs::File> {
        use std::os::fd::AsRawFd;
        // SAFETY: a copy of a descriptor of this process's, closed in what it starts; what is put in its place is /dev/null.
        unsafe {
            let copy = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
            anyhow::ensure!(copy >= 0 && libc::dup2(null.as_raw_fd(), fd) >= 0, "the app starts this program"); // i18n: not shown (a program's end)
            Ok(std::fs::File::from_raw_fd(copy))
        }
    };
    Ok((Box::new(take(0)?), Box::new(take(1)?)))
}

/// As the app starts it (no argument), or one of its helpers: a window's picture, what releases input if it dies, its lab.
pub fn run(args: &[String]) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        None => serve(),
        Some("--bridge-shot") => super::capture::run(&args[1..]),
        Some("--bridge-guard") => super::guard::run(),
        Some("--bridge-lab") => super::lab::run(&args[1..]),
        Some(other) => anyhow::bail!("{other}: that is nothing of this program's"), // i18n: not shown (a command line's answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::person::Heard;
    use orbiters_addon::host::fake::Fake;

    /// verify4-r24, Major 3: the pause key of the bridge the app starts is the app's own Pause: the host is told of each press, and
    /// what it says is what holds.
    #[test]
    fn the_pause_key_reaches_the_host() {
        let dir = std::env::temp_dir().join(format!("orbiters-bridge-service-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = Arc::new(Fake::default());
        let host: Arc<dyn Host> = fake.clone();
        let bridge = wired(crate::lab::LabGame::new(&dir, None), None, &host);
        bridge.heard(Heard::Hotkey);
        assert_eq!((fake.asked.lock().unwrap().as_slice(), *fake.held.lock().unwrap()), (["pause_pressed".to_string()].as_slice(), true));
        assert!(bridge.presence.lock().unwrap().held());
        bridge.heard(Heard::Hotkey);
        assert_eq!((fake.asked.lock().unwrap().len(), *fake.held.lock().unwrap(), bridge.presence.lock().unwrap().held()), (2, false, false));
        let _ = std::fs::remove_dir_all(dir);
    }
}
