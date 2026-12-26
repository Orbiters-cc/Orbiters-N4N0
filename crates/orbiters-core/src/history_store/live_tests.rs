//! Who is online now is one moved row instead of one per friend (b1241/presence-writes): every reader must find exactly what it found when each
//! save moved everybody's own rows. [`as_before`] is that writer, kept here to be compared with. Made-up people and days only.

use super::*;
use crate::presence_history::{aggregate_with_tz, Period};

const ME: &str = "usr_11111111-1111-4111-8111-111111111111";
const OTHER: &str = "usr_99999999-9999-4999-8999-999999999999";
const T: i64 = 1_790_000_000;

fn who(n: usize) -> String {
    format!("usr_{n:08x}-0000-4000-8000-000000000000")
}

/// What version 9 and before wrote of the same looks: the end of everyone online, in their session and in who they are.
fn as_before(conn: &mut Connection, looks: Vec<LiveBatch>) {
    let mut rest = Pending::default();
    let mut online = Vec::new();
    for mut look in looks {
        online.append(&mut look.online);
        rest.add(look);
    }
    let tx = conn.transaction().unwrap();
    for (id, s, e) in online {
        let u = user_idx(&tx, &id).unwrap();
        tx.execute("INSERT INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, 0, ?2, ?3) ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = max(end_at, excluded.end_at)", params![u, s, e]).unwrap();
        tx.execute("UPDATE users SET last_online_at = max(last_online_at, ?2) WHERE id = ?1", params![u, e]).unwrap();
    }
    tx.commit().unwrap();
    // The watched time and who is on the list are written as they were.
    apply_live(conn, rest).unwrap();
}

fn rows(conn: &Connection, sql: &str) -> Vec<(String, i64, i64)> {
    conn.prepare(sql).unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

const SESSIONS: &str = "SELECT u.vrc_id, s.start_at, s.end_at FROM sessions s JOIN users u ON u.id = s.user_idx ORDER BY 1, 2";
const LAST: &str = "SELECT vrc_id, last_online_at, 0 FROM users ORDER BY 1";
const MEMBERS: &str = "SELECT u.vrc_id, s.start_at, s.end_at FROM members s JOIN users u ON u.id = s.user_idx ORDER BY 1, 2";
const WATCHED_TIME: &str = "SELECT source || ' ' || kind, start_at, end_at FROM observed ORDER BY 1, 2";

fn open_rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM open_now", [], |r| r.get(0)).unwrap()
}

/// One account's history written both ways from the same looks, saved at the same moments.
struct Both {
    me: &'static str,
    dir: PathBuf,
    new: Connection,
    old: Connection,
    read_new: Reader,
    read_old: Reader,
    pending: Pending,
    looks: Vec<LiveBatch>,
    saves: usize,
}

impl Both {
    fn new(me: &'static str) -> Both {
        let dir = crate::paths::test_roots().config.join(format!("live-{}", uuid::Uuid::new_v4().simple()));
        let (a, b) = (dir.join("new.sqlite3"), dir.join("old.sqlite3"));
        let (new, old) = (open(&a).unwrap(), open(&b).unwrap());
        Both { me, new, old, read_new: Reader::open(&a, me).unwrap(), read_old: Reader::open(&b, me).unwrap(), dir, pending: Pending::default(), looks: Vec::new(), saves: 0 }
    }

    fn look(&mut self, look: LiveBatch) {
        self.pending.add(look.clone());
        self.looks.push(look);
    }

    fn save(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        apply_live(&mut self.new, pending).unwrap();
        as_before(&mut self.old, std::mem::take(&mut self.looks));
        self.saves += 1;
    }

    /// The app stopped between two saves, or a save was refused for good: what waited is gone.
    fn lose(&mut self) {
        self.pending = Pending::default();
        self.looks.clear();
    }

    fn same_for(&mut self, id: &str, now: i64) {
        let (a, b) = (self.read_new.raw(id, now).unwrap(), self.read_old.raw(id, now).unwrap());
        assert_eq!(a, b, "{id} at {} (save {})", now - T, self.saves);
    }

    /// What is made of it: the heat map of each period, and when somebody may come online.
    fn same_shown(&mut self, id: &str, now: i64) {
        let (a, b) = (self.read_new.raw(id, now).unwrap(), self.read_old.raw(id, now).unwrap());
        for period in Period::ALL {
            assert_eq!(aggregate_with_tz(id, &a, period, now, &|_| 3600), aggregate_with_tz(id, &b, period, now, &|_| 3600), "{period:?}");
        }
        let habit = |r: &PersonPresenceRaw| crate::online_soon::learn(&r.friend_sessions, &r.friend_observed, now, &|_| 3600);
        assert_eq!(habit(&a), habit(&b));
    }

