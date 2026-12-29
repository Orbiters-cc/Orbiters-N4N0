//! Social (batch 1201 D, Enzo: "In Orbiters N4N0 desktop, the N4N0 tab will be replaced by a new tab 'Social' where the
//! user will be able to chat with people … all the requests, invites and boops will appear in the chat history"; "Being
//! able to see the instances history on everyone in the room or any friend").
//!
//! What passed between the person and each friend, and where people were, kept on this computer for each VRChat account
//! (`orbiters_core::social`): looked at each time the state the friends list is part of is published
//! ([`Controller::social_observe`], from [`Controller::publish`]), as the friend alerts are. Nothing more is asked of VRChat
//! for it. What the person sends goes through the friends list's own sends (`launcher.rs`), which write it here once VRChat
//! took it ([`Controller::social_sent`]). Instance history includes this account's synchronized records and local
//! recorder logs ([`Command::History`]). Messages are excluded from the history exchange.

use super::Controller;
use crate::state::Snapshot;
use orbiters_core::launcher::Source;
use orbiters_core::locks::*;
use orbiters_core::social::{self, Entry, Kind, Log, Read, SeenVideo, Way};
use std::time::{Duration, Instant};

/// The entries of one conversation the state carries (the newest); the file keeps more.
pub const THREAD_SHOWN: usize = 60;
/// Places alone are written at most this often (a friend moving is no reason to write the file each time).
const PLACES_EVERY: Duration = Duration::from_secs(60);
/// What the live list showed is written to the account's history at most this often unless much waits.
const PRESENCE_FLUSH_EVERY: Duration = Duration::from_secs(30);

/// A press of the Social tab or of its window in the overlay (defined beside the link that carries it: `layers`).
pub use crate::ipc::SocialCommand as Command;

/// What the state carries of it, defined below the service (`layers`), the same here.
pub use crate::parts::social::{History, Status};

/// Active presence heatmap selection for one UI surface (keyed by request id, account, friend, and period).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PresenceSubscription {
    req_id: u64,
    account: String,
    person: String,
    period: orbiters_core::presence_history::Period,
}

#[derive(Default)]
pub(super) struct Runtime {
    /// The log of the account observed last.
    pub(super) log: Option<Log>,
    /// The friend alert written last (its number).
    alert: Option<u64>,
    /// Places changed since the file was written, and when it was.
    places_dirty: bool,
    written: Option<Instant>,
    /// The history asked last (its number): an older answer is dropped.
    asked: u64,
    /// When Orbiters was last asked whether it takes reports of messages from this member.
    reports_checked: Option<Instant>,
    /// Changes made to the held log (never reset), and the newest of them on disk: what is acknowledged to Orbiters, or
    /// shown as kept, is only what was written (review 1204 #5).
    rev: u64,
    saved: u64,
    /// Dedicated background writer of the account's history (no SQLite I/O under `self.social`).
    presence_writer: Option<PresenceWriter>,
    /// Tests: two controllers of one account write one file; this one's own notes are not wanted there.
    #[cfg(test)]
    pub(super) quiet: bool,
    /// The heatmaps' reader thread, kept with the account's history open.
    presence_reader: Option<PresenceReader>,
    /// The recorders' passes into the history, and the account they were last asked for.
    history_mirror: Option<HistoryMirror>,
    mirror_asked: Option<String>,
    /// What changed in the friends list, for the other tools' databases (`friend_journal`), and the list looked at last.
    journal: orbiters_core::friend_journal::Observer,
    journal_saw: Option<(orbiters_core::slice::Slice<orbiters_core::launcher::LauncherState>, Instant)>,
    /// Monotonic id for presence heatmap requests across all surfaces (bumped on every request, hit or miss).
    presence_asked: u64,
    /// Independent active subscription per surface (Desktop modal vs Overlay Social sheet).
    presence_subs: std::collections::HashMap<crate::ipc::PresenceSurface, PresenceSubscription>,
}

enum PresenceWriterMsg {
    Observe {
        account: String,
        now_ts: i64,
        friends: Vec<(String, bool)>,
        owner_observable: bool,
        owner_online: bool,
    },
    Terminate {
        now_ts: i64,
    },
    Flush {
        ack: std::sync::mpsc::SyncSender<()>,
    },
    Shutdown,
}

/// Dedicated background writer of the account's history (`orbiters_core::history_store`): what the live list shows,
/// written at most every `flush_every` (or past a number of rows), on one connection kept open, with a heartbeat that
/// carries open stretches while nothing new is published, and a clean flush on drop.
struct PresenceWriter {
    tx: std::sync::mpsc::Sender<PresenceWriterMsg>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl PresenceWriter {
    fn start(flush_every: Duration, wall_heartbeat: bool) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<PresenceWriterMsg>();
        let join = std::thread::Builder::new()
            .name("presence-writer".into())
            .spawn(move || presence_writer_loop(rx, flush_every, wall_heartbeat))
            .ok();
        Self { tx, join }
    }

    fn send(&self, msg: PresenceWriterMsg) {
        let _ = self.tx.send(msg);
    }
}

impl Drop for PresenceWriter {
    fn drop(&mut self) {
        let _ = self.tx.send(PresenceWriterMsg::Shutdown);
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

/// Changes past which the writer does not wait for its timer.
const PRESENCE_FLUSH_ROWS: usize = 64;

fn presence_writer_loop(rx: std::sync::mpsc::Receiver<PresenceWriterMsg>, flush_every: Duration, wall_heartbeat: bool) {
    use orbiters_core::history_store::{LiveRecorder, Writer};
    use std::sync::mpsc::RecvTimeoutError;

    let mut recorder = LiveRecorder::default();
    let mut out = Writer::default();
    let mut dirty_since: Option<Instant> = None;

    loop {
        let msg = if let Some(since) = dirty_since {
            match rx.recv_timeout(flush_every.saturating_sub(since.elapsed())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => {
                    out.flush();
                    dirty_since = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => None,
            }
        } else if wall_heartbeat && recorder.is_active() {
            match rx.recv_timeout(flush_every) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(batch) = recorder.heartbeat(now()) {
                        out.pending.add(batch);
                        out.flush();
                    } else if !recorder.is_active() {
                        // Silent for too long (a sleep): it ended at the last look.
                        out.end_run();
                        out.flush();
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => None,
            }
        } else {
            rx.recv().ok()
        };

        match msg {
            Some(PresenceWriterMsg::Observe { account, now_ts, friends, owner_observable, owner_online }) => {
                if recorder.account().is_some_and(|a| a != account) {
                    recorder.terminate();
                    out.end_run();
                }
                out.switch(&account);
                let batch = recorder.observe(&account, now_ts, &friends, owner_observable, owner_online);
                out.pending.add(batch);
                dirty_since.get_or_insert_with(Instant::now);
                if out.pending.len() >= PRESENCE_FLUSH_ROWS || dirty_since.is_some_and(|t| t.elapsed() >= flush_every) {
                    out.flush();
                    dirty_since = None;
                }
            }
            Some(PresenceWriterMsg::Terminate { .. }) => {
                // Said at every publish while the list is not live: only the first has anything to end.
                if recorder.is_active() {
                    out.end_run();
                }
                recorder.terminate();
                out.flush();
                dirty_since = None;
            }
            Some(PresenceWriterMsg::Flush { ack }) => {
                out.flush();
                dirty_since = None;
                let _ = ack.send(());
            }
            Some(PresenceWriterMsg::Shutdown) | None => {
                recorder.terminate();
                out.end_run();
                out.flush();
                break;
            }
        }
    }
}

/// A heatmap asked by a surface, for the reader.
struct PresenceAsk {
    surface: crate::ipc::PresenceSurface,
    asked: u64,
    account: String,
    person: String,
    period: orbiters_core::presence_history::Period,
    now_ts: i64,
    friend_online: bool,
    owner_online: bool,
    /// Who publishes the answer. An ask without a person only opens the account's history ahead of the first heatmap.
    ctl: std::sync::Weak<super::Controller>,
}

impl PresenceAsk {
    /// Opens `account`'s history on the reader's thread, so the first heatmap asked is as quick as the next.
    fn warm(account: &str) -> Self {
        Self {
            surface: crate::ipc::PresenceSurface::default(),
            asked: 0,
            account: account.to_string(),
            person: String::new(),
            period: orbiters_core::presence_history::Period::default(),
            now_ts: now(),
            friend_online: false,
            owner_online: false,
            ctl: std::sync::Weak::new(),
        }
    }
}

/// The heatmaps' reader (batch 1214): one thread kept for the app's life with the account's history open, so that a
/// heatmap is a few indexed reads and an aggregation (milliseconds), published as soon as it is ready: no thread started
/// per press, no wait for the writer, no "loading" state. Each surface's newest ask wins (older ones are skipped).
struct PresenceReader {
    tx: std::sync::mpsc::Sender<PresenceAsk>,
}

impl PresenceReader {
    fn start() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<PresenceAsk>();
        let _ = std::thread::Builder::new().name("presence-reader".into()).spawn(move || presence_reader_loop(rx));
        Self { tx }
    }
}

/// Whether an account's recorders still wait for their first pass. Only "no pass needed" is remembered (for a
/// minute): while a pass is due every heatmap asks again, so the first one after the pass reads the store.
#[derive(Default)]
struct FirstPass {
    done: Option<(String, Instant)>,
}

impl FirstPass {
    fn waiting(&mut self, account: &str, now: Instant, check: impl FnOnce() -> bool) -> bool {
        if self.done.as_ref().is_some_and(|(a, at)| a == account && now.duration_since(*at) < Duration::from_secs(60)) {
            return false;
        }
        let waiting = check();
        self.done = (!waiting).then(|| (account.to_string(), now));
        waiting
    }
}

fn presence_reader_loop(rx: std::sync::mpsc::Receiver<PresenceAsk>) {
    use orbiters_core::history_store;
    use orbiters_core::presence_history as ph;
    let mut reader: Option<history_store::Reader> = None;
    let mut first_pass = FirstPass::default();
    while let Ok(first) = rx.recv() {
        // The newest ask of each surface (a quick run of presses keeps only its last).
        let mut asks = vec![first];
        while let Ok(more) = rx.try_recv() {
            // A warming ask never stands in for a heatmap's, nor one for it.
            asks.retain(|a| a.person.is_empty() != more.person.is_empty() || a.surface != more.surface);
            asks.push(more);
        }
        for ask in asks {
            let t0 = Instant::now();
            let cold = reader.as_ref().is_none_or(|r| r.account() != ask.account);
            if cold {
                // Opening creates the file and takes in the legacy presence store once (on this thread, not the UI's).
                drop(history_store::open_account(&ask.account));
                reader = history_store::Reader::open(&history_store::file(&ask.account), &ask.account);
            }
            if ask.person.is_empty() {
                // Warming: the lists the heatmaps share, and the time zone's table, read now.
                if reader.as_mut().is_some_and(|r| r.refresh().is_err()) {
                    orbiters_core::log_warn!("presence: the history could not be read ahead"); // i18n: not shown (the log)
                }
                drop(ph::local_offsets(ask.now_ts));
                orbiters_core::log_info!("presence: history opened ahead in {ms:.1} ms", ms = t0.elapsed().as_secs_f64() * 1000.0); // i18n: not shown (the log)
                continue;
            }
            let Some(ctl) = ask.ctl.upgrade() else { continue };
            let waiting = first_pass.waiting(&ask.account, Instant::now(), || {
                reader.as_ref().is_some_and(|r| history_store::needs_a_pass(r.conn(), &ask.account))
            });
            let stored = reader.as_mut().and_then(|r| r.raw(&ask.person, ask.now_ts).ok()).unwrap_or_default();
            let read_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let raw = if waiting {
                // Until the recorders' first pass (a minute after the app starts, or now): read them where they are, as
                // before the store, with what the store holds.
                ctl.history_mirror(&ask.account, true);
                ctl.presence_publish_if_active(
                    ask.surface,
                    ask.asked,
                    &ask.account,
                    &ask.person,
                    ask.period,
                    ph::PresenceHeatmap { person: ask.person.clone(), period: ask.period, loading: true, ..Default::default() },
                    Vec::new(),
                );
                // A recorder already imported is in the store: never read where it is.
                let imported = |s| reader.as_ref().is_some_and(|r| orbiters_core::history_import::imported(r.conn(), s).is_some());
                let skip = ph::Sources { n4n0: false, vrcx: imported(history_store::Source::Vrcx), vrcx0: imported(history_store::Source::Vrcx0), vrcnext: imported(history_store::Source::Vrcnext), others: u32::from(imported(history_store::Source::Vrcx0Nanashi)) << history_store::Source::Vrcx0Nanashi as u32 };
                let live = ph::load_raw_presence_but(&ask.account, &ask.person, ask.now_ts, ask.friend_online, ask.owner_online, skip);
                history_store::merge_raw(stored, live)
            } else {
                stored
            };
            let t1 = Instant::now();
            let hm = ph::aggregate(&ask.person, &raw, ask.period, ask.now_ts);
            // The six buttons share one read and one snapshot. Switching on
            // the sheet then needs neither another read nor an IPC round trip.
            let others = if ask.surface == crate::ipc::PresenceSurface::Overlay {
                ph::Period::ALL.into_iter().filter(|p| *p != ask.period)
                    .map(|p| ph::aggregate(&ask.person, &raw, p, ask.now_ts)).collect()
            } else {
                Vec::new()
            };
            let sum_ms = t1.elapsed().as_secs_f64() * 1000.0;
            ctl.presence_publish_if_active(ask.surface, ask.asked, &ask.account, &ask.person, ask.period, hm, others);
            orbiters_core::log_info!(
                "presence: {period:?} ready in {total:.1} ms (store {read_ms:.1} ms{cold}, sums {sum_ms:.1} ms, {n} sessions{fallback})", // i18n: not shown (the log)
                period = ask.period,
                total = t0.elapsed().as_secs_f64() * 1000.0,
                read_ms = read_ms,
                cold = if cold { ", opened" } else { "" }, // i18n: not shown (the log)
                sum_ms = sum_ms,
                n = raw.friend_sessions.len(),
                fallback = if waiting { ", recorders read in place" } else { "" }, // i18n: not shown (the log)
            );
        }
    }
}

/// The recorders' passes into the store: one thread, the account's databases read when they changed, at most every
/// [`MIRROR_EVERY`], at low priority (it never takes time from VRChat). Until the history is imported (Home's cards),
/// this keeps the store as complete as the recorders.
const MIRROR_EVERY: Duration = Duration::from_secs(3600);
/// The first pass waits this long after the app starts, unless a heatmap needs it.
const MIRROR_FIRST_AFTER: Duration = Duration::from_secs(45);

/// VRChat's logs are read on this often (N4N0's own recording, [`orbiters_core::history_live`]): what a log says is in the
/// history a minute later at most, read from where it was (a few kilobytes a minute).
const LOGS_EVERY: Duration = Duration::from_secs(60);
/// The first read of the logs waits this long after the app starts (it takes in the logs of the times N4N0 was not running).
const LOGS_FIRST_AFTER: Duration = Duration::from_secs(20);

/// The own avatar changes (OSC `/avatar/change`) not kept yet, each with the log VRChat was writing then (Astra W2: given
/// to that log's account at the next read of the logs, never to the account on show then).
static WORN: std::sync::Mutex<Vec<orbiters_core::history_live::Worn>> = std::sync::Mutex::new(Vec::new());

/// The own avatar changed to `id` at `at` (Unix seconds) while VRChat wrote the log `log` (its file name): kept in that log's
/// account's history with how long it was worn, at the next read of the logs.
pub(crate) fn worn_now(id: &str, at: i64, log: Option<&std::path::Path>) {
    let Some(log) = log.and_then(|l| l.file_name()).map(|n| n.to_string_lossy().into_owned()) else { return };
    let mut worn = WORN.locked();
    if worn.len() < 1000 {
        worn.push(orbiters_core::history_live::Worn { log, avatar: id.to_string(), at });
    }
}

enum MirrorAsk {
    /// The account's pass: at once, or on its schedule.
    Pass(String, bool),
    /// Friends' places N4N0 saw for the account (the new ones).
    Places,
    /// What changed among friends waits in the [`Journal`].
    Friends,
}

/// The account's history held open by the mirror's thread.
/// How long the last write before a quit waits for another writer of the history.
const QUIT_WAITS: Duration = Duration::from_secs(1);

type Held = Option<(String, orbiters_core::history_store::Store)>;

fn hold_history<'a>(held: &'a mut Held, account: &str) -> Option<&'a mut orbiters_core::history_store::Store> {
    if held.as_ref().is_none_or(|(h, _)| h != account) {
        *held = orbiters_core::history_store::open_account(account).ok().map(|c| (account.to_string(), c));
    }
    held.as_mut().map(|(_, c)| c)
}

