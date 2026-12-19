//! What the world's movement model learnt that outlives one estimate (batch 1227, translate-turns): VRChat's turning centre for
//! each avatar, how fast VRChat's smooth turn goes, and the eyes anchor's lead (the headset's). Before, translation began a new
//! [`crate::motion::Locomotion`] at each start and the 3D view's world motion another, each learning from nothing: in the owner's
//! session of 2026-12-17 the turning centre was never learnt after 974 degrees of stick turns, and 138 of the log's lines of the
//! lead said the unlearnt -11 ms.
//!
//! One [`Store`] for the process (`shared()`), kept in a small file of numbers only (no avatar id, no name: an avatar is told by its
//! eye height to the centimetre, as VRChat says it over OSC). Both users of the model (live translation, a 3D capture following the
//! world) read it as they start an estimate or an avatar is worn, and write what they learnt as they go.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What one avatar (or the headset, for the lead) taught.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Learnt {
    /// VRChat's turning centre from the eyes in the head's frame, `[right, up, back]` room metres ([`crate::fuse::TurnPivot`]).
    #[serde(default)]
    pub pivot: Option<[f32; 3]>,
    #[serde(default)]
    pub pivot_pairs: u32,
    /// VRChat's smooth turn against [`crate::motion::TURNS_PER_S`].
    #[serde(default)]
    pub turn_gain: Option<f32>,
    /// The eyes anchor's lead (seconds): the headset's, kept apart from the avatars'.
    #[serde(default)]
    pub lead_s: Option<f32>,
    /// For an avatar that taught nothing yet: the centre the person's other avatars turn about, `[right, back]` (their median).
    /// Not kept: [`Store::get`] works it out.
    #[serde(skip)]
    pub prior: Option<[f32; 2]>,
}

/// The avatars' and the headset's, as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    /// Format.
    #[serde(default)]
    pub v: u32,
    /// By avatar: its eye height in centimetres ([`avatar_key`]).
    #[serde(default)]
    pub avatars: BTreeMap<String, Learnt>,
    /// The headset's lead (seconds).
    #[serde(default)]
    pub lead_s: Option<f32>,
}

/// At most this many avatars kept (the oldest key alphabetically goes: there is no clock in the file).
const MOST_AVATARS: usize = 64;

/// An avatar's key: its eye height in the world, to the centimetre; `"?"` when VRChat has not said it.
pub fn avatar_key(eye_height: Option<f32>) -> String {
    match eye_height.filter(|h| h.is_finite() && *h > 0.05) {
        Some(h) => format!("{}", (h * 100.0).round() as i64),
        None => "?".into(),
    }
}

impl Store {
    /// What to start an estimate with for `avatar`: its centre and turn, the headset's lead.
    pub fn get(&self, avatar: &str) -> Learnt {
        let mut l = self.avatars.get(avatar).copied().unwrap_or_default();
        l.lead_s = self.lead_s;
        if l.pivot.is_none() {
            l.prior = self.others_centre(avatar);
        }
        l
    }

    /// The median centre of the avatars other than `avatar` that taught one. An avatar is fitted to the person wearing it, so
    /// its root is about as far behind the person's eyes whatever the avatar (room metres, [`crate::fuse::PIVOT_PRIOR`]): a
    /// new avatar's first turns are better about the person's own centre than about everyone's.
    fn others_centre(&self, avatar: &str) -> Option<[f32; 2]> {
        let (mut right, mut back): (Vec<f32>, Vec<f32>) =
            self.avatars.iter().filter(|(k, _)| k.as_str() != avatar).filter_map(|(_, l)| l.pivot).map(|p| (p[0], p[2])).unzip();
        if right.is_empty() {
            return None;
        }
        let median = |v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let n = v.len();
            if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) }
        };
        Some([median(&mut right), median(&mut back)])
    }

    /// What an estimate learnt for `avatar`. Returns whether anything changed (worth writing).
    pub fn put(&mut self, avatar: &str, learnt: Learnt) -> bool {
        let mut changed = false;
        if let Some(lead) = learnt.lead_s.filter(|l| l.is_finite()) {
            if self.lead_s.is_none_or(|old| (old - lead).abs() > 0.001) {
                self.lead_s = Some(lead);
                changed = true;
            }
        }
        if learnt.pivot.is_none() && learnt.turn_gain.is_none() {
            return changed;
        }
        let entry = self.avatars.entry(avatar.to_string()).or_default();
        let before = *entry;
        if let Some(p) = learnt.pivot.filter(|p| p.iter().all(|v| v.is_finite())) {
            entry.pivot = Some(p);
            entry.pivot_pairs = learnt.pivot_pairs;
        }
        if let Some(g) = learnt.turn_gain.filter(|g| g.is_finite()) {
            entry.turn_gain = Some(g);
        }
        entry.lead_s = None;
        let moved = |a: Option<[f32; 3]>, b: Option<[f32; 3]>| match (a, b) {
            (Some(a), Some(b)) => a.iter().zip(b).any(|(x, y)| (x - y).abs() > 0.002),
            (a, b) => a.is_some() != b.is_some(),
        };
        let gain_changed = match (before.turn_gain, entry.turn_gain) {
            (Some(a), Some(b)) => (a - b).abs() > 0.005,
            (a, b) => a.is_some() != b.is_some(),
        };
        changed |= moved(before.pivot, entry.pivot) || gain_changed;
        while self.avatars.len() > MOST_AVATARS {
            let first = self.avatars.keys().next().cloned();
            if let Some(k) = first {
                self.avatars.remove(&k);
            }
        }
        changed
    }

    /// Read from `path` (a missing or unreadable file is an empty store).
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Written to `path` (through a file beside it, renamed over).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string(&Store { v: 1, ..self.clone() }).map_err(std::io::Error::other)?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(".new");
        let temp = PathBuf::from(temp);
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, path)
    }
}

