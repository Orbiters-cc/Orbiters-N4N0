use super::*;
use std::collections::BTreeMap;

const BOTH: [Tool; 3] = [Tool::Vrcx, Tool::Vrcx0, Tool::Vrcx0Nanashi];
const LIKE_VRCX0: [Tool; 2] = [Tool::Vrcx0, Tool::Vrcx0Nanashi];

fn feed(b: &Bench, table: &str) -> Vec<String> {
    b.rows(&format!("SELECT * FROM {U}_feed_{table} ORDER BY id"))
}

#[test]
fn a_friends_day_is_written_as_the_tool_writes_it() {
    for tool in BOTH {
        let mut b = Bench::new(tool);
        b.journal(&[
            online(1, T + MIN, A),
            moved(1, T + 10 * MIN, A, B, 540),
            status(1, T + 11 * MIN, ("active", "hi"), ("busy", "no")),
            offline(1, T + 20 * MIN, B, 600),
        ]);
        b.now = T + 30 * MIN;
        assert_eq!(b.wrote(), 4, "{tool:?}");
        let who = format!("'{}', 'Friend 1'", who(1));
        let time = if tool == Tool::Vrcx { "''" } else { "0" };
        assert_eq!(
            feed(&b, "online_offline"),
            [
                format!("1, '2026-12-23T12:01:00.000Z', {who}, 'Online', '{A}', 'World', {time}, ''"),
                format!("2, '2026-12-23T12:20:00.000Z', {who}, 'Offline', '{B}', 'World', 600000, ''"),
            ]
        );
        assert_eq!(feed(&b, "gps"), [format!("1, '2026-12-23T12:10:00.000Z', {who}, '{B}', 'World', '{A}', 540000, ''")]);
        assert_eq!(feed(&b, "status"), [format!("1, '2026-12-23T12:11:00.000Z', {who}, 'busy', 'no', 'active', 'hi'")]);
        // Again, and again after a restart of N4N0: nothing.
        b.now += HOUR;
        assert_eq!(b.wrote(), 0);
        b.keeper = Keeper::default();
        assert_eq!(b.wrote(), 0);
        assert_eq!(last_write(&b.store, tool), Some((T + 30 * MIN, 4)));
    }
}

#[test]
fn a_moment_the_tool_has_is_not_written_and_a_change_back_is() {
    for tool in BOTH {
        let mut b = Bench::new(tool);
        let theirs = |b: &Bench, at: i64, kind: &str| {
            b.db().execute(&format!("INSERT OR IGNORE INTO {U}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES (?1, '{}', 'Friend 1', '{kind}', '{A}', 'World', 0, '')", who(1)), [b.moment(at)]).unwrap();
        };
        // The tool saw them come 20 s after N4N0, and go three minutes later (it waits to be sure).
        theirs(&b, T + MIN + 20_000, "Online");
        theirs(&b, T + 33 * MIN, "Offline");
        b.journal(&[online(1, T + MIN, A), offline(1, T + 30 * MIN, A, 1740), online(1, T + 40 * MIN, A)]);
        b.now = T + HOUR;
        assert_eq!(b.wrote(), 1, "{tool:?}: only the second coming online is new");
        // There and back within two minutes: three different values, three rows.
        b.journal(&[moved(1, T + 61 * MIN, A, B, 60), moved(1, T + 61 * MIN + 30_000, B, A, 30), moved(1, T + 62 * MIN, A, B, 30)]);
        b.now = T + 2 * HOUR;
        assert_eq!(b.wrote(), 3);
    }
}

#[test]
fn someone_back_within_three_minutes_never_left() {
    for tool in BOTH {
        let mut b = Bench::new(tool);
        b.journal(&[offline(1, T + MIN, A, 60), online(1, T + 3 * MIN, A), offline(2, T + MIN, A, 60), online(2, T + 8 * MIN, A)]);
        b.now = T + HOUR;
        assert_eq!(b.wrote(), 2);
        assert_eq!(b.rows(&format!("SELECT DISTINCT user_id FROM {U}_feed_online_offline")), [format!("'{}'", who(2))]);
    }
}

