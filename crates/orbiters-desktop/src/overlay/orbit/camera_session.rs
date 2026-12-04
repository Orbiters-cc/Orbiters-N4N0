//! A real session's record of VRChat's camera panel and our copy of it (batch 1201 G round 5): the sandbox's numbers said 0-5 mm while
//! Enzo, in his headset, saw no change at all, and his logs could not say why (the re-sync wrote nothing, as it never learnt VRChat's world).
//! This writes what a headset session does, to replay it: each overlay turn the head, both hands and their grips, our copy before and after
//! the re-sync; each pose VRChat sent with how old it was when used and its switches; every take, let-go, takeover, put, settle and what was
//! learnt of VRChat's world.
//!
//! On in dev builds (or with `ORBITERS_CAMERA_SESSION` set), only while the camera's tools are wanted. One file per run of the app under
//! `logs/camera-sessions`, the newest [`KEEP`] kept, each at most [`MOST_BYTES`]. No names, ids, pictures or words: poses (mm, and turns as
//! quaternions ×10000), times (ms since the file began), grips and the decisions' kinds and sizes.

use orbiters_openvr::Matrix34;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Session files kept.
pub const KEEP: usize = 10;
/// A file stops growing here (about 25 minutes of the camera out at 90 Hz).
pub const MOST_BYTES: u64 = 40 << 20;

#[derive(Default)]
pub struct Recorder {
    dir: Option<PathBuf>,
    file: Option<std::io::BufWriter<std::fs::File>>,
    start: Option<Instant>,
    written: u64,
    flushed: Option<Instant>,
    /// Off for good (not wanted, could not be opened, or full).
    done: bool,
    world: Option<[i32; 5]>,
}

impl Recorder {
    /// The app's recorder: on in dev builds, writing into the logs.
    pub fn for_app() -> Self {
        let on = orbiters_core::app_version().contains("-dev") || std::env::var_os("ORBITERS_CAMERA_SESSION").is_some();
        Self::new(on.then(|| orbiters_core::paths::logs_dir().join("camera-sessions")))
    }

    /// Writing into `dir` (tests).
    pub fn into(dir: &Path) -> Self {
        Self::new(Some(dir.to_path_buf()))
    }

    fn new(dir: Option<PathBuf>) -> Self {
        Self { done: dir.is_none(), dir, file: None, start: None, written: 0, flushed: None, world: None }
    }

    pub fn on(&self) -> bool {
        !self.done
    }

    fn ms(&mut self, at: Instant) -> f64 {
        let start = *self.start.get_or_insert(at);
        (at.saturating_duration_since(start).as_secs_f64() * 10_000.0).round() / 10.0
    }

