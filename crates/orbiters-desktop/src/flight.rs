//! Local VR flight records, rotated and serialized on the writer thread.
//! The camera poll copies already-sampled poses and buttons into a bounded
//! channel. A full queue drops the record and increments the stats counter.
//! Camera poses are the predictions used by the overlay; the horizon is in pr.
//! Poses, buttons and decisions only: never a picture of what the headset shows, never text the avatar or VRChat chose (an OSC
//! address is kept only when it is one of the known camera, tracking, motion or anchor fields).
//! Off unless the person turns on Settings › In the headset › "Record VR motion" (`Settings::flight_recorder`, owner's decision
//! 2026-12-14): until then no writer thread runs and nothing is pushed; turned off, pushes stop at once and the open file closes.

use orbiters_openvr::Matrix34;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// All the recorder's files together are kept under this (both processes'): the oldest go first.
pub const BUDGET_BYTES: u64 = 96 << 20;
/// A file is closed and the next begun after this long.
pub const SEGMENT: Duration = Duration::from_secs(60);
/// At most this many of the recorder's files are kept (both processes'), the oldest removed first, whatever their size.
pub const MOST_FILES: usize = 400;
/// Records waiting for the writer at most; beyond, new ones are dropped (and counted).
const QUEUE: usize = 8192;

/// A tracked device as SteamVR gave it: its pose in the standing space and its speeds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Device {
    pub pose: Matrix34,
    /// m/s, rad/s, in the standing space.
    pub velocity: [f32; 3],
    pub angular: [f32; 3],
}

/// Camera input sample and the prediction horizon used by its pose query.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    pub t: u64,
    pub prediction_s: f32,
    pub head: Option<Device>,
    pub hands: [Option<Device>; 2],
    /// SteamVR's device index of each hand.
    pub devices: [Option<u32>; 2],
    pub grips: [Option<bool>; 2],
    pub pulls: [Option<f32>; 2],
    pub triggers: [bool; 2],
    pub sticks: Option<[[f32; 2]; 2]>,
}

/// VRChat's camera panel as our copy has it this turn, and how its tools are placed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Camera {
    pub t: u64,
    /// The hands as the decisions used them (predicted to the photons).
    pub hands: [Option<Matrix34>; 2],
    pub grips: [bool; 2],
    pub held: Option<u8>,
    /// The copy in the room, before and after VRChat's own pose and Reposition corrected it.
    pub copy: Option<Matrix34>,
    pub shown: Option<Matrix34>,
    /// Extra column clearance in panel units, before applying the layout's existing gap.
    pub clearance: f32,
    pub unit: f32,
    pub right_side: bool,
}

/// OSC fields that fit a camera, tracking or anchor message. Reject a larger
/// packet whole so replay can never mistake truncated arguments for a pose.
#[derive(Clone, Debug)]
pub struct Osc {
    address: [u8; 160],
    address_len: usize,
    values: [f32; 16],
    count: usize,
}

impl Osc {
    fn collect(prefix: &str, name: &str, values: impl Iterator<Item = Option<f32>>) -> Option<Self> {
        let len = prefix.len().checked_add(name.len())?;
        let mut msg = Self { address: [0; 160], address_len: len, values: [0.0; 16], count: 0 };
        let address = msg.address.get_mut(..len)?;
        address[..prefix.len()].copy_from_slice(prefix.as_bytes());
        address[prefix.len()..].copy_from_slice(name.as_bytes());
        for v in values {
            *msg.values.get_mut(msg.count)? = v.unwrap_or(f32::NAN);
            msg.count += 1;
        }
        Some(msg)
    }
}

#[derive(Clone, Debug)]
pub enum Rec {
    Start { process: &'static str, note: String },
    Turn(Turn),
    /// Test-room mark search, captured on the reader and serialized on the flight writer.
    GrabLook { t: u64, optics: serde_json::Value, held: Option<usize>, refused: Option<&'static str> },
    GrabHead { t: u64, head: Option<Matrix34> },
    /// An independent zero-horizon tracking poll, only when another overlay
    /// consumer already read it. The device index joins to the camera turn.
    Tracking { t: u64, index: usize, device: Device, sticks: Option<[[f32; 2]; 2]> },
    Camera(Camera),
    /// The OSC pose selected by the camera poll (the service may receive more
    /// packets between two polls). Both times use the same monotonic clock.
    CameraPose { t: u64, received: u64, pose: [f32; 6], smooth: Option<bool>, level: Option<bool> },
    /// An OSC message (`out`: sent by us), with its arguments as numbers (true 1, false 0, text left out).
    Osc { t: u64, out: bool, msg: Osc },
    Event { t: u64, what: &'static str, hand: Option<u8>, value: Option<f32>, note: Option<&'static str> },
    /// Translation labels where they were laid (their middles and turns).
    Label { t: u64, index: usize, pose: Matrix34 },
}

struct Shared {
    tx: SyncSender<Rec>,
    dropped: AtomicU64,
    pushes: AtomicU64,
    camera_at: AtomicU64,
    camera_devices: [AtomicU32; 2],
    push_ns: AtomicU64,
    push_worst_ns: AtomicU64,
}

static RECORDER: OnceLock<Shared> = OnceLock::new();
/// The writer's turns (each wake-up), for the test that holds an idle writer to none.
static WRITER_TURNS: AtomicU64 = AtomicU64::new(0);
/// Whether a VR session runs (the service records only then; the overlay runs only then).
static IN_VR: AtomicBool = AtomicBool::new(false);

/// The Settings switch as this process last heard it (off by default, for existing installs too).
static WANTED: AtomicBool = AtomicBool::new(false);
/// What [`start`] was told, kept until the switch is on: the writer begins only then.
static PENDING: OnceLock<(&'static str, String, PathBuf)> = OnceLock::new();

/// Readies this process's recorder for `<logs>/flight` (once; later calls do nothing). It writes only while the Settings switch is on
/// ([`set_wanted`]). `note`: what the start line says (the version, the headset's rate).
pub fn start(process: &'static str, note: String) {
    let logs = orbiters_core::paths::logs_dir();
    // A test switch: `flight-off` in the logs folder keeps the recorder from starting, whatever Settings say (the sandbox's A/B of
    // its cost).
    if logs.join(OFF_SWITCH).exists() {
        return;
    }
    let _ = PENDING.set((process, note, logs.join("flight")));
    if wanted() {
        begin_pending();
    }
}

/// The Settings switch (`Settings::flight_recorder`): on, the recorder [`start`] readied begins; off, nothing more is pushed and the
/// writer closes its file. Cheap to call every turn.
pub fn set_wanted(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    if on && RECORDER.get().is_none() {
        begin_pending();
    }
}

fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

fn begin_pending() {
    if let Some((process, note, dir)) = PENDING.get() {
        start_in(*process, note.clone(), dir.clone());
    }
}

/// The file in the logs folder that keeps the recorder off.
pub const OFF_SWITCH: &str = "flight-off";

/// CPU time this thread has used, in nanoseconds (0 where it cannot be read).
pub fn thread_cpu_ns() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: the pseudo-handle of the calling thread and four owned FILETIMEs.
        if unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) }.is_ok() {
            let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
            return (ticks(kernel) + ticks(user)) * 100;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// The writer runs at the lowest priority: VRChat's frames and the overlay's turn come first.
fn lowest_priority() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
        // SAFETY: the pseudo-handle of the calling thread.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
    }
}

