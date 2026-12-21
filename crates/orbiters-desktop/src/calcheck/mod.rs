//! The calibration check (batch 1227): a two-minute recording, made on the build people run, of how well the overlay's parts sit on
//! VRChat's elements while the head and hands turn. Off unless asked for (Settings › "Calibration check", in the window and in the
//! headset's Settings); it stops by itself after [`LENGTH`] and says where its file is.
//!
//! What it keeps, as numbers only (no picture, no name, no id, no text read or translated):
//! - once per compositor frame: SteamVR's frame timing (index, time, VRChat's `WaitGetPoses` and pose times, presents, the head pose
//!   VRChat drew with), and SteamVR's poses of the head and both controllers at fixed offsets ([`SAMPLE_OFFSETS_S`]) with their speeds;
//! - each turn, for each calibrated element (the camera's tools, the hand player, each translation in the world), which code path placed
//!   it ([`CodePath`]) and the transform sent;
//! - every refusal of a corrector, with its reason and the turn rates then;
//! - the differential picture ([`diff`]): our fiducials beside VRChat's marks in one mirror frame, as an angle at the eye;
//! - which of the seven motions the guide showed when ([`motions`]).
//!
//! Format: one JSON object a line; the only text is each line's kind (`"k"`), every other value is a number, a list of numbers or null
//! (the privacy test holds it). The legend of every code is in `docs/calibration-check.md` and in [`score`].
//!
//! Cost: while it does not record, every hook is one relaxed atomic load ([`on`]) and nothing else: no thread, no call to SteamVR.

#[cfg_attr(not(windows), allow(dead_code))] // no eye pictures off Windows: the looks are Windows' alone
pub mod diff;
#[cfg_attr(not(test), allow(dead_code))] // the harness's and the scorer's halves are used by tests and tools
pub mod motions;
#[cfg_attr(not(test), allow(dead_code))]
pub mod score;

use orbiters_openvr::Matrix34;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long one recording lasts: it ends by itself then.
pub const LENGTH: Duration = Duration::from_secs(120);
/// A file never grows past this (about 7 MB a minute is usual: [`score`] prints the real figure); beyond, the recording ends.
pub const MOST_BYTES: u64 = 32 << 20;
/// At most this many recordings are kept in the folder, the oldest removed first.
pub const MOST_FILES: usize = 12;
/// The writer wakes this often (never once a record): ten times a second.
const WRITER_EVERY: Duration = Duration::from_millis(100);
/// Records waiting for the writer at most; beyond, new ones are dropped and counted.
const QUEUE: usize = 16_384;
/// The format's number, in each file's first line.
pub const FORMAT: u32 = 1;
/// SteamVR's poses of the head and hands asked for at each new compositor frame, in seconds from now (negative: SteamVR's own pose
/// history). The turn's own prediction is recorded too, beside them. Two frames back at 72 Hz: enough to rebuild each device's path at
/// every compositor frame without a gap, even when a turn is late.
pub const SAMPLE_OFFSETS_S: [f32; 3] = [0.0, -0.0139, -0.0278];

/// The folder recordings go to: `<logs>/calibration`.
pub fn folder() -> PathBuf {
    orbiters_core::paths::logs_dir().join("calibration")
}

/// The camera tools' plane as last placed while a recording runs (the copy's frame and its unit), for the fiducials and the looks.
static PLANE: Mutex<Option<(Plane, std::time::Instant)>> = Mutex::new(None);

/// Where the camera's tools stand: the copy's frame, its unit (metres a panel unit), whether our framing guide shows over it.
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub frame: Matrix34,
    pub unit: f32,
    pub guided: bool,
}

/// Kept by the camera's turn while a recording runs.
pub fn set_plane(plane: Option<Plane>) {
    use orbiters_core::locks::*;
    // A turn that places nothing keeps the last place and its time: the looks then say how stale it is.
    let mut kept = PLANE.locked();
    *kept = plane.map(|p| (p, std::time::Instant::now()));
}

/// The camera tools' plane now (none: not shown, or no recording).
pub fn plane() -> Option<Plane> {
    plane_placed().map(|(p, _)| p)
}

/// The same, with when the camera's turn last placed it (the overlay paused, for a headset read as taken off, places nothing).
pub fn plane_placed() -> Option<(Plane, std::time::Instant)> {
    use orbiters_core::locks::*;
    if on() { *PLANE.locked() } else { None }
}

/// The calibrated elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Element {
    CameraTools = 0,
    HandPlayer = 1,
    Translation = 2,
}

/// Which code path placed an element this turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CodePath {
    /// Carried by a controller: the copy rides the hand's pose.
    DeviceCarry = 0,
    /// Put where a solve of VRChat's marks (or the screen's card) says it is, this turn.
    MarksSolve = 1,
    /// Nudged by VRChat's OSC camera pose (`/usercamera/Pose`).
    OscResync = 2,
    /// VRChat's behaviour copied without a measure this turn (lying, flying, smooth movement; a resting screen; the world's motion model).
    BehaviourCopy = 3,
    /// An eased correction or glide under way.
    EasedCorrection = 4,
    /// Held where it was: a press froze it, a pickup waits for proof, a stand-in.
    PinnedPending = 5,
    /// Not shown ([`Hidden`] says why).
    Hidden = 6,
}

/// Why an element is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Hidden {
    No = 0,
    NotOpen = 1,
    AwaitingMarks = 2,
    Unreadable = 3,
    MenusUp = 4,
    NotSeen = 5,
}

/// The correctors that refuse while something moves. `Resync` and `Translation` are reserved in format 1: their refusals are not
/// told yet (the OSC resync drops a pose without a reason; a translation reading is used or replaced, never refused).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
#[repr(u8)]
pub enum Corrector {
    /// `camera_reposition::check_eye_window`: a look refused because the head moved over the picture's drawing window.
    EyeWindow = 0,
    /// A camera look's vote set aside (the hand moved, history unknown, too few marks...).
    CameraVote = 1,
    /// The keeper's measure refused.
    Keeper = 2,
    /// `camera_reckon::Resync::sample`: VRChat's OSC pose not used.
    Resync = 3,
    /// `hand_anchor::correct_from`: a hand player sighting not used.
    HandPlayer = 4,
    /// A translation reading not used.
    Translation = 5,
}

