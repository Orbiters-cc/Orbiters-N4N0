//! The VRChat Home started on this Mac, through Obelisk's engine, for what reads VRChat's camera: which session's frames are read and by whom, the world a capture is of, and
//! where VRChat answers on this Mac. Never another's: not one the VRChat bridge started, and not one on the network (`LauncherState::desktop_game` is the one word of it).
//!
//! The watcher shares this log with History, avatar state and the live world. Only camera frames need shared textures.

use super::Shared;
use orbiters_core::launcher::LogTrouble;
use orbiters_core::locks::*;
use orbiters_core::osc::OscService;
use orbiters_core::protocol::WorkerCommand;
use orbiters_core::vrchat_log::{LogEvent, LogWatcher, WorldState};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(test)]
use std::time::Duration;
use std::time::SystemTime;

/// The head of a log where VRChat says where it answers.
const HEAD: u64 = 4 << 20;

/// The Home launch verified against the engine's current record and the live process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Game {
    pub session: String,
    pub pid: u32,
    pub birth: (u64, u32),
    pub profile: u32,
    pub vr: bool,
}

/// What the controller keeps of it for others.
#[derive(Default)]
pub(super) struct Runtime {
    /// The engine's host folder of the game that runs.
    host: Mutex<Option<PathBuf>>,
    world: Mutex<Option<(Game, WorldState)>>,
}

/// The watchers' own: the log followed.
#[derive(Default)]
pub(super) struct OwnGame {
    game: Option<Game>,
    pub(super) logs: Option<Logs>,
    pub(super) log: Option<LogWatcher>,
    /// Where its OSCQuery service is, as its log says.
    query: Option<SocketAddr>,
}

impl OwnGame {
    /// A turn of the watchers (each second): what happened in its world since the last.
    pub(super) fn turn(&mut self, ctl: &Shared, library: &Path, tick: u64) -> Vec<LogEvent> {
        let machine = ctl.launcher_machine_now();
        let pid = ctl.view().launcher.desktop_game;
        self.logs = machine.as_mac().filter(|mac| mac.library() == library && pid.is_some())
            .and_then(|mac| logs(mac.play(), library).ok().flatten())
            .filter(|files| Some(files.game.pid) == pid);
        // History still has the list while this Mac is a companion. The live follower, OSCQuery,
        // avatar fallback, camera split and the published world all stop together.
        let live = self.logs.as_ref().filter(|files| {
            super::lan::own_osc_pid(&ctl.view()) == Some(files.game.pid) && !files.paths.is_empty()
        });
        let game = live.map(|files| files.game.clone());
        if game != self.game {
            self.game = game;
            self.query = None;
            self.log = live.map(|files| LogWatcher::new(Some(files.dir.clone())));
            *ctl.mac_game.world.locked() = None;
        }
        let Some(log) = self.log.as_mut() else { return Vec::new() };
        let Some(files) = live else { return Vec::new() };
        let events = log.poll_file(files.paths.last().expect("a live game has a log"));
        if super::lan::own_osc_pid(&ctl.view()) != Some(files.game.pid) || log.lost() {
            *ctl.mac_game.world.locked() = None;
            self.log = None;
            self.game = None;
            self.query = None;
            return Vec::new();
        }
        if log.caught_up() {
            *ctl.mac_game.world.locked() = Some((files.game.clone(), log.state.clone()));
        }
        if tick.is_multiple_of(2) && ctl.own_osc_game() {
            let file = log.state.log_file.clone();
            self.find_query(ctl, file.as_deref());
        }
        events
    }

