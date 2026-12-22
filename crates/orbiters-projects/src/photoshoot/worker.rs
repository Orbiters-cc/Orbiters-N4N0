//! Background Unity photoshoot worker manager:
//! - probes package version, open interactive editor, lock file, and Unity editor binary;
//! - either attaches to an open interactive Unity editor via `UserSettings/Orbiters/Photoshoot/attach.json`
//!   or starts a hidden batch-mode Unity worker (`-batchmode -executeMethod ...RunBatch`, without `-nographics`);
//! - connects over loopback TCP (`127.0.0.1`), verifies the server's HMAC-SHA256 proof before sending the token,
//!   coalesces rapid interactive `Render` frames, decodes images off the UI thread, and tears down cleanly.

use orbiters_core::locks::*;
use super::lifecycle::{
    check_toolkit_package, startup_wait, ProjectProbe, StartupStage, WorkerAction, WorkerEvent, WorkerMachine, WorkerMode,
    WorkerPhase, CONNECT_TIMEOUT,
};
use super::protocol::{
    decode_binary, encode_frame, read_frame, verify_proof, ApplyPresetPayload, AssetPathPayload, AttachRequest, ByePayload,
    CapturePayload, CapturedMetaPayload, CatalogPayload, EndpointInfo, ErrorPayload, FrameMetaPayload, FrameType,
    HelloPayload, KeepArrangementPayload, LibraryChangePayload, ReloadLibraryPayload, StagedFiles, WelcomePayload, OpenAvatarPayload,
    PathPayload, RenderPayload, ResetFramingPayload, SeqPayload, StateUpdatedPayload, SwatchMetaPayload, RAW_PIXELS, PROOF_TYPE, VERSION,
};
use super::player::PlayerConfig;
use anyhow::{bail, Context};
use orbiters_i18n::tr;
use ring::rand::{SecureRandom, SystemRandom};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(80);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(4);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(6);
/// How long a start waits for a project lock held by no editor (the hidden Unity of a studio just closed) to go.
const LOCK_RELEASE_WAIT: Duration = Duration::from_secs(12);
const BATCH_ENTRY_METHOD: &str = "Orbiters.Toolkit.Editor.Photoshoot.PhotoshootRemote.RunBatch"; // i18n: not shown (Unity method path)

/// Which avatar inside which Unity project the worker opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarTarget {
    pub project: PathBuf,
    pub project_name: String,
    pub blueprint_id: String,
    pub scene: String,
    pub path: String,
    pub name: String,
    /// Shown from a build by the studio player, not by Unity.
    pub player: Option<PlayerRoute>,
    /// Unity may be started hidden for it (the person asked for it): else only an open editor is used.
    pub background_unity: bool,
}

/// The studio player's way into an avatar: which player, which build, the avatar's object in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRoute {
    pub config: PlayerConfig,
    pub bundle: PathBuf,
    pub object_id: String,
}

/// Decoded RGBA8 pixels ready to upload to a UI texture.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Commands sent from the UI to the photoshoot worker thread.
#[derive(Clone, Debug)]
pub enum WorkerCommand {
    Render(RenderPayload),
    ApplyPreset(ApplyPresetPayload),
    BeginTurn(SeqPayload),
    ResetFraming(ResetFramingPayload),
    AddPose(PathPayload),
    RemovePose(AssetPathPayload),
    AddBackground(PathPayload),
    RemoveBackground(AssetPathPayload),
    Capture(CapturePayload),
    KeepArrangement(KeepArrangementPayload),
    /// The player reads its library again once N4N0 put its files in place.
    ReloadLibrary(ReloadLibraryPayload),
    Close,
}

/// Updates pushed from the worker thread to the UI.
#[derive(Clone, Debug)]
pub enum WorkerUpdate {
    #[cfg(target_os = "macos")]
    NeedsRosetta(crate::rosetta::NeedsRosetta),
    Phase(WorkerPhase),
    LogPath(PathBuf),
    /// The project has no Library folder yet: Unity imports it whole before the studio opens (minutes, not seconds).
    FirstImport,
    Catalog(CatalogPayload),
    Frame { meta: FrameMetaPayload, image: DecodedImage },
    Swatch { meta: SwatchMetaPayload, image: DecodedImage },
    Captured { meta: CapturedMetaPayload, png: Vec<u8>, image: DecodedImage },
    StateUpdated(StateUpdatedPayload),
    Error(ErrorPayload),
}

enum ReaderSignal {
    CatalogLoaded,
    Disconnected(String),
    /// The player refused the build (another platform, a newer Unity), in these words: the session ends with them.
    Refused(String),
    /// The player's library files were put in place: it reads them again.
    LibraryChanged(ReloadLibraryPayload),
}

/// Handle to one live photoshoot worker session. Dropping it triggers a clean async shutdown.
pub struct PhotoshootWorker {
    cmd_tx: Sender<WorkerCommand>,
    update_rx: Receiver<WorkerUpdate>,
    closed: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PhotoshootWorker {
    /// Probes the project and starts either an attached session or a hidden batch Unity worker.
    pub fn start(target: AvatarTarget, repaint: impl Fn() + Send + Sync + 'static) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let closed_thread = Arc::clone(&closed);
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        let handle = std::thread::Builder::new()
            .name("photoshoot-worker".into())
            .spawn(move || {
                run_worker(target, cmd_rx, update_tx, repaint);
                closed_thread.store(true, Ordering::Release);
            })
            .expect("spawn photoshoot worker thread");
        Self { cmd_tx, update_rx, closed, handle: Some(handle) }
    }

    /// A worker with nothing behind it, for the window's own tests: what the window sends comes out of the receiver, and
    /// what the test sends in arrives as from a studio. Starts no process and opens no connection.
    #[doc(hidden)]
    pub fn loopback() -> (Self, Receiver<WorkerCommand>, Sender<WorkerUpdate>) {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        (Self { cmd_tx, update_rx, closed: Arc::new(AtomicBool::new(false)), handle: None }, cmd_rx, update_tx)
    }

    /// Connects directly to an already-known loopback endpoint (used by integration tests and harnesses).
    pub fn connect_endpoint(
        endpoint: EndpointInfo,
        target: AvatarTarget,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let closed_thread = Arc::clone(&closed);
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        let handle = std::thread::Builder::new()
            .name("photoshoot-worker-ep".into())
            .spawn(move || {
                run_direct_endpoint(endpoint, target, cmd_rx, update_tx, repaint);
                closed_thread.store(true, Ordering::Release);
            })
            .expect("spawn photoshoot direct worker thread");
        Self { cmd_tx, update_rx, closed, handle: Some(handle) }
    }

    /// Queues a command to the worker thread. Returns `false` if the worker has already stopped.
    pub fn send(&self, cmd: WorkerCommand) -> bool {
        self.cmd_tx.send(cmd).is_ok()
    }

    /// Drains all pending updates without blocking.
    pub fn drain(&self) -> Vec<WorkerUpdate> {
        let mut out = Vec::new();
        while let Ok(u) = self.update_rx.try_recv() {
            out.push(u);
        }
        out
    }

    /// Requests shutdown without blocking the UI thread.
    pub fn request_close(&self) {
        let _ = self.cmd_tx.send(WorkerCommand::Close);
    }

    /// Requests shutdown and blocks until the worker thread finishes cleanup (useful in tests).
    pub fn close_and_wait(mut self) {
        let _ = self.cmd_tx.send(WorkerCommand::Close);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }

    pub fn is_finished(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

impl Drop for PhotoshootWorker {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WorkerCommand::Close);
        // Never block the UI thread waiting for Unity to quit; the background thread sends Bye, waits briefly,
        // kills the batch child if needed, and removes temporary endpoint/attach files on its own.
    }
}

fn emit(tx: &Sender<WorkerUpdate>, repaint: &Arc<dyn Fn() + Send + Sync>, update: WorkerUpdate) {
    let _ = tx.send(update);
    (repaint)();
}

fn session_dir() -> PathBuf {
    crate::data_dir().join("Photoshoot")
}

/// Probes the project for package version, open interactive editor, lock file, and Unity editor binary.
fn probe_project(target: &AvatarTarget) -> (ProjectProbe, Option<PathBuf>) {
    if !crate::discovery::is_project(&target.project) {
        return (
            ProjectProbe {
                package: check_toolkit_package(&target.project),
                open_editor_pid: None,
                lock_held: false,
                missing_unity_reason: Some(tr!(
                    "{name} is not at {path} any more. If it is on a disk that is not connected, connect it and try again.",
                    name = target.project_name,
                    path = target.project.display()
                )),
            },
            None,
        );
    }

    let package = check_toolkit_package(&target.project);
    let locked = crate::unity_open(&target.project);
    let editors = crate::editor::running();
    let open_editor_pid = crate::editor::of(&editors, &target.project, locked).map(|e| e.pid);

    let (editor_program, missing_unity_reason) = if open_editor_pid.is_some() || locked || !matches!(package, super::lifecycle::PackageStatus::Ready { .. }) {
        (None, None)
    } else {
        let stamp = crate::unity6::standing::EditorStamp::read(&target.project);
        if !stamp.parsed {
            (
                None,
                Some(tr!(
                    "{name} does not say which Unity version it uses (ProjectSettings/ProjectVersion.txt).",
                    name = target.project_name
                )),
            )
        } else {
            let found = crate::unity6::editors::find_build(&stamp.text, stamp.revision.as_deref());
            match crate::choose_editor(&stamp.text, stamp.revision.as_deref(), found) {
                Ok(c) => (Some(c.program), None),
                Err(e) => (None, Some(e.to_string())),
            }
        }
    };

    (
        ProjectProbe { package, open_editor_pid, lock_held: locked, missing_unity_reason },
        editor_program,
    )
}

struct TempFiles {
    endpoint: Option<PathBuf>,
    attach: Option<PathBuf>,
    log: Option<PathBuf>,
    keep_log: bool,
}

impl TempFiles {
    fn cleanup(&mut self) {
        if let Some(p) = self.endpoint.take() {
            let _ = crate::disk::remove_file(p);
        }
        if let Some(p) = self.attach.take() {
            let _ = crate::disk::remove_file(p);
        }
        if !self.keep_log {
            if let Some(p) = self.log.take() {
                let _ = crate::disk::remove_file(p);
            }
        }
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// What starting the worker on `probe` does. Unity is started hidden only when the person asked for it
/// (`background_unity`, the studio's "Open Unity in the background" press): an editor that closed between the choice and
/// the start is said, never replaced by a hidden one (ST07). `None`: the start ends here (the machine says why).
fn start_action(machine: &mut WorkerMachine, target: &AvatarTarget, probe: ProjectProbe) -> Option<WorkerAction> {
    if !target.background_unity && probe.open_editor_pid.is_none() && !probe.lock_held && matches!(probe.package, super::lifecycle::PackageStatus::Ready { .. }) {
        let _ = machine.step(WorkerEvent::Start(ProjectProbe { missing_unity_reason: Some(tr("Unity closed before the studio could use it. Open the project in Unity, then try again.").into()), ..probe }));
        return None;
    }
    Some(machine.step(WorkerEvent::Start(probe)))
}

fn run_worker(
    target: AvatarTarget,
    cmd_rx: Receiver<WorkerCommand>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    if target.player.is_some() {
        return run_player(target, cmd_rx, update_tx, repaint);
    }
    let mut machine = WorkerMachine::default();
    let (mut probe, mut editor_program) = probe_project(&target);
    // A lock held by no editor is most often the hidden Unity of the studio just closed (another avatar of the same
    // project, or the studio opened again at once): it quits within seconds of its goodbye. Wait for it rather than
    // saying the project is locked.
    let lock_wait = Instant::now();
    while probe.lock_held && probe.open_editor_pid.is_none() && lock_wait.elapsed() < LOCK_RELEASE_WAIT {
        match cmd_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(WorkerCommand::Close) | Err(RecvTimeoutError::Disconnected) => {
                let _ = machine.step(WorkerEvent::Stopped);
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            }
            _ => {}
        }
        (probe, editor_program) = probe_project(&target);
    }
    let first_import = !target.project.join("Library").is_dir();
    let Some(action) = start_action(&mut machine, &target, probe) else {
        emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
        return;
    };
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));

