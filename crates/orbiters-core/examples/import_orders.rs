//! Home's three imports in every order (batch 1214), numbers only:
//! `cargo run -p orbiters-core --release --example import_orders -- <scratch dir> <root>`, `<root>` holding COPIES of
//! VRCX (`VRCX/VRCX.sqlite3`), VRCX-0 (`VRCX-0/VRCX-0.sqlite3`) and VRCNext (`VRCNext/VRCNData.db`).
//!
//! For each tool alone and each of the six orders of the three, a fresh store: its rows by table, the near-duplicates
//! left in it (the same world, person, video or place recorded twice a few seconds apart), the friends' online time
//! (no friend-day over 24 h, no overlapping sessions), and a digest of every table, which must be the same in every order.
//! Each order imports every tool twice; each tool's rows must be as when imported alone. With a third argument, a
//! version 2 store (nightly.54-.63) is opened, repaired, imported again and compared with the orders. Friends, worlds
//! and days are numbered, never named; no id, name or row of the databases is printed.

use orbiters_core::history_import as hi;
use orbiters_core::history_store::{self as hs, Source};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const NEAR: i64 = 60;

fn account(root: &Path) -> anyhow::Result<String> {
    let db = Connection::open_with_flags(root.join("VRCX-0").join("VRCX-0.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    for key in ["config:vrcx_lastuserloggedin", "config:lastuserloggedin"] {
        if let Ok(v) = db.query_row("SELECT value FROM configs WHERE key = ?1", [key], |r| r.get::<_, String>(0)) {
            if v.starts_with("usr_") {
                return Ok(v);
            }
        }
    }
    anyhow::bail!("no account in the VRCX-0 copy")
}

fn path_of(root: &Path, src: Source) -> PathBuf {
    match src {
        Source::Vrcx => root.join("VRCX").join("VRCX.sqlite3"),
        Source::Vrcx0 => root.join("VRCX-0").join("VRCX-0.sqlite3"),
        _ => root.join("VRCNext").join("VRCNData.db"),
    }
}

fn name(src: Source) -> &'static str {
    match src {
        Source::Vrcx => "VRCX",
        Source::Vrcx0 => "VRCX-0",
        Source::Vrcnext => "VRCNext",
        Source::N4n0 => "N4N0",
        other => orbiters_core::history_import::app_name(other),
    }
}

/// Pairs of rows with the same `key` whose intervals overlap or start within [`NEAR`] seconds (in what is shown: a pair
/// left by the near-duplicate rule).
fn near_pairs(rows: &mut [(String, i64, i64)]) -> usize {
    rows.sort();
    let mut n = 0;
    for i in 0..rows.len() {
        for j in i + 1..rows.len() {
            if rows[j].0 != rows[i].0 || rows[j].1 > rows[i].2.max(rows[i].1) + NEAR {
                break;
            }
            n += 1;
        }
    }
    n
}