/// The most of friends' places kept waiting for an account whose history would not take them (the oldest go first).
const PLACES_WAITING_MOST: usize = 5000;

/// Friends' places not written yet: a write the history refused (production 12-14, issues cycle 3: "friends' places not
/// kept", a busy database most likely) keeps its batch, written first at the next pass (the next batch, or the next read of
/// VRChat's logs a minute later). The failure is said once until a write works again.
#[derive(Default)]
struct Places {
    waiting: std::collections::BTreeMap<String, Vec<(String, social::Visit)>>,
    failing: bool,
    /// Refusals in a row ([`REFUSALS_TOLD`]).
    refusals: u32,
    loaded: std::collections::HashSet<String>,
    oldest: Option<Instant>,
}

impl Places {
    fn path(dir: &std::path::Path, account: &str) -> std::path::PathBuf {
        orbiters_core::history_store::file_in(dir, account).with_extension("places.json")
    }

    fn enqueue(&mut self, dir: &std::path::Path, account: &str, fresh: Vec<(String, social::Visit)>) -> bool {
        if self.loaded.insert(account.to_owned()) {
            let path = Self::path(dir, account);
            if let Ok(bytes) = std::fs::read(&path) {
                match serde_json::from_slice(&bytes) {
                    Ok(old) => { self.waiting.insert(account.to_owned(), old); }
                    Err(_) => { let _ = orbiters_core::keep_aside(&path); }
                }
            }
        }
        if fresh.is_empty() && !self.waiting.contains_key(account) { return false; }
        self.oldest.get_or_insert_with(Instant::now);
        self.append(account, fresh);
        true
    }

    fn checkpoint(&self, dir: &std::path::Path) -> std::io::Result<()> {
        for (account, list) in &self.waiting {
            let path = Self::path(dir, account);
            if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
            orbiters_core::write_atomic_private(&path, &serde_json::to_vec(list)?)?;
        }
        Ok(())
    }

    /// Keep the queue available to quit and to new observations during the SQLite wait.
    fn flush(queue: &std::sync::Mutex<Self>, dir: &std::path::Path, held: &mut Held) {
        let pending = {
            let q = queue.locked();
            if !q.any() { return; }
            q.waiting.clone()
        };
        let mut refused = None;
        let mut put = put_places(held);
        for (account, written) in pending {
            if let Err(e) = put(&account, &written) {
                refused.get_or_insert(e);
                continue;
            }
            let mut q = queue.locked();
            if let Some(list) = q.waiting.get_mut(&account) {
                if list.starts_with(&written) {
                    list.drain(..written.len());
                } else {
                    list.retain(|v| !written.contains(v));
                }
                if list.is_empty() {
                    q.waiting.remove(&account);
                    let _ = std::fs::remove_file(Self::path(dir, &account));
                }
            }
        }
        let mut q = queue.locked();
        q.outcome(refused);
        if !q.any() { q.oldest = None; }
    }

    /// `visits` seen for `account`, written with those still waiting.
    #[cfg(test)]
    fn keep(&mut self, account: &str, visits: Vec<(String, social::Visit)>, put: &mut dyn FnMut(&str, &[(String, social::Visit)]) -> Result<(), PlacesNotKept>) {
        self.append(account, visits);
        self.write(put);
    }

    fn append(&mut self, account: &str, visits: Vec<(String, social::Visit)>) {
        let list = self.waiting.entry(account.to_string()).or_default();
        list.extend(visits);
        let over = list.len().saturating_sub(PLACES_WAITING_MOST);
        list.drain(..over);
    }

    /// Writes what waits, each account's in one go; what is refused waits on.
    #[cfg(test)]
    fn write(&mut self, put: &mut dyn FnMut(&str, &[(String, social::Visit)]) -> Result<(), PlacesNotKept>) {
        let mut refused = None;
        self.waiting.retain(|account, list| match put(account, list) {
            Ok(()) => false,
            Err(e) => {
                refused.get_or_insert(e);
                true
            }
        });
        self.outcome(refused);
    }

    fn outcome(&mut self, refused: Option<PlacesNotKept>) {
        match refused {
            Some(e) => {
                self.failing = true;
                self.refusals += 1;
                if self.refusals != 1 && self.refusals != REFUSALS_TOLD {
                    return;
                }
                let waiting = self.waiting.values().map(Vec::len).sum::<usize>();
                let age = self.oldest.map_or(0, |t| t.elapsed().as_millis());
                if self.refusals == 1 {
                    orbiters_core::log_info!("history: friends' places wait for the next write: {e}; {waiting} waiting for {age} ms", e = e, waiting = waiting, age = age); // i18n: not shown (the log)
                } else {
                    orbiters_core::log_warn!("history: friends' places not kept: {e}; {waiting} waiting for {age} ms", e = e, waiting = waiting, age = age); // i18n: not shown (the log)
                }
            }
            None if self.failing => {
                self.failing = false;
                self.refusals = 0;
                orbiters_core::log_info!("history: friends' places kept again"); // i18n: not shown (the log)
            }
            _ => {}
        }
    }

    fn any(&self) -> bool {
        !self.waiting.is_empty()
    }
}

/// How many refusals in a row are a fault to report: a busy history's rows wait and are written with the next ones, so one refusal alone
/// loses nothing (production 12-29: "DatabaseBusy after 8808 ms; 1 waiting").
const REFUSALS_TOLD: u32 = 3;

/// Why the history did not take friends' places, in plain words only (the database's kind and code, [`Plain`]).
///
/// [`Plain`]: orbiters_core::app_log::Plain
#[derive(Debug)]
struct PlacesNotKept(String);

impl std::fmt::Display for PlacesNotKept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl orbiters_core::app_log::Plain for PlacesNotKept {
    fn plain(&self) -> String {
        self.0.clone()
    }
}

/// [`Places`]' writer on the account's history held open by the mirror's thread.
fn put_places(held: &mut Held) -> impl FnMut(&str, &[(String, social::Visit)]) -> Result<(), PlacesNotKept> + '_ {
    move |account: &str, visits: &[(String, social::Visit)]| {
        let conn = hold_history(held, account).ok_or_else(|| PlacesNotKept("the account's history could not be opened".into()))?; // i18n: not shown (the log)
        let started = Instant::now();
        orbiters_core::history_live::put_places(conn, visits).map_err(|e| PlacesNotKept(format!("{} after {} ms", orbiters_core::app_log::Plain::plain(&e), started.elapsed().as_millis()))) // i18n: not shown (diagnostics only)
    }
}

/// The friends' changes on their way into their account's history, for the other tools' databases: what a busy database refused is written
/// with the next ones, and what is still here when the app quits, then ([`Controller::checkpoint_places`]).
#[derive(Default)]
struct Journal {
    waiting: std::collections::BTreeMap<String, Vec<orbiters_core::friend_journal::Event>>,
    /// Whether a tool here takes them.
    tool_on: bool,
    failing: bool,
    /// Refusals in a row ([`REFUSALS_TOLD`]).
    refusals: u32,
}

impl Journal {
    fn add(&mut self, account: &str, mut events: Vec<orbiters_core::friend_journal::Event>, tool_on: bool) {
        self.tool_on = tool_on;
        let waiting = self.waiting.entry(account.to_string()).or_default();
        waiting.append(&mut events);
        let over = waiting.len().saturating_sub(PLACES_WAITING_MOST);
        waiting.drain(..over);
    }

    /// What still waits, at a quit: another writer of the history is waited for a second, not the eight of every other write.
    fn write_last(queue: &std::sync::Mutex<Self>) {
        let accounts: Vec<String> = queue.locked().waiting.keys().cloned().collect();
        for account in accounts {
            let mut held = orbiters_core::history_store::open_account_within(&account, QUIT_WAITS).ok().map(|c| (account.clone(), c));
            if held.is_some() {
                Self::write_of(queue, &mut held, Some(&account));
            }
        }
    }

    fn write(queue: &std::sync::Mutex<Self>, held: &mut Held) {
        Self::write_of(queue, held, None);
    }

