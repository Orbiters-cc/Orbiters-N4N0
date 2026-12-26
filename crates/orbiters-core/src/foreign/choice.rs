//! What is shown of a tool that is only imported when two of the person's computers imported different copies of its file before they met: both are in the
//! history, and of a visit that is in it twice the shorter one whose length is known counts, never their sum and never the two put together. The same for
//! somebody's time with the account and their time online. Lists, hours and time with somebody all ask here.
//!
//! Two that begin at the same second are one row, and device sync keeps the shorter (`orbiters_records`). What belonged to the longer one is in the
//! history still, each a row of its own, and so may be what belonged to one that is taken away. **Of a tool that writes its meetings, places and videos
//! into visits each of them counts only where a visit that counts, to the same world, holds it**, and for no longer than that visit. With no such visit,
//! also with no visit of the tool at all, it does not count.

use super::file::placed;
use crate::history_store::Source;
use crate::presence_history::Interval;
use rusqlite::Connection;
use std::collections::HashMap;

/// The first of them that only comes in by an import.
pub(crate) const FIRST: i64 = Source::Vrcm as i64;
/// Times are whole seconds, each cut off by itself: what lies in a visit may seem to be a second after it.
const CUT_OFF: i64 = 1;
/// No visit is longer ([`super::keep`]).
const LONGEST: i64 = 7 * 86_400;

/// Whether all this tool brings of meetings and videos is part of a visit it brings.
fn in_visits(src: i64) -> bool {
    Source::from_i64(src).is_some_and(|s| s.import_only() && !s.keeps_friends())
}

#[derive(Clone, Debug)]
struct Span {
    from: i64,
    secs: Option<i64>,
    instance: String,
    /// The world's name.
    called: String,
}

impl Span {
    fn to(&self) -> i64 {
        self.from.saturating_add(self.secs.unwrap_or(0).max(0))
    }

    fn meets(&self, o: &Span) -> bool {
        let agree = self.instance.is_empty() || o.instance.is_empty() || self.instance == o.instance;
        agree && (self.from == o.from || (self.from < o.to() && o.from < self.to()))
    }

    fn has(&self, at: i64, instance: &str) -> bool {
        (self.from..=self.to().saturating_add(CUT_OFF)).contains(&at) && (self.instance.is_empty() || instance.is_empty() || self.instance == instance)
    }
}

/// Of `spans`, which to leave out: of those that lie in one another the shortest known one stays. Told from what they are, not from their order.
fn left_out(spans: &[Span]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].secs.is_none(), spans[i].secs, spans[i].from, &spans[i].instance));
    // Those that stay, by their begin: they do not lie in one another, so only near ones are asked.
    let mut out = vec![false; spans.len()];
    let mut stay: std::collections::BTreeMap<i64, Vec<usize>> = std::collections::BTreeMap::new();
    let longest = spans.iter().filter_map(|s| s.secs).max().unwrap_or(0);
    for i in order {
        let s = &spans[i];
        if stay.range(s.from.saturating_sub(longest)..=s.to()).flat_map(|(_, v)| v).any(|&k| spans[k].meets(s)) {
            out[i] = true;
        } else {
            stay.entry(s.from).or_default().push(i);
        }
    }
    out
}

/// Visits by their begin, for what only has a time.
#[derive(Default)]
struct Line(Vec<(i64, i64, bool)>);

impl Line {
    /// Each with the last end of all up to it, and whether its own is not known.
    fn of<'a>(spans: impl Iterator<Item = &'a Span>) -> Line {
        let mut all: Vec<(i64, i64, bool)> = spans.map(|s| (s.from, s.to(), s.secs.is_none())).collect();
        all.sort_unstable_by_key(|v| (v.0, v.2));
        let mut last = i64::MIN;
        all.iter_mut().for_each(|v| {
            last = last.max(v.1);
            v.1 = last;
        });
        Line(all)
    }

    fn before(&self, at: i64) -> Option<&(i64, i64, bool)> {
        self.0[..self.0.partition_point(|v| v.0 <= at)].last()
    }

    /// The end of what lay around `at`.
    fn end(&self, at: i64) -> Option<i64> {
        self.before(at).map(|v| v.1.saturating_add(CUT_OFF)).filter(|end| *end >= at)
    }

    /// In one of them, or after one whose end is not known and before the next.
    fn holds(&self, at: i64) -> bool {
        self.end(at).is_some() || self.before(at).is_some_and(|v| v.2)
    }
}

