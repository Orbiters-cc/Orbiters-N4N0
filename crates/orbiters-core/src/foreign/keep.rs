//! Writes an import into the history. Every row carries its tool's number, and only that tool's rows are touched. A visit the tool brought before, of the same
//! instance at the same time, goes with all that belonged to it, and the one of this file takes its place, in one transaction: the last import counts,
//! longer or shorter. One whose end is not known never takes the place of one whose end is, and the same goes for each meeting in it. What the file does not
//! speak of stays, and a row that is there as it is now is not written again.
//!
//! **Others write into the history too**, and one of them waits only a second when the app quits. So nothing is read from the file or reckoned while the
//! history is held ([`Keep::flush`]); it is let go every [`HOLD`] for a [`REST`], between two visits or two times of a friend; and a visit half written goes back at
//! once when the import is to end.

use super::copy::Watch;
use super::tools::{Piece, Place, There, Video, Visit};
use super::No;
use crate::history_import::BATCH;
use crate::history_store::{self as hs, Source, OPEN, OWNER_KNOWN, WATCHED};
use crate::presence_history::{self as ph, Interval, MIN_SESSION_SECS};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

/// A visit longer than this is not looked for: none that long is ever written ([`super::tools`]).
const LONGEST: i64 = 7 * 86_400;
/// The longest the history is held at a stretch, but for one visit that takes longer by itself.
const HOLD: Duration = Duration::from_millis(400);
/// Then nobody holds it for this long: who waits looks every tenth of a second (SQLite's own pace), and would miss a shorter time for good.
const REST: Duration = Duration::from_millis(110);

