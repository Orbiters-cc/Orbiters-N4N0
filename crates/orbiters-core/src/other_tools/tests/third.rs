//! What the last review of the first release found, a test for each, by its numbers.

use super::*;

const EACH: [Tool; 4] = TOOLS;

/// B1. The computer started with its clock hours ahead, VRCNext and Orbiters with it, and a minute later the clock was right.
#[test]
fn b1_a_run_begun_under_a_clock_ahead_covers_nothing_yet_to_come() {
    for found_running in [true, false] {
        let mut b = Bench::new(Tool::Vrcnext);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        assert_eq!(b.wrote(), 1);
        // Orbiters is started again; VRCNext was used meanwhile.
        b.keeper = Keeper::default();
        b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T13:30:00.0000000Z', 'usr_x')").unwrap();
        let right = T + 2 * HOUR;
        b.now = right + 8 * HOUR;
        b.runs.set(Some(found_running));
        b.pass();
        b.now = right + MIN;
        b.runs.set(Some(true));
        b.pass();
        b.now += 5 * MIN;
        b.runs.set(Some(false));
        b.pass();
        let before = b.count("friend_events");
        for i in 0..14 {
            b.now += 30 * MIN;
            b.journal(&[online(2 + i, b.now - 20 * MIN, A)]);
            b.pass();
        }
        b.now += HOUR;
        b.pass();
        assert_eq!(b.count("friend_events") - before, 14, "found running: {found_running}");
    }
}

/// B1. What is left of what was noted once nothing may lie ahead.
#[test]
fn b1_what_is_noted_ends_now_at_the_latest() {
    let run = |from, to, around, sure| Ran { from, to, sure, files: String::new(), writes: true, around, unseen: false };
    let mut s = State { floor: 50, ran: vec![run(10, 20, (5, 25), Some((5, 25))), run(30, 200, (25, 250), Some((30, 200))), run(150, 180, (0, 0), None)], ..State::default() };
    assert!(s.not_after(100));
    assert_eq!(s.ran, [run(10, 20, (5, 25), Some((5, 25))), run(30, 100, (25, 100), Some((30, 100)))]);
    assert_eq!(s.floor, 50);
    assert!(!s.not_after(100), "nothing more to cut");
    assert!(s.not_after(40) && s.floor == 40);
}

