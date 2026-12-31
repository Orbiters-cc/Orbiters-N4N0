//! Bridge the files owned by the log watcher. Only the watcher writes them.
//! Reading a page twice (including after a crash) is idempotent.
use anyhow::Result;
use orbiters_core::{history_store, social, video_history as video, visited};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Serialize, Deserialize)]
enum Activity {
    Name(String),
    Place(social::Visit),
    Video(social::SeenVideo),
    Event(social::Entry),
}

/// What a pass handed to the store, for the next one to hand over only what is new since. Kept in memory alone: the first pass after a start
/// is a whole one.
pub(crate) struct Given {
    /// What the store was marked with (`device_given`), in the pass's own transaction: one put back to before it has another mark, whatever its
    /// numbers have come up to since, and whether or not the watermark's file was put back with it.
    mark: String,
    /// The store's last change then. A row changed after it, by another computer, is handed over again.
    seq: i64,
    /// Each row as it was given.
    rows: HashSet<u64>,
}

fn sum(row: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    row.hash(&mut h);
    h.finish()
}

/// The keys of the rows the store changed after `seq`: none when one was deleted, as an older place may then have its room again.
fn touched(db: &Connection, seq: i64) -> Result<Option<HashSet<u64>>> {
    let mut stmt = db.prepare("SELECT kind,k,v IS NULL FROM device_changes WHERE seq>? AND kind IN ('device_visits','device_plays','device_social')")?; // i18n: not shown (SQL or diagnostic)
    let mut rows = stmt.query([seq])?;
    let mut out = HashSet::new();
    while let Some(row) = rows.next()? {
        let (kind, key, deleted): (String, String, bool) = (row.get(0)?, row.get(1)?, row.get(2)?);
        if deleted {
            return Ok(None);
        }
        out.insert(match kind.as_str() {
            "device_visits" => sum(serde_json::from_str::<(String, i64)>(&key)?),
            "device_plays" => sum(serde_json::from_str::<[String; 1]>(&key)?),
            _ => sum(serde_json::from_str::<[String; 2]>(&key)?),
        });
    }
    Ok(Some(out))
}

