use super::*;

const EACH: [Tool; 4] = TOOLS;

fn busy_day(b: &mut Bench) {
    b.journal(&[online(1, T + MIN, A), moved(1, T + 10 * MIN, A, B, 540), offline(1, T + 20 * MIN, B, 600)]);
    b.now = T + 30 * MIN;
}

/// SQLite's own word on the whole file.
fn sound_now(db: &Connection) -> bool {
    db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).is_ok_and(|s| s == "ok")
}

/// What lies beside the tool's file: the bytes of its write-ahead log and of that log's index.
fn beside(b: &Bench) -> [u64; 2] {
    ["-wal", "-shm"].map(|end| std::fs::metadata(format!("{}{end}", b.found.path.display())).map_or(0, |m| m.len()))
}

fn world(dir: &Path, runs: Option<bool>, now: i64) -> World<'static> {
    World { runs: Box::leak(Box::new(move |_: Tool| runs)), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: dir.to_path_buf(), logs: Vec::new(), vrchat: &|| false, now }
}

/// A row the tool writes itself: someone coming online.
fn tool_writes(b: &Bench, n: u8, at: i64) {
    let sql = match b.found.tool {
        Tool::Vrcnext => format!("INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('t{at}', 'friend_online', '{}', '{}')", iso(at).replace('Z', "0000Z"), who(n)),
        _ => format!("INSERT INTO {U}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES ({}, '{}', 'x', 'Online', '', '', '', '')", b.literal(at), who(n)),
    };
    b.db().execute_batch(&sql).unwrap();
}

fn entries(b: &Bench) -> i64 {
    match b.found.tool {
        Tool::Vrcnext => b.count("friend_events"),
        _ => b.count(&format!("{U}_feed_gps")) + b.count(&format!("{U}_feed_online_offline")),
    }
}

/// The files of the tool's database, byte for byte.
fn bytes(b: &Bench) -> Vec<Vec<u8>> {
    [b.found.path.clone(), backup::wal_of(&b.found.path)].iter().map(|p| std::fs::read(p).unwrap_or_default()).collect()
}

#[test]
fn off_until_turned_on_and_nothing_of_before() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let before = bytes(&b);
        assert_eq!(b.pass_with(false, &|_| Some(false)).standing, Standing::Off);
        busy_day(&mut b);
        assert_eq!(b.pass_with(false, &|_| Some(false)).standing, Standing::Off);
        assert_eq!(bytes(&b), before);
        assert_eq!(b.wrote(), 0, "turned on now: what was before stays out");
        b.journal(&[online(2, b.now + MIN, A)]);
        b.now += HOUR;
        assert!(b.wrote() > 0);
    }
}

#[test]
fn an_imported_row_is_never_written_back() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        for source in [Tool::Vrcx, Tool::Vrcx0, Tool::Vrcnext] {
            b.stay(source, T + 10 * MIN, 600, "a", &[(1, 0, 60)]);
            b.video(source, T + 11 * MIN, "https://example.com/v");
        }
        // N4N0's own visit, during which only an import knows of people and a video.
        b.stay(Tool::N4n0, T + 60 * MIN, 600, "b", &[]);
        b.stay(Tool::Vrcx, T + 61 * MIN, 500, "b", &[(2, 5, 60)]);
        b.video(Tool::Vrcx, T + 62 * MIN, "https://example.com/v");
        // The store's sessions and places can come from a tool's list: not read at all.
        let user = hs::user_idx(&b.store, &who(1)).unwrap();
        b.store.execute("INSERT INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, 0, ?2, ?3)", params![user, T / 1000 + 60, T / 1000 + 600]).unwrap();
        b.now = T + 48 * HOUR;
        assert_eq!(b.wrote(), 1, "{tool:?}");
        assert_eq!(entries(&b), 0);
    }
}

#[test]
fn a_tool_that_runs_is_never_opened() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        busy_day(&mut b);
        let before = bytes(&b);
        b.runs.set(Some(true));
        assert_eq!(b.pass().standing, Standing::Open);
        b.runs.set(None);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::CannotTell));
        assert_eq!(bytes(&b), before);
        assert_eq!(b.copies(), backup::Copies::default());
    }
}

