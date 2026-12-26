//! Reads each tool's tables into the pieces an import is made of, one after the other: nothing of the file is held whole. Every piece is checked, and
//! says whether the file itself tells that it is the account's.

use super::copy::Watch;
use super::file::{address, name, number, placed, spans, text, written, Db, Raw, RawPerson, RawVideo, Span, Time, Wall};
use super::No;
use crate::history_store::Source;
use crate::other_tools::parse;
use crate::presence_history::{self as ph, Interval, PresenceEvent};
use crate::vrchat_accounts as va;
use rusqlite::types::ValueRef;
use rusqlite::Row;
use std::cell::RefCell;
use std::collections::HashMap;

/// Who came to a place and was not seen leaving yet: by the place, then who, from when and by what name.
type Came = HashMap<String, HashMap<String, (i64, String)>>;

/// How many entries are taken from one file, and how much text in them.
const MOST_ROWS: u64 = 3_000_000;
const MOST_TEXT: u64 = 256 << 20;
/// How many comings one visit may have: they are held at once.
/// They are written at once too, while others who write into the history wait. The same goes for its videos.
pub(super) const MOST_PEOPLE: usize = 20_000;
/// What a clock that was wrong may be ahead of this one.
const AHEAD: i64 = 5 * 60_000;
/// VRChat's first day (2014-01-16), before which nothing was recorded.
const FIRST_DAY: i64 = 1_389_830_400_000;
const DAY: i64 = 86_400_000;
/// A visit or a time together longer than this is a mistake of its recorder: its length is not known.
const TOO_LONG: i64 = 7 * DAY;

/// A world and an instance of it, with the world's name when the file has one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Place {
    pub world: String,
    pub instance: String,
    pub called: String,
}

impl Place {
    fn of(location: &str, called: &str) -> Option<Place> {
        let (world, location) = placed(location)?;
        let instance = location.strip_prefix(&world).and_then(|r| r.strip_prefix(':')).unwrap_or_default().to_string();
        Some(Place { world, instance, called: name(called) })
    }

    /// As VRChat writes it.
    pub(super) fn location(&self) -> String {
        if self.instance.is_empty() { self.world.clone() } else { format!("{}:{}", self.world, self.instance) }
    }
}

/// Somebody who was where the account was, from when (Unix seconds) and how long when that is known.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct There {
    pub who: String,
    pub called: String,
    pub at: i64,
    pub seconds: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Video {
    pub at: i64,
    pub url: String,
    pub title: String,
}

/// A visit of the account, with all that belongs to it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Visit {
    pub at: i64,
    pub seconds: Option<i64>,
    pub place: Place,
    pub people: Vec<There>,
    pub videos: Vec<Video>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Visit(Visit),
    /// Time with somebody, of a tool that does not write the visit it was in.
    With(There, Place),
    /// A friend was seen somewhere.
    Seen { who: String, at: i64, place: Place },
    /// A video of no visit.
    Played(Video),
}

/// What was counted on the way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tally {
    rows: u64,
    letters: u64,
    /// Meetings left out because the tool wrote a name and no id.
    pub nameless: u64,
    /// Visits of other accounts, or other accounts it was made for.
    pub others: u64,
}

/// The friends' feed of the tools that keep one, for the presence.
#[derive(Default)]
struct Feed {
    /// Times of all its rows: its tool ran then.
    rows_at: Vec<i64>,
    events: HashMap<String, Vec<PresenceEvent>>,
    last_seen: HashMap<String, i64>,
    /// Times spent with the account.
    met: Vec<(String, Interval)>,
    own: Vec<Interval>,
}

/// What a friend's row says.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Online,
    Offline,
    Moved,
    /// Something else: they were seen, and the tool ran.
    Else,
}

/// What a read of a copy is for.
#[derive(Clone, Copy)]
pub(super) struct For<'a> {
    pub account: &'a str,
    /// Unix seconds.
    pub now: i64,
    /// This computer's distance from UTC in seconds at a time of UTC (`presence_history::local_offsets`).
    pub offset: &'a dyn Fn(i64) -> i32,
}

/// Takes a piece, and whether the file says that it is the account's.
pub(super) type Take<'a> = dyn FnMut(bool, Piece) -> Result<(), No> + 'a;

/// Goes through the whole file. The friends' presence comes at the end, of a tool that keeps their feed; the file does not say whose that is when nothing
/// else in it does.
pub(super) fn read(db: &Db, tool: Source, of: For, watch: &Watch, take: &mut Take) -> Result<(Tally, Option<ph::ExternalAll>), No> {
    let mut r = Read { db, account: of.account, now: of.now * 1000, watch, wall: Wall { offset: of.offset, last: None }, tally: Tally::default(), feed: Feed::default(), take };
    match tool {
        Source::Vrcm => r.vrcm(),
        Source::Vrcaa => r.vrcaa(),
        Source::ActivityTools => r.activity_tools(),
        Source::Timeline => r.timeline(),
        Source::Albums => r.albums(),
        Source::PhotoN => r.photon(),
        _ => Err(No::Unknown),
    }?;
    r.goes_on()?;
    let Feed { rows_at, events, last_seen, met, own } = r.feed;
    let tally = r.tally;
    let has = tool.keeps_friends() && !(rows_at.is_empty() && met.is_empty() && own.is_empty());
    // As of a second after its last row: the same file gives the same whenever it is read, and who was online then is known to have no end in it.
    let until = rows_at.iter().copied().chain(met.iter().map(|(_, i)| i.end)).chain(own.iter().map(|i| i.end)).max().map_or(0, |last| last + 1).min(of.now);
    if !has {
        return Ok((tally, None));
    }
    // Many people over many times the tool ran make far more than the file has rows.
    let (mut made, mut ended) = (0, Ok(()));
    let friends = ph::derive_feed(rows_at, events, &last_seen, met, own, until, &mut |more| {
        made += more as u64;
        ended = if made > MOST_ROWS { Err(No::TooMuch) } else { watch.goes_on() };
        ended.is_ok()
    });
    ended?;
    Ok((tally, friends))
}