/// Hands the three logs to the store: whole, or what `last` had not and what the store changed since. Either way the store ends the same: what
/// was given and not changed there would change nothing, and a place it let go for newer ones would only be let go again.
pub(crate) fn publish(db: &mut Connection, worlds: &visited::History, videos: &video::History, friends: Option<&social::Log>, last: Option<Given>) -> Result<Given> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mark: String = tx.query_row("SELECT mark FROM device_given", [], |r| r.get(0))?; // i18n: not shown (SQL or diagnostic)
    let again = match &last {
        Some(g) if g.mark == mark => touched(&tx, g.seq)?,
        _ => None,
    };
    let last = last.zip(again);
    let mut rows = HashSet::with_capacity(last.as_ref().map_or(0, |(g, _)| g.rows.len()));
    let mut new = |key: u64, row: u64| {
        rows.insert(row);
        last.as_ref().is_none_or(|(g, again)| !g.rows.contains(&row) || again.contains(&key))
    };
    {
        let instances: HashMap<_, _> = worlds.instances.iter().map(|v| ((&v.world_id, v.at), &v.instance)).collect();
        let mut stmt=tx.prepare("INSERT INTO device_visits VALUES(?,?,?,?) ON CONFLICT(world,at) DO UPDATE SET name=coalesce(nullif(excluded.name,''),name),instance=coalesce(nullif(excluded.instance,''),instance) WHERE (name='' AND excluded.name!='') OR (instance='' AND excluded.instance!='')")?; // i18n: not shown (SQL or diagnostic)
        for (id, w) in &worlds.worlds {
            for at in &w.visits {
                let location = instances.get(&(id, *at)).map_or("", |s| s.as_str());
                let (at, name) = (i64::try_from(*at)?, w.name.as_deref().unwrap_or_default());
                if new(sum((id, at)), sum((id, at, name, location))) {
                    stmt.execute(params![id, at, name, location])?;
                }
            }
        }
        let mut stmt=tx.prepare("INSERT INTO device_plays VALUES(?,?) ON CONFLICT(canonical) DO UPDATE SET played=excluded.played WHERE played!=excluded.played AND json_extract(played,'$.last')<=json_extract(excluded.played,'$.last')")?; // i18n: not shown (SQL or diagnostic)
        for v in &videos.videos {
            if video::openable(&v.url) {
                let (canonical, played) = (video::canonical(&v.url), serde_json::to_string(v)?);
                if new(sum([&canonical]), sum((&canonical, &played))) {
                    stmt.execute(params![canonical, played])?;
                }
            }
        }
        if let Some(log) = friends {
            let mut stmt = tx.prepare("INSERT INTO device_social VALUES(?,?,?) ON CONFLICT(person,event) DO NOTHING")?; // i18n: not shown (SQL or diagnostic)
            // A row there is never written over: its key alone says whether it was given.
            let mut put = |id: &str, key: String, value: &dyn Fn() -> Activity| -> Result<()> {
                let row = sum([id, &key]);
                if new(row, row) {
                    stmt.execute(params![id, key, serde_json::to_string(&value())?])?;
                }
                Ok(())
            };
            for (id, name) in &log.names {
                put(id, "name".into(), &|| Activity::Name(name.clone()))?;
            }
            for (id, list) in &log.places {
                for v in list {
                    put(id, format!("p:{}:{}:{}", v.at, v.place.world_id, v.place.instance_id), &|| {
                        let mut v = v.clone();
                        v.place.world_picture.clear();
                        Activity::Place(v)
                    })?;
                }
            }
            for (id, list) in &log.videos {
                for v in list {
                    put(id, format!("v:{}:{}", v.at, video::canonical(&v.url)), &|| Activity::Video(v.clone()))?;
                }
            }
            for (id, list) in &log.entries {
                for e in list {
                    if matches!(e.kind, social::Kind::Boop { .. } | social::Kind::Alert { .. }) {
                        put(id, format!("e:{}", e.id), &|| Activity::Event(e.clone()))?;
                    }
                }
            }
        }
    }
    super::store::trim_places(&tx)?;
    // Marked anew when the store has moved since its last mark, by this pass or by anyone: with nothing new, nothing is written.
    tx.execute(
        "UPDATE device_given SET mark=lower(hex(randomblob(16))),seq=(SELECT coalesce(max(seq),0) FROM device_changes) -- i18n: not shown (SQL)
        WHERE seq!=(SELECT coalesce(max(seq),0) FROM device_changes)",
        [],
    )?;
    let (mark, seq) = tx.query_row("SELECT mark,seq FROM device_given", [], |r| Ok((r.get(0)?, r.get(1)?)))?; // i18n: not shown (SQL or diagnostic)
    tx.commit()?;
    Ok(Given { mark, seq, rows })
}

#[derive(Default)]
pub struct Delta {
    pub(crate) next: i64,
    visits: Vec<(String, u64, String, String)>,
    videos: Vec<video::Played>,
    activity: Vec<(String, Activity)>,
}

impl Delta {
    pub fn merge(&self, visits: &mut visited::History, videos: &mut video::History) -> (bool, bool) {
        let mut changed = false;
        for (id, at, name, instance) in &self.visits {
            changed |= visits.merge_visit(id, *at, name, instance);
        }
        (changed, videos.merge_plays(&self.videos))
    }
    pub fn has_activity(&self) -> bool {
        !self.activity.is_empty()
    }
    pub fn merge_activity(&self, log: &mut social::Log) -> bool {
        let mut changed = false;
        let mut places = HashMap::<&str, Vec<social::Visit>>::new();
        for (id, a) in &self.activity {
            if !orbiters_core::vrchat_accounts::is_user_id(id) {
                continue;
            }
            changed |= match a {
                Activity::Name(name) if !log.names.contains_key(id) => log.name(id, name),
                Activity::Place(v) => {
                    let mut v = v.clone();
                    v.place.world_picture.clear();
                    places.entry(id).or_default().push(v);
                    continue;
                }
                Activity::Video(v) if video::openable(&v.url) => log.watched(id, v.clone()),
                Activity::Event(e) if matches!(e.kind, social::Kind::Boop { .. } | social::Kind::Alert { .. }) => log.add(id, e.clone()),
                _ => false,
            };
        }
        for (id, visits) in places {
            changed |= log.merge_visits(id, visits);
        }
        changed
    }
}

