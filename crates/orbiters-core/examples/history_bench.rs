//! Timings of the account history store (batch 1214), numbers only:
//! `cargo run -p orbiters-core --release --example history_bench -- <scratch dir> [--real <root>]`.
//!
//! - Made-up histories at the owner's volume (278 friends over 1,235 days, as VRCX's own) and at ten times it: the
//!   store's size, a heatmap cold (a reader just opened) and warm, for every period, p50 / p99 over many friends.
//! - The write cost of the live list: 223 friends, 40 of them coming and going, written every 30 s as the app does.
//! - With `--real <root>` (COPIES of VRCX / VRCX-0 / VRCNext under `<root>`, as under Roaming): one pass of each into a
//!   store, its time and size, and every friend's heatmap from the store against the per-friend reader of batch 1211,
//!   for every period: how many are identical. Friends are never named; nothing of their rows is printed.

use orbiters_core::history_store::{self, Source};
use orbiters_core::presence_history::{self as ph, Period};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn size_mb(path: &Path) -> f64 {
    ["", "-wal"]
        .iter()
        .map(|s| {
            let mut p = path.as_os_str().to_owned();
            p.push(s);
            std::fs::metadata(PathBuf::from(p)).map_or(0, |m| m.len())
        })
        .sum::<u64>() as f64
        / 1_048_576.0
}

fn friend_id(f: usize) -> String {
    format!("usr_{:08x}-0000-4000-8000-{:012x}", f as u32, f as u64)
}

fn bench_volume(dir: &Path, label: &str, friends: usize, days: i64, now: i64) -> anyhow::Result<()> {
    let account = "usr_aaaaaaaa-0000-4000-8000-000000000000";
    let path = dir.join(format!("bench-{label}.sqlite3"));
    for s in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(s);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    let t = Instant::now();
    let mut conn = history_store::open(&path)?;
    history_store::synthetic(&mut conn, account, friends, days, now, Source::Vrcx)?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    let sessions: i64 = conn.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))?;
    drop(conn);
    println!("{label}: {friends} friends, {days} days, {sessions} sessions, store {:.1} MB, filled in {:.1} s", size_mb(&path), t.elapsed().as_secs_f64());

    let picks: Vec<usize> = (0..friends).step_by((friends / 60).max(1)).collect();
    // Cold: a reader opened for the ask (the first heatmap after the app starts), 3-month view.
    let mut cold = Vec::new();
    for &f in &picks {
        let t = Instant::now();
        let mut r = history_store::Reader::open(&path, account).expect("store");
        let raw = r.raw(&friend_id(f), now)?;
        let hm = ph::aggregate(&friend_id(f), &raw, Period::Days90, now);
        cold.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(hm.session_count > 0);
    }
    println!("  cold 3 months (open + read + sums): p50 {:.2} ms, p99 {:.2} ms", pct(&mut cold.clone(), 0.5), pct(&mut cold, 0.99));
    let mut r = history_store::Reader::open(&path, account).expect("store");
    let _ = r.raw(&friend_id(0), now)?;
    for period in Period::ALL {
        let (mut read, mut sums, mut total) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..3 {
            for &f in &picks {
                let t0 = Instant::now();
                let raw = r.raw(&friend_id(f), now)?;
                let t1 = Instant::now();
                let _ = ph::aggregate(&friend_id(f), &raw, period, now);
                read.push((t1 - t0).as_secs_f64() * 1000.0);
                sums.push(t1.elapsed().as_secs_f64() * 1000.0);
                total.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        println!(
            "  warm {period:?}: total p50 {:.2} / p99 {:.2} ms (read p50 {:.2}, sums p50 {:.2})",
            pct(&mut total.clone(), 0.5),
            pct(&mut total, 0.99),
            pct(&mut read, 0.5),
            pct(&mut sums, 0.5)
        );
    }
    Ok(())
}

fn bench_writes(dir: &Path, now: i64) -> anyhow::Result<()> {
    let account = "usr_bbbbbbbb-0000-4000-8000-000000000000";
    let path = dir.join("bench-live.sqlite3");
    let _ = std::fs::remove_file(&path);
    let mut conn = history_store::open(&path)?;
    let roster: Vec<String> = (0..223).map(friend_id).collect();
    let mut rec = history_store::LiveRecorder::default();
    let mut pending = history_store::Pending::default();
    let (mut flush_ms, mut rows) = (Vec::new(), 0usize);
    let start = now - 4 * 3600;
    let mut last_flush = start;
    // Four hours of looks every 2 s (a busy evening: someone changes every look), 40 friends coming and going.
    let mut t = start;
    let mut step = 0u64;
    while t < now {
        let friends: Vec<(String, bool)> = roster
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i < 40 && ((step / 30 + i as u64 * 7) % 5 != 0)))
            .collect();
        pending.add(rec.observe(account, t, &friends, true, (step / 600) % 2 == 0));
        if t - last_flush >= 30 || pending.len() >= 64 {
            let p = std::mem::take(&mut pending);
            let t0 = Instant::now();
            rows += history_store::apply_live(&mut conn, p)?;
            flush_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            last_flush = t;
        }
        t += 2;
        step += 1;
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    let n = flush_ms.len();
    let sum: f64 = flush_ms.iter().sum();
    println!(
        "live list, 223 friends, 40 coming and going, 4 h: {n} writes, {rows} row writes, write p50 {:.2} ms p99 {:.2} ms, {:.0} ms in all ({:.3}% of the time), store {:.2} MB",
        pct(&mut flush_ms.clone(), 0.5),
        pct(&mut flush_ms, 0.99),
        sum,
        sum / (4.0 * 3600.0 * 1000.0) * 100.0,
        size_mb(&path)
    );
    Ok(())
}