/// The visits of one tool.
#[derive(Default)]
struct Visits {
    /// By the world: those that count, by their begin, and those that do not.
    worlds: HashMap<String, (Vec<Span>, Vec<Span>)>,
    /// Those that count: by the world's name, which is all a video has; and when each ends, by its begin.
    names: HashMap<String, Line>,
    begins: HashMap<i64, i64>,
    count: Line,
    gone: Line,
}

/// Whether two places are the same, as far as both say.
pub(crate) fn same_place(a: &str, b: &str) -> bool {
    let (a, b) = (a.split_once(':').unwrap_or((a, "")), b.split_once(':').unwrap_or((b, "")));
    a.0 == b.0 && (a.1.is_empty() || b.1.is_empty() || a.1 == b.1)
}

impl Visits {
    /// The end of the visit that counts and holds what was at `location` then.
    fn until(&self, location: &str, at: i64) -> Option<i64> {
        let (count, _) = placed(location).and_then(|(world, _)| self.worlds.get(&world))?;
        let instance = location.split_once(':').map_or("", |l| l.1);
        let near = count[..count.partition_point(|s| s.from <= at)].iter().rev().take_while(|s| s.from >= at - LONGEST - CUT_OFF);
        near.filter(|s| s.has(at, instance)).map(|s| s.to().saturating_add(CUT_OFF)).max()
    }

    /// Whether a visit that counts, to a world of this name, holds what played then: in it, or after one whose end is not known and before the next.
    fn played(&self, world: &str, at: i64) -> bool {
        let Some(of) = self.names.get(world) else { return false };
        of.end(at).is_some() || of.before(at).zip(self.count.before(at)).is_some_and(|(v, last)| v.2 && v.0 == last.0)
    }
}

/// Somebody's time with the account, as [`Choice::times`] is asked about it.
pub(crate) struct Time<'a> {
    pub at: i64,
    pub secs: i64,
    /// Where they were seen with the account then, one place a line ([`PLACES`]). None: it is the account's own time, a visit itself.
    pub places: Option<&'a str>,
}

/// The places of a row `m` with somebody (`user_idx`) from `start_at` on.
pub(crate) const PLACES: &str = "coalesce((SELECT group_concat(p.location, char(10)) FROM places p WHERE p.user_idx = m.user_idx AND p.at = m.start_at AND p.together = 1 AND p.source = m.source), '')"; // i18n: not shown (SQL)

/// Which visits count, for all that is read of a history.
#[derive(Default)]
pub(crate) struct Choice {
    tools: HashMap<i64, Visits>,
}