#[test]
fn what_just_happened_waits_until_it_is_sure() {
    let mut b = Bench::new(Tool::Vrcx);
    b.journal(&[offline(1, T + MIN, A, 60)]);
    b.now = T + 2 * MIN;
    assert_eq!(b.wrote(), 0);
    assert_eq!(b.pass().standing, Standing::Waits(Wait::Soon), "and says so");
    b.now = T + 4 * MIN;
    assert_eq!(b.wrote(), 0);
    b.now = T + 6 * MIN;
    let done = b.pass();
    assert_eq!((done.wrote, done.standing), (1, Standing::UpToDate), "looked at again when it is due");
}

#[test]
fn invites_are_written_as_over_and_one_vrchat_gives_later_is_the_same_row() {
    for tool in BOTH {
        let mut b = Bench::new(tool);
        b.journal(&[invite(1, T + MIN, "not_1"), Event { b: String::new(), was_a: String::new(), ..Event { kind: Kind::Request, ..invite(2, T + 2 * MIN, "not_2") } }, Event { kind: Kind::Boop, ..invite(3, T + MIN, "not_3") }]);
        b.now = T + 5 * MIN;
        assert_eq!(b.wrote(), 2);
        assert_eq!(
            b.rows(&format!("SELECT id, created_at, type, sender_user_id, receiver_user_id, message, world_id, invite_message, request_message, expired FROM {U}_notifications ORDER BY id")),
            [
                format!("'not_1', '2026-12-23T12:01:00.000Z', 'invite', '{}', '{ME}', '', '{A}', 'come', '', 1", who(1)),
                format!("'not_2', '2026-12-23T12:02:00.000Z', 'requestInvite', '{}', '{ME}', '', '', '', 'come', 1", who(2)),
            ]
        );
        // The tool's own statement for the same notification, at its start.
        b.db().execute(&format!("INSERT OR IGNORE INTO {U}_notifications (id, created_at, type, expired) VALUES ('not_1', ?1, 'invite', 0)"), [b.moment(T + MIN)]).unwrap();
        assert_eq!(b.count(&format!("{U}_notifications")), 2);
    }
}

/// VRChat's log of the visits, as both tools read it: time, table, the rest.
#[derive(Clone)]
enum Line {
    Location(i64, String),
    Left(i64),
    Join(i64, u8),
    Leave(i64, u8),
    Video(i64, String),
}

impl Line {
    fn at(&self) -> i64 {
        match self {
            Line::Location(t, _) | Line::Left(t) | Line::Join(t, _) | Line::Leave(t, _) | Line::Video(t, _) => *t,
        }
    }
}

/// What the tool inserts at its start for the log lines after `from` (gameLog.js: INSERT OR IGNORE, the time of the place set at its end).
fn read_on(b: &Bench, lines: &[Line], from: i64) {
    let db = b.db();
    let (mut place, mut began) = (None::<String>, 0);
    let mut came: BTreeMap<u8, i64> = BTreeMap::new();
    for l in lines {
        let new = l.at() > from;
        let at = b.moment(l.at());
        match l {
            Line::Location(t, world) => {
                (place, began) = (Some(format!("wrld_{world}:7~region(eu)")), *t);
                if new {
                    db.execute("INSERT OR IGNORE INTO gamelog_location (created_at, location, world_id, world_name, time, group_name) VALUES (?1, ?2, ?3, '', 0, '')", params![at, place, format!("wrld_{world}")]).unwrap();
                }
            }
            Line::Left(t) if new => {
                db.execute("UPDATE gamelog_location SET time = ?1 WHERE created_at = ?2", params![t - began, b.moment(began)]).unwrap();
            }
            Line::Join(t, n) => {
                came.insert(*n, *t);
                if new {
                    db.execute("INSERT OR IGNORE INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, 'OnPlayerJoined', ?2, ?3, ?4, 0)", params![at, format!("Friend {n}"), place, who(*n)]).unwrap();
                }
            }
            Line::Leave(t, n) if new => {
                db.execute("INSERT OR IGNORE INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, 'OnPlayerLeft', ?2, ?3, ?4, ?5)", params![at, format!("Friend {n}"), place, who(*n), t - came.get(n).copied().unwrap_or(*t)]).unwrap();
            }
            Line::Video(_, url) if new => {
                db.execute("INSERT OR IGNORE INTO gamelog_video_play (created_at, video_url, video_name, video_id, location, display_name, user_id) VALUES (?1, ?2, '', '', ?3, '', '')", params![at, url, place]).unwrap();
            }
            _ => {}
        }
    }
}

