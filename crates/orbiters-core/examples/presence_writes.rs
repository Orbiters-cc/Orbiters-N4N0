//! What the recorder of who is online writes, made-up people only: bytes of this process's own writes, saves, how long each holds up the thread that
//! saves, and the size of the file.
//! `cargo run -p orbiters-core --example presence_writes -- <scratch dir> <friends> <online> <seconds between events> [--synced] [--week]`
//!
//! It saves as the app does (`presence_writer_loop`): every 30 s, or at once when much waits. One hour; with `--week` seven days of eight hours, the
//! app started anew each day, for the size. `--synced` puts device sync's triggers on the three tables it writes most and counts the rows it queues
//! for another computer. It uses only what the store offered before b1241 too, so the same file measures an earlier version.

use orbiters_core::history_store::{self, LiveRecorder, Pending, Source};
use std::path::Path;
use std::time::Instant;

fn friend(n: usize) -> String {
    format!("usr_{:08x}-0000-4000-8000-{:012x}", n as u32, n as u64)
}

/// Bytes this process wrote so far.
#[cfg(windows)]
fn written() -> u64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut c = IO_COUNTERS::default();
    // Safety: the pseudo handle of this process and a structure of the call's own type.
    unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) }.map_or(0, |()| c.WriteTransferCount)
}

#[cfg(not(windows))]
fn written() -> u64 {
    0
}

const SYNC: &str = "CREATE TABLE device_changes(seq INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, k TEXT NOT NULL, v TEXT, rev INTEGER NOT NULL, UNIQUE(kind,k));";

fn synced(conn: &history_store::Store) -> anyhow::Result<()> {
    conn.execute_batch(SYNC)?;
    let person = "(SELECT vrc_id FROM users WHERE id=NEW.user_idx)";
    for (table, k, v) in [
        ("users", "json_array(NEW.vrc_id)".to_string(), "json_array(NEW.name,NEW.note,NEW.bio,NEW.last_online_at,NEW.updated_at)"),
        ("sessions", format!("json_array({person},NEW.source,NEW.start_at)"), "json_array(NEW.end_at)"),
        ("observed", "json_array(NEW.source,NEW.kind,NEW.start_at)".to_string(), "json_array(NEW.end_at)"),
    ] {
        for op in ["INSERT", "UPDATE"] {
            conn.execute_batch(&format!(
                "CREATE TRIGGER device_{table}_{op} AFTER {op} ON {table} BEGIN INSERT INTO device_changes(kind,k,v,rev) VALUES('{table}',{k},{v},1)
                ON CONFLICT(kind,k) DO UPDATE SET seq=excluded.seq,rev=rev+1,v=excluded.v WHERE v IS NOT excluded.v; END;"
            ))?;
        }
    }
    Ok(())
}

/// The people, who of them is online, and what the saves took.
struct Run {
    me: &'static str,
    on: Vec<bool>,
    turn: usize,
    rows: usize,
    ms: Vec<f64>,
}

impl Run {
    fn look(&self) -> Vec<(String, bool)> {
        self.on.iter().enumerate().map(|(n, o)| (friend(n), *o)).collect()
    }

    fn save(&mut self, conn: &mut history_store::Store, pending: &mut Pending) -> anyhow::Result<()> {
        let t0 = Instant::now();
        self.rows += history_store::apply_live(conn, std::mem::take(pending))?;
        self.ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        Ok(())
    }

    /// The first look of a run of the app: it writes everybody, whatever the version.
    fn begin(&mut self, conn: &mut history_store::Store, start: i64) -> anyhow::Result<LiveRecorder> {
        let (mut rec, mut pending) = (LiveRecorder::default(), Pending::default());
        pending.add(rec.observe(self.me, start, &self.look(), true, true));
        self.save(conn, &mut pending)?;
        Ok(rec)
    }

