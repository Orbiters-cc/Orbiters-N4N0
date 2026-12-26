//! Friend presence heatmap and common presence (batch 1211):
//!
//! - Records online/offline transitions observed by Orbiters - N4N0 in a bounded per-account local SQLite database
//!   (`<config>/social/presence-<hash>.sqlite3`) — both friends' in-game presence and the owner's own VRChat sessions.
//! - Reads historical presence read-only from VRCX, VRCX-0 (`{prefix}_feed_online_offline`, `gamelog_location`,
//!   `gamelog_join_leave`) and VRCNext (`friend_events`, `events`, primary `VRCNData.db` and secondary
//!   `{userId}_VRCNData.db`) through [`crate::vrchat_accounts::open`] with strict per-account ownership checks.
//! - Merges overlapping intervals across sources without double-counting and aggregates into 7×24 local-time slots
//!   (Monday..Sunday × 00:00..23:00), accurately handling time zones, DST transitions, sessions spanning midnight,
//!   and recency weighting (the default 3-month view weights the past 30 days 2×).
//!
//! Nothing of this history leaves the computer.

use crate::locks::*;
use crate::vrchat_accounts;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Number of days in a week (Monday = 0 .. Sunday = 6).
pub const DAYS: usize = 7;
/// Number of hours in a day (00:00 .. 23:00).
pub const HOURS: usize = 24;
/// Total cells in a 7×24 heatmap (`day * 24 + hour`).
pub const CELLS: usize = DAYS * HOURS;

/// Maximum retention window in N4N0's own local presence database (400 days).
pub const MAX_RETENTION_SECS: i64 = 400 * 86_400;
/// Maximum rows kept in N4N0's own local presence database before oldest rows are pruned.
pub const MAX_DB_ROWS: i64 = 200_000;
/// Span kind: recorder was running and able to observe this user's in-game status.
pub const SPAN_OBSERVED: i64 = 0;
/// Span kind: user was confirmed in-game.
pub const SPAN_ONLINE: i64 = 1;
/// Maximum gap between two consecutive live heartbeats that may extend one continuous span (120 s).
/// Larger gaps (app restart, OS sleep, disconnect) terminate the old span and begin a new one.
pub const MAX_HEARTBEAT_GAP_SECS: i64 = 120;
/// Sanity upper bound for a single paired historical session (24 h; guards corrupt external timestamps).
pub(crate) const MAX_PAIRED_SESSION_SECS: i64 = 24 * 3600;
/// Minimum duration for a valid session slice (60 s) so tiny flickers don't distort counts.
pub(crate) const MIN_SESSION_SECS: i64 = 60;
/// Recency window for the default 3-month view (last 30 days weigh 2×).
pub const RECENT_WINDOW_DAYS: i64 = 30;
/// Recency weight applied to the past 30 days in the default 3-month view.
pub const RECENT_WEIGHT: f64 = 2.0;

/// Selectable time period for the presence heatmap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Period {
    Days7,
    Days30,
    /// Last 3 months (90 days), with the past 30 days weighted 2× (default).
    #[default]
    Days90,
    Days180,
    Days365,
    All,
}

impl Period {
    pub const ALL: [Period; 6] = [
        Period::Days7,
        Period::Days30,
        Period::Days90,
        Period::Days180,
        Period::Days365,
        Period::All,
    ];

    /// Length of the period in days, or `None` for all recorded history.
    pub const fn days(self) -> Option<i64> {
        match self {
            Period::Days7 => Some(7),
            Period::Days30 => Some(30),
            Period::Days90 => Some(90),
            Period::Days180 => Some(180),
            Period::Days365 => Some(365),
            Period::All => None,
        }
    }

    /// Whether the past 30 days receive 2× recency weight in this period.
    pub const fn recency_weighted(self) -> bool {
        matches!(self, Period::Days90)
    }
}

/// Which local sources contributed presence data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sources {
    pub n4n0: bool,
    pub vrcx: bool,
    pub vrcx0: bool,
    pub vrcnext: bool,
    /// The recorders after those: a bit each, by its number ([`crate::history_store::Source`]).
    #[serde(default)]
    pub others: u32,
}

impl Sources {
    pub fn any(self) -> bool {
        self.n4n0 || self.vrcx || self.vrcx0 || self.vrcnext || self.others != 0
    }

    /// Whether `source`'s bit is set.
    pub fn has(self, source: crate::history_store::Source) -> bool {
        use crate::history_store::Source;
        match source {
            Source::N4n0 => self.n4n0,
            Source::Vrcx => self.vrcx,
            Source::Vrcx0 => self.vrcx0,
            Source::Vrcnext => self.vrcnext,
            _ => self.others & 1 << source as i64 != 0,
        }
    }
}

/// A half-open UTC time interval `[start, end)` in Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub start: i64,
    pub end: i64,
}

impl Interval {
    pub const fn new(start: i64, end: i64) -> Self {
        Self { start, end }
    }

    pub const fn len(self) -> i64 {
        if self.end > self.start {
            self.end - self.start
        } else {
            0
        }
    }
}

/// A single online/offline transition event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresenceEvent {
    pub at: i64,
    pub online: bool,
    /// Optional known session duration in seconds on an `online == false` event (e.g. VRCX `time` ms).
    pub duration_secs: Option<i64>,
}

/// Aggregated 7×24 heatmap grid (row-major: `day * 24 + hour`, Monday = 0 .. Sunday = 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeatmapGrid {
    /// Visual intensity `0..=255` (`0` = no presence in this slot, or never observed).
    pub intensity: Vec<u8>,
    /// Share of observed time online in this slot over the effective period (`0..=100` %).
    pub share_pct: Vec<u8>,
    /// Total unweighted online minutes in this slot over the period.
    pub raw_minutes: Vec<u32>,
    /// Total unweighted observed minutes in this slot over the period (`0` = unknown / never observed).
    #[serde(default)]
    pub observed_minutes: Vec<u32>,
}

impl Default for HeatmapGrid {
    fn default() -> Self {
        Self {
            intensity: vec![0; CELLS],
            share_pct: vec![0; CELLS],
            raw_minutes: vec![0; CELLS],
            observed_minutes: vec![0; CELLS],
        }
    }
}

impl HeatmapGrid {
    #[inline]
    pub fn index(day: u8, hour: u8) -> usize {
        (day as usize).min(DAYS - 1) * HOURS + (hour as usize).min(HOURS - 1)
    }

    #[inline]
    pub fn intensity_at(&self, day: u8, hour: u8) -> u8 {
        self.intensity.get(Self::index(day, hour)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn share_at(&self, day: u8, hour: u8) -> u8 {
        self.share_pct.get(Self::index(day, hour)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn minutes_at(&self, day: u8, hour: u8) -> u32 {
        self.raw_minutes.get(Self::index(day, hour)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn observed_minutes_at(&self, day: u8, hour: u8) -> u32 {
        self.observed_minutes.get(Self::index(day, hour)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn is_observed(&self, day: u8, hour: u8) -> bool {
        self.observed_minutes_at(day, hour) > 0
    }

    pub fn is_empty(&self) -> bool {
        self.intensity.iter().all(|&v| v == 0)
    }
}

/// Full presence and common-presence view for one friend and period, carried over IPC to desktop and overlay UI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PresenceHeatmap {
    pub person: String,
    pub period: Period,
    pub loading: bool,
    /// True when the past 30 days are weighted 2× (default 3-month view).
    pub weighted_recent: bool,
    pub friend: HeatmapGrid,
    pub overlap: HeatmapGrid,
    /// Number of online sessions of the friend in the selected period.
    pub session_count: u32,
    /// Total unweighted hours the friend was online in the selected period.
    pub friend_hours: f32,
    /// Most active day of the week (`0` = Mon .. `6` = Sun).
    pub peak_day: Option<u8>,
    /// Peak 3-hour window `(start_hour, end_hour)` where `start_hour` is `0..24` and `end_hour` is `1..=24`
    /// (wrapping past midnight when `end_hour < start_hour`, e.g. `(22, 1)` for `22:00–01:00`).
    pub peak_hours: Option<(u8, u8)>,
    /// Common presence overlap percentage (`0..=100`): time both were in VRChat / friend's in-game time
    /// over stretches where both were observable.
    pub overlap_percent: u8,
    /// Total unweighted hours both were online at the same time in the selected period.
    pub overlap_hours: f32,
    /// Best common-presence window `(day, start_hour, end_hour)`.
    pub peak_overlap: Option<(u8, u8, u8)>,
    /// Whether any owner session data exists in this period to compute common presence.
    pub has_owner_data: bool,
    /// Earliest timestamp recorded across available sources (Unix seconds).
    pub collecting_since: Option<i64>,
    /// True when the known history is shorter than the selected period (or empty).
    pub partial_history: bool,
    pub sources: Sources,
    /// Unix seconds when this view was aggregated.
    pub computed_at: i64,
}

/// Raw merged intervals cached per `(account, person)` off the UI thread so period switches are instant.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersonPresenceRaw {
    pub friend_sessions: Vec<Interval>,
    /// Merged UTC stretches during which this friend was actually observable by a recorder.
    pub friend_observed: Vec<Interval>,
    pub owner_sessions: Vec<Interval>,
    /// Merged UTC stretches during which the signed-in owner's VRChat state was actually observable.
    pub owner_observed: Vec<Interval>,
    /// Earliest moment this friend was observable (never pulled back by owner-only or account-wide history).
    pub earliest_known: Option<i64>,
    pub sources: Sources,
}

/// Where an account's local presence SQLite database lives.
pub fn db_file(account: &str) -> PathBuf {
    db_file_in(&crate::paths::config_dir(), account)
}

pub fn db_file_in(dir: &Path, account: &str) -> PathBuf {
    dir.join("social").join(format!("presence-{}.sqlite3", vrchat_accounts::friend_hash(account)))
}

/// A confirmed presence or observation coverage span stored in N4N0's local SQLite store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanRecord {
    pub user_id: String,
    pub kind: i64,
    pub start_at: i64,
    pub end_at: i64,
}

/// Live in-memory span tracker for one VRChat account: produces confirmed observation & in-game
/// spans bounded strictly by recorder uptime and live evidence, with zero fabrication across
/// restarts, OS sleeps, disconnects, friend removals, or sign-outs.
#[derive(Default)]
pub struct PresenceTracker {
    account: Option<String>,
    last_at: Option<i64>,
    /// Currently open spans `(user_id, kind) -> (start_at, end_at)`.
    active: HashMap<(String, i64), (i64, i64)>,
}

impl PresenceTracker {
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub fn is_active(&self) -> bool {
        self.account.is_some() && !self.active.is_empty()
    }

    /// Terminates all open spans at their last confirmed timestamp (used on sign-out, disconnect,
    /// stale/loading list, account switch, or shutdown). Never extends timestamps forward.
    pub fn terminate(&mut self) {
        self.account = None;
        self.last_at = None;
        self.active.clear();
    }

    /// Applies one live observation at `now_ts` for `account`.
    ///
    /// - `friends`: slice of `(friend_user_id, is_in_game)` for every non-service friend on the live roster.
    ///   First offline observations and website-only friends get `SPAN_OBSERVED` (not `SPAN_ONLINE`).
    ///   Friends removed from `friends` immediately have their open spans ended at their previous confirmed timestamp.
    /// - `owner_observable`: true when the owner's VRChat status is provably observable.
    /// - `owner_online`: true ONLY when confirmed evidence proves `account` itself is in VRChat.
    ///
    /// Returns the created/extended [`SpanRecord`]s to persist.
    pub fn observe(
        &mut self,
        account: &str,
        now_ts: i64,
        friends: &[(String, bool)],
        owner_observable: bool,
        owner_online: bool,
    ) -> Vec<SpanRecord> {
        if self.account.as_deref() != Some(account) {
            self.account = Some(account.to_string());
            self.last_at = None;
            self.active.clear();
        }
        // Any gap larger than MAX_HEARTBEAT_GAP_SECS (sleep, pause, clock jump) ends prior spans cleanly.
        if let Some(prev) = self.last_at {
            if now_ts < prev || now_ts - prev > MAX_HEARTBEAT_GAP_SECS {
                self.active.clear();
            }
        }

        let mut want: std::collections::HashSet<(String, i64)> = std::collections::HashSet::with_capacity(friends.len() * 2 + 2);
        for (fid, in_game) in friends {
            if !vrchat_accounts::is_user_id(fid) || crate::service_accounts::is_service(fid) {
                continue;
            }
            want.insert((fid.clone(), SPAN_OBSERVED));
            if *in_game {
                want.insert((fid.clone(), SPAN_ONLINE));
            }
        }
        if owner_observable && vrchat_accounts::is_user_id(account) {
            want.insert((account.to_string(), SPAN_OBSERVED));
            if owner_online {
                want.insert((account.to_string(), SPAN_ONLINE));
            }
        }

        // Drop any span no longer supported by live evidence (went offline, removed from roster, or unproven).
        self.active.retain(|k, _| want.contains(k));

        let mut out = Vec::with_capacity(want.len());
        for key in want {
            let entry = self.active.entry(key.clone()).or_insert((now_ts, now_ts));
            if now_ts > entry.1 {
                entry.1 = now_ts;
            }
            out.push(SpanRecord {
                user_id: key.0,
                kind: key.1,
                start_at: entry.0,
                end_at: entry.1,
            });
        }
        self.last_at = Some(now_ts);
        out
    }

    /// Extends all currently active live spans to `now_ts` if within [`MAX_HEARTBEAT_GAP_SECS`].
    /// If the gap exceeds [`MAX_HEARTBEAT_GAP_SECS`] (e.g. OS sleep), terminates active spans instead of bridging.
    pub fn heartbeat(&mut self, now_ts: i64) -> Option<(String, Vec<SpanRecord>)> {
        let acct = self.account.clone()?;
        let prev = self.last_at?;
        if self.active.is_empty() || now_ts <= prev {
            return None;
        }
        if now_ts - prev > MAX_HEARTBEAT_GAP_SECS {
            self.active.clear();
            self.last_at = None;
            return None;
        }
        let mut out = Vec::with_capacity(self.active.len());
        for ((uid, kind), (start_at, end_at)) in &mut self.active {
            *end_at = now_ts;
            out.push(SpanRecord {
                user_id: uid.clone(),
                kind: *kind,
                start_at: *start_at,
                end_at: *end_at,
            });
        }
        self.last_at = Some(now_ts);
        Some((acct, out))
    }
}

/// Opens (or creates) N4N0's own local presence SQLite database for writing/reading.
pub fn open_store(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    const SCHEMA: &str = "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS presence_events (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL, at INTEGER NOT NULL, online INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS idx_presence_user_at ON presence_events (user_id, at); CREATE INDEX IF NOT EXISTS idx_presence_at ON presence_events (at); CREATE TABLE IF NOT EXISTS presence_spans (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL, kind INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS idx_spans_user_kind_start ON presence_spans (user_id, kind, start_at); CREATE INDEX IF NOT EXISTS idx_spans_end ON presence_spans (end_at);"; // i18n: not shown (SQL)
    // Switching a fresh database into WAL mode can return SQLITE_BUSY without waiting on busy_timeout
    // when two connections open the same brand-new file simultaneously; retry briefly on busy/locked.
    let mut attempt = 0u32;
    loop {
        match conn.execute_batch(SCHEMA) {
            Ok(()) => break,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) && attempt < 20 =>
            {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(15 * u64::from(attempt.min(5))));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(conn)
}

/// Records when N4N0 first began observing presence for this account (idempotent).
pub fn ensure_collecting_since(conn: &Connection, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('collecting_since', ?1)", // i18n: not shown (SQL)
        params![now.to_string()],
    )?;
    Ok(())
}

/// Returns the timestamp when N4N0 began recording presence in this database, if set.
pub fn collecting_since(conn: &Connection) -> Option<i64> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'collecting_since'", // i18n: not shown (SQL)
        [],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| s.parse::<i64>().ok())
}

/// Appends a batch of `(user_id, unix_secs, online)` transitions in a single immediate transaction.
pub fn record_transitions(conn: &mut Connection, now: i64, events: &[(String, i64, bool)]) -> rusqlite::Result<usize> {
    if events.is_empty() {
        ensure_collecting_since(conn, now)?;
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('collecting_since', ?1)", // i18n: not shown (SQL)
        params![now.to_string()],
    )?;
    let mut inserted = 0usize;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO presence_events (user_id, at, online) VALUES (?1, ?2, ?3)", // i18n: not shown (SQL)
        )?;
        for (user_id, at, online) in events {
            if !vrchat_accounts::is_user_id(user_id) {
                continue;
            }
            stmt.execute(params![user_id, at, i64::from(*online)])?;
            inserted += 1;
        }
    }
    if inserted > 0 {
        enforce_row_cap_tx(&tx, MAX_DB_ROWS)?;
    }
    tx.commit()?;
    Ok(inserted)
}

/// Upserts confirmed `(user_id, kind, start_at, end_at)` spans in a single immediate transaction,
/// extending existing open spans with the same `(user_id, kind, start_at)` in place and enforcing [`MAX_DB_ROWS`].
pub fn record_spans(conn: &mut Connection, now: i64, spans: &[SpanRecord]) -> rusqlite::Result<usize> {
    record_spans_capped(conn, now, spans, MAX_DB_ROWS)
}

/// [`record_spans`] with an explicit row cap (for tests verifying bounded growth).
pub fn record_spans_capped(conn: &mut Connection, now: i64, spans: &[SpanRecord], max_rows: i64) -> rusqlite::Result<usize> {
    if spans.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('collecting_since', ?1)", // i18n: not shown (SQL)
        params![now.to_string()],
    )?;
    let mut written = 0usize;
    let mut inserted_new = 0usize;
    {
        let mut find_stmt = tx.prepare_cached(
            "SELECT id, end_at FROM presence_spans WHERE user_id = ?1 AND kind = ?2 AND start_at = ?3 ORDER BY id DESC LIMIT 1", // i18n: not shown (SQL)
        )?;
        let mut upd_stmt = tx.prepare_cached(
            "UPDATE presence_spans SET end_at = ?1 WHERE id = ?2", // i18n: not shown (SQL)
        )?;
        let mut ins_stmt = tx.prepare_cached(
            "INSERT INTO presence_spans (user_id, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", // i18n: not shown (SQL)
        )?;
        for s in spans {
            if !vrchat_accounts::is_user_id(&s.user_id) || s.end_at < s.start_at {
                continue;
            }
            let existing: Option<(i64, i64)> = find_stmt
                .query_row(params![&s.user_id, s.kind, s.start_at], |r| Ok((r.get(0)?, r.get(1)?)))
                .ok();
            match existing {
                Some((id, prev_end)) => {
                    if s.end_at > prev_end {
                        upd_stmt.execute(params![s.end_at, id])?;
                    }
                    written += 1;
                }
                None => {
                    ins_stmt.execute(params![&s.user_id, s.kind, s.start_at, s.end_at])?;
                    written += 1;
                    inserted_new += 1;
                }
            }
        }
    }
    if inserted_new > 0 {
        enforce_row_cap_tx(&tx, max_rows)?;
    }
    tx.commit()?;
    Ok(written)
}