    /// VRChat's OSCQuery service, where discovery on the network does not show it (what the engine's guest multicasts may not reach this Mac): its log names the port, and it
    /// counts once it answers there as VRChat.
    fn find_query(&mut self, ctl: &Shared, log: Option<&Path>) {
        if ctl.with_osc(|o| o.vrchat_query().is_some()).unwrap_or(true) {
            return;
        }
        if self.query.is_none() {
            let Some(log) = log else { return };
            self.query = head_of(log).and_then(|head| orbiters_core::vrchat_head::query_port(&head)).map(|port| SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
        }
        let Some(query) = self.query else { return };
        if orbiters_core::osc::answers_as_vrchat(query) && ctl.own_osc_game() {
            ctl.with_osc(|o: &OscService| {
                if o.vrchat_target().is_some_and(|target| target.ip().is_loopback()) {
                    o.set_vrchat_query(Some(query));
                }
            });
        }
    }
}

/// A log's first whole lines.
fn head_of(log: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(log).ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    head.truncate(head.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1));
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// The one list used by the live follower, account and both histories. Ordered oldest first.
pub(super) struct Logs {
    pub game: Game,
    pub dir: PathBuf,
    pub paths: Vec<PathBuf>,
}

fn log_dir(library: &Path) -> PathBuf {
    orbiters_core::obelisk::vrchat_log_dir(library)
}

pub(super) fn log_problem(play: &super::obelisk_cli::Play, library: &Path) -> Option<LogTrouble> {
    match logs(play, library) {
        Ok(None) => None,
        Err(trouble) => Some(trouble),
        Ok(Some(files)) => {
            let at = files.paths.last().and_then(|p| p.metadata().ok()?.modified().ok());
            at.is_none_or(|t| t.elapsed().is_ok_and(|age| age > super::launcher::LOG_STILL)).then_some(LogTrouble::NotWritten)
        }
    }
}

/// The engine runs one game at a time. Verify the slot and the current process on both sides
/// of the scan, and match the actual launch arguments in each file, including after rotation.
/// An earlier file that was merely touched, a link or an incomplete header cannot qualify.
pub(super) fn logs(play: &super::obelisk_cli::Play, library: &Path) -> Result<Option<Logs>, LogTrouble> {
    let Some(game) = play.home_game(library) else { return Ok(None) };
    let Some(args) = orbiters_core::mac_process::started_with(game.pid, game.birth)
        .and_then(|(command, _)| super::incident::game_arguments(&command))
        .filter(|args| orbiters_core::vrchat_launch::profile_told(args) == Some(game.profile))
    else { return Ok(None) };
    let from = super::incident::born_at(game.birth);
    let until = SystemTime::now();
    let dir = log_dir(library);
    let mut paths = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => LogTrouble::NoFolder,
        _ => LogTrouble::Denied(dir.display().to_string()),
    })?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("output_log_") || !name.ends_with(".txt") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || !meta.created().is_ok_and(|at| (from..=until).contains(&at)) {
            continue;
        }
        let file = std::fs::File::open(entry.path()).map_err(|_| LogTrouble::Denied(entry.path().display().to_string()))?;
        if super::incident::begins_with(&file, &args) {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok((play.home_game(library).as_ref() == Some(&game)).then_some(Logs { game, dir, paths }))
}

/// Background readers and the window may be in a different process than the launcher.
pub(crate) fn personal_logs() -> Vec<PathBuf> {
    if orbiters_core::paths::others_folders_in_roots().is_some() {
        return Vec::new();
    }
    let library = orbiters_core::obelisk::library(&orbiters_core::obelisk::home());
    logs(&super::obelisk_cli::Play::installed(), &library).ok().flatten().map(|l| l.paths).unwrap_or_default()
}

fn camera_host(pid: u32) -> PathBuf {
    #[cfg(not(test))]
    let temp = orbiters_core::obelisk::user_tmp();
    #[cfg(test)]
    let temp = crate::pages::test_root();
    orbiters_core::obelisk::host_folder(&temp, pid)
}

impl super::Controller {
    /// The person's own VRChat runs on this Mac, on an engine that gives its camera: with one from before nothing here is done, and everything is as it was.
    pub(crate) fn own_game(&self) -> bool {
        self.own_pid().is_some()
    }

    fn own_pid(&self) -> Option<u32> {
        let snapshot = self.snapshot.locked();
        snapshot.launcher.desktop_game.filter(|_| snapshot.launcher.camera)
    }

    pub(super) fn forget_mac_world(&self) {
        *self.mac_game.world.locked() = None;
        self.update_if(|s| {
            let changed = *s.vrchat.world != WorldState::default();
            if changed {
                s.vrchat.world.set(WorldState::default());
            }
            changed
        });
    }

