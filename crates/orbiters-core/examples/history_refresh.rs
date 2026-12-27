//! 10WH: how long the History page's reading and merging take, on a made-up history. It uses nothing the change brought, so the same file
//! measures the program of before:
//!
//! `cargo run -p orbiters-core --release --example history_refresh -- make <new file> <ordinary|large|huge|world|home>`
//! `cargo run -p orbiters-core --release --example history_refresh -- run <file> [times]`
//!
//! Sizes (visits, videos, share of the visits in one world): see [`SIZES`]. Half the visits are written by two recorders, as after an import.

use orbiters_core::history_store::{self as hs, Source as Stored};
use orbiters_core::my_history::{merge, Part, Source, Stay, Watched};
use std::time::Instant;

const SIZES: [(&str, usize, usize, u64); 5] = [
    ("ordinary", 5_000, 3_000, 10),
    ("large", 100_000, 50_000, 2),
    ("huge", 300_000, 60_000, 1),
    // One world and no other: the case the report measured.
    ("world", 17_000, 0, 100),
    // A large history of somebody who starts and ends every evening at home.
    ("home", 100_000, 50_000, 33),
];
const YEARS: i64 = 4 * 365 * 86_400;
const FIRST: i64 = 1_672_000_000;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["make", file, size] => make(file, size),
        ["run", file] => run(file, 5),
        ["run", file, times] => run(file, times.parse()?),
        _ => anyhow::bail!("history_refresh make <new file> <size> | run <file> [times]"),
    }
}

fn make(file: &str, size: &str) -> anyhow::Result<()> {
    let Some((_, visits, videos, home)) = SIZES.iter().copied().find(|s| s.0 == size) else { anyhow::bail!("no such size") };
    let file = std::path::Path::new(file);
    anyhow::ensure!(!file.exists(), "the file is there already: nothing is written over");
    let mut seed = 1241_u64;
    let mut next = |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let mut db = hs::open(file)?;
    let tx = db.transaction()?;
    let step = YEARS / visits as i64;
    for n in 0..visits as i64 {
        let world = if next(100) < home { 0 } else { 1 + next(1 + visits as u64 / 12) };
        let (at, long) = (FIRST + n * step + next(step as u64 / 3) as i64, 60 + next(step as u64 / 2) as i64);
        let row = |source: Stored, at: i64, long: i64| {
            tx.execute(
                "INSERT OR IGNORE INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (at, format!("wrld_{world:08x}-0000-4000-8000-{world:012x}"), source as i64, long, format!("Made-up World {world}"), format!("{:05}~region(eu)", n % 99_991)),
            )
        };
        row(Stored::Vrcx, at, long)?;
        if next(2) == 0 {
            row(Stored::N4n0, at + next(4) as i64, long - 1)?;
        }
    }
    for _ in 0..videos {
        let of = next(1 + videos as u64 / 2);
        tx.execute(
            "INSERT OR IGNORE INTO watched (at, url, source, title, world) VALUES (?1, ?2, ?3, 'A video', '')",
            (FIRST + next(YEARS as u64) as i64, format!("https://www.youtube.com/watch?v={of:011}"), Stored::Vrcx as i64),
        )?;
    }
    tx.commit()?;
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    let most: i64 = db.query_row("SELECT max(n) FROM (SELECT count(*) AS n FROM stays GROUP BY world)", [], |r| r.get(0))?;
    println!("{size}: {} rows of visits, {most} of one world", db.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?);
    Ok(())
}

fn run(file: &str, times: usize) -> anyhow::Result<()> {
    let conn = orbiters_core::history_import::reader_at(std::path::Path::new(file)).ok_or_else(|| anyhow::anyhow!("no such history"))?;
    let mut parts = Vec::new();
    for (stored, source) in [(Stored::Vrcx, Source::Vrcx), (Stored::N4n0, Source::App)] {
        let mut part = Part::default();
        let mut q = conn.prepare("SELECT world, name, instance, start_at, seconds FROM stays WHERE source = ?1")?;
        for stay in q.query_map([stored as i64], |r| Ok(Stay { world_id: r.get(0)?, world: r.get(1)?, instance: r.get(2)?, start: r.get(3)?, seconds: Some(r.get(4)?), sources: vec![source] }))? {
            part.stays.push(stay?);
        }
        let mut q = conn.prepare("SELECT at, url, title, world FROM watched WHERE source = ?1")?;
        for video in q.query_map([stored as i64], |r| Ok(Watched { at: r.get(0)?, url: r.get(1)?, title: r.get(2)?, world: r.get(3)? }))? {
            part.watched.push(video?);
        }
        parts.push((source, part));
    }
    let mut took: [Vec<f64>; 3] = Default::default();
    let mut shown = 0;
    for _ in 0..times.max(1) {
        let given = parts.clone();
        let t = Instant::now();
        let merged = std::hint::black_box(merge(given));
        let merging = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let timeline = std::hint::black_box(orbiters_core::history_import::timeline(&conn));
        let whole = t.elapsed().as_secs_f64() * 1e3;
        anyhow::ensure!(merged.stays.len() == timeline.stays.len(), "the merge measured is not the page's");
        shown = timeline.stays.len();
        for (v, ms) in took.iter_mut().zip([whole - merging, merging, whole]) {
            v.push(ms);
        }
    }
    let said = took.map(|mut v| {
        v.sort_by(f64::total_cmp);
        format!("{:.2} ms [{:.2}-{:.2}]", v[v.len() / 2], v[0], v[v.len() - 1])
    });
    println!("{shown} visits shown; read (all but the merge) {}, merge {}, both {}", said[0], said[1], said[2]);
    Ok(())
}
