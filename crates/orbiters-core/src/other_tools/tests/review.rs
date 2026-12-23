//! What the review of the first version found, each as it was shown there.

use super::*;

const EACH: [Tool; 3] = TOOLS;

/// SQLite's own word on the whole file, as anyone opening it would get it.
fn sound_now(b: &Bench) -> bool {
    b.db().query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).is_ok_and(|s| s == "ok")
}

fn log_bytes(b: &Bench) -> u64 {
    std::fs::metadata(format!("{}-wal", b.found.path.display())).map_or(0, |m| m.len())
}

fn friends(b: &Bench) -> i64 {
    match b.found.tool {
        Tool::Vrcnext => b.count("friend_events"),
        _ => b.count(&format!("{U}_feed_gps")) + b.count(&format!("{U}_feed_online_offline")),
    }
}

fn visits(b: &Bench) -> i64 {
    b.count(if b.found.tool == Tool::Vrcnext { "events WHERE type = 'instance_join'" } else { "gamelog_location" })
}

/// Someone coming online, going elsewhere, and going offline.
fn day(b: &mut Bench, n: u8) {
    let t = b.now;
    b.journal(&[online(n, t + MIN, A), moved(n, t + 10 * MIN, A, B, 540), offline(n, t + 20 * MIN, B, 600)]);
    b.now += 30 * MIN;
}

/// The tool opens, and closes ten minutes later.
fn tool_opens(b: &mut Bench) {
    b.runs.set(Some(true));
    for _ in 0..10 {
        b.pass();
        b.now += MIN;
    }
    b.runs.set(Some(false));
}

/// 1. The person's own older copy, put where the present file is, is what they get.
#[test]
fn an_own_copy_put_back_by_hand_is_not_damaged_by_a_log_of_ours() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        // Years of rows, so that ours change pages the copy has otherwise.
        for n in 0..40 {
            day(&mut b, n);
        }
        b.wrote();
        b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        let copy = std::fs::read(&b.found.path).unwrap();
        let had = friends(&b);
        for n in 40..90 {
            day(&mut b, n);
            b.wrote();
        }
        assert_eq!(log_bytes(&b), 0, "{tool:?}: what the tool leaves when it closes");
        std::fs::write(&b.found.path, &copy).unwrap();
        assert!(sound_now(&b), "{tool:?}");
        assert_eq!(friends(&b), had, "{tool:?}: the copy, and nothing else");
    }
}

/// 1. Orbiters ends between the commit and the log taken in: the next pass does it, also with the switch turned off meanwhile.
#[test]
fn a_log_left_by_an_end_right_after_the_commit_goes_in_at_the_next_pass() {
    for tool in EACH {
        for on in [true, false] {
            let mut b = Bench::new(tool);
            day(&mut b, 1);
            b.ends_after_commit();
            // Opening the file here would take the log in: only its length is looked at.
            assert!(log_bytes(&b) > 0, "it ended right after the commit");
            b.now += MIN;
            let runs = b.runs.get();
            b.pass_with(on, &|_| runs);
            assert_eq!(log_bytes(&b), 0, "{tool:?}, on: {on}");
            assert!(sound_now(&b) && friends(&b) > 0);
        }
    }
}

/// 1. A long log the tool itself left goes in with a write of ours; a tool that starts meanwhile is left with it, unharmed.
#[test]
fn a_long_log_of_the_tools_goes_in_unless_the_tool_starts() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.leave_a_log(12);
        let was = log_bytes(&b);
        assert!(was > 8 << 20);
        b.now += HOUR;
        b.wrote();
        assert_eq!(log_bytes(&b), was, "nothing to write: it is the tool's");
        day(&mut b, 1);
        let started = std::rc::Rc::new(Cell::new(false));
        let s = started.clone();
        at(At::Committed, move || s.set(true));
        b.pass_with(true, &move |_| Some(started.get()));
        HOOK.with_borrow_mut(|h| *h = None);
        assert!(log_bytes(&b) >= was, "{tool:?}: the tool takes it in itself");
        b.now += HOUR;
        b.wrote();
        assert_eq!(log_bytes(&b), 0, "{tool:?}: closed again, it is taken in");
        assert!(sound_now(&b) && friends(&b) > 0);
        assert_eq!(b.count("filler"), 12);
    }
}