pub(crate) fn read(db: &Connection, after: i64) -> Result<Delta> {
    let mut out = Delta { next: after, ..Default::default() };
    let mut stmt =
        db.prepare("SELECT seq,kind,k,v FROM device_changes WHERE seq>? AND kind IN ('device_visits','device_plays','device_social') ORDER BY seq LIMIT 4096")?; // i18n: not shown (SQL or diagnostic)
    let mut rows = stmt.query([after])?;
    while let Some(row) = rows.next()? {
        out.next = row.get(0)?;
        let kind: String = row.get(1)?;
        let key: String = row.get(2)?;
        let Some(value) = row.get::<_, Option<String>>(3)? else { continue };
        match kind.as_str() {
            "device_visits" => {
                let (world, at) = serde_json::from_str(&key)?;
                let (name, instance) = serde_json::from_str(&value)?;
                out.visits.push((world, at, name, instance));
            }
            "device_plays" => {
                let [json]: [String; 1] = serde_json::from_str(&value)?;
                out.videos.push(serde_json::from_str(&json)?);
            }
            "device_social" => {
                let [id, _]: [String; 2] = serde_json::from_str(&key)?;
                let [json]: [String; 1] = serde_json::from_str(&value)?;
                out.activity.push((id, serde_json::from_str(&json)?));
            }
            _ => {}
        }
    }
    out.activity.sort_by_key(|(_, a)| match a {
        Activity::Place(v) => v.at,
        Activity::Event(e) => e.at,
        _ => i64::MIN,
    });
    Ok(out)
}

type Stamp = (String, bool, [Option<(SystemTime, u64)>; 4]);

/// The files read here, each with its time and size. The social log's journal counts too: between two whole writes only it changes.
pub(crate) fn stamps(files: &[PathBuf; 4]) -> [Option<(SystemTime, u64)>; 4] {
    files.each_ref().map(|p| p.metadata().and_then(|m| Ok((m.modified()?, m.len()))).ok())
}

/// Whether a file lost something since. (The journal does each time it is put into its file, once it is long.)
fn shorter(before: &[Option<(SystemTime, u64)>; 4], now: &[Option<(SystemTime, u64)>; 4]) -> bool {
    before.iter().zip(now).any(|(b, n)| b.map_or(0, |b| b.1) > n.map_or(0, |n| n.1))
}

#[derive(Default)]
pub struct Watcher {
    previous: Option<Stamp>,
    after: i64,
    pending: Option<std::sync::mpsc::Receiver<(Stamp, Delta, Option<Given>)>>,
}

impl Watcher {
    /// Called on the watcher's ten-second beat. File reads and SQL run off that thread.
    pub fn poll(&mut self, account: &str, single: bool) -> Option<Delta> {
        let mut result = None;
        // Goes from one pass to the next with its answer: one that fails, or ends under another account or setting, leaves none, and the next is whole.
        let mut given = None;
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok((stamp, mut delta, was)) if stamp.0 == account && stamp.1 == single => {
                    self.after = delta.next;
                    self.previous = Some(stamp);
                    given = was;
                    if !single {
                        delta.visits.clear();
                        delta.videos.clear();
                    }
                    result = Some(delta);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.pending = Some(rx);
                    return None;
                }
                _ => {}
            }
        }
        let after = if self.previous.as_ref().is_some_and(|s| s.0 == account && s.1 == single) { self.after } else { 0 };
        let previous = self.previous.clone();
        let account = account.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new().name("library-history".into()).spawn(move || {
            let work = || -> Result<()> {
                let log = social::file(&account);
                let files = [visited::history_file(), video::history_file(), social::journal_file(&log), log];
                let stamp = (account.clone(), single, stamps(&files));
                let mut db = history_store::open_account(&account)?;
                super::store::setup(&mut db)?;
                if Some(&stamp) != previous.as_ref() {
                    let worlds = if single { visited::History::load(&files[0]) } else { Default::default() };
                    let videos = if single { video::History::load(&files[1]) } else { Default::default() };
                    let friends = social::load(&files[3], &account);
                    // A file shorter than it was, or gone: whole.
                    let last = given.take().filter(|_| previous.as_ref().is_some_and(|p| !shorter(&p.2, &stamp.2)));
                    given = Some(publish(&mut db, &worlds, &videos, Some(&friends), last)?);
                }
                let _ = tx.send((stamp, read(&db, after)?, given));
                Ok(())
            };
            if let Err(e) = work() {
                orbiters_core::log_warn!("devices: library history will retry ({cause})", cause = super::cause(&e)); // i18n: not shown (SQL or diagnostic)
            }
        });
        result
    }
}
