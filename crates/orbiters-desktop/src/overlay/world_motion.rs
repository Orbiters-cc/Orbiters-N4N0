//! How the player moves through VRChat's world, for a 3D capture that stays in that world (batch 2026-11-30, M2).
//!
//! VRChat owns the scene: walking with the stick, turning with it, jumping, falling, a world's own movers and teleports
//! move VRChat's world through SteamVR's play space, and an overlay kept in the play space slides off it. While a 3D
//! capture shows (around the person, or small and left in the room), the overlay asks the service for VRChat's speeds and
//! its camera's pose (`ToService::WorldMotion`), and each turn this works out how the world moved through the play space
//! since the last ([`orbiters_translate::motion::Locomotion`]): the 3D view moves the capture by as much
//! (`worlds::view::View::world_moved`).
//!
//! **Measuring it.** A development build started with `ORBITERS_WORLD_MOTION_RECORD=<file>` writes every turn's head and
//! sticks and every value VRChat said to that file (`orbiters_translate::replay::Record`, a JSON object a line; in the VR
//! sandbox, `world-motion.jsonl` in its logs folder when `world-motion.on` is there), and asks
//! for VRChat's values all the time it runs; a file `<file>.mark` that appears is a mark (its text, then it is removed):
//! the sandbox harness names the parts of a run with them (`tools/vr-sandbox/world_motion_run.py`).
//! `orbiters_translate::replay` replays such a file and measures the estimate against VRChat's own camera.

use crate::backend::Ctl;
use orbiters_translate::geometry::{IDENTITY, M34};
use orbiters_translate::motion::{Input, Locomotion};
use orbiters_translate::replay::Record;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One turn of the overlay, as far as this goes.
pub struct Turn<'a> {
    /// A 3D capture shows that follows the world.
    pub following: bool,
    pub player: bool,
    /// Live translation reads the headset's view: its translations follow the world too, so N4N0's world anchor is held for
    /// them as for a capture (batch 1130 M round 11: it was held only for a capture, and translation alone never had it).
    pub translating: bool,
    /// QR codes are looked for in the headset's view ([`super::codes`]): their marks follow the world as a capture does.
    pub codes: bool,
    /// The head in the standing space, when tracked.
    pub head: Option<M34>,
    /// Both hands' sticks (x right, y forward), a stick taken from VRChat at rest; and which hand walks in VRChat.
    pub sticks: [[f32; 2]; 2],
    pub walk_hand: usize,
    /// SteamVR's dashboard is up: VRChat gets no input then.
    pub dashboard: bool,
    /// Each hand's grip is held (VRChat's camera may be in that hand).
    pub grips: [bool; 2],
    /// What VRChat said since the last turn (`Backend::take_locomotion`).
    pub locomotion: &'a [(Instant, String, f32)],
}

/// Where a development build records: `ORBITERS_WORLD_MOTION_RECORD`, or in the VR sandbox (whose programs get no
/// environment of their own) `world-motion.jsonl` in its logs folder when `world-motion.on` is there as it starts.
fn record_to() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ORBITERS_WORLD_MOTION_RECORD") {
        return Some(PathBuf::from(path));
    }
    std::env::var_os("ORBITERS_VR_SANDBOX_ROOT")?;
    let logs = PathBuf::from(std::env::var_os("ORBITERS_SANDBOX_LOGS")?);
    logs.join("world-motion.on").is_file().then(|| logs.join("world-motion.jsonl"))
}

/// A build the VR sandbox started, with `anchor-batch-1205.on` in its logs folder: batch 1205's estimate of the world (each anchor
/// reading against the one before, no VRChat scale) instead of the fused one, so one release build shows both, before and after
/// (batch 1206). Never outside the sandbox.
pub(super) fn sandbox_tuning() -> Option<orbiters_translate::motion::Tuning> {
    std::env::var_os("ORBITERS_VR_SANDBOX_ROOT")?;
    let logs = PathBuf::from(std::env::var_os("ORBITERS_SANDBOX_LOGS")?);
    logs.join("anchor-batch-1205.on").is_file().then(orbiters_translate::motion::Tuning::batch_1205)
}

/// Whether the service is asked for VRChat's values and N4N0's world anchor is held: while a capture follows the world, while live
/// translation reads the headset's view, while codes are looked for in it, and while a development build records.
fn anchor_wanted(following: bool, translating: bool, codes: bool, recording: bool) -> bool {
    following || translating || codes || recording
}