/// A row, by what makes it one.
#[derive(Hash)]
enum Key<'a> {
    Stay(i64, &'a str),
    Met(&'a str, i64),
    Place(&'a str, i64, bool, &'a str),
    Video(i64, &'a str),
    Session(&'a str, i64),
}

impl Key<'_> {
    fn digest(&self) -> u64 {
        // One of fixed keys: the same row gives the same number.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

/// The rows a file brings, by their digests: of what is there, these are not taken away.
#[derive(Default)]
pub(super) struct Brings(HashSet<u64>);

impl Brings {
    fn there(&mut self, t: &There, place: &Place) {
        self.0.insert(Key::Place(&t.who, t.at, true, &place.location()).digest());
        if t.seconds.is_some_and(|s| s > 0) {
            self.0.insert(Key::Met(&t.who, t.at).digest());
        }
        if t.seconds.is_some_and(|s| s >= MIN_SESSION_SECS) {
            self.0.insert(Key::Session(&t.who, t.at).digest());
        }
    }

    pub(super) fn add(&mut self, piece: &Piece, account: &str) {
        match piece {
            Piece::Visit(v) => {
                v.people.iter().for_each(|t| self.there(t, &v.place));
                self.0.insert(Key::Stay(v.at, &v.place.world).digest());
                if v.seconds.is_some_and(|s| s >= MIN_SESSION_SECS) {
                    self.0.insert(Key::Session(account, v.at).digest());
                }
                self.0.extend(v.videos.iter().map(|p| Key::Video(p.at, &p.url).digest()));
            }
            Piece::With(t, place) => self.there(t, place),
            Piece::Seen { who, at, place } => drop(self.0.insert(Key::Place(who, *at, false, &place.location()).digest())),
            Piece::Played(p) => drop(self.0.insert(Key::Video(p.at, &p.url).digest())),
        }
    }

    fn has(&self, key: Key) -> bool {
        self.0.contains(&key.digest())
    }
}

/// A visit the tool brought before.
struct Old {
    at: i64,
    seconds: Option<i64>,
    instance: String,
    called: String,
}

/// Two times of the same thing: they overlap, or one of no length (or of none known) lies in the other, or they begin together.
fn meet(a: i64, a_secs: Option<i64>, b: i64, b_secs: Option<i64>) -> bool {
    a == b || (a < b + b_secs.unwrap_or(0) && b < a + a_secs.unwrap_or(0))
}

/// Another visit of the tool near one that goes.
struct Near {
    at: i64,
    end: i64,
    /// To the same instance.
    same: bool,
    called: String,
}

/// Why no more is written.
pub(super) enum Halt {
    /// It is to end.
    Ended(No),
    Store(rusqlite::Error),
}

impl From<No> for Halt {
    fn from(no: No) -> Halt {
        Halt::Ended(no)
    }
}

impl From<rusqlite::Error> for Halt {
    fn from(e: rusqlite::Error) -> Halt {
        Halt::Store(e)
    }
}

pub(super) struct Keep<'a> {
    conn: &'a Connection,
    watch: &'a Watch<'a>,
    tool: Source,
    src: i64,
    account: &'a str,
    brings: Brings,
    /// What this import wrote: of two rows of a file that are one here, the first counts.
    wrote: HashSet<u64>,
    /// Read and not written yet, and how many rows they are.
    waiting: Vec<Piece>,
    rows: usize,
    /// What is written since the last commit goes when this does.
    now: Option<(Transaction<'a>, Instant)>,
    /// How long it was held since the last rest.
    held: Duration,
    statements: Cell<usize>,
    users: HashMap<String, i64>,
    ids: HashMap<i64, String>,
    /// Who was with the account and when, by the place: as it was before this import.
    were: Option<HashMap<String, Vec<(i64, i64)>>>,
}

type Done = Result<(), Halt>;

impl<'a> Keep<'a> {
    pub(super) fn new(conn: &'a Connection, watch: &'a Watch<'a>, tool: Source, account: &'a str, brings: Brings) -> Self {
        Keep { conn, watch, tool, src: tool as i64, account, brings, wrote: HashSet::new(), waiting: Vec::new(), rows: 0, now: None, held: Duration::ZERO, statements: Cell::new(0), users: HashMap::new(), ids: HashMap::new(), were: None }
    }

    /// One visit, or another piece, to be written whole.
    pub(super) fn piece(&mut self, piece: Piece) -> Done {
        self.rows += if let Piece::Visit(v) = &piece { 1 + v.people.len() + v.videos.len() } else { 1 };
        self.waiting.push(piece);
        if self.rows < BATCH { Ok(()) } else { self.flush() }
    }

    /// Writes what waits. The history is not held before or after this.
    pub(super) fn flush(&mut self) -> Done {
        self.rows = 0;
        let pieces = std::mem::take(&mut self.waiting);
        if self.were.is_none() && pieces.iter().any(|p| matches!(p, Piece::Visit(_))) {
            self.were = Some(self.places()?);
        }
        for piece in &pieces {
            self.turn()?;
            match piece {
                Piece::Visit(v) => self.visit(v)?,
                Piece::With(t, place) => self.with(t, place)?,
                Piece::Seen { who, at, place } => self.place(who, *at, false, place)?,
                Piece::Played(v) => self.video(v, "")?,
            }
        }
        self.done()
    }

    /// Between two things that are each whole: whether to go on, and the others' turn when they have waited long enough.
    fn turn(&mut self) -> Done {
        self.watch.goes_on()?;
        if self.now.as_ref().is_some_and(|(_, since)| self.held + since.elapsed() >= HOLD) {
            self.done()?;
        }
        if self.now.is_none() {
            // The writer's lock first: never half way on another writer's commit.
            let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
            self.now = Some((tx, Instant::now()));
        }
        Ok(())
    }

    fn done(&mut self) -> Done {
        if let Some((tx, since)) = self.now.take() {
            tx.commit()?;
            self.held += since.elapsed();
        }
        if self.held >= HOLD {
            self.held = Duration::ZERO;
            std::thread::sleep(REST);
        }
        Ok(())
    }

    /// Who was with the account, as the history has it now.
    fn places(&self) -> Result<HashMap<String, Vec<(i64, i64)>>, Halt> {
        let mut were: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
        let mut q = self.conn.prepare("SELECT location, at, user_idx FROM places WHERE source = ?1 AND together = 1")?; // i18n: not shown (SQL)
        let mut rows = q.query([self.src])?;
        while let Some(r) = rows.next()? {
            were.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
        }
        were.values_mut().for_each(|w| w.sort_unstable());
        Ok(were)
    }

    fn user(&mut self, who: &str) -> Result<i64, Halt> {
        if let Some(u) = self.users.get(who) {
            return Ok(*u);
        }
        let u = hs::user_idx(self.conn, who)?;
        self.users.insert(who.into(), u);
        Ok(u)
    }

    fn run(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Done {
        // Also within one visit: half of it goes back when it is to end.
        self.statements.set(self.statements.get() + 1);
        if self.statements.get().is_multiple_of(256) {
            self.watch.goes_on()?;
        }
        self.conn.prepare_cached(sql)?.execute(args)?;
        Ok(())
    }

    fn visit(&mut self, v: &Visit) -> Done {
        if !self.wrote.insert(Key::Stay(v.at, &v.place.world).digest()) {
            return Ok(());
        }
        let mut before = self.before(v)?;
        // Those of the file's own that lie in one another both stay.
        before.retain(|o| o.at == v.at || !self.brings.has(Key::Stay(o.at, &v.place.world)));
        if v.seconds.is_none() && before.iter().any(|o| o.seconds.is_some()) {
            return Ok(());
        }
        let people = self.ends_known(v, &before)?;
        for o in &before {
            self.forget(o, v, &before)?;
        }
        self.run(
            "INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (start_at, world, source) DO UPDATE SET seconds = excluded.seconds, name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END, instance = excluded.instance WHERE seconds <> excluded.seconds OR instance <> excluded.instance OR name <> CASE WHEN excluded.name = '' THEN name ELSE excluded.name END", // i18n: not shown (SQL)
            params![v.at, v.place.world, self.src, v.seconds.unwrap_or(-1), v.place.called, v.place.instance],
        )?;
        for t in people.iter() {
            if self.there(t, &v.place)? {
                if let Some(s) = t.seconds.filter(|s| *s >= MIN_SESSION_SECS) {
                    let u = self.user(&t.who)?;
                    self.session(u, t.at, t.at + s)?;
                }
            }
        }
        if let Some(s) = v.seconds.filter(|s| *s >= MIN_SESSION_SECS && !self.tool.keeps_friends()) {
            let me = self.user(self.account)?;
            self.session(me, v.at, v.at + s)?;
            self.observed(OWNER_KNOWN, v.at, v.at + s)?;
        }
        v.videos.iter().try_for_each(|p| self.video(p, &v.place.called))
    }

    /// The same visit, as the tool brought it before.
    fn before(&self, v: &Visit) -> Result<Vec<Old>, Halt> {
        let mut q = self.conn.prepare_cached("SELECT start_at, seconds, instance, name FROM stays WHERE start_at BETWEEN ?1 AND ?2 AND world = ?3 AND source = ?4 ORDER BY start_at")?; // i18n: not shown (SQL)
        let rows = q.query_map(params![v.at - LONGEST, v.at + v.seconds.unwrap_or(0), v.place.world, self.src], |r| {
            Ok(Old { at: r.get(0)?, seconds: Some(r.get(1)?).filter(|s| *s >= 0), instance: r.get(2)?, called: r.get(3)? })
        })?;
        let same = |o: &Old| meet(v.at, v.seconds, o.at, o.seconds) && (o.at == v.at || o.instance.is_empty() || v.place.instance.is_empty() || o.instance == v.place.instance);
        Ok(rows.filter(|o| o.as_ref().map_or(true, same)).collect::<Result<_, _>>()?)
    }

    /// The people of a visit that takes the place of others: who has no known end in it keeps the one that is known from before, as far as this visit
    /// goes and until they came again.
    fn ends_known<'v>(&mut self, v: &'v Visit, before: &[Old]) -> Result<Cow<'v, [There]>, Halt> {
        let Some(end) = v.seconds.map(|s| v.at + s) else { return Ok(Cow::Borrowed(&v.people)) };
        if before.iter().all(|o| o.seconds.is_none()) || v.people.iter().all(|t| t.seconds.is_some()) {
            return Ok(Cow::Borrowed(&v.people));
        }
        let mut comings: HashMap<&str, Vec<i64>> = HashMap::new();
        v.people.iter().for_each(|t| comings.entry(&t.who).or_default().push(t.at));
        comings.values_mut().for_each(|c| c.sort_unstable());
        let mut people = v.people.clone();
        for (i, t) in v.people.iter().enumerate().filter(|(_, t)| t.seconds.is_none()) {
            let comings = &comings[t.who.as_str()];
            let until = comings.get(comings.partition_point(|at| *at <= t.at)).map_or(end, |next| end.min(*next));
            let user = self.user(&t.who)?;
            for o in before {
                let known: Vec<(i64, i64)> = {
                    let mut q = self.conn.prepare_cached("SELECT start_at, seconds FROM met m WHERE user_idx = ?1 AND source = ?2 AND start_at BETWEEN ?3 AND ?4 AND EXISTS (SELECT 1 FROM places p WHERE p.user_idx = m.user_idx AND p.at = m.start_at AND p.together = 1 AND p.source = m.source AND p.location = ?5) ORDER BY start_at")?; // i18n: not shown (SQL)
                    let location = Place { world: v.place.world.clone(), instance: o.instance.clone(), called: String::new() }.location();
                    let rows = q.query_map(params![user, self.src, o.at, o.at + o.seconds.unwrap_or(0), location], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    rows.collect::<Result<_, _>>()?
                };
                for (at, secs) in known.into_iter().filter(|(at, secs)| *at < until && at + secs > t.at) {
                    let from = at.max(t.at);
                    let there = There { at: from, seconds: Some((at + secs).min(until) - from), ..t.clone() };
                    self.brings.there(&there, &v.place);
                    if from == t.at { people[i] = there } else { people.push(there) }
                }
            }
        }
        Ok(Cow::Owned(people))
    }

    /// The other visits of the tool around `o`, which stay.
    fn near(&self, o: &Old, end: i64, v: &Visit, before: &[Old]) -> Result<Vec<Near>, Halt> {
        let mut q = self.conn.prepare_cached("SELECT start_at, seconds, world, instance, name FROM stays WHERE start_at BETWEEN ?1 AND ?2 AND source = ?3")?; // i18n: not shown (SQL)
        let mut rows = q.query(params![o.at - LONGEST, end, self.src])?;
        let mut near = Vec::new();
        while let Some(r) = rows.next()? {
            let (at, seconds, world, instance): (i64, i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let here = world == v.place.world;
            if !(here && (at == v.at || before.iter().any(|b| b.at == at))) {
                near.push(Near { at, end: at + seconds.max(0), same: here && instance == o.instance, called: r.get(4)? });
            }
        }
        Ok(near)
    }

    /// Takes away what belonged to a visit the tool brought before, except what the file brings too and what lies in another visit that stays: where one
    /// ends as the next begins, that moment is the next one's.
    fn forget(&mut self, o: &Old, v: &Visit, before: &[Old]) -> Done {
        let world = &v.place.world;
        // Times are cut off to the second, each by itself.
        let end = o.at + o.seconds.unwrap_or(0) + 1;
        let near = self.near(o, end, v, before)?;
        let is_of = |n: &Near, at: i64| n.at <= at && (at < n.end || (n.at > o.at && at <= n.end + 1));
        let location = Place { world: world.clone(), instance: o.instance.clone(), called: String::new() }.location();
        let there = self.were.as_ref().and_then(|w| w.get(&location)).map(|w| {
            let (from, to) = (w.partition_point(|(at, _)| *at < o.at), w.partition_point(|(at, _)| *at <= end));
            w[from..to].to_vec()
        });
        for (at, u) in there.unwrap_or_default() {
            if near.iter().any(|n| n.same && is_of(n, at)) {
                continue;
            }
            let who = match self.ids.get(&u) {
                Some(who) => who.clone(),
                None => {
                    let who: String = self.conn.query_row("SELECT vrc_id FROM users WHERE id = ?1", [u], |r| r.get(0))?; // i18n: not shown (SQL)
                    self.ids.insert(u, who.clone());
                    who
                }
            };
            if !self.brings.has(Key::Place(&who, at, true, &location)) {
                self.run("DELETE FROM places WHERE user_idx = ?1 AND at = ?2 AND together = 1 AND location = ?3 AND source = ?4", params![u, at, location, self.src])?; // i18n: not shown (SQL)
            }
            // A meeting does not say where: one at the same second somewhere else is not this visit's.
            let elsewhere: bool = self.conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM places WHERE user_idx = ?1 AND at = ?2 AND together = 1 AND location <> ?3 AND source = ?4)")?.query_row(params![u, at, location, self.src], |r| r.get(0))?; // i18n: not shown (SQL)
            if elsewhere {
                continue;
            }
            if !self.brings.has(Key::Met(&who, at)) {
                self.run("DELETE FROM met WHERE user_idx = ?1 AND start_at = ?2 AND source = ?3", params![u, at, self.src])?; // i18n: not shown (SQL)
            }
            if !self.tool.keeps_friends() && !self.brings.has(Key::Session(&who, at)) {
                self.no_session(u, at)?;
            }
        }
        // A video has its world's name only, which another world may have too.
        let videos: Vec<(i64, String)> = {
            let mut q = self.conn.prepare_cached("SELECT at, url FROM watched WHERE at BETWEEN ?1 AND ?2 AND source = ?3 AND world = ?4")?; // i18n: not shown (SQL)
            let rows = q.query_map(params![o.at, end, self.src, o.called], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (at, url) in videos {
            if !self.brings.has(Key::Video(at, &url)) && !near.iter().any(|n| n.called == o.called && is_of(n, at)) {
                self.run("DELETE FROM watched WHERE at = ?1 AND url = ?2 AND source = ?3", params![at, url, self.src])?; // i18n: not shown (SQL)
            }
        }
        if !self.tool.keeps_friends() && !self.brings.has(Key::Session(self.account, o.at)) && !near.iter().any(|n| n.at == o.at) {
            let me = self.user(self.account)?;
            self.no_session(me, o.at)?;
            self.run("DELETE FROM observed WHERE source = ?1 AND kind = ?2 AND start_at = ?3", params![self.src, OWNER_KNOWN, o.at])?; // i18n: not shown (SQL)
        }
        if o.at != v.at {
            self.run("DELETE FROM stays WHERE start_at = ?1 AND world = ?2 AND source = ?3", params![o.at, world, self.src])?; // i18n: not shown (SQL)
        }
        Ok(())
    }

    /// Somebody was with the account: whether this is written now, not of an earlier row of the file.
    fn there(&mut self, t: &There, place: &Place) -> Result<bool, Halt> {
        self.place(&t.who, t.at, true, place)?;
        let Some(s) = t.seconds.filter(|s| *s > 0) else { return Ok(false) };
        if !self.wrote.insert(Key::Met(&t.who, t.at).digest()) {
            return Ok(false);
        }
        let u = self.user(&t.who)?;
        self.run(
            "INSERT INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (user_idx, start_at, source) DO UPDATE SET seconds = excluded.seconds, name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END WHERE seconds <> excluded.seconds OR name <> CASE WHEN excluded.name = '' THEN name ELSE excluded.name END", // i18n: not shown (SQL)
            params![u, t.at, self.src, s, t.called],
        )?;
        Ok(true)
    }

    /// Time with somebody of a tool that writes no visit with it: what it brought before of the same time goes.
    fn with(&mut self, t: &There, place: &Place) -> Done {
        let u = self.user(&t.who)?;
        let mut before: Vec<(i64, i64)> = {
            let mut q = self.conn.prepare_cached("SELECT start_at, seconds FROM met WHERE user_idx = ?1 AND start_at BETWEEN ?2 AND ?3 AND source = ?4")?; // i18n: not shown (SQL)
            let rows = q.query_map(params![u, t.at - LONGEST, t.at + t.seconds.unwrap_or(0), self.src], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        before.retain(|(at, s)| meet(t.at, t.seconds, *at, Some(*s)) && (*at == t.at || !self.brings.has(Key::Met(&t.who, *at))));
        if t.seconds.is_none() && !before.is_empty() {
            return Ok(());
        }
        for (at, _) in before {
            if !self.brings.has(Key::Met(&t.who, at)) {
                self.run("DELETE FROM met WHERE user_idx = ?1 AND start_at = ?2 AND source = ?3", params![u, at, self.src])?; // i18n: not shown (SQL)
            }
            if at != t.at {
                self.run("DELETE FROM places WHERE user_idx = ?1 AND at = ?2 AND together = 1 AND source = ?3", params![u, at, self.src])?; // i18n: not shown (SQL)
            }
        }
        self.there(t, place).map(drop)
    }

    fn place(&mut self, who: &str, at: i64, together: bool, place: &Place) -> Done {
        if place.world.is_empty() {
            return Ok(());
        }
        let u = self.user(who)?;
        self.run(
            "INSERT INTO places (user_idx, at, together, location, source, world_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (user_idx, at, together, location, source) DO UPDATE SET world_name = excluded.world_name WHERE excluded.world_name <> '' AND world_name <> excluded.world_name", // i18n: not shown (SQL)
            params![u, at, together, place.location(), self.src, place.called],
        )
    }

    fn video(&mut self, v: &Video, world: &str) -> Done {
        if !self.wrote.insert(Key::Video(v.at, &v.url).digest()) {
            return Ok(());
        }
        self.run(
            "INSERT INTO watched (at, url, source, title, world) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (at, url, source) DO UPDATE SET title = excluded.title, world = excluded.world WHERE title <> excluded.title OR world <> excluded.world", // i18n: not shown (SQL)
            params![v.at, v.url, self.src, v.title, world],
        )
    }

    fn session(&mut self, user: i64, from: i64, to: i64) -> Done {
        self.run("INSERT INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = excluded.end_at WHERE end_at <> excluded.end_at", params![user, self.src, from, to]) // i18n: not shown (SQL)
    }

    fn no_session(&mut self, user: i64, at: i64) -> Done {
        self.run("DELETE FROM sessions WHERE user_idx = ?1 AND source = ?2 AND start_at = ?3", params![user, self.src, at]) // i18n: not shown (SQL)
    }

    fn observed(&mut self, kind: i64, from: i64, to: i64) -> Done {
        self.run("INSERT INTO observed (source, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (source, kind, start_at) DO UPDATE SET end_at = excluded.end_at WHERE end_at <> excluded.end_at", params![self.src, kind, from, to]) // i18n: not shown (SQL)
    }

    /// The friends' presence of a tool that keeps their feed.
    pub(super) fn presence(&mut self, p: &ph::ExternalAll) -> Done {
        self.turn()?;
        self.ran(WATCHED, &p.uptime)?;
        self.ran(OWNER_KNOWN, &p.owner_observed)?;
        let me = self.user(self.account)?;
        self.online(me, &p.owner_sessions, &[])?;
        for person in &p.people {
            self.turn()?;
            let u = self.user(&person.user_id)?;
            self.online(u, &person.online, &person.unknown)?;
            // Silence of its own is corrected where this file has something to say. (All of these are in order and apart from one another.)
            let ran = |at: i64| p.uptime[..p.uptime.partition_point(|t| t.start <= at)].last().is_some_and(|t| at <= t.end);
            let old = self.stretches("SELECT start_at, end_at FROM unknown WHERE user_idx = ?1 AND source = ?2", u)?; // i18n: not shown (SQL)
            for o in old.iter().filter(|o| ran(o.start) && person.unknown.binary_search_by_key(&o.start, |n| n.start).is_err()) {
                self.turn()?;
                self.run("DELETE FROM unknown WHERE user_idx = ?1 AND source = ?2 AND start_at = ?3", params![u, self.src, o.start])?; // i18n: not shown (SQL)
            }
            // Nor does it take the place of what is known.
            let known = self.stretches("SELECT start_at, end_at FROM sessions WHERE user_idx = ?1 AND source = ?2 ORDER BY start_at", u)?; // i18n: not shown (SQL)
            let in_known = |at: i64| known[..known.partition_point(|k| k.start <= at)].last().is_some_and(|k| at < k.end);
            for n in person.unknown.iter().filter(|n| !in_known(n.start)) {
                self.turn()?;
                self.run("INSERT INTO unknown (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = excluded.end_at WHERE end_at <> excluded.end_at", params![u, self.src, n.start, n.end])?; // i18n: not shown (SQL)
            }
            if let Some(first) = person.first_seen {
                let old = self.stretches("SELECT start_at, end_at FROM members WHERE user_idx = ?1 AND source = ?2", u)?; // i18n: not shown (SQL)
                let first = old.iter().map(|o| o.start).min().map_or(first, |o| o.min(first));
                self.run("DELETE FROM members WHERE user_idx = ?1 AND source = ?2 AND start_at <> ?3", params![u, self.src, first])?; // i18n: not shown (SQL)
                self.run("INSERT OR IGNORE INTO members (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, self.src, first, OPEN])?; // i18n: not shown (SQL)
            }
        }
        self.done()
    }

    fn stretches(&self, sql: &str, subject: i64) -> Result<Vec<Interval>, Halt> {
        let mut q = self.conn.prepare_cached(sql)?;
        let rows = q.query_map([subject, self.src], |r| Ok(Interval::new(r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The tool ran then: as far as any of its files say.
    fn ran(&mut self, kind: i64, new: &[Interval]) -> Done {
        let old = self.stretches("SELECT start_at, end_at FROM observed WHERE kind = ?1 AND source = ?2", kind)?; // i18n: not shown (SQL)
        let all = ph::merge_intervals(old.iter().chain(new).copied().collect(), 0);
        // What is new first: were it to end between the two, nothing that is known is lost.
        for a in &all {
            self.turn()?;
            self.observed(kind, a.start, a.end)?;
        }
        for o in old.iter().filter(|o| all.binary_search_by_key(&o.start, |a| a.start).is_err()) {
            self.turn()?;
            self.run("DELETE FROM observed WHERE source = ?1 AND kind = ?2 AND start_at = ?3", params![self.src, kind, o.start])?; // i18n: not shown (SQL)
        }
        Ok(())
    }

    /// Somebody's times online: each takes the place of what the tool brought before of the same time. One whose end was not seen (what comes after it
    /// is not known) does not take that of a longer one.
    fn online(&mut self, user: i64, new: &[Interval], unknown: &[Interval]) -> Done {
        let old = self.stretches("SELECT start_at, end_at FROM sessions WHERE user_idx = ?1 AND source = ?2 ORDER BY start_at", user)?; // i18n: not shown (SQL)
        // The last end of all up to each, to look back no further than one reaches.
        let ends: Vec<i64> = old
            .iter()
            .scan(i64::MIN, |last, o| {
                *last = o.end.max(*last);
                Some(*last)
            })
            .collect();
        let starts: HashSet<i64> = new.iter().map(|n| n.start).collect();
        for n in new {
            self.turn()?;
            let to = old.partition_point(|o| o.start < n.end);
            let same = (0..to).rev().take_while(|&i| ends[i] > n.start || old[i].start >= n.start).map(|i| old[i]);
            let same: Vec<Interval> = same.filter(|o| o.start == n.start || (o.end > n.start && !starts.contains(&o.start))).collect();
            let open = unknown.binary_search_by_key(&n.end, |u| u.start).is_ok();
            if open && same.iter().any(|o| o.end > n.end) {
                continue;
            }
            for o in same.iter().filter(|o| o.start != n.start) {
                self.no_session(user, o.start)?;
            }
            self.session(user, n.start, n.end)?;
        }
        Ok(())
    }
}