struct Read<'a, 'b> {
    db: &'a Db,
    account: &'a str,
    now: i64,
    watch: &'a Watch<'a>,
    wall: Wall<'a>,
    tally: Tally,
    feed: Feed,
    take: &'a mut Take<'b>,
}

/// The first of the rows that share a number, where they have one: a file may lack the constraint its tool gives it.
fn once(db: &Db, table: &str, id: &str) -> String {
    if db.has(table, &[id]) { format!("rowid IN (SELECT min(rowid) FROM {table} GROUP BY coalesce({id}, -rowid))") } else { "1".into() } // i18n: not shown (SQL)
}

/// The number of a row that has one: nothing else is taken for it.
fn key(r: &Row, i: usize) -> Option<i64> {
    match r.get_ref(i) {
        Ok(ValueRef::Integer(n)) => Some(n),
        _ => None,
    }
}

/// Whose visits the people in them say they are: told from every row that has an id, whatever else of it or of its visit can be read. One where people are
/// known and the account is not among them is another account's.
#[derive(Default)]
struct Whose {
    /// The visit under way, and whether the account is in it. (Rows of one visit come one after the other.)
    of: Option<(Option<i64>, bool)>,
    others: u64,
}

impl Whose {
    fn saw(&mut self, visit: Option<i64>, me: bool) {
        match &mut self.of {
            Some((of, here)) if *of == visit => *here |= me,
            _ => {
                self.ended();
                self.of = Some((visit, me));
            }
        }
    }

    fn ended(&mut self) {
        self.others += u64::from(self.of.take().is_some_and(|(_, here)| !here));
    }
}

/// The rows of one table, by the visit they belong to, one after the other.
struct Belonging<'s, T, F> {
    rows: rusqlite::Rows<'s>,
    next: Option<(Option<i64>, T)>,
    row: F,
}

impl<'s, T, F: FnMut(&Row) -> Option<T>> Belonging<'s, T, F> {
    fn new(rows: rusqlite::Rows<'s>, row: F) -> Result<Self, No> {
        let mut b = Belonging { rows, next: None, row };
        b.go_on()?;
        Ok(b)
    }

    fn go_on(&mut self) -> Result<(), No> {
        self.next = None;
        while let Some(r) = self.rows.next()? {
            if let Some(row) = (self.row)(r) {
                self.next = Some((key(r, 0), row));
                break;
            }
        }
        Ok(())
    }

    /// The next row of the visit `id` (none: of no visit); rows of visits before it, that the file does not have, are passed over.
    fn of(&mut self, id: Option<i64>) -> Result<Option<T>, No> {
        while self.next.as_ref().is_some_and(|(of, _)| *of < id) {
            self.go_on()?;
        }
        if self.next.as_ref().is_none_or(|(of, _)| *of != id) {
            return Ok(None);
        }
        let row = self.next.take();
        self.go_on()?;
        Ok(row.map(|r| r.1))
    }
}

/// Puts it into the visit under way when it was there: no longer than the visit. Else it is given back.
fn put(visit: &mut Option<Visit>, place: &Place, t: There) -> Result<Option<There>, No> {
    let Some((v, end)) = visit.as_mut().and_then(|v| v.seconds.map(|s| v.at + s).map(|end| (v, end))) else { return Ok(Some(t)) };
    let left = t.seconds.map_or(t.at, |s| t.at + s);
    if (&v.place.world, &v.place.instance) != (&place.world, &place.instance) || t.at > end || left < v.at {
        return Ok(Some(t));
    }
    if v.people.len() >= MOST_PEOPLE {
        return Err(No::TooMuch);
    }
    let at = t.at.max(v.at);
    v.people.push(There { at, seconds: t.seconds.map(|_| left.min(end) - at), ..t });
    Ok(None)
}

/// A row of somebody in a visit.
enum Someone {
    Came(RawPerson),
    /// With an id, and no time that can be read: it still says whose visit it is, or is not.
    Sometime(String),
}

impl Someone {
    fn of(id: String, called: &str, at: Option<Time>, till: Option<Time>) -> Option<Someone> {
        let who = known(id);
        match at {
            Some(at) => Some(Someone::Came(RawPerson { who, called: name(called), at, till })),
            None => Some(who).filter(|who| !who.is_empty()).map(Someone::Sometime),
        }
    }
}