/// Why a corrector refused. A closed list: the reasons the code gives as text are mapped to these by [`reason_of`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    Other = 0,
    HeadMoved = 1,
    HandMoved = 2,
    HistoryUnknown = 3,
    TooFewMarks = 4,
    WidthMismatch = 5,
    FarFromBelief = 6,
    TooFast = 7,
    NotQuiet = 8,
    Stale = 9,
    Unconfirmed = 10,
}

/// The closed reason for a refusal the code says in words (never kept as text).
pub fn reason_of(words: &str) -> Reason {
    let w = words.to_ascii_lowercase();
    if w.contains("head") && (w.contains("moved") || w.contains("turn")) {
        Reason::HeadMoved
    } else if w.contains("hand") && (w.contains("moved") || w.contains("moving") || w.contains("still")) {
        Reason::HandMoved
    } else if w.contains("history") || w.contains("unknown") {
        Reason::HistoryUnknown
    } else if w.contains("mark") && (w.contains("few") || w.contains("fifth") || w.contains("missed") || w.contains("<")) {
        Reason::TooFewMarks
    } else if w.contains("width") {
        Reason::WidthMismatch
    } else if w.contains("far") || w.contains("off") {
        Reason::FarFromBelief
    } else if w.contains("fast") || w.contains("speed") {
        Reason::TooFast
    } else if w.contains("quiet") {
        Reason::NotQuiet
    } else if w.contains("old") || w.contains("stale") || w.contains("late") {
        Reason::Stale
    } else if w.contains("confirm") {
        Reason::Unconfirmed
    } else {
        Reason::Other
    }
}

/// Why a recording ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ended {
    Time = 0,
    SwitchedOff = 1,
    Size = 2,
    VrEnded = 3,
}

/// A tracked device's pose (position and rotation as a quaternion w, x, y, z) and speeds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Device {
    pub p: [f32; 3],
    pub q: [f32; 4],
    pub v: [f32; 3],
    pub w: [f32; 3],
}

impl Device {
    pub fn of(pose: &orbiters_openvr::Pose) -> Option<Self> {
        pose.pose_is_valid.then(|| Self { p: position(&pose.device_to_absolute), q: quaternion(&pose.device_to_absolute), v: pose.velocity, w: pose.angular_velocity })
    }

    /// The pose as a matrix (its quaternion is w, x, y, z).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn matrix(&self) -> Matrix34 {
        let [w, x, y, z] = self.q;
        let p = self.p;
        Matrix34 {
            m: [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y), p[0]],
                [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x), p[1]],
                [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y), p[2]],
            ],
        }
    }
}

/// One set of the head's and hands' poses, `offset_s` from when it was asked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub offset_s: f32,
    /// Head, left hand, right hand.
    pub devices: [Option<Device>; 3],
}

/// A compositor frame's timing as SteamVR gave it, and the poses asked for when it was seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub t: u64,
    pub index: u32,
    pub system_time_s: f64,
    pub wait_get_poses_ms: f32,
    pub new_poses_ready_ms: f32,
    pub new_frame_ready_ms: f32,
    pub submit_ms: f32,
    pub presents: u32,
    pub mis_presented: u32,
    pub dropped: u32,
    pub reprojection_flags: u32,
    pub client_interval_ms: f32,
    pub app_gpu_ms: f32,
    /// When SteamVR first showed it (batch 1227 frame clock: whether a frame is first seen on the vsync it was due, and what the
    /// transfer to a wireless headset adds): vsyncs until ready for use, until first viewed, and the transfer's latency.
    pub vsyncs_ready: u32,
    pub vsyncs_to_first_view: u32,
    pub transfer_latency_ms: f32,
    /// The head pose VRChat drew this frame with.
    pub hmd: Option<Device>,
    /// The time since vsync and the prediction horizon our turn used, when this frame was seen.
    pub since_vsync_s: f32,
    pub horizon_s: f32,
    /// The display's reported frequency.
    pub display_hz: f32,
    /// At the turn's horizon, then at [`SAMPLE_OFFSETS_S`].
    pub predicted: Sample,
    pub samples: [Sample; SAMPLE_OFFSETS_S.len()],
}

/// One line of a recording.
#[derive(Clone, Debug, PartialEq)]
pub enum Rec {
    Frame(Box<Frame>),
    /// An element placed (`index`: a translation's slot), by `path`, at `transform` (`size`: the camera's unit, a screen's width).
    Place { t: u64, element: Element, index: u16, path: CodePath, hidden: Hidden, transform: Option<Matrix34>, size: f32 },
    Refusal { t: u64, corrector: Corrector, reason: Reason },
    /// The differential picture ([`diff::Offsets`]).
    Diff { t: u64, element: Element, measured: diff::Offsets },
    /// A translation moved by a fresh reading: how far it was off then.
    Correction { t: u64, element: Element, mm: f32, deg: f32 },
    /// The guide shows motion `motion` (0: getting ready) at `fast` speed from now.
    Step { t: u64, motion: u8, fast: bool },
    /// Once a second: VRChat's OSC signals the overlay saw over that second ([`Osc`]).
    Osc { t: u64, seen: Osc },
    /// The held camera's turn (batch 1227 frame-clock2): how old the pose of VRChat's frame on screen is on the vsync our picture
    /// lands on (`age_s`, None while the clock has no reading), the holding hand's speed (m/s), how far the tools are over to VRChat's
    /// frame's hands (0 to 1), and the clock's own error: VRChat's head in the newest record against the head redone from our polls
    /// (mm at half a metre).
    /// `placement`: which placing drew the tools ([`Placement`]); `reshown`: VRChat's frame on screen is the one of our previous turn (no
    /// new frame came between: the compositor shows it again; None while the clock is unknown); `fps`: VRChat's frame rate.
    Held { t: u64, placement: Placement, age_s: Option<f32>, reshown: Option<bool>, fps: Option<f32>, hand_mps: f32, ease: f32, head_mm: Option<f32> },
}