/// 2.
#[test]
fn restoring_twice_does_not_lose_what_the_tool_wrote_since() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        day(&mut b, 1);
        b.wrote();
        b.db().execute_batch("CREATE TABLE only_here (x); INSERT INTO only_here VALUES (1)").unwrap();
        for _ in 0..2 {
            b.restore_first();
            b.now += MIN;
        }
        let kept = b.copies_with("only_here");
        assert_eq!(kept, 1, "{tool:?}: the state before the first press is still kept");
        for _ in 0..4 {
            b.restore_first();
        }
        assert_eq!(b.replaced(), 3, "the last three, also of the same second");
    }
}

/// 3.
#[test]
fn a_copy_without_anything_of_n4n0s_is_there_after_weeks() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        for d in 1..12 {
            day(&mut b, d);
            b.wrote();
            b.now += 24 * HOUR;
        }
        b.restore_first();
        assert_eq!(friends(&b), 0, "{tool:?}");
    }
}

/// 4. A quiet world, someone asleep: VRChat runs and its log says nothing for hours.
#[test]
fn a_visit_goes_on_as_long_as_vrchat_runs_however_silent_its_log() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.checked();
        b.stay(Tool::N4n0, T + 10 * MIN, 20 * 60, "a", &[]);
        b.read_log(T, T + 30 * MIN, Some((T + 10 * MIN, "a")));
        b.vrchat.set(true);
        b.now = T + 5 * HOUR;
        assert_eq!((b.pass().wrote, visits(&b)), (0, 0), "{tool:?}: it goes on");
        b.stays_on("a", T + 10 * MIN, 5 * 3600);
        b.read_log(T, T + 5 * HOUR + 10 * MIN, None);
        b.vrchat.set(false);
        b.now = T + 5 * HOUR + 20 * MIN;
        assert_eq!((b.wrote(), visits(&b)), (1, 1));
        let length = if tool == Tool::Vrcnext { "SELECT total_seconds FROM world_tracking" } else { "SELECT time / 1000 FROM gamelog_location" };
        assert_eq!(b.rows(length), ["18000"], "{tool:?}: with its whole length");
    }
}

/// 4. VRChat closed without a word, and N4N0 has not read the end of its log yet.
#[test]
fn a_visit_is_not_over_before_its_log_was_read_to_the_end() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.stay(Tool::N4n0, T + 10 * MIN, 20 * 60, "a", &[]);
        b.read_log(T, T + 30 * MIN, Some((T + 10 * MIN, "a")));
        b.logs = vec![(T / 1000, (T + 60 * MIN) / 1000)];
        b.now = T + 90 * MIN;
        assert_eq!(b.pass().wrote, 0, "{tool:?}");
        b.stays_on("a", T + 10 * MIN, 50 * 60);
        b.read_log(T, T + 60 * MIN, Some((T + 10 * MIN, "a")));
        b.now += 11 * MIN;
        assert_eq!(b.wrote(), 1, "{tool:?}: read to its end, and VRChat is gone");
    }
}

/// 4. The last visit of another computer: silence there says nothing for a day.
#[test]
fn another_computers_last_visit_waits_for_the_next_one_or_a_day() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.stay(Tool::N4n0, T + 10 * MIN, 20 * 60, "a", &[]);
        b.now = T + 5 * HOUR;
        assert_eq!(b.pass().wrote, 0, "{tool:?}");
        b.stay(Tool::N4n0, T + 4 * HOUR, 60, "b", &[]);
        assert_eq!(b.wrote(), 1, "{tool:?}: another one began since");
        b.now = T + 29 * HOUR;
        assert_eq!(b.wrote(), 1);
    }
}

