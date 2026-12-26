//! The worlds this player visited and the pictures they took there.
//!
//! VRChat deletes its old logs, so the tray service keeps the visits it reads in them ([`History`], in the config
//! folder). VRChat writes the world into each screenshot (XMP in a PNG `iTXt` chunk: `vrc:WorldID`,
//! `vrc:WorldDisplayName`, `xmp:CreateDate`); [`ShotIndex`] remembers what it read per file, so a library of
//! thousands of pictures is scanned once. Nothing here needs a VRChat account.

use crate::vrchat_log::LogEvent;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Visits kept per world (the newest).
const MAX_VISITS: usize = 200;
/// Worlds kept (those visited longest ago go first): a log that names worlds without end cannot grow the file
/// without end.
const MAX_WORLDS: usize = 5000;
/// Instances kept (the newest): N4N0's Previous instances lists them.
pub const MAX_INSTANCES: usize = 100;
/// Log bytes one [`History::read_logs_following`] reads at most: a first look at days of logs is spread over several
/// calls rather than holding up the thread that makes them.
const READ_BUDGET: u64 = 64 << 20;

/// Unix time in seconds.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldVisits {
    pub name: Option<String>,
    /// Unix times in seconds, oldest first.
    pub visits: Vec<u64>,
}

impl WorldVisits {
    pub fn last(&self) -> Option<u64> {
        self.visits.last().copied()
    }
}

/// An instance joined (VRChat's location: `wrld_…:<instance>`), and when it was joined last.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceVisit {
    pub world_id: String,
    /// What follows the world's id: its number and its tags (`12345~private(usr_…)~region(eu)`).
    pub instance: String,
    /// Unix seconds.
    pub at: u64,
}

impl InstanceVisit {
    /// VRChat's location, as an invite names it.
    pub fn location(&self) -> String {
        format!("{}:{}", self.world_id, self.instance)
    }
}

/// VRChat runs kept (the newest), and joins a run keeps.
const MAX_RUNS: usize = 20;
const MAX_RUN_JOINS: usize = 300;

/// One VRChat run, from its start to its close (one log of VRChat's): the instances it joined, in order, a world joined
/// again counted again (batch 1130 K: "in which world was I this session?").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Its log's name (`output_log_<start>.txt`).
    pub log: String,
    /// When it began (the log's name), Unix seconds.
    pub started: u64,
    /// The joins, oldest first.
    pub joins: Vec<InstanceVisit>,
}

/// A VRChat run as the person asks about it ("this session", "tonight", "last time"): when it began, and the instances it
/// joined in order with their world's name when known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub started: u64,
    pub joins: Vec<(InstanceVisit, Option<String>)>,
    /// From the run's own record ([`Run`]); else the visits read before runs were kept, between its start and the next
    /// run's (a world joined twice in it then shows once, at its last join).
    pub exact: bool,
}

/// `visited-worlds.json`: every world seen in VRChat's logs, with when.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub worlds: BTreeMap<String, WorldVisits>,
    /// How far each log was read (file name → bytes up to its last complete line).
    #[serde(default)]
    logs: BTreeMap<String, u64>,
    /// The world joined last ("Joining or Creating Room" after the join names it).
    #[serde(default)]
    last: Option<String>,
    /// The instances joined, each once, the one joined last at the end ([`MAX_INSTANCES`] of them).
    #[serde(default)]
    pub instances: Vec<InstanceVisit>,
    /// The instances were read from every log there was (a history from before them is read again once, which adds
    /// no visit twice).
    #[serde(default)]
    instances_read: bool,
    /// The VRChat runs, oldest first ([`MAX_RUNS`] of them): what each joined, in order.
    #[serde(default)]
    pub runs: Vec<Run>,
    /// The name of the world being joined ("Entering Room" comes right before the join).
    #[serde(skip)]
    entering: Option<String>,
    #[serde(skip)]
    checkpoint: crate::Checkpoint,
}

pub fn history_file() -> PathBuf {
    crate::paths::config_dir().join("visited-worlds.json")
}

impl History {
    /// Reads the visits kept. What does not fit (a world entry from a newer version, a file cut short) is left out and
    /// the rest kept ([`crate::json_lenient`]); such a file is first kept beside as `visited-worlds.json.bad-<time>`,
    /// since the next save replaces it and VRChat has deleted the logs it came from.
    pub fn load(path: &Path) -> Self {
        let text = match crate::read_text(path) {
            Ok(Some(text)) => text,
            Ok(None) => return Self::default(),
            Err(e) => {
                eprintln!("visited worlds: {}: {e}", path.display());
                crate::keep_aside(path);
                return Self::default();
            }
        };
        let (mut history, dropped) = Self::decode(&text);
        if !dropped.is_empty() {
            let aside = crate::keep_aside(path);
            eprintln!("visited worlds: {} left out of {}, the file kept as {aside:?}", dropped.join(", "), path.display());
        }
        // (0.3.9-dev.46 and dev.47 kept an instance once for each account that joined it: the last join of it is the one kept.)
        let mut seen = std::collections::HashSet::new();
        history.instances.reverse();
        history.instances.retain(|v| seen.insert(v.location()));
        history.instances.reverse();
        history
    }

    fn decode(text: &str) -> (Self, Vec<String>) {
        let Ok(mut input) = crate::json_document(text) else {
            return (Self::default(), vec!["(not JSON)".into()]);
        };
        if let Ok(history) = serde_json::from_value::<Self>(input.clone()) {
            return (history, Vec::new());
        }

        // History's world entries deserialize independently. Recover the other
        // fields with the regular decoder, then parse each world once.
        let worlds = input.get_mut("worlds").and_then(serde_json::Value::as_object_mut).map(std::mem::take);
        let (mut history, mut dropped) = crate::json_lenient_value::<Self>(input);
        for (id, value) in worlds.into_iter().flatten() {
            match serde_json::from_value::<WorldVisits>(value) {
                Ok(world) => { history.worlds.insert(id, world); }
                Err(_) => dropped.push(format!("worlds.{id}")),
            }
        }
        (history, dropped)
    }

