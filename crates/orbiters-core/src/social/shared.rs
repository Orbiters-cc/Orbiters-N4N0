//! Shared stays read from the account store. The log follower backfills retained logs, including
//! runs without Orbiters. A friends-list location alone is never evidence that two people met.
use crate::foreign::choice::{same_place, Choice, Time, FIRST, PLACES};
use crate::{history_store as hs, launcher::Place};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct SharedVisit {
    pub place: Place,
    /// Our join, which identifies the stay in History, even when they arrived much later.
    pub start: i64,
    pub end: Option<i64>,
    pub seconds: Option<i64>,
}

pub fn read(account: &str, person: &str) -> rusqlite::Result<Vec<SharedVisit>> {
    let path = hs::file(account);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let db = hs::open_reader(&path).ok_or(rusqlite::Error::InvalidQuery)?;
    shared(&db, person)
}

/// Someone who was in an instance during a visit of the account's: their id, the name they had, how long they were seen there.
#[derive(Clone, Debug, PartialEq)]
pub struct Present {
    pub id: String,
    pub name: String,
    pub seconds: i64,
}

/// Who else was there during the visit from `start` to `end`, those seen the longest first, `most` of them at most; and how many
/// they were.
pub fn others(account: &str, start: i64, end: i64, most: usize) -> rusqlite::Result<(Vec<Present>, usize)> {
    let path = hs::file(account);
    if !path.exists() {
        return Ok((Vec::new(), 0));
    }
    present(&hs::open_reader(&path).ok_or(rusqlite::Error::InvalidQuery)?, start, end, most)
}

fn present(db: &hs::Store, start: i64, end: i64, most: usize) -> rusqlite::Result<(Vec<Present>, usize)> {
    // (Several tools saw the same people: of each person the tool that saw them the longest counts.)
    let mut q = db.prepare(
        /* i18n: not shown (SQL) */ "SELECT u.vrc_id, MAX(t.name), MAX(t.secs) AS most FROM (
            SELECT user_idx, source, MAX(name) AS name, SUM(MIN(start_at + seconds, ?2) - start_at) AS secs
            FROM met WHERE start_at >= ?1 AND start_at < ?2 AND seconds > 0 GROUP BY user_idx, source) t
         JOIN users u ON u.id = t.user_idx GROUP BY t.user_idx ORDER BY most DESC, u.vrc_id",
    )?;
    let mut all: Vec<Present> = q.query_map([start, end], |r| Ok(Present { id: r.get(0)?, name: r.get::<_, Option<String>>(1)?.unwrap_or_default(), seconds: r.get(2)? }))?.collect::<Result<_, _>>()?;
    let count = all.len();
    all.truncate(most);
    Ok((all, count))
}

