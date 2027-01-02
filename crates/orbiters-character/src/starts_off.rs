//! Which parts nobody is shown with before they put them on themselves: intimate ones, by their own name and by the objects they are
//! in. Whole words only, and only parts with a mesh of their own: the body is as its maker made it.
use crate::format::Character;
use crate::parts::Part;

/// Each is enough by itself. (Of two words too: "ButtPlug".)
const SURE: &[&str] = &[
    "penis", "penises", "penile", "dick", "dicks", "cock", "cocks", "phallus", "schlong", "hemipenis", "hemipenes", "zwshaft", "zwsheath", "vagina", "vaginal", "vag", "pussy", "vulva",
    "labia", "clit", "clitoris", "anus", "asshole", "genital", "genitals", "genitalia", "testicle", "testicles", "scrotum", "ballsack", "ballstretcher", "nipple", "nipples", "orifice", "penetrator",
    "cum", "semen", "dildo", "buttplug", "strapon", "fleshlight", "nsfw", "ペニス", "ちんこ", "ちんぽ", "おちんちん", "まんこ", "おまんこ", "性器", "男性器", "女性器", "乳首",
];
/// These are something else on most avatars: they count on one that has something of [`SURE`] too, and not beside [`OTHER`].
const PERHAPS: &[&str] = &["sheath", "shaft", "balls", "dps", "sps"];
const OTHER: &[&str] = &["sword", "knife", "katana", "dagger", "blade", "gun", "arrow", "christmas", "snow", "poke"];
/// Two words that are one, and nothing of the kind.
const INNOCENT: &[&str] = &["cocktail", "cocktails", "cockpit", "cockroach", "cockatoo", "peacock", "shuttlecock", "woodcock", "weathercock", "hancock", "pussycat", "mobydick"];