/// VRCX's start: on from its newest row if that is less than a day old, else from now (`getLastDateGameLogDatabase`).
fn vrcx_starts(b: &Bench, lines: &[Line], now: i64) {
    let newest = b
        .db()
        .query_row(
            "SELECT max(a) FROM (SELECT * FROM (SELECT created_at a FROM gamelog_location ORDER BY id DESC LIMIT 1) UNION ALL SELECT * FROM (SELECT created_at FROM gamelog_join_leave ORDER BY id DESC LIMIT 1) UNION ALL SELECT * FROM (SELECT created_at FROM gamelog_video_play ORDER BY id DESC LIMIT 1))",
            [],
            |r| r.get::<_, Option<String>>(0),
        )
        .unwrap()
        .and_then(|a| parse(&a))
        .filter(|t| now - t < 86_400_000);
    read_on(b, lines, newest.unwrap_or(now));
}

/// Two visits with someone in each and a video in the first, in N4N0's store and in VRChat's log.
fn two_visits(b: &mut Bench) -> Vec<Line> {
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[(1, 60, 600)]);
    b.video(Tool::N4n0, T + 15 * MIN, "https://example.com/v");
    b.stay(Tool::N4n0, T + 31 * MIN, 600, "b", &[(2, 10, 500)]);
    vec![
        Line::Location(T + 10 * MIN, "a".into()),
        Line::Join(T + 11 * MIN, 1),
        Line::Video(T + 15 * MIN, "https://example.com/v".into()),
        Line::Leave(T + 21 * MIN, 1),
        Line::Left(T + 30 * MIN),
        Line::Location(T + 31 * MIN, "b".into()),
        Line::Join(T + 31 * MIN + 10_000, 2),
        Line::Leave(T + 31 * MIN + 510_000, 2),
        Line::Left(T + 41 * MIN),
    ]
}

fn game_log(b: &Bench) -> [i64; 3] {
    ["gamelog_location", "gamelog_join_leave", "gamelog_video_play"].map(|t| b.count(t))
}

#[test]
fn visits_are_written_whole_and_the_tools_reading_on_adds_none_of_them() {
    let mut b = Bench::new(Tool::Vrcx);
    let lines = two_visits(&mut b);
    b.read_log(T, T + 45 * MIN, None);
    b.logs = vec![(T / 1000, (T + 45 * MIN) / 1000)];
    b.now = T + HOUR;
    assert_eq!(b.wrote(), 7);
    assert_eq!(b.rows("SELECT created_at, location, world_id, world_name, time, group_name FROM gamelog_location"), [
        format!("'2026-12-23T12:10:00.000Z', '{A}', 'wrld_a', 'World a', 1200000, ''"),
        format!("'2026-12-23T12:31:00.000Z', '{B}', 'wrld_b', 'World b', 600000, ''"),
    ]);
    assert_eq!(b.rows("SELECT created_at, type, display_name, location, user_id, time FROM gamelog_join_leave LIMIT 2"), [
        format!("'2026-12-23T12:11:00.000Z', 'OnPlayerJoined', 'Friend 1', '{A}', '{}', 0", who(1)),
        format!("'2026-12-23T12:21:00.000Z', 'OnPlayerLeft', 'Friend 1', '{A}', '{}', 600000", who(1)),
    ]);
    // VRCX opened now reads on from the last row; a visit after it is its own.
    let mut more = lines.clone();
    more.extend([Line::Location(T + 70 * MIN, "a".into()), Line::Left(T + 80 * MIN)]);
    vrcx_starts(&b, &more, T + 81 * MIN);
    assert_eq!(game_log(&b), [3, 4, 1]);
    // Even a reading of the whole log adds nothing.
    read_on(&b, &more, 0);
    assert_eq!(game_log(&b), [3, 4, 1]);
    assert_eq!(b.rows("SELECT time FROM gamelog_location"), ["1200000", "600000", "600000"]);
}