/// Whether the estimate begins afresh this turn: a capture starts following, or codes start being looked for with nothing followed (`already`)
/// before. A capture's start takes the codes' world with it: they are placed again.
fn begins(capture_starts: bool, codes_start: bool, already: bool) -> bool {
    capture_starts || codes_start && !already
}

struct Recorder {
    file: std::io::BufWriter<std::fs::File>,
    marks: PathBuf,
    marks_read: Option<Instant>,
}

pub struct WorldMotion {
    clock: Instant,
    motion: Locomotion,
    /// VRChat's tracking scale as last said (batch 1206), for a fresh estimate.
    tracking_scale: Option<f32>,
    /// Following since the last time it was not.
    following: bool,
    /// And looking for codes; how many times the estimate began afresh ([`WorldMotion::epoch`]).
    codes: bool,
    begun: u32,
    steps: bool,
    /// What the service was last told (`Backend::world_motion`).
    told: Option<bool>,
    recorder: Option<Recorder>,
}

impl Default for WorldMotion {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldMotion {
    pub fn new() -> Self {
        // A development build, or any build the VR sandbox started (batch 1206: the owner's release builds are proven there).
        let recordable = cfg!(debug_assertions) || std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_some();
        let recorder = if recordable { record_to() } else { None }.and_then(|path| {
            let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| super::vr_log::line(&format!("the world motion recording could not be opened: {e}"))).ok()?; // i18n: not shown (a log's line)
            let mut marks = path.clone().into_os_string();
            marks.push(".mark");
            Some(Recorder { file: std::io::BufWriter::new(file), marks: PathBuf::from(marks), marks_read: None })
        });
        let mut this = Self { clock: Instant::now(), motion: Locomotion::default(), following: false, codes: false, begun: 0, steps: false, told: None, recorder, tracking_scale: None };
        if this.recorder.is_some() {
            this.begin();
            let start = Record::Start { t: 0.0, player_height: this.motion.player_height, steps: this.steps, desktop: false };
            this.write(&start);
        }
        this
    }

    /// A development build records every turn (`ORBITERS_WORLD_MOTION_RECORD`).
    pub fn recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// Includes corrections from the world anchor as well as stick and OSC motion.
    pub fn tracking(&self) -> M34 {
        self.motion.to_tracking
    }

    /// Which world the estimate is of: another once it began afresh, or lost where things are (a teleport, another scale). What was placed in one
    /// has no place in the next.
    pub fn epoch(&self) -> u64 {
        (u64::from(self.begun) << 32) | u64::from(self.motion.registration)
    }

    /// A pose of the play space in the world's own space, where it stays as the player moves; and back.
    pub fn anchor(&self, tracking: &M34) -> M34 {
        self.motion.anchor(tracking)
    }

    pub fn to_tracking(&self, anchored: &M34) -> M34 {
        self.motion.tracking(anchored)
    }

    fn begin(&mut self) {
        self.begun = self.begun.wrapping_add(1);
        self.motion = Locomotion::default();
        if let Some(tuning) = sandbox_tuning() {
            self.motion.tuning = tuning;
        }
        if let Some(s) = self.tracking_scale {
            self.motion.osc_value(0.0, orbiters_translate::motion::TRACKING_SCALE, s);
        }
        self.motion.read_player_height(super::translate::vrchat_player_height());
        self.steps = super::worlds::view::vrchat_turns_in_steps().unwrap_or(false);
    }

    fn write(&mut self, record: &Record) {
        if let Some(r) = self.recorder.as_mut() {
            if let Ok(line) = serde_json::to_string(record) {
                let _ = writeln!(r.file, "{line}");
            }
        }
    }

