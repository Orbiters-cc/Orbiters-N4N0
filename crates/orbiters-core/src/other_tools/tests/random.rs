//! Random days: friends, visits, the tool opened and closed (also by force, also in the middle of a pass), entries deleted in it, copies put back
//! by hand and with "Restore", Orbiters ended at any step of a write or closed for hours, a second account, another computer telling late, a
//! clock that is wrong for a while, the app's own data lost or put back. Written first by the second review.
//!
//! `cargo test --release -p orbiters-core --lib -- --ignored --nocapture random_days`. It prints its seed. `R_SEED` (the first), `R_ROUNDS`, `R_SECS`
//! (stop after), `R_THREADS`, `R_ONLY=vrcx|vrcx0|nanashi|vrcnext`, `R_SHOW=1` (what happens), and to leave something out: `R_DELETE=0`, `R_CLOCK=0`,
//! `R_BACK=0` (copies put back), `R_LOSE=0` (the app's data), `R_KILL=0` (Orbiters ended in a write).
//!
//! What must hold: no row twice, no row of the tool's changed, nothing the person deleted back, nothing a copy took out written again, the totals
//! those of the rows, and for everything not written a reason. The simulation keeps its own record INSIDE the tool's file (`sim_rows`: what the
//! tool wrote; `sim_del`, `sim_delf`: what the person deleted), so that it goes back with every copy that is put back.

use super::*;
use std::collections::{HashMap, HashSet};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn to(&mut self, a: i64, b: i64) -> i64 { a + (self.next() % (b - a + 1) as u64) as i64 }
    fn p(&mut self, p: f64) -> bool { (self.next() as f64 / u64::MAX as f64) < p }
}

const UB_ID: &str = "usr_00000000-0000-4000-8000-0000000000ee";
const UB: &str = "usr000000000000400080000000000000ee";
const SEC: i64 = 1000;

#[derive(Clone)]
struct Visit { start: i64, end: i64, world: String, instance: String, met: Vec<(u8, i64, i64)>, spell: usize }
impl Visit { fn loc(&self) -> String { format!("wrld_{}:{}", self.world, self.instance) } }

/// Everything that truly happens, by true time.
struct Truth { a: Vec<Event>, b: Vec<Event>, visits: Vec<Visit>, spells: Vec<(i64, i64)> }

fn people(r: &mut Rng, first: u8, n: u8, end: i64) -> Vec<Event> {
    let mut out = Vec::new();
    let mut k = 0u32;
    for p in 0..n {
        let id = who(first + p);
        let name = format!("Friend {}", first + p);
        let ev = |at, kind| Event::new(&id, &name, at, kind);
        let (mut t, mut on, mut place, mut world, mut since, mut st) = (T + r.to(1, 300) * MIN, false, String::new(), 0u32, 0, ("active".to_string(), "s".to_string()));
        while t < end {
            k += 1;
            let tag = u32::from(first + p) * 100_000 + k;
            if !on {
                let w = tag % 7;
                place = format!("wrld_f{w}:{tag}"); world = w; since = t; on = true;
                out.push(Event { a: place.clone(), b: format!("Friendly {w}"), ..ev(t, Kind::Online) });
            } else {
                match r.to(0, 9) {
                    0..=4 => {
                        let w = (world + 1 + (tag % 5)) % 7;
                        let next = format!("wrld_f{w}:{tag}");
                        out.push(Event { a: next.clone(), b: format!("Friendly {w}"), was_a: place.clone(), seconds: (t - since) / 1000, ..ev(t, Kind::Moved) });
                        place = next; world = w; since = t;
                    }
                    5..=7 => {
                        let word = ["join me", "active", "ask me", "busy"].iter().filter(|w| **w != st.0).nth(r.to(0, 2) as usize).unwrap().to_string();
                        let next = (word, format!("text {tag}"));
                        out.push(Event { a: next.0.clone(), b: next.1.clone(), was_a: st.0.clone(), was_b: st.1.clone(), ..ev(t, Kind::Status) });
                        st = next;
                    }
                    _ => {
                        out.push(Event { a: place.clone(), b: format!("Friendly {world}"), seconds: (t - since) / 1000, ..ev(t, Kind::Offline) });
                        on = false;
                    }
                }
            }
            t += if r.p(0.7) { r.to(12 * 60, 60 * 60) } else { r.to(60 * 60, 9 * 3600) } * SEC + r.to(0, 999);
        }
    }
    out.sort_by_key(|e| e.at);
    out
}

fn truth(r: &mut Rng, end: i64) -> Truth {
    let a = people(r, 1, 6, end);
    let b = people(r, 0x41, 3, end);
    let (mut visits, mut spells) = (Vec::new(), Vec::new());
    let mut t = T + r.to(20, 600) * MIN;
    let mut n = 0;
    while t < end {
        let began = t;
        t += r.to(20, 90) * SEC;
        for _ in 0..r.to(1, 6) {
            n += 1;
            let len = r.to(3 * 60, 3 * 3600);
            let start = t / 1000 * 1000;
            let met = (0..r.to(0, 4)).map(|_| { let from = r.to(5, len / 2); (r.to(0x20, 0x2a) as u8, from, r.to(30, len - from)) }).fold(Vec::new(), |mut v: Vec<(u8, i64, i64)>, m| { if !v.iter().any(|x| x.0 == m.0) { v.push(m) } v });
            visits.push(Visit { start, end: start + len * SEC, world: format!("w{}", r.to(0, 3)), instance: format!("{n}~region(eu)"), met, spell: spells.len() });
            t = start + len * SEC + r.to(5, 40) * SEC;
        }
        spells.push((began, t));
        t += if r.p(0.3) { r.to(5, 40) * MIN } else { r.to(2, 30) * HOUR };
    }
    Truth { a, b, visits, spells }
}

/// The tool, run as its source does: its own rows with its own connection, open the whole time.
struct Running { db: std::rc::Rc<Connection>, from: i64, opened: i64, signed_in: bool, until: i64, reads_from: i64, visit: Option<usize> }

fn o(ms: i64) -> String { iso(ms).replace('Z', "0000Z") }