#[test]
fn what_vrcx_will_read_from_the_log_is_left_to_it() {
    let mut b = Bench::new(Tool::Vrcx);
    // Its newest row is of an hour before, and the log was written after it.
    read_on(&b, &[Line::Location(T - HOUR, "c".into()), Line::Left(T - HOUR + MIN)], 0);
    let lines = two_visits(&mut b);
    b.read_log(T, T + 45 * MIN, None);
    b.logs = vec![(T / 1000, (T + 45 * MIN) / 1000)];
    b.now = T + HOUR;
    assert_eq!(b.wrote(), 0);
    vrcx_starts(&b, &lines, T + 2 * HOUR);
    assert_eq!(game_log(&b), [3, 4, 1]);
    b.now = T + 3 * HOUR;
    assert_eq!(b.wrote(), 0, "it has them now");
    assert_eq!(game_log(&b), [3, 4, 1]);
}

#[test]
fn a_day_after_vrcx_forgets_them_they_are_written() {
    let mut b = Bench::new(Tool::Vrcx);
    read_on(&b, &[Line::Location(T - HOUR, "c".into()), Line::Left(T - HOUR + MIN)], 0);
    let lines = two_visits(&mut b);
    b.read_log(T, T + 45 * MIN, None);
    b.logs = vec![(T / 1000, (T + 45 * MIN) / 1000)];
    b.now = T + HOUR;
    assert_eq!(b.wrote(), 0);
    b.now = T + 24 * HOUR;
    assert_eq!(b.wrote(), 7);
    vrcx_starts(&b, &lines, b.now);
    assert_eq!(game_log(&b), [3, 4, 1]);
}

#[test]
fn a_visit_that_goes_on_holds_back_what_vrcx_would_step_over() {
    let mut b = Bench::new(Tool::Vrcx);
    // The visit to "b" is open; "a" ended before it.
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[]);
    b.stay(Tool::N4n0, T + 31 * MIN, 600, "b", &[]);
    b.read_log(T, T + 45 * MIN, Some((T + 31 * MIN, "b")));
    b.checked();
    b.vrchat.set(true);
    b.logs = vec![(T / 1000, (T + 45 * MIN) / 1000)];
    b.now = T + 46 * MIN;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT world_id FROM gamelog_location"), ["'wrld_a'"]);
    // VRCX opened during the visit takes it whole from the log.
    vrcx_starts(&b, &[Line::Location(T + 10 * MIN, "a".into()), Line::Left(T + 30 * MIN), Line::Location(T + 31 * MIN, "b".into())], T + 47 * MIN);
    assert_eq!(b.rows("SELECT world_id FROM gamelog_location"), ["'wrld_a'", "'wrld_b'"]);
}