    fn go_on(&mut self, conn: &mut history_store::Store, rec: &mut LiveRecorder, start: i64, secs: i64, every: i64) -> anyhow::Result<()> {
        let mut pending = Pending::default();
        let mut last = start;
        for t in start + 1..=start + secs {
            if (t - start) % every == 0 {
                // One comes or goes, in turn, so that as many stay online.
                self.turn += 1;
                let (all, at) = (self.on.len(), self.turn * 7919);
                if let Some(n) = (0..all).map(|k| (at + k) % all).find(|&n| self.on[n] == (self.turn % 2 == 0)) {
                    self.on[n] ^= true;
                }
                pending.add(rec.observe(self.me, t, &self.look(), true, true));
            } else if t - last >= 30 {
                pending.add(rec.heartbeat(t).ok_or_else(|| anyhow::anyhow!("no stretch"))?);
            }
            if !pending.is_empty() && (pending.len() >= 64 || t - last >= 30) {
                self.save(conn, &mut pending)?;
                last = t;
            }
        }
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, friends, online, every, rest @ ..] = args.as_slice() else { anyhow::bail!("presence_writes <scratch dir> <friends> <online> <seconds between events> [--synced] [--week]") };
    let (friends, online, every) = (friends.parse::<usize>()?.max(1), online.parse::<usize>()?, every.parse::<i64>()?.max(1));
    let (sync, week) = (rest.iter().any(|a| a == "--synced"), rest.iter().any(|a| a == "--week"));
    std::fs::create_dir_all(dir)?;
    let path = Path::new(dir).join(format!("presence-writes-{}.sqlite3", std::process::id()));
    let start = 1_790_000_000i64;
    let mut run = Run { me: "usr_aaaaaaaa-0000-4000-8000-000000000000", on: (0..friends).map(|n| n * online / friends != (n + 1) * online / friends).collect(), turn: 0, rows: 0, ms: Vec::new() };
    let mut conn = history_store::open(&path)?;
    history_store::synthetic(&mut conn, run.me, friends, 200, start - 86_400, Source::Vrcx)?;
    if sync {
        synced(&conn)?;
    }
    let count = |c: &history_store::Store, sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let queue = |c: &history_store::Store| if sync { count(c, "SELECT coalesce(max(seq), 0) FROM device_changes") } else { 0 };
    let settle = |c: &history_store::Store| c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    let size = || std::fs::metadata(&path).map_or(0, |m| m.len()) as f64 / 1_048_576.0;
    let mut rec = run.begin(&mut conn, start)?;
    settle(&conn)?;
    // Counted from the first look on.
    (run.rows, run.ms) = (0, Vec::new());
    let (from, queued_from, small) = (written(), queue(&conn), size());
    let minutes = if week {
        for day in 0..7 {
            let morning = start + day * 86_400;
            if day > 0 {
                rec = run.begin(&mut conn, morning)?;
            }
            run.go_on(&mut conn, &mut rec, morning, 8 * 3600, every)?;
        }
        7.0 * 8.0 * 60.0
    } else {
        run.go_on(&mut conn, &mut rec, start, 3600, every)?;
        60.0
    };
    let queued = queue(&conn) - queued_from;
    settle(&conn)?;
    let bytes = written() - from;
    let ms = &mut run.ms;
    ms.sort_by(f64::total_cmp);
    let at = |p: f64| ms[((ms.len() - 1) as f64 * p).round() as usize];
    println!(
        "{friends} friends, {online} online, an event every {every} s, sync {}, {}: {:.3} MB a minute, {} saves, {:.1} rows and {:.1} queued a save, a save {:.2} ms (median) {:.2} (p99) {:.2} (worst), file {small:.2} MB before, {:.2} MB after ({} pages of it free)",
        if sync { "on" } else { "off" },
        if week { "7 days of 8 h" } else { "1 h" },
        bytes as f64 / minutes / 1_048_576.0,
        ms.len(),
        run.rows as f64 / ms.len() as f64,
        queued as f64 / ms.len() as f64,
        at(0.5),
        at(0.99),
        at(1.0),
        size(),
        count(&conn, "PRAGMA freelist_count"),
    );
    drop(conn);
    for end in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(end);
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}