#[test]
fn a_tool_started_during_the_write_finds_its_file_untouched() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        busy_day(&mut b);
        b.wrote();
        b.journal(&[online(2, b.now + MIN, A)]);
        b.now += HOUR;
        let n = entries(&b);
        let before = bytes(&b);
        let started = std::rc::Rc::new(Cell::new(false));
        let s = started.clone();
        at_commit(move || s.set(true));
        let s = started.clone();
        assert_eq!(b.pass_with(true, &move |_| Some(s.get())).standing, Standing::Open);
        assert!(started.get(), "it got as far as the commit");
        assert_eq!(bytes(&b), before);
        assert_eq!(entries(&b), n);
        // Closed again: it is written then.
        HOOK.with_borrow_mut(|h| *h = None);
        b.now += HOUR;
        assert!(b.wrote() > 0);
    }
}

#[test]
fn the_time_a_tool_ran_is_left_to_it() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.runs.set(Some(true));
        for m in 0..=60 {
            b.now = T + m * MIN;
            b.pass();
        }
        b.journal(&[online(1, T + 30 * MIN, A), online(2, T + 65 * MIN, A)]);
        // What the tool wrote then, of someone else.
        for m in [1, 59] {
            tool_writes(&b, 9, T + m * MIN);
        }
        b.runs.set(Some(false));
        // Seen closed a minute or two later, as it is looked at about once a minute.
        b.now = T + 62 * MIN;
        b.pass();
        b.now = T + 2 * HOUR;
        assert!(b.wrote() > 0);
        let sql = if tool == Tool::Vrcnext { "SELECT DISTINCT friend_id FROM friend_events".into() } else { format!("SELECT DISTINCT user_id FROM {U}_feed_online_offline") };
        assert_eq!(b.rows(&format!("{sql} ORDER BY 1")), [format!("'{}'", who(2)), format!("'{}'", who(9))]);
    }
}

#[test]
fn a_database_another_program_holds_is_left_at_once() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        busy_day(&mut b);
        let holder = b.db();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        let began = std::time::Instant::now();
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Locked));
        assert!(began.elapsed() < Duration::from_secs(2));
        holder.execute_batch("ROLLBACK").unwrap();
        assert!(b.wrote() > 0);
    }
}

#[test]
fn tables_not_known_are_not_written_to() {
    for tool in EACH {
        let table = if tool == Tool::Vrcnext { "friend_events".to_string() } else { format!("{U}_feed_gps") };
        let changes = [
            format!("ALTER TABLE {table} ADD COLUMN later TEXT"),
            format!("CREATE UNIQUE INDEX later ON {table} (location)"),
            format!("CREATE TRIGGER later AFTER INSERT ON {table} BEGIN SELECT 1; END"),
            format!("ALTER TABLE {table} RENAME COLUMN location TO place"),
            "PRAGMA user_version = 77".to_string(),
        ];
        for change in changes {
            let mut b = Bench::new(tool);
            b.db().execute_batch(&change).unwrap();
            busy_day(&mut b);
            let before = bytes(&b);
            assert_eq!(b.pass().standing, Standing::Cannot(Why::Layout), "{tool:?}: {change}");
            assert_eq!(bytes(&b), before);
            assert!(!layout::differs(tool, &b.db(), ME).unwrap().is_empty());
        }
    }
    for tool in EACH {
        let mut b = Bench::new(tool);
        b.db().execute_batch("PRAGMA journal_mode = DELETE").unwrap();
        busy_day(&mut b);
        let before = bytes(&b);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Mode), "its version is known: another reason");
        assert_eq!(bytes(&b), before);
    }
    for (tool, key) in [(Tool::Vrcx, "config:vrcx_databaseversion"), (Tool::Vrcx0, "config:vrcx_0_databaseversion")] {
        let mut b = Bench::new(tool);
        b.db().execute("UPDATE configs SET value = '19' WHERE key = ?1", [key]).unwrap();
        busy_day(&mut b);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Layout));
    }
}

