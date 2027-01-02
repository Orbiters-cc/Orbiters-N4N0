//! What a person switched on and off of an avatar here, how they set its shapes and its own menu, and what of it is not to swing, beside
//! what is so in the game: by [`Part::key`]s, the shapes' names and the avatar's parameters, kept for each avatar.
use orbiters_character::parts::{Looks, Part};
use orbiters_character::swings::{Still, Swing};
use orbiters_projects::character::Set;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct Choice {
    off: BTreeSet<String>,
    on: BTreeSet<String>,
    /// How much of each shape, in hundredths.
    shapes: Set,
    /// What the avatar's own menu is set to: by parameter, in hundredths.
    menu: Menu,
    still: Still,
}

/// By parameter, in hundredths (a slider's is 0 to 100, that of the third of some choices 300).
pub type Menu = BTreeMap<String, i32>;

/// In the file: a plain list of what is off, as long as nothing else was chosen. (A version that does not know one of them reads the rest.)
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Saved {
    Off(BTreeSet<String>),
    Both {
        off: BTreeSet<String>,
        on: BTreeSet<String>,
        #[serde(default, skip_serializing_if = "Set::is_empty")]
        shapes: Set,
        #[serde(default, skip_serializing_if = "Menu::is_empty")]
        menu: Menu,
        #[serde(default, skip_serializing_if = "Still::is_empty", deserialize_with = "known")]
        still: Still,
    },
}

/// (A newer version may know more that swings: what this one does not know is left out, and the rest is kept.)
fn known<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Still, D::Error> {
    let all = BTreeSet::<String>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|k| Swing::deserialize(serde::de::value::StringDeserializer::<serde::de::value::Error>::new(k)).ok()).collect())
}

impl From<Saved> for Choice {
    fn from(s: Saved) -> Self {
        match s {
            Saved::Off(off) => Self { off, ..Self::default() },
            Saved::Both { off, on, shapes, menu, still } => Self { off, on, shapes, menu, still },
        }
    }
}

impl From<Choice> for Saved {
    fn from(Choice { off, on, shapes, menu, still }: Choice) -> Self {
        if on.is_empty() && shapes.is_empty() && menu.is_empty() && still.is_empty() { Self::Off(off) } else { Self::Both { off, on, shapes, menu, still } }
    }
}

impl Choice {
    pub fn is_empty(&self) -> bool {
        self.off.is_empty() && self.on.is_empty() && self.shapes.is_empty() && self.menu.is_empty() && self.still.is_empty()
    }

    pub fn shapes(&self) -> &Set {
        &self.shapes
    }

    /// How much of a part's shape is wanted, 0 to 1; none: as in the game.
    pub fn shape(&self, part: &str, name: &str) -> Option<f32> {
        shape(&self.shapes, part, name)
    }

    /// (What has another name after an update of the avatar stays chosen, and is there again with the name.)
    pub fn set_shape(&mut self, part: &str, name: &str, percent: Option<u8>) {
        match percent {
            Some(p) => drop(self.shapes.entry(part.into()).or_default().insert(name.into(), p.min(100))),
            None => {
                self.shapes.get_mut(part).map(|s| s.remove(name));
                self.shapes.retain(|_, s| !s.is_empty());
            }
        }
    }

    /// The same with these shapes.
    pub fn with_shapes(&self, shapes: &Set) -> Self {
        Self { shapes: shapes.clone(), ..self.clone() }
    }

    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// What a parameter of the avatar's own menu is set to here; none: as in the game.
    pub fn param(&self, name: &str) -> Option<f32> {
        self.menu.get(name).map(|v| *v as f32 / 100.0)
    }

    pub fn set_param(&mut self, name: &str, to: Option<f32>) {
        match to {
            Some(v) => drop(self.menu.insert(name.into(), (v.clamp(-255.0, 255.0) * 100.0).round() as i32)),
            None => drop(self.menu.remove(name)),
        }
    }

    /// The same with its own menu as in the game.
    pub fn without_menu(&self) -> Self {
        Self { menu: Menu::new(), ..self.clone() }
    }

