//! The bridge's side sessions for real (bridge/sessions.rs): a VRChat in a profile of its own, beside the person's, which
//! the app starts and finds for the bridge ([`Host::start_game`]): its process, its log, its place and its account are as the
//! app says them. [`SideGame`] has what it does in it: input sent to its own OSC port, what its VRChat says heard on the other,
//! its window. A picture borrows the app's camera for the recording, which the app does whole ([`Host::start_capture`]).

use super::game::{CaptureSeen, Failure, Find, Game, GameWindow, LaunchPlan, Opener, OscArg, PictureFiles, Seen, Shot, WorldPage};
use super::input::Input;
use super::real_game::{osc_failure, picture_failure, start_failure, RealGame, POSE};
use super::sessions::{self, Eac};
use super::win;
use crate::addon::host::{GameHandle, GameSeen, Host, Refusal, Seat, Start, State, To};
use orbiters_booster::vrchat;
use orbiters_core::osc::{Latest, OscValue};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// How much earlier than the launch a launcher's log may say it was written (clock steps between the call and the file system).
const LOG_CREATED_SLACK: Duration = Duration::from_millis(250);

fn is_launcher(name: &str) -> bool {
    matches!(name, "start_protected_game.exe" | "launch.exe")
}

fn launcher_runs() -> bool {
    vrchat::processes().iter().any(|(_, name, _)| is_launcher(name))
}

/// A service's state from a short-lived `sc.exe queryex`, which is given 5 s and then ended: a hung query would hold a handle
/// of the service, and a service marked for deletion is deleted only once every handle of it is closed.
fn sc_state(service: &str) -> String {
    let mut command = std::process::Command::new("sc.exe");
    command.args(["queryex", service]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let Ok(mut child) = command.spawn() else { return "UNKNOWN".into() };
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return "UNKNOWN".into();
            }
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        use std::io::Read;
        let _ = stdout.read_to_string(&mut out);
    }
    sessions::service_state(&out)
}

/// Easy Anti-Cheat's launcher logs (`%APPDATA%\EasyAntiCheat\<product>\<deployment>\anticheatlauncher.log`), rewritten at
/// each launch.
fn launcher_logs() -> Vec<PathBuf> {
    let Some(root) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("EasyAntiCheat")) else { return Vec::new() };
    let dirs = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    dirs(&root).iter().flat_map(|product| dirs(product)).map(|d| d.join("anticheatlauncher.log")).filter(|p| p.is_file()).collect()
}

/// What the bridge asks of the computer for its sessions.
pub(crate) struct RealOpener {
    host: Arc<dyn Host>,
    exe: PathBuf,
    games: Mutex<HashMap<String, Arc<SideGame>>>,
}

impl RealOpener {
    pub(crate) fn new(host: Arc<dyn Host>, exe: PathBuf) -> Self {
        Self { host, exe, games: Mutex::default() }
    }

    /// The bridge asks for a profile's game only while no session of it lives: a game still here on these ports is a start
    /// that failed or was left (2026-11-15 07:13: its OSC listener kept 9011 until the app restarted). It goes, its port freed.
    fn drop_stale(&self, osc: (u16, u16)) {
        let stale: Vec<String> = self.games.lock().unwrap().iter().filter(|(_, g)| g.osc == osc).map(|(id, _)| id.clone()).collect();
        for id in stale {
            self.forget(&id);
        }
    }
}

impl Opener for RealOpener {
    fn side(&self, session: &str, profile: u32, osc: (u16, u16)) -> Result<Arc<dyn Game>, Failure> {
        self.drop_stale(osc);
        let game = SideGame::new(self.host.clone(), self.exe.clone(), profile, osc)?;
        self.games.lock().unwrap().insert(session.to_string(), game.clone());
        Ok(game)
    }