    /// Writes what waits (of one account, or of all). Nobody who adds to it waits for the database; a row leaves the queue once it is in, and one written twice (the quit
    /// beside the mirror's thread) is there once.
    fn write_of(queue: &std::sync::Mutex<Self>, held: &mut Held, only: Option<&str>) {
        use orbiters_core::friend_journal as journal;
        let (all, tool_on) = {
            let q = queue.locked();
            (q.waiting.clone(), q.tool_on)
        };
        for (account, events) in all.into_iter().filter(|(a, _)| only.is_none_or(|o| o == a)) {
            let Some(conn) = hold_history(held, &account) else { continue };
            let kept = if journal::wanted(conn, tool_on) { journal::keep(conn, &events, super::unix_ms() as i64).map(drop) } else { Ok(()) };
            let mut q = queue.locked();
            match kept {
                Ok(()) => {
                    q.failing = false;
                    q.refusals = 0;
                    if let Some(waiting) = q.waiting.get_mut(&account) {
                        waiting.retain(|e| !events.contains(e));
                    }
                    q.waiting.retain(|_, w| !w.is_empty());
                }
                Err(e) => {
                    q.failing = true;
                    q.refusals += 1;
                    if q.refusals == 1 {
                        orbiters_core::log_info!("history: friends' changes wait for the next write: {e}", e = e); // i18n: not shown (the log)
                    } else if q.refusals == REFUSALS_TOLD {
                        orbiters_core::log_warn!("history: friends' changes not kept yet: {e}", e = e); // i18n: not shown (the log)
                    }
                }
            }
        }
    }
}

struct HistoryMirror {
    pending: std::sync::Arc<std::sync::Mutex<Places>>,
    journal: std::sync::Arc<std::sync::Mutex<Journal>>,
    tx: std::sync::mpsc::Sender<MirrorAsk>,
}

impl HistoryMirror {
    fn start() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<MirrorAsk>();
        let pending = std::sync::Arc::new(std::sync::Mutex::new(Places::default()));
        let places = pending.clone();
        let journal = std::sync::Arc::new(std::sync::Mutex::new(Journal::default()));
        let friends = journal.clone();
        let _ = std::thread::Builder::new().name("history-mirror".into()).spawn(move || {
            lower_priority();
            let mut account: Option<String> = None;
            let mut due = Instant::now() + MIRROR_FIRST_AFTER;
            let mut logs_due = Instant::now() + LOGS_FIRST_AFTER;
            let mut held: Held = None;
            let dir = orbiters_core::paths::config_dir();
            // Avatar changes of logs that named no account yet, kept for a later read.
            let mut waiting: Vec<orbiters_core::history_live::Worn> = Vec::new();
            let stop = std::sync::atomic::AtomicBool::new(false);
            loop {
                match rx.recv_timeout(due.min(logs_due).saturating_duration_since(Instant::now())) {
                    Ok(MirrorAsk::Pass(a, now_please)) => {
                        let changed = account.as_deref() != Some(a.as_str());
                        account = Some(a);
                        if now_please {
                            due = Instant::now();
                        } else if changed {
                            due = due.min(Instant::now() + MIRROR_FIRST_AFTER);
                        }
                    }
                    Ok(MirrorAsk::Places) => Places::flush(&places, &dir, &mut held),
                    Ok(MirrorAsk::Friends) => Journal::write(&friends, &mut held),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
                if due.min(logs_due) > Instant::now() {
                    continue;
                }
                let Some(a) = account.clone() else {
                    due = Instant::now() + MIRROR_EVERY;
                    logs_due = Instant::now() + LOGS_EVERY;
                    continue;
                };
                if Instant::now() >= logs_due {
                    logs_due = Instant::now() + LOGS_EVERY;
                    // Places a write refused earlier: written now.
                    Places::flush(&places, &dir, &mut held);
                    Journal::write(&friends, &mut held);
                    waiting.append(&mut WORN.locked());
                    #[cfg(target_os = "macos")]
                    let logs = Some(super::mac_game::personal_logs());
                    #[cfg(not(target_os = "macos"))]
                    let logs = orbiters_core::paths::vrchat_log_dir();
                    if let (Some(conn), Some(dir)) = (hold_history(&mut held, &a), logs) {
                        #[cfg(target_os = "macos")]
                        let f = orbiters_core::history_live::follow_files(conn, &a, dir, now(), &mut waiting, &stop);
                        #[cfg(not(target_os = "macos"))]
                        let f = orbiters_core::history_live::follow_logs(conn, &a, &dir, now(), &mut waiting, &stop);
                        if f.rows > 0 {
                            orbiters_core::log_info!(
                                "history: VRChat's logs read on: {logs} logs, {kb} KB, {rows} rows, {ms} ms", // i18n: not shown (the log)
                                logs = f.logs,
                                kb = f.bytes / 1024,
                                rows = f.rows,
                                ms = f.millis,
                            );
                        }
                    }
                }
                if Instant::now() < due {
                    continue;
                }
                // Asks that came meanwhile are covered by this pass.
                while let Ok(ask) = rx.try_recv() {
                    match ask {
                        MirrorAsk::Pass(b, _) => account = Some(b),
                        MirrorAsk::Places => Places::flush(&places, &dir, &mut held),
                        MirrorAsk::Friends => Journal::write(&friends, &mut held),
                    }
                }
                due = Instant::now() + MIRROR_EVERY;
                let Some(a) = account.clone() else { continue };
                let Some(conn) = hold_history(&mut held, &a) else { continue };
                for r in orbiters_core::history_store::mirror_account(conn, &a, now()) {
                    orbiters_core::log_info!(
                        "history: {src} pass {what}: {rows} rows written, {people} people, {ms} ms{copied}", // i18n: not shown (the log)
                        src = r.source.key(),
                        what = r.skipped.unwrap_or("done"), // i18n: not shown (the log)
                        rows = r.rows,
                        people = r.people,
                        ms = r.millis,
                        copied = if r.copied { ", from a copy (its app held it)" } else { "" }, // i18n: not shown (the log)
                    );
                }
            }
        });
        Self { tx, pending, journal }
    }

    fn queue(&self, account: &str, visits: Vec<(String, social::Visit)>) {
        if self.pending.locked().enqueue(&orbiters_core::paths::config_dir(), account, visits) {
            let _ = self.tx.send(MirrorAsk::Places);
        }
    }
}

impl Controller {
    /// The app quits: what the mirror's thread has not written yet is kept.
    pub(crate) fn checkpoint_places(&self) {
        let queues = self.social.locked().history_mirror.as_ref().map(|mirror| (mirror.pending.clone(), mirror.journal.clone()));
        if let Some((queue, journal)) = queues {
            if let Err(e) = queue.locked().checkpoint(&orbiters_core::paths::config_dir()) {
                log_warn!("history: pending visits could not be saved: {e}", e = e);
            }
            Journal::write_last(&journal);
        }
    }
}

/// This thread below normal priority (a pass reads hundreds of megabytes of another app's database).
pub(crate) fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: the calling thread's own pseudo handle.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// One writer of Social files at a time, each writing the newest state held: an older copy never replaces a newer one, and
/// two writers never share the temporary file (review 1204 #5).
static DISK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The log of `account` held in `rt`: read first when another account's is held (what is read is what is on disk).
fn hold<'a>(rt: &'a mut Runtime, path: &std::path::Path, account: &str) -> &'a mut Log {
    if rt.log.as_ref().is_none_or(|l| l.account != account) {
        rt.log = Some(social::load(path, account));
        rt.places_dirty = false;
        rt.written = None;
        rt.saved = rt.rev;
    }
    rt.log.get_or_insert_with(|| Log::new(account))
}

/// How often the app asks again whether reporting is open to the member.
const REPORTS_EVERY: Duration = Duration::from_secs(600);

/// What goes to `POST /n4n0/message-reports` for `r` (contracts `Docs/n4n0-message-reports.md`): exactly what the person
/// confirmed, the surrounding messages only when included.
pub fn report_body(r: &crate::parts::social::MessageReport) -> serde_json::Value {
    use crate::parts::social::{Party, ReportKind};
    let iso = |at: i64| {
        time::OffsetDateTime::from_unix_timestamp(at)
            .ok()
            .and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok())
            .unwrap_or_default()
    };
    let (kind, ty) = match r.kind {
        ReportKind::Invite => ("invite", "n4n0_vrchat_message"),
        ReportKind::Request => ("request", "n4n0_vrchat_message"),
        ReportKind::Boop => ("boop", "n4n0_vrchat_message"),
        ReportKind::Answer => ("answer", "n4n0_assistant_answer"),
        ReportKind::Orbiters => ("orbiters", "n4n0_orbiters_message"),
    };
    let context: Vec<serde_json::Value> = r
        .context
        .iter()
        .map(|l| serde_json::json!({ "from": match l.from { Party::Them => "them", Party::You => "you", Party::N4n0 => "n4n0" }, "text": l.text, "at": iso(l.at) }))
        .collect();
    serde_json::json!({
        "type": ty, "reason": r.reason, "good_faith": true,
        "message": { "kind": kind, "from": r.from, "text": r.text, "at": iso(r.at) },
        "context": context, "note": r.note,
    })
}

/// The VRChat account whose live list is on show: signed in here, or VRCX's / VRCNext's copy while that app follows VRChat.
pub fn account_of(s: &Snapshot) -> Option<&str> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { following: true, account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

/// Whose friends' changes are N4N0's own to record: the account signed in here, while its list follows VRChat. Never a tool's copy, whose
/// rows would go back into that tool's database, or another's.
fn journal_account(s: &Snapshot) -> Option<&str> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() && is_live_roster(s) && notes_friends(s) => Some(user_id),
        _ => None,
    }
}

/// Whether where friends are, and when, is noted on this computer: not while VRChat is used through another of the member's. That
/// one notes it, and the history's sync brings it here under its own rules; what this computer saw itself (the person's own
/// visits, who was in the room) is noted as ever.
fn notes_friends(s: &Snapshot) -> bool {
    s.vrchat_login.through.is_none()
}

/// Any VRChat account on show (live or read-only database copy), for reading local presence history.
pub(crate) fn any_account_of(s: &Snapshot) -> Option<&str> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

/// The instance the person is in now (`wrld_…:…`), while VRChat runs here and has arrived there.
pub fn own_instance(s: &Snapshot) -> Option<String> {
    let w = &s.vrchat.world;
    if !(s.vrchat.running && w.in_world) {
        return None;
    }
    let (world, instance) = (w.world_id.as_deref()?, w.instance.as_deref()?);
    orbiters_core::vrchat_launch::is_destination(world, instance).then(|| format!("{world}:{instance}"))
}

fn now() -> i64 {
    orbiters_core::launcher_seen::now()
}

/// `status` with the reports of this run kept from `was` (they are not the log's).
fn keep_reports(mut status: Status, was: &Status) -> Status {
    status.reports_open = was.reports_open;
    status.reports = was.reports.clone();
    // Orbiters messages' state is `social_messages`' (it publishes it again for another account).
    if status.account == was.account {
        status.orbiters.open = was.orbiters.open;
        status.orbiters.reachable = was.orbiters.reachable.clone();
        status.orbiters.pending = was.orbiters.pending.clone();
        status.orbiters.problem = was.orbiters.problem.clone();
        status.heatmap_desktop = was.heatmap_desktop.clone();
        status.heatmap_overlay = was.heatmap_overlay.clone();
        status.overlay_periods = was.overlay_periods.clone();
        status.play_intents = was.play_intents.clone();
    }
    status
}

/// What the state carries of `log`.
fn status_of(log: &Log, history: Option<History>) -> Status {
    let threads = log.entries.iter().map(|(p, e)| (p.clone(), e[e.len().saturating_sub(THREAD_SHOWN)..].to_vec())).collect();
    let recent = log.recent().into_iter().map(|(p, at)| (p.to_string(), at)).collect();
    let orbiters = crate::parts::social::Orbiters { muted: log.muted.clone(), ..Default::default() };
    Status { account: Some(log.account.clone()), requested: log.requested.clone(), threads, recent, names: log.names.clone(), history, orbiters, unread: log.unread(), ..Status::default() }
}

/// Looks at a published state: what came in, where friends are, who is in the room, an alert that fired. Returns whether
/// the conversations changed (the places alone do not show until a history is asked).
pub fn observe(log: &mut Log, s: &Snapshot, alert_seen: &mut Option<u64>, now: i64) -> (bool, bool) {
    observe_with(log, s, alert_seen, now, &mut Vec::new(), &mut Vec::new())
}