#[test]
fn an_account_the_tool_never_saw_is_said() {
    for tool in [Tool::Vrcx, Tool::Vrcx0] {
        let mut b = Bench::new(tool);
        b.db().execute_batch(&format!("ALTER TABLE {U}_feed_gps RENAME TO usrother_feed_gps")).unwrap();
        busy_day(&mut b);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::NoAccount));
    }
}

#[test]
fn a_damaged_database_is_not_written_to() {
    let mut b = Bench::new(Tool::Vrcnext);
    {
        let db = b.db();
        db.execute_batch("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000) INSERT INTO events (id, type, timestamp) SELECT 'e' || i, 'x', '2020' FROM n; PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    }
    // A page of the events' own index is overwritten.
    let root: i64 = b.db().query_row("SELECT rootpage FROM sqlite_schema WHERE name = 'idx_events_ts'", [], |r| r.get(0)).unwrap();
    let mut file = std::fs::read(&b.found.path).unwrap();
    file[(root as usize - 1) * 4096 + 100..root as usize * 4096].fill(0xA5);
    std::fs::write(&b.found.path, &file).unwrap();
    busy_day(&mut b);
    assert_eq!(b.pass().standing, Standing::Cannot(Why::Damaged));
    assert_eq!(std::fs::read(&b.found.path).unwrap(), file);
}

#[test]
fn a_synced_folder_is_not_written_in() {
    for folder in ["OneDrive - Someone", "Dropbox", "iCloudDrive"] {
        let mut b = Bench::new(Tool::Vrcx);
        let to = b.dir().join(folder);
        std::fs::create_dir_all(&to).unwrap();
        b.found.path = to.join("VRCX.sqlite3");
        make(Tool::Vrcx, &b.found.path);
        busy_day(&mut b);
        assert_eq!(b.pass().standing, Standing::Cannot(Why::Synced), "{folder}");
    }
    let b = Bench::new(Tool::Vrcx);
    assert_eq!(place::trouble(&b.found.path), None);
    std::fs::create_dir_all(b.dir().join(".stfolder")).unwrap();
    assert_eq!(place::trouble(&b.found.path), Some(Why::Synced));
    // A link out of a folder that is carried is where it leads.
    #[cfg(unix)]
    {
        let (a, c) = (Bench::new(Tool::Vrcx), Bench::new(Tool::Vrcx));
        let to = a.dir().join("Dropbox");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::rename(&a.found.path, to.join("x")).unwrap();
        std::os::unix::fs::symlink(to.join("x"), c.dir().join("link")).unwrap();
        assert_eq!(place::trouble(&c.dir().join("link")), Some(Why::Synced));
    }
}

#[test]
fn programs_are_told_apart() {
    for (tool, name, is) in [
        (Tool::Vrcx, "VRCX.exe", true),
        (Tool::Vrcx, "VRCX-0.exe", false),
        (Tool::Vrcx, "VRCXF.exe", true),
        (Tool::Vrcx, "vrcx-jirai.EXE", true),
        (Tool::Vrcx, "BetterVRCX.exe", true),
        (Tool::Vrcx, "VRCX-Pro.exe", true),
        (Tool::Vrcx, "VRCX-Pro.Backend.exe", true),
        (Tool::Vrcx, "VRCNext.exe", false),
        (Tool::Vrcx0, "vrcx-0-logger.exe", true),
        (Tool::Vrcx0, "VRCX.exe", false),
        (Tool::Vrcnext, "VRCNext.exe", true),
        (Tool::Vrcnext, "VRChat.exe", false),
    ] {
        assert_eq!(place::is_of(tool, name), is, "{tool:?} {name}");
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    assert!(place::runs(Tool::Vrcnext).is_some(), "this system says what runs");
}

#[test]
fn nothing_of_the_file_itself_changes() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let facts = |b: &Bench| {
            let mut out = b.rows("SELECT type, name, sql FROM sqlite_schema ORDER BY name");
            for p in ["user_version", "application_id", "journal_mode", "page_size", "auto_vacuum", "encoding", "schema_version", "freelist_count"] {
                out.extend(b.rows(&format!("PRAGMA {p}")));
            }
            out
        };
        let before = facts(&b);
        busy_day(&mut b);
        assert!(b.wrote() > 0);
        assert_eq!(facts(&b), before);
        assert!(sound_now(&b.db()));
    }
}

#[test]
fn one_copy_a_day_before_the_write_and_three_kept() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        for d in 0..5 {
            for k in 0..2 {
                b.now = T + d * 24 * HOUR + k * HOUR;
                let e = online(1, b.now, if k == 0 { A } else { B });
                b.journal(&[e]);
                b.now += 10 * MIN;
                let had = entries(&b);
                let done = b.pass();
                assert!(done.wrote > 0);
                assert_eq!(done.backed_up, k == 0);
                if k == 0 {
                    let copies = backup::copies(&b.dir().join("backups"), tool, &b.found.path, b.now);
                    let copy = Connection::open(&copies.days.first().or(copies.first.as_ref()).unwrap().path).unwrap();
                    let sql = if tool == Tool::Vrcnext { "SELECT count(*) FROM friend_events".into() } else { format!("SELECT (SELECT count(*) FROM {U}_feed_gps) + (SELECT count(*) FROM {U}_feed_online_offline)") };
                    assert_eq!(copy.query_row(&sql, [], |r| r.get::<_, i64>(0)).unwrap(), had, "as it was before the write");
                    assert!(sound_now(&copy));
                }
            }
        }
        // The one from before N4N0 ever wrote is there for good, beside the last three.
        let copies = backup::copies(&b.dir().join("backups"), tool, &b.found.path, b.now);
        assert_eq!(copies.days.len(), backup::KEPT);
        let of = |c: &backup::Backup| Connection::open(&c.path).unwrap().query_row(if tool == Tool::Vrcnext { "SELECT count(*) FROM friend_events".to_string() } else { format!("SELECT count(*) FROM {U}_feed_online_offline") }.as_str(), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(of(copies.first.as_ref().expect("the first copy")), 0, "nothing of N4N0's in it");
        assert!(of(&copies.days[2]) > 0);
        assert_eq!(copies.bytes(), copies.first.iter().chain(&copies.days).map(|c| c.bytes).sum::<u64>());
        let left: Vec<_> = std::fs::read_dir(b.dir().join("backups")).unwrap().flatten().collect();
        assert_eq!(left.len(), backup::KEPT + 2, "with the notes; nothing half made, and no log beside a copy");
        assert_eq!(std::fs::read_dir(b.dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("sqlite3-")).filter(|e| !e.file_name().to_string_lossy().starts_with("tool") && !e.file_name().to_string_lossy().starts_with("own")).count(), 0);
    }
}

