//! Tests of the account history store (batch 1214). Made-up people and databases only, in the test process's own folders.

use super::*;
use crate::presence_history::{aggregate_with_tz, Period};

const ME: &str = "usr_11111111-1111-4111-8111-111111111111";
const BOB: &str = "usr_22222222-2222-4222-8222-222222222222";
const ANN: &str = "usr_33333333-3333-4333-8333-333333333333";
const CY: &str = "usr_44444444-4444-4444-8444-444444444444";

fn utc(year: i32, month: u8, day: u8, hour: u8, min: u8) -> i64 {
    let d = time::Date::from_calendar_date(year, time::Month::try_from(month).unwrap(), day).unwrap();
    d.with_hms(hour, min, 0).unwrap().assume_utc().unix_timestamp()
}

fn temp_store() -> (Connection, PathBuf) {
    let dir = crate::paths::test_roots().config.join(format!("history-{}", uuid::Uuid::new_v4().simple()));
    let path = file_in(&dir, ME);
    (open(&path).unwrap(), path)
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

/// Looks every 30 s from `from` to `to` (one stretch), `online` saying who is in game at each look.
fn watch(rec: &mut LiveRecorder, pending: &mut Pending, from: i64, to: i64, roster: &[&str], online: &dyn Fn(&str, i64) -> bool, me_on: &dyn Fn(i64) -> bool) {
    let mut t = from;
    while t <= to {
        let friends: Vec<(String, bool)> = roster.iter().map(|id| (id.to_string(), online(id, t))).collect();
        pending.add(rec.observe(ME, t, &friends, true, me_on(t)));
        t += 30;
    }
}

#[test]
fn the_live_list_is_one_watched_row_a_stretch_and_one_membership_a_friendship() {
    let (mut conn, path) = temp_store();
    let mut rec = LiveRecorder::default();
    let mut pending = Pending::default();
    let day = utc(2026, 12, 1, 0, 0);
    let bob_on = |id: &str, t: i64| id == BOB && t >= day + 20 * 3600 && t < day + 22 * 3600;
    // First stretch 18:00-23:00 with Bob, Ann and Cy; the app is closed; second stretch the next evening, Ann gone.
    watch(&mut rec, &mut pending, day + 18 * 3600, day + 23 * 3600, &[BOB, ANN, CY], &bob_on, &|t| t >= day + 21 * 3600);
    apply_live(&mut conn, std::mem::take(&mut pending)).unwrap();
    let next = day + 86_400;
    watch(&mut rec, &mut pending, next + 18 * 3600, next + 19 * 3600, &[BOB, CY], &|_, _| false, &|_| false);
    // Cy leaves the list during the second stretch.
    watch(&mut rec, &mut pending, next + 19 * 3600 + 30, next + 20 * 3600, &[BOB], &|_, _| false, &|_| false);
    apply_live(&mut conn, std::mem::take(&mut pending)).unwrap();

    assert_eq!(count(&conn, "observed"), 4, "per stretch: the list watched and the account's own state known, never a row per friend");
    assert_eq!(count(&conn, "members"), 3, "one membership per friend");
    let mut reader = Reader::open(&path, ME).unwrap();
    let now = next + 21 * 3600;
    let bob = reader.raw(BOB, now).unwrap();
    assert_eq!(bob.friend_sessions, vec![Interval::new(day + 20 * 3600, day + 22 * 3600 - 30)]);
    assert_eq!(bob.friend_observed, vec![Interval::new(day + 18 * 3600, day + 23 * 3600), Interval::new(next + 18 * 3600, next + 20 * 3600)]);
    assert!(bob.sources.n4n0 && !bob.sources.vrcx);
    let ann = reader.raw(ANN, now).unwrap();
    assert_eq!(ann.friend_observed, vec![Interval::new(day + 18 * 3600, day + 23 * 3600)], "Ann was not on the list the next day");
    let cy = reader.raw(CY, now).unwrap();
    assert_eq!(cy.friend_observed, vec![Interval::new(day + 18 * 3600, day + 23 * 3600), Interval::new(next + 18 * 3600, next + 19 * 3600)], "Cy until last seen");
    assert_eq!(bob.owner_sessions, vec![Interval::new(day + 21 * 3600, day + 23 * 3600)]);
    assert_eq!(bob.owner_observed, vec![Interval::new(day + 18 * 3600, day + 23 * 3600), Interval::new(next + 18 * 3600, next + 20 * 3600)]);
}

#[test]
fn days_of_restarts_keep_the_first_day_and_stay_small() {
    // The legacy store wrote a watched row per friend at every restart (~3,800 rows a day with 222 friends and 17
    // restarts) and deleted its oldest rows past 200,000: some 50 days of history. The same life here keeps everything, a row
    // or two a restart: a few days with a row per friend would already be many times the most.
    let (mut conn, path) = temp_store();
    let roster: Vec<String> = (0..30).map(|i| format!("usr_{i:08x}-0000-4000-8000-000000000000")).collect();
    let first = roster[0].clone();
    let mut rec = LiveRecorder::default();
    let start = utc(2026, 9, 1, 0, 0);
    for d in 0..5 {
        for r in 0..4 {
            let s = start + d * 86_400 + r * 5000;
            let mut pending = Pending::default();
            for k in 0..3 {
                let t = s + k * 30;
                let friends: Vec<(String, bool)> = roster.iter().map(|id| (id.clone(), id == &first && d == 0 && r == 0)).collect();
                pending.add(rec.observe(ME, t, &friends, true, false));
            }
            apply_live(&mut conn, pending).unwrap();
            // The app is closed for longer than the gap: the next stretch is new.
        }
    }
    let rows = count(&conn, "observed") + count(&conn, "members") + count(&conn, "sessions");
    assert!(rows < 5 * 4 * 2 + 30 + 10, "rows grow by stretch, not by friend: {rows}");
    let mut reader = Reader::open(&path, ME).unwrap();
    let raw = reader.raw(&first, start + 6 * 86_400).unwrap();
    assert_eq!(raw.friend_sessions, vec![Interval::new(start, start + 60)], "the first day's session is still there");
    let hm = aggregate_with_tz(&first, &raw, Period::All, start + 6 * 86_400, &|_| 0);
    assert_eq!(hm.session_count, 1);
}

#[test]
fn a_heartbeat_extends_and_a_long_silence_ends_the_stretch() {
    let mut rec = LiveRecorder::default();
    let t = utc(2026, 12, 1, 20, 0);
    rec.observe(ME, t, &[(BOB.into(), true)], true, false);
    let b = rec.heartbeat(t + 60).unwrap();
    assert_eq!(b.watched, Some((t, t + 60)));
    assert_eq!(b.online, vec![(BOB.to_string(), t, t + 60)]);
    assert!(rec.heartbeat(t + 60 + MAX_GAP_SECS + 1).is_none(), "a sleep is never bridged");
    let b = rec.observe(ME, t + 4000, &[(BOB.into(), false)], true, false);
    assert_eq!(b.watched, Some((t + 4000, t + 4000)));
    assert_eq!(b.run_roster, Some(vec![BOB.to_string()]));
    assert!(b.online.is_empty());
}

/// A VRCX database of `ME` on disk: `(user, at, "Online"|"Offline", ms)` and other real-time rows at `busy`.
fn vrcx_file(transitions: &[(&str, i64, &str, i64)], busy: &[i64], stays: &[(i64, i64)]) -> PathBuf {
    let dir = crate::paths::test_roots().config.join(format!("vrcx-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("VRCX-0.sqlite3");
    let db = Connection::open(&path).unwrap();
    let p = vrchat_accounts::vrcx_table_prefix(ME);
    db.execute_batch(&format!(
        "CREATE TABLE \"{p}_feed_online_offline\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER);
         CREATE TABLE \"{p}_feed_gps\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT);
         CREATE TABLE owners (id INTEGER PRIMARY KEY, user_id TEXT);
         INSERT INTO owners (id, user_id) VALUES (1, '{ME}');
         CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, time INTEGER, owner_id INTEGER);
         CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, type TEXT, time INTEGER, owner_id INTEGER);"
    ))
    .unwrap();
    let iso = |ts: i64| {
        let t = time::OffsetDateTime::from_unix_timestamp(ts).unwrap();
        format!("{}Z", t.format(time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].000")).unwrap())
    };
    for (user, at, kind, ms) in transitions {
        db.execute(&format!("INSERT INTO \"{p}_feed_online_offline\" (created_at, user_id, type, time) VALUES (?1, ?2, ?3, ?4)"), params![iso(*at), user, kind, ms]).unwrap();
    }
    for at in busy {
        db.execute(&format!("INSERT INTO \"{p}_feed_gps\" (created_at, user_id) VALUES (?1, ?2)"), params![iso(*at), CY]).unwrap();
    }
    for (s, e) in stays {
        db.execute("INSERT INTO gamelog_location (created_at, time, owner_id) VALUES (?1, ?2, 1)", params![iso(*s), (e - s) * 1000]).unwrap();
    }
    path
}

#[test]
fn a_recorder_in_the_store_gives_the_heatmap_the_per_friend_reader_gave() {
    let d = utc(2026, 11, 2, 0, 0);
    let mut busy: Vec<i64> = Vec::new();
    for day in 0..20 {
        busy.extend((0..36).map(|i| d + day * 86_400 + 10 * 3600 + i * 1200));
    }
    let mut tr: Vec<(&str, i64, &str, i64)> = Vec::new();
    for day in 0..20i64 {
        let b = d + day * 86_400;
        tr.push((BOB, b + 19 * 3600, "Online", 0));
        tr.push((BOB, b + 21 * 3600 + day * 60, "Offline", if day % 3 == 0 { (2 * 3600 + day * 60) * 1000 } else { 0 }));
        if day % 4 == 0 {
            tr.push((ANN, b + 12 * 3600, "Online", 0));
            if day != 8 {
                tr.push((ANN, b + 14 * 3600, "Offline", 0));
            }
        }
    }
    tr.push((CY, d + 3 * 86_400 + 11 * 3600, "Online", 0));
    let stays: Vec<(i64, i64)> = (0..20).filter(|x| x % 2 == 0).map(|x| (d + x * 86_400 + 20 * 3600, d + x * 86_400 + 23 * 3600)).collect();
    let path = vrcx_file(&tr, &busy, &stays);
    let now = d + 21 * 86_400;
    let db = vrchat_accounts::open(&path).unwrap();
    let prefix = vrchat_accounts::vrcx_table_prefix(ME);
    let all = ph::derive_vrcx_all(&db, Some(ME), &prefix, now);
    let (mut conn, store) = temp_store();
    apply_external(&mut conn, ME, Source::Vrcx0, &all, now).unwrap();
    let mut reader = Reader::open(&store, ME).unwrap();
    for person in [BOB, ANN, CY] {
        let old = ph::read_vrcx_presence(&db, Some(ME), &prefix, person, now, false);
        let raw = reader.raw(person, now).unwrap();
        assert_eq!(raw.friend_sessions, old.friend_intervals, "{person} online");
        assert_eq!(raw.friend_observed, old.friend_observed, "{person} observed");
        assert_eq!(raw.earliest_known, old.earliest, "{person} since");
        assert_eq!(raw.owner_sessions, old.owner_intervals, "owner");
        assert_eq!(raw.owner_observed, old.owner_observed, "owner observed");
        let old_raw = PersonPresenceRaw {
            friend_sessions: old.friend_intervals.clone(),
            friend_observed: old.friend_observed.clone(),
            owner_sessions: old.owner_intervals.clone(),
            owner_observed: old.owner_observed.clone(),
            earliest_known: old.earliest,
            sources: raw.sources,
        };
        for period in Period::ALL {
            let a = aggregate_with_tz(person, &raw, period, now, &|_| 3600);
            let b = aggregate_with_tz(person, &old_raw, period, now, &|_| 3600);
            assert_eq!(a, b, "{person} {period:?}");
        }
    }
    assert!(reader.raw(BOB, now).unwrap().sources.vrcx0);
    assert_eq!(apply_external(&mut conn, ME, Source::Vrcx0, &all, now).unwrap(), 0, "a second pass over the same history writes nothing");
}

#[test]
fn two_recorders_of_the_same_evening_count_it_once() {
    let d = utc(2026, 11, 2, 0, 0);
    let busy: Vec<i64> = (0..30).map(|i| d + 18 * 3600 + i * 600).collect();
    let path = vrcx_file(&[(BOB, d + 19 * 3600, "Online", 0), (BOB, d + 21 * 3600, "Offline", 0)], &busy, &[]);
    let db = vrchat_accounts::open(&path).unwrap();
    let all = ph::derive_vrcx_all(&db, Some(ME), &vrchat_accounts::vrcx_table_prefix(ME), d + 86_400);
    let (mut conn, store) = temp_store();
    apply_external(&mut conn, ME, Source::Vrcx, &all, d + 86_400).unwrap();
    apply_external(&mut conn, ME, Source::Vrcx0, &all, d + 86_400).unwrap();
    let raw = Reader::open(&store, ME).unwrap().raw(BOB, d + 86_400).unwrap();
    assert_eq!(raw.friend_sessions, vec![Interval::new(d + 19 * 3600, d + 21 * 3600)]);
    assert!(raw.sources.vrcx && raw.sources.vrcx0);
    let hm = aggregate_with_tz(BOB, &raw, Period::Days7, d + 86_400, &|_| 0);
    assert!((hm.friend_hours - 2.0).abs() < 0.01, "two hours once, not four: {}", hm.friend_hours);
}

#[test]
fn the_legacy_presence_store_is_taken_in_once_and_kept() {
    let (mut conn, store) = temp_store();
    let legacy = store.with_file_name("presence-legacy.sqlite3");
    let t = utc(2026, 12, 10, 18, 0);
    {
        let mut old = ph::open_store(&legacy).unwrap();
        let spans = vec![
            ph::SpanRecord { user_id: BOB.into(), kind: ph::SPAN_OBSERVED, start_at: t, end_at: t + 7200 },
            ph::SpanRecord { user_id: ANN.into(), kind: ph::SPAN_OBSERVED, start_at: t, end_at: t + 3600 },
            ph::SpanRecord { user_id: BOB.into(), kind: ph::SPAN_ONLINE, start_at: t + 600, end_at: t + 3000 },
            ph::SpanRecord { user_id: ME.into(), kind: ph::SPAN_OBSERVED, start_at: t, end_at: t + 7200 },
            ph::SpanRecord { user_id: ME.into(), kind: ph::SPAN_ONLINE, start_at: t + 1200, end_at: t + 2400 },
        ];
        ph::record_spans(&mut old, t + 7200, &spans).unwrap();
        ph::record_transitions(&mut old, t, &[(CY.to_string(), t - 7200, true), (CY.to_string(), t - 3600, false)]).unwrap();
    }
    assert!(take_in_legacy(&mut conn, ME, &legacy).unwrap() > 0);
    assert!(legacy.exists(), "the old file is never removed");
    assert_eq!(take_in_legacy(&mut conn, ME, &legacy).unwrap(), 0);
    let mut reader = Reader::open(&store, ME).unwrap();
    let bob = reader.raw(BOB, t + 8000).unwrap();
    assert_eq!(bob.friend_sessions, vec![Interval::new(t + 600, t + 3000)]);
    assert_eq!(bob.friend_observed, vec![Interval::new(t, t + 7200)]);
    let ann = reader.raw(ANN, t + 8000).unwrap();
    assert_eq!(ann.friend_observed, vec![Interval::new(t, t + 3600)], "Ann's last sight ends her membership");
    assert_eq!(bob.owner_sessions, vec![Interval::new(t + 1200, t + 2400)]);
    let cy = reader.raw(CY, t + 8000).unwrap();
    assert_eq!(cy.friend_sessions, vec![Interval::new(t - 7200, t - 3600)], "legacy transitions become sessions");
    assert!(cy.sources.n4n0);
}

/// A legacy span the old store cannot give whole (an end that is not a number) stops the take-in: nothing is marked taken
/// in, the file stays, and nothing of it is half written.
#[test]
fn a_legacy_store_read_in_part_is_not_taken_in() {
    let (mut conn, store) = temp_store();
    let legacy = store.with_file_name("presence-legacy-bad.sqlite3");
    let t = utc(2026, 12, 10, 18, 0);
    {
        let mut old = ph::open_store(&legacy).unwrap();
        ph::record_spans(&mut old, t + 7200, &[ph::SpanRecord { user_id: BOB.into(), kind: ph::SPAN_ONLINE, start_at: t, end_at: t + 600 }]).unwrap();
        old.execute("INSERT INTO presence_spans (user_id, kind, start_at, end_at) VALUES (?1, ?2, ?3, 'later')", params![ANN, ph::SPAN_ONLINE, t]).unwrap();
    }
    assert!(take_in_legacy(&mut conn, ME, &legacy).is_err());
    assert!(meta(&conn, "legacy_taken").is_none(), "tried again at the next start");
    assert_eq!(count(&conn, "sessions"), 0, "nothing of a partial read");
    assert!(legacy.exists());
}

/// The old store watched the whole list; a friend seen 09-10 and 11-12 while another alone was seen 10-11 was not known
/// offline 10-11 (first-to-last membership alone would say so).
#[test]
fn a_legacy_friend_unseen_between_two_sights_is_not_known_offline_there() {
    let (mut conn, store) = temp_store();
    let legacy = store.with_file_name("presence-legacy-gap.sqlite3");
    let t = utc(2026, 12, 10, 9, 0);
    {
        let mut old = ph::open_store(&legacy).unwrap();
        let spans = vec![
            ph::SpanRecord { user_id: BOB.into(), kind: ph::SPAN_OBSERVED, start_at: t, end_at: t + 3600 },
            ph::SpanRecord { user_id: ANN.into(), kind: ph::SPAN_OBSERVED, start_at: t + 3600, end_at: t + 7200 },
            ph::SpanRecord { user_id: BOB.into(), kind: ph::SPAN_OBSERVED, start_at: t + 7200, end_at: t + 10_800 },
        ];
        ph::record_spans(&mut old, t + 10_800, &spans).unwrap();
    }
    take_in_legacy(&mut conn, ME, &legacy).unwrap();
    let bob = Reader::open(&store, ME).unwrap().raw(BOB, t + 20_000).unwrap();
    assert_eq!(bob.friend_observed, vec![Interval::new(t, t + 3600), Interval::new(t + 7200, t + 10_800)]);
}

/// A recorder whose friends table lost a column the pass reads (or that a busy or damaged file stops part way) is not read
/// as "no friends": the pass is skipped and the store keeps what it had.
#[test]
fn a_recorder_read_in_part_leaves_the_store_as_it_was() {
    let d = utc(2026, 11, 2, 0, 0);
    let busy: Vec<i64> = (0..30).map(|i| d + 18 * 3600 + i * 600).collect();
    let path = vrcx_file(&[(BOB, d + 19 * 3600, "Online", 0), (BOB, d + 21 * 3600, "Offline", 0)], &busy, &[]);
    let (mut conn, _store) = temp_store();
    let now = d + 86_400;
    let first = mirror_one(&mut conn, ME, Source::Vrcx0, &path, now);
    assert_eq!(first.skipped, None);
    let before = count(&conn, "sessions");
    assert!(before > 0);
    let p = vrchat_accounts::vrcx_table_prefix(ME);
    Connection::open(&path).unwrap().execute_batch(&format!("ALTER TABLE \"{p}_feed_online_offline\" RENAME COLUMN type TO kind;")).unwrap();
    let second = mirror_one(&mut conn, ME, Source::Vrcx0, &path, now + 60);
    assert!(second.skipped.is_some_and(|w| w != "unchanged"), "read again and not read whole: skipped ({:?})", second.skipped);
    assert_eq!(count(&conn, "sessions"), before, "nothing replaced by a partial read");
    let db = vrchat_accounts::open(&path).unwrap();
    assert!(ph::derive_vrcx_all(&db, Some(ME), &p, now).incomplete);
}

/// A recorder that trimmed its oldest rows (or a read that starts later) corrects only the time it still covers: the
/// sessions before stay; a read with nothing in it removes nothing.
#[test]
fn a_recorder_that_lost_its_oldest_rows_keeps_them_in_the_store() {
    let d = utc(2026, 11, 2, 0, 0);
    let day = |n: i64| Interval::new(d + n * 86_400 + 19 * 3600, d + n * 86_400 + 21 * 3600);
    let read = |from: i64| ExternalAll {
        uptime: vec![Interval::new(d + from * 86_400, d + 20 * 86_400)],
        people: vec![ph::PersonDerived { user_id: BOB.into(), online: (from..20).map(day).collect(), first_seen: Some(d + from * 86_400), unknown: Vec::new() }],
        had_any_table: true,
        ..ExternalAll::default()
    };
    let (mut conn, store) = temp_store();
    let now = d + 21 * 86_400;
    apply_external(&mut conn, ME, Source::Vrcx, &read(0), now).unwrap();
    apply_external(&mut conn, ME, Source::Vrcx, &read(10), now).unwrap();
    apply_external(&mut conn, ME, Source::Vrcx, &ExternalAll::default(), now).unwrap();
    let raw = Reader::open(&store, ME).unwrap().raw(BOB, now).unwrap();
    assert_eq!(raw.friend_sessions, (0..20).map(day).collect::<Vec<_>>(), "the first ten days stay");
}

#[test]
fn the_time_zone_table_answers_as_the_system_does_across_daylight_saving() {
    // A zone at +1 h, +2 h between the last Sundays of March and October at 01:00 UTC (Central Europe).
    fn cet(ts: i64) -> i32 {
        let t = time::OffsetDateTime::from_unix_timestamp(ts).unwrap();
        let last_sunday = |m: time::Month| {
            let mut d = time::Date::from_calendar_date(t.year(), m, 31).unwrap();
            while d.weekday() != time::Weekday::Sunday {
                d = d.previous_day().unwrap();
            }
            d.with_hms(1, 0, 0).unwrap().assume_utc().unix_timestamp()
        };
        if ts >= last_sunday(time::Month::March) && ts < last_sunday(time::Month::October) {
            7200
        } else {
            3600
        }
    }
    let now = utc(2026, 12, 12, 12, 0);
    let table = crate::presence_history::tz_table_for_tests(now, &cet);
    let mut t = now - 5 * 365 * 86_400;
    while t < now {
        assert_eq!(table(t), cet(t), "at {t}");
        t += 1793;
    }
    for edge in [utc(2026, 3, 29, 1, 0), utc(2026, 10, 25, 1, 0)] {
        for dt in [-1, 0, 1] {
            assert_eq!(table(edge + dt), cet(edge + dt));
        }
    }
}

#[test]
fn every_period_and_common_presence_come_from_the_store_alone() {
    let (mut conn, store) = temp_store();
    let now = utc(2026, 12, 12, 12, 0);
    synthetic(&mut conn, ME, 5, 1200, now, Source::Vrcx).unwrap();
    let mut reader = Reader::open(&store, ME).unwrap();
    let id = "usr_00000002-0000-4000-8000-000000000002";
    let raw = reader.raw(id, now).unwrap();
    assert!(raw.friend_sessions.len() > 200, "{}", raw.friend_sessions.len());
    for period in [Period::Days30, Period::Days90, Period::Days180, Period::Days365, Period::All] {
        let hm = aggregate_with_tz(id, &raw, period, now, &|_| 0);
        assert!(hm.session_count > 0 && hm.has_owner_data && hm.overlap_hours > 0.0, "{period:?}");
        assert!(!hm.friend.is_empty() && !hm.partial_history, "{period:?}");
    }
    let unknown_person = reader.raw("usr_99999999-9999-4999-8999-999999999999", now).unwrap();
    assert!(unknown_person.friend_sessions.is_empty() && unknown_person.earliest_known.is_none());
}

/// Batch 1215: a version-5 store (b1215/optim-db's indexes, no `seen_worlds`) gets `seen_worlds` when it opens; a
/// world looked at again stays one row; the visited worlds are those an instance of was entered, from every recorder,
/// in lower case.
#[test]
fn a_world_looked_at_again_is_one_row_and_the_visited_worlds_come_from_the_stays() {
    let (conn, path) = temp_store();
    conn.execute_batch("DROP TABLE seen_worlds; PRAGMA user_version = 5;").unwrap();
    drop(conn);
    let conn = open(&path).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), VERSION);
    let w = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    mark_seen(&conn, w, 100).unwrap();
    mark_seen(&conn, &w.to_ascii_uppercase(), 300).unwrap();
    mark_seen(&conn, w, 200).unwrap();
    assert_eq!(count(&conn, "seen_worlds"), 1);
    let (first, last, looks): (i64, i64, i64) = conn.query_row("SELECT first_at, last_at, looks FROM seen_worlds", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!((first, last, looks), (100, 300, 3));
    assert_eq!(seen_worlds(&conn).unwrap(), [w.to_string()].into_iter().collect());
    for (start, world, source) in [(10, "wrld_A", 0), (20, "wrld_A", 1), (30, "wrld_b", 2)] {
        conn.execute("INSERT INTO stays (start_at, world, source, seconds) VALUES (?1, ?2, ?3, 60)", params![start, world, source]).unwrap();
    }
    assert_eq!(visited_worlds(&conn).unwrap(), ["wrld_a".to_string(), "wrld_b".to_string()].into_iter().collect());
}

/// N26: transient `SQLite: DatabaseBusy` contention during `Writer::flush` must keep `self.pending`
/// intact for retry on the next flush instead of dropping observed windows, sessions, and roster changes.
#[test]
fn writer_flush_retains_pending_live_entries_on_database_busy_and_retries() {
    let (conn, path) = temp_store();
    conn.busy_timeout(std::time::Duration::from_millis(10)).unwrap();

    let mut locker = open(&path).unwrap();
    let tx = locker.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();

    let mut writer = Writer {
        account: Some(ME.into()),
        conn: Some(conn),
        pending: Pending::default(),
        busy_flushes: 0,
    };
    let friend = "usr_00000000-0000-4000-8000-000000000002";
    writer.pending.watched.insert(1000, 1060);
    writer.pending.owner_known.insert(1000, 1060);
    writer.pending.online.insert((friend.into(), 1005), 1055);
    writer.pending.changes.push(Change::Joined(friend.into(), 1005));

    // Flush while the second connection holds an IMMEDIATE write lock -> DatabaseBusy.
    writer.flush();
    assert!(!writer.pending.is_empty(), "DatabaseBusy must preserve pending entries for retry");
    assert_eq!(writer.pending.len(), 4);
    assert_eq!(writer.busy_flushes, 1);
    assert!(writer.conn.is_some(), "transient busy keeps the connection open");

    // Release the write lock, then flush again -> every buffered row lands on disk cleanly.
    tx.commit().unwrap();
    drop(locker);
    writer.flush();
    assert!(writer.pending.is_empty(), "retry flush must commit and clear pending entries");
    assert_eq!(writer.busy_flushes, 0);

    let verify = open(&path).unwrap();
    assert_eq!(count(&verify, "observed"), 2, "watched and owner_known windows written");
    assert_eq!(count(&verify, "sessions"), 1, "friend online session written");
    assert_eq!(count(&verify, "members"), 1, "roster join written");
}

#[test]
fn two_computers_recording_one_session_half_an_hour_apart_count_it_once() {
    let (conn,path)=temp_store();
    let u=user_idx(&conn,BOB).unwrap();
    conn.execute_batch(&format!("INSERT INTO sessions VALUES ({u},0,10,3010),({u},0,1810,4010)")).unwrap();
    let data=Reader::open(&path,ME).unwrap().raw(BOB,5000).unwrap();
    assert_eq!(data.friend_sessions,vec![Interval::new(10,4010)]);
}

#[test]
fn repeated_place_observations_do_not_crowd_out_the_previous_place() {
    let (conn,_path)=temp_store();
    let u=user_idx(&conn,BOB).unwrap();
    for (at,room) in [(1,1),(3,2),(1000,2),(2000,2)] {
        let loc=format!("wrld_00000000-0000-0000-0000-000000000123:{room}");
        conn.execute("INSERT INTO places VALUES(?,?,0,?,0,'World')",params![u,at,loc]).unwrap();
    }
    let visits=crate::history_import::places(&conn,Source::N4n0,BOB,2);
    assert_eq!(visits.iter().map(|v|v.at).collect::<Vec<_>>(),[3,1]);
}

#[test]
fn a_long_gap_in_a_persistent_room_is_a_return_in_sql() {
    let (conn, _path) = temp_store();
    let u = user_idx(&conn, BOB).unwrap();
    for at in [1, 2000, 86401] {
        conn.execute("INSERT INTO places VALUES(?,?,0,'wrld_00000000-0000-0000-0000-000000000123:1',1,'World')", params![u,at]).unwrap();
    }
    let visits = crate::history_import::stored_visits(&conn, None, BOB, 2);
    assert_eq!(visits.iter().map(|v| v.at).collect::<Vec<_>>(), [86401, 1]);
}