/// The process's store and where it is kept (set once by the program: [`shared_at`]); without a place, kept in memory only.
static SHARED: Mutex<Option<(Store, Option<PathBuf>)>> = Mutex::new(None);

/// Keeps the store at `path` from now on (read at once).
pub fn shared_at(path: PathBuf) {
    let store = Store::load(&path);
    if let Ok(mut s) = SHARED.lock() {
        *s = Some((store, Some(path)));
    }
}

/// What to start with for `avatar`.
pub fn shared_get(avatar: &str) -> Learnt {
    SHARED.lock().ok().and_then(|s| s.as_ref().map(|(store, _)| store.get(avatar))).unwrap_or_default()
}

/// What an estimate learnt for `avatar`, kept (written when it changed).
pub fn shared_put(avatar: &str, learnt: Learnt) {
    let Ok(mut s) = SHARED.lock() else { return };
    let (store, path) = s.get_or_insert_with(|| (Store::default(), None));
    if store.put(avatar, learnt) {
        if let Some(path) = path.as_ref() {
            let _ = store.save(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_avatar_starts_about_the_person_s_own_centre() {
        let mut store = Store::default();
        assert_eq!(store.get("150").prior, None);
        let taught = |back: f32| Learnt { pivot: Some([0.01, -0.1, back]), pivot_pairs: 20, ..Default::default() };
        store.put("120", taught(0.15));
        store.put("163", taught(0.16));
        store.put("180", taught(0.30));
        // A new one: the others' median; one that taught its own keeps its own, and is not its own prior.
        assert_eq!(store.get("150").prior, Some([0.01, 0.16]));
        assert_eq!(store.get("163").prior, None);
        assert_eq!(store.get("163").pivot, Some([0.01, -0.1, 0.16]));
    }

    #[test]
    fn an_avatar_is_its_eye_height_to_the_centimetre() {
        assert_eq!(avatar_key(Some(1.634)), "163");
        assert_eq!(avatar_key(None), "?");
        assert_eq!(avatar_key(Some(f32::NAN)), "?");
    }

    #[test]
    fn what_one_avatar_taught_comes_back_for_it_and_the_lead_for_all() {
        let mut s = Store::default();
        assert!(s.put("163", Learnt { pivot: Some([0.0, -0.1, 0.13]), pivot_pairs: 9, turn_gain: Some(1.08), lead_s: Some(0.031), prior: None }));
        assert!(!s.put("163", Learnt { pivot: Some([0.0, -0.1, 0.1305]), pivot_pairs: 10, turn_gain: Some(1.08), lead_s: Some(0.0312), prior: None }), "no change worth writing");
        let back = s.get("163");
        assert_eq!(back.pivot, Some([0.0, -0.1, 0.1305]));
        assert_eq!(back.turn_gain, Some(1.08));
        let other = s.get("120");
        assert_eq!((other.pivot, other.lead_s), (None, Some(0.031)));
    }

    #[test]
    fn the_store_is_numbers_in_a_file_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("orbiters-learnt-{}", std::process::id()));
        let path = dir.join("turn-model.json");
        let mut s = Store::default();
        s.put("150", Learnt { pivot: Some([0.01, -0.09, 0.12]), pivot_pairs: 7, ..Default::default() });
        s.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"150\"") && !text.contains("avtr_"), "{text}");
        let back = Store::load(&path);
        assert_eq!(back.get("150").pivot, Some([0.01, -0.09, 0.12]));
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(Store::load(Path::new("Z:/nowhere/at/all.json")), Store::default());
    }
}