/// [`start`] into `dir` (tests).
pub fn start_in(process: &'static str, note: String, dir: PathBuf) {
    let _ = now(); // Warm the platform clock before the pose loop.
    if RECORDER.get().is_some() {
        return;
    }
    let (tx, rx) = sync_channel(QUEUE);
    if std::thread::Builder::new().name("flight-recorder".into()).spawn(move || write_loop(process, dir, rx)).is_err() {
        return;
    }
    if RECORDER.set(Shared { tx, dropped: AtomicU64::new(0), pushes: AtomicU64::new(0), camera_at: AtomicU64::new(0), camera_devices: [const { AtomicU32::new(u32::MAX) }; 2], push_ns: AtomicU64::new(0), push_worst_ns: AtomicU64::new(0) }).is_err() {
        return;
    }
    push(Rec::Start { process, note });
}

/// Whether this process records (its recorder began and the Settings switch is on).
pub fn on() -> bool {
    wanted() && RECORDER.get().is_some()
}

/// The service says whether SteamVR runs (it records OSC only then).
pub fn set_in_vr(on: bool) {
    IN_VR.store(on, Ordering::Relaxed);
}

pub fn in_vr() -> bool {
    IN_VR.load(Ordering::Relaxed)
}

/// Hands a record to the writer: never waits.
pub fn push(rec: Rec) {
    if !wanted() {
        return;
    }
    let Some(shared) = RECORDER.get() else { return };
    let began = Instant::now();
    if let Rec::Turn(turn) = &rec {
        for (slot, index) in shared.camera_devices.iter().zip(turn.devices) {
            slot.store(index.unwrap_or(u32::MAX), Ordering::Relaxed);
        }
        shared.camera_at.store(turn.t, Ordering::Release);
    }
    if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = shared.tx.try_send(rec) {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
    }
    let ns = began.elapsed().as_nanos() as u64;
    shared.pushes.fetch_add(1, Ordering::Relaxed);
    shared.push_ns.fetch_add(ns, Ordering::Relaxed);
    shared.push_worst_ns.fetch_max(ns, Ordering::Relaxed);
}

/// Keep the unpredicted headset and camera hands from an existing tracking poll.
/// Both producers run on the overlay turn. An old mapping expires when camera
/// turns stop; other tracked devices are outside the camera recording.
pub fn tracking(poses: &[orbiters_openvr::Pose], sticks: Option<[[f32; 2]; 2]>) {
    if !wanted() {
        return;
    }
    let Some(shared) = RECORDER.get() else { return };
    let t = now();
    let sampled = shared.camera_at.load(Ordering::Acquire);
    if sampled == 0 || t.saturating_sub(sampled) > 250_000_000 {
        return;
    }
    let indices = [0, shared.camera_devices[0].load(Ordering::Relaxed), shared.camera_devices[1].load(Ordering::Relaxed)];
    for index in indices.map(|i| i as usize) {
        if let Some(p) = poses.get(index).filter(|p| p.pose_is_valid) {
            let device = Device { pose: p.device_to_absolute, velocity: p.velocity, angular: p.angular_velocity };
            push(Rec::Tracking { t, index, device, sticks });
        }
    }
}

pub fn now() -> u64 {
    orbiters_core::clock::now_ns()
}

/// A decision or a moment (`what`), with the hand and a size if it has them.
pub fn event(what: &'static str, hand: Option<usize>, value: Option<f32>, note: Option<&'static str>) {
    if on() {
        push(Rec::Event { t: now(), what, hand: hand.map(|h| h as u8), value, note });
    }
}

/// An OSC message worth keeping: VRChat's camera, its tracking, its motion and scale, N4N0's world anchor. Never the chatbox, never
/// another avatar parameter.
pub fn osc_kept(address: &str) -> bool {
    recorded_address(address).is_some()
}

/// VRChat's camera and tracking addresses by their exact names. Any other address under these prefixes is written as
/// [`OTHER_ADDRESS`]: a local OSC sender chooses the address's text, and it must never reach the disk.
const KNOWN_ADDRESSES: &[&str] = &[
    "/usercamera/Mode", "/usercamera/Pose", "/usercamera/Close", "/usercamera/Capture", "/usercamera/CaptureDelayed", "/usercamera/ShowUIInCamera",
    "/usercamera/Lock", "/usercamera/LocalPlayer", "/usercamera/RemotePlayer", "/usercamera/Environment", "/usercamera/GreenScreen",
    "/usercamera/SmoothMovement", "/usercamera/LookAtMe", "/usercamera/AutoLevelRoll", "/usercamera/AutoLevelPitch", "/usercamera/Flying",
    "/usercamera/TriggerTakesPhotos", "/usercamera/DollyPathsStayVisible", "/usercamera/CameraEars", "/usercamera/ShowFocus", "/usercamera/Streaming",
    "/usercamera/RollWhileFlying", "/usercamera/OrientationIsLandscape", "/usercamera/Zoom", "/usercamera/Exposure", "/usercamera/FocalDistance",
    "/usercamera/Aperture", "/usercamera/Hue", "/usercamera/Saturation", "/usercamera/Lightness", "/usercamera/LookAtMeXOffset",
    "/usercamera/LookAtMeYOffset", "/usercamera/FlySpeed", "/usercamera/TurnSpeed", "/usercamera/SmoothingStrength", "/usercamera/PhotoRate",
    "/usercamera/Duration", "/tracking/vrsystem/head/pose", "/tracking/vrsystem/leftwrist/pose", "/tracking/vrsystem/rightwrist/pose",
    "/avatar/change",
];

/// What the record says for a camera or tracking address that is not one of [`KNOWN_ADDRESSES`].
pub const OTHER_ADDRESS: &str = "other";