fn mark(db: &Connection, table: &str, id: &str) {
    db.execute("INSERT OR REPLACE INTO sim_rows VALUES (?1, ?2, ?3)", params![table, id, dump(db, table, id)]).unwrap();
}
fn dump(db: &Connection, table: &str, id: &str) -> String {
    let mut q = db.prepare_cached(&format!("SELECT * FROM main.{table} WHERE id = ?1")).unwrap();
    let n = q.column_count();
    q.query_row([id], |r| Ok((0..n).map(|i| format!("{:?}", r.get::<_, Value>(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap_or_else(|_| "gone".into())
}

struct Sim { b: Bench, r: Rng, truth: Truth, off: i64, seen: HashMap<String, i64>, clock: bool, voff: HashMap<i64, i64>, soff: HashMap<usize, i64> }

impl Sim {
    fn tool(&self) -> Tool { self.b.found.tool }

    fn tool_event(&mut self, db: &Connection, e: &Event) {
        let at = e.at + self.off + self.r.to(0, 4000) + if e.kind == Kind::Offline { self.r.to(0, 200) * SEC } else { 0 };
        let id = format!("t{}", self.r.next());
        match self.tool() {
            Tool::Vrcnext => {
                let (kind, loc, old, new) = match e.kind {
                    Kind::Online => ("friend_online", "", "", ""), Kind::Offline => ("friend_offline", "", "", ""),
                    Kind::Moved => ("friend_gps", &*e.a, "", ""), _ => ("friend_status", "", &*e.was_a, &*e.a) };
                db.execute("INSERT INTO friend_events (id, type, timestamp, friend_id, friend_name, location, old_value, new_value) VALUES (?,?,?,?,?,?,?,?)", params![id, kind, o(at), e.user_id, e.name, loc, old, new]).unwrap();
                mark(db, "friend_events", &id);
                if e.kind == Kind::Status {
                    db.execute("INSERT INTO user_tracking (user_id, last_status, last_status_at) VALUES (?1, ?2, ?3) ON CONFLICT (user_id) DO UPDATE SET last_status = ?2, last_status_at = ?3", params![e.user_id, e.a, o(at)]).unwrap();
                    let id = format!("d{}", self.r.next());
                    db.execute("INSERT INTO friend_events (id, type, timestamp, friend_id, friend_name, old_value, new_value) VALUES (?,?,?,?,?,?,?)", params![id, "friend_statusdesc", o(at), e.user_id, e.name, e.was_b, e.b]).unwrap();
                    mark(db, "friend_events", &id);
                }
            }
            _ => {
                let table = match e.kind {
                    Kind::Online | Kind::Offline => { let t = format!("{U}_feed_online_offline"); db.execute(&format!("INSERT INTO {t} (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES (?,?,?,?,?,?,?, '')"), params![self.b.moment(at), e.user_id, e.name, if e.kind == Kind::Online { "Online" } else { "Offline" }, e.a, e.b, e.seconds * 1000]).unwrap(); t }
                    Kind::Moved => { let t = format!("{U}_feed_gps"); db.execute(&format!("INSERT INTO {t} (created_at, user_id, display_name, location, world_name, previous_location, time, group_name) VALUES (?,?,?,?,?,?,?, '')"), params![self.b.moment(at), e.user_id, e.name, e.a, e.b, e.was_a, e.seconds * 1000]).unwrap(); t }
                    _ => { let t = format!("{U}_feed_status"); db.execute(&format!("INSERT INTO {t} (created_at, user_id, display_name, status, status_description, previous_status, previous_status_description) VALUES (?,?,?,?,?,?,?)"), params![self.b.moment(at), e.user_id, e.name, e.a, e.b, e.was_a, e.was_b]).unwrap(); t }
                };
                mark(db, &table, &db.last_insert_rowid().to_string());
            }
        }
    }

    /// VRCX and VRCX-0 write from the log every line after `from` up to `to` (true times).
    fn tool_log(&mut self, db: &Connection, from: i64, to: i64) {
        let owner = if like_vrcx0(self.tool()) { db.execute("INSERT OR IGNORE INTO owners (user_id) VALUES (?)", [ME]).unwrap(); (", owner_id", ", (SELECT id FROM owners WHERE user_id = '".to_string() + ME + "')") } else { ("", String::new()) };
        for v in self.truth.visits.clone() {
            let voff = *self.voff.get(&v.start).unwrap_or(&self.off);
            if v.start > from && v.start <= to {
                let n = db.execute(&format!("INSERT OR IGNORE INTO gamelog_location (created_at, location, world_id, world_name, time, group_name{}) VALUES (?,?,?,?,0,''{})", owner.0, owner.1), params![self.b.moment(v.start + voff), v.loc(), format!("wrld_{}", v.world), "W"]).unwrap();
                if n > 0 { mark(db, "gamelog_location", &db.last_insert_rowid().to_string()); }
            }
            // Oneself first, as VRChat's log has it.
            if v.start + 3 * SEC > from && v.start + 3 * SEC <= to {
                let n = db.execute(&format!("INSERT OR IGNORE INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time{}) VALUES (?,'OnPlayerJoined','Me',?,?,0{})", owner.0, owner.1), params![self.b.moment(v.start + 3 * SEC + voff), v.loc(), ME]).unwrap();
                if n > 0 { mark(db, "gamelog_join_leave", &db.last_insert_rowid().to_string()); }
            }
            for (who_, at, spent) in &v.met {
                for (when, kind) in [(v.start + at * SEC, "OnPlayerJoined"), (v.start + (at + spent) * SEC, "OnPlayerLeft")] {
                    if when > from && when <= to {
                        let n = db.execute(&format!("INSERT OR IGNORE INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time{}) VALUES (?,?,?,?,?,0{})", owner.0, owner.1), params![self.b.moment(when + voff), kind, format!("Friend {who_}"), v.loc(), who(*who_)]).unwrap();
                        if n > 0 { mark(db, "gamelog_join_leave", &db.last_insert_rowid().to_string()); }
                    }
                }
            }
            if v.end > from && v.end <= to {
                // It says how long one was there, in its own row only.
                let row: Option<(i64, i64)> = db.query_row("SELECT id, time FROM gamelog_location WHERE location = ? AND id IN (SELECT CAST(id AS INTEGER) FROM sim_rows WHERE t = 'gamelog_location')", [v.loc()], |r| Ok((r.get(0)?, r.get(1)?))).ok();
                if let Some((id, 0)) = row { db.execute("UPDATE gamelog_location SET time = ? WHERE id = ?", params![v.end - v.start, id]).unwrap(); mark(db, "gamelog_location", &id.to_string()); }
            }
        }
    }

    /// VRCNext's own visit: a row while there, its totals with it.
    fn next_visit(&mut self, t: &mut Running, now: i64) {
        let at = self.truth.visits.iter().position(|v| v.start <= now && now < v.end);
        if t.visit != at {
            if let Some(i) = t.visit.take() { let end = self.truth.visits[i].end; let db = t.db.clone(); self.next_leaves(&db, i, end); }
            if let Some(i) = at {
                let v = self.truth.visits[i].clone();
                let there: Option<String> = t.db.query_row("SELECT id FROM events WHERE type = 'instance_join' AND location = ?", [v.loc()], |r| r.get(0)).ok();
                if there.is_none() {
                    let id = format!("v{}", self.r.next());
                    let from = v.start.max(t.from);
                    t.db.execute("INSERT INTO events (id, type, timestamp, world_id, location, tracked) VALUES (?, 'instance_join', ?, ?, ?, 1)", params![id, o(from + self.off), format!("wrld_{}", v.world), v.loc()]).unwrap();
                    t.db.execute("INSERT INTO world_tracking (world_id, total_seconds, visit_count, last_visited) VALUES (?1, 0, 1, ?2) ON CONFLICT (world_id) DO UPDATE SET visit_count = visit_count + 1, last_visited = ?2", params![format!("wrld_{}", v.world), o(from + self.off)]).unwrap();
                    mark(&t.db, "events", &id);
                }
                t.visit = Some(i);
            }
        }
    }
    fn next_leaves(&mut self, db: &Connection, i: usize, end: i64) {
        let v = self.truth.visits[i].clone();
        let end = end / 1000 * 1000;
        let Ok((id, from, left)) = db.query_row("SELECT id, timestamp, left_at FROM events WHERE type = 'instance_join' AND location = ?", [v.loc()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))) else { return };
        if id.starts_with("n4n0_") { return; }
        let was = left.as_deref().and_then(parse).or(parse(&from)).unwrap();
        let more = (end + self.off - was) / 1000;
        if more <= 0 { return; }
        db.execute("UPDATE events SET left_at = ? WHERE id = ?", params![o(was + more * 1000), id]).unwrap();
        db.execute("UPDATE world_tracking SET total_seconds = total_seconds + ?1, last_visited = max(last_visited, ?3) WHERE world_id = ?2", params![more, format!("wrld_{}", v.world), o(was + more * 1000)]).unwrap();
        mark(db, "events", &id);
    }

    fn start_tool(&mut self, now: i64) -> Running {
        let db = self.b.db();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        let mut reads_from = now;
        if self.tool() != Tool::Vrcnext {
            let read = self.b.db();
            va::readable_times(&read);
            let newest: Option<i64> = ["gamelog_location", "gamelog_join_leave"].iter().filter_map(|t| read.query_row(&format!("SELECT created_at FROM {t} ORDER BY id DESC LIMIT 1"), [], |r| r.get::<_, String>(0)).ok()).max().as_deref().and_then(parse).map(|t| t - self.off);
            if let Some(n) = newest.filter(|n| now - n < 24 * HOUR) { reads_from = n; }
            if like_vrcx0(self.tool()) {
                if let Ok(at) = db.query_row("SELECT value FROM configs WHERE key = 'config:vrcx_gamelogreplaycheckpoint'", [], |r| r.get::<_, String>(0)) { reads_from = serde_json::from_str::<serde_json::Value>(&at).unwrap()["cursor"]["at"].as_i64().unwrap(); }
            }
        }
        let (signed_in, long) = (self.r.p(0.8), self.r.p(0.7));
        let until = now + if long { self.r.to(10, 400) } else { self.r.to(1, 9) } * MIN;
        Running { db: std::rc::Rc::new(db), opened: now, from: now + self.r.to(5, 60) * SEC, signed_in, until, reads_from, visit: None }
    }

    /// What the tool does between `last` and `now` (true times).
    fn tool_runs(&mut self, t: &mut Running, last: i64, now: i64, closes: bool) {
        t.db.execute_batch("BEGIN IMMEDIATE").unwrap();
        if t.signed_in {
            let from = last.max(t.from);
            for e in self.truth.a.clone() {
                let due = e.at + if e.kind == Kind::Offline { 210 * SEC } else { 0 };
                if due > from && due <= now && e.at >= t.from { let db = t.db.clone(); self.tool_event(&db, &e); }
            }
        }
        let db = t.db.clone();
        if self.tool() == Tool::Vrcnext {
            if t.signed_in {
                self.next_visit(t, now);
                if closes { if let Some(i) = t.visit.take() { self.next_leaves(&db, i, now); } }
            }
        } else {
            self.tool_log(&db, t.reads_from, now);
            t.reads_from = now;
            if like_vrcx0(self.tool()) { t.db.execute("INSERT OR REPLACE INTO configs VALUES ('config:vrcx_gamelogreplaycheckpoint', ?)", [serde_json::json!({"cursor": {"file_name": "log", "at": now}}).to_string()]).unwrap(); }
        }
        t.db.execute_batch("COMMIT").unwrap();
    }
}

#[derive(Default, Debug, Clone)]
struct Tally { rounds: u64, passes: u64, wrote: u64, kills: [u64; 3], started_in_pass: u64, tool_runs: u64, put_back: u64, restores: u64, deleted: u64, steps: u64, lost: u64, friends: u64, visits: u64, not: std::collections::BTreeMap<String, u64> }

impl Tally {
    fn add(&mut self, t: &Tally) {
        for (a, b) in [(&mut self.rounds, t.rounds), (&mut self.passes, t.passes), (&mut self.wrote, t.wrote), (&mut self.started_in_pass, t.started_in_pass), (&mut self.tool_runs, t.tool_runs), (&mut self.put_back, t.put_back), (&mut self.restores, t.restores), (&mut self.deleted, t.deleted), (&mut self.steps, t.steps), (&mut self.lost, t.lost), (&mut self.friends, t.friends), (&mut self.visits, t.visits)] { *a += b; }
        for i in 0..3 { self.kills[i] += t.kills[i]; }
        for (why, n) in &t.not { *self.not.entry(why.clone()).or_default() += n; }
    }
}

/// What may be in a round beside the ordinary days.
#[derive(Clone, Copy)]
struct With { deletes: bool, clock: bool, back: bool, lose: bool, kills: bool, show: bool }

/// What of N4N0's is in the file: visits by their place, friends' rows by who, what, when.
fn ours(b: &Bench) -> HashSet<String> {
    let sql = match b.found.tool {
        Tool::Vrcnext => "SELECT 'v ' || location FROM events WHERE type = 'instance_join' AND id GLOB 'n4n0_*' UNION ALL SELECT 'f ' || friend_id || ' ' || type || ' ' || substr(timestamp, 1, 23) FROM friend_events WHERE id GLOB 'n4n0_*'".to_string(),
        _ => format!("SELECT 'v ' || location FROM gamelog_location g WHERE NOT EXISTS (SELECT 1 FROM sim_rows s WHERE s.t = 'gamelog_location' AND s.id = g.id) UNION ALL SELECT 'f ' || user_id || ' ' || type || ' ' || created_at FROM {U}_feed_online_offline g WHERE NOT EXISTS (SELECT 1 FROM sim_rows s WHERE s.t = '{U}_feed_online_offline' AND s.id = g.id) UNION ALL SELECT 'f ' || user_id || ' gps ' || created_at FROM {U}_feed_gps g WHERE NOT EXISTS (SELECT 1 FROM sim_rows s WHERE s.t = '{U}_feed_gps' AND s.id = g.id) UNION ALL SELECT 'f ' || user_id || ' status ' || created_at FROM {U}_feed_status g WHERE NOT EXISTS (SELECT 1 FROM sim_rows s WHERE s.t = '{U}_feed_status' AND s.id = g.id)"),
    };
    let db = b.db();
    va::readable_times(&db);
    let mut q = db.prepare(&sql).unwrap();
    let all = q.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    all
}

/// Dates the tool's files as the system would have, had this been the time: whoever writes, writes at `at` by the computer's clock.
fn date(path: &Path, at: i64) {
    for f in [path.to_path_buf(), backup::wal_of(path)] {
        if let Ok(f) = std::fs::File::options().append(true).open(f) { let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(at as u64)); }
    }
}

/// Whether N4N0 was closed at a time from `from` to `to`, and the tool ran in that same stretch.
fn with_away(away: &[(i64, i64)], runs: &[(i64, i64)], from: i64, to: i64) -> bool {
    away.iter().any(|(a, b)| from <= *b + 5 * MIN && to >= *a - 15 * MIN && runs.iter().any(|(f, t)| *f <= *b + 5 * MIN && t >= a))
}

/// Every visit in the file, whoever wrote it.
fn all_visits(b: &Bench) -> HashSet<String> {
    let db = b.db();
    let mut q = db.prepare(if b.found.tool == Tool::Vrcnext { "SELECT location FROM events WHERE type = 'instance_join'" } else { "SELECT location FROM gamelog_location" }).unwrap();
    let all = q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    all
}

/// What the person deleted in the tool, by its own record.
fn deletions(b: &Bench, friends: &mut Vec<(String, i64)>, visits: &mut HashSet<String>) {
    let db = b.db();
    friends.extend(db.prepare("SELECT user, at FROM sim_delf").unwrap().query_map([], |r| Ok((r.get(0)?, parse(&r.get::<_, String>(1)?).unwrap()))).unwrap().map(Result::unwrap));
    visits.extend(db.prepare("SELECT what FROM sim_del").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap));
}

fn round(seed: u64, tool: Tool, with: With, tally: &mut Tally) -> Result<(), String> {
    let With { deletes, clock, back, lose, kills, show } = with;
    let mut r = Rng(seed);
    let days = r.to(3, 7);
    let end = T + days * 24 * HOUR;
    let truth = truth(&mut r, end);
    let b = Bench::new(tool);
    if tool != Tool::Vrcnext {
        let sql = match tool { Tool::Vrcx => layout::VRCX, Tool::Vrcx0 => layout::VRCX0, _ => layout::NANASHI };
        b.db().execute_batch(&sql.replace("{u}", UB)).unwrap();
    }
    b.db().execute_batch("CREATE TABLE sim_rows (t TEXT, id TEXT, was TEXT, PRIMARY KEY (t, id)); CREATE TABLE sim_del (what TEXT PRIMARY KEY, world TEXT, seconds INTEGER, ours INTEGER, n INTEGER DEFAULT 1); CREATE TABLE sim_delf (user TEXT, type TEXT, value TEXT, at TEXT)").unwrap();
    let mut other = b.another_account();
    let mut s = Sim { b, r, truth, off: 0, seen: HashMap::new(), clock, voff: HashMap::new(), soff: HashMap::new() };
    let (mut last, mut now) = (T, T);
    let mut run: Option<Running> = None;
    let mut next_run = T + s.r.to(1, 20) * HOUR;
    let (mut up, mut back_at) = (true, 0);
    let mut as_b = false;
    let (mut late_a, mut late_b): (Vec<Event>, Vec<Event>) = (Vec::new(), Vec::new());
    let mut lost: HashSet<(String, i64)> = HashSet::new();
    let mut copy: Option<(Vec<u8>, i64)> = None;
    let mut off_since: Option<i64> = None;
    let fine = end + 30 * HOUR;
    let mut wrong_until = 0;
    s.b.since = T;
    let mut stored: HashMap<usize, i64> = HashMap::new();
    let mut leaves_log = false;
    // For the reasons: what a copy took out, when the app's data was lost, when the tool was open, and when N4N0 ended in a write.
    let mut gone: HashSet<String> = HashSet::new();
    let (mut lost_at, mut runs_were, mut cut): (Vec<i64>, Vec<(i64, i64)>, Vec<(i64, i64)>) = (Vec::new(), Vec::new(), Vec::new());
    let (mut took_visits, mut away): (HashSet<String>, Vec<(i64, i64)>) = (HashSet::new(), Vec::new());
    let mut swaps: Vec<(i64, i64)> = Vec::new();
    let mut told: Vec<Event> = Vec::new();
    let mut older: Option<PathBuf> = None;
    let mut last_opening = false;
    // With another computer that tells, device sync is on: it keeps the journal for longer than a month.
    let synced = |c: &Connection| if seed % 3 == 0 { c.execute_batch("CREATE TABLE IF NOT EXISTS device_stream (x)").unwrap(); };
    synced(&s.b.store);
    // When a wrong clock was right again, and what the account's last pass said.
    let (mut rights, mut said): (Vec<i64>, Option<Standing>) = (Vec::new(), None);
    // What changed the file while the other account was signed in: N4N0 itself.
    let mut by_b: Vec<(i64, i64)> = Vec::new();
    let mut dated = stamps(&s.b.found.path);
    // What was deleted before a copy was put back, which knows nothing of it.
    let (mut had_delf, mut had_del): (Vec<(String, i64)>, HashSet<String>) = (Vec::new(), HashSet::new());
    while now < fine || run.is_some() || runs_were.last().is_some_and(|(_, to)| now < *to + 40 * MIN) {
        now += s.r.to(1, 4) * MIN + s.r.to(0, 59_999);
        let quiet = now > end;
        // The clock.
        if s.clock && !quiet && s.off == 0 && run.is_none() && s.r.p(0.002) { s.off = [-3 * HOUR, HOUR, 26 * HOUR, 400 * 24 * HOUR][s.r.to(0, 3) as usize]; wrong_until = now + s.r.to(5, 300) * MIN; tally.steps += 1; if show { println!("  clock steps {} s {}", s.off / 1000, iso(now)); } }
        if s.off != 0 && now > wrong_until && run.is_none() { s.off = 0; rights.push(now); if show { println!("  clock right {}", iso(now)); } }
        // The tool.
        if let Some(mut t) = run.take() {
            let closes = now >= t.until;
            s.tool_runs(&mut t, last, now, closes);
            if deletes && s.r.p(0.05) {
                // A visit: with VRCNext's own statement, or with VRCX's.
                let next = tool == Tool::Vrcnext;
                let ours = s.r.p(0.5);
                let sql = if next { "SELECT id, location, world_id, timestamp, left_at, id GLOB 'n4n0_*' FROM events WHERE type = 'instance_join' AND left_at IS NOT NULL AND (?1 = 0 OR id GLOB 'n4n0_*') ORDER BY timestamp DESC LIMIT 1" } else { "SELECT CAST(id AS TEXT), location, world_id, created_at, created_at, NOT EXISTS (SELECT 1 FROM sim_rows s WHERE s.t = 'gamelog_location' AND s.id = g.id) AS o FROM gamelog_location g WHERE (time > 0) AND (?1 = 0 OR o) ORDER BY created_at DESC LIMIT 1" };
                let row: Option<(String, String, String, String, String, i64)> = t.db.query_row(sql, [i64::from(ours)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).ok();
                if let Some((id, loc, world, from, to, of_n4n0)) = row {
                    let secs = (parse(&to).unwrap() - parse(&from).unwrap()) / 1000;
                    if show { println!("  deleted visit {loc} (ours: {of_n4n0}) {}", iso(now)); }
                    t.db.execute("INSERT INTO sim_del (what, world, seconds, ours) VALUES (?,?,?,?) ON CONFLICT (what) DO UPDATE SET seconds = seconds + excluded.seconds, n = n + 1, ours = max(ours, excluded.ours)", params![loc, world, secs, of_n4n0]).unwrap();
                    t.db.execute(if next { "DELETE FROM events WHERE id = ?" } else { "DELETE FROM gamelog_location WHERE id = ?" }, [&id]).unwrap();
                    t.db.execute("DELETE FROM sim_rows WHERE id = ? AND t = ?", [id.as_str(), if next { "events" } else { "gamelog_location" }]).unwrap();
                    if t.visit.is_some() { t.visit = None; }
                    tally.deleted += 1;
                }
            }
            if deletes && tool == Tool::Vrcnext && s.r.p(0.03) {
                if show { println!("  entries of friends deleted {}", iso(now)); }
                // Entries of friends: one, some, or all.
                let n = [1, 5, i64::MAX][s.r.to(0, 2) as usize];
                t.db.execute("INSERT INTO sim_delf SELECT friend_id, type, CASE type WHEN 'friend_gps' THEN location ELSE new_value END, timestamp FROM friend_events ORDER BY timestamp DESC LIMIT ?", [n]).unwrap();
                t.db.execute("DELETE FROM sim_rows WHERE t = 'friend_events' AND id IN (SELECT id FROM friend_events ORDER BY timestamp DESC LIMIT ?)", [n]).unwrap();
                tally.deleted += t.db.execute("DELETE FROM friend_events WHERE id IN (SELECT id FROM friend_events ORDER BY timestamp DESC LIMIT ?)", [n]).unwrap() as u64;
            }
            if closes {
                if show { println!("  tool closed {}", iso(now)); }
                runs_were.push((t.opened, now));
                // Now and then ended by force: its log stays.
                leaves_log = s.r.p(0.25);
                t.db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, leaves_log).unwrap();
                next_run = now + if s.r.p(0.2) { s.r.to(2, 30) * MIN } else { s.r.to(1, 30) * HOUR };
            } else { run = Some(t); }
        } else if (now >= next_run && !quiet && s.off == 0) || (now > end + 27 * HOUR && !std::mem::replace(&mut last_opening, true)) {
            run = Some(s.start_tool(now));
            if show { let t = run.as_ref().unwrap(); println!("  tool opens (signed in: {}) {} until {} reads from {}", t.signed_in, iso(now), iso(t.until), iso(t.reads_from)); }
            tally.tool_runs += 1;
        }
        // The person: a copy taken and put back, only while the tool is closed and nothing but the file is there.
        if run.is_none() && !quiet && back {
            let wal = std::fs::metadata(backup::wal_of(&s.b.found.path)).map_or(0, |m| m.len());
            if wal == 0 {
                if s.r.p(0.004) { copy = Some((std::fs::read(&s.b.found.path).unwrap(), now)); }
                if s.r.p(0.002) { if let Some((bytes, _)) = &copy {
                    let was = ours(&s.b); let had = all_visits(&s.b); deletions(&s.b, &mut had_delf, &mut had_del);
                    for e in ["-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{e}", s.b.found.path.display())); }
                    std::fs::write(&s.b.found.path, bytes).unwrap(); tally.put_back += 1; swaps.push((now, now));
                    if show { println!("  a copy put back by hand {}", iso(now)); }
                    let is = ours(&s.b);
                    gone = &(&gone | &was) - &is; took_visits.extend(had.difference(&all_visits(&s.b)).cloned()); } }
            } else if !leaves_log && up { return Err(format!("a log of {wal} bytes beside the closed tool's file at {}", iso(now))); }
        }
        if stamps(&s.b.found.path) != dated { date(&s.b.found.path, now + s.off); }
        for v in s.truth.visits.iter().filter(|v| v.start > last && v.start <= now) { s.voff.insert(v.start, s.off); }
        for (i, _) in s.truth.spells.iter().enumerate().filter(|(_, (f, _))| *f > last && *f <= now) { s.soff.insert(i, s.off); }
        // N4N0 follows the friends of the account signed in. While it is closed another computer may, and tells later.
        let new = |list: &[Event]| list.iter().filter(|e| e.at > last && e.at <= now).cloned().collect::<Vec<_>>();
        let (new_a, new_b) = (new(&s.truth.a), new(&s.truth.b));
        let shift = |mut v: Vec<Event>, off: i64| { v.iter_mut().for_each(|e| e.at += off); v };
        let (off, also) = (s.off, seed % 3 == 0);
        for e in &new_a { s.seen.insert(format!("{}{}", e.user_id, e.at), e.at + off); }
        if up && !as_b { let v = shift(new_a, off); s.b.now = now + off; s.b.journal(&v); told.extend(v); } else if also { late_a.extend(shift(new_a, off)); } else { lost.extend(new_a.iter().map(|e| (e.user_id.clone(), e.at))); }
        if up && as_b { let v = shift(new_b, off); journal::keep(&mut other.0, &v, now + off).unwrap(); } else { late_b.extend(shift(new_b, off)); }
        if !up && now >= back_at { up = true; s.b.keeper = Keeper::default(); other.1 = Keeper::default(); as_b = tool != Tool::Vrcnext && s.r.p(0.2);
            }
        if quiet { if !up { up = true; s.b.keeper = Keeper::default(); } if as_b { as_b = false; } }
        if !up { match away.last_mut() { Some(a) if a.1 == last => a.1 = now, _ => away.push((last, now)) } }
        if !up && show { println!("  down {}", iso(now)); }
        if up {
            if also && s.r.p(0.1) && !late_a.is_empty() { let v = std::mem::take(&mut late_a); s.b.journal(&v); told.extend(v); }
            // The app's own data: kept as it is now for later, put back, or lost, once with all it kept beside it.
            if lose && !quiet && !as_b && s.r.p(0.003) {
                let to = s.b.dir.join(format!("older-{now}.sqlite3"));
                s.b.store.execute("VACUUM INTO ?1", [to.to_str().unwrap()]).unwrap();
                older = Some(to);
            }
            if lose && !quiet && !as_b && s.r.p(0.001) {
                s.b.store = Connection::open_in_memory().unwrap();
                for e in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(s.b.dir.join(format!("own.sqlite3{e}"))); }
                match older.take() {
                    Some(from) => { std::fs::copy(from, s.b.dir.join("own.sqlite3")).unwrap(); }
                    None => if s.r.p(0.3) { let _ = std::fs::remove_dir_all(s.b.dir.join("backups")); }
                }
                s.b.store = hs::open(&s.b.dir.join("own.sqlite3")).unwrap();
                synced(&s.b.store);
                s.b.keeper = Keeper::default();
                stored.clear();
                lost_at.push(now);
                tally.lost += 1;
                if show { println!("  the app's data lost {}", iso(now)); }
                // Another computer tells it all again, or nobody does.
                if also { let v = told.clone(); s.b.now = now + s.off; s.b.journal(&v); }
            }
            // The log, read to where it is.
            for (i, v) in s.truth.visits.iter().enumerate().filter(|(_, v)| v.start <= now) {
                let till = v.end.min(now);
                if stored.get(&i) == Some(&till) { continue; }
                stored.insert(i, till);
                let off = s.voff[&v.start]; let start = (v.start + off) / 1000;
                s.b.store.execute("INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, 0, ?3, 'W', ?4) ON CONFLICT (start_at, world, source) DO UPDATE SET seconds = excluded.seconds", params![start, format!("wrld_{}", v.world), (till - v.start) / 1000, v.instance]).unwrap();
                if till == v.end { for (n, after, spent) in &v.met { let user = hs::user_idx(&s.b.store, &who(*n)).unwrap(); s.b.store.execute("INSERT OR IGNORE INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, 0, ?3, ?4)", params![user, start + after, spent, format!("Friend {n}")]).unwrap(); } }
            }
            s.b.logs.clear();
            let mut playing = false;
            for (i, (from, to)) in s.truth.spells.iter().enumerate().filter(|(_, (from, _))| *from <= now) {
                let off = s.soff[&i]; let open = s.truth.visits.iter().find(|v| v.spell == i && v.start <= now && now < v.end).map(|v| serde_json::json!({ "start": (v.start + s.voff[&v.start]) / 1000, "world": format!("wrld_{}", v.world), "instance": v.instance, "name": "" }));
                playing |= now < *to;
                let v = serde_json::json!({ "offset": 1, "made": (from + off) / 1000, "last_at": (now.min(*to) + off) / 1000, "me": ME, "stay": open });
                hs::set_meta(&s.b.store, &format!("log:{i}"), &v.to_string()).unwrap();
                s.b.logs.push(((from + off) / 1000, (now.min(*to) + off) / 1000));
            }
            s.b.vrchat.set(playing);
            // "Restore", now and then, and the switch on again later.
            if back && off_since.is_none() && !quiet && run.is_none() && s.r.p(0.0008) && { s.b.now = now + s.off; s.b.copies().first.is_some() } {
                let c = s.b.copies();
                let from = if s.r.p(0.5) { c.first.unwrap().path } else { c.days.first().cloned().or(c.first).unwrap().path };
                let w = World { runs: &|_| Some(false), held: &|_| Some(false), free: &|_| Some(100 << 30), backups: s.b.dir.join("backups"), logs: Vec::new(), vrchat: &|| false, now: now + off };
                let was = ours(&s.b); let had = all_visits(&s.b); deletions(&s.b, &mut had_delf, &mut had_del);
                restore(&s.b.found, &from, &w).map_err(|e| format!("restore {e:?}"))?;
                gone = &(&gone | &was) - &ours(&s.b); took_visits.extend(had.difference(&all_visits(&s.b)).cloned());
                s.b.keeper.look_again();
                off_since = Some(now + s.r.to(1, 600) * MIN);
                s.b.since = 0;
                tally.restores += 1;
                if show { println!("  restored {}", iso(now)); }
            }
            if off_since.is_some_and(|t| now >= t || quiet) { off_since = None; s.b.since = now + off; }
            // The pass; the tool may start at any look in it, N4N0 may end at any step.
            let mut starts_at = if run.is_none() && !quiet && off == 0 && s.r.p(0.02) { Some(s.r.to(1, 6)) } else { None };
            let started = std::rc::Rc::new(Cell::new(false));
            let kill = (kills && !quiet && s.r.p(0.02)).then(|| [At::Commit, At::Committed, At::Log][s.r.to(0, 2) as usize]);
            if let Some(when) = kill { at(when, || std::panic::resume_unwind(Box::new(()))); }
            else if run.is_none() && starts_at.is_some() && s.r.p(0.4) { let st = started.clone(); at(At::Log, move || st.set(true)); starts_at = Some(1000); }
            let looks = Cell::new(0i64);
            let open = run.is_some();
            let st = started.clone();
            let runs = move |_: Tool| { looks.set(looks.get() + 1); if starts_at.is_some_and(|n| looks.get() >= n) { st.set(true); } Some(open || st.get()) };
            let since = s.b.since;
            s.b.now = now + off;
            tally.passes += 1;
            let was = stamps(&s.b.found.path);
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let world = World { runs: &runs, held: &|_| Some(false), free: &|_| Some(100 << 30), backups: s.b.dir.join("backups"), logs: s.b.logs.clone(), vrchat: &|| playing, now: now + off };
                if as_b { other.1.pass(&mut other.0, UB_ID, "B", &s.b.found, since, &world) } else { s.b.keeper.pass(&mut s.b.store, ME, "Me", &s.b.found, since, &world) }
            }));
            HOOK.with_borrow_mut(|h| *h = None);
            match ended {
                Ok(d) => { if as_b { if d.wrote > 0 { by_b.push((now, now)); } } else { said = Some(d.standing.clone()); if let Some(c) = cut.last_mut().filter(|c| c.1 == i64::MAX) { c.1 = now; } }
                    if show { println!("  pass {} b={as_b} {:?} wrote {} at {} of {}", iso(now), d.standing, d.wrote, State::load(&s.b.store, tool).friends, journal::last(&s.b.store)); } if show && d.wrote > 0 { let v = s.b.rows(if tool == Tool::Vrcnext { "SELECT location FROM events WHERE id GLOB 'n4n0_*' AND type = 'instance_join' ORDER BY rowid DESC LIMIT 3" } else { "SELECT location FROM gamelog_location ORDER BY abs(id) DESC LIMIT 3" }); println!("    last visits {v:?}"); } tally.wrote += d.wrote; if matches!(d.standing, Standing::Cannot(w) if w != Why::Playing) { return Err(format!("{:?} at {}", d.standing, iso(now))); } if d.wrote > 0 { leaves_log = false; if show { println!("  wrote {} at {} visits now {}", d.wrote, iso(now), if tool == Tool::Vrcnext { 0 } else { s.b.count("gamelog_location") }); } } }
                Err(_) => { let i = match kill { Some(At::Commit) => 0, Some(At::Committed) => 1, _ => 2 }; tally.kills[i] += 1; if show { println!("  ended in the pass, at {i} {}: {:?} {:?}", iso(now), stamps(&s.b.found.path), State::load(&s.b.store, tool).intent.map(|i| (i.files, i.friends))); } if stamps(&s.b.found.path) != was { date(&s.b.found.path, now + s.off); } up = false; back_at = now + if s.r.p(0.5) { s.r.to(1, 10) * MIN } else { s.r.to(1, 20) * HOUR }; leaves_log = true; if as_b { by_b.push((now, now)); } else if i < 2 && cut.last().is_none_or(|c| c.1 != i64::MAX) { cut.push((now, i64::MAX)); } }
            }
            if started.get() && run.is_none() { run = Some(s.start_tool(now)); tally.tool_runs += 1; tally.started_in_pass += 1; if show { println!("  tool started in the pass (signed in: {}) {}", run.as_ref().unwrap().signed_in, iso(now)); } }
            if up && !quiet && s.r.p(0.002) { up = false; back_at = now + s.r.to(1, 900) * MIN; }
            if !up { as_b = false; }
        }
        dated = stamps(&s.b.found.path);
        last = now;
    }
    // ---- What must hold.
    let db = s.b.db();
    va::readable_times(&db);
    let ok: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    if ok != "ok" { return Err(format!("integrity: {ok}")); }
    let texts = |sql: &str| -> Vec<Vec<String>> { let mut q = db.prepare(sql).unwrap(); let n = q.column_count(); q.query_map([], |r| Ok((0..n).map(|i| match r.get::<_, Value>(i).unwrap() { Value::Text(t) => t, Value::Integer(i) => i.to_string(), Value::Null => String::new(), v => format!("{v:?}") }).collect())).unwrap().map(|r| r.unwrap()).collect() };
    for r in texts("SELECT t, id, was FROM sim_rows") { let is = dump(&db, &r[0], &r[1]); if is != r[2] { return Err(format!("a row of the tool changed: {} {}\n was {}\n is  {is}", r[0], r[1], r[2])); } }
    // Friends: (time, user, what, value).
    let rows: Vec<Vec<String>> = if tool == Tool::Vrcnext { texts("SELECT timestamp, friend_id, type, CASE type WHEN 'friend_gps' THEN location ELSE new_value END, id FROM friend_events") } else {
        texts(&format!("SELECT created_at, user_id, type, '', id FROM {U}_feed_online_offline UNION ALL SELECT created_at, user_id, 'gps', location, id FROM {U}_feed_gps UNION ALL SELECT created_at, user_id, 'statusdesc', status_description, id FROM {U}_feed_status")) };
    let mine: HashSet<String> = (1..7).map(who).collect();
    let mut found: HashMap<(i64, String), Vec<String>> = HashMap::new();
    for r in &rows {
        if !mine.contains(&r[1]) { return Err(format!("someone of another account: {r:?}")); }
        let at = parse(&r[0]).unwrap();
        let kind = r[2].to_lowercase();
        let near = |e: &&Event| (s.seen[&format!("{}{}", e.user_id, e.at)] - at).abs();
        let of = |e: &Event| (e.at, format!("{}{}", e.user_id, if kind == "friend_status" { "w" } else { "" }));
        // (After a wrong clock two events can be as near: each row has its own.)
        let e = s.truth.a.iter().filter(|e| e.user_id == r[1] && match e.kind {
            Kind::Online => kind.ends_with("online"), Kind::Offline => kind.ends_with("offline"), Kind::Moved => kind.ends_with("gps") && e.a == r[3],
            _ => (kind.ends_with("statusdesc") && e.b == r[3]) || kind == "friend_status" && e.a == r[3] })
            .min_by_key(|e| (s.clock && near(e) <= 6 * MIN && found.contains_key(&of(e)), near(e))).ok_or(format!("a row of nothing: {r:?}"))?;
        let apart = (s.seen[&format!("{}{}", e.user_id, e.at)] - at).abs();
        if apart > 6 * MIN { return Err(format!("a row {} s away from what happened: {r:?}", apart / 1000)); }
        let of = found.entry(of(e)).or_default();
        of.push(format!("{r:?}"));
        if of.len() > 1 { return Err(format!("twice: {of:?} for {} ", iso(e.at))); }
    }
    // What the person deleted, and what a copy took out, is not back by N4N0's doing.
    let is = ours(&s.b);
    // The one exception: a visit a wrong clock dated ahead, and the app's data lost since. Nothing tells it from a new one once the clock is that wrong
    // again, or that day has come.
    let odd = |v: &Visit| s.voff[&v.start] > 0 && lost_at.iter().any(|t| *t >= v.start);
    // And a visit in which the clock was set right: VRCNext, opened in it, has it at one time, VRChat's log at another.
    let two = |v: &Visit| s.voff[&v.start] != 0 && rights.iter().any(|t| *t >= v.start && *t <= v.end);
    let excused_two: HashSet<String> = s.truth.visits.iter().filter(|v| s.voff.contains_key(&v.start) && two(v)).map(|v| v.loc()).collect();
    let excused: HashSet<String> = s.truth.visits.iter().filter(|v| s.voff.contains_key(&v.start) && (odd(v) || two(v))).map(|v| format!("v {}", v.loc())).collect();
    let back: Vec<_> = gone.intersection(&is).filter(|g| excused.contains(*g)).collect();
    if !back.is_empty() { *tally.not.entry("(written again: a visit dated ahead by a wrong clock, after the app's data was lost)".into()).or_default() += back.len() as u64; }
    let again: Vec<_> = gone.intersection(&is).filter(|g| !excused.contains(*g)).collect();
    if !again.is_empty() { return Err(format!("taken out by a copy, and written again: {again:?}; visits {:?}", s.truth.visits.iter().filter(|v| again.iter().any(|a| a.ends_with(&v.loc()))).map(|v| (iso(v.start), iso(v.end), s.voff[&v.start] / 1000)).collect::<Vec<_>>())); }
    let deleted_friends = if tool == Tool::Vrcnext { texts("SELECT user, type, value, at FROM sim_delf") } else { Vec::new() };
    for d in &deleted_friends {
        let at = parse(&d[3]).unwrap();
        // (A wrong clock can date two things of one person alike: which of them was deleted is not told.)
        let alike = s.truth.a.iter().filter(|e| e.user_id == d[0] && match e.kind { Kind::Online => d[1] == "friend_online", Kind::Offline => d[1] == "friend_offline", _ => false } && (s.seen[&format!("{}{}", e.user_id, e.at)] - at).abs() < 10 * MIN).count();
        if s.clock && alike > 1 { continue; }
        // (Known: ended while the clock was ahead, N4N0 cannot tell that VRCNext ran before the clock was right and N4N0 back.)
        if rights.iter().any(|t| away.iter().any(|(a, b)| a <= t && t <= b)) { continue; }
        if let Some(r) = rows.iter().find(|r| r[4].starts_with("n4n0_") && r[1] == d[0] && r[2] == d[1] && r[3] == d[2] && (parse(&r[0]).unwrap() - at).abs() < 5 * MIN) { return Err(format!("a deleted entry of a friend is back: {r:?}")); }
    }
    deletions(&s.b, &mut had_delf, &mut had_del);
    swaps.extend(&runs_were);
    let since = s.b.since;
    // N4N0 ended in a write that may have held it (it waits for days when somebody else is signed in), and the file changed before N4N0 was back.
    // (Of VRCNext also the last minutes before, which were not due yet.)
    let cut_short = |at: i64| tool == Tool::Vrcnext && cut.iter().any(|(t, _)| at <= *t && *t - at < 15 * MIN) || cut.iter().any(|(t, back)| at <= *t && swaps.iter().chain(&by_b).any(|(from, to)| from <= back && to >= t));
    for e in &s.truth.a {
        let at = s.seen[&format!("{}{}", e.user_id, e.at)];
        if at < since || lost.contains(&(e.user_id.clone(), e.at)) { continue; }
        tally.friends += 1;
        if found.contains_key(&(e.at, e.user_id.clone())) { continue; }
        let offs = at - e.at;
        let why = if gone.iter().any(|g| g.starts_with(&format!("f {}", e.user_id)) && g.contains(&iso(at)[..19])) { "taken out by a copy put back" }
            else if had_delf.iter().any(|d| d.0 == e.user_id && (d.1 - at).abs() < 6 * MIN) { "deleted in the tool" }
            else if lost_at.iter().any(|t| e.at <= *t) { "the app's data was lost after it" }
            else if runs_were.iter().any(|(from, to)| e.at >= *from - 6 * MIN && e.at <= *to + 6 * MIN) { "the tool was open then" }
            else if with_away(&away, &swaps, e.at, e.at) { "Orbiters was closed, and its file changed meanwhile (the tool ran, or a copy was put back)" }
            else if cut_short(e.at) { "Orbiters ended in the middle of its write, and its file changed before it was back" }
            else if offs != 0 || s.clock { "the clock was wrong" }
            else {
                if show {
                    // What there is of this person, there and here.
                    for r in rows.iter().filter(|r| r[1] == e.user_id) { println!("  there {r:?}"); }
                    let mut q = s.b.store.prepare("SELECT seq || ' ' || kind || ' ' || at || ' ' || a FROM friend_events WHERE user_idx = (SELECT id FROM users WHERE vrc_id = ?1) ORDER BY seq").unwrap();
                    for r in q.query_map([&e.user_id], |r| r.get::<_, String>(0)).unwrap() { println!("  here {}", r.unwrap()); }
                    println!("  state {:?}", State::load(&s.b.store, tool));
                }
                return Err(format!("not written, and no reason: {:?} {} since {}", e.kind, iso(e.at), iso(since)));
            };
        if show { println!("  not written: {:?} {} {why}", e.kind, iso(e.at)); }
        *tally.not.entry(format!("friends: {why}")).or_default() += 1;
    }
    if tool != Tool::Vrcnext {
        let bs: HashSet<String> = (0x41..0x44).map(who).collect();
        for t in ["feed_online_offline", "feed_gps", "feed_status"] { for r in texts(&format!("SELECT user_id, created_at, count(*) FROM {UB}_{t} GROUP BY 1, 2")) { if !bs.contains(&r[0]) { return Err(format!("someone of the first account in the second's: {r:?}")); } if r[2] != "1" { return Err(format!("twice in the second's: {r:?}")); } } }
    }
    // Visits.
    let rows = if tool == Tool::Vrcnext { texts("SELECT location, id, timestamp, coalesce(left_at, timestamp), world_id FROM events WHERE type = 'instance_join'") } else { texts("SELECT location, id, created_at, created_at, world_id FROM gamelog_location") };
    let mut there: HashMap<String, usize> = HashMap::new();
    for r in &rows { let n = there.entry(r[0].clone()).or_default(); *n += 1; if *n > 1 && excused_two.contains(&r[0]) { *tally.not.entry("(in it twice: the clock was set right in the middle of the visit)".into()).or_default() += 1; } else if *n > 1 { return Err(format!("a visit twice: {:?}", rows.iter().filter(|x| x[0] == r[0]).collect::<Vec<_>>())); } }
    let deleted = texts("SELECT what, world, seconds, ours, n FROM sim_del");
    // (The tool itself may read it from VRChat's log again.)
    if let Some(d) = deleted.iter().find(|d| is.contains(&format!("v {}", d[0])) && !excused.contains(&format!("v {}", d[0]))) { return Err(format!("a deleted visit is back: {d:?} {:?}", s.truth.visits.iter().find(|v| v.loc() == d[0]).map(|v| (iso(v.start), iso(v.end))))); }
    for v in &s.truth.visits {
        if v.start + s.voff[&v.start] < since { continue; }
        tally.visits += 1;
        if there.contains_key(&v.loc()) { continue; }
        let why = if had_del.contains(&v.loc()) { "deleted in the tool" }
            else if took_visits.contains(&v.loc()) { "taken out by a copy put back" }
            else if lost_at.iter().any(|t| v.start <= *t) { "the app's data was lost after it" }
            else if runs_were.iter().any(|(from, to)| v.start <= *to && v.end >= *from - 6 * MIN) { "the tool was open during it" }
            else if with_away(&away, &swaps, v.start, v.end) { "Orbiters was closed, and its file changed meanwhile (the tool ran, or a copy was put back)" }
            else if cut_short(v.end) { "Orbiters ended in the middle of its write, and its file changed before it was back" }
            else if s.clock { "the clock was wrong" }
            else if said == Some(Standing::Waits(Wait::Reads)) { "left to the tool's reading of the log, until it has a newer line" }
            else { return Err(format!("a visit not written, and no reason: {} .. {} since {}", iso(v.start), iso(v.end), iso(since))) };
        if show { println!("  not written: visit {} .. {} {why}", iso(v.start), iso(v.end)); }
        *tally.not.entry(format!("visits: {why}")).or_default() += 1;
    }
    if tool == Tool::Vrcnext {
        let mut sum: HashMap<String, (i64, i64)> = HashMap::new();
        for r in &rows { let t = sum.entry(r[4].clone()).or_default(); t.0 += (parse(&r[3]).unwrap() - parse(&r[2]).unwrap()) / 1000; t.1 += 1; }
        for d in &deleted { let t = sum.entry(d[1].clone()).or_default(); t.0 += d[2].parse::<i64>().unwrap(); t.1 += d[4].parse::<i64>().unwrap(); }
        for r in texts("SELECT world_id, total_seconds, visit_count FROM world_tracking") {
            let want = sum.remove(&r[0]).unwrap_or_default();
            if (want.0.to_string(), want.1.to_string()) != (r[1].clone(), r[2].clone()) { return Err(format!("totals of {}: {} s in {} visits, its rows say {} s in {}", r[0], r[1], r[2], want.0, want.1)); }
        }
        let mut people: HashMap<String, i64> = HashMap::new();
        for v in &s.truth.visits { if rows.iter().any(|r| r[0] == v.loc() && r[1].starts_with("n4n0_")) || deleted.iter().any(|d| d[0] == v.loc() && d[3] == "1") { for (n, _, spent) in &v.met { *people.entry(who(*n)).or_default() += spent; } } }
        // (A wrong clock puts two visits into the same time, and the people of one into the other.)
        for r in texts("SELECT user_id, total_seconds FROM user_tracking") { if people.get(&r[0]).copied().unwrap_or(0).to_string() != r[1] && !s.clock { return Err(format!("time with {}: {}, visits say {:?}", r[0], r[1], people.get(&r[0]))); } }
        let bad = texts("SELECT id FROM friend_events WHERE left_at < timestamp");
        if !bad.is_empty() { return Err(format!("left before it came: {bad:?}")); }
    } else {
        if show { for r in texts("SELECT location, created_at, type, user_id, EXISTS(SELECT 1 FROM sim_rows s WHERE s.t='gamelog_join_leave' AND s.id = g.id) FROM gamelog_join_leave g WHERE (user_id, type, location) IN (SELECT user_id, type, location FROM gamelog_join_leave GROUP BY 1,2,3 HAVING count(*)>1) ORDER BY 1,4,3,2") { println!("  jl {r:?}"); } for v in &s.truth.visits { println!("  v {} {} {}", v.loc(), iso(v.start + s.voff[&v.start]), iso(v.end + s.voff[&v.start])); } }
        let twice = texts("SELECT user_id, type, location, count(*) FROM gamelog_join_leave GROUP BY 1, 2, 3 HAVING count(*) > 1");
        // (A wrong clock puts two visits into the same time, and the people of one into the other.)
        if !twice.is_empty() && !s.clock { return Err(format!("someone's coming or going twice: {twice:?}")); }
    }
    tally.rounds += 1;
    Ok(())
}