    let mut temp = TempFiles { endpoint: None, attach: None, log: None, keep_log: false };
    let mut child: Option<Child> = None;

    let session_id = uuid::Uuid::new_v4().to_string();
    let dir = session_dir();
    let _ = crate::disk::create_dir_all(&dir);

    let endpoint_path = dir.join(format!("endpoint-{session_id}.json"));
    let _ = crate::disk::remove_file(&endpoint_path);
    temp.endpoint = Some(endpoint_path.clone());

    match action {
        WorkerAction::None => return,
        WorkerAction::WriteAttachRequest { .. } => {
            let attach_path = target.project.join("UserSettings/Orbiters/Photoshoot/attach.json");
            let created_utc = time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            let req = AttachRequest {
                session_id: session_id.clone(),
                endpoint_file: endpoint_path.to_string_lossy().into_owned(),
                created_utc,
            };
            if let Err(e) = crate::write_json(&attach_path, &req) {
                let _ = machine.step(WorkerEvent::TransportError(tr!(
                    "Could not reach the open Unity editor: {why}",
                    why = e
                )));
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            }
            temp.attach = Some(attach_path);
        }
        WorkerAction::SpawnBatchUnity => {
            let Some(program) = editor_program else {
                let _ = machine.step(WorkerEvent::TransportError(tr("Unity editor could not be found.").into()));
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            };
            #[cfg(target_os = "macos")]
            if let Err(need) = crate::rosetta::check(&program, &crate::unity6::standing::EditorStamp::read(&target.project).text, &crate::rosetta::available) {
                let _ = machine.step(WorkerEvent::TransportError(need.to_string()));
                emit(&update_tx, &repaint, WorkerUpdate::NeedsRosetta(need));
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            }
            let log_path = dir.join(format!("unity-{session_id}.log"));
            let _ = crate::disk::remove_file(&log_path);
            temp.log = Some(log_path.clone());
            emit(&update_tx, &repaint, WorkerUpdate::LogPath(log_path.clone()));

            let mut cmd = crate::hidden_command(&program);
            cmd.arg("-batchmode")
                .arg("-projectPath")
                .arg(&target.project)
                .arg("-executeMethod")
                .arg(BATCH_ENTRY_METHOD)
                .arg("-orbitersPhotoshootEndpoint")
                .arg(&endpoint_path)
                .arg("-orbitersPhotoshootSession")
                .arg(&session_id)
                // The worker quits on its own once this process is gone (Toolkit 0.5.15's watchdog), also where no
                // job object ends it with the app.
                .arg("-orbitersPhotoshootParent")
                .arg(std::process::id().to_string())
                .arg("-logFile")
                .arg(&log_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            if first_import {
                emit(&update_tx, &repaint, WorkerUpdate::FirstImport);
            }
            match cmd.spawn() {
                Ok(c) => {
                    end_with_app(&c);
                    child = Some(c);
                }
                Err(e) => {
                    let _ = machine.step(WorkerEvent::TransportError(tr!(
                        "Could not start Unity in the background: {why}",
                        why = e
                    )));
                    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                    return;
                }
            }
        }
        _ => return,
    }

    // Wait for endpoint file while polling log progress, child exit, timeouts, and close requests.
    let phase_start = Instant::now();
    // A first import or a long compile keeps Unity's log moving: the start only times out once the log is quiet.
    let mut last_output = Instant::now();
    let mut log_pos: u64 = 0;
    let mut log_partial = String::new();
    let mut last_phase = machine.phase.clone();

    let endpoint = loop {
        match cmd_rx.recv_timeout(POLL_INTERVAL) {
            Ok(WorkerCommand::Close) | Err(RecvTimeoutError::Disconnected) => {
                let _ = machine.step(WorkerEvent::CloseRequested);
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                terminate_child(&mut child, false);
                let _ = machine.step(WorkerEvent::Stopped);
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
        }

        // Tail Unity's batch log for startup progress stages.
        if let Some(ref lp) = temp.log {
            // Any growth counts as life: Unity also appends to one line for minutes ("Retrying." while it waits on its
            // IL post-processor) without a line break.
            let before = log_pos;
            for line in read_new_log_lines(lp, &mut log_pos, &mut log_partial) {
                let _ = machine.step(WorkerEvent::LogLine(line));
            }
            if log_pos != before {
                last_output = Instant::now();
            }
            if machine.phase != last_phase {
                last_phase = machine.phase.clone();
                emit(&update_tx, &repaint, WorkerUpdate::Phase(last_phase.clone()));
            }
        }

        // Check whether batch Unity crashed or exited early.
        if let Some(ref mut c) = child {
            if let Ok(Some(status)) = c.try_wait() {
                temp.keep_log = true;
                let _ = machine.step(WorkerEvent::ProcessExited { exit_code: status.code() });
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                return;
            }
        }

        // Check whether the endpoint file has appeared and matches our session.
        if let Some(ep) = read_endpoint(&endpoint_path, &session_id) {
            let _ = machine.step(WorkerEvent::EndpointReady(ep.clone()));
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            break ep;
        }

        // Check startup timeout.
        let elapsed = if temp.log.is_some() { startup_wait(phase_start.elapsed(), last_output.elapsed()) } else { phase_start.elapsed() };
        let act = machine.step(WorkerEvent::Tick { elapsed_in_phase: elapsed });
        if machine.phase != last_phase {
            last_phase = machine.phase.clone();
            emit(&update_tx, &repaint, WorkerUpdate::Phase(last_phase.clone()));
        }
        if matches!(act, WorkerAction::Shutdown { .. }) {
            temp.keep_log = true;
            terminate_child(&mut child, false);
            return;
        }
    };

    run_connected_session(endpoint, target, machine, child, temp, cmd_rx, update_tx, repaint);
}

/// The studio player's session: the player started (or the one readied before), then the same link as Unity's.
fn run_player(
    target: AvatarTarget,
    cmd_rx: Receiver<WorkerCommand>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let Some(route) = target.player.clone() else { return };
    let mut machine = WorkerMachine { phase: WorkerPhase::StartingBatch { stage: StartupStage::Connecting }, mode: Some(WorkerMode::Player) };
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
    let session = super::player::begin_session();
    let endpoint = match super::player::ensure(&route.config) {
        Ok(endpoint) => endpoint,
        Err(e) => {
            let _ = machine.step(WorkerEvent::TransportError(tr!("The studio could not start: {why}", why = e)));
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            return;
        }
    };
    if let Ok(WorkerCommand::Close) | Err(mpsc::TryRecvError::Disconnected) = cmd_rx.try_recv() {
        let _ = machine.step(WorkerEvent::Stopped);
        emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
        return;
    }
    let _ = machine.step(WorkerEvent::EndpointReady(endpoint.clone()));
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
    let temp = TempFiles { endpoint: None, attach: None, log: None, keep_log: false };
    run_connected_session(endpoint, target, machine, None, temp, cmd_rx, update_tx, repaint);
    drop(session);
}

fn run_direct_endpoint(
    endpoint: EndpointInfo,
    target: AvatarTarget,
    cmd_rx: Receiver<WorkerCommand>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let mut machine = WorkerMachine {
        phase: WorkerPhase::StartingBatch { stage: StartupStage::Connecting },
        mode: Some(if endpoint.mode.eq_ignore_ascii_case("attached") { WorkerMode::Attached } else { WorkerMode::Batch }),
    };
    let _ = machine.step(WorkerEvent::EndpointReady(endpoint.clone()));
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
    let temp = TempFiles { endpoint: None, attach: None, log: None, keep_log: false };
    run_connected_session(endpoint, target, machine, None, temp, cmd_rx, update_tx, repaint);
}

#[allow(clippy::too_many_arguments)]
fn run_connected_session(
    endpoint: EndpointInfo,
    target: AvatarTarget,
    mut machine: WorkerMachine,
    mut child: Option<Child>,
    mut temp: TempFiles,
    cmd_rx: Receiver<WorkerCommand>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let addr = SocketAddr::from(([127, 0, 0, 1], endpoint.port));
    let mut stream = match TcpStream::connect_timeout(&addr, HANDSHAKE_TIMEOUT) {
        Ok(s) => s,
        Err(e) => {
            temp.keep_log = true;
            let _ = machine.step(WorkerEvent::TransportError(tr!(
                "Could not connect to Unity on localhost: {why}",
                why = e
            )));
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            terminate_child(&mut child, false);
            return;
        }
    };
    let _ = stream.set_nodelay(true);

    if let Err(e) = perform_handshake(&mut stream, &endpoint) {
        temp.keep_log = true;
        let _ = machine.step(WorkerEvent::TransportError(tr!(
            "Unity photoshoot handshake failed: {why}",
            why = e
        )));
        emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
        let _ = stream.shutdown(Shutdown::Both);
        terminate_child(&mut child, false);
        return;
    }

    // Handshake succeeded -> LoadingAvatar -> send OpenAvatar.
    let _ = machine.step(WorkerEvent::Connected);
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));

    let open_payload = OpenAvatarPayload {
        blueprint_id: target.blueprint_id.clone(),
        scene: target.scene.clone(),
        path: target.path.clone(),
        name: target.name.clone(),
        bundle: target.player.as_ref().map(|p| p.bundle.to_string_lossy().into_owned()).unwrap_or_default(),
        object_id: target.player.as_ref().map(|p| p.object_id.clone()).unwrap_or_default(),
        project_path: if target.player.is_some() { target.project.to_string_lossy().into_owned() } else { String::new() },
        cached_swatches: kept_card_pictures(&target),
    };
    if let Err(e) = write_json_frame(&mut stream, FrameType::OpenAvatar, &endpoint.token, &open_payload) {
        temp.keep_log = true;
        let _ = machine.step(WorkerEvent::TransportError(tr!("Could not ask Unity to load the avatar: {why}", why = e)));
        emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
        let _ = stream.shutdown(Shutdown::Both);
        terminate_child(&mut child, false);
        return;
    }