fn enforce_row_cap_tx(conn: &Connection, max_rows: i64) -> rusqlite::Result<usize> {
    let max_rows = max_rows.max(1);
    let ev_count: i64 = conn.query_row("SELECT COUNT(*) FROM presence_events", [], |r| r.get(0)).unwrap_or(0); // i18n: not shown (SQL)
    let sp_count: i64 = conn.query_row("SELECT COUNT(*) FROM presence_spans", [], |r| r.get(0)).unwrap_or(0); // i18n: not shown (SQL)
    let total = ev_count + sp_count;
    if total <= max_rows {
        return Ok(0);
    }
    let mut excess = total - max_rows;
    let mut removed = 0usize;
    if ev_count > 0 && excess > 0 {
        let drop_ev = excess.min(ev_count);
        removed += conn.execute(
            "DELETE FROM presence_events WHERE id IN (SELECT id FROM presence_events ORDER BY at ASC, id ASC LIMIT ?1)", // i18n: not shown (SQL)
            params![drop_ev],
        )?;
        excess -= drop_ev;
    }
    if sp_count > 0 && excess > 0 {
        let drop_sp = excess.min(sp_count);
        removed += conn.execute(
            "DELETE FROM presence_spans WHERE id IN (SELECT id FROM presence_spans ORDER BY end_at ASC, id ASC LIMIT ?1)", // i18n: not shown (SQL)
            params![drop_sp],
        )?;
    }
    Ok(removed)
}

/// Prunes rows older than [`MAX_RETENTION_SECS`] and keeps total rows bounded by [`MAX_DB_ROWS`].
pub fn prune_store(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    let cutoff = now.saturating_sub(MAX_RETENTION_SECS);
    let mut removed = conn.execute("DELETE FROM presence_events WHERE at < ?1", params![cutoff])?; // i18n: not shown (SQL)
    removed += conn.execute("DELETE FROM presence_spans WHERE end_at < ?1", params![cutoff])?; // i18n: not shown (SQL)
    let _ = conn.execute("UPDATE presence_spans SET start_at = ?1 WHERE start_at < ?1 AND end_at >= ?1", params![cutoff]); // i18n: not shown (SQL)
    removed += enforce_row_cap_tx(conn, MAX_DB_ROWS)?;
    Ok(removed)
}

/// Reads confirmed `(online_intervals, observed_intervals, first_seen_at)` for `user_id` from `presence_spans`.
pub fn read_store_spans(conn: &Connection, user_id: &str) -> (Vec<Interval>, Vec<Interval>, Option<i64>) {
    let mut online = Vec::new();
    let mut observed = Vec::new();
    let mut first_seen: Option<i64> = None;
    if let Ok(mut q) = conn.prepare(
        "SELECT kind, start_at, end_at FROM presence_spans WHERE user_id = ?1 ORDER BY start_at ASC, id ASC", // i18n: not shown (SQL)
    ) {
        if let Ok(rows) = q.query_map([user_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
            for (kind, start_at, end_at) in rows.flatten() {
                if start_at > 0 {
                    first_seen = Some(first_seen.map_or(start_at, |e| e.min(start_at)));
                }
                if end_at > start_at {
                    let iv = Interval::new(start_at, end_at);
                    if kind == SPAN_ONLINE {
                        online.push(iv);
                        observed.push(iv);
                    } else if kind == SPAN_OBSERVED {
                        observed.push(iv);
                    }
                }
            }
        }
    }
    (merge_intervals(online, 0), merge_intervals(observed, 0), first_seen)
}

/// Reads the latest known `(online, at)` state for every `user_id` in N4N0's store.
pub fn latest_states(conn: &Connection) -> HashMap<String, (bool, i64)> {
    let mut out = HashMap::new();
    let sql = "SELECT e.user_id, e.online, e.at FROM presence_events e JOIN (SELECT user_id, MAX(id) AS m FROM presence_events GROUP BY user_id) l ON e.id = l.m"; // i18n: not shown (SQL)
    if let Ok(mut q) = conn.prepare(sql) {
        if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
            for (user_id, online, at) in rows.flatten() {
                out.insert(user_id, (online != 0, at));
            }
        }
    }
    out
}

/// Reads the latest known `(online, at)` state for every `user_id` from a store file path (read-only).
pub fn read_latest_states(path: &Path) -> HashMap<String, (bool, i64)> {
    vrchat_accounts::open(path).map(|conn| latest_states(&conn)).unwrap_or_default()
}

/// Reads presence transition events for `user_id` from N4N0's own store (ordered oldest first).
pub fn read_store_events(conn: &Connection, user_id: &str, since: Option<i64>) -> Vec<PresenceEvent> {
    let mut out = Vec::new();
    if let Some(s) = since {
        // Include the last event strictly before `s` so a session that started before `s` is clipped accurately.
        if let Ok(mut q) = conn.prepare(
            "SELECT at, online FROM presence_events WHERE user_id = ?1 AND at < ?2 ORDER BY at DESC, id DESC LIMIT 1", // i18n: not shown (SQL)
        ) {
            if let Ok(row) = q.query_row(params![user_id, s], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                out.push(PresenceEvent { at: row.0, online: row.1 != 0, duration_secs: None });
            }
        }
        if let Ok(mut q) = conn.prepare(
            "SELECT at, online FROM presence_events WHERE user_id = ?1 AND at >= ?2 ORDER BY at ASC, id ASC", // i18n: not shown (SQL)
        ) {
            if let Ok(rows) = q.query_map(params![user_id, s], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                for (at, online) in rows.flatten() {
                    out.push(PresenceEvent { at, online: online != 0, duration_secs: None });
                }
            }
        }
    } else if let Ok(mut q) = conn.prepare(
        "SELECT at, online FROM presence_events WHERE user_id = ?1 ORDER BY at ASC, id ASC", // i18n: not shown (SQL)
    ) {
        if let Ok(rows) = q.query_map(params![user_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
            for (at, online) in rows.flatten() {
                out.push(PresenceEvent { at, online: online != 0, duration_secs: None });
            }
        }
    }
    out
}

/// Converts chronological Online/Offline transitions into merged [`Interval`]s without fixed 2 h / 18 h guesses.
///
/// - Paired `Online -> Offline` sessions are accepted (if `Offline` carries an explicit `duration_secs` shorter than
///   `end - start`, that explicit duration is honoured; if `uptime` is supplied, the session never extends past the
///   containing uptime stretch).
/// - An orphan `Offline` carrying `duration_secs` reconstructs `[at - dur, at]`.
/// - An unmatched `Online` (followed by another `Online`, or trailing at EOF) NEVER manufactures a fixed 2 h or 18 h
///   duration: it extends ONLY within an explicit containing `uptime` interval if provided, otherwise yields nothing.
pub fn events_to_intervals_with_uptime(events: &[PresenceEvent], uptime: Option<&[Interval]>, now: i64) -> Vec<Interval> {
    let mut sorted: Vec<PresenceEvent> = events.to_vec();
    sorted.sort_by_key(|e| e.at);

    let uptime_end_at = |t: i64| -> Option<i64> {
        let spans = uptime?;
        spans.iter().find(|u| u.start <= t && t < u.end).map(|u| u.end)
    };

    let mut out = Vec::new();
    let mut open_start: Option<i64> = None;

    for ev in sorted {
        if ev.at > now + 300 {
            continue;
        }
        if ev.online {
            if let Some(prev) = open_start {
                // Previous Online had no Offline before another Online arrived:
                // only count up to the end of an explicit uptime span containing `prev` (no fixed 2 h guess).
                if let Some(u_end) = uptime_end_at(prev) {
                    let end = u_end.min(ev.at).min(now);
                    if end - prev >= MIN_SESSION_SECS {
                        out.push(Interval::new(prev, end));
                    }
                }
            }
            open_start = Some(ev.at);
        } else if let Some(start) = open_start.take() {
            let raw_end = ev.at.min(now);
            let mut eff_start = start;
            if let Some(dur) = ev.duration_secs.filter(|&d| d >= MIN_SESSION_SECS) {
                let capped = dur.min(MAX_PAIRED_SESSION_SECS);
                let dur_start = raw_end - capped;
                if dur_start > start + 300 {
                    eff_start = dur_start;
                }
            }
            let max_end = match uptime_end_at(eff_start) {
                Some(u_end) => raw_end.min(u_end),
                None if uptime.is_some() => eff_start,
                None => raw_end.min(eff_start + MAX_PAIRED_SESSION_SECS),
            };
            if max_end - eff_start >= MIN_SESSION_SECS {
                out.push(Interval::new(eff_start, max_end));
            }
        } else if let Some(dur) = ev.duration_secs.filter(|&d| d >= MIN_SESSION_SECS) {
            let capped = dur.min(MAX_PAIRED_SESSION_SECS);
            let end = ev.at.min(now);
            let start = end - capped;
            if end - start >= MIN_SESSION_SECS {
                out.push(Interval::new(start, end));
            }
        }
    }

    if let Some(start) = open_start {
        // Trailing unmatched Online: only extends within explicit recorder uptime (no 2 h / 18 h guess).
        if let Some(u_end) = uptime_end_at(start) {
            let end = u_end.min(now);
            if end - start >= MIN_SESSION_SECS {
                out.push(Interval::new(start, end));
            }
        }
    }

    merge_intervals(out, 0)
}

/// Convenience wrapper for [`events_to_intervals_with_uptime`] with no external uptime spans.
pub fn events_to_intervals(events: &[PresenceEvent], now: i64, _currently_online: bool) -> Vec<Interval> {
    events_to_intervals_with_uptime(events, None, now)
}

/// Merges overlapping or nearby (`<= gap_secs`) intervals into sorted, disjoint intervals.
pub fn merge_intervals(mut intervals: Vec<Interval>, gap_secs: i64) -> Vec<Interval> {
    intervals.retain(|iv| iv.end > iv.start);
    if intervals.is_empty() {
        return intervals;
    }
    intervals.sort_by_key(|iv| (iv.start, iv.end));
    let mut merged: Vec<Interval> = Vec::with_capacity(intervals.len());
    for iv in intervals {
        if let Some(last) = merged.last_mut() {
            if iv.start <= last.end.saturating_add(gap_secs) {
                if iv.end > last.end {
                    last.end = iv.end;
                }
                continue;
            }
        }
        merged.push(iv);
    }
    merged
}

/// Computes the sorted, disjoint intersection of two sorted, disjoint interval slices.
pub fn intersect_intervals(a: &[Interval], b: &[Interval]) -> Vec<Interval> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let start = a[i].start.max(b[j].start);
        let end = a[i].end.min(b[j].end);
        if end > start {
            out.push(Interval::new(start, end));
        }
        if a[i].end < b[j].end {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Clips sorted merged intervals to `[window_start, window_end)`.
pub fn clip_intervals(intervals: &[Interval], window_start: i64, window_end: i64) -> Vec<Interval> {
    if window_end <= window_start {
        return Vec::new();
    }
    intervals
        .iter()
        .filter_map(|iv| {
            let s = iv.start.max(window_start);
            let e = iv.end.min(window_end);
            (e > s).then_some(Interval::new(s, e))
        })
        .collect()
}

/// Data extracted from a single external database (VRCX, VRCX-0, or VRCNext).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalPresence {
    pub friend_intervals: Vec<Interval>,
    pub friend_observed: Vec<Interval>,
    pub owner_intervals: Vec<Interval>,
    pub owner_observed: Vec<Interval>,
    pub earliest: Option<i64>,
    pub had_any_table: bool,
}

// SQLite keeps each value's own storage type whatever the column says, and the tools mix them: VRCX writes `time` as
// '' (text) on every Online row and a number on Offline rows. A strict typed read fails such a row, and `flatten()`
// then drops it silently; until batch 1211 that dropped every VRCX Online row. These read any storage type.

fn text_col(r: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(i)? {
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(x) => x.to_string(),
        ValueRef::Null | ValueRef::Blob(_) => String::new(),
    })
}

fn int_col(r: &rusqlite::Row, i: usize) -> rusqlite::Result<i64> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(i)? {
        ValueRef::Integer(n) => n,
        ValueRef::Real(x) if x.is_finite() => x as i64,
        ValueRef::Text(t) => std::str::from_utf8(t).ok().and_then(|s| s.trim().parse::<f64>().ok()).filter(|x| x.is_finite()).map_or(0, |x| x as i64),
        _ => 0,
    })
}

/// A recorder (VRCX, VRCX-0, VRCNext) is taken as running between two of its own real-time rows (any friend, any kind:
/// online, offline, place, status, avatar) at most this far apart. A longer silence is a time it may have been closed:
/// what happened then is unknown, never offline and never online. With a full friends list a VRCX that runs day and
/// night comes out as running nearly all of the time at one hour (batch 1211 live read).
pub const RECORDER_GAP_SECS: i64 = 3600;
/// A duration the recorder measured itself (VRCX's `time` on an Offline row) agrees with its Online→Offline span within
/// this: it watched the friend the whole time, whatever the span's length.
const MEASURED_AGREES_SECS: i64 = 600;
/// Upper bound for a duration a recorder measured itself (guards corrupt values; real AFK sessions run for days).
const MAX_MEASURED_SECS: i64 = 14 * 86_400;

/// A timestamp as VRCX, VRCX-0 and VRCNext write it (RFC 3339, any number of fraction digits). Unlike
/// [`crate::launcher_feed::seconds`] a date alone is refused: placed at midnight it would be a made-up hour.
pub fn recorded_at(s: &str) -> Option<i64> {
    time::OffsetDateTime::parse(s.trim(), &time::format_description::well_known::Rfc3339).ok().map(|t| t.unix_timestamp())
}

/// A recorder's running stretches from the times of its own real-time rows: consecutive rows at most `gap` apart are one
/// stretch, from the first of them to the last.
pub fn uptime_from_rows(mut at: Vec<i64>, gap: i64) -> Vec<Interval> {
    at.sort_unstable();
    let mut out: Vec<Interval> = Vec::new();
    for t in at {
        match out.last_mut() {
            Some(last) if t - last.end <= gap => last.end = last.end.max(t),
            _ => out.push(Interval::new(t, t)),
        }
    }
    out.retain(|iv| iv.end > iv.start);
    out
}

/// `a` without `b` (both sorted and disjoint).
pub fn subtract_intervals(a: &[Interval], b: &[Interval]) -> Vec<Interval> {
    let mut out = Vec::new();
    let mut j = 0;
    for iv in a {
        let mut start = iv.start;
        while j < b.len() && b[j].end <= start {
            j += 1;
        }
        let mut k = j;
        while k < b.len() && b[k].start < iv.end {
            if b[k].start > start {
                out.push(Interval::new(start, b[k].start));
            }
            start = start.max(b[k].end);
            k += 1;
        }
        if iv.end > start {
            out.push(Interval::new(start, iv.end));
        }
    }
    out
}

/// What one person's transitions, as one recorder wrote them, prove.
#[derive(Clone, Debug, Default, PartialEq)]
struct PersonEvidence {
    /// Online time the recorder measured itself (its duration agrees with the span, or a duration alone).
    measured: Vec<Interval>,
    /// Online→Offline spans the recorder did not measure: online only where the recorder ran ([`RECORDER_GAP_SECS`]).
    candidates: Vec<Interval>,
    /// An Online followed by another Online: the Offline between was missed, so that stretch is unknown for this person.
    unknown: Vec<Interval>,
    first_seen: Option<i64>,
}

/// `last_seen` is the recorder's last row of any kind about this person (a place, a status, an avatar…), and
/// `currently_online` whether the friends list says they are online now.
fn person_evidence(events: &mut [PresenceEvent], now: i64, last_seen: Option<i64>, currently_online: bool) -> PersonEvidence {
    events.sort_by_key(|e| e.at);
    let mut ev = PersonEvidence::default();
    let mut open: Option<i64> = None;
    for e in events.iter().filter(|e| e.at > 0 && e.at <= now + 300) {
        let at = e.at.min(now);
        ev.first_seen.get_or_insert(at);
        let measured = e.duration_secs.filter(|&d| d >= MIN_SESSION_SECS).map(|d| d.min(MAX_MEASURED_SECS));
        if e.online {
            if let Some(prev) = open {
                ev.unknown.push(Interval::new(prev, at));
            }
            open = Some(at);
            continue;
        }
        match (open.take(), measured) {
            (Some(on), Some(d)) if (at - on - d).abs() <= MEASURED_AGREES_SECS || d > at - on => {
                ev.measured.push(Interval::new(on, at));
            }
            (Some(on), Some(d)) => {
                // The recorder lost count part way (it restarted): what it measured is sure, the rest where it ran.
                ev.measured.push(Interval::new(at - d, at));
                ev.candidates.push(Interval::new(on, at - d));
            }
            (Some(on), None) => ev.candidates.push(Interval::new(on, at)),
            (None, Some(d)) => ev.measured.push(Interval::new(at - d, at)),
            (None, None) => {}
        }
    }
    if let Some(on) = open {
        // Online at the recorder's last word on them. A recorder stops writing about someone who leaves the friends list,
        // Offline included, so silence after that proves nothing: online up to its last row about them, unknown after.
        // Online now (the friends list says so) carries on to now, unless that Online is too old to be one session.
        let until = if currently_online && now - on <= MAX_MEASURED_SECS {
            now
        } else {
            last_seen.unwrap_or(on).clamp(on, now)
        };
        ev.candidates.push(Interval::new(on, until));
        ev.unknown.push(Interval::new(until, now));
    }
    if let Some(first) = ev.measured.iter().map(|iv| iv.start).min() {
        ev.first_seen = Some(ev.first_seen.map_or(first, |f| f.min(first)));
    }
    ev
}

/// One recorder's view of a person: online intervals and the stretches in which that person was observed.
fn person_view(ev: &PersonEvidence, uptime: &[Interval], now: i64) -> (Vec<Interval>, Vec<Interval>) {
    let candidates = merge_intervals(ev.candidates.clone(), 0);
    let mut online = intersect_intervals(&candidates, uptime);
    online.extend(ev.measured.iter().copied());
    let online: Vec<Interval> = merge_intervals(online, 0).into_iter().filter(|iv| iv.len() >= MIN_SESSION_SECS).collect();
    let Some(first) = ev.first_seen else { return (online, Vec::new()) };
    let unknown = merge_intervals(ev.unknown.clone(), 0);
    let mut observed = subtract_intervals(&clip_intervals(uptime, first, now), &unknown);
    observed.extend(online.iter().copied());
    (online.clone(), merge_intervals(observed, 0))
}

