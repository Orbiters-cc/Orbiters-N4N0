//! The studio player: N4N0's own small program (an add-on, `Orbiters-N4N0-Studio`) that shows an avatar's built bundle
//! with the Orbiters Toolkit's photoshoot, over the same link as Unity (OPS1). It has no window and writes only into its
//! cache folder; project and library files come back as staged copies N4N0 puts in place.
//!
//! One player at most runs, shared by the studio and by readying builds ahead ([`prepare`]). It ends:
//! - when N4N0 ends (a job object Windows closes with the app, and its own check of N4N0's process every second);
//! - when it has had nothing to do for [`IDLE_QUIT`] (its own clock);
//! - when N4N0 says so ([`stop`]): its window closed or minimized, VRChat in front.

use orbiters_core::locks::*;
use super::protocol::{
    encode_frame, read_frame, ByePayload, EndpointInfo, FrameType, PrepareBundlePayload, PreparedPayload, VERSION,
};
use super::worker::perform_handshake;
use anyhow::{bail, Context};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long the player stays with nothing to do.
pub const IDLE_QUIT: Duration = Duration::from_secs(5 * 60);
/// How long a start may take before it is given up.
const START_WAIT: Duration = Duration::from_secs(20);
/// How long readying a build may take (a large LZMA build is recompressed once).
const PREPARE_WAIT: Duration = Duration::from_secs(120);

/// Which player, and where it keeps what it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerConfig {
    pub exe: PathBuf,
    pub cache: PathBuf,
    pub idle_quit: Duration,
}

impl PlayerConfig {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe, cache: cache_dir(), idle_quit: IDLE_QUIT }
    }
}

/// The player's cache: its LZ4 copies of builds, staged files, its log.
pub fn cache_dir() -> PathBuf {
    crate::data_dir().join("Studio").join("cache")
}

struct Running {
    child: Child,
    endpoint: EndpointInfo,
    config: PlayerConfig,
    started: Instant,
}

static PLAYER: Mutex<Option<Running>> = Mutex::new(None);

/// The player's one connection, leased (ST15): the player takes one connection at a time, a new one replacing the one
/// before, so a studio and a readying never both connect. A studio comes first: once one asks, no readying starts, and it
/// waits for the one under way to end. Studios are counted, so the studio just closed never frees the one just opened.
pub(crate) struct Lease {
    state: Mutex<LeaseState>,
    freed: Condvar,
}

#[derive(Default)]
struct LeaseState {
    sessions: u32,
    preparing: bool,
}

impl Lease {
    pub(crate) const fn new() -> Self {
        Self { state: Mutex::new(LeaseState { sessions: 0, preparing: false }), freed: Condvar::new() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LeaseState> {
        self.state.locked()
    }

    /// A studio's use of the connection, once no readying holds it (at most `wait`).
    pub(crate) fn session(&self, wait: Duration) -> SessionGuard<'_> {
        let mut state = self.lock();
        state.sessions += 1;
        let asked = Instant::now();
        while state.preparing && asked.elapsed() < wait {
            state = self.freed.wait_timeout(state, Duration::from_millis(100)).map(|(s, _)| s).unwrap_or_else(|e| e.into_inner().0);
        }
        SessionGuard(self)
    }

    /// The connection for a readying, unless a studio has it or asked for it.
    pub(crate) fn readying(&self) -> Option<ReadyingGuard<'_>> {
        let mut state = self.lock();
        if state.sessions > 0 || state.preparing {
            return None;
        }
        state.preparing = true;
        Some(ReadyingGuard(self))
    }

    pub(crate) fn in_session(&self) -> bool {
        self.lock().sessions > 0
    }
}

static LEASE: Lease = Lease::new();

/// Marks the studio's use of the player; ends with it.
pub struct SessionGuard<'a>(&'a Lease);
impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.sessions = state.sessions.saturating_sub(1);
        self.0.freed.notify_all();
    }
}

/// A readying's use of the player's connection; ends with it.
pub(crate) struct ReadyingGuard<'a>(&'a Lease);
impl Drop for ReadyingGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().preparing = false;
        self.0.freed.notify_all();
    }
}

