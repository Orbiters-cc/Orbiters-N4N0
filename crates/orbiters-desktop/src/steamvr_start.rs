//! Passive admission is only a load-reduction hint. Background Init is the authoritative,
//! non-launching usability check. No log file is required or read.
use orbiters_core::locks::*;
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
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().without_tasks());
    system.processes().values().find(|p| p.name().eq_ignore_ascii_case(SERVER)).map(|p| (p.pid().as_u32(), p.start_time()))
}

/// Calls `begins` as a SteamVR begins, from Windows' own word: its server writes `openvrpaths.vrpath` as the first thing it does (50 ms after the
/// first line of its log, 2026-12-30), in a folder that is quiet otherwise. One sleeping thread for as long as the process runs. It may come for
/// another change there: whoever is told looks for the server. False where there is no such word (no SteamVR here, another system).
pub fn on_begin(name: &str, begins: impl Fn() + Send + 'static) -> bool {
    let folder = cfg!(windows).then(|| std::env::var_os("LOCALAPPDATA")).flatten().map(|base| std::path::PathBuf::from(base).join("openvr"));
    // (Without it the folder above would be followed until it is made, and that one is everybody's.)
    folder.filter(|f| f.join("openvrpaths.vrpath").is_file()).is_some_and(|f| orbiters_core::folder_watch::watch(name, vec![f], begins))
}

/// The person's SteamVR: the one that runs, or the one that begins `within` this.
pub fn arrives(within: Duration) -> Option<Session> {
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
        if left.is_zero() {
            return None;
        }
        // (`tell` is held here: without Windows' word it is looked for at this pace alone.)
        let _ = told.recv_timeout(left.min(LOOKS_EVERY));
    }
}

/// While SteamVR is waited for and Windows has said nothing.
const LOOKS_EVERY: Duration = Duration::from_secs(2);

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