/// 5.
#[test]
fn a_row_of_a_wrong_clock_holds_nothing_back() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[online(1, T + 400 * 24 * HOUR, A), invite(2, T + 400 * 24 * HOUR, "not_1")]);
        day(&mut b, 3);
        assert!(b.wrote() > 0, "{tool:?}");
        b.journal(&[invite(4, b.now, "not_2")]);
        b.now += 25 * HOUR;
        assert_eq!(b.wrote(), 1, "{tool:?}: and no invite");
    }
}

/// 6. Two accounts, one database: turned off (or restored) under one, nothing of before comes back under the other.
#[test]
fn turning_off_under_one_account_starts_every_account_anew() {
    let mut b = Bench::new(Tool::Vrcnext);
    let mut other = b.another_account();
    b.swap(&mut other);
    b.pass();
    day(&mut b, 1);
    assert!(b.wrote() > 0);
    b.swap(&mut other);
    // Restored under the first account: its switch is off then.
    b.restore_first();
    b.pass_with(false, &|_| Some(false));
    assert_eq!(friends(&b), 0);
    b.swap(&mut other);
    let t = b.now;
    b.journal(&[online(2, t + MIN, A)]);
    b.now += HOUR;
    b.swap(&mut other);
    b.pass();
    b.swap(&mut other);
    b.now += HOUR;
    assert_eq!((b.wrote(), friends(&b)), (0, 0), "neither what was taken out nor what happened while it was off");
}

/// 7. With the tool's own statements for deleting.
#[test]
fn what_the_person_deletes_in_the_tool_stays_deleted() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.stay(Tool::N4n0, T + 10 * MIN, 3600, "a", &[]);
        b.read_log(T, T + 2 * HOUR, None);
        b.now = T + 3 * HOUR;
        assert_eq!(b.wrote(), 1);
        tool_opens(&mut b);
        b.db().execute_batch(&if tool == Tool::Vrcnext { "DELETE FROM events WHERE type = 'instance_join'".to_string() } else { format!("DELETE FROM gamelog_location WHERE location = '{A}'") }).unwrap();
        let t = b.now;
        b.journal(&[online(3, t + MIN, A)]);
        b.now += HOUR;
        assert_eq!(b.wrote(), 1, "{tool:?}: the friend alone");
        assert_eq!(visits(&b), 0);
        if tool == Tool::Vrcnext {
            assert_eq!(b.rows("SELECT total_seconds, visit_count FROM world_tracking"), ["3600, 1"], "one visit, counted once");
        }
    }
}

/// 7. The other way round: an older database is seen as one, also when Orbiters was closed meanwhile and the tool may have been open.
#[test]
fn an_older_database_is_told_from_a_deletion() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let old = std::fs::read(&b.found.path).unwrap();
        b.stay(Tool::N4n0, T + 10 * MIN, 3600, "a", &[(1, 60, 600)]);
        b.read_log(T, T + 2 * HOUR, None);
        b.now = T + 3 * HOUR;
        assert!(b.wrote() > 0);
        std::fs::write(&b.found.path, &old).unwrap();
        b.keeper = Keeper::default();
        b.now += HOUR;
        assert!(b.wrote() > 0, "{tool:?}");
        assert_eq!(visits(&b), 1);
        if tool == Tool::Vrcnext {
            assert_eq!(b.rows("SELECT total_seconds, visit_count FROM world_tracking"), ["3600, 1"]);
        }
    }
}

