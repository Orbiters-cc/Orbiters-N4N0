//! What of an avatar swings by itself, by names a person knows: its tail, its ears, its hair, what it wears. Each can be held still, as
//! some misbehave here that do not in the game.
use crate::format::Character;
use crate::measure::words;
use crate::physdata::PhysBoneSettings;
use crate::rig::Rig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Swing {
    Tail,
    Ears,
    Hair,
    /// A skirt, a coat, straps.
    Clothes,
    /// The body itself: chest, belly, thighs.
    Body,
    /// What no name says.
    #[default]
    Other,
}

impl Swing {
    pub const ALL: [Self; 6] = [Self::Tail, Self::Ears, Self::Hair, Self::Clothes, Self::Body, Self::Other];

    /// Of its own name, else of what it hangs from, up to the figure's own bone.
    pub fn of(p: &PhysBoneSettings, c: &Character, rig: &Rig) -> Self {
        let s = &c.skeleton;
        let human = |i: usize| c.humanoid.iter().any(|h| h.1 == i);
        // (What hangs from the head itself, hair, holds the ears too: it is not them.)
        let near = |i: usize| s.under(p.root, i) || (!human(p.root) && s.under(i, p.root));
        if rig.tails.iter().any(|t| near(t[0])) {
            return Self::Tail;
        }
        if rig.ear_turns().any(near) {
            return Self::Ears;
        }
        // (The component can be on an object of its own, whose name says it best.)
        let up = std::iter::successors(Some(p.root), |&i| s.parent(i)).take_while(|&i| !human(i)).map(|i| s.names[i].as_str());
        let named = up.chain([p.object.as_str()]).find_map(|name| words(name).iter().find_map(|w| Self::called(w)));
        named.unwrap_or_default()
    }

    fn called(word: &str) -> Option<Self> {
        const WORDS: [(Swing, &[&str]); 5] = [
            (Swing::Tail, &["tail", "tails"]),
            (Swing::Ears, &["ear", "ears"]),
            (Swing::Hair, &["hair", "hairs", "bang", "bangs", "fringe", "ponytail", "pigtail", "pigtails", "twintail", "braid", "braids", "bun", "ahoge", "mane", "dread", "dreads", "lock", "locks", "sidelock"]),
            (Swing::Clothes, &["skirt", "dress", "coat", "jacket", "cape", "cloak", "cloth", "clothes", "scarf", "ribbon", "strap", "straps", "sleeve", "sleeves", "belt", "hood", "shirt", "hoodie", "sweater", "robe", "apron", "lace", "laces", "string", "strings", "tie", "bow", "chain", "chains", "necklace", "earring", "earrings", "zipper", "pants", "shorts", "leash", "collar", "bag", "hat"]),
            (Swing::Body, &["breast", "breasts", "boob", "boobs", "bust", "chest", "butt", "glute", "glutes", "booty", "thigh", "thighs", "belly", "tummy", "stomach", "cheek", "cheeks", "pec", "pecs", "jiggle", "calf", "leg", "arm"]),
        ];
        WORDS.iter().find(|(_, all)| all.contains(&word)).map(|w| w.0)
    }
}

/// Those there are, in the order of [`Swing::ALL`], and how many chains each has.
pub fn groups(c: &Character, rig: &Rig) -> Vec<(Swing, usize)> {
    let all: Vec<Swing> = c.phys_bones.iter().filter(|p| p.enabled).map(|p| Swing::of(p, c, rig)).collect();
    Swing::ALL.into_iter().map(|k| (k, all.iter().filter(|x| **x == k).count())).filter(|k| k.1 > 0).collect()
}

/// Which are held still.
pub type Still = BTreeSet<Swing>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{character, Build};
    use crate::player::Player;
    use std::sync::Arc;

    #[test]
    fn each_is_what_a_person_would_call_it() {
        let mut c = character(Build::DIGITIGRADE);
        let (rig, _) = Rig::new(&c).expect("a body");
        assert_eq!(groups(&c, &rig), [(Swing::Tail, 1), (Swing::Ears, 2)]);
        let head = c.bone(crate::format::HumanBone::Head).unwrap();
        let of = |object: &str| PhysBoneSettings { object: object.into(), enabled: true, root: head, ..Default::default() };
        for (object, is) in [("PB_FrontHair", Swing::Hair), ("Skirt.001", Swing::Clothes), ("Breast_L", Swing::Body), ("Root", Swing::Other), ("Hearing aid", Swing::Other)] {
            assert_eq!(Swing::of(&of(object), &c, &rig), is, "{object}");
        }
        c.phys_bones.iter_mut().for_each(|p| p.enabled = false);
        assert!(groups(&c, &rig).is_empty());
    }

    /// Held still it is as the animation has it, what else swings goes on, and free again it swings as before.
    #[test]
    fn one_that_is_held_still_hangs_as_it_was_made() {
        let c = character(Build::DIGITIGRADE);
        let play = |still: &[Swing]| {
            let (rig, skel) = Rig::new(&c).expect("a body");
            let mut p = Player::new(&c, Arc::new(rig), skel, vec![], &crate::acts::ACTS[0]);
            p.hold_still(&still.iter().copied().collect());
            p.seek(2.0);
            p
        };
        // By how much its chains have turned their bones away from the animation.
        let swung = |p: &Player, kind: Swing| {
            let mut posed = p.skel.clone();
            p.rig.apply(&mut posed, &p.frame);
            let bones = p.chains().iter().filter(|c| c.kind == kind).flat_map(|c| c.bones(&p.skel).map(|b| b.0).collect::<Vec<_>>());
            bones.map(|i| posed.local_rot[i].angle_between(p.skel.local_rot[i])).fold(0., f32::max)
        };
        let (free, still) = (play(&[]), play(&[Swing::Tail]));
        assert!(swung(&free, Swing::Tail) > 1e-3 && swung(&free, Swing::Ears) > 1e-4);
        assert!(swung(&still, Swing::Tail) < 1e-4 && swung(&still, Swing::Ears) > 1e-4);
        let mut again = play(&[Swing::Tail]);
        again.hold_still(&Still::new());
        again.seek(2.0);
        assert!(swung(&again, Swing::Tail) > 1e-3);
    }
}
