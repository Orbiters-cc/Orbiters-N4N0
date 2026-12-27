//! What the second review found, a test for each, by its numbers.

use super::*;

const EACH: [Tool; 4] = TOOLS;

fn visits(b: &Bench) -> i64 {
    b.count(if b.found.tool == Tool::Vrcnext { "events WHERE type = 'instance_join'" } else { "gamelog_location" })
}

fn friends(b: &Bench) -> i64 {
    match b.found.tool {
        Tool::Vrcnext => b.count("friend_events"),
        _ => b.count(&format!("{U}_feed_gps")) + b.count(&format!("{U}_feed_online_offline")),
    }
}

/// With the tool's own statement.
fn delete_visit(b: &Bench) {
    let sql = if b.found.tool == Tool::Vrcnext { "DELETE FROM events WHERE type = 'instance_join'".to_string() } else { format!("DELETE FROM gamelog_location WHERE location = '{A}'") };
    b.db().execute_batch(&sql).unwrap();
}

fn world_totals(b: &Bench) -> Vec<String> {
    b.rows("SELECT total_seconds, visit_count FROM world_tracking")
}

/// The tool is seen open for `minutes`.
fn opens(b: &mut Bench, minutes: i64) {
    b.runs.set(Some(true));
    for _ in 0..minutes {
        b.pass();
        b.now += MIN;
    }
    b.runs.set(Some(false));
}

/// A visit of an hour with one person in it, written.
fn a_visit_written(tool: Tool) -> Bench {
    let mut b = Bench::new(tool);
    b.stay(Tool::N4n0, T + 10 * MIN, 3600, "a", &[(1, 60, 600)]);
    b.read_log(T, T + 2 * HOUR, None);
    b.now = T + 3 * HOUR;
    assert!(b.wrote() > 0);
    assert_eq!(visits(&b), 1);
    b
}

/// A friend coming online, and the next pass.
fn a_friend_more(b: &mut Bench, n: u8) -> u64 {
    let t = b.now;
    b.journal(&[online(n, t + MIN, A)]);
    b.now += 20 * MIN;
    b.wrote()
}

fn o(ms: i64) -> String {
    iso(ms).replace('Z', "0000Z")
}

