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
    // All rows at once: each on its own waited for the disk, minutes for the longer ones.
    db.execute_batch("BEGIN").unwrap();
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
    db.execute_batch("COMMIT").unwrap();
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

/// VRCX-0 continues VRCX's database: each keeps its own record of the same rows (a later read of one corrects only its
/// own), every answer shows them once, and importing again writes nothing new.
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
    let shown_once = shown(&conn);
    run(&mut conn, Source::Vrcx0, &b);
    run(&mut conn, Source::Vrcx, &a);
    let after: Vec<i64> = tables.iter().map(|t| count(&conn, t)).collect();
    let twice: Vec<i64> = once.iter().map(|n| n * 2).collect();
    assert_eq!(after, twice, "one record of each recorder, none more after importing again");
    assert_eq!(shown(&conn), shown_once, "shown once");
    assert!(imported(&conn, Source::Vrcx0).is_some());
}

/// What every answer shows of the store: the owner's history merged by the near-duplicate rule, as counts and sums.
fn shown(conn: &Connection) -> (usize, usize, usize, usize, i64, i64) {
    let parts: Vec<_> = Source::ALL.iter().map(|s| (mh_source(*s), part(conn, *s, 0))).collect();
    let h = mh::merge(parts);
    let met: i64 = mh::top_people(&h, 0, 1000).iter().map(|p| p.seconds).sum();
    (h.stays.len(), h.met.len(), h.watched.len(), h.worn.len(), mh::play_time(&h, 0).0, met)
}

/// A VRCNext database of the same evenings as [`vrcx_db`] (its clock a second or two behind VRCX's): each visit's join with
/// its instance and leave, the person met, the video; and the first visit's join written again every 10 s for 10
/// minutes, as VRCNext did on one day of a real database.
fn vrcnext_db(path: &Path, days: i64, extra_visits: i64) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE friend_events (id INTEGER PRIMARY KEY, type TEXT, timestamp TEXT, friend_id TEXT, friend_name TEXT, world_id TEXT, world_name TEXT, location TEXT);
         CREATE TABLE events (id TEXT PRIMARY KEY, type TEXT, timestamp TEXT, world_id TEXT, world_name TEXT, location TEXT, message TEXT, left_at TEXT);
         CREATE TABLE event_players (event_id TEXT, user_id TEXT, display_name TEXT, image TEXT, joined_at TEXT, left_at TEXT);
         CREATE TABLE local_fav_items (id TEXT, group_name TEXT, kind TEXT, entity_id TEXT, name TEXT);",
    )
    .unwrap();
    db.execute_batch("BEGIN").unwrap();
    let start = 1_780_000_000;
    let mut f = db.prepare("INSERT INTO friend_events (type, timestamp, friend_id, friend_name) VALUES (?1, ?2, ?3, 'x')").unwrap();
    for d in 0..days {
        for (i, who) in [KIRA, MOTH].iter().enumerate() {
            let on = start + d * 86_400 + i as i64 * 3_600 + 1;
            f.execute(params!["friend_online", iso(on), who]).unwrap();
            f.execute(params!["friend_offline", iso(on + 7_200), who]).unwrap();
        }
    }
    let mut e = db.prepare("INSERT INTO events (id, type, timestamp, world_id, world_name, location, left_at) VALUES (?1, 'instance_join', ?2, ?3, 'Midnight Rooftop', ?4, ?5)").unwrap();
    let mut p = db.prepare("INSERT INTO event_players VALUES (?1, ?2, 'Kira', '', ?3, ?4)").unwrap();
    for v in 0..(days + extra_visits) {
        let at = start + v * 3_000 + 1;
        let id = format!("e{v}");
        e.execute(params![id, iso(at), W1, format!("{W1}:{v}"), iso(at + 2_400)]).unwrap();
        p.execute(params![id, KIRA, iso(at + 59), iso(at + 1_259)]).unwrap();
    }
    for k in 1..=60 {
        let at = start + 1 + k * 10;
        e.execute(params![format!("again{k}"), iso(at), W1, format!("{W1}:0"), iso(at + 3)]).unwrap();
    }
    db.execute("INSERT INTO events (id, type, timestamp, world_name, message) VALUES ('v1', 'video_url', ?1, 'Midnight Rooftop', 'https://youtu.be/abc')", params![iso(start + 101)]).unwrap();
    db.execute_batch("COMMIT").unwrap();
}

