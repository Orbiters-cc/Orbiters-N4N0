//! How long each step of a request to N4N0's assistant takes (batch 1201 A, Enzo: "it took like 10 seconds to just convert
//! it to text and then dozens of seconds to request the server"). One record per request, from the Talk button let go (or
//! the typed sentence sent) to the answer shown: each step's time in milliseconds from the first, the transcription's own
//! numbers, how many requests the turn took. Written as one JSON line to `<logs>/assistant-timing.jsonl` (cut at 1 MB, the
//! older half kept as `.1`). A line holds: when it was written (Unix seconds), whether it was spoken or typed, how it ended
//! ([`Outcome`], a fixed word), each step's milliseconds, the number of requests, the sentence's audio seconds and its
//! decoding milliseconds. Never what was said, heard or answered, nor a name, an id or an error's words. Tests keep the
//! last record in memory.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A step of a request, in the order they happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The Talk button was let go (a held sentence).
    Released,
    /// The worker closed the sentence's audio and transcribes it.
    AudioClosed,
    /// The text came back from the worker.
    Transcribed,
    /// The sentence reached N4N0 (spoken or typed).
    Asked,
    /// The first request left for Orbiters.
    Sent,
    /// The first words of the answer arrived.
    FirstText,
    /// The whole answer arrived (the last request's).
    Answered,
    /// The answer is in the conversation (and on the avatar's panel).
    Shown,
}

impl Stage {
    fn key(self) -> &'static str {
        match self {
            Stage::Released => "released",
            Stage::AudioClosed => "audio_closed",
            Stage::Transcribed => "transcribed",
            Stage::Asked => "asked",
            Stage::Sent => "sent",
            Stage::FirstText => "first_text",
            Stage::Answered => "answered",
            Stage::Shown => "shown",
        }
    }
}

/// How a request ended: the only words a line has besides its keys (batch 1201 A2, A05).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The model answered.
    Answered,
    /// The turn failed (refused, unreachable, stopped).
    Failed,
    /// A known short command, done with no model.
    Quick,
    /// A question the app answered itself.
    Local,
}

impl Outcome {
    fn key(self) -> &'static str {
        match self {
            Outcome::Answered => "answered",
            Outcome::Failed => "failed",
            Outcome::Quick => "quick",
            Outcome::Local => "local",
        }
    }
}

/// A record left unfinished this long is forgotten (a Talk let go with nothing said).
const STALE: Duration = Duration::from_secs(120);
/// The file is cut beyond this.
const MOST_BYTES: u64 = 1 << 20;

#[derive(Clone, Debug, Default)]
pub struct Record {
    began: Option<Instant>,
    marks: Vec<(Stage, u32)>,
    requests: u32,
    audio_seconds: Option<f32>,
    decode_ms: Option<u32>,
}

impl Record {
    /// Milliseconds from the first step to `stage`, when it happened.
    pub fn at(&self, stage: Stage) -> Option<u32> {
        self.marks.iter().find(|(s, _)| *s == stage).map(|(_, ms)| *ms)
    }

    fn line(&self, outcome: Outcome) -> serde_json::Value {
        let steps: serde_json::Map<String, serde_json::Value> = self.marks.iter().map(|(s, ms)| (s.key().to_string(), (*ms).into())).collect();
        serde_json::json!({
            "at": orbiters_core::visited::now(),
            "outcome": outcome.key(),
            "via": if self.at(Stage::Released).is_some() || self.audio_seconds.is_some() { "voice" } else { "typed" },
            "ms": steps,
            "requests": self.requests,
            "audio_seconds": self.audio_seconds.map(|s| (s * 10.0).round() / 10.0),
            "decode_ms": self.decode_ms,
        })
    }
}

static CURRENT: Mutex<Option<Record>> = Mutex::new(None);
#[cfg(test)]
static LAST: Mutex<Option<(Record, Outcome)>> = Mutex::new(None);

fn with(f: impl FnOnce(&mut Record)) {
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref().and_then(|r| r.began).is_some_and(|b| b.elapsed() > STALE) {
        *current = None;
    }
    let record = current.get_or_insert_with(Record::default);
    f(record);
}

/// `stage` happened now (its first time in this request counts; a new Talk let go starts a new record).
pub fn mark(stage: Stage) {
    {
        // A new Talk let go, or a second sentence while the record of one that never finished (a turn stopped, a member who
        // signed out) is still there: a new record.
        let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        if stage == Stage::Released || (stage == Stage::Asked && current.as_ref().is_some_and(|r| r.at(Stage::Asked).is_some())) {
            *current = None;
        }
    }
    with(|r| r.mark(stage));
}

impl Record {
    fn mark(&mut self, stage: Stage) {
        let began = *self.began.get_or_insert_with(Instant::now);
        if stage == Stage::Sent {
            self.requests += 1;
        }
        if self.at(stage).is_none() {
            self.marks.push((stage, began.elapsed().as_millis().min(u32::MAX as u128) as u32));
        }
    }
}

/// The worker's text came: its audio's length and its own decoding time.
pub fn transcribed(seconds: f32, decode_ms: u32) {
    mark(Stage::Transcribed);
    with(|r| {
        r.audio_seconds = seconds.is_finite().then_some(seconds);
        r.decode_ms = Some(decode_ms);
    });
}

/// A question N4N0 answered by itself in `took` (no request).
pub fn local_answer(_took: Duration) {
    mark(Stage::Shown);
    finish(Outcome::Local);
}

/// The request is over (`answered`, `failed`, `quick`, `local`): its record is written and forgotten.
pub fn finish(outcome: Outcome) {
    let Some(record) = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if record.marks.is_empty() {
        return;
    }
    #[cfg(test)]
    {
        *LAST.lock().unwrap() = Some((record, outcome));
    }
    #[cfg(not(test))]
    write(&record.line(outcome));
}

/// The last record finished in this process (tests).
#[cfg(test)]
pub fn last() -> Option<(Record, Outcome)> {
    LAST.lock().unwrap().clone()
}

#[cfg(not(test))]
fn write(line: &serde_json::Value) {
    use std::io::Write as _;
    let dir = orbiters_core::paths::logs_dir();
    let path = dir.join("assistant-timing.jsonl");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MOST_BYTES) {
        let _ = std::fs::rename(&path, dir.join("assistant-timing.jsonl.1"));
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_has_each_step_once_in_order_and_no_words() {
        // A record of its own (other tests of this process mark the shared one).
        let mut r = Record::default();
        for stage in [Stage::Released, Stage::AudioClosed, Stage::Transcribed, Stage::Asked, Stage::Sent, Stage::FirstText, Stage::Sent, Stage::FirstText, Stage::Answered, Stage::Shown] {
            r.mark(stage);
        }
        r.audio_seconds = Some(2.4);
        r.decode_ms = Some(180);
        let line = r.line(Outcome::Answered);
        assert_eq!(line["via"], "voice");
        assert_eq!(line["requests"], 2);
        assert_eq!(line["decode_ms"], 180);
        let steps = line["ms"].as_object().unwrap();
        let keys: Vec<&str> = steps.keys().map(String::as_str).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        let mut expected = ["released", "audio_closed", "transcribed", "asked", "sent", "first_text", "answered", "shown"];
        expected.sort();
        assert_eq!(sorted, expected, "each step once");
        let text = line.to_string();
        assert!(!text.contains("\"text\""), "no words: {text}");
        let _ = MOST_BYTES;
    }
}
