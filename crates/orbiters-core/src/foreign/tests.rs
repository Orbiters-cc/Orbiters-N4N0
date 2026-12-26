//! A file of each tool made with the tables its own source makes (docs/other-tools-databases.md says where), read in as one a person picks.
//! VRChat Albums has no licence: its tables are written here from what its columns are. Nothing here is near a real folder.

use super::file::{spans, written, Span, Time, Wall, NAME};
use super::*;
use crate::my_history as mh;
use crate::other_tools::iso;
use rusqlite::types::ValueRef;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
const ELSE: &str = "usr_00000000-0000-4000-8000-0000000000ee";
const W: &str = "wrld_00000000-0000-4000-8000-00000000000a";
const V: &str = "wrld_00000000-0000-4000-8000-00000000000b";
/// 2026-12-23T12:00:00Z.
const T: i64 = 1_798_027_200;
const NOW: i64 = T + 86_400;
const MIN: i64 = 60;

thread_local! {
    /// What the disk of the history has free, where a test says it.
    static FREE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// A commit after every step of an import, and its end after so many.
    static CUTS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub(super) fn cuts(step: bool) -> Option<bool> {
    let left = CUTS.get()?;
    if step {
        CUTS.set(Some(left.saturating_sub(1)));
    }
    Some(left <= 1)
}

pub(super) fn room(folder: &Path) -> Option<u64> {
    FREE.get().or_else(|| crate::disk::free_space(folder))
}

const VRCM_EXPORT: &str = "CREATE TABLE vrcm_statistics (owner_user_id TEXT PRIMARY KEY, version INTEGER, payload TEXT);
CREATE TABLE {u}_feed_gps (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT, previous_location TEXT, time INTEGER, group_name TEXT);
CREATE TABLE {u}_feed_status (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, status TEXT, status_description TEXT, previous_status TEXT, previous_status_description TEXT);
CREATE TABLE {u}_feed_bio (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, bio TEXT, previous_bio TEXT, bio_links TEXT, previous_bio_links TEXT);
CREATE TABLE {u}_feed_avatar (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, owner_id TEXT, avatar_name TEXT, current_avatar_image_url TEXT, current_avatar_thumbnail_image_url TEXT, previous_current_avatar_image_url TEXT, previous_current_avatar_thumbnail_image_url TEXT);
CREATE TABLE {u}_feed_online_offline (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
CREATE TABLE {u}_friend_log_history (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, user_id TEXT, display_name TEXT, previous_display_name TEXT, trust_level TEXT, previous_trust_level TEXT, friend_number INTEGER);
CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT);
CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);";

const VRCM: &str = "CREATE TABLE IF NOT EXISTS `friend_activity_generations` (`ownerUserId` TEXT NOT NULL, `generation` INTEGER NOT NULL, PRIMARY KEY(`ownerUserId`));
CREATE TABLE IF NOT EXISTS `friend_activity_events` (`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, `ownerUserId` TEXT NOT NULL, `friendUserId` TEXT NOT NULL, `displayName` TEXT NOT NULL, `profileImageUrl` TEXT NOT NULL, `type` TEXT NOT NULL, `occurredAtMillis` INTEGER NOT NULL, `previousValue` TEXT, `currentValue` TEXT, `worldId` TEXT, `worldName` TEXT, `accessType` TEXT, `location` TEXT NOT NULL DEFAULT '', FOREIGN KEY(`ownerUserId`) REFERENCES `friend_activity_generations`(`ownerUserId`) ON UPDATE NO ACTION ON DELETE CASCADE );
CREATE TABLE IF NOT EXISTS `friend_activity_sessions` (`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, `ownerUserId` TEXT NOT NULL, `friendUserId` TEXT NOT NULL, `displayName` TEXT NOT NULL, `profileImageUrl` TEXT NOT NULL, `startedAtMillis` INTEGER NOT NULL, `endedAtMillis` INTEGER, `durationMillis` INTEGER NOT NULL, `worldId` TEXT NOT NULL, `worldName` TEXT, `accessType` TEXT NOT NULL, `announced` INTEGER NOT NULL, `location` TEXT NOT NULL DEFAULT '', FOREIGN KEY(`ownerUserId`) REFERENCES `friend_activity_generations`(`ownerUserId`) ON UPDATE NO ACTION ON DELETE CASCADE );";

const VRCAA: &str = "CREATE TABLE feed(type INTEGER, feedId TEXT, friendId TEXT, friendName TEXT, friendPictureUrl TEXT, friendStatus TEXT, travelDestination TEXT, worldId TEXT, avatarName TEXT, feedTimestamp BIGINT);
CREATE TABLE search_history(query TEXT);
CREATE TABLE location_history(worldId TEXT PRIMARY KEY, worldName TEXT);
PRAGMA user_version = 6;";

const ACTIVITY_TOOLS: &str = r#"CREATE TABLE "Information" ("ID" INTEGER NOT NULL CONSTRAINT "PK_Information" PRIMARY KEY, "Version" INTEGER NOT NULL);
CREATE TABLE "ActivityLogs" ("ID" INTEGER NOT NULL CONSTRAINT "PK_ActivityLogs" PRIMARY KEY AUTOINCREMENT, "ActivityType" INTEGER NOT NULL, "Timestamp" TEXT NULL, "NotificationID" TEXT NULL, "UserID" TEXT NULL, "UserName" TEXT NULL, "WorldID" TEXT NULL, "WorldName" TEXT NULL, "Message" TEXT NULL, "Url" TEXT NULL);
INSERT INTO "Information" VALUES (1, 3);"#;

const TIMELINE: &str = r#"CREATE TABLE "WorldVisits" ("Id" INTEGER NOT NULL CONSTRAINT "PK_WorldVisits" PRIMARY KEY AUTOINCREMENT, "WorldId" TEXT NOT NULL, "WorldName" TEXT NOT NULL, "InstanceId" TEXT NOT NULL, "JoinedAt" TEXT NOT NULL, "LeftAt" TEXT NULL, "IsManual" INTEGER NOT NULL DEFAULT 0);
CREATE TABLE "PlayerSessions" ("Id" INTEGER NOT NULL CONSTRAINT "PK_PlayerSessions" PRIMARY KEY AUTOINCREMENT, "WorldVisitId" INTEGER NOT NULL, "DisplayName" TEXT NOT NULL, "UserId" TEXT NOT NULL DEFAULT '', "JoinedAt" TEXT NOT NULL, "LeftAt" TEXT NULL, "IsManual" INTEGER NOT NULL DEFAULT 0, CONSTRAINT "FK_PlayerSessions_WorldVisits_WorldVisitId" FOREIGN KEY ("WorldVisitId") REFERENCES "WorldVisits" ("Id") ON DELETE CASCADE);
CREATE TABLE "VideoRecords" ("Id" INTEGER NOT NULL CONSTRAINT "PK_VideoRecords" PRIMARY KEY AUTOINCREMENT, "DetectedAt" TEXT NOT NULL, "Url" TEXT NOT NULL, "Title" TEXT NULL, "ThumbnailUrl" TEXT NULL, "ThumbnailPath" TEXT NULL, "WorldVisitId" INTEGER NULL);
CREATE INDEX "IX_WorldVisits_JoinedAt" ON "WorldVisits" ("JoinedAt");"#;

const ALBUMS: &str = "CREATE TABLE VRChatWorldJoinLogModels (id TEXT PRIMARY KEY, worldId TEXT, worldName TEXT, worldInstanceId TEXT, joinDateTime TEXT, createdAt TEXT, updatedAt TEXT);
CREATE TABLE VRChatPlayerJoinLogModels (id TEXT PRIMARY KEY, playerId TEXT, playerName TEXT, joinDateTime TEXT, createdAt TEXT, updatedAt TEXT);
CREATE TABLE VRChatPlayerLeaveLogModels (id TEXT PRIMARY KEY, leaveDateTime TEXT, playerName TEXT, playerId TEXT, createdAt TEXT, updatedAt TEXT);";

const PHOTON: &str = "CREATE TABLE worlds (id INTEGER PRIMARY KEY AUTOINCREMENT, world_id TEXT NOT NULL UNIQUE, name TEXT, name_source TEXT, alias TEXT, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL);
CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, log_file TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER, world_id INTEGER NOT NULL REFERENCES worlds(id), instance_id TEXT);
CREATE TABLE session_players (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, user_id TEXT NOT NULL, display_name TEXT NOT NULL, joined_at INTEGER NOT NULL, left_at INTEGER, UNIQUE(session_id, user_id));
PRAGMA user_version = 2;";

fn who(n: u8) -> String {
    format!("usr_00000000-0000-4000-8000-0000000000{n:02x}")
}

/// `2026-12-23 12:00:00`, the clock of UTC.
fn clock(at: i64) -> String {
    iso(at * 1000)[..19].replace('T', " ")
}

fn utc(_: i64) -> i32 {
    0
}

/// Central European time: an hour more from the last Sunday of March to that of October, 01:00 UTC both.
fn berlin(utc: i64) -> i32 {
    let year = time::OffsetDateTime::from_unix_timestamp(utc).unwrap().year();
    let sunday = |month| {
        let last = time::Date::from_calendar_date(year, month, 31).unwrap();
        (last - time::Duration::days(i64::from(last.weekday().number_days_from_sunday()))).with_hms(1, 0, 0).unwrap().assume_utc().unix_timestamp()
    };
    if (sunday(time::Month::March)..sunday(time::Month::October)).contains(&utc) { 7200 } else { 3600 }
}

struct Bench {
    dir: PathBuf,
    store: hs::Store,
    /// The person said that the files are theirs.
    mine: bool,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    fn new() -> Bench {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-foreign-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = hs::open(&dir.join("own.sqlite3")).unwrap();
        Bench { dir, store, mine: false }
    }

    /// A file of whatever name with these statements.
    fn file(&self, name: &str, sql: &[&str]) -> PathBuf {
        let path = self.dir.join(name);
        let _ = std::fs::remove_file(&path);
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        for s in sql {
            db.execute_batch(&s.replace("{u}", &va::vrcx_table_prefix(ME))).unwrap();
        }
        path
    }

    fn import(&mut self, path: &Path) -> Result<(Source, Imported), Failed> {
        self.import_at(path, &utc)
    }

    fn take(&self, path: &Path) -> Result<Held, No> {
        take_at(&self.store, ME, path, None, NOW, &AtomicBool::new(false), &utc)
    }

    fn import_at(&mut self, path: &Path, offset: &dyn Fn(i64) -> i32) -> Result<(Source, Imported), Failed> {
        let held = take_at(&self.store, ME, path, None, NOW, &AtomicBool::new(false), offset)?;
        let got = import_at(&self.store, ME, &held, true, self.mine, NOW, &AtomicBool::new(false), offset, &mut |_, _| {})?;
        Ok((held.tool, got))
    }

    /// The import of a file that is ended before it is through, as by a quit.
    fn cut_short(&mut self, path: &Path, picked: bool) {
        let (held, stop) = (self.take(path).unwrap(), AtomicBool::new(false));
        let got = import_at(&self.store, ME, &held, picked, self.mine, NOW, &stop, &utc, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert_eq!(got.unwrap_err(), Failed::Stopped);
    }

    fn resume(&self, tool: Source) -> Result<Option<Imported>, Failed> {
        resume_at(&self.store, ME, tool, NOW, &AtomicBool::new(false), &utc, &mut |_, _| {})
    }

    /// The copies there are.
    fn copies(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.dir.join("imports")).into_iter().flatten().flatten();
        all.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "orbiters-imports").collect()
    }

    fn refused(&mut self, path: &Path) -> No {
        match self.import(path) {
            Err(Failed::Refused(no)) => {
                assert_eq!(self.copies(), Vec::<String>::new());
                assert_eq!(self.rows("SELECT count(*) FROM stays UNION ALL SELECT count(*) FROM met UNION ALL SELECT count(*) FROM places UNION ALL SELECT count(*) FROM sessions"), ["0", "0", "0", "0"]);
                no
            }
            other => panic!("{other:?}"),
        }
    }

    fn rows(&self, sql: &str) -> Vec<String> {
        let mut q = self.store.prepare(sql).unwrap();
        let n = q.column_count();
        let all = q
            .query_map([], |r| {
                Ok((0..n)
                    .map(|i| match r.get_ref(i).unwrap() {
                        ValueRef::Integer(v) => v.to_string(),
                        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                        _ => "-".into(),
                    })
                    .collect::<Vec<_>>()
                    .join(" | "))
            })
            .unwrap();
        all.map(Result::unwrap).collect()
    }

    fn stays(&self) -> Vec<String> {
        self.rows(&format!("SELECT source, start_at - {T}, seconds, name, replace(replace(world, '{W}', 'W'), '{V}', 'V'), instance FROM stays ORDER BY start_at, source"))
    }

    /// Everybody met: source, whom, from, how long.
    fn met(&self) -> Vec<String> {
        self.rows(&format!("SELECT source, substr(vrc_id, -2), start_at - {T}, seconds, m.name FROM met m JOIN users u ON u.id = m.user_idx ORDER BY start_at, 2"))
    }

    fn places(&self) -> Vec<String> {
        self.rows(&format!("SELECT source, substr(vrc_id, -2), at - {T}, together, replace(replace(location, '{W}', 'W'), '{V}', 'V'), world_name FROM places p JOIN users u ON u.id = p.user_idx ORDER BY at, 2"))
    }

    fn sessions(&self) -> Vec<String> {
        self.rows(&format!("SELECT source, substr(vrc_id, -2), start_at - {T}, end_at - {T} FROM sessions s JOIN users u ON u.id = s.user_idx ORDER BY start_at, 2"))
    }

    fn everything(&self) -> Vec<Vec<String>> {
        ["stays", "met", "places", "sessions", "watched", "members", "unknown", "observed", "users"].iter().map(|t| self.rows(&format!("SELECT * FROM {t} ORDER BY 1, 2, 3, 4"))).collect()
    }
}