/// Times of every row of `table` (its `column`) that parse ([`recorded_at`]) into `out`, and the latest of `person`'s own
/// rows (by `who`) into `last_seen`, when the table exists.
fn row_times(db: &Connection, table: &str, column: &str, who: &str, person: &str, out: &mut Vec<i64>, last_seen: &mut Option<i64>) -> bool {
    let sql = format!("SELECT \"{column}\", \"{who}\" FROM \"{table}\""); // i18n: not shown (SQL)
    let Ok(mut q) = db.prepare(&sql) else { return false };
    if let Ok(rows) = q.query_map([], |r| Ok((text_col(r, 0)?, text_col(r, 1)?))) {
        for (at, user) in rows.flatten() {
            let Some(at) = recorded_at(&at) else { continue };
            out.push(at);
            if user == person {
                *last_seen = Some(last_seen.map_or(at, |l| l.max(at)));
            }
        }
    }
    true
}

/// Reads presence history for `person` and owner sessions from a VRCX or VRCX-0 SQLite connection (read-only).
///
/// - `"{prefix}_feed_online_offline"` is per account by its prefix. `person`'s Online→Offline spans count where VRCX
///   was running (its own feed rows of every kind at most [`RECORDER_GAP_SECS`] apart, or a span it measured itself in
///   `time`), with no fixed cap; a missed Offline (Online then Online) leaves that stretch unknown for `person`, and a
///   last Online with no Offline counts up to VRCX's last row about them (unknown after), or to now while they are online.
/// - `gamelog_location` and `gamelog_join_leave` are read ONLY when the table has an `owner_id` column AND `account`
///   resolves to a positive `owners.id` (NEVER `owner_id = 0`, NEVER unscoped legacy tables). Only stays with a positive
///   recorded `time` count. They never count as VRCX running: VRCX writes them from old logs too.
pub fn read_vrcx_presence(
    db: &Connection,
    account: Option<&str>,
    prefix: &str,
    person: &str,
    now: i64,
    currently_online: bool,
) -> ExternalPresence {
    let mut res = ExternalPresence::default();
    if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return res;
    }
    let owner_row = account.and_then(|a| vrchat_accounts::vrcx_owner_row_id(db, a)).filter(|&id| id > 0);

    let mut rows_at: Vec<i64> = Vec::new();
    let mut measured_all: Vec<Interval> = Vec::new();
    let mut person_ev = PersonEvidence::default();
    let mut person_events: Vec<PresenceEvent> = Vec::new();

    // 1. Every friend's transitions (the person's, and everyone's as proof VRCX ran).
    let feed_table = format!("{prefix}_feed_online_offline");
    let has_time = vrchat_accounts::table_has_column(db, &feed_table, "time");
    let feed_sql = if has_time {
        format!("SELECT user_id, created_at, type, time FROM \"{feed_table}\"") // i18n: not shown (SQL)
    } else {
        format!("SELECT user_id, created_at, type, 0 FROM \"{feed_table}\"") // i18n: not shown (SQL)
    };
    if let Ok(mut q) = db.prepare(&feed_sql) {
        res.had_any_table = true;
        let mut by_user: HashMap<String, Vec<PresenceEvent>> = HashMap::new();
        if let Ok(rows) = q.query_map([], |r| Ok((text_col(r, 0)?, text_col(r, 1)?, text_col(r, 2)?, int_col(r, 3)?))) {
            for (uid, at_str, kind, ms) in rows.flatten() {
                let Some(at) = recorded_at(&at_str) else { continue };
                rows_at.push(at);
                let online = kind.eq_ignore_ascii_case("online");
                if !online && !kind.eq_ignore_ascii_case("offline") {
                    continue;
                }
                let duration_secs = (!online && ms > 0).then_some(ms / 1000);
                by_user.entry(uid).or_default().push(PresenceEvent { at, online, duration_secs });
            }
        }
        for (uid, mut events) in by_user {
            if uid == person {
                person_events = events;
                continue;
            }
            measured_all.extend(person_evidence(&mut events, now, None, false).measured);
        }
    }
    // Other real-time feeds of the same account: more proof that VRCX ran, and the person's last row.
    let mut last_seen = person_events.iter().map(|e| e.at).max();
    for kind in ["gps", "status", "avatar", "bio"] {
        row_times(db, &format!("{prefix}_feed_{kind}"), "created_at", "user_id", person, &mut rows_at, &mut last_seen);
    }
    if !person_events.is_empty() {
        person_ev = person_evidence(&mut person_events, now, last_seen, currently_online);
        measured_all.extend(person_ev.measured.iter().copied());
    }

    // 2. Owner's own VRChat world stays from `gamelog_location`: strictly scoped by positive `owner_id`.
    if let Some(oid) = owner_row {
        if vrchat_accounts::table_has_column(db, "gamelog_location", "owner_id") {
            let in_world = if vrchat_accounts::table_has_column(db, "gamelog_location", "world_id") { " AND world_id LIKE 'wrld_%'" } else { "" }; // i18n: not shown (SQL)
            let loc_sql = format!("SELECT created_at, time FROM gamelog_location WHERE owner_id = {oid}{in_world}"); // i18n: not shown (SQL)
            if let Ok(mut q) = db.prepare(&loc_sql) {
                res.had_any_table = true;
                if let Ok(rows) = q.query_map([], |r| Ok((text_col(r, 0)?, int_col(r, 1)?))) {
                    for (at_str, ms) in rows.flatten() {
                        let Some(start) = recorded_at(&at_str) else { continue };
                        // Only visits with a recorded duration (an unclosed visit is never given a made-up length).
                        let secs = ms / 1000;
                        if start <= now && secs >= MIN_SESSION_SECS {
                            let end = (start + secs.min(MAX_PAIRED_SESSION_SECS)).min(now);
                            res.owner_intervals.push(Interval::new(start, end));
                        }
                    }
                }
            }
        }

        // 3. The person in the owner's instance (`gamelog_join_leave`): both were in VRChat. Scoped by positive `owner_id`.
        if vrchat_accounts::table_has_column(db, "gamelog_join_leave", "owner_id") {
            let jl_sql = format!(
                "SELECT created_at, time FROM gamelog_join_leave WHERE user_id = ?1 AND type = 'OnPlayerLeft' AND time > 0 AND owner_id = {oid}" // i18n: not shown (SQL)
            );
            if let Ok(mut q) = db.prepare(&jl_sql) {
                if let Ok(rows) = q.query_map([person], |r| Ok((text_col(r, 0)?, int_col(r, 1)?))) {
                    for (at_str, ms) in rows.flatten() {
                        let Some(left) = recorded_at(&at_str) else { continue };
                        let secs = (ms / 1000).min(MAX_PAIRED_SESSION_SECS);
                        let end = left.min(now);
                        if secs >= MIN_SESSION_SECS && end > 0 {
                            let iv = Interval::new(end - secs, end);
                            person_ev.measured.push(iv);
                            person_ev.first_seen = Some(person_ev.first_seen.map_or(iv.start, |f| f.min(iv.start)));
                            res.owner_intervals.push(iv);
                        }
                    }
                }
            }
        }
    }

    finish_external(res, rows_at, measured_all, &person_ev, now)
}

/// Shared end of the external readers: the recorder's uptime, the person's view, and the owner's observed stretches.
fn finish_external(
    mut res: ExternalPresence,
    rows_at: Vec<i64>,
    measured_all: Vec<Interval>,
    person_ev: &PersonEvidence,
    now: i64,
) -> ExternalPresence {
    let mut up = uptime_from_rows(rows_at, RECORDER_GAP_SECS);
    up.extend(measured_all);
    let uptime = merge_intervals(clip_intervals(&merge_intervals(up, 0), 0, now), 0);

    let (online, observed) = person_view(person_ev, &uptime, now);
    res.friend_intervals = online;
    res.friend_observed = observed;
    res.earliest = person_ev.first_seen.filter(|_| !res.friend_observed.is_empty());

    res.owner_intervals = merge_intervals(res.owner_intervals, 0);
    // The owner's state is known where the recorder ran, from the first to the last stay it recorded for this account.
    if let (Some(first_o), Some(last_o)) = (res.owner_intervals.first(), res.owner_intervals.last()) {
        let mut o_obs = clip_intervals(&uptime, first_o.start, last_o.end.min(now));
        o_obs.extend(res.owner_intervals.iter().copied());
        res.owner_observed = merge_intervals(o_obs, 0);
    }
    res
}

/// Reads presence history for `person` and owner sessions from a VRCNext SQLite connection (read-only).
///
/// `friend_online → friend_offline` spans count where VRCNext was running (its `friend_events` rows of every kind at
/// most [`RECORDER_GAP_SECS`] apart); VRCNext measures no durations. Owner stays are `instance_join` rows with a valid
/// `left_at` (never a made-up length).
pub fn read_vrcnext_presence(db: &Connection, person: &str, now: i64, currently_online: bool) -> ExternalPresence {
    let mut res = ExternalPresence::default();
    let mut rows_at: Vec<i64> = Vec::new();
    let mut person_ev = PersonEvidence::default();
    let mut last_seen: Option<i64> = None;

    if row_times(db, "friend_events", "timestamp", "friend_id", person, &mut rows_at, &mut last_seen) {
        res.had_any_table = true;
    }
    if let Ok(mut q) = db.prepare(
        "SELECT timestamp, type FROM friend_events WHERE friend_id = ?1 AND type IN ('friend_online', 'friend_offline')", // i18n: not shown (SQL)
    ) {
        if let Ok(rows) = q.query_map([person], |r| Ok((text_col(r, 0)?, text_col(r, 1)?))) {
            let mut events: Vec<PresenceEvent> = rows
                .flatten()
                .filter_map(|(at_str, kind)| {
                    recorded_at(&at_str).map(|at| PresenceEvent { at, online: kind == "friend_online", duration_secs: None })
                })
                .collect();
            person_ev = person_evidence(&mut events, now, last_seen, currently_online);
        }
    }

    if let Ok(mut q) = db.prepare(
        "SELECT timestamp, left_at FROM events WHERE type = 'instance_join'", // i18n: not shown (SQL)
    ) {
        res.had_any_table = true;
        if let Ok(rows) = q.query_map([], |r| Ok((text_col(r, 0)?, text_col(r, 1)?))) {
            for (start_str, left_str) in rows.flatten() {
                let Some(start) = recorded_at(&start_str).filter(|&s| s <= now) else { continue };
                // Only visits with an explicit valid exit (never a made-up 20 minutes).
                let Some(left) = recorded_at(&left_str).filter(|&l| l > start) else { continue };
                let end = left.min(start + MAX_PAIRED_SESSION_SECS).min(now);
                if end - start >= MIN_SESSION_SECS {
                    res.owner_intervals.push(Interval::new(start, end));
                }
            }
        }
    }

    finish_external(res, rows_at, Vec::new(), &person_ev, now)
}

/// What one recorder's database proves about one person, for the store (batch 1214): online time, from when they were
/// first seen, and the stretches unknown for them (a missed Offline, silence after their last row).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersonDerived {
    pub user_id: String,
    pub online: Vec<Interval>,
    pub first_seen: Option<i64>,
    pub unknown: Vec<Interval>,
}

/// One recorder's whole history for an account, every person at once (batch 1214): the same evidence as
/// [`read_vrcx_presence`] / [`read_vrcnext_presence`] give for one person, read in one pass instead of one per person.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalAll {
    /// When the recorder ran (its own rows at most [`RECORDER_GAP_SECS`] apart, and what it measured).
    pub uptime: Vec<Interval>,
    pub owner_sessions: Vec<Interval>,
    pub owner_observed: Vec<Interval>,
    pub people: Vec<PersonDerived>,
    pub had_any_table: bool,
    /// A table that is there could not be read whole (a missing column, a busy or damaged file): this read must not
    /// replace or complete anything.
    pub incomplete: bool,
}

/// Whether `db` has the table `name`.
pub(crate) fn has_table(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(())).optional().map(|o| o.is_some()) // i18n: not shown (SQL)
}

/// Runs `sql` (reading `table`), giving each row to `each`. A table that is not there gives no rows; any other failure
/// sets `incomplete`. Whether the table is there.
fn each_row<T>(db: &Connection, table: &str, sql: &str, incomplete: &mut bool, map: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>, mut each: impl FnMut(T)) -> bool {
    match has_table(db, table) {
        Ok(true) => {}
        Ok(false) => return false,
        Err(_) => {
            *incomplete = true;
            return false;
        }
    }
    let Ok(mut q) = db.prepare(sql) else {
        *incomplete = true;
        return true;
    };
    let Ok(rows) = q.query_map([], map) else {
        *incomplete = true;
        return true;
    };
    for row in rows {
        match row {
            Ok(v) => each(v),
            Err(_) => {
                *incomplete = true;
                break;
            }
        }
    }
    true
}

impl ExternalAll {
    /// One person's view, as the per-person readers give it (the store keeps the parts; this puts them together).
    pub fn person(&self, user_id: &str, now: i64) -> (Vec<Interval>, Vec<Interval>, Option<i64>) {
        let Some(p) = self.people.iter().find(|p| p.user_id == user_id) else { return Default::default() };
        let Some(first) = p.first_seen else { return (p.online.clone(), Vec::new(), None) };
        let mut obs = subtract_intervals(&clip_intervals(&self.uptime, first, now), &p.unknown);
        obs.extend(p.online.iter().copied());
        (p.online.clone(), merge_intervals(obs, 0), Some(first))
    }
}

/// Every person's evidence of one recorder, with the recorder's uptime: what [`finish_external`] does for one person.
fn finish_all(res: ExternalAll, rows_at: Vec<i64>, measured_all: Vec<Interval>, people: Vec<(String, PersonEvidence)>, now: i64) -> ExternalAll {
    finish_while(res, rows_at, measured_all, people, now, &mut |_| true).unwrap_or_default()
}

/// When a person was online and whether anything was seen of them, as [`person_view`] says it, without going through all of the uptime for each.
fn person_times(ev: &PersonEvidence, uptime: &[Interval], now: i64) -> (Vec<Interval>, bool) {
    let mut online = ev.measured.clone();
    for c in merge_intervals(ev.candidates.clone(), 0) {
        let ran = &uptime[uptime.partition_point(|u| u.end <= c.start)..];
        online.extend(ran.iter().take_while(|u| u.start < c.end).map(|u| Interval::new(u.start.max(c.start), u.end.min(c.end))));
    }
    let mut online = merge_intervals(online, 0);
    online.retain(|iv| iv.len() >= MIN_SESSION_SECS);
    let Some(first) = ev.first_seen else { return (online, false) };
    let known = subtract_intervals(&clip_intervals(&[Interval::new(first, now)], first, now), &merge_intervals(ev.unknown.clone(), 0));
    let ran = |k: &Interval| uptime.get(uptime.partition_point(|u| u.end <= k.start)).is_some_and(|u| u.start < k.end);
    let seen = !online.is_empty() || known.iter().any(ran);
    (online, seen)
}

/// [`finish_all`], as long as `goes_on`, which is told how many stretches were made of each person.
fn finish_while(mut res: ExternalAll, rows_at: Vec<i64>, measured_all: Vec<Interval>, people: Vec<(String, PersonEvidence)>, now: i64, goes_on: &mut dyn FnMut(usize) -> bool) -> Option<ExternalAll> {
    let mut up = uptime_from_rows(rows_at, RECORDER_GAP_SECS);
    up.extend(measured_all);
    let uptime = merge_intervals(clip_intervals(&merge_intervals(up, 0), 0, now), 0);
    for (user_id, ev) in people {
        let (online, seen) = person_times(&ev, &uptime, now);
        if !goes_on(online.len()) {
            return None;
        }
        if !seen && online.is_empty() {
            continue;
        }
        res.people.push(PersonDerived {
            user_id,
            online,
            first_seen: ev.first_seen.filter(|_| seen),
            unknown: merge_intervals(ev.unknown, 0),
        });
    }
    res.people.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    res.owner_sessions = merge_intervals(std::mem::take(&mut res.owner_sessions), 0);
    if let (Some(first_o), Some(last_o)) = (res.owner_sessions.first(), res.owner_sessions.last()) {
        let mut o_obs = clip_intervals(&uptime, first_o.start, last_o.end.min(now));
        o_obs.extend(res.owner_sessions.iter().copied());
        res.owner_observed = merge_intervals(o_obs, 0);
    }
    res.uptime = uptime;
    Some(res)
}