/// Which placing drew the held camera's tools in a turn ([`Rec::Held`]'s `"p"`), and the summary's lines per placing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Placement {
    /// nightly.22's placing: "Follow VRChat's frame timing" off (the default).
    Today = 0,
    /// The switch on and VRChat's frame clock known: the hand pose VRChat used for the frame on screen (frame clock 2).
    FrameClock = 1,
    /// The switch on, the clock not known yet (or easing over): today's turn prediction.
    FrameClockWaiting = 2,
}

/// The summary's bands ([`Tally`]): VRChat's rate under 25, 25 to 40, over 40 frames a second, or not known (3); the holding hand's
/// speed under 0.3, 0.3 to 0.7, over 0.7 m/s.
pub fn rate_band(fps: Option<f32>) -> u8 {
    match fps {
        Some(f) if f < 25.0 => 0,
        Some(f) if f <= 40.0 => 1,
        Some(_) => 2,
        None => 3,
    }
}

pub fn speed_band(mps: f32) -> u8 {
    if mps < 0.3 {
        0
    } else if mps <= 0.7 {
        1
    } else {
        2
    }
}

/// A look's offset at the copy's distance (millimetres): the mean of its fiducials' angles at the eye times the copy's distance, with
/// two fiducials found at least.
pub fn look_mm(m: &diff::Offsets) -> Option<f32> {
    let found: Vec<f32> = m.mrad.iter().flatten().map(|a| a.abs()).filter(|a| a.is_finite()).collect();
    (found.len() >= 2 && m.depth_m.is_finite() && m.depth_m > 0.0).then(|| found.iter().sum::<f32>() / found.len() as f32 * m.depth_m)
}

/// A camera look counts toward the summary when a held turn was written this near it.
const TALLY_NEAR_NS: u64 = 100_000_000;

/// The summary kept while writing: each camera look's offset (mm) under the placing, rate band and speed band of the held turn
/// nearest before it; at the end one line per placing used ([`Tally::lines`]).
#[derive(Default)]
pub struct Tally {
    last: Option<(u64, Placement, u8, u8)>,
    kept: Vec<(Placement, u8, u8, f32)>,
}

impl Tally {
    pub fn see(&mut self, rec: &Rec) {
        match rec {
            Rec::Held { t, placement, fps, hand_mps, .. } => self.last = Some((*t, *placement, rate_band(*fps), speed_band(*hand_mps))),
            Rec::Diff { t, element: Element::CameraTools, measured } => {
                if let (Some((at, p, fb, vb)), Some(mm)) = (self.last, look_mm(measured)) {
                    if t.abs_diff(at) <= TALLY_NEAR_NS {
                        self.kept.push((p, fb, vb, mm));
                    }
                }
            }
            _ => {}
        }
    }

    /// One line per placing used: `{"k":"m","p":placing,"n":looks,"p50":mm,"p90":mm,"by":[[rate band,speed band,n,p50,p90],…]}`.
    pub fn lines(&self) -> Vec<String> {
        let tenth = |v: &mut Vec<f32>| -> (f32, f32) {
            v.sort_by(f32::total_cmp);
            let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
            (at(0.5), at(0.9))
        };
        let mut out = Vec::new();
        for p in [Placement::Today, Placement::FrameClock, Placement::FrameClockWaiting] {
            let mut all: Vec<f32> = self.kept.iter().filter(|k| k.0 == p).map(|k| k.3).collect();
            if all.is_empty() {
                continue;
            }
            let n = all.len();
            let (p50, p90) = tenth(&mut all);
            let mut line = format!("{{\"k\":\"m\",\"p\":{},\"n\":{n},\"p50\":{p50:.2},\"p90\":{p90:.2},\"by\":[", p as u8);
            let mut first = true;
            for fb in 0..4u8 {
                for vb in 0..3u8 {
                    let mut v: Vec<f32> = self.kept.iter().filter(|k| k.0 == p && k.1 == fb && k.2 == vb).map(|k| k.3).collect();
                    if v.is_empty() {
                        continue;
                    }
                    let n = v.len();
                    let (a, b) = tenth(&mut v);
                    if !first {
                        line.push(',');
                    }
                    first = false;
                    let _ = write!(line, "[{fb},{vb},{n},{a:.2},{b:.2}]");
                }
            }
            line.push_str("]}");
            out.push(line);
        }
        out
    }
}

/// VRChat's OSC signals over one second, as the overlay saw them: how many new values of each (a lower bound of what VRChat sent: the
/// service hands the overlay its newest values, not each message), and whether OSC was heard at all.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Osc {
    /// `/usercamera/Pose`: VRChat's own pose of its camera panel.
    pub camera_pose: u16,
    /// `/tracking/...` wrists said by VRChat (left, right).
    pub wrists: [u16; 2],
    /// VRChat's player moving (`VelocityX/Y/Z`, `AngularY`).
    pub world_moved: u16,
    /// Distinct OSC addresses VRChat sent values for so far.
    pub addresses: u32,
    /// VRChat sent something within the last minute; within the last few seconds.
    pub receiving: bool,
    pub heard_lately: bool,
}

/// What the recording runs on, as numbers SteamVR reports (no name is written: each is mapped to a code, [`driver_code`] and
/// [`model_code`]). The first line of each file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chain {
    pub display_hz: f32,
    /// The headset's driver: how its pictures reach it ([`driver_code`]).
    pub driver: u8,
    /// The headset's family ([`model_code`]).
    pub model: u8,
    /// SteamVR's Motion Smoothing setting: 1 on, 0 off, -1 not said. A streaming app's own smoothing (Virtual Desktop's SSW, Steam
    /// Link's) is not reported to SteamVR and cannot be seen here; each frame's reprojection flags say what SteamVR itself did.
    pub smoothing: i8,
    /// SteamVR's supersampling (render resolution scale), -1 when not said.
    pub resolution_scale: f32,
    /// The headset's vsync to photons time (ms), as its driver says.
    pub vsync_to_photons_ms: f32,
}