/// The address as the record writes it, or `None` when the message is not kept: a known camera/tracking address or an exact avatar
/// parameter as itself, any other camera/tracking address as [`OTHER_ADDRESS`] (never its text).
fn recorded_address(address: &str) -> Option<&str> {
    const PARAMETERS: &str = "/avatar/parameters/";
    if KNOWN_ADDRESSES.contains(&address) {
        return Some(address);
    }
    if address.starts_with("/usercamera/") || address.starts_with("/tracking/vrsystem/") {
        return Some(OTHER_ADDRESS);
    }
    address.strip_prefix(PARAMETERS).is_some_and(parameter_kept).then_some(address)
}

fn parameter_kept(name: &str) -> bool {
    matches!(name, "VelocityX" | "VelocityY" | "VelocityZ" | "VelocityMagnitude" | "AngularY" | "Upright" | "Grounded" | "Seated" | "InStation" | "EyeHeightAsMeters" | "EyeHeightAsPercent" | "ScaleModified" | "ScaleFactor" | "ScaleFactorInverse")
        || name.strip_prefix(orbiters_translate::motion::ANCHOR_PREFIX).is_some_and(anchor_field)
}

/// N4N0's world anchor fields by their exact names (`Hold`, `Avatar`, `A0`..`B3`, `Eyes/A0`..`Eyes/B3`): an avatar's own parameter
/// under the same prefix may name anything, and its name would be kept verbatim.
fn anchor_field(field: &str) -> bool {
    let point = |f: &str| matches!(f.as_bytes(), [b'A' | b'B', b'0'..=b'3']);
    matches!(field, "Hold" | "Avatar") || point(field) || field.strip_prefix("Eyes/").is_some_and(point)
}

/// The service heard (`out` false) or sent an OSC message at `t`: kept when [`osc_kept`] and a VR session runs.
pub fn osc(t: u64, out: bool, address: &str, values: impl Iterator<Item = Option<f32>>) {
    if !on() || !in_vr() {
        return;
    }
    let Some(recorded) = recorded_address(address) else { return };
    if recorded == "/avatar/change" {
        record_osc(t, out, "", recorded, std::iter::empty());
    } else {
        record_osc(t, out, "", recorded, values);
    }
}

pub fn parameter(t: u64, name: &str, value: Option<f32>) {
    if on() && in_vr() && parameter_kept(name) {
        record_osc(t, false, "/avatar/parameters/", name, std::iter::once(value));
    }
}