/// The visits VRCX is past: written, and where it reads on stays where it was.
#[test]
fn an_older_visit_is_written_and_never_sets_vrcx_back() {
    let mut b = Bench::new(Tool::Vrcx);
    let theirs = [Line::Location(T + 50 * MIN, "c".into()), Line::Join(T + 50 * MIN + 5_000, 9), Line::Left(T + 51 * MIN)];
    read_on(&b, &theirs, 0);
    let mut lines = two_visits(&mut b);
    b.read_log(T, T + 55 * MIN, None);
    b.logs = vec![(T / 1000, (T + 55 * MIN) / 1000)];
    b.now = T + 2 * HOUR;
    let position = |b: &Bench| b.rows("SELECT id, created_at FROM gamelog_location WHERE id = (SELECT max(id) FROM gamelog_location) UNION ALL SELECT id, created_at FROM gamelog_join_leave WHERE id = (SELECT max(id) FROM gamelog_join_leave)");
    let before = position(&b);
    assert_eq!(b.wrote(), 7);
    assert_eq!(position(&b), before, "the last rows are the tool's own");
    assert_eq!(b.rows("SELECT created_at, time FROM gamelog_location ORDER BY created_at"), ["'2026-12-23T12:10:00.000Z', 1200000", "'2026-12-23T12:31:00.000Z', 600000", "'2026-12-23T12:50:00.000Z', 60000"]);
    assert_eq!(b.count("gamelog_join_leave WHERE id < 1"), 4);
    assert_eq!(b.rows("SELECT type FROM gamelog_join_leave WHERE id < 1 AND display_name = 'Friend 1' ORDER BY id"), ["'OnPlayerJoined'", "'OnPlayerLeft'"], "in the order they happened");
    // What the person deletes of it stays deleted when VRCX reads on.
    b.db().execute_batch(&format!("DELETE FROM gamelog_location WHERE location = '{A}'")).unwrap();
    lines.extend(theirs);
    lines.extend([Line::Location(T + 130 * MIN, "a".into()), Line::Left(T + 140 * MIN)]);
    vrcx_starts(&b, &lines, T + 150 * MIN);
    assert_eq!(b.rows("SELECT created_at, id > 0 FROM gamelog_location ORDER BY created_at"), ["'2026-12-23T12:31:00.000Z', 0", "'2026-12-23T12:50:00.000Z', 1", "'2026-12-23T14:10:00.000Z', 1"]);
    b.now = T + 30 * HOUR;
    b.keeper = Keeper::default();
    assert_eq!(b.wrote(), 0);
}

/// A visit VRCX was opened in the middle of, and began reading there: what it lacks is written.
#[test]
fn a_visit_whose_beginning_vrcx_missed_is_made_whole() {
    let mut b = Bench::new(Tool::Vrcx);
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[(1, 60, 600), (2, 700, 100)]);
    b.read_log(T, T + 40 * MIN, None);
    b.logs = vec![(T / 1000, (T + 40 * MIN) / 1000)];
    let lines = [Line::Location(T + 10 * MIN, "a".into()), Line::Join(T + 11 * MIN, 1), Line::Leave(T + 21 * MIN, 1), Line::Join(T + 21 * MIN + 40_000, 2), Line::Leave(T + 23 * MIN + 20_000, 2), Line::Left(T + 30 * MIN)];
    read_on(&b, &lines, T + 15 * MIN);
    assert_eq!(game_log(&b), [0, 3, 0]);
    b.now = T + 48 * HOUR;
    assert_eq!(b.wrote(), 2, "its place, and who had come before");
    assert_eq!(game_log(&b), [1, 4, 0]);
}

#[test]
fn vrcx0_goes_on_from_its_place_in_the_log_and_gets_what_it_is_past() {
    for tool in LIKE_VRCX0 {
        let mut b = Bench::new(tool);
        b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogreplaycheckpoint', '{\"cursor\":{\"file_name\":\"output_log.txt\"}}')").unwrap();
        let lines = two_visits(&mut b);
        b.logs = vec![(T / 1000, (T + 45 * MIN) / 1000)];
        // Another computer's, the day before this computer's log began.
        b.stay(Tool::N4n0, T + 5 * HOUR, 600, "c", &[(3, 5, 100)]);
        b.now = T + 48 * HOUR;
        assert_eq!(b.wrote(), 3);
        assert_eq!(b.rows("SELECT l.world_id, o.user_id FROM gamelog_location l JOIN owners o ON o.id = l.owner_id"), [format!("'wrld_c', '{ME}'")]);
        assert_eq!(b.pass().standing, Standing::Waits(Wait::Reads));
        // It reads the second visit only, as when it had begun reading there, and is past the first then.
        read_on(&b, &lines, T + 30 * MIN + 30_000);
        assert_eq!(game_log(&b), [2, 4, 0]);
        b.now += HOUR;
        assert_eq!(b.wrote(), 4);
        assert_eq!(game_log(&b), [3, 6, 1]);
        assert_eq!(b.count("gamelog_location WHERE id < 1"), 0);
        read_on(&b, &lines, 0);
        assert_eq!(game_log(&b), [3, 6, 1]);
        assert_eq!(b.count("owners"), 1);
        assert_eq!(b.pass().standing, Standing::UpToDate);
    }
}

