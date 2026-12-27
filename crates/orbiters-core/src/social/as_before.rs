//! The social log as Orbiters - N4N0 0.3.18-nightly.18 kept it, word for word: the whole file written for each change. For the
//! tests of the journal: what is kept must be what this keeps, and this must read what is written now.
#![allow(dead_code)]

use super::{same_visit, Entry, Kind, SeenVideo, Visit, Way, ALERT_WINDOW, ENTRIES_KEPT, PEOPLE_KEPT, PLACES_KEPT, SAME_SHOWING, VIDEOS_KEPT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// What this computer keeps for one VRChat account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Log {
    /// The VRChat account (`usr_…`) it is for.
    pub account: String,
    /// Each person's conversation, oldest first.
    #[serde(default)]
    pub entries: BTreeMap<String, Vec<Entry>>,
    /// Successful requests still awaiting an invite or a meeting. Kept in this account's file across restarts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requested: BTreeMap<String, i64>,
    /// Each person's places, oldest first.
    #[serde(default)]
    pub places: BTreeMap<String, Vec<Visit>>,
    /// The names of people met who are no friends (the friends list names the others).
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Each person's videos seen together, oldest first.
    #[serde(default)]
    pub videos: BTreeMap<String, Vec<SeenVideo>>,
    /// The people whose Orbiters messages are muted on this computer (batch 1204): nothing of theirs is kept or notified.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub muted: std::collections::BTreeSet<String>,
    /// Each conversation's newest entry the person saw (Unix seconds): what came in after it is unread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, i64>,
}

impl Log {
    pub fn new(account: &str) -> Self {
        Self { account: account.into(), ..Default::default() }
    }

    /// Adds `entry` to `person`'s conversation, once (by its id); false when it was there.
    pub fn add(&mut self, person: &str, entry: Entry) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.entries.entry(person.into()).or_default();
        if list.iter().any(|e| match (&e.kind, &entry.kind) {
            (Kind::Alert { text: a }, Kind::Alert { text: b }) => a == b && e.at.abs_diff(entry.at) <= ALERT_WINDOW,
            _ => e.id == entry.id,
        }) {
            return false;
        }
        match (&entry.way, &entry.kind) {
            (Way::Out, Kind::Request { .. }) => {
                self.requested.insert(person.into(), entry.at);
            }
            (Way::In, Kind::Invite { .. }) if self.requested.get(person).is_some_and(|at| entry.at >= *at) => {
                self.requested.remove(person);
            }
            _ => {}
        }
        let at = list.partition_point(|e| e.at <= entry.at);
        list.insert(at, entry);
        if list.len() > ENTRIES_KEPT {
            list.drain(..list.len() - ENTRIES_KEPT);
        }
        self.trim();
        true
    }

    /// Keep nearby sightings together until a different instance or a long gap.
    pub fn saw(&mut self, person: &str, visit: Visit) -> bool {
        self.merge_visit(person, visit)
    }

    pub fn merge_visit(&mut self, person: &str, visit: Visit) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.places.entry(person.to_string()).or_default();
        let i = list.partition_point(|v| v.at <= visit.at);
        let end = (i + 1).min(list.len());
        for prior in &mut list[i.saturating_sub(1)..end] {
            if same_visit(prior, &visit) {
                return combine_visit(prior, visit);
            }
        }
        if i == 0 && list.len() >= PLACES_KEPT {
            return false;
        }
        list.insert(i, visit);
        if list.len() > PLACES_KEPT {
            list.remove(0);
        }
        self.trim();
        true
    }

    /// Sort the entire incoming batch before grouping. An intervening place
    /// later in the batch can distinguish a return already seen locally.
    pub fn merge_visits(&mut self, person: &str, incoming: Vec<Visit>) -> bool {
        if incoming.is_empty() || !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.places.entry(person.to_owned()).or_default();
        let mut merged = history(list, incoming, PLACES_KEPT);
        merged.reverse();
        if *list == merged {
            return false;
        }
        *list = merged;
        self.trim();
        true
    }

    /// Notes that `person` was in the room while `video` played: false when it is the same showing already kept.
    pub fn watched(&mut self, person: &str, video: SeenVideo) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) || video.url.is_empty() {
            return false;
        }
        let list = self.videos.entry(person.into()).or_default();
        if list.iter().any(|v| v.url == video.url && v.at.abs_diff(video.at) < SAME_SHOWING as u64) {
            return false;
        }
        list.push(video);
        list.sort_by_key(|v| v.at);
        if list.len() > VIDEOS_KEPT {
            list.drain(..list.len() - VIDEOS_KEPT);
        }
        true
    }

    /// The Orbiters messages from each person newer than what the person saw of that conversation.
    pub fn unread(&self) -> BTreeMap<String, usize> {
        self.entries
            .iter()
            .filter_map(|(p, list)| {
                let seen = self.read.get(p).copied().unwrap_or(i64::MIN);
                let n = list.iter().filter(|e| e.way == Way::In && e.at > seen && matches!(e.kind, Kind::Message { .. })).count();
                (n > 0).then(|| (p.clone(), n))
            })
            .collect()
    }

    /// Marks `person`'s conversation as seen up to its newest entry: false when nothing changed.
    pub fn mark_read(&mut self, person: &str) -> bool {
        let Some(newest) = self.entries.get(person).and_then(|l| l.last()).map(|e| e.at) else { return false };
        if self.read.get(person).is_some_and(|&at| at >= newest) {
            return false;
        }
        self.read.insert(person.to_string(), newest);
        true
    }

    /// The people of the log by the time of their newest entry, newest first.
    pub fn recent(&self) -> Vec<(&str, i64)> {
        let mut out: Vec<(&str, i64)> = self.entries.iter().filter_map(|(p, e)| Some((p.as_str(), e.last()?.at))).collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        out
    }

    /// Keeps [`PEOPLE_KEPT`] people: those whose newest entry or place is oldest go first.
    fn trim(&mut self) {
        let people = self.entries.len().max(self.places.len());
        if people <= PEOPLE_KEPT {
            return;
        }
        let mut last: BTreeMap<&str, i64> = BTreeMap::new();
        for (p, e) in &self.entries {
            last.insert(p, e.last().map_or(0, |e| e.at));
        }
        for (p, v) in &self.places {
            let at = v.last().map_or(0, |v| v.at);
            let slot = last.entry(p).or_insert(at);
            *slot = (*slot).max(at);
        }
        let mut order: Vec<(String, i64)> = last.into_iter().map(|(p, at)| (p.to_string(), at)).collect();
        order.sort_by_key(|(_, at)| *at);
        let extra = order.len().saturating_sub(PEOPLE_KEPT);
        for (p, _) in order.into_iter().take(extra) {
            self.entries.remove(&p);
            self.places.remove(&p);
            self.names.remove(&p);
            self.videos.remove(&p);
            self.read.remove(&p);
        }
    }
}