fn record_osc(t: u64, out: bool, prefix: &str, name: &str, values: impl Iterator<Item = Option<f32>>) {
    if let Some(msg) = Osc::collect(prefix, name, values) {
        push(Rec::Osc { t, out, msg });
    } else if let Some(shared) = RECORDER.get() {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// A message the service sent to VRChat ([`orbiters_core::osc::SENT`]).
pub fn osc_sent(address: &str, args: &[rosc::OscType]) {
    let number = |a: &rosc::OscType| match a {
        rosc::OscType::Float(f) => Some(*f),
        rosc::OscType::Int(i) => Some(*i as f32),
        rosc::OscType::Bool(b) => Some(f32::from(u8::from(*b))),
        rosc::OscType::Double(d) => Some(*d as f32),
        _ => None,
    };
    osc(now(), true, address, args.iter().map(number));
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

struct Segment {
    file: std::io::BufWriter<std::fs::File>,
    began: Instant,
    /// The writer's CPU time when the segment began.
    cpu_ns: u64,
    records: u64,
    bytes: u64,
}

fn write_loop(process: &'static str, dir: PathBuf, rx: Receiver<Rec>) {
    lowest_priority();
    let _ = std::fs::create_dir_all(&dir);
    let mut segment: Option<Segment> = None;
    let mut line = String::with_capacity(512);
    let mut flushed = Instant::now();
    let mut start_note: Option<String> = None;
    let mut retry_at: Option<Instant> = None;
    loop {
        WRITER_TURNS.fetch_add(1, Ordering::Relaxed);
        // No file open (nothing recorded yet, the minute's file closed, or the switch off): parked until a record comes, never
        // woken by the clock (batch 1215: it woke twice a second for ever). A file open: its flush and its minute need the clock.
        let rec = if segment.is_none() {
            match rx.recv() {
                Ok(rec) => Some(rec),
                Err(_) => break,
            }
        } else {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(rec) => Some(rec),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };
        if let Some(Rec::Start { note, .. }) = &rec {
            start_note = Some(note.clone());
        }
        // Turned off in Settings: what was still queued is dropped and the file closes now, not at the minute's end.
        let rec = rec.filter(|_| wanted());
        if !wanted() {
            if let Some(s) = segment.take() {
                close(s);
            }
        }
        let due = segment.as_ref().is_some_and(|s| s.began.elapsed() >= SEGMENT);
        if due {
            if let Some(s) = segment.take() {
                close(s);
            }
        }
        if let Some(rec) = rec {
            // A folder that cannot take a file is tried again after a pause, not on every record (each try scans the folder).
            if segment.is_none() && retry_at.is_none_or(|at| Instant::now() >= at) {
                segment = open(&dir, process, start_note.as_deref());
                retry_at = segment.is_none().then(|| Instant::now() + Duration::from_secs(5));
            }
            if let Some(s) = segment.as_mut() {
                line.clear();
                text(&rec, &mut line);
                line.push('\n');
                if s.file.write_all(line.as_bytes()).is_ok() {
                    s.records += 1;
                    s.bytes += line.len() as u64;
                }
            }
        }
        if flushed.elapsed() >= Duration::from_secs(1) {
            flushed = Instant::now();
            if let Some(s) = segment.as_mut() {
                let _ = s.file.flush();
            }
        }
    }
    if let Some(s) = segment.take() {
        close(s);
    }
}

/// A segment's file name: its start in Unix milliseconds, zero-padded to [`STAMP_DIGITS`], and the process.
fn segment_name(unix_ms: u128, process: &str) -> String {
    format!("{unix_ms:0w$}-{process}.jsonl", w = STAMP_DIGITS)
}

const STAMP_DIGITS: usize = 15;

/// What of the recorder's own a file name is: a segment (its name is exactly what [`segment_name`] writes) or a picture an earlier
/// build left (removed at once). The only picture name earlier builds wrote (camera-follow-8 d0ad10db..d175babc) is
/// `<unix ms>-eye-camera.jpg`, the milliseconds unpadded: 13 digits for any date from 2001 to 2286. Anything else is not ours and stays.
#[derive(Debug, PartialEq)]
enum Owned {
    Segment(u128),
    OldPicture,
}

const OLD_PICTURE_STAMP_DIGITS: usize = 13;

fn owned(name: &str) -> Option<Owned> {
    let (stamp, rest) = name.split_once('-')?;
    if stamp.is_empty() || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if rest == "eye-camera.jpg" {
        return (stamp.len() == OLD_PICTURE_STAMP_DIGITS && !stamp.starts_with('0')).then_some(Owned::OldPicture);
    }
    let process = rest.strip_suffix(".jsonl")?;
    if !matches!(process, "overlay" | "service") {
        return None;
    }
    let stamp: u128 = stamp.parse().ok()?;
    // Only a name the formatter writes, character for character.
    (segment_name(stamp, process) == name).then_some(Owned::Segment(stamp))
}

/// A new segment, the folder pruned around it so that it never holds more than [`MOST_FILES`]: one slot is made before the file is
/// created, and the folder is pruned again once it exists (the other process's writer may have opened one in between: the newest
/// files are kept, so the new one stays).
fn open(dir: &Path, process: &str, note: Option<&str>) -> Option<Segment> {
    prune(dir, BUDGET_BYTES, MOST_FILES - 1);
    let file = std::fs::OpenOptions::new().create_new(true).write(true).open(dir.join(segment_name(unix_ms(), process))).ok()?;
    prune(dir, BUDGET_BYTES, MOST_FILES);
    let mut s = Segment { file: std::io::BufWriter::with_capacity(256 << 10, file), began: Instant::now(), cpu_ns: thread_cpu_ns(), records: 0, bytes: 0 };
    // Every file says what made it, so that any one of them reads alone.
    let head = format!("{{\"k\":\"file\",\"t\":{},\"proc\":\"{process}\",\"unix_ms\":{},\"version\":{},\"note\":{}}}\n", now(), unix_ms(), json_text(orbiters_core::app_version()), json_text(note.unwrap_or("")));
    let _ = s.file.write_all(head.as_bytes());
    s.bytes += head.len() as u64;
    Some(s)
}

fn close(mut s: Segment) {
    if let Some(shared) = RECORDER.get() {
        let pushes = shared.pushes.load(Ordering::Relaxed).max(1);
        // The writer's own cost over the segment: its CPU time and that time's share of one core over the segment's span.
        let cpu_ns = thread_cpu_ns().saturating_sub(s.cpu_ns);
        let wall_ns = s.began.elapsed().as_nanos().max(1) as u64;
        let stats = format!(
            "{{\"k\":\"stats\",\"t\":{},\"writer_cpu_ms\":{:.1},\"writer_cpu_share\":{:.5},\"records\":{},\"bytes\":{},\"dropped\":{},\"push_mean_ns\":{},\"push_worst_ns\":{}}}\n",
            now(),
            cpu_ns as f64 / 1e6,
            cpu_ns as f64 / wall_ns as f64,
            s.records,
            s.bytes,
            shared.dropped.load(Ordering::Relaxed),
            shared.push_ns.load(Ordering::Relaxed) / pushes,
            shared.push_worst_ns.swap(0, Ordering::Relaxed)
        );
        let _ = s.file.write_all(stats.as_bytes());
    }
    let _ = s.file.flush();
}

/// The recorder's files (both processes') kept under `budget` bytes and `most` files, the oldest removed first; pictures earlier builds
/// left go whatever the budget. Files not the recorder's are never touched.
pub fn prune(dir: &Path, budget: u64, most: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(u128, u64, PathBuf)> = Vec::new();
    for e in entries.filter_map(|e| e.ok()) {
        let path = e.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        match owned(name) {
            Some(Owned::OldPicture) => {
                let _ = std::fs::remove_file(&path);
            }
            // The file's own size (a directory listing's lags behind a file another handle still writes, on NTFS).
            Some(Owned::Segment(stamp)) => files.push((stamp, std::fs::metadata(&path).map_or(0, |m| m.len()), path)),
            None => {}
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let mut count = files.len();
    for (_, len, path) in files {
        if total <= budget && count <= most {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
            count -= 1;
        }
    }
}

/// A pose as `[x, y, z` in tenths of a millimetre, `qx, qy, qz, qw` ×10000 (qw ≥ 0)`]`.
pub fn pose(m: &Matrix34) -> [i32; 7] {
    let r = &m.m;
    let trace = r[0][0] + r[1][1] + r[2][2];
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        ((r[2][1] - r[1][2]) / s, (r[0][2] - r[2][0]) / s, (r[1][0] - r[0][1]) / s, 0.25 * s)
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        (0.25 * s, (r[0][1] + r[1][0]) / s, (r[0][2] + r[2][0]) / s, (r[2][1] - r[1][2]) / s)
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        ((r[0][1] + r[1][0]) / s, 0.25 * s, (r[1][2] + r[2][1]) / s, (r[0][2] - r[2][0]) / s)
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        ((r[0][2] + r[2][0]) / s, (r[1][2] + r[2][1]) / s, 0.25 * s, (r[1][0] - r[0][1]) / s)
    };
    let sign = if w < 0.0 { -1.0 } else { 1.0 };
    let q = |v: f32| (v * sign * 10_000.0).round() as i32;
    let tenth_mm = |v: f32| (v * 10_000.0).round() as i32;
    [tenth_mm(r[0][3]), tenth_mm(r[1][3]), tenth_mm(r[2][3]), q(x), q(y), q(z), q(w)]
}

/// The pose [`pose`] wrote, back as a frame.
pub fn unpose(p: &[i32]) -> Option<Matrix34> {
    if p.len() != 7 {
        return None;
    }
    let [x, y, z, w] = [p[3], p[4], p[5], p[6]].map(|v| v as f32 / 10_000.0);
    let n = (x * x + y * y + z * z + w * w).sqrt().max(1e-6);
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
    let at = |v: i32| v as f32 / 10_000.0;
    Some(Matrix34 {
        m: [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), at(p[0])],
            [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), at(p[1])],
            [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), at(p[2])],
        ],
    })
}

fn json_text(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

fn write_pose(out: &mut String, key: &str, m: Option<&Matrix34>) {
    use std::fmt::Write as _;
    match m {
        Some(m) => {
            let p = pose(m);
            let _ = write!(out, ",\"{key}\":[{},{},{},{},{},{},{}]", p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
        }
        None => {
            let _ = write!(out, ",\"{key}\":null");
        }
    }
}

/// Speeds as `[vx, vy, vz` mm/s, `wx, wy, wz` tenths of a degree a second`]`.
fn write_speed(out: &mut String, key: &str, d: Option<&Device>) {
    use std::fmt::Write as _;
    if let Some(d) = d {
        let v = d.velocity.map(|v| (v * 1000.0).round() as i32);
        let w = d.angular.map(|w| (w.to_degrees() * 10.0).round() as i32);
        let _ = write!(out, ",\"{key}\":[{},{},{},{},{},{}]", v[0], v[1], v[2], w[0], w[1], w[2]);
    }
}

fn opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "null".to_string(), |v| v.to_string())
}

