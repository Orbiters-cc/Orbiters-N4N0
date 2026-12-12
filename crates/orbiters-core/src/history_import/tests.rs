//! Home's import on synthetic recorders built here (never a real folder, account or network).

use super::*;
use std::sync::atomic::AtomicBool;

const ME: &str = "usr_00000000-1214-4a00-8000-00000000000f";
const KIRA: &str = "usr_00000000-1214-4a00-8000-00000000000a";
const MOTH: &str = "usr_00000000-1214-4a00-8000-00000000000b";
const W1: &str = "wrld_00000000-1214-4a00-8000-000000000001";
const W2: &str = "wrld_00000000-1214-4a00-8000-000000000002";
const AV: &str = "avtr_00000000-1214-4a00-8000-000000000001";

fn iso(at: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap()
}

/// A VRCX database of `ME` with `days` days of two friends coming and going, the owner's visits, people met, a video,
/// an avatar and a favourite world; `extra_visits` more visits to make it long.
fn vrcx_db(path: &Path, days: i64, extra_visits: i64) {
    let p = vrchat_accounts::vrcx_table_prefix(ME);
    let db = Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE {p}_feed_online_offline (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
         CREATE TABLE {p}_feed_gps (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT, previous_location TEXT, time INTEGER, group_name TEXT);
         CREATE TABLE {p}_feed_status (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT);
         CREATE TABLE {p}_feed_avatar (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT);
         CREATE TABLE {p}_feed_bio (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT);
         CREATE TABLE {p}_avatar_history (avatar_id TEXT PRIMARY KEY, created_at TEXT, time INTEGER);
         CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT);
         CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);
         CREATE TABLE gamelog_video_play (id INTEGER PRIMARY KEY, created_at TEXT, video_url TEXT, video_name TEXT, video_id TEXT, location TEXT, display_name TEXT, user_id TEXT);
         CREATE TABLE favorite_world (id INTEGER PRIMARY KEY, created_at TEXT, world_id TEXT, group_name TEXT);
         CREATE TABLE cache_world (id TEXT PRIMARY KEY, name TEXT);
         CREATE TABLE cache_avatar (id TEXT PRIMARY KEY, name TEXT, author_id TEXT, author_name TEXT, description TEXT, thumbnail_image_url TEXT, image_url TEXT, release_status TEXT, created_at TEXT, updated_at TEXT);
         INSERT INTO cache_world VALUES ('{W1}', 'Midnight Rooftop');
         INSERT INTO favorite_world (created_at, world_id, group_name) VALUES ('2026-01-01T00:00:00Z', '{W1}', 'worlds1');
         INSERT INTO cache_avatar VALUES ('{AV}', 'Wool Wizard', 'usr_00000000-1214-4a00-8000-0000000000aa', 'Maker', '', '', '', 'public', '2025-01-01T00:00:00Z', '2025-02-01T00:00:00Z');
         INSERT INTO {p}_avatar_history VALUES ('{AV}', '2026-11-01T20:00:00Z', 3600000);"
    ))
    .unwrap();
    let start = 1_780_000_000;
    let mut q = db.prepare(&format!("INSERT INTO {p}_feed_online_offline (created_at, user_id, display_name, type, time) VALUES (?1, ?2, 'x', ?3, ?4)")).unwrap();
    let mut g = db.prepare(&format!("INSERT INTO {p}_feed_gps (created_at, user_id, display_name, location, world_name) VALUES (?1, ?2, 'x', ?3, 'Moon Garden')")).unwrap();
    for d in 0..days {
        for (i, who) in [KIRA, MOTH].iter().enumerate() {
            let on = start + d * 86_400 + i as i64 * 3_600;
            q.execute(params![iso(on), who, "Online", 0]).unwrap();
            g.execute(params![iso(on + 60), who, format!("{W2}:{d}~region(eu)")]).unwrap();
            q.execute(params![iso(on + 7_200), who, "Offline", 7_200_000]).unwrap();
        }
    }
    let mut l = db.prepare("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time) VALUES (?1, ?2, ?3, ?4, ?5)").unwrap();
    let mut j = db.prepare("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, ?2, 'Kira', ?3, ?4, ?5)").unwrap();
    for v in 0..(days + extra_visits) {
        let at = start + v * 3_000;
        let loc = format!("{W1}:{v}");
        l.execute(params![iso(at), loc, W1, "Midnight Rooftop", 2_400_000]).unwrap();
        j.execute(params![iso(at + 60), "OnPlayerJoined", loc, KIRA, 0]).unwrap();
        j.execute(params![iso(at + 1_260), "OnPlayerLeft", loc, KIRA, 1_200_000]).unwrap();
    }
    // Travelling between worlds: a location row with no world (not a visit), written last but a day before the others
    // (the tools' rows are not in time order).
    l.execute(params![iso(start - 86_400), "traveling", "", "", 0]).unwrap();
    db.execute("INSERT INTO gamelog_video_play (created_at, video_url, video_name, location) VALUES (?1, 'https://youtu.be/abc', 'Lofi set', ?2)", params![iso(start + 100), format!("{W1}:0")]).unwrap();
}