fn files(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

/// 1 and 2: whatever is written after it, however long the tool was open, seen or not.
#[test]
fn n01_a_visit_deleted_in_the_tool_never_comes_back() {
    for tool in EACH {
        for minutes in [0, 1, 10] {
            let mut b = a_visit_written(tool);
            opens(&mut b, minutes);
            delete_visit(&b);
            // Seen closed at the next look.
            b.now += MIN;
            b.pass();
            for i in 0..4 {
                assert_eq!(a_friend_more(&mut b, 3 + i), 1, "{tool:?}, open {minutes} min, {i}");
                assert_eq!(visits(&b), 0, "{tool:?}, open {minutes} min, {i}");
                if tool == Tool::Vrcnext {
                    assert_eq!(world_totals(&b), ["3600, 1"]);
                    assert_eq!(b.rows("SELECT total_seconds FROM user_tracking WHERE total_seconds > 0"), ["600"]);
                }
            }
            b.keeper = Keeper::default();
            b.now += 40 * 24 * HOUR;
            b.wrote();
            assert_eq!(visits(&b), 0, "{tool:?}: nor weeks later");
        }
    }
}

/// 3. The tool recorded it itself and the person deleted it there.
#[test]
fn n03_a_visit_of_the_tools_own_deleted_there_is_not_written_back() {
    for tool in EACH {
        // Seen open; and open while Orbiters was closed.
        for seen in [true, false] {
            let mut b = Bench::new(tool);
            b.stay(Tool::N4n0, T + 10 * MIN, 3600, "a", &[(1, 60, 600)]);
            b.read_log(T, T + 2 * HOUR, None);
            if seen {
                opens(&mut b, 120);
            }
            let sql = if tool == Tool::Vrcnext {
                format!("INSERT INTO events (id, type, timestamp, world_id, location, left_at, tracked) VALUES ('x', 'instance_join', '{}', 'wrld_a', '{A}', '{1}', 1); INSERT INTO world_tracking (world_id, total_seconds, visit_count, last_visited) VALUES ('wrld_a', 3600, 1, '{1}')", o(T + 10 * MIN), o(T + 70 * MIN))
            } else {
                format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ({0}, '{A}', 'wrld_a', 3600000); INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES ({1}, 'OnPlayerJoined', 'Me', '{A}', '{ME}', 0)", b.literal(T + 10 * MIN), b.literal(T + 10 * MIN + 5_000))
            };
            b.db().execute_batch(&sql).unwrap();
            if seen {
                let sql = if tool == Tool::Vrcnext { format!("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('y', 'friend_online', '{}', '{}')", o(T + 3 * MIN), who(5)) } else { format!("INSERT INTO {U}_feed_online_offline (created_at, user_id, type) VALUES ({}, '{}', 'Online')", b.literal(T + 3 * MIN), who(5)) };
                b.db().execute_batch(&sql).unwrap();
            }
            delete_visit(&b);
            b.now = T + 30 * HOUR;
            b.wrote();
            assert_eq!(visits(&b), 0, "{tool:?}, seen: {seen}");
            if tool == Tool::Vrcnext {
                assert_eq!(world_totals(&b), ["3600, 1"], "counted once");
            }
        }
    }
}

/// 4. VRCNext's own "delete all" and a single entry.
#[test]
fn n04_friends_entries_deleted_in_vrcnext_stay_deleted() {
    for all in [true, false] {
        let mut b = Bench::new(Tool::Vrcnext);
        for _ in 0..5 {
            for on in [true, false] {
                let t = b.now;
                let of = |n: u8| if on { online(n, t + i64::from(n) * MIN, A) } else { offline(n, t + i64::from(n) * MIN, A, 60) };
                b.journal(&(1..=20).map(of).collect::<Vec<_>>());
                b.now += 12 * HOUR;
            }
            b.wrote();
        }
        assert_eq!(friends(&b), 200);
        opens(&mut b, 10);
        b.db().execute_batch(if all { "DELETE FROM friend_events" } else { "DELETE FROM friend_events WHERE id = (SELECT id FROM friend_events ORDER BY timestamp DESC LIMIT 1)" }).unwrap();
        b.now += MIN;
        b.pass();
        let left = friends(&b);
        for i in 0..3 {
            assert_eq!(a_friend_more(&mut b, 100 + i), 1);
        }
        assert_eq!(friends(&b), left + 3, "all: {all}");
    }
}

/// 5. However often it is pressed, and around midnight.
#[test]
fn n05_restoring_again_and_again_keeps_what_was_there_first() {
    for tool in EACH {
        // In the same second and minutes apart for each tool; hours apart is the same rule for all, seen once.
        for minutes in [0, 5, 240].into_iter().filter(|m| *m < 240 || tool == Tool::Vrcx) {
            let mut b = Bench::new(tool);
            a_friend_more(&mut b, 1);
            b.db().execute_batch("CREATE TABLE only_here (x)").unwrap();
            for i in 0..8 {
                b.restore_first();
                assert_eq!(b.copies_with("only_here"), 1, "{tool:?}, every {minutes} min, after {}", i + 1);
                b.now += minutes * MIN;
            }
            assert_eq!(b.replaced(), backup::KEPT + 1, "the last three, and the first");
            // Turned on again: what is there then is what the next ones keep.
            b.pass_with(false, &|_| Some(false));
            b.now += HOUR;
            b.pass();
            b.now += HOUR;
            b.db().execute_batch("CREATE TABLE later (x)").unwrap();
            for _ in 0..5 {
                b.restore_first();
                b.now += minutes * MIN + 1000;
            }
            assert_eq!((b.copies_with("later"), b.copies_with("only_here"), b.replaced()), (1, 0, backup::KEPT + 1));
        }
    }
}

/// 5. Names and their order do not depend on where the computer is.
#[test]
fn n05_the_copy_just_made_is_never_the_one_deleted() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        a_friend_more(&mut b, 1);
        // Three just before midnight in UTC, one after it.
        b.now = T + 12 * HOUR - 20 * MIN;
        for _ in 0..3 {
            b.restore_first();
            b.now += MIN;
        }
        b.now = T + 13 * HOUR;
        b.db().execute_batch("CREATE TABLE years (x)").unwrap();
        b.restore_first();
        assert_eq!(b.copies_with("years"), 1, "{tool:?}");
        let name = b.copies().replaced[0].path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.ends_with("before-restore-2026-12-24-010000.sqlite3"), "{name}");
    }
}

