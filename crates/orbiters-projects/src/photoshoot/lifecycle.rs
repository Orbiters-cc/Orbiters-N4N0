//! Pure lifecycle state machine, package version check, and Unity log progress parser for the photoshoot worker.

use super::protocol::EndpointInfo;
use orbiters_i18n::{tr, tr_ctx};
use std::path::Path;
use std::time::Duration;

/// Minimum `orbiters.toolkit` package version required for remote photoshoot rendering.
pub const MIN_TOOLKIT_VERSION: &str = "0.5.15";
pub const TOOLKIT_PACKAGE: &str = "orbiters.toolkit";
pub const MY_AVATAR_PACKAGE: &str = "orbiters.myavatar";

/// How long we wait for an open interactive Unity editor to answer an attach request.
pub const ATTACH_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a starting batch-mode Unity may stay quiet (nothing new in its log) before the start is given up: one
/// script compile step on a busy PC was measured silent for over six minutes.
pub const BATCH_START_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The longest a batch-mode start may take however busy its log is (a first import of a large project).
pub const BATCH_HARD_LIMIT: Duration = Duration::from_secs(45 * 60);
/// How long we wait for TCP connect + avatar load once the endpoint file is written.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether the project has a recent enough `orbiters.toolkit` installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageStatus {
    Ready { version: String },
    Outdated { installed: String, required: &'static str },
    Missing { required: &'static str },
}

/// The wait a batch start is judged by: how long Unity's log has been quiet, so a first import or a long compile that
/// keeps writing is never cut off, until [`BATCH_HARD_LIMIT`] since the start.
pub fn startup_wait(since_start: Duration, since_output: Duration) -> Duration {
    if since_start >= BATCH_HARD_LIMIT {
        since_output.max(BATCH_START_TIMEOUT)
    } else {
        since_output
    }
}

/// Checks `Packages/orbiters.toolkit/package.json`, falling back to `Packages/vpm-manifest.json` locked version.
/// Also accepts an in-tree development checkout whose `PhotoshootRemote.cs` is already present.
pub fn check_toolkit_package(project: &Path) -> PackageStatus {
    let pkg_root = project.join("Packages").join(TOOLKIT_PACKAGE);
    let installed = toolkit_version(project);
    let has_remote_entry = pkg_root.join("Editor/Photoshoot/PhotoshootRemote.cs").is_file();
    match installed {
        Some(v) if version_at_least(&v, MIN_TOOLKIT_VERSION) || has_remote_entry => PackageStatus::Ready { version: v },
        Some(v) => PackageStatus::Outdated { installed: v, required: MIN_TOOLKIT_VERSION },
        None => PackageStatus::Missing { required: MIN_TOOLKIT_VERSION },
    }
}

/// The Toolkit in the project's folder, else the one its list locks.
pub fn toolkit_version(project: &Path) -> Option<String> {
    read_package_version(&project.join("Packages").join(TOOLKIT_PACKAGE).join("package.json"))
        .or_else(|| read_locked_version(&project.join("Packages/vpm-manifest.json"), TOOLKIT_PACKAGE))
}

fn read_package_version(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    json.get("version")?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn read_locked_version(path: &Path, package: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    json.get("locked")?.get(package)?.get("version")?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Parses a `major.minor.patch` prefix (ignoring any `-prerelease` or `+build` suffix for ordering, with prerelease
/// considered lower than the matching stable release unless the numbers strictly exceed).
pub fn parse_semver(s: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = s.trim().trim_start_matches('v');
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, !p.is_empty()),
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch, pre))
}

pub fn version_at_least(installed: &str, required: &str) -> bool {
    let (Some((imaj, imin, ipat, ipre)), Some((rmaj, rmin, rpat, rpre))) = (parse_semver(installed), parse_semver(required)) else {
        return false;
    };
    match (imaj, imin, ipat).cmp(&(rmaj, rmin, rpat)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => !ipre || rpre,
    }
}

/// What the batch Unity worker is doing while starting up, parsed from its log file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupStage {
    StartingUnity,
    LoadingPackages,
    ImportingAssets,
    CompilingScripts,
    OpeningScene,
    StartingWorker,
    Connecting,
    LoadingAvatar,
}

