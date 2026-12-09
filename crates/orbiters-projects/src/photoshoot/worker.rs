//! Background Unity photoshoot worker manager:
//! - probes package version, open interactive editor, lock file, and Unity editor binary;
//! - either attaches to an open interactive Unity editor via `UserSettings/Orbiters/Photoshoot/attach.json`
//!   or starts a hidden batch-mode Unity worker (`-batchmode -executeMethod ...RunBatch`, without `-nographics`);
//! - connects over loopback TCP (`127.0.0.1`), verifies the server's HMAC-SHA256 proof before sending the token,
//!   coalesces rapid interactive `Render` frames, decodes images off the UI thread, and tears down cleanly.

use super::lifecycle::{
    check_toolkit_package, ProjectProbe, StartupStage, WorkerAction, WorkerEvent, WorkerMachine, WorkerMode, WorkerPhase,
    ATTACH_TIMEOUT, BATCH_START_TIMEOUT, CONNECT_TIMEOUT,
};
use super::protocol::{
    decode_binary, encode_frame, read_frame, verify_proof, ApplyPresetPayload, AssetPathPayload, AttachRequest, ByePayload,
    CapturePayload, CapturedMetaPayload, CatalogPayload, EndpointInfo, ErrorPayload, FrameMetaPayload, FrameType,
    HelloPayload, KeepArrangementPayload, OpenAvatarPayload, PathPayload, RenderPayload, ResetFramingPayload, SeqPayload,
    StateUpdatedPayload, SwatchMetaPayload, PROOF_TYPE, VERSION,
};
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
    Close,
}

/// Updates pushed from the worker thread to the UI.
#[derive(Clone, Debug)]
pub enum WorkerUpdate {
    Phase(WorkerPhase),
    LogPath(PathBuf),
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
            let _ = std::fs::remove_file(p);
        }
        if let Some(p) = self.attach.take() {
            let _ = std::fs::remove_file(p);
        }
        if !self.keep_log {
            if let Some(p) = self.log.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn run_worker(
    target: AvatarTarget,
    cmd_rx: Receiver<WorkerCommand>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let mut machine = WorkerMachine::default();
    let (probe, editor_program) = probe_project(&target);
    let action = machine.step(WorkerEvent::Start(probe));
    emit(&update_tx, &repaint, WorkerUpdate::Phase(machine.phase.clone()));

    let mut temp = TempFiles { endpoint: None, attach: None, log: None, keep_log: false };
    let mut child: Option<Child> = None;

    let session_id = uuid::Uuid::new_v4().to_string();
    let dir = session_dir();
    let _ = std::fs::create_dir_all(&dir);

    let endpoint_path = dir.join(format!("endpoint-{session_id}.json"));
    let _ = std::fs::remove_file(&endpoint_path);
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
            let log_path = dir.join(format!("unity-{session_id}.log"));
            let _ = std::fs::remove_file(&log_path);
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
                .arg("-logFile")
                .arg(&log_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            match cmd.spawn() {
                Ok(c) => child = Some(c),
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
            for line in read_new_log_lines(lp, &mut log_pos, &mut log_partial) {
                let _ = machine.step(WorkerEvent::LogLine(line));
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
        let elapsed = phase_start.elapsed();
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
        // Keep waiting up to the machine's timeout limits.
        let _ = (ATTACH_TIMEOUT, BATCH_START_TIMEOUT);
    };

    run_connected_session(endpoint, target, machine, child, temp, cmd_rx, update_tx, repaint);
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

    let reader_handle = std::thread::Builder::new()
        .name("photoshoot-reader".into())
        .spawn(move || {
            reader_loop(reader_stream, stopping_reader, tx_reader, repaint_reader, signal_tx);
        })
        .ok();

    let mut phase_start = Instant::now();
    let mut last_phase = machine.phase.clone();

    loop {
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
                ReaderSignal::Disconnected(why) => {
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
            if let Err(e) = send_command(&mut stream, &endpoint.token, cmd) {
                temp.keep_log = true;
                let _ = machine.step(WorkerEvent::TransportError(tr!("Lost connection to Unity: {why}", why = e)));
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
    Ok(())
}

fn reader_loop(
    mut stream: TcpStream,
    stopping: Arc<AtomicBool>,
    update_tx: Sender<WorkerUpdate>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    signal_tx: Sender<ReaderSignal>,
) {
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
                    if let Ok(image) = decode_image(&bytes) {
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
                if let Ok((meta, png)) = decode_binary::<CapturedMetaPayload>(&frame.payload) {
                    if let Ok(image) = decode_image(&png) {
                        emit(&update_tx, &repaint, WorkerUpdate::Captured { meta, png, image });
                    }
                }
            }
            FrameType::StateUpdated => {
                if let Ok(updated) = serde_json::from_slice::<StateUpdatedPayload>(&frame.payload) {
                    emit(&update_tx, &repaint, WorkerUpdate::StateUpdated(updated));
                }
            }
            FrameType::Error => {
                if let Ok(err) = serde_json::from_slice::<ErrorPayload>(&frame.payload) {
                    emit(&update_tx, &repaint, WorkerUpdate::Error(err));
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
    lines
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
    fn coalesces_consecutive_renders_and_preserves_order() {
        let r = |seq: u64| {
            WorkerCommand::Render(RenderPayload {
                seq,
                width: 320,
                height: 240,
                interactive: true,
                refit: false,
                force_blendshapes: false,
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