/// 5. A restore that does not come to anything takes no copy with it.
#[test]
fn n05_a_restore_that_failed_deletes_nothing() {
    let mut b = Bench::new(Tool::Vrcx);
    a_friend_more(&mut b, 1);
    for _ in 0..4 {
        b.restore_first();
        b.now += MIN;
    }
    let before = b.copies().replaced;
    let copy = b.copies().first.unwrap().path;
    // The tool starts once its present state was kept.
    let dir = b.dir().join("backups");
    let copies = move |dir: &Path| files(dir).iter().filter(|f| f.ends_with(".sqlite3")).count();
    let had = copies(&dir);
    let world = World { runs: &|_| Some(copies(&dir) > had), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: dir.clone(), logs: Vec::new(), vrchat: &|| false, now: b.now };
    b.db().execute_batch("CREATE TABLE filler (x); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60) INSERT INTO filler SELECT zeroblob(1048576) FROM n; PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    std::fs::write(&copy, std::fs::read(&b.found.path).unwrap()).unwrap();
    assert_eq!(restore(&b.found, &copy, &world), Err(Why::Started));
    let after = b.copies().replaced;
    assert!(before.iter().all(|c| after.contains(c)));
}

/// 6.
#[test]
fn n06_coming_back_to_the_same_instance_is_a_second_visit() {
    for tool in EACH {
        for between in [false, true] {
            let mut b = Bench::new(tool);
            b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[]);
            b.read_log(T, T + 30 * MIN, None);
            if between {
                b.now = T + 40 * MIN;
                assert_eq!(b.wrote(), 1);
            }
            b.stay(Tool::N4n0, T + 31 * MIN, 7200, "a", &[]);
            b.read_log(T, T + 152 * MIN, None);
            b.now = T + 30 * HOUR;
            b.wrote();
            assert_eq!(visits(&b), 2, "{tool:?}, a pass between: {between}");
            if tool == Tool::Vrcnext {
                assert_eq!(world_totals(&b), ["8400, 2"]);
            }
        }
        // The first of the two is the tool's own.
        let mut b = Bench::new(tool);
        let sql = if tool == Tool::Vrcnext { format!("INSERT INTO events (id, type, timestamp, world_id, location, left_at, tracked) VALUES ('x', 'instance_join', '{}', 'wrld_a', '{A}', '{}', 1)", o(T + 10 * MIN + 4_000), o(T + 30 * MIN)) } else { format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ({}, '{A}', 'wrld_a', 1200000)", b.literal(T + 10 * MIN)) };
        b.db().execute_batch(&sql).unwrap();
        b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[]);
        b.stay(Tool::N4n0, T + 31 * MIN, 600, "a", &[]);
        b.now = T + 48 * HOUR;
        assert_eq!((b.wrote(), visits(&b)), (1, 2), "{tool:?}");
    }
}

/// 7.
#[cfg(unix)]
#[test]
fn n07_a_database_behind_a_link_is_left_as_clean_as_any() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let real = b.dir().join("real");
        std::fs::create_dir_all(&real).unwrap();
        b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        std::fs::rename(&b.found.path, real.join("moved.sqlite3")).unwrap();
        std::os::unix::fs::symlink(real.join("moved.sqlite3"), &b.found.path).unwrap();
        let log = |b: &Bench| std::fs::metadata(b.dir().join("real").join("moved.sqlite3-wal")).map_or(0, |m| m.len());
        assert_eq!(a_friend_more(&mut b, 1), 1);
        assert_eq!(log(&b), 0, "{tool:?}");
        let t = b.now;
        b.journal(&[online(2, t, A)]);
        b.now += HOUR;
        b.ends_after_commit();
        assert!(log(&b) > 0);
        b.now += MIN;
        b.wrote();
        assert_eq!(log(&b), 0, "{tool:?}: after an end in the middle");
        assert_eq!(files(&real), ["moved.sqlite3"]);
        b.restore_first();
        assert_eq!((friends(&b), files(&real)), (0, vec!["moved.sqlite3".to_string()]));
        assert!(std::fs::symlink_metadata(&b.found.path).unwrap().is_symlink());
    }
}

/// 8. When it is needed most.
#[test]
fn n08_a_copy_goes_back_over_a_damaged_database() {
    for tool in EACH {
        for from in [0u64, 1, 5] {
            let mut b = Bench::new(tool);
            a_friend_more(&mut b, 1);
            b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
            let mut file = std::fs::read(&b.found.path).unwrap();
            file[from as usize * 4096..(from as usize + 12) * 4096].fill(0xAB);
            std::fs::write(&b.found.path, &file).unwrap();
            std::fs::write(backup::wal_of(&b.found.path), b"what lay beside it").unwrap();
            let copy = b.copies().first.unwrap().path;
            let world = World { runs: &|_| Some(false), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: b.dir().join("backups"), logs: Vec::new(), vrchat: &|| false, now: b.now };
            assert_eq!(restore(&b.found, &copy, &world), Ok(()), "{tool:?}, from page {from}");
            assert_eq!(b.rows("PRAGMA integrity_check"), ["'ok'"]);
            assert_eq!((friends(&b), b.rows("PRAGMA journal_mode")), (0, vec!["'wal'".to_string()]));
            let kept = b.copies().replaced;
            assert_eq!(kept.len(), 1);
            // Read page by page where SQLite still could: all but the head of the first.
            let from_byte = if from == 0 { 0 } else { 4096 };
            assert!(std::fs::read(&kept[0].path).unwrap()[from_byte..] == file[from_byte..], "as it was");
            if from == 0 {
                let mut log = kept[0].path.clone().into_os_string();
                log.push("-wal");
                assert_eq!(std::fs::read(log).unwrap(), b"what lay beside it");
            }
            assert!(!files(b.dir()).iter().any(|f| f.contains("n4n0-new")));
            // And it is kept up to date again.
            b.pass_with(false, &|_| Some(false));
            b.now += MIN;
            assert_eq!(b.wrote(), 0);
            assert_eq!(a_friend_more(&mut b, 2), 1);
        }
    }
}

