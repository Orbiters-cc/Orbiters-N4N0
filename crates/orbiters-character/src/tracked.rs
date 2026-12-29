//! A face that a headset sees, on whatever blend shapes an avatar has for it. What is told is said in Unified Expressions, VRCFaceTracking's
//! and VRChat's own words ([`Key`]); which shape shows a word is found by its name, as our Unity tool My Avatar finds it: that standard's
//! own name first, then ARKit's, SRanipal's and what avatars commonly call it ("LipTrack_JawOpen", "EyesWide_L").
//!
//! What closes the eyes and turns them is not here: the lids are [`crate::face::Faces`]', the eyes are bones ([`crate::rig::Rig`]).
use crate::format::{Character, HumanBone, Mesh, ShapeAt};
use crate::measure::norm;
use crate::rig::Shaped;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

macro_rules! keys {
    ($($(#[$m:meta])* $k:ident),* $(,)?) => {
        /// One movement of a face.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Key { $($(#[$m])* $k),* }
        /// All of them, with their names.
        pub const KEYS: &[(Key, &str)] = &[$((Key::$k, stringify!($k))),*];
    };
}
keys! {
    EyeLookOutRight, EyeLookInRight, EyeLookUpRight, EyeLookDownRight, EyeLookOutLeft, EyeLookInLeft, EyeLookUpLeft, EyeLookDownLeft,
    EyeSquintRight, EyeSquintLeft, EyeWideRight, EyeWideLeft,
    BrowPinchRight, BrowPinchLeft, BrowLowererRight, BrowLowererLeft, BrowInnerUpRight, BrowInnerUpLeft, BrowOuterUpRight, BrowOuterUpLeft,
    CheekSquintRight, CheekSquintLeft, CheekPuffRight, CheekPuffLeft, CheekSuckRight, CheekSuckLeft,
    JawOpen, JawRight, JawLeft, JawForward, MouthClosed,
    LipSuckUpperRight, LipSuckUpperLeft, LipSuckLowerRight, LipSuckLowerLeft,
    LipFunnelUpperRight, LipFunnelUpperLeft, LipFunnelLowerRight, LipFunnelLowerLeft,
    LipPuckerUpperRight, LipPuckerUpperLeft, LipPuckerLowerRight, LipPuckerLowerLeft,
    MouthUpperUpRight, MouthUpperUpLeft, MouthUpperDeepenRight, MouthUpperDeepenLeft, NoseSneerRight, NoseSneerLeft,
    MouthLowerDownRight, MouthLowerDownLeft, MouthUpperRight, MouthUpperLeft, MouthLowerRight, MouthLowerLeft,
    MouthCornerPullRight, MouthCornerPullLeft, MouthCornerSlantRight, MouthCornerSlantLeft, MouthFrownRight, MouthFrownLeft,
    MouthStretchRight, MouthStretchLeft, MouthDimpleRight, MouthDimpleLeft, MouthRaiserUpper, MouthRaiserLower,
    MouthPressRight, MouthPressLeft, MouthTightenerRight, MouthTightenerLeft,
    TongueOut, TongueUp, TongueDown, TongueRight, TongueLeft, TongueCurlUp,
    /// Told by no headset: made of the others for what some avatars have ([`Set::values`]).
    GrinRight, GrinLeft, TongueStep1, TongueStep2, TongueUpLeftMorph, TongueUpRightMorph, TongueDownLeftMorph, TongueDownRightMorph,
}
const COUNT: usize = KEYS.len();

/// What a face does at one moment: each [`Key`] from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told(pub [f32; COUNT]);
impl Default for Told {
    fn default() -> Self {
        Self([0.0; COUNT])
    }
}
impl std::ops::Index<Key> for Told {
    type Output = f32;
    fn index(&self, k: Key) -> &f32 {
        &self.0[k as usize]
    }
}
impl std::ops::IndexMut<Key> for Told {
    fn index_mut(&mut self, k: Key) -> &mut f32 {
        &mut self.0[k as usize]
    }
}

/// The words, and what a shape for each may be called, best first; `{S}` is the side ("Left", then "L"). A shape for both sides serves each
/// side that has none of its own. Case and signs between do not count.
const ROWS: &[(&str, &str)] = &[
    ("EyeWide{S}", "EyeWide{S}|EyesWide{S}|Eye{S}Wide|EyeWide|EyesWide"),
    ("EyeSquint{S}", "EyeSquint{S}|EyeSqueeze{S}|EyesSqueeze{S}|Eye{S}Squeeze|LidLow{S}|EyeSquint|EyeSqueeze|EyesSqueeze|EyesSquint|EyeSqueezeBoth"),
    ("EyeLookUp{S}", "EyeLookUp{S}|EyeUp{S}|Eye{S}Up|LookUp{S}"),
    ("EyeLookDown{S}", "EyeLookDown{S}|EyeDown{S}|Eye{S}Down|LookDown{S}"),
    // In is toward the nose: the left eye looking right.
    ("EyeLookInLeft", "EyeLookInLeft|EyeLookIn_L|EyeLookRight_L|LookRight_L|Eye_Left_Right"),
    ("EyeLookInRight", "EyeLookInRight|EyeLookIn_R|EyeLookLeft_R|LookLeft_R|Eye_Right_Left"),
    ("EyeLookOutLeft", "EyeLookOutLeft|EyeLookOut_L|EyeLookLeft_L|LookLeft_L|Eye_Left_Left"),
    ("EyeLookOutRight", "EyeLookOutRight|EyeLookOut_R|EyeLookRight_R|LookRight_R|Eye_Right_Right"),
    ("BrowLowerer{S}", "BrowLowerer{S}|BrowDown{S}|BrowLower{S}|BrowAngry{S}|BrowDown"),
    ("BrowPinch{S}", "BrowPinch{S}|BrowDown{S}|BrowLower{S}|BrowAngry{S}|BrowDown"),
    ("BrowInnerUp{S}", "BrowInnerUp{S}|BrowInnerUp|BrowUp{S}|BrowUp|BrowsUp|BrowInnerRaise"),
    ("BrowOuterUp{S}", "BrowOuterUp{S}|BrowUp{S}|BrowUp|BrowRaise{S}"),
    ("CheekSquint{S}", "CheekSquint{S}|CheekRaise{S}"),
    ("CheekPuff{S}", "CheekPuff{S}|CheeksPuff{S}|CheekPuff|CheeksPuff"),
    ("CheekSuck{S}", "CheekSuck{S}|CheeksIn{S}|CheekIn{S}|CheekSuck|CheeksIn|CheekIn"),
    ("JawOpen", "JawOpen|MouthOpen"),
    ("JawForward", "JawForward|JawFoward"),
    ("MouthClosed", "MouthClosed|MouthClose|MouthApeShape|MouthApe"),
    ("LipSuckUpper{S}", "LipSuckUpper{S}|LipSuckUpper|MouthRollUpper|MouthUpperInside|UpperLipIn|UpperLipInside"),
    ("LipSuckLower{S}", "LipSuckLower{S}|LipSuckLower|MouthRollLower|MouthLowerInside|LowerLipIn|LowerLipInside"),
    ("LipFunnelUpper{S}", "LipFunnelUpper{S}|LipFunnelUpper|MouthUpperOverturn|UpperLipRollOut|UpperLipOverturn|LipFunnel|MouthFunnel|Funnel"),
    ("LipFunnelLower{S}", "LipFunnelLower{S}|LipFunnelLower|MouthLowerOverturn|LowerLipRollOut|LowerLipOverturn|LipFunnel|MouthFunnel|Funnel"),
    ("LipPuckerUpper{S}", "LipPuckerUpper{S}|LipPuckerUpper|LipPucker|MouthPucker|MouthPout|PoutPucker|Pout|Pucker"),
    ("LipPuckerLower{S}", "LipPuckerLower{S}|LipPuckerLower|LipPucker|MouthPucker|MouthPout|PoutPucker|Pout|Pucker"),
    ("MouthUpperUp{S}", "MouthUpperUp{S}|UpperLipUp{S}|LipCornerTopUp{S}|MouthUpperUp"),
    ("MouthUpperDeepen{S}", "MouthUpperDeepen{S}"),
    ("MouthLowerDown{S}", "MouthLowerDown{S}|LowerLipDown{S}|LipCornerLowDown{S}|MouthLowerDown|LowerLipDown"),
    ("NoseSneer{S}", "NoseSneer{S}|NoseSnarl{S}|NoseSneer|NoseSnarl"),
    // (ARKit has one shape for the whole mouth to a side.)
    ("MouthUpper{S}", "MouthUpper{S}|UpperLip{S}|Mouth{S}|MouthMove{S}"),
    ("MouthLower{S}", "MouthLower{S}|LowerLip{S}|Mouth{S}|MouthMove{S}"),
    ("MouthCornerPull{S}", "MouthCornerPull{S}|MouthSmile{S}|LipSmile{S}|Smile{S}"),
    ("MouthCornerSlant{S}", "MouthCornerSlant{S}|MouthSmile{S}|LipSmile{S}|Smile{S}"),
    ("MouthFrown{S}", "MouthFrown{S}|LipFrown{S}|MouthSad{S}|Frown{S}|Frown"),
    ("MouthStretch{S}", "MouthStretch{S}|LipStretch{S}"),
    ("MouthDimple{S}", "MouthDimple{S}|Dimple{S}"),
    ("MouthRaiserUpper", "MouthRaiserUpper|MouthShrugUpper"),
    ("MouthRaiserLower", "MouthRaiserLower|MouthShrugLower|LowerLipUp|MouthLowerOverlay"),
    ("MouthPress{S}", "MouthPress{S}|MouthPress"),
    ("TongueOut", "TongueOut|TongueExtend|TongueLong|Blep"),
    ("TongueUp", "TongueUp|TongueRaise"),
    ("GrinLeft", "Grin_L|GrinLeft"),
    ("GrinRight", "Grin_R|GrinRight"),
    ("TongueStep1", "TongueLongStep1|TongueOutStep1"),
    ("TongueStep2", "TongueLongStep2|TongueOutStep2"),
    ("TongueUpLeftMorph", "TongueUpLeftMorph|TongueUpLeft"),
    ("TongueUpRightMorph", "TongueUpRightMorph|TongueUpRight"),
    ("TongueDownLeftMorph", "TongueDownLeftMorph|TongueDownLeft"),
    ("TongueDownRightMorph", "TongueDownRightMorph|TongueDownRight"),
];
/// What avatars put before the name of a tracked shape.
const PREFIXES: [&str; 8] = ["", "liptrack", "lt", "ft", "vrcft", "eyetrack", "et", "face"];
/// Where the plain name of a word is not enough to have it: with this one's own shape there, what serves both is the other's alone.
const SIBLINGS: [(Key, &str); 4] = [
    (Key::MouthCornerSlantLeft, "MouthCornerPullLeft"),
    (Key::MouthCornerSlantRight, "MouthCornerPullRight"),
    (Key::BrowPinchLeft, "BrowLowererLeft"),
    (Key::BrowPinchRight, "BrowLowererRight"),
];
/// A base whose sculpted tracking shapes go much too far at 1, and those that need another one beside them: (shape, how far, with it, how far).
const FAR: &[(&str, f32, &str, f32)] = &[
    ("liptracklipcornerlowdownl", 0.2, "", 0.0),
    ("liptracklipcornerlowdownr", 0.2, "", 0.0),
    ("liptrackcheekpuffl", 0.714, "", 0.0),
    ("liptrackcheekpuffr", 0.714, "", 0.0),
    ("liptracklowerlipleft", 0.426, "", 0.0),
    ("liptracklowerlipright", 0.426, "", 0.0),
    ("liptrackupperlipleft", 0.105, "", 0.0),
    ("liptrackupperlipright", 0.105, "", 0.0),
    ("liptrackpoutpucker", 0.2, "mouthnarrow", 0.6),
    ("eyeswidel", 1.0, "browup", 0.138),
    ("eyeswider", 1.0, "browup", 0.138),
    ("eyelookupl", 1.0, "lookupl", 1.0),
    ("eyelookupr", 1.0, "lookupr", 1.0),
    ("eyelookdownl", 1.0, "lookdownl", 1.0),
    ("eyelookdownr", 1.0, "lookdownr", 1.0),
];

/// Every name a word may go by, normalized, best first.
fn names_of(key: &str) -> Vec<String> {
    let side = ["Left", "Right"].into_iter().find(|s| key.ends_with(s));
    let of = |row: &&(&str, &str)| row.0 == key || side.is_some_and(|s| row.0.strip_suffix("{S}").is_some_and(|r| Some(r) == key.strip_suffix(s)));
    let Some((_, names)) = ROWS.iter().find(of) else { return vec![norm(key)] };
    let mut out: Vec<String> = vec![];
    for n in names.split('|') {
        match side {
            Some(s) if n.contains("{S}") => out.extend([s, &s[..1]].map(|s| norm(&n.replace("{S}", s)))),
            _ => out.push(norm(n)),
        }
    }
    out
}

/// Every word's names, once.
fn names() -> &'static [Vec<String>] {
    static ALL: OnceLock<Vec<Vec<String>>> = OnceLock::new();
    ALL.get_or_init(|| KEYS.iter().map(|k| names_of(k.1)).collect())
}

/// Whether a shape of this name may show a word at all: what is worth reading of a mesh with hundreds of them.
pub fn known(name: &str) -> bool {
    static ALL: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let all = ALL.get_or_init(|| names().iter().flatten().map(String::as_str).chain(FAR.iter().map(|f| f.2).filter(|w| !w.is_empty())).collect());
    let n = norm(name);
    PREFIXES.iter().any(|p| n.strip_prefix(p).is_some_and(|n| all.contains(n)))
}

/// A shape read of an avatar's files goes by the name [`crate::face`] knows it by. Where it was called otherwise, this and its own name are
/// the name of an empty shape behind it.
pub const OWN: &str = "own:";

/// The shapes of a mesh and what each is called in the avatar's own files.
fn own_names(m: &Mesh) -> Vec<(usize, &str)> {
    let mut out: Vec<(usize, &str)> = vec![];
    for (i, s) in m.shapes.iter().enumerate() {
        match (s.name.strip_prefix(OWN), out.last_mut()) {
            (Some(own), Some(last)) => last.1 = own,
            _ => out.push((i, &s.name)),
        }
    }
    out
}

/// Which shape shows which word, and how far at 1. `names` are one mesh's.
pub fn resolve(names_here: &[(usize, &str)]) -> Vec<(Key, usize, f32)> {
    let exact: HashMap<&str, usize> = names_here.iter().rev().map(|(i, n)| (*n, *i)).collect();
    // ARKit's names begin small: where a face has both, the other's are the finer.
    let small = |n: &str| n.starts_with(|c: char| c.is_ascii_lowercase());
    let index = |only: &dyn Fn(&str) -> bool| {
        let mut out: HashMap<String, usize> = HashMap::new();
        for arkit in [false, true] {
            for (i, n) in names_here.iter().filter(|(_, n)| small(n) == arkit && only(n)) {
                out.entry(norm(n)).or_insert(*i);
            }
        }
        out
    };
    let all = index(&|_| true);
    // Sculpted for tracking, they go before the ones of the same names made for a hand's menus.
    let lips = index(&|n| n.get(..9).is_some_and(|p| p.eq_ignore_ascii_case("LipTrack_")));
    let sculpted = lips.len() >= 5;
    let find = |of: &HashMap<String, usize>, k: Key| names()[k as usize].iter().find_map(|n| PREFIXES.iter().find_map(|p| of.get(&format!("{p}{n}")).copied()));
    let mut out = vec![];
    for (k, name) in KEYS {
        let eyes = (*k as usize) < Key::CheekSquintRight as usize;
        let own = exact.get(name).copied();
        if own.is_none() && SIBLINGS.iter().any(|s| s.0 == *k && exact.contains_key(s.1)) {
            continue;
        }
        let found = own.or_else(|| if sculpted && !eyes { find(&lips, *k) } else { None }).or_else(|| find(&all, *k));
        let Some(i) = found else { continue };
        let rule = sculpted.then(|| names_here.iter().find(|n| n.0 == i)).flatten().and_then(|(_, n)| FAR.iter().find(|f| f.0 == norm(n)));
        out.push((*k, i, rule.map_or(1.0, |r| r.1)));
        if let Some((with, far)) = rule.and_then(|r| all.get(r.2).map(|w| (*w, r.3)))
            && with != i
        {
            out.push((*k, with, far));
        }
    }
    let has = |out: &[(Key, usize, f32)], k: Key| out.iter().any(|o| o.0 == k);
    // A tongue in two steps, only where nothing is the whole of it.
    if has(&out, Key::TongueOut) || !has(&out, Key::TongueStep1) {
        out.retain(|o| !matches!(o.0, Key::TongueStep1 | Key::TongueStep2));
    }
    out
}

/// The shapes of one mesh.
#[derive(Clone, Debug, Default)]
struct Set {
    /// Sorted by the shape: several words may move one, which then goes as far as the one that moves it most.
    shows: Vec<(ShapeAt, Key, f32)>,
    /// By side, left first.
    grin: [bool; 2],
    /// Something else goes up with a smile that shows the teeth.
    lifts: [bool; 2],
    up: [bool; 2],
}

/// What moves together on a smile, by side: pull, slant, frown, upper lip up, cheek, squint, grin.
const SMILES: [[Key; 7]; 2] = {
    use Key::*;
    [
        [MouthCornerPullLeft, MouthCornerSlantLeft, MouthFrownLeft, MouthUpperUpLeft, CheekSquintLeft, EyeSquintLeft, GrinLeft],
        [MouthCornerPullRight, MouthCornerSlantRight, MouthFrownRight, MouthUpperUpRight, CheekSquintRight, EyeSquintRight, GrinRight],
    ]
};

impl Set {
    fn new(mesh: usize, m: &Mesh, look: bool) -> Self {
        let found = resolve(&own_names(m));
        let has = |k: Key| found.iter().any(|f| f.0 == k);
        let mut shows: Vec<_> =
            found.iter().filter(|f| look || f.0 as usize > Key::EyeLookDownLeft as usize).map(|(k, i, far)| ((mesh, *i), *k, *far)).collect();
        shows.sort_by_key(|s| s.0);
        let by_side = |of: fn(&[Key; 7]) -> Vec<Key>| [0, 1].map(|s| of(&SMILES[s]).into_iter().any(has));
        Self { grin: by_side(|s| vec![s[6]]), lifts: by_side(|s| vec![s[4], s[5]]), up: by_side(|s| vec![s[3]]), shows }
    }

    /// What this mesh is to do for a face: a smile at a headset's is seldom whole, and one that shows the teeth is not two shapes on top of
    /// each other (My Avatar's own measures).
    fn values(&self, t: &Told) -> Told {
        use Key::*;
        let mut v = *t;
        for (k, [pull, slant, frown, up, cheek, squint, grin]) in SMILES.into_iter().enumerate() {
            let s = (t[pull].max(t[slant]) * 1.25).min(1.0);
            let u = t[up];
            v[frown] = (t[frown] * 1.25).min(1.0);
            let (mut smile, mut lip) = (s, u);
            if self.grin[k] {
                v[grin] = s * u;
                smile = s * (1.0 - 0.386 * u);
                lip = (1.0 - s) * 0.5 * u;
            } else if self.up[k] && self.lifts[k] {
                lip = (0.5 + 0.1 * s) * u;
                v[cheek] = t[cheek].max(0.5 * s * u);
                v[squint] = t[squint].max(0.2 * s * u);
            }
            (v[pull], v[slant], v[up]) = (smile, smile, lip);
        }
        let out = t[TongueOut];
        (v[TongueStep1], v[TongueStep2]) = ((2.0 * out).min(1.0), (2.0 * out - 1.0).max(0.0));
        v[TongueUpLeftMorph] = t[TongueUp] * t[TongueLeft];
        v[TongueUpRightMorph] = t[TongueUp] * t[TongueRight];
        v[TongueDownLeftMorph] = t[TongueDown] * t[TongueLeft];
        v[TongueDownRightMorph] = t[TongueDown] * t[TongueRight];
        v
    }
}

/// The tracked shapes of an avatar.
#[derive(Clone, Debug, Default)]
pub struct Tracked(Vec<Set>);

impl Tracked {
    pub fn find(c: &Character) -> Self {
        // Eyes that are bones are turned: shapes for the same would turn them twice.
        let look = c.eye_look.as_ref().is_some_and(|e| e.left_eye.or(e.right_eye).is_some());
        let bones = look || c.humanoid.iter().any(|b| matches!(b.0, HumanBone::EyeL | HumanBone::EyeR));
        Self(c.meshes.iter().enumerate().map(|(i, m)| Set::new(i, m, !bones)).filter(|s| !s.shows.is_empty()).collect())
    }

    /// Whether the mouth would move at all: with fewer shapes than this, what the microphone hears shows more.
    pub fn speaks(&self) -> bool {
        self.0.iter().any(|s| s.shows.iter().any(|x| x.1 == Key::JawOpen))
    }

    pub fn shapes(&self) -> impl Iterator<Item = ShapeAt> + '_ {
        self.0.iter().flat_map(|s| &s.shows).map(|s| s.0)
    }

    pub fn weights(&self, t: &Told, out: &mut Vec<Shaped>) {
        for set in &self.0 {
            let v = set.values(t);
            let mut i = 0;
            while i < set.shows.len() {
                let at = set.shows[i].0;
                let mut most = 0.0f32;
                while let Some((_, k, far)) = set.shows.get(i).filter(|s| s.0 == at) {
                    most = most.max(v[*k].clamp(0.0, 1.0) * far);
                    i += 1;
                }
                if most > 1e-3 {
                    out.push((at, most));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