    /// Written whole ([`crate::write_atomic`]): a reader, a crash or a power cut finds the old file or the new one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::write_atomic(path, &serde_json::to_vec(self)?)?;
        Ok(())
    }

    /// Whether to save now ([`crate::Checkpoint`]): `moved`, the logs were read further since the last save.
    pub fn save_due(&self, moved: bool) -> bool {
        self.checkpoint.due(moved, std::time::Instant::now())
    }

    /// [`History::save`], remembered for [`History::save_due`] (a failure is tried again later).
    pub fn checkpoint(&mut self, path: &Path) -> anyhow::Result<()> {
        let saved = self.save(path);
        self.checkpoint.saved(saved.is_ok(), std::time::Instant::now());
        saved
    }

    /// Adds a visit (the same world at the same second counts once); returns whether it was new.
    pub fn record(&mut self, world_id: &str, at: u64) -> bool {
        self.last = Some(world_id.to_string());
        let w = self.worlds.entry(world_id.to_string()).or_default();
        if w.visits.contains(&at) {
            return false;
        }
        let i = w.visits.partition_point(|v| *v < at);
        w.visits.insert(i, at);
        if w.visits.len() > MAX_VISITS {
            w.visits.remove(0);
        }
        if self.worlds.len() > MAX_WORLDS {
            let oldest = self.worlds.iter().filter(|(id, _)| id.as_str() != world_id).min_by_key(|(_, w)| w.last()).map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                self.worlds.remove(&id);
            }
        }
        true
    }

    /// A visit from another computer never changes which local log line the next room name belongs to.
    pub fn merge_visit(&mut self, world: &str, at: u64, name: &str, instance: &str) -> bool {
        let last = self.last.take();
        let mut changed = self.record(world, at);
        self.last = last;
        if !name.is_empty() {
            if let Some(w) = self.worlds.get_mut(world).filter(|w| w.name.is_none()) {
                w.name = Some(name.to_string());
                changed = true;
            }
        }
        changed | self.record_instance(world, instance, at)
    }

    /// Adds a join of `world_id:instance` at `at` (one entry per instance: joining it again moves it to the end);
    /// returns whether it changed anything.
    pub fn record_instance(&mut self, world_id: &str, instance: &str, at: u64) -> bool {
        if instance.is_empty() {
            return false;
        }
        if let Some(i) = self.instances.iter().position(|v| v.world_id == world_id && v.instance == instance) {
            if self.instances[i].at >= at {
                return false;
            }
            self.instances.remove(i);
        }
        let visit = InstanceVisit { world_id: world_id.to_string(), instance: instance.to_string(), at };
        let i = self.instances.partition_point(|v| v.at <= at);
        self.instances.insert(i, visit);
        if self.instances.len() > MAX_INSTANCES {
            self.instances.remove(0);
        }
        true
    }

    /// Adds a join to the run of the log named `log` (one entry a moment: a log read again adds nothing).
    fn record_run(&mut self, log: &str, world_id: &str, instance: &str, at: u64) -> bool {
        if instance.is_empty() || log.is_empty() {
            return false;
        }
        let i = match self.runs.iter().position(|r| r.log == log) {
            Some(i) => i,
            None => {
                let started = log_started(log).unwrap_or(at).min(at);
                let i = self.runs.partition_point(|r| r.started <= started);
                self.runs.insert(i, Run { log: log.to_string(), started, joins: Vec::new() });
                if self.runs.len() > MAX_RUNS {
                    self.runs.remove(0);
                    if i == 0 {
                        return false;
                    }
                    i - 1
                } else {
                    i
                }
            }
        };
        let run = &mut self.runs[i];
        if run.joins.iter().any(|j| j.at == at && j.world_id == world_id && j.instance == instance) {
            return false;
        }
        let visit = InstanceVisit { world_id: world_id.to_string(), instance: instance.to_string(), at };
        let j = run.joins.partition_point(|v| v.at <= at);
        run.joins.insert(j, visit);
        if run.joins.len() > MAX_RUN_JOINS {
            run.joins.remove(0);
        }
        true
    }

    /// The VRChat run the person means by "this session" or "last time": the latest one that joined something (`running`:
    /// VRChat runs now, and its run is the one under way, whatever it joined yet). Runs from before they were kept come
    /// from the logs' starts and the visits between them.
    pub fn last_session(&self, running: bool) -> Option<Session> {
        let mut starts: Vec<u64> = self.runs.iter().map(|r| r.started).chain(self.logs.keys().filter_map(|l| log_started(l))).collect();
        starts.sort_unstable();
        starts.dedup();
        let name = |id: &str| self.worlds.get(id).and_then(|w| w.name.clone());
        for (k, &start) in starts.iter().enumerate().rev() {
            let next = starts.get(k + 1).copied().unwrap_or(u64::MAX);
            let session = match self.runs.iter().rfind(|r| r.started == start) {
                Some(run) => Session { started: start, joins: run.joins.iter().map(|j| (j.clone(), name(&j.world_id))).collect(), exact: true },
                None => {
                    let mut joins: Vec<(InstanceVisit, Option<String>)> = Vec::new();
                    for (id, w) in &self.worlds {
                        for &at in w.visits.iter().filter(|&&at| at >= start && at < next) {
                            let instance = self.instances.iter().find(|v| v.world_id == *id && v.at == at).map(|v| v.instance.clone()).unwrap_or_default();
                            joins.push((InstanceVisit { world_id: id.clone(), instance, at }, w.name.clone()));
                        }
                    }
                    joins.sort_by_key(|(v, _)| v.at);
                    Session { started: start, joins, exact: false }
                }
            };
            if !session.joins.is_empty() || (running && k + 1 == starts.len()) {
                return Some(session);
            }
        }
        None
    }

    /// The instances joined, the newest first, with their world's name when known.
    pub fn recent_instances(&self) -> Vec<(InstanceVisit, Option<String>)> {
        self.instances.iter().rev().map(|v| (v.clone(), self.worlds.get(&v.world_id).and_then(|w| w.name.clone()))).collect()
    }

    fn name_last(&mut self, name: &str) -> bool {
        let Some(w) = self.last.as_ref().and_then(|id| self.worlds.get_mut(id)) else { return false };
        if w.name.as_deref() == Some(name) {
            return false;
        }
        w.name = Some(name.to_string());
        true
    }

    /// Reads what every `output_log_*.txt` in `dir` gained since the last call; returns whether anything changed.
    pub fn read_logs(&mut self, dir: &Path) -> bool {
        self.read_logs_following(dir, None)
    }

    /// [`History::read_logs`] next to the log follower, which is at byte `at` of the log named `following.0`: that log
    /// is read up to there only, after which the follower's reading is taken instead ([`History::follow`]) and the
    /// newest log is read once, not twice. At most [`READ_BUDGET`] bytes a call: the rest is read by the next ones.
    pub fn read_logs_following(&mut self, dir: &Path, following: Option<(&str, u64)>) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else { return false };
        let logs: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.starts_with("output_log_") && name.ends_with(".txt")).then(|| (name, e.path()))
            })
            .collect();
        self.read_listed(Some(dir), logs, following)
    }

    /// The same pass for Home's game. Files outside this list are never opened or probed.
    #[cfg(target_os = "macos")]
    pub fn read_log_files(&mut self, files: &[PathBuf], following: Option<(&str, u64)>) -> bool {
        let logs = files.iter().filter_map(|path| Some((path.file_name()?.to_str()?.to_owned(), path.clone()))).collect();
        self.read_listed(None, logs, following)
    }

    fn read_listed(&mut self, dir: Option<&Path>, mut logs: Vec<(String, PathBuf)>, following: Option<(&str, u64)>) -> bool {
        // Their names hold the start time: oldest first, so the last world joined is the newest.
        logs.sort();
        // A history from before instances were kept reads every log there is again, once, for them.
        if !self.instances_read {
            self.instances_read = true;
            self.logs.clear();
            self.checkpoint.unsaved = true;
        }
        let mut changed = false;
        let mut budget = READ_BUDGET;
        for (name, path) in &logs {
            let Ok(file) = File::open(path) else { continue };
            let Ok(len) = file.metadata().map(|m| m.len()) else { continue };
            // A log shorter than what was read of it was replaced: read again.
            let from = self.logs.get(name).copied().filter(|&from| from <= len).unwrap_or(0);
            let end = match following {
                Some((followed, at)) if followed == name.as_str() => at.min(len),
                _ => len,
            };
            if from >= end || budget == 0 {
                continue;
            }
            let mut events = Vec::new();
            // Only joins and room names count here: other lines are let go after a look at their first bytes.
            let mut lines = crate::vrchat_log::Lines::at(from);
            let _ = lines.read(&file, end, budget, |line| {
                let joins =
                    crate::vrchat_log::message(line).is_some_and(|m| m.starts_with(b"[Behaviour] Joining ") || m.starts_with(b"[Behaviour] Entering Room: "));
                if let Some(e) = joins.then(|| crate::vrchat_log::parse_bytes(line)).flatten() {
                    events.push(e);
                }
            });
            let read = lines.taken();
            budget = budget.saturating_sub(lines.position() - from);
            for e in &events {
                changed |= self.observe(e, name);
            }
            if self.logs.get(name) != Some(&read) {
                self.logs.insert(name.clone(), read);
                changed = true;
            }
        }
        // Forget the logs VRChat deleted: not those this look at the folder missed.
        let before = self.logs.len();
        if let Some(dir) = dir {
            self.logs.retain(|name, _| logs.binary_search_by(|(listed, _)| listed.cmp(name)).is_ok() || !matches!(dir.join(name).try_exists(), Ok(false)));
        }
        changed | (self.logs.len() != before)
    }

    /// A number that changes when what the history says of the visits does (the worlds, their names and visits, the
    /// instances joined), and not with how far the logs were read: the file is saved every few seconds while VRChat
    /// writes its log, with nothing new to show. For those who show the visits, to know when to read them again.
    pub fn revision(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (id, world) in &self.worlds {
            (id, &world.name, &world.visits).hash(&mut hasher);
        }
        for visit in &self.instances {
            (&visit.world_id, &visit.instance, visit.at).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// What the log follower read of the log named `name`, bytes `from` to `to`, with its events: taken in place of
    /// reading them again once the visits are known up to `from` (until then [`History::read_logs_following`] reads
    /// that log itself). Returns whether anything changed.
    pub fn follow(&mut self, name: &str, from: u64, to: u64, events: &[LogEvent]) -> bool {
        if to <= from || self.logs.get(name).copied().unwrap_or(0) != from {
            return false;
        }
        for e in events {
            self.observe(e, name);
        }
        self.logs.insert(name.to_string(), to);
        true
    }

    // A join reads "Entering Room: <name>", "Joining wrld_…:<instance>", then "Joining or Creating Room: <name>".
    fn observe(&mut self, event: &LogEvent, log: &str) -> bool {
        let changed = self.observe_event(event, log);
        self.checkpoint.unsaved |= changed;
        changed
    }

    fn observe_event(&mut self, event: &LogEvent, log: &str) -> bool {
        match event {
            LogEvent::Joining { world_id, instance, at: Some(at) } => {
                let mut changed = self.record(world_id, *at);
                changed |= self.record_instance(world_id, instance, *at);
                changed |= self.record_run(log, world_id, instance, *at);
                if let Some(name) = self.entering.take() {
                    changed |= self.name_last(&name);
                }
                changed
            }
            LogEvent::JoinedRoom { name } => self.name_last(name),
            LogEvent::EnteringRoom { name } => {
                self.entering = Some(name.clone());
                false
            }
            _ => false,
        }
    }
}

/// The time at the start of a log line (`2026.10.18 20:23:20 …`, this computer's local time) as Unix seconds.
pub fn log_time(line: &str) -> Option<u64> {
    let b = line.as_bytes();
    if b.len() < 19 || b[4] != b'.' || b[7] != b'.' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| line.get(r)?.parse::<u32>().ok();
    local_unix(n(0..4)? as i32, n(5..7)? as u8, n(8..10)? as u8, n(11..13)? as u8, n(14..16)? as u8, n(17..19)? as u8)
}

/// When the VRChat run of the log named `name` began (`output_log_2026-10-18_20-23-20.txt`, local time), as Unix seconds.
pub(crate) fn log_started(name: &str) -> Option<u64> {
    let d = name.strip_prefix("output_log_")?.strip_suffix(".txt")?;
    let b = d.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'_' || b[13] != b'-' || b[16] != b'-' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| d.get(r)?.parse::<u32>().ok();
    local_unix(n(0..4)? as i32, n(5..7)? as u8, n(8..10)? as u8, n(11..13)? as u8, n(14..16)? as u8, n(17..19)? as u8)
}

/// A local date and time as Unix seconds, with the offset this computer's time zone had then: a log or a picture
/// from before a change to or from summer time is not an hour off (and a log read again counts no visit twice).
fn local_unix(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<u64> {
    let date = time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day).ok()?;
    let t = time::PrimitiveDateTime::new(date, time::Time::from_hms(hour, minute, second).ok()?);
    let now = || time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let guess = time::UtcOffset::local_offset_at(t.assume_utc()).unwrap_or_else(|_| now());
    // The guess was the offset at that time read as UTC: next to a change, the offset at the moment it gives wins.
    let offset = time::UtcOffset::local_offset_at(t.assume_offset(guess)).unwrap_or(guess);
    u64::try_from(t.assume_offset(offset).unix_timestamp()).ok()
}

/// What a VRChat screenshot says about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShotInfo {
    /// The instance recorded in the picture metadata, when present.
    #[serde(default)]
    pub instance: Option<String>,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    /// Unix seconds: the XMP creation date, else the time in the file name, else the file's.
    pub taken: u64,
    pub width: u32,
    pub height: u32,
}

/// What a PNG says of itself in the chunks VRChat and VRCX write: its size, VRChat's XMP and VRCX's description (JSON).
struct PngTexts {
    width: u32,
    height: u32,
    xmp: Option<String>,
    vrcx: Option<serde_json::Value>,
}

/// Reads a PNG's size and text chunks, seeking past the image data (a 4K screenshot costs a few small reads).
fn png_texts(path: &Path) -> Option<PngTexts> {
    let mut f = File::open(path).ok()?;
    let mut sig = [0u8; 8];
    f.read_exact(&mut sig).ok()?;
    if &sig != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut texts = PngTexts { width: 0, height: 0, xmp: None, vrcx: None };
    // Only a whole picture (its size given, its end there) is one: a file still being written is read again at the next look
    // (Astra 1214 SOC-10).
    let file_len = f.metadata().ok()?.len();
    loop {
        let mut head = [0u8; 8];
        if f.read_exact(&mut head).is_err() {
            return None;
        }
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let kind = &head[4..8];
        if kind == b"IHDR" && len >= 8 {
            let mut d = [0u8; 8];
            f.read_exact(&mut d).ok()?;
            texts.width = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
            texts.height = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
            f.seek(SeekFrom::Current(len as i64 - 8 + 4)).ok()?;
        } else if kind == b"iTXt" && len < (4 << 20) {
            let mut data = vec![0u8; len as usize];
            f.read_exact(&mut data).ok()?;
            f.seek(SeekFrom::Current(4)).ok()?;
            if let Some(text) = itxt(&data, "XML:com.adobe.xmp") {
                texts.xmp = Some(text);
            }
            if let Some(text) = itxt(&data, "Description") { // i18n: not shown (the name of a PNG text chunk)
                texts.vrcx = serde_json::from_str::<serde_json::Value>(&text).ok();
            }
        } else if kind == b"IEND" {
            return (texts.width > 0 && texts.height > 0).then_some(texts);
        } else {
            f.seek(SeekFrom::Current(len as i64 + 4)).ok()?;
        }
        if f.stream_position().ok()? > file_len {
            return None;
        }
    }
}

/// Reads a PNG's size and VRChat XMP, seeking past the image data (a 4K screenshot costs a few small reads).
pub fn read_shot(path: &Path) -> Option<ShotInfo> {
    #[cfg(test)]
    tests::SHOTS_READ.with(|n| n.set(n.get() + 1));
    let PngTexts { width, height, xmp, vrcx } = png_texts(path)?;
    let mut info = ShotInfo { width, height, ..Default::default() };
    if let Some(x) = &xmp {
        info.world_id = xml_value(x, "vrc:WorldID").filter(|id| id.starts_with("wrld_"));
        info.world_name = xml_value(x, "vrc:WorldDisplayName").filter(|n| !n.is_empty());
        info.taken = xml_value(x, "xmp:CreateDate").and_then(|d| iso_unix(&d)).unwrap_or(0);
    }
    if let Some(world) = vrcx.as_ref().filter(|v| matches!(v["application"].as_str(), Some("VRCX" | "VRCX-0"))).and_then(|v| v.get("world")) {
        if let Some(id) = world["id"].as_str().filter(|id| id.starts_with("wrld_")) {
            info.world_id = Some(id.to_owned());
            info.world_name = world["name"].as_str().map(str::to_owned).or(info.world_name);
            info.instance = world["instanceId"].as_str().filter(|s| !s.is_empty()).map(|s| s.strip_prefix(&format!("{id}:")).unwrap_or(s).to_owned());
        }
    }
    if info.taken == 0 {
        info.taken = path.file_name().and_then(|n| name_time(&n.to_string_lossy())).unwrap_or_else(|| modified(path));
    }
    Some(info)
}