/// 9. A big file is read through once, whatever comes after.
#[test]
fn n09_a_database_is_not_read_through_again_and_again() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[online(1, T + MIN, A)]);
        b.db().execute_batch("CREATE TABLE filler (x); INSERT INTO filler VALUES (randomblob(100)); PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        b.now = T + HOUR;
        CHECKS.set(0);
        // No space for the copy: said without reading the file.
        b.free.set(Some(1 << 30));
        for _ in 0..3 {
            let d = b.pass();
            assert!(matches!(d.standing, Standing::Cannot(Why::Space { .. })) && CHECKS.get() == 0, "{tool:?}: {d:?}");
            b.now += MIN;
        }
        // Damaged: read once, and again when it is another file.
        b.free.set(Some(100 << 30));
        let good = std::fs::read(&b.found.path).unwrap();
        let root: i64 = b.db().query_row("SELECT rootpage FROM sqlite_schema WHERE name = 'filler'", [], |r| r.get(0)).unwrap();
        let mut bad = good.clone();
        bad[(root as usize - 1) * 4096..root as usize * 4096].fill(0xAB);
        std::fs::write(&b.found.path, &bad).unwrap();
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Damaged));
        for _ in 0..3 {
            b.now += MIN;
            b.keeper = Keeper::default();
            let d = b.pass();
            assert!(d.standing == Standing::Cannot(Why::Damaged) && CHECKS.get() == 1, "{tool:?}: {d:?}");
        }
        std::fs::write(&b.found.path, &good).unwrap();
        assert_eq!(b.wrote(), 1);
    }
}

/// 9. A log of ours that no longer fits its file: tried once, and with the switch off not at all after that.
#[test]
fn n09_a_log_that_does_not_fit_is_tried_once() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        b.ends_after_commit();
        let mut file = std::fs::read(&b.found.path).unwrap();
        file[8 * 4096..14 * 4096].fill(0xAB);
        std::fs::write(&b.found.path, &file).unwrap();
        let log = std::fs::read(backup::wal_of(&b.found.path)).unwrap();
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Damaged));
        // Whoever looks at the file from here on has its time changed. (Only the looks its steps make count, not the ones for the time a
        // step takes: on a busy computer those alone were more than four.)
        LOOKS.set(Duration::from_secs(3600));
        let looked = std::rc::Rc::new(Cell::new(0));
        for on in [true, true, false, false, false] {
            b.now += MIN;
            let l = looked.clone();
            b.pass_with(on, &move |_| {
                l.set(l.get() + 1);
                Some(false)
            });
        }
        assert!(looked.get() <= 4, "{tool:?}: {} looks", looked.get());
        assert_eq!((std::fs::read(&b.found.path).unwrap(), std::fs::read(backup::wal_of(&b.found.path)).unwrap()), (file, log), "{tool:?}: both as they were");
    }
}

/// 9. Said as it is, and tried again once there is room.
#[test]
fn n09_a_full_drive_is_said() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        b.free.set(Some(1 << 20));
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Full), "{tool:?}");
        b.free.set(Some(100 << 30));
        assert_eq!(b.wrote(), 1);
    }
}

/// 9. The same with a drive that really is. `ORBITERS_SMALL`: a small volume mounted for this (`hdiutil create -size 24m`).
#[test]
#[ignore = "needs a small volume"]
fn n09_a_drive_that_is_full() {
    let small = std::env::var("ORBITERS_SMALL").expect("ORBITERS_SMALL");
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        let to = Path::new(&small).join("tool.sqlite3");
        std::fs::copy(&b.found.path, &to).unwrap();
        b.found.path = to.clone();
        let many: Vec<Event> = (0..3000).map(|i| moved((i % 100) as u8, T + MIN + i * 1000, &format!("wrld_{}:7", i - 100), &format!("wrld_{i}:7"), 1)).collect();
        b.journal(&many);
        let pad = Path::new(&small).join("pad");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&pad).unwrap();
            while f.write_all(&[1u8; 65536]).is_ok() {}
            let _ = f.sync_all();
            f.set_len(f.metadata().unwrap().len().saturating_sub(600 << 10)).unwrap();
        }
        for _ in 0..3 {
            b.now += HOUR;
            let d = b.pass();
            println!("{tool:?}: {:?}, {} written", d.standing, d.wrote);
            assert_eq!(d.standing, Standing::Cannot(Why::Full), "{tool:?}");
        }
        std::fs::remove_file(&pad).unwrap();
        b.now += HOUR;
        b.wrote();
        assert_eq!((friends(&b), b.rows("PRAGMA integrity_check")), (3000, vec!["'ok'".to_string()]), "{tool:?}");
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", to.display()));
        }
    }
}

