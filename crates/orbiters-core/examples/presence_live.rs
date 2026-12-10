//! Live read of the friend presence heatmap on COPIES of real VRCX / VRCX-0 / VRCNext databases (batch 1211):
//! `cargo run -p orbiters-core --release --example presence_live -- <root> [--dump <dir>]`, where `<root>` holds
//! `VRCX/`, `VRCX-0/` and `VRCNext/` as they are under Roaming (copied with their -wal and -shm; never the originals).
//!
//! It runs the app's own importer and aggregation on a few friends picked by how much history they have, and prints
//! only numbers: friends are named A, B, C…, never by name or id. With `--dump`, each friend's 3-month view goes to
//! `<dir>/heatmap-<letter>.json` (its person field replaced by the letter) for the screenshot harness.

use orbiters_core::presence_history::{self as ph, Period, PresenceHeatmap};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn open_ro(path: &Path) -> Option<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()
}

fn hours(ivs: &[ph::Interval], from: i64, to: i64) -> f64 {
    ph::clip_intervals(ivs, from, to).iter().map(|iv| iv.len() as f64 / 3600.0).sum()
}

fn describe(label: &str, hm: &PresenceHeatmap) -> String {
    let (mut unknown, mut zero, mut positive) = (0, 0, 0);
    let (mut ounknown, mut ozero, mut opositive) = (0, 0, 0);
    for d in 0..7u8 {
        for h in 0..24u8 {
            match (hm.friend.is_observed(d, h), hm.friend.share_at(d, h)) {
                (false, _) => unknown += 1,
                (true, 0) => zero += 1,
                _ => positive += 1,
            }
            match (hm.overlap.is_observed(d, h), hm.overlap.share_at(d, h)) {
                (false, _) => ounknown += 1,
                (true, 0) => ozero += 1,
                _ => opositive += 1,
            }
        }
    }
    let max_share = hm.friend.share_pct.iter().max().copied().unwrap_or(0);
    format!(
        "{label} {:?}: sessions {} friend {:.1} h, cells unknown/0%/>0 {unknown}/{zero}/{positive} (max {max_share}%), \
         common {}% {:.1} h owner_data {} cells {ounknown}/{ozero}/{opositive}, peak {:?} {:?} overlap {:?}, since {:?} partial {} weighted {} sources {:?}",
        hm.period,
        hm.session_count,
        hm.friend_hours,
        hm.overlap_percent,
        hm.overlap_hours,
        hm.has_owner_data,
        hm.peak_day,
        hm.peak_hours,
        hm.peak_overlap,
        hm.collecting_since.map(|t| (hm.computed_at - t) / 86_400),
        hm.partial_history,
        hm.weighted_recent,
        hm.sources,
    )
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(args.get(1).ok_or_else(|| anyhow::anyhow!("usage: presence_live <root> [--dump <dir>]"))?);
    let dump = args.iter().position(|a| a == "--dump").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let scratch = root.join("..").join("harness-scratch");
    orbiters_core::paths::set_roots(orbiters_core::paths::Roots {
        config: root.clone(),
        local_data: scratch.join("local"),
        cache: scratch.join("cache"),
        documents: scratch.join("documents"),
    })?;

    let vrcx0 = open_ro(&root.join("VRCX-0").join("VRCX-0.sqlite3")).ok_or_else(|| anyhow::anyhow!("no VRCX-0 copy"))?;
    let account: String = vrcx0.query_row("SELECT user_id FROM owners ORDER BY id LIMIT 1", [], |r| r.get(0))?;
    let prefix = account.replace(['_', '-'], "");
    let now = time::OffsetDateTime::now_utc().unix_timestamp();

    // Friends by amount of history: rows in the feed overall and in the last 90 days, last row's age.
    let mut stats: Vec<(String, i64, i64, String)> = Vec::new();
    {
        let cutoff = time::OffsetDateTime::from_unix_timestamp(now - 90 * 86_400)?
            .format(&time::format_description::well_known::Rfc3339)?;
        let mut q = vrcx0.prepare(&format!(
            "SELECT user_id, COUNT(*), SUM(created_at >= ?1), MAX(created_at) FROM \"{prefix}_feed_online_offline\" GROUP BY user_id"
        ))?;
        let rows = q.query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<i64>>(2)?.unwrap_or(0), r.get(3)?)))?;
        for row in rows.flatten() {
            stats.push(row);
        }
    }
    stats.sort_by_key(|s| std::cmp::Reverse(s.2));
    let pick = |pred: &dyn Fn(&(String, i64, i64, String)) -> bool| stats.iter().find(|s| pred(s)).cloned();
    let mut chosen: Vec<(char, String, &str)> = Vec::new();
    if let Some(s) = stats.first() {
        chosen.push(('A', s.0.clone(), "most rows in the last 90 days"));
    }
    if let Some(s) = stats.get(stats.len() / 6) {
        chosen.push(('B', s.0.clone(), "upper-middle rows in the last 90 days"));
    }
    if let Some(s) = stats.get(stats.len() / 3) {
        chosen.push(('C', s.0.clone(), "middle rows in the last 90 days"));
    }
    if let Some(s) = pick(&|s| s.2 > 0 && s.2 <= 6) {
        chosen.push(('D', s.0.clone(), "a handful of rows in the last 90 days"));
    }
    if let Some(s) = pick(&|s| s.2 == 0 && s.1 > 50) {
        chosen.push(('E', s.0.clone(), "history, but none in the last 90 days"));
    }
    chosen.push(('F', "usr_00000000-0000-4000-8000-000000000000".into(), "no history at all"));
    println!("account feed: {} friends with rows; owner rows in owners table: 1", stats.len());

    for (letter, id, why) in &chosen {
        let t0 = Instant::now();
        let raw = ph::load_raw_presence(&account, id, now, false, false);
        let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let obs90 = hours(&raw.friend_observed, now - 90 * 86_400, now);
        let on90 = hours(&raw.friend_sessions, now - 90 * 86_400, now);
        let own90 = hours(&raw.owner_sessions, now - 90 * 86_400, now);
        let oobs90 = hours(&raw.owner_observed, now - 90 * 86_400, now);
        println!(
            "\nfriend {letter} ({why}): load {load_ms:.0} ms; raw intervals friend {} observed {} owner {} owner-observed {}; \
             last 90 d: friend online {on90:.1} h of {obs90:.1} h observed ({:.0}% of the 2160 h), owner online {own90:.1} h of {oobs90:.1} h observed",
            raw.friend_sessions.len(),
            raw.friend_observed.len(),
            raw.owner_sessions.len(),
            raw.owner_observed.len(),
            obs90 / 21.6,
        );
        for period in Period::ALL {
            let t1 = Instant::now();
            let hm = ph::aggregate(id, &raw, period, now);
            let ms = t1.elapsed().as_secs_f64() * 1000.0;
            println!("  {:.1} ms  {}", ms, describe(&letter.to_string(), &hm));
            if period == Period::Days90 {
                if let Some(dir) = &dump {
                    let mut hm = hm.clone();
                    hm.person = format!("friend-{letter}");
                    std::fs::create_dir_all(dir)?;
                    std::fs::write(dir.join(format!("heatmap-{letter}.json")), serde_json::to_vec(&hm)?)?;
                }
            }
        }
        // Per-source view of the same friend: VRCX-0 alone, through the app's reader.
        let t2 = Instant::now();
        let ext = ph::read_vrcx_presence(&vrcx0, Some(&account), &prefix, id, now, false);
        println!(
            "  VRCX-0 alone ({:.0} ms): friend online last 90 d {:.2} h, all time {:.2} h in {} intervals, observed 90 d {:.1} h; owner all time {:.1} h",
            t2.elapsed().as_secs_f64() * 1000.0,
            hours(&ext.friend_intervals, now - 90 * 86_400, now),
            hours(&ext.friend_intervals, 0, now),
            ext.friend_intervals.len(),
            hours(&ext.friend_observed, now - 90 * 86_400, now),
            hours(&ext.owner_intervals, 0, now),
        );
        let others = [
            ("VRCX", open_ro(&root.join("VRCX").join("VRCX.sqlite3")).map(|db| ph::read_vrcx_presence(&db, Some(&account), &prefix, id, now, false))),
            ("VRCNext", open_ro(&root.join("VRCNext").join("VRCNData.db")).map(|db| ph::read_vrcnext_presence(&db, id, now, false))),
        ];
        for (name, ext) in others {
            if let Some(ext) = ext {
                println!(
                    "  {name} alone: friend online last 90 d {:.2} h of {:.1} h observed",
                    hours(&ext.friend_intervals, now - 90 * 86_400, now),
                    hours(&ext.friend_observed, now - 90 * 86_400, now),
                );
            }
        }
        println!("  id-check {letter} {}", &orbiters_core::vrchat_accounts::friend_hash(id)[..12]);
    }
    println!("DONE");
    std::thread::sleep(std::time::Duration::from_secs(2));
    Ok(())
}