/// [`read_vrcx_presence`] for every friend of the account at once: VRCX's feeds are read once, not once per person.
/// People are those with rows in the account's `feed_online_offline` (its friends, past and present); a stranger met in
/// an instance (`gamelog_join_leave`) adds only to the owner's own time in VRChat.
pub fn derive_vrcx_all(db: &Connection, account: Option<&str>, prefix: &str, now: i64) -> ExternalAll {
    let mut res = ExternalAll::default();
    if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return res;
    }
    let owner_row = account.and_then(|a| vrchat_accounts::vrcx_owner_row_id(db, a)).filter(|&id| id > 0);
    let mut rows_at: Vec<i64> = Vec::new();
    let mut by_user: HashMap<String, Vec<PresenceEvent>> = HashMap::new();
    let feed_table = format!("{prefix}_feed_online_offline");
    let has_time = vrchat_accounts::table_has_column(db, &feed_table, "time");
    let feed_sql = if has_time {
        format!("SELECT user_id, created_at, type, time FROM \"{feed_table}\"") // i18n: not shown (SQL)
    } else {
        format!("SELECT user_id, created_at, type, 0 FROM \"{feed_table}\"") // i18n: not shown (SQL)
    };
    let mut incomplete = false;
    res.had_any_table |= each_row(db, &feed_table, &feed_sql, &mut incomplete, |r| Ok((text_col(r, 0)?, text_col(r, 1)?, text_col(r, 2)?, int_col(r, 3)?)), |(uid, at_str, kind, ms)| {
        let Some(at) = recorded_at(&at_str) else { return };
        rows_at.push(at);
        let online = kind.eq_ignore_ascii_case("online");
        if !online && !kind.eq_ignore_ascii_case("offline") {
            return;
        }
        let duration_secs = (!online && ms > 0).then_some(ms / 1000);
        by_user.entry(uid).or_default().push(PresenceEvent { at, online, duration_secs });
    });
    // Every person's last row of any kind (a place, a status, an avatar…), and more proof that VRCX ran.
    let mut last_seen: HashMap<String, i64> = HashMap::new();
    for (uid, events) in &by_user {
        if let Some(m) = events.iter().map(|e| e.at).max() {
            last_seen.insert(uid.clone(), m);
        }
    }
    for kind in ["gps", "status", "avatar", "bio"] {
        let table = format!("{prefix}_feed_{kind}");
        let sql = format!("SELECT created_at, user_id FROM \"{table}\""); // i18n: not shown (SQL)
        each_row(db, &table, &sql, &mut incomplete, |r| Ok((text_col(r, 0)?, text_col(r, 1)?)), |(at, user)| {
            let Some(at) = recorded_at(&at) else { return };
            rows_at.push(at);
            if let Some(l) = last_seen.get_mut(&user) {
                *l = (*l).max(at);
            }
        });
    }
    let mut measured_all = Vec::new();
    let mut people: Vec<(String, PersonEvidence)> = Vec::with_capacity(by_user.len());
    for (uid, mut events) in by_user {
        let ev = person_evidence(&mut events, now, last_seen.get(&uid).copied(), false);
        measured_all.extend(ev.measured.iter().copied());
        people.push((uid, ev));
    }
    let mut met_only: HashMap<String, Vec<Interval>> = HashMap::new();
    if let Some(oid) = owner_row {
        if vrchat_accounts::table_has_column(db, "gamelog_location", "owner_id") {
            // Only stays in a world (not the rows of travelling or of being offline: Astra #12).
            let in_world = if vrchat_accounts::table_has_column(db, "gamelog_location", "world_id") { " AND world_id LIKE 'wrld_%'" } else { "" }; // i18n: not shown (SQL)
            let loc_sql = format!("SELECT created_at, time FROM gamelog_location WHERE owner_id = {oid}{in_world}"); // i18n: not shown (SQL)
            let owner_sessions = &mut res.owner_sessions;
            res.had_any_table |= each_row(db, "gamelog_location", &loc_sql, &mut incomplete, |r| Ok((text_col(r, 0)?, int_col(r, 1)?)), |(at_str, ms)| {
                let Some(start) = recorded_at(&at_str) else { return };
                let secs = ms / 1000;
                if start <= now && secs >= MIN_SESSION_SECS {
                    owner_sessions.push(Interval::new(start, (start + secs.min(MAX_PAIRED_SESSION_SECS)).min(now)));
                }
            });
        }
        if vrchat_accounts::table_has_column(db, "gamelog_join_leave", "owner_id") {
            let index: HashMap<String, usize> = people.iter().enumerate().map(|(i, (u, _))| (u.clone(), i)).collect();
            let met_only = &mut met_only;
            let jl_sql = format!(
                "SELECT user_id, created_at, time FROM gamelog_join_leave WHERE type = 'OnPlayerLeft' AND time > 0 AND owner_id = {oid}" // i18n: not shown (SQL)
            );
            let owner_sessions = &mut res.owner_sessions;
            each_row(db, "gamelog_join_leave", &jl_sql, &mut incomplete, |r| Ok((text_col(r, 0)?, text_col(r, 1)?, int_col(r, 2)?)), |(uid, at_str, ms)| {
                let Some(left) = recorded_at(&at_str) else { return };
                let secs = (ms / 1000).min(MAX_PAIRED_SESSION_SECS);
                let end = left.min(now);
                if secs < MIN_SESSION_SECS || end <= 0 {
                    return;
                }
                let iv = Interval::new(end - secs, end);
                owner_sessions.push(iv);
                if let Some(&i) = index.get(&uid) {
                    let ev = &mut people[i].1;
                    ev.measured.push(iv);
                    ev.first_seen = Some(ev.first_seen.map_or(iv.start, |f| f.min(iv.start)));
                } else if vrchat_accounts::is_user_id(&uid) && account != Some(uid.as_str()) {
                    // Someone with no row in the friends feed (a stranger then, maybe a friend later): the measured time
                    // together is theirs, as the per-person reader gives it, without making them a member of the list
                    // (Astra #12).
                    met_only.entry(uid).or_default().push(iv);
                }
            });
        }
    }
    res.incomplete = incomplete;
    let mut met_only: Vec<(String, Vec<Interval>)> = met_only.into_iter().collect();
    met_only.sort_by(|a, b| a.0.cmp(&b.0));
    people.extend(met_only.into_iter().map(|(uid, measured)| (uid, PersonEvidence { measured, ..PersonEvidence::default() })));
    finish_all(res, rows_at, measured_all, people, now)
}

/// The same of a tool that keeps the friends' feed in a form of its own ([`crate::foreign`]): when it wrote a row, their comings and goings, its last row
/// about each, the time it measured with somebody and that the account was in VRChat. None: `goes_on` said to end.
#[allow(clippy::too_many_arguments)]
pub(crate) fn derive_feed(rows_at: Vec<i64>, events: HashMap<String, Vec<PresenceEvent>>, last_seen: &HashMap<String, i64>, met: Vec<(String, Interval)>, own: Vec<Interval>, now: i64, goes_on: &mut dyn FnMut(usize) -> bool) -> Option<ExternalAll> {
    let sound = |i: Interval| (i.len() >= MIN_SESSION_SECS).then_some(Interval::new(i.start, i.end.min(i.start + MAX_PAIRED_SESSION_SECS)));
    let mut people: HashMap<String, PersonEvidence> = HashMap::new();
    let mut measured = Vec::new();
    for (who, mut events) in events {
        if !goes_on(0) {
            return None;
        }
        let ev = person_evidence(&mut events, now, last_seen.get(&who).copied(), false);
        measured.extend(ev.measured.iter().copied());
        people.insert(who, ev);
    }
    for (who, i) in met {
        let Some(i) = sound(i) else { continue };
        // Who is not in the feed was met, and is not made a friend.
        let ev = people.entry(who).or_default();
        ev.first_seen = ev.first_seen.map(|f| f.min(i.start));
        ev.measured.push(i);
    }
    let res = ExternalAll { owner_sessions: own.into_iter().filter_map(sound).collect(), had_any_table: true, ..ExternalAll::default() };
    finish_while(res, rows_at, measured, people.into_iter().collect(), now, goes_on)
}

/// [`read_vrcnext_presence`] for every friend at once (one VRCNext database is one account's).
pub fn derive_vrcnext_all(db: &Connection, now: i64) -> ExternalAll {
    let mut res = ExternalAll::default();
    let mut rows_at: Vec<i64> = Vec::new();
    let mut by_user: HashMap<String, Vec<PresenceEvent>> = HashMap::new();
    let mut last_seen: HashMap<String, i64> = HashMap::new();
    let mut incomplete = false;
    let sql = "SELECT timestamp, friend_id, type FROM friend_events"; // i18n: not shown (SQL)
    res.had_any_table |= each_row(db, "friend_events", sql, &mut incomplete, |r| Ok((text_col(r, 0)?, text_col(r, 1)?, text_col(r, 2)?)), |(at_str, user, kind)| {
        let Some(at) = recorded_at(&at_str) else { return };
        rows_at.push(at);
        let l = last_seen.entry(user.clone()).or_insert(at);
        *l = (*l).max(at);
        if kind == "friend_online" || kind == "friend_offline" {
            by_user.entry(user).or_default().push(PresenceEvent { at, online: kind == "friend_online", duration_secs: None });
        }
    });
    let people: Vec<(String, PersonEvidence)> = by_user
        .into_iter()
        .map(|(uid, mut events)| {
            let ev = person_evidence(&mut events, now, last_seen.get(&uid).copied(), false);
            (uid, ev)
        })
        .collect();
    let sql = "SELECT timestamp, left_at FROM events WHERE type = 'instance_join'"; // i18n: not shown (SQL)
    let owner_sessions = &mut res.owner_sessions;
    res.had_any_table |= each_row(db, "events", sql, &mut incomplete, |r| Ok((text_col(r, 0)?, text_col(r, 1)?)), |(start_str, left_str)| {
        let Some(start) = recorded_at(&start_str).filter(|&s| s <= now) else { return };
        let Some(left) = recorded_at(&left_str).filter(|&l| l > start) else { return };
        let end = left.min(start + MAX_PAIRED_SESSION_SECS).min(now);
        if end - start >= MIN_SESSION_SECS {
            owner_sessions.push(Interval::new(start, end));
        }
    });
    res.incomplete = incomplete;
    finish_all(res, rows_at, Vec::new(), people, now)
}

/// Loads and merges all local presence data (N4N0 store + VRCX + VRCX-0 + VRCNext) for `account` and `person`.
/// Runs synchronously — call off the UI thread. Never reads device-wide `visited-worlds.json` or unowned external tables.
pub fn load_raw_presence(
    account: &str,
    person: &str,
    now: i64,
    friend_currently_online: bool,
    owner_currently_online: bool,
) -> PersonPresenceRaw {
    load_raw_presence_but(account, person, now, friend_currently_online, owner_currently_online, Sources::default())
}

/// [`load_raw_presence`] without the recorders in `skip` (those imported into the history store are read from it, never
/// where they are).
pub fn load_raw_presence_but(
    account: &str,
    person: &str,
    now: i64,
    friend_currently_online: bool,
    owner_currently_online: bool,
    skip: Sources,
) -> PersonPresenceRaw {
    let mut friend_all: Vec<Interval> = Vec::new();
    let mut friend_obs_all: Vec<Interval> = Vec::new();
    let mut owner_all: Vec<Interval> = Vec::new();
    let mut owner_obs_all: Vec<Interval> = Vec::new();
    let mut earliest: Option<i64> = None;
    let mut sources = Sources::default();
    let mut bump_earliest = |ts: Option<i64>| {
        if let Some(t) = ts.filter(|&t| t > 0) {
            earliest = Some(earliest.map_or(t, |e| e.min(t)));
        }
    };

    // 1. N4N0's own local presence database (per-account confirmed spans + legacy paired transitions).
    let store_path = db_file(account);
    if store_path.is_file() {
        if let Some(db) = vrchat_accounts::open(&store_path) {
            let (f_sp_on, f_sp_obs, f_sp_first) = read_store_spans(&db, person);
            let f_events = read_store_events(&db, person, None);
            let f_ev_ivs = events_to_intervals(&f_events, now, friend_currently_online);
            if !f_sp_obs.is_empty() || !f_ev_ivs.is_empty() {
                sources.n4n0 = true;
            }
            bump_earliest(f_sp_first);
            if let Some(first) = f_events.first() {
                bump_earliest(Some(first.at));
            }
            friend_obs_all.extend(f_sp_obs);
            friend_obs_all.extend(f_ev_ivs.iter().copied());
            friend_all.extend(f_sp_on);
            friend_all.extend(f_ev_ivs);

            let (o_sp_on, o_sp_obs, _o_sp_first) = read_store_spans(&db, account);
            let o_events = read_store_events(&db, account, None);
            let o_ev_ivs = events_to_intervals(&o_events, now, owner_currently_online);
            owner_obs_all.extend(o_sp_obs);
            owner_obs_all.extend(o_ev_ivs.iter().copied());
            owner_all.extend(o_sp_on);
            owner_all.extend(o_ev_ivs);
        }
    }

    // 2. VRCX and VRCX-0 (read-only, strictly scoped by per-account feed prefix and positive `owner_id`).
    let prefix = vrchat_accounts::vrcx_table_prefix(account);
    for (variant, path) in vrchat_accounts::vrcx_dbs() {
        if skip.has(variant.stored()) {
            continue;
        }
        if let Some(db) = vrchat_accounts::open(&path) {
            let ext = read_vrcx_presence(&db, Some(account), &prefix, person, now, friend_currently_online);
            // Named as a source only when it holds something of this friend (owner history alone is no source of theirs).
            if !ext.friend_observed.is_empty() {
                variant.stored().mark(&mut sources);
            }
            friend_all.extend(ext.friend_intervals);
            friend_obs_all.extend(ext.friend_observed);
            owner_all.extend(ext.owner_intervals);
            owner_obs_all.extend(ext.owner_observed);
            bump_earliest(ext.earliest);
        }
    }

    // 3. VRCNext (read-only, strictly resolved to primary `VRCNData.db` or secondary `{account}_VRCNData.db`).
    if let Some(dir) = vrchat_accounts::vrcnext_dir().filter(|_| !skip.vrcnext) {
        if let Some(db_path) = vrchat_accounts::vrcnext_db_for_account(&dir, account) {
            if let Some(db) = vrchat_accounts::open(&db_path) {
                let ext = read_vrcnext_presence(&db, person, now, friend_currently_online);
                sources.vrcnext = !ext.friend_observed.is_empty();
                friend_all.extend(ext.friend_intervals);
                friend_obs_all.extend(ext.friend_observed);
                owner_all.extend(ext.owner_intervals);
                owner_obs_all.extend(ext.owner_observed);
                bump_earliest(ext.earliest);
            }
        }
    }

    let friend_observed = merge_intervals(friend_obs_all, 0);
    PersonPresenceRaw {
        friend_sessions: merge_intervals(friend_all, 0),
        // A friend never observed has no "since" (else the aggregation would take everything after it as observed).
        earliest_known: earliest.filter(|_| !friend_observed.is_empty()),
        friend_observed,
        owner_sessions: merge_intervals(owner_all, 0),
        owner_observed: merge_intervals(owner_obs_all, 0),
        sources,
    }
}

/// Resolves this computer's local UTC offset in seconds at Unix timestamp `ts` (DST-accurate).
pub fn local_utc_offset_secs(ts: i64) -> i32 {
    // `time` refuses the local offset in a process with several threads on macOS and Linux (`localtime_r` is not
    // thread-safe there), which would put every cell of a Mac's heatmap in UTC; chrono reads the zone itself.
    #[cfg(not(windows))]
    {
        use chrono::{Offset, TimeZone};
        if let chrono::LocalResult::Single(t) = chrono::Local.timestamp_opt(ts, 0) {
            return t.offset().fix().local_minus_utc();
        }
    }
    let fallback = || time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    time::OffsetDateTime::from_unix_timestamp(ts)
        .ok()
        .and_then(|dt| time::UtcOffset::local_offset_at(dt).ok())
        .unwrap_or_else(fallback)
        .whole_seconds()
}

/// Converts a UTC timestamp + UTC offset (seconds) into `(weekday_mon0: 0..6, hour: 0..23)`.
#[inline]
fn local_slot(utc_ts: i64, offset_secs: i32) -> (u8, u8) {
    let local = utc_ts.saturating_add(i64::from(offset_secs));
    let days = local.div_euclid(86_400);
    let sec_of_day = local.rem_euclid(86_400);
    // 1970-01-01 was Thursday (index 3 when Monday = 0).
    let weekday = (days + 3).rem_euclid(7) as u8;
    let hour = (sec_of_day / 3600) as u8;
    (weekday, hour)
}

