//! How well [`orbiters_core::online_soon`] says who comes online soon, on a real history held out from it (batch 1214),
//! numbers only: `cargo run -p orbiters-core --release --example online_soon_eval -- <history.sqlite3> <account | auto:<VRCX-0 copy>> [days]`.
//!
//! Chronological: for each week of the last `days` (default 60), each friend's habit is learnt from what was known before
//! that week; then every 2 hours of the week, each friend seen offline at that moment and watched through the next hours
//! is asked "a start within 1 h / 3 h?" (what the assistant says) and the answer compared with what happened. Brier score,
//! its skill over the base rate, AUROC, reliability by tenths, log-loss; and where the model is confident (its top
//! hundredth, and what it said at 50 % or more), which is where regular friends land. Each habit is learnt once and seen
//! through the first model ([`os::Params::OLD`]), the app's ([`os::Params::DEFAULT`]) and a grid of others, on the same
//! cases. No name, id or row is printed.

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
    /// One line: Brier skill, AUROC, calibration error, and the confident end (top hundredth; said >= 50 %).
    fn line(&self) -> String {
        let n = self.pairs.len() as f64;
        let base = self.pairs.iter().filter(|p| p.1).count() as f64 / n;
        let brier = self.pairs.iter().map(|(p, y)| (p - if *y { 1.0 } else { 0.0 }).powi(2)).sum::<f64>() / n;
        let skill = 1.0 - brier / (base * (1.0 - base));
        let mut v = self.pairs.clone();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tenth = v.len() / 10;
        let mut ece = 0.0;
        for d in 0..10 {
            let part = &v[d * tenth..if d == 9 { v.len() } else { (d + 1) * tenth }];
            let pred = part.iter().map(|p| p.0).sum::<f64>() / part.len() as f64;
            let obs = part.iter().filter(|p| p.1).count() as f64 / part.len() as f64;
            ece += (pred - obs).abs() * part.len() as f64 / n;
        }
        let said_came = |part: &[(f64, bool)]| -> String {
            if part.is_empty() {
                return "none".into();
            }
            let pred = part.iter().map(|p| p.0).sum::<f64>() / part.len() as f64;
            let obs = part.iter().filter(|p| p.1).count() as f64 / part.len() as f64;
            format!("said {:.1} % came {:.1} % ({})", pred * 100.0, obs * 100.0, part.len())
        };
        let top = &v[v.len() - (v.len() / 100).max(1)..];
        let sure: Vec<(f64, bool)> = v.iter().copied().filter(|p| p.0 >= 0.5).collect();
        format!("skill {:+.3}, AUROC {:.3}, calib. error {:.2} pt; top 1 %: {}; said >= 50 %: {}", skill, auroc(&v), ece * 100.0, said_came(top), said_came(&sure))
    }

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
        let mut v = self.pairs.clone();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let auc = auroc(&v);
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

/// AUROC by ranks, of pairs sorted by what was said.
fn auroc(v: &[(f64, bool)]) -> f64 {
    let n = v.len() as f64;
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
    if pos > 0.0 && neg > 0.0 { (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg) } else { f64::NAN }
}

/// The models measured: the first, the app's, and a grid around them.
fn variants() -> Vec<(String, os::Params)> {
    let mut out = vec![("first model (OLD)".to_string(), os::Params::OLD), ("app (DEFAULT)".to_string(), os::Params::DEFAULT)];
    for slot in [1.0, 2.0, 4.0] {
        for hour in [2.0, 4.0, 8.0] {
            for neighbour in [0.1, 0.2] {
                let p = os::Params { slot_prior_hours: slot, hour_prior_hours: Some(hour), neighbour, smooth_rates: true };
                if p != os::Params::DEFAULT {
                    out.push((format!("slot {slot} h, hour-of-day {hour} h, neighbour {neighbour}"), p));
                }
            }
        }
    }
    out.push(("OLD with rates smoothed".to_string(), os::Params { smooth_rates: true, ..os::Params::OLD }));
    out.push(("OLD with hour-of-day prior 4 h".to_string(), os::Params { hour_prior_hours: Some(4.0), ..os::Params::OLD }));
    out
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
    let models = variants();
    let mut scores: Vec<[Score; 2]> = models.iter().map(|_| [Score { pairs: Vec::new() }, Score { pairs: Vec::new() }]).collect();
    let t0 = std::time::Instant::now();
    let mut learnt = 0usize;
    for p in people.iter().filter(|p| p.as_str() != account) {
        let raw = reader.raw(p, end)?;
        let mut week = start;
        while week < end - 3 * 3600 {
            let online: Vec<Interval> = ph::clip_intervals(&raw.friend_sessions, 0, week);
            let observed: Vec<Interval> = ph::clip_intervals(&raw.friend_observed, 0, week);
            let learnt_once = os::learn(&online, &observed, week, &offset);
            let habits: Vec<os::Habit> = models.iter().map(|(_, p)| learnt_once.with_params(*p)).collect();
            learnt += 1;
            let mut t = week;
            while t < (week + 7 * 86_400).min(end - 3 * 3600) {
                // Offline and watched now; the next hours watched too.
                let offline_now = covers(&raw.friend_observed, t, t + 1) && !inside(&raw.friend_sessions, t);
                if offline_now {
                    for (k, horizon) in [3600, 3 * 3600].into_iter().enumerate() {
                        if covers(&raw.friend_observed, t, t + horizon) {
                            let came = raw.friend_sessions.iter().any(|s| s.start > t && s.start <= t + horizon);
                            for (m, h) in habits.iter().enumerate() {
                                scores[m][k].pairs.push((h.chance(t, horizon, &offset), came));
                            }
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
    for ((label, _), [s1, s3]) in models.iter().zip(scores.iter()) {
        println!("{label}\n   1 h: {}\n   3 h: {}", s1.line(), s3.line());
    }
    for (m, label) in [(0, "first model (OLD)"), (1, "app (DEFAULT)")] {
        println!("== {label}");
        scores[m][0].report("within 1 h");
        scores[m][1].report("within 3 h");
    }
    Ok(())
}