/// The running player's address, started if it is not running. `None` with a reason when it can't start.
pub fn ensure(config: &PlayerConfig) -> anyhow::Result<EndpointInfo> {
    let mut slot = PLAYER.locked();
    if let Some(running) = slot.as_mut() {
        let alive = matches!(running.child.try_wait(), Ok(None));
        if alive && running.config == *config {
            return Ok(running.endpoint.clone());
        }
        if alive {
            let _ = running.child.kill();
        }
        let _ = running.child.wait();
        *slot = None;
    }
    let running = start(config)?;
    let endpoint = running.endpoint.clone();
    *slot = Some(running);
    Ok(endpoint)
}

/// Whether a player runs now.
pub fn running() -> bool {
    let mut slot = PLAYER.locked();
    match slot.as_mut() {
        Some(r) => matches!(r.child.try_wait(), Ok(None)),
        None => false,
    }
}

/// How long the running player has run, and its process id.
pub fn running_since() -> Option<(Duration, u32)> {
    let mut slot = PLAYER.locked();
    let r = slot.as_mut()?;
    matches!(r.child.try_wait(), Ok(None)).then(|| (r.started.elapsed(), r.child.id()))
}

/// The studio begins using the player (see [`Lease`]): a readying under way ends first.
pub fn begin_session() -> SessionGuard<'static> {
    LEASE.session(PREPARE_WAIT)
}

pub fn in_session() -> bool {
    LEASE.in_session()
}

/// Ends the player unless a studio uses it: asked first, then made to.
pub fn stop() -> bool {
    if in_session() {
        return false;
    }
    let taken = PLAYER.locked().take();
    let Some(mut running) = taken else { return true };
    if matches!(running.child.try_wait(), Ok(None)) {
        if let Ok(mut stream) = connect(&running.endpoint) {
            let _ = write_frame(&mut stream, FrameType::Bye, &running.endpoint.token, &ByePayload { shutdown: true });
        }
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(3) {
            if !matches!(running.child.try_wait(), Ok(None)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let _ = running.child.kill();
    }
    let _ = running.child.wait();
    true
}

/// One readying at a time. The player takes one connection, a new one replacing the one before, and while it makes a
/// copy it answers nothing else (not even a new connection's hello): a click on an avatar whose build the pointer's rest
/// began readying waits here for that copy, instead of cutting it off and failing its own hello after a few seconds
/// (batch 1211 verification: a heavy first build takes 5-7 s to copy).
static PREPARING: Mutex<()> = Mutex::new(());

/// Readies `bundle` in the player (its LZ4 copy made once), starting the player if needed. Not while a studio uses it.
pub fn prepare(config: &PlayerConfig, bundle: &Path) -> anyhow::Result<PreparedPayload> {
    let _one = PREPARING.locked();
    // Checked and taken at once: a studio starting meanwhile waits for this readying instead of losing its connection.
    let Some(_lease) = LEASE.readying() else {
        bail!("the studio uses the player"); // i18n: not shown (internal)
    };
    let endpoint = ensure(config)?;
    let mut stream = connect(&endpoint)?;
    perform_handshake(&mut stream, &endpoint)?;
    let bundle = bundle.to_string_lossy().into_owned();
    write_frame(&mut stream, FrameType::PrepareBundle, &endpoint.token, &PrepareBundlePayload { bundle: bundle.clone() })?;
    stream.set_read_timeout(Some(PREPARE_WAIT))?;
    let asked = Instant::now();
    let answer = loop {
        let frame = read_frame(&mut stream).context("reading the player's answer")?; // i18n: not shown (internal)
        if frame.frame_type == FrameType::Prepared as u8 {
            let prepared: PreparedPayload = serde_json::from_slice(&frame.payload)?;
            if prepared.bundle == bundle {
                break prepared;
            }
        }
        if asked.elapsed() > PREPARE_WAIT {
            bail!("the player did not ready the build in time"); // i18n: not shown (internal)
        }
    };
    let _ = write_frame(&mut stream, FrameType::Bye, &endpoint.token, &ByePayload { shutdown: false });
    Ok(answer)
}

fn start(config: &PlayerConfig) -> anyhow::Result<Running> {
    if !config.exe.is_file() {
        bail!("the studio player is not installed"); // i18n: not shown (internal)
    }
    crate::disk::create_dir_all(&config.cache)?;
    let session = uuid::Uuid::new_v4().simple().to_string();
    let endpoint_file = config.cache.join(format!("endpoint-{session}.json"));
    let mut cmd = crate::hidden_command(&config.exe);
    cmd.arg("-batchmode")
        .arg("-studioCache")
        .arg(&config.cache)
        .arg("-studioEndpoint")
        .arg(&endpoint_file)
        .arg("-studioSession")
        .arg(&session)
        .arg("-studioParent")
        .arg(std::process::id().to_string())
        .arg("-studioIdleQuit")
        .arg(config.idle_quit.as_secs().max(5).to_string())
        .arg("-logFile")
        .arg(config.cache.join("player.log"))
        .current_dir(&config.cache)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Above other programs' normal work: the player runs only while someone waits for its pictures (on Projects or in
    // the studio; never while VRChat is in front and busy), and a machine busy with a build made the first picture of
    // a heavy avatar 25 s late at normal priority, 3.5 s above it (batch 1211 measure). It idles on a socket otherwise.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
        cmd.creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS);
    }
    let mut child = orbiters_update::starts::when_free(orbiters_update::starts::FREE_WITHIN, || true, || cmd.spawn()).0.with_context(|| format!("starting {}", config.exe.display()))?; // i18n: not shown (internal)
    super::worker::end_with_app(&child);
    let started = Instant::now();
    loop {
        if let Some(endpoint) = read_endpoint(&endpoint_file, &session) {
            let _ = crate::disk::remove_file(&endpoint_file);
            return Ok(Running { child, endpoint, config: config.clone(), started });
        }
        if let Ok(Some(status)) = child.try_wait() {
            bail!("the studio player stopped at its start ({status})"); // i18n: not shown (internal)
        }
        if started.elapsed() > START_WAIT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the studio player did not start in time"); // i18n: not shown (internal)
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn read_endpoint(path: &Path, session: &str) -> Option<EndpointInfo> {
    let endpoint: EndpointInfo = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (endpoint.port != 0 && !endpoint.token.is_empty() && endpoint.session_id == session && endpoint.protocol == VERSION).then_some(endpoint)
}

fn connect(endpoint: &EndpointInfo) -> anyhow::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], endpoint.port)), Duration::from_secs(3))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