fn digest<T: Hash>(v: &[T]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

struct Stats {
    lines: Vec<String>,
    digests: BTreeMap<&'static str, u64>,
    /// Rows of each table by recorder.
    per_tool: BTreeMap<(&'static str, i64), i64>,
}

const TABLES: [&str; 7] = ["stays", "met", "watched", "worn", "favorites", "places", "sessions"];

fn mh_of(s: Source) -> orbiters_core::my_history::Source {
    use orbiters_core::my_history::Source as M;
    match s {
        Source::Vrcx => M::Vrcx,
        Source::Vrcx0 => M::Vrcx0,
        Source::Vrcnext => M::VrcNext,
        Source::N4n0 => M::App,
        other => M::Other(other),
    }
}

fn stats(conn: &Connection, account: &str, now: i64) -> anyhow::Result<Stats> {
    let mut lines = Vec::new();
    let mut digests = BTreeMap::new();
    let mut per_tool = BTreeMap::new();
    for t in TABLES {
        let mut q = conn.prepare(&format!("SELECT source, COUNT(*) FROM {t} GROUP BY source"))?;
        for row in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (src, n) = row?;
            per_tool.insert((t, src), n);
        }
        // The whole table, people by their id (row numbers depend on who came first).
        let cols: Vec<String> = conn.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?.query_map([], |r| r.get(0))?.flatten().collect();
        let cols: Vec<String> = cols.into_iter().map(|n| if n == "user_idx" { "(SELECT vrc_id FROM users WHERE id = user_idx)".to_string() } else { n }).collect();
        let mut q = conn.prepare(&format!("SELECT {} FROM {t}", cols.join(", ")))?;
        let n = q.column_count();
        let mut rows: Vec<String> = q.query_map([], |r| Ok((0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|")))?.flatten().collect();
        rows.sort();
        digests.insert(t, digest(&rows));
    }
    let tools: Vec<String> = TABLES
        .iter()
        .map(|t| {
            let by: Vec<String> = [Source::Vrcx, Source::Vrcx0, Source::Vrcnext].iter().map(|s| format!("{} {}", name(*s), per_tool.get(&(*t, *s as i64)).copied().unwrap_or(0))).collect();
            format!("{t}: {}", by.join(", "))
        })
        .collect();
    lines.push(format!("rows kept per tool | {}", tools.join(" | ")));
    // What every answer shows: the recorders' records put together by the near-duplicate rule.
    let parts: Vec<_> = Source::ALL.iter().map(|s| (mh_of(*s), hi::part(conn, *s, 0))).collect();
    let shown = orbiters_core::my_history::merge(parts);
    let mut keyed: Vec<(String, i64, i64)> = shown.stays.iter().map(|s| (format!("{}:{}", s.world_id, s.instance), s.start, s.start + s.seconds.unwrap_or(0))).collect();
    let near_stays = near_pairs(&mut keyed);
    let mut keyed: Vec<(String, i64, i64)> = shown.met.iter().map(|m| (m.user_id.clone(), m.start, m.start + m.seconds)).collect();
    let near_met = near_pairs(&mut keyed);
    let mut keyed: Vec<(String, i64, i64)> = shown.watched.iter().map(|w| (w.url.clone(), w.at, w.at)).collect();
    let near_watched = near_pairs(&mut keyed);
    let (played, unknown) = orbiters_core::my_history::play_time(&shown, 0);
    let met_secs: i64 = orbiters_core::my_history::top_people(&shown, 0, usize::MAX).iter().map(|p| p.seconds).sum();
    let several = shown.stays.iter().filter(|s| s.sources.len() > 1).count();
    lines.push(format!(
        "shown: visits {} ({several} seen by several tools, {unknown} of unknown length), meetings {}, videos {}, avatars worn {}, favourites {} | play time {:.1} h, time with people {:.1} h | near-duplicates left: visits {near_stays}, meetings {near_met}, videos {near_watched}",
        shown.stays.len(),
        shown.met.len(),
        shown.watched.len(),
        shown.worn.len(),
        shown.favorites.len(),
        played as f64 / 3600.0,
        met_secs as f64 / 3600.0
    ));
    let shown_d: Vec<String> = shown.stays.iter().map(|s| format!("{s:?}")).chain(shown.met.iter().map(|m| format!("{m:?}"))).chain(shown.watched.iter().map(|w| format!("{w:?}"))).chain(shown.worn.iter().map(|w| format!("{w:?}"))).collect();
    digests.insert("shown", digest(&shown_d));
    // Presence: per friend, the store's sessions as the heatmap reads them.
    let path = conn.path().map(PathBuf::from).unwrap();
    let mut reader = hs::Reader::open(&path, account).ok_or_else(|| anyhow::anyhow!("reader"))?;
    let people: Vec<String> = conn.prepare("SELECT DISTINCT u.vrc_id FROM sessions s JOIN users u ON u.id = s.user_idx")?.query_map([], |r| r.get(0))?.flatten().collect();
    let (mut total, mut sessions, mut over_day, mut overlaps) = (0i64, 0usize, 0usize, 0usize);
    let mut pres: Vec<(String, Vec<(i64, i64)>)> = Vec::new();
    for p in people.iter().filter(|p| p.as_str() != account) {
        let raw = reader.raw(p, now)?;
        let ivs: Vec<(i64, i64)> = raw.friend_sessions.iter().map(|iv| (iv.start, iv.end)).collect();
        for w in ivs.windows(2) {
            if w[1].0 < w[0].1 {
                overlaps += 1;
            }
        }
        let mut per_day: HashMap<i64, i64> = HashMap::new();
        for (a, b) in &ivs {
            let mut t = *a;
            while t < *b {
                let end = ((t.div_euclid(86_400)) + 1) * 86_400;
                *per_day.entry(t.div_euclid(86_400)).or_default() += end.min(*b) - t;
                t = end;
            }
        }
        over_day += per_day.values().filter(|s| **s > 86_400).count();
        total += ivs.iter().map(|(a, b)| b - a).sum::<i64>();
        sessions += ivs.len();
        pres.push((p.clone(), ivs));
    }
    pres.sort();
    lines.push(format!("presence: people with online time {}, sessions as read {sessions}, online hours {:.0}, person-days over 24 h {over_day}, overlapping sessions {overlaps}", pres.len(), total as f64 / 3600.0));
    digests.insert("presence", digest(&pres));
    let _ = BTreeSet::<i64>::new();
    Ok(Stats { lines, digests, per_tool })
}

fn fresh(dir: &Path, label: &str) -> anyhow::Result<Connection> {
    let path = dir.join(format!("orders-{label}.sqlite3"));
    for s in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(s);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    Ok(hs::open(&path)?)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).ok_or_else(|| anyhow::anyhow!("scratch dir"))?);
    let root = PathBuf::from(args.get(2).ok_or_else(|| anyhow::anyhow!("root of the copies"))?);
    std::fs::create_dir_all(&dir)?;
    let account = account(&root)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
    let stop = AtomicBool::new(false);
    let tools = [Source::Vrcx, Source::Vrcx0, Source::Vrcnext];
    let mut run = |label: &str, order: &[Source], twice: bool| -> anyhow::Result<Stats> {
        let mut conn = fresh(&dir, label)?;
        let mut said = Vec::new();
        for pass in 0..if twice { 2 } else { 1 } {
            for src in order {
                let t0 = std::time::Instant::now();
                let got = hi::import(&mut conn, &account, *src, &path_of(&root, *src), now, &stop, &mut |_, _| {}).map_err(|e| anyhow::anyhow!("{e:?}"))?;
                said.push(format!("{}{} {} people {} visits {:.2} s", if pass == 1 { "again " } else { "" }, name(*src), got.people, got.visits, t0.elapsed().as_secs_f64()));
            }
        }
        let mut s = stats(&conn, &account, now)?;
        s.lines.insert(0, said.join(" | "));
        Ok(s)
    };
    let mut alone: BTreeMap<(&'static str, i64), i64> = BTreeMap::new();
    for src in tools {
        let s = run(name(src), &[src], false)?;
        println!("== {} alone", name(src));
        for l in &s.lines {
            println!("   {l}");
        }
        for ((t, k), n) in &s.per_tool {
            if *k == src as i64 {
                alone.insert((t, *k), *n);
            }
        }
    }
    let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let mut first: Option<BTreeMap<&'static str, u64>> = None;
    for o in orders {
        let order: Vec<Source> = o.iter().map(|i| tools[*i]).collect();
        let label = order.iter().map(|s| name(*s)).collect::<Vec<_>>().join(" > ");
        let s = run(&format!("{}{}{}", o[0], o[1], o[2]), &order, true)?;
        println!("== {label}, then each again");
        for l in &s.lines {
            println!("   {l}");
        }
        let lost: Vec<String> = alone.iter().filter(|(k, n)| s.per_tool.get(k) != Some(n)).map(|((t, k), n)| format!("{t}/{k}: alone {n}, here {:?}", s.per_tool.get(&(*t, *k)))).collect();
        println!("   each tool's rows as when imported alone: {}", if lost.is_empty() { "yes, all".to_string() } else { format!("NO {lost:?}") });
        match &first {
            None => first = Some(s.digests.clone()),
            Some(f) => {
                let differs: Vec<_> = f.iter().filter(|(k, v)| s.digests.get(*k) != Some(v)).map(|(k, _)| *k).collect();
                println!("   same as the first order: {}", if differs.is_empty() { "every table, what is shown and the presence".to_string() } else { format!("NOT {differs:?}") });
            }
        }
    }
    // A store written by nightly.54-.63 (version 2): opened once by this code, then imported again as Home does.
    if let Some(v2) = args.get(3) {
        let path = dir.join("repaired.sqlite3");
        for s in ["", "-wal", "-shm"] {
            let mut p = path.as_os_str().to_owned();
            p.push(s);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
        std::fs::copy(v2, &path)?;
        let t0 = std::time::Instant::now();
        let mut conn = hs::open(&path)?;
        println!("== a version 2 store from nightly.64, opened by this code ({:.2} s)", t0.elapsed().as_secs_f64());
        println!("   repair (rows before, rows per tool, rows after): {:?}", hs::meta(&conn, "repair_v3"));
        let s = stats(&conn, &account, now)?;
        for l in &s.lines {
            println!("   {l}");
        }
        let mut said = Vec::new();
        for src in tools {
            if hs::meta(&conn, &format!("import_run:{}", src.key())).is_some_and(|v| !v.is_empty()) {
                let t0 = std::time::Instant::now();
                hi::import(&mut conn, &account, src, &path_of(&root, src), now, &stop, &mut |_, _| {}).map_err(|e| anyhow::anyhow!("{e:?}"))?;
                said.push(format!("{} again {:.2} s", name(src), t0.elapsed().as_secs_f64()));
            }
        }
        let s = stats(&conn, &account, now)?;
        println!("== the repaired store after Home's automatic imports: {}", said.join(" | "));
        for l in &s.lines {
            println!("   {l}");
        }
        if let Some(f) = &first {
            let differs: Vec<_> = f.iter().filter(|(k, v)| s.digests.get(*k) != Some(v)).map(|(k, _)| *k).collect();
            println!("   same as the orders above: {}", if differs.is_empty() { "every table, what is shown and the presence".to_string() } else { format!("NOT {differs:?}") });
        }
    }
    Ok(())
}
