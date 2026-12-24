//! Tries what N4N0 writes into another VRChat tool's database (`orbiters_core::other_tools`) on a COPY of it, never on the tool's own:
//!
//! `cargo run --release -p orbiters-core --example other_tools_check -- <vrcx|vrcx0|vrcx0nanashi|vrcnext> <copy> <usr_…>`
//!
//! The copy (with its `-wal` beside it, if any) must be in a folder whose name has `other-tools-trial`; a path in the tools' real folders is
//! refused. It says what of the tables is not as known, then writes a made-up day of a made-up friend, a visit and an invite, says how long
//! each pass took, writes again (nothing may come), and checks the file. Then the tool itself can be opened on the copy. It prints no name,
//! id or path. N4N0's own store and the backup go into the copy's folder.

use orbiters_core::friend_journal::{self as journal, Event, Kind};
use orbiters_core::other_tools::{layout, Found, Keeper, Tool, World};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const FRIEND: &str = "usr_00000000-0000-4000-8000-0000000012ab";

fn allowed(path: &Path) -> bool {
    let Ok(real) = path.canonicalize() else { return false };
    let real = real.to_string_lossy().to_lowercase();
    let own = ["appdata", "application support", ".config", ".local"].iter().any(|f| real.split(['/', '\\']).any(|part| part == *f));
    real.contains("other-tools-trial") && (!own || real.split(['/', '\\']).any(|p| p == "temp"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tool, path, account] = args.as_slice() else { return Err("other_tools_check <vrcx|vrcx0|vrcx0nanashi|vrcnext> <copy> <usr_…>".into()) };
    let tool = match tool.as_str() {
        "vrcx" => Tool::Vrcx,
        "vrcx0" => Tool::Vrcx0,
        "vrcx0nanashi" => Tool::Vrcx0Nanashi,
        "vrcnext" => Tool::Vrcnext,
        _ => return Err("which tool: vrcx, vrcx0, vrcx0nanashi or vrcnext".into()),
    };
    let path = PathBuf::from(path);
    if !allowed(&path) {
        return Err("only a copy, in a folder named other-tools-trial and outside the tools' own folders".into());
    }
    let account = account.as_str();
    {
        let db = Connection::open(&path)?;
        let odd = layout::differs(tool, &db, account)?;
        println!("tables not as known: {}", if odd.is_empty() { "none".into() } else { odd.join("; ") });
        println!("quick_check: {}", db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))?);
    }
    let folder = path.parent().ok_or("no folder")?.to_path_buf();
    let own = folder.join("n4n0-trial.sqlite3");
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", own.display()));
    }
    let mut store = orbiters_core::history_store::open(&own)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    // The switch turned on three days ago, so that a visit of then is one VRCX no longer reads from its logs.
    let then = now - 3 * 86_400_000;
    let found = Found { tool, path: path.clone() };
    let mut keeper = Keeper::default();
    let pass = |keeper: &mut Keeper, store: &mut Connection, now: i64| {
        // Which copy is open is this check's own doing; whether the tool itself runs on this computer does not matter to it.
        let world = World { runs: &|_| Some(false), held: &|_| Some(false), free: &orbiters_core::disk::free_space, backups: folder.join("backups"), logs: Vec::new(), vrchat: &|| false, now };
        keeper.pass(store, account, "N4N0 trial", &found, then, &world)
    };
    println!("switched on: {:?}", pass(&mut keeper, &mut store, then).standing);
    let (a, b) = ("wrld_00000000-0000-4000-8000-00000000000a:12345~region(eu)", "wrld_00000000-0000-4000-8000-00000000000b:54321~region(eu)");
    let at = |min: i64| then + min * 60_000;
    let e = |min, kind| Event::new(FRIEND, "N4N0 trial friend", at(min), kind);
    let day = [
        Event { a: a.into(), b: "Trial world A".into(), ..e(1, Kind::Online) },
        Event { a: b.into(), b: "Trial world B".into(), was_a: a.into(), seconds: 540, ..e(10, Kind::Moved) },
        Event { a: "busy".into(), b: "trial".into(), was_a: "active".into(), was_b: "before".into(), ..e(11, Kind::Status) },
        Event { a: b.into(), b: "Trial world B".into(), seconds: 600, ..e(20, Kind::Offline) },
        Event { a: "not_00000000-0000-4000-8000-0000000012ab".into(), b: a.into(), was_a: "Trial world A".into(), was_b: "trial".into(), ..e(25, Kind::Invite) },
    ];
    journal::keep(&mut store, &day, now)?;
    let user = orbiters_core::history_store::user_idx(&store, FRIEND)?;
    let start = at(30) / 1000;
    store.execute("INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, 'wrld_00000000-0000-4000-8000-00000000000a', 0, 900, 'Trial world A', '12345~region(eu)')", [start])?;
    store.execute("INSERT INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, 0, 600, 'N4N0 trial friend')", [user, start + 60])?;
    store.execute("INSERT INTO watched (at, url, source) VALUES (?1, 'https://example.com/trial', 0)", [start + 120])?;
    for name in ["first write", "again"] {
        let d = pass(&mut keeper, &mut store, now);
        println!("{name}: {:?}, {} entries, {} ms, the database held {} ms, its log taken in in {} ms, backup made: {}", d.standing, d.wrote, d.took_ms, d.held_ms, d.log_ms, d.backed_up);
        keeper.look_again();
    }
    let db = Connection::open(&path)?;
    println!("quick_check: {}", db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))?);
    println!("tables still as known: {}", layout::differs(tool, &db, account)?.is_empty());
    Ok(())
}