/// Finds the largest UTC timestamp `<= limit` sharing the same local hour and UTC offset as `t`,
/// accurately stepping across DST transitions (including half-hour offsets and fall-back/spring-forward).
#[inline]
fn step_local_hour(t: i64, limit: i64, off: i32, tz_offset: &dyn Fn(i64) -> i32) -> i64 {
    let local = t.saturating_add(i64::from(off));
    let next_local_hour = (local.div_euclid(3600) + 1) * 3600;
    let mut step_end = (next_local_hour - i64::from(off)).min(limit);
    if step_end <= t {
        return (t + 1).min(limit);
    }
    // Check if a DST transition occurred strictly inside `(t, step_end)`.
    let check_at = (step_end - 1).max(t);
    if tz_offset(check_at) != off {
        // Binary search the first second where the offset changes.
        let (mut lo, mut hi) = (t + 1, check_at);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if tz_offset(mid) != off {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        step_end = lo.min(limit);
    }
    step_end
}

/// Accumulates `[start, end)` into 168 weighted and raw minute buckets, splitting at every local hour boundary
/// and at `recent_cutoff` (if recency weighting is active).
fn accumulate_interval(
    iv: Interval,
    recent_cutoff: Option<i64>,
    recent_weight: f64,
    tz_offset: &dyn Fn(i64) -> i32,
    weighted_mins: &mut [f64; CELLS],
    raw_mins: &mut [f64; CELLS],
) {
    let mut t = iv.start;
    while t < iv.end {
        let mut limit = iv.end;
        let weight = match recent_cutoff {
            Some(cut) if t < cut => {
                if limit > cut {
                    limit = cut;
                }
                1.0
            }
            Some(_) => recent_weight,
            None => 1.0,
        };
        let off = tz_offset(t);
        let next = step_local_hour(t, limit, off, tz_offset);
        let mins = (next - t) as f64 / 60.0;
        let (day, hour) = local_slot(t, off);
        let idx = HeatmapGrid::index(day, hour);
        weighted_mins[idx] += mins * weight;
        raw_mins[idx] += mins;
        t = next;
    }
}

/// Builds a [`HeatmapGrid`] from weighted/raw online minutes and weighted/raw observed minutes per slot.
///
/// - Hours with `observed_weighted[i] == 0.0` are UNKNOWN (`observed_minutes = 0`, `share_pct = 0`, `intensity = 0`).
/// - Hours with `observed_weighted[i] > 0.0` and `weighted_mins[i] == 0.0` are KNOWN ZERO (`observed_minutes >= 1`, `share_pct = 0`, `intensity = 0`).
/// - Positive hours use an absolute share scale (`weighted_mins / observed_weighted`) mapped monotonically to `1..=255`.
fn finalize_grid(
    weighted_mins: &[f64; CELLS],
    raw_mins: &[f64; CELLS],
    observed_weighted: &[f64; CELLS],
    observed_raw: &[f64; CELLS],
) -> HeatmapGrid {
    let mut intensity = vec![0u8; CELLS];
    let mut share_pct = vec![0u8; CELLS];
    let mut raw_minutes = vec![0u32; CELLS];
    let mut observed_minutes = vec![0u32; CELLS];

    for i in 0..CELLS {
        raw_minutes[i] = raw_mins[i].round().clamp(0.0, u32::MAX as f64) as u32;
        if observed_weighted[i] <= 0.0 {
            continue;
        }
        observed_minutes[i] = observed_raw[i].round().max(1.0).clamp(1.0, u32::MAX as f64) as u32;
        if weighted_mins[i] > 0.0 {
            let ratio = (weighted_mins[i] / observed_weighted[i]).clamp(0.0, 1.0);
            share_pct[i] = (ratio * 100.0).round().clamp(1.0, 100.0) as u8;
            // Absolute perceptual scale: 1%..100% maps monotonically to 1..=255 across all friends and grids.
            intensity[i] = (1.0 + ratio.powf(0.75) * 254.0).round().clamp(1.0, 255.0) as u8;
        }
    }

    HeatmapGrid { intensity, share_pct, raw_minutes, observed_minutes }
}

/// Minimum unweighted friend minutes required before reporting a peak day/window (avoids guessing from tiny samples).
const MIN_PEAK_FRIEND_MINS: f64 = 30.0;
/// Minimum unweighted common-presence minutes required before reporting a best overlap window.
const MIN_PEAK_OVERLAP_MINS: f64 = 15.0;

/// Finds the most active day (`0` = Mon .. `6` = Sun) and the best active contiguous 1–3 hour window
/// starting on that same displayed day (wrapping into the next day past midnight).
///
/// Tie rules:
/// - Returns `(None, None)` if total unweighted activity is below [`MIN_PEAK_FRIEND_MINS`].
/// - `peak_day`: highest daily weighted sum; ties go to the earliest weekday in Monday-first order.
/// - `peak_hours`: candidate windows start on `peak_day` at an active hour (`bin0 > 0`), maximizing
///   `(3-hour weighted sum, starting bin weighted activity)` with ties going to the earliest hour;
///   trailing inactive bins are trimmed so the reported stretch starts and ends on active hours.
fn find_peaks(weighted_mins: &[f64; CELLS], raw_mins: &[f64; CELLS]) -> (Option<u8>, Option<(u8, u8)>) {
    if raw_mins.iter().sum::<f64>() < MIN_PEAK_FRIEND_MINS {
        return (None, None);
    }
    let mut day_totals = [0.0f64; DAYS];
    for d in 0..DAYS {
        for h in 0..HOURS {
            day_totals[d] += weighted_mins[d * HOURS + h];
        }
    }

    let mut peak_day: Option<usize> = None;
    let mut best_day_sum = 0.0f64;
    for (d, &sum) in day_totals.iter().enumerate() {
        if sum > best_day_sum {
            best_day_sum = sum;
            peak_day = Some(d);
        }
    }
    let Some(d) = peak_day else {
        return (None, None);
    };

    let bin = |day: usize, hour_offset: usize| -> f64 {
        let dd = (day + hour_offset / HOURS) % DAYS;
        let hh = hour_offset % HOURS;
        weighted_mins[dd * HOURS + hh]
    };

    let mut best: Option<(u8, u8, f64, f64)> = None; // (start, len, sum, v0)
    for start in 0..HOURS {
        let v0 = bin(d, start);
        if v0 <= 0.0 {
            continue;
        }
        let v1 = bin(d, start + 1);
        let v2 = bin(d, start + 2);
        let sum = v0 + v1 + v2;
        let len = if v2 > 0.0 {
            3u8
        } else if v1 > 0.0 {
            2u8
        } else {
            1u8
        };
        let better = match best {
            None => true,
            Some((_, _, bs, bv0)) => sum > bs + 1e-9 || ((sum - bs).abs() <= 1e-9 && v0 > bv0 + 1e-9),
        };
        if better {
            best = Some((start as u8, len, sum, v0));
        }
    }

    let peak_hours = best.map(|(s, len, _, _)| {
        let end = s + len;
        (s, if end <= 24 { end } else { end - 24 })
    });

    (Some(d as u8), peak_hours)
}

/// Finds the best active `(day, start_hour, end_hour)` 1–2 hour window in an overlap grid (wrapping Sun -> Mon).
///
/// Tie rules:
/// - Returns `None` if total unweighted overlap is below [`MIN_PEAK_OVERLAP_MINS`].
/// - Only considers windows whose starting bin is active (`bin0 > 0`), maximizing
///   `(2-hour weighted sum, starting bin weighted activity)` with ties going to the earliest `(day, hour)`.
/// - Trims a trailing inactive bin so the reported stretch is genuinely active.
fn find_peak_overlap(weighted_mins: &[f64; CELLS], raw_mins: &[f64; CELLS]) -> Option<(u8, u8, u8)> {
    if raw_mins.iter().sum::<f64>() < MIN_PEAK_OVERLAP_MINS {
        return None;
    }
    let mut best: Option<(u8, u8, u8, f64, f64)> = None; // (day, start, len, sum, v0)
    for d in 0..DAYS {
        for start in 0..HOURS {
            let v0 = weighted_mins[d * HOURS + start];
            if v0 <= 0.0 {
                continue;
            }
            let next_d = if start == 23 { (d + 1) % DAYS } else { d };
            let v1 = weighted_mins[next_d * HOURS + ((start + 1) % HOURS)];
            let sum = v0 + v1;
            let len = if v1 > 0.0 { 2u8 } else { 1u8 };
            let better = match best {
                None => true,
                Some((_, _, _, bs, bv0)) => sum > bs + 1e-9 || ((sum - bs).abs() <= 1e-9 && v0 > bv0 + 1e-9),
            };
            if better {
                best = Some((d as u8, start as u8, len, sum, v0));
            }
        }
    }
    best.map(|(d, s, len, _, _)| {
        let end = s + len;
        (d, s, if end <= 24 { end } else { end - 24 })
    })
}

/// The computer's UTC offsets over the past years, read from the system once and then looked up (batch 1214). Asking the
/// system for every hour of a friend's history cost some 117,000 calls on a long history (the study's "tz calls per row");
/// the offset only changes at a zone's transitions, found here by sampling every day and searching the second between.
struct TzTable {
    /// `(from, offset)`, sorted: the offset in force from `from` (UTC seconds) to the next entry.
    steps: Vec<(i64, i32)>,
    lo: i64,
    hi: i64,
    built: std::time::Instant,
}

/// How far back the table reaches (a longer history asks the system directly for what is older).
const TZ_TABLE_YEARS: i64 = 6;
/// The table is read again this often, so that a change of the computer's zone shows within minutes.
const TZ_TABLE_FRESH: std::time::Duration = std::time::Duration::from_secs(600);

impl TzTable {
    fn build(now: i64, offset: &dyn Fn(i64) -> i32) -> Self {
        let lo = (now - TZ_TABLE_YEARS * 365 * 86_400).div_euclid(86_400) * 86_400;
        let hi = (now.div_euclid(86_400) + 2) * 86_400;
        let mut steps = vec![(lo, offset(lo))];
        let mut t = lo;
        while t < hi {
            let next = t + 86_400;
            let (was, now_off) = (steps.last().map_or(0, |s| s.1), offset(next));
            if now_off != was {
                // The first second of `(t, next]` with the new offset.
                let (mut a, mut b) = (t + 1, next);
                while a < b {
                    let mid = a + (b - a) / 2;
                    if offset(mid) != was {
                        b = mid;
                    } else {
                        a = mid + 1;
                    }
                }
                steps.push((a, offset(a)));
                // A zone that changed twice within the day (none known): the day's end is right again.
                if offset(next) != steps.last().map_or(0, |s| s.1) {
                    steps.push((next, offset(next)));
                }
            }
            t = next;
        }
        Self { steps, lo, hi, built: std::time::Instant::now() }
    }

    fn get(&self, ts: i64) -> Option<i32> {
        if ts < self.lo || ts >= self.hi {
            return None;
        }
        let i = self.steps.partition_point(|s| s.0 <= ts);
        self.steps.get(i.checked_sub(1)?).map(|s| s.1)
    }
}

static TZ_TABLE: std::sync::Mutex<Option<std::sync::Arc<TzTable>>> = std::sync::Mutex::new(None);

/// The computer's UTC offsets as a lookup, the same answers as [`local_utc_offset_secs`] (the table is that function's,
/// read once): a closure for [`aggregate_with_tz`] that makes no system call for the past years.
pub fn local_offsets(now: i64) -> impl Fn(i64) -> i32 {
    let table = {
        let mut held = TZ_TABLE.locked();
        match held.as_ref() {
            Some(t) if t.built.elapsed() < TZ_TABLE_FRESH && now < t.hi - 86_400 => t.clone(),
            _ => {
                let t = std::sync::Arc::new(TzTable::build(now, &local_utc_offset_secs));
                *held = Some(t.clone());
                t
            }
        }
    };
    move |ts| table.get(ts).unwrap_or_else(|| local_utc_offset_secs(ts))
}

/// The table's lookup over a given zone (tests of daylight saving without the computer's own zone).
#[cfg(test)]
pub(crate) fn tz_table_for_tests(now: i64, offset: &dyn Fn(i64) -> i32) -> impl Fn(i64) -> i32 + '_ {
    let table = TzTable::build(now, offset);
    move |ts| table.get(ts).unwrap_or_else(|| offset(ts))
}

/// Aggregates cached raw presence intervals into a [`PresenceHeatmap`] for `period` using the system local timezone.
pub fn aggregate(person: &str, raw: &PersonPresenceRaw, period: Period, now: i64) -> PresenceHeatmap {
    let offsets = local_offsets(now);
    aggregate_with_tz(person, raw, period, now, &offsets)
}

/// Pure, deterministic aggregation with an injectable timezone offset resolver `tz_offset(utc_secs) -> offset_secs`.
pub fn aggregate_with_tz(
    person: &str,
    raw: &PersonPresenceRaw,
    period: Period,
    now: i64,
    tz_offset: &dyn Fn(i64) -> i32,
) -> PresenceHeatmap {
    // Normalize merged session intervals so callers passing unmerged or overlapping spans get identical results.
    let friend_sessions = merge_intervals(raw.friend_sessions.clone(), 0);
    let owner_sessions = merge_intervals(raw.owner_sessions.clone(), 0);

    // Effective friend observation coverage:
    // - When explicit `friend_observed` spans exist, union them with `friend_sessions` (never bridging unobserved gaps).
    // - Otherwise (e.g., compact test fixtures without explicit coverage), fall back to `[earliest_known, now]` if
    //   `earliest_known` is provided, or `friend_sessions` alone.
    let friend_obs_all = if !raw.friend_observed.is_empty() {
        let mut all = raw.friend_observed.clone();
        all.extend(friend_sessions.iter().copied());
        merge_intervals(all, 0)
    } else if let Some(cs) = raw.earliest_known.filter(|&t| t < now) {
        let mut all = friend_sessions.clone();
        all.push(Interval::new(cs, now));
        merge_intervals(all, 0)
    } else {
        friend_sessions.clone()
    };

    // Per-friend `collecting_since`: earliest moment THIS friend was observable, NEVER pulled earlier by owner-only history.
    let earliest_friend_obs = friend_obs_all.first().map(|iv| iv.start);
    let collecting_since = match (raw.earliest_known, earliest_friend_obs) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };

    // Consistent window start for BOTH numerator and denominator (no 5-year denominator-only cap in `Period::All`).
    let window_start = match period.days() {
        Some(days) => now - days * 86_400,
        None => collecting_since.unwrap_or(now - 90 * 86_400),
    };

    // Effective owner observation coverage:
    // - Explicit `owner_observed` spans unioned with `owner_sessions` when provided.
    // - When only `owner_sessions` are given (compact fixtures), treat owner as observable across the friend's
    //   observable spans and the owner's own sessions.
    // - When neither exists, owner has no observation evidence (`has_owner_data = false`).
    let owner_obs_all = if !raw.owner_observed.is_empty() {
        let mut all = raw.owner_observed.clone();
        all.extend(owner_sessions.iter().copied());
        merge_intervals(all, 0)
    } else if !owner_sessions.is_empty() {
        let mut all = friend_obs_all.clone();
        all.extend(owner_sessions.iter().copied());
        merge_intervals(all, 0)
    } else {
        Vec::new()
    };

    let friend_obs_clipped = clip_intervals(&friend_obs_all, window_start, now);
    let owner_obs_clipped = clip_intervals(&owner_obs_all, window_start, now);
    let joint_obs_clipped = intersect_intervals(&friend_obs_clipped, &owner_obs_clipped);

    let friend_clipped = clip_intervals(&friend_sessions, window_start, now);
    let owner_clipped = clip_intervals(&owner_sessions, window_start, now);
    let friend_in_joint = intersect_intervals(&friend_clipped, &joint_obs_clipped);
    let overlap_clipped = intersect_intervals(&friend_clipped, &owner_clipped);

    let recent_cutoff = period.recency_weighted().then_some(now - RECENT_WINDOW_DAYS * 86_400);
    // Weighting only applies on periods > 30 days where observed time actually spans both sides of the 30-day cutoff.
    let has_both_sides = recent_cutoff.is_some_and(|cut| {
        let before = friend_obs_clipped.iter().any(|iv| iv.start < cut)
            || joint_obs_clipped.iter().any(|iv| iv.start < cut);
        let after = friend_obs_clipped.iter().any(|iv| iv.end > cut)
            || joint_obs_clipped.iter().any(|iv| iv.end > cut);
        before && after
    });
    let weighted_recent = period.recency_weighted() && has_both_sides;
    let weight = if weighted_recent { RECENT_WEIGHT } else { 1.0 };

    let partial_history = match (period.days(), collecting_since) {
        (Some(_), Some(cs)) => cs > window_start + 86_400,
        (Some(_), None) => true,
        (None, None) => true,
        (None, Some(_)) => friend_obs_clipped.is_empty(),
    };

    let mut friend_obs_w = [0.0f64; CELLS];
    let mut friend_obs_r = [0.0f64; CELLS];
    for &iv in &friend_obs_clipped {
        accumulate_interval(iv, recent_cutoff, weight, tz_offset, &mut friend_obs_w, &mut friend_obs_r);
    }

    let mut joint_obs_w = [0.0f64; CELLS];
    let mut joint_obs_r = [0.0f64; CELLS];
    for &iv in &joint_obs_clipped {
        accumulate_interval(iv, recent_cutoff, weight, tz_offset, &mut joint_obs_w, &mut joint_obs_r);
    }

    let mut friend_w = [0.0f64; CELLS];
    let mut friend_r = [0.0f64; CELLS];
    for &iv in &friend_clipped {
        accumulate_interval(iv, recent_cutoff, weight, tz_offset, &mut friend_w, &mut friend_r);
    }

    let mut friend_joint_w = [0.0f64; CELLS];
    let mut friend_joint_r = [0.0f64; CELLS];
    for &iv in &friend_in_joint {
        accumulate_interval(iv, recent_cutoff, weight, tz_offset, &mut friend_joint_w, &mut friend_joint_r);
    }

    let mut overlap_w = [0.0f64; CELLS];
    let mut overlap_r = [0.0f64; CELLS];
    for &iv in &overlap_clipped {
        accumulate_interval(iv, recent_cutoff, weight, tz_offset, &mut overlap_w, &mut overlap_r);
    }

    let friend_grid = finalize_grid(&friend_w, &friend_r, &friend_obs_w, &friend_obs_r);
    let overlap_grid = finalize_grid(&overlap_w, &overlap_r, &joint_obs_w, &joint_obs_r);

    let friend_joint_total_w: f64 = friend_joint_w.iter().sum();
    let overlap_total_w: f64 = overlap_w.iter().sum();

    let friend_hours = (friend_r.iter().sum::<f64>() / 60.0) as f32;
    let overlap_hours = (overlap_r.iter().sum::<f64>() / 60.0) as f32;

    let has_owner_data = !joint_obs_clipped.is_empty();
    let overlap_percent = if has_owner_data && friend_joint_total_w > 0.0 && overlap_total_w > 0.0 {
        ((overlap_total_w / friend_joint_total_w) * 100.0).round().clamp(1.0, 100.0) as u8
    } else {
        0
    };

    let (peak_day, peak_hours) = find_peaks(&friend_w, &friend_r);
    let peak_overlap = find_peak_overlap(&overlap_w, &overlap_r);

    PresenceHeatmap {
        person: person.to_string(),
        period,
        loading: false,
        weighted_recent,
        friend: friend_grid,
        overlap: overlap_grid,
        session_count: friend_clipped.len() as u32,
        friend_hours,
        peak_day,
        peak_hours,
        overlap_percent,
        overlap_hours,
        peak_overlap,
        has_owner_data,
        collecting_since,
        partial_history,
        sources: raw.sources,
        computed_at: now,
    }
}

/// Deterministic realistic sample heatmap for screenshots and layout tests (made-up data only).
pub fn sample_heatmap(person: &str, period: Period, now: i64) -> PresenceHeatmap {
    sample_heatmap_days(person, period, now, 95, Sources { n4n0: true, vrcx0: true, ..Sources::default() })
}

/// Deterministic short-history sample heatmap genuinely aggregated from only 12 days of synthetic observations.
pub fn sample_short_heatmap(person: &str, period: Period, now: i64) -> PresenceHeatmap {
    sample_heatmap_days(person, period, now, 12, Sources { n4n0: true, ..Sources::default() })
}