    /// One line (a JSON object), the file opened at the first.
    pub fn line(&mut self, at: Instant, mut value: serde_json::Value) {
        if self.done {
            return;
        }
        if self.file.is_none() {
            let Some(dir) = self.dir.clone() else {
                self.done = true;
                return;
            };
            match open(&dir) {
                Some(file) => self.file = Some(file),
                None => {
                    self.done = true;
                    return;
                }
            }
            let version = orbiters_core::app_version();
            self.write(serde_json::json!({ "t": 0.0, "ev": "start", "version": version, "unix_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }));
            self.start = Some(at);
        }
        let t = self.ms(at);
        if let Some(object) = value.as_object_mut() {
            object.insert("t".into(), t.into());
        }
        self.write(value);
        if self.written >= MOST_BYTES {
            self.write(serde_json::json!({ "t": t, "ev": "full" }));
            self.close();
            self.done = true;
            return;
        }
        if self.flushed.is_none_or(|f| at.saturating_duration_since(f).as_secs() >= 1) {
            self.flushed = Some(at);
            if let Some(file) = self.file.as_mut() {
                let _ = file.flush();
            }
        }
    }

    fn write(&mut self, value: serde_json::Value) {
        let Some(file) = self.file.as_mut() else { return };
        let text = value.to_string();
        if writeln!(file, "{text}").is_err() {
            self.file = None;
            self.done = true;
        }
        self.written += text.len() as u64 + 1;
    }

    /// One overlay turn with the camera's tools wanted.
    #[allow(clippy::too_many_arguments)]
    pub fn turn(&mut self, at: Instant, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], pulls: [Option<f32>; 2], triggers: [bool; 2], copy: Option<Matrix34>, shown: Option<Matrix34>, prediction_s: f32) {
        if self.done {
            return;
        }
        let mut line = serde_json::json!({
            "hd": head.map(|m| pose(&m)), "l": hands[0].map(|m| pose(&m)), "r": hands[1].map(|m| pose(&m)),
            "g": grips.map(u8::from), "p": pulls.map(|p| p.map(|v| (v * 100.0).round() as i32)), "tr": triggers.map(u8::from),
            "c": copy.map(|m| pose(&m)), "pr": (prediction_s * 10_000.0).round() / 10.0,
        });
        // The copy as shown, only when the re-sync moved it this turn.
        if shown.is_some() && shown.map(|m| pose(&m)) != copy.map(|m| pose(&m)) {
            line["s"] = serde_json::json!(shown.map(|m| pose(&m)));
        }
        self.line(at, line);
    }

    /// A pose VRChat sent (`received` when it came), as the re-sync took it.
    pub fn vrchat(&mut self, at: Instant, received: Instant, values: [f32; 6], smooth: Option<bool>, level: Option<bool>) {
        if self.done {
            return;
        }
        let v: Vec<f64> = values.iter().map(|v| (*v as f64 * 10_000.0).round() / 10_000.0).collect();
        let age = (at.saturating_duration_since(received).as_secs_f64() * 10_000.0).round() / 10.0;
        self.line(at, serde_json::json!({ "ev": "vrchat", "v": v, "age_ms": age, "sm": smooth, "lv": level }));
    }

    /// What the copy did or the re-sync decided (`what`), how far (m) and with which hand.
    pub fn event(&mut self, at: Instant, what: &str, by_m: Option<f32>, hand: Option<usize>) {
        if self.done {
            return;
        }
        self.line(at, serde_json::json!({ "ev": what, "mm": by_m.map(|b| (b * 10_000.0).round() / 10.0), "h": hand }));
    }

    /// VRChat's world as the re-sync has it: written when it changes.
    pub fn world(&mut self, at: Instant, world: Option<&super::camera_reckon::World>) {
        if self.done {
            return;
        }
        let now = world.map(|w| [(w.yaw.to_degrees() * 100.0).round() as i32, (w.scale * 10_000.0).round() as i32, (w.at[0] * 1000.0).round() as i32, (w.at[1] * 1000.0).round() as i32, (w.at[2] * 1000.0).round() as i32]);
        if now != self.world {
            self.world = now;
            self.line(at, serde_json::json!({ "ev": "world", "yaw_cdeg_scale_e4_at_mm": now }));
        }
    }

    pub fn close(&mut self) {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

/// A new session file in `dir`, the oldest beyond [`KEEP`] removed.
fn open(dir: &Path) -> Option<std::io::BufWriter<std::fs::File>> {
    std::fs::create_dir_all(dir).ok()?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
    old.sort();
    while old.len() >= KEEP {
        let _ = std::fs::remove_file(old.remove(0));
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let file = std::fs::OpenOptions::new().create_new(true).write(true).open(dir.join(format!("{stamp:015}.jsonl"))).ok()?;
    Some(std::io::BufWriter::with_capacity(64 << 10, file))
}

/// A pose as [x, y, z in mm, qx, qy, qz, qw ×10000] (qw ≥ 0).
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
    let mm = |v: f32| (v * 1000.0).round() as i32;
    [mm(r[0][3]), mm(r[1][3]), mm(r[2][3]), q(x), q(y), q(z), q(w)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session's record is small, readable line by line, holds poses and decisions only, and keeps the newest [`KEEP`] files.
    #[test]
    fn a_session_is_recorded_compactly_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("orbiters-camera-session-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..KEEP + 2 {
            std::fs::write(dir.join(format!("{i:015}.jsonl")), "{}\n").unwrap();
        }
        let turned = Matrix34 { m: [[0.0, -1.0, 0.0, 0.1], [1.0, 0.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.3]] };
        let t0 = Instant::now();
        {
            let mut rec = Recorder::into(&dir);
            for k in 0..90u64 {
                let at = t0 + std::time::Duration::from_millis(11 * k);
                rec.turn(at, Some(turned), [None, Some(turned)], [false, true], [Some(0.0), Some(0.8)], [false; 2], Some(turned), Some(turned), 0.031);
            }
            rec.vrchat(t0 + std::time::Duration::from_millis(500), t0 + std::time::Duration::from_millis(480), [1.0, 2.0, 3.0, 10.0, 20.0, 30.0], None, None);
            rec.event(t0 + std::time::Duration::from_millis(600), "taken", None, Some(1));
            rec.world(t0, Some(&crate::overlay::orbit::camera_reckon::World { yaw: 0.5, scale: 0.925, at: [1.0, 0.0, -2.0] }));
        }
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        assert_eq!(files.len(), KEEP, "the newest kept");
        let text = std::fs::read_to_string(files.last().unwrap()).unwrap();
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["ev"], "start");
        assert_eq!(lines[1]["r"], serde_json::json!([100, 1200, -300, 0, 0, 7071, 7071]));
        assert!(lines.iter().any(|l| l["ev"] == "vrchat" && l["age_ms"] == 20.0));
        assert!(lines.iter().any(|l| l["ev"] == "world"));
        assert!(text.len() / 90 < 260, "{} bytes a turn", text.len() / 90);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poses_round_trip_their_turn() {
        let a = 0.7f32;
        let m = Matrix34 { m: [[a.cos(), 0.0, a.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-a.sin(), 0.0, a.cos(), 0.0]] };
        let p = pose(&m);
        assert_eq!([p[3], p[5]], [0, 0]);
        assert!(((p[4] as f32 / 10_000.0) - (a / 2.0).sin()).abs() < 2e-4 && ((p[6] as f32 / 10_000.0) - (a / 2.0).cos()).abs() < 2e-4);
    }
}
