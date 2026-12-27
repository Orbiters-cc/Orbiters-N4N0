//! Bridge the files owned by the log watcher. Only the watcher writes them.
//! Reading a page twice (including after a crash) is idempotent.
use anyhow::Result;
use orbiters_core::{history_store, social, video_history as video, visited};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Serialize, Deserialize)]
enum Activity {
    Name(String),
    Place(social::Visit),
    Video(social::SeenVideo),
    Event(social::Entry),
}

pub(crate) fn publish(db: &mut Connection, worlds: &visited::History, videos: &video::History, friends: Option<&social::Log>) -> Result<()> {
    let tx = db.transaction()?;
    {
        let instances: HashMap<_, _> = worlds.instances.iter().map(|v| ((&v.world_id, v.at), &v.instance)).collect();
        let mut stmt=tx.prepare("INSERT INTO device_visits VALUES(?,?,?,?) ON CONFLICT(world,at) DO UPDATE SET name=coalesce(nullif(excluded.name,''),name),instance=coalesce(nullif(excluded.instance,''),instance) WHERE (name='' AND excluded.name!='') OR (instance='' AND excluded.instance!='')")?; // i18n: not shown (SQL or diagnostic)
        for (id, w) in &worlds.worlds {
            for at in &w.visits {
                let location = instances.get(&(id, *at)).map_or("", |s| s.as_str());
                stmt.execute(params![id, i64::try_from(*at)?, w.name.as_deref().unwrap_or_default(), location])?;
            }
        }
        let mut stmt=tx.prepare("INSERT INTO device_plays VALUES(?,?) ON CONFLICT(canonical) DO UPDATE SET played=excluded.played WHERE played!=excluded.played AND json_extract(played,'$.last')<=json_extract(excluded.played,'$.last')")?; // i18n: not shown (SQL or diagnostic)
        for v in &videos.videos {
            if video::openable(&v.url) {
                stmt.execute(params![video::canonical(&v.url), serde_json::to_string(v)?])?;
            }
        }
        if let Some(log) = friends {
            let mut stmt = tx.prepare("INSERT INTO device_social VALUES(?,?,?) ON CONFLICT(person,event) DO NOTHING")?; // i18n: not shown (SQL or diagnostic)
            let mut put = |id: &str, key: String, value: Activity| -> Result<()> {
                stmt.execute(params![id, key, serde_json::to_string(&value)?])?;
                Ok(())
            };
            for (id, name) in &log.names {
                put(id, "name".into(), Activity::Name(name.clone()))?;
            }
            for (id, list) in &log.places {
                for v in list {
                    let mut v = v.clone();
                    v.place.world_picture.clear();
                    put(id, format!("p:{}:{}:{}", v.at, v.place.world_id, v.place.instance_id), Activity::Place(v))?;
                }
            }
            for (id, list) in &log.videos {
                for v in list {
                    put(id, format!("v:{}:{}", v.at, video::canonical(&v.url)), Activity::Video(v.clone()))?;
                }
            }
            for (id, list) in &log.entries {
                for e in list {
                    if matches!(e.kind, social::Kind::Boop { .. } | social::Kind::Alert { .. }) {
                        put(id, format!("e:{}", e.id), Activity::Event(e.clone()))?;
                    }
                }
            }
        }
    }
    super::store::trim_places(&tx)?;
    tx.commit()?;
    Ok(())
}

#[derive(Default)]
pub struct Delta {
    next: i64,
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

#[derive(Default)]
pub struct Watcher {
    previous: Option<Stamp>,
    after: i64,
    pending: Option<std::sync::mpsc::Receiver<(Stamp, Delta)>>,
}

impl Watcher {
    /// Called on the watcher's ten-second beat. File reads and SQL run off that thread.
    pub fn poll(&mut self, account: &str, single: bool) -> Option<Delta> {
        let mut result = None;
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok((stamp, mut delta)) if stamp.0 == account && stamp.1 == single => {
                    self.after = delta.next;
                    self.previous = Some(stamp);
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
                    publish(&mut db, &worlds, &videos, Some(&friends))?;
                }
                let _ = tx.send((stamp, read(&db, after)?));
                Ok(())
            };
            if let Err(e) = work() {
                orbiters_core::log_warn!("devices: library history will retry ({cause})", cause = super::cause(&e)); // i18n: not shown (SQL or diagnostic)
            }
        });
        result
    }
}