    fn forget(&self, session: &str) {
        let game = self.games.lock().unwrap().remove(session);
        if let Some(game) = game {
            game.stop.store(true, Ordering::Relaxed);
            game.let_go();
            // Its OSC port is free once this returns (the listener looks at `stop` every 250 ms).
            if let Some(listener) = game.listener.lock().unwrap().take() {
                let _ = listener.join();
            }
        }
    }

    fn rename(&self, from: &str, to: &str) {
        let game = self.games.lock().unwrap().remove(from);
        if let Some(game) = game {
            self.games.lock().unwrap().insert(to.to_string(), game);
        }
    }

    fn vrchat_pids(&self) -> Vec<u32> {
        vrchat::pids()
    }

    fn others_profiles(&self) -> Vec<u32> {
        let Some(dir) = orbiters_core::paths::vrchat_log_dir() else { return Vec::new() };
        // Those of the bridge's own games are not others': their command lines have the ports only the app's start passes.
        let own: Vec<(u16, u16)> = self.games.lock().unwrap().values().filter(|g| g.handle().is_some()).map(|g| g.osc).collect();
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        // Logs written to in the last three minutes: the VRChats running (VRChat writes several lines a minute).
        entries
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("output_log_"))
            .filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d < Duration::from_secs(180))))
            // A VRChat that quit dates its log as it ends: the session's own last one, closed a moment ago, is nobody running
            // (2026-11-15 07:13: open_session answered profile_in_use for it).
            .filter(|e| !sessions::log_says_quit(&sessions::read_tail(&e.path(), 4096)))
            .filter_map(|e| sessions::complete_args(&sessions::read_head(&e.path(), 64 * 1024)))
            .filter(|args| !own.iter().any(|(osc_in, osc_out)| args.contains(&sessions::osc_arg(*osc_in, *osc_out))))
            .map(|args| args.iter().find_map(|a| a.strip_prefix("--profile=").and_then(|p| p.parse().ok())).unwrap_or(0))
            .collect()
    }

    fn eac(&self) -> Eac {
        Eac {
            service: sc_state("EasyAntiCheat_EOS"),
            driver: sc_state("EasyAntiCheat_EOSSys"),
            vrchat_runs: !vrchat::pids().is_empty(),
            launcher_runs: launcher_runs(),
            delete_pending: win::service_delete_pending("EasyAntiCheat_EOSSys"),
        }
    }

    fn launcher_outcome(&self, since: SystemTime) -> Option<(i64, String)> {
        launcher_logs()
            .into_iter()
            .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t + LOG_CREATED_SLACK >= since))
            .find_map(|p| sessions::launcher_outcome(&sessions::read_tail(&p, 16 * 1024)))
    }

    fn end_launcher(&self, osc: (u16, u16)) -> usize {
        let arg = sessions::osc_arg(osc.0, osc.1);
        // Only VRChat's launchers are opened to read their command lines (never VRChat itself, nor any other process).
        let launchers: Vec<sysinfo::Pid> = vrchat::processes().into_iter().filter(|(_, name, _)| is_launcher(name)).map(|(pid, _, _)| sysinfo::Pid::from_u32(pid)).collect();
        if launchers.is_empty() {
            return 0;
        }
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&launchers),
            true,
            sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always),
        );
        // Only a launcher of this session's own start: its command line carries this session's `--osc` (2026-11-15 07:13: the
        // hung start_protected_game.exe's did).
        system
            .processes()
            .values()
            .filter(|p| is_launcher(&p.name().to_string_lossy().to_lowercase()))
            .filter(|p| p.cmd().iter().any(|a| a.to_string_lossy().contains(&arg)))
            .filter(|p| p.kill())
            .count()
    }

    fn memory_free(&self) -> Option<u64> {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        Some(system.available_memory())
    }

    fn limit(&self) -> usize {
        match self.host.state().limits.sessions {
            0 => sessions::DEFAULT_LIMIT,
            set => usize::from(set).clamp(1, sessions::MOST),
        }
    }

    fn foreground_pid(&self) -> Option<u32> {
        win::foreground_pid()
    }

    fn vr_rig(&self, session: &str) -> Option<Arc<dyn super::vr::VrRig>> {
        let set = self.host.state().limits.vr_sandbox;
        let root = super::vr::sandbox_root(&set)?;
        Some(Arc::new(super::vr::SandboxRig::new(root, session)))
    }

    fn vrchats(&self) -> serde_json::Value {
        let sides: Vec<(GameHandle, String)> = self.games.lock().unwrap().iter().filter_map(|(id, g)| Some((g.handle()?, id.clone()))).collect();
        vrchats_json(&self.host.state(), &sides)
    }

    fn left_by_bridge(&self) -> Vec<u32> {
        self.host.state().left
    }
}