pub(crate) fn shared(db: &hs::Store, person: &str) -> rusqlite::Result<Vec<SharedVisit>> {
    let Some(user) = hs::find_user(db, person) else { return Ok(Vec::new()) };
    // Seek backwards from each indexed meeting into the stays primary key. Never pair an
    // unbounded stay with a later meeting, or a meeting with a different recorder's world.
    // Two worlds with the same join second are ambiguous; only a location in places can disambiguate them.
    let mut query = db.prepare(
        /* i18n: not shown (SQL) */ "SELECT s.world, s.instance, s.name, s.start_at, s.seconds, m.start_at, m.seconds, m.source
         FROM met m JOIN stays s ON s.source = m.source AND s.start_at = (
            SELECT x.start_at FROM stays x WHERE x.start_at <= m.start_at AND x.source = m.source
            ORDER BY x.start_at DESC LIMIT 1)
         WHERE m.user_idx = ?1 AND m.source < 5 AND m.start_at < s.start_at + s.seconds AND m.seconds > 0
         AND NOT EXISTS (SELECT 1 FROM stays alt WHERE alt.start_at=s.start_at AND alt.source=s.source
                         AND alt.world<>s.world AND m.start_at < alt.start_at + alt.seconds)
         ORDER BY m.source, s.start_at, m.start_at",
    )?;
    let mut found: Vec<Together> = query
        .query_map([user], |row| {
            let start = row.get(3)?;
            Ok(Together { location: format!("{}:{}", row.get::<_, String>(0)?, row.get::<_, String>(1)?), name: row.get(2)?, start, seconds: row.get(4)?, at: row.get(5)?, with: row.get(6)?, source: row.get(7)? })
        })?
        .collect::<Result<_, _>>()?;
    let choice = Choice::of(db);
    found.extend(imported(db, user, &choice)?);
    // Each recorder has its own join time. Prefer the app's key when another recorder
    // saw the same visit, but keep distinct visits to the very same instance.
    let mut visits: BTreeMap<(String, i64), SharedVisit> = BTreeMap::new();
    let mut previous = None;
    let mut until = 0;
    for Together { location, name, start, seconds, at, with, source } in found {
        let end = start.saturating_add(seconds);
        let left = at.saturating_add(with).min(end);
        let key = (location.clone(), start);
        if previous.as_ref() != Some(&(source, key.clone())) {
            previous = Some((source, key.clone()));
            until = start;
            if source != hs::Source::N4n0 as i64
                && visits
                    .range((location.clone(), start - crate::my_history::SAME_VISIT)..=(location.clone(), start + crate::my_history::SAME_VISIT))
                    .any(|(_, v)| v.start < end && v.end.is_some_and(|e| e > start))
            {
                until = end;
                continue;
            }
        }
        let seconds = left - at.max(until);
        if seconds <= 0 {
            continue;
        }
        until = left;
        let Some(place) = crate::launcher_feed::place(&location, &name) else { continue };
        let visit = visits.entry(key).or_insert(SharedVisit { place, start, end: Some(end), seconds: None });
        visit.seconds = Some(visit.seconds.unwrap_or_default() + seconds);
    }
    // Older recorded encounters can have an exact location but no reliable leave time.
    // Keep them without inventing a duration. Live observations may begin mid-stay.
    let mut q = db.prepare("SELECT at, location, world_name, source FROM places WHERE user_idx=?1 AND together=1 ORDER BY at")?; // i18n: not shown (SQL)
    let mut rows = q.query([user])?;
    while let Some(row) = rows.next()? {
        let at: i64 = row.get(0)?;
        let location: String = row.get(1)?;
        if !choice.seen(row.get(3)?, &location, at) {
            continue;
        }
        let before = visits.range((location.clone(), i64::MIN)..=(location.clone(), at)).next_back();
        if before.is_some_and(|(_, v)| at <= v.end.unwrap_or(v.start + crate::my_history::SAME_VISIT)) {
            continue;
        }
        if visits.range((location.clone(), at)..=(location.clone(), at + crate::my_history::SAME_VISIT)).next().is_some() {
            continue;
        }
        let Some(place) = crate::launcher_feed::place(&location, &row.get::<_, String>(2)?) else { continue };
        visits.insert((location, at), SharedVisit { place, start: at, end: None, seconds: None });
    }
    let mut out: Vec<_> = visits.into_values().collect();
    out.sort_by_key(|v| std::cmp::Reverse(v.start));
    Ok(out)
}

/// A time together with the visit it was in.
struct Together {
    location: String,
    name: String,
    start: i64,
    seconds: i64,
    at: i64,
    with: i64,
    source: i64,
}