    // Clear read timeout for long-lived reader loop.
    let _ = stream.set_read_timeout(None);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => {
            let _ = machine.step(WorkerEvent::TransportError(e.to_string()));
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            terminate_child(&mut child, false);
            return;
        }
    };

    let (signal_tx, signal_rx) = mpsc::channel::<ReaderSignal>();
    let stopping = Arc::new(AtomicBool::new(false));
    let stopping_reader = Arc::clone(&stopping);
    let tx_reader = update_tx.clone();
    let repaint_reader = Arc::clone(&repaint);
    // What the player leaves for N4N0 to put in place goes only where the editor itself would write.
    let places = target.player.as_ref().map(|route| Arc::new(StagePlaces::of(&target.project, &route.config.cache)));
    let chosen = Arc::new(std::sync::Mutex::new(Vec::<PathBuf>::new()));
    let chosen_reader = Arc::clone(&chosen);

    let reader_handle = std::thread::Builder::new()
        .name("photoshoot-reader".into())
        .spawn(move || {
            reader_loop(reader_stream, stopping_reader, tx_reader, repaint_reader, signal_tx, places, chosen_reader);
        })
        .ok();

    let mut phase_start = Instant::now();
    let mut last_phase = machine.phase.clone();
    // The studio player is not Unity to the person: its end is said in the studio's words (the cause goes to the log).
    let via_player = target.player.is_some();
    let lost = |why: String| -> String {
        if via_player {
            orbiters_core::log_warn!("photoshoot: the studio player's link ended: {why}", why = why); // i18n: not shown (a log's line)
            tr("The studio stopped unexpectedly. Try again.").into()
        } else {
            why
        }
    };
    // A Unity window opening this project while the hidden worker holds it only says "another Unity instance is running
    // with this project open": the studio says it is that instance (once per such Unity).
    let mut editor_look = Instant::now();
    let mut told_about_editor: Option<u32> = None;

    loop {
        if child.is_some() && editor_look.elapsed() >= EDITOR_LOOK_INTERVAL {
            editor_look = Instant::now();
            let seen = crate::editor::of(&crate::editor::running(), &target.project, false).map(|e| e.pid);
            if should_tell_about_editor(seen, &mut told_about_editor) {
                emit(
                    &update_tx,
                    &repaint,
                    WorkerUpdate::Error(ErrorPayload {
                        seq: 0,
                        code: "unity_opening_project".into(), // i18n: not shown (protocol key)
                        message: tr("Unity can't open this project while the studio uses it in the background. Close the studio, then open the project in Unity again.").into(),
                    }),
                );
            }
        }

        // Check reader signals first.
        while let Ok(sig) = signal_rx.try_recv() {
            match sig {
                ReaderSignal::CatalogLoaded => {
                    let _ = machine.step(WorkerEvent::CatalogLoaded);
                    phase_start = Instant::now();
                    if machine.phase != last_phase {
                        last_phase = machine.phase.clone();
                        emit(&update_tx, &repaint, WorkerUpdate::Phase(last_phase.clone()));
                    }
                }
                ReaderSignal::LibraryChanged(reload) => {
                    let _ = write_json_frame(&mut stream, FrameType::ReloadLibrary, &endpoint.token, &reload);
                }
                ReaderSignal::Disconnected(_) | ReaderSignal::Refused(_) => {
                    let why = match sig {
                        ReaderSignal::Refused(words) => words,
                        ReaderSignal::Disconnected(why) => lost(why),
                        _ => unreachable!(),
                    };
                    if let Some(ref mut c) = child {
                        // Give the child a moment to report an exit code if it crashed.
                        for _ in 0..5 {
                            if let Ok(Some(status)) = c.try_wait() {
                                temp.keep_log = true;
                                let _ = machine.step(WorkerEvent::ProcessExited { exit_code: status.code() });
                                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                                stopping.store(true, Ordering::Release);
                                let _ = stream.shutdown(Shutdown::Both);
                                if let Some(h) = reader_handle {
                                    let _ = h.join();
                                }
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                    temp.keep_log = true;
                    let _ = machine.step(WorkerEvent::TransportError(why));
                    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                    stopping.store(true, Ordering::Release);
                    let _ = stream.shutdown(Shutdown::Both);
                    terminate_child(&mut child, false);
                    if let Some(h) = reader_handle {
                        let _ = h.join();
                    }
                    return;
                }
            }
        }

        // Check batch process exit.
        if let Some(ref mut c) = child {
            if let Ok(Some(status)) = c.try_wait() {
                temp.keep_log = true;
                let _ = machine.step(WorkerEvent::ProcessExited { exit_code: status.code() });
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                stopping.store(true, Ordering::Release);
                let _ = stream.shutdown(Shutdown::Both);
                if let Some(h) = reader_handle {
                    let _ = h.join();
                }
                return;
            }
        }

        // Check LoadingAvatar timeout.
        if matches!(machine.phase, WorkerPhase::LoadingAvatar { .. }) {
            let act = machine.step(WorkerEvent::Tick { elapsed_in_phase: phase_start.elapsed() });
            if machine.phase != last_phase {
                last_phase = machine.phase.clone();
                emit(&update_tx, &repaint, WorkerUpdate::Phase(last_phase.clone()));
            }
            if matches!(act, WorkerAction::Shutdown { .. }) {
                temp.keep_log = true;
                let _ = write_json_frame(
                    &mut stream,
                    FrameType::Bye,
                    &endpoint.token,
                    &ByePayload { shutdown: machine.mode == Some(WorkerMode::Batch) },
                );
                stopping.store(true, Ordering::Release);
                let _ = stream.shutdown(Shutdown::Both);
                terminate_child(&mut child, true);
                if let Some(h) = reader_handle {
                    let _ = h.join();
                }
                return;
            }
            let _ = CONNECT_TIMEOUT;
        }

        // Wait briefly for the next command from the UI, then drain and coalesce rapid `Render` commands.
        let first = match cmd_rx.recv_timeout(POLL_INTERVAL) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => WorkerCommand::Close,
        };

        let mut batch = vec![first];
        while let Ok(more) = cmd_rx.try_recv() {
            batch.push(more);
        }

        // Coalesce consecutive Render requests (keeping only the latest Render in any contiguous run).
        let coalesced = coalesce_commands(batch);
        let mut close_now = false;

        for cmd in coalesced {
            if matches!(cmd, WorkerCommand::Close) {
                close_now = true;
                break;
            }
            // A file the person chose may be copied from where it is.
            if let WorkerCommand::AddBackground(p) | WorkerCommand::AddPose(p) = &cmd {
                chosen.locked().push(PathBuf::from(&p.path));
            }
            if let Err(e) = send_command(&mut stream, &endpoint.token, cmd) {
                temp.keep_log = true;
                let _ = machine.step(WorkerEvent::TransportError(lost(tr!("Lost connection to Unity: {why}", why = e))));
                emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
                stopping.store(true, Ordering::Release);
                let _ = stream.shutdown(Shutdown::Both);
                terminate_child(&mut child, false);
                if let Some(h) = reader_handle {
                    let _ = h.join();
                }
                return;
            }
        }

        if close_now {
            let act = machine.step(WorkerEvent::CloseRequested);
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            if matches!(act, WorkerAction::Shutdown { send_bye: true }) {
                let _ = write_json_frame(
                    &mut stream,
                    FrameType::Bye,
                    &endpoint.token,
                    &ByePayload { shutdown: machine.mode == Some(WorkerMode::Batch) },
                );
                let _ = stream.flush();
            }
            stopping.store(true, Ordering::Release);
            let _ = stream.shutdown(Shutdown::Both);
            terminate_child(&mut child, true);
            if let Some(h) = reader_handle {
                let _ = h.join();
            }
            let _ = machine.step(WorkerEvent::Stopped);
            emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));
            return;
        }
    }
}

/// Performs the `LiveLinkFormat` HMAC-SHA256 proof challenge-response, then `Hello` -> `Welcome`.
/// Never sends the session token before the server proves it holds the token for this port.
pub fn perform_handshake(stream: &mut TcpStream, endpoint: &EndpointInfo) -> anyhow::Result<()> {
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;

    let mut nonce = [0u8; 32];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!("random nonce generation failed"))?; // i18n: not shown (crypto invariant)

    let challenge = encode_frame(PROOF_TYPE, "", &nonce)?;
    stream.write_all(&challenge)?;
    stream.flush()?;

    let reply = read_frame(stream).context("reading proof reply")?; // i18n: not shown (wire protocol)
    if reply.frame_type != PROOF_TYPE || !reply.token.is_empty() {
        bail!("unexpected handshake response frame"); // i18n: not shown (wire protocol)
    }
    if !verify_proof(&endpoint.token, endpoint.port, &nonce, &reply.payload) {
        bail!("server proof verification failed"); // i18n: not shown (wire protocol)
    }

    // Proof passed — now send Hello with the session token.
    write_json_frame(
        stream,
        FrameType::Hello,
        &endpoint.token,
        &HelloPayload {
            client: "Orbiters-N4N0".into(), // i18n: not shown (protocol client id)
            protocol: VERSION,
        },
    )?;

    let welcome = read_frame(stream).context("reading Welcome frame")?; // i18n: not shown (wire protocol)
    if welcome.frame_type != FrameType::Welcome as u8 {
        bail!("expected Welcome frame, got {}", welcome.frame_type); // i18n: not shown (wire protocol)
    }
    let theirs = serde_json::from_slice::<WelcomePayload>(&welcome.payload).map(|w| w.protocol).unwrap_or(0);
    if theirs != VERSION {
        bail!("{}", version_mismatch(theirs));
    }
    Ok(())
}

/// How often a batch session looks for a Unity window opening its project.
const EDITOR_LOOK_INTERVAL: Duration = Duration::from_secs(2);

/// Whether a Unity window `seen` opening the project is news: once per such Unity, again for the next one.
fn should_tell_about_editor(seen: Option<u32>, told: &mut Option<u32>) -> bool {
    let news = seen.is_some() && seen != *told;
    *told = seen;
    news
}

/// What the studio says when the project's Orbiters Toolkit speaks another version of the photoshoot link.
fn version_mismatch(theirs: u8) -> String {
    if theirs < VERSION {
        tr("This project's Orbiters Toolkit is older than this version of N4N0 expects. Update Orbiters Toolkit in the project, then try again.").into()
    } else {
        tr("This project's Orbiters Toolkit is newer than this version of N4N0. Update N4N0, then try again.").into()
    }
}