/// 8 a. As `OnWsFriendLocation` keeps the row open.
#[test]
fn another_instance_of_the_same_world_is_the_same_place() {
    let mut b = Bench::new(Tool::Vrcnext);
    let other = "wrld_a:8~region(eu)";
    b.journal(&[online(1, T, "private"), moved(1, T + MIN, "private", A, 60), moved(1, T + 10 * MIN, A, other, 540), moved(1, T + 180 * MIN, other, B, 10_200)]);
    b.now = T + 4 * HOUR;
    b.wrote();
    assert_eq!(b.rows("SELECT world_id, left_at FROM friend_events WHERE type = 'friend_gps' ORDER BY timestamp"), ["'wrld_a', '2026-12-23T15:00:00.0000000Z'", "'wrld_b', NULL"]);
}

/// 8 b. What another computer saw arrives after later moves were written: each place ends with the friend's next one.
#[test]
fn a_place_that_arrives_late_ends_where_the_next_one_began() {
    let mut b = Bench::new(Tool::Vrcnext);
    let c = "wrld_c:7~region(eu)";
    b.journal(&[online(1, T, "private"), moved(1, T + 10 * MIN, "private", A, 600), moved(1, T + 60 * MIN, c, B, 1800)]);
    b.now = T + 2 * HOUR;
    b.wrote();
    b.journal(&[moved(1, T + 30 * MIN, A, c, 1200)]);
    b.now = T + 3 * HOUR;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT world_id, left_at FROM friend_events WHERE type = 'friend_gps' ORDER BY timestamp"), [
        "'wrld_a', '2026-12-23T12:30:00.0000000Z'",
        "'wrld_c', '2026-12-23T13:00:00.0000000Z'",
        "'wrld_b', NULL",
    ]);
}

/// 9.
#[test]
fn a_moved_vrcx_database_that_is_away_has_no_stand_in() {
    let mut b = Bench::new(Tool::Vrcx);
    let (config, away) = (b.dir().join("VRCX.json"), b.dir().join("drive").join("VRCX.sqlite3"));
    std::fs::write(&config, serde_json::json!({ "VRCX_DatabaseLocation": away }).to_string()).unwrap();
    let usual = b.found.path.clone();
    let found = vrcx_database(&config, &usual);
    assert_ne!(found.as_deref(), Some(usual.as_path()), "the old file at the usual place is left alone");
    b.found.path = found.expect("the tool is still there to speak of");
    day(&mut b, 1);
    assert_eq!(b.pass().standing, Standing::Cannot(Why::Away));
    assert!(!away.exists());
    // There again: what happened meanwhile goes in.
    std::fs::create_dir_all(away.parent().unwrap()).unwrap();
    make(Tool::Vrcx, &away);
    assert!(b.wrote() > 0);
    std::fs::write(&config, "{\"VRCX_DatabaseLocation\":\"\"}").unwrap();
    assert_eq!(vrcx_database(&config, &usual), Some(usual));
}

/// 10.
#[test]
fn a_backlog_goes_in_piece_by_piece() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let many: Vec<Event> = (0..1000).map(|i| moved((i % 100) as u8, T + MIN + i * 1000, &format!("wrld_{}:7", i - 100), &format!("wrld_{i}:7"), 1)).collect();
        b.journal(&many);
        b.now = T + HOUR;
        let commits = std::rc::Rc::new(Cell::new(0));
        let c = commits.clone();
        at_commit(move || c.set(c.get() + 1));
        assert_eq!(b.wrote(), 1000, "{tool:?}: all of it in one pass");
        assert!(commits.get() >= 5, "{tool:?}: {} writes", commits.get());
        if tool == Tool::Vrcnext {
            assert_eq!(b.count("friend_events WHERE left_at IS NULL"), 100, "each place but the last is over, across the pieces");
        }
        b.keeper = Keeper::default();
        assert_eq!(b.wrote(), 0);
    }
}