impl Choice {
    pub(crate) fn of(conn: &Connection) -> Choice {
        let mut tools: HashMap<i64, Visits> = HashMap::new();
        if let Ok(mut q) = conn.prepare_cached("SELECT source, world, start_at, seconds, instance, name FROM stays WHERE source >= ?1") { // i18n: not shown (SQL)
            if let Ok(rows) = q.query_map([FIRST], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, Span { from: r.get(2)?, secs: Some(r.get(3)?).filter(|s| *s >= 0), instance: r.get(4)?, called: r.get(5)? }))) {
                for (src, world, span) in rows.flatten() {
                    tools.entry(src).or_default().worlds.entry(world).or_default().0.push(span);
                }
            }
        }
        for t in tools.values_mut() {
            for (count, gone) in t.worlds.values_mut() {
                let out = left_out(count);
                let (no, yes): (Vec<_>, Vec<_>) = std::mem::take(count).into_iter().zip(out).partition(|(_, out)| *out);
                *count = yes.into_iter().map(|s| s.0).collect();
                count.sort_by_key(|s| s.from);
                *gone = no.into_iter().map(|s| s.0).collect();
            }
            let mut names: HashMap<&str, Vec<&Span>> = HashMap::new();
            for s in t.worlds.values().flat_map(|w| &w.0) {
                names.entry(&s.called).or_default().push(s);
                let end = t.begins.entry(s.from).or_insert(s.to());
                *end = s.to().max(*end);
            }
            t.names = names.into_iter().map(|(name, of)| (name.to_string(), Line::of(of.into_iter()))).collect();
            t.count = Line::of(t.worlds.values().flat_map(|w| &w.0));
            t.gone = Line::of(t.worlds.values().flat_map(|w| &w.1));
        }
        Choice { tools }
    }

    /// Whether this visit is one that counts.
    pub(crate) fn visit(&self, src: i64, world: &str, start: i64) -> bool {
        self.tools.get(&src).and_then(|t| t.worlds.get(world)).is_none_or(|(count, _)| count.binary_search_by_key(&start, |s| s.from).is_ok())
    }

    /// Whether somebody who was seen with the account at a place then was so in a visit that counts; of a tool that has them without visits too, also in none.
    pub(crate) fn seen(&self, src: i64, location: &str, at: i64) -> bool {
        if in_visits(src) {
            return self.tools.get(&src).is_some_and(|t| t.until(location, at).is_some());
        }
        let Some(tool) = self.tools.get(&src) else { return true };
        let Some((_, gone)) = placed(location).and_then(|(world, _)| tool.worlds.get(&world)) else { return true };
        let instance = location.split_once(':').map_or("", |l| l.1);
        tool.until(location, at).is_some() || !gone.iter().any(|s| s.has(at, instance))
    }

    /// Whether what happened then lies in a visit that counts, or in none at all.
    fn at(&self, src: i64, at: i64) -> bool {
        self.tools.get(&src).is_none_or(|t| t.count.holds(at) || t.gone.end(at).is_none())
    }

    /// Whether a video counts. One with the name of a world came in with a visit.
    pub(crate) fn video(&self, src: i64, at: i64, world: &str) -> bool {
        if in_visits(src) && !world.is_empty() {
            return self.tools.get(&src).is_some_and(|t| t.played(world, at));
        }
        self.at(src, at)
    }

    /// Somebody's times with the account, of one tool. For how long each of them counts: none, not at all.
    pub(crate) fn times(&self, src: i64, times: &[Time]) -> Vec<Option<i64>> {
        if src < FIRST {
            return times.iter().map(|t| Some(t.secs)).collect();
        }
        let tool = self.tools.get(&src);
        let mut out: Vec<Option<i64>> = times
            .iter()
            .map(|t| match t.places {
                _ if !in_visits(src) => self.at(src, t.at).then_some(t.secs),
                Some(places) => tool.and_then(|v| places.lines().filter_map(|l| v.until(l, t.at)).max()).map(|end| t.secs.min(end - t.at)),
                None => tool.and_then(|v| v.begins.get(&t.at)).map(|end| t.secs.min(end - t.at)),
            })
            .map(|secs| secs.filter(|s| *s > 0))
            .collect();
        let among: Vec<usize> = (0..out.len()).filter(|&i| out[i].is_some()).collect();
        let spans: Vec<Span> = among.iter().map(|&i| Span { from: times[i].at, secs: out[i], instance: String::new(), called: String::new() }).collect();
        for (i, _) in among.iter().zip(left_out(&spans)).filter(|(_, left)| *left) {
            out[*i] = None;
        }
        out
    }

    /// Somebody's times online of one tool, each with where they were with the account then ([`Time::places`]): those that count.
    pub(crate) fn online(&self, src: Source, mut times: Vec<(Interval, Option<String>)>) -> Vec<Interval> {
        if !src.import_only() {
            return times.into_iter().map(|t| t.0).collect();
        }
        // One that is dated ahead of now has no length yet.
        times.retain(|(i, _)| i.end > i.start);
        let count = if in_visits(src as i64) {
            let all: Vec<Time> = times.iter().map(|(i, places)| Time { at: i.start, secs: i.end - i.start, places: places.as_deref() }).collect();
            self.times(src as i64, &all)
        } else {
            let all: Vec<Span> = times.iter().map(|(i, _)| Span { from: i.start, secs: Some(i.end - i.start), instance: String::new(), called: String::new() }).collect();
            times.iter().zip(left_out(&all)).map(|((i, _), out)| (!out).then_some(i.end - i.start)).collect()
        };
        times.iter().zip(count).filter_map(|((i, _), secs)| Some(Interval::new(i.start, i.start + secs?))).collect()
    }
}
