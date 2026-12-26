use super::*;

const ME: &str = "usr_00000000-1214-4a00-8000-00000000000f";

/// A folder of a test's own, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("orbiters-db-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The importer is one for the whole program and reports to the controller that started it: one test at a time, begun when it is idle.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.locked();
    while QUEUE.locked().busy {
        std::thread::sleep(Duration::from_millis(5));
    }
    one
}

fn signed_in(ctl: &Shared, id: &str) {
    ctl.update(|s| s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: id.into(), name: "Me".into() });
}

fn somebody() -> String {
    format!("usr_{}", uuid::Uuid::new_v4())
}

fn until(ctl: &Shared, what: &str, f: impl Fn(&Status) -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    while !f(&ctl.view().db_import) {
        assert!(Instant::now() < end, "waited too long for {what}: {:?}", ctl.view().db_import);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn stays(account: &str) -> i64 {
    hs::open_account(account).unwrap().query_row("SELECT count(*) FROM stays WHERE source > 4", [], |r| r.get(0)).unwrap()
}

fn picked(path: &Path, account: &str) -> Ask {
    Ask::File { path: path.into(), account: account.into() }
}

/// VRC PhotoN's database, from its own statements, with one visit of `me`.
fn photon_file(dir: &Path, file: &Path, me: &str) {
    let conn = hs::open(&dir.join("other.sqlite3")).unwrap();
    conn.execute_batch(&format!(
        "ATTACH '{}' AS p;
         CREATE TABLE p.worlds (id INTEGER PRIMARY KEY AUTOINCREMENT, world_id TEXT NOT NULL UNIQUE, name TEXT, name_source TEXT, alias TEXT, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL);
         CREATE TABLE p.sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, log_file TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER, world_id INTEGER NOT NULL REFERENCES worlds(id), instance_id TEXT);
         CREATE TABLE p.session_players (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, user_id TEXT NOT NULL, display_name TEXT NOT NULL, joined_at INTEGER NOT NULL, left_at INTEGER, UNIQUE(session_id, user_id));
         INSERT INTO p.worlds VALUES (1, 'wrld_00000000-0000-4000-8000-000000000001', 'One', NULL, NULL, '', '');
         INSERT INTO p.sessions VALUES (1, 'a', 1790000000, 1790003600, 1, '1');
         INSERT INTO p.session_players VALUES (1, 1, '{me}', 'Me', 1790000000, 1790003600);
         DETACH p;",
        file.display()
    ))
    .unwrap();
}

/// VRChatActivityTools' database with one visit to the world of this number: nothing in it says whose it is.
fn activity_file(dir: &Path, file: &Path, world: u8) {
    hs::open(&dir.join("other.sqlite3"))
        .unwrap()
        .execute_batch(&format!(
            "ATTACH '{}' AS p;
             CREATE TABLE p.ActivityLogs (ID INTEGER PRIMARY KEY AUTOINCREMENT, ActivityType INTEGER, Timestamp TEXT, NotificationID TEXT, UserID TEXT, UserName TEXT, WorldID TEXT, WorldName TEXT);
             INSERT INTO p.ActivityLogs (ActivityType, Timestamp, WorldID, WorldName) VALUES (0, '2026-09-21 14:13:2{world}', 'wrld_00000000-0000-4000-8000-00000000000{world}:1', 'One');
             DETACH p;",
            file.display()
        ))
        .unwrap();
}

/// Astra #6: a recorder imported once whose import of a grown database was stopped part way goes on, even while its
/// card is not offered again (the look returned before checking).
#[test]
fn a_stopped_import_of_an_imported_recorder_goes_on() {
    let dir = Folder::new("look");
    let db = dir.0.join("VRCX.sqlite3");
    std::fs::write(&db, vec![0u8; 4096]).unwrap();
    let conn = hs::open(&dir.0.join("history.sqlite3")).unwrap();
    let done = hi::Imported { bytes: 4096, ..hi::Imported::default() };
    hs::set_meta(&conn, "imported:vrcx", &serde_json::to_string(&done).unwrap()).unwrap();
    hs::set_meta(&conn, "import_run:vrcx", "abc-10 5000").unwrap();
    let Look { resume, .. } = look_in(&conn, ME, vec![(Tool::Vrcx, db)], &AtomicBool::new(false));
    assert_eq!(resume, [What::Tool(Tool::Vrcx)]);
}

/// Live check of part B: a look at Home while a stopped import went on asked for it again, and it ran twice.
#[test]
fn an_import_asked_while_it_runs_or_waits_runs_once() {
    let mut q = Queue { waiting: Vec::new(), busy: false, running: None };
    assert!(q.ask(ME, What::Tool(Tool::Vrcnext)), "the thread starts");
    assert!(!q.ask(ME, What::Tool(Tool::Vrcx)));
    assert_eq!(q.next(), Some((ME.to_string(), What::Tool(Tool::Vrcnext))));
    assert!(!q.ask(ME, What::Tool(Tool::Vrcnext)), "running: not again");
    assert!(!q.ask(ME, What::Tool(Tool::Vrcx)), "waiting: not twice");
    assert_eq!(q.next(), Some((ME.to_string(), What::Tool(Tool::Vrcx))));
    // Each file of its own, and a yes is of its own content: neither the file it was read from nor another content's yes stands for it.
    let file = |name: &str| What::File(name.into());
    let mine = |id: &str| What::Mine { tool: Tool::Vrcaa, id: id.into(), picked: true };
    let asked = [file("one.db"), file("one.db"), mine("a"), file("two.db"), mine("b"), mine("a")];
    asked.into_iter().for_each(|what| assert!(!q.ask(ME, what)));
    for what in [file("one.db"), mine("a"), file("two.db"), mine("b")] {
        assert_eq!(q.next(), Some((ME.to_string(), what)));
    }
    assert_eq!(q.next(), None);
    assert!(!q.busy);
    assert!(q.ask(ME, What::Tool(Tool::Vrcnext)), "asked again after it ran: it runs again");
}

#[test]
fn a_card_is_set_replaced_and_taken_away() {
    let mut s = Status::default();
    set_card(&mut s, Tool::Vrcx, Some(CardState::Importing { done: 0, total: 0 }));
    set_card(&mut s, Tool::Vrcnext, Some(CardState::Importing { done: 1, total: 2 }));
    set_card(&mut s, Tool::Vrcx, Some(CardState::Failed { why: Why::Store }));
    assert_eq!(s.cards.len(), 2);
    assert_eq!(s.cards[0].state, CardState::Failed { why: Why::Store });
    set_card(&mut s, Tool::Vrcx, None);
    assert_eq!(s.cards.iter().map(|c| c.tool).collect::<Vec<_>>(), vec![Tool::Vrcnext]);
}

/// Batch 1236, the whole way of a picked file: read for the account on show, said in its row and listed, and nothing of it on Home; one that is no
/// database says so and leaves what was there; another account on show sees none of it; taken out again, nothing of it is left.
#[test]
fn a_picked_file_comes_into_the_history_of_the_account_on_show_and_goes_again() {
    let _alone = alone();
    let ctl = Controller::new(orbiters_core::settings::Settings::default());
    let (me, dir) = (somebody(), Folder::new("file"));
    let (file, bad) = (dir.0.join("a copy of something"), dir.0.join("holiday.db"));
    photon_file(&dir.0, &file, &me);
    std::fs::write(&bad, "x".repeat(5000)).unwrap();

    signed_in(&ctl, &me);
    ctl.db_import(picked(&file, &me));
    until(&ctl, "the import", |s| matches!(&s.file, Some(FileState::Done { tool: Tool::PhotoN, imported }) if imported.visits == 1));
    let got = ctl.view().db_import.clone();
    assert!(got.cards.is_empty());
    assert_eq!(got.once.iter().map(|o| (o.tool, o.here, o.came.visits)).collect::<Vec<_>>(), [(Tool::PhotoN, false, 1)]);
    assert_eq!(stays(&me), 1);
    ctl.db_import(picked(&bad, &me));
    until(&ctl, "the refusal", |s| s.file == Some(FileState::Failed { why: Why::Refused(No::NotOne) }));
    assert_eq!(stays(&me), 1);
    // The next look keeps both, and one for another account has neither.
    ctl.db_import(Ask::Look);
    until(&ctl, "a look", |s| s.looked && s.whose == me);
    assert!(ctl.view().db_import.once.len() == 1 && ctl.view().db_import.file.is_some());
    let other = somebody();
    signed_in(&ctl, &other);
    // A press for the account that was on show takes nothing out of this one's, nor of its own.
    ctl.db_import(Ask::Remove { tool: Tool::PhotoN, account: me.clone() });
    // Nor does a card that was still the first one's import into this one's history, or close one of its cards.
    ctl.db_import(Ask::Import { tool: Tool::PhotoN, account: me.clone() });
    ctl.db_import(Ask::Close { tool: Tool::PhotoN, account: me.clone() });
    assert!(!QUEUE.locked().busy && closed(&hs::open_account(&other).unwrap(), Tool::PhotoN).is_none());
    ctl.db_import(Ask::Look);
    until(&ctl, "the other's look", |s| s.whose == other);
    assert!(ctl.view().db_import.once.is_empty() && ctl.view().db_import.file.is_none());
    assert_eq!(stays(&me), 1);
    signed_in(&ctl, &me);
    ctl.db_import(Ask::Look);
    until(&ctl, "a look again", |s| s.whose == me && s.once.len() == 1);
    ctl.db_import(Ask::Remove { tool: Tool::PhotoN, account: me.clone() });
    until(&ctl, "the removal", |s| s.once.is_empty());
    assert_eq!(stays(&me), 0);
}

/// A smaller tool's database here is offered with what it holds; one that cannot be had is not offered on Home and says why in the settings, without
/// being copied again at every look; one imported from a file is listed though nothing of it is here; after all of it was taken out, here or on
/// another computer, only the settings' row is left.
#[test]
fn the_smaller_tools_are_offered_refused_and_remembered() {
    let dir = Folder::new("once");
    let conn = hs::open(&dir.0.join("history.sqlite3")).unwrap();
    let (photon, bad) = (dir.0.join("library.db"), dir.0.join("vrcm.db"));
    photon_file(&dir.0, &photon, ME);
    std::fs::write(&bad, "not a database at all, only some text that is long enough".repeat(40)).unwrap();
    // Something of VRCAA's, from another computer: no import is known here.
    conn.execute("INSERT INTO watched (at, url, title, world, source) VALUES (5, 'https://example.org/a', '', '', 6)", []).unwrap();
    let found = vec![(Tool::PhotoN, photon), (Tool::Vrcm, bad.clone())];
    let stop = AtomicBool::new(false);
    let look = |found: &[(Tool, PathBuf)]| look_in(&conn, ME, found.to_vec(), &stop);
    let Look { cards, resume, once, gone } = look(&found);
    assert!(resume.is_empty() && !gone);
    assert_eq!(cards.iter().map(|c| c.tool).collect::<Vec<_>>(), [Tool::PhotoN], "{cards:?}");
    assert!(matches!(&cards[0].state, CardState::Offer { preview, .. } if preview.visits == 1));
    let rows = |once: &[Once]| once.iter().map(|o| (o.tool, o.here, o.came.any, o.refused)).collect::<Vec<_>>();
    assert_eq!(rows(&once), [(Tool::Vrcm, true, false, Some(No::NotOne)), (Tool::Vrcaa, false, true, None), (Tool::PhotoN, true, false, None)]);
    // The same file: known from the last look, whose words show that.
    let kept = hs::meta(&conn, "import_look:vrcm").unwrap().replace("NotOne", "Damaged");
    hs::set_meta(&conn, "import_look:vrcm", &kept).unwrap();
    assert_eq!(look(&found).once[0].refused, Some(No::Damaged));
    std::fs::write(&bad, "another text, of another length").unwrap();
    assert_eq!(look(&found).once[0].refused, Some(No::NotOne), "another file is looked at");
    // Imported, then taken out: the settings' row alone. The same when it was taken out on another computer, which knows nothing of this one's words.
    let held = foreign::take(&conn, ME, &found[0].1, None, 1_790_100_000, &stop).unwrap();
    foreign::import(&conn, ME, &held, false, false, 1_790_100_000, &stop, &mut |_, _| {}).unwrap();
    assert!(matches!(look(&found).cards[0].state, CardState::Done { .. }));
    for table in ["stays", "sessions", "observed"] {
        conn.execute(&format!("DELETE FROM {table} WHERE source = 10"), []).unwrap();
    }
    for turn in ["there", "here"] {
        let Look { cards, once, .. } = look(&found);
        assert!(cards.is_empty(), "taken out {turn}: {cards:?}");
        assert!(once.iter().any(|o| o.tool == Tool::PhotoN && o.here && o.imported.is_none() && !o.came.any));
        foreign::remove(&conn, Tool::PhotoN).unwrap();
        close(&conn, Tool::PhotoN, REMOVED);
    }
}

/// The import of a picked file was cut short by a quit: the next look goes on with it, of its own copy and never with the database the tool has here;
/// once that copy is gone, it says so until a file is picked.
#[test]
fn a_picked_import_cut_short_goes_on_with_its_own_copy() {
    let _alone = alone();
    let ctl = Controller::new(orbiters_core::settings::Settings::default());
    let (me, dir) = (somebody(), Folder::new("cut"));
    let file = dir.0.join("picked.db");
    photon_file(&dir.0, &file, &me);
    let cut = || {
        let conn = hs::open_account(&me).unwrap();
        let stop = AtomicBool::new(false);
        let held = foreign::take(&conn, &me, &file, None, now(), &stop).unwrap();
        let got = foreign::import(&conn, &me, &held, true, false, now(), &stop, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert_eq!(got.unwrap_err(), hi::Failed::Stopped);
        conn
    };
    drop(cut());
    let kept = file.with_extension("away");
    std::fs::rename(&file, &kept).unwrap();
    signed_in(&ctl, &me);
    ctl.db_import(Ask::Look);
    until(&ctl, "the rest", |s| s.once.iter().any(|o| o.imported.is_some()));
    assert_eq!(stays(&me), 1, "though the file itself is gone");
    std::fs::rename(&kept, &file).unwrap();
    let conn = cut();
    let copies = Path::new(conn.path().unwrap()).parent().unwrap().join("imports");
    let mine: Vec<PathBuf> = std::fs::read_dir(&copies).unwrap().flatten().map(|e| e.path()).filter(|p| hs::meta(&conn, "import_run:vrcphoton").unwrap().contains(p.file_name().unwrap().to_str().unwrap())).collect();
    assert_eq!(mine.len(), 1);
    std::fs::remove_file(&mine[0]).unwrap();
    ctl.db_import(Ask::Look);
    until(&ctl, "that it is gone", |s| s.file == Some(FileState::Failed { why: Why::Refused(No::Gone) }));
    // Said after another start too, until one is picked.
    ctl.update(|s| s.db_import = Status::default());
    ctl.db_import(Ask::Look);
    until(&ctl, "that it is gone", |s| s.file == Some(FileState::Failed { why: Why::Refused(No::Gone) }));
    ctl.db_import(picked(&file, &me));
    until(&ctl, "the import", |s| matches!(s.file, Some(FileState::Done { .. })));
    assert!(!foreign::gone(&conn));
}

/// The account on show changed while the file window was open: the file goes into nobody's history, and the row says to choose again.
#[test]
fn a_file_chosen_for_another_account_is_asked_for_again() {
    let _alone = alone();
    let ctl = Controller::new(orbiters_core::settings::Settings::default());
    let (first, second, dir) = (somebody(), somebody(), Folder::new("whose"));
    let file = dir.0.join("f");
    photon_file(&dir.0, &file, &second);
    signed_in(&ctl, &first);
    // The window opens here, for the first one.
    signed_in(&ctl, &second);
    ctl.db_import(picked(&file, &first));
    assert_eq!(ctl.view().db_import.file, Some(FileState::Failed { why: Why::OtherShown }));
    assert!(!QUEUE.locked().waiting.iter().any(|(a, _)| *a == first || *a == second));
    // The look the other account starts leaves it there.
    ctl.db_import(Ask::Look);
    until(&ctl, "a look", |s| s.looked);
    assert_eq!(ctl.view().db_import.file, Some(FileState::Failed { why: Why::OtherShown }));
    assert_eq!((stays(&first), stays(&second)), (0, 0));
}

/// A file that does not say whose it is comes in only once the person said that it is theirs, and then what they were asked about comes in, whatever is
/// at its place by then. With a no nothing of it is left.
#[test]
fn a_file_that_does_not_say_whose_it_is_is_asked_about() {
    let _alone = alone();
    let ctl = Controller::new(orbiters_core::settings::Settings::default());
    let (me, dir) = (somebody(), Folder::new("unsaid"));
    signed_in(&ctl, &me);
    let file = dir.0.join("f");
    activity_file(&dir.0, &file, 1);
    let asked = || {
        until(&ctl, "the question", |s| matches!(s.file, Some(FileState::Whose { .. })));
        let Some(FileState::Whose { tool: Tool::ActivityTools, id, account }) = ctl.view().db_import.file.clone() else { panic!() };
        assert_eq!(account, me);
        id
    };
    let answer = |id: &str, yes: bool| ctl.db_import(Ask::Mine { tool: Tool::ActivityTools, id: id.into(), account: me.clone(), picked: true, yes });
    ctl.db_import(picked(&file, &me));
    let first = asked();
    assert_eq!(stays(&me), 0);
    answer(&first, false);
    assert_eq!(ctl.view().db_import.file, None);
    assert!(!ASKED.locked().iter().any(|a| a.account == me));
    answer(&first, true);
    until(&ctl, "nothing", |s| s.file.is_none());
    assert_eq!(stays(&me), 0, "thrown away with the no");

    ctl.db_import(picked(&file, &me));
    assert_eq!(asked(), first, "the same content");
    std::fs::remove_file(&file).unwrap();
    activity_file(&dir.0, &file, 2);
    answer(&first, true);
    until(&ctl, "the import", |s| matches!(&s.file, Some(FileState::Done { tool: Tool::ActivityTools, imported }) if imported.visits == 1));
    let world: String = hs::open_account(&me).unwrap().query_row("SELECT world FROM stays WHERE source = 7", [], |r| r.get(0)).unwrap();
    assert!(world.ends_with('1'), "what was asked about, not what lies there now: {world}");

    // They say yes, and another account comes on show while it waits for the importer: it still comes in.
    std::fs::remove_file(&file).unwrap();
    activity_file(&dir.0, &file, 3);
    ctl.db_import(picked(&file, &me));
    let third = asked();
    while QUEUE.locked().busy {
        std::thread::sleep(Duration::from_millis(5));
    }
    QUEUE.locked().busy = true;
    answer(&third, true);
    let other = somebody();
    signed_in(&ctl, &other);
    ctl.db_import(Ask::Look);
    until(&ctl, "the other's look", |s| s.whose == other);
    let (account, what) = QUEUE.locked().next().unwrap();
    ctl.do_one(&account, &what);
    assert_eq!(QUEUE.locked().next(), None);
    assert_eq!((stays(&me), stays(&other)), (2, 0));
}
