//! A file of each tool made with the tables its own source makes (docs/other-tools-databases.md says where), read in as one a person picks.
//! VRChat Albums has no licence: its tables are written here from what its columns are. Nothing here is near a real folder.

use super::*;
use crate::history_import::{self as hi, Failed, Imported};
use crate::history_store as hs;
use crate::my_history as mh;
use std::sync::atomic::AtomicU32;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
const ELSE: &str = "usr_00000000-0000-4000-8000-0000000000ee";
const W: &str = "wrld_00000000-0000-4000-8000-00000000000a";
const V: &str = "wrld_00000000-0000-4000-8000-00000000000b";
/// 2026-12-23T12:00:00Z.
const T: i64 = 1_798_027_200;
const NOW: i64 = T + 86_400;
const MIN: i64 = 60;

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

    fn import_at(&mut self, path: &Path, offset: &dyn Fn(i64) -> i32) -> Result<(Source, Imported), Failed> {
        let file = self.picked(path);
        hi::import_foreign(&mut self.store, ME, hi::Where::Picked(&file), NOW, &AtomicBool::new(false), offset, &mut |_, _| {})
    }

    /// The import of a file that is ended after its first rows, as by a quit.
    fn cut_short(&mut self, path: &Path) {
        let (file, stop) = (self.picked(path), AtomicBool::new(false));
        let got = hi::import_foreign(&mut self.store, ME, hi::Where::Picked(&file), NOW, &stop, &utc, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert_eq!(got.unwrap_err(), Failed::Stopped);
    }

    fn picked(&self, path: &Path) -> hi::Picked {
        hi::Picked { path: path.into(), mine: self.mine, again: false }
    }

    fn refused(&mut self, path: &Path) -> No {
        match self.import(path) {
            Err(Failed::Refused(no)) => {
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

/// What a file is made into, for the tests that look at that itself.
fn open(path: &Path, account: &str, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32) -> Result<Taken, No> {
    read(Of { path, account, mine: true, now, offset }, stop, Ok)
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
    for (name, sql) in [("export.sqlite", [VRCM_EXPORT, export.as_str()]), ("vrcm.db", [VRCM, own.as_str()])] {
        let path = b.file(name, &sql);
        assert_eq!(b.import(&path).unwrap().0, Source::Vrcm, "{name}");
        // The second of the two files tells the same: no entry more.
        assert_eq!(b.stays(), Vec::<String>::new(), "{name}: it keeps none of the person's visits, and none are made up");
        assert_eq!(b.met(), ["5 | 01 | 300 | 600 | Ann"], "{name}");
        assert_eq!(b.places(), [format!("5 | 01 | 300 | 0 | W:{PLACE} | Bar"), format!("5 | 01 | 300 | 1 | W:{PLACE} | ")], "{name}");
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
    let more = format!("UPDATE WorldVisits SET LeftAt = '{}' WHERE Id = 2; INSERT INTO WorldVisits VALUES (4, '{W}', 'Bar', '{W}:9', '{}', '{}', 0); INSERT INTO PlayerSessions (WorldVisitId, DisplayName, UserId, JoinedAt) VALUES (4, 'Me', '{ME}', '{1}');", clock(T + 41 * MIN), clock(T + 50 * MIN), clock(T + 60 * MIN));
    let later = b.file("b.db", &[TIMELINE, &timeline_rows(), &more]);
    b.import(&later).unwrap();
    let now = b.stays();
    assert_eq!(now, [format!("8 | 0 | 1799 | Bar | W | {PLACE}"), "8 | 1860 | 600 | Hill | V | 8".into(), "8 | 3000 | 600 | Bar | W | 9".into()]);
    let was = b.everything();
    // The older file knows less, and takes nothing away.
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
    let place = |wall: &mut Wall, s: &str| iso(wall.placed(at(s), None))[..16].to_string();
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
        let got = wall.placed((utc + i64::from(berlin(utc))) * 1000, None);
        assert_eq!(got, utc * 1000);
        assert!(got > last);
        last = got;
    }
    // What says its zone is not placed.
    assert_eq!(wall.read("2026-10-25 02:20:00.250 +02:00", None), Some(at("2026-10-25 00:20:00") + 250));
    assert_eq!(wall.read("2026-10-25T02:20:00Z", None), Some(at("2026-10-25 02:20:00")));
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
    let feed = format!("INSERT INTO {{u}}_feed_bio (created_at, user_id) VALUES ('{}', '{}');", iso(T * 1000), who(1));
    let path = b.file("two", &[VRCM_EXPORT, &feed, &format!("INSERT INTO vrcm_statistics VALUES ('{ME}', 1, ''), ('{ELSE}', 1, ''); INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id) VALUES {row}")]);
    b.import(&path).unwrap();
    assert_eq!(b.places().len(), 0);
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
    let p = b.file("view2", &[&sql, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{}', 'Ann', {T})", who(1))]);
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
    let made = Bench::new();
    let files = [
        made.file("t", &[TIMELINE, &timeline_rows()]),
        made.file("a", &[ALBUMS, &albums_rows(ME)]),
        made.file("p", &[PHOTON, &photon_rows()]),
        made.file("v", &[VRCAA, &format!("INSERT INTO feed (type, friendId, friendName, feedTimestamp) VALUES (0, '{0}', 'Ann', {T}), (1, '{0}', 'Ann', {T} + 600)", who(1))]),
        made.file("x", &[ACTIVITY_TOOLS, &format!("INSERT INTO ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '{}', '{W}:1', 'Bar')", clock(T))]),
        made.file("m", &[VRCM, &format!("INSERT INTO friend_activity_events (ownerUserId, friendUserId, displayName, profileImageUrl, type, occurredAtMillis) VALUES ('{ME}', '{}', 'Ann', '', 'Online', {T}000)", who(1))]),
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
            match open(&at, ME, NOW, &AtomicBool::new(false), &utc) {
                Ok(taken) => {
                    read += 1;
                    let odd: i64 = taken.db.query_row(&format!("SELECT (SELECT count(*) FROM gamelog_location WHERE world_id NOT GLOB 'wrld_*' OR created_at NOT GLOB '20??-*') + (SELECT count(*) FROM gamelog_join_leave WHERE length(user_id) <> 40)"), [], |r| r.get(0)).unwrap();
                    assert_eq!(odd, 0);
                }
                Err(no) => {
                    assert_ne!(no, No::Stopped);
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
    let file = b.picked(&path);
    let got = hi::import_foreign(&mut b.store, ME, hi::Where::Picked(&file), NOW, &AtomicBool::new(true), &utc, &mut |_, _| {});
    assert_eq!(got.unwrap_err(), Failed::Stopped);
    assert_eq!(b.stays().len(), 0);
    b.import(&path).unwrap();
    assert_eq!(b.stays().len(), 2);
}

#[test]
fn they_are_found_where_they_keep_their_files() {
    let b = Bench::new();
    let (config, local) = (b.dir.join("config"), b.dir.join("local"));
    assert_eq!(found_in(Some(&config), Some(&local)), []);
    let vrcm = if cfg!(any(windows, target_os = "macos")) { "VRCM" } else { "vrcm" };
    for (root, folder, file) in [(&config, vrcm, "vrcm.db"), (&config, "VRCTimeline", "vrchat_activity.db"), (&config, "VRChatAlbums", "db.sqlite"), (&local, "vrc-photon", "library.db")] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join(file), b"x").unwrap();
    }
    assert_eq!(found_in(Some(&config), Some(&local)).into_iter().map(|(s, _)| s).collect::<Vec<_>>(), [Source::Vrcm, Source::Timeline, Source::Albums, Source::PhotoN]);
    assert_eq!(found_in(None, None), []);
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
    let mut seen = false;
    let file = b.picked(&folder.join("t.db"));
    let got = hi::import_foreign(&mut b.store, ME, hi::Where::Picked(&file), NOW, &AtomicBool::new(false), &utc, &mut |_, _| seen |= folder.join("t.db-shm").exists());
    got.unwrap();
    assert_eq!(b.stays().len(), 2, "what is in the log only");
    assert_eq!(there(), was);
    assert!(!seen);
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

/// Asked to stop, nothing more is read, whatever the file is.
#[test]
fn a_read_that_is_to_stop_does_nothing_more() {
    let b = Bench::new();
    let path = b.file("unknown", &["CREATE TABLE notes (text TEXT)"]);
    assert_eq!(open(&path, ME, NOW, &AtomicBool::new(true), &utc).err(), Some(No::Stopped));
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
    // Another account's visit in it: then that they say so does not do.
    let mut b = Bench::new();
    b.mine = true;
    let path = b.file("others", &[TIMELINE, &nobody, &timeline_rows().replace(ME, ELSE)]);
    assert_eq!(b.refused(&path), No::OtherAccount);
}

/// The times somebody was in a visit, from their comings and goings.
#[test]
fn the_times_of_ones_own() {
    let span = |from, to, by| Span { from, to, by };
    // The whole visit; from the middle to its end; longer than it.
    assert_eq!(spans(100, Some(200), &[(100, Some(200))]), [span(100, Some(200), Some(200))]);
    assert_eq!(spans(100, Some(200), &[(150, None)]), [span(150, Some(200), Some(200))]);
    assert_eq!(spans(100, Some(200), &[(50, Some(300))]), [span(100, Some(200), Some(200))]);
    // Twice, the first time without a word of leaving: gone before the second, when is not known.
    assert_eq!(spans(100, Some(200), &[(110, None), (150, Some(170))]), [span(110, None, Some(150)), span(150, Some(170), Some(170))]);
    // The two overlap: one.
    assert_eq!(spans(100, Some(200), &[(110, Some(160)), (150, Some(170))]), [span(110, Some(170), Some(170))]);
    // A visit without an end, and a coming after the end.
    assert_eq!(spans(100, None, &[(110, None)]), [span(110, None, None)]);
    assert_eq!(spans(100, Some(200), &[(200, None)]), []);
}

/// The time allowed, and a quit, end whatever is under way: a statement of SQLite's without end, and work of our own between two of them.
#[test]
fn a_read_ends_with_its_time_and_with_the_app() {
    let endless = |watch: &Watch| {
        let db = Connection::open_in_memory().unwrap();
        watch.over(&db);
        db.query_row("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT max(i) FROM n", [], |r| r.get::<_, i64>(0)).map_err(|e| no(&e))
    };
    let ours = |watch: &Watch| -> Result<i64, No> {
        loop {
            watch.goes_on()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let (never, short) = (AtomicBool::new(false), Duration::from_millis(100));
    assert_eq!(watched(&never, short, endless), Err(No::TooMuch));
    assert_eq!(watched(&never, short, ours), Err(No::TooMuch));
    // What was done when the time was over is not used either.
    assert_eq!(watched(&never, short, |_| { std::thread::sleep(short * 2); Ok(1) }), Err(No::TooMuch));
    for turn in 0..2 {
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(short);
                stop.store(true, Ordering::Relaxed);
            });
            let got = if turn == 0 { watched(&stop, PATIENCE, endless) } else { watched(&stop, PATIENCE, ours) };
            assert_eq!(got, Err(No::Stopped));
        });
    }
    // And there is an end to how much is taken.
    let got = watched(&never, PATIENCE, |watch| {
        let mut out = Out::new(ME, NOW * 1000, watch).unwrap();
        out.goes_on()?;
        out.letters = MOST_TEXT + 1;
        assert_eq!(out.goes_on(), Err(No::TooMuch));
        (out.letters, out.kept) = (0, MOST_ROWS + 1);
        out.goes_on()
    });
    assert_eq!(got, Err(No::TooMuch));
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

/// Whichever step the drive runs full in, all the space that a read of the file needs is said, not what that step wanted.
#[test]
fn the_space_wanted_is_said_in_full() {
    let b = Bench::new();
    let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
    let all = 3 * std::fs::metadata(&path).unwrap().len() + (1 << 30);
    let got = read(Of { path: &path, account: ME, mine: false, now: NOW, offset: &utc }, &AtomicBool::new(false), |_| Err::<(), _>(No::Space(1)));
    assert_eq!(got, Err(No::Space(all)));
}

/// An import cut short goes on with the same content only: with another in its place it says so, once and until a file is picked.
#[test]
fn an_import_cut_short_is_bound_to_its_file() {
    let mut b = Bench::new();
    let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
    let again = |b: &mut Bench, file: &hi::Picked| hi::import_foreign(&mut b.store, ME, hi::Where::Picked(file), NOW, &AtomicBool::new(false), &utc, &mut |_, _| {});
    b.cut_short(&path);
    let (files, gone) = hi::interrupted(&b.store);
    assert_eq!((files.len(), files[0].path.as_path(), files[0].again, gone), (1, path.as_path(), true, false));
    // The tool's own database has nothing to go on with, whatever else is imported from it.
    assert!(!hi::unfinished(&b.store, Source::Timeline));
    again(&mut b, &files[0]).unwrap();
    assert_eq!((b.stays().len(), hi::interrupted(&b.store)), (2, (vec![], false)));
    // Now with another in its place: another tool's, and the same tool's with other content.
    for other in [[PHOTON.to_string(), photon_rows()], [TIMELINE.to_string(), timeline_rows().replace("A song", "Another")]] {
        let mut b = Bench::new();
        let path = b.file("t.db", &[TIMELINE, &timeline_rows()]);
        b.cut_short(&path);
        let (was, files) = (b.everything(), hi::interrupted(&b.store).0);
        b.file("t.db", &[&other[0], &other[1]]);
        assert_eq!(again(&mut b, &files[0]).unwrap_err(), Failed::Refused(No::Gone));
        assert_eq!((b.everything(), hi::interrupted(&b.store)), (was, (vec![], true)), "nothing of the other file came in");
        // Picked by the person, it is what they want.
        b.import(&path).unwrap();
        assert_eq!(hi::interrupted(&b.store), (vec![], false));
    }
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
        let taken = open(&path, ME, NOW, &AtomicBool::new(false), &crate::presence_history::local_offsets(NOW)).unwrap();
        let read = began.elapsed();
        let source = taken.source;
        drop(taken);
        for turn in ["first", "again"] {
            let began = Instant::now();
            let got = b.import(&path).unwrap().1;
            println!("{source:?}, {} MB: read in {} ms; {turn} imported in {} ms, {} visits, {} people, {} rows", got.bytes >> 20, read.as_millis(), began.elapsed().as_millis(), got.visits, got.people, got.rows);
        }
    }
}