fn sample_heatmap_days(person: &str, period: Period, now: i64, history_days: i64, sources: Sources) -> PresenceHeatmap {
    let since = now - history_days.max(1) * 86_400;
    let mut friend_sessions = Vec::new();
    let mut owner_sessions = Vec::new();
    let mut observed = Vec::new();

    // Anchor to a Monday 00:00 UTC strictly before `since`.
    let anchor = ((since - 7 * 86_400).div_euclid(86_400)) * 86_400;
    let base_wd = ((anchor / 86_400) + 3).rem_euclid(7); // 0=Mon..6=Sun
    let mon0 = anchor - base_wd * 86_400;
    let weeks = ((now - mon0) / (7 * 86_400)) + 2;

    for week in 0..weeks {
        let wk = mon0 + week * 7 * 86_400;
        // Realistic recorder uptime: running 09:00..24:00 (plus 00:00..02:00 on weekends), leaving early morning
        // 02:00..09:00 unobserved so unknown vs observed-0% cells are both clearly demonstrated.
        for day in 0..7i64 {
            let day_start = wk + day * 86_400;
            let obs_s = (day_start + 9 * 3600).max(since);
            let obs_e = (day_start + 24 * 3600).min(now);
            if obs_e > obs_s {
                observed.push(Interval::new(obs_s, obs_e));
            }
            if day >= 5 {
                let late_s = day_start.max(since);
                let late_e = (day_start + 2 * 3600).min(now);
                if late_e > late_s {
                    observed.push(Interval::new(late_s, late_e));
                }
            }
        }
        // Varied realistic frequency: occasional afternoon/midday hours, moderate weekday evenings, strong Fri/Sat/Sun nights.
        let slots: &[(i64, i64, i64, i64)] = &[
            // (day, start_h, dur_h, every_n_weeks)
            (0, 20, 2, 2),
            (0, 21, 3, 1),
            (1, 21, 2, 2),
            (2, 18, 2, 4),
            (2, 20, 3, 2),
            (3, 19, 3, 2),
            (3, 21, 2, 1),
            (4, 18, 2, 3),
            (4, 20, 4, 1),
            (5, 14, 3, 3),
            (5, 19, 5, 1),
            (6, 13, 3, 2),
            (6, 16, 2, 3),
            (6, 20, 4, 1),
        ];
        for &(day, start_h, dur_h, every) in slots {
            if (week + day) % every != 0 {
                continue;
            }
            let s = (wk + day * 86_400 + start_h * 3600).max(since);
            let e = (wk + day * 86_400 + (start_h + dur_h) * 3600).min(now);
            if e - s >= MIN_SESSION_SECS {
                friend_sessions.push(Interval::new(s, e));
            }
        }
        // Owner plays mainly Thu/Fri/Sat/Sun evenings with realistic variation.
        let owner_slots: &[(i64, i64, i64, i64)] = &[
            (0, 21, 2, 4),
            (2, 21, 2, 3),
            (3, 21, 2, 2),
            (4, 21, 3, 1),
            (5, 20, 4, 1),
            (6, 15, 2, 3),
            (6, 21, 3, 1),
        ];
        for &(day, start_h, dur_h, every) in owner_slots {
            if (week + day) % every != 0 {
                continue;
            }
            let s = (wk + day * 86_400 + start_h * 3600).max(since);
            let e = (wk + day * 86_400 + (start_h + dur_h) * 3600).min(now);
            if e - s >= MIN_SESSION_SECS {
                owner_sessions.push(Interval::new(s, e));
            }
        }
    }

    let merged_obs = merge_intervals(observed, 0);
    let raw = PersonPresenceRaw {
        friend_sessions: merge_intervals(friend_sessions, 0),
        friend_observed: merged_obs.clone(),
        owner_sessions: merge_intervals(owner_sessions, 0),
        owner_observed: merged_obs,
        earliest_known: Some(since),
        sources,
    };
    aggregate_with_tz(person, &raw, period, now, &|_| 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";
    const ALICE: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const BOB: &str = "usr_bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    /// Helper: UTC Unix timestamp for a calendar date/time.
    fn utc(year: i32, month: u8, day: u8, hour: u8, min: u8) -> i64 {
        let d = time::Date::from_calendar_date(year, time::Month::try_from(month).unwrap(), day).unwrap();
        let t = time::Time::from_hms(hour, min, 0).unwrap();
        time::PrimitiveDateTime::new(d, t).assume_utc().unix_timestamp()
    }

    #[test]
    fn session_spanning_midnight_and_week_boundary_splits_cleanly() {
        // 2026-11-29 is Sunday. Session from Sun 22:30 UTC to Mon 01:30 UTC (3 hours).
        let start = utc(2026, 11, 29, 22, 30);
        let end = utc(2026, 11, 30, 1, 30);
        let now = utc(2026, 12, 1, 12, 0);
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, end)],
            owner_sessions: Vec::new(),
            earliest_known: Some(now - 30 * 86_400),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, now, &|_| 0);
        assert_eq!(hm.session_count, 1);
        assert_eq!(hm.friend.minutes_at(6, 22), 30, "Sun 22:00 gets 30 min");
        assert_eq!(hm.friend.minutes_at(6, 23), 60, "Sun 23:00 gets 60 min");
        assert_eq!(hm.friend.minutes_at(0, 0), 60, "Mon 00:00 gets 60 min");
        assert_eq!(hm.friend.minutes_at(0, 1), 30, "Mon 01:00 gets 30 min");
        assert_eq!(hm.friend.minutes_at(0, 2), 0, "Mon 02:00 is empty");
    }

    #[test]
    fn timezone_offset_and_dst_transitions_are_exact() {
        // Simulate Europe/Paris DST spring-forward on Sunday 2026-03-29 at 01:00 UTC:
        // before 01:00 UTC -> +1h (CET, 01:00..02:00 local);
        // at/after 01:00 UTC -> +2h (CEST, 03:00..04:00 local; 02:00 local does not exist).
        let spring_switch = utc(2026, 3, 29, 1, 0);
        let paris_spring = move |ts: i64| if ts < spring_switch { 3600 } else { 7200 };

        // Session from 00:30 UTC (01:30 CET) to 02:30 UTC (04:30 CEST) -> 2 real hours:
        // 30m in local 01:00, 0m in skipped 02:00, 60m in local 03:00, 30m in local 04:00.
        let now = utc(2026, 3, 30, 12, 0);
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 3, 29, 0, 30), utc(2026, 3, 29, 2, 30))],
            owner_sessions: Vec::new(),
            earliest_known: Some(now - 7 * 86_400),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days7, now, &paris_spring);
        assert_eq!(hm.friend.minutes_at(6, 1), 30);
        assert_eq!(hm.friend.minutes_at(6, 2), 0, "DST spring-forward skips 02:00");
        assert_eq!(hm.friend.minutes_at(6, 3), 60);
        assert_eq!(hm.friend.minutes_at(6, 4), 30);

        // Simulate Europe/Paris DST fall-back on Sunday 2026-10-25 at 01:00 UTC:
        // 00:00..01:00 UTC is 02:00..03:00 CEST (+2h);
        // 01:00..02:00 UTC is 02:00..03:00 CET (+1h) (hour 2 happens twice!).
        let fall_switch = utc(2026, 10, 25, 1, 0);
        let paris_fall = move |ts: i64| if ts < fall_switch { 7200 } else { 3600 };

        let now_fall = utc(2026, 10, 26, 12, 0);
        let raw_fall = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 10, 25, 0, 0), utc(2026, 10, 25, 2, 0))],
            owner_sessions: Vec::new(),
            earliest_known: Some(now_fall - 7 * 86_400),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm_fall = aggregate_with_tz(ALICE, &raw_fall, Period::Days7, now_fall, &paris_fall);
        assert_eq!(hm_fall.friend.minutes_at(6, 2), 120, "both repeated 02:00 hours counted");
        assert_eq!(hm_fall.friend.share_at(6, 2), 100, "share never exceeds 100% on fall-back");

        // Negative half-hour offset (UTC-3:30, Newfoundland): 01:00 UTC on Monday is Sunday 21:30 local.
        let raw_nf = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 11, 30, 1, 0), utc(2026, 11, 30, 2, 0))],
            owner_sessions: Vec::new(),
            earliest_known: Some(utc(2026, 11, 20, 0, 0)),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm_nf = aggregate_with_tz(ALICE, &raw_nf, Period::Days7, utc(2026, 12, 1, 0, 0), &|_| -(3 * 3600 + 1800));
        assert_eq!(hm_nf.friend.minutes_at(6, 21), 30, "Sun 21:30..22:00");
        assert_eq!(hm_nf.friend.minutes_at(6, 22), 30, "Sun 22:00..22:30");
    }

    #[test]
    fn default_three_month_period_weights_last_thirty_days_twice() {
        let now = utc(2026, 12, 1, 12, 0);
        // Old session (60 days ago, Tuesday 10:00..11:00) vs recent session (5 days ago, Thursday 20:00..21:00).
        // Both are 1 hour, but on Days90 the recent one weighs 2× so Thursday wins peak_day and has higher intensity.
        let old_tue = utc(2026, 10, 6, 10, 0); // Tuesday
        let rec_thu = utc(2026, 11, 26, 20, 0); // Thursday
        let raw = PersonPresenceRaw {
            friend_sessions: vec![
                Interval::new(old_tue, old_tue + 3600),
                Interval::new(rec_thu, rec_thu + 3600),
            ],
            owner_sessions: Vec::new(),
            earliest_known: Some(now - 90 * 86_400),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm90 = aggregate_with_tz(ALICE, &raw, Period::Days90, now, &|_| 0);
        assert!(hm90.weighted_recent);
        assert_eq!(hm90.peak_day, Some(3), "recent Thursday (2×) beats older Tuesday (1×)");
        assert!(hm90.friend.intensity_at(3, 20) > hm90.friend.intensity_at(1, 10));

        // On Days180 (unweighted), both have identical intensity.
        let hm180 = aggregate_with_tz(ALICE, &raw, Period::Days180, now, &|_| 0);
        assert!(!hm180.weighted_recent);
        assert_eq!(hm180.friend.intensity_at(3, 20), hm180.friend.intensity_at(1, 10));

        // On Days30, only the recent session is inside the window.
        let hm30 = aggregate_with_tz(ALICE, &raw, Period::Days30, now, &|_| 0);
        assert_eq!(hm30.session_count, 1);
        assert_eq!(hm30.friend.minutes_at(1, 10), 0);
        assert_eq!(hm30.friend.minutes_at(3, 20), 60);
    }

    #[test]
    fn short_observation_and_overlap_use_the_friends_own_history() {
        let start = utc(2026, 12, 7, 10, 30);
        let now = start + 1800;
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, now)],
            owner_sessions: vec![Interval::new(start - 90 * 86_400, start - 89 * 86_400),
                                 Interval::new(start, start + 360)],
            earliest_known: Some(start),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days7, now, &|_| 0);
        assert_eq!(hm.collecting_since, Some(start));
        assert_eq!(hm.friend.share_at(0, 10), 100);
        assert_eq!(hm.overlap_percent, 20);
    }

    #[test]
    fn a_short_owner_session_does_not_make_a_whole_friend_session_shared() {
        let start = utc(2026, 12, 7, 10, 0);
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, start + 36000)],
            owner_sessions: vec![Interval::new(start, start + 3600)],
            ..Default::default()
        };
        assert_eq!(aggregate_with_tz(ALICE, &raw, Period::Days7, start + 36000, &|_| 0).overlap_percent, 10);
    }

    #[test]
    fn common_presence_intersects_owner_and_friend_sessions() {
        let now = utc(2026, 12, 1, 12, 0);
        // Sunday 2026-11-29: friend online 20:00..23:00 (3h), owner online 21:00..24:00 (3h) -> 2h overlap (67%).
        let f_start = utc(2026, 11, 29, 20, 0);
        let o_start = utc(2026, 11, 29, 21, 0);
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(f_start, f_start + 3 * 3600)],
            owner_sessions: vec![Interval::new(o_start, o_start + 3 * 3600)],
            earliest_known: Some(now - 30 * 86_400),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, now, &|_| 0);
        assert!(hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 67);
        assert!((hm.overlap_hours - 2.0).abs() < 0.01);
        assert_eq!(hm.overlap.minutes_at(6, 20), 0);
        assert_eq!(hm.overlap.minutes_at(6, 21), 60);
        assert_eq!(hm.overlap.minutes_at(6, 22), 60);
        assert_eq!(hm.overlap.minutes_at(6, 23), 0);
        assert_eq!(hm.peak_overlap, Some((6, 21, 23)));
    }

    #[test]
    fn empty_and_short_history_states_are_honest() {
        let now = utc(2026, 12, 9, 20, 0);
        let empty_raw = PersonPresenceRaw::default();
        let empty = aggregate_with_tz(ALICE, &empty_raw, Period::Days90, now, &|_| 0);
        assert_eq!(empty.session_count, 0);
        assert!(empty.friend.is_empty());
        assert!(empty.overlap.is_empty());
        assert!(empty.partial_history);
        assert_eq!(empty.collecting_since, None);

        // Short history: collecting for only 10 days when viewing 3 months.
        let ten_days_ago = now - 10 * 86_400;
        let s = now - 2 * 86_400;
        let short_raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(s, s + 3600)],
            owner_sessions: Vec::new(),
            earliest_known: Some(ten_days_ago),
            sources: Sources { n4n0: true, ..Default::default() },
            ..Default::default()
        };
        let short90 = aggregate_with_tz(ALICE, &short_raw, Period::Days90, now, &|_| 0);
        assert!(short90.partial_history);
        assert_eq!(short90.collecting_since, Some(ten_days_ago));
        assert_eq!(short90.session_count, 1);

        // Same short history viewed over 7 days is full coverage.
        let short7 = aggregate_with_tz(ALICE, &short_raw, Period::Days7, now, &|_| 0);
        assert!(!short7.partial_history);
    }

    #[test]
    fn vrcx0_synthetic_database_maps_friend_owner_and_shared_instances() {
        let db = Connection::open_in_memory().unwrap();
        let p = vrchat_accounts::vrcx_table_prefix(ME);
        db.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners (id, user_id) VALUES (1, '{ME}'), (2, '{BOB}');
             CREATE TABLE \"{p}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);
             INSERT INTO \"{p}_feed_online_offline\" (created_at, user_id, type, time) VALUES
               ('2026-11-29T20:00:00Z', '{ALICE}', 'Online', 0),
               ('2026-11-29T22:00:00Z', '{ALICE}', 'Offline', 7200000),
               ('2026-11-30T19:00:00Z', '{ALICE}', 'Offline', 3600000),
               ('2026-11-29T20:00:00Z', '{BOB}', 'Online', 0);
             INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, owner_id) VALUES
               ('2026-11-29T21:00:00Z', 'wrld_1:1', 'wrld_1', 'Lounge', 5400000, 1),
               ('2026-11-29T10:00:00Z', 'wrld_2:2', 'wrld_2', 'OtherAccount', 3600000, 2);
             INSERT INTO gamelog_join_leave (created_at, type, location, user_id, time, owner_id) VALUES
               ('2026-11-28T23:00:00Z', 'OnPlayerLeft', 'wrld_1:1', '{ALICE}', 1800000, 1),
               ('2026-11-28T15:00:00Z', 'OnPlayerLeft', 'wrld_2:2', '{ALICE}', 1800000, 2);"
        ))
        .unwrap();

        let now = utc(2026, 12, 1, 0, 0);
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert!(ext.had_any_table);
        // Alice has: Nov 28 22:30..23:00 (join_leave, owner 1 only), Nov 29 20:00..22:00 (Online->Offline), Nov 30 18:00..19:00 (orphan Offline with 1h time).
        assert_eq!(ext.friend_intervals.len(), 3, "got {:?}", ext.friend_intervals);
        assert_eq!(ext.friend_intervals[0], Interval::new(utc(2026, 11, 28, 22, 30), utc(2026, 11, 28, 23, 0)));
        assert_eq!(ext.friend_intervals[1], Interval::new(utc(2026, 11, 29, 20, 0), utc(2026, 11, 29, 22, 0)));
        assert_eq!(ext.friend_intervals[2], Interval::new(utc(2026, 11, 30, 18, 0), utc(2026, 11, 30, 19, 0)));
        // Owner (ME, owner_id = 1) has Nov 28 22:30..23:00 and Nov 29 21:00..22:30; owner_id = 2 excluded!
        assert_eq!(ext.owner_intervals.len(), 2, "got {:?}", ext.owner_intervals);
        assert_eq!(ext.owner_intervals[0], Interval::new(utc(2026, 11, 28, 22, 30), utc(2026, 11, 28, 23, 0)));
        assert_eq!(ext.owner_intervals[1], Interval::new(utc(2026, 11, 29, 21, 0), utc(2026, 11, 29, 22, 30)));

        // Aggregating produces common presence on Nov 28 22:30..23:00 (30m) + Nov 29 21:00..22:00 (60m) = 1.5h.
        let raw = PersonPresenceRaw {
            friend_sessions: ext.friend_intervals,
            owner_sessions: ext.owner_intervals,
            earliest_known: ext.earliest,
            sources: Sources { vrcx0: true, ..Default::default() },
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, now, &|_| 0);
        assert!((hm.overlap_hours - 1.5).abs() < 0.01);
        assert_eq!(hm.overlap.minutes_at(5, 22), 30, "Sat 22:30..23:00");
        assert_eq!(hm.overlap.minutes_at(6, 21), 60, "Sun 21:00..22:00");
    }

    #[test]
    fn local_store_records_reloads_and_prunes_old_rows() {
        let dir = crate::paths::test_roots().config.join(format!("presence-test-{}", uuid::Uuid::new_v4().simple()));
        let path = db_file_in(&dir, ME);
        let now = utc(2026, 12, 9, 20, 0);
        let old = now - MAX_RETENTION_SECS - 3600;
        {
            let mut conn = open_store(&path).unwrap();
            let n = record_transitions(
                &mut conn,
                now - 86_400,
                &[
                    (ALICE.into(), old, true),
                    (ALICE.into(), now - 7200, true),
                    (ALICE.into(), now - 3600, false),
                    ("invalid_id".into(), now - 1000, true),
                ],
            )
            .unwrap();
            assert_eq!(n, 3);
            assert_eq!(collecting_since(&conn), Some(now - 86_400));
            let latest = latest_states(&conn);
            assert_eq!(latest.get(ALICE), Some(&(false, now - 3600)));
            let removed = prune_store(&conn, now).unwrap();
            assert_eq!(removed, 1, "expired row pruned");
            let events = read_store_events(&conn, ALICE, Some(now - 10_000));
            assert_eq!(events.len(), 2);
            let ivs = events_to_intervals(&events, now, false);
            assert_eq!(ivs, vec![Interval::new(now - 7200, now - 3600)]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn observed_coverage_tracks_friend_only_and_ignores_unobserved_weeks() {
        // Mon 2026-12-07 10:30..11:00: first observed for 30m, online all 30m -> 100%.
        let start = utc(2026, 12, 7, 10, 30);
        let now1 = start + 1800;
        let raw1 = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, now1)],
            friend_observed: vec![Interval::new(start, now1)],
            owner_sessions: vec![Interval::new(start - 90 * 86_400, start - 89 * 86_400)],
            owner_observed: vec![Interval::new(start - 90 * 86_400, now1)],
            ..Default::default()
        };
        let hm1 = aggregate_with_tz(ALICE, &raw1, Period::Days30, now1, &|_| 0);
        assert_eq!(hm1.collecting_since, Some(start), "owner-only history 90d earlier must not pull collecting_since back");
        assert!(hm1.friend.is_observed(0, 10));
        assert_eq!(hm1.friend.share_at(0, 10), 100);
        assert!(!hm1.friend.is_observed(0, 11), "never-observed hour must remain unknown");

        // Add an equally long 30m observed-offline period in the same weekly hour (next Monday 10:00..10:30) -> 50%.
        let next_mon = start + 7 * 86_400 - 1800; // Mon 2026-12-14 10:00
        let now2 = next_mon + 1800;
        let raw2 = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, now1)],
            friend_observed: vec![Interval::new(start, now1), Interval::new(next_mon, now2)],
            ..Default::default()
        };
        let hm2 = aggregate_with_tz(ALICE, &raw2, Period::Days30, now2, &|_| 0);
        assert_eq!(hm2.friend.share_at(0, 10), 50);

        // Two completely unobserved weeks pass afterwards (recorder shut down): rate stays 50%.
        let now3 = now2 + 14 * 86_400;
        let hm3 = aggregate_with_tz(ALICE, &raw2, Period::Days30, now3, &|_| 0);
        assert_eq!(hm3.friend.share_at(0, 10), 50, "unobserved weeks must leave the rate unchanged");
        assert!(!hm3.friend.is_observed(2, 15), "unobserved hours stay unknown");
    }

    #[test]
    fn all_period_handles_sessions_older_than_five_years_consistently() {
        let old = utc(2020, 6, 1, 20, 0); // Monday, > 6 years before 2026-12-09
        let now = utc(2026, 12, 9, 20, 0);
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(old, old + 3600)],
            friend_observed: vec![Interval::new(old, old + 3600), Interval::new(old + 7 * 86_400, old + 7 * 86_400 + 3600)],
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::All, now, &|_| 0);
        assert_eq!(hm.collecting_since, Some(old));
        assert_eq!(hm.session_count, 1);
        assert_eq!(hm.friend.share_at(0, 20), 50, "6-year-old session and its observation span both enter Period::All");
    }

    #[test]
    fn aggregation_invariants_hold_for_shares_unknowns_and_split_sources() {
        let base = utc(2026, 11, 2, 0, 0); // Monday
        let now = base + 35 * 86_400;
        let single_friend = vec![
            Interval::new(base + 20 * 3600, base + 23 * 3600),
            Interval::new(base + 3 * 86_400 + 18 * 3600, base + 3 * 86_400 + 21 * 3600),
            Interval::new(base + 28 * 86_400 + 20 * 3600, base + 28 * 86_400 + 22 * 3600),
        ];
        let single_obs = vec![
            Interval::new(base + 18 * 3600, base + 24 * 3600),
            Interval::new(base + 3 * 86_400 + 17 * 3600, base + 3 * 86_400 + 23 * 3600),
            Interval::new(base + 28 * 86_400 + 18 * 3600, base + 28 * 86_400 + 24 * 3600),
        ];
        let single = PersonPresenceRaw {
            friend_sessions: single_friend.clone(),
            friend_observed: single_obs.clone(),
            owner_sessions: vec![Interval::new(base + 21 * 3600, base + 22 * 3600)],
            owner_observed: single_obs.clone(),
            ..Default::default()
        };
        // Split each interval across two overlapping sources (e.g. N4N0 + VRCX-0): must yield identical result.
        let mut split_friend = Vec::new();
        for iv in &single_friend {
            let mid = iv.start + (iv.end - iv.start) / 2;
            split_friend.push(Interval::new(iv.start, (mid + 900).min(iv.end)));
            split_friend.push(Interval::new((mid - 900).max(iv.start), iv.end));
        }
        let mut split_obs = Vec::new();
        for iv in &single_obs {
            let mid = iv.start + (iv.end - iv.start) / 2;
            split_obs.push(Interval::new(iv.start, (mid + 1200).min(iv.end)));
            split_obs.push(Interval::new((mid - 1200).max(iv.start), iv.end));
        }
        let split = PersonPresenceRaw {
            friend_sessions: split_friend,
            friend_observed: split_obs.clone(),
            owner_sessions: vec![
                Interval::new(base + 21 * 3600, base + 21 * 3600 + 2400),
                Interval::new(base + 21 * 3600 + 1200, base + 22 * 3600),
            ],
            owner_observed: split_obs,
            ..Default::default()
        };

        for period in Period::ALL {
            let a = aggregate_with_tz(ALICE, &single, period, now, &|_| 0);
            let b = aggregate_with_tz(ALICE, &split, period, now, &|_| 0);
            assert_eq!(a, b, "split overlapping sources must match single source for {period:?}");
            for d in 0..DAYS as u8 {
                for h in 0..HOURS as u8 {
                    assert!(a.friend.share_at(d, h) <= 100);
                    if !a.friend.is_observed(d, h) {
                        assert_eq!(a.friend.share_at(d, h), 0);
                        assert_eq!(a.friend.intensity_at(d, h), 0);
                        assert_eq!(a.friend.minutes_at(d, h), 0);
                    }
                    if a.friend.share_at(d, h) == 0 {
                        assert_eq!(a.friend.intensity_at(d, h), 0);
                    } else {
                        assert!(a.friend.intensity_at(d, h) > 0);
                    }
                    // Equal coverage implies common <= friend on every cell (shares, intensity, and minutes).
                    assert!(a.overlap.share_at(d, h) <= a.friend.share_at(d, h));
                    assert!(a.overlap.intensity_at(d, h) <= a.friend.intensity_at(d, h));
                    assert!(a.overlap.minutes_at(d, h) <= a.friend.minutes_at(d, h));
                }
            }
            assert!(a.overlap_hours <= a.friend_hours + 0.001);
            assert!(a.overlap_percent <= 100);
            // Extending `now` by 3 unobserved weeks with no new observations never lowers any share inside All.
            if period == Period::All {
                let later = aggregate_with_tz(ALICE, &single, Period::All, now + 21 * 86_400, &|_| 0);
                assert_eq!(later.friend.share_pct, a.friend.share_pct, "unobserved weeks never lower shares");
                assert_eq!(later.overlap.share_pct, a.overlap.share_pct, "unobserved weeks never lower common shares");
            }
        }
    }

    #[test]
    fn common_presence_covers_owner_always_on_friend_always_on_partial_and_no_owner() {
        let start = utc(2026, 12, 7, 10, 0);
        let now = start + 10 * 3600;
        let full_obs = vec![Interval::new(start, now)];

        // 1. Owner always on, friend on 5h -> 100% of friend's playtime.
        let owner_always = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, start + 5 * 3600)],
            friend_observed: full_obs.clone(),
            owner_sessions: vec![Interval::new(start, now)],
            owner_observed: full_obs.clone(),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &owner_always, Period::Days7, now, &|_| 0);
        assert!(hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 100);
        assert_eq!(hm.overlap.share_at(0, 10), 100);
        assert!(hm.overlap.is_observed(0, 16) && hm.overlap.share_at(0, 16) == 0, "observed zero is distinct from unknown");
        assert!(!hm.overlap.is_observed(1, 10), "unobserved day stays unknown");

        // 2. Friend always on (10h), owner on 1h -> 10% of friend's playtime.
        let friend_always = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, now)],
            friend_observed: full_obs.clone(),
            owner_sessions: vec![Interval::new(start, start + 3600)],
            owner_observed: full_obs.clone(),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &friend_always, Period::Days7, now, &|_| 0);
        assert!(hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 10);

        // 3. Partial overlap: friend 4h (10..14), owner 2h (13..15) -> 1h overlap / 4h friend = 25%.
        let partial = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, start + 4 * 3600)],
            friend_observed: full_obs.clone(),
            owner_sessions: vec![Interval::new(start + 3 * 3600, start + 5 * 3600)],
            owner_observed: full_obs.clone(),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &partial, Period::Days7, now, &|_| 0);
        assert!(hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 25);

        // 4. Owner observed offline (zero owner sessions, non-empty owner_observed) -> has_owner_data = true, 0%, known zero cells.
        let owner_offline = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, start + 4 * 3600)],
            friend_observed: full_obs.clone(),
            owner_sessions: Vec::new(),
            owner_observed: full_obs.clone(),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &owner_offline, Period::Days7, now, &|_| 0);
        assert!(hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 0);
        assert!(hm.overlap.is_observed(0, 10) && hm.overlap.share_at(0, 10) == 0);

        // 5. No owner evidence at all -> has_owner_data = false, 0%, all overlap cells unknown.
        let no_owner = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(start, start + 4 * 3600)],
            friend_observed: full_obs,
            owner_sessions: Vec::new(),
            owner_observed: Vec::new(),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &no_owner, Period::Days7, now, &|_| 0);
        assert!(!hm.has_owner_data);
        assert_eq!(hm.overlap_percent, 0);
        assert!(!hm.overlap.is_observed(0, 10), "no owner evidence means overlap cell is unknown, not known zero");
    }

    #[test]
    fn unmatched_online_never_manufactures_fixed_two_or_eighteen_hour_sessions() {
        let t0 = utc(2026, 12, 1, 10, 0);
        let now = t0 + 24 * 3600;
        let events = vec![
            PresenceEvent { at: t0, online: true, duration_secs: None },
            PresenceEvent { at: t0 + 6 * 3600, online: true, duration_secs: None },
        ];
        assert!(
            events_to_intervals(&events, now, false).is_empty(),
            "repeated/unmatched Online without uptime must not manufacture 2h sessions"
        );
        assert!(
            events_to_intervals(&events, now, true).is_empty(),
            "unmatched trailing Online without uptime must not manufacture 18h sessions"
        );
        // With explicit recorder uptime [t0, t0 + 1800], the unmatched Online counts ONLY through uptime end (30m).
        let uptime = [Interval::new(t0, t0 + 1800)];
        let bounded = events_to_intervals_with_uptime(&events, Some(&uptime), now);
        assert_eq!(bounded, vec![Interval::new(t0, t0 + 1800)]);
    }

    #[test]
    fn presence_tracker_handles_restart_website_removal_reconnect_and_signout() {
        let dir = crate::paths::test_roots().config.join(format!("presence-tracker-{}", uuid::Uuid::new_v4().simple()));
        let path = db_file_in(&dir, ME);
        let t0 = utc(2026, 12, 1, 18, 0);
        {
            let mut conn = open_store(&path).unwrap();
            let mut tr = PresenceTracker::default();
            // First sight: Alice in-game, Bob offline (first offline MUST be recorded as observed!), owner offline.
            let batch1 = tr.observe(ME, t0, &[(ALICE.into(), true), (BOB.into(), false)], true, false);
            record_spans(&mut conn, t0, &batch1).unwrap();
            let batch2 = tr.observe(ME, t0 + 60, &[(ALICE.into(), true), (BOB.into(), false)], true, false);
            record_spans(&mut conn, t0 + 60, &batch2).unwrap();
            // Bob removed from roster at t0 + 120: Bob's observed span ends at t0 + 60!
            let batch3 = tr.observe(ME, t0 + 120, &[(ALICE.into(), true)], true, false);
            record_spans(&mut conn, t0 + 120, &batch3).unwrap();
            // Disconnect (terminate) at t0 + 120, then reconnect 1 hour later with unchanged roster (Alice still in-game).
            tr.terminate();
            let t_re = t0 + 3600;
            let batch4 = tr.observe(ME, t_re, &[(ALICE.into(), true)], true, false);
            record_spans(&mut conn, t_re, &batch4).unwrap();
            let batch5 = tr.observe(ME, t_re + 60, &[(ALICE.into(), true)], true, false);
            record_spans(&mut conn, t_re + 60, &batch5).unwrap();
            // App stops for 2 offline days (no further writes).
        }
        {
            // Restart 2 days later with fresh tracker: previous run's spans must NOT extend across the 2 offline days.
            let mut conn = open_store(&path).unwrap();
            let mut tr2 = PresenceTracker::default();
            let t_later = t0 + 2 * 86_400;
            let batch = tr2.observe(ME, t_later, &[(ALICE.into(), false)], true, false);
            record_spans(&mut conn, t_later, &batch).unwrap();

            let (alice_on, alice_obs, alice_first) = read_store_spans(&conn, ALICE);
            assert_eq!(alice_first, Some(t0));
            assert_eq!(
                alice_on,
                vec![Interval::new(t0, t0 + 120), Interval::new(t0 + 3600, t0 + 3660)],
                "disconnect gap and 2 offline days must never be counted as online"
            );
            assert_eq!(alice_obs, alice_on);

            let (bob_on, bob_obs, bob_first) = read_store_spans(&conn, BOB);
            assert_eq!(bob_first, Some(t0), "first offline observation is recorded");
            assert!(bob_on.is_empty());
            assert_eq!(bob_obs, vec![Interval::new(t0, t0 + 60)], "removed friend's coverage ended when removed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vrcx_excludes_neutral_owner_zero_legacy_unscoped_and_visits_without_exit() {
        // 1. VRCX-0 with owner_id = 0 neutral row and two separate accounts ME (1) and BOB (2).
        let db = Connection::open_in_memory().unwrap();
        let p_me = vrchat_accounts::vrcx_table_prefix(ME);
        let p_bob = vrchat_accounts::vrcx_table_prefix(BOB);
        db.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners (id, user_id) VALUES (1, '{ME}'), (2, '{BOB}');
             CREATE TABLE \"{p_me}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER);
             CREATE TABLE \"{p_bob}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER);
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);
             INSERT INTO gamelog_location (created_at, time, owner_id) VALUES
               ('2026-11-29T10:00:00Z', 3600000, 0),
               ('2026-11-29T14:00:00Z', 0, 1),
               ('2026-11-29T20:00:00Z', 3600000, 1),
               ('2026-11-29T08:00:00Z', 7200000, 2);
             INSERT INTO gamelog_join_leave (created_at, type, user_id, time, owner_id) VALUES
               ('2026-11-29T11:00:00Z', 'OnPlayerLeft', '{ALICE}', 1800000, 0);"
        ))
        .unwrap();

        let now = utc(2026, 12, 1, 0, 0);
        let ext_me = read_vrcx_presence(&db, Some(ME), &p_me, ALICE, now, false);
        assert_eq!(
            ext_me.owner_intervals,
            vec![Interval::new(utc(2026, 11, 29, 20, 0), utc(2026, 11, 29, 21, 0))],
            "owner_id=0 and visit without exit (time=0) must be excluded"
        );
        assert!(ext_me.friend_intervals.is_empty(), "owner_id=0 join_leave must not leak into ME");

        let ext_bob = read_vrcx_presence(&db, Some(BOB), &p_bob, ALICE, now, false);
        assert_eq!(
            ext_bob.owner_intervals,
            vec![Interval::new(utc(2026, 11, 29, 8, 0), utc(2026, 11, 29, 10, 0))],
            "BOB sees only BOB's schedule"
        );

        // 2. Legacy VRCX without owner_id column: unscoped gamelog_location must not be attributed.
        let legacy = Connection::open_in_memory().unwrap();
        legacy
            .execute_batch(&format!(
                "CREATE TABLE \"{p_me}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER);
                 CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, time INTEGER);
                 INSERT INTO gamelog_location (created_at, time) VALUES ('2026-11-29T20:00:00Z', 3600000);"
            ))
            .unwrap();
        let ext_legacy = read_vrcx_presence(&legacy, Some(ME), &p_me, ALICE, now, false);
        assert!(ext_legacy.owner_intervals.is_empty(), "unscoped legacy gamelog_location has no ownership proof");
    }

    #[test]
    fn vrcnext_distinguishes_primary_secondary_unknown_and_visit_without_exit() {
        let dir = crate::paths::test_roots().config.join(format!("vrcnext-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let primary_path = dir.join("VRCNData.db");
        let secondary_path = dir.join(format!("{BOB}_VRCNData.db"));
        let unknown = "usr_99999999-9999-9999-9999-999999999999";

        // Primary account ME -> VRCNData.db; Secondary account BOB -> {BOB}_VRCNData.db.
        std::fs::write(
            dir.join("settings.json"),
            serde_json::json!({
                "ActiveAccountId": "acc-2",
                "Accounts": [
                    { "AccountId": "acc-1", "UserId": ME, "IsPrimary": true },
                    { "AccountId": "acc-2", "UserId": BOB, "IsPrimary": false }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let make_db = |path: &Path, start: &str, left: &str| {
            let db = Connection::open(path).unwrap();
            db.execute_batch(&format!(
                "CREATE TABLE friend_events (id INTEGER PRIMARY KEY, timestamp TEXT, friend_id TEXT, type TEXT);
                 CREATE TABLE events (id INTEGER PRIMARY KEY, timestamp TEXT, left_at TEXT, type TEXT);
                 INSERT INTO events (timestamp, left_at, type) VALUES
                   ('2026-11-29T14:00:00Z', '', 'instance_join'),
                   ('{start}', '{left}', 'instance_join');"
            ))
            .unwrap();
        };
        make_db(&primary_path, "2026-11-29T20:00:00Z", "2026-11-29T21:30:00Z");
        make_db(&secondary_path, "2026-11-29T09:00:00Z", "2026-11-29T11:00:00Z");

        assert_eq!(vrchat_accounts::vrcnext_db_for_account(&dir, ME), Some(primary_path.clone()));
        assert_eq!(vrchat_accounts::vrcnext_db_for_account(&dir, BOB), Some(secondary_path.clone()));
        assert_eq!(vrchat_accounts::vrcnext_db_for_account(&dir, unknown), None, "unknown account must never open VRCNData.db");

        let now = utc(2026, 12, 1, 0, 0);
        let db_me = vrchat_accounts::open(&primary_path).unwrap();
        let ext_me = read_vrcnext_presence(&db_me, ALICE, now, false);
        assert_eq!(
            ext_me.owner_intervals,
            vec![Interval::new(utc(2026, 11, 29, 20, 0), utc(2026, 11, 29, 21, 30))],
            "primary sees only its own valid stay; visit without left_at is not fabricated as 20m"
        );
        let db_bob = vrchat_accounts::open(&secondary_path).unwrap();
        let ext_bob = read_vrcnext_presence(&db_bob, ALICE, now, false);
        assert_eq!(
            ext_bob.owner_intervals,
            vec![Interval::new(utc(2026, 11, 29, 9, 0), utc(2026, 11, 29, 11, 0))],
            "secondary sees only its own named database schedule"
        );

        drop(db_me);
        drop(db_bob);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_writers_preserve_transaction_order_and_row_cap_holds_between_prunes() {
        let dir = crate::paths::test_roots().config.join(format!("presence-conc-{}", uuid::Uuid::new_v4().simple()));
        let path = db_file_in(&dir, ME);
        let t0 = utc(2026, 12, 1, 10, 0);

        // Two separate connections (simulating two app instances / writers) writing concurrently.
        std::thread::scope(|sc| {
            for worker in 0..2i64 {
                let p = path.clone();
                sc.spawn(move || {
                    let mut conn = open_store(&p).unwrap();
                    for i in 0..30i64 {
                        let s = t0 + (worker * 1000 + i) * 300;
                        record_spans(
                            &mut conn,
                            s + 120,
                            &[SpanRecord {
                                user_id: ALICE.into(),
                                kind: SPAN_ONLINE,
                                start_at: s,
                                end_at: s + 120,
                            }],
                        )
                        .unwrap();
                    }
                });
            }
        });
        {
            let conn = open_store(&path).unwrap();
            let (on, _, _) = read_store_spans(&conn, ALICE);
            assert_eq!(on.len(), 60, "every span from both concurrent writers must survive");
        }

        // Exceeding the row cap in a burst between periodic prunes enforces the cap immediately.
        let path_cap = db_file_in(&dir, BOB);
        {
            let mut conn = open_store(&path_cap).unwrap();
            let batch: Vec<SpanRecord> = (0..120i64)
                .map(|i| SpanRecord {
                    user_id: ALICE.into(),
                    kind: SPAN_OBSERVED,
                    start_at: t0 + i * 300,
                    end_at: t0 + i * 300 + 60,
                })
                .collect();
            record_spans_capped(&mut conn, t0 + 120 * 300, &batch, 50).unwrap();
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM presence_spans", [], |r| r.get(0)).unwrap();
            assert!(count <= 50, "row cap must hold immediately without waiting for 6h prune, got {count}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn peak_day_and_peak_hours_describe_same_active_day_wrap_midnight_and_skip_tiny_samples() {
        let now = utc(2026, 12, 7, 12, 0);
        // 1. Mon..Fri each have 40m at 10:00..10:40 (200m summed across week at 10:00, 40m/day).
        //    Saturday has 120m at 22:00..00:00 + 60m Sunday 00:00..01:00 (busiest day, 0m at 10:00!).
        let mut friend_sessions = Vec::new();
        for d in 0..5i64 {
            let s = utc(2026, 11, 30, 10, 0) + d * 86_400; // Mon..Fri
            friend_sessions.push(Interval::new(s, s + 40 * 60));
        }
        let sat = utc(2026, 12, 5, 22, 0); // Saturday 22:00..Sunday 01:00
        friend_sessions.push(Interval::new(sat, sat + 3 * 3600));
        let raw = PersonPresenceRaw {
            friend_sessions,
            earliest_known: Some(utc(2026, 11, 30, 0, 0)),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days7, now, &|_| 0);
        assert_eq!(hm.peak_day, Some(5), "Saturday is the busiest day");
        assert_eq!(
            hm.peak_hours,
            Some((22, 1)),
            "peak window must start on Saturday's active hours (wrapping into Sunday 01:00), never weekdays' 10:00"
        );
        assert!(hm.friend.minutes_at(5, 22) > 0);

        // 2. Single 1-hour session at Sat 21:00..22:00 never starts on empty 19:00/20:00 and trims trailing empty bins.
        let single = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 12, 5, 21, 0), utc(2026, 12, 5, 22, 0))],
            earliest_known: Some(utc(2026, 11, 30, 0, 0)),
            ..Default::default()
        };
        let hm_single = aggregate_with_tz(ALICE, &single, Period::Days7, now, &|_| 0);
        assert_eq!(hm_single.peak_day, Some(5));
        assert_eq!(hm_single.peak_hours, Some((21, 22)));

        // 3. Too little data (< 30 min) shows no peak rather than a guess.
        let tiny = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 12, 5, 21, 0), utc(2026, 12, 5, 21, 10))],
            earliest_known: Some(utc(2026, 11, 30, 0, 0)),
            ..Default::default()
        };
        let hm_tiny = aggregate_with_tz(ALICE, &tiny, Period::Days7, now, &|_| 0);
        assert_eq!(hm_tiny.peak_day, None);
        assert_eq!(hm_tiny.peak_hours, None);
    }

    #[test]
    fn twelve_day_history_within_ninety_day_period_does_not_claim_recency_weighting() {
        let now = utc(2026, 12, 9, 20, 0);
        let twelve_days_ago = now - 12 * 86_400;
        let s = now - 2 * 86_400;
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(s, s + 3600)],
            friend_observed: vec![Interval::new(twelve_days_ago, now)],
            ..Default::default()
        };
        for p in Period::ALL {
            let hm = aggregate_with_tz(ALICE, &raw, p, now, &|_| 0);
            assert!(
                !hm.weighted_recent,
                "12-day history has no observation before 30d cutoff, so weighted_recent must be false for {p:?}"
            );
        }

        // With observation on both sides of the 30d cutoff, ONLY Days90 reports weighted_recent = true.
        let long_raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(now - 60 * 86_400, now - 60 * 86_400 + 3600), Interval::new(s, s + 3600)],
            friend_observed: vec![Interval::new(now - 65 * 86_400, now)],
            ..Default::default()
        };
        for p in Period::ALL {
            let hm = aggregate_with_tz(ALICE, &long_raw, p, now, &|_| 0);
            assert_eq!(hm.weighted_recent, p == Period::Days90, "weighted_recent mismatch for {p:?}");
        }
    }

    #[test]
    fn short_history_sample_is_derived_from_twelve_days_of_observations() {
        let now = utc(2026, 12, 9, 20, 0);
        let full = sample_heatmap(ALICE, Period::Days90, now);
        let short = sample_short_heatmap(ALICE, Period::Days90, now);
        assert!(short.session_count > 0 && short.session_count < full.session_count / 3);
        assert!(short.partial_history);
        assert!(!short.weighted_recent, "12-day fixture has no observation before 30d cutoff");
        assert_eq!(short.collecting_since, Some(now - 12 * 86_400));
        assert!(full.weighted_recent);
        assert!(!full.friend.is_observed(0, 4), "early morning 04:00 is unobserved in sample fixture");
        assert!(full.friend.is_observed(0, 10) && full.friend.share_at(0, 10) == 0, "mid-morning 10:00 is observed zero");
    }

    /// RFC 3339 text for a test row (VRCX writes milliseconds and `Z`).
    fn iso(ts: i64) -> String {
        let t = time::OffsetDateTime::from_unix_timestamp(ts).unwrap();
        format!("{}Z", t.format(time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].000")).unwrap())
    }

    /// A VRCX database for `ME` in memory: `transitions` are `(user, at, "Online"|"Offline", time_ms)`, `busy` are times
    /// of other real-time rows (a friend's place changing), as a running VRCX writes them.
    fn vrcx_db(transitions: &[(&str, i64, &str, i64)], busy: &[i64]) -> (Connection, String) {
        let db = Connection::open_in_memory().unwrap();
        let p = vrchat_accounts::vrcx_table_prefix(ME);
        db.execute_batch(&format!(
            "CREATE TABLE \"{p}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER);
             CREATE TABLE \"{p}_feed_gps\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT);"
        ))
        .unwrap();
        for (user, at, kind, ms) in transitions {
            db.execute(
                &format!("INSERT INTO \"{p}_feed_online_offline\" (created_at, user_id, type, time) VALUES (?1, ?2, ?3, ?4)"),
                params![iso(*at), user, kind, ms],
            )
            .unwrap();
        }
        for at in busy {
            db.execute(&format!("INSERT INTO \"{p}_feed_gps\" (created_at, user_id) VALUES (?1, ?2)"), params![iso(*at), BOB]).unwrap();
        }
        (db, p)
    }

    fn every(from: i64, to: i64, step: i64) -> Vec<i64> {
        (0..).map(|i| from + i * step).take_while(|&t| t <= to).collect()
    }

    fn raw_of(ext: &ExternalPresence) -> PersonPresenceRaw {
        PersonPresenceRaw {
            friend_sessions: ext.friend_intervals.clone(),
            friend_observed: ext.friend_observed.clone(),
            owner_sessions: ext.owner_intervals.clone(),
            owner_observed: ext.owner_observed.clone(),
            earliest_known: ext.earliest,
            sources: Sources { vrcx: true, ..Default::default() },
        }
    }

    #[test]
    fn recorded_times_parse_every_fraction_length_and_never_a_bare_date() {
        let base = utc(2026, 12, 10, 5, 6) + 41;
        assert_eq!(recorded_at("2026-12-10T05:06:41.388Z"), Some(base), "VRCX");
        assert_eq!(recorded_at("2026-12-10T05:06:41.4509415Z"), Some(base), "VRCNext writes seven digits");
        assert_eq!(recorded_at("2026-12-10T05:06:41.450941500+00:00"), Some(base), "VRCX-0 writes nine");
        assert_eq!(recorded_at("2026-12-10T06:06:41.450941+01:00"), Some(base));
        assert_eq!(recorded_at("2026-12-10"), None, "a date alone would land at a made-up midnight");
        assert_eq!(recorded_at("2026-12-10 05:06:41"), None);
        assert_eq!(recorded_at(""), None);
    }

    /// Live read (batch 1211): one friend stayed in VRChat for 112 hours; VRCX capped the session at 24 h from its end and
    /// VRCNext at 24 h from its start, so the two imports together said 48 h. Both now say the whole session, once.
    #[test]
    fn one_long_session_in_two_recorders_counts_once_and_whole() {
        let t0 = utc(2026, 11, 2, 0, 0);
        let len = 112 * 3600;
        let busy = every(t0 - 3600, t0 + len + 3600, 1800);
        let now = t0 + len + 7200;
        let (db, p) = vrcx_db(&[(ALICE, t0, "Online", 0), (ALICE, t0 + len, "Offline", len * 1000)], &busy);
        let vrcx = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert_eq!(vrcx.friend_intervals, vec![Interval::new(t0, t0 + len)], "VRCX measured all 112 hours itself");

        let next = Connection::open_in_memory().unwrap();
        next.execute_batch(
            "CREATE TABLE friend_events (id INTEGER PRIMARY KEY, timestamp TEXT, friend_id TEXT, type TEXT);
             CREATE TABLE events (id INTEGER PRIMARY KEY, timestamp TEXT, left_at TEXT, type TEXT);",
        )
        .unwrap();
        for (at, kind, who) in [(t0 + 5, "friend_online", ALICE), (t0 + len + 10, "friend_offline", ALICE)]
            .into_iter()
            .chain(busy.iter().map(|&t| (t, "friend_gps", BOB)))
        {
            next.execute("INSERT INTO friend_events (timestamp, friend_id, type) VALUES (?1, ?2, ?3)", params![iso(at), who, kind]).unwrap();
        }
        let vrcnext = read_vrcnext_presence(&next, ALICE, now, false);
        assert_eq!(vrcnext.friend_intervals, vec![Interval::new(t0 + 5, t0 + len + 10)], "VRCNext ran throughout: no cap either");

        let mut raw = raw_of(&vrcx);
        raw.friend_sessions = merge_intervals([vrcx.friend_intervals.clone(), vrcnext.friend_intervals.clone()].concat(), 0);
        raw.friend_observed = merge_intervals([vrcx.friend_observed.clone(), vrcnext.friend_observed.clone()].concat(), 0);
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, now, &|_| 0);
        assert_eq!(hm.session_count, 1);
        assert!((hm.friend_hours - (len + 10) as f32 / 3600.0).abs() < 0.01, "once and whole, got {} h", hm.friend_hours);
    }

    /// VRCX was silent for five hours (closed): that stretch is unknown, never offline and never online, even though an
    /// Online before it and an Offline after it pair up. What VRCX measured after its restart is online.
    #[test]
    fn a_recorder_silence_is_no_data_and_a_restart_keeps_what_it_measured() {
        let t0 = utc(2026, 11, 2, 0, 0); // a Monday
        let now = t0 + 2 * 86_400;
        let mut busy = every(t0, t0 + 2 * 3600, 1200);
        busy.extend(every(t0 + 7 * 3600, t0 + 10 * 3600, 1200));
        let (db, p) = vrcx_db(&[(ALICE, t0 + 3600, "Online", 0), (ALICE, t0 + 8 * 3600, "Offline", 3600 * 1000)], &busy);
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert_eq!(
            ext.friend_intervals,
            vec![Interval::new(t0 + 3600, t0 + 2 * 3600), Interval::new(t0 + 7 * 3600, t0 + 8 * 3600)]
        );
        assert_eq!(ext.friend_observed, vec![Interval::new(t0 + 3600, t0 + 2 * 3600), Interval::new(t0 + 7 * 3600, t0 + 10 * 3600)]);
        let hm = aggregate_with_tz(ALICE, &raw_of(&ext), Period::Days7, now, &|_| 0);
        assert!(!hm.friend.is_observed(0, 0), "before the friend was first seen");
        assert_eq!(hm.friend.share_at(0, 1), 100);
        for h in 2..7 {
            assert!(!hm.friend.is_observed(0, h), "VRCX was closed at {h}:00: no data, not 0%");
        }
        assert_eq!(hm.friend.share_at(0, 7), 100, "measured after the restart");
        assert!(hm.friend.is_observed(0, 9) && hm.friend.share_at(0, 9) == 0, "VRCX running, friend offline: a real 0%");
        assert!((hm.friend_hours - 2.0).abs() < 0.01);
    }

    /// An Online followed by another Online: the Offline between was missed, so when the friend left is unknown. That
    /// stretch is no data for this friend (not hours of made-up play, not hours of made-up absence).
    #[test]
    fn a_missed_offline_leaves_that_stretch_unknown_for_that_friend() {
        let t0 = utc(2026, 11, 2, 0, 0);
        let now = t0 + 2 * 86_400;
        let busy = every(t0, t0 + 10 * 3600, 1200);
        let (db, p) = vrcx_db(
            &[(ALICE, t0 + 3600, "Online", 0), (ALICE, t0 + 5 * 3600, "Online", 0), (ALICE, t0 + 6 * 3600, "Offline", 3600 * 1000)],
            &busy,
        );
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert_eq!(ext.friend_intervals, vec![Interval::new(t0 + 5 * 3600, t0 + 6 * 3600)]);
        let hm = aggregate_with_tz(ALICE, &raw_of(&ext), Period::Days7, now, &|_| 0);
        for h in 1..5 {
            assert!(!hm.friend.is_observed(0, h), "{h}:00 is unknown for this friend");
        }
        assert_eq!(hm.friend.share_at(0, 5), 100);
        assert!(hm.friend.is_observed(0, 7) && hm.friend.share_at(0, 7) == 0);
    }

    /// Live read (batch 1211): VRCX writes `time` as '' (text) on every Online row. A typed read failed those rows and
    /// dropped them all, so only the time VRCX measured since its last restart was ever counted (for a friend who stays
    /// on for days, a small part of it). Here VRCX restarted (a 20-minute silence) two hours before the friend left: the
    /// whole session counts.
    #[test]
    fn online_rows_whose_time_is_text_are_read_and_a_restart_keeps_the_whole_session() {
        let t0 = utc(2026, 11, 2, 0, 0);
        let now = t0 + 2 * 86_400;
        let mut busy = every(t0 - 600, now, 600);
        busy.retain(|&t| !(t0 + 6 * 3600 - 1200..t0 + 6 * 3600).contains(&t)); // the restart
        let (db, p) = vrcx_db(&[(ALICE, t0 + 8 * 3600, "Offline", 2 * 3600 * 1000)], &busy);
        db.execute(
            &format!("INSERT INTO \"{p}_feed_online_offline\" (created_at, user_id, type, time) VALUES (?1, ?2, 'Online', '')"),
            params![iso(t0), ALICE],
        )
        .unwrap();
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert_eq!(ext.friend_intervals, vec![Interval::new(t0, t0 + 8 * 3600)], "the Online row is read; VRCX ran throughout");
    }

    /// Live read (batch 1211): a friend's last row in every tool was an Online more than a year ago (a recorder stops
    /// writing about someone who leaves the friends list, Offline included). Running on, the recorder proves nothing
    /// about them: online up to its last row about them, no data after, never a year of play.
    #[test]
    fn a_last_online_counts_to_the_last_row_about_them_and_no_data_after() {
        let t0 = utc(2026, 11, 2, 0, 0); // a Monday
        let now = t0 + 3 * 86_400;
        let (db, p) = vrcx_db(&[(ALICE, t0 + 3600, "Online", 0)], &every(t0, now, 1200));
        db.execute(&format!("INSERT INTO \"{p}_feed_gps\" (created_at, user_id) VALUES (?1, ?2)"), params![iso(t0 + 3 * 3600), ALICE]).unwrap();
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, false);
        assert_eq!(ext.friend_intervals, vec![Interval::new(t0 + 3600, t0 + 3 * 3600)], "to their last place change");
        assert_eq!(ext.friend_observed, vec![Interval::new(t0 + 3600, t0 + 3 * 3600)], "nothing known about them after");
        let hm = aggregate_with_tz(ALICE, &raw_of(&ext), Period::Days7, now, &|_| 0);
        assert!((hm.friend_hours - 2.0).abs() < 0.01);
        assert!(!hm.friend.is_observed(1, 12), "a day later: no data, not online and not 0%");

        // The friends list says they are online now: the session runs on to now (a long stay in one world writes nothing).
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, now, true);
        assert_eq!(ext.friend_intervals, vec![Interval::new(t0 + 3600, now)]);
        // …but never from an Online too old to be one session.
        let later = t0 + 30 * 86_400;
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, later, true);
        assert_eq!(ext.friend_intervals, vec![Interval::new(t0 + 3600, t0 + 3 * 3600)]);
    }

    /// A friend with no history of their own gets nothing from the owner's history: no "since", no source, no cells.
    #[test]
    fn owner_history_alone_says_nothing_about_a_friend() {
        let t0 = utc(2026, 11, 2, 0, 0);
        let (db, p) = vrcx_db(&[(BOB, t0, "Online", 0), (BOB, t0 + 3600, "Offline", 3600 * 1000)], &every(t0, t0 + 7200, 600));
        let ext = read_vrcx_presence(&db, Some(ME), &p, ALICE, t0 + 86_400, false);
        assert!(ext.friend_intervals.is_empty() && ext.friend_observed.is_empty() && ext.earliest.is_none());
        let hm = aggregate_with_tz(ALICE, &raw_of(&ext), Period::Days7, t0 + 86_400, &|_| 0);
        assert!((0..7).all(|d| (0..24).all(|h| !hm.friend.is_observed(d, h))));
        assert_eq!(hm.collecting_since, None);
    }

    /// Weeks with a 25-hour or a 23-hour Sunday (Europe/Paris): the repeated 02:00 hour holds two observed hours, the
    /// skipped one none, so a share there is still a share of observed time.
    #[test]
    fn daylight_saving_weeks_observe_the_repeated_hour_twice_and_the_skipped_hour_never() {
        let fall_switch = utc(2026, 10, 25, 1, 0);
        let paris_fall = move |ts: i64| if ts < fall_switch { 7200 } else { 3600 };
        let (start, end) = (utc(2026, 10, 18, 22, 0), utc(2026, 10, 25, 23, 0)); // local Mon 00:00 .. next Mon 00:00
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 10, 25, 0, 0), utc(2026, 10, 25, 1, 0))], // the first 02:00
            friend_observed: vec![Interval::new(start, end)],
            earliest_known: Some(start),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, end, &paris_fall);
        assert_eq!(hm.friend.observed_minutes_at(6, 2), 120);
        assert_eq!(hm.friend.share_at(6, 2), 50, "online in one of the two observed 02:00 hours");
        assert_eq!(hm.friend.observed_minutes_at(6, 1), 60);
        assert_eq!(hm.friend.observed_minutes_at(0, 0), 60);
        let total: u32 = hm.friend.observed_minutes.iter().sum();
        assert_eq!(total, 169 * 60, "a 25-hour Sunday");

        let spring_switch = utc(2026, 3, 29, 1, 0);
        let paris_spring = move |ts: i64| if ts < spring_switch { 3600 } else { 7200 };
        let (start, end) = (utc(2026, 3, 22, 23, 0), utc(2026, 3, 29, 22, 0));
        let raw = PersonPresenceRaw {
            friend_sessions: vec![Interval::new(utc(2026, 3, 29, 0, 30), utc(2026, 3, 29, 1, 30))],
            friend_observed: vec![Interval::new(start, end)],
            earliest_known: Some(start),
            ..Default::default()
        };
        let hm = aggregate_with_tz(ALICE, &raw, Period::Days30, end, &paris_spring);
        assert!(!hm.friend.is_observed(6, 2), "02:00 does not exist that Sunday");
        assert_eq!(hm.friend.share_at(6, 1), 50);
        assert_eq!(hm.friend.share_at(6, 3), 50);
        let total: u32 = hm.friend.observed_minutes.iter().sum();
        assert_eq!(total, 167 * 60, "a 23-hour Sunday");
    }
}