struct Fixture {
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-history-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    fn store(&self) -> Connection {
        hs::open(&self.dir.join("history.sqlite3")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn run(conn: &mut Connection, src: Source, path: &Path) -> Imported {
    import(conn, ME, src, path, 1_790_000_000, &AtomicBool::new(false), &mut |_, _| {}).unwrap()
}

fn sorted<T: std::fmt::Debug>(mut v: Vec<T>) -> Vec<String> {
    let mut out: Vec<String> = v.drain(..).map(|x| format!("{x:?}")).collect();
    out.sort();
    out
}

/// What a feature reads after the import is what it read from the recorder: the owner's history, a person's places,
/// the avatars worn, and the activity heatmap's intervals.
#[test]
fn after_an_import_every_feature_reads_from_the_store_what_it_read_from_the_recorder() {
    let fx = Fixture::new("parity");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 40, 0);
    let mut conn = fx.store();
    let done = run(&mut conn, Source::Vrcx, &path);
    assert_eq!((done.people, done.visits), (2, 40));
    let db = vrchat_accounts::open_in_place(&path).unwrap();
    let prefix = vrchat_accounts::vrcx_table_prefix(ME);
    for since in [0, 1_780_500_000] {
        let live = mh::vrcx_for(&db, mh::Source::Vrcx, Some(ME), Some(&prefix), since);
        let stored = part(&conn, Source::Vrcx, since);
        assert_eq!(sorted(live.stays), sorted(stored.stays), "stays since {since}");
        assert_eq!(sorted(live.met), sorted(stored.met), "met since {since}");
        assert_eq!(sorted(live.watched), sorted(stored.watched));
        assert_eq!(sorted(live.worn), sorted(stored.worn));
        assert_eq!(sorted(live.favorites), sorted(stored.favorites));
    }
    for person in [KIRA, MOTH] {
        for most in [5, 200] {
            let live = social::vrcx_history_for(&db, Some(ME), &prefix, person, most, social::Seen::Vrcx);
            assert_eq!(sorted(live), sorted(places(&conn, Source::Vrcx, person, most)), "{person} newest {most}");
        }
    }
    let live: Vec<(i64, PublicAvatar)> = crate::avatar_history::vrcx_all(&db, ME, "VRCX");
    assert_eq!(live, avatars_worn(&conn, Source::Vrcx));
    let mut reader = hs::Reader::open(conn.path().map(Path::new).unwrap(), ME).unwrap();
    let raw = reader.raw(KIRA, 1_790_000_000).unwrap();
    let ext = ph::derive_vrcx_all(&db, Some(ME), &prefix, 1_790_000_000);
    assert_eq!(raw.friend_sessions, ext.person(KIRA, 1_790_000_000).0);
}

/// VRCX-0 continues VRCX's database: the same rows from both are kept once, with both recorders' bits; importing again
/// writes nothing new.
#[test]
fn two_recorders_of_the_same_rows_keep_them_once_and_a_second_import_changes_nothing() {
    let fx = Fixture::new("twice");
    let a = fx.dir.join("VRCX.sqlite3");
    let b = fx.dir.join("VRCX-0.sqlite3");
    vrcx_db(&a, 30, 0);
    vrcx_db(&b, 30, 0);
    let mut conn = fx.store();
    run(&mut conn, Source::Vrcx, &a);
    let count = |c: &Connection, t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
    let tables = ["stays", "met", "watched", "worn", "favorites", "places", "sessions"];
    let once: Vec<i64> = tables.iter().map(|t| count(&conn, t)).collect();
    run(&mut conn, Source::Vrcx0, &b);
    run(&mut conn, Source::Vrcx, &a);
    let after: Vec<i64> = tables.iter().map(|t| count(&conn, t)).collect();
    // Sessions are kept per recorder (the heatmap knows which saw what); the rest once.
    assert_eq!(&after[..6], &once[..6]);
    assert_eq!(after[6], once[6] * 2);
    let both = bit(Source::Vrcx) | bit(Source::Vrcx0);
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM stays WHERE source_mask != ?1", [both], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert!(imported(&conn, Source::Vrcx0).is_some());
}

/// Stopped after its first transaction, an import goes on from there; the result is the whole import's.
#[test]
fn a_stopped_import_goes_on_where_it_was() {
    let fx = Fixture::new("resume");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 10, 3_000);
    let mut conn = fx.store();
    let stop = AtomicBool::new(false);
    let mut seen = Vec::new();
    let got = import(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000, &stop, &mut |done, total| {
        seen.push((done, total));
        if seen.len() == 2 {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(got, Err(Failed::Stopped));
    assert!(imported(&conn, Source::Vrcx).is_none(), "not said done");
    assert!(unfinished(&conn, Source::Vrcx), "goes on by itself at the next start");
    assert!(!unfinished(&conn, Source::Vrcnext));
    let first = seen[1].0;
    assert_eq!(first, BATCH as u64 + 1);
    let mut resumed = Vec::new();
    import(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000, &AtomicBool::new(false), &mut |d, _| resumed.push(d)).unwrap();
    assert_eq!(resumed[0], first, "went on from the first transaction");
    assert!(!unfinished(&conn, Source::Vrcx), "finished");
    let whole = Fixture::new("resume-whole");
    let mut fresh = whole.store();
    run(&mut fresh, Source::Vrcx, &path);
    for t in ["stays", "met", "places"] {
        let n = |c: &Connection| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(n(&conn), n(&fresh), "{t}");
    }
}

/// The card's numbers come from counts and the first and last rows; offered again only once the database grew a quarter.
#[test]
fn the_card_says_what_the_database_holds_and_comes_back_only_when_it_grew_notably() {
    let fx = Fixture::new("preview");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 20, 0);
    let p = preview(Source::Vrcx, &path, ME).unwrap();
    assert_eq!(p.people, 2);
    assert_eq!(p.first_at, 1_780_000_000 - 86_400, "the earliest time, not the first row");
    assert!(p.last_at >= 1_780_000_000 + 19 * 86_400);
    assert_eq!(p.rows, 20 * 4 + 20 * 2 + (20 + 1) + 20 * 2);
    let mut conn = fx.store();
    assert!(to_offer(&conn, Source::Vrcx, p.bytes));
    let done = run(&mut conn, Source::Vrcx, &path);
    assert_eq!(p.visits, done.visits, "the card's visits are the import's");
    assert!(!to_offer(&conn, Source::Vrcx, done.bytes));
    assert!(!to_offer(&conn, Source::Vrcx, done.bytes * 5 / 4));
    assert!(to_offer(&conn, Source::Vrcx, done.bytes * 13 / 10));
}

/// A store as an earlier nightly left it: `schema` run on a new file with nightly.53's opening steps (8 KB pages, WAL,
/// version 1), then a friend's session from the live list.
fn old_store(path: &Path, schema: &str) {
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA page_size = 8192; PRAGMA journal_mode = WAL;").unwrap();
    db.execute_batch(schema).unwrap();
    db.execute_batch("PRAGMA user_version = 1;").unwrap();
    db.execute("INSERT INTO users (vrc_id) VALUES (?1)", [KIRA]).unwrap();
    db.execute("INSERT INTO sessions (user_idx, source, start_at, end_at) VALUES (1, 0, 1770000000, 1770003600)", []).unwrap();
    db.execute("INSERT INTO meta (key, val) VALUES ('legacy_taken', '1')", []).unwrap();
}

fn tables(conn: &Connection) -> Vec<String> {
    let mut q = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'search_%' ORDER BY name").unwrap();
    q.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
}

/// A store made by nightly.53 (its schema, kept in schema-nightly53.sql) or by nightly.54 (both said version 1) is
/// brought to today's schema when opened: its sessions stay, nightly.53's four unused tables go, and an import works.
#[test]
fn a_store_of_either_earlier_nightly_is_migrated_and_takes_an_import() {
    let current = Fixture::new("migrate-now");
    let wanted = tables(&current.store());
    for (name, schema) in [("n53", include_str!("../history_store/schema-nightly53.sql")), ("n54", hs::SCHEMA)] {
        let fx = Fixture::new(&format!("migrate-{name}"));
        let store = fx.dir.join("history.sqlite3");
        old_store(&store, schema);
        let mut conn = hs::open(&store).unwrap();
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 2, "{name}");
        assert_eq!(tables(&conn), wanted, "{name}: today's tables, no more, no fewer");
        let kept: (i64, i64) = conn.query_row("SELECT start_at, end_at FROM sessions", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(kept, (1_770_000_000, 1_770_003_600), "{name}: the session stays");
        assert_eq!(hs::meta(&conn, "legacy_taken").as_deref(), Some("1"), "{name}");
        let path = fx.dir.join("VRCX.sqlite3");
        vrcx_db(&path, 5, 0);
        let done = run(&mut conn, Source::Vrcx, &path);
        assert_eq!((done.people, done.visits), (2, 5), "{name}");
        drop(conn);
        // Opened again: nothing to migrate, nothing lost.
        let again = hs::open(&store).unwrap();
        assert_eq!(again.query_row("SELECT COUNT(*) FROM stays", [], |r| r.get::<_, i64>(0)).unwrap(), 5, "{name}");
    }
}

/// A database a table of which cannot be read whole (here its visits lost their length column) is not imported: nothing
/// is said done, so the card stays and the recorder is still read where it is.
#[test]
fn a_database_read_in_part_is_not_imported() {
    let fx = Fixture::new("partial");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 5, 0);
    Connection::open(&path).unwrap().execute_batch("ALTER TABLE gamelog_location RENAME COLUMN time TO took;").unwrap();
    let mut conn = fx.store();
    let got = import(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000, &AtomicBool::new(false), &mut |_, _| {});
    assert!(matches!(got, Err(Failed::Unreadable(_))), "{got:?}");
    assert!(imported(&conn, Source::Vrcx).is_none());
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM stays", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}