/// Who VRCX or VRCX-0 wrote was in the instance when the picture at `path` was taken (its description's `players`,
/// VRCX's screenshot helper): each one's VRChat user id and display name, the id empty where it gave none. None from
/// any other picture (VRChat's own XMP names only who took it).
pub fn shot_players(path: &Path) -> Vec<(String, String)> {
    let Some(vrcx) = png_texts(path).and_then(|t| t.vrcx).filter(|v| matches!(v["application"].as_str(), Some("VRCX" | "VRCX-0"))) else { return Vec::new() };
    let Some(players) = vrcx["players"].as_array() else { return Vec::new() };
    players
        .iter()
        .filter_map(|p| {
            let name = p["displayName"].as_str()?.trim();
            let id = p["id"].as_str().filter(|id| crate::vrchat_log::is_vrchat_id(id, "usr_")).unwrap_or_default();
            (!name.is_empty()).then(|| (id.to_string(), name.to_string()))
        })
        .collect()
}

/// Someone who was in the instance when a picture was taken: their VRChat user id when it was recorded, and the display
/// name they had then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Present {
    pub id: Option<String>,
    pub name: String,
}

/// Who was in the instance when a picture was taken (the person who took it too): what VRCX wrote in the picture
/// (`picture`, a PNG: [`shot_players`]), and who VRChat's logs in `logs` say had joined `world_id`'s instance (`instance`
/// when known) and not left at `taken` ([`crate::vrchat_log::present_at`]): a VRChat picture of this computer or a 3D
/// capture of it, as long as VRChat keeps its log. Each person once, by id, else by name.
pub fn who_was_there(picture: Option<&Path>, world_id: &str, instance: Option<&str>, taken: u64, logs: Option<&Path>) -> Vec<Present> {
    let files = logs.into_iter().flat_map(std::fs::read_dir).flatten().flatten().map(|e| e.path());
    who_was_there_in(picture, world_id, instance, taken, files)
}

/// As above, using only the listed logs for the moment of this picture.
pub fn who_was_there_in(picture: Option<&Path>, world_id: &str, instance: Option<&str>, taken: u64, files: impl IntoIterator<Item = PathBuf>) -> Vec<Present> {
    let mut found: Vec<Present> = picture
        .map(shot_players)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, name)| Present { id: (!id.is_empty()).then_some(id), name })
        .collect();
    if crate::vrchat_log::is_world_id(world_id) {
        if let Some(logged) = crate::vrchat_log::present_in(files, world_id, instance, taken) {
            found.extend(logged.into_iter().map(|(id, name)| Present { id, name }));
        }
    }
    let mut out: Vec<Present> = Vec::new();
    for p in found {
        let same = |o: &Present| match (&o.id, &p.id) {
            (Some(a), Some(b)) => a == b,
            _ => o.name == p.name,
        };
        match out.iter_mut().find(|o| same(o)) {
            // A name alone, then the id of the same name: the id is kept.
            Some(o) if o.id.is_none() => o.id = p.id,
            Some(_) => {}
            None => out.push(p),
        }
    }
    out
}

/// The text of an `iTXt` chunk with `keyword` (keyword, flag, method, language, translated keyword, text).
fn itxt(data: &[u8], keyword: &str) -> Option<String> {
    let k = data.iter().position(|b| *b == 0)?;
    if &data[..k] != keyword.as_bytes() || data.len() < k + 3 {
        return None;
    }
    let compressed = data[k + 1] != 0;
    let rest = &data[k + 3..];
    let lang = rest.iter().position(|b| *b == 0)?;
    let rest = &rest[lang + 1..];
    let translated = rest.iter().position(|b| *b == 0)?;
    let text = &rest[translated + 1..];
    if compressed {
        let mut out = String::new();
        flate2::read::ZlibDecoder::new(text).take(4 << 20).read_to_string(&mut out).ok()?;
        Some(out)
    } else {
        Some(String::from_utf8_lossy(text).into_owned())
    }
}

/// `<tag>value</tag>` in an XMP packet, unescaped.
fn xml_value(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find("</")?;
    let v = xml[start..end].trim().replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    Some(v)
}