    /// Every table as it is, and how far `sessions` alone (all that device sync and an earlier version know) is behind.
    fn same_tables(&self) {
        assert_eq!(rows(&self.new, MEMBERS), rows(&self.old, MEMBERS));
        assert_eq!(rows(&self.new, WATCHED_TIME), rows(&self.old, WATCHED_TIME));
        let (a, b) = (rows(&self.new, SESSIONS), rows(&self.old, SESSIONS));
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            assert_eq!((&a.0, a.1), (&b.0, b.1));
            assert!(a.2 <= b.2 && b.2 - a.2 < CARRY_EVERY_SECS, "{a:?} {b:?}");
        }
    }

    /// A backup made now: in it `sessions` and `users` are what they were, for any version.
    fn same_backup(&self) {
        let to = self.dir.join(format!("copy-{}.sqlite3", self.saves));
        crate::history_backup::copy_one(&self.dir.join("new.sqlite3"), &to).unwrap();
        let copy = Connection::open(&to).unwrap();
        assert_eq!(open_rows(&copy), 0);
        for sql in [SESSIONS, LAST, MEMBERS, WATCHED_TIME] {
            assert_eq!(rows(&copy, sql), rows(&self.old, sql));
        }
        drop(copy);
        std::fs::remove_file(&to).unwrap();
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// Long made-up days: friends come and go, join and leave the list; silences shorter and longer than a stretch bridges, the clock set back, another
/// account, sign-outs, saves refused, the app killed. After every save (what a power cut there leaves) every reader says the same of both.
fn made_up_days(seed: u64) {
    let (mut crashes, mut steps_back, mut switches, mut saves) = (0, 0, 0, 0);
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ (seed << 20));
    let mut accounts = [Both::new(ME), Both::new(OTHER)];
    let mut on = 0usize;
    let mut rec = LiveRecorder::default();
    let mut friends: Vec<(String, bool, bool)> = (0..24).map(|n| (who(n), n < 20, n % 3 == 0)).collect();
    let (mut known, mut playing) = (true, false);
    let mut t = T;
    for step in 0..2500 {
        t += match dice.below(60) {
            0 => 121 + dice.below(20_000) as i64,
            1 if dice.one_in(3) => {
                steps_back += 1;
                -(dice.below(9_000) as i64)
            }
            2..=6 => 0,
            _ => 1 + dice.below(45) as i64,
        };
        for _ in 0..dice.below(4) {
            let n = dice.below(friends.len() as u64) as usize;
            friends[n].2 ^= true;
        }
        if dice.one_in(50) {
            let n = dice.below(friends.len() as u64) as usize;
            friends[n].1 ^= true;
        }
        if dice.one_in(40) {
            known ^= true;
        }
        if dice.one_in(25) {
            playing ^= true;
        }
        if dice.one_in(300) {
            // Another account: what the first one waits with is saved, all of it ended.
            rec.terminate();
            accounts[on].pending.end_run();
            accounts[on].save();
            on = 1 - on;
            switches += 1;
        }
        let both = &mut accounts[on];
        if dice.one_in(4) {
            match rec.heartbeat(t) {
                Some(look) => both.look(look),
                None if !rec.is_active() => both.pending.end_run(),
                None => {}
            }
        } else {
            let list: Vec<(String, bool)> = friends.iter().filter(|f| f.1).map(|f| (f.0.clone(), f.2)).collect();
            both.look(rec.observe(both.me, t, &list, known, playing));
        }
        match dice.below(120) {
            0 => {
                // Killed: nothing is ended, what waits is lost, another program starts later.
                both.lose();
                rec = LiveRecorder::default();
                crashes += 1;
                t += dice.below(400) as i64;
            }
            1 => both.lose(),
            2 => {
                rec.terminate();
                both.pending.end_run();
                both.save();
                assert_eq!(open_rows(&both.new), 0, "signed out: nothing is open");
                assert_eq!(rows(&both.new, SESSIONS), rows(&both.old, SESSIONS));
                assert_eq!(rows(&both.new, LAST), rows(&both.old, LAST));
            }
            3..=60 => both.save(),
            _ => continue,
        }
        let some = if step % 40 == 0 { (0..24).map(who).collect() } else { vec![who(dice.below(24) as usize), who(dice.below(24) as usize)] };
        for id in some {
            both.same_for(&id, t + dice.below(2) as i64 * 5_000);
        }
        if step % 5 == 0 {
            both.same_tables();
        }
        if step % 25 == 0 {
            both.same_shown(&who(dice.below(24) as usize), t);
            both.same_backup();
        }
    }
    accounts[on].pending.end_run();
    for both in &mut accounts {
        both.save();
        both.same_backup();
        for sql in [SESSIONS, LAST, MEMBERS, WATCHED_TIME] {
            assert_eq!(rows(&both.new, sql), rows(&both.old, sql), "at the end the tables are the same, row for row");
        }
        assert_eq!(open_rows(&both.new), 0);
        saves += both.saves;
    }
    println!("{saves} saves, {crashes} crashes, {steps_back} steps back, {switches} switches");
    assert!(saves > 700 && crashes > 5 && steps_back > 5 && switches > 1, "the days had all of it");
}

