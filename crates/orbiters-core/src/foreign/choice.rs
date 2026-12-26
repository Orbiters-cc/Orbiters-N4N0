//! What is shown of a tool that is only imported when two of the person's computers imported different copies of its file before they met: both are in the
//! history, and of a visit that is in it twice the shorter one whose length is known counts, never their sum and never the two put together. The same for
//! somebody's time with the account and their time online. Lists, hours and time with somebody all ask here.

use super::file::placed;
use crate::history_store::Source;
use crate::presence_history::Interval;
use rusqlite::Connection;
use std::collections::HashMap;

/// The first of them that only comes in by an import.
pub(crate) const FIRST: i64 = Source::Vrcm as i64;

#[derive(Clone, Debug)]
struct Span {
    from: i64,
    secs: Option<i64>,
    instance: String,
}

impl Span {
    fn to(&self) -> i64 {
        self.from.saturating_add(self.secs.unwrap_or(0))
    }

    fn meets(&self, o: &Span) -> bool {
        let agree = self.instance.is_empty() || o.instance.is_empty() || self.instance == o.instance;
        agree && (self.from == o.from || (self.from < o.to() && o.from < self.to()))
    }

    fn has(&self, at: i64, instance: &str) -> bool {
        (self.from..=self.to()).contains(&at) && (self.instance.is_empty() || instance.is_empty() || self.instance == instance)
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

/// The visits that are left out, for all that is read of a history.
#[derive(Default)]
pub(crate) struct Choice {
    /// By the tool and the world, where one is left out: those that stay and those that do not.
    worlds: HashMap<(i64, String), (Vec<Span>, Vec<Span>)>,
}

impl Choice {
    pub(crate) fn of(conn: &Connection) -> Choice {
        let mut all: HashMap<(i64, String), Vec<Span>> = HashMap::new();
        if let Ok(mut q) = conn.prepare_cached("SELECT source, world, start_at, seconds, instance FROM stays WHERE source >= ?1") { // i18n: not shown (SQL)
            if let Ok(rows) = q.query_map([FIRST], |r| Ok(((r.get(0)?, r.get(1)?), Span { from: r.get(2)?, secs: Some(r.get(3)?).filter(|s| *s >= 0), instance: r.get(4)? }))) {
                for (key, span) in rows.flatten() {
                    all.entry(key).or_default().push(span);
                }
            }
        }
        let mut worlds = HashMap::new();
        for (key, spans) in all {
            let out = left_out(&spans);
            if out.contains(&true) {
                let (gone, stay): (Vec<_>, Vec<_>) = spans.into_iter().zip(out).partition(|(_, out)| *out);
                worlds.insert(key, (stay.into_iter().map(|s| s.0).collect(), gone.into_iter().map(|s| s.0).collect()));
            }
        }
        Choice { worlds }
    }

    /// Whether this visit is one that counts.
    pub(crate) fn visit(&self, src: i64, world: &str, start: i64) -> bool {
        src < FIRST || self.worlds.is_empty() || self.worlds.get(&(src, world.to_string())).is_none_or(|(stay, _)| stay.iter().any(|s| s.from == start))
    }

    /// Whether somebody seen at a place then was so in a visit that counts, or in none.
    pub(crate) fn seen(&self, src: i64, location: &str, at: i64) -> bool {
        if src < FIRST || self.worlds.is_empty() {
            return true;
        }
        let Some((world, _)) = placed(location) else { return true };
        let instance = location.split_once(':').map_or("", |l| l.1);
        self.worlds.get(&(src, world)).is_none_or(|(stay, gone)| stay.iter().any(|s| s.has(at, instance)) || !gone.iter().any(|s| s.has(at, instance)))
    }

    /// Whether what happened then lies only in visits that do not count.
    pub(crate) fn at(&self, src: i64, at: i64) -> bool {
        if src < FIRST || self.worlds.is_empty() {
            return true;
        }
        let mut of = self.worlds.iter().filter(|((s, _), _)| *s == src).map(|(_, w)| w).peekable();
        let mut gone = false;
        while let Some((stay, out)) = of.next() {
            if stay.iter().any(|s| s.has(at, "")) {
                return true;
            }
            gone = gone || out.iter().any(|s| s.has(at, ""));
        }
        !gone
    }

    /// Somebody's times with the account, of one tool: `(when, seconds)`. Which of them count.
    pub(crate) fn times(&self, src: i64, times: &[(i64, i64)]) -> Vec<bool> {
        if src < FIRST {
            return vec![true; times.len()];
        }
        let spans: Vec<Span> = times.iter().map(|(from, secs)| Span { from: *from, secs: Some(*secs), instance: String::new() }).collect();
        let sure: Vec<bool> = spans.iter().map(|s| self.at(src, s.from)).collect();
        let among: Vec<usize> = (0..spans.len()).filter(|&i| sure[i]).collect();
        let mut out = vec![false; spans.len()];
        for (i, left) in among.iter().zip(left_out(&among.iter().map(|&i| spans[i].clone()).collect::<Vec<_>>())) {
            out[*i] = !left;
        }
        out
    }
}

/// Somebody's times online of one tool, those that count.
pub(crate) fn online(src: Source, times: Vec<Interval>) -> Vec<Interval> {
    if !src.import_only() || times.len() < 2 {
        return times;
    }
    let spans: Vec<Span> = times.iter().map(|i| Span { from: i.start, secs: Some(i.end - i.start), instance: String::new() }).collect();
    times.into_iter().zip(left_out(&spans)).filter(|(_, out)| !out).map(|(i, _)| i).collect()
}