/// 10 a.
#[test]
fn n10_a_log_left_under_one_account_goes_in_under_another() {
    for on in [true, false] {
        let mut b = Bench::new(Tool::Vrcx0);
        b.journal(&[online(1, T + MIN, A)]);
        b.now = T + HOUR;
        b.ends_after_commit();
        let mut other = b.another_account();
        b.swap(&mut other);
        b.now += HOUR;
        b.pass_with(on, &|_| Some(false));
        assert_eq!(std::fs::metadata(backup::wal_of(&b.found.path)).map_or(0, |m| m.len()), 0, "on: {on}");
    }
}

/// 10 b.
#[test]
fn n10_copies_of_a_clock_that_was_ahead_do_not_take_the_place_of_the_real_ones() {
    let mut b = Bench::new(Tool::Vrcx);
    a_friend_more(&mut b, 1);
    for d in [400, 401, 402] {
        b.now = T + d * 24 * HOUR;
        a_friend_more(&mut b, 2);
    }
    for d in 1..4 {
        b.now = T + d * 24 * HOUR;
        let t = b.now;
        b.journal(&[online(3, t, A)]);
        b.now += HOUR;
        assert!(b.pass().backed_up);
        let newest = b.copies().days[0].path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(newest.contains(&format!("2026-12-{}", 23 + d)), "{newest}");
    }
    assert!(b.copies().days.iter().all(|c| c.path.to_string_lossy().contains("2026-12")));
}

/// 10 c.
#[test]
fn n10_a_database_that_moved_keeps_its_copies() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        a_friend_more(&mut b, 1);
        b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        let first = b.copies().first.unwrap();
        let to = b.dir().join("elsewhere");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::rename(&b.found.path, to.join("tool.sqlite3")).unwrap();
        b.found.path = to.join("tool.sqlite3");
        b.now += 48 * HOUR;
        assert_eq!(a_friend_more(&mut b, 2), 1);
        assert_eq!(b.copies().first, Some(first), "{tool:?}");
        assert_eq!(b.copies().days.len(), 1);
        let left = files(&b.dir().join("backups")).iter().filter(|f| f.ends_with(".sqlite3")).count();
        assert_eq!(left, 2, "all of them counted");
    }
}

/// 10 d.
#[cfg(unix)]
#[test]
fn n10_a_file_only_to_be_read_is_not_touched() {
    use std::os::unix::fs::PermissionsExt;
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.db().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        b.journal(&[online(1, T + MIN, A)]);
        let mode = |m| std::fs::set_permissions(&b.found.path, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o444);
        let before = files(b.dir());
        b.now += HOUR;
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Failed), "{tool:?}");
        assert_eq!(files(b.dir()).iter().filter(|f| f.starts_with("tool")).count(), before.iter().filter(|f| f.starts_with("tool")).count(), "nothing left beside it");
        std::fs::set_permissions(&b.found.path, std::fs::Permissions::from_mode(0o644)).unwrap();
        b.db().execute_batch("CREATE TABLE the_tools_own (x)").expect("the tool can write");
        assert_eq!(b.wrote(), 1);
    }
}

/// 10 f. The clock was set back during play: two visits at the same time by it.
#[test]
fn n10_nobody_is_in_two_visits_at_once() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.stay(Tool::N4n0, T + 10 * MIN, 3 * 3600, "a", &[(1, 60, 100)]);
    b.stay(Tool::N4n0, T + 60 * MIN, 1800, "b", &[(2, 60, 100)]);
    b.video(Tool::N4n0, T + 70 * MIN, "https://example.com/v");
    b.now = T + 48 * HOUR;
    b.wrote();
    assert_eq!(b.rows("SELECT e.world_id, p.user_id FROM event_players p JOIN events e ON e.id = p.event_id WHERE p.display_name <> 'Me' ORDER BY 1"), [format!("'wrld_a', '{}'", who(1)), format!("'wrld_b', '{}'", who(2))]);
    assert_eq!(b.rows("SELECT total_seconds FROM user_tracking"), ["100", "100"]);
    assert_eq!(b.rows("SELECT world_id FROM events WHERE type = 'video_url'"), ["'wrld_b'"]);
}