/// 10. A piece that takes too long is taken back and made smaller.
#[test]
fn a_piece_that_holds_the_lock_too_long_is_made_smaller() {
    let mut b = Bench::new(Tool::Vrcx);
    let many: Vec<Event> = (0..400).map(|i| moved((i % 100) as u8, T + MIN + i * 1000, &format!("wrld_{}:7", i - 100), &format!("wrld_{i}:7"), 1)).collect();
    b.journal(&many);
    b.now = T + HOUR;
    let tx = b.store.unchecked_transaction().unwrap();
    let plan = Plan { ops: (0..50).map(|_| Op { sql: "INSERT INTO configs VALUES (hex(randomblob(8)), '')".into(), values: Vec::new(), entry: None, anchor: None }).collect(), ..Default::default() };
    let world = World { runs: &|_| Some(false), free: &|_| None, backups: PathBuf::new(), logs: Vec::new(), vrchat: &|| false, now: 0 };
    assert!(write(&tx, &plan, Tool::Vrcx, &world, Some(Duration::ZERO)).unwrap().is_none(), "given up before anything of it can stay");
    drop(tx);
    b.keeper.most.insert(Tool::Vrcx as i64, 50);
    let commits = std::rc::Rc::new(Cell::new(0));
    let c = commits.clone();
    at_commit(move || c.set(c.get() + 1));
    assert_eq!(b.wrote(), 400);
    assert!(commits.get() >= 8, "{}", commits.get());
}

/// 11.
#[test]
fn the_first_check_is_not_made_beside_vrchat_and_stops_for_the_tool() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.db().execute_batch("CREATE TABLE filler (a INTEGER PRIMARY KEY, b TEXT); CREATE INDEX filler_b ON filler (b); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400000) INSERT INTO filler SELECT i, hex(i * 7919) FROM n; PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        day(&mut b, 1);
        b.vrchat.set(true);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Playing), "{tool:?}");
        b.vrchat.set(false);
        // Closed at the first looks, open from the third: that is while the file is read.
        let looks = Cell::new(0);
        let began = std::time::Instant::now();
        let done = b.pass_with(true, &|_| {
            looks.set(looks.get() + 1);
            Some(looks.get() > 2)
        });
        assert_eq!(done.standing, Standing::Open, "{tool:?}");
        assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
        assert!(!b.dir().join("backups").exists(), "{tool:?}: it stopped in the check, before the copy");
        assert!(b.wrote() > 0);
    }
}

/// 11. The tool was open under another account: it wrote nothing for this one.
#[test]
fn the_time_the_tool_ran_under_another_account_is_not_covered() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.runs.set(Some(true));
        for m in 0..=60 {
            b.now = T + m * MIN;
            b.pass();
        }
        b.runs.set(Some(false));
        b.journal(&[online(1, T + 30 * MIN, A)]);
        b.now = T + 2 * HOUR;
        assert_eq!(b.wrote(), 1, "{tool:?}");
    }
}

/// 11. As `OnWsFriendOnline` and `OnWsFriendLocation` write it.
#[test]
fn coming_online_in_a_world_is_one_row_for_vrcnext() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.journal(&[online(1, T + MIN, A), moved(1, T + 2 * MIN, A, "wrld_a:9", 60), online(2, T + MIN, ""), moved(2, T + 2 * MIN, "", A, 0)]);
    b.now = T + HOUR;
    b.wrote();
    let w = |n| format!("'{}'", who(n));
    assert_eq!(b.rows("SELECT friend_id, type FROM friend_events ORDER BY friend_id, timestamp"), [format!("{}, 'friend_online'", w(1)), format!("{}, 'friend_online'", w(2)), format!("{}, 'friend_gps'", w(2))]);
}