#[test]
fn vrcx0_rows_are_the_accounts_own_and_an_owner_it_has_is_used() {
    for tool in LIKE_VRCX0 {
        let mut b = Bench::new(tool);
        b.db().execute_batch(&format!("INSERT INTO owners (user_id) VALUES ('usr_other'), ('{ME}')")).unwrap();
        two_visits(&mut b);
        b.now = T + 48 * HOUR;
        assert_eq!(b.wrote(), 7);
        for t in ["gamelog_location", "gamelog_join_leave", "gamelog_video_play"] {
            assert_eq!(b.rows(&format!("SELECT DISTINCT owner_id FROM {t}")), ["2"]);
        }
    }
}

#[test]
fn a_tool_told_to_keep_no_game_log_gets_none() {
    for tool in BOTH {
        let mut b = Bench::new(tool);
        b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogdisabled', 'true')").unwrap();
        two_visits(&mut b);
        b.now = T + 48 * HOUR;
        assert_eq!(b.wrote(), 0);
    }
}

/// VRCX-0's logger writes what it logged itself while the app was closed, skipping the same value within two minutes.
#[test]
fn vrcx0s_logger_after_ours_adds_nothing() {
    let mut b = Bench::new(Tool::Vrcx0);
    b.journal(&[online(1, T + MIN, A), moved(1, T + 10 * MIN, A, B, 540)]);
    b.now = T + 30 * MIN;
    assert_eq!(b.wrote(), 2);
    for (at, from, to) in [(T + 10 * MIN + 40_000, A, B)] {
        b.db()
            .execute(
                &format!("INSERT INTO {U}_feed_gps (created_at, user_id, display_name, location, world_name, previous_location, time, group_name) SELECT ?1, ?2, 'Friend 1', ?3, '', ?4, 0, '' WHERE NOT EXISTS (SELECT 1 FROM {U}_feed_gps WHERE user_id = ?2 AND location = ?3 AND abs(julianday(created_at) - julianday(?1)) * 86400 <= 120)"),
                params![iso(at), who(1), to, from],
            )
            .unwrap();
    }
    assert_eq!(b.count(&format!("{U}_feed_gps")), 1);
}

#[test]
fn a_worlds_name_is_kept_as_the_tool_keeps_it() {
    assert_eq!(super::super::vrcx::plain_name("Bar ＆  Grill ＃1 "), "Bar & Grill #1");
}

#[test]
fn the_reading_starts_before_what_is_near_and_not_at_the_first_row() {
    let b = Bench::new(Tool::Vrcx);
    let db = b.db();
    db.execute_batch(&format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000) INSERT INTO {U}_feed_gps (created_at) SELECT strftime('%Y-%m-%dT%H:%M:%S.000Z', {} + i * 60, 'unixepoch') FROM n", T / 1000)).unwrap();
    let near = |i: i64| super::super::vrcx::first_near(&db, &format!("{U}_feed_gps"), &iso(T + i * MIN)).unwrap();
    assert!((40_000..=80_000).contains(&near(99_000)), "{}", near(99_000));
    assert!(near(50_000) <= 30_001 && near(1) < 1);
}

#[test]
fn a_visit_not_surely_over_holds_no_later_one_back() {
    let mut b = Bench::new(Tool::Vrcx);
    // Another computer's, whose record may still grow; then one of this computer, over as its log says.
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[]);
    b.stay(Tool::N4n0, T + 35 * MIN, 300, "b", &[]);
    b.read_log(T + 34 * MIN, T + 45 * MIN, None);
    b.logs = vec![((T + 34 * MIN) / 1000, (T + 45 * MIN) / 1000)];
    b.now = T + 46 * MIN;
    assert_eq!(b.wrote(), 1);
    b.now = T + 61 * MIN;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT world_id, id > 0 FROM gamelog_location ORDER BY created_at"), ["'wrld_a', 1", "'wrld_b', 0"], "the later one did not take the first one's place as the last");
}

