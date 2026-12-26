//! A file of another tool, open to be read: which tool's it is, and its values checked one by one. Nothing in it is trusted and nothing of it is
//! run: its views and triggers are off, a text longer than [`LONGEST`] makes it unreadable.

use super::{copy::Watch, No};
use crate::history_store::Source;
use crate::vrchat_accounts as va;
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The longest text or blob of a row that is read; none of the columns used come near.
const LONGEST: i32 = 1 << 20;
/// The longest name kept, in characters.
pub(super) const NAME: usize = 200;
/// The longest address of a video kept.
const ADDRESS: usize = 4096;
const DAY: i64 = 86_400_000;
/// How much a row's time may be off beside another's of the same visit: two lines of a log written one after the other.
const JITTER: i64 = 120_000;

/// The private copy of a file ([`super::copy`]), open to be read.
pub(super) struct Db {
    pub(super) db: Connection,
    /// Its own tables (not views, not virtual ones) with their columns (not computed ones), all in lower case.
    tables: BTreeMap<String, BTreeSet<String>>,
}

impl Db {
    pub(super) fn open(copy: &Path, watch: &Watch) -> Result<Db, No> {
        let db = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        watch.over(&db);
        guarded(&db)?;
        let whole: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?; // i18n: not shown (SQL)
        if whole != "ok" {
            return Err(No::Damaged);
        }
        let mut tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        {
            let mut q = db
                .prepare("SELECT lower(m.name), lower(c.name) FROM sqlite_schema m, pragma_table_xinfo(m.name) c WHERE m.type = 'table' AND upper(m.sql) GLOB 'CREATE TABLE*' AND c.hidden = 0") // i18n: not shown (SQL)
                ?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (table, column) = row.map_err(|_| No::Damaged)?;
                tables.entry(table).or_default().insert(column);
            }
        }
        Ok(Db { db, tables })
    }

    pub(super) fn has(&self, table: &str, columns: &[&str]) -> bool {
        self.tables.get(&table.to_ascii_lowercase()).is_some_and(|t| columns.iter().all(|c| t.contains(&c.to_ascii_lowercase())))
    }

    /// The column where the table has it (an older version may not).
    pub(super) fn column(&self, table: &str, column: &str) -> String {
        if self.has(table, &[column]) { format!("\"{column}\"") } else { "NULL".into() } // i18n: not shown (SQL)
    }

    /// Whose the database is, by its tables.
    pub(super) fn source(&self) -> Result<Source, No> {
        let known: [(Source, &[(&str, &[&str])]); 7] = [
            (Source::Vrcm, &[("vrcm_statistics", &["owner_user_id", "version"])]), // i18n: not shown (SQL)
            (Source::Vrcm, &[("friend_activity_events", &["ownerUserId", "friendUserId", "displayName", "type", "occurredAtMillis"]), ("friend_activity_sessions", &["ownerUserId", "friendUserId", "displayName", "startedAtMillis", "endedAtMillis", "durationMillis"])]), // i18n: not shown (SQL)
            (Source::Vrcaa, &[("feed", &["type", "feedId", "friendId", "friendName", "worldId", "feedTimestamp"])]), // i18n: not shown (SQL)
            (Source::ActivityTools, &[("ActivityLogs", &["ID", "ActivityType", "Timestamp", "UserName", "WorldID", "WorldName"])]), // i18n: not shown (SQL)
            (Source::Timeline, &[("WorldVisits", &["Id", "WorldId", "WorldName", "InstanceId", "JoinedAt", "LeftAt"]), ("PlayerSessions", &["WorldVisitId", "DisplayName", "UserId", "JoinedAt", "LeftAt"])]), // i18n: not shown (SQL)
            (Source::Albums, &[("VRChatWorldJoinLogModels", &["worldId", "worldName", "worldInstanceId", "joinDateTime"]), ("VRChatPlayerJoinLogModels", &["playerId", "playerName", "joinDateTime"]), ("VRChatPlayerLeaveLogModels", &["playerId", "playerName", "leaveDateTime"])]), // i18n: not shown (SQL)
            (Source::PhotoN, &[("sessions", &["id", "started_at", "ended_at", "world_id", "instance_id"]), ("session_players", &["session_id", "user_id", "display_name", "joined_at", "left_at"]), ("worlds", &["id", "world_id", "name"])]), // i18n: not shown (SQL)
        ];
        if let Some((source, _)) = known.iter().find(|(_, tables)| tables.iter().all(|(t, c)| self.has(t, c))) {
            return Ok(*source);
        }
        // VRCToolBox and the one before it, VRC Memory Archive, VRCLogAnalyzer.
        let names: [&[(&str, &[&str])]; 4] = [
            &[("WorldVisits", &["WorldName", "VisitTime"])],                                              // i18n: not shown (SQL)
            &[("USER_ACTIVITY", &[]), ("WORLD_VISIT", &[])],                                              // i18n: not shown (SQL)
            &[("visits", &["world_name", "entry_time"]), ("player_events", &[])],                         // i18n: not shown (SQL)
            &[("WorldVisitHistory", &[]), ("UserEncounterHistory", &[])],                                 // i18n: not shown (SQL)
        ];
        if names.iter().any(|tables| tables.iter().all(|(t, c)| self.has(t, c))) {
            return Err(No::NamesOnly);
        }
        if self.has("configs", &["key", "value"]) && self.has("gamelog_location", &["created_at", "location"]) {
            let source = match (self.has("owners", &["user_id"]), va::in_seconds(&self.db)) {
                (_, true) => Source::Vrcx0Nanashi,
                (true, _) => Source::Vrcx0,
                _ => Source::Vrcx,
            };
            return Err(No::Theirs(source));
        }
        if self.has("friend_events", &["friend_id", "timestamp"]) && self.has("event_players", &["event_id", "user_id"]) {
            return Err(No::Theirs(Source::Vrcnext));
        }
        Err(No::Unknown)
    }
}