/// 11. Another computer's visit, while VRCX reads this one's log by itself.
#[test]
fn n11_what_no_log_here_tells_is_written_at_once_and_where_vrcx_reads_on_stays() {
    for tool in [Tool::Vrcx, Tool::Vrcx0] {
        let mut b = Bench::new(tool);
        if tool == Tool::Vrcx0 {
            b.db().execute_batch("INSERT INTO configs VALUES ('config:vrcx_gamelogreplaycheckpoint', '{\"cursor\":{\"file_name\":\"output_log.txt\"}}')").unwrap();
        }
        b.db().execute_batch(&format!("INSERT INTO gamelog_location (created_at, location, world_id, time) VALUES ('{}', 'wrld_c:1', 'wrld_c', 60000)", iso(T + 20 * HOUR))).unwrap();
        // Of before the tool's newest row, of after it, and one of here it will read.
        b.stay(Tool::N4n0, T + HOUR, 600, "a", &[(1, 5, 100)]);
        b.stay(Tool::N4n0, T + 21 * HOUR, 600, "a", &[]);
        b.stay(Tool::N4n0, T + 23 * HOUR, 600, "b", &[]);
        b.logs = vec![((T + 22 * HOUR) / 1000, (T + 24 * HOUR) / 1000)];
        b.read_log(T + 22 * HOUR, T + 24 * HOUR, None);
        b.now = T + 25 * HOUR;
        let d = b.pass();
        assert_eq!((d.wrote, d.standing), (4, Standing::Waits(Wait::Reads)), "{tool:?}");
        if tool == Tool::Vrcx {
            assert_eq!(b.rows("SELECT location FROM gamelog_location ORDER BY id DESC LIMIT 1"), ["'wrld_c:1'"], "the last row is the tool's");
        }
        // VRCX-0 has its place in the log: its rows say nothing about that, and it deletes ordinary numbers only.
        assert_eq!(b.count("gamelog_location WHERE id < 1"), if tool == Tool::Vrcx { 2 } else { 0 });
    }
}

/// The app's own data is lost, or put back from an older copy: what was written is not written again, whatever became of it there.
#[test]
fn n12_nothing_of_before_the_last_write_is_written_after_the_history_was_lost() {
    for tool in EACH {
        for older in [true, false] {
            let mut b = Bench::new(tool);
            a_friend_more(&mut b, 1);
            let own = std::fs::read(b.dir().join("own.sqlite3")).unwrap();
            let log = std::fs::read(b.dir().join("own.sqlite3-wal")).unwrap_or_default();
            let t = b.now;
            b.journal(&[online(2, t, A), online(3, t + MIN, A)]);
            b.stay(Tool::N4n0, t + 10 * MIN, 600, "a", &[(1, 60, 100)]);
            b.now += 48 * HOUR;
            assert!(b.wrote() > 0);
            delete_visit(&b);
            b.db().execute_batch(&if tool == Tool::Vrcnext { "DELETE FROM friend_events".to_string() } else { format!("DELETE FROM {U}_feed_online_offline") }).unwrap();
            // The history as it was (or none), and all of it told again: by VRChat's logs, and by another computer.
            b.store = hs::open(&b.dir().join("away.sqlite3")).unwrap();
            for end in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(b.dir().join(format!("own.sqlite3{end}")));
            }
            if older {
                std::fs::write(b.dir().join("own.sqlite3"), &own).unwrap();
                std::fs::write(b.dir().join("own.sqlite3-wal"), &log).unwrap();
            }
            b.store = hs::open(&b.dir().join("own.sqlite3")).unwrap();
            b.keeper = Keeper::default();
            b.journal(&[online(2, t, A), online(3, t + MIN, A)]);
            b.stay(Tool::N4n0, t + 10 * MIN, 600, "a", &[(1, 60, 100)]);
            b.now += MIN;
            assert_eq!((b.wrote(), friends(&b), visits(&b)), (0, 0, 0), "{tool:?}, older: {older}");
            if tool == Tool::Vrcnext {
                assert_eq!(world_totals(&b), ["600, 1"]);
            }
            assert_eq!(a_friend_more(&mut b, 4), 1, "{tool:?}: what is new is written");
        }
    }
}

/// Lost in both places, with a switch that was on for long: from now on.
#[test]
fn n12_with_nothing_known_anywhere_it_begins_now() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.stay(Tool::N4n0, T + 10 * MIN, 600, "a", &[]);
    b.now = T + 48 * HOUR;
    assert_eq!(b.wrote(), 1);
    delete_visit(&b);
    // As in a copy of before it was written.
    b.db().execute_batch("DELETE FROM world_tracking").unwrap();
    b.store.execute_batch("DELETE FROM meta; DELETE FROM other_tools_done").unwrap();
    std::fs::remove_dir_all(b.dir().join("backups")).unwrap();
    b.keeper = Keeper::default();
    b.runs.set(Some(true));
    b.pass();
    // Found on the way: lost once more before anything was written.
    b.store.execute_batch("DELETE FROM meta; DELETE FROM other_tools_done").unwrap();
    b.keeper = Keeper::default();
    b.runs.set(Some(false));
    b.now += MIN;
    assert_eq!((b.wrote(), visits(&b)), (0, 0));
    // An account first seen later is not one that was lost.
    let mut other = b.another_account();
    b.swap(&mut other);
    b.stay(Tool::N4n0, T + 60 * MIN, 600, "b", &[]);
    b.now += HOUR;
    let me = "usr_00000000-0000-4000-8000-0000000000fe";
    let world = World { runs: &|_| Some(false), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: b.dir().join("backups"), logs: Vec::new(), vrchat: &|| false, now: b.now };
    let since = b.since;
    assert_eq!(b.keeper.pass(&mut b.store, me, "Other", &b.found, since, &world).wrote, 1);
}