fn real(root: &Path, dir: &Path, now: i64) -> anyhow::Result<()> {
    // The app's own folders under `dir`, the other apps' copies at `root` (as under Roaming).
    orbiters_core::paths::set_roots(orbiters_core::paths::Roots {
        config: root.to_path_buf(),
        local_data: dir.join("local"),
        cache: dir.join("cache"),
        documents: dir.join("documents"),
    })?;
    let vrcx0 = root.join("VRCX-0").join("VRCX-0.sqlite3");
    let vrcx = root.join("VRCX").join("VRCX.sqlite3");
    let probe = if vrcx0.is_file() { vrcx0 } else { vrcx };
    let account: String = rusqlite::Connection::open_with_flags(&probe, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?
        .query_row("SELECT value FROM configs WHERE key IN ('config:vrcx_lastuserloggedin', 'config:lastuserloggedin') LIMIT 1", [], |r| r.get(0))
        .or_else(|_| {
            rusqlite::Connection::open_with_flags(&probe, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?.query_row("SELECT user_id FROM owners ORDER BY id LIMIT 1", [], |r| r.get(0))
        })?;
    let store = history_store::file(&account);
    let _ = std::fs::remove_file(&store);
    let mut conn = history_store::open_account(&account)?;
    for r in history_store::mirror_account(&mut conn, &account, now) {
        println!("pass {}: {} rows, {} people, {} ms, copied {}, {:?}", r.source.key(), r.rows, r.people, r.millis, r.copied, r.skipped);
    }
    let t = Instant::now();
    let again = history_store::mirror_account(&mut conn, &account, now);
    println!("second pass (unchanged files): {} ms, {:?}", t.elapsed().as_millis(), again.iter().map(|r| r.skipped).collect::<Vec<_>>());
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    println!("store {:.1} MB", size_mb(&store));
    let people: Vec<String> = {
        let mut q = conn.prepare("SELECT DISTINCT u.vrc_id FROM members m JOIN users u ON u.id = m.user_idx")?;
        let v = q.query_map([], |r| r.get(0))?.flatten().collect();
        v
    };
    drop(conn);
    let mut reader = history_store::Reader::open(&store, &account).expect("store");
    let (mut same, mut differ, mut old_ms, mut new_ms) = (vec![0usize; 6], vec![0usize; 6], Vec::new(), Vec::new());
    let mut cells_off = 0usize;
    let mut worst_hours = 0f32;
    for (k, person) in people.iter().enumerate() {
        let t0 = Instant::now();
        let raw_new = reader.raw(person, now)?;
        let hm_new: Vec<_> = Period::ALL.iter().map(|p| ph::aggregate(person, &raw_new, *p, now)).collect();
        new_ms.push(t0.elapsed().as_secs_f64() * 1000.0 / 6.0);
        // The batch 1211 reader for a sample (it takes seconds a friend).
        if k % 12 != 0 {
            continue;
        }
        let t1 = Instant::now();
        let raw_old = ph::load_raw_presence(&account, person, now, false, false);
        old_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
        for (i, p) in Period::ALL.iter().enumerate() {
            let hm_old = ph::aggregate(person, &raw_old, *p, now);
            if hm_old.friend == hm_new[i].friend && hm_old.session_count == hm_new[i].session_count {
                same[i] += 1;
            } else {
                differ[i] += 1;
                cells_off += hm_old.friend.share_pct.iter().zip(&hm_new[i].friend.share_pct).filter(|(a, b)| a != b).count();
                worst_hours = worst_hours.max((hm_old.friend_hours - hm_new[i].friend_hours).abs());
            }
        }
    }
    println!("{} friends in the store; heatmap per period from the store: p50 {:.2} ms, p99 {:.2} ms", people.len(), pct(&mut new_ms.clone(), 0.5), pct(&mut new_ms, 0.99));
    if !old_ms.is_empty() {
        println!("batch 1211 reader on the same copies: p50 {:.0} ms, p99 {:.0} ms a friend", pct(&mut old_ms.clone(), 0.5), pct(&mut old_ms, 0.99));
    }
    for (i, p) in Period::ALL.iter().enumerate() {
        println!("  {p:?}: identical friend grid and sessions {} / {}", same[i], same[i] + differ[i]);
    }
    println!("  differing cells in all: {cells_off}, largest difference in online hours {worst_hours:.2}");
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).ok_or_else(|| anyhow::anyhow!("usage: history_bench <scratch dir> [--real <root>] [--skip-synthetic]"))?);
    std::fs::create_dir_all(&dir)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if let Some(root) = args.iter().position(|a| a == "--real").and_then(|i| args.get(i + 1)) {
        real(Path::new(root), &dir.join("real"), now)?;
    }
    if !args.iter().any(|a| a == "--skip-synthetic") {
        bench_writes(&dir, now)?;
        bench_volume(&dir, "1x", 278, 1235, now)?;
        bench_volume(&dir, "10x", 2780, 1235, now)?;
    }
    Ok(())
}
