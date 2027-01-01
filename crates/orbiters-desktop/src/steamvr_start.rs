//! Passive admission is only a load-reduction hint. Background Init is the authoritative,
//! non-launching usability check. No log file is required or read.
use orbiters_core::locks::*;
use orbiters_core::app_log::OrLog as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Session = (u32, u64);
/// Every live server is tried after this age, without requiring any optional hint.
const MAX_STARTUP_WAIT_SECS: u64 = 2;
static WAITING: Mutex<Option<(Session, bool)>> = Mutex::new(None);

fn admitted(server: Session, now: u64) -> bool {
    // Presence is not health. Background Init is the actual usability handshake.
    // No optional log/compositor hint can prevent or reset this short bound.
    now.saturating_sub(server.1) >= MAX_STARTUP_WAIT_SECS
}

/// SteamVR's server, as the system lists it.
const SERVER: &str = if cfg!(target_os = "linux") { "vrserver" } else { "vrserver.exe" };

/// PID plus creation time avoids treating a reused PID as the previous runtime.
pub fn current_session() -> Option<Session> {
    crate::perf::running::programs().into_iter().find(|p| p.is_one_of(&[SERVER])).map(|p| (p.pid, p.started))
}

/// Calls `begins` as a SteamVR begins, from Windows' own word: its server writes `openvrpaths.vrpath` as the first thing it does (50 ms after the
/// first line of its log, 2026-12-30), in a folder that is quiet otherwise. One sleeping thread for as long as the process runs. It may come for
/// another change there: whoever is told looks for the server. False where there is no such word (no SteamVR here, another system).
pub fn on_begin(name: &str, begins: impl Fn() + Send + 'static) -> bool {
    let folder = cfg!(windows).then(|| std::env::var_os("LOCALAPPDATA")).flatten().map(|base| std::path::PathBuf::from(base).join("openvr"));
    // (Without it the folder above would be followed until it is made, and that one is everybody's.)
    folder.filter(|f| f.join("openvrpaths.vrpath").is_file()).is_some_and(|f| orbiters_core::folder_watch::watch(name, vec![f], begins))
}

static QUITS: AtomicBool = AtomicBool::new(false);

/// Whether the app was heard to quit ([`hear_quit`]).
pub fn app_quits() -> bool {
    QUITS.load(Ordering::Relaxed)
}

/// An overlay without a link to the service yet hears on its input that the app quits, and is gone in any case once the time to leave is over.
pub fn hear_quit() {
    hears(std::io::stdin(), || {
        QUITS.store(true, Ordering::Relaxed);
        crate::ipc::overlay_leaves_from_now();
    });
}

/// `quits`, as soon as `input` says so, on a thread that listens once this returns: what is loaded next (a graphics driver, SteamVR's client)
/// keeps Windows from starting one for as long as that takes, and a Quit would not be heard.
fn hears(mut input: impl std::io::Read + Send + 'static, quits: impl FnOnce() + Send + 'static) {
    let (listens, wait) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("app-quits".into()).spawn(move || {
        let _ = listens.send(());
        if quit_said(&mut input) {
            quits();
        }
    }).or_log("a thread could not be started");
    let _ = wait.recv_timeout(Duration::from_secs(1));
}

/// Returns once `input` says a word (true) or is over without one: an overlay started by hand, or beside a Mac's headset, has none.
pub(crate) fn quit_said(input: &mut impl std::io::Read) -> bool {
    input.read_exact(&mut [0]).is_ok()
}