/// Orbiters ended right after a write, and the person deleted what it wrote before it was back.
#[test]
fn n12_a_deletion_right_after_an_end_in_the_middle_is_one_too() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.stay(Tool::N4n0, T + 10 * MIN, 3600, "a", &[(1, 60, 600)]);
        b.now = T + 48 * HOUR;
        b.ends_after_commit();
        delete_visit(&b);
        b.now += MIN;
        b.wrote();
        a_friend_more(&mut b, 2);
        assert_eq!(visits(&b), 0, "{tool:?}");
        if tool == Tool::Vrcnext {
            assert_eq!(world_totals(&b), ["3600, 1"]);
        }
        // Ended before the commit: nothing was written, and all of it is.
        let t = b.now;
        b.journal(&[online(3, t, A)]);
        b.stay(Tool::N4n0, t + 10 * MIN, 600, "b", &[]);
        b.now += 48 * HOUR;
        at(At::Commit, || std::panic::resume_unwind(Box::new(())));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.pass())).is_err());
        HOOK.with_borrow_mut(|h| *h = None);
        b.keeper = Keeper::default();
        assert_eq!((b.wrote(), visits(&b)), (2, 1), "{tool:?}");
    }
}

/// Found on the way: what came first was left out (someone back within moments), and that must not count as a write: the copy from before the first
/// one was then never made.
#[test]
fn n13_the_copy_from_before_the_first_write_is_made_whatever_came_before() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.journal(&[offline(1, T + 10 * MIN, A, 60), online(1, T + 10 * MIN + 5_000, A)]);
        b.now = T + HOUR;
        assert_eq!(b.wrote(), 0, "{tool:?}");
        assert_eq!(a_friend_more(&mut b, 2), 1);
        assert!(b.copies().first.is_some(), "{tool:?}");
    }
}

/// Found on the way: VRCNext ran while N4N0 was closed, and the person deleted what it wrote; another of their computers tells of it later.
#[test]
fn n14_what_was_deleted_in_vrcnext_while_nobody_was_there_stays_deleted() {
    for (ran, written) in [(true, 1), (false, 2)] {
        let mut b = Bench::new(Tool::Vrcnext);
        assert_eq!(a_friend_more(&mut b, 1), 1);
        let away = b.now;
        b.keeper = Keeper::default();
        if ran {
            b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x'); DELETE FROM friend_events WHERE id = 'x'").unwrap();
        }
        b.now += 10 * HOUR;
        b.wrote();
        // Of the hours it may have run in, and of now.
        b.journal(&[online(2, away + 4 * HOUR, A), online(3, b.now + MIN, A)]);
        b.now += HOUR;
        assert_eq!(b.wrote(), written, "it ran: {ran}");
    }
}

/// Found on the way: a visit dated far ahead by a clock that was wrong, and the app's data lost: it was written again, and VRCX's newest line was
/// one of next year.
#[test]
fn n15_a_visit_dated_ahead_of_now_waits_until_then() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.stay(Tool::N4n0, T + 400 * 24 * HOUR, 3600, "a", &[]);
        // The log was read to its end while the clock was ahead.
        b.read_log(T + 399 * 24 * HOUR, T + 401 * 24 * HOUR, None);
        b.now = T + 5 * HOUR;
        assert_eq!((b.wrote(), visits(&b)), (0, 0), "{tool:?}");
    }
}

/// Found on the way: the app's data lost while VRCNext was open. What it wrote in the minutes before, and the person deleted, is not due yet by the
/// time of the last write; nobody knows any more that the tool ran then.
#[test]
fn n16_what_was_deleted_in_vrcnext_just_before_the_data_was_lost_stays_deleted() {
    let mut b = Bench::new(Tool::Vrcnext);
    assert_eq!(a_friend_more(&mut b, 1), 1);
    // The last write, with the tool opened right after it.
    let t = b.now + HOUR;
    b.journal(&[online(2, t - 30 * MIN, A), online(3, t - MIN, A)]);
    b.now = t;
    assert_eq!(b.wrote(), 1);
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x'); DELETE FROM friend_events WHERE id = 'x'").unwrap();
    b.store = hs::open(&b.dir().join("away.sqlite3")).unwrap();
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(b.dir().join(format!("own.sqlite3{end}")));
    }
    b.store = hs::open(&b.dir().join("own.sqlite3")).unwrap();
    b.keeper = Keeper::default();
    b.now += MIN;
    b.pass();
    b.journal(&[online(3, t - MIN, A), online(4, b.now + MIN, A)]);
    b.now += HOUR;
    assert_eq!(b.wrote(), 1, "only what came after");
    assert_eq!(b.rows(&format!("SELECT count(*) FROM friend_events WHERE friend_id = '{}'", who(3))), ["0"]);
}