#[test]
fn without_space_for_the_copy_nothing_is_written() {
    let mut b = Bench::new(Tool::Vrcx);
    busy_day(&mut b);
    let before = bytes(&b);
    b.free.set(Some(backup::LEAVE));
    assert!(matches!(b.pass().standing, Standing::Cannot(Why::Space { need, free }) if need > free));
    b.free.set(None);
    assert_eq!(b.pass().standing, Standing::Cannot(Why::NoBackup));
    assert_eq!(bytes(&b), before);
    b.free.set(Some(100 << 30));
    assert!(b.wrote() > 0);
}

#[test]
fn a_copy_put_back_is_the_database_as_it_was() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        busy_day(&mut b);
        assert!(b.wrote() > 0);
        let dir = b.dir().join("backups");
        let copy = backup::copies(&dir, tool, &b.found.path, b.now).first.unwrap();
        let world = |runs: Option<bool>| world(&dir, runs, T + HOUR);
        let before = bytes(&b);
        assert_eq!(restore(&b.found, &copy.path, &world(Some(true))), Err(Why::Started));
        assert_eq!(bytes(&b), before);
        restore(&b.found, &copy.path, &world(Some(false))).unwrap();
        assert_eq!(entries(&b), 0);
        assert_eq!(b.rows("PRAGMA journal_mode"), ["'wal'"]);
        assert!(sound_now(&b.db()) && layout::differs(tool, &b.db(), ME).unwrap().is_empty());
        assert_eq!(beside(&b), [0, 0], "nothing left beside the file");
        // The state before is kept, and is no day's copy.
        let copies = backup::copies(&dir, tool, &b.found.path, b.now);
        assert_eq!((copies.first.is_some(), copies.days.len(), copies.replaced.len()), (true, 0, 1));
        // A copy that is no database is refused before anything is touched.
        std::fs::write(&copy.path, b"not a database, not at all, not even a little").unwrap();
        let before = bytes(&b);
        assert_eq!(restore(&b.found, &copy.path, &world(Some(false))), Err(Why::NoBackup));
        assert_eq!(bytes(&b), before);
    }
}