/// VRCX-0-Nanashi keeps whole seconds in columns of numbers (its migration 1), so that nothing of ours may be text.
#[test]
fn nanashis_times_are_numbers_as_its_own() {
    let mut b = Bench::new(Tool::Vrcx0Nanashi);
    b.journal(&[online(1, T + MIN + 789, A), moved(1, T + 10 * MIN, A, B, 540), status(1, T + 11 * MIN, ("active", "hi"), ("busy", "no")), invite(2, T + 12 * MIN, "not_1")]);
    two_visits(&mut b);
    b.now = T + 48 * HOUR;
    assert_eq!(b.wrote(), 11);
    let db = b.db();
    for t in ["gamelog_location", "gamelog_join_leave", "gamelog_video_play"].into_iter().map(str::to_string).chain(["feed_gps", "feed_online_offline", "feed_status", "notifications"].map(|t| format!("{U}_{t}"))) {
        let kinds: String = db.query_row(&format!("SELECT group_concat(DISTINCT typeof(created_at)) FROM {t}"), [], |r| r.get(0)).unwrap();
        assert_eq!(kinds, "integer", "{t}");
    }
    assert_eq!(db.query_row(&format!("SELECT created_at FROM {U}_feed_online_offline"), [], |r| r.get::<_, i64>(0)).unwrap(), (T + MIN) / 1000);
    // Its counters of changes and deletions stay as they were: rows put in do not move them.
    assert_eq!(b.rows("SELECT value FROM gamelog_revision"), ["0"]);
    // What it reads from the log itself is the same row, by its own rule.
    b.keeper = Keeper::default();
    assert_eq!(b.wrote(), 0);
}

/// A trigger that is not its own keeps N4N0 out, also one that only looks like it.
#[test]
fn only_nanashis_own_triggers_are_known() {
    let odd = "CREATE TRIGGER gamelog_location_revision_insert AFTER INSERT ON gamelog_location BEGIN UPDATE gamelog_revision SET value = value + 1 WHERE id = 1; END";
    let more = "DROP TRIGGER gamelog_location_revision_update; CREATE TRIGGER gamelog_location_revision_update AFTER UPDATE ON gamelog_location BEGIN DELETE FROM gamelog_location; END";
    for sql in [odd, more] {
        let mut b = Bench::new(Tool::Vrcx0Nanashi);
        b.db().execute_batch(sql).unwrap();
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Layout));
        assert_eq!(b.count(&format!("{U}_feed_online_offline")), 0);
    }
    // VRCX-0 has none.
    let mut b = Bench::new(Tool::Vrcx0);
    b.db().execute_batch("CREATE TABLE gamelog_revision (id INTEGER, value INTEGER); CREATE TRIGGER gamelog_location_revision_update AFTER UPDATE ON gamelog_location BEGIN UPDATE gamelog_revision SET value = value + 1 WHERE id = 1; END").unwrap();
    b.journal(&[online(1, T + MIN, A)]);
    b.now = T + HOUR;
    assert_eq!(b.pass().standing, Standing::Cannot(Why::Layout));
}

/// The forks of VRCX that keep its file: their number of the tables' version is behind, the tables written to are the same.
#[test]
fn vrcxs_forks_are_written_like_vrcx_and_an_unknown_version_is_not() {
    for (version, known) in [("16", true), ("17", true), ("18", true), ("15", false), ("19", false)] {
        let mut b = Bench::new(Tool::Vrcx);
        b.db().execute("UPDATE configs SET value = ?1 WHERE key = 'config:vrcx_databaseversion'", [version]).unwrap();
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        let done = b.pass();
        assert_eq!((done.wrote, done.standing), if known { (1, Standing::UpToDate) } else { (0, Standing::Cannot(Why::Layout)) }, "{version}");
    }
}