/// The headset driver's code from SteamVR's tracking system name: 1 lighthouse (SteamVR tracking), 2 oculus (Oculus Link / Air
/// Link), 3 Virtual Desktop, 4 Steam Link, 5 ALVR, 6 Windows Mixed Reality, 7 Pico streaming, 8 a null or test driver, 0 other.
pub fn driver_code(tracking_system: &str) -> u8 {
    let n = tracking_system.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if n.contains("lighthouse") {
        1
    } else if n.contains("virtualdesktop") {
        3
    } else if n.contains("oculus") {
        2
    } else if n.contains("vrlink") || n.contains("steamlink") {
        4
    } else if n.contains("alvr") {
        5
    } else if n.contains("holographic") || n.contains("windowsmr") {
        6
    } else if n.contains("pico") {
        7
    } else if n.contains("null") || n.contains("sandbox") || n.contains("orbiters") {
        8
    } else {
        0
    }
}

/// The headset family's code from its model number: 1 Quest, 2 Quest 2, 3 Quest 3, 4 Quest 3S, 5 Quest Pro, 10 Index, 11 Vive,
/// 12 Pico, 13 Bigscreen Beyond, 14 Windows Mixed Reality, 0 other.
pub fn model_code(model: &str) -> u8 {
    let m = model.to_ascii_lowercase();
    if m.contains("quest pro") || m.contains("questpro") {
        5
    } else if m.contains("quest 3s") || m.contains("quest3s") {
        4
    } else if m.contains("quest 3") || m.contains("quest3") {
        3
    } else if m.contains("quest 2") || m.contains("quest2") {
        2
    } else if m.contains("quest") || m.contains("oculus") || m.contains("meta") {
        1
    } else if m.contains("index") {
        10
    } else if m.contains("vive") {
        11
    } else if m.contains("pico") {
        12
    } else if m.contains("beyond") {
        13
    } else if m.contains("mixed reality") || m.contains("reverb") {
        14
    } else {
        0
    }
}

impl Chain {
    /// Read from SteamVR once, when a recording starts.
    pub fn of(steamvr: &orbiters_openvr::Client) -> Self {
        use orbiters_openvr::prop;
        let text = |p| steamvr.string_property(0, p).unwrap_or_default();
        Self {
            display_hz: steamvr.float_property(0, prop::DISPLAY_FREQUENCY).filter(|x| x.is_finite()).unwrap_or(0.0),
            driver: driver_code(&text(prop::TRACKING_SYSTEM_NAME)),
            model: model_code(&text(prop::MODEL_NUMBER)),
            smoothing: steamvr.setting_bool(c"steamvr", c"motionSmoothing").map_or(-1, i8::from),
            resolution_scale: steamvr.setting_float(c"steamvr", c"supersampleScale").filter(|x| x.is_finite()).unwrap_or(-1.0),
            vsync_to_photons_ms: steamvr.float_property(0, prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|x| x.is_finite()).map_or(-1.0, |s| s * 1000.0),
        }
    }
}

impl Rec {
#[cfg_attr(not(test), allow(dead_code))]
    /// One record of every kind, each field set: what the privacy and format tests write. A kind added to [`Rec`] must be added here
    /// (the match below does not compile otherwise), so no new field reaches a file untested.
    pub fn examples() -> Vec<Rec> {
        let m = Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.4]] };
        let d = Device { p: [0.1, 1.2, -0.3], q: [1.0, 0.0, 0.0, 0.0], v: [0.1, 0.0, 0.0], w: [0.0, 3.0, 0.0] };
        let s = Sample { offset_s: -0.0139, devices: [Some(d), None, Some(d)] };
        let f = Frame { t: 1, index: 7, system_time_s: 12.5, wait_get_poses_ms: 1.0, new_poses_ready_ms: 2.0, new_frame_ready_ms: 9.0, submit_ms: 8.0, presents: 2, mis_presented: 1, dropped: 0, reprojection_flags: 0, client_interval_ms: 27.8, app_gpu_ms: 10.0, vsyncs_ready: 1, vsyncs_to_first_view: 2, transfer_latency_ms: 0.5, hmd: Some(d), since_vsync_s: 0.004, horizon_s: 0.03, display_hz: 72.0, predicted: s, samples: [s; 3] };
        let out = vec![
            Rec::Frame(Box::new(f)),
            Rec::Place { t: 2, element: Element::CameraTools, index: 0, path: CodePath::DeviceCarry, hidden: Hidden::No, transform: Some(m), size: 0.0007 },
            Rec::Refusal { t: 3, corrector: Corrector::EyeWindow, reason: Reason::HeadMoved },
            Rec::Diff { t: 4, element: Element::CameraTools, measured: diff::Offsets::example() },
            Rec::Correction { t: 5, element: Element::Translation, mm: 12.0, deg: 1.5 },
            Rec::Step { t: 6, motion: 3, fast: true },
            Rec::Osc { t: 7, seen: Osc { camera_pose: 30, wrists: [12, 11], world_moved: 4, addresses: 60, receiving: true, heard_lately: true } },
            Rec::Held { t: 8, placement: Placement::FrameClock, age_s: Some(0.0417), reshown: Some(true), fps: Some(21.5), hand_mps: 0.8, ease: 1.0, head_mm: Some(1.5) },
        ];
        for r in &out {
            match r {
                Rec::Frame(_) | Rec::Place { .. } | Rec::Refusal { .. } | Rec::Diff { .. } | Rec::Correction { .. } | Rec::Step { .. } | Rec::Osc { .. } | Rec::Held { .. } => {}
            }
        }
        out
    }
}

// ---- writing ---------------------------------------------------------------------------------------------------------------------------