/// Nothing of the file's own is run, and nothing in it is trusted.
pub(super) fn guarded(db: &Connection) -> rusqlite::Result<()> {
    for (what, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        db.set_db_config(what, on)?;
    }
    for (limit, most) in [(Limit::SQLITE_LIMIT_LENGTH, LONGEST), (Limit::SQLITE_LIMIT_ATTACHED, 0), (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100), (Limit::SQLITE_LIMIT_COLUMN, 500), (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 1)] {
        db.set_limit(limit, most)?;
    }
    db.execute_batch("PRAGMA query_only = ON; PRAGMA cell_size_check = ON; PRAGMA mmap_size = 0;")?; // i18n: not shown (SQL)
    db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0)).map(drop) // i18n: not shown (SQL)
}

/// A text of a row, whatever its column was declared as: nothing for anything else.
pub(super) fn text(r: &Row, i: usize) -> String {
    match r.get_ref(i) {
        Ok(ValueRef::Text(t)) => std::str::from_utf8(t).unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

pub(super) fn number(r: &Row, i: usize) -> Option<i64> {
    match r.get_ref(i) {
        Ok(ValueRef::Integer(n)) => Some(n),
        Ok(ValueRef::Text(t)) => std::str::from_utf8(t).ok()?.trim().parse().ok(),
        _ => None,
    }
}

/// A name as it may be shown: one line, no signs that turn the text around, not without end.
pub(super) fn name(raw: &str) -> String {
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    raw.chars().filter(|c| !c.is_control() && !turns(*c)).take(NAME).collect::<String>().trim().to_string()
}

/// A place as `world:instance` with its world's id: none when either is not one. A world alone is a place without an instance.
pub(super) fn placed(location: &str) -> Option<(String, String)> {
    let (world, instance) = location.trim().split_once(':').unwrap_or((location.trim(), ""));
    if !crate::vrchat_log::is_world_id(world) || !crate::vrchat_log::is_instance(instance) {
        return None;
    }
    Some((world.to_string(), if instance.is_empty() { world.to_string() } else { format!("{world}:{instance}") }))
}

pub(super) fn address(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && url.len() <= ADDRESS && !url.chars().any(|c| c.is_control() || c.is_whitespace()) // i18n: not shown (an address)
}

/// A time these tools write as text (`2026-12-23 18:04:05.1234567`, with `T`, a fraction and a zone or not) in Unix milliseconds, and whether it says
/// its zone; without one, as if it were UTC.
pub(super) fn written(at: &str) -> Option<(i64, bool)> {
    let at = at.trim();
    let b = at.as_bytes();
    let digits = |from: usize, n: usize| -> Option<i64> { b.get(from..from + n)?.iter().try_fold(0, |v, c| c.is_ascii_digit().then(|| v * 10 + i64::from(c - b'0'))) };
    let sign = |i: usize, any: &[u8]| b.get(i).is_some_and(|c| any.contains(c));
    if !(sign(4, b"-") && sign(7, b"-") && sign(10, b" T") && sign(13, b":") && sign(16, b":")) {
        return None;
    }
    let month = time::Month::try_from(u8::try_from(digits(5, 2)?).ok()?).ok()?;
    let day = time::Date::from_calendar_date(i32::try_from(digits(0, 4)?).ok()?, month, u8::try_from(digits(8, 2)?).ok()?).ok()?;
    let clock = time::Time::from_hms(u8::try_from(digits(11, 2)?).ok()?, u8::try_from(digits(14, 2)?).ok()?, u8::try_from(digits(17, 2)?).ok()?).ok()?;
    let mut ms = time::PrimitiveDateTime::new(day, clock).assume_utc().unix_timestamp() * 1000;
    let mut i = 19;
    if sign(i, b".") {
        let from = i + 1;
        i = from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        ms += (0..3).fold(0, |v, k| v * 10 + if from + k < i { i64::from(b[from + k] - b'0') } else { 0 });
    }
    let zone = at.get(i..)?.trim();
    if zone.is_empty() {
        return Some((ms, false));
    }
    if zone.eq_ignore_ascii_case("z") {
        return Some((ms, true));
    }
    let z = zone.as_bytes();
    let two = |k: usize| -> Option<i64> { z.get(k..k + 2)?.iter().try_fold(0, |v, c| c.is_ascii_digit().then(|| v * 10 + i64::from(c - b'0'))) };
    let (hours, minutes) = match z.len() {
        6 if z[3] == b':' => (two(1)?, two(4)?),
        5 => (two(1)?, two(3)?),
        _ => return None,
    };
    // No clock is further from UTC than 14 hours.
    let minutes = Some(hours * 60 + minutes).filter(|m| minutes < 60 && *m <= 14 * 60)?;
    let minutes = match z[0] {
        b'+' => minutes,
        b'-' => -minutes,
        _ => return None,
    };
    Some((ms - minutes * 60_000, true))
}

/// A time as a row has it, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Time {
    /// Of UTC.
    Sure(i64),
    /// Of the clock on the wall, as if it were UTC's.
    Shown(i64),
}

impl Time {
    pub(super) fn of(text: &str) -> Option<Time> {
        written(text).map(|(ms, zoned)| if zoned { Time::Sure(ms) } else { Time::Shown(ms) })
    }
}

/// The clock on this computer's wall, to place times written without a zone, by the rules it had on that day.
pub(super) struct Wall<'a> {
    /// The distance from UTC in seconds at a time of UTC in seconds.
    pub offset: &'a dyn Fn(i64) -> i32,
    /// The time placed before.
    pub last: Option<i64>,
}