fn reader_loop(
    mut stream: TcpStream,
    stopping: Arc<AtomicBool>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    signal_tx: Sender<ReaderSignal>,
    places: Option<Arc<StagePlaces>>,
    chosen: Arc<std::sync::Mutex<Vec<PathBuf>>>,
) {
    // Puts the player's staged files in place; what could not be is said as an error.
    let apply = |staged: &StagedFiles| -> Option<String> {
        let places = places.as_ref()?;
        if staged.is_empty() {
            return None;
        }
        let chosen = chosen.locked().clone();
        places.apply(staged, &chosen).err()
    };
    let tell = |message: String| {
        emit(
            &update_tx,
            &repaint,
            WorkerUpdate::Error(ErrorPayload { seq: 0, code: "staged_files".into() /* i18n: not shown (protocol key) */, message }),
        )
    };
    loop {
        let frame = match read_frame(&mut stream) {
            Ok(f) => f,
            Err(e) => {
                if !stopping.load(Ordering::Acquire) {
                    let _ = signal_tx.send(ReaderSignal::Disconnected(e.to_string()));
                }
                return;
            }
        };

        let Some(kind) = FrameType::from_byte(frame.frame_type) else {
            continue;
        };

        match kind {
            FrameType::Catalog => {
                if let Ok(cat) = serde_json::from_slice::<CatalogPayload>(&frame.payload) {
                    emit(&update_tx, &repaint, WorkerUpdate::Catalog(cat));
                    let _ = signal_tx.send(ReaderSignal::CatalogLoaded);
                }
            }
            FrameType::Frame => {
                if let Ok((meta, bytes)) = decode_binary::<FrameMetaPayload>(&frame.payload) {
                    if let Ok(image) = decode_frame(&meta, bytes) {
                        emit(&update_tx, &repaint, WorkerUpdate::Frame { meta, image });
                    }
                }
            }
            FrameType::Swatch => {
                if let Ok((meta, bytes)) = decode_binary::<SwatchMetaPayload>(&frame.payload) {
                    if let Ok(image) = decode_image(&bytes) {
                        emit(&update_tx, &repaint, WorkerUpdate::Swatch { meta, image });
                    }
                }
            }
            FrameType::Captured => {
                // A capture that cannot be read must still end the wait in the studio (its Save button waits on it).
                match decode_binary::<CapturedMetaPayload>(&frame.payload).and_then(|(meta, png)| Ok((meta, decode_image(&png)?, png))) {
                    Ok((mut meta, image, png)) => {
                        if let Some(why) = apply(&meta.staged) {
                            // Not where it was said to be: the picture is not in the project.
                            meta.local_path = None;
                            meta.arrangement_saved = false;
                            meta.warning = Some(why);
                        }
                        emit(&update_tx, &repaint, WorkerUpdate::Captured { meta, png, image })
                    }
                    Err(e) => emit(&update_tx, &repaint, {
                        orbiters_core::log_warn!("photoshoot: a capture could not be read ({len} bytes): {e:#}", len = frame.payload.len(), e = e); // i18n: not shown (a log's line)
                        WorkerUpdate::Error(ErrorPayload {
                            seq: 0,
                            code: "capture_unreadable".into(), // i18n: not shown (protocol key)
                            message: tr("Unity's picture could not be read. Try saving again.").into(),
                        })
                    }),
                }
            }
            FrameType::StateUpdated => {
                if let Ok(updated) = serde_json::from_slice::<StateUpdatedPayload>(&frame.payload) {
                    if let Some(why) = apply(&updated.staged) {
                        tell(why);
                    }
                    emit(&update_tx, &repaint, WorkerUpdate::StateUpdated(updated));
                }
            }
            FrameType::LibraryChange => {
                if let Ok(change) = serde_json::from_slice::<LibraryChangePayload>(&frame.payload) {
                    if let Some(why) = apply(&change.files) {
                        tell(why);
                    }
                    let _ = signal_tx.send(ReaderSignal::LibraryChanged(ReloadLibraryPayload { kind: change.kind, select: change.select }));
                }
            }
            FrameType::Error => {
                if let Ok(err) = serde_json::from_slice::<ErrorPayload>(&frame.payload) {
                    // A build the player cannot open (another platform, a newer Unity) ends the opening at once, in its
                    // words: nothing more comes for it (batch 1211: the studio waited 30 s, then said "timed out").
                    let refused = (err.code == "bundle_refused").then(|| err.message.clone()); // i18n: not shown (protocol key)
                    emit(&update_tx, &repaint, WorkerUpdate::Error(err));
                    if let Some(why) = refused {
                        let _ = signal_tx.send(ReaderSignal::Refused(why));
                        return;
                    }
                }
            }
            FrameType::Bye => {
                if !stopping.load(Ordering::Acquire) {
                    let _ = signal_tx.send(ReaderSignal::Disconnected(tr("Unity closed the photoshoot session.").into()));
                }
                return;
            }
            _ => {}
        }
    }
}

/// Where the studio player's staged files may go, and come from: the project's thumbnail folder (pictures and the
/// photoshoot arrangement, as the editor writes them) and the photoshoot library (poses and backgrounds the person adds),
/// from the player's cache or a file the person chose.
pub(crate) struct StagePlaces {
    cache: PathBuf,
    to: Vec<PathBuf>,
}

impl StagePlaces {
    pub(crate) fn of(project: &Path, cache: &Path) -> Self {
        let library = orbiters_home::data_local_dir().unwrap_or_else(std::env::temp_dir).join("Orbiters").join("Photoshoot");
        Self::at(project, cache, &library)
    }

    pub(crate) fn at(project: &Path, cache: &Path, library: &Path) -> Self {
        Self {
            cache: plain(cache),
            to: vec![
                plain(&project.join("Assets").join("Orbiters").join("MyAvatar").join("Thumbnails")),
                plain(&library.join("Poses")),
                plain(&library.join("Backgrounds")),
            ],
        }
    }

    fn allowed_to(&self, path: &Path) -> bool {
        let path = plain(path);
        path.is_absolute() && !has_parent_steps(&path) && self.to.iter().any(|root| path.starts_with(root) && path != *root)
    }

    fn allowed_from(&self, path: &Path, chosen: &[PathBuf]) -> bool {
        let path = plain(path);
        path.is_absolute() && !has_parent_steps(&path) && (path.starts_with(&self.cache) || chosen.iter().any(|c| plain(c) == path))
    }

    /// The studio's files as one set (ST03): every copy and removal is checked first; the new files are written beside
    /// their places under names Unity does not import; then the files they replace and the files to remove are moved
    /// aside (an asset before its `.meta`, so a `.meta` never goes while its asset stays); the new files go in place;
    /// and only then is what was moved aside deleted. Anything that fails puts back every file as it was and says which.
    pub(crate) fn apply(&self, staged: &StagedFiles, chosen: &[PathBuf]) -> Result<(), String> {
        for copy in &staged.copy {
            let (from, to) = (Path::new(&copy.from), Path::new(&copy.to));
            if !self.allowed_from(from, chosen) || !self.allowed_to(to) || !from.is_file() {
                return Err(tr!("The studio left a file N4N0 does not put in place: {path}", path = copy.to));
            }
        }
        for remove in &staged.remove {
            if !self.allowed_to(Path::new(remove)) {
                return Err(tr!("The studio asked to remove a file N4N0 does not touch: {path}", path = remove));
            }
        }
        let mut set = FileSet::default();
        for copy in &staged.copy {
            let (from, to) = (Path::new(&copy.from), Path::new(&copy.to));
            let part = aside(to, "part");
            let written = (|| -> std::io::Result<()> {
                if let Some(parent) = to.parent() {
                    crate::disk::create_dir_all(parent)?;
                }
                set.parts.push(part.clone());
                crate::disk::copy(from, &part).map(|_| ())
            })();
            if let Err(e) = written {
                set.undo();
                return Err(tr!("Could not save {path}: {why}", path = copy.to, why = e));
            }
        }
        // What the new files replace, then what is removed, moved aside: each can be put back.
        let mut targets: Vec<PathBuf> = staged.copy.iter().map(|c| PathBuf::from(&c.to)).collect();
        for remove in &staged.remove {
            let asset = PathBuf::from(remove);
            if asset.is_file() {
                targets.push(asset);
                targets.push(PathBuf::from(format!("{remove}.meta")));
            }
        }
        for target in targets {
            if std::fs::symlink_metadata(&target).is_err() || set.moved.iter().any(|(from, _)| *from == target) {
                continue;
            }
            let kept = aside(&target, "keep");
            if let Err(e) = crate::disk::rename(&target, &kept) {
                set.undo();
                return Err(tr!("Could not save {path}: {why}", path = target.display(), why = e));
            }
            set.moved.push((target, kept));
        }
        for (copy, part) in staged.copy.iter().zip(set.parts.clone()) {
            let to = PathBuf::from(&copy.to);
            if let Err(e) = crate::disk::rename(&part, &to) {
                set.undo();
                return Err(tr!("Could not save {path}: {why}", path = copy.to, why = e));
            }
            set.parts.retain(|p| *p != part);
            set.placed.push(to);
        }
        for (_, kept) in std::mem::take(&mut set.moved) {
            let _ = crate::disk::remove_file(kept);
        }
        Ok(())
    }
}

/// A sibling of `path` that Unity does not import (a leading dot, a trailing `~`), for a file on its way in (`part`) or
/// one kept until a set of files is in place (`keep`).
fn aside(path: &Path, what: &str) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{}.{what}~", uuid::Uuid::new_v4().simple()))
}

/// A set of staged files on its way in, which [`FileSet::undo`] puts back as it was.
#[derive(Default)]
struct FileSet {
    /// New files written beside their places.
    parts: Vec<PathBuf>,
    /// Files moved aside: where they were, where they are.
    moved: Vec<(PathBuf, PathBuf)>,
    /// New files already in place.
    placed: Vec<PathBuf>,
}

impl FileSet {
    fn undo(&mut self) {
        for placed in self.placed.drain(..) {
            let _ = crate::disk::remove_file(placed);
        }
        for part in self.parts.drain(..) {
            let _ = crate::disk::remove_file(part);
        }
        for (was, kept) in self.moved.drain(..).rev() {
            let _ = crate::disk::rename(&kept, &was);
        }
    }
}

/// `path` with `.` steps gone and its separators the system's (no file system access).
fn plain(path: &Path) -> PathBuf {
    let path: PathBuf = path.components().filter(|c| !matches!(c, std::path::Component::CurDir)).collect();
    // Windows' names are the same whatever their case.
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path
    }
}

