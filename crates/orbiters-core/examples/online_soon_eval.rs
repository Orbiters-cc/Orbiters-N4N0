//! How well [`orbiters_core::online_soon`] says who comes online soon, on a real history held out from it (batch 1214),
//! numbers only: `cargo run -p orbiters-core --release --example online_soon_eval -- <history.sqlite3> <account | auto:<VRCX-0 copy>> [days]`.
//!
//! Chronological: for each week of the last `days` (default 60), each friend's habit is learnt from what was known before
//! that week; then every 2 hours of the week, each friend seen offline at that moment and watched through the next hours
//! is asked "a start within 1 h / 2 h?" and the answer compared with what happened. Brier score, its skill over the base
//! rate, AUROC, reliability by tenths, log-loss. No name, id or row is printed.

use orbiters_core::history_store as hs;
use orbiters_core::online_soon as os;
use orbiters_core::presence_history::{self as ph, Interval};
use rusqlite::Connection;

fn covers(ivs: &[Interval], a: i64, b: i64) -> bool {
    ivs.iter().any(|iv| iv.start <= a && b <= iv.end)
}

fn inside(ivs: &[Interval], t: i64) -> bool {
    ivs.iter().any(|iv| iv.start <= t && t < iv.end)
}

struct Score {
    pairs: Vec<(f64, bool)>,
}

impl Score {
    fn report(&mut self, label: &str) {
        let n = self.pairs.len() as f64;
        if n == 0.0 {
            println!("{label}: no case");
            return;
        }
        let base = self.pairs.iter().filter(|p| p.1).count() as f64 / n;
        let brier = self.pairs.iter().map(|(p, y)| (p - if *y { 1.0 } else { 0.0 }).powi(2)).sum::<f64>() / n;
        let clim = base * (1.0 - base);
        let ll = -self.pairs.iter().map(|(p, y)| { let p = p.clamp(1e-6, 1.0 - 1e-6); if *y { p.ln() } else { (1.0 - p).ln() } }).sum::<f64>() / n;
        // AUROC by ranks.
        let mut v = self.pairs.clone();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut rank_sum, mut pos) = (0.0, 0.0);
        let mut i = 0;
        while i < v.len() {
            let mut j = i;
            while j < v.len() && v[j].0 == v[i].0 {
                j += 1;
            }
            let avg = (i + j + 1) as f64 / 2.0;
            for k in i..j {
                if v[k].1 {
                    rank_sum += avg;
                    pos += 1.0;
                }
            }
            i = j;
        }
        let neg = n - pos;
        let auc = if pos > 0.0 && neg > 0.0 { (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg) } else { f64::NAN };
        println!("{label}: cases {}, base rate {:.2} %, Brier {:.5} (base rate alone {:.5}, skill {:+.3}), log-loss {:.4}, AUROC {:.3}", v.len(), base * 100.0, brier, clim, 1.0 - brier / clim, ll, auc);
        let tenth = v.len() / 10;
        let mut ece = 0.0;
        for d in 0..10 {
            let part = &v[d * tenth..if d == 9 { v.len() } else { (d + 1) * tenth }];
            let pred = part.iter().map(|p| p.0).sum::<f64>() / part.len() as f64;
            let obs = part.iter().filter(|p| p.1).count() as f64 / part.len() as f64;
            ece += (pred - obs).abs() * part.len() as f64 / n;
            println!("   tenth {:>2}: said {:>6.2} %, came {:>6.2} % ({} cases)", d + 1, pred * 100.0, obs * 100.0, part.len());
        }
        println!("   calibration error {:.3} %", ece * 100.0);
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let path = std::path::PathBuf::from(&args[1]);
    // The account: given, or read from a VRCX-0 copy's settings (`auto:<VRCX-0.sqlite3>`), so that no id is on a command line.
    let account = match args[2].strip_prefix("auto:") {
        Some(copy) => {
            let db = Connection::open_with_flags(copy, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            ["config:vrcx_lastuserloggedin", "config:lastuserloggedin"]
                .iter()
                .find_map(|k| db.query_row("SELECT value FROM configs WHERE key = ?1", [k], |r| r.get::<_, String>(0)).ok().filter(|v| v.starts_with("usr_")))
                .ok_or_else(|| anyhow::anyhow!("no account in the copy"))?
        }
        None => args[2].clone(),
    };
    let account = &account;
    let days: i64 = args.get(3).and_then(|d| d.parse().ok()).unwrap_or(60);
    let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut reader = hs::Reader::open(&path, account).ok_or_else(|| anyhow::anyhow!("no history"))?;
    let end: i64 = conn.query_row("SELECT max(end_at) FROM observed", [], |r| r.get(0))?;
    let people: Vec<String> = conn.prepare("SELECT DISTINCT u.vrc_id FROM members m JOIN users u ON u.id = m.user_idx")?.query_map([], |r| r.get(0))?.flatten().collect();
    let offset = ph::local_offsets(end);
    let start = end - days * 86_400;
    let mut s1 = Score { pairs: Vec::new() };
    let mut s2 = Score { pairs: Vec::new() };
    let t0 = std::time::Instant::now();
    let mut learnt = 0usize;
    for p in people.iter().filter(|p| p.as_str() != account) {
        let raw = reader.raw(p, end)?;
        let mut week = start;
        while week < end - 2 * 3600 {
            let online: Vec<Interval> = ph::clip_intervals(&raw.friend_sessions, 0, week);
            let observed: Vec<Interval> = ph::clip_intervals(&raw.friend_observed, 0, week);
            let h = os::learn(&online, &observed, week, &offset);
            learnt += 1;
            let mut t = week;
            while t < (week + 7 * 86_400).min(end - 2 * 3600) {
                // Offline and watched now; the next hours watched too.
                let offline_now = covers(&raw.friend_observed, t, t + 1) && !inside(&raw.friend_sessions, t);
                if offline_now {
                    for (horizon, score) in [(3600, &mut s1), (7200, &mut s2)] {
                        if covers(&raw.friend_observed, t, t + horizon) {
                            let came = raw.friend_sessions.iter().any(|s| s.start > t && s.start <= t + horizon);
                            score.pairs.push((h.chance(t, horizon, &offset), came));
                        }
                    }
                }
                t += 2 * 3600;
            }
            week += 7 * 86_400;
        }
    }
    println!("held out: the last {days} days; {} friends; {learnt} habits learnt in {:.1} s", people.len(), t0.elapsed().as_secs_f64());
    // What the assistant's answer costs now: every friend read from the store, learnt and asked once.
    let t1 = std::time::Instant::now();
    let mut asked = 0;
    for p in people.iter().filter(|p| p.as_str() != account) {
        let raw = reader.raw(p, end)?;
        let h = os::learn(&raw.friend_sessions, &raw.friend_observed, end, &offset);
        let _ = h.chance(end, 3600, &offset);
        asked += 1;
    }
    println!("an answer over all {asked} friends at the end of the history: {:.0} ms", t1.elapsed().as_secs_f64() * 1000.0);
    s1.report("within 1 h");
    s2.report("within 2 h");
    Ok(())
}
