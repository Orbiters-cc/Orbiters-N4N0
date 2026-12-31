//! The calibrations of the person's trackers, kept for the next time: past an avatar switch, a round of VRChat, and a restart of the overlay or of
//! SteamVR. One for each set of trackers, whatever avatar is worn: it says how they sit on the person, which another avatar changes nothing of. It
//! goes only when the person calibrates again. When the trackers turn out to sit elsewhere (`orbiters_character::wear`) it is not taken up again until
//! SteamVR starts the next time: their last calibration is what they begin with.
use orbiters_character::wear::Kept;
use std::path::PathBuf;

/// More sets of trackers than anybody has.
const MOST: usize = 12;

#[derive(Debug, Default)]
pub struct Calibrations {
    /// None: only in memory.
    file: Option<PathBuf>,
    /// The latest first.
    all: Vec<Kept>,
    /// Those of them that did not hold since SteamVR started.
    over: Vec<Kept>,
}

/// What the avatar worn says of them.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The person has calibrated, or what is known of where the trackers sit has become better.
    Is(Kept),
    /// These trackers sit elsewhere than this one has them.
    Ended(Kept),
}

fn sound(k: &Kept) -> bool {
    k.eyes.is_finite() && (0.5..3.0).contains(&k.eyes) && !k.trackers.is_empty() && k.sound()
}

impl Calibrations {
    pub fn load(file: Option<PathBuf>) -> Self {
        let read = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Vec<Kept>>(&b).map_err(|e| log_warn!("the trackers' calibrations were not read: {e}", e = e)).ok()); // i18n: not shown (the log)
        let mut all = read.unwrap_or_default();
        all.retain(sound);
        Self { file, all, over: vec![] }
    }

    /// For the avatar that is made now, the likeliest first.
    pub fn all(&self) -> Vec<Kept> {
        self.all.iter().filter(|k| !self.over.contains(k)).cloned().collect()
    }

    pub fn hear(&mut self, news: News) {
        match news {
            News::Is(mut kept) => {
                if (self.all.first() == Some(&kept) && !self.over.contains(&kept)) || !sound(&kept) {
                    return;
                }
                // (One of these trackers and another more is another set: that one may be off today.)
                let of = |k: &Kept| {
                    let mut keys: Vec<u64> = k.trackers.iter().map(|t| t.key).collect();
                    keys.sort_unstable();
                    keys
                };
                let set = of(&kept);
                // (A second tracking system that is not lined up yet today is as it was.)
                for space in self.all.iter().find(|k| of(k) == set).into_iter().flat_map(|k| &k.spaces) {
                    if kept.spaces.iter().all(|s| s.0 != space.0) {
                        kept.spaces.push(*space);
                    }
                }
                self.all.retain(|k| of(k) != set);
                self.over.retain(|k| *k != kept);
                self.all.insert(0, kept);
                self.all.truncate(MOST);
            }
            News::Ended(kept) => {
                let keys: Vec<u64> = kept.trackers.iter().map(|t| t.key).collect();
                self.over = self.all.iter().filter(|k| self.over.contains(k) || k.knows(&keys) > 0).cloned().collect();
                return;
            }
        }
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let done = serde_json::to_vec(&self.all).map_err(std::io::Error::other).and_then(|b| orbiters_core::write_atomic(file, &b));
        if let Err(e) = done {
            log_warn!("the trackers' calibration was not saved: {e}", e = e); // i18n: not shown (the log)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(keys: &[u64], eyes: f32) -> Kept {
        let trackers: Vec<serde_json::Value> = keys
            .iter()
            .map(|k| serde_json::json!({ "key": k, "role": "Waist", "at": [[0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]], "view": [[0.0, 1.6, 0.0], [0.0, 0.0, 0.0, 1.0]], "yaw": 0.0, "elbows": [[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]] }))
            .collect();
        serde_json::from_value(serde_json::json!({ "eyes": eyes, "trackers": trackers, "spaces": [] })).unwrap()
    }

    #[test]
    fn a_calibration_is_there_the_next_day_and_a_new_one_takes_its_place() {
        let dir = std::env::temp_dir().join(format!("n4n0-calibrations-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("vr-calibrations.json");
        let _ = std::fs::remove_file(&file);
        let mut c = Calibrations::load(Some(file.clone()));
        assert!(c.all().is_empty());
        let (three, two) = (kept(&[1, 2, 3], 1.6), kept(&[8, 9], 1.6));
        c.hear(News::Is(three.clone()));
        c.hear(News::Is(two.clone()));
        assert_eq!(Calibrations::load(Some(file.clone())).all(), [two.clone(), three.clone()]);
        // The same trackers again, in another order: one place, the first.
        let again = kept(&[3, 1, 2], 1.62);
        c.hear(News::Is(again.clone()));
        assert_eq!(Calibrations::load(Some(file.clone())).all(), [again.clone(), two.clone()]);
        // Where its second system was is not forgotten by a day it was not lined up.
        let mut two_systems = again.clone();
        two_systems.spaces.push((7, 0.5, Default::default()));
        c.hear(News::Is(two_systems.clone()));
        c.hear(News::Is(again.clone()));
        assert_eq!(c.all(), [two_systems, two.clone()]);
        // They sit elsewhere now: nothing of them is believed any more, the other set is. The next start of SteamVR begins with the last one all the
        // same, until that turns out not to hold; and one that is made since is the one there is.
        let last = c.all()[0].clone();
        c.hear(News::Ended(again.clone()));
        assert_eq!(c.all(), [two.clone()]);
        assert_eq!(Calibrations::load(Some(file.clone())).all(), [last.clone(), two.clone()]);
        let anew = kept(&[1, 2, 3], 1.7);
        c.hear(News::Is(anew.clone()));
        assert_eq!(c.all()[0].trackers, anew.trackers);
        assert_eq!((c.all().len(), c.all()[1].clone()), (2, two));
        assert_eq!(Calibrations::load(Some(file.clone())).all(), c.all());
        // A file nobody can read is none.
        std::fs::write(&file, b"{").unwrap();
        assert!(Calibrations::load(Some(file)).all().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_makes_no_sense_is_not_taken() {
        let mut c = Calibrations::default();
        c.hear(News::Is(kept(&[], 1.6)));
        c.hear(News::Is(kept(&[1], 16.0)));
        assert!(c.all().is_empty());
        (0..20).for_each(|k| c.hear(News::Is(kept(&[k], 1.6))));
        assert_eq!(c.all().len(), MOST);
    }
}