    /// The world the game of this Mac is in.
    pub(super) fn mac_world(&self) -> WorldState {
        let Some(pid) = super::lan::own_osc_pid(&self.view()) else { return WorldState::default() };
        let machine = self.launcher_machine_now();
        let current = machine.as_mac().and_then(|mac| mac.play().home_game(mac.library()));
        self.mac_game.world.locked().as_ref()
            .filter(|(game, _)| game.pid == pid && Some(game) == current.as_ref())
            .map(|(_, world)| world.clone()).unwrap_or_default()
    }

    /// Whose frames are read from now on, here and in the capture worker: the running game's, told at each change.
    pub(super) fn follow_camera_host(self: &Shared) {
        let game = self.own_pid();
        let host = game.map(camera_host).filter(|h| h.is_dir());
        {
            let mut held = self.mac_game.host.locked();
            if *held == host {
                return;
            }
            held.clone_from(&host);
        }
        orbiters_spout::set_session(host.as_deref().map(orbiters_spout::Session::of));
        let _ = self.send_if_running(&WorkerCommand::Host { folder: host });
    }

    pub(super) fn camera_session(&self, pid: u32) -> Option<orbiters_spout::Session> {
        let host = camera_host(pid);
        let session = orbiters_spout::session()?;
        (self.mac_game.host.locked().as_ref() == Some(&host) && session == orbiters_spout::Session::of(&host) && session.shared.is_dir()).then_some(session)
    }

    #[cfg(test)]
    pub(super) fn test_camera_host(self: &Shared, pid: u32) -> std::path::PathBuf {
        use std::os::unix::fs::DirBuilderExt;
        let shared = camera_host(pid).join("shared");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&shared).unwrap();
        self.update(|snap| {
            snap.launcher.desktop_game = Some(pid);
            snap.launcher.camera = true;
        });
        self.follow_camera_host();
        shared
    }

    /// What a worker that just started is told first.
    pub(super) fn worker_host(&self) -> WorkerCommand {
        WorkerCommand::Host { folder: self.mac_game.host.locked().clone() }
    }
}

#[cfg(test)]
pub(super) struct Fixture {
    child: std::process::Child,
    pub machine: Arc<super::launcher::MacMachine>,
    pub dir: PathBuf,
    pub profile: u32,
}

#[cfg(test)]
impl Fixture {
    /// A process with a real kernel birth and a stand-in command line. It only waits on a pipe.
    pub fn start(ctl: &Shared, root: &Path, profile: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let machine = Arc::new(super::launcher::MacMachine::in_folder(root));
        let library = machine.library();
        use std::io::Read;
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "printf X; read stop", "obelisk-linux-engine", "--", "/opt/game/test", &format!("--profile={profile}")])
            .stdout(std::process::Stdio::piped()).stdin(std::process::Stdio::piped()).spawn().unwrap();
        // Wait until the kernel has installed the child's command line.
        child.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
        let pid = child.id();
        let birth = orbiters_core::mac_process::born(pid).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let sessions = orbiters_core::obelisk::sessions_dir(library);
        std::fs::create_dir_all(&sessions).unwrap();
        let write = |path: PathBuf, json: serde_json::Value| {
            std::fs::write(&path, json.to_string()).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        write(sessions.join(orbiters_core::obelisk::POINTER), serde_json::json!({"version": 2, "id": id}));
        write(sessions.join(format!("{id}.v2.json")), serde_json::json!({
            "version": 2, "id": id, "phase": "Running", "store": {"app_id": 438100},
            "game": {"pid": pid, "birth_seconds": birth.0, "birth_microseconds": birth.1},
        }));
        write(root.join("gate.lock"), serde_json::json!({
            "boot": super::obelisk_cli::boot_clock().boot, "session": id,
            "home": {"pid": pid, "birth": birth, "profile": profile}
        }));
        let dir = log_dir(library);
        ctl.launcher_machine(machine.clone());
        ctl.update(|snap| snap.launcher.desktop_game = Some(pid));
        Self { child, machine, dir, profile }
    }

    pub fn write(&self, name: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(&self.dir).unwrap();
        let path = self.dir.join(name);
        let header = format!("Launching with args: 2\nx Arg: VRChat.exe\nx Arg: --profile={}\n", self.profile);
        std::fs::write(&path, header + body).unwrap();
        path
    }
}

