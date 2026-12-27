//! Databases made from the tools' own CREATE statements ([`layout`]'s references), N4N0's own store, and the tools' own INSERT statements
//! run after ours. Nothing here is near a real folder.

use super::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};

mod others;
mod fourth;
mod random;
mod review;
mod safety;
mod second;
mod third;
mod vrcnext;
mod vrcx;

thread_local! {
    static HOOK: RefCell<Option<(At, Box<dyn FnMut()>)>> = const { RefCell::new(None) };
}

/// The moments a test can step in.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// Everything written, nothing committed.
    Commit,
    /// Committed, and all of it still in the write-ahead log.
    Committed,
    /// The log is about to be emptied.
    Log,
}

fn reached(at: At) {
    HOOK.with_borrow_mut(|h| {
        if let Some((when, h)) = h {
            if *when == at {
                h()
            }
        }
    });
}

pub(super) fn before_commit() {
    reached(At::Commit);
}

pub(super) fn after_commit() {
    reached(At::Committed);
}

pub(super) fn before_log() {
    reached(At::Log);
}

fn at(when: At, f: impl FnMut() + 'static) {
    HOOK.with_borrow_mut(|h| *h = Some((when, Box::new(f))));
}

fn at_commit(f: impl FnMut() + 'static) {
    at(At::Commit, f);
}

pub(super) const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
pub(super) const U: &str = "usr000000000000400080000000000000ff";
/// 2026-12-23T12:00:00Z.
pub(super) const T: i64 = 1_798_027_200_000;
pub(super) const MIN: i64 = 60_000;
pub(super) const HOUR: i64 = 60 * MIN;

pub(super) fn who(n: u8) -> String {
    format!("usr_00000000-0000-4000-8000-0000000000{n:02x}")
}

pub(super) struct Bench {
    dir: PathBuf,
    pub store: Connection,
    pub found: Found,
    pub keeper: Keeper,
    pub now: i64,
    pub runs: Cell<Option<bool>>,
    pub free: Cell<Option<u64>>,
    pub logs: Vec<(i64, i64)>,
    pub vrchat: Cell<bool>,
    /// When the switch was turned on (0: off).
    pub since: i64,
    /// Who has the file open is asked of the system.
    real_holders: bool,
    /// Another program has it open from this look of a pass on.
    held_from_look: Cell<Option<u32>>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        HOOK.with_borrow_mut(|h| *h = None);
        // Windows keeps a folder while a file in it is open: what is held open is closed first.
        self.store = Connection::open_in_memory().unwrap();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The tool's database as a new installation makes it, with the account signed in once.
pub(super) fn make(tool: Tool, path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    let sql = match tool {
        Tool::Vrcx => layout::VRCX,
        Tool::Vrcx0 => layout::VRCX0,
        Tool::Vrcx0Nanashi => layout::NANASHI,
        _ => layout::VRCNEXT,
    };
    db.execute_batch(&sql.replace("{u}", U)).unwrap();
    match tool {
        Tool::Vrcx => db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_databaseversion', '18')").unwrap(),
        Tool::Vrcx0 => db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_0_databaseversion', '18'); PRAGMA user_version = 1").unwrap(),
        Tool::Vrcx0Nanashi => db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_0_databaseversion', '18'); INSERT INTO gamelog_revision VALUES (1, 0); PRAGMA user_version = 2").unwrap(),
        _ => {}
    }
}

thread_local! {
    /// How often a database was read through on this thread.
    pub static CHECKS: Cell<u32> = const { Cell::new(0) };
    /// How often the tool is looked for on this thread while something takes long.
    pub static LOOKS: Cell<Duration> = const { Cell::new(Duration::from_millis(40)) };
    /// Whether the last watched work was ended in its middle, not at its own end.
    pub static CUT_SHORT: Cell<bool> = const { Cell::new(false) };
}

impl Bench {
    /// A tool's database with the switch turned on at [`T`].
    pub fn new(tool: Tool) -> Bench {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-other-tools-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tool.sqlite3");
        make(tool, &path);
        let store = hs::open(&dir.join("own.sqlite3")).unwrap();
        let mut b = Bench { dir, store, found: Found { tool, path }, keeper: Keeper::default(), now: T, runs: Cell::new(Some(false)), free: Cell::new(Some(100 << 30)), logs: Vec::new(), vrchat: Cell::new(false), since: 0, real_holders: false, held_from_look: Cell::new(None) };
        assert_eq!(b.pass().standing, Standing::UpToDate);
        b
    }