/// The VRChats on this computer, for an agent (`list_sessions`, `get_state`): its own sessions', and of the others only that
/// they run.
fn vrchats_json(state: &State, sides: &[(GameHandle, String)]) -> serde_json::Value {
    let own = state.games.iter().flatten().map(|r| {
        let session = sides.iter().find(|(s, _)| *s == r.mine).map_or("main", |(_, id)| id.as_str());
        serde_json::json!({
            "profile": r.profile,
            "mode": r.desktop.map(|d| if d { "desktop" } else { "vr" }),
            "camera_open": r.camera,
            "driven_by": format!("session {session}"),
            "pictures_taken_here": r.target,
            "chosen_by_person": r.chosen,
        })
    });
    let others = state.others.iter().map(|_| serde_json::json!({ "driven_by": "the person" })); // i18n: not shown (an AI client reads it)
    let left = state.left.iter().map(|_| serde_json::json!({ "driven_by": "nobody: the bridge started it for a session that is gone" })); // i18n: not shown (an AI client reads it)
    serde_json::Value::Array(own.chain(others).chain(left).collect())
}

pub(crate) struct SideGame {
    inner: RealGame,
    profile: u32,
    osc: (u16, u16),
    host: Arc<dyn Host>,
    sender: UdpSocket,
    /// What its VRChat sent to its out port.
    values: Arc<Mutex<Latest>>,
    stop: Arc<AtomicBool>,
    /// The thread listening on its out port: joined when the session goes, so the port is free again.
    listener: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Its VRChat, as the app started it.
    game: Mutex<Option<GameHandle>>,
    /// The account of its profile, as its VRChat last said: kept between its starts.
    account: Mutex<Option<(String, String)>>,
}