const PLACE: &str = "7~region(eu)";

fn timeline_rows() -> String {
    let c = clock;
    format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'Bar', '{W}:{PLACE}', '{}.1234567', '{}', 0), (2, '{V}', 'Hill', '{V}:8', '{}', NULL, 0), (3, '', 'By hand', '', '{}', NULL, 1);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt, IsManual) VALUES (1, 'Me', '{ME}', '{0}', '{1}', 0), (1, 'Ann', '{ann}', '{}', '{}', 0), (1, 'Old log', '', '{0}', '{1}', 0), (2, 'Me', '{ME}', '{2}', NULL, 0), (2, 'Ben', '{ben}', '{2}', NULL, 0), (2, 'Remembered', '{ann}', '{2}', NULL, 1);
        INSERT INTO VideoRecords (DetectedAt, Url, Title, WorldVisitId) VALUES ('{4}', 'https://example.com/v', 'A song', 1), ('{4}', 'file:///etc/passwd', 'x', 1);",
        c(T), c(T + 30 * MIN), c(T + 31 * MIN), c(T - 86_400), c(T + 5 * MIN), c(T + 15 * MIN), ann = who(1), ben = who(2)
    )
}

#[test]
fn vrctimeline() {
    let mut b = Bench::new();
    let path = b.file("anything.bin", &[TIMELINE, &timeline_rows()]);
    let (source, got) = b.import(&path).unwrap();
    assert_eq!((source, got.visits, got.nameless), (Source::Timeline, 2, 1));
    assert_eq!(b.stays(), [format!("8 | 0 | 1799 | Bar | W | {PLACE}"), "8 | 1860 | -1 | Hill | V | 8".into()]);
    assert_eq!(b.met(), ["8 | 01 | 300 | 600 | Ann"]);
    assert_eq!(b.places(), [format!("8 | 01 | 300 | 1 | W:{PLACE} | Bar"), "8 | 02 | 1860 | 1 | V:8 | Hill".into()]);
    assert_eq!(b.rows(&format!("SELECT at - {T}, url, title, world FROM watched")), ["300 | https://example.com/v | A song | Bar"]);
    assert_eq!(hi::imported(&b.store, Source::Timeline), Some(got));
    assert_eq!(b.copies(), Vec::<String>::new());
    // Nothing is left beside the file, and it is as it was.
    assert_eq!(std::fs::read_dir(&b.dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("anything.bin")).count(), 1);
}

#[test]
fn vrcm_in_both_its_files() {
    let (ann, ms) = (who(1), |at: i64| at * 1000);
    let export = format!(
        "INSERT INTO vrcm_statistics VALUES ('{ME}', '1', hex(zeroblob(1500000)));
        INSERT INTO {{u}}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time) VALUES ('{0}', '{ann}', 'Ann', 'Online', '{W}:{PLACE}', 'Bar', NULL), ('{1}', '{ann}', 'Ann', 'Offline', '{W}:{PLACE}', 'Bar', '1800000');
        INSERT INTO {{u}}_feed_gps (created_at, user_id, display_name, location, world_name, previous_location, time) VALUES ('{2}', '{ann}', 'Ann', '{W}:{PLACE}', 'Bar', 'private', NULL);
        INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES ('{2}', 'OnPlayerJoined', 'Ann', '{W}:{PLACE}', '{ann}', NULL), ('{3}', 'OnPlayerLeft', 'Ann', '{W}:{PLACE}', '{ann}', '600000');",
        iso(ms(T)), iso(ms(T + 30 * MIN)), iso(ms(T + 5 * MIN)), iso(ms(T + 15 * MIN))
    );
    let own = format!(
        "INSERT INTO friend_activity_generations VALUES ('{ME}', 1), ('{ELSE}', 1);
        INSERT INTO friend_activity_events (ownerUserId, friendUserId, displayName, profileImageUrl, type, occurredAtMillis, previousValue, worldId, worldName, location) VALUES
            ('{ME}', '{ann}', 'Ann', '', 'Online', {0}, NULL, '{W}', 'Bar', '{W}:{PLACE}'), ('{ME}', '{ann}', 'Ann', '', 'LocationChanged', {2}, 'private', '{W}', 'Bar', '{W}:{PLACE}'), ('{ME}', '{ann}', 'Ann', '', 'Offline', {1}, NULL, NULL, NULL, ''),
            ('{ELSE}', '{ben}', 'Ben', '', 'Online', {0}, NULL, '{W}', 'Bar', '{W}:{PLACE}');
        INSERT INTO friend_activity_sessions (ownerUserId, friendUserId, displayName, profileImageUrl, startedAtMillis, endedAtMillis, durationMillis, worldId, worldName, accessType, announced, location) VALUES
            ('{ME}', '{ann}', 'Ann', '', {2}, {3}, 600000, '{W}', 'Bar', 'Public', 1, '{W}:{PLACE}'), ('{ELSE}', '{ben}', 'Ben', '', {2}, {3}, 600000, '{W}', 'Bar', 'Public', 1, '{W}:{PLACE}');",
        ms(T), ms(T + 30 * MIN), ms(T + 5 * MIN), ms(T + 15 * MIN), ben = who(2)
    );
    let mut b = Bench::new();
    for (name, sql, called) in [("export.sqlite", [VRCM_EXPORT, export.as_str()], ""), ("vrcm.db", [VRCM, own.as_str()], "Bar")] {
        let path = b.file(name, &sql);
        assert_eq!(b.import(&path).unwrap().0, Source::Vrcm, "{name}");
        // The second of the two files tells the same: no entry more.
        assert_eq!(b.stays(), Vec::<String>::new(), "{name}: it keeps none of the person's visits, and none are made up");
        assert_eq!(b.met(), ["5 | 01 | 300 | 600 | Ann"], "{name}");
        assert_eq!(b.places(), [format!("5 | 01 | 300 | 0 | W:{PLACE} | Bar"), format!("5 | 01 | 300 | 1 | W:{PLACE} | {called}")], "{name}");
        assert!(b.sessions().contains(&"5 | 01 | 0 | 1800".to_string()), "{name}: {:?}", b.sessions());
    }
}

#[test]
fn vrcaa() {
    let ann = who(1);
    let row = |kind: i32, at: i64, world: &str| format!("INSERT INTO feed (type, feedId, friendId, friendName, worldId, travelDestination, feedTimestamp) VALUES ({kind}, 'x{at}', '{ann}', 'Ann', '{world}', 'Bar (7) public', {at});");
    let mut b = Bench::new();
    b.mine = true;
    // An hour east of UTC, as the phone and this computer were.
    let shown = T + 3600;
    let path = b.file("vrcaa.db", &[VRCAA, &format!("INSERT INTO location_history VALUES ('{W}', 'Bar');"), &row(0, shown, ""), &row(2, shown + 5 * MIN, W), &row(3, shown + 6 * MIN, ""), &row(1, shown + 30 * MIN, ""), &row(99, shown, "")]);
    let (source, got) = b.import_at(&path, &|_| 3600).unwrap();
    assert_eq!((source, got.people, got.visits), (Source::Vrcaa, 1, 0));
    assert_eq!(b.sessions(), ["6 | 01 | 0 | 1800"]);
    assert_eq!((b.stays().len(), b.met().len(), b.places().len()), (0, 0, 0), "it keeps the world without the instance");
}

#[test]
fn vrchat_activity_tools() {
    let row = |kind: i32, at: &str, more: &str| format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, UserName, WorldID, WorldName, Url) VALUES ({kind}, '{at}', {more});");
    let mut b = Bench::new();
    b.mine = true;
    let path = b.file(
        "VRChatActivityLog.db",
        &[
            ACTIVITY_TOOLS,
            &row(0, &clock(T), &format!("NULL, '{W}:{PLACE}', 'Bar', NULL")),
            &row(1, &clock(T + 10), "'Ann', NULL, NULL, NULL"),
            &row(13, &format!("{}.5", clock(T + MIN)), "NULL, NULL, NULL, 'https://example.com/v'"),
            &row(0, &clock(T + 30 * MIN), "NULL, NULL, 'Somewhere', NULL"),
        ],
    );
    let (source, got) = b.import(&path).unwrap();
    assert_eq!((source, got.visits, got.people, got.nameless), (Source::ActivityTools, 1, 0, 1));
    assert_eq!(b.stays(), [format!("7 | 0 | -1 | Bar | W | {PLACE}")], "how long is not in it, and not made up");
    assert_eq!(b.rows(&format!("SELECT at - {T}, url, world FROM watched")), ["60 | https://example.com/v | Bar"]);
    assert_eq!(b.met().len() + b.places().len(), 0);
}

fn albums_rows(me: &str) -> String {
    let c = |at: i64| format!("{}.250 +00:00", clock(at));
    format!(
        "INSERT INTO VRChatWorldJoinLogModels (id, worldId, worldName, worldInstanceId, joinDateTime) VALUES ('b', '{V}', 'Hill', '8', '{2}'), ('a', '{W}', 'Bar', '{PLACE}', '{0}');
        INSERT INTO VRChatPlayerJoinLogModels (id, playerId, playerName, joinDateTime) VALUES ('1', '{me}', 'Me', '{0}'), ('2', '{ann}', 'Ann', '{3}'), ('3', NULL, 'Old log', '{3}'), ('4', '{me}', 'Me', '{2}'), ('5', '{ann}', 'Ann', '{2}');
        INSERT INTO VRChatPlayerLeaveLogModels (id, playerId, playerName, leaveDateTime) VALUES ('1', '{ann}', 'Ann', '{4}'), ('2', '{me}', 'Me', '{1}'), ('3', '{stranger}', 'Never came', '{1}');",
        c(T), c(T + 30 * MIN), c(T + 31 * MIN), c(T + 5 * MIN), c(T + 15 * MIN), ann = who(1), stranger = who(9)
    )
}

#[test]
fn vrchat_albums() {
    let mut b = Bench::new();
    let path = b.file("db.sqlite", &[ALBUMS, &albums_rows(ME)]);
    let (source, got) = b.import(&path).unwrap();
    assert_eq!((source, got.visits, got.nameless), (Source::Albums, 2, 1));
    assert_eq!(b.stays(), [format!("9 | 0 | 1800 | Bar | W | {PLACE}"), "9 | 1860 | -1 | Hill | V | 8".into()]);
    assert_eq!(b.met(), ["9 | 01 | 300 | 600 | Ann"]);
    assert_eq!(b.places().len(), 2);
}

fn photon_rows() -> String {
    format!(
        "INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', ''), (2, 'wrld_5f3b-1234', 'Odd', NULL, NULL, '', '');
        INSERT INTO sessions VALUES (1, 'l', {0}, {1}, 1, '{PLACE}'), (2, 'l', {0}, {1}, 2, '1');
        INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) VALUES (1, '{ME}', 'Me', {0}, {1}), (1, '{ann}', 'Ann', {2}, {3}), (2, '{ME}', 'Me', {0}, {1});",
        T, T + 30 * MIN, T + 5 * MIN, T + 15 * MIN, ann = who(1)
    )
}

#[test]
fn vrc_photon() {
    let mut b = Bench::new();
    let path = b.file("library.db", &[PHOTON, &photon_rows()]);
    assert_eq!(b.import(&path).unwrap().0, Source::PhotoN);
    assert_eq!(b.stays(), [format!("10 | 0 | 1800 | Bar | W | {PLACE}")]);
    assert_eq!(b.met(), ["10 | 01 | 300 | 600 | Ann"]);
}