#[cfg(test)]
impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VRChat's OSCQuery service found by its log where the network shows none, only once it answers as VRChat; then what its camera and the avatar say is read from there, and
    /// what it sends arrives on the loopback service, as beside a PC's VRChat.
    #[test]
    fn vrchat_is_found_by_its_log_and_heard_on_the_loopback() {
        use std::io::{Read, Write};
        let mut settings = orbiters_core::settings::Settings::default();
        settings.osc.enabled = true;
        // (a game's own input port: nothing is ever sent to the real one's)
        let game = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        game.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        settings.osc.vrchat_port = game.local_addr().unwrap().port();
        let ctl = crate::controller::Controller::new(settings);
        ctl.update(|s| s.launcher.desktop_game = Some(std::process::id()));
        ctl.start_osc_with(false);
        let port = game.local_addr().unwrap().port();
        let http = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let query = http.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in http.incoming().take(40).flatten() {
                let mut stream = stream;
                let mut asked = [0u8; 1024];
                let n = stream.read(&mut asked).unwrap_or(0);
                let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
                let body = if asked.contains("HOST_INFO") {
                    format!(r#"{{"NAME":"VRChat-Client-ABCDEF","OSC_IP":"127.0.0.1","OSC_PORT":{port},"OSC_TRANSPORT":"UDP"}}"#)
                } else {
                    r#"{"FULL_PATH":"/","CONTENTS":{"usercamera":{"FULL_PATH":"/usercamera","CONTENTS":{"Mode":{"FULL_PATH":"/usercamera/Mode","TYPE":"i","ACCESS":3,"VALUE":[2]}}}}}"#.to_string()
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let file = crate::pages::test_root().join("orbiters-mac-query.txt");
        std::fs::write(&file, "2026.11.25 17:00:00 Debug      -  Advertising Service VRChat-Client-ABCDEF of type OSC on 9000\n").unwrap();
        let mut own = OwnGame::default();
        own.find_query(&ctl, Some(&file));
        assert_eq!(ctl.with_osc(|o| o.vrchat_query()).flatten(), None, "its log does not say yet");
        std::fs::write(&file, format!("2026.11.25 17:00:00 Debug      -  Advertising Service VRChat-Client-ABCDEF of type OSCQuery on {}\n", query.port())).unwrap();
        own.find_query(&ctl, Some(&file));
        assert_eq!(ctl.with_osc(|o| o.vrchat_query()).flatten(), Some(query));
        assert!(ctl.camera_values().iter().any(|(p, v)| p == "/usercamera/Mode" && *v == orbiters_core::osc::OscValue::Int(2)), "{:?}", ctl.camera_values());
        // The game speaks, and is spoken to.
        let to = ctl.with_osc(|o| o.local_osc_addr()).unwrap();
        let packet = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage { addr: "/usercamera/Mode".into(), args: vec![rosc::OscType::Int(2)] })).unwrap();
        game.send_to(&packet, to).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while ctl.view().camera_open_said != Some(true) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.view().camera_open_said, Some(true));
        ctl.with_osc(|o| o.send("/usercamera/Streaming", vec![rosc::OscType::Bool(true)])).unwrap().unwrap();
        let mut heard = [0u8; 256];
        loop {
            let n = game.recv(&mut heard).unwrap();
            let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&heard[..n]) else { continue };
            if m.addr == "/usercamera/Streaming" {
                assert_eq!(m.args, [rosc::OscType::Bool(true)]);
                break;
            }
        }
        ctl.update(|s| s.settings.osc.remote.typed = Some(Ipv4Addr::new(192, 168, 0, 9)));
        assert!(ctl.with_osc(|_| ()).is_none(), "the old loopback is unusable immediately");
        let _ = std::fs::remove_file(&file);
    }

    /// With an engine from before, nothing of this is done: the network's VRChat is the one talked with, as it was.
    #[test]
    fn an_engine_from_before_changes_nothing() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        assert!(!ctl.own_game());
        ctl.update(|s| s.launcher.desktop_game = Some(std::process::id()));
        assert!(!ctl.own_game(), "0.1.14");
        ctl.update(|s| s.launcher.camera = true);
        assert!(ctl.own_game());
        ctl.update(|s| s.launcher.desktop_game = None);
        assert!(!ctl.own_game(), "it ended");
    }

    /// The log followed is the running game's: never one left by an earlier run, whatever its date of writing.
    #[test]
    fn only_a_log_of_the_running_game_is_followed() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let root = crate::pages::test_root().join("home-logs");
        let before = Fixture::start(&ctl, &root, 1);
        let old = before.write("output_log_2026-11-25_12-00-00.txt", "Old");
        drop(before);
        let run = Fixture::start(&ctl, &root, 1);
        let library = run.machine.library();
        let mut own = OwnGame::default();
        assert!(own.turn(&ctl, library, 1).is_empty());
        assert!(own.log.is_none(), "earlier launch of the same profile");
        let mine = run.write("output_log_2026-11-25_10-00-00.txt", "");
        let next = run.write("output_log_2026-11-25_11-00-00.txt", "");
        std::os::unix::fs::symlink(old, run.dir.join("output_log_2026-11-25_13-00-00.txt")).unwrap();
        own.turn(&ctl, library, 3);
        assert_eq!(own.logs.as_ref().unwrap().paths, [mine, next.clone()]);
        assert_eq!(own.log.as_ref().unwrap().state.log_file, Some(next));
        std::fs::write(root.join("gate.lock"), "{}").unwrap();
        assert!(ctl.mac_world().log_file.is_none(), "captures recheck between watcher turns");
        own.turn(&ctl, library, 5);
        assert!(own.log.is_none() && own.logs.is_none(), "unknown is never the newest file");
    }

    #[test]
    fn mac_home_log_feeds_history_without_camera_sharing() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let root = crate::pages::test_root().join("home-log-without-camera");
        let run = Fixture::start(&ctl, &root, 2);
        let library = run.machine.library();
        let name = "output_log_2026-11-25_10-00-00.txt";
        run.write(name, concat!(
            "2026.11.25 17:00:00 Debug      -  [Behaviour] Joining wrld_00000000-0000-4000-8000-000000000001:12345\n",
            "2026.11.25 17:00:00 Debug      -  [Behaviour] Entering Room: Island\n",
            "2026.11.25 17:00:01 Debug      -  [Behaviour] Joining or Creating Room: Island\n",
        ));
        let mut own = OwnGame::default();
        let events = own.turn(&ctl, library, 1);
        assert_eq!(ctl.mac_world().world_name.as_deref(), Some("Island"));
        let (file, from, to) = own.log.as_ref().unwrap().last_read().unwrap();
        let mut visits = orbiters_core::visited::History::default();
        let files = own.logs.as_ref().unwrap();
        visits.follow(file, from, to, &events);
        assert!(visits.read_log_files(&files.paths, Some((file, to))));
        assert_eq!(visits.runs[0].joins.len(), 1);
        ctl.update(|s| s.launcher.desktop_game = None);
        own.turn(&ctl, library, 3);
        assert_eq!(ctl.mac_world().world_name, None);
    }
}