/// 12.
#[test]
fn up_to_date_is_said_only_when_nothing_waits() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        assert_eq!(b.pass().standing, Standing::UpToDate);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + 2 * MIN;
        for _ in 0..2 {
            assert_eq!(b.pass().standing, Standing::Waits(Wait::Soon), "{tool:?}: also when it is only looked at");
        }
        b.now = T + HOUR;
        assert_eq!(b.pass().standing, Standing::UpToDate);
        b.stay(Tool::N4n0, T + 50 * MIN, 600, "a", &[]);
        b.read_log(T, T + HOUR, Some((T + 50 * MIN, "a")));
        b.vrchat.set(true);
        assert_eq!(b.pass().standing, Standing::Waits(Wait::Visit), "{tool:?}");
        b.vrchat.set(false);
        b.now = T + 90 * MIN;
        if tool == Tool::Vrcnext {
            b.wrote();
            b.journal(&[invite(1, T + 80 * MIN, "not_1")]);
            assert_eq!(b.pass().standing, Standing::Waits(Wait::Invites));
            continue;
        }
        // VRChat's log goes on after the tool's last row: it reads the visit there by itself.
        b.db().execute("INSERT INTO gamelog_event (created_at, data) VALUES (?1, '')", [iso(T + 40 * MIN)]).unwrap();
        b.logs = vec![(T / 1000, (T + 70 * MIN) / 1000)];
        b.read_log(T, T + 70 * MIN, None);
        assert_eq!(b.pass().standing, Standing::Waits(Wait::Reads), "{tool:?}");
        b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogdisabled', 'true')").unwrap();
        assert_eq!(b.pass().standing, Standing::Waits(Wait::GameLogOff), "{tool:?}: the person can turn it on");
    }
}

fn program(pid: u32, name: &str, args: Option<&str>) -> place::Program {
    place::Program { pid, name: name.into(), args: args.map(Into::into) }
}

/// VRCX is several processes of one name, and any of them is VRCX.
#[test]
fn vrcx_runs_while_any_of_its_processes_does() {
    let vrcx = [program(10, "VRCX.exe", Some("--startup")), program(11, "VRCX.exe", Some("--type=renderer")), program(12, "VRCX.exe", None)];
    for left in 0..3 {
        assert!(place::runs_in(Tool::Vrcx, &vrcx[left..]));
        assert!(!place::runs_in(Tool::Vrcx0, &vrcx[left..]) && !place::runs_in(Tool::Vrcnext, &vrcx[left..]));
    }
    assert!(!place::runs_in(Tool::Vrcx, &[program(1, "explorer.exe", None), program(2, "VRChat.exe", None)]));
}

/// VRCNext's second process watches the first (`WatchdogRunner.cs`): left alone it writes nothing.
#[test]
fn vrcnexts_watchdog_alone_is_not_vrcnext() {
    let (main, dog) = (program(20, "VRCNext.exe", Some("--minimized")), program(21, "VRCNext.exe", Some(" --watchdog 20 \"C:\\x y\\s.txt\" C:\\crash")));
    assert!(place::runs_in(Tool::Vrcnext, &[main.clone(), dog.clone()]));
    assert!(!place::runs_in(Tool::Vrcnext, std::slice::from_ref(&dog)));
    // The number it watches belongs to another program by now.
    assert!(!place::runs_in(Tool::Vrcnext, &[dog.clone(), program(20, "notepad.exe", None)]));
    // What cannot be read counts as the tool.
    assert!(place::runs_in(Tool::Vrcnext, &[program(21, "VRCNext.exe", None)]));
    assert!(place::runs_in(Tool::Vrcnext, &[program(21, "VRCNext.exe", Some("--watchdog"))]));
    assert!(place::runs_in(Tool::Vrcnext, &[dog, program(30, "VRCNext.exe", Some("--vr-subprocess"))]));
}

#[test]
fn vrcx0_is_told_from_vrcx_whatever_the_case() {
    for name in ["vrcx-0.exe", "VRCX-0.exe", "Vrcx-0-Logger.exe"] {
        assert!(place::runs_in(Tool::Vrcx0, &[program(1, name, None)]) && !place::runs_in(Tool::Vrcx, &[program(1, name, None)]), "{name}");
    }
    for name in ["vrcx.exe", "VRCX.EXE"] {
        assert!(place::runs_in(Tool::Vrcx, &[program(1, name, None)]) && !place::runs_in(Tool::Vrcx0, &[program(1, name, None)]), "{name}");
    }
}