/// The same file again, a later one of the same tool, and an earlier one: only what is new comes in, and nothing goes.
#[test]
fn an_import_may_be_repeated() {
    let mut b = Bench::new();
    let path = b.file("a.db", &[TIMELINE, &timeline_rows()]);
    b.import(&path).unwrap();
    let was = b.everything();
    b.import(&path).unwrap();
    assert_eq!(b.everything(), was);
    // Later its open visit has an end, and there is one more.
    let more = format!("UPDATE WorldVisits SET LeftAt = '{0}' WHERE Id = 2; UPDATE PlayerSessions SET LeftAt = '{0}' WHERE WorldVisitId = 2 AND UserId = '{ME}'; INSERT INTO WorldVisits VALUES (4, '{W}', 'Bar', '{W}:9', '{1}', '{2}', 0); INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt) VALUES (4, 'Me', '{ME}', '{1}');", clock(T + 41 * MIN), clock(T + 50 * MIN), clock(T + 60 * MIN));
    let later = b.file("b.db", &[TIMELINE, &timeline_rows(), &more]);
    b.import(&later).unwrap();
    let now = b.stays();
    assert_eq!(now, [format!("8 | 0 | 1799 | Bar | W | {PLACE}"), "8 | 1860 | 600 | Hill | V | 8".into(), "8 | 3000 | -1 | Bar | W | 9".into()], "of the last one the end is known, and not when they left it");
    let was = b.everything();
    // The older file knows less of the second, and takes nothing away.
    b.import(&path).unwrap();
    assert_eq!((b.stays(), b.everything()), (now, was));
    // Another file of the tool with other days: both are there.
    let other = b.file("c.db", &[TIMELINE, &format!("INSERT INTO WorldVisits VALUES (1, '{V}', 'Hill', '{V}:3', '{}', NULL, 0);", clock(T - 90 * 86_400))]);
    b.mine = true;
    b.import(&other).unwrap();
    assert_eq!(b.stays().len(), 4);
}

/// The same visit in four of them and in VRCX is one entry of the history.
#[test]
fn what_several_recorders_saw_is_one_entry() {
    let mut b = Bench::new();
    for (name, sql) in [("t", [TIMELINE, timeline_rows().as_str()]), ("a", [ALBUMS, albums_rows(ME).as_str()]), ("p", [PHOTON, photon_rows().as_str()]), ("x", [ACTIVITY_TOOLS, format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '{}', '{W}:{PLACE}', 'Bar');", clock(T + 1)).as_str()])] {
        let path = b.file(name, &sql);
        b.mine = name == "x";
        b.import(&path).unwrap();
    }
    b.store.execute_batch(&format!("INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES ({T}, '{W}', 1, 1800, 'Bar', '{PLACE}')")).unwrap();
    assert_eq!(b.stays().len(), 7);
    let shown: Vec<(i64, Option<i64>)> = hi::timeline(&b.store).stays.iter().map(|s| (s.start - T, s.seconds)).collect();
    assert_eq!(shown, [(0, Some(1800)), (1860, None)]);
    // And the time with someone is not counted several times.
    let history = mh::merge(Source::ALL.into_iter().map(|src| (hi::mh_source(src), hi::part(&b.store, src, 0))).collect());
    let ann: Vec<&mh::Met> = history.met.iter().filter(|m| m.user_id == who(1)).collect();
    assert_eq!(ann.iter().map(|m| (m.start - T, m.seconds)).collect::<Vec<_>>(), [(300, 600)]);
}

/// Times without a zone, over both changes of the year.
#[test]
fn the_clock_on_the_wall() {
    let at = |s: &str| written(s).unwrap().0;
    let place = |wall: &mut Wall, s: &str| iso(wall.placed(Time::Shown(at(s))))[..16].to_string();
    let mut wall = Wall { offset: &berlin, last: None };
    assert_eq!(place(&mut wall, "2026-07-01 12:00:00"), "2026-07-01T10:00");
    assert_eq!(place(&mut wall, "2026-12-01 12:00:00"), "2026-12-01T11:00");
    // Spring: 02:00 to 03:00 does not exist; what says so moves on.
    assert_eq!(place(&mut wall, "2026-03-29 01:59:00"), "2026-03-29T00:59");
    assert_eq!(place(&mut wall, "2026-03-29 02:30:00"), "2026-03-29T01:30");
    assert_eq!(place(&mut wall, "2026-03-29 03:00:00"), "2026-03-29T01:00");
    // Autumn: 02:00 to 03:00 is there twice, told apart by the order.
    let night = ["01:59", "02:10", "02:50", "02:20", "02:50", "03:00"].map(|h| place(&mut wall, &format!("2026-10-25 {h}:00")));
    assert_eq!(night, ["2026-10-24T23:59", "2026-10-25T00:10", "2026-10-25T00:50", "2026-10-25T01:20", "2026-10-25T01:50", "2026-10-25T02:00"]);
    // A row read in late, after one of the winter: nothing says which, the first.
    assert_eq!(place(&mut wall, "2026-10-25 02:20:00"), "2026-10-25T00:20");
    // Every half hour of two years comes back as the wall showed it, in order.
    let (mut last, mut wall) = (0, Wall { offset: &berlin, last: None });
    for h in 0..2 * 365 * 48 {
        let utc = 1_767_225_600 + h * 1800;
        let got = wall.placed(Time::Shown((utc + i64::from(berlin(utc))) * 1000));
        assert_eq!(got, utc * 1000);
        assert!(got > last);
        last = got;
    }
    // What says its zone is not placed.
    assert_eq!(Time::of("2026-10-25 02:20:00.250 +02:00"), Some(Time::Sure(at("2026-10-25 00:20:00") + 250)));
    assert_eq!(Time::of("2026-10-25 14:20:00 +1400"), Some(Time::Sure(at("2026-10-25 00:20:00"))));
    for no in ["+01:90", "+99:99", "-1430", "+15:00"] {
        assert_eq!(written(&format!("2026-10-25 02:20:00 {no}")), None, "{no}");
    }
    assert_eq!(Time::of("2026-10-25T02:20:00Z"), Some(Time::Sure(at("2026-10-25 02:20:00"))));
}

/// A visit over the hour an autumn night has twice, as VRCTimeline writes it.
#[test]
fn a_visit_over_the_change_of_the_clock() {
    let mut b = Bench::new();
    let sql = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'Bar', '{W}:1', '2026-10-25 01:30:00', '2026-10-25 02:15:00', 0), (2, '{V}', 'Hill', '{V}:2', '2026-10-25 02:40:00', '2026-10-25 02:20:00', 0), (3, '{W}', 'Bar', '{W}:3', '2026-10-25 02:25:00', '2026-10-25 03:25:00', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Me', '{ME}', '2026-10-25 01:30:00', '2026-10-25 02:15:00'), (2, 'Me', '{ME}', '2026-10-25 02:40:00', '2026-10-25 02:20:00'), (2, 'Ann', '{ann}', '2026-10-25 02:45:00', '2026-10-25 02:15:00'), (3, 'Me', '{ME}', '2026-10-25 02:25:00', '2026-10-25 03:25:00');",
        ann = who(1)
    );
    let path = b.file("t.db", &[TIMELINE, &sql]);
    b.import_at(&path, &berlin).unwrap();
    assert_eq!(b.rows("SELECT strftime('%H:%M', start_at, 'unixepoch'), seconds / 60 FROM stays ORDER BY start_at"), ["23:30 | 45", "00:40 | 40", "01:25 | 60"]);
    assert_eq!(b.rows("SELECT strftime('%H:%M', start_at, 'unixepoch'), seconds / 60 FROM met"), ["00:45 | 30"]);
}