/// [`observe`], noting in `arrived` what came in new that has a sound (round 8: `notify_sounds`), with whom and when.
/// `fresh` gets the places seen for the first time (kept in full in the account's history too, batch 1214 step 3).
pub fn observe_with(
    log: &mut Log,
    s: &Snapshot,
    alert_seen: &mut Option<u64>,
    now: i64,
    arrived: &mut Vec<(String, super::notify_sounds::Cue, i64, Kind)>,
    fresh: &mut Vec<(String, social::Visit)>,
) -> (bool, bool) {
    let mut entries = false;
    let mut places = false;
    let room = &s.vrchat.world;
    // A different local VRChat profile can be in a room with that friend.
    let here = s.vrchat.running && room.in_world && room.arrived && room.players.contains_key(&log.account);
    entries |= log.settle_requests(|person, at| now.saturating_sub(at) < social::REQUEST_REMINDER_SECS && !(here && room.players.contains_key(person)));
    for (person, entry) in social::received(&s.launcher) {
        let sound = super::notify_sounds::cue_of(&entry.kind, entry.way).map(|cue| (person.clone(), cue, entry.at, entry.kind.clone()));
        let added = log.add(&person, entry);
        if added {
            arrived.extend(sound);
        }
        entries |= added;
    }
    for (person, visit) in notes_friends(s).then(|| social::places(&s.launcher, now)).into_iter().flatten() {
        if log.saw(&person, visit.clone()) {
            places = true;
            fresh.push((person, visit));
        }
    }
    let w = &s.vrchat.world;
    if s.vrchat.running && w.in_world && w.arrived {
        if let (Some(world), Some(instance)) = (w.world_id.as_deref(), w.instance.as_deref()) {
            let name = w.world_name.clone().unwrap_or_default();
            let account = log.account.clone();
            // What a world's player plays now, seen with everyone in the room.
            let playing = w.last_video.as_ref().map(|v| SeenVideo { at: v.at.map_or(now, |t| t as i64), url: v.url.clone(), world: name.clone(), exact: true });
            for (person, shown, visit) in social::met(&w.players, world, &name, instance, Some(&account), now) {
                if log.saw(&person, visit.clone()) {
                    places = true;
                    fresh.push((person.clone(), visit));
                }
                if let Some(video) = &playing {
                    places |= log.watched(&person, video.clone());
                }
                if s.launcher.friend(&person).is_none() {
                    entries |= log.name(&person, &shown);
                }
            }
        }
    }
    // What a flow tells (controller/flows.rs) is no line of a conversation, and plays its own sound.
    if let Some(alert) = s.friend_watch.alert.as_ref().filter(|a| !a.flow) {
        if *alert_seen != Some(alert.id) {
            *alert_seen = Some(alert.id);
            let alert_kind = Kind::Alert { text: alert.text.clone() };
            let entry = Entry { id: format!("alert-{now}-{}", alert.id), at: now, way: Way::In, kind: alert_kind.clone() };
            let added = log.add(&alert.friend, entry);
            if added {
                arrived.push((alert.friend.clone(), super::notify_sounds::Cue::Other, now, alert_kind));
            }
            entries |= added;
        }
    }
    (entries, places)
}

impl Controller {
    /// Looks at what was published (the friends list, the room, an alert): see [`observe`]. The account's file is read the
    /// first time, written when a conversation changed, and at most once a minute for places alone.
    pub(super) fn social_observe(&self, published: &Snapshot) {
        #[cfg(test)]
        if self.social.locked().quiet {
            return;
        }
        self.journal_observe(published);
        let Some(account) = account_of(published).map(str::to_string) else {
            self.presence_terminate(now());
            // A tool's copy that no longer follows VRChat still says whose history this is: its recorders' pass and the
            // history's opening do not wait for a sign-in or the tool's return.
            if let Some(any) = any_account_of(published) {
                self.history_mirror(any, false);
            }
            return;
        };
        let path = social::file(&account);
        let mut arrived = Vec::new();
        let (entries, write) = {
            let mut rt = self.social.locked();
            if rt.log.as_ref().is_none_or(|l| l.account != account) {
                hold(&mut rt, &path, &account);
                rt.alert = published.friend_watch.alert.as_ref().map(|a| a.id);
            }
            let Runtime { log, alert, .. } = &mut *rt;
            let Some(log) = log.as_mut() else { return };
            let mut fresh = Vec::new();
            let (entries, places) = observe_with(log, published, alert, now(), &mut arrived, &mut fresh);
            if !fresh.is_empty() && !cfg!(test) {
                let mirror = rt.history_mirror.get_or_insert_with(HistoryMirror::start);
                mirror.queue(&account, fresh);
            }
            rt.places_dirty |= places;
            let due = rt.written.is_none_or(|t| t.elapsed() >= PLACES_EVERY);
            let write = entries || (rt.places_dirty && due);
            if write {
                rt.places_dirty = false;
                rt.written = Some(Instant::now());
                rt.rev += 1;
            }
            // What the pages show is made here, not from a copy of the whole log.
            (rt.log.as_ref().filter(|_| entries).map(|log| status_of(log, None)), write)
        };
        if write {
            let _ = self.social_commit(&account);
        }
        self.presence_observe(published, &account);
        // Round 8 + batch 1222 item 3: one sound + typed bottom-right desktop notification card for what came in now.
        let keys: Vec<(String, super::notify_sounds::Cue, i64)> = arrived.iter().map(|(p, c, at, _)| (p.clone(), *c, *at)).collect();
        if let Some(idx) = super::notify_sounds::pick_index(&keys, now(), super::notify_sounds::looking().as_deref()) {
            let (person, cue, _, kind) = &arrived[idx];
            let name = published
                .launcher
                .friend(person)
                .map(|f| f.name.clone())
                .or_else(|| self.social.locked().log.as_ref().and_then(|l| l.names.get(person).cloned()))
                .unwrap_or_default();
            if let Some((_, notice)) = super::notify_sounds::notice_of_social(person, &name, kind, Way::In) {
                self.notify_sound_with(*cue, Some(person), notice);
            }
        }
        let first = published.social.account.as_deref() != Some(account.as_str());
        let shown = entries.or_else(|| if first { self.social.locked().log.as_ref().map(|log| status_of(log, None)) } else { None });
        if let Some(mut shown) = shown {
            self.update(|s| {
                // A history asked for another account's list goes with it.
                shown.history = s.social.history.clone().filter(|_| s.social.account == shown.account);
                s.social.set(keep_reports(shown, &s.social));
            });
        }
    }

    /// The name `account`'s conversations keep of `person`.
    pub(super) fn social_name(&self, account: &str, person: &str) -> Option<String> {
        self.social.locked().log.as_ref().filter(|l| l.account == account)?.names.get(person).cloned()
    }