/// An ISO 8601 date with an offset (`2026-10-18T20:37:41.2922427+02:00`) as Unix seconds.
fn iso_unix(s: &str) -> Option<u64> {
    // At most nine fractional digits are accepted: drop the fraction, seconds are enough.
    let s = match (s.find('.'), s.rfind(['+', '-', 'Z'])) {
        (Some(dot), Some(zone)) if zone > dot => format!("{}{}", &s[..dot], &s[zone..]),
        _ => s.to_string(),
    };
    let t = time::OffsetDateTime::parse(&s, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(t.unix_timestamp()).ok()
}

/// The local time in a screenshot's name (`VRChat_2026-10-18_20-37-40.794_3840x2160.png`).
fn name_time(name: &str) -> Option<u64> {
    let rest = name.strip_prefix("VRChat_")?;
    let d = rest.get(0..19)?;
    let b = d.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'_' || b[13] != b'-' || b[16] != b'-' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| d.get(r)?.parse::<u32>().ok();
    local_unix(n(0..4)? as i32, n(5..7)? as u8, n(8..10)? as u8, n(11..13)? as u8, n(14..16)? as u8, n(17..19)? as u8)
}

fn modified(path: &Path) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// Where VRChat saves pictures: its `picture_output_folder` setting, else `Pictures/VRChat`.
pub fn screenshot_dirs() -> Vec<PathBuf> {
    screenshot_dirs_with(&crate::settings::Settings::load().picture_folders)
}

/// [`screenshot_dirs`] with `extra` as the member's added folders (the settings as a window has them, before the
/// tray saved them).
pub fn screenshot_dirs_with(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if let Some(log) = crate::paths::vrchat_log_dir() {
        let custom = std::fs::read_to_string(log.join("config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("picture_output_folder")?.as_str().and_then(vrchats_path));
        if let Some(c) = custom {
            found.push(c);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(vrchat) = crate::proton::vrchat() {
        found.push(vrchat.prefix.pictures_dir());
    }
    if let Some(p) = crate::paths::pictures_dir().map(|p| p.join("VRChat")) {
        if !found.contains(&p) {
            found.push(p);
        }
    }
    for path in extra.iter().cloned() {
        if path.is_absolute() && !found.iter().any(|p| p.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy())) {
            found.push(path);
        }
    }
    found
}

/// A folder as VRChat's own settings name it: under Proton a Windows path inside its prefix.
#[cfg(target_os = "linux")]
fn vrchats_path(text: &str) -> Option<PathBuf> {
    if text.starts_with('/') {
        return Some(PathBuf::from(text));
    }
    crate::proton::vrchat()?.prefix.unix_path(text)
}

#[cfg(not(target_os = "linux"))]
fn vrchats_path(text: &str) -> Option<PathBuf> {
    Some(PathBuf::from(text))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShotEntry {
    pub size: u64,
    pub modified: u64,
    pub info: ShotInfo,
    /// SHA-256 of the file (hex), once something needed it: Orbiters knows uploaded pictures by it.
    #[serde(default)]
    pub sha256: Option<String>,
    /// SHA-256 of the copy without metadata that goes to Orbiters ([`crate::png_meta`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean_sha256: Option<String>,
}

/// A screenshot on disk with what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub path: PathBuf,
    pub size: u64,
    pub info: ShotInfo,
    pub sha256: Option<String>,
    /// SHA-256 of the copy that goes to Orbiters, without the picture's metadata ([`crate::png_meta`]): what Orbiters
    /// knows a picture by once it was sent that way.
    pub clean_sha256: Option<String>,
}

/// `screenshots.json` in the cache folder: what each screenshot said, by path, re-read when its size or date changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShotIndex {
    #[serde(deserialize_with = "files_in_order")]
    files: BTreeMap<PathBuf, ShotEntry>,
    /// One more each time a walk replaced or removed a picture of the index (W56-verify B5): hashes asked before are
    /// not put in ([`ShotIndex::put_hashes`]), whatever the size and date at that path are by then.
    #[serde(default)]
    generation: u64,
}

/// The index's pictures, made into the map at once: they are saved in the map's own order. Put in one by one, each path was
/// compared with some fifteen others, part by part, which was much of what reading a library of 40,000 pictures cost.
fn files_in_order<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<PathBuf, ShotEntry>, D::Error> {
    struct Files;
    impl<'de> serde::de::Visitor<'de> for Files {
        type Value = Vec<(PathBuf, ShotEntry)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("the pictures by path") // i18n: not shown (a cache that is made again; only logged)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut files = Vec::new();
            while let Some(file) = map.next_entry()? {
                files.push(file);
            }
            Ok(files)
        }
    }
    // (Another order is sorted first, and of a path given twice the last is kept, as when put in one by one.)
    Ok(d.deserialize_map(Files)?.into_iter().collect())
}

pub fn shot_index_file() -> PathBuf {
    crate::paths::cache_dir().join("screenshots.json")
}

/// Where the index was kept before caches moved out of the roaming config folder.
fn legacy_shot_index_file() -> PathBuf {
    crate::paths::config_dir().join("cache").join("screenshots.json")
}

impl ShotIndex {
    /// The index as saved; one that cannot be read is made again (it is a cache: the pictures are read again).
    pub fn load(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    /// [`ShotIndex::load`], with none for an index that is not there, cannot be read now or is damaged: the empty one used
    /// instead says nothing of the file, and is not to be remembered as what it holds.
    pub fn read(path: &Path) -> Option<Self> {
        let legacy = (!path.exists() && path == shot_index_file()).then(legacy_shot_index_file);
        let text = crate::read_text(legacy.as_deref().unwrap_or(path)).ok()??;
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text))
            .map_err(|e| eprintln!("screenshots index: {}: {e}; reading the pictures again", path.display()))
            .ok()
    }

    /// Written whole, through a temporary file of its own ([`crate::write_atomic`]): two windows saving at once each
    /// leave a whole index.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        self.save_stamped(path).map(|_| ())
    }

    /// [`ShotIndex::save`], with the stamp of the file it wrote: the file at `path` holds this index for as long as it
    /// has that stamp.
    pub fn save_stamped(&self, path: &Path) -> anyhow::Result<Option<crate::FileStamp>> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A picture whose name is not Unicode (Windows allows it) cannot be a JSON key: it stays in the gallery and is
        // read again at each start, rather than no picture's reading ever being kept.
        #[derive(Serialize)]
        struct Saved<'a> {
            files: BTreeMap<&'a Path, &'a ShotEntry>,
            generation: u64,
        }
        let files = self.files.iter().filter(|(p, _)| p.to_str().is_some()).map(|(p, e)| (p.as_path(), e)).collect();
        Ok(crate::write_atomic_stamped(path, &serde_json::to_vec(&Saved { files, generation: self.generation })?)?)
    }

    /// Walks `dirs` (VRChat sorts pictures in month folders) and reads the new or changed PNGs; returns whether the
    /// index changed.
    pub fn refresh(&mut self, dirs: &[PathBuf]) -> bool {
        self.refresh_progress(dirs, |_| {})
    }

    /// [`ShotIndex::refresh_shared`] of an index nobody else holds.
    pub fn refresh_progress(&mut self, dirs: &[PathBuf], mut publish: impl FnMut(&Self)) -> bool {
        let mut shared = Arc::new(std::mem::take(self));
        let changed = Self::refresh_shared(&mut shared, dirs, |index| publish(index));
        *self = Arc::unwrap_or_clone(shared);
        changed
    }

    /// Walks `dirs` as [`ShotIndex::refresh`] does. Publishes discoveries during traversal; pruning happens only after every
    /// folder was checked. The index others hold too is copied only once something is found to have changed: a walk of a
    /// library that stayed as it was lists its folders and leaves `index` the very same.
    pub fn refresh_shared(index: &mut Arc<Self>, dirs: &[PathBuf], mut publish: impl FnMut(&Arc<Self>)) -> bool {
        /// A picture the index knew when the walk began.
        struct Known {
            size: u64,
            modified: u64,
            seen: bool,
        }
        // Looked up once for each picture found: the sorted map compares some fifteen paths, part by part, each time.
        let before = index.clone();
        let mut known: std::collections::HashMap<&Path, Known> =
            before.files.iter().map(|(p, e)| (p.as_path(), Known { size: e.size, modified: e.modified, seen: false })).collect();
        let mut published = false;
        let mut last_publish = std::time::Instant::now();
        let mut changed = false;
        let mut unavailable = Vec::new();
        let mut walked = std::collections::BTreeSet::new();
        let mut stack: Vec<(PathBuf, usize)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
        while let Some((dir, depth)) = stack.pop() {
            if !walked.insert(dir.clone()) { continue; }
            let Ok(entries) = std::fs::read_dir(&dir) else { unavailable.push(dir); continue };
            let mut entries: Vec<_> = entries.filter_map(|result| match result {
                Ok(e) => Some(e),
                Err(_) => { unavailable.push(dir.clone()); None }
            }).collect();
            // VRChat names months and pictures chronologically. Read newest pictures first;
            // push directories oldest first so the traversal stack visits the newest next.
            // (Each name asked once: it is made anew each time, twice for every comparison before.)
            entries.sort_by_cached_key(|e| std::cmp::Reverse(e.file_name()));
            let mut children = Vec::new();
            for e in entries {
                let Ok(meta) = e.metadata() else { unavailable.push(e.path()); continue };
                if e.file_type().is_ok_and(|t| t.is_symlink()) { continue; }
                let path = e.path();
                if meta.is_dir() {
                    if depth < 64 {
                        children.push((path, depth + 1));
                    } else { unavailable.push(path); }
                    continue;
                }
                if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")) {
                    continue;
                }
                let (size, modified) = file_stamp(&meta);
                if let Some(k) = known.get_mut(path.as_path()) {
                    k.seen = true;
                    if k.size == size && k.modified == modified {
                        continue;
                    }
                    // What the file that was there said is not what this one says: while this one cannot be read (being
                    // written, or no picture), the path has none.
                    let index = Arc::make_mut(index);
                    index.files.remove(&path);
                    index.generation += 1;
                    changed = true;
                }
                if let Some(info) = read_shot(&path) {
                    Arc::make_mut(index).files.insert(path, ShotEntry { size, modified, info, sha256: None, clean_sha256: None });
                    changed = true;
                    if !published || last_publish.elapsed() >= std::time::Duration::from_millis(100) {
                        publish(index);
                        published = true;
                        last_publish = std::time::Instant::now();
                    }
                }
            }
            stack.extend(children.into_iter().rev());
        }
        // A picture not found is gone, unless what it is in could not be read now.
        let remembered = |p: &Path| dirs.iter().any(|d| p.starts_with(d)) && unavailable.iter().any(|d| p.starts_with(d));
        let gone: Vec<&Path> = known.iter().filter(|(p, k)| !k.seen && !remembered(p)).map(|(p, _)| *p).collect();
        if !gone.is_empty() {
            let index = Arc::make_mut(index);
            for path in gone {
                index.files.remove(path);
            }
            index.generation += 1;
            changed = true;
        }
        changed
    }

    /// File identities already checked by the folder scan, so thumbnail readers need not wake an archive drive.
    pub fn fingerprints(&self) -> impl Iterator<Item = (&Path, u64, u64)> {
        self.files.iter().map(|(path, e)| (path.as_path(), e.size, e.modified))
    }

    /// [`ShotIndex::fingerprints`] of one picture.
    pub fn fingerprint(&self, path: &Path) -> Option<(u64, u64)> {
        self.files.get(path).map(|e| (e.size, e.modified))
    }

    /// Every screenshot with a world, newest first.
    pub fn shots(&self) -> Vec<Shot> {
        let mut out: Vec<Shot> = self
            .files
            .iter()
            .filter(|(_, e)| e.info.world_id.is_some())
            .map(|(p, e)| Shot { path: p.clone(), size: e.size, info: e.info.clone(), sha256: e.sha256.clone(), clean_sha256: e.clean_sha256.clone() })
            .collect();
        out.sort_by(|a, b| b.info.taken.cmp(&a.info.taken).then_with(|| b.path.cmp(&a.path)));
        out
    }

    /// Every PNG of the folders, with a world or not, newest first: the layers of VRChat's multi-layer pictures may
    /// carry no world of their own (their picture does).
    pub fn every_shot(&self) -> Vec<Shot> {
        let mut out: Vec<Shot> =
            self.files.iter().map(|(p, e)| Shot { path: p.clone(), size: e.size, info: e.info.clone(), sha256: e.sha256.clone(), clean_sha256: e.clean_sha256.clone() }).collect();
        out.sort_by(|a, b| b.info.taken.cmp(&a.info.taken).then_with(|| b.path.cmp(&a.path)));
        out
    }

    /// The two hashes of `path` as they are known (its own, its copy without metadata's), looked up, not listed.
    pub fn hashes_of(&self, path: &Path) -> (Option<&str>, Option<&str>) {
        self.files.get(path).map_or((None, None), |e| (e.sha256.as_deref(), e.clean_sha256.as_deref()))
    }

    /// Hashes the given screenshots that have no hash yet; returns whether any was added.
    pub fn hash(&mut self, paths: &[PathBuf]) -> bool {
        let hashed = hash_files(self.unhashed(paths));
        self.put_hashes(hashed)
    }

    /// How many times a walk replaced or removed a picture of the index.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Which of the given screenshots lack a hash, as the index knows them: what [`hash_files`] reads, with nothing of
    /// the index held meanwhile (DPG-27: the index's lock was held over reading every file whole, so the folder scan,
    /// Visited worlds and Photos & captures waited behind gigabytes of reads).
    pub fn unhashed(&self, paths: &[PathBuf]) -> Vec<Unhashed> {
        paths
            .iter()
            .filter_map(|p| {
                let e = self.files.get(p)?;
                let (own, clean) = (e.sha256.is_none(), e.clean_sha256.is_none());
                (own || clean).then(|| Unhashed { path: p.clone(), size: e.size, modified: e.modified, own, clean, generation: self.generation })
            })
            .collect()
    }

    /// Puts in the hashes [`hash_files`] read, of each screenshot the index still has as the same file (its size and
    /// date as when it was asked: one changed meanwhile is read again by the folder scan, with no hash); returns
    /// whether any was added. None asked before a walk replaced or removed a picture of the index (W56-verify B5:
    /// that walk may have seen another file at that path meanwhile); they are asked again.
    pub fn put_hashes(&mut self, hashed: Vec<Hashed>) -> bool {
        let mut changed = false;
        for h in hashed {
            if h.generation != self.generation {
                continue;
            }
            let Some(e) = self.files.get_mut(&h.path).filter(|e| e.size == h.size && e.modified == h.modified) else { continue };
            let own = h.own.filter(|_| e.sha256.is_none());
            let clean = h.clean.filter(|_| e.clean_sha256.is_none());
            changed |= own.is_some() || clean.is_some();
            e.sha256 = e.sha256.take().or(own);
            e.clean_sha256 = e.clean_sha256.take().or(clean);
        }
        changed
    }
}

/// A screenshot whose hashes the index lacks ([`ShotIndex::unhashed`]): its file as the index knew it, and which hash.
#[derive(Clone, Debug)]
pub struct Unhashed {
    path: PathBuf,
    size: u64,
    modified: u64,
    own: bool,
    clean: bool,
    /// The index's generation when it was asked.
    generation: u64,
}

/// What [`hash_files`] read of an [`Unhashed`] screenshot.
#[derive(Clone, Debug)]
pub struct Hashed {
    path: PathBuf,
    size: u64,
    modified: u64,
    own: Option<String>,
    clean: Option<String>,
    generation: u64,
}

/// A file's size and date as the index keeps them.
fn file_stamp(meta: &std::fs::Metadata) -> (u64, u64) {
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos().min(u64::MAX as u128) as u64);
    (meta.len(), modified)
}

/// The hashes each screenshot lacked, each file read once (both hashes from that one reading).
///
/// The hashes are of the file opened (W56-verify B5): its size and date, read from the open file before and after
/// the reading, are the ones the index had when it asked; otherwise another file was at that path, or it was written
/// meanwhile, and nothing is kept of it (the folder scan reads it again, and it is asked again). Read by its path
/// after taking its size and date apart, a file swapped and swapped back during the reading kept another file's
/// digest for good.
pub fn hash_files(todo: Vec<Unhashed>) -> Vec<Hashed> {
    todo.into_iter()
        .map(|u| {
            let read = || -> Option<(Option<String>, Option<String>)> {
                let file = File::open(&u.path).ok()?;
                let stamp = (u.size, u.modified);
                (file_stamp(&file.metadata().ok()?) == stamp).then_some(())?;
                let both = crate::png_meta::both_sha256_from(&file);
                (file_stamp(&file.metadata().ok()?) == stamp).then_some(both)
            };
            let (own, clean) = read().unwrap_or_default();
            Hashed { path: u.path, size: u.size, modified: u.modified, own: own.filter(|_| u.own), clean: clean.filter(|_| u.clean), generation: u.generation }
        })
        .collect()
}

