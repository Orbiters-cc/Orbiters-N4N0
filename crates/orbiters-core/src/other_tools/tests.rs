//! Databases made from the tools' own CREATE statements ([`layout`]'s references), N4N0's own store, and the tools' own INSERT statements
//! run after ours. Nothing here is near a real folder.

use super::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};

mod safety;
mod vrcnext;
mod vrcx;

thread_local! {
    static HOOK: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

/// Called by [`super::write`] with everything written and nothing committed.
pub(super) fn before_commit() {
    HOOK.with_borrow_mut(|h| {
        if let Some(h) = h {
            h()
        }
    });
}

fn at_commit(f: impl FnMut() + 'static) {
    HOOK.with_borrow_mut(|h| *h = Some(Box::new(f)));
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
}

impl Drop for Bench {
    fn drop(&mut self) {
        HOOK.with_borrow_mut(|h| *h = None);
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
        _ => layout::VRCNEXT,
    };
    db.execute_batch(&sql.replace("{u}", U)).unwrap();
    match tool {
        Tool::Vrcx => db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_databaseversion', '18')").unwrap(),
        Tool::Vrcx0 => db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_0_databaseversion', '18'); PRAGMA user_version = 1").unwrap(),
        _ => {}
    }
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
        let mut b = Bench { dir, store, found: Found { tool, path }, keeper: Keeper::default(), now: T, runs: Cell::new(Some(false)), free: Cell::new(Some(100 << 30)), logs: Vec::new() };
        assert_eq!(b.pass().standing, Standing::UpToDate);
        b
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn pass_with(&mut self, on: bool, runs: &dyn Fn(Tool) -> Option<bool>) -> Done {
        let free = self.free.get();
        let world = World { runs, free: &|_| free, backups: self.dir.join("backups"), logs: self.logs.clone(), gentle: false, now: self.now };
        self.keeper.pass(&mut self.store, ME, "Me", &self.found, on, &world)
    }

    pub fn pass(&mut self) -> Done {
        let runs = self.runs.get();
        self.pass_with(true, &|_| runs)
    }

    /// A pass that wrote: how many entries.
    pub fn wrote(&mut self) -> u64 {
        let d = self.pass();
        assert_eq!(d.standing, Standing::UpToDate);
        d.wrote
    }

    pub fn db(&self) -> Connection {
        Connection::open(&self.found.path).unwrap()
    }

    /// Every value of `sql`, a row a line.
    pub fn rows(&self, sql: &str) -> Vec<String> {
        let db = self.db();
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