impl Wall<'_> {
    /// When the wall showed `t`: twice in the hour an autumn night has twice, once else. An hour the night skips is moved on as the clock was.
    fn when(&self, t: Time) -> (i64, i64) {
        let shown = match t {
            Time::Sure(ms) => return (ms, ms),
            Time::Shown(ms) => ms,
        };
        let at = |utc: i64| i64::from((self.offset)(utc.div_euclid(1000))) * 1000;
        let (a, b) = (shown - at(shown - DAY), shown - at(shown + DAY));
        match (shown - at(a) == a, shown - at(b) == b) {
            (true, true) => (a.min(b), a.max(b)),
            (false, true) => (b, b),
            _ => (a, a),
        }
    }

    /// The first time of `t` that is not before `least`; none is: the first there is.
    fn from(&self, t: Time, least: i64) -> i64 {
        let (first, second) = self.when(t);
        if first < least && second >= least { second } else { first }
    }

    /// A row by itself: the first time, unless the row before is within the hour and later. (Rows are not always in the order of their times: one of long
    /// after says nothing.)
    pub(super) fn placed(&mut self, t: Time) -> i64 {
        let (first, second) = self.when(t);
        let utc = if self.last.is_some_and(|t| t > first && t <= second) { second } else { first };
        self.last = Some(utc);
        utc
    }

    /// The times of a visit, told from all its rows together: nobody comes before it begins or leaves before they came, its rows are in the order in which
    /// people came and videos played, and it ends after all of them.
    pub(super) fn visit(&mut self, raw: &Raw) -> Placed {
        let at = self.placed(raw.at);
        let mut after = at;
        let mut people = Vec::with_capacity(raw.people.len());
        for p in &raw.people {
            let came = self.from(p.at, after);
            after = after.max(came);
            people.push((came, p.till.map(|t| self.from(t, came))));
        }
        let mut last = people.iter().map(|(came, left)| left.map_or(*came, |t| t.max(*came))).max().unwrap_or(at);
        after = at;
        let mut videos = Vec::with_capacity(raw.videos.len());
        for v in &raw.videos {
            let played = self.from(v.at, after);
            after = after.max(played);
            videos.push(played);
        }
        last = last.max(after);
        let till = raw.till.map(|t| self.from(t, last.saturating_sub(JITTER).max(at)));
        // Who left at the moment it ended left then, whichever of the two hours that is.
        for (p, (came, left)) in raw.people.iter().zip(&mut people) {
            if p.till.is_some() && p.till == raw.till && till.is_some_and(|t| t >= *came) {
                *left = till;
            }
        }
        self.last = Some(till.map_or(at, |t| t.max(at)));
        Placed { at, till, people, videos }
    }
}