impl SideGame {
    fn new(host: Arc<dyn Host>, exe: PathBuf, profile: u32, osc: (u16, u16)) -> Result<Arc<Self>, Failure> {
        let listener = UdpSocket::bind(("127.0.0.1", osc.1)).map_err(|e| {
            Failure::new(
                "port_taken",
                format!("This profile's OSC port {} is taken on this computer ({e}): another program listens there.", osc.1), // i18n: not shown (an AI client reads it)
                "Use another profile, or tell the person which program holds the port.", // i18n: not shown (an AI client reads it)
            )
        })?;
        listener.set_read_timeout(Some(Duration::from_millis(250))).ok();
        let sender = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| Failure::new("osc_failed", format!("No OSC socket: {e}"), "Tell the person."))?; // i18n: not shown
        let values = Arc::new(Mutex::new(Latest::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let listener = {
            let (values, stop) = (values.clone(), stop.clone());
            std::thread::Builder::new()
                .name("bridge-side-osc".into())
                .spawn(move || {
                    let mut buffer = vec![0u8; 65536];
                    while !stop.load(Ordering::Relaxed) {
                        let Ok((n, from)) = listener.recv_from(&mut buffer) else { continue };
                        // Only this computer's VRChat talks to a loopback port.
                        if !from.ip().is_loopback() {
                            continue;
                        }
                        if let Ok((_, packet)) = rosc::decoder::decode_udp(&buffer[..n]) {
                            let mut messages = Vec::new();
                            flatten(packet, &mut messages);
                            let at = orbiters_core::clock::now_ns();
                            let mut values = values.lock().unwrap();
                            for message in messages {
                                let args: Vec<OscValue> = message.args.iter().filter_map(OscValue::from_osc).collect();
                                values.record(message.addr, args, at);
                            }
                        }
                    }
                })
                .map_err(|e| Failure::new("osc_failed", format!("No OSC listener: {e}"), "Tell the person."))? // i18n: not shown
        };
        Ok(Arc::new(Self {
            inner: RealGame::new(host.clone(), exe),
            profile,
            osc,
            host,
            sender,
            values,
            stop,
            listener: Mutex::new(Some(listener)),
            game: Mutex::new(None),
            account: Mutex::new(None),
        }))
    }

    fn handle(&self) -> Option<GameHandle> {
        self.game.lock().unwrap().clone()
    }

    /// Its VRChat as the app sees it now.
    fn look(&self) -> Option<GameSeen> {
        let handle = self.handle()?;
        match self.host.game(&handle) {
            Ok(seen) => {
                if seen.needs_sign_in {
                    *self.account.lock().unwrap() = None;
                } else if let Some(account) = &seen.account {
                    *self.account.lock().unwrap() = Some(account.clone());
                }
                Some(seen)
            }
            Err(Refusal::NotYours | Refusal::SessionOver) => {
                *self.game.lock().unwrap() = None;
                None
            }
            Err(_) => None,
        }
    }

    fn pid(&self) -> Option<u32> {
        self.look()?.pid
    }

    /// The session is done with its VRChat: the app forgets it, and takes back what it lent it.
    fn let_go(&self) {
        if let Some(handle) = self.game.lock().unwrap().take() {
            let _ = self.host.release_game(&handle);
        }
    }

    fn to_vrchat(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.osc.0))
    }

    fn lent_to_me(&self) -> bool {
        let handle = self.handle();
        handle.is_some() && self.host.state().lent.map(|l| l.game) == handle
    }

    fn send(&self, addr: &str, args: Vec<rosc::OscType>) -> Result<(), Failure> {
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: addr.to_string(), args });
        let bytes = rosc::encoder::encode(&packet).map_err(osc_failure)?;
        self.sender.send_to(&bytes, self.to_vrchat()).map(drop).map_err(osc_failure)
    }
}

/// Every message of a packet, bundles opened.
fn flatten(packet: rosc::OscPacket, out: &mut Vec<rosc::OscMessage>) {
    match packet {
        rosc::OscPacket::Message(m) => out.push(m),
        rosc::OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| flatten(p, out)),
    }
}

impl Game for SideGame {
    fn unresolved(&self) -> Option<String> {
        self.look().filter(|g| g.unresolved).map(|_| {
            format!(
                "This session's VRChat (profile {}) could not be told apart from other VRChats on this computer: the bridge leaves them all alone. If it started, it may still be running on that profile's account until someone closes it.",
                self.profile
            ) // i18n: not shown (an AI client reads it; the bridge's log)
        })
    }

    fn give_back(&self) {
        if self.lent_to_me() {
            self.inner.stop_picture();
        }
    }

    fn seen(&self) -> Seen {
        let own = self.look().unwrap_or_default();
        let state = self.host.state();
        let running = own.pid.is_some();
        let values = self.values.lock().unwrap();
        let pose_known = values.get(POSE).is_some_and(|(v, _)| {
            let floats = floats(v);
            floats.len() == 6 && floats.iter().any(|f| *f != 0.0)
        });
        let speed = match values.first("/avatar/parameters/VelocityMagnitude") {
            Some(OscValue::Float(v)) if v.is_finite() => Some(v),
            _ => None,
        };
        // Its own picture's recording; what the app records otherwise is not in this VRChat.
        let capture = self.inner.recording(&state);
        let capture = if state.lent.is_some() && state.lent.as_ref().map(|l| l.game.clone()) == self.handle() { capture } else { CaptureSeen { state: "idle".into(), ..capture } };
        Seen {
            running,
            pid: own.pid,
            log_found: own.log_found,
            world_id: own.place.world_id,
            world_name: own.place.world_name,
            instance: own.place.instance,
            in_world: running && own.place.in_world,
            local_player: own.place.local_player,
            avatar_name: own.place.avatar_name,
            others: own.place.others,
            desktop_mode: own.desktop,
            osc_found: own.osc_found,
            camera_pose_known: pose_known,
            speed,
            capture,
            session_account: self.account.lock().unwrap().clone(),
            needs_sign_in: own.needs_sign_in,
            ..self.inner.base(&state)
        }
    }