impl Read<'_, '_> {
    /// Whether there is time and room for more: every loop asks.
    fn goes_on(&self) -> Result<(), No> {
        if self.tally.rows.is_multiple_of(256) {
            self.watch.goes_on()?;
        }
        if self.tally.rows > MOST_ROWS || self.tally.letters > MOST_TEXT { Err(No::TooMuch) } else { Ok(()) }
    }

    /// One more row read or made, with this much text.
    fn counts(&mut self, letters: usize) -> Result<(), No> {
        self.tally.rows += 1;
        self.tally.letters += letters as u64;
        self.goes_on()
    }

    /// Goes through the rows of `sql`; one that cannot be read says the file is damaged.
    fn each(&mut self, sql: &str, args: &[&dyn rusqlite::ToSql], mut f: impl FnMut(&mut Self, &Row) -> Result<(), No>) -> Result<(), No> {
        let db = self.db;
        let mut q = db.db.prepare(sql).map_err(|_| No::Unknown)?;
        let mut rows = q.query(args)?;
        while let Some(r) = rows.next()? {
            self.counts(0)?;
            f(self, r)?;
        }
        Ok(())
    }

    fn time(&self, ms: i64) -> bool {
        (FIRST_DAY..=self.now + AHEAD).contains(&ms)
    }

    /// Whether a row about this person can be used. Somebody with a name and no id is counted.
    fn person(&mut self, id: &str, called: &str) -> bool {
        if va::is_user_id(id) {
            return id != self.account;
        }
        self.tally.nameless += u64::from(!called.trim().is_empty());
        false
    }

    /// Something of a friend; `ms`: how long they had been online, of a tool that says it.
    fn friend(&mut self, said: Said, at: i64, who: &str, called: &str, place: Option<Place>, ms: i64, sure: bool) -> Result<(), No> {
        if !self.time(at) || !self.person(who, called) {
            return Ok(());
        }
        let at = at.div_euclid(1000);
        self.feed.rows_at.push(at);
        if matches!(said, Said::Online | Said::Offline) {
            let online = said == Said::Online;
            let duration_secs = (!online && (1..=TOO_LONG).contains(&ms)).then_some(ms / 1000);
            self.feed.events.entry(who.into()).or_default().push(PresenceEvent { at, online, duration_secs });
        }
        match self.feed.last_seen.get_mut(who) {
            Some(last) => *last = at.max(*last),
            None => drop(self.feed.last_seen.insert(who.into(), at)),
        }
        match place.filter(|p| said == Said::Moved && !p.instance.is_empty()) {
            Some(place) => (self.take)(sure, Piece::Seen { who: who.into(), at, place }),
            None => Ok(()),
        }
    }

    /// Someone with the account from `from`, `ms` long when that is known: in the visit under way, or by itself.
    #[allow(clippy::too_many_arguments)]
    fn together(&mut self, visit: &mut Option<Visit>, place: Place, who: &str, called: &str, from: i64, ms: Option<i64>, sure: bool) -> Result<(), No> {
        if !self.time(from) || !self.person(who, called) {
            return Ok(());
        }
        let ms = ms.filter(|ms| (0..=TOO_LONG).contains(ms) && self.time(from + ms));
        let there = There { who: who.into(), called: name(called), at: from.div_euclid(1000), seconds: ms.map(|ms| ms / 1000) };
        if let Some(s) = there.seconds {
            let i = Interval::new(there.at, there.at + s);
            self.feed.met.push((there.who.clone(), i));
            self.feed.own.push(i);
        }
        match put(visit, &place, there)? {
            Some(there) => (self.take)(sure, Piece::With(there, place)),
            None => Ok(()),
        }
    }

    /// A visit of the file, with who was in it: gives the account's part of it.
    fn visit(&mut self, raw: Raw) -> Result<(), No> {
        let placed = self.wall.visit(&raw);
        let Some(place) = Place::of(&raw.location, &raw.world) else { return Ok(()) };
        if !self.time(placed.at) {
            return Ok(());
        }
        // An end before somebody came is none: a tool that finds a visit left open by a crash closes it where it began.
        let came = placed.people.iter().map(|p| p.0).chain(placed.videos.iter().copied()).max();
        let till = placed.till.filter(|t| *t >= placed.at && came.is_none_or(|c| c <= *t));
        let own: Vec<(i64, Option<i64>)> = raw.people.iter().zip(&placed.people).filter(|(r, p)| r.who == self.account && self.time(p.0)).map(|(_, p)| *p).collect();
        let known = !raw.sometime.is_empty() || raw.people.iter().any(|p| !p.who.is_empty());
        if own.is_empty() && known {
            // Another's, or theirs at a time that cannot be read.
            return Ok(());
        }
        self.tally.nameless += raw.people.iter().filter(|p| p.who.is_empty() && !p.called.is_empty()).count() as u64;
        // Nobody in it is known by id: the whole visit is whose the file is.
        let account = self.account;
        let there = if known { spans(placed.at, till, &own) } else { vec![Span { from: placed.at, to: till }] };
        for s in there {
            let to = s.to.filter(|t| t - s.from <= TOO_LONG && self.time(*t));
            let last = to.unwrap_or(s.from);
            let mut visit = Visit { at: s.from.div_euclid(1000), seconds: to.map(|t| (t - s.from) / 1000), place: place.clone(), people: Vec::new(), videos: Vec::new() };
            self.counts(place.called.len())?;
            for (p, (at, left)) in raw.people.iter().zip(&placed.people).filter(|(p, _)| known && p.who != account) {
                self.counts(p.called.len())?;
                let left = left.filter(|t| t >= at);
                // Gone when it came, or came when it was gone.
                let before = left.is_some_and(|t| t < s.from || (t == s.from && *at < s.from));
                let after = *at > last || (*at == last && *at > s.from);
                if p.who.is_empty() || !self.time(*at) || before || after {
                    continue;
                }
                let from = (*at).max(s.from);
                let seconds = left.zip(to).map(|(left, to)| (left.min(to) - from).max(0) / 1000);
                visit.people.push(There { who: p.who.clone(), called: p.called.clone(), at: from.div_euclid(1000), seconds });
            }
            for (v, at) in raw.videos.iter().zip(&placed.videos) {
                self.counts(v.url.len() + v.title.len())?;
                if self.time(*at) && *at >= s.from && (*at <= last || (!known && to.is_none())) {
                    visit.videos.push(Video { at: at.div_euclid(1000), url: v.url.clone(), title: v.title.clone() });
                }
            }
            (self.take)(known, Piece::Visit(visit))?;
        }
        Ok(())
    }