/// The person's SteamVR: the one that runs, or the one that begins `within` this. None as soon as it `leaves`.
pub fn arrives(within: Duration, leaves: impl Fn() -> bool) -> Option<Session> {
    let until = Instant::now() + within;
    let (tell, told) = std::sync::mpsc::channel();
    if !within.is_zero() {
        let tell = tell.clone();
        on_begin("steamvr-arrives", move || drop(tell.send(())));
    }
    loop {
        if let Some(server) = current_session().filter(|_| !sandbox_runs() || sandbox_test_app()) {
            return Some(server);
        }
        let left = until.saturating_duration_since(Instant::now());
        // (`tell` is held here: without Windows' word it is looked for at this pace alone.)
        let look = Instant::now() + left.min(LOOKS_EVERY);
        while !leaves() && Instant::now() < look && told.recv_timeout(HEARS_EVERY).is_err() {}
        if left.is_zero() || leaves() {
            return None;
        }
    }
}

/// While SteamVR is waited for and Windows has said nothing.
const LOOKS_EVERY: Duration = Duration::from_secs(2);
/// The app that quits waits for this one ([`app_quits`]).
const HEARS_EVERY: Duration = Duration::from_millis(100);

/// How long until `server` may be asked ([`admitted`]).
pub fn admission(server: Session) -> Duration {
    (UNIX_EPOCH + Duration::from_secs(server.1 + MAX_STARTUP_WAIT_SECS)).duration_since(SystemTime::now()).unwrap_or_default().min(Duration::from_secs(MAX_STARTUP_WAIT_SECS))
}

pub fn ready_session() -> Option<Session> {
    let Some(server) = current_session() else {
        *WAITING.locked() = None;
        return None;
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let ready = admitted(server, now);
    let mut waiting = WAITING.locked();
    if *waiting != Some((server, ready)) {
        log_info!(
            "SteamVR {}: {}",
            server.0,
            if ready { "trying non-launching Background connection" } else { "waiting for two-second server age bound; no readiness hint required" });
        *waiting = Some((server, ready));
    }
    ready.then_some(server)
}

/// Whether the SteamVR that runs is the developer VR sandbox's (an emulated headset, which a VR session of
/// the add-on uses): its driver is the one external driver in `openvrpaths.vrpath`. The app
/// then leaves it alone, as if no SteamVR ran (no overlay, no sound devices, no SteamVR start choice): it is not the
/// person's VR, and the person goes on working beside it (nofocus, 2026-11-15).
pub fn sandbox_runs() -> bool {
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) else { return false };
    let Ok(text) = std::fs::read_to_string(base.join("openvr").join("openvrpaths.vrpath")) else { return false };
    sandbox_in_vrpath(&text, |dir| std::fs::read_to_string(dir.join("driver.vrdrivermanifest")).ok())
}

/// A build the sandbox itself started for a test (its `app` action sets `ORBITERS_VR_SANDBOX_ROOT`): the sandbox's SteamVR is
/// the one it is there to test, so it is taken as SteamVR. Since the agent's VR sessions (0e8b23ff) every app left it alone,
/// test builds included, and no overlay ever started in the sandbox (N-friend-lag, 2026-11-16). Any build profile (batch 1207:
/// what ships, the release profile, is what is proven there); the installed app never has the variable.
pub fn sandbox_test_app() -> bool {
    std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_some()
}