/// A visit as its file has it.
#[derive(Default)]
pub(super) struct Raw {
    pub at: Time,
    pub till: Option<Time>,
    pub location: String,
    pub world: String,
    pub people: Vec<RawPerson>,
    pub videos: Vec<RawVideo>,
    /// Ids of people in it whose row has no time: no more is known of them than that they were there.
    pub sometime: Vec<String>,
}

impl Default for Time {
    fn default() -> Time {
        Time::Sure(0)
    }
}

pub(super) struct RawPerson {
    /// Empty: its tool wrote a name only.
    pub who: String,
    pub called: String,
    pub at: Time,
    pub till: Option<Time>,
}

pub(super) struct RawVideo {
    pub at: Time,
    pub url: String,
    pub title: String,
}

/// Its times of UTC in milliseconds; people and videos in the order of the rows.
pub(super) struct Placed {
    pub at: i64,
    pub till: Option<i64>,
    pub people: Vec<(i64, Option<i64>)>,
    pub videos: Vec<i64>,
}

/// A time the account was somewhere: to the very second its file says. No end: the file does not say when it left, and what came after is not known
/// to have been with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub from: i64,
    pub to: Option<i64>,
}

/// The times the account was in a visit that lasted from `at` to `till`, from its own comings and goings: never longer than its own row says, and
/// never past the visit's end.
pub(super) fn spans(at: i64, till: Option<i64>, own: &[(i64, Option<i64>)]) -> Vec<Span> {
    let mut own: Vec<Span> = own
        .iter()
        .map(|(from, to)| (*from.max(&at), to.filter(|t| t >= from)))
        .map(|(from, to)| Span { from, to: to.map(|t| till.map_or(t, |till| t.min(till)).max(from)) })
        .collect();
    own.sort_by_key(|s| (s.from, s.to));
    let mut out: Vec<Span> = Vec::new();
    for s in own {
        match out.last_mut().filter(|last| last.from == s.from || last.to.is_some_and(|t| t >= s.from)) {
            Some(last) => last.to = last.to.max(s.to),
            None => out.push(s),
        }
    }
    out
}