/// The owner's question (2026-12-12): importing VRCX, VRCX-0 and VRCNext, in any of the six orders, and each one again,
/// makes the same store, loses no record of any of them, and shows each visit, meeting and video once.
#[test]
fn the_three_imported_in_any_order_and_again_make_one_store_without_duplicates() {
    let fx = Fixture::new("orders");
    let (vx, v0, vn) = (fx.dir.join("VRCX.sqlite3"), fx.dir.join("VRCX-0.sqlite3"), fx.dir.join("VRCNData.db"));
    vrcx_db(&vx, 12, 3);
    vrcx_db(&v0, 12, 3);
    vrcnext_db(&vn, 12, 3);
    let path = |s: Source| match s {
        Source::Vrcx => vx.clone(),
        Source::Vrcx0 => v0.clone(),
        _ => vn.clone(),
    };
    let dump = |c: &Connection| -> Vec<String> {
        let mut out = Vec::new();
        for t in ["stays", "met", "watched", "worn", "favorites", "places", "sessions", "members", "unknown", "observed"] {
            // Row numbers of people depend on who came first: compared by their ids.
            let cols: Vec<String> = c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')")).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
            let cols: Vec<String> = cols.into_iter().map(|n| if n == "user_idx" { "(SELECT vrc_id FROM users WHERE id = user_idx)".to_string() } else { n }).collect();
            let mut q = c.prepare(&format!("SELECT {} FROM {t}", cols.join(", "))).unwrap();
            let n = q.column_count();
            let mut rows: Vec<String> = q
                .query_map([], |r| Ok((0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|")))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.sort();
            out.push(format!("{t}: {}", rows.join(";")));
        }
        out
    };
    let tools = [Source::Vrcx, Source::Vrcx0, Source::Vrcnext];
    let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let mut first: Option<(Vec<String>, (usize, usize, usize, usize, i64, i64))> = None;
    for (n, o) in orders.iter().enumerate() {
        let store = Fixture::new(&format!("orders-{n}"));
        let mut conn = store.store();
        for i in o {
            run(&mut conn, tools[*i], &path(tools[*i]));
        }
        // And each again.
        for i in o {
            run(&mut conn, tools[*i], &path(tools[*i]));
        }
        let got = (dump(&conn), shown(&conn));
        // Shown once: 15 visits (the join VRCNext wrote 60 more times is the first visit), 15 meetings of 20 minutes,
        // one video, one avatar; each visit from VRCX's join to VRCNext's leave a second later (their union).
        assert_eq!(got.1, (15, 15, 1, 1, 15 * 2_401, 15 * 1_200), "order {o:?}");
        match &first {
            None => first = Some(got),
            Some(f) => assert!(f.0 == got.0, "order {o:?}: not the same store"),
        }
    }
    // Nothing of any recorder lost: each one's own rows are what it holds.
    let store = Fixture::new("orders-alone");
    let mut conn = store.store();
    run(&mut conn, Source::Vrcnext, &vn);
    let stays = conn.query_row("SELECT COUNT(*) FROM stays WHERE source = ?1", [Source::Vrcnext as i64], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(stays, 15 + 60, "every record VRCNext has is kept");
}

/// A stay a recorder had not finished (no length yet) imported, then the database grown and imported again: one record of
/// it, with its length (Astra #11; version 2 kept both, its key held the length).
#[test]
fn a_stay_imported_before_its_length_was_known_is_one_stay_after_the_next_import() {
    let fx = Fixture::new("length-later");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 3, 0);
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE gamelog_location SET time = 0 WHERE id = (SELECT max(id) FROM gamelog_location WHERE world_id != '')", []).unwrap();
    let mut conn = fx.store();
    run(&mut conn, Source::Vrcx, &path);
    db.execute("UPDATE gamelog_location SET time = 1800000 WHERE time = 0 AND world_id != ''", []).unwrap();
    run(&mut conn, Source::Vrcx, &path);
    let rows: Vec<(i64, i64)> = conn.prepare("SELECT start_at, seconds FROM stays ORDER BY start_at").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[2].1, 1_800, "the length known now");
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

/// A stopped import whose database changed meanwhile without changing size or row count (a time edited in place) starts
/// again instead of going on by position, so the changed row is not missed (Astra #4: the run was keyed by size and count).
#[test]
fn a_stopped_import_over_changed_rows_of_the_same_size_starts_again() {
    let fx = Fixture::new("resume-changed");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 10, 3_000);
    let mut conn = fx.store();
    let stop = AtomicBool::new(false);
    let mut calls = 0;
    let got = import(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000, &stop, &mut |_, _| {
        calls += 1;
        if calls == 2 {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(got, Err(Failed::Stopped));
    // The first visit, already written, moved by an hour: same text length, same file size, same count.
    let bytes = size_with_wal(&path);
    let db = Connection::open(&path).unwrap();
    let first: String = db.query_row("SELECT created_at FROM gamelog_location WHERE world_id != '' ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
    let moved = iso(crate::launcher_feed::seconds(&first).unwrap() + 3_600);
    assert_eq!(moved.len(), first.len());
    db.execute("UPDATE gamelog_location SET created_at = ?1 WHERE created_at = ?2", params![moved, first]).unwrap();
    drop(db);
    assert_eq!(size_with_wal(&path), bytes);
    run(&mut conn, Source::Vrcx, &path);
    let at = crate::launcher_feed::seconds(&moved).unwrap();
    let found = conn.query_row("SELECT COUNT(*) FROM stays WHERE start_at = ?1", [at], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(found, 1, "the moved visit is in the store");
}

/// An import stopped before its first rows were written (the app quit while reading) is still under way: it goes on by
/// itself at the next start, and the background pass leaves that recorder alone meanwhile (Astra #4, #5).
#[test]
fn an_import_stopped_before_its_first_rows_is_still_under_way() {
    let fx = Fixture::new("stopped-early");
    let path = fx.dir.join("VRCX.sqlite3");
    // (Stopped at the first progress said, before any row: a few rows are as good as thousands.)
    vrcx_db(&path, 10, 0);
    let mut conn = fx.store();
    let stop = AtomicBool::new(false);
    let got = import(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000, &stop, &mut |_, _| stop.store(true, Ordering::Relaxed));
    assert_eq!(got, Err(Failed::Stopped));
    assert!(unfinished(&conn, Source::Vrcx));
    let report = hs::mirror_one(&mut conn, ME, Source::Vrcx, &path, 1_790_000_000);
    assert_eq!(report.skipped, Some("imported"));
}

/// A background pass that read a recorder before its import finished never writes over the import (Astra #5: the pass
/// checked "imported" before reading, then replaced the import's sessions with its older read).
#[test]
fn a_background_pass_read_before_an_import_never_writes_over_it() {
    let fx = Fixture::new("late-pass");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 5, 0);
    let prefix = vrchat_accounts::vrcx_table_prefix(ME);
    // The pass reads first: five days.
    let early = ph::derive_vrcx_all(&vrchat_accounts::open_in_place(&path).unwrap(), Some(ME), &prefix, 1_790_000_000);
    // The database grows to ten days, and the import takes all of it.
    let more = fx.dir.join("more.sqlite3");
    vrcx_db(&more, 10, 0);
    let mut conn = fx.store();
    run(&mut conn, Source::Vrcx, &more);
    let sessions = |c: &Connection| c.query_row("SELECT COUNT(*) FROM sessions WHERE source = ?1", [Source::Vrcx as i64], |r| r.get::<_, i64>(0)).unwrap();
    let imported_rows = sessions(&conn);
    // Then the pass writes what it read.
    assert_eq!(hs::apply_external_unless_imported(&mut conn, ME, Source::Vrcx, &early, 1_790_000_000).unwrap(), None);
    assert_eq!(sessions(&conn), imported_rows, "the import's sessions stay");
}

/// A store a nightly of version 2 (nightly.54 to .64) made, with what its imports wrote, is repaired once when opened:
/// one row per recorder, every recorder's record kept, a stay a recorder had twice (read before and after its length was
/// known) once with its length, and each imported recorder read again by itself to fill in the instances.
#[test]
fn a_version_2_store_is_repaired_once_and_loses_nothing() {
    let fx = Fixture::new("repair");
    let store = fx.dir.join("history.sqlite3");
    {
        let db = Connection::open(&store).unwrap();
        db.execute_batch("PRAGMA page_size = 8192; PRAGMA journal_mode = WAL;").unwrap();
        db.execute_batch(include_str!("../history_store/schema-v2.sql")).unwrap();
        db.execute_batch("PRAGMA user_version = 2;").unwrap();
        db.execute("INSERT INTO users (vrc_id) VALUES (?1)", [KIRA]).unwrap();
        // VRCX and VRCX-0 (bits 2 and 4) had the same stay; VRCX had it once more before its length was known.
        db.execute_batch(&format!(
            "INSERT INTO stays VALUES ('{W1}', 1780000000, 2400, 'Midnight Rooftop', 6);
             INSERT INTO stays VALUES ('{W1}', 1780000000, -1, '', 2);
             INSERT INTO stays VALUES ('{W2}', 1780003000, 600, 'Moon Garden', 8);
             INSERT INTO met VALUES (1, 1780000060, 1200, 'Kira', 14);
             INSERT INTO watched VALUES (1780000100, 'https://youtu.be/abc', 'Lofi set', '', 6);
             INSERT INTO worn VALUES ('{AV}', 1780000000, 3600, 'Wool Wizard', 2);
             INSERT INTO favorites VALUES ('{W1}', 'worlds1', 'Midnight Rooftop', 2);
             INSERT INTO places VALUES (1, 1780000000, 0, '{W2}:1', 'Moon Garden', 10);
             INSERT INTO meta VALUES ('imported:vrcx', '{{}}');"
        ))
        .unwrap();
    }
    let conn = hs::open(&store).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), crate::history_store::VERSION);
    let rows = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(rows("SELECT COUNT(*) FROM stays"), 3, "VRCX's, VRCX-0's and VRCNext's");
    assert_eq!(rows("SELECT seconds FROM stays WHERE source = 1 AND world LIKE 'wrld_%0001'"), 2_400, "VRCX's twice: once, with its length");
    assert_eq!(rows("SELECT COUNT(*) FROM met"), 3);
    assert_eq!(rows("SELECT COUNT(*) FROM watched"), 2);
    assert_eq!(rows("SELECT COUNT(*) FROM worn") + rows("SELECT COUNT(*) FROM favorites"), 2);
    assert_eq!(rows("SELECT COUNT(*) FROM places"), 2);
    assert_eq!(rows("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%_v2'"), 0);
    assert_eq!(hs::meta(&conn, "repair_v3").as_deref(), Some("8 13 12"), "8 rows held 13 records; VRCX's stay read twice made one");
    assert!(unfinished(&conn, Source::Vrcx), "VRCX is read again by itself");
    assert!(!unfinished(&conn, Source::Vrcnext), "never imported: nothing to read again");
    // Shown: two visits, one meeting, one video.
    let h = mh::merge(Source::ALL.iter().map(|s| (mh_source(*s), part(&conn, *s, 0))).collect());
    assert_eq!((h.stays.len(), h.met.len(), h.watched.len()), (2, 1, 1));
    drop(conn);
    let again = hs::open(&store).unwrap();
    assert_eq!(again.query_row("SELECT COUNT(*) FROM stays", [], |r| r.get::<_, i64>(0)).unwrap(), 3, "repaired once");
}

/// Astra #12: an hour VRCX-0 measured with someone who has no row in the friends feed (met before becoming a friend) is
/// kept for them, as the per-person reader gives it; and a location row of travelling with a duration is not time in
/// VRChat for the owner.
#[test]
fn a_measured_hour_with_someone_off_the_feed_is_kept_and_travelling_is_not_play() {
    let fx = Fixture::new("met-only");
    let path = fx.dir.join("VRCX-0.sqlite3");
    let p = vrchat_accounts::vrcx_table_prefix(ME);
    let t = 1_780_003_600;
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners VALUES (1, '{ME}');
             CREATE TABLE {p}_feed_online_offline (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);"
        ))
        .unwrap();
        db.execute(&format!("INSERT INTO {p}_feed_online_offline (created_at, user_id, display_name, type, time) VALUES (?1, ?2, 'x', 'Online', 0)"), params![iso(t - 7_200), KIRA]).unwrap();
        db.execute(&format!("INSERT INTO {p}_feed_online_offline (created_at, user_id, display_name, type, time) VALUES (?1, ?2, 'x', 'Offline', 7200000)"), params![iso(t), KIRA]).unwrap();
        db.execute("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, owner_id) VALUES (?1, ?2, ?3, 'Rooftop', 3600000, 1)", params![iso(t - 3_600), format!("{W1}:1"), W1]).unwrap();
        db.execute("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, owner_id) VALUES (?1, 'traveling', '', '', 600000, 1)", params![iso(t + 86_400)]).unwrap();
        db.execute("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time, owner_id) VALUES (?1, 'OnPlayerLeft', 'Moth', ?2, ?3, 3600000, 1)", params![iso(t), format!("{W1}:1"), MOTH]).unwrap();
    }
    let mut conn = fx.store();
    run(&mut conn, Source::Vrcx0, &path);
    let mut reader = hs::Reader::open(conn.path().map(Path::new).unwrap(), ME).unwrap();
    let moth = reader.raw(MOTH, 1_790_000_000).unwrap();
    assert_eq!(moth.friend_sessions, vec![ph::Interval::new(t - 3_600, t)], "the hour together is Moth's");
    assert!(conn.query_row("SELECT COUNT(*) FROM members m JOIN users u ON u.id = m.user_idx WHERE u.vrc_id = ?1", [MOTH], |r| r.get::<_, i64>(0)).unwrap() == 0, "never made a member of the list");
    assert!(moth.owner_sessions.iter().all(|iv| iv.start < t + 86_400), "travelling is not time in VRChat: {:?}", moth.owner_sessions);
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

/// Batch 1214 review: the full-text table nothing wrote or read is gone from a version-3 store when it opens, and its rows
/// stay.
#[test]
fn a_version_3_store_loses_the_unused_search_table_and_keeps_its_rows() {
    let fx = Fixture::new("v3-search");
    let store = fx.dir.join("history.sqlite3");
    {
        let conn = hs::open(&store).unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE search USING fts5 (kind UNINDEXED, ref UNINDEXED, at UNINDEXED, title, body);
             PRAGMA user_version = 3;",
        )
        .unwrap();
        conn.execute("INSERT INTO stays (start_at, world, source, seconds, name) VALUES (1770000000, ?1, 1, 600, 'Midnight Rooftop')", [W1]).unwrap();
    }
    let conn = hs::open(&store).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), crate::history_store::VERSION);
    let left: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name LIKE 'search%'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0, "the table and its shadow tables are gone");
    let kept: i64 = conn.query_row("SELECT seconds FROM stays", [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 600);
}