#[test]
fn review_typed_peer_ignores_local_avatar_events() {
    let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
    let root = crate::pages::test_root().join("remote-should-win");
    let run = Fixture::start(&ctl, &root, 2);
    let library = run.machine.library();
    let name = "output_log_2026-11-25_10-00-00.txt";
    run.write(name, concat!(
        "2026.11.25 17:00:00 Debug      -  [Behaviour] Joining wrld_00000000-0000-4000-8000-000000000001:12345\n",
        "2026.11.25 17:00:00 Debug      -  [Behaviour] Entering Room: Local\n",
        "2026.11.25 17:00:01 Debug      -  [Behaviour] Joining or Creating Room: Local\n",
        "2026.11.25 17:00:02 Debug      -  Loading Avatar Data:avtr_00000000-0000-4000-8000-000000000002\n",
    ));
    let mut own = OwnGame::default();
    assert!(!own.turn(&ctl, library, 1).is_empty());
    assert_eq!(ctl.mac_world().world_name.as_deref(), Some("Local"));
    ctl.update(|s| s.settings.osc.remote.typed = Some(Ipv4Addr::new(192, 168, 0, 9)));
    assert_eq!(ctl.mac_world().world_name, None);
    assert!(!ctl.own_osc_game());
    let events = own.turn(&ctl, library, 2);
    assert!(events.is_empty());
    assert!(own.log.is_none());
    assert!(own.logs.is_some(), "the local game can still supply History");
    assert_eq!(ctl.mac_world().local_avatar_id, None);
    ctl.update(|s| s.settings.osc.remote.typed = None);
    own.turn(&ctl, library, 3);
    assert_eq!(ctl.mac_world().world_name.as_deref(), Some("Local"));
}