fn num(out: &mut String, v: f32, decimals: usize) {
    if !v.is_finite() {
        out.push_str("null");
        return;
    }
    let mut one = String::with_capacity(16);
    let _ = write!(one, "{v:.decimals$}");
    // Trailing zeros say nothing: "1.500" is "1.5", "-0.000" is "0".
    if one.contains('.') {
        let kept = one.trim_end_matches('0').trim_end_matches('.').len();
        one.truncate(kept);
    }
    if one == "-0" {
        one = "0".into();
    }
    out.push_str(&one);
}

fn nums(out: &mut String, vs: &[f32], decimals: usize) {
    out.push('[');
    for (i, v) in vs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        num(out, *v, decimals);
    }
    out.push(']');
}

fn device(out: &mut String, d: &Option<Device>) {
    match d {
        None => out.push_str("null"),
        Some(d) => {
            out.push('[');
            nums(out, &d.p, 4);
            out.push(',');
            nums(out, &d.q, 5);
            out.push(',');
            nums(out, &d.v, 3);
            out.push(',');
            nums(out, &d.w, 3);
            out.push(']');
        }
    }
}

fn sample(out: &mut String, s: &Sample) {
    out.push('[');
    num(out, s.offset_s, 4);
    for d in &s.devices {
        out.push(',');
        device(out, d);
    }
    out.push(']');
}

fn matrix(out: &mut String, m: &Option<Matrix34>) {
    match m {
        None => out.push_str("null"),
        Some(m) => {
            let flat: Vec<f32> = m.m.iter().flatten().copied().collect();
            nums(out, &flat, 5);
        }
    }
}

