//! Privacy-safe structured diagnostics trace for OSC pose carrying.
//!
//! Writes bounded JSONL lines to `<logs_dir>/n4n0-app/pose-carry.jsonl` (using [`orbiters_core::paths::logs_dir`]).
//! Records only technical kinds, locomotion system IDs, parameter names, values, and timings — NEVER avatar IDs,
//! avatar names, user IDs, usernames, world IDs, or filesystem paths.

use orbiters_core::osc::OscValue;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum trace file size before rotating to `.old`.
const MAX_TRACE_BYTES: u64 = 512 * 1024;

/// A single parameter write or observation recorded in a trace event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraceParam {
    pub name: String,
    pub value: serde_json::Value,
}

impl TraceParam {
    pub fn from_osc(name: &str, value: &OscValue) -> Self {
        let v = match value {
            OscValue::Bool(b) => serde_json::Value::Bool(*b),
            OscValue::Int(i) => serde_json::Value::from(*i),
            OscValue::Float(f) => serde_json::Value::from(*f),
            OscValue::Text(_) => serde_json::Value::String("<redacted>".to_string()),
        };
        Self { name: name.to_string(), value: v }
    }
}

/// Kind of pose-carry diagnostic event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    Detect,
    SwitchSnapshot,
    Plan,
    StepSend,
    StepRetry,
    Verified,
    Aborted,
    FailedRollback,
    UnsupportedTarget,
    Timeout,
    /// A pose press was seen on the worn avatar (`pose_id` is its emote code): it is carried at the next switch.
    PoseSeen,
    /// The pose in force ended (`reason`: what ended it, as the add-on itself would).
    PoseForgotten,
    /// At a switch the avatar was in a pose N4N0 never saw chosen (taken before it watched): nothing to carry.
    PoseUnknown,
    /// A watched parameter as VRChat sent it while a carry waited or played, before any filtering (its order against the
    /// carry's own steps is what a live check reads).
    Heard,
}

/// One privacy-safe pose-carry trace record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraceEvent {
    pub ts_ms: u64,
    pub kind: TraceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<TraceParam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl TraceEvent {
    pub fn new(kind: TraceKind) -> Self {
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            ts_ms,
            kind,
            source_system: None,
            target_system: None,
            pose_id: None,
            exact: None,
            step: None,
            attempt: None,
            elapsed_ms: None,
            eye_height_m: None,
            params: Vec::new(),
            reason: None,
        }
    }
}

/// Default diagnostics trace path (`<logs_dir>/n4n0-app/pose-carry.jsonl`).
pub fn default_trace_path() -> PathBuf {
    orbiters_core::paths::logs_dir().join("n4n0-app").join("pose-carry.jsonl")
}

/// Appends one JSONL trace event to `path`, rotating when the file exceeds [`MAX_TRACE_BYTES`].
///
/// One writer at a time, each record in one write with its newline: the OSC thread and the tick both trace during a carry,
/// and two records once came out on one line (live run, batch 1216).
pub fn append_trace_to(path: &Path, event: &TraceEvent) {
    static ONE_WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(mut line) = serde_json::to_string(event) else { return };
    line.push('\n');
    let _guard = ONE_WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= MAX_TRACE_BYTES) {
        let old = path.with_extension("jsonl.old");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(path, &old);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Appends one JSONL trace event to the default pose-carry diagnostics file.
pub fn append_trace(event: &TraceEvent) {
    append_trace_to(&default_trace_path(), event);
}