    /// Visits with a number, the people of each and the videos: three tables gone through side by side.
    fn numbered(&mut self, visits: &str, people: &str, videos: Option<&str>, mut row: impl FnMut(&Row) -> Option<Raw>, person: fn(&Row) -> Option<Someone>) -> Result<(), No> {
        let db = self.db;
        let ask = |sql: &str| db.db.prepare(sql).map_err(|_| No::Unknown);
        let (mut a, mut b, mut c) = (ask(visits)?, ask(people)?, ask(videos.unwrap_or("SELECT 0 WHERE 0"))?); // i18n: not shown (SQL)
        let whose = RefCell::new(Whose::default());
        let account = self.account;
        let mut people = Belonging::new(b.query([])?, |r: &Row| {
            let p = person(r);
            match &p {
                Some(Someone::Came(RawPerson { who, .. }) | Someone::Sometime(who)) if !who.is_empty() => whose.borrow_mut().saw(key(r, 0), who == account),
                _ => {}
            }
            p
        })?;
        let mut videos = Belonging::new(c.query([])?, |r: &Row| {
            let url = text(r, 2).trim().to_string();
            Some(RawVideo { at: Time::of(&text(r, 1))?, title: name(&text(r, 3)), url: Some(url).filter(|u| address(u))? })
        })?;
        // Of no visit: by the order among themselves.
        while let Some(v) = videos.of(None)? {
            self.counts(v.url.len() + v.title.len())?;
            let at = self.wall.placed(v.at);
            if self.time(at) {
                (self.take)(false, Piece::Played(Video { at: at.div_euclid(1000), url: v.url, title: v.title }))?;
            }
        }
        self.wall.last = None;
        while people.of(None)?.is_some() {
            self.counts(0)?;
        }
        let mut visits = a.query([])?;
        while let Some(r) = visits.next()? {
            self.counts(0)?;
            let (Some(id), Some(mut raw)) = (key(r, 0), row(r)) else { continue };
            while let Some(p) = people.of(Some(id))? {
                match p {
                    Someone::Came(p) => {
                        self.counts(p.called.len())?;
                        raw.people.push(p);
                    }
                    Someone::Sometime(who) => {
                        self.counts(who.len())?;
                        raw.sometime.push(who);
                    }
                }
                if raw.people.len() + raw.sometime.len() > MOST_PEOPLE {
                    return Err(No::TooMuch);
                }
            }
            while let Some(v) = videos.of(Some(id))? {
                self.counts(v.url.len() + v.title.len())?;
                raw.videos.push(v);
                if raw.videos.len() > MOST_PEOPLE {
                    return Err(No::TooMuch);
                }
            }
            self.visit(raw)?;
        }
        // Those of visits that are not there say whose the file is too.
        while people.next.is_some() {
            self.counts(0)?;
            people.go_on()?;
        }
        let mut whose = whose.borrow_mut();
        whose.ended();
        self.tally.others += whose.others;
        Ok(())
    }

    /// VRCM: the file it exports (VRCX's tables with its own `vrcm_statistics`), or its own database on a computer.
    fn vrcm(&mut self) -> Result<(), No> {
        if self.db.has("vrcm_statistics", &["owner_user_id"]) { self.vrcm_export() } else { self.vrcm_own() }
    }