/// A store made by nightly.53 (its schema, kept in schema-nightly53.sql) or by nightly.54 (both said version 1) is
/// brought to today's schema when opened: its sessions stay, nightly.53's four unused tables go, and an import works.
#[test]
fn a_store_of_either_earlier_nightly_is_migrated_and_takes_an_import() {
    let current = Fixture::new("migrate-now");
    let wanted = tables(&current.store());
    for (name, schema) in [("n53", include_str!("../history_store/schema-nightly53.sql")), ("n54", include_str!("../history_store/schema-v2.sql"))] {
        let fx = Fixture::new(&format!("migrate-{name}"));
        let store = fx.dir.join("history.sqlite3");
        old_store(&store, schema);
        let mut conn = hs::open(&store).unwrap();
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), crate::history_store::VERSION, "{name}");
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

/// 60509: VRCX's table of the avatars worn had no length at first (its `time` came with v2025.01.31). Such a database comes in whole;
/// how long an avatar was worn is not known then, and not made up.
#[test]
fn an_older_vrcx_s_database_comes_in_without_how_long_an_avatar_was_worn() {
    let fx = Fixture::new("older");
    let path = fx.dir.join("VRCX.sqlite3");
    vrcx_db(&path, 5, 0);
    let prefix = vrchat_accounts::vrcx_table_prefix(ME);
    Connection::open(&path).unwrap().execute_batch(&format!("ALTER TABLE {prefix}_avatar_history DROP COLUMN time;")).unwrap();
    let mut conn = fx.store();
    assert_eq!(run(&mut conn, Source::Vrcx, &path).visits, 5);
    let worn = part(&conn, Source::Vrcx, 0).worn;
    assert_eq!(worn.iter().map(|w| (w.avatar_id.as_str(), w.seconds)).collect::<Vec<_>>(), [(AV, None)]);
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

/// Batch 1215 (store version 5): a recorder's worn avatars by time, its avatars newest first and the memberships still
/// open are read from an index, not a scan of the whole table; the rows come back in the order they did (the worn ones
/// by avatar then time, the avatars by time then id), ties included.
#[test]
fn the_history_s_reads_by_recorder_use_their_indexes_in_the_same_order() {
    let fx = Fixture::new("v5-indexes");
    let conn = fx.store();
    let plan = |sql: &str| -> String {
        let mut q = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows: Vec<String> = q.query_map(params![1, 0], |r| r.get::<_, String>(3)).unwrap().flatten().collect();
        rows.join(" | ")
    };
    for (sql, index) in [
        ("SELECT avatar, name, at, seconds FROM worn WHERE source = ?1 AND at >= ?2 ORDER BY avatar, at", "worn_source_at"),
        ("SELECT at, data FROM avatars WHERE source = ?1 AND kind = ?2 ORDER BY at DESC, id", "avatars_source_kind_at"),
        ("SELECT m.user_idx, u.vrc_id, m.start_at FROM members m JOIN users u ON u.id = m.user_idx WHERE m.source = ?1 AND m.end_at = 9223372036854775807 AND ?2 = 0", "members_open"),
    ] {
        let p = plan(sql);
        assert!(p.contains(index) && !p.contains("SCAN"), "{sql}: {p}");
    }
    // Rows written out of order, with ties: read back as the scans gave them.
    for (avatar, at) in [("avtr_b", 30), ("avtr_a", 20), ("avtr_b", 10), ("avtr_a", 40), ("avtr_c", 20)] {
        conn.execute("INSERT INTO worn (avatar, at, source, seconds, name) VALUES (?1, ?2, 1, 60, '')", params![avatar, at]).unwrap();
    }
    let worn: Vec<(String, i64)> = part(&conn, Source::Vrcx, 0).worn.into_iter().map(|w| (w.avatar_id, w.at)).collect();
    let mut want = worn.clone();
    want.sort();
    assert_eq!(worn, want);
    for (id, at) in [("avtr_z", 50), ("avtr_m", 70), ("avtr_a", 50), ("avtr_q", 50), ("avtr_b", 10)] {
        let data = serde_json::json!({ "id": id, "name": id }).to_string();
        conn.execute("INSERT INTO avatars (id, source, kind, at, data) VALUES (?1, 1, 0, ?2, ?3)", params![id, at, data]).unwrap();
    }
    let order: Vec<(i64, String)> = avatars_worn(&conn, Source::Vrcx).into_iter().map(|(at, a)| (at, a.id)).collect();
    let ids: Vec<(i64, &str)> = order.iter().map(|(at, id)| (*at, id.as_str())).collect();
    assert_eq!(ids, [(70, "avtr_m"), (50, "avtr_a"), (50, "avtr_q"), (50, "avtr_z"), (10, "avtr_b")]);
}

/// VRCX-0-Nanashi's database, its times whole seconds as numbers, gives the history what VRCX-0's gives with the same rows: the account's own and
/// nobody's, not another account's of the same file; and is offered with the same counts.
#[test]
fn nanashis_database_comes_in_as_vrcx_0s() {
    use crate::other_tools::layout;
    let fx = Fixture::new("nanashi");
    let u = vrchat_accounts::vrcx_table_prefix(ME);
    let t = 1_780_000_000;
    let mut held = Vec::new();
    for (src, sql, numbers) in [(Source::Vrcx0, layout::VRCX0, false), (Source::Vrcx0Nanashi, layout::NANASHI, true)] {
        let path = fx.dir.join(format!("{}.sqlite3", src.key()));
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&sql.replace("{u}", &u)).unwrap();
        let at = |s: i64| if numbers { rusqlite::types::Value::Integer(s) } else { rusqlite::types::Value::Text(iso(s)) };
        db.execute("INSERT INTO owners (user_id) VALUES (?1), (?2)", [ME, MOTH]).unwrap();
        for (s, kind, ms) in [(t, "Online", 0), (t + 7_200, "Offline", 7_200_000)] {
            db.execute(&format!("INSERT INTO {u}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES (?1, ?2, 'Kira', ?3, '', '', ?4, '')"), params![at(s), KIRA, kind, ms]).unwrap();
        }
        db.execute(&format!("INSERT INTO {u}_feed_gps (created_at, user_id, display_name, location, world_name, previous_location, time, group_name) VALUES (?1, ?2, 'Kira', ?3, 'Moon Garden', '', 0, '')"), params![at(t + 60), KIRA, format!("{W2}:1")]).unwrap();
        // Mine, nobody's, another account's.
        for (n, owner) in [1, 0, 2].into_iter().enumerate() {
            let from = t + n as i64 * 10_000;
            let place = format!("{W1}:{n}");
            db.execute("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, group_name, owner_id) VALUES (?1, ?2, ?3, 'Rooftop', 3600000, '', ?4)", params![at(from), place, W1, owner]).unwrap();
            for (s, kind, ms) in [(from + 60, "OnPlayerJoined", 0), (from + 660, "OnPlayerLeft", 600_000)] {
                db.execute("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time, owner_id) VALUES (?1, ?2, 'Kira', ?3, ?4, ?5, ?6)", params![at(s), kind, place, KIRA, ms, owner]).unwrap();
            }
            db.execute("INSERT INTO gamelog_video_play (created_at, video_url, video_name, video_id, location, display_name, user_id, owner_id) VALUES (?1, ?2, '', '', ?3, '', '', ?4)", params![at(from + 90), format!("https://example.com/{n}"), place, owner]).unwrap();
        }
        drop(db);
        let mut conn = hs::open(&fx.dir.join(format!("history-{}.sqlite3", src.key()))).unwrap();
        let p = preview(src, &path, ME).unwrap();
        run(&mut conn, src, &path);
        let dump = |conn: &Connection| -> Vec<String> {
            ["stays", "met", "watched", "places", "sessions", "members", "unknown"]
                .iter()
                .flat_map(|table| {
                    let columns: Vec<String> = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}') WHERE name <> 'source'")).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
                    let list = columns.iter().map(|c| format!("quote({c})")).collect::<Vec<_>>().join(" || ',' || ");
                    let mut rows: Vec<String> = conn.prepare(&format!("SELECT {list} FROM {table}")).unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| format!("{table}: {}", r.unwrap())).collect();
                    rows.sort();
                    rows
                })
                .collect()
        };
        let first = dump(&conn);
        assert_eq!(conn.query_row("SELECT count(*) FROM stays WHERE source = ?1", [src as i64], |r| r.get::<_, i64>(0)).unwrap(), 2, "{}: mine and nobody's", src.key());
        run(&mut conn, src, &path);
        assert_eq!(dump(&conn), first, "{}: once", src.key());
        held.push(((p.people, p.visits, p.rows, p.first_at, p.last_at), first));
    }
    assert_eq!(held[0], held[1]);
}