/// The same of the tools that are only imported: of a visit two computers brought differently one counts, and the times in it.
fn imported(db: &hs::Store, user: i64, choice: &Choice) -> rusqlite::Result<Vec<Together>> {
    let mut q = db.prepare(&format!("SELECT source, start_at, seconds, {PLACES} FROM met m WHERE user_idx = ?1 AND source >= ?2 AND seconds > 0 ORDER BY source, start_at"))?; // i18n: not shown (SQL)
    let met: Vec<(i64, i64, i64, String)> = q.query_map([user, FIRST], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    let mut visits = db.prepare("SELECT world, instance, name, start_at, seconds FROM stays WHERE source = ?1 AND start_at BETWEEN ?2 - 604800 AND ?2 AND start_at + seconds > ?2 ORDER BY start_at DESC")?; // i18n: not shown (SQL)
    let mut out = Vec::new();
    for of in met.chunk_by(|a, b| a.0 == b.0) {
        let times: Vec<Time> = of.iter().map(|m| Time { at: m.1, secs: m.2, places: Some(&m.3) }).collect();
        for ((source, at, _, places), with) in of.iter().zip(choice.times(of[0].0, &times)) {
            let Some(with) = with else { continue };
            let rows = visits.query_map([source, at], |r| {
                Ok((r.get::<_, String>(0)?, Together { location: format!("{}:{}", r.get::<_, String>(0)?, r.get::<_, String>(1)?), name: r.get(2)?, start: r.get(3)?, seconds: r.get(4)?, at: *at, with, source: *source }))
            })?;
            // Where they were is known of most: then only a visit there.
            let there = |t: &Together| places.is_empty() || places.lines().any(|p| same_place(p, &t.location));
            let in_it: Vec<Together> = rows.flatten().filter(|(world, t)| choice.visit(*source, world, t.start) && there(t)).map(|(_, t)| t).collect();
            // Two worlds at one moment: only a place could tell which.
            if in_it.iter().skip(1).all(|t| t.start != in_it[0].start) {
                out.extend(in_it.into_iter().next());
            }
        }
    }
    out.sort_by_key(|t| (t.source, t.start, t.at));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PERSON: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const WORLD: &str = "wrld_11111111-1111-1111-1111-111111111111";

    #[test]
    fn only_overlapping_time_together_and_one_row_per_stay() {
        let db = hs::Store::open_in_memory().unwrap();
        db.execute_batch(hs::SCHEMA).unwrap();
        let uid = hs::user_idx(&db, PERSON).unwrap();
        db.execute_batch(&format!(
            "
            INSERT INTO stays VALUES
            (1000,'{WORLD}',0,600,'Sunset','42~region(eu)'),
            (1001,'{WORLD}',1,599,'Sunset','42~region(eu)'),
            (1800,'{WORLD}',0,300,'Sunset','42~region(eu)'),
            (2400,'{WORLD}',0,300,'Sunset','87'),
            (4000,'{WORLD}',0,300,'Sunset','87'),
            (4000,'wrld_22222222-2222-2222-2222-222222222222',0,300,'Hill','92');
            INSERT INTO met VALUES
            ({uid},1020,0,100,''),({uid},1110,0,50,''),({uid},1300,0,400,''),
            ({uid},1022,1,578,''),({uid},1700,0,90,''),({uid},1820,0,60,''),
            ({uid},2500,2,100,''),({uid},4020,0,45,'');
            INSERT INTO places VALUES
            ({uid},1400,1,'{WORLD}:42~region(eu)',0,'Sunset'),
            ({uid},2500,0,'{WORLD}:87',0,'Sunset'),
            ({uid},3000,1,'{WORLD}:9',0,'Sunset');"
        ))
        .unwrap();
        let rows = shared(&db, PERSON).unwrap();
        assert_eq!(rows.iter().map(|r| (r.start, r.seconds)).collect::<Vec<_>>(), vec![(3000, None), (1800, Some(60)), (1000, Some(440))]);
        assert_eq!(rows[2].place.instance_id, "42~region(eu)");
        assert_eq!(rows[2].place.world_name, "Sunset");
        assert!(shared(&db, "usr_bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb").unwrap().is_empty());
    }

    /// Who was there during one visit: each once, whichever tools saw them, and no longer than the visit.
    #[test]
    fn who_was_there_during_a_visit() {
        let db = hs::Store::open_in_memory().unwrap();
        db.execute_batch(hs::SCHEMA).unwrap();
        let (a, b, c) = (hs::user_idx(&db, PERSON).unwrap(), hs::user_idx(&db, "usr_b").unwrap(), hs::user_idx(&db, "usr_c").unwrap());
        db.execute_batch(&format!(
            "INSERT INTO met VALUES ({a},1000,0,100,'Ana'),({a},1200,0,50,'Ana'),({a},1001,1,140,'Ana'),
             ({b},1300,0,9000,'Bo'),({c},3000,0,60,'Cy'),({c},900,0,50,'Cy');"
        ))
        .unwrap();
        let (there, count) = present(&db, 1000, 1600, 10).unwrap();
        let p = |id: &str, name: &str, seconds| Present { id: id.into(), name: name.into(), seconds };
        assert_eq!((there, count), (vec![p("usr_b", "Bo", 300), p(PERSON, "Ana", 150)], 2));
        assert_eq!(present(&db, 1000, 1600, 1).unwrap().1, 2, "how many, whatever is shown");
    }
}