    /// What changed among the friends since the last list, into the account's history for the other tools' databases
    /// ([`orbiters_core::friend_journal`]). Only from the list of the account signed in here while it follows VRChat: a tool's copy is
    /// that tool's own.
    fn journal_observe(&self, published: &Snapshot) {
        let Some(account) = journal_account(published) else {
            let mut rt = self.social.locked();
            if rt.journal_saw.take().is_some() {
                rt.journal.reset();
            }
            return;
        };
        let mut rt = self.social.locked();
        // The same list again: looked at once a minute, for a friend whose leaving is sure by now.
        if rt.journal_saw.as_ref().is_some_and(|(l, at)| orbiters_core::slice::Slice::same(l, &published.launcher) && at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        rt.journal_saw = Some((published.launcher.clone(), Instant::now()));
        let events = rt.journal.observe(account, &published.launcher, super::unix_ms() as i64);
        if !events.is_empty() && !cfg!(test) {
            let mirror = rt.history_mirror.get_or_insert_with(HistoryMirror::start);
            // In the queue at once: a quit right after this still writes it.
            mirror.journal.locked().add(account, events, published.settings.other_tools.any());
            let _ = mirror.tx.send(MirrorAsk::Friends);
        }
    }

    /// Writes what the log of `account` held now has and the disk has not: under [`DISK`], the newest state at that moment. Mostly
    /// a line for each change (`orbiters_core::social`, its journal); the journal is put into the file on a thread of its own, what
    /// came in is not shown later for it. `Ok`: everything held of it is on disk (or another account's log is held now, which was
    /// read from disk).
    pub(super) fn social_commit(&self, account: &str) -> Result<(), ()> {
        let _disk = DISK.locked();
        let path = social::file(account);
        let (writing, rev) = {
            let mut rt = self.social.locked();
            let (rev, saved) = (rt.rev, rt.saved);
            match rt.log.as_mut() {
                Some(log) if log.account == account && rev > saved => (log.writing(&path), rev),
                _ => return Ok(()),
            }
        };
        let (result, written) = writing.write(&path);
        let mut fold = None;
        {
            let mut rt = self.social.locked();
            if let Some(log) = rt.log.as_mut().filter(|l| l.account == account) {
                log.written(written);
                fold = log.fold_due(&path);
                if result.is_ok() {
                    rt.saved = rt.saved.max(rev);
                }
            }
        }
        if let Some(fold) = fold {
            let _ = std::thread::Builder::new().name("social-fold".into()).spawn(move || {
                lower_priority();
                fold.run();
            });
        }
        result.map_err(|e| orbiters_core::log_warn!("social: {path} could not be written ({e})", path = path.display(), e = e)) // i18n: not shown (the log)
    }

    /// Something the person sent that VRChat took (a boop, an invite, an invite request), written in that friend's
    /// conversation of the account it went with.
    pub(super) fn social_sent(&self, account: &str, to: &str, kind: Kind) {
        let path = social::file(account);
        let sent_kind = kind.clone();
        let at = now();
        let (mut shown, name) = {
            let mut rt = self.social.locked();
            let log = hold(&mut rt, &path, account);
            let id = format!("out-{}-{}", super::unix_ms(), log.entries.get(to).map_or(0, Vec::len));
            if !log.add(to, Entry { id, at, way: Way::Out, kind }) {
                return;
            }
            let shown = (status_of(log, None), log.names.get(to).cloned());
            rt.rev += 1;
            shown
        };
        let _ = self.social_commit(account);
        self.update(|s| {
            shown.history = s.social.history.clone();
            s.social.set(keep_reports(shown, &s.social));
        });
        // Round 8 + batch 1222 item 3: a request or an invite sent answers with its sound and notification card (a boop sent does not).
        let name = self
            .view()
            .friend_of(account, to)
            .map(|f| f.name.clone())
            .or(name)
            .unwrap_or_default();
        if let Some((cue, notice)) = super::notify_sounds::notice_of_social(to, &name, &sent_kind, Way::Out) {
            self.notify_sound_with(cue, None, notice);
        }
    }

    /// Changes the log of `account` with `f` (read first when another account's is held); written, and shown when it is the
    /// account on show, when `f` says it changed. `Ok(false)`: nothing changed, and everything held is on disk; `Err`: it
    /// could not be written (a change that `f` finds already made, after a failed write, is written again first).
    pub(super) fn social_edit(&self, account: &str, f: impl FnOnce(&mut Log) -> bool) -> Result<bool, ()> {
        let path = social::file(account);
        let changed = {
            let mut rt = self.social.locked();
            let changed = f(hold(&mut rt, &path, account));
            if changed {
                rt.rev += 1;
            }
            changed
        };
        self.social_commit(account)?;
        if !changed {
            return Ok(false);
        }
        let Some(mut shown) = self.social.locked().log.as_ref().filter(|l| l.account == account).map(|log| status_of(log, None)) else { return Ok(true) };
        self.update(|s| {
            if s.social.account.as_deref().is_some_and(|a| a != account) {
                return;
            }
            shown.history = s.social.history.clone();
            s.social.set(keep_reports(shown, &s.social));
        });
        Ok(true)
    }

    /// The people muted on this computer for `account`'s Orbiters messages.
    pub(super) fn social_muted(&self, account: &str) -> std::collections::BTreeSet<String> {
        if let Some(log) = self.social.locked().log.as_ref().filter(|l| l.account == account) {
            return log.muted.clone();
        }
        social::load(&social::file(account), account).muted.clone()
    }

    /// A press of the Social tab or window.
    pub fn social_command(self: &super::Shared, command: Command) {
        match command {
            Command::Message { .. }
            | Command::Retry { .. }
            | Command::Discard { .. }
            | Command::Mute { .. }
            | Command::Read { .. }
            | Command::PlayIntentSet { .. }
            | Command::PlayIntentStop { .. }
            | Command::PlayIntentDismiss { .. } => self.messages_command(command),
            Command::ReportsOpen { epoch } => self.social_reports_open(epoch),
            Command::Report { report, epoch } => self.social_report(report, epoch),
            Command::CloseHistory => {
                self.update(|s| {
                    let mut status = (*s.social).clone();
                    status.history = None;
                    s.social.set(status);
                });
            }
            Command::ClosePresence { surface } => {
                let _pub_guard = self.presence_pub.locked();
                {
                    let mut rt = self.social.locked();
                    rt.presence_asked += 1;
                    rt.presence_subs.remove(&surface);
                }
                self.update(|s| {
                    let mut status = (*s.social).clone();
                    *status.heatmap_mut(surface) = None;
                    if surface == crate::ipc::PresenceSurface::Overlay {
                        status.overlay_periods.clear();
                    }
                    s.social.set(status);
                });
            }
            Command::Presence { surface, person, period } => {
                if !orbiters_core::vrchat_accounts::is_user_id(&person) {
                    return;
                }
                let snap = self.view();
                let Some(account) = any_account_of(&snap).map(str::to_string) else { return };
                let live_friends = is_live_roster(&snap);
                let friend_online = live_friends
                    && snap
                        .launcher
                        .friend(&person)
                        .is_some_and(|f| f.presence == orbiters_core::launcher::Presence::InGame);
                let roster = self.launcher_roster(&snap);
                let (_, owner_online) = owner_presence_of(&snap, &roster, &account, live_friends);
                // A new request id and this surface's subscription first, so that an older answer still on its way is
                // dropped; the reader publishes the answer as soon as it is ready (no loading state is shown).
                let _pub_guard = self.presence_pub.locked();
                let mut rt = self.social.locked();
                rt.presence_asked += 1;
                let asked = rt.presence_asked;
                rt.presence_subs.insert(surface, PresenceSubscription { req_id: asked, account: account.clone(), person: person.clone(), period });
                let ctl = std::sync::Arc::downgrade(self);
                let reader = rt.presence_reader.get_or_insert_with(PresenceReader::start);
                let _ = reader.tx.send(PresenceAsk { surface, asked, account, person, period, now_ts: now(), friend_online, owner_online, ctl });
            }
            Command::History { person } => {
                // The page shows "Reading…" until an answer for this person comes: every ask gets one. A kept copy that no
                // longer follows VRChat is still its account's history (`any_account_of`; `account_of` is None for it,
                // which left Instances and Together reading for ever). With no account or no person to read, nothing is
                // known, and that is the answer.
                let account = any_account_of(&self.view()).map(str::to_string);
                let Some(account) = account.filter(|_| orbiters_core::vrchat_accounts::is_user_id(&person)) else {
                    self.update(|s| {
                        let mut status = (*s.social).clone();
                        status.history = Some(History { person: person.clone(), visits: Vec::new(), read: Read::default(), loading: false, videos: Default::default() });
                        s.social.set(status);
                    });
                    return;
                };
                let (asked, own, seen) = {
                    let mut rt = self.social.locked();
                    rt.asked += 1;
                    let log = rt.log.as_ref().filter(|l| l.account == account);
                    let own = log.and_then(|l| l.places.get(&person).cloned()).unwrap_or_default();
                    let seen = log.and_then(|l| l.videos.get(&person).cloned()).unwrap_or_default();
                    (rt.asked, own, seen)
                };
                // At once what this computer kept, then with what the apps' logs add.
                let shown = social::history(&own, Vec::new(), social::HISTORY_MOST);
                self.update(|s| {
                    let mut status = (*s.social).clone();
                    let videos = social::videos_together(&seen, &shown, &[]);
                    status.history = Some(History { person: person.clone(), visits: shown, read: Read::default(), loading: true, videos });
                    s.social.set(status);
                });
                let weak = std::sync::Arc::downgrade(self);
                let _ = std::thread::Builder::new()
                    .name("social-history".into())
                    .spawn(move || {
                        let (others, read) = social::local_history(&account, &person);
                        let visits = social::history(&own, others, social::HISTORY_MOST);
                        let mut played = orbiters_core::video_history::History::load(&orbiters_core::video_history::history_file()).videos;
                        if let Some(conn) = orbiters_core::history_import::reader(&account) {
                            played.extend(orbiters_core::history_import::timeline(&conn).videos);
                        }
                        let videos = social::videos_together(&seen, &visits, &played);
                        let Some(ctl) = weak.upgrade() else { return };
                        if ctl.social.locked().asked != asked {
                            return;
                        }
                        ctl.update(|s| {
                            if any_account_of(s) != Some(account.as_str()) || s.social.history.as_ref().is_none_or(|h| h.person != person) {
                                return;
                            }
                            let mut status = (*s.social).clone();
                            status.history = Some(History { person: person.clone(), visits, read, loading: false, videos });
                            s.social.set(status);
                        });
                    });
            }
        }
    }
}

/// Whether `published.launcher` currently holds a live, up-to-date friends roster (not loading, cached, or behind).
pub(crate) fn is_live_roster(published: &Snapshot) -> bool {
    !published.launcher.loading && published.launcher.kept.is_none() && published.launcher.behind.is_none()
}

/// Determines `(owner_observable, owner_in_game)` for `account` using only verified identity evidence:
///
/// - `owner_in_game` is true ONLY when a person-driven running VRChat process's own log proves `account` is signed in
///   (on Windows/Linux from `vrchat.runs`; on macOS from `MacMachine::roster()` checking `incident::player()` freshness
///   and process birth), OR when the live signed-in VRChat API profile `launcher.me` reports `account` as `InGame`.
/// - Another running account, a signed-out VRChat, an agent-driven VRChat, or an unproven/unlogged VRChat process
///   NEVER counts as `account` being online.
/// - When an unproven VRChat is running without identity confirmation, `owner_observable` is false so neither false
///   online nor false offline time is recorded.
pub(crate) fn owner_presence_of(
    published: &Snapshot,
    roster: &[crate::state::VrchatRunShown],
    account: &str,
    live_friends: bool,
) -> (bool, bool) {
    use crate::state::VrchatDriverShown;
    use orbiters_core::launcher::{Game, Presence};

    let me_in_game = live_friends
        && matches!(published.launcher.source, Source::SignedIn { .. })
        && published
            .launcher
            .me
            .as_ref()
            .is_some_and(|m| m.id == account && m.presence == Presence::InGame);

    let roster_matches = roster.iter().any(|r| {
        matches!(r.driver, VrchatDriverShown::Person)
            && r.logged
            && !r.signed_out
            && r.account_id.as_deref() == Some(account)
    });

    if roster_matches || me_in_game {
        return (true, true);
    }

    if !roster.is_empty() {
        let all_accounted_elsewhere = roster.iter().all(|r| {
            !matches!(r.driver, VrchatDriverShown::Person)
                || (r.logged && (r.signed_out || r.account_id.as_deref().is_some_and(|id| id != account)))
        });
        return (all_accounted_elsewhere, false);
    }

    if published.vrchat.running || matches!(published.launcher.game, Game::Running(_)) {
        // A VRChat process is running without a logged roster entry proving whose account it is.
        return (false, false);
    }

    (live_friends, false)
}

impl Controller {
    /// Atomically verifies `surface`'s active subscription and current signed-in account inside publication,
    /// ensuring older workers, closed profiles, or switched accounts can never overwrite the current result.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn presence_publish_if_active(
        &self,
        surface: crate::ipc::PresenceSurface,
        req_id: u64,
        account: &str,
        person: &str,
        period: orbiters_core::presence_history::Period,
        hm: orbiters_core::presence_history::PresenceHeatmap,
        others: Vec<orbiters_core::presence_history::PresenceHeatmap>,
    ) -> bool {
        let _pub_guard = self.presence_pub.locked();
        let active = self.social.locked().presence_subs.get(&surface).is_some_and(|sub| {
            sub.req_id == req_id && sub.account == account && sub.person == person && sub.period == period
        });
        if !active {
            return false;
        }
        let mut published = false;
        self.update(|s| {
            if any_account_of(s) != Some(account) {
                return;
            }
            let mut status = (*s.social).clone();
            *status.heatmap_mut(surface) = Some(hm);
            if surface == crate::ipc::PresenceSurface::Overlay {
                status.overlay_periods = others;
            }
            s.social.set(status);
            published = true;
        });
        published
    }

    /// Asks the recorders' pass for `account`'s history: `now` at once (a heatmap waits for it), else on its schedule.
    pub(crate) fn history_mirror(&self, account: &str, now: bool) {
        let mut rt = self.social.locked();
        if !now && rt.mirror_asked.as_deref() == Some(account) {
            return;
        }
        if rt.mirror_asked.as_deref() != Some(account) {
            // The account is known: its history is opened now, not at the first heatmap.
            let reader = rt.presence_reader.get_or_insert_with(PresenceReader::start);
            let _ = reader.tx.send(PresenceAsk::warm(account));
        }
        rt.mirror_asked = Some(account.to_string());
        let mirror = rt.history_mirror.get_or_insert_with(HistoryMirror::start);
        mirror.queue(account, Vec::new());
        let _ = mirror.tx.send(MirrorAsk::Pass(account.to_string(), now));
    }

    /// Reads `account`'s history ahead again after much was written to it (an import): the next heatmap does not pay for it.
    pub(crate) fn history_warm(&self, account: &str) {
        let mut rt = self.social.locked();
        let reader = rt.presence_reader.get_or_insert_with(PresenceReader::start);
        let _ = reader.tx.send(PresenceAsk::warm(account));
    }

    /// Terminates active presence observation coverage (sign-out, disconnect, stale/loading roster) and flushes pending spans.
    fn presence_terminate(&self, now_ts: i64) {
        let rt = self.social.locked();
        if let Some(writer) = rt.presence_writer.as_ref() {
            writer.send(PresenceWriterMsg::Terminate { now_ts });
        }
    }

    /// Tests: all that was observed is on disk.
    #[cfg(test)]
    pub(super) fn social_written_for_tests(&self, account: &str) {
        self.social.locked().rev += 1;
        self.social_commit(account).unwrap();
        let (ack, done) = std::sync::mpsc::sync_channel(1);
        let sent = self.social.locked().presence_writer.as_ref().is_some_and(|w| w.tx.send(PresenceWriterMsg::Flush { ack }).is_ok());
        assert!(!sent || done.recv_timeout(Duration::from_secs(20)).is_ok());
    }

    /// Observes live in-game presence and coverage spans for friends and the owner on the dedicated writer thread.
    fn presence_observe(&self, published: &Snapshot, account: &str) {
        self.presence_observe_at(published, account, now());
    }

    fn presence_observe_at(&self, published: &Snapshot, account: &str, now_ts: i64) {
        if !is_live_roster(published) {
            self.presence_terminate(now_ts);
            return;
        }
        let roster = self.launcher_roster(published);
        let (owner_observable, owner_online) = owner_presence_of(published, &roster, account, true);
        let friends: Vec<(String, bool)> = published
            .launcher
            .everyone()
            .filter(|_| notes_friends(published))
            .map(|f| (f.id.clone(), f.presence == orbiters_core::launcher::Presence::InGame))
            .collect();

        self.history_mirror(account, false);
        let mut rt = self.social.locked();
        rt.presence_subs.retain(|_, sub| sub.account == account);
        let writer = rt
            .presence_writer
            .get_or_insert_with(|| PresenceWriter::start(PRESENCE_FLUSH_EVERY, true));
        writer.send(PresenceWriterMsg::Observe {
            account: account.to_string(),
            now_ts,
            friends,
            owner_observable,
            owner_online,
        });
    }

    fn social_report_state(&self, key: &str, state: Option<crate::parts::social::ReportState>) {
        self.update(|s| {
            let mut status = (*s.social).clone();
            match state {
                Some(state) => status.reports.insert(key.to_string(), state),
                None => status.reports.remove(key),
            };
            s.social.set(status);
        });
    }