/// Done is done: the person's own older copy stays that copy, and a new database begins with what happens from then on.
#[test]
fn an_older_database_put_back_and_a_new_one_get_only_what_is_new() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        busy_day(&mut b);
        b.stay(Tool::N4n0, T + 5 * MIN, 600, "a", &[(1, 60, 100)]);
        b.now = T + 30 * HOUR;
        assert!(b.wrote() > 0);
        let old = std::fs::read(&b.copies().first.unwrap().path).unwrap();
        for new in [false, true] {
            if new {
                // The tool installed anew: an empty database.
                for end in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{end}", b.found.path.display()));
                }
                make(tool, &b.found.path);
            } else {
                std::fs::write(&b.found.path, &old).unwrap();
                b.db().execute_batch("PRAGMA journal_mode = WAL").unwrap();
            }
            b.keeper = Keeper::default();
            b.now += HOUR;
            assert_eq!((b.wrote(), entries(&b)), (0, 0), "{tool:?}, new: {new}");
            let t = b.now;
            b.journal(&[online(2, t + MIN, A)]);
            b.now += HOUR;
            assert_eq!((b.wrote(), entries(&b)), (1, 1));
            assert_eq!(b.count(if tool == Tool::Vrcnext { "events" } else { "gamelog_location" }), 0);
        }
    }
}

#[test]
fn with_nothing_new_the_database_is_not_even_opened() {
    let mut b = Bench::new(Tool::Vrcx);
    busy_day(&mut b);
    b.wrote();
    // A file that cannot be opened, with the same length and time: an attempt would say so.
    let file = std::fs::File::open(&b.found.path).unwrap();
    let time = file.metadata().unwrap().modified().unwrap();
    let len = file.metadata().unwrap().len();
    drop(file);
    std::fs::write(&b.found.path, vec![7u8; len as usize]).unwrap();
    std::fs::File::options().write(true).open(&b.found.path).unwrap().set_modified(time).unwrap();
    b.now += MIN;
    assert_eq!(b.pass().standing, Standing::UpToDate);
    b.keeper.look_again();
    assert!(matches!(b.pass().standing, Standing::Cannot(_)));
}

/// This very test, run again as a child, dies with everything written and nothing committed.
#[test]
fn killed_in_the_middle_the_file_is_as_it_was() {
    const VAR: &str = "ORBITERS_TEST_KILLED_IN_WRITE";
    if let Ok(path) = std::env::var(VAR) {
        let mut b = Bench::new(Tool::Vrcnext);
        b.found.path = PathBuf::from(path);
        busy_day(&mut b);
        // More than SQLite keeps in memory, so that pages are in the log when it dies.
        let many: Vec<Event> = (0..1900).map(|i| Event { b: "x".repeat(200_000), ..moved((i % 200) as u8, T + 2 * MIN + i * 10, A, &format!("wrld_{i}:7"), 1) }).collect();
        b.journal(&many);
        at_commit(|| std::process::abort());
        b.pass();
        unreachable!("it wrote");
    }
    let b = Bench::new(Tool::Vrcnext);
    let schema = b.rows("SELECT name FROM sqlite_schema");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "other_tools::tests::safety::killed_in_the_middle_the_file_is_as_it_was", "--nocapture", "--test-threads=1"]).env(VAR, &b.found.path);
    let child = child.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let id = child.id();
    let out = child.wait_with_output();
    // It died before it could clear its own folder: taken away here, before anything is looked at.
    for left in std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("orbiters-other-tools-{id}-"))) {
        let _ = std::fs::remove_dir_all(left.path());
    }
    let out = out.unwrap();
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::metadata(backup::wal_of(&b.found.path)).unwrap().len() > 1 << 20, "it had begun to write");
    assert_eq!(b.count("friend_events"), 0);
    assert!(sound_now(&b.db()));
    assert_eq!(b.rows("SELECT name FROM sqlite_schema"), schema);
}