/// The words of a name: "zwShaft_L.001", "MyHTTPThing2".
fn words(name: &str) -> Vec<String> {
    let all: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (i, &c) in all.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| all[b]);
        let starts = before.is_some_and(|b| (b.is_lowercase() && c.is_uppercase()) || (b.is_uppercase() && c.is_uppercase() && all.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if starts || !c.is_alphabetic() {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// Whether a name says it; `among`: the avatar has such parts.
fn says(name: &str, among: bool) -> bool {
    let words = words(name);
    let pair = |i: usize| words.get(i + 1).map(|next| format!("{}{next}", words[i]));
    let innocent = |i: usize| [Some(i), i.checked_sub(1)].into_iter().flatten().filter_map(pair).any(|p| INNOCENT.contains(&p.as_str()));
    (0..words.len()).any(|i| {
        let is = |list: &[&str]| list.contains(&words[i].as_str());
        (is(SURE) && !innocent(i)) || pair(i).is_some_and(|p| SURE.contains(&p.as_str())) || (among && is(PERHAPS) && !words.iter().any(|w| OTHER.contains(&w.as_str())))
    })
}

impl Character {
    /// Of its parts, those that are off until somebody puts them on here, whatever the game says ([`Part::worn`]).
    pub fn start_off(&self, parts: &mut [Part]) {
        let s = &self.skeleton;
        // (Object 0 is the avatar itself, whatever it is called.)
        let among = (1..s.len()).any(|o| says(&s.names[o], false));
        let held: Vec<bool> = (0..s.len()).fold(vec![], |mut held, o| {
            held.push(o > 0 && (s.parent(o).is_some_and(|p| held[p]) || says(&s.names[o], among)));
            held
        });
        // What the face is on is the avatar, whatever holds it.
        let face = |mesh: usize| self.eyelids.iter().chain(&self.visemes).flatten().any(|s| s.0 == mesh);
        for part in parts.iter_mut().filter(|p| p.worn && !p.told && !p.mesh().is_some_and(face)) {
            // Which object it is of is known by its name. Of several of one name: that which a mesh without a skin hangs from; else all.
            let mut at: Vec<usize> = (1..s.len()).filter(|o| s.names[*o] == part.name).collect();
            if let Some(&[bone]) = part.mesh().and_then(|m| self.meshes.get(m)).map(|m| m.skin_bones.as_slice()) {
                if at.contains(&bone) {
                    at = vec![bone];
                }
            }
            part.worn = !(says(&part.name, among) || (!at.is_empty() && at.iter().all(|o| held[*o])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{character, dressed, Build};
    use crate::skeleton::Skeleton;

    #[test]
    fn whole_words_say_it_and_parts_of_words_do_not() {
        for name in ["Penis", "penis2.001", "Canine_Cock", "PENISMesh", "mesh_zwShaft", "ZCanine_BallStretcher", "Butt Plug", "NSFW", "NSFWStuff", "ペニス_1", "Nipple.L"] {
            assert!(says(name, false), "{name}: {:?}", words(name));
        }
        for name in [
            "Cocktail", "CockTail", "cock_tail", "Peacock", "PeaCock feathers", "Cockpit", "Dickies", "Dickens", "Button", "Buttons", "Butt", "Assassin", "PussyCat", "Pussycat bow", "Document", "Cumulus", "Cucumber",
            "Peninsula", "Grape", "Analog", "Vagabond", "SFW", "Title", "Hair", "Balloon", "Jockstrap", "Chest", "Breast_L", "Shuttlecock", "Scumbag", "",
        ] {
            assert!(!says(name, true), "{name}: {:?}", words(name));
        }
        for (name, among) in [("mesh_sheath", true), ("Balls-3.0", true), ("Jewelry.Sheath", true), ("SwordSheath", false), ("Katana_Sheath", false), ("Christmas balls", false), ("Footballs", false)] {
            assert_eq!((says(name, true), says(name, false)), (among, false), "{name}");
        }
    }

    /// `more`: objects of this name, each in one of those before it (0: the avatar).
    fn with(mut c: Character, more: &[(&str, usize)]) -> (Character, usize) {
        let s = &c.skeleton;
        let (n, mut names) = (s.len(), s.names.clone());
        let mut parents: Vec<i32> = (0..n).map(|b| s.parent(b).map_or(-1, |p| p as i32)).collect();
        let (mut pos, mut rot, mut scale) = (s.local_pos.clone(), s.local_rot.clone(), s.rest_scale.clone());
        for &(name, parent) in more {
            names.push(name.into());
            parents.push(if parent == 0 { 0 } else { (n + parent - 1) as i32 });
            pos.push(glam::Vec3::ZERO);
            rot.push(glam::Quat::IDENTITY);
            scale.push(glam::Vec3::ONE);
        }
        c.skeleton = Skeleton::new(names, parents, pos, rot, scale);
        (c, n)
    }

    #[test]
    fn they_start_off_by_their_name_and_by_what_holds_them() {
        let mut c = dressed(character(Build::HUMAN));
        c.skeleton.names[0] = "Dick".into();
        assert!({
            let mut parts = c.parts();
            c.start_off(&mut parts);
            parts == c.parts()
        });
        // 1: a holder, 2: in it; the same name is outside too, 3; 4: one that has its own name to say it, 5: one that says it here.
        let (mut c, n) = with(c, &[("NSFW", 0), ("Ring", 1), ("Ring", 0), ("Canine_Cock", 0), ("Sheath", 0), ("Collar", 1)]);
        let first = c.meshes.len();
        let mesh = c.meshes[0].clone();
        for (name, bone) in [("Ring", Some(2)), ("Ring", Some(3)), ("Ring", None), ("Canine_Cock", None), ("Sheath", None), ("Collar", None)] {
            let mut m = crate::format::Mesh { name: name.into(), ..mesh.clone() };
            if let Some(bone) = bone {
                (m.skin_bones, m.bind_poses) = (vec![n + bone - 1], vec![glam::Mat4::IDENTITY]);
            }
            c.meshes.push(m);
        }
        let mut parts = c.parts();
        assert!(parts.iter().all(|p| p.worn));
        let read = parts.clone();
        c.start_off(&mut parts);
        let off: Vec<usize> = parts.iter().filter(|p| !p.worn).map(|p| p.mesh().unwrap() - first).collect();
        assert_eq!(off, [0, 3, 4, 5]);
        assert!(parts.iter().zip(&read).all(|(now, was)| (now.is, &now.key) == (was.is, &was.key)));
        // The mesh of the face stays, wherever it is.
        c.visemes = vec![Some((first + 5, 0))];
        let mut parts = read;
        c.start_off(&mut parts);
        assert!(parts.last().unwrap().worn);
    }
}