    /// Whether Orbiters takes reports of messages from this member, asked at most every [`REPORTS_EVERY`] (the Social tab and
    /// N4N0's chat ask when they show). Unknown (no answer): Report stays hidden.
    fn social_reports_open(self: &super::Shared, epoch: u64) {
        {
            let mut rt = self.social.locked();
            if rt.reports_checked.is_some_and(|t| t.elapsed() < REPORTS_EVERY) {
                return;
            }
            rt.reports_checked = Some(Instant::now());
        }
        // As the member the surface showed (a reading: their credential taken now, the answer kept only while they are
        // the one signed in).
        let Some((api, token)) = self.n4n0.acting(epoch).and_then(|acting| acting.account()) else {
            self.social.locked().reports_checked = None;
            self.update(|s| {
                let mut status = (*s.social).clone();
                status.reports_open = None;
                s.social.set(status);
            });
            return;
        };
        let weak = std::sync::Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("social-reports-open".into()).spawn(move || {
            let answer = api.agent().get(&api.url("n4n0/message-reports")).header("Authorization", &format!("Bearer {token}")).call();
            let open = match answer.map_err(anyhow::Error::from).and_then(orbiters_core::account::Api::json::<serde_json::Value>) {
                Ok(v) => Some(v["open"] == serde_json::json!(true)),
                Err(e) => match e.downcast_ref::<orbiters_core::account::ApiError>() {
                    Some(err) if err.status == 404 => Some(false),
                    _ => None,
                },
            };
            let Some(ctl) = weak.upgrade() else { return };
            // Another member meanwhile: this answer is not theirs.
            if ctl.identity_epoch() != epoch {
                ctl.social.locked().reports_checked = None;
                return;
            }
            if open.is_none() {
                ctl.social.locked().reports_checked = None;
            }
            ctl.update(|s| {
                let mut status = (*s.social).clone();
                status.reports_open = open;
                s.social.set(status);
            });
        });
    }