/// A record as its line (without the line's end).
pub fn line(rec: &Rec, out: &mut String) {
    let n = num;
    match rec {
        Rec::Frame(f) => {
            let _ = write!(out, "{{\"k\":\"f\",\"t\":{},\"i\":{},\"st\":{:.6},\"wgp\":", f.t, f.index, f.system_time_s);
            n(out, f.wait_get_poses_ms, 3);
            out.push_str(",\"npr\":");
            n(out, f.new_poses_ready_ms, 3);
            out.push_str(",\"nfr\":");
            n(out, f.new_frame_ready_ms, 3);
            out.push_str(",\"sub\":");
            n(out, f.submit_ms, 3);
            let _ = write!(out, ",\"pr\":{},\"mis\":{},\"drop\":{},\"rf\":{},\"cfi\":", f.presents, f.mis_presented, f.dropped, f.reprojection_flags);
            n(out, f.client_interval_ms, 3);
            out.push_str(",\"gpu\":");
            n(out, f.app_gpu_ms, 3);
            let _ = write!(out, ",\"vr\":{},\"vfv\":{},\"xfer\":", f.vsyncs_ready, f.vsyncs_to_first_view);
            n(out, f.transfer_latency_ms, 3);
            out.push_str(",\"hmd\":");
            device(out, &f.hmd);
            out.push_str(",\"sv\":");
            n(out, f.since_vsync_s, 5);
            out.push_str(",\"hz\":");
            n(out, f.display_hz, 2);
            out.push_str(",\"ph\":");
            n(out, f.horizon_s, 5);
            out.push_str(",\"pp\":");
            sample(out, &f.predicted);
            out.push_str(",\"s\":[");
            for (i, s) in f.samples.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                sample(out, s);
            }
            out.push_str("]}");
        }
        Rec::Place { t, element, index, path, hidden, transform, size } => {
            let _ = write!(out, "{{\"k\":\"p\",\"t\":{t},\"e\":{},\"n\":{index},\"c\":{},\"w\":{},\"m\":", *element as u8, *path as u8, *hidden as u8);
            matrix(out, transform);
            out.push_str(",\"u\":");
            n(out, *size, 7);
            out.push('}');
        }
        Rec::Refusal { t, corrector, reason } => {
            let _ = write!(out, "{{\"k\":\"r\",\"t\":{t},\"c\":{},\"y\":{}}}", *corrector as u8, *reason as u8);
        }
        Rec::Diff { t, element, measured } => {
            let _ = write!(out, "{{\"k\":\"d\",\"t\":{t},\"e\":{},", *element as u8);
            measured.write(out);
            out.push_str(",\"mm\":");
            match look_mm(measured) {
                Some(mm) => n(out, mm, 2),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        Rec::Correction { t, element, mm, deg } => {
            let _ = write!(out, "{{\"k\":\"c\",\"t\":{t},\"e\":{},\"mm\":", *element as u8);
            n(out, *mm, 2);
            out.push_str(",\"deg\":");
            n(out, *deg, 3);
            out.push('}');
        }
        Rec::Held { t, placement, age_s, reshown, fps, hand_mps, ease, head_mm } => {
            let _ = write!(out, "{{\"k\":\"a\",\"t\":{t},\"p\":{},\"age\":", *placement as u8);
            match age_s {
                Some(a) => n(out, *a * 1000.0, 2),
                None => out.push_str("null"),
            }
            out.push_str(",\"re\":");
            match reshown {
                Some(r) => out.push_str(if *r { "1" } else { "0" }),
                None => out.push_str("null"),
            }
            out.push_str(",\"fps\":");
            match fps {
                Some(f) => n(out, *f, 2),
                None => out.push_str("null"),
            }
            out.push_str(",\"v\":");
            n(out, *hand_mps, 3);
            out.push_str(",\"ease\":");
            n(out, *ease, 3);
            out.push_str(",\"head\":");
            match head_mm {
                Some(h) => n(out, *h, 2),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        Rec::Step { t, motion, fast } => {
            let _ = write!(out, "{{\"k\":\"s\",\"t\":{t},\"m\":{motion},\"fast\":{}}}", u8::from(*fast));
        }
        Rec::Osc { t, seen } => {
            let _ = write!(
                out,
                "{{\"k\":\"o\",\"t\":{t},\"cam\":{},\"wr\":[{},{}],\"mv\":{},\"addr\":{},\"rx\":{},\"hl\":{}}}",
                seen.camera_pose, seen.wrists[0], seen.wrists[1], seen.world_moved, seen.addresses, u8::from(seen.receiving), u8::from(seen.heard_lately)
            );
        }
    }
}

/// The first line of a file: the format, when, the chain it runs on ([`Chain`]) and the app's version as numbers (the nightly's last).
fn header(t: u64, unix_ms: u128, chain: &Chain) -> String {
    let version: Vec<u32> = orbiters_core::app_version().split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
    let mut out = format!("{{\"k\":\"h\",\"v\":{FORMAT},\"t\":{t},\"unix_ms\":{unix_ms},\"hz\":");
    num(&mut out, chain.display_hz, 2);
    let _ = write!(out, ",\"drv\":{},\"model\":{},\"ms\":{},\"ss\":", chain.driver, chain.model, chain.smoothing);
    num(&mut out, chain.resolution_scale, 2);
    out.push_str(",\"v2p\":");
    num(&mut out, chain.vsync_to_photons_ms, 2);
    out.push_str(",\"app\":[");
    out.push_str(&version.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
    out.push_str("]}");
    out
}

// ---- the recording -----------------------------------------------------------------------------------------------------------------

/// Whether a recording runs: what every hook asks first. One relaxed load.
#[inline]
pub fn on() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

static RECORDING: AtomicBool = AtomicBool::new(false);
/// A session is open (recording, or ended by its writer and not yet closed): [`tick`] looks no further while it is not.
static OPEN: AtomicBool = AtomicBool::new(false);
/// A finished recording waits for [`take_finished`].
static FINISHED_READY: AtomicBool = AtomicBool::new(false);
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static DROPPED: AtomicU64 = AtomicU64::new(0);
/// The writer's last news: a recording that ended, once.
static FINISHED: Mutex<Option<Finished>> = Mutex::new(None);

struct Session {
    tx: SyncSender<Msg>,
    began: Instant,
    length: Duration,
    path: PathBuf,
    thread: Option<std::thread::JoinHandle<()>>,
}

enum Msg {
    Rec(Rec),
    End(Ended),
}

/// A recording that ended: its file, why, and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub path: PathBuf,
    pub why: Ended,
    pub records: u64,
    pub bytes: u64,
    pub dropped: u64,
    /// The writer's own CPU time over the recording, and how often it woke.
    pub writer_cpu_ms: f32,
    pub wakes: u64,
}

/// Starts a recording into `<folder>/<unix ms>.jsonl` for [`LENGTH`]. Its file's path, or why not. A recording under way is kept.
pub fn begin(chain: Chain) -> Result<PathBuf, String> {
    begin_in(&folder(), LENGTH, MOST_BYTES, chain)
}

/// [`begin`] into `dir`, for `length`, at most `most_bytes` (tests).
pub fn begin_in(dir: &Path, length: Duration, most_bytes: u64, chain: Chain) -> Result<PathBuf, String> {
    let mut session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = session.as_ref() {
        return Ok(s.path.clone());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    prune(dir, MOST_FILES - 1);
    let unix_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = dir.join(format!("{unix_ms:015}.jsonl"));
    let file = std::fs::OpenOptions::new().create_new(true).write(true).open(&path).map_err(|e| e.to_string())?;
    let (tx, rx) = sync_channel(QUEUE);
    let head = header(now(), unix_ms, &chain);
    let written = path.clone();
    let thread = std::thread::Builder::new()
        .name("calibration check".into()) // i18n: not shown (a thread's name)
        .spawn(move || write_loop(file, written, head, most_bytes, rx))
        .map_err(|e| e.to_string())?;
    DROPPED.store(0, Ordering::Relaxed);
    *session = Some(Session { tx, began: Instant::now(), length, path: path.clone(), thread: Some(thread) });
    OPEN.store(true, Ordering::Relaxed);
    RECORDING.store(true, Ordering::Relaxed);
    Ok(path)
}

/// Ends the recording under way without waiting (the overlay's turn never stalls on it): the writer closes the file at its next
/// wake, and [`take_finished`] tells.
pub fn end(why: Ended) {
    if let Some(t) = close(why) {
        // Not joined: it ends by itself within [`WRITER_EVERY`].
        drop(t);
    }
}

/// Ends the recording under way and waits for its file to be closed (SteamVR or the app ending: nothing is left half written).
pub fn end_and_wait(why: Ended) {
    if let Some(t) = close(why) {
        let _ = t.join();
    }
}

fn close(why: Ended) -> Option<std::thread::JoinHandle<()>> {
    RECORDING.store(false, Ordering::Relaxed);
    OPEN.store(false, Ordering::Relaxed);
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    // The queue may be full: the end waits for room rather than be lost (the writer drains it within its next wake).
    let _ = s.tx.send(Msg::End(why));
    drop(s.tx);
    s.thread.take()
}

/// Each turn while recording: ends it when its time is up. Seconds left, if one runs.
pub fn tick() -> Option<f32> {
    if !OPEN.load(Ordering::Relaxed) {
        return None;
    }
    if !on() {
        // The writer may have ended it (its size): the session is closed here.
        let ended = SESSION.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if ended {
            end(Ended::Size);
        }
        return None;
    }
    let due = {
        let session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        session.as_ref().map(|s| (s.length.saturating_sub(s.began.elapsed())).as_secs_f32())
    };
    match due {
        Some(left) if left <= 0.0 => {
            end(Ended::Time);
            None
        }
        other => other,
    }
}

/// The file of the recording under way.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn recording_path() -> Option<PathBuf> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.path.clone())
}

/// Seconds since the recording began, if one runs.
/// How far into the recording the guide card in the headset is (none: no recording, nothing shown): what the overlay's turn gives it.
pub fn guide_elapsed() -> Option<f32> {
    elapsed().filter(|_| on())
}

/// The switch as the service starts (owner, 2026-12-19: normal use shows nothing of calibration): a check left on by a quit or a crash
/// during its two minutes is not begun again at the next start, guide card and all. Turned on again only in Settings.
pub fn not_carried_over(settings: &mut orbiters_core::settings::Settings) {
    settings.calibration_check = false;
}

/// What the settings become when a recording ends (its two minutes, its size, VR ended or switched off): the switch off, and the file
/// kept to be shown beside it.
pub fn settings_when_finished(done: &Finished) -> serde_json::Value {
    serde_json::json!({ "calibration_check": false, "calibration_check_last": done.path })
}

pub fn elapsed() -> Option<f32> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.began.elapsed().as_secs_f32())
}

/// The recording that ended since the last call, once.
pub fn take_finished() -> Option<Finished> {
    if !FINISHED_READY.swap(false, Ordering::Relaxed) {
        return None;
    }
    FINISHED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Hands a record to the writer: never waits; a full queue drops it (counted).
pub fn push(rec: Rec) {
    if !on() {
        return;
    }
    let session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = session.as_ref() {
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = s.tx.try_send(Msg::Rec(rec)) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn now() -> u64 {
    orbiters_core::clock::now_ns()
}

/// A refusal, when recording.
pub fn refused(corrector: Corrector, reason: Reason) {
    if on() {
        push(Rec::Refusal { t: now(), corrector, reason });
    }
}

/// A refusal the code says in words: kept as its closed reason only. The eye window's refusals (the head moved over, or was not
/// tracked over, the picture's drawing window) are told apart from the corrector that asked.
pub fn refused_said(corrector: Corrector, words: &str) {
    if on() {
        let corrector = if words.contains("drawing window") { Corrector::EyeWindow } else { corrector };
        let reason = if words.contains("did not cover") { Reason::HistoryUnknown } else { reason_of(words) };
        push(Rec::Refusal { t: now(), corrector, reason });
    }
}

/// A placement, when recording.
/// The held camera's turn ([`Rec::Held`]).
pub fn held(placement: Placement, age_s: Option<f32>, reshown: Option<bool>, fps: Option<f32>, hand_mps: f32, ease: f32, head_mm: Option<f32>) {
    if on() {
        push(Rec::Held { t: now(), placement, age_s, reshown, fps, hand_mps, ease, head_mm });
    }
}

pub fn placed(element: Element, index: u16, path: CodePath, hidden: Hidden, transform: Option<Matrix34>, size: f32) {
    if on() {
        push(Rec::Place { t: now(), element, index, path, hidden, transform, size });
    }
}

fn write_loop(file: std::fs::File, path: PathBuf, head: String, most_bytes: u64, rx: Receiver<Msg>) {
    lowest_priority();
    let cpu_began = thread_cpu_ns();
    let mut out = std::io::BufWriter::with_capacity(256 << 10, file);
    let mut bytes = head.len() as u64 + 1;
    let _ = writeln!(out, "{head}");
    let mut records = 0u64;
    let mut text = String::with_capacity(2048);
    let mut why = Ended::SwitchedOff;
    let mut tally = Tally::default();
    // Woken [`WRITER_EVERY`], never by each record: what came meanwhile is written in one go.
    let mut wakes = 0u64;
    'writing: loop {
        std::thread::sleep(WRITER_EVERY);
        wakes += 1;
        loop {
            match rx.try_recv() {
                Ok(Msg::Rec(rec)) => {
                    tally.see(&rec);
                    text.clear();
                    line(&rec, &mut text);
                    text.push('\n');
                    // The file's bound: the recording ends rather than grow past it.
                    if bytes + text.len() as u64 > most_bytes.saturating_sub(256) {
                        why = Ended::Size;
                        RECORDING.store(false, Ordering::Relaxed);
                        break 'writing;
                    }
                    if out.write_all(text.as_bytes()).is_ok() {
                        bytes += text.len() as u64;
                        records += 1;
                    }
                }
                Ok(Msg::End(w)) => {
                    why = w;
                    break 'writing;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'writing,
            }
        }
    }
    let dropped = DROPPED.load(Ordering::Relaxed);
    let writer_cpu_ms = thread_cpu_ns().saturating_sub(cpu_began) as f32 / 1e6;
    let end = format!("{{\"k\":\"e\",\"t\":{},\"why\":{},\"rec\":{records},\"bytes\":{bytes},\"drop\":{dropped},\"cpu_ms\":{writer_cpu_ms:.2},\"wk\":{wakes}}}\n", now(), why as u8);
    // The summary, one line per placing used, before the end line (counted in neither records nor the size bound: a few lines).
    for summary in tally.lines() {
        let _ = writeln!(out, "{summary}");
    }
    let _ = out.write_all(end.as_bytes());
    let _ = out.flush();
    *FINISHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Finished { path, why, records, bytes: bytes + end.len() as u64, dropped, writer_cpu_ms, wakes });
    FINISHED_READY.store(true, Ordering::Relaxed);
}

/// Keeps at most `kept` of the recordings in `dir` (the newest), removing only files named as [`begin_in`] names them.
fn prune(dir: &Path, kept: usize) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut ours: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.len() == 21 && n.ends_with(".jsonl") && n[..15].bytes().all(|b| b.is_ascii_digit())))
        .collect();
    ours.sort();
    while ours.len() > kept {
        let _ = std::fs::remove_file(ours.remove(0));
    }
}