/// SHA-256 of a file as lowercase hex.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many pictures this thread opened to read what they say.
        pub(super) static SHOTS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A walk costs what changed: a library that stayed as it was opens no picture and leaves the index others hold the very
    /// same one (nothing copied); a picture added, written again, moved or deleted is the only one opened, and an index held
    /// by somebody else keeps what it said.
    #[test]
    fn a_walk_opens_and_copies_only_for_what_changed() {
        let root = std::env::temp_dir().join(format!("orbiters-walk-cost-{}", uuid::Uuid::new_v4()));
        let month = root.join("2026-12");
        std::fs::create_dir_all(&month).unwrap();
        let at = |n: usize| month.join(format!("VRChat_2026-12-01_10-00-{n:02}.000_1920x1080.png"));
        for n in 0..20 {
            std::fs::write(at(n), png_with_xmp("<x/>")).unwrap();
        }
        let dirs = [root.clone()];
        let opened = || SHOTS_READ.with(|n| n.replace(0));
        let listed = |i: &ShotIndex| i.files.keys().cloned().collect::<Vec<_>>();
        opened();
        let mut index = Arc::new(ShotIndex::default());
        assert!(ShotIndex::refresh_shared(&mut index, &dirs, |_| {}));
        assert_eq!((opened(), index.files.len()), (20, 20));
        let held = index.clone();
        assert!(!ShotIndex::refresh_shared(&mut index, &dirs, |_| panic!("nothing to publish")));
        assert_eq!(opened(), 0, "nothing changed: no picture opened");
        assert!(Arc::ptr_eq(&held, &index), "nor the index copied");
        // Added, written again (longer), moved, deleted.
        std::fs::write(at(20), png_with_xmp("<x/>")).unwrap();
        std::fs::write(at(1), png_with_xmp("<x>longer</x>")).unwrap();
        std::fs::rename(at(2), at(30)).unwrap();
        std::fs::remove_file(at(3)).unwrap();
        assert!(ShotIndex::refresh_shared(&mut index, &dirs, |_| {}));
        assert_eq!(opened(), 3, "the one added, the one written again and the one moved");
        let mut wanted: Vec<_> = (0..=20).filter(|n| ![2, 3].contains(n)).chain([30]).map(at).collect();
        wanted.sort();
        assert_eq!(listed(&index), wanted);
        assert_ne!(index.files[&at(1)].size, held.files[&at(1)].size);
        assert_eq!((held.files.len(), held.files.contains_key(&at(3))), (20, true), "who holds the index of before keeps it");
        assert!(index.generation() > held.generation(), "hashes asked before are asked again");
        // Written again as no picture: the path has none, and it is looked at again at each walk, as it may be being written.
        std::fs::write(at(4), b"half").unwrap();
        assert!(ShotIndex::refresh_shared(&mut index, &dirs, |_| {}));
        assert!(!index.files.contains_key(&at(4)));
        opened();
        assert!(!ShotIndex::refresh_shared(&mut index, &dirs, |_| {}));
        assert_eq!(opened(), 1);
        // The whole folder away (a disk unplugged): remembered; the folder no longer listed: gone.
        std::fs::rename(&root, root.with_extension("away")).unwrap();
        let held = index.clone();
        assert!(!ShotIndex::refresh_shared(&mut index, &dirs, |_| {}));
        assert!(Arc::ptr_eq(&held, &index));
        assert!(ShotIndex::refresh_shared(&mut index, &[], |_| {}));
        assert!(index.files.is_empty() && !held.files.is_empty());
        let _ = std::fs::remove_dir_all(root.with_extension("away"));
    }

    /// The index reads whatever order its pictures are in, and of a path given twice the last, as before it was made at once.
    #[test]
    fn an_index_in_another_order_reads_the_same() {
        let file = std::env::temp_dir().join(format!("orbiters-index-order-{}.json", uuid::Uuid::new_v4()));
        let entry = |size: u64| format!(r#"{{"size":{size},"modified":1,"info":{{"world_id":null,"world_name":null,"taken":1,"width":1,"height":1}}}}"#);
        std::fs::write(&file, format!(r#"{{"files":{{"c.png":{},"a.png":{},"b.png":{},"a.png":{}}}}}"#, entry(1), entry(2), entry(3), entry(4))).unwrap();
        let index = ShotIndex::read(&file).unwrap();
        assert_eq!(index.files.iter().map(|(p, e)| (p.to_str().unwrap(), e.size)).collect::<Vec<_>>(), [("a.png", 4), ("b.png", 3), ("c.png", 1)]);
        // Damaged, half written, without its pictures, not there: none, and an empty one to go on with.
        for text in ["{\"files\":{\"a.png\":{\"size\":1", "[]", "{\"generation\":3}", ""] {
            std::fs::write(&file, text).unwrap();
            assert!(ShotIndex::read(&file).is_none(), "{text}");
            assert!(ShotIndex::load(&file).files.is_empty());
        }
        std::fs::remove_file(&file).unwrap();
        assert!(ShotIndex::read(&file).is_none());
    }

    /// CORE-17 (a): one picture whose name is not Unicode no longer keeps the whole index from being saved.
    #[cfg(windows)]
    #[test]
    fn a_picture_with_a_name_json_cannot_hold_does_not_stop_the_index() {
        use std::os::windows::ffi::OsStringExt;
        let dir = std::env::temp_dir().join(format!("orbiters-shots-{}", uuid::Uuid::new_v4()));
        let file = dir.join("screenshots.json");
        let entry = ShotEntry { size: 1, modified: 2, info: ShotInfo::default(), sha256: None, clean_sha256: None };
        let mut index = ShotIndex::default();
        index.files.insert(dir.join("good.png"), entry.clone());
        index.files.insert(dir.join(std::ffi::OsString::from_wide(&[0xD800, b'.' as u16, b'p' as u16])), entry.clone());
        index.save(&file).unwrap();
        let read = ShotIndex::load(&file);
        assert_eq!(read.files.len(), 1);
        assert_eq!(read.files.get(&dir.join("good.png")), Some(&entry));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Batch 1130 K: "in which world was I this session?" with VRChat closed is the latest VRChat run, from its start to its
    /// close: its joins in order, a world joined again counted again; a run under way is the session while VRChat runs,
    /// even before it joined anything; a run that joined nothing is passed over once VRChat is closed. A history kept
    /// before runs were (no `runs`) still answers, from the logs' starts and the visits between them.
    #[test]
    fn the_last_session_is_the_latest_vrchat_run_in_order() {
        const A: &str = "wrld_00000000-0000-4000-8000-00000000000a";
        const B: &str = "wrld_00000000-0000-4000-8000-00000000000b";
        const C: &str = "wrld_00000000-0000-4000-8000-00000000000c";
        let dir = std::env::temp_dir().join(format!("orbiters-sessions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let line = |day: &str, time: &str, message: &str| format!("2026.11.{day} {time} Debug      -  {message}
");
        let join = |day: &str, time: &str, name: &str, world: &str, instance: &str| {
            [line(day, time, &format!("[Behaviour] Entering Room: {name}")), line(day, time, &format!("[Behaviour] Joining {world}:{instance}"))].concat()
        };
        // Yesterday's run, and tonight's: Rooftop Bar, Moon Garden, Rooftop Bar again.
        std::fs::write(dir.join("output_log_2026-11-28_19-00-00.txt"), join("28", "19:01:00", "Old Pier", C, "5~region(us)")).unwrap();
        let tonight = [
            join("29", "20:00:10", "Rooftop Bar", A, "100~region(eu)"),
            join("29", "20:40:00", "Moon Garden", B, "7~hidden(usr_x)~region(eu)"),
            join("29", "21:15:00", "Rooftop Bar", A, "100~region(eu)"),
        ]
        .concat();
        std::fs::write(dir.join("output_log_2026-11-29_20-00-00.txt"), tonight).unwrap();
        let mut history = History::default();
        assert!(history.read_logs(&dir));
        let names = |s: &Session| s.joins.iter().map(|(_, n)| n.clone().unwrap_or_default()).collect::<Vec<_>>();
        let session = history.last_session(false).unwrap();
        assert!(session.exact);
        assert_eq!(names(&session), ["Rooftop Bar", "Moon Garden", "Rooftop Bar"]);
        assert_eq!(session.started, log_started("output_log_2026-11-29_20-00-00.txt").unwrap());
        assert_eq!(session.joins[1].0.location(), format!("{B}:7~hidden(usr_x)~region(eu)"));
        // Read again: nothing twice. Kept and read back: the same.
        assert!(!history.read_logs(&dir) || history.last_session(false) == Some(session.clone()));
        let file = dir.join("visited-worlds.json");
        history.save(&file).unwrap();
        assert_eq!(History::load(&file).last_session(false), Some(session.clone()));
        // A new run that joined nothing yet: the session while VRChat runs; once closed, the last one that joined something.
        std::fs::write(dir.join("output_log_2026-11-30_09-00-00.txt"), line("30", "09:00:01", "[Behaviour] OnPlayerJoined Me")).unwrap();
        history.read_logs(&dir);
        assert!(history.last_session(true).unwrap().joins.is_empty());
        assert_eq!(names(&history.last_session(false).unwrap()), ["Rooftop Bar", "Moon Garden", "Rooftop Bar"]);
        // A history from before runs were kept: the visits between the logs' starts.
        let mut old = history.clone();
        old.runs.clear();
        let fallback = old.last_session(false).unwrap();
        assert!(!fallback.exact);
        assert_eq!(names(&fallback), ["Rooftop Bar", "Moon Garden", "Rooftop Bar"], "every visit of the run, with its world's name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The history's file is saved whenever VRChat's log was read further; those who show the visits make their lists
    /// again only when the visits changed.
    #[test]
    fn the_revision_follows_the_visits_and_not_how_far_the_logs_were_read() {
        let mut history = History::default();
        let empty = history.revision();
        assert!(history.follow("output_log_a.txt", 0, 100, &[]));
        assert_eq!(history.revision(), empty, "a log read further");
        assert!(history.follow("output_log_a.txt", 100, 200, &[LogEvent::Joining { world_id: "wrld_a".into(), instance: "1~private".into(), at: Some(50) }]));
        let visited = history.revision();
        assert_ne!(visited, empty, "a world joined");
        assert!(history.follow("output_log_a.txt", 200, 300, &[LogEvent::EnteringRoom { name: "A".into() }, LogEvent::JoinedRoom { name: "A".into() }]));
        assert_ne!(history.revision(), visited, "its name");
    }

    /// Batch 1129 G1: who was there when a picture was taken, for Share to ...: VRCX's list in the picture, and who VRChat's
    /// own log says had joined that world's instance and not left at the picture's moment (the one who left before and
    /// the one who came after are not), each once; a log of a VRChat begun later in another world (the bridge's) is passed
    /// over for the person's own. A picture of another world, or of a moment no log covers, has nobody from the logs.
    #[test]
    fn who_was_there_is_what_the_picture_and_the_log_at_its_moment_say() {
        const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
        const MIKA: &str = "usr_00000000-0000-4000-8000-000000000002";
        const KITE: &str = "usr_00000000-0000-4000-8000-000000000003";
        const NOVA: &str = "usr_00000000-0000-4000-8000-000000000004";
        const ROBIN: &str = "usr_00000000-0000-4000-8000-000000000005";
        const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
        const OTHER: &str = "wrld_00000000-0000-4000-8000-0000000000ff";
        let dir = std::env::temp_dir().join(format!("orbiters-who-was-there-{}", uuid::Uuid::new_v4()));
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let line = |time: &str, message: &str| format!("2026.10.18 {time} Debug      -  {message}\n");
        let own = [
            line("20:00:05", &format!("[Behaviour] Joining {WORLD}:77505~private({ME})~region(eu)")),
            line("20:00:09", &format!("[Behaviour] OnPlayerJoined Me ({ME})")),
            line("20:00:09", "[Behaviour] Initialized PlayerAPI \"Me\" is local"),
            line("20:01:00", &format!("[Behaviour] OnPlayerJoined Mika ({MIKA})")),
            line("20:02:00", &format!("[Behaviour] OnPlayerJoined Kite ({KITE})")),
            line("20:03:00", "[Behaviour] OnPlayerJoined Sora"),
            line("20:10:00", &format!("[Behaviour] OnPlayerLeft Kite ({KITE})")),
            line("20:30:01", &format!("[Behaviour] OnPlayerJoined Nova ({NOVA})")),
        ]
        .concat();
        std::fs::write(logs.join("output_log_2026-10-18_20-00-00.txt"), own).unwrap();
        // The bridge's VRChat, begun later, elsewhere.
        let side = [line("20:20:00", &format!("[Behaviour] Joining {OTHER}:1~region(us)")), line("20:20:05", &format!("[Behaviour] OnPlayerJoined Robin ({ROBIN})"))].concat();
        std::fs::write(logs.join("output_log_2026-10-18_20-15-00.txt"), side).unwrap();
        let picture = dir.join("VRChat_2026-10-18_20-30-00.000_3840x2160.png");
        let vrcx = format!(r#"{{"application":"VRCX","world":{{"id":"{WORLD}","instanceId":"{WORLD}:77505~private({ME})~region(eu)"}},"players":[{{"id":"{MIKA}","displayName":"Mika"}},{{"displayName":"Juniper"}}]}}"#);
        std::fs::write(&picture, png_with_text("Description", &vrcx)).unwrap();
        let at = log_time("2026.10.18 20:30:00").unwrap();

        let there = who_was_there(Some(&picture), WORLD, Some("77505~private(usr_00000000-0000-4000-8000-000000000001)~region(eu)"), at, Some(&logs));
        let mut names: Vec<(Option<&str>, &str)> = there.iter().map(|p| (p.id.as_deref(), p.name.as_str())).collect();
        names.sort();
        assert_eq!(names, vec![(None, "Juniper"), (None, "Sora"), (Some(ME), "Me"), (Some(MIKA), "Mika")]);

        // From the log alone (a 3D capture has no VRCX list), the instance given with its world in front.
        let from_log = who_was_there(None, WORLD, Some(&format!("{WORLD}:77505~private({ME})~region(eu)")), at, Some(&logs));
        assert_eq!(from_log.len(), 3, "{from_log:?}");
        // Another instance of the world, another world, or before any log began: nobody from the logs.
        assert!(who_was_there(None, WORLD, Some("1~region(us)"), at, Some(&logs)).is_empty());
        assert!(who_was_there(None, OTHER, None, log_time("2026.10.18 20:30:00").unwrap(), Some(&logs)).iter().all(|p| p.name == "Robin"));
        assert!(who_was_there(None, WORLD, None, log_time("2026.10.18 19:59:00").unwrap(), Some(&logs)).is_empty());
        // The picture alone, without logs.
        assert_eq!(who_was_there(Some(&picture), WORLD, None, at, None).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn png_with_xmp(xmp: &str) -> Vec<u8> { png_with_text("XML:com.adobe.xmp", xmp) }

    /// Astra 1214 SOC-10: a picture still being written (its signature alone, or cut before its end) is no picture yet; whole,
    /// it is.
    #[test]
    fn a_picture_being_written_is_not_one_until_it_is_whole() {
        let dir = std::env::temp_dir().join(format!("orbiters-png-whole-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRChat_2099-01-01_12-00-00.000_3840x2160.png");
        let whole = png_with_xmp("<x/>");
        for cut in [8, 8 + 8, 8 + 25, whole.len() - 12] {
            std::fs::write(&path, &whole[..cut]).unwrap();
            assert!(read_shot(&path).is_none(), "cut at {cut}");
        }
        std::fs::write(&path, &whole).unwrap();
        assert_eq!(read_shot(&path).map(|i| (i.width, i.height)), Some((3840, 2160)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn png_with_text(keyword: &str, xmp: &str) -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0, 0, 0, 0]);
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&3840u32.to_be_bytes());
        ihdr.extend_from_slice(&2160u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &[0u8; 64]);
        let mut itxt = keyword.as_bytes().to_vec();
        itxt.extend_from_slice(&[0; 5]);
        itxt.extend_from_slice(xmp.as_bytes());
        chunk(&mut out, b"iTXt", &itxt);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    /// COR-9, COR-10: a picture's two hashes come from one reading of its file, and are the ones two readings gave; they are looked
    /// up, whatever else the index holds.
    #[test]
    fn a_picture_s_two_hashes_come_from_one_reading() {
        let dir = std::env::temp_dir().join(format!("orbiters-both-hashes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = png_with_text("Description", "who took it");
        let cases: [(&str, Vec<u8>, bool); 5] = [
            ("plain.png", png.clone(), true),
            ("more-after-its-end.png", [&png[..], &[7u8; 300_000]].concat(), true),
            ("cut-short.png", png[..png.len() - 20].to_vec(), false),
            ("no-picture.png", vec![b'x'; 200_000], false),
            ("empty.png", Vec::new(), false),
        ];
        let mut index = ShotIndex::default();
        for (name, bytes, _) in &cases {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            let (size, modified) = file_stamp(&std::fs::metadata(&path).unwrap());
            index.files.insert(path, ShotEntry { size, modified, info: ShotInfo::default(), sha256: None, clean_sha256: None });
        }
        let paths: Vec<PathBuf> = cases.iter().map(|(name, ..)| dir.join(name)).collect();
        assert!(index.hash(&paths));
        for (path, (name, _, picture)) in paths.iter().zip(&cases) {
            let (own, clean) = index.hashes_of(path);
            assert_eq!(own.map(str::to_owned), sha256_file(path).ok(), "{name}");
            assert_eq!(clean.map(str::to_owned), crate::png_meta::clean_sha256(path).ok(), "{name}");
            assert_eq!(clean.is_some(), *picture, "{name}");
        }
        assert_eq!(index.hashes_of(&dir.join("another.png")), (None, None));
        // One there already is kept, the other is read.
        let first = &paths[0];
        let stored = index.files[first].sha256.as_deref().unwrap();
        assert!(std::ptr::eq(index.hashes_of(first).0.unwrap(), stored), "the lookup borrows the requested hash");

        index.files.get_mut(first).unwrap().clean_sha256 = None;
        index.files.get_mut(first).unwrap().sha256 = Some("kept".into());
        assert!(index.hash(std::slice::from_ref(first)));
        assert_eq!(index.hashes_of(first), (Some("kept"), crate::png_meta::clean_sha256(first).ok().as_deref()));
        assert!(!index.hash(&paths[..2]), "both are known");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// DPG-27: hashes read with the index let go are put back only on the file they were read from: a picture the folder
    /// scan found changed meanwhile (another size or date) keeps none, to be read again; one hashed meanwhile by another
    /// job keeps its own.
    #[test]
    fn hashes_read_outside_the_index_go_only_to_the_same_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-hashes-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = png_with_text("Description", "who took it");
        let mut index = ShotIndex::default();
        let paths: Vec<PathBuf> = ["a.png", "b.png", "c.png"].iter().map(|n| dir.join(n)).collect();
        for p in &paths {
            std::fs::write(p, &png).unwrap();
            let (size, modified) = file_stamp(&std::fs::metadata(p).unwrap());
            index.files.insert(p.clone(), ShotEntry { size, modified, info: ShotInfo::default(), sha256: None, clean_sha256: None });
        }
        let todo = index.unhashed(&paths);
        assert_eq!(todo.len(), 3);
        let hashed = hash_files(todo);
        // Meanwhile: b was written again (the scan saw it), c was hashed by another job.
        index.files.get_mut(&paths[1]).unwrap().modified += 1;
        index.files.get_mut(&paths[2]).unwrap().sha256 = Some("other job".into());
        assert!(index.put_hashes(hashed));
        assert_eq!(index.hashes_of(&paths[0]).0.map(str::to_owned), sha256_file(&paths[0]).ok());
        assert_eq!(index.hashes_of(&paths[1]), (None, None), "changed meanwhile: read again later");
        assert_eq!(index.hashes_of(&paths[2]).0, Some("other job"));
        assert!(index.hashes_of(&paths[2]).1.is_some(), "the hash it lacked is put in");
        assert!(index.unhashed(&paths[..1]).is_empty() && index.unhashed(&paths).len() == 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_history_keeps_its_good_worlds_and_the_original_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.json");
        let text = serde_json::json!({
            "worlds": {
                "a": { "name": "Nearby", "visits": [100, 200] },
                "b": { "name": "Damaged", "visits": "unknown" },
                "c": { "visits": [300] }
            },
            "logs": { "good.txt": 42, "bad.txt": "unknown" },
            "last": "c",
        }).to_string();
        std::fs::write(&path, &text).unwrap();

        crate::RECOVERY_PROBES.set(0);
        let (before, before_dropped) = crate::json_lenient::<History>(&text);
        let before_probes = crate::RECOVERY_PROBES.replace(0);
        let (after, after_dropped) = History::decode(&text);
        let after_probes = crate::RECOVERY_PROBES.replace(0);
        // The generic recovery probes once for each of the three world entries
        // in addition to the other fields. The specialized path decodes worlds
        // separately, so none of those probes reconstructs the whole history.
        assert_eq!((before_probes, after_probes), (8, 5));
        assert_eq!(serde_json::to_value(after).unwrap(), serde_json::to_value(before).unwrap());
        // (in whichever order the JSON map keeps its keys: serde_json's preserve_order differs between the programs built together)
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(after_dropped.clone()), sorted(before_dropped.clone()));
        assert_eq!(sorted(after_dropped.clone()), ["logs.bad.txt", "worlds.b"]);

        let history = History::load(&path);
        assert_eq!(history.worlds.keys().map(String::as_str).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(history.logs.get("good.txt"), Some(&42));
        let backup = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("history.json.bad-")).unwrap();
        assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), text);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What COR-8, COR-9, COR-10, COR-20 and COR-28 cost as they were and as they are (printed: run it alone, with `--ignored --nocapture`).
    #[test]
    #[ignore]
    fn what_the_removed_work_cost() {
        use std::time::Instant;
        let middle = |mut run: Box<dyn FnMut()>, n: usize| {
            let mut times: Vec<f64> = (0..n).map(|_| { let t = Instant::now(); run(); t.elapsed().as_secs_f64() * 1e3 }).collect();
            times.sort_by(f64::total_cmp);
            times[n / 2]
        };
        // COR-8: a history with one invalid visit list among valid entries.
        let mut worlds: serde_json::Map<String, serde_json::Value> = (0..1000)
            .map(|i| (format!("wrld_{i:05}"), serde_json::json!({ "visits": [100, 200, 300] })))
            .collect();
        worlds["wrld_00634"]["visits"] = "unknown".into();
        let text = serde_json::json!({ "worlds": worlds, "instances_read": true }).to_string();
        let a = text.clone();
        let before = middle(Box::new(move || assert_eq!(crate::json_lenient::<History>(&a).0.worlds.len(), 999)), 3);
        let after = middle(Box::new(move || assert_eq!(History::decode(&text).0.worlds.len(), 999)), 13);
        println!("COR-8, one damaged world in 1,000: {before:.2} ms -> {after:.2} ms");
        // COR-9: one picture of 20,000.
        let mut index = ShotIndex::default();
        for i in 0..20_000u64 {
            let info = ShotInfo { taken: (i * 7919) % 100_003, world_id: Some("wrld_x".into()), ..Default::default() };
            index.files.insert(PathBuf::from(format!("C:/pictures/{i:06}.png")), ShotEntry { size: i, modified: i, info, sha256: Some(format!("{i:064}")), clean_sha256: None });
        }
        let wanted = PathBuf::from("C:/pictures/012345.png");
        let (a, b, w) = (index.clone(), index, wanted.clone());
        let before = middle(Box::new(move || assert!(a.every_shot().into_iter().any(|s| s.path == wanted && s.sha256.is_some()))), 15);
        let after = middle(Box::new(move || assert!(b.hashes_of(&w).0.is_some())), 15);
        println!("COR-9, one hash of 20,000 pictures: {before:.3} ms -> {after:.5} ms");
        // COR-10: an 8 MB picture, read from the file cache.
        let file = std::env::temp_dir().join(format!("orbiters-hash-bench-{}.png", std::process::id()));
        std::fs::write(&file, [png_with_text("Description", "x"), vec![3u8; 8 << 20]].concat()).unwrap();
        let (f, g) = (file.clone(), file.clone());
        let before = middle(Box::new(move || { sha256_file(&f).unwrap(); crate::png_meta::clean_sha256(&f).unwrap(); }), 9);
        let after = middle(Box::new(move || { assert!(crate::png_meta::both_sha256(&g).0.is_some()); }), 9);
        println!("COR-10, both hashes of a picture whose bytes follow its end (8 MB): {before:.2} ms -> {after:.2} ms");
        let mut whole = png_with_text("Description", "x");
        let at = whole.windows(4).position(|w| w == b"IDAT").unwrap() - 4;
        let data = vec![5u8; 8 << 20];
        whole.splice(at..at + 12 + 64, [&(data.len() as u32).to_be_bytes()[..], b"IDAT", &data, &[0; 4]].concat());
        std::fs::write(&file, whole).unwrap();
        let (f, g) = (file.clone(), file.clone());
        let before = middle(Box::new(move || { sha256_file(&f).unwrap(); crate::png_meta::clean_sha256(&f).unwrap(); }), 9);
        let after = middle(Box::new(move || { assert!(crate::png_meta::both_sha256(&g).0.is_some()); }), 9);
        println!("COR-10, both hashes of a picture (8 MB): {before:.2} ms -> {after:.2} ms; opened and read {} -> 1", 2);
        std::fs::remove_file(&file).unwrap();
        // COR-28: the settings as they are saved.
        let text = serde_json::to_string_pretty(&crate::settings::Settings::default()).unwrap();
        let (t, u) = (text.clone(), text.clone());
        let before = middle(
            Box::new(move || {
                let _moved: serde_json::Value = serde_json::from_str(&t).unwrap();
                let input: serde_json::Value = serde_json::from_str(&t).unwrap();
                let _: crate::settings::Settings = serde_json::from_value(input.clone()).unwrap();
            }),
            101,
        );
        let after = middle(Box::new(move || assert!(crate::settings::Settings::parse(&u).1.is_empty())), 101);
        println!("COR-28, {} bytes of settings read: {:.0} us -> {:.0} us", text.len(), before * 1e3, after * 1e3);
        // COR-20, DCT-19: 12 worlds shown, 200 comments waiting.
        use crate::world_feedback::{Action, Known, Pending, Queue, Stamp};
        let stamp = Stamp { server: "s".into(), account: Some("1".into()), credential: None };
        let mut queue = Queue::default();
        for i in 0..200 {
            queue.push_to(&format!("w{}", i % 12), Action::Comment { text: "x".repeat(400), client_id: i.to_string() }, 1, stamp.clone());
        }
        let (q, s) = (queue.clone(), stamp.clone());
        let before = middle(
            Box::new(move || {
                for w in 0..12 {
                    let world = format!("w{w}");
                    let mine: Vec<Pending> = q.items.iter().filter(|p| p.to.as_ref().is_some_and(|to| to.shows_as(&s))).cloned().collect();
                    assert!(Known::default().seen(&world, mine.iter(), "me").pending > 0);
                }
            }),
            31,
        );
        let after = middle(Box::new(move || (0..12).for_each(|w| assert!(Known::default().seen(&format!("w{w}"), queue.for_stamp(&stamp), "me").pending > 0))), 31);
        println!("COR-20, 12 worlds with 200 comments waiting: {:.0} us -> {:.0} us", before * 1e3, after * 1e3);
    }

    #[test]
    fn vrcx_metadata_keeps_world_and_instance() {
        let file = std::env::temp_dir().join(format!("orbiters-vrcx-metadata-{}.png", std::process::id()));
        std::fs::write(&file, png_with_text("Description", r#"{"application":"VRCX","world":{"id":"wrld_test","name":"A world","instanceId":"wrld_test:123~region(eu)"}}"#)).unwrap();
        let info = read_shot(&file).unwrap();
        assert_eq!(info.world_id.as_deref(), Some("wrld_test"));
        assert_eq!(info.world_name.as_deref(), Some("A world"));
        assert_eq!(info.instance.as_deref(), Some("123~region(eu)"));
        std::fs::remove_file(file).unwrap();
    }

    /// COR-25: how far a log was read is forgotten once it is gone, not when a look at the folder does not list it; COR-2: an old
    /// log's line without an end, too long to keep, is read once.
    #[test]
    fn a_log_not_listed_is_forgotten_only_once_it_is_gone() {
        let dir = std::env::temp_dir().join(format!("orbiters-visited-listed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("output_log_2026-10-20_00-00-00.txt");
        std::fs::write(&log, format!("x\n{}", "z".repeat(3 << 20))).unwrap();
        // (A name the listing leaves out stands for an entry it could not give.)
        std::fs::write(dir.join("unlisted.txt"), "x\n").unwrap();
        let mut history = History { instances_read: true, ..Default::default() };
        history.logs.insert("unlisted.txt".into(), 2);
        history.logs.insert("output_log_2026-10-19_00-00-00.txt".into(), 7);
        assert!(history.read_logs(&dir));
        let len = std::fs::metadata(&log).unwrap().len();
        assert_eq!(history.logs, BTreeMap::from([("output_log_2026-10-20_00-00-00.txt".to_string(), len), ("unlisted.txt".to_string(), 2)]));
        std::fs::remove_file(dir.join("unlisted.txt")).unwrap();
        history.read_logs(&dir);
        assert_eq!(history.logs.len(), 1);
        // Its end, later, is no line; what follows it is.
        let world = "wrld_5a3b0008-1a2b-4c3d-8e4f-0a1b2c3d0008";
        let join = |world: &str| format!("2026.10.18 20:23:20 Debug      -  [Behaviour] Joining {world}:1\n");
        use std::io::Write;
        let mut more = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        more.write_all(format!("{}{}", join("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b"), join(world)).as_bytes()).unwrap();
        history.read_logs(&dir);
        assert_eq!(history.worlds.keys().collect::<Vec<_>>(), [world]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folder_index_retains_offline_but_removes_deleted_and_removed_sources() {
        let root = std::env::temp_dir().join(format!("orbiters-picture-index-{}", std::process::id()));
        let folder = root.join("online");
        let nested = folder.join("1/2/3/4/5");
        std::fs::create_dir_all(&nested).unwrap();
        let png = nested.join("picture.png");
        std::fs::write(&png, png_with_xmp("<vrc:WorldID>wrld_test</vrc:WorldID>")).unwrap();
        let mut index = ShotIndex::default();
        assert!(index.refresh(&[folder.clone(), nested.clone()]));
        assert_eq!(index.every_shot().len(), 1);
        assert!(!index.refresh(&[folder.clone()]));
        let file = root.join("index.json");
        index.save(&file).unwrap();
        let mut index = ShotIndex::load(&file);
        let parked = root.join("offline");
        std::fs::rename(&folder, &parked).unwrap();
        assert!(!index.refresh(&[folder.clone()]));
        assert_eq!(index.every_shot().len(), 1);
        std::fs::rename(&parked, &folder).unwrap();
        std::fs::remove_file(&png).unwrap();
        assert!(index.refresh(&[folder.clone()]));
        assert!(index.every_shot().is_empty());
        std::fs::write(&png, png_with_xmp("")).unwrap();
        index.refresh(&[folder]);
        assert!(index.refresh(&[]));
        assert!(index.every_shot().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// COR-23: a screenshot replaced by a file that cannot be read (being written, or no picture) keeps nothing of the picture
    /// before it: not its world, not the hash Orbiters may know that one by. Once it can be read, it is what it says.
    #[test]
    fn a_replaced_screenshot_that_cannot_be_read_keeps_nothing_of_the_one_before() {
        let dir = std::env::temp_dir().join(format!("orbiters-replaced-shot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRChat_2026-10-18_20-37-40.794_3840x2160.png");
        let paths = std::slice::from_ref(&path);
        std::fs::write(&path, png_with_xmp("<vrc:WorldID>wrld_before</vrc:WorldID>")).unwrap();
        let mut index = ShotIndex::default();
        assert!(index.refresh(std::slice::from_ref(&dir)) && index.hash(paths));
        let before = index.shots()[0].clone();
        assert!(before.sha256.is_some() && before.clean_sha256.is_some());
        std::fs::write(&path, b"being written").unwrap();
        assert!(index.refresh(std::slice::from_ref(&dir)), "it is no more what was read");
        assert!(!index.hash(paths) && index.every_shot().is_empty() && index.fingerprints().next().is_none());
        assert!(!index.refresh(std::slice::from_ref(&dir)), "still not to be read: nothing changed");
        std::fs::write(&path, png_with_xmp("<vrc:WorldID>wrld_after</vrc:WorldID>")).unwrap();
        assert!(index.refresh(std::slice::from_ref(&dir)) && index.hash(paths));
        let after = index.shots()[0].clone();
        assert_eq!(after.info.world_id.as_deref(), Some("wrld_after"));
        assert!(after.sha256.is_some() && after.sha256 != before.sha256);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_the_world_from_a_screenshot() {
        let dir = std::env::temp_dir().join(format!("orbiters-shots-{}", std::process::id()));
        let month = dir.join("2026-10");
        std::fs::create_dir_all(&month).unwrap();
        let xmp = "<x:xmpmeta><rdf:Description><xmp:CreateDate>2026-10-18T20:37:41.2922427+02:00</xmp:CreateDate>\
                   <vrc:WorldID>wrld_5a3b0008-1a2b</vrc:WorldID><vrc:WorldDisplayName>Tom &amp; Jerry</vrc:WorldDisplayName></rdf:Description></x:xmpmeta>";
        let path = month.join("VRChat_2026-10-18_20-37-40.794_3840x2160.png");
        std::fs::write(&path, png_with_xmp(xmp)).unwrap();
        std::fs::write(month.join("notes.txt"), "x").unwrap();
        let info = read_shot(&path).unwrap();
        assert_eq!((info.width, info.height), (3840, 2160));
        assert_eq!(info.world_id.as_deref(), Some("wrld_5a3b0008-1a2b"));
        assert_eq!(info.world_name.as_deref(), Some("Tom & Jerry"));
        assert_eq!(info.taken, 1_792_348_661);

        let mut index = ShotIndex::default();
        assert!(index.refresh(std::slice::from_ref(&dir)));
        assert!(!index.refresh(std::slice::from_ref(&dir)));
        assert_eq!(index.shots().len(), 1);
        assert!(index.hash(std::slice::from_ref(&path)));
        assert_eq!(index.shots()[0].sha256.as_deref(), Some(sha256_file(&path).unwrap().as_str()));
        std::fs::remove_file(&path).unwrap();
        assert!(index.refresh(std::slice::from_ref(&dir)));
        assert!(index.shots().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    /// `cargo test -p orbiters-core reads_this_computers_vrchat_history -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_this_computers_vrchat_history() {
        let mut h = History::default();
        let t = std::time::Instant::now();
        h.read_logs(&crate::paths::vrchat_log_dir().expect("VRChat's log folder"));
        println!("{} worlds from the logs in {:?}", h.worlds.len(), t.elapsed());
        for (id, w) in &h.worlds {
            println!("  {id} {:?} ×{}", w.name, w.visits.len());
        }
        let t = std::time::Instant::now();
        let mut index = ShotIndex::default();
        index.refresh(&screenshot_dirs());
        let shots = index.shots();
        println!("{} screenshots with a world in {:?} ({:?})", shots.len(), t.elapsed(), screenshot_dirs());
    }

    #[test]
    fn progressive_scan_publishes_newest_month_before_older_pictures() {
        let root = std::env::temp_dir().join(format!("orbiters-progress-{}", std::process::id()));
        let old = root.join("2024-01");
        let new = root.join("2026-10");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let newest = new.join("VRChat_2026-10-26_01-14-29.026_3840x2160.png");
        let older = old.join("VRChat_2024-01-23_20-59-16.428_3840x2160.png");
        for path in [&newest, &older] {
            std::fs::write(path, png_with_xmp("<x/>")).unwrap();
        }
        let mut index = ShotIndex::default();
        let mut first = None;
        assert!(index.refresh_progress(&[root.clone()], |partial| {
            if first.is_none() { first = Some(partial.every_shot()); }
        }));
        let first = first.unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].path, newest);
        assert_eq!(index.every_shot().len(), 2);
        std::fs::remove_file(newest).unwrap();
        std::fs::remove_file(older).unwrap();
        std::fs::remove_dir(new).unwrap();
        std::fs::remove_dir(old).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "reads the real archive without changing it"]
    fn archive_streams_before_scan_finishes() {
        let root = PathBuf::from("I:/VRChat pics");
        assert!(root.is_dir());
        let start = std::time::Instant::now();
        let mut index = ShotIndex::default();
        let mut first = None;
        let mut batches = 0;
        index.refresh_progress(&[root], |partial| {
            batches += 1;
            if first.is_none() {
                first = Some(start.elapsed());
                println!("First picture at {:?}: {:?}", first.unwrap(), partial.every_shot()[0].path);
                assert_eq!(partial.every_shot().len(), 1);
            }
        });
        println!("{} pictures, {} batches, completed in {:?}", index.every_shot().len(), batches, start.elapsed());
        assert!(index.every_shot().len() > 1);
        assert!(batches > 1);
    }

    const A: &str = "wrld_5a3b0008-1a2b-4c3d-8e4f-0a1b2c3d0008";
    const B: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

    #[test]
    fn keeps_visits_across_logs_read_in_pieces() {
        let dir = std::env::temp_dir().join(format!("orbiters-visits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("output_log_2026-10-18_20-17-45.txt");
        std::fs::write(
            &log,
            format!(
                "2026.10.18 20:23:20 Debug      -  [Behaviour] Entering Room: A\n2026.10.18 20:23:20 Debug      -  [Behaviour] Joining {A}:1~region(eu)\n\
                 2026.10.18 20:23:20 Debug      -  [Behaviour] Joining or Creating Room: A\n2026.10.18 20:59:59 Debug      -  [Behaviour] OnLeftRoom\n\
                 2026.10.18 21:00:00 Debug      -  [Script] [Behaviour] Joining {B}:66\n\
                 2026.10.18 21:00:00 Debug      -  [Behaviour] Entering Room: B\n2026.10.18 21:00:00 Debug      -  [Behaviour] Joining {B}:2\n\
                 2026.10.18 21:00:01 Debug      -  [Behaviour] Joining or"
            ),
        )
        .unwrap();
        let mut h = History::default();
        assert!(h.read_logs(&dir));
        assert_eq!(h.worlds[A].name.as_deref(), Some("A"));
        assert_eq!(h.worlds[A].visits.len(), 1);
        assert_eq!(h.worlds[B].name.as_deref(), Some("B"));
        assert_eq!(h.worlds[B].visits.len(), 1, "a script's line is no visit");
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(f, " Creating Room: B (renamed)\n2026.10.18 22:00:00 Debug      -  [Behaviour] Entering Room: A\n2026.10.18 22:00:00 Debug      -  [Behaviour] Joining {A}:3").unwrap();
        drop(f);
        assert!(h.read_logs(&dir));
        assert_eq!(h.worlds[B].name.as_deref(), Some("B (renamed)"));
        assert_eq!(h.worlds[A].name.as_deref(), Some("A"));
        assert_eq!(h.worlds[A].visits.len(), 2);
        // Each instance once, the newest first; a script's line is none.
        let instances: Vec<String> = h.recent_instances().iter().map(|(v, _)| v.location()).collect();
        assert_eq!(instances, [format!("{A}:3"), format!("{B}:2"), format!("{A}:1~region(eu)")]);
        assert_eq!(h.recent_instances()[1].1.as_deref(), Some("B (renamed)"));
        assert!(!h.read_logs(&dir));
        let saved = dir.join("visited-worlds.json");
        h.save(&saved).unwrap();
        let again = History::load(&saved);
        assert_eq!(again.worlds, h.worlds);
        std::fs::remove_file(&log).unwrap();
        let mut again = again;
        assert!(again.read_logs(&dir));
        assert_eq!(again.worlds.len(), 2);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn instances_are_kept_once_each_newest_last_and_bounded() {
        let mut h = History::default();
        assert!(h.record_instance(A, "1~region(eu)", 100));
        assert!(h.record_instance(B, "2", 200));
        assert!(!h.record_instance(A, "1~region(eu)", 100), "the same join twice");
        assert!(!h.record_instance(A, "", 300), "no instance");
        assert!(h.record_instance(A, "1~region(eu)", 300), "joined again: it moves to the end");
        assert_eq!(h.instances.iter().map(|v| v.at).collect::<Vec<_>>(), [200, 300]);
        for i in 0..MAX_INSTANCES as u64 + 5 {
            h.record_instance(B, &format!("{}", 1000 + i), 1000 + i);
        }
        assert_eq!(h.instances.len(), MAX_INSTANCES);
        assert_eq!(h.instances.last().unwrap().instance, format!("{}", 1000 + MAX_INSTANCES as u64 + 4));
    }

    #[test]
    fn a_history_from_before_instances_reads_its_logs_again_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-visits-instances-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("output_log_2026-10-18_20-17-45.txt");
        let text = format!("2026.10.18 20:23:20 Debug      -  [Behaviour] Joining {A}:7~friends(usr_x)
");
        std::fs::write(&log, &text).unwrap();
        // Read up to its end by a version that kept no instances.
        let old = format!(r#"{{"worlds":{{"{A}":{{"name":"A","visits":[1]}}}},"logs":{{"output_log_2026-10-18_20-17-45.txt":{}}}}}"#, text.len());
        let mut h: History = serde_json::from_str(&old).unwrap();
        assert!(h.read_logs(&dir));
        assert_eq!(h.instances.len(), 1);
        assert_eq!(h.instances[0].location(), format!("{A}:7~friends(usr_x)"));
        assert_eq!(h.worlds[A].visits.len(), 2, "the earlier visit and the log's, each once");
        assert!(!h.read_logs(&dir), "read once");
        std::fs::remove_dir_all(dir).ok();
    }

    /// What 0.3.9-dev.46 and dev.47 kept (whose each visit is, an instance once for each account) is read whole: every instance is
    /// listed, with and without an account, each once, its last join.
    #[test]
    fn a_history_that_kept_accounts_is_read_with_every_instance_once() {
        let path = std::env::temp_dir().join(format!("orbiters-visits-dev47-{}.json", uuid::Uuid::new_v4()));
        let row = |instance: &str, at: u64, account: Option<&str>| match account {
            Some(account) => format!(r#"{{"world_id":"{A}","instance":"{instance}","at":{at},"account":"{account}"}}"#),
            None => format!(r#"{{"world_id":"{A}","instance":"{instance}","at":{at}}}"#),
        };
        let rows = [row("1~private(usr_x)", 10, None), row("2~friends(usr_x)", 20, Some("usr_x")), row("3~region(eu)", 30, Some("usr_y")), row("2~friends(usr_x)", 40, Some("usr_y"))].join(",");
        std::fs::write(&path, format!(r#"{{"worlds":{{"{A}":{{"name":"A","visits":[10,20,30,40],"by":{{"usr_x":[20]}}}}}},"logs":{{"x":9}},"last":null,"instances":[{rows}],"instances_read":true,"accounts_read":true,"accounts":{{"x":"usr_x"}}}}"#)).unwrap();
        let h = History::load(&path);
        assert_eq!(h.instances.iter().map(|v| (v.instance.as_str(), v.at)).collect::<Vec<_>>(), [("1~private(usr_x)", 10), ("3~region(eu)", 30), ("2~friends(usr_x)", 40)]);
        assert_eq!(h.worlds[A].visits, [10, 20, 30, 40]);
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&*path.file_name().unwrap().to_string_lossy())).count(), 1, "nothing of it is damaged");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_newest_log_is_read_once_beside_the_follower() {
        let dir = std::env::temp_dir().join(format!("orbiters-visits-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let name = "output_log_2026-10-18_20-17-45.txt";
        let first =
            format!("2026.10.18 20:23:20 Debug      -  [Behaviour] Joining {A}:1\n2026.10.18 20:23:20 Debug      -  [Behaviour] Joining or Creating Room: A\n");
        std::fs::write(dir.join(name), &first).unwrap();
        let mut h = History::default();
        // The follower is at the end of what is there: the visits are read up to it.
        assert!(h.read_logs_following(&dir, Some((name, first.len() as u64))));
        assert_eq!(h.worlds[A].name.as_deref(), Some("A"));
        // What it reads next is taken from it; the history does not read those bytes itself.
        let more = format!("2026.10.18 21:00:00 Debug      -  [Behaviour] Joining {B}:2\n");
        std::fs::write(dir.join(name), format!("{first}{more}")).unwrap();
        let to = (first.len() + more.len()) as u64;
        let events = vec![crate::vrchat_log::parse_line(more.trim_end()).unwrap()];
        assert!(!h.follow(name, 3, to, &events), "not where the history is");
        assert!(h.follow(name, first.len() as u64, to, &events));
        assert_eq!(h.worlds[B].visits.len(), 1);
        assert!(!h.read_logs_following(&dir, Some((name, to))), "nothing left to read");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_history_that_does_not_fit_keeps_what_does_and_the_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-visits-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("visited-worlds.json");
        std::fs::write(&path, format!("\u{feff}{{\"worlds\":{{\"{A}\":{{\"name\":\"A\",\"visits\":[5]}},\"{B}\":{{\"name\":7,\"visits\":[\"x\"]}}}}}}"))
            .unwrap();
        let h = History::load(&path);
        assert_eq!(h.worlds[A].visits, vec![5]);
        assert!(!h.worlds.contains_key(B));
        let kept = std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("visited-worlds.json.bad-"));
        assert!(kept);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn worlds_kept_are_bounded() {
        let mut h = History::default();
        for i in 0..MAX_WORLDS + 10 {
            assert!(h.record(&format!("wrld_{i:08x}-0000-4000-8000-000000000000"), 1000 + i as u64));
        }
        assert_eq!(h.worlds.len(), MAX_WORLDS);
        assert!(!h.worlds.contains_key("wrld_00000000-0000-4000-8000-000000000000"), "the world visited longest ago went first");
    }

    #[test]
    fn vrcx0_screenshot_description_metadata_is_read() {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcx0-shot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRChat_2026-12-01_20-00-00.000_1920x1080.png");
        let chunk = |kind: &[u8; 4], data: &[u8]| -> Vec<u8> {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0u8; 4]);
            out
        };
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = 1920u32.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&1080u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        png.extend(chunk(b"IHDR", &ihdr));
        let desc = format!(
            r#"{{"application":"VRCX-0","version":1,"world":{{"id":"{A}","name":"Glass Observatory","instanceId":"{A}:42~region(eu)"}},"players":[{{"displayName":"Nova","id":"usr_00000000-0000-4000-8000-000000000001"}}]}}"#
        );
        let mut itxt = b"Description\0\0\0\0\0".to_vec();
        itxt.extend_from_slice(desc.as_bytes());
        png.extend(chunk(b"iTXt", &itxt));
        png.extend(chunk(b"IEND", &[]));
        std::fs::write(&path, &png).unwrap();

        let info = read_shot(&path).unwrap();
        assert_eq!(info.world_id.as_deref(), Some(A));
        assert_eq!(info.world_name.as_deref(), Some("Glass Observatory"));
        assert_eq!(info.instance.as_deref(), Some("42~region(eu)"));
        assert_eq!(shot_players(&path), vec![("usr_00000000-0000-4000-8000-000000000001".to_string(), "Nova".to_string())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