    /// Sends a report the person confirmed; its bubble shows Sending, then Sent (or Already sent, or why not).
    fn social_report(self: &super::Shared, report: crate::parts::social::MessageReport, epoch: u64) {
        use crate::parts::social::ReportState;
        if report.reason.is_empty() || report.from.is_empty() || matches!(self.view().social.reports.get(&report.key), Some(ReportState::Sending)) {
            return;
        }
        // Only as the member the surface showed, and while they are signed in (checked again as it is sent).
        if self.n4n0.acting(epoch).and_then(|acting| acting.account()).is_none() {
            self.social_report_state(&report.key, Some(ReportState::Failed(orbiters_i18n::tr("Sign in to Orbiters to report a message.").to_string())));
            return;
        }
        self.social_report_state(&report.key, Some(ReportState::Sending));
        let weak = std::sync::Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("social-report".into()).spawn(move || {
            let Some(ctl) = weak.upgrade() else { return };
            // Sent while the member of `epoch` is the one signed in, held for the send (a handover waits for it).
            let n4n0 = ctl.n4n0.clone();
            let acting = n4n0.acting(epoch);
            let Some((api, token)) = acting.as_ref().and_then(|a| a.account()) else {
                drop(acting);
                ctl.social_report_state(&report.key, Some(ReportState::Failed(orbiters_i18n::tr("That was for the Orbiters account signed in before: nothing was done.").to_string())));
                return;
            };
            drop(ctl);
            let body = report_body(&report);
            let answer = api.agent().post(&api.url("n4n0/message-reports")).header("Authorization", &format!("Bearer {token}")).send_json(&body);
            drop(acting);
            let state = match answer.map_err(anyhow::Error::from).and_then(orbiters_core::account::Api::json::<serde_json::Value>) {
                Ok(v) if v["duplicate"] == serde_json::json!(true) => ReportState::AlreadySent,
                Ok(_) => ReportState::Sent,
                Err(e) => {
                    let said = e.downcast_ref::<orbiters_core::account::ApiError>().map(|err| err.message.clone()).filter(|m| !m.is_empty());
                    ReportState::Failed(said.unwrap_or_else(|| orbiters_i18n::tr("The report could not reach Orbiters. Try again in a moment.").to_string()))
                }
            };
            if let Some(ctl) = weak.upgrade() {
                ctl.social_report_state(&report.key, Some(state));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Production 12-14 (issues cycle 3, item 2): "history: friends' places not kept: …", and the batch was gone. A batch the
    /// history refuses now waits and is written at the next pass, with those seen meanwhile; the refusal is said once, with
    /// its cause.
    #[test]
    fn places_a_write_refused_are_written_at_the_next_pass() {
        let visit = |n: i64| {
            let place = orbiters_core::launcher_feed::place("wrld_11111111-1111-1111-1111-111111111111:123~region(eu)", "A world").unwrap();
            (format!("usr_{n}"), social::Visit { at: n, place, together: false, seen: social::Seen::List })
        };
        let mut places = Places::default();
        let mut refuse = 2;
        let mut written: Vec<(String, Vec<i64>)> = Vec::new();
        let mut put = |account: &str, visits: &[(String, social::Visit)]| {
            if refuse > 0 {
                refuse -= 1;
                return Err(PlacesNotKept("SqliteFailure(DatabaseBusy) (code 5)".into()));
            }
            written.push((account.to_string(), visits.iter().map(|(_, v)| v.at).collect()));
            Ok(())
        };
        places.keep("usr_me", vec![visit(1), visit(2)], &mut put);
        assert!(places.any() && places.failing, "the first batch waits");
        places.keep("usr_me", vec![visit(3)], &mut put);
        assert!(places.any() && places.refusals == 2, "still refused: both wait, and neither refusal is a fault to report yet");
        // The next pass (a minute later, the logs' read).
        places.write(&mut put);
        assert!(!places.any() && !places.failing && places.refusals == 0);
        assert_eq!(written, vec![("usr_me".to_string(), vec![1, 2, 3])], "nothing lost, in order, one write");
        // The cause is said, by its kind and code.
        use orbiters_core::app_log::{Arg, ByPlain as _};
        assert_eq!((&&&Arg(&PlacesNotKept("SqliteFailure(DatabaseBusy) (code 5)".into()))).shown(), "SqliteFailure(DatabaseBusy) (code 5)");
        // A history that never takes them keeps the newest few thousand only.
        let mut never = |_: &str, _: &[(String, social::Visit)]| Err(PlacesNotKept("x".into()));
        places.keep("usr_me", (0..PLACES_WAITING_MOST as i64 + 10).map(visit).collect(), &mut never);
        assert_eq!(places.waiting["usr_me"].len(), PLACES_WAITING_MOST);
        assert_eq!(places.waiting["usr_me"][0].1.at, 10, "the oldest went first");
    }

    #[test]
    fn busy_visits_survive_quit_by_account_and_replay_once() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let a = "usr_11111111-1111-1111-1111-111111111111";
        let b = "usr_22222222-2222-2222-2222-222222222222";
        let place = orbiters_core::launcher_feed::place("wrld_11111111-1111-1111-1111-111111111111:123~region(eu)", "A world").unwrap();
        let visit = |at| (b.to_owned(), social::Visit { at, place: place.clone(), together: false, seen: social::Seen::List });
        let db = orbiters_core::history_store::file_in(&dir, a);
        let lock = orbiters_core::history_store::open(&db).unwrap();
        let mut held = Some((a.to_owned(), orbiters_core::history_store::open(&db).unwrap()));
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        let q = std::sync::Mutex::new(Places::default());
        q.locked().enqueue(&dir, a, vec![visit(1)]);
        Places::flush(&q, &dir, &mut held);
        assert!(q.locked().failing);
        q.locked().enqueue(&dir, a, vec![visit(2)]);
        q.locked().checkpoint(&dir).unwrap();
        lock.execute_batch("ROLLBACK").unwrap();
        drop(q);
        let q = std::sync::Mutex::new(Places::default());
        assert!(!q.locked().enqueue(&dir, b, vec![]));
        assert!(q.locked().enqueue(&dir, a, vec![visit(1)]));
        Places::flush(&q, &dir, &mut held);
        assert!(!q.locked().any());
        assert!(!Places::path(&dir, a).exists());
        let count: i64 = lock.query_row("SELECT COUNT(*) FROM places", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 2);
        drop(held);
        drop(lock);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_heatmap_after_the_first_pass_reads_the_store_at_once() {
        let mut first = FirstPass::default();
        let t = Instant::now();
        // While the pass is due, every ask checks again (it was remembered for a minute before: 1.3-2.1 s presses).
        assert!(first.waiting("usr_a", t, || true));
        assert!(!first.waiting("usr_a", t + Duration::from_secs(5), || false));
        // "No pass needed" is remembered for a minute, then checked again; another account always checks.
        assert!(!first.waiting("usr_a", t + Duration::from_secs(30), || panic!("checked again within the minute")));
        assert!(first.waiting("usr_b", t + Duration::from_secs(31), || true));
        assert!(!first.waiting("usr_a", t + Duration::from_secs(70), || false));
    }

    #[test]
    fn a_report_sends_what_was_confirmed_and_the_context_only_when_included() {
        use crate::parts::social::{MessageReport, Party, ReportKind, ReportLine};
        let mut r = MessageReport { key: "not_1".into(), kind: ReportKind::Request, from: A.into(), text: "give me your address".into(), at: 1_795_000_000, context: Vec::new(), reason: "harassment".into(), note: String::new() };
        let body = report_body(&r);
        assert_eq!(body["type"], "n4n0_vrchat_message");
        assert_eq!(body["message"]["kind"], "request");
        assert_eq!(body["message"]["from"], A);
        assert_eq!(body["good_faith"], true);
        assert_eq!(body["context"].as_array().map(Vec::len), Some(0), "nothing else of the conversation");
        assert!(body["message"]["at"].as_str().unwrap().starts_with("2026-"));
        r.context.push(ReportLine { from: Party::You, text: "hi".into(), at: 1_794_999_000 });
        r.kind = ReportKind::Answer;
        r.from = "answer-1795000000000".into();
        let body = report_body(&r);
        assert_eq!(body["type"], "n4n0_assistant_answer");
        assert_eq!(body["context"][0]["from"], "you");
    }
    use orbiters_core::launcher::{Boop, Friend, Whereabouts};

    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";
    const A: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const STRANGER: &str = "usr_dddddddd-dddd-dddd-dddd-dddddddddddd";
    const WORLD: &str = "wrld_11111111-1111-1111-1111-111111111111";
    const INSTANCE: &str = "12345~region(eu)";

    fn snapshot() -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        let mut launcher = orbiters_core::launcher::LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, ..Default::default() };
        launcher.friends.push(Friend { id: A.into(), name: "Nova".into(), ..Default::default() });
        s.launcher.set(launcher);
        s
    }

    /// Review 1204 #5: two writers at once (the friends list's sends and Orbiters messages) never lose each other's entries;
    /// a change that could not be written is never taken as kept, even when it arrives again; written once the disk takes
    /// it, and there after a restart.
    #[test]
    fn overlapping_writers_lose_nothing_and_a_failed_write_is_never_taken_as_kept() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let account = format!("usr_{}", uuid::Uuid::new_v4());
        let path = social::file(&account);
        let message = |id: String, at: i64| Entry { id, at, way: Way::In, kind: Kind::Message { text: "hi".into() } };
        std::thread::scope(|sc| {
            sc.spawn(|| {
                for _ in 0..40 {
                    ctl.social_sent(&account, A, Kind::Boop { emoji: None });
                }
            });
            sc.spawn(|| {
                for i in 0..40 {
                    assert_eq!(ctl.social_edit(&account, |log| log.add(A, message(format!("orb-{i}"), 100 + i))), Ok(true));
                }
            });
        });
        assert_eq!(social::load(&path, &account).entries[A].len(), 80, "every entry of both writers is on disk");

        // The disk refuses (neither the journal nor the temporary file can be made).
        let (tmp, journal) = (path.with_extension("json.tmp"), social::journal_file(&path));
        let _ = std::fs::remove_file(&journal);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::create_dir_all(&journal).unwrap();
        let late = message("orb-late".into(), 900);
        assert!(ctl.social_edit(&account, |log| log.add(A, late.clone())).is_err(), "not written: not kept (not acknowledged)");
        assert!(ctl.social_edit(&account, |log| log.add(A, late.clone())).is_err(), "delivered again, already held: still not kept");
        std::fs::remove_dir(&tmp).unwrap();
        std::fs::remove_dir(&journal).unwrap();
        assert_eq!(ctl.social_edit(&account, |log| log.add(A, late.clone())), Ok(false), "delivered again: written now, then kept");
        // A restart reads it.
        assert!(social::load(&path, &account).entries[A].iter().any(|e| e.id == "orb-late"));
        assert_eq!(social::load(&path, &account).entries[A].len(), 81);
        let _ = std::fs::remove_file(&journal);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn social_request_survives_restart_until_an_answer_meeting_or_one_hour() {
        let request = |id: &str, at| Entry { id: id.into(), at, way: Way::Out, kind: Kind::Request { message: "join?".into(), photo: None } };
        let mut log = Log::new(ME);
        log.add(A, request("first", 100));
        let mut log: Log = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
        let pending = status_of(&log, None);
        assert_eq!(pending.requested_at(ME, A, 3699), Some(100));
        assert_eq!(pending.requested_at(ME, A, 3700), None);
        assert_eq!(pending.requested_at(STRANGER, A, 101), None);
        assert_eq!(pending.requested_at(ME, STRANGER, 101), None);
        assert!(log.add(A, request("again", 3500)));
        let invite = |id: &str, at| Entry {
            id: id.into(),
            at,
            way: Way::In,
            kind: Kind::Invite { world: String::new(), location: String::new(), message: String::new(), photo: None },
        };
        log.add(A, invite("old", 200));
        log.add(STRANGER, invite("unrelated", 3700));
        assert_eq!(status_of(&log, None).requested_at(ME, A, 3701), Some(3500));
        log.add(A, invite("reply", 3702));
        assert!(!log.requested.contains_key(A));
        log.add(A, request("third", 3800));
        let mut s = snapshot();
        let mut world = (*s.vrchat.world).clone();
        world.world_id = Some(WORLD.into());
        world.instance = Some(INSTANCE.into());
        world.in_world = true;
        world.arrived = true;
        world.players.insert(A.into(), "Nova".into());
        world.players.insert(STRANGER.into(), "Other".into());
        s.vrchat.world.set(world.clone());
        s.vrchat.running = true;
        observe(&mut log, &s, &mut None, 3805);
        assert!(log.requested.contains_key(A), "another profile's room cannot answer the request");
        world.players.insert(ME.into(), "Me".into());
        s.vrchat.world.set(world);
        assert!(observe(&mut log, &s, &mut None, 3810).0, "write the clearance immediately");
        assert!(!log.requested.contains_key(A));
        s.vrchat.running = false;
        observe(&mut log, &s, &mut None, 3820);
        assert!(!log.requested.contains_key(A), "leaving does not bring it back");
        log.add(A, request("fourth", 4000));
        assert!(observe(&mut log, &s, &mut None, 7600).0);
        assert!(log.requested.is_empty());
    }

    #[test]
    fn a_boop_an_alert_and_the_room_become_the_history_once() {
        let mut s = snapshot();
        let mut l = (*s.launcher).clone();
        l.boops.push(Boop { id: "not_1".into(), from_id: A.into(), from_name: "Nova".into(), from_icon: String::new(), emoji: None, received_at: 10 });
        l.friends[0].whereabouts = Whereabouts::World(orbiters_core::launcher_feed::place(&format!("{WORLD}:777"), "Cafe").unwrap());
        s.launcher.set(l);
        s.friend_watch.alert = Some(crate::controller::friend_watch::Alert { id: 4, friend: A.into(), text: "Nova is online".into(), until_ms: 0, for_ms: 0, flow: false, ask: None, yes: String::new() });
        let mut world = (*s.vrchat.world).clone();
        world.world_id = Some(WORLD.into());
        world.world_name = Some("Lounge".into());
        world.instance = Some(INSTANCE.into());
        world.in_world = true;
        world.arrived = true;
        world.players.insert(ME.into(), "Me".into());
        world.players.insert(STRANGER.into(), "Pebble".into());
        s.vrchat.world.set(world);
        s.vrchat.running = true;

        let mut log = Log::new(ME);
        let mut alert = None;
        let (entries, places) = observe(&mut log, &s, &mut alert, 100);
        assert!(entries && places);
        assert_eq!(log.entries[A].len(), 2, "the boop and the alert");
        assert_eq!(log.places[A].len(), 1, "where the list said Nova is");
        assert!(log.places[STRANGER][0].together, "met in the room");
        assert!(!log.places.contains_key(ME), "never the person themself");
        assert_eq!(log.names.get(STRANGER).map(String::as_str), Some("Pebble"), "a name for someone who is no friend");
        assert_eq!(observe(&mut log, &s, &mut alert, 120), (false, false), "nothing new: nothing written");
        let status = status_of(&log, None);
        assert_eq!(status.recent[0].0, A);
        assert_eq!(status.account.as_deref(), Some(ME));
    }

    #[test]
    fn invites_go_only_to_an_instance_the_person_is_in() {
        let mut s = snapshot();
        assert_eq!(own_instance(&s), None);
        let mut world = (*s.vrchat.world).clone();
        world.world_id = Some(WORLD.into());
        world.instance = Some(INSTANCE.into());
        world.in_world = true;
        s.vrchat.world.set(world);
        assert_eq!(own_instance(&s), None, "VRChat is not running");
        s.vrchat.running = true;
        assert_eq!(own_instance(&s).as_deref(), Some(format!("{WORLD}:{INSTANCE}").as_str()));
    }

    #[test]
    fn a_stale_copy_s_account_records_nothing() {
        let mut s = snapshot();
        assert_eq!(account_of(&s), Some(ME));
        let mut l = (*s.launcher).clone();
        l.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: false, account: ME.into() };
        s.launcher.set(l);
        assert_eq!(account_of(&s), None);
        // Its history (heatmaps, the recorders' pass, Home's import cards) is still that account's.
        assert_eq!(any_account_of(&s), Some(ME));
    }

    /// Social, a friend's Instances and Together: a list read from a kept copy (VRCX not following VRChat) showed
    /// "Reading…" for ever, the ask being dropped; and an ask that cannot be read is answered "nothing known".
    #[test]
    fn a_friend_s_history_is_answered_from_a_kept_copy_and_never_left_reading() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let answered = |person: &str| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let h = ctl.view().social.history.clone();
                if let Some(h) = h.filter(|h| h.person == person && !h.loading) {
                    return Some(h);
                }
                if Instant::now() > deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        };
        ctl.update(|s| {
            let l = orbiters_core::launcher::LauncherState { source: Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: false, account: ME.into() }, ..Default::default() };
            s.launcher.set(l);
        });
        ctl.social_command(Command::History { person: A.into() });
        assert!(answered(A).is_some(), "a kept copy's friend: Instances and Together read, then stop reading");
        // No VRChat account on show at all: answered, nothing known.
        ctl.update(|s| s.launcher.set(orbiters_core::launcher::LauncherState::default()));
        ctl.social_command(Command::History { person: STRANGER.into() });
        let h = answered(STRANGER).expect("no account: answered at once, not left reading");
        assert!(h.visits.is_empty());
    }

    #[test]
    fn presence_command_aggregates_off_ui_thread_and_caches_period_switches() {
        use orbiters_core::presence_history::{self, Period};
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let account = format!("usr_{}", uuid::Uuid::new_v4());
        let friend_id = format!("usr_{}", uuid::Uuid::new_v4());
        let now_ts = now();
        // Seed local presence store with one recent friend + owner session.
        let db_path = presence_history::db_file(&account);
        {
            let mut conn = presence_history::open_store(&db_path).unwrap();
            presence_history::record_transitions(
                &mut conn,
                now_ts - 2 * 86_400,
                &[
                    (friend_id.clone(), now_ts - 7200, true),
                    (friend_id.clone(), now_ts - 3600, false),
                    (account.clone(), now_ts - 5400, true),
                    (account.clone(), now_ts - 3600, false),
                ],
            )
            .unwrap();
        }
        ctl.update(|s| {
            let mut l = orbiters_core::launcher::LauncherState {
                source: Source::SignedIn { user_id: account.clone(), name: "Me".into() },
                ..Default::default()
            };
            l.friends.push(Friend { id: friend_id.clone(), name: "Nova".into(), ..Default::default() });
            s.launcher.set(l);
        });
        ctl.social_command(Command::Presence {
            surface: crate::ipc::PresenceSurface::Desktop,
            person: friend_id.clone(),
            period: Period::Days90,
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if ctl
                .view()
                .social
                .heatmap(crate::ipc::PresenceSurface::Desktop)
                .is_some_and(|h| !h.loading && h.person == friend_id)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let hm90 = ctl
            .view()
            .social
            .heatmap(crate::ipc::PresenceSurface::Desktop)
            .cloned()
            .expect("loaded heatmap");
        assert!(!hm90.loading && hm90.session_count == 1 && hm90.overlap_percent > 0);
        // Switching period hits the in-memory cache synchronously (no loading state).
        ctl.social_command(Command::Presence {
            surface: crate::ipc::PresenceSurface::Desktop,
            person: friend_id.clone(),
            period: Period::Days7,
        });
        // The cached switch aggregates on a worker as well, and shows no loading state in between.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let shown = ctl.view().social.heatmap(crate::ipc::PresenceSurface::Desktop).cloned().expect("still shown");
            assert!(!shown.loading, "a cached period switch never shows a loading state");
            if shown.period == Period::Days7 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let hm7 = ctl
            .view()
            .social
            .heatmap(crate::ipc::PresenceSurface::Desktop)
            .cloned()
            .expect("cached period switch");
        assert!(!hm7.loading && hm7.period == Period::Days7 && !hm7.weighted_recent && hm7.session_count == 1);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn independent_surfaces_reverse_order_close_and_account_switch_never_race() {
        use crate::ipc::PresenceSurface::{Desktop, Overlay};
        use orbiters_core::presence_history::{Period, PresenceHeatmap};

        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let acct1 = format!("usr_{}", uuid::Uuid::new_v4());
        let acct2 = format!("usr_{}", uuid::Uuid::new_v4());
        let friend_a = format!("usr_{}", uuid::Uuid::new_v4());
        let friend_b = format!("usr_{}", uuid::Uuid::new_v4());
        let now_ts = now();

        ctl.update(|s| {
            let mut l = orbiters_core::launcher::LauncherState {
                source: Source::SignedIn { user_id: acct1.clone(), name: "One".into() },
                ..Default::default()
            };
            l.friends.push(Friend { id: friend_a.clone(), name: "A".into(), ..Default::default() });
            l.friends.push(Friend { id: friend_b.clone(), name: "B".into(), ..Default::default() });
            s.launcher.set(l);
        });

        {
            // B's hour in acct1's history, as the live list wrote it.
            use orbiters_core::history_store;
            let mut conn = history_store::open(&history_store::file(&acct1)).unwrap();
            let mut rec = history_store::LiveRecorder::default();
            let mut pending = history_store::Pending::default();
            for i in 0..=30 {
                let t = now_ts - 3600 + i * 60;
                pending.add(rec.observe(&acct1, t, &[(friend_b.clone(), i < 30), (friend_a.clone(), false)], true, false));
            }
            history_store::apply_live(&mut conn, pending).unwrap();
        }

        // 1. Both surfaces open simultaneously: Desktop = friend_a (30d), Overlay = friend_b (90d).
        ctl.social_command(Command::Presence { surface: Desktop, person: friend_a.clone(), period: Period::Days30 });
        let slow_req_a = ctl.social.locked().presence_subs[&Desktop].req_id;
        ctl.social_command(Command::Presence { surface: Overlay, person: friend_b.clone(), period: Period::Days90 });
        // A cached friend is aggregated on a worker too: wait for what a surface shows to settle.
        let settle = |surface: crate::ipc::PresenceSurface, period: Period| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline && ctl.view().social.heatmap(surface).is_none_or(|h| h.period != period || h.loading) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        settle(Overlay, Period::Days90);
        for period in Period::ALL {
            let view = ctl.view();
            let ready = view.social.overlay_period(&friend_b, period).unwrap();
            assert!(!ready.loading && ready.session_count == 1);
            assert!(view.social.overlay_period(&friend_a, period).is_none());
        }
        assert_eq!(
            ctl.view().social.heatmap(Overlay).map(|h| (h.person.as_str(), h.period, h.session_count)),
            Some((friend_b.as_str(), Period::Days90, 1)),
            "Overlay shows B (90d) independently of Desktop"
        );

        // 2. Desktop switches from slow uncached A to cached B -> cache hit MUST bump req_id and reject slow A!
        ctl.social_command(Command::Presence { surface: Desktop, person: friend_b.clone(), period: Period::Days7 });
        settle(Desktop, Period::Days7);
        assert_eq!(
            ctl.view().social.heatmap(Desktop).map(|h| (h.person.as_str(), h.period, h.loading)),
            Some((friend_b.as_str(), Period::Days7, false))
        );
        // Simulate slow worker A completing in reverse order AFTER cached B already published.
        assert!(
            !ctl.presence_publish_if_active(Desktop, slow_req_a, &acct1, &friend_a, Period::Days30, PresenceHeatmap::default(), Vec::new()),
            "reverse-order completion from slow request A must be rejected after cached B"
        );
        assert_eq!(
            ctl.view().social.heatmap(Desktop).map(|h| h.person.as_str()),
            Some(friend_b.as_str())
        );

        // 3. Clearing only Desktop leaves Overlay intact!
        ctl.social_command(Command::ClosePresence { surface: Desktop });
        assert!(ctl.view().social.heatmap(Desktop).is_none());
        assert_eq!(
            ctl.view().social.heatmap(Overlay).map(|h| h.person.as_str()),
            Some(friend_b.as_str()),
            "closing Desktop must not clear Overlay"
        );

        // 4. No profile open: late worker completion for Desktop stays dropped.
        let req_closed = ctl.social.locked().presence_asked;
        assert!(
            !ctl.presence_publish_if_active(Desktop, req_closed, &acct1, &friend_b, Period::Days7, PresenceHeatmap::default(), Vec::new()),
            "late result when no profile is open must be dropped"
        );
        assert!(ctl.view().social.heatmap(Desktop).is_none());

        // 5. Account switch with the SAME friend ID: old account's worker cannot publish under acct2.
        let overlay_req_acct1 = ctl.social.locked().presence_subs[&Overlay].req_id;
        ctl.update(|s| {
            let mut l = orbiters_core::launcher::LauncherState {
                source: Source::SignedIn { user_id: acct2.clone(), name: "Two".into() },
                ..Default::default()
            };
            l.friends.push(Friend { id: friend_b.clone(), name: "B".into(), ..Default::default() });
            s.launcher.set(l);
        });
        assert!(
            !ctl.presence_publish_if_active(Overlay, overlay_req_acct1, &acct1, &friend_b, Period::Days90, PresenceHeatmap::default(), Vec::new()),
            "result from acct1 must never publish after switching to acct2 even for the same friend ID"
        );
    }

    #[test]
    fn owner_presence_requires_confirmed_signed_in_account_identity() {
        use crate::state::{VrchatDriverShown, VrchatRunShown};
        use orbiters_core::launcher::Presence;

        let other = "usr_99999999-9999-9999-9999-999999999999";
        let mut s = snapshot();

        // No VRChat running, live roster -> observable offline.
        assert_eq!(owner_presence_of(&s, &[], ME, true), (true, false));

        // Running VRChat without any roster proof -> NOT online and NOT falsely observable offline.
        s.vrchat.running = true;
        assert_eq!(owner_presence_of(&s, &[], ME, true), (false, false));

        // Another account running and proven by its own log -> ME is NOT online, and observable offline.
        let other_run = VrchatRunShown {
            pid: 42,
            logged: true,
            signed_out: false,
            account_id: Some(other.into()),
            driver: VrchatDriverShown::Person,
            ..Default::default()
        };
        assert_eq!(owner_presence_of(&s, &[other_run.clone()], ME, true), (true, false));

        // Signed-out VRChat run -> NOT online, observable offline.
        let signed_out_run = VrchatRunShown {
            pid: 43,
            logged: true,
            signed_out: true,
            account_id: None,
            driver: VrchatDriverShown::Person,
            ..Default::default()
        };
        assert_eq!(owner_presence_of(&s, &[signed_out_run], ME, true), (true, false));

        // Agent-driven VRChat on ME's account -> does not count as the person playing.
        let agent_run = VrchatRunShown {
            pid: 44,
            logged: true,
            signed_out: false,
            account_id: Some(ME.into()),
            driver: VrchatDriverShown::Agent { session: "main".into() },
            ..Default::default()
        };
        assert_eq!(owner_presence_of(&s, &[agent_run], ME, true), (true, false));

        // Person-driven VRChat proven to be ME -> confirmed online!
        let me_run = VrchatRunShown {
            pid: 45,
            logged: true,
            signed_out: false,
            account_id: Some(ME.into()),
            driver: VrchatDriverShown::Person,
            ..Default::default()
        };
        assert_eq!(owner_presence_of(&s, &[other_run, me_run], ME, true), (true, true));

        // Website-only friend is NOT in-game; live `me` in-game counts when signed in.
        let mut s2 = snapshot();
        let mut l = (*s2.launcher).clone();
        l.me = Some(Friend { id: ME.into(), name: "Me".into(), presence: Presence::InGame, ..Default::default() });
        s2.launcher.set(l);
        assert_eq!(owner_presence_of(&s2, &[], ME, true), (true, true));
        assert_eq!(owner_presence_of(&s2, &[], ME, false), (false, false), "stale/disconnected roster does not prove owner online");
    }

    #[test]
    fn presence_writer_flushes_last_transition_after_silence_and_reopens_cleanly() {
        use orbiters_core::history_store;
        use orbiters_core::presence_history::Interval;

        let account = format!("usr_{}", uuid::Uuid::new_v4());
        let friend_id = format!("usr_{}", uuid::Uuid::new_v4());
        let db_path = history_store::file(&account);
        let t0 = now() - 7200;
        let read = |at: i64| history_store::Reader::open(&db_path, &account).and_then(|mut r| r.raw(&friend_id, at).ok());

        {
            let writer = PresenceWriter::start(Duration::from_millis(40), false);
            for t in [t0, t0 + 60] {
                writer.send(PresenceWriterMsg::Observe {
                    account: account.clone(),
                    now_ts: t,
                    friends: vec![(friend_id.clone(), true)],
                    owner_observable: true,
                    owner_online: false,
                });
            }
            // Total silence after the last observation: timer MUST flush without any unrelated event!
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut flushed = false;
            while Instant::now() < deadline {
                if read(t0 + 120).is_some_and(|raw| raw.friend_sessions == vec![Interval::new(t0, t0 + 60)]) {
                    flushed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(flushed, "last transition followed by silence must flush via timer");
            // Drop closes writer cleanly.
        }

        // Reopen with a brand-new writer 1 hour later: prior span preserved and gap NOT bridged.
        {
            let writer2 = PresenceWriter::start(Duration::from_millis(40), false);
            writer2.send(PresenceWriterMsg::Observe {
                account: account.clone(),
                now_ts: t0 + 3600,
                friends: vec![(friend_id.clone(), false)],
                owner_observable: true,
                owner_online: false,
            });
            let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(1);
            writer2.send(PresenceWriterMsg::Flush { ack: ack_tx });
            ack_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        let raw = read(t0 + 3600).unwrap();
        assert_eq!(raw.earliest_known, Some(t0));
        assert_eq!(raw.friend_sessions, vec![Interval::new(t0, t0 + 60)]);
        assert_eq!(raw.friend_observed, vec![Interval::new(t0, t0 + 60), Interval::new(t0 + 3600, t0 + 3600)].into_iter().filter(|iv| iv.len() > 0).collect::<Vec<_>>());
    }

    /// A sign-out, and a quit, end everyone's session in the table itself, which is all that device sync sends and an earlier version reads.
    #[test]
    fn a_sign_out_and_a_quit_leave_nobody_online_in_the_history() {
        use orbiters_core::history_store;
        let account = format!("usr_{}", uuid::Uuid::new_v4());
        let friends: Vec<(String, bool)> = (0..3).map(|_| (format!("usr_{}", uuid::Uuid::new_v4()), true)).collect();
        let t0 = now() - 7200;
        let look = |now_ts| PresenceWriterMsg::Observe { account: account.clone(), now_ts, friends: friends.clone(), owner_observable: true, owner_online: false };
        let count = |sql: &str| history_store::open(&history_store::file(&account)).unwrap().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        let writer = PresenceWriter::start(Duration::from_secs(600), false);
        let written = |writer: &PresenceWriter| {
            let (ack, done) = std::sync::mpsc::sync_channel(1);
            writer.send(PresenceWriterMsg::Flush { ack });
            done.recv_timeout(Duration::from_secs(20)).unwrap();
        };
        writer.send(look(t0));
        written(&writer);
        writer.send(look(t0 + 60));
        written(&writer);
        assert_eq!(count("SELECT count(*) FROM open_now WHERE user_idx > 0"), 3);
        writer.send(PresenceWriterMsg::Terminate { now_ts: t0 + 90 });
        written(&writer);
        assert_eq!(count("SELECT count(*) FROM open_now"), 0);
        assert_eq!(count(&format!("SELECT count(*) FROM sessions WHERE start_at = {t0} AND end_at = {t0} + 60")), 3);
        writer.send(look(t0 + 600));
        writer.send(look(t0 + 660));
        drop(writer);
        assert_eq!(count("SELECT count(*) FROM open_now"), 0);
        assert_eq!(count(&format!("SELECT count(*) FROM sessions WHERE start_at = {t0} + 600 AND end_at = {t0} + 660")), 3);
    }

    /// Batch 1235: what goes into the other tools' databases never came from one: a list read from a tool, or one that does not follow
    /// VRChat, is not taken down.
    #[test]
    fn only_the_signed_in_live_list_is_taken_down_for_the_other_tools() {
        use orbiters_core::launcher::DatabaseApp;
        const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        s.launcher.source = Source::SignedIn { user_id: ME.into(), name: "Me".into() };
        assert_eq!(journal_account(&s), Some(ME));
        s.launcher.kept = Some(1);
        assert_eq!(journal_account(&s), None, "a kept list");
        s.launcher.kept = None;
        for app in [DatabaseApp::Vrcx, DatabaseApp::Vrcx0, DatabaseApp::Vrcx0Nanashi, DatabaseApp::VrcNext] {
            s.launcher.source = Source::Database { app, read_at: 1, following: true, account: ME.into() };
            assert_eq!(account_of(&s), Some(ME), "on show, live");
            assert_eq!(journal_account(&s), None, "but a tool's own");
        }
    }

    /// Batch 1235: what the friends did in the last moment before a quit is in the account's history when the app has gone, once, also when the
    /// mirror's thread was writing it at the same time; a history that refuses it keeps it waiting.
    #[test]
    fn friends_changes_still_waiting_at_a_quit_are_written_then() {
        use orbiters_core::friend_journal::{self as journal, Event, Kind};
        use orbiters_core::history_store as hs;
        const ME: &str = "usr_00000000-0000-4000-8000-00000b1235ff";
        let now = super::super::unix_ms() as i64;
        let of = |n: i64| Event::new(&format!("usr_00000000-0000-4000-8000-{n:012}"), "Friend", now - n, Kind::Online);
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        // A mirror whose thread never gets to it.
        let (tx, _rx) = std::sync::mpsc::channel();
        let journal = std::sync::Arc::new(std::sync::Mutex::new(Journal::default()));
        ctl.social.locked().history_mirror = Some(HistoryMirror { tx, pending: Default::default(), journal: journal.clone() });
        journal.locked().add(ME, vec![of(1), of(2)], true);
        let kept = || journal::after(&hs::open_account(ME).unwrap(), 0, 100).unwrap().len();
        // A history another program holds for long.
        let mut held: Held = Some((ME.to_string(), hs::open_account(ME).unwrap()));
        held.as_ref().unwrap().1.busy_timeout(Duration::from_millis(10)).unwrap();
        let other = hs::open_account(ME).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        Journal::write(&journal, &mut held);
        assert_eq!(journal.locked().waiting[ME].len(), 2, "refused: it waits");
        other.execute_batch("COMMIT").unwrap();
        assert_eq!(kept(), 0);
        ctl.checkpoint_places();
        assert!(journal.locked().waiting.is_empty());
        assert_eq!(kept(), 2, "written at the quit");
        journal.locked().add(ME, vec![of(2), of(3)], true);
        ctl.checkpoint_places();
        assert_eq!(kept(), 3, "each once");
        // Another writer that does not let go holds the quit up for about a second, and nothing is lost of what waits.
        journal.locked().add(ME, vec![of(4)], true);
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let began = Instant::now();
        ctl.checkpoint_places();
        assert!(began.elapsed() < Duration::from_millis(2_500), "{:?}", began.elapsed());
        assert_eq!(journal.locked().waiting[ME].len(), 1);
        other.execute_batch("COMMIT").unwrap();
        ctl.checkpoint_places();
        assert_eq!(kept(), 4);
    }
}