impl StartupStage {
    pub fn label(self) -> &'static str {
        match self {
            Self::StartingUnity => tr("Starting Unity in the background…"),
            Self::LoadingPackages => tr("Loading project packages…"),
            Self::ImportingAssets => tr("Importing project assets…"),
            Self::CompilingScripts => tr("Compiling project scripts…"),
            Self::OpeningScene => tr("Opening the avatar's scene…"),
            Self::StartingWorker => tr("Starting photoshoot studio…"),
            Self::Connecting => tr("Connecting to Unity…"),
            Self::LoadingAvatar => tr("Loading avatar…"),
        }
    }

    /// Rough progress (0.0..1.0) shown in the modal's loading bar.
    pub fn progress(self) -> f32 {
        match self {
            Self::StartingUnity => 0.10,
            Self::LoadingPackages => 0.25,
            Self::ImportingAssets => 0.42,
            Self::CompilingScripts => 0.58,
            Self::OpeningScene => 0.72,
            Self::StartingWorker => 0.80,
            Self::Connecting => 0.88,
            Self::LoadingAvatar => 0.94,
        }
    }
}

/// Reads a single line of Unity's batch log and extracts a startup milestone when recognizable.
pub fn parse_unity_log_progress(line: &str) -> Option<StartupStage> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("[orbiters photoshoot] listening") {
        Some(StartupStage::Connecting)
    } else if lower.contains("execute method") || lower.contains("photoshootremote.runbatch") {
        Some(StartupStage::StartingWorker)
    } else if lower.contains("begin monoreload") || lower.contains("compilation pipeline") || lower.contains("compiling scripts") || lower.contains("- starting compile") {
        Some(StartupStage::CompilingScripts)
    } else if lower.contains("start importing") || lower.contains("assetdatabase") || lower.contains("refreshing native plugins") {
        Some(StartupStage::ImportingAssets)
    } else if lower.contains("[packagemanager]") || lower.contains("resolving packages") {
        Some(StartupStage::LoadingPackages)
    } else {
        None
    }
}

/// Snapshot of the project's environment when starting a worker session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectProbe {
    pub package: PackageStatus,
    /// Interactive Unity editor PID currently holding the project open, if any.
    pub open_editor_pid: Option<u32>,
    /// True when `Temp/UnityLockfile` is held by a process.
    pub lock_held: bool,
    /// Error finding Unity editor binary (only relevant when spawning batch mode).
    pub missing_unity_reason: Option<String>,
}

/// Mode the worker is running in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerMode {
    Batch,
    Attached,
    /// N4N0's studio player, from the avatar's build (no Unity).
    Player,
}

/// Lifecycle phase of a photoshoot worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerPhase {
    Idle,
    NeedsPackage(PackageStatus),
    ProjectLocked,
    StartingBatch { stage: StartupStage },
    Attaching { editor_pid: u32 },
    Connecting { mode: WorkerMode },
    LoadingAvatar { mode: WorkerMode },
    Ready { mode: WorkerMode },
    TimedOut { mode: WorkerMode, message: String },
    Crashed { exit_code: Option<i32>, message: String },
    Failed { message: String },
    Closing,
    Closed,
}

/// Inputs to the lifecycle state machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerEvent {
    Start(ProjectProbe),
    LogLine(String),
    EndpointReady(EndpointInfo),
    Connected,
    CatalogLoaded,
    Tick { elapsed_in_phase: Duration },
    ProcessExited { exit_code: Option<i32> },
    TransportError(String),
    CloseRequested,
    Stopped,
}

/// Side-effect requested by a state transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerAction {
    None,
    SpawnBatchUnity,
    WriteAttachRequest { editor_pid: u32 },
    ConnectTcp(EndpointInfo),
    SendOpenAvatar,
    Shutdown { send_bye: bool },
}

/// Deterministic, side-effect-free lifecycle state machine (unit-tested independently of OS processes & sockets).
#[derive(Clone, Debug)]
pub struct WorkerMachine {
    pub phase: WorkerPhase,
    pub mode: Option<WorkerMode>,
}

impl Default for WorkerMachine {
    fn default() -> Self {
        Self { phase: WorkerPhase::Idle, mode: None }
    }
}