#[test]
fn the_engine_log_directory_has_no_other_personal_reader() {
    // The bridge's private host follows only its own launch link. Everything personal uses the same list.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut readers = Vec::new();
    for (name, source) in orbiters_core::source::named(&src) {
        if source.contains("vrchat_log_dir") {
            for token in orbiters_core::source::tokens(&source) {
                if &source[token.at] == "vrchat_log_dir" {
                    readers.push(name.clone());
                }
            }
        }
    }
    // Count both the engine path and the generic path (which falls back to the engine on a Mac).
    // The remaining paths are platform-specific, the add-on, or checks for the folder itself.
    readers.sort();
    assert_eq!(readers, [
        "controller/addon_host/games.rs", "controller/addon_host/mod.rs",
        "controller/launcher/machine.rs", "controller/launcher/machine.rs",
        "controller/mac_game.rs", "controller/other_tools.rs", "controller/social.rs", "controller/travel.rs",
        "controller/videos.rs", "controller/vrchat_cache.rs",
        "controller/watchers.rs", "controller/watchers.rs", "controller/watchers.rs",
        "pages/sharing.rs", "state.rs",
        // Where Windows' VRCVideoCacher lies beside the logs, never the logs themselves.
        "vr_tool_uninstall.rs",
    ]);
}

#[test]
fn the_next_profile_never_supplies_the_previous_profiles_account() {
    let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
    let root = crate::pages::test_root().join("home-log-profiles");
    let mut own = OwnGame::default();
    let first = Fixture::start(&ctl, &root, 1);
    let account = |id: u32| format!("2026.11.23 18:30:02 Debug      -  [Authentication - x] post login checks for Player {id} (usr_00000000-0000-4000-8000-{id:012})\n");
    let mut user = super::incident::PersonalAccount::default();
    let mut read = |files: &Logs| {
        let latest = std::fs::File::open(files.paths.last().unwrap()).unwrap();
        user.poll(files, &latest).and_then(|s| s.name()).map(str::to_owned)
    };
    first.write("output_log_2026-11-23_18-30-00.txt", &account(1));
    own.turn(&ctl, first.machine.library(), 1);
    let old = own.logs.take().unwrap();
    assert_eq!(read(&old).as_deref(), Some("Player 1"));
    first.write("output_log_2026-11-23_18-45-00.txt", "a rotation without a second sign-in\n");
    own.turn(&ctl, first.machine.library(), 2);
    let rotated = own.logs.as_ref().unwrap();
    assert_eq!(rotated.paths.len(), 2);
    assert_eq!(read(rotated), None, "no offer until caught up");
    assert_eq!(read(rotated).as_deref(), Some("Player 1"));
    drop(first);
    let second = Fixture::start(&ctl, &root, 2);
    let next = second.write("output_log_2026-11-23_19-30-00.txt", "");
    ctl.update(|s| s.launcher.desktop_game = Some(old.game.pid));
    own.turn(&ctl, second.machine.library(), 2);
    assert!(own.logs.is_none() && own.log.is_none(), "old snapshot with the new engine session");
    ctl.update(|s| s.launcher.desktop_game = Some(second.child.id()));
    own.turn(&ctl, second.machine.library(), 3);
    let files = own.logs.as_ref().unwrap();
    assert_eq!(files.paths.len(), 1);
    assert_eq!(read(files), None, "a different profile never inherits a login");
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(next).unwrap().write_all(account(2).as_bytes()).unwrap();
    assert_eq!(read(files).as_deref(), Some("Player 2"));
}