    /// The first check of the file is behind it (it waits while VRChat runs).
    pub fn checked(&mut self) {
        self.note(|n| n.checked = true);
    }

    /// Changes what is noted of the tool's file.
    fn note(&self, f: impl FnOnce(&mut notes::FileNote)) {
        let dir = self.dir.join("backups");
        let (mut notes, _) = Notes::load(&dir).unwrap();
        f(notes.file(&backup::real(&self.found.path)));
        notes.save(&dir).unwrap();
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn pass_with(&mut self, on: bool, runs: &dyn Fn(Tool) -> Option<bool>) -> Done {
        let (free, vrchat) = (self.free.get(), self.vrchat.get());
        self.since = if !on { 0 } else if self.since > 0 { self.since } else { self.now };
        let (real, from, looks) = (self.real_holders, self.held_from_look.get(), Cell::new(0));
        let held = |path: &Path| {
            looks.set(looks.get() + 1);
            if real { place::held(path) } else { Some(from.is_some_and(|n| looks.get() >= n)) }
        };
        let world = World { runs, held: &held, free: &|_| free, backups: self.dir.join("backups"), logs: self.logs.clone(), vrchat: &|| vrchat, now: self.now };
        self.keeper.pass(&mut self.store, ME, "Me", &self.found, self.since, &world)
    }

    pub fn pass(&mut self) -> Done {
        let runs = self.runs.get();
        self.pass_with(true, &|_| runs)
    }

    /// A pass that wrote: how many entries.
    pub fn wrote(&mut self) -> u64 {
        let d = self.pass();
        assert!(matches!(d.standing, Standing::UpToDate | Standing::Waits(_)), "{:?}", d.standing);
        d.wrote
    }

    /// Orbiters ends right after a write was committed.
    pub fn ends_after_commit(&mut self) {
        at(At::Committed, || std::panic::resume_unwind(Box::new(())));
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.pass()));
        HOOK.with_borrow_mut(|h| *h = None);
        assert!(ended.is_err(), "it wrote");
        self.keeper = Keeper::default();
    }

    /// The tool was ended by force and left `mb` megabytes in its log (a table `filler`, a row each).
    pub fn leave_a_log(&self, mb: usize) {
        let db = self.db();
        db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
        db.execute_batch("PRAGMA wal_autocheckpoint = 0; CREATE TABLE filler (x)").unwrap();
        for _ in 0..mb {
            db.execute("INSERT INTO filler VALUES (zeroblob(1048576))", []).unwrap();
        }
    }

    fn copies(&self) -> backup::Copies {
        backup::copies(&self.dir.join("backups"), self.found.tool, &self.found.path, self.now)
    }

    /// "Restore", with the copy from before N4N0 first wrote.
    pub fn restore_first(&mut self) {
        let copy = self.copies().first.expect("the first copy").path;
        let world = World { runs: &|_| Some(false), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: self.dir.join("backups"), logs: Vec::new(), vrchat: &|| false, now: self.now };
        restore(&self.found, &copy, &world).unwrap();
        self.keeper.look_again();
    }

    /// The copies that have a table `name`.
    pub fn copies_with(&self, name: &str) -> usize {
        std::fs::read_dir(self.dir.join("backups"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".sqlite3"))
            .filter(|e| Connection::open(e.path()).unwrap().query_row("SELECT 1 FROM sqlite_schema WHERE name = ?1", [name], |_| Ok(())).is_ok())
            .count()
    }

    pub fn replaced(&self) -> usize {
        self.copies().replaced.len()
    }

    /// Another VRChat account of the same person, with a history of its own.
    pub fn another_account(&self) -> (Connection, Keeper) {
        (hs::open(&self.dir.join("own-2.sqlite3")).unwrap(), Keeper::default())
    }

    pub fn swap(&mut self, other: &mut (Connection, Keeper)) {
        std::mem::swap(&mut self.store, &mut other.0);
        std::mem::swap(&mut self.keeper, &mut other.1);
    }

    /// N4N0 read on in the log: the visit has this length by now.
    pub fn stays_on(&mut self, world: &str, start_ms: i64, seconds: i64) {
        self.store.execute("UPDATE stays SET seconds = ?1 WHERE start_at = ?2 AND world = ?3", params![seconds, start_ms / 1000, format!("wrld_{world}")]).unwrap();
    }

    pub fn db(&self) -> Connection {
        Connection::open(&self.found.path).unwrap()
    }

    /// The moment `ms` as the tool keeps it.
    pub fn moment(&self, ms: i64) -> Value {
        if self.found.tool == Tool::Vrcx0Nanashi { Value::Integer(ms / 1000) } else { Value::Text(iso(ms)) }
    }