/// B2. VRCX-0 with its place in the log saved deletes only entries whose number is above 0 (`gameLogPersistenceRepository.ts`), and reads on
/// from that place whatever its rows say.
#[test]
fn b2_vrcx0_can_delete_the_people_of_our_visits() {
    let mut b = Bench::new(Tool::Vrcx0);
    b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogreplaycheckpoint', '{\"cursor\":{\"file_name\":\"output_log.txt\"}}')").unwrap();
    b.db().execute_batch(&format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ('{}', 'wrld_c:1', 'wrld_c', 60000)", iso(T + 20 * HOUR))).unwrap();
    // Another computer's, before and after the tool's newest row; the one between them is in this computer's log.
    b.stay(Tool::N4n0, T + HOUR, 600, "a", &[(1, 5, 100)]);
    b.stay(Tool::N4n0, T + 21 * HOUR, 600, "b", &[]);
    b.stay(Tool::N4n0, T + 25 * HOUR, 600, "a", &[(2, 5, 100)]);
    b.video(Tool::N4n0, T + 25 * HOUR + MIN, "https://example.com/v");
    b.stay(Tool::N4n0, T + 26 * HOUR, 600, "d", &[]);
    b.logs = vec![((T + 19 * HOUR) / 1000, (T + 22 * HOUR) / 1000)];
    b.read_log(T + 19 * HOUR, T + 22 * HOUR, None);
    b.now = T + 27 * HOUR;
    let d = b.pass();
    assert!(d.wrote == 7 && matches!(d.standing, Standing::Waits(_)), "{d:?}");
    for t in ["gamelog_location", "gamelog_join_leave", "gamelog_video_play"] {
        assert_eq!(b.count(&format!("{t} WHERE id < 1")), 0, "{t}");
    }
    // Ours of later on do not say VRCX-0 is past the one it is still to read.
    b.keeper = Keeper::default();
    b.now += HOUR;
    let d = b.pass();
    assert!(d.wrote == 0 && matches!(d.standing, Standing::Waits(_)), "{d:?}");
    assert_eq!(b.count("gamelog_location WHERE world_id = 'wrld_b'"), 0);
    assert_eq!(b.db().execute("DELETE FROM gamelog_join_leave WHERE id > 0", []).unwrap(), 4);
    b.now += HOUR;
    b.pass();
    assert_eq!(b.count("gamelog_join_leave"), 0, "deleted stays deleted");
}

/// B2. A saved place VRCX-0 cannot read is none: it goes by its newest row then, as VRCX does.
#[test]
fn b2_a_place_vrcx0_cannot_read_is_none() {
    let mut b = Bench::new(Tool::Vrcx0);
    b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogreplaycheckpoint', '{')").unwrap();
    b.db().execute_batch(&format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ('{}', 'wrld_c:1', 'wrld_c', 60000)", iso(T + 20 * HOUR))).unwrap();
    b.stay(Tool::N4n0, T + HOUR, 600, "a", &[]);
    b.now = T + 26 * HOUR;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT location FROM gamelog_location ORDER BY id DESC LIMIT 1"), ["'wrld_c:1'"]);
}

/// Where VRCX reads on from (`getLastDateGameLogDatabase`).
fn reads_from(b: &Bench) -> Vec<String> {
    b.rows("SELECT max(a) FROM (SELECT * FROM (SELECT created_at a FROM gamelog_location ORDER BY id DESC LIMIT 1) UNION ALL SELECT * FROM (SELECT created_at FROM gamelog_join_leave ORDER BY id DESC LIMIT 1) UNION ALL SELECT * FROM (SELECT created_at FROM gamelog_video_play ORDER BY id DESC LIMIT 1))")
}

/// B3. Another computer's visit, newer than what VRCX is still to read here, with people or a video, and VRCX has never logged such a line.
#[test]
fn b3_a_table_without_a_row_of_its_own_does_not_move_where_vrcx_reads_on() {
    for tool in [Tool::Vrcx, Tool::Vrcx0] {
        for video in [true, false] {
            let mut b = Bench::new(tool);
            let row = |at: i64, world: &str| format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ('{}', 'wrld_{world}:7~region(eu)', 'wrld_{world}', 600000)", iso(at));
            b.db().execute_batch(&row(T + 8 * HOUR, "c")).unwrap();
            b.stay(Tool::N4n0, T + 9 * HOUR, 600, "a", &[]);
            b.stay(Tool::N4n0, T + 11 * HOUR, 600, "b", if video { &[] } else { &[(1, 60, 100)] });
            if video {
                b.video(Tool::N4n0, T + 11 * HOUR + MIN, "https://example.com/v");
            }
            b.stay(Tool::N4n0, T + 12 * HOUR, 600, "d", &[]);
            b.logs = vec![((T + 7 * HOUR) / 1000, (T + 10 * HOUR) / 1000)];
            b.read_log(T + 7 * HOUR, T + 10 * HOUR, None);
            b.now = T + 13 * HOUR;
            let from = reads_from(&b);
            let d = b.pass();
            assert_eq!(reads_from(&b), from, "{tool:?}, video {video}");
            assert!(d.wrote == 0 && matches!(d.standing, Standing::Waits(_)), "{tool:?}, video {video}: {d:?}");
            // VRCX read its log and is past it: nothing is missing in the end.
            b.db().execute_batch(&format!("{}; {}", row(T + 9 * HOUR, "a"), row(T + 14 * HOUR, "c"))).unwrap();
            b.now = T + 15 * HOUR;
            assert_eq!(b.wrote(), if video { 2 } else { 3 }, "{tool:?}, video {video}");
            assert_eq!(b.count("gamelog_location"), 4);
        }
    }
}

/// C2. A database file of 0 bytes is a damaged one, and a copy put back is a good one.
#[test]
fn c2_an_emptied_file_is_damaged_and_can_be_put_back() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        assert!(b.wrote() > 0);
        std::fs::write(&b.found.path, b"").unwrap();
        for end in ["-wal", "-shm"] {
            let mut p = b.found.path.clone().into_os_string();
            p.push(end);
            let _ = std::fs::remove_file(p);
        }
        for _ in 0..2 {
            b.now += MIN;
            assert_eq!(b.pass().standing, Standing::Cannot(Why::Damaged), "{tool:?}");
        }
        b.restore_first();
        b.now += MIN;
        assert!(matches!(b.pass().standing, Standing::UpToDate | Standing::Waits(_)), "{tool:?}");
    }
}