/// `cargo test -p orbiters-core --release -- --ignored --nocapture a_million_rows`.
#[test]
#[ignore = "a timing, for a person to read"]
fn a_million_rows() {
    for tool in EACH {
        let mut b = Bench::new(tool);
        let fill = if tool == Tool::Vrcnext {
            format!("INSERT INTO friend_events (id, type, timestamp, friend_id, friend_name, location, world_id) SELECT 'e' || i, 'friend_gps', strftime('%Y-%m-%dT%H:%M:%S.0000000Z', {} + i * 20, 'unixepoch'), 'usr_' || (i % 500), 'Someone', 'wrld_' || i || ':1~region(eu)', 'wrld_' || i FROM n", T / 1000 - 20_000_000)
        } else {
            format!("INSERT INTO {U}_feed_gps (created_at, user_id, display_name, location, world_name, previous_location, time, group_name) SELECT strftime('%Y-%m-%dT%H:%M:%S.000Z', {} + i * 20, 'unixepoch'), 'usr_' || (i % 500), 'Someone', 'wrld_' || i || ':1~region(eu)', 'World', 'wrld_x:1', 1000, '' FROM n", T / 1000 - 20_000_000)
        };
        b.db().execute_batch(&format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000) {fill}")).unwrap();
        busy_day(&mut b);
        let first = b.pass();
        b.journal(&[online(2, b.now + MIN, A), moved(1, b.now + MIN, B, A, 60)]);
        b.now += HOUR;
        let second = b.pass();
        println!("{tool:?}: {} MB; first pass (check and copy) {} ms, lock {} ms, log {} ms; next {} ms, lock {} ms, log {} ms", std::fs::metadata(&b.found.path).unwrap().len() >> 20, first.took_ms, first.held_ms, first.log_ms, second.took_ms, second.held_ms, second.log_ms);
        assert!(first.wrote > 0 && second.wrote > 0 && first.held_ms < 1000 && second.held_ms < 1000);
        // A backlog: 200 friends, 2,000 moves.
        let from = b.now;
        let moves: Vec<Event> = (0..2000).map(|i| moved((i % 200) as u8, from + MIN + i * 1000, &format!("wrld_{}:7", i - 200), &format!("wrld_{i}:7"), 1)).collect();
        b.journal(&moves);
        b.now += HOUR;
        let many = b.pass();
        println!("{tool:?}: 2,000 moves: {} written in {} ms, lock {} ms at most, log {} ms", many.wrote, many.took_ms, many.held_ms, many.log_ms);
        assert!(many.wrote >= 1990 && many.held_ms < 250, "{many:?}");
        // The tool was ended by force and left a long log; it starts, and writes, while that is taken in.
        b.leave_a_log(300);
        let path = b.found.path.clone();
        b.journal(&[online(3, b.now + MIN, A)]);
        b.now += HOUR;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (after, longest) = std::thread::scope(|s| {
            let other = s.spawn(|| {
                let db = Connection::open(&path).unwrap();
                db.busy_timeout(Duration::from_secs(20)).unwrap();
                db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
                let mut longest = Duration::ZERO;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let at = std::time::Instant::now();
                    db.execute("UPDATE filler SET x = x WHERE rowid = 0", []).unwrap();
                    longest = longest.max(at.elapsed());
                    std::thread::sleep(Duration::from_millis(5));
                }
                db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
                longest
            });
            let after = b.pass();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            (after, other.join().unwrap())
        });
        println!("{tool:?}: a log of 300 MB: {} written, log taken in in {} ms; another writer waited {} ms at most", after.wrote, after.log_ms, longest.as_millis());
        assert!(longest < Duration::from_secs(1));
    }
}
