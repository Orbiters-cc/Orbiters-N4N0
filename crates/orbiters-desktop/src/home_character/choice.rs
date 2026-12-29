//! What a person switched on and off of an avatar here, beside what is on in the game: as [`Part::key`]s, kept for each avatar.
use orbiters_character::parts::Part;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct Choice {
    off: BTreeSet<String>,
    on: BTreeSet<String>,
}

/// In the file: a plain list of what is off, as long as nothing was switched on.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Saved {
    Off(BTreeSet<String>),
    Both { off: BTreeSet<String>, on: BTreeSet<String> },
}

impl From<Saved> for Choice {
    fn from(s: Saved) -> Self {
        match s {
            Saved::Off(off) => Self { off, on: BTreeSet::new() },
            Saved::Both { off, on } => Self { off, on },
        }
    }
}

impl From<Choice> for Saved {
    fn from(Choice { off, on }: Choice) -> Self {
        if on.is_empty() { Self::Off(off) } else { Self::Both { off, on } }
    }
}

impl Choice {
    pub fn is_empty(&self) -> bool {
        self.off.is_empty() && self.on.is_empty()
    }

    /// Those that are read though they are off in the game.
    pub fn on(&self) -> &BTreeSet<String> {
        &self.on
    }

    pub fn shows(&self, part: &Part) -> bool {
        if part.worn { !self.off.contains(&part.key) } else { self.on.contains(&part.key) }
    }

    /// (What is as in the game is no choice: it goes with the game again.)
    pub fn switch(&mut self, part: &Part, on: bool) {
        self.off.remove(&part.key);
        self.on.remove(&part.key);
        if on != part.worn {
            if on { &mut self.on } else { &mut self.off }.insert(part.key.clone());
        }
    }

    /// Something of these parts is not as in the game.
    pub fn changes(&self, parts: &[Part]) -> bool {
        parts.iter().any(|p| self.shows(p) != p.worn)
    }

    /// By mesh: whether it is not to be seen.
    pub fn hidden(&self, parts: &[Part]) -> Vec<bool> {
        let mut hidden = vec![];
        for mesh in parts.iter().filter(|p| !self.shows(p)).filter_map(Part::mesh) {
            if hidden.len() <= mesh {
                hidden.resize(mesh + 1, false);
            }
            hidden[mesh] = true;
        }
        hidden
    }

    /// In a few bytes, for what is made of the avatar as it looks.
    pub fn marks(&self) -> Vec<u8> {
        let mut all: Vec<u8> = self.off.iter().flat_map(|k| k.bytes().chain([0])).collect();
        all.extend(self.on.iter().flat_map(|k| k.bytes().chain([1])));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::parts::Is;

    fn part(name: &str, worn: bool, mesh: Option<usize>) -> Part {
        Part { name: name.into(), key: name.into(), worn, is: mesh.map_or(Is::Named, Is::Read) }
    }

    #[test]
    fn a_choice_goes_both_ways_and_one_back_to_the_game_is_none() {
        let (hat, wig) = (part("Hat", true, Some(2)), part("Wig", false, Some(4)));
        let parts = [hat.clone(), wig.clone()];
        let mut c = Choice::default();
        assert!(c.shows(&hat) && !c.shows(&wig) && !c.changes(&parts));
        assert_eq!(c.hidden(&parts), [false, false, false, false, true]);
        c.switch(&wig, true);
        c.switch(&hat, false);
        assert!(!c.shows(&hat) && c.shows(&wig) && c.changes(&parts) && c.on().contains("Wig"));
        assert_eq!(c.hidden(&parts), [false, false, true]);
        let kept = |c: &Choice| serde_json::from_str::<Choice>(&serde_json::to_string(c).unwrap()).unwrap();
        assert_eq!(kept(&c), c);
        // The wig is put on in the game too, and taken off again: it stays, it was asked for here.
        assert!(c.shows(&part("Wig", true, Some(4))) && c.shows(&wig));
        c.switch(&wig, false);
        // As it was kept before there was anything to switch on.
        assert_eq!(serde_json::to_string(&c).unwrap(), r#"["Hat"]"#);
        assert_eq!(kept(&c), c);
        c.switch(&hat, true);
        assert!(c.is_empty() && kept(&c).is_empty());
    }
}