fn has_parent_steps(path: &Path) -> bool {
    path.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

/// A live picture: its pixels as they came ([`RAW_PIXELS`]), or the JPG or PNG an older Toolkit sent.
fn decode_frame(meta: &FrameMetaPayload, bytes: Vec<u8>) -> anyhow::Result<DecodedImage> {
    if !meta.format.eq_ignore_ascii_case(RAW_PIXELS) {
        return decode_image(&bytes);
    }
    let (width, height) = (meta.width, meta.height);
    anyhow::ensure!(width > 0 && height > 0 && bytes.len() as u64 == u64::from(width) * u64::from(height) * 4, "a raw picture of another size"); // i18n: not shown (wire protocol invariant)
    Ok(DecodedImage { width, height, rgba: bytes })
}

fn decode_image(bytes: &[u8]) -> anyhow::Result<DecodedImage> {
    let img = image::load_from_memory(bytes)?.to_rgba8();
    let (width, height) = img.dimensions();
    Ok(DecodedImage { width, height, rgba: img.into_raw() })
}

fn send_command(stream: &mut TcpStream, token: &str, cmd: WorkerCommand) -> anyhow::Result<()> {
    match cmd {
        WorkerCommand::Render(p) => write_json_frame(stream, FrameType::Render, token, &p),
        WorkerCommand::ApplyPreset(p) => write_json_frame(stream, FrameType::ApplyPreset, token, &p),
        WorkerCommand::BeginTurn(p) => write_json_frame(stream, FrameType::BeginTurn, token, &p),
        WorkerCommand::ResetFraming(p) => write_json_frame(stream, FrameType::ResetFraming, token, &p),
        WorkerCommand::AddPose(p) => write_json_frame(stream, FrameType::AddPose, token, &p),
        WorkerCommand::RemovePose(p) => write_json_frame(stream, FrameType::RemovePose, token, &p),
        WorkerCommand::AddBackground(p) => write_json_frame(stream, FrameType::AddBackground, token, &p),
        WorkerCommand::RemoveBackground(p) => write_json_frame(stream, FrameType::RemoveBackground, token, &p),
        WorkerCommand::Capture(p) => write_json_frame(stream, FrameType::Capture, token, &p),
        WorkerCommand::KeepArrangement(p) => write_json_frame(stream, FrameType::KeepArrangement, token, &p),
        WorkerCommand::ReloadLibrary(p) => write_json_frame(stream, FrameType::ReloadLibrary, token, &p),
        WorkerCommand::Close => Ok(()),
    }
}

fn write_json_frame(stream: &mut TcpStream, frame_type: FrameType, token: &str, payload: &impl serde::Serialize) -> anyhow::Result<()> {
    let json = serde_json::to_vec(payload)?;
    let wire = encode_frame(frame_type as u8, token, &json)?;
    stream.write_all(&wire)?;
    stream.flush()?;
    Ok(())
}

/// Drops superseded `Render` frames within a queued batch while preserving non-render command ordering.
pub(crate) fn coalesce_commands(cmds: Vec<WorkerCommand>) -> Vec<WorkerCommand> {
    let mut out: Vec<WorkerCommand> = Vec::with_capacity(cmds.len());
    for cmd in cmds {
        if matches!(cmd, WorkerCommand::Close) {
            out.clear();
            out.push(WorkerCommand::Close);
            return out;
        }
        if matches!(cmd, WorkerCommand::Render(_)) && matches!(out.last(), Some(WorkerCommand::Render(_))) {
            *out.last_mut().unwrap() = cmd;
        } else {
            out.push(cmd);
        }
    }
    out
}

fn read_endpoint(path: &Path, expected_session: &str) -> Option<EndpointInfo> {
    let bytes = std::fs::read(path).ok()?;
    let ep: EndpointInfo = serde_json::from_slice(&bytes).ok()?;
    if ep.port == 0 || ep.token.is_empty() {
        return None;
    }
    if !expected_session.is_empty() && !ep.session_id.is_empty() && ep.session_id != expected_session {
        return None;
    }
    Some(ep)
}

fn read_new_log_lines(path: &Path, pos: &mut u64, partial: &mut String) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(meta) = f.metadata() else { return Vec::new() };
    if meta.len() <= *pos {
        return Vec::new();
    }
    if f.seek(SeekFrom::Start(*pos)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    *pos += buf.len() as u64;
    partial.push_str(&String::from_utf8_lossy(&buf));
    let mut lines = Vec::new();
    while let Some(idx) = partial.find('\n') {
        let line = partial[..idx].trim_end_matches('\r').to_string();
        partial.drain(..=idx);
        if !line.is_empty() {
            lines.push(line);
        }
    }
    // A line that never ends (a retry loop) keeps only its tail.
    if partial.len() > 64 * 1024 {
        let mut cut = partial.len() - 16 * 1024;
        while !partial.is_char_boundary(cut) {
            cut += 1;
        }
        partial.drain(..cut);
    }
    lines
}

/// Puts the hidden Unity (that process only, not what it starts: Unity's licensing client is shared with the editors
/// the person opens) in a job that Windows ends with this app, so a crash or a forced quit of N4N0 never leaves it
/// running. Off Windows the worker's own watchdog (`-orbitersPhotoshootParent`) does it.
pub(crate) fn end_with_app(child: &Child) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::sync::OnceLock;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        };
        // The handle stays open for the app's life and closes with it, which ends what is in the job. Not inheritable.
        static JOB: OnceLock<Option<usize>> = OnceLock::new();
        let job = JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
            let size = std::mem::size_of_val(&info) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size).ok()?;
            Some(job.0 as usize)
        });
        let Some(job) = *job else { return false };
        unsafe { AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle())) }.is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        true
    }
}