#[test]
#[ignore = "minutes; see the head of this file"]
fn random_days() {
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let clock_now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs());
    let (seed, rounds, secs, threads) = (get("R_SEED", clock_now), get("R_ROUNDS", 100), get("R_SECS", 3600), get("R_THREADS", 4));
    let on = |k: &str| get(k, 1) == 1;
    let with = With { deletes: on("R_DELETE"), clock: on("R_CLOCK"), back: on("R_BACK"), lose: on("R_LOSE"), kills: on("R_KILL"), show: get("R_SHOW", 0) == 1 };
    println!("RANDOM first seed {seed}, deletions {}, clock steps {}, copies put back {}, the app's data lost {}", with.deletes, with.clock, with.back, with.lose);
    let only = std::env::var("R_ONLY").ok();
    let began = std::time::Instant::now();
    let next = std::sync::atomic::AtomicU64::new(0);
    let all = std::sync::Mutex::new((std::collections::BTreeMap::<&str, Tally>::new(), Vec::<String>::new()));
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= rounds || began.elapsed().as_secs() > secs {
                    return;
                }
                for (tool, name) in [(Tool::Vrcx, "vrcx"), (Tool::Vrcx0, "vrcx0"), (Tool::Vrcx0Nanashi, "nanashi"), (Tool::Vrcnext, "vrcnext")] {
                    if only.as_deref().is_some_and(|o| o != name) {
                        continue;
                    }
                    let mut t = Tally::default();
                    // A wrong clock in one round of four: it blurs what the others say.
                    let with = With { clock: with.clock && (seed + i) % 4 == 0, ..with };
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round(seed + i, tool, with, &mut t))).unwrap_or_else(|e| Err(format!("panic: {:?}", e.downcast_ref::<String>())));
                    HOOK.with_borrow_mut(|h| *h = None);
                    let mut all = all.lock().unwrap();
                    if let Err(e) = done {
                        println!("FAIL seed {} {name}: {}", seed + i, e.chars().take(900).collect::<String>());
                        all.1.push(format!("{} {name}", seed + i));
                    }
                    all.0.entry(name).or_default().add(&t);
                }
            });
        }
    });
    let all = all.into_inner().unwrap();
    println!("{} s", began.elapsed().as_secs());
    for (n, t) in &all.0 {
        println!("{n}: {} rounds to the end, {} passes, {} entries written; {} openings of the tool ({} in a pass), {} deletions, {} copies put back by hand, {} restores, {} steps of the clock, the app's data lost {} times; ended before a commit {}, after one {}, before the log went in {}", t.rounds, t.passes, t.wrote, t.tool_runs, t.started_in_pass, t.deleted, t.put_back, t.restores, t.steps, t.lost, t.kills[0], t.kills[1], t.kills[2]);
        println!("  {} friends' events and {} visits since the switch was on; not in the tool:", t.friends, t.visits);
        for (why, n) in &t.not {
            println!("    {n:>6}  {why}");
        }
    }
    assert!(all.1.is_empty(), "failing: {} {:?}", all.1.len(), all.1.iter().take(40).collect::<Vec<_>>());
}