#[test]
fn another_accounts_file_stays_out() {
    let theirs = |sql: &str| sql.replace(ME, ELSE);
    let mut b = Bench::new();
    let files = [
        ("t", TIMELINE, theirs(&timeline_rows())),
        ("a", ALBUMS, albums_rows(ELSE)),
        ("p", PHOTON, theirs(&photon_rows())),
        ("e", VRCM_EXPORT, format!("INSERT INTO vrcm_statistics VALUES ('{ELSE}', '1', '')")),
        ("o", VRCM, format!("INSERT INTO friend_activity_events (ownerUserId, friendUserId, displayName, profileImageUrl, type, occurredAtMillis) VALUES ('{ELSE}', '{}', 'Ann', '', 'Online', {T}000)", who(1))),
        ("v", VRCAA, format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{ME}', 'Me', {T}), (0, '{}', 'Ann', {T})", who(1))),
    ];
    for (name, tables, rows) in files {
        let path = b.file(name, &[tables, &rows]);
        assert_eq!(b.refused(&path), No::OtherAccount, "{name}");
    }
    // Two accounts on one computer: this one's visits, and none that nobody can be told by.
    let more = format!(
        "INSERT INTO WorldVisits VALUES (11, '{V}', 'Theirs', '{V}:1', '{0}', NULL, 0), (12, '{V}', 'Whose?', '{V}:2', '{0}', NULL, 0); INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt) VALUES (11, 'Else', '{ELSE}', '{0}');
        INSERT INTO VideoRecords (DetectedAt, Url, WorldVisitId) VALUES ('{0}', 'https://example.com/theirs', 11), ('{0}', 'https://example.com/whose', NULL);",
        clock(T + 3600)
    );
    let path = b.file("both", &[TIMELINE, &timeline_rows(), &more]);
    b.import(&path).unwrap();
    assert_eq!(b.rows("SELECT DISTINCT name FROM stays ORDER BY 1"), ["Bar", "Hill"]);
    assert_eq!(b.rows("SELECT url FROM watched"), ["https://example.com/v"]);
    // An export that holds two accounts does not say whose its game log is.
    let mut b = Bench::new();
    let row = format!("('{}', 'OnPlayerJoined', 'Ann', '{W}:1', '{}')", iso(T * 1000), who(1));
    let feed = format!("INSERT INTO {{u}}_feed_online_offline (created_at, user_id, type, time) VALUES ('{}', '{2}', 'Online', 0), ('{}', '{2}', 'Offline', 600000);", iso(T * 1000), iso(T * 1000 + 600_000), who(1));
    let path = b.file("two", &[VRCM_EXPORT, &feed, &format!("INSERT INTO vrcm_statistics VALUES ('{ME}', 1, ''), ('{ELSE}', 1, ''); INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id) VALUES {row}")]);
    assert_eq!(b.import(&path).unwrap().1.unsaid, 1);
    assert_eq!((b.places().len(), b.sessions().len()), (0, 1));
}

#[test]
fn what_is_not_taken_is_said() {
    let mut b = Bench::new();
    let write = |b: &Bench, name: &str, bytes: &[u8]| {
        let p = b.dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    for (name, bytes) in [("empty", &b""[..]), ("short", b"SQLite"), ("text", b"{\"json\": \"and more of it\"}"), ("zip", b"PK\x03\x04aaaaaaaaaaaaaaaaaaaa")] {
        let p = write(&b, name, bytes);
        assert_eq!(b.refused(&p), No::NotOne, "{name}");
    }
    let p = write(&b, "header", b"SQLite format 3\0and nothing else of one, though long enough to be looked at for a header of a hundred bytes and more");
    assert!(matches!(b.refused(&p), No::NotOne | No::Damaged));
    let p = b.dir.join("nowhere");
    assert_eq!(b.refused(&p), No::Unreadable);
    let p = b.dir.clone();
    assert_eq!(b.refused(&p), No::Unreadable);
    for (sql, why) in [
        ("CREATE TABLE notes (text TEXT)", No::Unknown),
        ("CREATE TABLE WorldVisits (WorldVisitId TEXT, WorldName TEXT, VisitTime TEXT, FileName TEXT); CREATE TABLE UserActivities (UserName TEXT)", No::NamesOnly),
        ("CREATE TABLE visits (id INTEGER, world_name TEXT, entry_time TEXT); CREATE TABLE player_events (id INTEGER)", No::NamesOnly),
        ("CREATE TABLE WorldVisitHistory (id INTEGER); CREATE TABLE UserEncounterHistory (id INTEGER)", No::NamesOnly),
        (TIMELINE, No::Nothing),
        (VRCM_EXPORT, No::Nothing),
        (VRCM, No::Nothing),
        (VRCAA, No::Nothing),
        (ACTIVITY_TOOLS, No::Nothing),
        (ALBUMS, No::Nothing),
        (PHOTON, No::Nothing),
        (include_str!("../other_tools/vrcx.sql"), No::Theirs(Source::Vrcx)),
        (include_str!("../other_tools/vrcx0.sql"), No::Theirs(Source::Vrcx0)),
        (include_str!("../other_tools/vrcx0nanashi.sql"), No::Theirs(Source::Vrcx0Nanashi)),
        (include_str!("../other_tools/vrcnext.sql"), No::Theirs(Source::Vrcnext)),
    ] {
        let p = b.file("f", &[sql]);
        assert_eq!(b.refused(&p), why, "{}", &sql[..60]);
    }
    // A version of VRCM's file after the one known.
    let p = b.file("f", &[VRCM_EXPORT, &format!("INSERT INTO vrcm_statistics VALUES ('{ME}', 2, '')")]);
    assert_eq!(b.refused(&p), No::Unknown);
}

/// What somebody could have put into such a file by hand.
#[test]
fn a_hostile_file_runs_nothing_and_brings_nothing_odd() {
    let mut b = Bench::new();
    b.mine = true;
    // Views in the place of tables, which would run what they say: such a table is not there.
    let endless = "CREATE VIEW feed AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT 0 AS type, '' AS feedId, '' AS friendId, '' AS friendName, '' AS worldId, i AS feedTimestamp FROM n";
    let p = b.file("view", &[endless]);
    assert_eq!(b.refused(&p), No::Unknown);
    // A name table that is a view, beside a true feed.
    let sql = VRCAA.replace("CREATE TABLE location_history(worldId TEXT PRIMARY KEY, worldName TEXT);", "CREATE VIEW location_history AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i AS worldId, i AS worldName FROM n;");
    let p = b.file("view2", &[&sql, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{0}', 'Ann', {T}), (1, '{0}', 'Ann', {T} + 600)", who(1))]);
    assert_eq!(b.import(&p).unwrap().0, Source::Vrcaa);
    // A column computed at each reading.
    let p = b.file("computed", &["CREATE TABLE feed(type INTEGER, feedId TEXT, friendId TEXT, friendName TEXT, worldId TEXT, base INTEGER, feedTimestamp BIGINT AS (length(hex(zeroblob(base)))))", "INSERT INTO feed (type, base) VALUES (0, 400000000)"]);
    assert!(matches!(b.import(&p), Err(Failed::Refused(_))));
    // A text without end.
    let p = b.file("long", &[TIMELINE, &format!("INSERT INTO WorldVisits VALUES (1, '{W}', hex(zeroblob(2000000)), '{W}:1', '{}', NULL, 0)", clock(T))]);
    assert_eq!(b.import(&p).unwrap_err(), Failed::Refused(No::Damaged));
    // Values that are not what they should be: the row stays out, the others come in.
    let mut b = Bench::new();
    let bad = [
        format!("(10, '{W}', 'Before VRChat', '{W}:1', '1999-01-01 00:00:00', NULL, 0)"),
        format!("(11, '{W}', 'The year 9999', '{W}:1', '9999-01-01 00:00:00', NULL, 0)"),
        format!("(12, '{W}', 'No day', '{W}:1', '2026-02-31 00:00:00', NULL, 0)"),
        format!("(13, '{W}', 'No time', '{W}:1', 'now', NULL, 0)"),
        format!("(14, '{W}', 'A blob', '{W}:1', x'00ff', NULL, 0)"),
        format!("(15, 'wrld_x', 'No id', 'wrld_x:1', '{}', NULL, 0)", clock(T)),
        format!("(16, '{W}', 'Odd place', '{W}:1&ref=<script>', '{}', NULL, 0)", clock(T)),
        format!("(17, '{W}', char(8238) || 'Na' || char(10) || 'me' || char(0) || printf('%.500c', 'x'), '{W}:17', '{}', '{}', 0)", clock(T), clock(T - 60)),
        format!("(18, '{W}', 'Too long', '{W}:18', '{}', '{}', 0)", clock(T - 400 * 86_400), clock(T)),
    ];
    let people = format!("INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (17, 'Me', '{ME}', '{0}', NULL), (18, 'Me', '{ME}', '{3}', NULL), (17, 'x', 'usr_''; DROP TABLE stays; --', '{0}', NULL), (17, 'Back in time', '{1}', '{0}', '{2}'), (99, 'Nowhere', '{1}', '{0}', NULL)", clock(T + 60), who(1), clock(T), clock(T - 400 * 86_400));
    let p = b.file("values", &[TIMELINE, &format!("INSERT INTO WorldVisits VALUES {}", bad.join(", ")), &people]);
    b.import(&p).unwrap();
    let stays = b.stays();
    assert_eq!(stays.len(), 2, "{stays:?}");
    assert_eq!(stays[0], format!("8 | -{} | -1 | Too long | W | 18", 400 * 86_400));
    assert_eq!(stays[1], format!("8 | 60 | -1 | Name{} | W | 17", "x".repeat(NAME - 4)));
    assert_eq!((b.met().len(), b.places().len()), (0, 1));
}

/// Bytes changed anywhere, and files cut off: read or refused, never more than the good file has, and no row that is not checked.
#[test]
fn damaged_files_are_refused_or_read_as_far_as_they_are_sound() {
    let mut made = Bench::new();
    made.mine = true;
    let files = [
        made.file("t", &[TIMELINE, &timeline_rows()]),
        made.file("a", &[ALBUMS, &albums_rows(ME)]),
        made.file("p", &[PHOTON, &photon_rows()]),
        made.file("v", &[VRCAA, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{0}', 'Ann', {T}), (1, '{0}', 'Ann', {T} + 600)", who(1))]),
        made.file("x", &[ACTIVITY_TOOLS, &format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '{}', '{W}:1', 'Bar')", clock(T))]),
        made.file("m", &[VRCM, &format!("INSERT INTO friend_activity_events (ownerUserId, friendUserId, displayName, profileImageUrl, type, occurredAtMillis) VALUES ('{ME}', '{0}', 'Ann', '', 'Online', {T}000), ('{ME}', '{0}', 'Ann', '', 'Offline', {T}000 + 600000)", who(1))]),
    ];
    let mut seed = 20_261_224u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let (mut read, mut refused) = (0, 0);
    let at = made.dir.join("odd");
    for good in &files {
        let good = std::fs::read(good).unwrap();
        for round in 0..150 {
            let mut bytes = good.clone();
            if round % 5 == 0 {
                bytes.truncate(next(bytes.len()));
            } else {
                for _ in 0..1 + next(12) {
                    // Where something is, more often than in the empty part of a page.
                    let i = (0..20).map(|_| next(good.len())).find(|i| good[*i] != 0).unwrap_or(0);
                    bytes[i] = next(256) as u8;
                }
            }
            std::fs::write(&at, &bytes).unwrap();
            match made.import(&at) {
                Ok(_) => {
                    read += 1;
                    let odd = made.rows("SELECT (SELECT count(*) FROM stays WHERE world NOT GLOB 'wrld_*' OR start_at < 1389830400) + (SELECT count(*) FROM users WHERE length(vrc_id) <> 40)");
                    assert_eq!(odd, ["0"]);
                }
                Err(no) => {
                    assert!(matches!(no, Failed::Refused(_)), "{no:?}");
                    refused += 1;
                }
            }
        }
    }
    assert!(read > 15 && refused > 200, "{read} read, {refused} refused");
}

/// Its tool has it open and goes on writing, with a log: read as of one moment, and the tool is not disturbed.
#[test]
fn a_file_its_tool_has_open_is_read() {
    let mut b = Bench::new();
    let path = b.file("t.db", &["PRAGMA journal_mode = WAL", TIMELINE]);
    let tool = Connection::open(&path).unwrap();
    tool.execute_batch(&timeline_rows()).unwrap();
    assert!(b.dir.join("t.db-wal").is_file());
    b.import(&path).unwrap();
    assert_eq!(b.stays().len(), 2);
    tool.execute_batch("UPDATE WorldVisits SET WorldName = 'Bar 2'").unwrap();
}

#[test]
fn an_import_can_be_stopped_and_a_picked_file_starts_again() {
    let mut b = Bench::new();
    let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
    assert_eq!(take_at(&b.store, ME, &path, None, NOW, &AtomicBool::new(true), &utc).unwrap_err(), No::Stopped);
    b.cut_short(&path, true);
    assert_eq!(b.stays().len(), 0);
    b.import(&path).unwrap();
    assert_eq!(b.stays().len(), 2);
}

/// Somebody who came into the owner's world for two minutes picks the owner's file: theirs is these two minutes, whom they met in them, and what
/// played then. Nothing of the hour around them.
#[test]
fn a_guest_gets_only_the_time_they_were_there() {
    let (ann, ben) = (who(1), who(2));
    let c = clock;
    // The owner is there for an hour, this account from the 20th minute to the 22nd; Ann the whole time, Ben after the guest left.
    let timeline = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'Bar', '{W}:{PLACE}', '{0}', '{1}', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Owner', '{ELSE}', '{0}', '{1}'), (1, 'Ann', '{ann}', '{0}', '{1}'), (1, 'Guest', '{ME}', '{2}', '{3}'), (1, 'Ben', '{ben}', '{4}', '{1}');
        INSERT INTO VideoRecords (DetectedAt, Url, Title, WorldVisitId) VALUES ('{5}', 'https://example.com/before', '', 1), ('{6}', 'https://example.com/during', '', 1), ('{4}', 'https://example.com/after', '', 1);",
        c(T), c(T + 60 * MIN), c(T + 20 * MIN), c(T + 22 * MIN), c(T + 30 * MIN), c(T + 5 * MIN), c(T + 21 * MIN)
    );
    let z = |at: i64| format!("{}.000 +00:00", clock(at));
    let albums = format!(
        "INSERT INTO VRChatWorldJoinLogModels (id, worldId, worldName, worldInstanceId, joinDateTime) VALUES ('a', '{W}', 'Bar', '{PLACE}', '{0}');
        INSERT INTO VRChatPlayerJoinLogModels (id, playerId, playerName, joinDateTime) VALUES ('1', '{ELSE}', 'Owner', '{0}'), ('2', '{ann}', 'Ann', '{0}'), ('3', '{ME}', 'Guest', '{2}'), ('4', '{ben}', 'Ben', '{4}');
        INSERT INTO VRChatPlayerLeaveLogModels (id, playerId, playerName, leaveDateTime) VALUES ('1', '{ME}', 'Guest', '{3}'), ('2', '{ELSE}', 'Owner', '{1}'), ('3', '{ann}', 'Ann', '{1}'), ('4', '{ben}', 'Ben', '{1}');",
        z(T), z(T + 60 * MIN), z(T + 20 * MIN), z(T + 22 * MIN), z(T + 30 * MIN)
    );
    let photon = format!(
        "INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', '');
        INSERT INTO sessions VALUES (1, 'l', {0}, {1}, 1, '{PLACE}');
        INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) VALUES (1, '{ELSE}', 'Owner', {0}, {1}), (1, '{ann}', 'Ann', {0}, {1}), (1, '{ME}', 'Guest', {2}, {3}), (1, '{ben}', 'Ben', {4}, {1});",
        T, T + 60 * MIN, T + 20 * MIN, T + 22 * MIN, T + 30 * MIN
    );
    for (n, tables, rows) in [(8, TIMELINE, timeline), (9, ALBUMS, albums), (10, PHOTON, photon)] {
        let mut b = Bench::new();
        let path = b.file("f", &[tables, &rows]);
        b.import(&path).unwrap();
        assert_eq!(b.stays(), [format!("{n} | 1200 | 120 | Bar | W | {PLACE}")]);
        assert_eq!(b.met(), [format!("{n} | 01 | 1200 | 120 | Ann"), format!("{n} | ee | 1200 | 120 | Owner")]);
        assert_eq!(b.places().len(), 2, "{:?}", b.places());
        if n == 8 {
            assert_eq!(b.rows("SELECT url FROM watched"), ["https://example.com/during"]);
        }
    }
}

/// The order of the rows of one visit tells the two halves of an autumn night apart, for the people and the videos as for the visits.
#[test]
fn the_repeated_hour_within_a_visit_goes_by_the_order() {
    let mut b = Bench::new();
    let (ann, ben, cleo) = (who(1), who(2), who(3));
    let day = |h: &str| format!("2026-10-25 {h}:00");
    let sql = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'Bar', '{W}:1', '{0}', '{1}', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Me', '{ME}', '{0}', '{1}'), (1, 'Ann', '{ann}', '{2}', '{1}'), (1, 'Ben', '{ben}', '{3}', '{1}'), (1, 'Cleo', '{cleo}', '{4}', '{5}');
        INSERT INTO VideoRecords (DetectedAt, Url, Title, WorldVisitId) VALUES ('{2}', 'https://example.com/1', '', 1), ('{3}', 'https://example.com/2', '', 1);",
        day("01:30"), day("04:00"), day("02:57"), day("02:03"), day("02:10"), day("02:20")
    );
    let path = b.file("t.db", &[TIMELINE, &sql]);
    b.import_at(&path, &berlin).unwrap();
    assert_eq!(b.rows("SELECT strftime('%H:%M', at, 'unixepoch') FROM watched ORDER BY url"), ["00:57", "01:03"]);
    assert_eq!(b.rows("SELECT name, strftime('%H:%M', start_at, 'unixepoch'), seconds / 60 FROM met ORDER BY name"), ["Ann | 00:57 | 123", "Ben | 01:03 | 117", "Cleo | 01:10 | 10"]);
}

/// Tables without the constraints their tool gives them: worlds that share a number, visits that share one.
#[test]
fn rows_that_share_a_number_do_not_multiply() {
    let mut b = Bench::new();
    let loose = "CREATE TABLE worlds (id INTEGER, world_id TEXT, name TEXT); CREATE TABLE sessions (id INTEGER, started_at INTEGER, ended_at INTEGER, world_id INTEGER, instance_id TEXT); CREATE TABLE session_players (id INTEGER, session_id INTEGER, user_id TEXT, display_name TEXT, joined_at INTEGER, left_at INTEGER);";
    let ten = "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 9)";
    let rows = format!(
        "{ten} INSERT INTO worlds SELECT 1, 'wrld_00000000-0000-4000-8000-' || printf('%012x', i), 'World ' || i FROM n;
        {ten} INSERT INTO sessions SELECT i, {T} + i * 100, {T} + i * 100 + 50, 1, '1' FROM n;
        {ten} INSERT INTO session_players SELECT i, i, '{ME}', 'Me', {T} + i * 100, {T} + i * 100 + 50 FROM n;"
    );
    let path = b.file("p", &[loose, &rows]);
    b.import(&path).unwrap();
    assert_eq!(b.rows("SELECT count(*), count(DISTINCT world) FROM stays"), ["10 | 1"]);
}

/// A clock that was wrong by some minutes is allowed for, not more.
#[test]
fn what_is_dated_ahead_of_now_stays_out() {
    let mut b = Bench::new();
    let row = |id: i64, at: i64| format!("INSERT INTO sessions VALUES ({id}, 'l', {at}, NULL, 1, '{id}'); INSERT INTO session_players (session_id, user_id, display_name, joined_at) VALUES ({id}, '{ME}', 'Me', {at});");
    let path = b.file("p", &[PHOTON, &format!("INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', '');"), &row(1, NOW - 60), &row(2, NOW + 2 * MIN), &row(3, NOW + 10 * MIN), &row(4, NOW + 20 * 3600)]);
    b.import(&path).unwrap();
    assert_eq!(b.rows("SELECT instance FROM stays ORDER BY start_at"), ["1", "2"]);
    // With somebody for a minute and more, twice, both still ahead: nothing of it yet, and all of it once its time has come.
    let (one, two) = (NOW + 60, NOW + 180);
    let ahead = format!("INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', ''); INSERT INTO sessions VALUES (1, 'l', {one}, {one} + 60, 1, '1'), (2, 'l', {two}, {two} + 60, 1, '2'); INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT s.id, p.column1, 'x', started_at, ended_at FROM sessions s, (VALUES ('{ME}'), ('{}')) p;", who(1));
    let mut c = Bench::new();
    let path = c.file("ahead", &[PHOTON, &ahead]);
    c.import(&path).unwrap();
    assert_eq!(c.sessions().len(), 4);
    let mut reader = hs::Reader::open(&c.dir.join("own.sqlite3"), ME).unwrap();
    let times = |raw: crate::presence_history::PersonPresenceRaw| (raw.friend_sessions.len(), raw.owner_sessions.len());
    assert_eq!(times(reader.raw(&who(1), NOW).unwrap()), (0, 0));
    assert_eq!(times(reader.raw(&who(1), NOW + 600).unwrap()), (2, 2));
    // A phone's clock on the wall, east of UTC, reads later than UTC does: that is no time ahead.
    let path = b.file("v", &[VRCAA, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{0}', 'Ann', {1}), (1, '{0}', 'Ann', {2})", who(1), NOW + 9 * 3600 - 1200, NOW + 9 * 3600 - 600)]);
    b.mine = true;
    b.import_at(&path, &|_| 9 * 3600).unwrap();
    assert_eq!(b.rows(&format!("SELECT start_at - {NOW}, end_at - {NOW} FROM sessions")), ["-1200 | -600"]);
}

/// The file picked is read, whatever its name, and nothing is left beside it: not even the index SQLite makes for a log.
#[test]
fn the_file_itself_is_read_and_nothing_is_made_beside_it() {
    let mut b = Bench::new();
    let path = b.file("t.db", &["PRAGMA journal_mode = WAL", TIMELINE]);
    let tool = Connection::open(&path).unwrap();
    tool.execute_batch(&timeline_rows()).unwrap();
    // Taken as somebody copies it: the database and its log.
    let folder = b.dir.join("from a phone #1 100% ?");
    std::fs::create_dir_all(&folder).unwrap();
    for end in ["", "-wal"] {
        std::fs::copy(b.dir.join(format!("t.db{end}")), folder.join(format!("t.db{end}"))).unwrap();
    }
    let there = || {
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| (e.file_name(), std::fs::read(e.path()).unwrap())).collect();
        names.sort();
        names
    };
    let was = there();
    b.import(&folder.join("t.db")).unwrap();
    assert_eq!(b.stays().len(), 2, "what is in the log only");
    assert_eq!(there(), was);
    // A name with a sign that separates folders elsewhere.
    #[cfg(not(windows))]
    {
        let mut b = Bench::new();
        std::fs::create_dir_all(b.dir.join("a")).unwrap();
        b.file("a/b.db", &[TIMELINE, &timeline_rows()]);
        let path = b.file("a\\b.db", &[PHOTON, &photon_rows()]);
        assert_eq!(b.import(&path).unwrap().0, Source::PhotoN);
    }
}

/// What does not say whose it is stays out and is counted, or is asked about when that is all there is; it comes in once the person said that it is
/// theirs, unless something in the file says that it is another account's.
#[test]
fn what_does_not_say_whose_it_is_is_asked_about() {
    let nobody = format!(
        "INSERT INTO WorldVisits VALUES (21, '{V}', 'Whose?', '{V}:2', '{0}', NULL, 0); INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt) VALUES (21, 'Old log', '', '{0}');
        INSERT INTO VideoRecords (DetectedAt, Url, WorldVisitId) VALUES ('{0}', 'https://example.com/loose', NULL);",
        clock(T + 3600)
    );
    let files = [
        (Source::Vrcaa, VRCAA, format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{0}', 'Ann', {T}), (1, '{0}', 'Ann', {T} + 600)", who(1))),
        (Source::ActivityTools, ACTIVITY_TOOLS, format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '{}', '{W}:1', 'Bar')", clock(T))),
        (Source::Timeline, TIMELINE, nobody.clone()),
        (Source::Albums, ALBUMS, format!("INSERT INTO VRChatWorldJoinLogModels (id, worldId, worldName, worldInstanceId, joinDateTime) VALUES ('a', '{W}', 'Bar', '1', '{0} +00:00'); INSERT INTO VRChatPlayerJoinLogModels (id, playerName, joinDateTime) VALUES ('1', 'Ann', '{0} +00:00')", clock(T))),
        (Source::PhotoN, PHOTON, format!("INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', ''); INSERT INTO sessions VALUES (1, 'l', {T}, NULL, 1, '1')")),
    ];
    for (source, tables, rows) in files {
        let mut b = Bench::new();
        let path = b.file("f", &[tables, &rows]);
        assert_eq!(b.refused(&path), No::Unsaid(source));
        b.mine = true;
        assert_eq!(b.import(&path).unwrap().1.unsaid, 0, "{source:?}");
        assert_eq!(b.stays().len() + b.sessions().len(), 1, "{source:?}");
    }
    // Beside what is known to be theirs.
    let mut b = Bench::new();
    let path = b.file("some", &[TIMELINE, &timeline_rows(), &nobody]);
    assert_eq!(b.import(&path).unwrap().1.unsaid, 2);
    assert_eq!((b.rows("SELECT count(*) FROM stays WHERE name = 'Whose?'"), b.rows("SELECT count(*) FROM watched")), (vec!["0".into()], vec!["1".into()]));
    // Somebody else was in a visit, at a time that cannot be read: it is no less theirs.
    let odd = format!("UPDATE PlayerSessions SET UserId = '{ELSE}', JoinedAt = 'some day'; DELETE FROM VideoRecords;");
    let mut b = Bench::new();
    let path = b.file("odd", &[TIMELINE, &nobody, &odd]);
    assert_eq!(b.refused(&path), No::OtherAccount);
    let odd = format!("INSERT INTO VRChatWorldJoinLogModels (id, worldId, worldInstanceId, joinDateTime) VALUES ('a', '{W}', '1', '{} +00:00'); INSERT INTO VRChatPlayerJoinLogModels (id, playerId, playerName, joinDateTime) VALUES ('1', '{ELSE}', 'Else', 'some day')", clock(T));
    let path = b.file("odd", &[ALBUMS, &odd]);
    assert_eq!(b.refused(&path), No::OtherAccount);
    // The visit itself has no time that can be read: who was in it says no less whose the file is.
    let path = b.file("odd", &[TIMELINE, &nobody, &timeline_rows().replace(ME, ELSE), "UPDATE WorldVisits SET JoinedAt = 'some day' WHERE Id < 3; DELETE FROM VideoRecords;"]);
    assert_eq!(b.refused(&path), No::OtherAccount);
    // Another account's visit in it: then that they say so does not do.
    let mut b = Bench::new();
    b.mine = true;
    let path = b.file("others", &[TIMELINE, &nobody, &timeline_rows().replace(ME, ELSE)]);
    assert_eq!(b.refused(&path), No::OtherAccount);
}

/// The times somebody was in a visit, from their comings and goings.
#[test]
fn the_times_of_ones_own() {
    let span = |from, to| Span { from, to };
    // The whole visit; from the middle, with no word of leaving: when is not known; longer than it.
    assert_eq!(spans(100, Some(200), &[(100, Some(200))]), [span(100, Some(200))]);
    assert_eq!(spans(100, Some(200), &[(150, None)]), [span(150, None)]);
    assert_eq!(spans(100, Some(200), &[(50, Some(300))]), [span(100, Some(200))]);
    // Twice, the first time without a word of leaving.
    assert_eq!(spans(100, Some(200), &[(110, None), (150, Some(170))]), [span(110, None), span(150, Some(170))]);
    // The two overlap: one.
    assert_eq!(spans(100, Some(200), &[(110, Some(160)), (150, Some(170))]), [span(110, Some(170))]);
    // Come and gone at once; a leaving before the coming; a visit without an end.
    assert_eq!(spans(100, Some(200), &[(150, Some(150))]), [span(150, Some(150))]);
    assert_eq!(spans(100, Some(200), &[(150, Some(120))]), [span(150, None)]);
    assert_eq!(spans(100, None, &[(110, None)]), [span(110, None)]);
}

/// The time allowed, and a quit, end whatever is under way: a statement of SQLite's without end, and work of our own between two of them.
#[test]
fn a_read_ends_with_its_time_and_with_the_app() {
    let endless = |watch: &Watch| {
        let db = Connection::open_in_memory().unwrap();
        watch.over(&db);
        db.query_row("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT max(i) FROM n", [], |r| r.get::<_, i64>(0)).map_err(No::from)
    };
    let ours = |watch: &Watch| -> Result<i64, No> {
        loop {
            watch.goes_on()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let (never, short) = (AtomicBool::new(false), Duration::from_millis(100));
    assert_eq!(watched(&never, Some(short), endless), Err(No::TooMuch));
    assert_eq!(watched(&never, Some(short), ours), Err(No::TooMuch));
    for turn in 0..2 {
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(short);
                stop.store(true, Ordering::Relaxed);
            });
            let got = if turn == 0 { watched(&stop, None, endless) } else { watched(&stop, None, ours) };
            assert_eq!(got, Err(No::Stopped));
        });
    }
}

/// A write of its tool that was begun and is in neither the file nor its log: the file is not read as it is.
#[test]
fn a_file_with_a_write_half_done_is_not_read() {
    let mut b = Bench::new();
    let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
    let journal = b.dir.join("t.db-journal");
    std::fs::write(&journal, [&[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7][..], &[0; 504]].concat()).unwrap();
    assert_eq!(b.refused(&path), No::Unreadable);
    // One that is over stays behind with nothing at its head.
    std::fs::write(&journal, [0; 512]).unwrap();
    b.import(&path).unwrap();
}

/// An import that was cut short goes on with its own copy: whatever became of the file, and however little of it was done.
#[test]
fn an_import_cut_short_goes_on_with_its_own_copy() {
    for picked in [true, false] {
        let b = Bench::new();
        let many = (0..3 * hi::BATCH as i64).map(|i| format!("({}, 'l', {}, {}, 1, '{i}')", i + 10, T - 9_000_000 + i * 100, T - 9_000_000 + i * 100 + 50)).collect::<Vec<_>>().join(", ");
        let rows = [photon_rows(), format!("INSERT INTO sessions VALUES {many}; INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT id, '{ME}', 'Me', started_at, ended_at FROM sessions WHERE id >= 10")];
        let path = b.file("library.db", &[PHOTON, &rows[0], &rows[1]]);
        let (held, stop) = (b.take(&path).unwrap(), AtomicBool::new(false));
        let got = import_at(&b.store, ME, &held, picked, false, NOW, &stop, &utc, &mut |n, _| stop.store(n > 2 * hi::BATCH as u64, Ordering::Relaxed));
        drop(held);
        assert_eq!(got.unwrap_err(), Failed::Stopped);
        let some = b.stays().len();
        assert!(some >= hi::BATCH && some < 3 * hi::BATCH, "{some}");
        assert_eq!((interrupted(&b.store), gone(&b.store), b.copies().len()), (vec![Source::PhotoN], false, 1));
        // Another is in its place by now.
        b.file("library.db", &[PHOTON, &photon_rows().replace(W, V)]);
        let got = b.resume(Source::PhotoN).unwrap().unwrap();
        assert_eq!((got.visits, b.stays().len()), (3 * hi::BATCH as u64 + 1, 3 * hi::BATCH + 1));
        assert_eq!(b.rows(&format!("SELECT count(*) FROM stays WHERE world = '{V}'")), ["0"]);
        assert_eq!((interrupted(&b.store), b.copies().len(), b.resume(Source::PhotoN)), (vec![], 0, Ok(None)));
        assert_eq!(b.met(), ["10 | 01 | 300 | 600 | Ann"]);
    }
}

/// Its copy is gone, or is not what it was: said for a file the person picked, until they pick one again. The tool's own database is still there.
#[test]
fn an_import_whose_copy_is_gone_begins_again() {
    for change in [true, false] {
        let mut b = Bench::new();
        let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
        for picked in [true, false] {
            b.cut_short(&path, picked);
            let copy = b.dir.join("imports").join(&b.copies()[0]);
            if change {
                let mut bytes = std::fs::read(&copy).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                std::fs::write(&copy, bytes).unwrap();
            } else {
                std::fs::remove_file(&copy).unwrap();
            }
            let got = b.resume(Source::Timeline);
            assert_eq!(got, if picked { Err(Failed::Refused(No::Gone)) } else { Ok(None) });
            assert_eq!((interrupted(&b.store), gone(&b.store), b.stays().len(), b.copies().len()), (vec![], picked, 0, 0));
            said_gone(&b.store);
            assert!(!gone(&b.store));
        }
        b.import(&path).unwrap();
        assert_eq!(b.stays().len(), 2);
    }
}

/// Another file of the tool is picked while one was cut short: that one is finished first, so that the last one asked for counts.
#[test]
fn one_cut_short_comes_before_the_next() {
    let mut b = Bench::new();
    let first = b.file("a.db", &[PHOTON, &photon_rows()]);
    b.cut_short(&first, true);
    let second = b.file("b.db", &[PHOTON, &photon_rows().replace("'Bar'", "'Later'"), "UPDATE sessions SET ended_at = ended_at - 600; UPDATE session_players SET left_at = min(left_at, 1798028400);"]);
    // No room to go on with the first: it is said, and the first one keeps its place and its copy.
    let kept = b.copies();
    FREE.set(Some(0));
    assert!(matches!(b.import(&second), Err(Failed::NoRoom(_))));
    FREE.set(None);
    assert_eq!((interrupted(&b.store), b.copies(), b.stays().len()), (vec![Source::PhotoN], kept, 0));
    b.import(&second).unwrap();
    assert_eq!(b.stays(), [format!("10 | 0 | 1200 | Later | W | {PLACE}")]);
    assert_eq!((interrupted(&b.store), b.copies().len()), (vec![], 0));
    // The same one again takes the place of its own beginning.
    b.cut_short(&second, true);
    b.import(&second).unwrap();
    assert_eq!((interrupted(&b.store), b.copies().len()), (vec![], 0));
}

/// The file is replaced after the look, while the person is asked: what they said yes to is what comes in.
#[test]
fn what_was_answered_is_what_is_imported() {
    let b = Bench::new();
    let path = b.file("picked", &[ACTIVITY_TOOLS, &format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID) VALUES (0, '{}', '{W}:7')", clock(T))]);
    let held = b.take(&path).unwrap();
    assert_eq!((held.tool, held.ask, held.look.visits), (Source::ActivityTools, true, 1));
    let run = |mine| import_at(&b.store, ME, &held, true, mine, NOW, &AtomicBool::new(false), &utc, &mut |_, _| {});
    assert_eq!(run(false).unwrap_err(), Failed::Refused(No::Unsaid(Source::ActivityTools)));
    b.file("picked", &[VRCAA, &format!("INSERT INTO feed (type, friendId, feedTimestamp) VALUES (0, '{ELSE}', {T}), (1, '{ELSE}', {T} + 600)")]);
    run(true).unwrap();
    assert_eq!((b.stays(), b.sessions().len()), (vec!["7 | 0 | -1 |  | W | 7".to_string()], 0));
    // The other one is another import, with a question of its own.
    let other = b.take(&path).unwrap();
    assert_eq!((other.tool, other.ask, other.id != held.id), (Source::Vrcaa, true, true));
}

/// Where one tool keeps its database there is another's: nothing is asked about it and nothing comes in.
#[test]
fn another_tools_file_in_a_tools_place_is_not_asked_about() {
    let b = Bench::new();
    let path = b.file("library.db", &[ACTIVITY_TOOLS, &format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID) VALUES (0, '{}', '{W}:7')", clock(T))]);
    assert_eq!(take_at(&b.store, ME, &path, Some(Source::PhotoN), NOW, &AtomicBool::new(false), &utc).unwrap_err(), No::Unknown);
    assert_eq!(b.copies().len(), 0);
}

/// Nothing is asked where a yes would not do either.
#[test]
fn a_question_only_where_a_yes_brings_something() {
    let mut b = Bench::new();
    b.mine = true;
    let log = format!("INSERT INTO gamelog_location (created_at, location, world_name, time) VALUES ('{}', '{W}:7', 'X', 1800000);", iso(T * 1000));
    let two = b.file("two", &[VRCM_EXPORT, &log, &format!("INSERT INTO vrcm_statistics VALUES ('{ME}', 1, ''), ('{ELSE}', 1, '')")]);
    assert_eq!(b.refused(&two), No::Unsaid(Source::Vrcm));
    let one = b.file("one", &[VRCM_EXPORT, &log, &format!("INSERT INTO vrcm_statistics VALUES ('{ME}', 1, '')")]);
    assert!(!b.take(&one).unwrap().ask);
    b.import(&one).unwrap();
    assert_eq!(b.stays(), ["5 | 0 | 1800 | X | W | 7"]);
    // A friend seen once: no time of theirs comes of it.
    let mut b = Bench::new();
    b.mine = true;
    let path = b.file("v", &[VRCAA, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (3, '{}', 'Ann', {T})", who(1))]);
    assert_eq!(b.refused(&path), No::Nothing);
}

/// Cut short, then asked again of another copy that does not say whose it is: once that is in, nothing goes on by itself.
#[test]
fn nothing_is_left_under_way_after_a_yes() {
    let mut b = Bench::new();
    let path = b.file("library.db", &[PHOTON, &photon_rows()]);
    b.cut_short(&path, false);
    b.file("library.db", &[PHOTON, &photon_rows(), "DELETE FROM session_players"]);
    let held = b.take(&path).unwrap();
    assert!(held.ask);
    import_at(&b.store, ME, &held, false, true, NOW, &AtomicBool::new(false), &utc, &mut |_, _| {}).unwrap();
    drop(held);
    assert!(!hi::unfinished(&b.store, Source::PhotoN) && interrupted(&b.store).is_empty() && b.copies().is_empty());
    assert_eq!(b.stays().len(), 1);
}

/// Somebody who came and went at once was there for no time: whom they met, and what played later, is not theirs.
#[test]
fn come_and_gone_at_once_is_no_time() {
    let mut b = Bench::new();
    let sql = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'X', '{W}:1', '{0}', '{1}', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Guest', '{ME}', '{2}', '{2}'), (1, 'Later', '{ELSE}', '{3}', '{1}'), (1, 'There', '{ann}', '{0}', '{1}');
        INSERT INTO VideoRecords (DetectedAt, Url, WorldVisitId) VALUES ('{3}', 'https://example.com/later', 1);",
        clock(T), clock(T + 3600), clock(T + 60), clock(T + 600), ann = who(1)
    );
    let path = b.file("t", &[TIMELINE, &sql]);
    b.import(&path).unwrap();
    assert_eq!((b.stays(), b.met().len(), b.rows("SELECT url FROM watched").len()), (vec!["8 | 60 | 0 | X | W | 1".to_string()], 0, 0));
    assert_eq!(b.places(), ["8 | 01 | 60 | 1 | W:1 | X"]);
    assert_eq!(hi::timeline(&b.store).stays[0].seconds, Some(0));
}

/// A tool that was ended by force closes its visit where it began, though people came later: that is no end.
#[test]
fn an_end_before_somebody_came_is_none() {
    let mut b = Bench::new();
    let sql = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'X', '{W}:1', '{0}', '{0}', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Me', '{ME}', '{1}', '{0}'), (1, 'Ann', '{ann}', '{2}', '{0}');",
        clock(T), clock(T + 5), clock(T + 60), ann = who(1)
    );
    let path = b.file("t", &[TIMELINE, &sql]);
    b.import(&path).unwrap();
    assert_eq!((b.stays(), b.met().len()), (vec!["8 | 5 | -1 | X | W | 1".to_string()], 0));
}

/// Of a visit in the hour an autumn night has twice, a guest's five minutes are five minutes: told from all its rows.
#[test]
fn five_minutes_over_the_change_of_the_clock() {
    let mut b = Bench::new();
    let sql = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'X', '{W}:1', '2026-10-25 01:55:00', '2026-10-25 02:10:00', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Owner', '{ELSE}', '2026-10-25 01:55:00', '2026-10-25 02:10:00'), (1, 'Guest', '{ME}', '2026-10-25 02:58:00', '2026-10-25 02:03:00');"
    );
    let path = b.file("t", &[TIMELINE, &sql]);
    b.import_at(&path, &berlin).unwrap();
    assert_eq!(b.rows("SELECT strftime('%H:%M', start_at, 'unixepoch'), seconds FROM stays"), ["00:58 | 300"]);
    assert_eq!(b.rows("SELECT seconds FROM met"), ["300"]);
}

/// Only copies of our own are ever cleaned away, and only in the folder that is ours.
#[test]
fn only_our_own_copies_are_cleaned_away() {
    let mut b = Bench::new();
    let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
    b.import(&path).unwrap();
    let folder = b.dir.join("imports");
    let (me, other, id, n) = (whose(ME), whose(ELSE), "0".repeat(64), "1".repeat(32));
    let old = |name: &str, days: u64| {
        let f = std::fs::File::create(folder.join(name)).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86_400 + 60)).unwrap();
    };
    let stay = [format!("{me}-{id}-{n}.db.bak"), "memo.txt".into(), format!("{me}-notes.db"), format!("{other}-{id}-{n}.db"), "orbiters-imports-2".into()];
    stay.iter().for_each(|f| old(f, 5));
    let young = format!("{me}-{id}-{}.db", "2".repeat(32));
    old(&young, 0);
    for gone in [format!("{me}-{id}-{n}.db"), format!("{me}-{n}.part"), format!("{me}-{n}.part-wal")] {
        old(&gone, 2);
    }
    old(&format!("{other}-{n}.part"), 40);
    std::fs::create_dir(folder.join(format!("{me}-{}.part", "3".repeat(32)))).unwrap();
    b.import(&path).unwrap();
    let mut left = b.copies();
    left.sort();
    let mut want: Vec<String> = stay.into_iter().chain([young, format!("{me}-{}.part", "3".repeat(32))]).collect();
    want.sort();
    assert_eq!(left, want);
    // A folder of that name that is somebody else's.
    std::fs::remove_file(folder.join("orbiters-imports")).unwrap();
    old(&format!("{me}-{id}-{n}.db"), 9);
    b.import(&path).unwrap();
    assert!(folder.join(format!("{me}-{id}-{n}.db")).exists());
}

/// A link to a database its tool has open: with what is in the log beside the true file.
#[cfg(unix)]
#[test]
fn through_a_link_the_log_is_read_too() {
    let mut b = Bench::new();
    let path = b.file("timeline", &[TIMELINE, &timeline_rows()]);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; UPDATE WorldVisits SET WorldName = 'Latest' WHERE Id = 1").unwrap();
    let alias = b.dir.join("alias");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    b.import(&alias).unwrap();
    assert_eq!(b.rows("SELECT name FROM stays ORDER BY start_at LIMIT 1"), ["Latest"]);
}

/// One visit that fifty comings of the account and two thousand people make a hundred thousand rows of ends when it is to end, and one with more people than
/// there can be is refused.
#[test]
fn one_visit_ends_when_it_is_to() {
    let b = Bench::new();
    let count = |n: i64| format!("WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < {n} - 1)");
    let base = format!("INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', ''); INSERT INTO sessions VALUES (1, 'l', {T}, {T} + 18000, 1, '1');");
    let loose = PHOTON.replace(", UNIQUE(session_id, user_id)", "");
    let others = |n: i64| format!("{} INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT 1, 'usr_00000000-0000-4000-8000-' || printf('%012x', 4096 + i), 'x', {T}, {T} + 18000 FROM n;", count(n));
    let mine = format!("{} INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT 1, '{ME}', 'Me', {T} + i * 300, {T} + i * 300 + 120 FROM n;", count(50));
    let path = b.file("p", &[&loose, &base, &others(2000), &mine]);
    let stop = AtomicBool::new(false);
    let mut pieces = 0;
    let got = watched(&stop, None, |watch| {
        let db = file::Db::open(&path, watch)?;
        tools::read(&db, Source::PhotoN, tools::For { account: ME, now: NOW, offset: &utc }, watch, &mut |_, _| {
            pieces += 1;
            stop.store(true, Ordering::Relaxed);
            Ok(())
        })
        .map(drop)
    });
    assert_eq!((got, pieces), (Err(No::Stopped), 1));
    let path = b.file("q", &[&loose, &base, &others(50_001)]);
    assert_eq!(b.take(&path).unwrap_err(), No::TooMuch);
}

/// What a file says now takes the place of what the tool brought before: a guest's two minutes that of the whole hour, with whom they met and what played.
#[test]
fn a_later_import_takes_the_place_of_an_earlier_one() {
    let mut b = Bench::new();
    let short = photon_rows().replace(&format!("'{ME}', 'Me', {T}, {}", T + 1800), &format!("'{ME}', 'Me', {}, {}", T + 600, T + 720));
    assert_ne!(short, photon_rows());
    let whole = b.file("earlier.db", &[PHOTON, &photon_rows(), "DELETE FROM session_players"]);
    b.mine = true;
    b.import(&whole).unwrap();
    assert_eq!(b.stays(), [format!("10 | 0 | 1800 | Bar | W | {PLACE}")]);
    b.mine = false;
    let path = b.file("library.db", &[PHOTON, &short]);
    for _ in 0..2 {
        b.import(&path).unwrap();
        assert_eq!(b.stays(), [format!("10 | 600 | 120 | Bar | W | {PLACE}")]);
        assert_eq!(hi::timeline(&b.store).stays[0].seconds, Some(120));
        assert_eq!(b.met(), ["10 | 01 | 600 | 120 | Ann"]);
    }
    // The last one counts, longer or shorter; and what it does not speak of stays.
    let other = b.file("other.db", &[PHOTON, &format!("INSERT INTO worlds VALUES (1, '{V}', 'Hill', NULL, NULL, '', ''); INSERT INTO sessions VALUES (1, 'l', {0}, {1}, 1, '2'); INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) VALUES (1, '{ME}', 'Me', {0}, {1})", T + 9000, T + 9600)]);
    b.import(&other).unwrap();
    let long = b.file("long.db", &[PHOTON, &photon_rows()]);
    b.import(&long).unwrap();
    assert_eq!(b.stays(), [format!("10 | 0 | 1800 | Bar | W | {PLACE}"), "10 | 9000 | 600 | Hill | V | 2".into()]);
    assert_eq!((b.met(), b.places().len()), (vec!["10 | 01 | 300 | 600 | Ann".to_string()], 1));
    assert_eq!(b.rows(&format!("SELECT substr(vrc_id, -2), start_at - {T}, end_at - {T} FROM sessions s JOIN users u ON u.id = user_idx ORDER BY 2")), ["ff | 0 | 1800", "01 | 300 | 900", "ff | 9000 | 9600"]);
    // Another tool's rows of the same time are not touched, by an import or by the removal.
    b.store.execute_batch(&format!("INSERT INTO stays VALUES ({T}, '{W}', 1, 900, 'Bar', '{PLACE}'); INSERT INTO watched VALUES ({T} + 5, 'https://example.com/x', 1, '', 'Bar')")).unwrap();
    b.import(&path).unwrap();
    assert_eq!(b.stays().len(), 3);
    assert_eq!(came_from(&b.store, ME, Source::PhotoN), CameFrom { visits: 2, people: 1, videos: 0, any: true });
    remove(&b.store, Source::PhotoN).unwrap();
    assert_eq!(came_from(&b.store, ME, Source::PhotoN), CameFrom::default());
    assert_eq!((b.stays(), hi::imported(&b.store, Source::PhotoN)), (vec![format!("1 | 0 | 900 | Bar | W | {PLACE}")], None));
    assert_eq!(b.rows("SELECT source FROM watched"), ["1"]);
    assert_eq!(remove(&b.store, Source::Vrcx), Err(Failed::Store));
    assert_eq!(b.stays().len(), 1);
}

/// A later file knows how long the visit was, and not when somebody left it: what is known of that stays, no longer than the visit.
#[test]
fn a_meeting_without_an_end_does_not_replace_a_known_one() {
    let mut b = Bench::new();
    let whole = b.file("1", &[PHOTON, &photon_rows()]);
    b.import(&whole).unwrap();
    let was = b.everything();
    let unknown = format!("UPDATE session_players SET left_at = NULL WHERE user_id = '{}';", who(1));
    let open = b.file("2", &[PHOTON, &photon_rows(), &unknown]);
    for _ in 0..2 {
        b.import(&open).unwrap();
        assert_eq!(b.everything(), was);
    }
    let shorter = b.file("3", &[PHOTON, &photon_rows(), &unknown, &format!("UPDATE sessions SET ended_at = {0}; UPDATE session_players SET left_at = {0} WHERE user_id = '{ME}';", T + 600)]);
    b.import(&shorter).unwrap();
    assert_eq!((b.met(), b.places().len()), (vec!["10 | 01 | 300 | 300 | Ann".to_string()], 1));
    assert_eq!(b.sessions(), ["10 | ff | 0 | 600", "10 | 01 | 300 | 600"]);
    // One that does say when they left counts, shorter or longer.
    b.import(&whole).unwrap();
    assert_eq!(b.everything(), was);
}

/// The same, of a file that has its meetings in a table of their own.
#[test]
fn vrcms_meetings_come_with_their_visit() {
    let mut b = Bench::new();
    let at = |s: i64| iso((T + s) * 1000);
    let file = |b: &Bench, name: &str, secs: i64, left: bool| {
        let log = format!(
            "INSERT INTO vrcm_statistics VALUES ('{ME}', 1, ''); INSERT INTO gamelog_location (created_at, location, world_name, time) VALUES ('{}', '{W}:7', 'Bar', {});
            INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES ('{}', 'OnPlayerJoined', 'Ann', '{W}:7', '{ann}', NULL){};",
            at(0), secs * 1000, at(60), if left { format!(", ('{}', 'OnPlayerLeft', 'Ann', '{W}:7', '{}', 540000)", at(600), who(1)) } else { String::new() }, ann = who(1)
        );
        b.file(name, &[VRCM_EXPORT, &log])
    };
    let (whole, open, shorter) = (file(&b, "1", 1800, true), file(&b, "2", 1800, false), file(&b, "3", 300, false));
    b.import(&whole).unwrap();
    assert_eq!((b.stays().len(), b.met()), (1, vec!["5 | 01 | 60 | 540 | Ann".to_string()]));
    b.import(&open).unwrap();
    assert_eq!(b.met(), ["5 | 01 | 60 | 540 | Ann"]);
    b.import(&shorter).unwrap();
    assert_eq!((b.met(), b.places().len()), (vec!["5 | 01 | 60 | 240 | Ann".to_string()], 1), "no longer than the visit");
}

/// A file over what an earlier one brought: once, twice, and gone on with after any of its commits, there are the same rows.
#[test]
fn an_import_gone_on_with_ends_as_if_it_had_run_through() {
    let feed = |rows: &[(i32, u8, i64)]| rows.iter().map(|(kind, of, at)| format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES ({kind}, '{}', 'x', {});", who(*of), T + at)).collect::<String>();
    // (Which visit, from when, how long, somebody with a time of their own in it.)
    let visits = |rows: &[(i64, i64, Option<i64>, Option<i64>)]| {
        let end = |from: i64, secs: Option<i64>| secs.map_or("NULL".into(), |s| (from + s).to_string());
        rows.iter().map(|(id, at, secs, ann)| {
            let (from, end, left) = (T + at, end(T + at, *secs), end(T + at + 10, *ann));
            format!("INSERT INTO sessions VALUES ({id}, 'l', {from}, {end}, 1, '1'); INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) VALUES ({id}, '{ME}', 'Me', {from}, {end}), ({id}, '{}', 'Ann', {from} + 10, {left});", who(1))
        }).collect::<String>()
    };
    let world = format!("INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', '');");
    let files = [
        // The later one saw her go at 110 and not when she went after 200: neither of the two is set against the long time that is gone by then.
        (VRCAA, feed(&[(0, 1, 0), (1, 1, 600)]), feed(&[(0, 1, 10), (1, 1, 110), (0, 1, 200), (3, 1, 300), (3, 2, 400)])),
        // The other way round: what has no end comes first, in the place of what the second takes away.
        (VRCAA, feed(&[(0, 1, 0), (1, 1, 2000)]), feed(&[(0, 1, 100), (3, 1, 400), (0, 1, 900), (1, 1, 1500), (3, 2, 2500)])),
        (PHOTON, world.clone() + &visits(&[(1, 0, Some(3600), Some(3000)), (2, 9000, Some(600), Some(500))]), world + &visits(&[(1, 100, None, None), (2, 500, Some(400), None), (3, 1500, Some(300), Some(200)), (4, 9000, Some(700), None)])),
    ];
    for (n, (tables, early, late)) in files.iter().enumerate() {
        let start = || {
            let mut b = Bench::new();
            b.mine = n < 2;
            let (early, late) = (b.file("early", &[tables, early]), b.file("late", &[tables, late]));
            b.import(&early).unwrap();
            (b, late)
        };
        let (mut b, late) = start();
        b.import(&late).unwrap();
        let once = b.everything();
        b.import(&late).unwrap();
        assert_eq!(b.everything(), once, "file {n}, again");
        for commits in 1.. {
            let (mut b, late) = start();
            CUTS.set(Some(commits));
            let got = b.import(&late);
            CUTS.set(None);
            if got.is_ok() {
                assert!(commits > 3, "{commits}");
                break;
            }
            let tool = interrupted(&b.store)[0];
            b.resume(tool).unwrap();
            assert_eq!(b.everything(), once, "file {n}, after {commits} commits");
        }
    }
}

/// VRChat Albums: a world was entered at a time that cannot be read. Who was met after that was not met in the world before it.
#[test]
fn a_world_entered_nobody_knows_when_ends_the_one_before() {
    let mut b = Bench::new();
    let z = |at: i64| format!("{}.000 +00:00", clock(T + at));
    let sql = format!(
        "INSERT INTO VRChatWorldJoinLogModels (id, worldId, worldName, worldInstanceId, joinDateTime) VALUES ('a', '{W}', 'Bar', '1', '{0}'), ('b', '{V}', 'Hill', '2', 'some day'), ('c', '{V}', 'Hill', '3', '{5}');
        INSERT INTO VRChatPlayerJoinLogModels (id, playerId, playerName, joinDateTime) VALUES ('1', '{ME}', 'Me', '{0}'), ('2', '{ME}', 'Me', '{2}'), ('3', '{ann}', 'Ann', '{3}'), ('4', '{ME}', 'Me', '{5}');
        INSERT INTO VRChatPlayerLeaveLogModels (id, playerId, playerName, leaveDateTime) VALUES ('1', '{ME}', 'Me', '{1}'), ('2', '{ann}', 'Ann', '{4}'), ('3', '{ME}', 'Me', '{4}'), ('4', '{ME}', 'Me', '{6}');",
        z(0), z(300), z(600), z(660), z(900), z(1200), z(1500), ann = who(1)
    );
    let path = b.file("db.sqlite", &[ALBUMS, &sql]);
    b.import(&path).unwrap();
    assert_eq!(b.stays(), ["9 | 0 | 300 | Bar | W | 1", "9 | 1200 | 300 | Hill | V | 3"]);
    assert_eq!((b.met(), b.places().len()), (vec![], 0));
}

/// Of two visits, one after the other, a later file has only the first: what belongs to the second stays, from the second it began; and a video in another
/// world of the same name is that world's.
#[test]
fn what_belongs_to_the_next_visit_stays() {
    let mut b = Bench::new();
    let c = clock;
    let first = format!(
        "INSERT INTO WorldVisits VALUES (1, '{W}', 'Bar', '{W}:1', '{0}', '{1}', 0); INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Me', '{ME}', '{0}', '{1}');",
        c(T), c(T + 600)
    );
    let gone = format!(
        "INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (1, 'Ben', '{}', '{}', 'END'); INSERT INTO VideoRecords (DetectedAt, Url, WorldVisitId) VALUES ('VIDEO', 'https://example.com/first', 1);",
        who(2), c(T + 300)
    ).replace("END", &c(T + 599)).replace("VIDEO", &c(T + 400));
    let next = format!(
        "INSERT INTO WorldVisits VALUES (2, '{W}', 'Bar', '{W}:1', '{0}', '{1}', 0), (3, '{V}', 'Bar', '{V}:1', '{2}', '{1}', 0);
        INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) VALUES (2, 'Me', '{ME}', '{0}', '{1}'), (2, 'Ann', '{ann}', '{0}', '{1}'), (3, 'Me', '{ME}', '{2}', '{1}');
        INSERT INTO VideoRecords (DetectedAt, Url, WorldVisitId) VALUES ('{0}', 'https://example.com/next', 2), ('{2}', 'https://example.com/other', 3);",
        c(T + 600), c(T + 1200), c(T + 500), ann = who(1)
    );
    let both = b.file("1", &[TIMELINE, &first, &gone, &next]);
    b.import(&both).unwrap();
    assert_eq!((b.met().len(), b.rows("SELECT url FROM watched").len()), (2, 3));
    let one = b.file("2", &[TIMELINE, &first]);
    b.import(&one).unwrap();
    assert_eq!(b.stays().len(), 3);
    assert_eq!((b.met(), b.places()), (vec!["8 | 01 | 600 | 600 | Ann".to_string()], vec!["8 | 01 | 600 | 1 | W:1 | Bar".to_string()]));
    assert_eq!(b.sessions(), ["8 | ff | 0 | 600", "8 | ff | 500 | 1200", "8 | 01 | 600 | 1200", "8 | ff | 600 | 1200"]);
    assert_eq!(b.rows("SELECT url FROM watched ORDER BY url"), ["https://example.com/next", "https://example.com/other"]);
}

/// Two visits to the same instance that lie in one another in the file itself both stay, and the same file again writes nothing.
#[test]
fn what_a_file_says_twice_stays_as_it_says() {
    let mut b = Bench::new();
    let sql = format!(
        "INSERT INTO worlds VALUES (1, '{W}', 'Bar', NULL, NULL, '', '');
        INSERT INTO sessions VALUES (1, 'l', {T}, {T} + 600, 1, '1'), (2, 'l', {T} + 300, {T} + 900, 1, '1'), (3, 'l', {T} + 300, {T} + 1200, 1, '1');
        INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT id, '{ME}', 'Me', started_at, ended_at FROM sessions;
        INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) SELECT id, '{ann}', 'Ann', started_at + 10, ended_at - 10 FROM sessions;",
        ann = who(1)
    );
    let path = b.file("p", &[PHOTON, &sql]);
    b.import(&path).unwrap();
    assert_eq!(b.stays(), ["10 | 0 | 600 | Bar | W | 1", "10 | 300 | 600 | Bar | W | 1"]);
    let was = b.everything();
    let changes = b.store.total_changes();
    b.import(&path).unwrap();
    assert_eq!(b.everything(), was);
    assert!(b.store.total_changes() - changes < 8, "only what says how far it is");
}

/// Of rows that share a number the first counts, for the people of a visit too.
#[test]
fn people_that_share_a_number_are_one() {
    let mut b = Bench::new();
    let sql = format!(
        "CREATE TABLE worlds (id INTEGER, world_id TEXT, name TEXT); CREATE TABLE sessions (id INTEGER, started_at INTEGER, ended_at INTEGER, world_id INTEGER, instance_id TEXT); CREATE TABLE session_players (id INTEGER, session_id INTEGER, user_id TEXT, display_name TEXT, joined_at INTEGER, left_at INTEGER);
        INSERT INTO worlds VALUES (1, '{W}', 'World'); INSERT INTO sessions VALUES (4, {T}, {T} + 600, 1, '7');
        INSERT INTO session_players VALUES (1, 4, '{ME}', 'Guest', {T}, {T} + 600), (2, 4, '{ELSE}', 'First', {T}, {T} + 600), (2, 4, '{}', 'Second', {T}, {T} + 600);",
        who(1)
    );
    let path = b.file("photon", &[&sql]);
    b.import(&path).unwrap();
    assert_eq!(b.met(), ["10 | ee | 0 | 600 | First"]);
}

/// The friends' times online: a later file corrects them, one that ends sooner does not shorten what is known, and nothing is joined.
#[test]
fn friends_times_are_corrected_and_not_joined() {
    let mut b = Bench::new();
    b.mine = true;
    let feed = |rows: &[(i32, i64)]| rows.iter().map(|(kind, at)| format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES ({kind}, '{}', 'Ann', {});", who(1), T + at)).collect::<String>();
    let first = b.file("1", &[VRCAA, &feed(&[(0, 0), (3, 300), (3, 600)])]);
    b.import(&first).unwrap();
    assert_eq!(b.sessions(), ["6 | 01 | 0 | 600"]);
    let second = b.file("2", &[VRCAA, &feed(&[(0, 0), (3, 300), (3, 600), (1, 900), (0, 1200), (1, 1500)])]);
    b.import(&second).unwrap();
    assert_eq!(b.sessions(), ["6 | 01 | 0 | 900", "6 | 01 | 1200 | 1500"]);
    let was = b.everything();
    b.import(&second).unwrap();
    assert_eq!(b.everything(), was);
    assert_eq!(b.rows("SELECT count(*) FROM unknown"), ["0"]);
    // The older file, which did not see the end, says nothing against the newer one.
    b.import(&first).unwrap();
    assert_eq!(b.everything(), was);
    // The same evening by a phone whose clock was two minutes off: instead of it, not beside it.
    let third = b.file("3", &[VRCAA, &feed(&[(0, 120), (1, 1020), (0, 1320), (1, 1620)])]);
    b.import(&third).unwrap();
    assert_eq!(b.sessions(), ["6 | 01 | 120 | 1020", "6 | 01 | 1320 | 1620"]);
    assert_eq!(b.rows("SELECT count(*) FROM members"), ["1"]);
}

/// Two computers imported different copies before they met, so both are there: the shorter known one is shown and counted, never their sum.
#[test]
fn of_two_copies_the_shorter_known_one_counts() {
    let b = Bench::new();
    let (me, ann) = (hs::user_idx(&b.store, ME).unwrap(), hs::user_idx(&b.store, &who(1)).unwrap());
    let place = "1~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(public)";
    b.store.execute_batch(&format!(
        "INSERT INTO stays VALUES ({T}, '{W}', 8, 7200, 'Bar', '{place}'), ({T} + 600, '{W}', 8, 1200, 'Bar', '{place}'), ({T} + 700, '{W}', 8, -1, 'Bar', '{place}'), ({T} + 9000, '{W}', 8, 600, 'Bar', '{place}');
        INSERT INTO met VALUES ({ann}, {T} + 60, 8, 7000, 'Ann'), ({ann}, {T} + 650, 8, 1100, 'Ann'), ({ann}, {T} + 5000, 8, 100, 'Ann'), ({ann}, {T} + 9000, 8, 60, 'Ann');
        INSERT INTO places VALUES ({ann}, {T} + 60, 1, '{W}:{place}', 8, 'Bar'), ({ann}, {T} + 650, 1, '{W}:{place}', 8, 'Bar'), ({ann}, {T} + 9000, 1, '{W}:{place}', 8, 'Bar');
        INSERT INTO watched VALUES ({T} + 700, 'https://example.com/both', 8, '', 'Bar'), ({T} + 5000, 'https://example.com/long', 8, '', 'Bar'), ({T} + 8000, 'https://example.com/loose', 8, '', '');
        INSERT INTO sessions VALUES ({me}, 8, {T}, {T} + 7200), ({me}, 8, {T} + 600, {T} + 1800), ({ann}, 8, {T} + 60, {T} + 7060), ({ann}, 8, {T} + 650, {T} + 1750);"
    )).unwrap();
    let shown = hi::timeline(&b.store);
    assert_eq!(shown.stays.iter().map(|s| (s.start - T, s.seconds)).collect::<Vec<_>>(), [(600, Some(1200)), (9000, Some(600))]);
    let mut videos: Vec<&str> = shown.videos.iter().map(|v| v.url.as_str()).collect();
    videos.sort_unstable();
    assert_eq!(videos, ["https://example.com/both", "https://example.com/loose"], "one of no visit counts, whatever visit is left out before it");
    let history = mh::merge(vec![(hi::mh_source(Source::Timeline), hi::part(&b.store, Source::Timeline, 0))]);
    assert_eq!(mh::top_worlds(&history, 0, 9).iter().map(|w| (w.seconds, w.visits)).collect::<Vec<_>>(), [(1800, 2)]);
    assert_eq!(mh::top_people(&history, 0, 9).iter().map(|p| p.seconds).collect::<Vec<_>>(), [1160]);
    let (together, visits) = crate::group_explore::read_history(&b.store);
    assert_eq!((together[&who(1)], crate::group_explore::time_in_groups(visits).into_values().collect::<Vec<_>>()), (1160, vec![1800]));
    let shared = crate::social::shared::shared(&b.store, &who(1)).unwrap();
    assert_eq!(shared.iter().map(|v| (v.start - T, v.seconds)).collect::<Vec<_>>(), [(9000, Some(60)), (600, Some(1100))]);
    assert_eq!(hi::stored_visits(&b.store, None, &who(1), 9).iter().map(|v| v.at - T).collect::<Vec<_>>(), [650], "of one evening in one instance the first");
    let mut reader = hs::Reader::open(&b.dir.join("own.sqlite3"), ME).unwrap();
    let raw = reader.raw(&who(1), NOW).unwrap();
    assert_eq!(raw.friend_sessions.iter().chain(&raw.owner_sessions).map(|i| (i.start - T, i.end - T)).collect::<Vec<_>>(), [(650, 1750), (600, 1800)]);
}

/// What came with a visit counts in that one only: not when it is gone (taken away on one computer while the other still added to it), nor when the
/// account was somewhere else then.
#[test]
fn what_came_with_a_visit_counts_in_it_only() {
    let b = Bench::new();
    let (me, ann) = (hs::user_idx(&b.store, ME).unwrap(), hs::user_idx(&b.store, &who(1)).unwrap());
    b.store.execute_batch(&format!(
        "INSERT INTO met VALUES ({ann}, {T} + 1800, 8, 300, 'Ann'); INSERT INTO places VALUES ({ann}, {T} + 1800, 1, '{W}:1', 8, 'Bar'); INSERT INTO sessions VALUES ({ann}, 8, {T} + 1800, {T} + 2100);
        INSERT INTO watched VALUES ({T} + 1800, 'https://example.com/bar', 8, '', 'Bar'), ({T} + 1800, 'https://example.com/loose', 8, '', '');"
    )).unwrap();
    let counted = || {
        let videos = hi::timeline(&b.store).videos.iter().map(|v| v.url[20..].to_string()).collect::<Vec<_>>();
        let met = hi::part(&b.store, Source::Timeline, 0).met.len() + crate::group_explore::read_history(&b.store).0.values().filter(|s| **s > 0).count() + crate::social::shared::shared(&b.store, &who(1)).unwrap().len();
        let mut reader = hs::Reader::open(&b.dir.join("own.sqlite3"), ME).unwrap();
        (videos, met + hi::stored_visits(&b.store, None, &who(1), 9).len() + reader.raw(&who(1), NOW).unwrap().friend_sessions.len())
    };
    assert_eq!(counted(), (vec!["loose".to_string()], 0), "no visit at all");
    // One to the same world that was over by then, and one elsewhere that was not.
    b.store.execute_batch(&format!("INSERT INTO stays VALUES ({T}, '{W}', 8, 900, 'Bar', '1'), ({T} + 1200, '{V}', 8, 1500, 'Hill', '2'); INSERT INTO sessions VALUES ({me}, 8, {T}, {T} + 900), ({me}, 8, {T} + 1200, {T} + 2700); INSERT INTO observed VALUES (8, 1, {T}, {T} + 900), (8, 1, {T} + 1200, {T} + 2700);")).unwrap();
    assert_eq!(counted(), (vec!["loose".to_string()], 0), "in another world");
    b.store.execute_batch(&format!("UPDATE stays SET seconds = 3600 WHERE start_at = {T}")).unwrap();
    assert_eq!((counted().0.len(), counted().1), (2, 5), "in this one");
}

/// `cargo test -p orbiters-core --release --lib foreign::tests::a_million_rows -- --ignored --nocapture`
#[test]
#[ignore = "a timing, for a person to read"]
fn a_million_rows() {
    let mut b = Bench::new();
    let count = |n: i64| format!("WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < {n} - 1)");
    let user = "'usr_00000000-0000-4000-8000-' || printf('%012x', 4096 + i % 3000)";
    let start = T - 1500 * 86_400;
    let files = [
        b.file("t.db", &[TIMELINE, "BEGIN", &format!("{} INSERT INTO WorldVisits SELECT i + 1, '{W}', 'Bar', '{W}:' || i, datetime({start} + i * 1200, 'unixepoch'), datetime({start} + i * 1200 + 1100, 'unixepoch'), 0 FROM n", count(100_000)), &format!("INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) SELECT Id, 'Me', '{ME}', JoinedAt, LeftAt FROM WorldVisits"), &format!("{} INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt, LeftAt) SELECT i % 100000 + 1, 'Friend ' || i, {user}, datetime({start} + i % 100000 * 1200 + 60, 'unixepoch'), datetime({start} + i % 100000 * 1200 + 900, 'unixepoch') FROM n", count(900_000)), "COMMIT"]),
        b.file("v.db", &[VRCAA, "BEGIN", &format!("{} INSERT INTO feed (type, feedId, friendId, friendName, worldId, feedTimestamp) SELECT (i / 3000) % 2, i, {user}, 'Friend', '{W}', {start} + i * 100 FROM n", count(1_000_000)), "COMMIT"]),
    ];
    b.mine = true;
    for path in files {
        let began = Instant::now();
        let source = b.take(&path).unwrap().tool;
        let read = began.elapsed();
        for turn in ["first", "again"] {
            // Another who writes meanwhile: how long it waits at most.
            let (over, own) = (AtomicBool::new(false), b.dir.join("own.sqlite3"));
            let (began, got, waited) = std::thread::scope(|s| {
                let other = s.spawn(|| {
                    let (db, mut most) = (hs::open(&own).unwrap(), Duration::ZERO);
                    while !over.load(Ordering::Relaxed) {
                        let since = Instant::now();
                        hs::set_meta(&db, "other", &format!("{since:?}")).unwrap();
                        most = most.max(since.elapsed());
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    most
                });
                let began = Instant::now();
                let got = b.import(&path).unwrap().1;
                let took = began.elapsed();
                over.store(true, Ordering::Relaxed);
                (took, got, other.join().unwrap())
            });
            println!("another writer waited {} ms at most", waited.as_millis());
            println!("{source:?}, {} MB: read in {} ms; {turn} imported in {} ms, {} visits, {} people, {} rows", got.bytes >> 20, read.as_millis(), began.as_millis(), got.visits, got.people, got.rows);
        }
    }
}