impl WorkerMachine {
    pub fn step(&mut self, event: WorkerEvent) -> WorkerAction {
        use WorkerAction as A;
        use WorkerEvent as E;
        use WorkerPhase as P;

        match event {
            E::CloseRequested => match self.phase {
                P::Closed | P::Closing => A::None,
                P::Ready { .. } | P::LoadingAvatar { .. } | P::Connecting { .. } => {
                    self.phase = P::Closing;
                    A::Shutdown { send_bye: true }
                }
                _ => {
                    self.phase = P::Closing;
                    A::Shutdown { send_bye: false }
                }
            },
            E::Stopped => {
                self.phase = P::Closed;
                A::None
            }
            E::Start(probe) => {
                if !matches!(probe.package, PackageStatus::Ready { .. }) {
                    self.phase = P::NeedsPackage(probe.package);
                    self.mode = None;
                    return A::None;
                }
                if let Some(pid) = probe.open_editor_pid {
                    self.mode = Some(WorkerMode::Attached);
                    self.phase = P::Attaching { editor_pid: pid };
                    return A::WriteAttachRequest { editor_pid: pid };
                }
                if probe.lock_held {
                    self.mode = None;
                    self.phase = P::ProjectLocked;
                    return A::None;
                }
                if let Some(reason) = probe.missing_unity_reason {
                    self.mode = None;
                    self.phase = P::Failed { message: reason };
                    return A::None;
                }
                self.mode = Some(WorkerMode::Batch);
                self.phase = P::StartingBatch { stage: StartupStage::StartingUnity };
                A::SpawnBatchUnity
            }
            E::LogLine(line) => {
                if let P::StartingBatch { stage } = &mut self.phase {
                    if let Some(next) = parse_unity_log_progress(&line) {
                        if next.progress() >= stage.progress() {
                            *stage = next;
                        }
                    }
                }
                A::None
            }
            E::EndpointReady(endpoint) => match self.phase {
                P::StartingBatch { .. } | P::Attaching { .. } => {
                    let mode = if endpoint.mode.eq_ignore_ascii_case("attached") {
                        WorkerMode::Attached
                    } else {
                        self.mode.unwrap_or(WorkerMode::Batch)
                    };
                    self.mode = Some(mode);
                    self.phase = P::Connecting { mode };
                    A::ConnectTcp(endpoint)
                }
                _ => A::None,
            },
            E::Connected => match self.phase {
                P::Connecting { mode } => {
                    self.phase = P::LoadingAvatar { mode };
                    A::SendOpenAvatar
                }
                _ => A::None,
            },
            E::CatalogLoaded => match self.phase {
                P::LoadingAvatar { mode } => {
                    self.phase = P::Ready { mode };
                    A::None
                }
                _ => A::None,
            },
            E::Tick { elapsed_in_phase } => match self.phase {
                P::Attaching { .. } if elapsed_in_phase >= ATTACH_TIMEOUT => {
                    self.phase = P::TimedOut {
                        mode: WorkerMode::Attached,
                        message: tr("The open Unity editor did not answer in time. Check if it is compiling scripts or waiting on a dialog, then try again.").into(),
                    };
                    A::Shutdown { send_bye: false }
                }
                P::StartingBatch { .. } if elapsed_in_phase >= BATCH_START_TIMEOUT => {
                    self.phase = P::TimedOut {
                        mode: WorkerMode::Batch,
                        message: tr("Unity took too long to start in the background. Open the project once in Unity to finish importing, then try again.").into(),
                    };
                    A::Shutdown { send_bye: false }
                }
                P::Connecting { mode } | P::LoadingAvatar { mode } if elapsed_in_phase >= CONNECT_TIMEOUT => {
                    self.phase = P::TimedOut {
                        mode,
                        message: tr("Connected to Unity, but loading the avatar timed out. Try again.").into(),
                    };
                    A::Shutdown { send_bye: true }
                }
                _ => A::None,
            },
            E::ProcessExited { exit_code } => match self.phase {
                P::Closing | P::Closed => {
                    self.phase = P::Closed;
                    A::None
                }
                P::StartingBatch { .. } | P::Connecting { mode: WorkerMode::Batch } | P::LoadingAvatar { mode: WorkerMode::Batch } | P::Ready { mode: WorkerMode::Batch } => {
                    let message = match exit_code {
                        Some(code) => orbiters_i18n::tr!(
                            "The background Unity worker exited unexpectedly (code {code}). Check if the project has script compile errors.",
                            code = code
                        ),
                        None => tr("The background Unity worker stopped unexpectedly.").into(),
                    };
                    self.phase = P::Crashed { exit_code, message };
                    A::Shutdown { send_bye: false }
                }
                _ => A::None,
            },
            E::TransportError(msg) => match self.phase {
                P::Closing | P::Closed => {
                    self.phase = P::Closed;
                    A::None
                }
                P::StartingBatch { .. } | P::Attaching { .. } | P::Connecting { .. } | P::LoadingAvatar { .. } | P::Ready { .. } => {
                    let message = if msg.trim().is_empty() {
                        tr_ctx("photoshoot", "Lost connection to Unity.").into()
                    } else {
                        msg
                    };
                    self.phase = P::Failed { message };
                    A::Shutdown { send_bye: false }
                }
                _ => A::None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_probe() -> ProjectProbe {
        ProjectProbe {
            package: PackageStatus::Ready { version: "0.5.15".into() },
            open_editor_pid: None,
            lock_held: false,
            missing_unity_reason: None,
        }
    }

    fn endpoint(mode: &str) -> EndpointInfo {
        EndpointInfo {
            protocol: 1,
            pid: 1234,
            port: 49999,
            token: "tok".into(),
            mode: mode.into(),
            session_id: "s1".into(),
            project_path: "C:/Proj".into(),
            unity_version: "2022.3.22f1".into(),
        }
    }

    #[test]
    fn semver_check_handles_prerelease_and_older_versions() {
        assert!(version_at_least("0.5.15", "0.5.15"));
        assert!(version_at_least("0.5.16", "0.5.15"));
        assert!(version_at_least("0.6.0", "0.5.15"));
        assert!(version_at_least("1.0.0", "0.5.15"));
        assert!(!version_at_least("0.5.14", "0.5.15"));
        assert!(!version_at_least("0.5.15-beta.1", "0.5.15"));
        assert!(version_at_least("0.5.16-beta.1", "0.5.15"));
        assert!(!version_at_least("not-a-version", "0.5.15"));
    }

    #[test]
    fn check_toolkit_package_reads_package_json_and_vpm_manifest() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check_toolkit_package(dir.path()), PackageStatus::Missing { required: MIN_TOOLKIT_VERSION });

        std::fs::create_dir_all(dir.path().join("Packages")).unwrap();
        std::fs::write(
            dir.path().join("Packages/vpm-manifest.json"),
            r#"{"locked":{"orbiters.toolkit":{"version":"0.5.14"}}}"#,
        )
        .unwrap();
        assert_eq!(
            check_toolkit_package(dir.path()),
            PackageStatus::Outdated { installed: "0.5.14".into(), required: MIN_TOOLKIT_VERSION }
        );

        std::fs::create_dir_all(dir.path().join("Packages/orbiters.toolkit")).unwrap();
        std::fs::write(dir.path().join("Packages/orbiters.toolkit/package.json"), r#"{"name":"orbiters.toolkit","version":"0.5.15"}"#).unwrap();
        assert_eq!(check_toolkit_package(dir.path()), PackageStatus::Ready { version: "0.5.15".into() });
    }

    #[test]
    fn batch_start_to_ready_and_clean_close() {
        let mut m = WorkerMachine::default();
        assert_eq!(m.step(WorkerEvent::Start(ready_probe())), WorkerAction::SpawnBatchUnity);
        assert_eq!(m.phase, WorkerPhase::StartingBatch { stage: StartupStage::StartingUnity });

        // Log lines advance startup progress monotonically.
        assert_eq!(m.step(WorkerEvent::LogLine("[PackageManager] Resolving packages".into())), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::StartingBatch { stage: StartupStage::LoadingPackages });
        assert_eq!(m.step(WorkerEvent::LogLine("Begin MonoReload".into())), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::StartingBatch { stage: StartupStage::CompilingScripts });
        assert_eq!(m.step(WorkerEvent::LogLine("[PackageManager] stray line".into())), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::StartingBatch { stage: StartupStage::CompilingScripts });

        let ep = endpoint("batch");
        assert_eq!(m.step(WorkerEvent::EndpointReady(ep.clone())), WorkerAction::ConnectTcp(ep));
        assert_eq!(m.phase, WorkerPhase::Connecting { mode: WorkerMode::Batch });

        assert_eq!(m.step(WorkerEvent::Connected), WorkerAction::SendOpenAvatar);
        assert_eq!(m.phase, WorkerPhase::LoadingAvatar { mode: WorkerMode::Batch });

        assert_eq!(m.step(WorkerEvent::CatalogLoaded), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::Ready { mode: WorkerMode::Batch });

        assert_eq!(m.step(WorkerEvent::CloseRequested), WorkerAction::Shutdown { send_bye: true });
        assert_eq!(m.phase, WorkerPhase::Closing);
        // Process exit during Closing is normal, not a crash.
        assert_eq!(m.step(WorkerEvent::ProcessExited { exit_code: Some(0) }), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::Closed);
    }

    #[test]
    fn attach_mode_when_editor_open_and_timeout() {
        let mut m = WorkerMachine::default();
        let probe = ProjectProbe { open_editor_pid: Some(4242), lock_held: true, ..ready_probe() };
        assert_eq!(m.step(WorkerEvent::Start(probe)), WorkerAction::WriteAttachRequest { editor_pid: 4242 });
        assert_eq!(m.phase, WorkerPhase::Attaching { editor_pid: 4242 });

        assert_eq!(m.step(WorkerEvent::Tick { elapsed_in_phase: Duration::from_secs(5) }), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::Attaching { editor_pid: 4242 });

        assert_eq!(m.step(WorkerEvent::Tick { elapsed_in_phase: ATTACH_TIMEOUT }), WorkerAction::Shutdown { send_bye: false });
        assert!(matches!(m.phase, WorkerPhase::TimedOut { mode: WorkerMode::Attached, .. }));
    }

    #[test]
    fn project_locked_needs_package_and_batch_crash() {
        let mut m = WorkerMachine::default();
        let locked = ProjectProbe { lock_held: true, ..ready_probe() };
        assert_eq!(m.step(WorkerEvent::Start(locked)), WorkerAction::None);
        assert_eq!(m.phase, WorkerPhase::ProjectLocked);

        let outdated = ProjectProbe { package: PackageStatus::Outdated { installed: "0.5.14".into(), required: MIN_TOOLKIT_VERSION }, ..ready_probe() };
        assert_eq!(m.step(WorkerEvent::Start(outdated)), WorkerAction::None);
        assert!(matches!(m.phase, WorkerPhase::NeedsPackage(PackageStatus::Outdated { .. })));

        assert_eq!(m.step(WorkerEvent::Start(ready_probe())), WorkerAction::SpawnBatchUnity);
        assert_eq!(m.step(WorkerEvent::ProcessExited { exit_code: Some(1) }), WorkerAction::Shutdown { send_bye: false });
        assert!(matches!(m.phase, WorkerPhase::Crashed { exit_code: Some(1), .. }));
    }

    #[test]
    fn a_start_whose_log_keeps_moving_is_not_cut_off_until_the_hard_limit() {
        let minute = Duration::from_secs(60);
        // A first import: 20 minutes in, the log wrote something 5 s ago.
        assert_eq!(startup_wait(20 * minute, Duration::from_secs(5)), Duration::from_secs(5));
        let mut m = WorkerMachine::default();
        m.step(WorkerEvent::Start(ready_probe()));
        assert_eq!(m.step(WorkerEvent::Tick { elapsed_in_phase: startup_wait(20 * minute, Duration::from_secs(5)) }), WorkerAction::None);
        // Quiet for the whole limit: given up.
        assert_eq!(startup_wait(5 * minute, BATCH_START_TIMEOUT), BATCH_START_TIMEOUT);
        // Past the hard limit even a busy log ends the start.
        assert_eq!(startup_wait(BATCH_HARD_LIMIT, Duration::from_secs(1)), BATCH_START_TIMEOUT);
        assert_eq!(
            m.step(WorkerEvent::Tick { elapsed_in_phase: startup_wait(BATCH_HARD_LIMIT, Duration::from_secs(1)) }),
            WorkerAction::Shutdown { send_bye: false }
        );
    }

    #[test]
    fn batch_startup_timeout_and_connect_timeout() {
        let mut m = WorkerMachine::default();
        m.step(WorkerEvent::Start(ready_probe()));
        assert_eq!(m.step(WorkerEvent::Tick { elapsed_in_phase: BATCH_START_TIMEOUT }), WorkerAction::Shutdown { send_bye: false });
        assert!(matches!(m.phase, WorkerPhase::TimedOut { mode: WorkerMode::Batch, .. }));

        let mut m2 = WorkerMachine::default();
        m2.step(WorkerEvent::Start(ready_probe()));
        m2.step(WorkerEvent::EndpointReady(endpoint("batch")));
        assert_eq!(m2.step(WorkerEvent::Tick { elapsed_in_phase: CONNECT_TIMEOUT }), WorkerAction::Shutdown { send_bye: true });
        assert!(matches!(m2.phase, WorkerPhase::TimedOut { mode: WorkerMode::Batch, .. }));
    }
}