    fn vrcm_export(&mut self) -> Result<(), No> {
        let mut owners = Vec::new();
        // Beside these two its whole statistics lie in one text, which may be longer than anything else here and is not read.
        self.each("SELECT owner_user_id, version FROM vrcm_statistics LIMIT 100", &[], |_, r| { // i18n: not shown (SQL)
            owners.push((text(r, 0), number(r, 1)));
            Ok(())
        })?;
        match owners.iter().find(|(o, _)| o == self.account) {
            None if owners.is_empty() => return Ok(()),
            None => {
                self.tally.others += 1;
                return Ok(());
            }
            Some((_, version)) if *version != Some(1) => return Err(No::Unknown),
            _ => {}
        }
        let p = va::vrcx_table_prefix(self.account);
        for (table, said) in [("feed_online_offline", None), ("feed_gps", Some(Said::Moved)), ("feed_status", Some(Said::Else)), ("feed_bio", Some(Said::Else)), ("feed_avatar", Some(Said::Else))] { // i18n: not shown (SQL)
            let table = format!("{p}_{table}");
            if !self.db.has(&table, &["created_at", "user_id"]) {
                continue;
            }
            let c = |name: &str| self.db.column(&table, name);
            let sql = format!("SELECT created_at, user_id, {}, {}, {}, {}, {} FROM \"{table}\" WHERE {} ORDER BY rowid", c("display_name"), c("type"), c("location"), c("world_name"), c("time"), once(self.db, &table, "id")); // i18n: not shown (SQL)
            self.each(&sql, &[], |s, r| {
                let Some(at) = parse(&text(r, 0)) else { return Ok(()) };
                let said = match (said, text(r, 3).as_str()) {
                    (Some(k), _) => k,
                    (None, "Online") => Said::Online,   // i18n: not shown (the tool's own value)
                    (None, "Offline") => Said::Offline, // i18n: not shown (the tool's own value)
                    _ => return Ok(()),
                };
                s.friend(said, at, &text(r, 1), &text(r, 2), Place::of(&text(r, 4), &text(r, 5)), number(r, 6).unwrap_or(0), true)
            })?;
        }
        // The game log does not say whose it is: with one account in the file it is that one's.
        let sure = owners.len() == 1;
        self.tally.others += owners.len() as u64 - 1;
        // Everybody's times come with the visit they were in, so that the one takes the place of an earlier import's with the other; of a visit that is not in
        // the file, or whose end is not, by themselves.
        let mut log = Vec::new();
        if self.db.has("gamelog_location", &["created_at", "location", "world_name", "time"]) {
            log.push(format!("SELECT created_at AS at, 1 AS kind, rowid AS n, '' AS type, '' AS who, world_name AS called, location, time FROM gamelog_location WHERE {}", once(self.db, "gamelog_location", "id"))); // i18n: not shown (SQL)
        }
        if self.db.has("gamelog_join_leave", &["created_at", "type", "display_name", "location", "user_id", "time"]) {
            // At one moment first who left, then the next visit, then who came to it.
            log.push(format!("SELECT created_at AS at, CASE type WHEN 'OnPlayerLeft' THEN 0 ELSE 2 END AS kind, rowid AS n, type, user_id AS who, display_name AS called, location, time FROM gamelog_join_leave WHERE {}", once(self.db, "gamelog_join_leave", "id"))); // i18n: not shown (SQL)
        }
        let mut visit: Option<Visit> = None;
        if !log.is_empty() {
            // Who left says how long they were there; who came and was never seen leaving was there at that moment.
            let mut there = Came::new();
            self.each(&format!("{} ORDER BY at, kind, n", log.join(" UNION ALL ")), &[], |s, r| { // i18n: not shown (SQL)
                let (who, called) = (text(r, 4), text(r, 5));
                if number(r, 1) == Some(1) {
                    let (Some(at), Some(place)) = (parse(&text(r, 0)).filter(|at| s.time(*at)), Place::of(&text(r, 6), &called)) else { return Ok(()) };
                    s.over(&mut there, &mut visit, sure)?;
                    let seconds = number(r, 7).filter(|ms| (1..=TOO_LONG).contains(ms) && s.time(at + ms)).map(|ms| ms / 1000);
                    let at = at.div_euclid(1000);
                    if let (Some(secs), true) = (seconds, sure) {
                        s.feed.own.push(Interval::new(at, at + secs));
                    }
                    visit = Some(Visit { at, seconds, place, people: Vec::new(), videos: Vec::new() });
                    return Ok(());
                }
                let (Some(at), Some(place)) = (parse(&text(r, 0)), Place::of(&text(r, 6), "")) else { return Ok(()) };
                s.counts(who.len() + called.len())?;
                let here = place.location();
                match text(r, 3).as_str() {
                    "OnPlayerJoined" => { // i18n: not shown (the tool's own value)
                        if !va::is_user_id(&who) {
                            s.person(&who, &called);
                            return Ok(());
                        }
                        let here = there.entry(here).or_default();
                        if here.len() >= MOST_PEOPLE {
                            return Err(No::TooMuch);
                        }
                        if let Some((from, called)) = here.insert(who.clone(), (at, called)) {
                            s.together(&mut visit, place, &who, &called, from, None, sure)?;
                        }
                    }
                    "OnPlayerLeft" if va::is_user_id(&who) => { // i18n: not shown (the tool's own value)
                        let ms = number(r, 7).filter(|ms| (1..=TOO_LONG).contains(ms));
                        let came = there.get_mut(&here).and_then(|h| h.remove(&who)).map(|c| c.0);
                        match (ms, came) {
                            (Some(ms), _) => s.together(&mut visit, place, &who, &called, at - ms, Some(ms), sure)?,
                            (None, Some(from)) => s.together(&mut visit, place, &who, &called, from, Some(at - from), sure)?,
                            (None, None) => {}
                        }
                    }
                    _ => {}
                }
                Ok(())
            })?;
            self.over(&mut there, &mut visit, sure)?;
            let mut left: Vec<String> = there.keys().cloned().collect();
            left.sort_unstable();
            for location in left {
                self.still_there(&mut there, &location, &mut None, sure)?;
            }
        }
        if !sure {
            // Whose these times are is not known.
            (self.feed.met, self.feed.own) = Default::default();
        }
        Ok(())
    }

