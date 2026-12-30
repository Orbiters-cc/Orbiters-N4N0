//! What is known of the person's trackers, kept on this computer: where each is worn, the person's height, and what of it their other
//! computers were not told yet. SlimeVR's server has its own copy in its folder; the two are brought together before it starts and after it
//! ended, and what is said here holds in between.

use orbiters_slimevr::{folder, Setup};
use orbiters_trackers::record::{self, Body, Mounting, Tracker, Word, BODY};
use orbiters_trackers::{Part, Source};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Slime trackers were added on this computer.
    pub added: bool,
    pub trackers: Vec<Tracker>,
    pub body: Option<Body>,
    /// What the server's folder was given last: what it has beside that, the server or the person did there.
    given: (Vec<Tracker>, Option<Body>),
    /// Taken away, and still in the server's folder.
    gone: BTreeSet<String>,
    /// Items changed here that the other computers were not told of.
    changed: BTreeSet<String>,
}

/// An item as the sync has it.
#[derive(Clone, Debug, Default)]
pub struct Stored {
    pub version: u64,
    /// None: never there, or run out.
    pub body: Option<Value>,
    pub deleted: bool,
    /// It would run out before long.
    pub old: bool,
}

#[derive(Debug, PartialEq)]
pub struct Write {
    pub item: String,
    pub body: Value,
    pub deleted: bool,
    pub over: u64,
}

fn item_of(serial: &str) -> String {
    record::tracker_item(serial)
}

/// The fields this N4N0 speaks for, of `from` into `to`.
fn take_over(to: &mut Tracker, from: &Tracker) {
    let more = to.mounting.take().map(|m| m.more).unwrap_or_default();
    to.mounting = from.mounting.clone().map(|m| Mounting { more: if m.more.is_empty() { more } else { m.more.clone() }, ..m });
    (to.part, to.name, to.accepted, to.compass) = (from.part.clone(), from.name.clone(), from.accepted, from.compass);
}

