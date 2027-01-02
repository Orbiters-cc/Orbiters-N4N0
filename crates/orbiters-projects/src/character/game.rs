//! How the person left the avatar in the game: VRChat keeps the saved parameters of each avatar in a small file of its own, which is
//! read here and never written. What was asked of it is kept with the character, so that other clothes put on in the game are seen
//! and a hue that was turned is not.
use orbiters_character::packed::is_avatar;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// A file longer than this is not one of those (the longest seen had 9 KB).
const LONGEST: u64 = 4 << 20;

/// Who wears the avatar, and what they want to see of it beside what is on in the game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wearing {
    /// VRChat's folder of them (`LocalAvatarData`); none, and nothing is known of the game.
    folder: Option<PathBuf>,
    /// The VRChat account that wears it; none when that is not known.
    user: Option<String>,
    /// The upload that is worn: a copy chosen by hand has another id, or none.
    avatar: String,
    /// The parts to read though they are off, by [`orbiters_character::parts::Part::key`].
    pub on: BTreeSet<String>,
    /// How much of each shape they want, where that is not as in the game.
    #[serde(default, skip_serializing_if = "super::Set::is_empty")]
    pub shapes: super::Set,
    /// The avatar's parameters they set here, by the name they have in [`super::logic`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, f32>,
}

impl Wearing {
    pub fn new(avatar: &str, user: Option<String>, on: BTreeSet<String>) -> Self {
        Self::at(orbiters_core::paths::vrchat_log_dir().map(|d| d.join("LocalAvatarData")), avatar, user, on)
    }

    pub fn at(folder: Option<PathBuf>, avatar: &str, user: Option<String>, on: BTreeSet<String>) -> Self {
        Self { folder, user, avatar: avatar.into(), on, shapes: Default::default(), set: BTreeMap::new() }
    }

    /// The account's own file, or the one written last when it is not known whose. (An account that has none never changed anything.)
    fn file(&self) -> Option<PathBuf> {
        let folder = self.folder.as_deref().filter(|_| is_avatar(&self.avatar))?;
        let of = |user: &Path| Some(user.join(&self.avatar)).filter(|p| p.is_file());
        match &self.user {
            Some(user) => user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-').then(|| of(&folder.join(user)))?,
            None => {
                let all = std::fs::read_dir(folder).ok()?.flatten().filter_map(|e| of(&e.path()));
                all.filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).max().map(|x| x.1)
            }
        }
    }

    /// (A file that is not there, or not as it is known, says nothing.)
    pub(super) fn values(&self) -> Values {
        #[derive(Deserialize)]
        struct One {
            name: String,
            value: f32,
        }
        #[derive(Deserialize)]
        struct All {
            #[serde(rename = "animationParameters")]
            parameters: Vec<One>,
        }
        let read = || {
            let file = self.file()?;
            let bytes = file.metadata().ok().filter(|m| m.len() <= LONGEST).and_then(|_| std::fs::read(file).ok())?;
            let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            serde_json::from_slice::<All>(text).ok()
        };
        Values(read().into_iter().flat_map(|a| a.parameters).filter(|p| p.value.is_finite()).map(|p| (p.name, p.value)).collect())
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Values(HashMap<String, f32>);

impl Values {
    pub(super) fn of(&self, name: &Name) -> Option<f32> {
        let name = match name {
            Name::Whole(name) => return self.0.get(name).copied(),
            Name::Fury(name) => name,
        };
        let mut found = self.0.iter().filter(|(n, _)| fury(n) == Some(name)).map(|(_, v)| *v);
        found.next().filter(|_| found.next().is_none())
    }
}

/// The name VRCFury was given for a parameter, of the one it makes at upload: `VF12_Hat`, or `VF_1a2B3c4D_Hat` since 2026.
fn fury(name: &str) -> Option<&str> {
    let (mark, rest) = name.strip_prefix("VF")?.split_once('_')?;
    if !mark.is_empty() {
        return mark.bytes().all(|b| b.is_ascii_digit()).then_some(rest);
    }
    let (mark, rest) = rest.split_once('_')?;
    (mark.len() == 8 && mark.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(rest)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Name {
    Whole(String),
    /// As it was given to VRCFury: only good where one parameter alone can be it.
    Fury(String),
}

/// Unity's `AnimatorConditionMode`.
pub(super) fn test(mode: i64, x: f32, than: f32) -> Option<bool> {
    Some(match mode {
        1 => x != 0.,
        2 => x == 0.,
        3 => x > than,
        4 => x < than,
        6 => x == than,
        7 => x != than,
        _ => return None,
    })
}

/// Something that was asked of a value of the game, and the answer: as long as each is the same, so is the avatar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Asked {
    pub name: Name,
    /// The avatar's own, where the game has none.
    pub default: f32,
    pub mode: i64,
    pub than: f32,
    pub yes: bool,
}

impl Asked {
    pub(super) fn ask(values: &Values, name: Name, default: f32, mode: i64, than: f32) -> Option<Self> {
        let yes = test(mode, values.of(&name).unwrap_or(default), than).filter(|_| default.is_finite() && than.is_finite())?;
        Some(Self { name, default, mode, than, yes })
    }

    pub(super) fn now(&self, values: &Values) -> bool {
        test(self.mode, values.of(&self.name).unwrap_or(self.default), self.than).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000001";

    fn put(folder: &Path, user: &str, text: &str, age: u64) {
        let file = folder.join(user).join(AVATAR);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        fs::File::options().write(true).open(file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
    }

    #[test]
    fn the_wearer_s_own_file_or_the_last_one_and_an_odd_one_says_nothing() {
        let d = tempfile::tempdir().unwrap();
        let hat = |user: Option<&str>| Wearing::at(Some(d.path().into()), AVATAR, user.map(Into::into), BTreeSet::new()).values().of(&Name::Whole("Hat".into()));
        assert_eq!(hat(None), None);
        put(d.path(), "usr_a", r#"{"eyeHeight":0, "animationParameters":[{"name":"Hat", "value":1}, {"name":"Hue", "value":0.5}]}"#, 50);
        put(d.path(), "usr_b", "\u{feff}{\"animationParameters\":[{\"name\":\"Hat\", \"value\":2}]}", 10);
        assert_eq!((hat(Some("usr_a")), hat(Some("usr_b")), hat(None)), (Some(1.), Some(2.), Some(2.)));
        // Another account's says nothing of this one's, and no name leads out of the folder.
        assert_eq!((hat(Some("usr_c")), hat(Some("../usr_a"))), (None, None));
        for odd in ["", "{", "[]", r#"{"animationParameters":[{"name":"Hat"}]}"#, r#"{"animationParameters":{"Hat":1}}"#] {
            put(d.path(), "usr_a", odd, 0);
            assert_eq!(hat(Some("usr_a")), None, "{odd}");
        }
    }

    #[test]
    fn a_name_vrcfury_changed_is_known_only_where_one_alone_can_be_it() {
        let of = |names: &[&str]| Values(names.iter().map(|n| (n.to_string(), 1.)).collect()).of(&Name::Fury("Clothes/Hat".into()));
        assert_eq!(of(&["VF12_Clothes/Hat", "VF13_Clothes/Hat 2"]), Some(1.));
        assert_eq!(of(&["VF_1a2B3c4D_Clothes/Hat"]), Some(1.));
        for none in [&["Clothes/Hat"][..], &["VF12_Hat"], &["VF1x_Clothes/Hat"], &["VF_1a2B_Clothes/Hat"], &["VF12_Clothes/Hat", "VF90_Clothes/Hat"]] {
            assert_eq!(of(none), None, "{none:?}");
        }
    }
}