fn thread_cpu_ns() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: the calling thread's pseudo-handle and four owned FILETIMEs.
        if unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) }.is_ok() {
            let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
            return (ticks(k) + ticks(u)) * 100;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

fn lowest_priority() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
        // SAFETY: the calling thread's pseudo-handle.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
    }
}

// ---- poses -------------------------------------------------------------------------------------------------------------------------

pub fn position(m: &Matrix34) -> [f32; 3] {
    [m.m[0][3], m.m[1][3], m.m[2][3]]
}

/// A rotation matrix's quaternion (w, x, y, z), w never negative.
pub fn quaternion(m: &Matrix34) -> [f32; 4] {
    let r = |i: usize, j: usize| m.m[i][j];
    let trace = r(0, 0) + r(1, 1) + r(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [0.25 * s, (r(2, 1) - r(1, 2)) / s, (r(0, 2) - r(2, 0)) / s, (r(1, 0) - r(0, 1)) / s]
    } else if r(0, 0) > r(1, 1) && r(0, 0) > r(2, 2) {
        let s = (1.0 + r(0, 0) - r(1, 1) - r(2, 2)).sqrt() * 2.0;
        [(r(2, 1) - r(1, 2)) / s, 0.25 * s, (r(0, 1) + r(1, 0)) / s, (r(0, 2) + r(2, 0)) / s]
    } else if r(1, 1) > r(2, 2) {
        let s = (1.0 + r(1, 1) - r(0, 0) - r(2, 2)).sqrt() * 2.0;
        [(r(0, 2) - r(2, 0)) / s, (r(0, 1) + r(1, 0)) / s, 0.25 * s, (r(1, 2) + r(2, 1)) / s]
    } else {
        let s = (1.0 + r(2, 2) - r(0, 0) - r(1, 1)).sqrt() * 2.0;
        [(r(1, 0) - r(0, 1)) / s, (r(0, 2) + r(2, 0)) / s, (r(1, 2) + r(2, 1)) / s, 0.25 * s]
    };
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    let sign = if q[0] < 0.0 { -1.0 } else { 1.0 };
    q.map(|v| v / n * sign)
}

