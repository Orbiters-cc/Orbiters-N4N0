//! Shared stays read from the account store. The log follower backfills retained logs, including
//! runs without Orbiters. A friends-list location alone is never evidence that two people met.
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

fn shared(db: &hs::Store, person: &str) -> rusqlite::Result<Vec<SharedVisit>> {
    let Some(user) = hs::find_user(db, person) else { return Ok(Vec::new()) };
    // Seek backwards from each indexed meeting into the stays primary key. Never pair an
    // unbounded stay with a later meeting, or a meeting with a different recorder's world.
    let mut query = db.prepare(
        "SELECT s.world, s.instance, s.name, s.start_at, s.seconds, m.start_at, m.seconds, m.source
         FROM met m JOIN stays s ON s.source = m.source AND s.start_at = (
            SELECT x.start_at FROM stays x WHERE x.start_at <= m.start_at AND x.source = m.source
            ORDER BY x.start_at DESC LIMIT 1)
         WHERE m.user_idx = ?1 AND m.start_at < s.start_at + s.seconds AND m.seconds > 0
         ORDER BY m.source, s.start_at, m.start_at" // i18n: not shown (SQL)
    )?;
    let mut rows = query.query([user])?;
    // Each recorder has its own join time. Prefer the app's key when another recorder
    // saw the same visit, but keep distinct visits to the very same instance.
    let mut visits: BTreeMap<(String, i64), SharedVisit> = BTreeMap::new();
    let mut previous = None;
    let mut until = 0;
    while let Some(row) = rows.next()? {
        let location = format!("{}:{}", row.get::<_, String>(0)?, row.get::<_, String>(1)?);
        let start = row.get::<_, i64>(3)?;
        let end = start.saturating_add(row.get(4)?);
        let at = row.get::<_, i64>(5)?;
        let left = at.saturating_add(row.get(6)?).min(end);
        let source = row.get::<_, i64>(7)?;
        let key = (location.clone(), start);
        if previous.as_ref() != Some(&(source, key.clone())) {
            previous = Some((source, key.clone()));
            until = start;
            if source != hs::Source::N4n0 as i64 && visits.range((location.clone(), start - crate::my_history::SAME_VISIT)..=(location.clone(), start + crate::my_history::SAME_VISIT)).any(|(_, v)| v.start < end && v.end.is_some_and(|e| e > start)) {
                until = end;
                continue;
            }
        }
        let seconds = left - at.max(until);
        if seconds <= 0 { continue; }
        until = left;
        let Some(place) = crate::launcher_feed::place(&location, &row.get::<_, String>(2)?) else {continue};
        let visit = visits.entry(key).or_insert(SharedVisit {place, start, end: Some(end), seconds: None});
        visit.seconds = Some(visit.seconds.unwrap_or_default() + seconds);
    }
    // Older recorded encounters can have an exact location but no reliable leave time.
    // Keep them without inventing a duration. Live observations may begin mid-stay.
    let mut q = db.prepare("SELECT at, location, world_name FROM places WHERE user_idx=?1 AND together=1 ORDER BY at")?; // i18n: not shown (SQL)
    let mut rows = q.query([user])?;
    while let Some(row) = rows.next()? {
        let at: i64 = row.get(0)?;
        let location: String = row.get(1)?;
        let before = visits.range((location.clone(), i64::MIN)..=(location.clone(), at)).next_back();
        if before.is_some_and(|(_,v)| at <= v.end.unwrap_or(v.start + crate::my_history::SAME_VISIT)) { continue; }
        if visits.range((location.clone(), at)..=(location.clone(), at + crate::my_history::SAME_VISIT)).next().is_some() {continue;}
        let Some(place) = crate::launcher_feed::place(&location, &row.get::<_, String>(2)?) else {continue};
        visits.insert((location, at), SharedVisit {place, start:at, end:None, seconds:None});
    }
    let mut out: Vec<_> = visits.into_values().collect();
    out.sort_by_key(|v| std::cmp::Reverse(v.start));
    Ok(out)
}
