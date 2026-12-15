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
         WHERE m.user_idx = ?1 AND m.start_at < s.start_at + s.seconds AND m.seconds > 0
         AND NOT EXISTS (SELECT 1 FROM stays alt WHERE alt.start_at=s.start_at AND alt.source=s.source
                         AND alt.world<>s.world AND m.start_at < alt.start_at + alt.seconds)
         ORDER BY m.source, s.start_at, m.start_at",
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
        let Some(place) = crate::launcher_feed::place(&location, &row.get::<_, String>(2)?) else { continue };
        let visit = visits.entry(key).or_insert(SharedVisit { place, start, end: Some(end), seconds: None });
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
}