/// The History page reads again only when this mark is another: whatever changes in what it shows must change it, and nothing else may.
#[test]
fn the_timeline_comes_again_for_every_change_of_what_it_shows_and_for_nothing_else() {
    let fx = Fixture::new("timeline-mark");
    let store = fx.dir.join("history.sqlite3");
    let conn = hs::open(&store).unwrap();
    let reader = reader_at(&store).unwrap();
    let shown = |t: &Timeline| format!("{:?} {:?}", t.stays, t.videos);
    conn.execute_batch(&format!(
        "INSERT INTO users (vrc_id) VALUES ('{KIRA}');
         INSERT INTO stays VALUES (1770000000, '{W1}', 0, -1, 'Midnight Rooftop', '1'), (1770009000, '{W2}', 8, 600, 'Moon Garden', '2');
         INSERT INTO watched VALUES (1770000100, 'https://youtu.be/abc', 0, '', 'Midnight Rooftop');"
    ))
    .unwrap();
    let (mut mark, first) = timeline_unless(&reader, None);
    assert_eq!(first.as_ref().map(|t| (t.stays.len(), t.videos.len())), Some((2, 1)));
    // What the recorder writes all day long: friends who come and go, people met, avatars, its own notes.
    for sql in [
        "INSERT INTO sessions VALUES (1, 0, 1770000000, 1770000030)",
        "UPDATE sessions SET end_at = 1770000060",
        "INSERT INTO met VALUES (1, 1770000000, 0, 60, 'Kira')",
        "INSERT INTO friend_events (user_idx, at, kind) VALUES (1, 1770000000000, 1)",
        "INSERT INTO places VALUES (1, 1770000000, 0, 'wrld_x:1', 0, '')",
        "INSERT INTO worn VALUES ('avtr_x', 1770000000, 0, 60, '')",
        "INSERT INTO meta VALUES ('any', 'thing')",
        "UPDATE users SET last_online_at = 5",
        "UPDATE stays SET seconds = seconds",
    ] {
        conn.execute(sql, []).unwrap();
        let (now, again) = timeline_unless(&reader, mark);
        assert!(now == mark && now.is_some() && again.is_none(), "{sql}");
    }
    // What the page shows, whoever writes it: a visit's late end, its name or instance learnt since, an import and its removal, another
    // length of the same total, a video, its title, and a video moved to another second.
    for sql in [
        "UPDATE stays SET seconds = 1200 WHERE source = 0",
        "UPDATE stays SET name = 'Midnight Roof' WHERE source = 0",
        "UPDATE stays SET instance = '3' WHERE source = 0",
        "INSERT INTO stays VALUES (1770020000, 'wrld_import', 1, 600, 'Bar', '4'), (1770030000, 'wrld_import', 1, 900, 'Bar', '5')",
        "UPDATE stays SET seconds = CASE seconds WHEN 600 THEN 900 ELSE 600 END WHERE source = 1",
        "DELETE FROM stays WHERE source = 1",
        "INSERT INTO watched VALUES (1770000200, 'https://youtu.be/xyz', 1, '', '')",
        "UPDATE watched SET title = 'Lofi set' WHERE source = 1",
        "UPDATE watched SET at = at + 1 WHERE source = 1",
        "DELETE FROM watched",
        "DELETE FROM stays",
    ] {
        conn.execute(sql, []).unwrap();
        let (now, again) = timeline_unless(&reader, mark);
        assert_ne!(now, mark, "{sql}");
        assert_eq!(again.as_ref().map(shown), Some(shown(&timeline(&reader))), "{sql}");
        mark = now;
    }
}