fn terminate_child(child: &mut Option<Child>, wait_gracefully: bool) {
    let Some(mut c) = child.take() else { return };
    if wait_gracefully {
        let start = Instant::now();
        while start.elapsed() < SHUTDOWN_WAIT {
            if matches!(c.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = c.kill();
    let _ = c.wait();
}

/// The pose pictures N4N0 keeps for `target` (the studio's card cache) that show the avatar as it is now: the renderer
/// leaves them out. Through the player, those made after its build was written (a new build is pictured again); through
/// Unity none, as before (the scene may have changed in any of its files: the editor sends them again, and the kept
/// ones show meanwhile).
fn kept_card_pictures(target: &AvatarTarget) -> Vec<super::protocol::SwatchRefDto> {
    let Some(built) = target.player.as_ref().and_then(|p| std::fs::metadata(&p.bundle).and_then(|m| m.modified()).ok()) else {
        return Vec::new();
    };
    let id = super::swatches::avatar_cache_id(&target.project, &target.blueprint_id, &target.scene, &target.path, &target.name);
    super::swatches::SwatchDiskCache::new(super::swatches::default_cache_dir())
        .kept_poses(&target.project, &id, built)
        .into_iter()
        .map(|key| super::protocol::SwatchRefDto { kind: "pose".into(), key }) // i18n: not shown (protocol key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photoshoot::protocol::{compute_proof, encode_binary, StateDto, WelcomePayload};
    use std::net::TcpListener;

    fn tiny_png(r: u8, g: u8, b: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([r, g, b, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    #[test]
    fn a_raw_picture_is_taken_as_it_is_and_an_encoded_one_is_still_read() {
        let meta = |format: &str, width, height| FrameMetaPayload { format: format.into(), width, height, ..serde_json::from_str(r#"{"seq":1,"width":0,"height":0}"#).unwrap() };
        let rgba: Vec<u8> = (0..4 * 3 * 4).map(|i| i as u8).collect();
        let raw = decode_frame(&meta(RAW_PIXELS, 4, 3), rgba.clone()).unwrap();
        assert_eq!((raw.width, raw.height, raw.rgba), (4, 3, rgba.clone()));
        assert!(decode_frame(&meta(RAW_PIXELS, 4, 4), rgba.clone()).is_err(), "bytes for another size are not shown");
        assert!(decode_frame(&meta(RAW_PIXELS, 0, 0), Vec::new()).is_err());
        let png = decode_frame(&meta("png", 4, 3), tiny_png(12, 34, 56)).unwrap();
        assert_eq!(&png.rgba[..4], &[12, 34, 56, 255]);
    }

    #[test]
    fn coalesces_consecutive_renders_and_preserves_order() {
        let r = |seq: u64| {
            WorkerCommand::Render(RenderPayload {
                seq,
                width: 320,
                height: 240,
                interactive: true,
                refit: false,
                force_blendshapes: false,
                pixels: String::new(),
                state: StateDto::default(),
            })
        };
        let out = coalesce_commands(vec![
            r(1),
            r(2),
            r(3),
            WorkerCommand::BeginTurn(SeqPayload { seq: 4 }),
            r(5),
            r(6),
        ]);
        assert_eq!(out.len(), 3);
        assert!(matches!(&out[0], WorkerCommand::Render(p) if p.seq == 3));
        assert!(matches!(&out[1], WorkerCommand::BeginTurn(p) if p.seq == 4));
        assert!(matches!(&out[2], WorkerCommand::Render(p) if p.seq == 6));
    }

    #[test]
    fn loopback_mock_server_handshake_render_swatch_capture_and_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "test-session-token-abc".to_string();
        let token_srv = token.clone();

        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            // 1. Answer Proof challenge
            let proof_req = read_frame(&mut sock).unwrap();
            assert_eq!(proof_req.frame_type, PROOF_TYPE);
            assert!(proof_req.token.is_empty());
            let tag = compute_proof(&token_srv, port, &proof_req.payload);
            sock.write_all(&encode_frame(PROOF_TYPE, "", &tag).unwrap()).unwrap();

            // 2. Receive Hello, reply Welcome
            let hello = read_frame(&mut sock).unwrap();
            assert_eq!(hello.frame_type, FrameType::Hello as u8);
            assert_eq!(hello.token, token_srv);
            let w = serde_json::to_vec(&WelcomePayload {
                protocol: VERSION,
                mode: "batch".into(),
                unity_version: "2022.3.22f1".into(),
                project_path: "C:/Fake".into(),
                writes: String::new(),
            })
            .unwrap();
            sock.write_all(&encode_frame(FrameType::Welcome as u8, "", &w).unwrap()).unwrap();

            // 3. Receive OpenAvatar, reply Catalog + initial Frame + Swatch
            let open = read_frame(&mut sock).unwrap();
            assert_eq!(open.frame_type, FrameType::OpenAvatar as u8);
            let open_p: OpenAvatarPayload = serde_json::from_slice(&open.payload).unwrap();
            assert_eq!(open_p.blueprint_id, "avtr_123");

            let cat = CatalogPayload {
                avatar_name: "N4N0".into(),
                blueprint_id: "avtr_123".into(),
                has_animator: true,
                ..Default::default()
            };
            sock.write_all(&encode_frame(FrameType::Catalog as u8, "", &serde_json::to_vec(&cat).unwrap()).unwrap())
                .unwrap();

            let png = tiny_png(12, 34, 56);
            let fmeta = FrameMetaPayload {
                seq: 0,
                width: 4,
                height: 3,
                format: "png".into(),
                ref_sheet: false,
                state: StateDto::default(),
                placement_per_frame: Some([0.8, 0.6]),
                ref_sheet_lift_per_view: 0.0,
                text_bounds: None,
                shot_colors: vec![[0.2, 0.6, 0.9]],
                unsettled: false,
                focus: 0.0,
            };
            sock.write_all(&encode_frame(FrameType::Frame as u8, "", &encode_binary(&fmeta, &png).unwrap()).unwrap())
                .unwrap();

            let smeta = SwatchMetaPayload { kind: "pose".into(), index: 0, key: "pose:0".into() };
            sock.write_all(&encode_frame(FrameType::Swatch as u8, "", &encode_binary(&smeta, &png).unwrap()).unwrap())
                .unwrap();

            // 4. Receive Capture, reply Captured
            let cap = read_frame(&mut sock).unwrap();
            assert_eq!(cap.frame_type, FrameType::Capture as u8);
            let cmeta = CapturedMetaPayload {
                seq: 7,
                kind: "thumbnail".into(),
                width: 4,
                height: 3,
                local_path: Some("C:/Fake/Assets/Orbiters/MyAvatar/Thumbnails/N4N0/shot.png".into()),
                arrangement_saved: true,
                warning: None,
                staged: Default::default(),
            };
            sock.write_all(&encode_frame(FrameType::Captured as u8, "", &encode_binary(&cmeta, &png).unwrap()).unwrap())
                .unwrap();

            // 5. Expect Bye
            let bye = read_frame(&mut sock).unwrap();
            assert_eq!(bye.frame_type, FrameType::Bye as u8);
        });

        let ep = EndpointInfo {
            protocol: VERSION,
            pid: 1,
            port,
            token,
            mode: "batch".into(),
            session_id: "s1".into(),
            project_path: "C:/Fake".into(),
            unity_version: "2022.3.22f1".into(),
        };
        let target = AvatarTarget {
            project: PathBuf::from("C:/Fake"),
            project_name: "Fake".into(),
            blueprint_id: "avtr_123".into(),
            scene: "Assets/Main.unity".into(),
            path: "N4N0".into(),
            name: "N4N0".into(),
            player: None,
            background_unity: true,
        };

        let worker = PhotoshootWorker::connect_endpoint(ep, target, || {});
        let mut got_ready = false;
        let mut got_frame = false;
        let mut got_swatch = false;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) && !(got_ready && got_frame && got_swatch) {
            for u in worker.drain() {
                match u {
                    WorkerUpdate::Phase(WorkerPhase::Ready { .. }) => got_ready = true,
                    WorkerUpdate::Frame { meta, image } => {
                        assert_eq!((image.width, image.height), (4, 3));
                        assert_eq!(&image.rgba[..4], &[12, 34, 56, 255]);
                        assert_eq!(meta.shot_colors.len(), 1);
                        got_frame = true;
                    }
                    WorkerUpdate::Swatch { meta, image } => {
                        assert_eq!(meta.key, "pose:0");
                        assert_eq!((image.width, image.height), (4, 3));
                        got_swatch = true;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got_ready && got_frame && got_swatch);

        assert!(worker.send(WorkerCommand::Capture(CapturePayload {
            seq: 7,
            kind: "thumbnail".into(),
            save_to_project: true,
            keep_arrangement: true,
            state: StateDto::default(),
        })));

        let mut got_captured = false;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) && !got_captured {
            for u in worker.drain() {
                if let WorkerUpdate::Captured { meta, png, .. } = u {
                    assert_eq!(meta.seq, 7);
                    assert!(meta.arrangement_saved);
                    assert!(!png.is_empty());
                    got_captured = true;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got_captured);

        worker.close_and_wait();
        server.join().unwrap();
    }

    /// A mock Unity that answers the proof and then welcomes with `protocol`.
    fn mock_unity_welcoming(protocol: u8) -> (EndpointInfo, std::thread::JoinHandle<TcpStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "tok-version".to_string();
        let t = token.clone();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req = read_frame(&mut sock).unwrap();
            sock.write_all(&encode_frame(PROOF_TYPE, "", &compute_proof(&t, port, &req.payload)).unwrap()).unwrap();
            let _hello = read_frame(&mut sock).unwrap();
            let w = serde_json::to_vec(&WelcomePayload { protocol, mode: "batch".into(), unity_version: String::new(), project_path: String::new(), writes: String::new() }).unwrap();
            sock.write_all(&encode_frame(FrameType::Welcome as u8, "", &w).unwrap()).unwrap();
            sock
        });
        let ep = EndpointInfo {
            protocol,
            pid: 1,
            port,
            token,
            mode: "batch".into(),
            session_id: "sv".into(),
            project_path: String::new(),
            unity_version: String::new(),
        };
        (ep, server)
    }

    /// The studio player writes nothing outside its cache: N4N0 puts its pictures in the project's thumbnail folder,
    /// refuses anything said to go elsewhere, and asks it to read its library again once library files are in place.
    #[test]
    fn the_players_staged_files_go_only_where_the_editor_writes() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Proj");
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(cache.join("staged/1")).unwrap();
        let staged_png = cache.join("staged/1/A thumbnail.png");
        std::fs::write(&staged_png, tiny_png(1, 2, 3)).unwrap();
        let thumbnails = project.join("Assets/Orbiters/MyAvatar/Thumbnails/A 1a2b3c");
        let stale = thumbnails.join("photoshoot old.png");
        std::fs::create_dir_all(&thumbnails).unwrap();
        std::fs::write(&stale, b"old").unwrap();
        std::fs::write(thumbnails.join("photoshoot old.png.meta"), b"meta").unwrap();
        let (ep, server) = mock_unity_welcoming(VERSION);
        let route = PlayerRoute { config: PlayerConfig { exe: dir.path().join("none.exe"), cache: cache.clone(), idle_quit: Duration::from_secs(60) }, bundle: dir.path().join("a.vrca"), object_id: "GlobalObjectId_V1-2-x-1-0".into() };
        let target = AvatarTarget { project: project.clone(), project_name: "Proj".into(), blueprint_id: "avtr_1".into(), scene: String::new(), path: String::new(), name: "A".into(), player: Some(route), background_unity: false };
        let worker = PhotoshootWorker::connect_endpoint(ep, target, || {});
        let mut sock = server.join().unwrap();
        let open: OpenAvatarPayload = serde_json::from_slice(&read_frame(&mut sock).unwrap().payload).unwrap();
        assert!(open.bundle.ends_with("a.vrca") && open.object_id.starts_with("GlobalObjectId") && open.project_path == project.to_string_lossy());

        let wanted = thumbnails.join("A thumbnail.png");
        let staged = StagedFiles {
            copy: vec![super::super::protocol::StagedCopy { from: staged_png.to_string_lossy().into(), to: wanted.to_string_lossy().into() }],
            remove: vec![stale.to_string_lossy().into()],
        };
        let meta = CapturedMetaPayload { seq: 1, kind: "thumbnail".into(), width: 1, height: 1, local_path: Some(wanted.to_string_lossy().into()), arrangement_saved: true, warning: None, staged };
        sock.write_all(&encode_frame(FrameType::Captured as u8, "", &encode_binary(&meta, &tiny_png(1, 2, 3)).unwrap()).unwrap()).unwrap();

        let outside = dir.path().join("elsewhere.png");
        let bad = StagedFiles { copy: vec![super::super::protocol::StagedCopy { from: staged_png.to_string_lossy().into(), to: outside.to_string_lossy().into() }], remove: vec![] };
        let meta = CapturedMetaPayload { seq: 2, kind: "thumbnail".into(), width: 1, height: 1, local_path: Some(outside.to_string_lossy().into()), arrangement_saved: true, warning: None, staged: bad };
        sock.write_all(&encode_frame(FrameType::Captured as u8, "", &encode_binary(&meta, &tiny_png(1, 2, 3)).unwrap()).unwrap()).unwrap();

        let change = LibraryChangePayload { kind: "pose".into(), select: "x".into(), files: StagedFiles::default() };
        sock.write_all(&encode_frame(FrameType::LibraryChange as u8, "", &serde_json::to_vec(&change).unwrap()).unwrap()).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let reload = read_frame(&mut sock).unwrap();
        assert_eq!(reload.frame_type, FrameType::ReloadLibrary as u8);
        assert_eq!(serde_json::from_slice::<ReloadLibraryPayload>(&reload.payload).unwrap().select, "x");

        let start = Instant::now();
        let mut captured = vec![];
        while start.elapsed() < Duration::from_secs(5) && captured.len() < 2 {
            for u in worker.drain() {
                if let WorkerUpdate::Captured { meta, .. } = u {
                    captured.push(meta);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(captured.len(), 2);
        assert!(wanted.is_file() && captured[0].warning.is_none() && captured[0].local_path.is_some());
        assert!(!stale.exists() && !thumbnails.join("photoshoot old.png.meta").exists(), "the older copy goes with its .meta");
        assert!(!outside.exists() && captured[1].local_path.is_none() && captured[1].warning.is_some(), "{:?}", captured[1]);
        drop(sock);
        worker.close_and_wait();
    }

    /// ST07: nothing the studio does on its own starts Unity. Every probe the opening can meet (an editor open, gone, the
    /// project locked, the Toolkit missing or old) with no press for Unity in the background spawns no Unity; only that
    /// press does, and an open editor is attached to, not launched.
    #[test]
    fn only_the_persons_press_starts_unity_in_the_background() {
        use super::super::lifecycle::{PackageStatus, MIN_TOOLKIT_VERSION};
        let packages = [
            PackageStatus::Ready { version: MIN_TOOLKIT_VERSION.to_string() },
            PackageStatus::Missing { required: MIN_TOOLKIT_VERSION },
            PackageStatus::Outdated { installed: "0.5.0".into(), required: MIN_TOOLKIT_VERSION },
        ];
        let target = |background_unity: bool| AvatarTarget { project: PathBuf::from("P"), project_name: "P".into(), blueprint_id: "avtr_a".into(), scene: String::new(), path: String::new(), name: "A".into(), player: None, background_unity };
        for package in &packages {
            for editor in [None, Some(4242)] {
                for lock_held in [false, true] {
                    let probe = ProjectProbe { package: package.clone(), open_editor_pid: editor, lock_held, missing_unity_reason: None };
                    let action = start_action(&mut WorkerMachine::default(), &target(false), probe.clone());
                    assert_ne!(action, Some(WorkerAction::SpawnBatchUnity), "Unity started unasked: {probe:?}");
                    if editor.is_some() && matches!(package, PackageStatus::Ready { .. }) {
                        assert_eq!(action, Some(WorkerAction::WriteAttachRequest { editor_pid: 4242 }), "the open editor is used");
                    }
                }
            }
        }
        let asked = ProjectProbe { package: packages[0].clone(), open_editor_pid: None, lock_held: false, missing_unity_reason: None };
        assert_eq!(start_action(&mut WorkerMachine::default(), &target(true), asked), Some(WorkerAction::SpawnBatchUnity));
    }

    /// Files left in `dir` other than `keep`: the set leaves nothing of its own behind.
    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect()
    }

    /// ST03: a set of staged files where one step fails changes nothing. A second copy that cannot be written leaves the
    /// first file as it was and no part behind.
    #[test]
    fn a_staged_set_that_fails_halfway_leaves_every_file_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let (project, cache, library) = (dir.path().join("P"), dir.path().join("cache"), dir.path().join("lib"));
        let places = StagePlaces::at(&project, &cache, &library);
        let thumbs = project.join("Assets/Orbiters/MyAvatar/Thumbnails/A");
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let (new1, new2) = (cache.join("1.png"), cache.join("2.png"));
        std::fs::write(&new1, b"new one").unwrap();
        std::fs::write(&new2, b"new two").unwrap();
        let first = thumbs.join("first.png");
        std::fs::write(&first, b"old one").unwrap();
        // The second's folder cannot be made: a file has its name.
        std::fs::write(thumbs.join("blocked"), b"a file").unwrap();
        let second = thumbs.join("blocked").join("second.png");
        let copy = |from: &Path, to: &Path| super::super::protocol::StagedCopy { from: from.to_string_lossy().into(), to: to.to_string_lossy().into() };
        let staged = StagedFiles { copy: vec![copy(&new1, &first), copy(&new2, &second)], remove: vec![] };
        assert!(places.apply(&staged, &[]).is_err());
        assert_eq!(std::fs::read(&first).unwrap(), b"old one", "the first file is as it was");
        assert!(leftovers(&thumbs).is_empty(), "{:?}", leftovers(&thumbs));
    }

    /// ST03 (Windows: a file held open without delete sharing, as Unity or an image viewer may): the old picture cannot
    /// go, so its `.meta` stays with it, the new picture does not replace the first, and the studio is told.
    #[cfg(windows)]
    #[test]
    fn a_picture_that_cannot_be_removed_keeps_its_meta_and_the_set_is_undone() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (project, cache, library) = (dir.path().join("P"), dir.path().join("cache"), dir.path().join("lib"));
        let places = StagePlaces::at(&project, &cache, &library);
        let thumbs = project.join("Assets/Orbiters/MyAvatar/Thumbnails/A");
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let staged_png = cache.join("new.png");
        std::fs::write(&staged_png, b"new").unwrap();
        let wanted = thumbs.join("A thumbnail.png");
        std::fs::write(&wanted, b"previous").unwrap();
        let old = thumbs.join("photoshoot old.png");
        std::fs::write(&old, b"old").unwrap();
        std::fs::write(thumbs.join("photoshoot old.png.meta"), b"guid: 1").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 /* FILE_SHARE_READ only */).open(&old).unwrap();
        let staged = StagedFiles {
            copy: vec![super::super::protocol::StagedCopy { from: staged_png.to_string_lossy().into(), to: wanted.to_string_lossy().into() }],
            remove: vec![old.to_string_lossy().into()],
        };
        let said = places.apply(&staged, &[]);
        drop(held);
        assert!(said.is_err(), "a removal that failed is said");
        assert!(old.is_file(), "the old picture is still there");
        assert_eq!(std::fs::read(thumbs.join("photoshoot old.png.meta")).unwrap(), b"guid: 1", "its .meta stays with it");
        assert_eq!(std::fs::read(&wanted).unwrap(), b"previous", "nothing of the set went in");
        assert!(leftovers(&thumbs).is_empty(), "{:?}", leftovers(&thumbs));
        // Released, the same set goes in whole, the old picture with its .meta.
        places.apply(&staged, &[]).unwrap();
        assert_eq!(std::fs::read(&wanted).unwrap(), b"new");
        assert!(!old.exists() && !thumbs.join("photoshoot old.png.meta").exists());
        assert!(leftovers(&thumbs).is_empty(), "{:?}", leftovers(&thumbs));
    }

    #[test]
    fn staged_files_come_only_from_the_cache_or_what_the_person_chose() {
        let dir = tempfile::tempdir().unwrap();
        let (project, cache, library) = (dir.path().join("P"), dir.path().join("cache"), dir.path().join("lib"));
        let places = StagePlaces::at(&project, &cache, &library);
        std::fs::create_dir_all(&cache).unwrap();
        let picture = dir.path().join("mine.png");
        std::fs::write(&picture, b"png").unwrap();
        let copy = |from: &Path, to: &Path| StagedFiles { copy: vec![super::super::protocol::StagedCopy { from: from.to_string_lossy().into(), to: to.to_string_lossy().into() }], remove: vec![] };
        let into_library = library.join("Backgrounds/mine.png");
        assert!(places.apply(&copy(&picture, &into_library), &[]).is_err(), "not chosen");
        assert!(places.apply(&copy(&picture, &into_library), std::slice::from_ref(&picture)).is_ok());
        assert!(into_library.is_file());
        let sneaky = project.join("Assets/Orbiters/MyAvatar/Thumbnails/../../../../evil.txt");
        assert!(places.apply(&copy(&picture, &sneaky), std::slice::from_ref(&picture)).is_err());
        assert!(places.apply(&copy(&picture, &project.join("Assets/Orbiters/MyAvatar/Thumbnails")), std::slice::from_ref(&picture)).is_err(), "not the folder itself");
        let remove = StagedFiles { copy: vec![], remove: vec![project.join("Assets/Scene.unity").to_string_lossy().into()] };
        assert!(places.apply(&remove, &[]).is_err());
    }

    #[test]
    fn another_protocol_version_ends_the_handshake_with_a_plain_update_message() {
        for (theirs, says) in [(VERSION + 1, "Update N4N0"), (VERSION - 1, "Update Orbiters Toolkit")] {
            let (ep, server) = mock_unity_welcoming(theirs);
            let mut client = TcpStream::connect(("127.0.0.1", ep.port)).unwrap();
            let err = perform_handshake(&mut client, &ep).unwrap_err().to_string();
            assert!(err.contains(says), "{theirs}: {err}");
            drop(server.join().unwrap());
        }
        // The same version passes.
        let (ep, server) = mock_unity_welcoming(VERSION);
        let mut client = TcpStream::connect(("127.0.0.1", ep.port)).unwrap();
        perform_handshake(&mut client, &ep).unwrap();
        drop(server.join().unwrap());
    }

    #[test]
    fn a_log_growing_on_one_line_still_counts_as_progress() {
        let dir = std::env::temp_dir().join(format!("ps-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("unity.log");
        std::fs::write(&log, "Compiling\nRetrying.").unwrap();
        let (mut pos, mut partial) = (0u64, String::new());
        assert_eq!(read_new_log_lines(&log, &mut pos, &mut partial), vec!["Compiling".to_string()]);
        let first = pos;
        std::fs::write(&log, format!("Compiling\nRetrying.{}", "Retrying.".repeat(20_000))).unwrap();
        assert!(read_new_log_lines(&log, &mut pos, &mut partial).is_empty(), "no line ended");
        assert!(pos > first, "the read position moves, which the start counts as life");
        assert!(partial.len() <= 64 * 1024, "an endless line keeps only its tail");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_unity_window_opening_the_project_is_told_once_each() {
        let mut told = None;
        assert!(!should_tell_about_editor(None, &mut told));
        assert!(should_tell_about_editor(Some(7), &mut told));
        assert!(!should_tell_about_editor(Some(7), &mut told), "the same Unity is not told about twice");
        assert!(!should_tell_about_editor(None, &mut told));
        assert!(should_tell_about_editor(Some(7), &mut told), "opened again after it went away");
        assert!(should_tell_about_editor(Some(9), &mut told), "another Unity");
    }

    #[test]
    fn an_unreadable_capture_still_ends_the_wait_with_an_error() {
        let (ep, server) = mock_unity_welcoming(VERSION);
        let target = AvatarTarget {
            project: PathBuf::from("C:/Fake"),
            project_name: "Fake".into(),
            blueprint_id: "avtr_1".into(),
            scene: String::new(),
            path: String::new(),
            name: "A".into(),
            player: None,
            background_unity: true,
        };
        let worker = PhotoshootWorker::connect_endpoint(ep, target, || {});
        let mut sock = server.join().unwrap();
        let _open = read_frame(&mut sock).unwrap();
        let meta = CapturedMetaPayload { seq: 1, kind: "thumbnail".into(), width: 4, height: 3, local_path: None, arrangement_saved: false, warning: None, staged: Default::default() };
        sock.write_all(&encode_frame(FrameType::Captured as u8, "", &encode_binary(&meta, b"not a png").unwrap()).unwrap()).unwrap();
        let start = Instant::now();
        let mut got = None;
        while start.elapsed() < Duration::from_secs(5) && got.is_none() {
            for u in worker.drain() {
                if let WorkerUpdate::Error(e) = u {
                    got = Some(e);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.map(|e| e.code).as_deref(), Some("capture_unreadable"));
        drop(sock);
        worker.close_and_wait();
    }

    /// A build the player refuses (Quest, a newer Unity) ends the opening at once with the player's words, not with "timed
    /// out" 30 s later (batch 1211, seen with a real Quest bundle and a newer-Unity one).
    #[test]
    fn a_refused_build_ends_the_opening_at_once_in_the_players_words() {
        let (ep, server) = mock_unity_welcoming(VERSION);
        let target = AvatarTarget {
            project: PathBuf::from("C:/Fake"),
            project_name: "Fake".into(),
            blueprint_id: "avtr_1".into(),
            scene: String::new(),
            path: String::new(),
            name: "A".into(),
            player: None,
            background_unity: true,
        };
        let worker = PhotoshootWorker::connect_endpoint(ep, target, || {});
        let mut sock = server.join().unwrap();
        let _open = read_frame(&mut sock).unwrap();
        let words = "This build can't be opened here: it was made for another platform (such as Quest).";
        let err = ErrorPayload { seq: 0, code: "bundle_refused".into(), message: words.into() };
        sock.write_all(&encode_frame(FrameType::Error as u8, "", &serde_json::to_vec(&err).unwrap()).unwrap()).unwrap();
        let start = Instant::now();
        let mut failed = None;
        while start.elapsed() < Duration::from_secs(5) && failed.is_none() {
            for u in worker.drain() {
                if let WorkerUpdate::Phase(WorkerPhase::Failed { message }) = u {
                    failed = Some(message);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(failed.as_deref(), Some(words));
        assert!(start.elapsed() < Duration::from_secs(3), "at once, not after the load's wait");
        drop(sock);
        worker.close_and_wait();
    }

    /// The hidden Unity of a studio just closed still holds the project's lock for a few seconds: a new start waits for
    /// it instead of saying the project is locked.
    #[cfg(windows)]
    #[test]
    fn a_start_waits_for_a_lock_that_no_editor_holds_to_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Proj");
        std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
        // A Unity version no computer has: once the lock goes the start fails on it, never starting a real Unity.
        std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 1.0.0f1\n").unwrap();
        std::fs::create_dir_all(p.join("Packages/orbiters.toolkit")).unwrap();
        std::fs::write(p.join("Packages/orbiters.toolkit/package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.15"}"#).unwrap();
        std::fs::create_dir_all(p.join("Temp")).unwrap();
        let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(p.join("Temp/UnityLockfile")).unwrap();
        assert!(crate::unity_open(&p));
        let target = AvatarTarget { project: p.clone(), project_name: "Proj".into(), blueprint_id: String::new(), scene: String::new(), path: String::new(), name: "A".into(), player: None, background_unity: true };
        let worker = PhotoshootWorker::start(target, || {});
        std::thread::sleep(Duration::from_millis(1500));
        drop(lock);
        let start = Instant::now();
        let mut last = None;
        while start.elapsed() < Duration::from_secs(20) && !worker.is_finished() {
            for u in worker.drain() {
                if let WorkerUpdate::Phase(ph) = u {
                    last = Some(ph);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for u in worker.drain() {
            if let WorkerUpdate::Phase(ph) = u {
                last = Some(ph);
            }
        }
        assert!(matches!(last, Some(WorkerPhase::Failed { .. })), "{last:?}");
        assert!(start.elapsed() < Duration::from_secs(12), "it went on once the lock was released");
    }

    /// Unity is never started hidden unless the person asked: with no editor open, the studio says so and starts none.
    #[test]
    fn unity_is_not_started_in_the_background_unasked() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Proj");
        std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
        std::fs::create_dir_all(p.join("Assets")).unwrap();
        std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 1.0.0f1\n").unwrap();
        std::fs::create_dir_all(p.join("Packages/orbiters.toolkit")).unwrap();
        std::fs::write(p.join("Packages/orbiters.toolkit/package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.15"}"#).unwrap();
        let target = AvatarTarget { project: p.clone(), project_name: "Proj".into(), blueprint_id: String::new(), scene: String::new(), path: String::new(), name: "A".into(), player: None, background_unity: false };
        let worker = PhotoshootWorker::start(target, || {});
        let start = Instant::now();
        let mut phases = vec![];
        while start.elapsed() < Duration::from_secs(10) && !worker.is_finished() {
            phases.extend(worker.drain().into_iter().filter_map(|u| if let WorkerUpdate::Phase(ph) = u { Some(ph) } else { None }));
            std::thread::sleep(Duration::from_millis(20));
        }
        phases.extend(worker.drain().into_iter().filter_map(|u| if let WorkerUpdate::Phase(ph) = u { Some(ph) } else { None }));
        assert!(!phases.iter().any(|ph| matches!(ph, WorkerPhase::StartingBatch { .. })), "{phases:?}");
        assert!(matches!(phases.last(), Some(WorkerPhase::Failed { message }) if message.contains("Open the project in Unity")), "{phases:?}");
    }

    /// End to end against a real Unity, by hand only (`--ignored`, never in the release gate): a project copy named by
    /// `ORBITERS_PHOTOSHOOT_E2E` (with Orbiters Toolkit carrying the photoshoot worker), its first avatar as the
    /// projects page lists it; writes timings and the pictures to `ORBITERS_PHOTOSHOOT_E2E_OUT`. Starts Unity in the
    /// background exactly as the studio does, renders, changes pose, light and background, captures 1200 × 900 without
    /// saving anything in the project, closes, and checks no Unity is left on the project.
    #[test]
    #[ignore]
    fn e2e_real_unity() {
        let Some(project) = std::env::var_os("ORBITERS_PHOTOSHOOT_E2E").map(PathBuf::from) else { return };
        let out = std::env::var_os("ORBITERS_PHOTOSHOOT_E2E_OUT").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&out).unwrap();
        let mut report = String::new();
        let mut cache = crate::avatars::SceneCache::default();
        let avatars = crate::avatars::in_project(&project, &mut cache);
        let a = avatars.iter().find(|a| a.id.starts_with("avtr_")).expect("an avatar").clone();
        report += &format!("avatar {} {} {} {}\n", a.id, a.name, a.scene, a.path);
        let target = AvatarTarget {
            project: project.clone(),
            project_name: "e2e".into(),
            blueprint_id: a.id.clone(),
            scene: a.scene.clone(),
            path: a.path.clone(),
            name: a.name.clone(),
            player: None,
            background_unity: true,
        };
        let t0 = Instant::now();
        let worker = PhotoshootWorker::start(target, || {});
        let save_png = |name: &str, img: &DecodedImage| {
            let rgba = image::RgbaImage::from_raw(img.width, img.height, img.rgba.clone()).unwrap();
            rgba.save(out.join(name)).unwrap();
        };
        let mut phases = Vec::new();
        let mut catalog = None;
        let mut frames = 0;
        let mut first_frame = None;
        let mut log = None;
        fn wait(worker: &PhotoshootWorker, limit: Duration, done: &mut dyn FnMut(WorkerUpdate) -> bool) -> bool {
            let start = Instant::now();
            while start.elapsed() < limit {
                for u in worker.drain() {
                    if done(u) {
                        return true;
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            false
        }
        let ready = wait(&worker, Duration::from_secs(45 * 60), &mut |u| {
            match u {
                WorkerUpdate::Phase(p) => {
                    phases.push(format!("{:>7.1}s {:?}", t0.elapsed().as_secs_f32(), p));
                    if matches!(p, WorkerPhase::Failed { .. } | WorkerPhase::Crashed { .. } | WorkerPhase::TimedOut { .. } | WorkerPhase::NeedsPackage(_) | WorkerPhase::ProjectLocked) {
                        return true;
                    }
                }
                WorkerUpdate::LogPath(p) => log = Some(p),
                WorkerUpdate::Catalog(c) => catalog = Some(c),
                WorkerUpdate::Frame { image, .. } => {
                    frames += 1;
                    if first_frame.is_none() {
                        first_frame = Some(t0.elapsed());
                        save_png("e2e-first-frame.png", &image);
                    }
                }
                WorkerUpdate::Error(e) => phases.push(format!("error {} {}", e.code, e.message)),
                _ => {}
            }
            first_frame.is_some() && catalog.is_some()
        });
        report += &phases.join("\n");
        report += &format!("\nlog {log:?}\nfirst frame after {:?}\n", first_frame);
        std::fs::write(out.join("e2e-report.txt"), &report).unwrap();
        assert!(ready, "{report}");
        let cat = catalog.unwrap();
        report += &format!("catalog: {} poses, {} lights, {} backgrounds, {} blendshapes, {} fonts\n", cat.poses.len(), cat.lights.len(), cat.backgrounds.len(), cat.blendshapes.len(), cat.fonts.len());
        // Interactive then settled renders after a pose, light and background change, timed.
        let mut state = cat.initial_state.clone();
        state.body_pose_index = cat.poses.len().saturating_sub(1).min(2);
        state.light_preset_index = cat.lights.len().saturating_sub(1).min(3);
        state.background_index = cat.backgrounds.len().saturating_sub(1).min(1);
        state.text.value = "N4N0".into();
        for (seq, interactive) in [(100u64, true), (101, false)] {
            let t = Instant::now();
            let size = if interactive { (320, 240) } else { (512, 384) };
            worker.send(WorkerCommand::Render(RenderPayload { seq, width: size.0, height: size.1, interactive, refit: false, force_blendshapes: false, pixels: RAW_PIXELS.into(), state: state.clone() }));
            let mut got = None;
            assert!(wait(&worker, Duration::from_secs(60), &mut |u| {
                if let WorkerUpdate::Frame { meta, image } = u {
                    if meta.seq == seq {
                        got = Some(image);
                        return true;
                    }
                }
                false
            }), "render {seq}");
            report += &format!("render {seq} ({}x{}) in {:?}\n", size.0, size.1, t.elapsed());
            save_png(&format!("e2e-render-{seq}.png"), got.as_ref().unwrap());
        }
        let t = Instant::now();
        worker.send(WorkerCommand::Capture(CapturePayload { seq: 200, kind: "thumbnail".into(), save_to_project: false, keep_arrangement: false, state: state.clone() }));
        let mut cap = None;
        assert!(wait(&worker, Duration::from_secs(120), &mut |u| {
            if let WorkerUpdate::Captured { meta, png, image } = u {
                cap = Some((meta, png, image));
                return true;
            }
            false
        }), "capture");
        let (meta, png, image) = cap.unwrap();
        report += &format!("capture {}x{} ({} bytes PNG) in {:?}, local {:?}\n", image.width, image.height, png.len(), t.elapsed(), meta.local_path);
        std::fs::write(out.join("e2e-capture.png"), &png).unwrap();
        assert_eq!((image.width, image.height), (1200, 900));
        let t = Instant::now();
        worker.close_and_wait();
        report += &format!("closed in {:?}\n", t.elapsed());
        let attached = phases.iter().any(|p| p.contains("Ready { mode: Attached }"));
        report += &format!("mode: {}\n", if attached { "attached to the open editor" } else { "hidden batch Unity" });
        if attached {
            // The person's editor must still be there, on the project, after the studio closed.
            std::thread::sleep(Duration::from_secs(2));
            let still = crate::editor::of(&crate::editor::running(), &project, crate::unity_open(&project)).is_some();
            report += &format!("editor still open after close: {still}\n");
            std::fs::write(out.join("e2e-report.txt"), &report).unwrap();
            assert!(still, "{report}");
            return;
        }
        // No Unity may be left on the project.
        let gone = Instant::now();
        let mut left = true;
        while gone.elapsed() < Duration::from_secs(20) {
            let mut system = sysinfo::System::new();
            system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
            let needle = project.to_string_lossy().to_lowercase().replace('\\', "/");
            left = system.processes().values().any(|p| {
                p.cmd().iter().any(|a| a.to_string_lossy().to_lowercase().replace('\\', "/").contains(&needle))
            });
            if !left {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        report += &format!("no process on the project after {:?}: {}\n", gone.elapsed(), !left);
        std::fs::write(out.join("e2e-report.txt"), &report).unwrap();
        assert!(!left, "{report}");
    }

    #[test]
    fn handshake_rejects_wrong_server_proof_without_sending_token() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen_second_frame = Arc::new(AtomicBool::new(false));
        let seen_srv = Arc::clone(&seen_second_frame);

        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req = read_frame(&mut sock).unwrap();
            assert_eq!(req.frame_type, PROOF_TYPE);
            // Bogus proof
            sock.write_all(&encode_frame(PROOF_TYPE, "", &[0u8; 32]).unwrap()).unwrap();
            // Client must disconnect without ever sending the session token.
            let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
            if read_frame(&mut sock).is_ok() {
                seen_srv.store(true, Ordering::Release);
            }
        });

        let ep = EndpointInfo {
            protocol: VERSION,
            pid: 1,
            port,
            token: "top-secret-token".into(),
            mode: "batch".into(),
            session_id: "s2".into(),
            project_path: "C:/Fake".into(),
            unity_version: "2022.3.22f1".into(),
        };
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        assert!(perform_handshake(&mut client, &ep).is_err());
        drop(client);
        server.join().unwrap();
        assert!(!seen_second_frame.load(Ordering::Acquire));
    }
}