    /// The same in an SQL text.
    pub fn literal(&self, ms: i64) -> String {
        match self.moment(ms) {
            Value::Integer(s) => s.to_string(),
            _ => format!("'{}'", iso(ms)),
        }
    }

    /// Every value of `sql`, a row a line; times as text, also of the tool that keeps numbers.
    pub fn rows(&self, sql: &str) -> Vec<String> {
        let db = self.db();
        va::readable_times(&db);
        let mut q = db.prepare(sql).unwrap();
        let n = q.column_count();
        q.query_map([], |r| {
            Ok((0..n)
                .map(|i| match r.get::<_, Value>(i).unwrap() {
                    Value::Null => "NULL".to_string(),
                    Value::Integer(v) => v.to_string(),
                    Value::Real(v) => v.to_string(),
                    Value::Text(v) => format!("'{v}'"),
                    Value::Blob(_) => "blob".into(),
                })
                .collect::<Vec<_>>()
                .join(", "))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    pub fn count(&self, table: &str) -> i64 {
        self.db().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    pub fn journal(&mut self, events: &[Event]) {
        journal::keep(&mut self.store, events, self.now).unwrap();
    }

    /// A visit of N4N0's own store, `source` 0 its own: start and length in seconds, with who was there.
    pub fn stay(&mut self, source: Tool, start_ms: i64, seconds: i64, world: &str, met: &[(u8, i64, i64)]) {
        let start = start_ms / 1000;
        self.store
            .execute("INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, ?3, ?4, ?5, '7~region(eu)')", params![start, format!("wrld_{world}"), source as i64, seconds, format!("World {world}")])
            .unwrap();
        for (n, after, spent) in met {
            let user = hs::user_idx(&self.store, &who(*n)).unwrap();
            self.store.execute("INSERT INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5)", params![user, start + after, source as i64, spent, format!("Friend {n}")]).unwrap();
        }
    }

    pub fn video(&mut self, source: Tool, at_ms: i64, url: &str) {
        self.store.execute("INSERT INTO watched (at, url, source) VALUES (?1, ?2, ?3)", params![at_ms / 1000, url, source as i64]).unwrap();
    }

    /// The log of this computer N4N0 read: its last line and the stay it left open.
    pub fn read_log(&mut self, made_ms: i64, last_ms: i64, open: Option<(i64, &str)>) {
        let stay = open.map(|(at, world)| serde_json::json!({ "start": at / 1000, "world": format!("wrld_{world}"), "instance": "7~region(eu)", "name": "" }));
        let v = serde_json::json!({ "offset": 1, "made": made_ms / 1000, "last_at": last_ms / 1000, "me": ME, "stay": stay });
        hs::set_meta(&self.store, "log:a", &v.to_string()).unwrap();
    }
}

fn vrcx_database(config: &Path, usual: &Path) -> Option<PathBuf> {
    super::vrcx::database(config, usual.to_path_buf())
}

pub(super) fn online(n: u8, at: i64, place: &str) -> Event {
    Event { a: place.into(), b: "World".into(), ..Event::new(&who(n), &format!("Friend {n}"), at, Kind::Online) }
}

pub(super) fn offline(n: u8, at: i64, place: &str, seconds: i64) -> Event {
    Event { a: place.into(), b: "World".into(), seconds, ..Event::new(&who(n), &format!("Friend {n}"), at, Kind::Offline) }
}

pub(super) fn moved(n: u8, at: i64, from: &str, to: &str, seconds: i64) -> Event {
    Event { a: to.into(), b: "World".into(), was_a: from.into(), seconds, ..Event::new(&who(n), &format!("Friend {n}"), at, Kind::Moved) }
}

pub(super) fn status(n: u8, at: i64, was: (&str, &str), is: (&str, &str)) -> Event {
    Event { a: is.0.into(), b: is.1.into(), was_a: was.0.into(), was_b: was.1.into(), ..Event::new(&who(n), &format!("Friend {n}"), at, Kind::Status) }
}

pub(super) fn invite(n: u8, at: i64, id: &str) -> Event {
    Event { a: id.into(), b: "wrld_a:7~region(eu)".into(), was_a: "World a".into(), was_b: "come".into(), ..Event::new(&who(n), &format!("Friend {n}"), at, Kind::Invite) }
}

pub(super) const A: &str = "wrld_a:7~region(eu)";
pub(super) const B: &str = "wrld_b:7~region(eu)";