    /// What is held still, though it swings in the game.
    pub fn still(&self) -> &Still {
        &self.still
    }

    pub fn hold_still(&mut self, what: Swing, still: bool) {
        if still { self.still.insert(what) } else { self.still.remove(&what) };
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

    /// Something of these parts, or of the rest, is not as in the game.
    pub fn changes(&self, parts: &[Part]) -> bool {
        !self.shapes.is_empty() || !self.menu.is_empty() || !self.still.is_empty() || parts.iter().any(|p| self.shows(p) != p.worn)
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

    /// How it stands there, whoever shows it.
    pub fn looks(&self, parts: &[Part]) -> Looks {
        Looks { hidden: self.hidden(parts), still: self.still.clone() }
    }

    /// The parts in a few bytes, for what is made of the avatar as it looks.
    pub fn marks(&self) -> Vec<u8> {
        let mut all: Vec<u8> = self.off.iter().flat_map(|k| k.bytes().chain([0])).collect();
        all.extend(self.on.iter().flat_map(|k| k.bytes().chain([1])));
        all.extend(self.still.iter().map(|k| 2 + *k as u8));
        all
    }
}

/// How much of a part's shape these have, 0 to 1.
pub fn shape(shapes: &Set, part: &str, name: &str) -> Option<f32> {
    shapes.get(part)?.get(name).map(|p| f32::from(*p) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::parts::Is;

    fn part(name: &str, worn: bool, mesh: Option<usize>) -> Part {
        Part { name: name.into(), key: name.into(), worn, is: mesh.map_or(Is::Named, Is::Read), told: false }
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

    #[test]
    fn a_shape_is_kept_beside_the_parts_and_goes_back_to_the_game() {
        let hat = part("Hat", true, Some(2));
        let mut c = Choice::default();
        c.switch(&hat, false);
        c.set_shape("Body", "Belly", Some(40));
        c.set_shape("Body", "Hips", Some(200));
        assert_eq!((c.shape("Body", "Belly"), c.shape("Body", "Hips"), c.shape("Hat", "Belly")), (Some(0.4), Some(1.0), None));
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(text, r#"{"off":["Hat"],"on":[],"shapes":{"Body":{"Belly":40,"Hips":100}}}"#);
        assert_eq!(serde_json::from_str::<Choice>(&text).unwrap(), c);
        // As it was kept before there were shapes.
        assert!(serde_json::from_str::<Choice>(r#"{"off":["Hat"],"on":["Wig"]}"#).unwrap().shapes().is_empty());
        assert!(c.changes(&[]) && c.with_shapes(&Set::new()).shapes().is_empty());
        c.set_shape("Body", "Belly", None);
        c.set_shape("Body", "Hips", None);
        assert_eq!(serde_json::to_string(&c).unwrap(), r#"["Hat"]"#);
    }

    #[test]
    fn its_own_menu_and_what_hangs_still_are_kept_beside_the_rest() {
        let mut c = Choice::default();
        c.set_param("Eyes", Some(3.0));
        c.set_param("Hue", Some(0.354));
        c.hold_still(Swing::Hair, true);
        assert_eq!((c.param("Eyes"), c.param("Hue"), c.param("Tail")), (Some(3.0), Some(0.35), None));
        let text = serde_json::to_string(&c).unwrap();
        assert_eq!(text, r#"{"off":[],"on":[],"menu":{"Eyes":300,"Hue":35},"still":["hair"]}"#);
        assert_eq!(serde_json::from_str::<Choice>(&text).unwrap(), c);
        assert!(c.changes(&[]) && c.looks(&[]).still.contains(&Swing::Hair) && c.marks() != Choice::default().marks());
        // Of a newer version that knows something more that swings.
        let newer = serde_json::from_str::<Choice>(r#"{"off":["Hat"],"on":[],"still":["hair","wings"]}"#).unwrap();
        assert!(newer.still().iter().eq([&Swing::Hair]) && !newer.shows(&part("Hat", true, None)));
        c.set_param("Eyes", None);
        c.set_param("Hue", None);
        c.hold_still(Swing::Hair, false);
        assert!(c.is_empty());
    }
}