fn num(v: f32) -> String {
    if v.is_finite() {
        let r = (v as f64 * 100_000.0).round() / 100_000.0;
        format!("{r}")
    } else {
        "null".to_string()
    }
}

/// One record as its line (without the line's end).
pub fn text(rec: &Rec, out: &mut String) {
    use std::fmt::Write as _;
    match rec {
        Rec::GrabLook { t, optics, held, refused } => {
            let _ = write!(out, "{}", serde_json::json!({"k":"grab-look","t":t,"optics":optics,"held":held,"refused":refused}));
        }
        Rec::GrabHead { t, head } => {
            let _ = write!(out, "{{\"k\":\"grab-head\",\"t\":{t}");
            write_pose(out, "p", head.as_ref());
            out.push('}');
        }
        Rec::Start { process, note } => {
            let _ = write!(out, "{{\"k\":\"start\",\"t\":{},\"proc\":\"{process}\",\"unix_ms\":{},\"note\":{}}}", now(), unix_ms(), json_text(note));
        }
        Rec::Tracking { t, index, device, sticks } => {
            let _ = write!(out, "{{\"k\":\"tracking\",\"t\":{t},\"dev\":{index}");
            write_pose(out, "p", Some(&device.pose));
            write_speed(out, "v", Some(device));
            if let Some(s) = sticks {
                let _ = write!(out, ",\"st\":[[{},{}],[{},{}]]", num(s[0][0]), num(s[0][1]), num(s[1][0]), num(s[1][1]));
            }
            out.push('}');
        }
        Rec::Turn(turn) => {
            let _ = write!(out, "{{\"k\":\"vr\",\"t\":{},\"sample\":\"predicted\",\"pr\":{}", turn.t, num(turn.prediction_s * 1000.0));
            write_pose(out, "hd", turn.head.as_ref().map(|d| &d.pose));
            write_pose(out, "l", turn.hands[0].as_ref().map(|d| &d.pose));
            write_pose(out, "r", turn.hands[1].as_ref().map(|d| &d.pose));
            write_speed(out, "hdv", turn.head.as_ref());
            write_speed(out, "lv", turn.hands[0].as_ref());
            write_speed(out, "rv", turn.hands[1].as_ref());
            let bit = |b: Option<bool>| opt(b.map(u8::from));
            let pull = |p: Option<f32>| opt(p.map(|p| (p * 1000.0).round() as i32));
            let _ = write!(
                out,
                ",\"dev\":[{},{}],\"g\":[{},{}],\"p\":[{},{}],\"tr\":[{},{}],\"st\":{}}}",
                opt(turn.devices[0]),
                opt(turn.devices[1]),
                bit(turn.grips[0]),
                bit(turn.grips[1]),
                pull(turn.pulls[0]),
                pull(turn.pulls[1]),
                u8::from(turn.triggers[0]),
                u8::from(turn.triggers[1]),
                turn.sticks.map_or_else(|| "null".into(), |s| format!("[[{},{}],[{},{}]]", num(s[0][0]), num(s[0][1]), num(s[1][0]), num(s[1][1])))
            );
        }
        Rec::Camera(c) => {
            let _ = write!(out, "{{\"k\":\"cam\",\"t\":{},\"held\":{},\"g\":[{},{}],\"u\":{},\"side\":{}", c.t, opt(c.held), u8::from(c.grips[0]), u8::from(c.grips[1]), num(c.unit * 1000.0), u8::from(c.right_side));
            write_pose(out, "cl", c.hands[0].as_ref());
            write_pose(out, "cr", c.hands[1].as_ref());
            write_pose(out, "c", c.copy.as_ref());
            write_pose(out, "s", c.shown.as_ref());
            let _ = write!(out, ",\"source\":\"room\",\"clearance\":{}", num(c.clearance));
            out.push('}');
        }
        Rec::CameraPose { t, received, pose, smooth, level } => {
            let age_ms = t.saturating_sub(*received) as f64 / 1e6;
            let _ = write!(out, "{{\"k\":\"ev\",\"e\":\"vrchat_pose_used\",\"t\":{t},\"received\":{received},\"v\":{age_ms},\"pose\":[{},{},{},{},{},{}],\"smooth\":{},\"level\":{}}}",
                num(pose[0]), num(pose[1]), num(pose[2]), num(pose[3]), num(pose[4]), num(pose[5]), opt(*smooth), opt(*level));
        }
        Rec::Osc { t, out: sent, msg } => {
            let address = std::str::from_utf8(&msg.address[..msg.address_len]).expect("copied from UTF-8");
            let values = &msg.values[..msg.count];
            let _ = write!(out, "{{\"k\":\"osc\",\"t\":{t},\"o\":{},\"a\":{},\"v\":[", u8::from(*sent), json_text(address));
            for (i, v) in values.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&num(*v));
            }
            out.push_str("]}");
        }
        Rec::Event { t, what, hand, value, note } => {
            let _ = write!(out, "{{\"k\":\"ev\",\"t\":{t},\"e\":\"{what}\",\"h\":{},\"v\":{}", opt(*hand), value.map_or_else(|| "null".to_string(), num));
            if let Some(note) = note {
                let _ = write!(out, ",\"n\":{}", json_text(note));
            }
            out.push('}');
        }
        Rec::Label { t, index, pose: m } => {
            let p = pose(m);
            let _ = write!(out, "{{\"k\":\"lab\",\"t\":{t},\"slot\":{index},\"p\":[[{},{},{},{},{},{},{}]]}}", p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(a: f32, at: [f32; 3]) -> Matrix34 {
        Matrix34 { m: [[a.cos(), 0.0, a.sin(), at[0]], [0.0, 1.0, 0.0, at[1]], [-a.sin(), 0.0, a.cos(), at[2]]] }
    }

    /// Every record reads back as JSON, poses come back within a tenth of a millimetre and a hundredth of a degree, and the text a turn
    /// takes is small (the ten minutes the owner's try needs fit the budget many times over).
    #[test]
    fn records_read_back_and_poses_round_trip() {
        let hand = turned(0.7, [0.123_45, 1.2, -0.3]);
        let d = Device { pose: hand, velocity: [1.5, -0.2, 0.0], angular: [0.0, 6.0, 0.0] };
        let turn = Turn { t: 5, prediction_s: 0.0312, head: Some(d), hands: [Some(d), None], devices: [Some(3), None], grips: [Some(true), None], pulls: [Some(0.8), None], triggers: [false, true], sticks: Some([[0.0, 0.5], [0.0, 0.0]]) };
        let cam = Camera { t: 6, hands: [Some(hand), None], grips: [true, false], held: Some(0), copy: Some(hand), shown: Some(hand), unit: 0.0008, right_side: false, ..Default::default() };
        let recs = [
            Rec::Turn(turn),
            Rec::Camera(cam),
            Rec::Osc { t: 7, out: false, msg: Osc::collect("", "/usercamera/Pose", [1.0, 2.0, 3.0, 10.0, 20.0, f32::NAN].into_iter().map(Some)).unwrap() },
            Rec::Event { t: 8, what: "taken", hand: Some(1), value: Some(0.012), note: Some("a \"quoted\" note") },
            Rec::Label { t: 9, index: 0, pose: hand },
            Rec::CameraPose { t: 12, received: 9, pose: [0.0; 6], smooth: None, level: Some(false) },
        ];
        let mut sizes = Vec::new();
        for rec in &recs {
            let mut line = String::new();
            text(rec, &mut line);
            sizes.push(line.len());
            let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert!(v["k"].is_string() && v["t"].is_u64(), "{line}");
        }
        let mut line = String::new();
        text(recs.last().unwrap(), &mut line);
        let used: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!((used["received"].as_u64(), used["level"].as_bool()), (Some(9), Some(false)));
        assert!(used["smooth"].is_null());
        line.clear();
        text(&recs[0], &mut line);
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        let back: Vec<i32> = v["l"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as i32).collect();
        let m = unpose(&back).unwrap();
        for i in 0..3 {
            assert!((m.m[i][3] - hand.m[i][3]).abs() < 1e-4, "place");
            for j in 0..3 {
                assert!((m.m[i][j] - hand.m[i][j]).abs() < 3e-4, "turn");
            }
        }
        assert_eq!(v["lv"], serde_json::json!([1500, -200, 0, 0, 3438, 0]));
        assert!(sizes[0] < 320 && sizes[1] < 400, "{sizes:?}");
        line.clear();
        text(&Rec::Camera(Camera { clearance: 12.5, ..cam }), &mut line);
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["source"], "room");
        assert_eq!(v["s"], v["c"]);
        assert_eq!(v["clearance"], 12.5);
        assert!(v.get("ride").is_none() && v.get("render_hand").is_none());
        assert!(line.len() < 400, "{line}");
    }

    /// Only VRChat's camera, tracking, motion and scale, and N4N0's anchor are kept; never the chatbox or the avatar's other parameters.
    #[test]
    fn only_camera_tracking_motion_and_anchor_messages_are_kept() {
        let address = "/tracking/vrsystem/leftwrist/pose";
        assert!(Osc::collect("", address, std::iter::repeat(Some(0.0)).take(17)).is_none());
        assert!(Osc::collect("", &"a".repeat(161), std::iter::empty()).is_none());
        for kept in ["/usercamera/Pose", "/usercamera/Mode", "/tracking/vrsystem/head/pose", "/avatar/parameters/VelocityX", "/avatar/parameters/AngularY", "/avatar/parameters/N4N0/World/A0", "/avatar/parameters/N4N0/World/B3", "/avatar/parameters/N4N0/World/Eyes/A0", "/avatar/parameters/N4N0/World/Hold", "/avatar/parameters/N4N0/World/Avatar", "/avatar/parameters/EyeHeightAsMeters", "/avatar/change"] {
            assert!(osc_kept(kept), "{kept}");
        }
        // An avatar's own parameter under the anchor's prefix names anything: never kept, so its name never reaches the disk.
        for not in ["/chatbox/input", "/avatar/parameters/MuteSelf", "/avatar/parameters/N4N0/Menu/Open", "/avatar/parameters/GestureLeft", "/input/Jump",
                    "/avatar/parameters/N4N0/World/PrivateLabel", "/avatar/parameters/N4N0/World/A4", "/avatar/parameters/N4N0/World/Eyes/Hold", "/avatar/parameters/N4N0/World/A0x"] {
            assert!(!osc_kept(not), "{not}");
        }
        for (name, kept) in [("N4N0/World/PrivateLabel", false), ("N4N0/World/Eyes/B1", true)] {
            assert_eq!(parameter_kept(name), kept, "{name}");
        }
        // Camera and tracking addresses: the known ones as themselves, any other as "other", never its text.
        for (address, recorded) in [
            ("/usercamera/Pose", Some("/usercamera/Pose")),
            ("/tracking/vrsystem/rightwrist/pose", Some("/tracking/vrsystem/rightwrist/pose")),
            ("/usercamera/Alice's bank PIN 4521", Some(OTHER_ADDRESS)),
            ("/usercamera/Pose/Alice", Some(OTHER_ADDRESS)),
            ("/tracking/vrsystem/Alice/pose", Some(OTHER_ADDRESS)),
            ("/usercamera/", Some(OTHER_ADDRESS)),
            ("/avatar/parameters/N4N0/World/Alice", None),
            ("/chatbox/input", None),
        ] {
            assert_eq!(recorded_address(address), recorded, "{address}");
        }
    }

    /// A made-up camera or tracking address goes through the recorder to the disk as "other": its text is nowhere in the file, while a
    /// known address next to it is written as itself.
    #[test]
    fn a_made_up_osc_address_never_reaches_the_disk() {
        let _one = recorder_turn(true);
        let dir = shared_test_dir();
        start_in("test", "osc".into(), dir.clone());
        set_in_vr(true);
        osc(now(), false, "/usercamera/Secret label AliceQZ", [Some(1.0)].into_iter());
        osc(now(), true, "/tracking/vrsystem/AliceQZ/pose", [Some(1.0), Some(2.0)].into_iter());
        osc(now(), false, "/usercamera/Zoom", [Some(45.0)].into_iter());
        let waited = Instant::now();
        let all = || names(&dir).iter().filter_map(|n| std::fs::read_to_string(dir.join(n)).ok()).collect::<String>();
        while !all().contains("/usercamera/Zoom") && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let text = all();
        assert!(text.contains("\"a\":\"/usercamera/Zoom\""), "the known address is written");
        assert!(text.matches("\"a\":\"other\"").count() >= 2, "both made-up addresses are written as other");
        assert!(!text.contains("AliceQZ") && !text.contains("Secret"), "no made-up text on disk");
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-flight-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut left: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        left.sort();
        left
    }

    /// Files not the recorder's that look like its names, near misses of the one picture shape earlier builds wrote and of the
    /// segment formatter's names: pruning never touches them.
    const NOT_OURS: [&str; 10] = [
        "notes.txt",
        "1796638601445-overlay.txt",
        "1796638601445-overlay.jsonl",
        "0001796638601445-service.jsonl",
        "7-eye-reference.jpg",
        "7-eye-camera.jpg",
        "1796638601445-eye-taken-0.jpg",
        "1796638601445-eye-camera.jpeg",
        "0796638601445-eye-camera.jpg",
        "17966386014450-eye-camera.jpg",
    ];

    /// The writer's own names are the ones pruned (2026 stamps, as the writer formats them): the oldest go first once the size passes
    /// the budget; the picture name earlier builds wrote (`<13-digit unix ms>-eye-camera.jpg`) goes at once; anything else stays,
    /// near misses included.
    #[test]
    fn the_oldest_files_go_first() {
        let dir = temp_dir("prune");
        let start: u128 = 1_796_638_601_445; // 2026-12-07, 13 digits as `unix_ms` gives it
        for i in 0..10u128 {
            std::fs::write(dir.join(segment_name(start + i, if i % 2 == 0 { "overlay" } else { "service" })), vec![b'x'; 1000]).unwrap();
        }
        std::fs::write(dir.join(format!("{}-eye-camera.jpg", start + 20)), vec![b'x'; 1000]).unwrap();
        for name in NOT_OURS {
            std::fs::write(dir.join(name), vec![b'x'; 500]).unwrap();
        }
        prune(&dir, 4500, MOST_FILES);
        let mut want: Vec<String> = (6..10u128).map(|i| segment_name(start + i, if i % 2 == 0 { "overlay" } else { "service" })).collect();
        want.extend(NOT_OURS.iter().map(|n| n.to_string()));
        want.sort();
        assert_eq!(names(&dir), want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// More files than the count allows (each small, far under the size budget): the oldest go until the count is met.
    #[test]
    fn more_files_than_the_count_allows_lose_the_oldest() {
        let dir = temp_dir("count");
        let start: u128 = 1_796_638_601_445;
        for i in 0..(MOST_FILES as u128 + 5) {
            std::fs::write(dir.join(segment_name(start + i, "overlay")), b"x").unwrap();
        }
        prune(&dir, BUDGET_BYTES, MOST_FILES);
        let left = names(&dir);
        assert_eq!(left.len(), MOST_FILES);
        assert_eq!(left.first().unwrap(), &segment_name(start + 5, "overlay"));
        assert_eq!(left.last().unwrap(), &segment_name(start + MOST_FILES as u128 + 4, "overlay"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A segment's name reads back as the recorder's, with its stamp; an unpadded or foreign name never does. The one picture shape
    /// earlier builds wrote reads as an old picture; every near miss reads as not ours.
    #[test]
    fn segment_names_read_back() {
        assert_eq!(owned(&segment_name(1_796_638_601_445, "overlay")), Some(Owned::Segment(1_796_638_601_445)));
        assert_eq!(owned(&segment_name(1_796_638_601_445, "service")), Some(Owned::Segment(1_796_638_601_445)));
        assert_eq!(owned(&segment_name(1, "other")), None);
        assert_eq!(owned("1796638601445-eye-camera.jpg"), Some(Owned::OldPicture));
        assert_eq!(owned("x-eye-a.jpg"), None);
        for name in NOT_OURS {
            assert_eq!(owned(name), None, "{name}");
        }
    }

    /// The count holds when segments open: a folder already at the cap, then a new segment from each process (the overlay's and the
    /// service's writers share it). The folder never holds more than MOST_FILES of the recorder's files, the new segments are kept,
    /// the oldest went, and files not the recorder's stay.
    #[test]
    fn the_count_holds_when_segments_open() {
        let dir = temp_dir("open");
        let start: u128 = 1_700_000_000_000; // 2023: older than any segment opened now
        for i in 0..MOST_FILES as u128 {
            std::fs::write(dir.join(segment_name(start + i, if i % 2 == 0 { "overlay" } else { "service" })), b"x").unwrap();
        }
        for name in NOT_OURS {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let ours = |dir: &Path| names(dir).into_iter().filter(|n| matches!(owned(n), Some(Owned::Segment(_)))).collect::<Vec<_>>();
        let a = open(&dir, "overlay", None).expect("opens");
        assert_eq!(ours(&dir).len(), MOST_FILES, "after the first open");
        let b = open(&dir, "service", None).expect("opens");
        let left = ours(&dir);
        assert_eq!(left.len(), MOST_FILES, "after the second open");
        assert_eq!(left.first().unwrap(), &segment_name(start + 2, "overlay"), "the two oldest went");
        let new = left.iter().filter(|n| matches!(owned(n), Some(Owned::Segment(s)) if s >= start + MOST_FILES as u128)).count();
        assert_eq!(new, 2, "both new segments kept: {:?}", &left[left.len() - 3..]);
        for name in NOT_OURS {
            assert!(dir.join(name).exists(), "{name} stays");
        }
        drop((a, b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every event a camera can raise (take, let go, close, reposition, translation and QR on) goes through the recorder: what lands on
    /// disk is JSON lines of the recorder's own names, never a picture or an image record. (One recorder per process: the folder is the
    /// one the first test to start it chose.)
    #[test]
    fn camera_events_leave_no_picture() {
        let _one = recorder_turn(true);
        start_in("test", "events".into(), shared_test_dir());
        for what in ["taken", "let_go", "closed", "reposition", "translate_on", "qr_on"] {
            event(what, Some(0), None, None);
        }
        let dir = shared_test_dir();
        let waited = Instant::now();
        let has_events = || names(&dir).iter().any(|n| std::fs::read_to_string(dir.join(n)).is_ok_and(|t| t.contains("\"e\":\"qr_on\"")));
        while !has_events() && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(has_events(), "the events reached the disk");
        for name in names(&dir) {
            // The tests' recorder writes `<stamp>-test.jsonl` (the app's are `-overlay`/`-service`): JSON lines, never a picture.
            assert!(name.ends_with("-test.jsonl") && !name.ends_with(".jpg"), "{name}");
            let text = std::fs::read_to_string(dir.join(&name)).unwrap();
            assert!(!text.contains(".jpg") && !text.contains("\"k\":\"pic"), "{name}");
        }
    }

    /// The process's one recorder, one test at a time, with the Settings switch as the test wants it.
    fn recorder_turn(on: bool) -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        set_wanted(on);
        turn
    }

    /// Every file of the folder with its size.
    fn sizes(dir: &Path) -> Vec<(String, u64)> {
        names(dir).into_iter().map(|n| { let len = std::fs::metadata(dir.join(&n)).map_or(0, |m| m.len()); (n, len) }).collect()
    }

    /// The Settings switch is off by default (new and existing installs: a settings file without it reads off). Off, a VR session's
    /// tracked OSC, avatar motion, the overlay's turns, tracking and events write nothing; turned off while a file is open, the file
    /// closes at once and grows no more.
    #[test]
    fn nothing_is_written_while_the_switch_is_off() {
        assert!(!orbiters_core::settings::Settings::default().flight_recorder, "off by default");
        let old: orbiters_core::settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.flight_recorder, "an existing install's settings read off");
        let _one = recorder_turn(true);
        let dir = shared_test_dir();
        start_in("test", "switch".into(), dir.clone());
        set_in_vr(true);
        osc(now(), false, "/usercamera/Zoom", [Some(31.5)].into_iter());
        let all = || names(&dir).iter().filter_map(|n| std::fs::read_to_string(dir.join(n)).ok()).collect::<String>();
        let waited = Instant::now();
        while !all().contains("31.5") && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(all().contains("31.5"), "on, it records");
        set_wanted(false);
        assert!(!on(), "off at once");
        // The writer closes its file within its next turn (half a second).
        std::thread::sleep(Duration::from_millis(1200));
        let before = sizes(&dir);
        let d = Device { pose: turned(0.3, [0.1, 1.0, -0.2]), ..Default::default() };
        let tracked = [orbiters_openvr::Pose { pose_is_valid: true, device_to_absolute: d.pose, ..Default::default() }; 3];
        for i in 0..500 {
            osc(now(), false, "/usercamera/Pose", [Some(i as f32); 6].into_iter());
            osc(now(), false, "/tracking/vrsystem/head/pose", [Some(1.0); 6].into_iter());
            osc_sent("/usercamera/Zoom", &[rosc::OscType::Float(77.25)]);
            parameter(now(), "VelocityX", Some(2.0));
            push(Rec::Turn(Turn { t: now(), head: Some(d), hands: [Some(d), Some(d)], devices: [Some(1), Some(2)], ..Default::default() }));
            tracking(&tracked, None);
            event("taken", Some(0), None, None);
        }
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(sizes(&dir), before, "nothing written or opened while off");
        assert!(!all().contains("77.25"));
    }

    /// Batch 1215 item 5: with no file open (its minute closed, or the switch turned off) the writer is parked on its queue: no
    /// wake-up at all while nothing is recorded (before: two a second for ever, in every process that readied it).
    #[test]
    fn an_idle_writer_is_never_woken() {
        let _one = recorder_turn(true);
        let dir = shared_test_dir();
        start_in("test", "idle".into(), dir.clone());
        event("taken", Some(0), None, None);
        let all = || names(&dir).iter().filter_map(|n| std::fs::read_to_string(dir.join(n)).ok()).collect::<String>();
        let waited = Instant::now();
        while !all().contains("\"e\":\"taken\"") && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        // Off: the file closes within a turn, then the writer waits for the next record.
        set_wanted(false);
        std::thread::sleep(Duration::from_millis(1200));
        let before = WRITER_TURNS.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(3));
        let turns = WRITER_TURNS.load(Ordering::Relaxed) - before;
        println!("idle writer: {turns} wake-ups in 3 s (before: 6)");
        assert_eq!(turns, 0, "an idle writer sleeps");
    }

    fn shared_test_dir() -> PathBuf {
        static DIR: OnceLock<PathBuf> = OnceLock::new();
        DIR.get_or_init(|| temp_dir("recorder")).clone()
    }

    /// What a push costs the headset's loop, measured: a turn's record pushed 20 000 times (the writer drains meanwhile into a temporary
    /// folder). The mean must stay a few microseconds.
    #[test]
    fn a_push_costs_the_loop_microseconds() {
        let _one = recorder_turn(true);
        let dir = shared_test_dir();
        start_in("test", "cost".into(), dir.clone());
        let d = Device { pose: turned(0.3, [0.1, 1.0, -0.2]), velocity: [1.0, 0.0, 0.0], angular: [0.0, 3.0, 0.0] };
        let turn = Turn { t: 1, prediction_s: 0.03, head: Some(d), hands: [Some(d), Some(d)], devices: [Some(1), Some(2)], ..Default::default() };
        let n = 20_000u32;
        let began = Instant::now();
        for i in 0..n {
            push(Rec::Turn(Turn { t: i as u64, ..turn }));
        }
        let mean_us = began.elapsed().as_secs_f64() * 1e6 / n as f64;
        eprintln!("flight push: {mean_us:.2} us mean over {n}");
        assert!(mean_us < 20.0, "{mean_us} us a push");

        let cam = Camera { hands: [Some(d.pose); 2], held: Some(0), copy: Some(d.pose), shown: Some(d.pose), ..Default::default() };
        let tracked = [orbiters_openvr::Pose { pose_is_valid: true, device_to_absolute: d.pose, ..Default::default() }; 3];
        let began = Instant::now();
        let allocations = crate::test_alloc::count(|| {
            for _ in 0..n {
                let t = now();
                push(Rec::Turn(Turn { t, ..turn }));
                push(Rec::Camera(Camera { t, ..cam }));
                tracking(&tracked, None);
                event("taken", Some(0), None, None);
                push(Rec::Label { t, index: 0, pose: d.pose });
                record_osc(t, false, "", "/usercamera/Pose", [Some(0.0); 6].into_iter());
            }
        });
        let sample_us = began.elapsed().as_secs_f64() * 1e6 / n as f64;
        eprintln!("flight mixed sample: {sample_us:.2} us mean over {n}, {allocations} allocations");
        assert_eq!(allocations, 0, "pose-thread allocations");
        // The writer flushes once a second: what it wrote shows within a few.
        let written = || -> u64 { std::fs::read_dir(&dir).map(|r| r.filter_map(|e| e.ok()).map(|e| std::fs::metadata(e.path()).map_or(0, |m| m.len())).sum()).unwrap_or(0) };
        let waited = Instant::now();
        while written() < 1_000_000 && waited.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let dropped = RECORDER.get().map_or(0, |s| s.dropped.load(Ordering::Relaxed));
        eprintln!("flight writer: {} bytes on disk, {dropped} dropped by the full queue (a burst no headset turn makes)", written());
        assert!(written() > 1_000_000, "the writer wrote {} bytes", written());
    }
}