pub(crate) fn combine_visit(kept: &mut Visit, v: Visit) -> bool {
    let changed = v.at < kept.at || (v.together && !kept.together) || (kept.place.world_name.is_empty() && !v.place.world_name.is_empty());
    kept.at = kept.at.min(v.at);
    kept.together |= v.together;
    if kept.place.world_name.is_empty() {
        kept.place.world_name = v.place.world_name;
    }
    changed
}

/// Sort before combining so that a stop elsewhere separates two visits to the same instance.
pub fn history(own: &[Visit], mut others: Vec<Visit>, most: usize) -> Vec<Visit> {
    others.extend_from_slice(own);
    others.sort_by(|a, b| (a.at, &a.place.world_id, &a.place.instance_id).cmp(&(b.at, &b.place.world_id, &b.place.instance_id)));
    let mut all: Vec<Visit> = Vec::new();
    // Walk newest first as the SQL reader does. combine_visit keeps the
    // earlier timestamp, so each gap is measured between adjacent sightings.
    for v in others.into_iter().rev() {
        if let Some(last) = all.last_mut().filter(|last| same_visit(last, &v)) {
            combine_visit(last, v);
        } else {
            all.push(v);
        }
    }
    all.truncate(most);
    all
}

/// The account's log as kept (a new one when none is, or it cannot be read).
pub fn load(path: &Path, account: &str) -> Log {
    let Ok(bytes) = std::fs::read(path) else { return Log::new(account) };
    match serde_json::from_slice::<Log>(&bytes) {
        Ok(mut log) if log.account == account => {
            for list in log.places.values_mut() {
                *list = history(&[], std::mem::take(list), PLACES_KEPT);
                list.reverse();
            }
            for list in log.entries.values_mut() {
                let mut alerts = BTreeMap::<String, i64>::new();
                list.retain(|entry| {
                    if let Kind::Alert { text } = &entry.kind {
                        if alerts.get(text).is_some_and(|at| at.abs_diff(entry.at) <= ALERT_WINDOW) {
                            return false;
                        }
                        alerts.insert(text.clone(), entry.at);
                    }
                    true
                });
            }
            log
        }
        Ok(_) => Log::new(account),
        Err(_) => {
            // Written by a newer build (or damaged): set aside whole, never written over by the next save (review 1204 #6).
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let aside = path.with_extension(format!("unreadable-{stamp}.json"));
            if let Err(e) = std::fs::rename(path, &aside) {
                crate::log_warn!("social: {path} could not be set aside ({e})", path = path.display(), e = e); // i18n: not shown (the log)
            }
            Log::new(account)
        }
    }
}

/// Keeps the log, whole or not at all (a temporary file put in its place).
pub fn save(path: &Path, log: &Log) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(log).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, path)
}