// One test a seed, so that they run at the same time.
#[test]
fn every_reader_finds_what_a_row_moved_for_each_friend_gave_1() {
    made_up_days(1);
}

#[test]
fn every_reader_finds_what_a_row_moved_for_each_friend_gave_2() {
    made_up_days(2);
}

#[test]
fn every_reader_finds_what_a_row_moved_for_each_friend_gave_3() {
    made_up_days(3);
}

fn list(n: usize, off: &[usize]) -> Vec<(String, bool)> {
    (0..n).map(|k| (who(k), !off.contains(&k))).collect()
}

/// The clock set back to the very second somebody's open session began: it still ends where it was seen before that.
#[test]
fn a_clock_set_back_onto_an_open_session_loses_none_of_it() {
    let mut both = Both::new(ME);
    let mut rec = LiveRecorder::default();
    for k in 0..=6 {
        both.look(rec.observe(ME, T + k * 60, &list(3, &[]), true, true));
        both.save();
    }
    for at in [0, 20] {
        both.look(rec.observe(ME, T + at, &list(3, if at == 20 { &[1] } else { &[] }), true, true));
        both.save();
        for n in 0..3 {
            both.same_for(&who(n), T + 1_000);
        }
        both.same_backup();
    }
}

/// A save with 100 online, or 1,000, writes a handful of rows and a few pages; nobody makes it write early by staying online.
#[test]
fn a_save_writes_what_changed_however_many_are_online() {
    for online in [100usize, 1_000] {
        let dir = crate::paths::test_roots().config.join(format!("live-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("new.sqlite3");
        let mut conn = open(&path).unwrap();
        conn.execute_batch("PRAGMA wal_autocheckpoint = 0;").unwrap();
        let mut rec = LiveRecorder::default();
        let mut pending = Pending::default();
        // The start of a part of the hour: the next few saves are all in it.
        let t = T.div_euclid(CARRY_EVERY_SECS) * CARRY_EVERY_SECS;
        pending.add(rec.observe(ME, t, &list(online, &[]), true, true));
        assert!(pending.len() > online, "the first look is all new");
        apply_live(&mut conn, std::mem::take(&mut pending)).unwrap();
        let wal = || std::fs::metadata(dir.join("new.sqlite3-wal")).unwrap().len();
        let mut save = |pending: &mut Pending| {
            let before = wal();
            let rows = apply_live(&mut conn, std::mem::take(pending)).unwrap();
            (rows, (wal() - before) / 1024)
        };
        pending.add(rec.heartbeat(t + 30).unwrap());
        assert_eq!(pending.len(), 2);
        let (rows, kb) = save(&mut pending);
        println!("{online} online, nothing new: {rows} rows, {kb} KB");
        assert!(rows == 3 && kb <= 40, "{rows} rows, {kb} KB: the two watched stretches and how far everyone was seen");
        pending.add(rec.observe(ME, t + 60, &list(online, &[7]), true, true));
        assert_eq!(pending.len(), 3, "one went off");
        let (rows, kb) = save(&mut pending);
        println!("{online} online, one goes: {rows} rows, {kb} KB");
        assert!(rows == 5 && kb <= 64, "{rows} rows, {kb} KB");
        pending.add(rec.observe(ME, t + 90, &list(online, &[]), true, true));
        let (rows, kb) = save(&mut pending);
        println!("{online} online, one comes: {rows} rows, {kb} KB");
        assert!(rows == 5 && kb <= 64, "{rows} rows, {kb} KB");
        // A new part of the hour: everyone's own row once.
        pending.add(rec.heartbeat(t + 210).unwrap());
        assert_eq!(save(&mut pending).0, 3);
        pending.add(rec.heartbeat(t + 300).unwrap());
        assert_eq!(save(&mut pending).0, 3 + online + 1);
        pending.add(rec.heartbeat(t + 330).unwrap());
        assert_eq!(save(&mut pending).0, 3);
    }
}

/// Killed with people online, then nightly.18 on the same file, then this version again: nightly.18 reads and records as ever, and what was open
/// ends where it was last seen, not where nightly.18 or the next start left off.
#[test]
fn an_earlier_version_between_two_runs_harms_nothing() {
    let mut both = Both::new(ME);
    let mut rec = LiveRecorder::default();
    for k in 0..=20 {
        both.look(rec.observe(ME, T + k * 60, &list(6, if k > 9 { &[2] } else { &[] }), true, true));
        both.save();
    }
    drop(rec);
    // Nightly.18: its own statements, and nothing it does not know.
    let mut rec = LiveRecorder::default();
    for k in 0..=10 {
        let look = rec.observe(ME, T + 5_000 + k * 60, &list(6, &[1]), true, true);
        let open: Vec<(i64, i64, i64)> = both.new.prepare("SELECT * FROM open_now").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
        both.new.execute_batch("CREATE TEMP TABLE aside AS SELECT * FROM open_now; DELETE FROM open_now;").unwrap();
        as_before(&mut both.new, vec![look.clone()]);
        both.new.execute_batch("INSERT INTO open_now SELECT * FROM aside; DROP TABLE aside;").unwrap();
        assert!(!open.is_empty());
        as_before(&mut both.old, vec![look]);
    }
    for n in 0..6 {
        both.same_for(&who(n), T + 6_000);
    }
    both.same_tables();
    // This version again.
    let mut rec = LiveRecorder::default();
    both.look(rec.observe(ME, T + 9_000, &list(6, &[0, 3]), true, false));
    both.save();
    for n in 0..6 {
        both.same_for(&who(n), T + 9_500);
    }
    both.pending.end_run();
    both.save();
    assert_eq!(rows(&both.new, SESSIONS), rows(&both.old, SESSIONS));
    assert_eq!(rows(&both.new, LAST), rows(&both.old, LAST));
}

/// A file that only nightly.18 opened is read as it is, and gets the table when it is opened for writing, with nothing of it changed.
#[test]
fn a_store_of_version_9_is_read_before_and_after_it_is_opened() {
    let mut both = Both::new(ME);
    let mut rec = LiveRecorder::default();
    let look = rec.observe(ME, T, &list(3, &[]), true, true);
    let next = rec.observe(ME, T + 60, &list(3, &[1]), true, true);
    both.new.execute_batch("DROP TABLE open_now; PRAGMA user_version = 9;").unwrap();
    // Written by version 9 (whose writer asks for no such table).
    for (id, s, e) in look.online.iter().chain(&next.online) {
        let u = user_idx(&both.new, id).unwrap();
        both.new.execute("INSERT INTO sessions VALUES (?1, 0, ?2, ?3) ON CONFLICT DO UPDATE SET end_at = excluded.end_at", params![u, s, e]).unwrap();
    }
    let before = rows(&both.new, SESSIONS);
    let path = both.dir.join("new.sqlite3");
    let read = |r: &mut Reader| (0..3).map(|n| r.raw(&who(n), T + 100).unwrap()).collect::<Vec<_>>();
    let mut kept = Reader::open(&path, ME).unwrap();
    let first = read(&mut kept);
    assert_eq!(first[0].friend_sessions, vec![Interval::new(T, T + 60)]);
    let mut conn = open(&path).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), VERSION);
    assert_eq!(rows(&conn, SESSIONS), before);
    assert_eq!(read(&mut kept), first, "a reader opened before goes on");
    // And finds what is open from then on.
    let mut rec = LiveRecorder::default();
    for at in [1_000, 1_060] {
        let mut pending = Pending::default();
        pending.add(rec.observe(ME, T + at, &list(3, &[]), true, true));
        apply_live(&mut conn, pending).unwrap();
    }
    assert_eq!(kept.raw(&who(0), T + 2_000).unwrap().friend_sessions, vec![Interval::new(T, T + 60), Interval::new(T + 1_000, T + 1_060)]);
}