fn write_frame(stream: &mut TcpStream, kind: FrameType, token: &str, payload: &impl serde::Serialize) -> anyhow::Result<()> {
    use std::io::Write as _;
    stream.write_all(&encode_frame(kind as u8, token, &serde_json::to_vec(payload)?)?)?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod lease_tests {
    use super::*;
    use std::sync::Arc;

    /// ST15: a readying about to connect holds the connection; a studio starting then waits for it, and no readying starts
    /// once a studio asked. The studio just closed never frees the one just opened.
    #[test]
    fn a_studio_never_shares_the_players_connection_with_a_readying() {
        let lease: &'static Lease = Box::leak(Box::new(Lease::new()));
        let readying = lease.readying().expect("free");
        assert!(lease.readying().is_none(), "one readying at a time");
        let connected = Arc::new(Mutex::new(false));
        let studio = std::thread::spawn({
            let connected = Arc::clone(&connected);
            move || {
                let guard = lease.session(Duration::from_secs(120));
                *connected.lock().unwrap() = true;
                guard
            }
        });
        let asked = Instant::now();
        while !lease.in_session() {
            assert!(asked.elapsed() < Duration::from_secs(60), "the studio never asked");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(lease.readying().is_none(), "the studio's ask stops new readyings at once");
        std::thread::sleep(Duration::from_millis(100));
        assert!(!*connected.lock().unwrap(), "the studio connected while a readying held the connection");
        drop(readying);
        let first = studio.join().unwrap();
        assert!(*connected.lock().unwrap());
        assert!(lease.readying().is_none(), "no readying while a studio is open");
        // Reopened at once: the first session's end does not free the second's.
        let second = lease.session(Duration::from_secs(1));
        drop(first);
        assert!(lease.in_session() && lease.readying().is_none());
        drop(second);
        assert!(!lease.in_session());
        assert!(lease.readying().is_some());
    }
}