#[cfg_attr(not(test), allow(dead_code))]
/// The rotation matrix and position of a quaternion pose.
pub fn matrix_of(p: [f32; 3], q: [f32; 4]) -> Matrix34 {
    let [w, x, y, z] = q;
    Matrix34 {
        m: [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y), p[0]],
            [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x), p[1]],
            [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y), p[2]],
        ],
    }
}

// ---- the per-frame sampler (overlay turn) ------------------------------------------------------------------------------------------

/// What the sampler asks of SteamVR: a trait so that the tests count the calls (none while not recording).
pub trait Source {
    /// The last few compositor frames, oldest first.
    fn frames(&mut self, out: &mut [orbiters_openvr::compositor::FrameTiming]) -> usize;
    /// SteamVR's poses `seconds` from now (negative: from its history).
    fn poses(&mut self, seconds: f32, out: &mut [orbiters_openvr::Pose; orbiters_openvr::MAX_DEVICES]);
    /// The controllers' device indices (left, right).
    fn hands(&mut self) -> [Option<u32>; 2];
}

impl Source for &orbiters_openvr::Client {
    fn frames(&mut self, out: &mut [orbiters_openvr::compositor::FrameTiming]) -> usize {
        self.compositor().map_or(0, |c| c.frame_timings(out))
    }
    fn poses(&mut self, seconds: f32, out: &mut [orbiters_openvr::Pose; orbiters_openvr::MAX_DEVICES]) {
        self.predicted_poses(orbiters_openvr::Universe::Standing, seconds, out);
    }
    fn hands(&mut self) -> [Option<u32>; 2] {
        use orbiters_openvr::ControllerRole;
        [ControllerRole::LeftHand, ControllerRole::RightHand].map(|r| self.controller_index(r))
    }
}

/// The overlay turn's sampler: each new compositor frame since the last turn, recorded once, with the poses then.
#[derive(Default)]
pub struct Sampler {
    last_index: Option<u32>,
    pub frames_recorded: u64,
}

impl Sampler {
    /// Each overlay turn. Does nothing (no call at all) unless a recording runs.
    pub fn turn(&mut self, source: &mut impl Source, since_vsync_s: f32, horizon_s: f32, display_hz: f32) {
        if !on() {
            self.last_index = None;
            return;
        }
        let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 4];
        let n = source.frames(&mut timings);
        let fresh: Vec<orbiters_openvr::compositor::FrameTiming> = timings[..n].iter().filter(|t| self.last_index.is_none_or(|last| t.frame_index > last)).copied().collect();
        let Some(newest) = fresh.last().map(|t| t.frame_index) else { return };
        // One set of poses per turn that saw a new frame: the frames it saw are dated by their own times; the poses are now's.
        let hands = source.hands();
        let t = now();
        let predicted = sample_of(source, hands, horizon_s);
        let samples = SAMPLE_OFFSETS_S.map(|o| sample_of(source, hands, o));
        for timing in fresh {
            let frame = Frame {
                t,
                index: timing.frame_index,
                system_time_s: timing.system_time_s,
                wait_get_poses_ms: timing.wait_get_poses_called_ms,
                new_poses_ready_ms: timing.new_poses_ready_ms,
                new_frame_ready_ms: timing.new_frame_ready_ms,
                submit_ms: timing.submit_frame_ms,
                presents: timing.num_frame_presents,
                mis_presented: timing.num_mis_presented,
                dropped: timing.num_dropped_frames,
                reprojection_flags: timing.reprojection_flags,
                client_interval_ms: timing.client_frame_interval_ms,
                app_gpu_ms: timing.total_render_gpu_ms,
                vsyncs_ready: timing.num_vsyncs_ready_for_use,
                vsyncs_to_first_view: timing.num_vsyncs_to_first_view,
                transfer_latency_ms: timing.transfer_latency_ms,
                hmd: Device::of(&timing.hmd_pose),
                since_vsync_s,
                horizon_s,
                display_hz,
                // The poses go with the newest frame alone (the others' lines say their own timing).
                predicted: if timing.frame_index == newest { predicted } else { Sample::default() },
                samples: if timing.frame_index == newest { samples } else { [Sample::default(); SAMPLE_OFFSETS_S.len()] },
            };
            push(Rec::Frame(Box::new(frame)));
            self.frames_recorded += 1;
        }
        self.last_index = Some(newest);
    }
}

fn sample_of(source: &mut impl Source, hands: [Option<u32>; 2], offset_s: f32) -> Sample {
    let mut poses = [orbiters_openvr::Pose::default(); orbiters_openvr::MAX_DEVICES];
    source.poses(offset_s, &mut poses);
    let of = |i: Option<u32>| i.and_then(|i| poses.get(i as usize)).and_then(Device::of);
    Sample { offset_s, devices: [Device::of(&poses[0]), of(hands[0]), of(hands[1])] }
}

#[cfg(test)]
mod tests;