/// Found on the way: Orbiters ended while VRCNext was open, right after someone went offline. VRCNext says so minutes later, and the person deleted it.
#[test]
fn n17_who_left_just_before_orbiters_ended_was_written_by_vrcnext() {
    let mut b = Bench::new(Tool::Vrcnext);
    assert_eq!(a_friend_more(&mut b, 1), 1);
    b.runs.set(Some(true));
    for _ in 0..10 {
        b.now += MIN;
        b.pass();
    }
    b.journal(&[Event { a: A.into(), ..Event::new(&who(2), "Someone", b.now - MIN, Kind::Offline) }]);
    // Orbiters ends; VRCNext writes, what it wrote is deleted, and it closes.
    b.keeper = Keeper::default();
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x'); DELETE FROM friend_events WHERE id = 'x'").unwrap();
    b.runs.set(Some(false));
    b.now += 10 * HOUR;
    b.wrote();
    assert_eq!(b.rows(&format!("SELECT count(*) FROM friend_events WHERE friend_id = '{}'", who(2))), ["0"]);
}

/// Found on the way: VRCNext open for a moment, seen once, and all it wrote deleted before it closed.
#[test]
fn n18_what_was_deleted_in_vrcnext_in_a_moment_stays_deleted() {
    let mut b = Bench::new(Tool::Vrcnext);
    assert_eq!(a_friend_more(&mut b, 1), 1);
    b.runs.set(Some(true));
    b.pass();
    b.journal(&[online(2, b.now + 2 * MIN, A)]);
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x'); DELETE FROM friend_events WHERE id = 'x'").unwrap();
    b.runs.set(Some(false));
    b.now += 4 * MIN;
    b.pass();
    b.now += HOUR;
    b.wrote();
    assert_eq!(b.rows(&format!("SELECT count(*) FROM friend_events WHERE friend_id = '{}'", who(2))), ["0"]);
}

/// Found on the way: Orbiters back while VRCNext, opened meanwhile, still ran. Its last change was minutes ago; who left since, it writes minutes later.
#[test]
fn n19_vrcnext_found_open_ran_until_now() {
    let mut b = Bench::new(Tool::Vrcnext);
    assert_eq!(a_friend_more(&mut b, 1), 1);
    b.keeper = Keeper::default();
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x')").unwrap();
    b.now += 2 * HOUR;
    let changed = b.now - 5 * MIN;
    for f in [b.found.path.clone(), backup::wal_of(&b.found.path)] {
        if let Ok(f) = std::fs::File::options().append(true).open(f) {
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(changed as u64)).unwrap();
        }
    }
    b.runs.set(Some(true));
    b.journal(&[offline(2, b.now - 2 * MIN, A, 60)]);
    for _ in 0..10 {
        b.pass();
        b.now += MIN;
    }
    b.db().execute_batch("DELETE FROM friend_events").unwrap();
    b.runs.set(Some(false));
    b.pass();
    b.now += HOUR;
    b.wrote();
    assert_eq!(friends(&b), 0);
}

/// Found on the way: what waited (VRChat ran, and the database was never checked) was taken for VRCNext's own, for the last change was hours before.
#[test]
fn n20_what_waited_before_vrcnext_ran_unseen_is_written() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.vrchat.set(true);
    for m in 0..60 {
        if m == 10 {
            b.journal(&[online(1, b.now, A)]);
        }
        b.now += MIN;
        assert_eq!(b.pass().wrote, 0);
    }
    b.keeper = Keeper::default();
    b.vrchat.set(false);
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x')").unwrap();
    b.now += 2 * HOUR;
    assert_eq!(b.wrote(), 1);
}

/// Found on the way: Orbiters ended in the middle of a write, and VRCNext ran before it was back.
#[test]
fn n21_what_was_deleted_in_vrcnext_after_an_end_in_the_middle_stays_deleted() {
    let mut b = Bench::new(Tool::Vrcnext);
    assert_eq!(a_friend_more(&mut b, 1), 1);
    b.journal(&[online(2, b.now + MIN, A)]);
    b.now += HOUR;
    b.ends_after_commit();
    let away = b.now;
    b.db().execute_batch("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('x', 'friend_online', '2026-12-23T18:00:00.0000000Z', 'usr_x'); DELETE FROM friend_events WHERE id = 'x'").unwrap();
    b.now += 5 * HOUR;
    // Another of the person's computers tells of a time VRCNext ran in.
    b.journal(&[online(3, away + 2 * HOUR, A)]);
    b.wrote();
    b.now += HOUR;
    b.wrote();
    assert_eq!(b.rows("SELECT DISTINCT friend_id FROM friend_events ORDER BY 1"), [format!("'{}'", who(1)), format!("'{}'", who(2))]);
}