    /// The visit under way is over: who came to it and was not seen leaving was there at that moment.
    fn over(&mut self, there: &mut Came, visit: &mut Option<Visit>, sure: bool) -> Result<(), No> {
        let Some(at) = visit.as_ref().map(|v| v.place.location()) else { return Ok(()) };
        self.still_there(there, &at, visit, sure)?;
        visit.take().map_or(Ok(()), |v| (self.take)(sure, Piece::Visit(v)))
    }

    fn still_there(&mut self, there: &mut Came, at: &str, visit: &mut Option<Visit>, sure: bool) -> Result<(), No> {
        let mut left: Vec<_> = there.remove(at).into_iter().flatten().collect();
        left.sort();
        for (who, (from, called)) in left {
            self.counts(0)?;
            if let Some(place) = Place::of(at, "") {
                self.together(visit, place, &who, &called, from, None, sure)?;
            }
        }
        Ok(())
    }

    fn vrcm_own(&mut self) -> Result<(), No> {
        let account = self.account;
        for table in ["friend_activity_events", "friend_activity_sessions"] { // i18n: not shown (SQL)
            let sql = format!("SELECT count(DISTINCT ownerUserId) FROM {table} WHERE ownerUserId <> ?1"); // i18n: not shown (SQL)
            self.tally.others += self.db.db.query_row(&sql, [account], |r| r.get::<_, i64>(0))?.unsigned_abs();
        }
        let c = |table: &str, name: &str| self.db.column(table, name);
        let sql = format!(
            "SELECT occurredAtMillis, friendUserId, displayName, type, {}, {}, {} FROM friend_activity_events WHERE ownerUserId = ?1 AND {} ORDER BY rowid", // i18n: not shown (SQL)
            c("friend_activity_events", "location"), // i18n: not shown (SQL)
            c("friend_activity_events", "worldId"),  // i18n: not shown (SQL)
            c("friend_activity_events", "worldName"), // i18n: not shown (SQL)
            once(self.db, "friend_activity_events", "id"), // i18n: not shown (SQL)
        );
        self.each(&sql, &[&account], |s, r| {
            let said = match text(r, 3).as_str() {
                "Online" => Said::Online,           // i18n: not shown (the tool's own value)
                "Offline" => Said::Offline,         // i18n: not shown (the tool's own value)
                "LocationChanged" => Said::Moved,   // i18n: not shown (the tool's own value)
                "StatusChanged" | "BioChanged" | "AvatarChanged" => Said::Else, // i18n: not shown (the tool's own values)
                _ => return Ok(()),
            };
            let location = Some(text(r, 4)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 5));
            s.friend(said, number(r, 0).unwrap_or(0), &text(r, 1), &text(r, 2), Place::of(&location, &text(r, 6)), 0, true)
        })?;
        let sql = format!(
            "SELECT startedAtMillis, endedAtMillis, durationMillis, friendUserId, displayName, {}, {}, {} FROM friend_activity_sessions WHERE ownerUserId = ?1 AND {} ORDER BY rowid", // i18n: not shown (SQL)
            c("friend_activity_sessions", "location"), // i18n: not shown (SQL)
            c("friend_activity_sessions", "worldId"),  // i18n: not shown (SQL)
            c("friend_activity_sessions", "worldName"), // i18n: not shown (SQL)
            once(self.db, "friend_activity_sessions", "id"), // i18n: not shown (SQL)
        );
        self.each(&sql, &[&account], |s, r| {
            // One that has no end is still under way, as far as the file knows.
            let (from, to) = (number(r, 0).unwrap_or(0), number(r, 1));
            let ms = to.and_then(|to| to.checked_sub(from)).filter(|ms| *ms >= 0);
            let location = Some(text(r, 5)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 6));
            let place = Place::of(&location, &text(r, 7)).unwrap_or_default();
            s.together(&mut None, place, &text(r, 3), &text(r, 4), from, ms, true)
        })
    }

    /// VRCAA's feed: the friends, seen from the phone. It keeps the world without the instance, and nothing of whose it is.
    fn vrcaa(&mut self) -> Result<(), No> {
        let own: bool = self.db.db.query_row("SELECT EXISTS(SELECT 1 FROM feed WHERE friendId = ?1)", [self.account], |r| r.get(0))?; // i18n: not shown (SQL)
        if own {
            // Nobody is their own friend: it is of somebody who has this account as one.
            self.tally.others += 1;
            return Ok(());
        }
        self.each("SELECT type, friendId, friendName, feedTimestamp FROM feed ORDER BY rowid", &[], |s, r| { // i18n: not shown (SQL)
            let said = match number(r, 0) {
                Some(0) => Said::Online,
                Some(1) => Said::Offline,
                // Another place, status, avatar, name; asked to be friends, friends, friends no more: seen at that moment, no more.
                Some(2..=8) => Said::Else,
                _ => return Ok(()),
            };
            // The wall's clock, up to a day beside UTC's.
            let near = FIRST_DAY - DAY..=s.now + DAY;
            let Some(shown) = number(r, 3).and_then(|t| t.checked_mul(1000)).filter(|t| near.contains(t)) else { return Ok(()) };
            let at = s.wall.placed(Time::Shown(shown));
            s.friend(said, at, &text(r, 1), &text(r, 2), None, 0, false)
        })
    }

    /// VRChatActivityTools: where the person went and what played there. Whom they met it keeps by name, when they left not at all.
    fn activity_tools(&mut self) -> Result<(), No> {
        let url = self.db.column("ActivityLogs", "Url"); // i18n: not shown (SQL)
        let mut there: Option<Visit> = None;
        let sql = format!("SELECT ActivityType, Timestamp, WorldID, WorldName, UserName, {url} FROM ActivityLogs WHERE {} ORDER BY ID", once(self.db, "ActivityLogs", "ID")); // i18n: not shown (SQL)
        self.each(&sql, &[], |s, r| {
            let kind = number(r, 0);
            if !matches!(kind, Some(0 | 1 | 13)) {
                return Ok(());
            }
            let Some(at) = Time::of(&text(r, 1)).map(|t| s.wall.placed(t)).filter(|at| s.time(*at)) else {
                // They went somewhere, and when is not known: what comes after it was not in the visit before.
                return match if kind == Some(0) { there.take() } else { None } {
                    Some(before) => (s.take)(false, Piece::Visit(before)),
                    None => Ok(()),
                };
            };
            match kind {
                Some(0) => {
                    if let Some(before) = there.take() {
                        (s.take)(false, Piece::Visit(before))?;
                    }
                    there = Place::of(&text(r, 2), &text(r, 3)).map(|place| Visit { at: at.div_euclid(1000), seconds: None, place, people: Vec::new(), videos: Vec::new() });
                }
                Some(1) => s.tally.nameless += u64::from(!text(r, 4).is_empty()),
                _ => {
                    let url = text(r, 5).trim().to_string();
                    if !address(&url) {
                        return Ok(());
                    }
                    s.counts(url.len())?;
                    let video = Video { at: at.div_euclid(1000), url, title: String::new() };
                    match &mut there {
                        Some(visit) if video.at >= visit.at => {
                            visit.videos.push(video);
                            if visit.videos.len() > MOST_PEOPLE {
                                return Err(No::TooMuch);
                            }
                        }
                        _ => (s.take)(false, Piece::Played(video))?,
                    }
                }
            }
            Ok(())
        })?;
        match there {
            Some(last) => (self.take)(false, Piece::Visit(last)),
            None => Ok(()),
        }
    }

    /// VRCTimeline. What the person typed in by hand, from memory, is not what a program saw: left out.
    fn timeline(&mut self) -> Result<(), No> {
        let by_hand = |t: &str| if self.db.has(t, &["IsManual"]) { "coalesce(IsManual, 0) = 0" } else { "1" }; // i18n: not shown (SQL)
        let visits = format!("SELECT Id, WorldId, WorldName, InstanceId, JoinedAt, LeftAt FROM WorldVisits WHERE {} AND {} ORDER BY Id", by_hand("WorldVisits"), once(self.db, "WorldVisits", "Id")); // i18n: not shown (SQL)
        let people = format!("SELECT WorldVisitId, UserId, DisplayName, JoinedAt, LeftAt FROM PlayerSessions WHERE {} AND {} ORDER BY WorldVisitId, rowid", by_hand("PlayerSessions"), once(self.db, "PlayerSessions", "Id")); // i18n: not shown (SQL)
        let videos = self.db.has("VideoRecords", &["DetectedAt", "Url", "Title", "WorldVisitId"]).then(|| format!("SELECT WorldVisitId, DetectedAt, Url, Title FROM VideoRecords WHERE {} ORDER BY WorldVisitId, rowid", once(self.db, "VideoRecords", "Id"))); // i18n: not shown (SQL)
        self.numbered(
            &visits,
            &people,
            videos.as_deref(),
            |r| {
                let location = Some(text(r, 3)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 1));
                Some(Raw { at: Time::of(&text(r, 4))?, till: Time::of(&text(r, 5)), location, world: text(r, 2), ..Raw::default() })
            },
            |r| Someone::of(text(r, 1), &text(r, 2), Time::of(&text(r, 3)), Time::of(&text(r, 4))),
        )
    }

    /// VRC PhotoN: the visits its pictures belong to, in seconds of UTC.
    fn photon(&mut self) -> Result<(), No> {
        fn secs(r: &Row, i: usize) -> Option<Time> {
            number(r, i).and_then(|t| t.checked_mul(1000)).map(Time::Sure)
        }
        let mut worlds: HashMap<i64, (String, String)> = HashMap::new();
        self.each("SELECT id, world_id, name FROM worlds ORDER BY rowid", &[], |s, r| { // i18n: not shown (SQL)
            let world = (text(r, 1), name(&text(r, 2)));
            s.counts(world.0.len() + world.1.len())?;
            if let Some(id) = key(r, 0) {
                // The first of those that share a number.
                worlds.entry(id).or_insert(world);
            }
            Ok(())
        })?;
        let visits = format!("SELECT id, world_id, instance_id, started_at, ended_at FROM sessions WHERE {} ORDER BY id", once(self.db, "sessions", "id")); // i18n: not shown (SQL)
        let people = format!("SELECT session_id, user_id, display_name, joined_at, left_at FROM session_players WHERE {} ORDER BY session_id, rowid", once(self.db, "session_players", "id")); // i18n: not shown (SQL)
        self.numbered(
            &visits,
            &people,
            None,
            |r| {
                let (world, called) = worlds.get(&key(r, 1)?)?.clone();
                let instance = text(r, 2);
                let location = if instance.is_empty() { world } else { format!("{world}:{instance}") };
                Some(Raw { at: secs(r, 3)?, till: secs(r, 4), location, world: called, ..Raw::default() })
            },
            |r| Someone::of(text(r, 1), &text(r, 2), secs(r, 3), secs(r, 4)),
        )
    }

    /// VRChat Albums keeps the lines of VRChat's log: worlds entered, people come and gone. Who came and went belongs to the world entered last.
    fn albums(&mut self) -> Result<(), No> {
        let mut visit: Option<Raw> = None;
        // Which stretch between two worlds it is, for whose they are: also before the first and after one that is not known.
        let (mut stretch, mut whose) = (0, Whose::default());
        // When the account itself came last.
        let mut came: Option<i64> = None;
        // Who is there, by id or by name, and their place among the visit's people.
        let mut there: HashMap<String, usize> = HashMap::new();
        let once = |t: &str| once(self.db, t, "id");
        // Whether some world was entered at a time that is none.
        let mut unplaced = false;
        self.each(&format!("SELECT joinDateTime FROM VRChatWorldJoinLogModels WHERE {}", once("VRChatWorldJoinLogModels")), &[], |s, r| { // i18n: not shown (SQL)
            unplaced |= written(&text(r, 0)).is_none_or(|(at, _)| !s.time(at));
            Ok(())
        })?;
        let sql = format!(
            "SELECT joinDateTime AS at, 0 AS kind, worldId, worldInstanceId, worldName FROM VRChatWorldJoinLogModels WHERE {} \
            UNION ALL SELECT joinDateTime, 1, playerId, '', playerName FROM VRChatPlayerJoinLogModels WHERE {} \
            UNION ALL SELECT leaveDateTime, 2, playerId, '', playerName FROM VRChatPlayerLeaveLogModels WHERE {} ORDER BY 1, 2", // i18n: not shown (SQL)
            once("VRChatWorldJoinLogModels"), once("VRChatPlayerJoinLogModels"), once("VRChatPlayerLeaveLogModels"), // i18n: not shown (SQL)
        );
        self.each(&sql, &[], |s, r| {
            let Some((at, _)) = written(&text(r, 0)) else {
                // Somebody else was in one of the visits, and which is not known: none of them is asked about.
                let who = known(text(r, 2));
                s.tally.others += u64::from(number(r, 1) == Some(1) && !who.is_empty() && who != s.account);
                return Ok(());
            };
            let (kind, id, called) = (number(r, 1), text(r, 2), text(r, 4));
            s.counts(id.len() + called.len())?;
            if kind == Some(0) {
                there.clear();
                (stretch, came) = (stretch + 1, None);
                let instance = text(r, 3);
                let location = if instance.is_empty() { id } else { format!("{id}:{instance}") };
                let before = visit.replace(Raw { at: Time::Sure(at), location, world: called, ..Raw::default() });
                return before.map_or(Ok(()), |b| s.visit(b));
            }
            let me = id == s.account;
            if me && kind == Some(1) && came.replace(at).is_some_and(|last| last < at) && unplaced {
                // It came a second time, and it may have been to the world whose time is not known: what follows was in none that is.
                there.clear();
                stretch += 1;
                if let Some(before) = visit.take() {
                    s.visit(before)?;
                }
            }
            if kind == Some(1) && va::is_user_id(&id) {
                whose.saw(Some(stretch), me);
            }
            let Some(visit) = &mut visit else { return Ok(()) };
            let who = if id.is_empty() { called.clone() } else { id.clone() };
            let at = Time::Sure(at);
            if kind == Some(1) {
                if visit.people.len() >= MOST_PEOPLE {
                    return Err(No::TooMuch);
                }
                there.insert(who, visit.people.len());
                visit.people.push(RawPerson { who: known(id), called: name(&called), at, till: None });
            } else if let Some(i) = there.remove(&who) {
                visit.people[i].till = Some(at);
            }
            Ok(())
        })?;
        whose.ended();
        self.tally.others += whose.others;
        match visit {
            Some(last) => self.visit(last),
            None => Ok(()),
        }
    }
}

/// A person's id, or nothing.
fn known(id: String) -> String {
    if va::is_user_id(&id) { id } else { String::new() }
}