/// [`sandbox_runs`] on the file's text: an external driver whose manifest names `orbiters_sandbox`.
pub fn sandbox_in_vrpath(text: &str, manifest: impl Fn(&std::path::Path) -> Option<String>) -> bool {
    let Ok(paths) = serde_json::from_str::<serde_json::Value>(text) else { return false };
    paths["external_drivers"].as_array().is_some_and(|drivers| {
        drivers.iter().filter_map(|d| d.as_str()).any(|dir| {
            manifest(std::path::Path::new(dir))
                .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok())
                .is_some_and(|m| m["name"] == "orbiters_sandbox")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_sandboxs_steamvr_is_told_by_its_driver_and_the_persons_is_not() {
        // As the sandbox writes it (2026-11-15, during a session).
        let sandbox = r#"{"config":["C:\\Program Files (x86)\\Steam\\config"],"external_drivers":["C:\\Users\\Juno\\.orbiters-build\\vr-sandbox\\driver"],"runtime":["C:\\Steam\\steamapps\\common\\SteamVR"],"version":1}"#;
        let manifest = |dir: &std::path::Path| dir.to_string_lossy().replace('\\', "/").ends_with("/driver").then(|| r#"{"alwaysActivate": false, "name": "orbiters_sandbox"}"#.to_string());
        assert!(sandbox_in_vrpath(sandbox, manifest));
        let persons = r#"{"external_drivers":["C:\\Steam\\steamapps\\common\\Virtual Desktop Streamer\\OpenVR"],"runtime":["C:\\Steam"]}"#;
        let vd = |_: &std::path::Path| Some(r#"{"name": "virtualdesktop"}"#.to_string());
        assert!(!sandbox_in_vrpath(persons, vd), "the person's own drivers");
        assert!(!sandbox_in_vrpath(r#"{"runtime":["C:\\Steam"]}"#, manifest), "no external driver");
        assert!(!sandbox_in_vrpath("not json", manifest));
    }
    /// 60358: an overlay that waits for SteamVR leaves as the app quits, long before its two minutes are over.
    #[test]
    fn the_wait_for_steamvr_ends_as_the_app_quits() {
        assert!(quit_said(&mut &b"q"[..]));
        assert!(!quit_said(&mut &b""[..]), "an input that is over says nothing");
        let began = Instant::now();
        arrives(Duration::from_secs(60), || began.elapsed() > Duration::from_millis(200));
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    }
    /// 60687: a Quit is heard, and its time runs, while a library is being loaded. Windows starts no thread meanwhile.
    #[cfg(windows)]
    #[test]
    fn a_quit_is_heard_while_a_library_is_being_loaded() {
        #[link(name = "ntdll")]
        extern "system" {
            fn LdrLockLoaderLock(flags: u32, state: *mut u32, cookie: *mut usize) -> i32;
            fn LdrUnlockLoaderLock(flags: u32, cookie: usize) -> i32;
        }
        let (input, mut service) = std::io::pipe().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        hears(input, move || tx.send(()).unwrap());
        let (also, runs) = std::sync::mpsc::channel();
        let mut cookie = 0;
        // SAFETY: what a library being loaded holds, for the moment below, let go of by this same thread.
        assert_eq!(unsafe { LdrLockLoaderLock(0, std::ptr::null_mut(), &mut cookie) }, 0);
        std::io::Write::write_all(&mut service, b"q").unwrap();
        let heard = rx.recv_timeout(Duration::from_secs(2));
        let other = std::thread::Builder::new().spawn(move || also.send(())).unwrap();
        let started = runs.recv_timeout(Duration::from_millis(200));
        // SAFETY: the lock taken above.
        unsafe { LdrUnlockLoaderLock(0, cookie) };
        assert!(heard.is_ok(), "it was not heard");
        assert!(started.is_err(), "a thread started then does not run: this test holds what it is to hold");
        other.join().unwrap().unwrap();
    }
    /// Whoever sleeps for so long finds it admitted, and a clock that was put back holds nobody up.
    #[test]
    fn the_wait_for_a_young_server_ends_as_it_is_admitted() {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(admission((7, now() - 60)), Duration::ZERO);
        assert_eq!(admission((7, now() + 3600)), Duration::from_secs(MAX_STARTUP_WAIT_SECS));
        let young = (7, now());
        std::thread::sleep(admission(young));
        assert!(admitted(young, now()));
    }
    #[test]
    fn no_readiness_hint_safe_mode_missing_unreadable_rotated_logs_are_bounded() {
        // No file I/O: all absent, unreadable, rotated or differently worded logs
        // have exactly this same admission path, including no compositor at all.
        let server = (7, 100);
        assert!(!admitted(server, 101));
        assert!(admitted(server, 102));
        assert!(admitted(server, 1000));
    }
}