    fn seconds(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.clock).as_secs_f64()
    }

    /// One turn: how the world moved through the play space since the last (tracking space), while a capture follows it.
    pub fn turn(&mut self, backend: &Ctl, turn: Turn) -> Option<M34> {
        let wanted = anchor_wanted(turn.following, turn.translating, turn.codes, self.recorder.is_some());
        if self.told != Some(wanted) {
            backend.world_motion(wanted);
            self.told = Some(wanted);
        }
        if begins(turn.following && !self.following, turn.codes && !self.codes, self.following || self.codes) && self.recorder.is_none() {
            // What starts following starts from where the world is now.
            self.begin();
        }
        (self.following, self.codes) = (turn.following, turn.codes);
        let now = self.seconds(Instant::now());
        for (at, name, value) in turn.locomotion {
            let at = self.seconds(*at);
            if self.recorder.is_some() {
                self.write(&Record::Osc { t: at, n: name.clone(), v: *value });
            }
            self.motion.osc_value(at, name, *value);
            if name == orbiters_translate::motion::TRACKING_SCALE {
                self.tracking_scale = Some(*value);
            }
        }
        if let Some(r) = self.recorder.as_mut() {
            if r.marks_read.is_none_or(|t| t.elapsed() >= Duration::from_millis(50)) {
                r.marks_read = Some(Instant::now());
                let _ = r.file.flush();
                if let Ok(text) = std::fs::read_to_string(&r.marks) {
                    let _ = std::fs::remove_file(&r.marks);
                    for line in text.lines().filter(|l| !l.trim().is_empty()) {
                        let mark = Record::Mark { t: now, text: line.trim().to_string() };
                        self.write(&mark);
                    }
                }
            }
        }
        let head = turn.head?;
        let walk_hand = turn.walk_hand.min(1);
        let input = Input { now, head, walk: turn.sticks[walk_hand], turn: turn.sticks[1 - walk_hand][0], turn_in_steps: self.steps, menu_up: turn.dashboard, grip: turn.grips.iter().any(|g| *g) };
        if self.recorder.is_some() {
            self.write(&Record::Turn { t: now, head, walk: input.walk, turn: input.turn, menu: input.menu_up, grip: input.grip });
        }
        let moved = if turn.player { player_step(&mut self.motion, &input) } else { self.motion.step(&input) };
        if self.recorder.is_some() {
            // What this estimate shows (batch 1206: a live run's own, to set against replays of it).
            self.write(&Record::Mapped { t: now, to_tracking: self.motion.to_tracking, follow: "world-motion".into() });
        }
        (turn.following && moved != IDENTITY).then_some(moved)
    }
}

/// Before the first clean turn teaches the avatar's own pivot, use the
/// measured root (10 cm behind the headset in standing space). Never store
/// that estimate as a measurement or replace a learnt offset.
pub(super) fn player_step(motion: &mut Locomotion, input: &Input) -> M34 {
    let estimate = [0., 0.10];
    let learning = motion.pivot.offset.is_none();
    if learning { motion.pivot.offset = Some(estimate); }
    let moved = motion.player_step(input);
    if learning && motion.pivot.offset == Some(estimate) { motion.pivot.offset = None; }
    moved
}

#[cfg(test)]
mod anchor_tests {
    /// Batch 1130 M round 11: the owner translated in his headset with an avatar carrying both anchors, and they were never held:
    /// only a capture following the world asked for them, so translation ran on the sticks alone. Translation alone holds them now.
    #[test]
    fn translation_alone_holds_the_world_anchor() {
        assert!(super::anchor_wanted(false, true, false, false));
        assert!(super::anchor_wanted(true, false, false, false));
        assert!(!super::anchor_wanted(false, false, false, false), "nothing that follows the world: the avatar's anchor follows the head");
    }

    /// Batch 1237: codes marked in the view are held in the world with nothing else following it, and never start it over under a capture.
    #[test]
    fn codes_alone_hold_the_world_and_start_it_once() {
        assert!(super::anchor_wanted(false, false, true, false));
        assert!(super::begins(false, true, false), "codes alone: from where the world is now");
        assert!(!super::begins(false, true, true), "a capture follows it already: not moved under it");
        assert!(super::begins(true, false, true), "a capture's start is its own, as before");
        assert!(!super::begins(false, false, true));
    }

    /// Codes placed in one world are not shown in the next.
    #[test]
    fn a_world_begun_again_is_another() {
        let mut motion = super::WorldMotion::new();
        let first = motion.epoch();
        assert_eq!(first, motion.epoch());
        motion.begin();
        let second = motion.epoch();
        assert_ne!(first, second);
        motion.motion.registration += 1;
        assert_ne!(second, motion.epoch(), "a teleport");
        let at = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, 3.0]];
        let back = motion.to_tracking(&motion.anchor(&at));
        assert!(back.iter().flatten().zip(at.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-4));
    }
}