    fn camera_open(&self) -> Option<bool> {
        self.host.camera(&self.handle()?).ok()?.open
    }

    fn persons_capture_here(&self) -> bool {
        self.look().is_some_and(|g| g.recorded_by_person)
    }

    fn chosen_by_person(&self) -> bool {
        self.look().is_some_and(|g| g.chosen)
    }

    fn capture_kit(&self) -> Option<bool> {
        self.host.camera(&self.handle()?).ok()?.kit
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Failure> {
        // Its own account makes its own (sessions.rs): one of the app's account could not be joined with it.
        self.inner.create_private_instance(world, region)
    }

    fn find_worlds(&self, find: &Find, page: usize) -> Result<WorldPage, Failure> {
        self.inner.find_worlds(find, page)
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<(), Failure> {
        self.values.lock().unwrap().clone_from(&Latest::default());
        let to = if plan.world_id.is_empty() { To::Home } else { To::Own { world: plan.world_id.clone(), instance: plan.instance.clone() } };
        let start = Start { seat: Seat::Beside { profile: self.profile, vr: plan.vr }, to, width: plan.width, height: plan.height };
        let game = self.host.start_game(None, &start).map_err(start_failure)?;
        *self.game.lock().unwrap() = Some(game);
        Ok(())
    }

    fn adopt(&self, since: Option<SystemTime>) -> Option<u32> {
        // A start of this session's that came up late: the app still looks for it. Without one, the one the app itself
        // started on this profile before, when it still runs.
        if self.handle().is_none() && since.is_none() {
            let game = self.host.resume_game(self.profile).ok()?;
            *self.game.lock().unwrap() = Some(game);
        }
        self.pid()
    }

    fn send_link(&self, plan: &LaunchPlan) -> Result<(), Failure> {
        let Some(pid) = self.pid() else {
            return Err(Failure::new("link_unavailable", "This session's VRChat is not running.", "It is started in the instance instead.")); // i18n: not shown (an AI client reads it)
        };
        let (pipe, server) = orbiters_core::vrchat_pipe::connect().map_err(|e| Failure::new("link_unavailable", format!("VRChat's link pipe cannot be opened: {e}"), "It is started in the instance instead."))?; // i18n: not shown (an AI client reads it)
        // Only the first VRChat started serves the pipe: written to anyone else's, the link would move the person's VRChat.
        if server != Some(pid) {
            return Err(Failure::new(
                "link_pipe_elsewhere",
                format!("VRChat's link pipe is served by another VRChat (process {}), not this session's ({pid}).", server.map_or("unknown".to_string(), |p| p.to_string())), // i18n: not shown (an AI client reads it)
                "It is started in the instance instead.", // i18n: not shown (an AI client reads it)
            ));
        }
        pipe.send(&super::game::launch_link(&plan.world_id, &plan.instance)).map_err(|e| Failure::new("link_unavailable", format!("VRChat did not take the link: {e}"), "It is started in the instance instead.")) // i18n: not shown (an AI client reads it)
    }

    fn window(&self, pid: u32) -> Option<GameWindow> {
        win::window_of(pid, None)
    }

    fn is_foreground(&self, window: &GameWindow) -> bool {
        win::is_foreground(window.handle)
    }

    fn bring_forward(&self, window: &GameWindow) {
        win::bring_forward(window.handle);
    }

    fn resize(&self, window: &GameWindow, width: u32, height: u32) {
        win::resize_client(window.handle, width, height);
    }

    fn close(&self, window: &GameWindow) -> Result<(), Failure> {
        win::close_window(window.handle)
    }

    fn capture(&self, window: &GameWindow, max_width: u32) -> Result<Shot, Failure> {
        self.inner.capture(window, max_width)
    }

    fn osc(&self, address: &str, value: OscArg) -> Result<(), Failure> {
        let arg = match value {
            OscArg::Int(i) => rosc::OscType::Int(i),
            OscArg::Float(f) => rosc::OscType::Float(f),
        };
        self.send(address, vec![arg])
    }

    fn wear(&self, avatar_id: &str) -> Result<(), Failure> {
        self.send(orbiters_core::osc::AVATAR_CHANGE, vec![rosc::OscType::String(avatar_id.to_string())])
    }

    fn osc_target(&self) -> Option<SocketAddr> {
        Some(self.to_vrchat())
    }

    fn favorite_groups(&self) -> Result<Vec<(String, String)>, Failure> {
        self.inner.favorite_groups()
    }

    fn camera_pose(&self) -> Option<[f32; 6]> {
        let values = self.values.lock().unwrap();
        values.get(POSE).and_then(|(v, _)| <[f32; 6]>::try_from(floats(v).as_slice()).ok()).filter(|p| p.iter().any(|f| *f != 0.0))
    }

    fn set_camera_pose(&self, pose: [f32; 6]) -> Result<(), Failure> {
        // The app sends it, to this very game, when its camera may be moved at all.
        let game = self.handle().ok_or_else(|| osc_failure("VRChat is not running"))?; // i18n: not shown (the agent reads it)
        self.host.place_camera(&game, pose).map_err(|refusal| super::real_game::common_failure(&refusal).unwrap_or_else(|| osc_failure("this session's camera cannot be moved now")))?; // i18n: not shown (the agent reads it)
        // What its own answers say until VRChat says it back.
        let values = pose.iter().map(|v| OscValue::Float(*v)).collect();
        self.values.lock().unwrap().record(POSE.to_string(), values, orbiters_core::clock::now_ns());
        Ok(())
    }

    fn inject(&self, window: &GameWindow, input: &[Input]) -> Result<(), Failure> {
        win::inject(window, input)
    }

    fn release(&self, input: &[Input]) {
        win::release(input);
    }

    /// The app lends its camera to this VRChat and records, as one thing of its own: refused while the person's VRChat is
    /// the app's and while another session's picture runs. It gives itself back.
    fn take_picture(&self, length: Photo3dLength, mode: PictureMode) -> Result<(), Failure> {
        let handle = self.handle().ok_or_else(|| picture_failure(Refusal::GameGone))?;
        self.inner.take(&handle, length, mode)
    }

    fn stop_picture(&self) {
        self.inner.stop_picture();
    }

    fn picture_files(&self, session: &Path) -> PictureFiles {
        self.inner.picture_files(session)
    }

    fn hold_reconstructions(&self, _hold: bool) {}

    fn tick(&self) {
        self.look();
    }
}

/// The numbers of an OSC message's arguments.
fn floats(values: &[OscValue]) -> Vec<f32> {
    values.iter().filter_map(|v| if let OscValue::Float(f) = v { Some(*f) } else { None }).collect()
}

impl Drop for SideGame {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two free loopback ports.
    fn free_ports() -> (u16, u16) {
        let a = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let b = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        (a.local_addr().unwrap().port(), b.local_addr().unwrap().port())
    }

    /// 2026-11-15 07:13: a start that failed kept its session's OSC listener, and every open_session after it answered
    /// port_taken (the port held by the app itself) until the app restarted. A game left on those ports is recognised as the
    /// bridge's own and goes before a new one binds them; a forgotten one frees its port at once.
    #[test]
    fn a_failed_starts_osc_listener_is_its_own_and_is_freed_for_the_next() {
        let osc = free_ports();
        let host: Arc<dyn Host> = Arc::new(crate::addon::host::fake::Fake::default());
        let opener = RealOpener::new(host.clone(), PathBuf::new());
        let left = SideGame::new(host.clone(), PathBuf::new(), 1, osc).unwrap();
        opener.games.lock().unwrap().insert("p1-000000000001".into(), left);
        let taken = SideGame::new(host, PathBuf::new(), 1, osc).err().expect("held by the left one");
        assert_eq!(taken.code, "port_taken");
        // What open_session does next: the left game goes, then the port is free.
        assert!(opener.side("p1-000000000003", 1, osc).is_ok(), "the port is free again");
        assert_eq!(opener.games.lock().unwrap().keys().cloned().collect::<Vec<_>>(), ["p1-000000000003"]);
        opener.forget("p1-000000000003");
        UdpSocket::bind(("127.0.0.1", osc.1)).expect("freed when forgotten");
    }

    /// A side session does nothing to a VRChat the app did not start for it, and starts only what the app makes.
    #[test]
    fn a_side_session_s_vrchat_is_the_one_the_app_started() {
        use crate::addon::host::fake::Fake;
        use crate::addon::host::Place;
        let (osc, host) = (free_ports(), Arc::new(Fake::default()));
        let game = SideGame::new(host.clone(), PathBuf::new(), 1, osc).unwrap();
        assert!(!game.seen().running && game.adopt(Some(SystemTime::now())).is_none());
        assert_eq!(game.take_picture(Photo3dLength::Quick, PictureMode::World).unwrap_err().code, "vrchat_not_running");
        assert!(host.asked.lock().unwrap().is_empty());
        let plan = LaunchPlan { world_id: String::new(), instance: String::new(), width: 1280, height: 720, profile: Some(1), osc: Some((9010, 9011)), vr: false };
        game.launch(&plan).unwrap();
        assert!(!game.seen().running, "not up yet");
        let handle = game.handle().unwrap();
        host.set_game(&handle, GameSeen { pid: Some(8), log_found: true, account: Some(("usr_a".into(), "A".into())), place: Place { in_world: true, ..Default::default() }, ..Default::default() });
        let seen = game.seen();
        assert_eq!((seen.pid, seen.in_world, seen.session_account.map(|a| a.0)), (Some(8), true, Some("usr_a".into())));
        game.launch(&LaunchPlan { world_id: "wrld_x".into(), instance: "1~private(usr_a)".into(), ..plan }).unwrap();
        assert_eq!(game.seen().session_account.map(|a| a.0), Some("usr_a".into()), "its profile's account does not change between its starts");
        // verify3-r24 B3: its camera is moved by the app alone, which says whether it may be; nothing goes to the game from here,
        // and what it answers of its pose is what was sent.
        let port = UdpSocket::bind(("127.0.0.1", osc.0)).unwrap();
        port.set_read_timeout(Some(Duration::from_millis(60))).unwrap();
        let posed = || game.values.lock().unwrap().iter().any(|(address, _)| address == POSE);
        *host.consent.lock().unwrap() = Some(crate::addon::host::Refusal::Paused);
        assert!(game.set_camera_pose([1.0; 6]).is_err());
        assert!(!posed());
        *host.consent.lock().unwrap() = None;
        game.set_camera_pose([1.0; 6]).unwrap();
        assert!(posed());
        assert!(port.recv(&mut [0u8; 64]).is_err(), "sent past the app");
        assert_eq!(host.asked.lock().unwrap().split_off(2), ["place_camera", "place_camera"]);
        game.let_go();
        assert_eq!(host.asked.lock().unwrap().as_slice(), ["start_game false home Beside { profile: 1, vr: false }", "start_game false own Beside { profile: 1, vr: false }", "release_game"]);
    }
}