impl Kept {
    pub fn read(file: &Path) -> Self {
        std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn write(&self, file: &Path) -> std::io::Result<()> {
        orbiters_core::write_atomic_private(file, &serde_json::to_vec_pretty(self)?)
    }

    pub fn tracker(&self, serial: &str) -> Option<&Tracker> {
        self.trackers.iter().find(|t| t.serial == serial)
    }

    /// Changes one, made if it is not there.
    pub fn change(&mut self, serial: &str, with: impl FnOnce(&mut Tracker)) {
        let was = self.trackers.iter().position(|t| t.serial == serial);
        let at = was.unwrap_or(self.trackers.len());
        if was.is_none() {
            self.trackers.push(Tracker::new(serial, Source::Slime));
        }
        let before = self.trackers[at].clone();
        with(&mut self.trackers[at]);
        if was.is_none() || self.trackers[at] != before {
            self.gone.remove(serial);
            self.changed.insert(item_of(serial));
        }
    }

    /// Where it is worn; another one there is worn nowhere from then on, as the server has it.
    pub fn place(&mut self, serial: &str, part: Option<Part>) {
        let there: Vec<String> = self.trackers.iter().filter(|t| part.is_some() && t.serial != serial && t.part.as_ref().and_then(Word::known) == part).map(|t| t.serial.clone()).collect();
        for other in there {
            self.change(&other, |t| t.part = None);
        }
        self.change(serial, |t| t.part = part.map(Word::Known));
    }

    pub fn height(&mut self, eyes: f32) {
        let body = self.body.get_or_insert_default();
        // The bones follow from the height, as they do in the server.
        (body.eyes, body.bones) = (Some(eyes), BTreeMap::new());
        self.changed.insert(BODY.into());
    }

    pub fn remove(&mut self, serial: &str) {
        self.trackers.retain(|t| t.serial != serial);
        self.gone.insert(serial.into());
        self.changed.insert(item_of(serial));
    }

    fn records(&self) -> folder::Records {
        folder::Records { trackers: self.trackers.clone(), body: self.body.clone() }
    }

    /// What the server wrote down since it was given ours: found when it ended, or at the next start after it was cut off.
    pub fn settle(&mut self, folder: &Path) -> std::io::Result<()> {
        let given = folder::Records { trackers: self.given.0.clone(), body: self.given.1.clone() };
        let now = folder::take(folder, &given)?;
        let new: Vec<_> = now.trackers.iter().filter(|t| !given.trackers.contains(t) && !self.gone.contains(&t.serial)).collect();
        for t in new {
            self.change(&t.serial, |ours| take_over(ours, t));
        }
        if let Some(body) = now.body.clone().filter(|_| now.body != given.body) {
            let ours = self.body.get_or_insert_default();
            if (ours.eyes, &ours.bones) != (body.eyes, &body.bones) {
                (ours.eyes, ours.bones) = (body.eyes, body.bones);
                self.changed.insert(BODY.into());
            }
        }
        self.given = (now.trackers, now.body);
        Ok(())
    }

    /// Before the server starts.
    pub fn give(&mut self, setup: &Setup) -> std::io::Result<()> {
        self.settle(&setup.folder)?;
        let gone: Vec<String> = self.gone.iter().cloned().collect();
        folder::put(setup, &self.records(), &gone)?;
        self.given = (self.trackers.clone(), self.body.clone());
        self.gone.clear();
        Ok(())
    }

    /// The items there are to ask the sync for, beside those it has.
    pub fn items(&self) -> Vec<String> {
        self.trackers.iter().map(|t| item_of(&t.serial)).chain(self.body.is_some().then(|| BODY.into())).chain(self.changed.iter().cloned()).collect()
    }

    /// Takes what the other computers said and names what they are to be told. Whether something here is another now. The last
    /// change wins, item by item: one changed here is written over what is stored, and over the version that was read alone. An item that
    /// is only missing there says nothing.
    pub fn meet(&mut self, stored: &BTreeMap<String, Stored>, now_ms: i64) -> (bool, Vec<Write>) {
        let before = self.clone();
        for (item, s) in stored.iter().filter(|(item, _)| !self.changed.contains(*item)) {
            match (item.strip_prefix("tracker:"), &s.body) {
                (Some(serial), _) if s.deleted => {
                    if self.tracker(serial).is_some() {
                        self.trackers.retain(|t| t.serial != serial);
                        self.gone.insert(serial.into());
                    }
                }
                (Some(serial), Some(body)) => {
                    let Some(theirs) = record::read::<Tracker>(body).filter(|t| t.serial == serial && t.source.known() == Some(Source::Slime)) else { continue };
                    self.gone.remove(serial);
                    match self.trackers.iter_mut().find(|t| t.serial == serial) {
                        Some(ours) => *ours = theirs,
                        None => self.trackers.push(theirs),
                    }
                }
                (None, Some(body)) if item == BODY && !s.deleted => self.body = record::read(body).or(self.body.take()),
                _ => {}
            }
        }
        let mut writes = Vec::new();
        for item in self.items().into_iter().collect::<BTreeSet<_>>() {
            let known = stored.get(&item).cloned().unwrap_or_default();
            if !self.changed.contains(&item) && known.body.is_some() && !known.old {
                continue;
            }
            let on = known.body.as_ref().filter(|_| !known.deleted);
            let made = match item.strip_prefix("tracker:") {
                Some(serial) => match self.tracker(serial).cloned() {
                    Some(ours) => record::change(on, ours.clone(), |t: &mut Tracker| {
                        take_over(t, &ours);
                        t.changed = Some(now_ms);
                    }),
                    None if known.deleted || known.body.is_none() => {
                        self.changed.remove(&item);
                        continue;
                    }
                    None => {
                        writes.push(Write { item, body: Value::Null, deleted: true, over: known.version });
                        continue;
                    }
                },
                None => {
                    let Some(ours) = self.body.clone().filter(|_| item == BODY) else { continue };
                    record::change(on, ours.clone(), |b: &mut Body| (b.eyes, b.bones, b.changed) = (ours.eyes, ours.bones, Some(now_ms)))
                }
            };
            match made {
                Ok(body) => writes.push(Write { item, body, deleted: false, over: known.version }),
                // A newer N4N0's: it is not written over, and stays what it is there.
                Err(record::Newer) => drop(self.changed.remove(&item)),
            }
        }
        (*self != before, writes)
    }

    /// It was written over the version that was read.
    pub fn told(&mut self, item: &str) {
        self.changed.remove(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "udp:00:00:5e:00:53:01:0";
    const B: &str = "udp:00:00:5e:00:53:02:0";

    fn store(stored: &mut BTreeMap<String, Stored>, who: &mut Kept, writes: Vec<Write>) {
        for w in writes {
            let s = stored.entry(w.item.clone()).or_default();
            assert_eq!(s.version, w.over);
            *s = Stored { version: w.over + 1, body: Some(w.body), deleted: w.deleted, old: false };
            who.told(&w.item);
        }
    }

    fn part(k: &Kept, serial: &str) -> Option<Part> {
        k.tracker(serial)?.part.as_ref()?.known()
    }

    /// Two computers of one person: set up on one, changed on the other, removed there.
    #[test]
    fn two_computers_come_to_the_same() {
        let (mut mac, mut pc, mut stored) = (Kept::default(), Kept::default(), BTreeMap::new());
        mac.change(A, |t| t.accepted = true);
        mac.place(A, Some(Part::Hip));
        mac.change(B, |t| t.accepted = true);
        mac.height(1.64);
        let (_, writes) = mac.meet(&stored, 1);
        store(&mut stored, &mut mac, writes);
        assert!(mac.meet(&stored, 2).1.is_empty(), "told once");

        assert!(pc.meet(&stored, 3).0);
        assert_eq!((part(&pc, A), pc.trackers.len(), pc.body.as_ref().unwrap().eyes), (Some(Part::Hip), 2, Some(1.64)));
        // B goes to the waist there: A is worn nowhere. The name given here meanwhile stays: another item.
        pc.place(B, Some(Part::Hip));
        mac.change(B, |t| t.name = Some("Blue".into()));
        let (_, writes) = pc.meet(&stored, 4);
        store(&mut stored, &mut pc, writes);
        // The last change of an item wins.
        let (_, writes) = mac.meet(&stored, 5);
        assert_eq!((part(&mac, A), writes.len(), writes[0].over), (None, 1, 2));
        store(&mut stored, &mut mac, writes);

        pc.meet(&stored, 6);
        pc.remove(A);
        let (_, writes) = pc.meet(&stored, 7);
        store(&mut stored, &mut pc, writes);
        // One that ran out in the store was not taken away.
        stored.get_mut(&item_of(B)).unwrap().body = None;
        let (_, writes) = mac.meet(&stored, 8);
        assert_eq!(mac.trackers.iter().map(|t| t.serial.as_str()).collect::<Vec<_>>(), [B]);
        assert_eq!(writes.iter().map(|w| (w.item.clone(), w.deleted)).collect::<Vec<_>>(), [(item_of(B), false)]);
    }

    /// N4N0 was cut off after the server had written down where a tracker is worn.
    #[test]
    fn what_only_the_server_wrote_down_is_found_at_the_next_start() {
        let home = std::env::temp_dir().join(format!("orbiters-trackers-keep-{}", uuid::Uuid::new_v4()));
        let setup = Setup { java: "java".into(), jar: "jar".into(), folder: home.join("server"), port: 1, receivers: false };
        let mut kept = Kept::default();
        kept.change(A, |t| t.accepted = true);
        kept.change(B, |t| t.accepted = true);
        kept.give(&setup).unwrap();
        let file = setup.folder.join("config/devices.json");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut said: Value = serde_json::from_str(&text).unwrap();
        said["trackers"][A]["bodyPart"] = "HIP".into();
        std::fs::write(&file, said.to_string()).unwrap();
        // Taken away here meanwhile: the folder does not bring it back.
        kept.remove(B);
        kept.give(&setup).unwrap();
        assert_eq!((part(&kept, A), kept.trackers.len()), (Some(Part::Hip), 1));
        assert!(!std::fs::read_to_string(&file).unwrap().contains(B));
        std::fs::remove_dir_all(home).unwrap();
    }
}
