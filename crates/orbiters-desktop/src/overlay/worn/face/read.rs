//! What the programs that see a person's face say of it, each in words of its own, as one [`Seen`]. Nothing here opens or asks for anything:
//! [`super::sight`] and [`super::ports`] bring the bytes.
//!
//! Each was written from what its sender publishes or sends, and means what VRCFaceTracking's module for it takes it to mean: Meta's 70 face
//! weights (`XR_FB_face_tracking2`; Virtual Desktop, Steam Link and ALVR send them), VRChat's own face and eye messages, the parameters
//! VRCFaceTracking sends an avatar, PICO Connect's packets, HTC's two lists through ALVR, the Bigscreen Beyond's memory and Project
//! Babble's messages. `THIRD_PARTY_NOTICES.md` names them.
use orbiters_character::glam::{Quat, Vec2, Vec3};
use orbiters_character::tracked::{Key, Told, KEYS};
use std::collections::HashMap;
use std::sync::OnceLock;

/// A face at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub told: Told,
    /// The lower half is in `told`.
    pub mouth: bool,
    /// The brows and lids are, and how far each eye is closed (left, right).
    pub lids: bool,
    pub closed: [f32; 2],
    /// Where both look from straight ahead, degrees (right, up).
    pub gaze: Option<[Vec2; 2]>,
}

/// Where the lower half begins in [`KEYS`]' order.
const LOWER: usize = Key::CheekSquintRight as usize;

impl Seen {
    pub fn anything(&self) -> bool {
        self.mouth || self.lids || self.gaze.is_some()
    }
    /// Nothing of a face is missing.
    pub fn whole(&self) -> bool {
        self.mouth && self.lids && self.gaze.is_some()
    }

    /// What this one does not tell, from another.
    pub fn fill(&mut self, from: &Seen) {
        if !self.mouth && from.mouth {
            self.told.0[LOWER..].copy_from_slice(&from.told.0[LOWER..]);
            self.mouth = true;
        }
        if !self.lids && from.lids {
            self.told.0[..LOWER].copy_from_slice(&from.told.0[..LOWER]);
            (self.lids, self.closed) = (true, from.closed);
        }
        self.gaze = self.gaze.or(from.gaze);
    }

    /// Which of the mouth, the lids and the look are not the same in both.
    pub fn differs(&self, from: &Seen) -> [bool; 3] {
        [self.told.0[LOWER..] != from.told.0[LOWER..], self.closed != from.closed || self.told.0[..LOWER] != from.told.0[..LOWER], self.gaze != from.gaze]
    }

    /// A closed eye is no narrow one: its lids would go through each other.
    fn not_narrow_behind_its_lid(mut self) -> Self {
        self.told[Key::EyeSquintLeft] *= 1.0 - self.closed[0];
        self.told[Key::EyeSquintRight] *= 1.0 - self.closed[1];
        self
    }
}

/// `N` weights, little end first. None: this is something else (all of these go from 0 to 1).
pub fn weights<const N: usize>(from: &[u8]) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for (i, o) in out.iter_mut().enumerate() {
        let v = float(from, 4 * i)?;
        if !(-0.05..=2.0).contains(&v) {
            return None;
        }
        *o = v.clamp(0.0, 1.0);
    }
    Some(out)
}
pub fn float(from: &[u8], at: usize) -> Option<f32> {
    from.get(at..).and_then(|f| f.first_chunk()).map(|b| f32::from_le_bytes(*b))
}

/// Where an eye turned like this looks (+X right, +Y up and -Z ahead: a turn to the left and one up count up).
pub fn turned(q: [f32; 4]) -> Option<Vec2> {
    let q = Quat::from_array(q);
    (0.8..1.2).contains(&q.length_squared()).then(|| {
        let q = q.normalize();
        let right = (2.0 * (q.x * q.z - q.w * q.y)).clamp(-1.0, 1.0).asin();
        let up = (2.0 * (q.y * q.z + q.w * q.x)).atan2(q.w * q.w - q.x * q.x - q.y * q.y + q.z * q.z);
        Vec2::new(right.to_degrees(), up.to_degrees())
    })
}
/// Along this: right, up and ahead, of any length.
fn along(v: Vec3) -> Option<Vec2> {
    (v.is_finite() && v.z > 0.0).then(|| Vec2::new(v.x.atan2(v.z).to_degrees(), v.y.atan2(v.z).to_degrees()))
}
/// One that is not seen goes with the other.
pub fn both(eyes: [Option<Vec2>; 2]) -> Option<[Vec2; 2]> {
    eyes[0].or(eyes[1]).map(|e| eyes.map(|x| x.unwrap_or(e))).filter(|g| g.iter().all(|g| g.is_finite()))
}
/// VRCFaceTracking's measure of a look: one is a radian.
fn radians(right: f32, up: f32) -> Vec2 {
    Vec2::new(right.clamp(-1.0, 1.0).to_degrees(), up.clamp(-1.0, 1.0).to_degrees())
}
/// Where a look is a weight like any other, its whole is about as far as eyes turn. An estimate: nobody writes how far.
const FAR: f32 = 40.0;
fn as_weights(right: f32, up: f32) -> Vec2 {
    Vec2::new(right.clamp(-1.0, 1.0), up.clamp(-1.0, 1.0)) * FAR
}

/// Meta's names, in the order of its weights.
pub const META: [&str; 70] = [
    "BrowLowererL",
    "BrowLowererR",
    "CheekPuffL",
    "CheekPuffR",
    "CheekRaiserL",
    "CheekRaiserR",
    "CheekSuckL",
    "CheekSuckR",
    "ChinRaiserB",
    "ChinRaiserT",
    "DimplerL",
    "DimplerR",
    "EyesClosedL",
    "EyesClosedR",
    "EyesLookDownL",
    "EyesLookDownR",
    "EyesLookLeftL",
    "EyesLookLeftR",
    "EyesLookRightL",
    "EyesLookRightR",
    "EyesLookUpL",
    "EyesLookUpR",
    "InnerBrowRaiserL",
    "InnerBrowRaiserR",
    "JawDrop",
    "JawSidewaysLeft",
    "JawSidewaysRight",
    "JawThrust",
    "LidTightenerL",
    "LidTightenerR",
    "LipCornerDepressorL",
    "LipCornerDepressorR",
    "LipCornerPullerL",
    "LipCornerPullerR",
    "LipFunnelerLB",
    "LipFunnelerLT",
    "LipFunnelerRB",
    "LipFunnelerRT",
    "LipPressorL",
    "LipPressorR",
    "LipPuckerL",
    "LipPuckerR",
    "LipStretcherL",
    "LipStretcherR",
    "LipSuckLB",
    "LipSuckLT",
    "LipSuckRB",
    "LipSuckRT",
    "LipTightenerL",
    "LipTightenerR",
    "LipsToward",
    "LowerLipDepressorL",
    "LowerLipDepressorR",
    "MouthLeft",
    "MouthRight",
    "NoseWrinklerL",
    "NoseWrinklerR",
    "OuterBrowRaiserL",
    "OuterBrowRaiserR",
    "UpperLidRaiserL",
    "UpperLidRaiserR",
    "UpperLipRaiserL",
    "UpperLipRaiserR",
    "TongueTipInterdental",
    "TongueTipAlveolar",
    "TongueFrontDorsalPalate",
    "TongueMidDorsalPalate",
    "TongueBackDorsalVelar",
    "TongueOut",
    "TongueRetreat",
];
/// The upper half of a face is told by these.
const CLOSED: [usize; 2] = [12, 13];

/// Meta's weights. `mouth`, `lids`: that half is seen. `tongue`: the last ones are out, left, right, up and down instead (Virtual Desktop's
/// newer ones).
pub fn meta(w: &[f32; 70], mouth: bool, lids: bool, tongue: bool) -> Seen {
    use Key::*;
    let mut out = Seen { mouth, lids, ..Seen::default() };
    let t = &mut out.told;
    if lids {
        out.closed = CLOSED.map(|i| (w[i] + w[i] * w[i + 16]).min(1.0));
        for (k, i) in [
            (EyeWideLeft, 59),
            (EyeWideRight, 60),
            (EyeSquintLeft, 28),
            (EyeSquintRight, 29),
            (BrowInnerUpLeft, 22),
            (BrowInnerUpRight, 23),
            (BrowOuterUpLeft, 57),
            (BrowOuterUpRight, 58),
            (BrowPinchLeft, 0),
            (BrowLowererLeft, 0),
            (BrowPinchRight, 1),
            (BrowLowererRight, 1),
        ] {
            t[k] = w[i];
        }
    }
    if mouth {
        for (k, i) in [
            (JawOpen, 24),
            (JawLeft, 25),
            (JawRight, 26),
            (JawForward, 27),
            (MouthUpperLeft, 53),
            (MouthLowerLeft, 53),
            (MouthUpperRight, 54),
            (MouthLowerRight, 54),
            (MouthCornerPullLeft, 32),
            (MouthCornerSlantLeft, 32),
            (MouthCornerPullRight, 33),
            (MouthCornerSlantRight, 33),
            (MouthFrownLeft, 30),
            (MouthFrownRight, 31),
            (MouthLowerDownLeft, 51),
            (MouthLowerDownRight, 52),
            (MouthRaiserUpper, 9),
            (MouthRaiserLower, 8),
            (MouthDimpleLeft, 10),
            (MouthDimpleRight, 11),
            (MouthTightenerLeft, 48),
            (MouthTightenerRight, 49),
            (MouthPressLeft, 38),
            (MouthPressRight, 39),
            (MouthStretchLeft, 42),
            (MouthStretchRight, 43),
            (LipPuckerUpperLeft, 40),
            (LipPuckerLowerLeft, 40),
            (LipPuckerUpperRight, 41),
            (LipPuckerLowerRight, 41),
            (LipFunnelLowerLeft, 34),
            (LipFunnelUpperLeft, 35),
            (LipFunnelLowerRight, 36),
            (LipFunnelUpperRight, 37),
            (CheekPuffLeft, 2),
            (CheekPuffRight, 3),
            (CheekSuckLeft, 6),
            (CheekSuckRight, 7),
            (CheekSquintLeft, 4),
            (CheekSquintRight, 5),
            (NoseSneerLeft, 55),
            (NoseSneerRight, 56),
        ] {
            t[k] = w[i];
        }
        // Lips together are only that while the jaw is open.
        t[MouthClosed] = w[50].min(w[24]);
        for (up, deep, suck, sucked, down, lower, raised, wrinkled, below) in [
            (MouthUpperUpLeft, MouthUpperDeepenLeft, LipSuckUpperLeft, 45, MouthLowerDownLeft, LipSuckLowerLeft, 61, 55, 44),
            (MouthUpperUpRight, MouthUpperDeepenRight, LipSuckUpperRight, 47, MouthLowerDownRight, LipSuckLowerRight, 62, 56, 46),
        ] {
            // A wrinkled nose is taken for a raised lip too.
            let lip = (w[raised] - w[wrinkled]).max(0.0);
            (t[up], t[deep]) = (lip, lip);
            t[suck] = (1.0 - w[raised].powf(1.0 / 6.0)).min(w[sucked]) * (1.0 - lip);
            t[lower] = w[below] * (1.0 - t[down]);
        }
        if tongue {
            (t[TongueOut], t[TongueLeft], t[TongueRight], t[TongueUp], t[TongueDown]) = (w[63], w[64], w[65], w[66], w[67]);
        } else {
            (t[TongueOut], t[TongueCurlUp]) = (w[68], w[64]);
        }
    }
    out.not_narrow_behind_its_lid()
}

/// Words of another vocabulary: each a name, and what it moves. After a `-`: that goes up as the word goes below nothing. `{S}` is each side; in
/// what a name for both sides moves, both.
pub struct Words {
    ids: HashMap<String, usize>,
    moves: Vec<Vec<(Key, f32)>>,
}

impl Words {
    fn new<'a>(rows: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut out = Self { ids: HashMap::new(), moves: vec![] };
        for (name, moves) in rows {
            let sides: &[&str] = if name.contains("{S}") { &["Left", "Right"] } else { &[""] };
            for side in sides {
                let mut keys = vec![];
                for word in moves.split(' ') {
                    let (word, way) = word.strip_prefix('-').map_or((word, 1.0), |w| (w, -1.0));
                    let ways: &[&str] = if side.is_empty() && word.contains("{S}") { &["Left", "Right"] } else { std::slice::from_ref(side) };
                    let named = |s: &&str| KEYS.iter().find(|k| k.1 == word.replace("{S}", s)).map(|k| (k.0, way));
                    keys.extend(ways.iter().filter_map(named));
                }
                out.ids.insert(name.replace("{S}", side), out.moves.len());
                out.moves.push(keys);
            }
        }
        out
    }

    /// What was said, onto a face: a later word goes before an earlier one that moves the same.
    fn onto(&self, said: &[Option<f32>], face: &mut Told) {
        for (v, moves) in said.iter().zip(&self.moves).filter_map(|(v, m)| v.map(|v| (v, m))) {
            for (k, way) in moves {
                face[*k] = (v * way).clamp(0.0, 1.0);
            }
        }
    }
    /// Something of the lower half was said.
    fn mouth(&self, said: &[Option<f32>]) -> bool {
        said.iter().zip(&self.moves).any(|(v, m)| v.is_some() && m.iter().any(|k| k.0 as usize >= LOWER))
    }
}

/// The parameters VRCFaceTracking has for an avatar besides those that are called as a [`Key`] is, those for more of a face first.
const PARAMETERS: &[(&str, &str)] = &[
    ("BrowExpression", "BrowInnerUp{S} BrowOuterUp{S} -BrowLowerer{S} -BrowPinch{S}"),
    ("BrowExpression{S}", "BrowInnerUp{S} BrowOuterUp{S} -BrowLowerer{S} -BrowPinch{S}"),
    ("BrowUp", "BrowInnerUp{S} BrowOuterUp{S}"),
    ("BrowUp{S}", "BrowInnerUp{S} BrowOuterUp{S}"),
    ("BrowDown", "BrowLowerer{S} BrowPinch{S}"),
    ("BrowDown{S}", "BrowLowerer{S} BrowPinch{S}"),
    ("BrowInnerUp", "BrowInnerUp{S}"),
    ("BrowOuterUp", "BrowOuterUp{S}"),
    ("EyeWide", "EyeWide{S}"),
    ("EyeSquint", "EyeSquint{S}"),
    ("EyesSquint", "EyeSquint{S}"),
    ("CheekSquint", "CheekSquint{S}"),
    ("CheekPuffSuck", "CheekPuff{S} -CheekSuck{S}"),
    ("CheekSuck", "CheekSuck{S}"),
    ("CheekPuffSuck{S}", "CheekPuff{S} -CheekSuck{S}"),
    ("JawX", "JawRight -JawLeft"),
    ("JawZ", "JawForward"),
    ("MouthX", "MouthUpperRight MouthLowerRight -MouthUpperLeft -MouthLowerLeft"),
    ("MouthUpperX", "MouthUpperRight -MouthUpperLeft"),
    ("MouthLowerX", "MouthLowerRight -MouthLowerLeft"),
    ("LipSuckFunnelUpper", "LipSuckUpper{S} -LipFunnelUpper{S}"),
    ("LipSuckFunnelLower", "LipSuckLower{S} -LipFunnelLower{S}"),
    ("LipSuckFunnelUpper{S}", "LipSuckUpper{S} -LipFunnelUpper{S}"),
    ("LipSuckFunnelLower{S}", "LipSuckLower{S} -LipFunnelLower{S}"),
    ("LipSuck", "LipSuckUpper{S} LipSuckLower{S}"),
    ("LipSuckUpper", "LipSuckUpper{S}"),
    ("LipSuckLower", "LipSuckLower{S}"),
    ("LipFunnel", "LipFunnelUpper{S} LipFunnelLower{S}"),
    ("LipFunnelUpper", "LipFunnelUpper{S}"),
    ("LipFunnelLower", "LipFunnelLower{S}"),
    ("LipPucker", "LipPuckerUpper{S} LipPuckerLower{S}"),
    ("LipPuckerUpper", "LipPuckerUpper{S}"),
    ("LipPuckerLower", "LipPuckerLower{S}"),
    ("LipPucker{S}", "LipPuckerUpper{S} LipPuckerLower{S}"),
    ("MouthOpen", "MouthUpperUp{S} MouthLowerDown{S}"),
    ("MouthUpperUp", "MouthUpperUp{S}"),
    ("MouthLowerDown", "MouthLowerDown{S}"),
    ("MouthTightenerStretch", "MouthTightener{S} -MouthStretch{S}"),
    ("MouthTightenerStretch{S}", "MouthTightener{S} -MouthStretch{S}"),
    ("MouthTightener", "MouthTightener{S}"),
    ("MouthStretch", "MouthStretch{S}"),
    ("MouthPress", "MouthPress{S}"),
    ("MouthDimple", "MouthDimple{S}"),
    ("NoseSneer", "NoseSneer{S}"),
    ("SmileSad", "MouthCornerPull{S} MouthCornerSlant{S} -MouthFrown{S}"),
    ("SmileFrown", "MouthCornerPull{S} MouthCornerSlant{S} -MouthFrown{S}"),
    ("MouthCornerY", "MouthCornerSlant{S} -MouthFrown{S}"),
    ("SmileSad{S}", "MouthCornerPull{S} MouthCornerSlant{S} -MouthFrown{S}"),
    ("SmileFrown{S}", "MouthCornerPull{S} MouthCornerSlant{S} -MouthFrown{S}"),
    ("MouthCornerY{S}", "MouthCornerSlant{S} -MouthFrown{S}"),
    ("MouthSmile{S}", "MouthCornerPull{S} MouthCornerSlant{S}"),
    ("MouthSad{S}", "MouthFrown{S}"),
    ("TongueX", "TongueRight -TongueLeft"),
    ("TongueY", "TongueUp -TongueDown"),
    ("TongueArchY", "TongueCurlUp"),
];
/// What it says of the eyes themselves.
const EYES: [&str; 15] = [
    "EyeX",
    "EyeLeftX",
    "EyeRightX",
    "EyeY",
    "EyeLeftY",
    "EyeRightY",
    "EyeClosed",
    "EyeClosedLeft",
    "EyeClosedRight",
    "EyeOpen",
    "EyeOpenLeft",
    "EyeOpenRight",
    "EyeLid",
    "EyeLidLeft",
    "EyeLidRight",
];

/// Its parameters, and after them the eyes'.
fn parameters() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(|| {
        // (Those made up of others are nobody's to send, and a look is told as the eyes' own.)
        let own = KEYS.iter().filter(|k| ((Key::EyeLookDownLeft as usize + 1)..Key::GrinRight as usize).contains(&(k.0 as usize))).map(|k| (k.1, k.1));
        Words::new(PARAMETERS.iter().copied().chain(own).chain(EYES.map(|e| (e, ""))))
    })
}

/// A number told in switches, for avatars with little room: `Name1`, `Name2`, `Name4`..., and `NameNegative`.
#[derive(Clone, Copy, Default)]
struct Bits {
    there: u32,
    on: u32,
    below: bool,
}

/// The parameters VRCFaceTracking sent the avatar it knows, as far as they came: each comes when it changes.
#[derive(Default)]
pub struct Parameters {
    said: Vec<Option<f32>>,
    bits: Vec<Bits>,
}

impl Parameters {
    /// `name`: after "v2/". Whether that is one of them.
    fn hear(&mut self, name: &str, said: &Args) -> bool {
        let words = parameters();
        if self.said.is_empty() {
            self.said = vec![None; words.moves.len()];
            self.bits = vec![Bits::default(); words.moves.len()];
        }
        if let (Some(v), Some(id)) = (said.floats().first(), words.ids.get(name)) {
            self.said[*id] = v.is_finite().then_some(*v);
            return true;
        }
        let Some(on) = said.on else { return false };
        let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let number = &name[plain.len()..];
        let below = number.is_empty().then(|| name.strip_suffix("Negative")).flatten();
        let Some(id) = words.ids.get(below.unwrap_or(plain)) else { return false };
        let b = &mut self.bits[*id];
        if below.is_some() {
            b.below = on;
        } else if let Some(bit) = number.parse::<u32>().ok().filter(|n| n.is_power_of_two() && *n <= 128) {
            b.there |= bit;
            b.on = if on { b.on | bit } else { b.on & !bit };
        } else {
            // (The number as one switch says less than the number: an avatar that has this one alone shows next to nothing of a face.)
            return false;
        }
        if b.there != 0 {
            // (Each is told once it changes. Those below the highest are there, and nobody has less than two.)
            let whole = ((b.there | 2) + 1).next_power_of_two() - 1;
            self.said[*id] = Some(b.on as f32 / whole as f32 * if b.below { -1.0 } else { 1.0 });
        }
        true
    }

    fn seen(&self) -> Seen {
        let words = parameters();
        if self.said.is_empty() {
            return Seen::default();
        }
        let mut out = Seen { mouth: words.mouth(&self.said), ..Seen::default() };
        words.onto(&self.said, &mut out.told);
        let eyes = &self.said[self.said.len() - EYES.len()..];
        // For both, or each its own.
        let each = |at: usize, k: usize| eyes[at + 1 + k].or(eyes[at]);
        let look = |k: usize| each(0, k).or(each(3, k)).map(|_| radians(each(0, k).unwrap_or(0.0), each(3, k).unwrap_or(0.0)));
        out.gaze = both([look(0), look(1)]);
        // How far open a lid is: three quarters of it, and the last one how wide the eye is.
        let lid = |k: usize| each(12, k);
        let closed = |k: usize| each(6, k).or(each(9, k).map(|o| 1.0 - o)).or(lid(k).map(|l| 1.0 - l / 0.75)).map(|c| c.clamp(0.0, 1.0));
        if let Some(c) = closed(0).or(closed(1)) {
            out.lids = true;
            out.closed = [0, 1].map(|k| closed(k).unwrap_or(c));
            for (k, wide) in [Key::EyeWideLeft, Key::EyeWideRight].into_iter().enumerate() {
                if let Some(l) = lid(k) {
                    out.told[wide] = out.told[wide].max(((l - 0.75) / 0.25).clamp(0.0, 1.0));
                }
            }
        }
        out.not_narrow_behind_its_lid()
    }
}

/// ARKit's names, and Project Babble's own beside them.
const ARKIT: &[(&str, &str)] = &[
    ("eyeWide{S}", "EyeWide{S}"),
    ("eyeSquint{S}", "EyeSquint{S}"),
    ("browInnerUp", "BrowInnerUp{S}"),
    ("browOuterUp{S}", "BrowOuterUp{S}"),
    ("browDown{S}", "BrowLowerer{S} BrowPinch{S}"),
    ("combinedEyeWiden", "EyeWide{S} BrowInnerUp{S} BrowOuterUp{S}"),
    ("combinedEyeSquint", "EyeSquint{S}"),
    ("combinedEyeBrow", "BrowLowerer{S} BrowPinch{S}"),
    ("leftEyeWiden", "EyeWideLeft BrowInnerUpLeft BrowOuterUpLeft"),
    ("rightEyeWiden", "EyeWideRight BrowInnerUpRight BrowOuterUpRight"),
    ("leftEyeSquint", "EyeSquintLeft"),
    ("rightEyeSquint", "EyeSquintRight"),
    ("leftEyeBrow", "BrowLowererLeft BrowPinchLeft"),
    ("rightEyeBrow", "BrowLowererRight BrowPinchRight"),
    ("cheekSquint{S}", "CheekSquint{S}"),
    ("cheekPuff", "CheekPuff{S}"),
    ("cheekPuff{S}", "CheekPuff{S}"),
    ("cheekSuck{S}", "CheekSuck{S}"),
    ("jawOpen", "JawOpen"),
    ("jawForward", "JawForward"),
    ("jawLeft", "JawLeft"),
    ("jawRight", "JawRight"),
    ("mouthClose", "MouthClosed"),
    ("mouthFunnel", "LipFunnelUpper{S} LipFunnelLower{S}"),
    ("mouthPucker", "LipPuckerUpper{S} LipPuckerLower{S}"),
    ("mouthLeft", "MouthUpperLeft MouthLowerLeft"),
    ("mouthRight", "MouthUpperRight MouthLowerRight"),
    ("mouthRollUpper", "LipSuckUpper{S}"),
    ("mouthRollLower", "LipSuckLower{S}"),
    ("mouthShrugUpper", "MouthRaiserUpper"),
    ("mouthShrugLower", "MouthRaiserLower"),
    ("mouthSmile{S}", "MouthCornerPull{S} MouthCornerSlant{S}"),
    ("mouthFrown{S}", "MouthFrown{S}"),
    ("mouthDimple{S}", "MouthDimple{S}"),
    ("mouthUpperUp{S}", "MouthUpperUp{S} MouthUpperDeepen{S}"),
    ("mouthLowerDown{S}", "MouthLowerDown{S}"),
    ("mouthPress{S}", "MouthPress{S}"),
    ("mouthStretch{S}", "MouthStretch{S}"),
    ("noseSneer{S}", "NoseSneer{S}"),
    ("tongueOut", "TongueOut"),
    ("tongueUp", "TongueUp"),
    ("tongueDown", "TongueDown"),
    ("tongueLeft", "TongueLeft"),
    ("tongueRight", "TongueRight"),
    ("tongueCurlUp", "TongueCurlUp"),
];
fn arkit() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(|| Words::new(ARKIT.iter().copied()))
}

/// Project Babble's messages, one number each.
#[derive(Default)]
pub struct Babble {
    said: Vec<Option<f32>>,
    /// Right, up and open, the left eye's first.
    eyes: [Option<f32>; 6],
}
/// Its eyes', from their second letter: some of it writes the first one small.
const BABBLES_EYES: [&str; 6] = ["eftEyeX", "ightEyeX", "eftEyeY", "ightEyeY", "eftEyeLid", "ightEyeLid"];

impl Babble {
    pub fn hear(&mut self, address: &str, said: &Args) -> bool {
        let (Some(v), Some(name)) = (said.floats().first().filter(|v| v.is_finite()), address.strip_prefix('/')) else { return false };
        let Some(first) = name.chars().next().filter(char::is_ascii) else { return false };
        if let Some(i) = BABBLES_EYES.iter().position(|e| *e == &name[1..]) {
            self.eyes[i] = Some(*v);
            return true;
        }
        let words = arkit();
        let id = words.ids.get(name).or_else(|| words.ids.get(&format!("{}{}", first.to_ascii_lowercase(), &name[1..])));
        let Some(id) = id else { return false };
        self.said.resize(words.moves.len(), None);
        self.said[*id] = Some(*v);
        true
    }

    pub fn seen(&self) -> Seen {
        let words = arkit();
        let mut out = Seen { mouth: words.mouth(&self.said), ..Seen::default() };
        words.onto(&self.said, &mut out.told);
        let e = &self.eyes;
        out.gaze = both([0, 1].map(|k| e[k].or(e[2 + k]).map(|_| as_weights(e[k].unwrap_or(0.0), e[2 + k].unwrap_or(0.0)))));
        if let Some(open) = e[4].or(e[5]) {
            (out.lids, out.closed) = (true, [4, 5].map(|k| 1.0 - e[k].unwrap_or(open).clamp(0.0, 1.0)));
        }
        out.not_narrow_behind_its_lid()
    }
}

/// PICO's names, in the order of its weights (what follows them is what a voice says).
const PICO: [&str; 52] = [
    "eyeLookDownLeft",
    "noseSneerLeft",
    "eyeLookInLeft",
    "browInnerUp",
    "browDownRight",
    "mouthClose",
    "mouthLowerDownRight",
    "jawOpen",
    "mouthUpperUpRight",
    "mouthShrugUpper",
    "mouthFunnel",
    "eyeLookInRight",
    "eyeLookDownRight",
    "noseSneerRight",
    "mouthRollUpper",
    "jawRight",
    "browDownLeft",
    "mouthShrugLower",
    "mouthRollLower",
    "mouthSmileLeft",
    "mouthPressLeft",
    "mouthSmileRight",
    "mouthPressRight",
    "mouthDimpleRight",
    "mouthLeft",
    "jawForward",
    "eyeSquintLeft",
    "mouthFrownLeft",
    "eyeBlinkLeft",
    "cheekSquintLeft",
    "browOuterUpLeft",
    "eyeLookUpLeft",
    "jawLeft",
    "mouthStretchLeft",
    "mouthPucker",
    "eyeLookUpRight",
    "browOuterUpRight",
    "cheekSquintRight",
    "eyeBlinkRight",
    "mouthUpperUpLeft",
    "mouthFrownRight",
    "eyeSquintRight",
    "mouthStretchRight",
    "cheekPuff",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "eyeWideRight",
    "eyeWideLeft",
    "mouthRight",
    "mouthDimpleLeft",
    "mouthLowerDownLeft",
    "tongueOut",
];

pub fn pico(w: &[f32; 72]) -> Seen {
    let words = arkit();
    let mut out = Seen { mouth: true, lids: true, closed: [w[28], w[38]], ..Seen::default() };
    let mut said = vec![None; words.moves.len()];
    for (name, v) in PICO.iter().zip(w) {
        if let Some(id) = words.ids.get(*name) {
            said[*id] = Some(*v);
        }
    }
    words.onto(&said, &mut out.told);
    out.gaze = Some([as_weights(w[2] - w[44], w[31] - w[0]), as_weights(w[45] - w[11], w[35] - w[12])]);
    out.not_narrow_behind_its_lid()
}

/// A packet of PICO Connect's: sixteen bytes that say what it is, the older ones without them; then its time and the weights.
pub fn pico_packet(from: &[u8], older: bool) -> Option<Seen> {
    const HEAD: usize = 16;
    const FACE: u8 = 2;
    let body = if older { from } else { from.get(HEAD..).filter(|_| from[2] == FACE)? };
    weights(body.get(8..)?).map(|w| pico(&w))
}

/// HTC's fourteen weights of the eyes, and its thirty-seven of the lips.
fn htc_eyes(w: &[f32; 14]) -> Seen {
    use Key::*;
    let mut out = Seen { lids: true, closed: [w[0] + w[0] * w[4], w[2] + w[2] * w[5]].map(|c| c.min(1.0)), ..Seen::default() };
    // (Nothing in these headsets sees a brow: it goes with the eye.)
    for (k, i) in [
        (EyeWideLeft, 1),
        (BrowInnerUpLeft, 1),
        (BrowOuterUpLeft, 1),
        (EyeWideRight, 3),
        (BrowInnerUpRight, 3),
        (BrowOuterUpRight, 3),
        (EyeSquintLeft, 4),
        (BrowPinchLeft, 4),
        (BrowLowererLeft, 4),
        (EyeSquintRight, 5),
        (BrowPinchRight, 5),
        (BrowLowererRight, 5),
    ] {
        out.told[k] = w[i];
    }
    out.gaze = Some([as_weights(w[10] - w[8], w[12] - w[6]), as_weights(w[11] - w[9], w[13] - w[7])]);
    out.not_narrow_behind_its_lid()
}
fn htc_lips(w: &[f32; 37]) -> Seen {
    use Key::*;
    let mut out = Seen { mouth: true, ..Seen::default() };
    let t = &mut out.told;
    for (k, i) in [
        (JawRight, 0),
        (JawLeft, 1),
        (JawForward, 2),
        (MouthClosed, 4),
        (MouthUpperRight, 5),
        (MouthUpperLeft, 6),
        (MouthLowerRight, 7),
        (MouthLowerLeft, 8),
        (LipFunnelUpperLeft, 9),
        (LipFunnelUpperRight, 9),
        (LipFunnelLowerLeft, 10),
        (LipFunnelLowerRight, 10),
        (LipPuckerUpperLeft, 11),
        (LipPuckerUpperRight, 11),
        (LipPuckerLowerLeft, 11),
        (LipPuckerLowerRight, 11),
        (MouthCornerPullRight, 12),
        (MouthCornerSlantRight, 12),
        (MouthCornerPullLeft, 13),
        (MouthCornerSlantLeft, 13),
        (MouthFrownRight, 14),
        (MouthFrownLeft, 15),
        (CheekPuffRight, 16),
        (CheekPuffLeft, 17),
        (CheekSuckLeft, 18),
        (CheekSuckRight, 18),
        (LipSuckUpperLeft, 23),
        (LipSuckUpperRight, 23),
        (LipSuckLowerLeft, 24),
        (LipSuckLowerRight, 24),
        (MouthRaiserLower, 25),
        (TongueLeft, 27),
        (TongueRight, 28),
        (TongueUp, 29),
        (TongueDown, 30),
    ] {
        t[k] = w[i];
    }
    // Its jaw is open or behind closed lips, never both; a lip rolled out is counted as one raised too.
    t[JawOpen] = (w[3] + w[4]).min(1.0);
    t[MouthRaiserUpper] = (w[25] - w[23]).max(0.0);
    for (up, deep, i) in [(MouthUpperUpRight, MouthUpperDeepenRight, 19), (MouthUpperUpLeft, MouthUpperDeepenLeft, 20)] {
        let v = (w[i] - w[9]).max(0.0);
        (t[up], t[deep]) = (v, v);
    }
    (t[MouthLowerDownRight], t[MouthLowerDownLeft]) = ((w[21] - w[10]).max(0.0), (w[22] - w[10]).max(0.0));
    t[TongueOut] = (w[26] + w[32]) / 2.0;
    out
}

/// A packet of ALVR's: pieces, each eight letters and then as many numbers as they say.
pub fn alvr_packet(mut from: &[u8]) -> Option<Seen> {
    let mut out = Seen::default();
    let mut look = None;
    while let Some((what, rest)) = from.split_first_chunk::<8>() {
        let (piece, long) = match what {
            b"EyesQuat" => {
                let eye = |at| Some([float(rest, at)?, float(rest, at + 4)?, float(rest, at + 8)?, float(rest, at + 12)?]);
                look = both([turned(eye(0)?), turned(eye(16)?)]);
                (Seen::default(), 8)
            }
            b"CombQuat" => {
                let one = turned([float(rest, 0)?, float(rest, 4)?, float(rest, 8)?, float(rest, 12)?]);
                look = look.or(both([one; 2]));
                (Seen::default(), 4)
            }
            b"FaceFb\0\0" => {
                let mut w = [0.0; 70];
                w[..63].copy_from_slice(&weights::<63>(rest)?);
                (meta(&w, true, true, false), 63)
            }
            b"Face2Fb\0" => (meta(&weights(rest)?, true, true, false), 70),
            b"FacePico" => (pico(&weights(rest)?), 72),
            b"EyesHtc\0" => (htc_eyes(&weights(rest)?), 14),
            b"LipHtc\0\0" => (htc_lips(&weights(rest)?), 37),
            // (A newer one's: how long it is, only that one knows.)
            _ => break,
        };
        out.fill(&piece);
        from = rest.get(4 * long..)?;
    }
    // The eyes themselves go before what a face's weights say of them.
    out.gaze = look.or(out.gaze);
    out.anything().then_some(out)
}

/// The Bigscreen Beyond's eyes, as its own software leaves them in memory: both eyes' and one direction, how sure it is, when; then
/// whether they are valid and how far each is closed.
pub const BEYOND: usize = 72;
pub fn beyond(raw: &[u8]) -> Option<Seen> {
    if raw.get(48..52)? != 1i32.to_le_bytes() {
        return None;
    }
    let closed = [float(raw, 52)?, float(raw, 56)?];
    if !closed.iter().all(|c| (-0.05..=1.5).contains(c)) {
        return None;
    }
    let eye = |at| {
        let v = Vec3::new(float(raw, at)?, float(raw, at + 4)?, float(raw, at + 8)?).try_normalize()?;
        Some(Vec2::new(v.x.asin().to_degrees(), v.y.asin().to_degrees()))
    };
    Some(Seen { lids: true, closed: closed.map(|c| c.clamp(0.0, 1.0)), gaze: both([eye(0), eye(12)]), ..Seen::default() })
}

/// What one message of OSC says: its numbers, a switch, bytes. The rest of it is of no use here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Args<'a> {
    floats: [f32; 6],
    many: usize,
    on: Option<bool>,
    blob: Option<&'a [u8]>,
}
impl Args<'_> {
    fn floats(&self) -> &[f32] {
        &self.floats[..self.many]
    }
    #[cfg(test)]
    pub fn of(floats: &[f32]) -> Self {
        let mut out = Self { many: floats.len(), ..Self::default() };
        out.floats[..floats.len()].copy_from_slice(floats);
        out
    }
}

/// Bundles in bundles: nobody goes deeper than this.
const DEEP: u8 = 4;

/// Every message of a packet. Nothing is copied: there may be ten thousand a second.
pub fn messages<'a>(packet: &'a [u8], to: &mut dyn FnMut(&'a str, &Args<'a>)) {
    walk(packet, DEEP, to);
}
fn walk<'a>(packet: &'a [u8], deep: u8, to: &mut dyn FnMut(&'a str, &Args<'a>)) {
    let Some(inside) = packet.strip_prefix(b"#bundle\0") else {
        if let Some((address, args)) = message(packet) {
            to(address, &args);
        }
        return;
    };
    // After the time: elements, each its length and then itself.
    let mut rest = inside.get(8..).unwrap_or(&[]);
    while let Some((long, after)) = rest.split_first_chunk::<4>() {
        let Some(element) = after.get(..u32::from_be_bytes(*long) as usize) else { return };
        if deep > 0 {
            walk(element, deep - 1, to);
        }
        rest = &after[element.len()..];
    }
}
/// Text ends with a zero, and what follows begins at a fourth byte.
fn text(from: &[u8]) -> Option<(&str, &[u8])> {
    let end = from.iter().position(|b| *b == 0)?;
    Some((std::str::from_utf8(&from[..end]).ok()?, from.get((end + 4) & !3..).unwrap_or(&[])))
}
fn message(from: &[u8]) -> Option<(&str, Args<'_>)> {
    let (address, rest) = text(from)?;
    let (kinds, mut rest) = text(rest)?;
    let mut out = Args::default();
    for kind in kinds.strip_prefix(',')?.bytes() {
        match kind {
            b'T' | b'F' => out.on = Some(kind == b'T'),
            b'f' | b'i' | b'b' => {
                let (four, after) = rest.split_first_chunk::<4>()?;
                rest = after;
                if kind == b'b' {
                    let long = u32::from_be_bytes(*four) as usize;
                    out.blob = Some(rest.get(..long)?);
                    rest = rest.get(long.checked_add(3)? & !3..).unwrap_or(&[]);
                } else if kind == b'f' && out.many < out.floats.len() {
                    out.floats[out.many] = f32::from_be_bytes(*four);
                    out.many += 1;
                }
            }
            _ => return None,
        }
    }
    Some((address, out))
}

/// Who said something in OSC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tongue {
    SteamLink,
    /// VRChat's message with a whole face.
    Face,
    /// VRCFaceTracking to an avatar's parameters.
    Avatar,
    /// VRChat's messages for the eyes alone.
    Eyes,
}

/// What came in OSC on VRChat's port, or on the one Steam Link is given.
#[derive(Default)]
pub struct Osc {
    /// Steam Link's: Meta's weights, which of the two halves were told, and where both eyes look.
    meta: Option<Box<[f32; 70]>>,
    halves: [bool; 2],
    look: Option<Vec2>,
    face: Option<Seen>,
    avatar: Parameters,
    shut: Option<f32>,
    eyes: Option<[Vec2; 2]>,
}

impl Osc {
    pub fn hear(&mut self, address: &str, said: &Args) -> Option<Tongue> {
        let floats = said.floats();
        if let Some(name) = address.strip_prefix("/avatar/parameters/") {
            let name = name.strip_prefix("v2/").or_else(|| name.rsplit_once("/v2/").map(|n| n.1))?;
            return self.avatar.hear(name, said).then_some(Tongue::Avatar);
        }
        if let Some(name) = address.strip_prefix("/sl/") {
            if name == "eyeTrackedGazePoint" {
                let [x, y, z] = *floats.first_chunk::<3>()?;
                self.look = along(Vec3::new(x, y, -z));
                return Some(Tongue::SteamLink);
            }
            // (It has written "Tounge" for a while.)
            let name = name.strip_prefix("xrfb/facew/")?;
            let (name, v) = (name.strip_prefix("Tounge").unwrap_or(name), floats.first().filter(|v| v.is_finite())?);
            static WHICH: OnceLock<HashMap<&str, usize>> = OnceLock::new();
            let which = WHICH.get_or_init(|| {
                let tongues = META.iter().enumerate().filter_map(|(i, n)| n.strip_prefix("Tongue").map(|n| (n, i)));
                META.iter().enumerate().map(|(i, n)| (*n, i)).chain(tongues).collect()
            });
            let i = *which.get(name)?;
            self.meta.get_or_insert_with(|| Box::new([0.0; 70]))[i] = v.clamp(0.0, 1.0);
            // The upper half is seen where a lid is; a jaw or lip says the lower one is.
            self.halves[0] |= CLOSED.contains(&i);
            self.halves[1] |= (24..=27).contains(&i) || (30..=54).contains(&i);
            return Some(Tongue::SteamLink);
        }
        if address == "/tracking/face/v1" {
            self.face = Some(whole_face(said.blob?)?);
            return Some(Tongue::Face);
        }
        self.eyes_say(address.strip_prefix("/tracking/eye/")?, floats)
    }

    /// docs.vrchat.com/docs/osc-eye-tracking: degrees with down and right above nothing, or directions with right, up and ahead.
    fn eyes_say(&mut self, what: &str, floats: &[f32]) -> Option<Tongue> {
        if !floats.iter().all(|f| f.is_finite()) {
            return None;
        }
        let told = match (what, floats) {
            ("EyesClosedAmount", &[closed, ..]) => {
                self.shut = Some(closed.clamp(0.0, 1.0));
                return Some(Tongue::Eyes);
            }
            ("CenterPitchYaw" | "CenterPitchYawDist", &[down, right, ..]) => [Some(Vec2::new(right, -down)); 2],
            ("LeftRightPitchYaw", &[down, right, other_down, other_right, ..]) => [Some(Vec2::new(right, -down)), Some(Vec2::new(other_right, -other_down))],
            ("CenterVec" | "CenterVecFull", &[x, y, z, ..]) => [along(Vec3::new(x, y, z)); 2],
            ("LeftRightVec", &[x, y, z, a, b, c]) => [along(Vec3::new(x, y, z)), along(Vec3::new(a, b, c))],
            _ => return None,
        };
        self.eyes = both(told);
        Some(Tongue::Eyes)
    }

    pub fn seen(&self, who: Tongue) -> Seen {
        match who {
            Tongue::SteamLink => {
                let mut out = self.meta.as_ref().map(|w| meta(w, self.halves[1], self.halves[0], false)).unwrap_or_default();
                out.gaze = both([self.look; 2]);
                out
            }
            Tongue::Face => self.face.unwrap_or_default(),
            Tongue::Avatar => self.avatar.seen(),
            Tongue::Eyes => {
                let mut out = Seen { gaze: self.eyes, ..Seen::default() };
                if let Some(shut) = self.shut {
                    (out.lids, out.closed) = (true, [shut; 2]);
                }
                out
            }
        }
    }
}

/// VRChat's message with a whole face (its avatar documentation, "OSC Face Tracking"): 102 bytes, each a movement from nothing to all of it.
/// Eight are where the eyes look, two how far they are closed, four are the pupils'; then these, up to the tongue's.
const WHOLE: usize = 102;
fn whole_face(from: &[u8]) -> Option<Seen> {
    let from: &[u8; WHOLE] = from.try_into().ok()?;
    let v = |i: usize| f32::from(from[i]) / 255.0;
    let mut out = Seen { mouth: true, lids: true, closed: [v(9), v(8)], ..Seen::default() };
    out.gaze = Some([radians(v(5) - v(4), v(6) - v(7)), radians(v(0) - v(1), v(2) - v(3))]);
    for (at, k) in BYTES {
        out.told[*k] = v(*at);
    }
    Some(out.not_narrow_behind_its_lid())
}
/// Which byte is which, but for the few no avatar of ours has a shape for.
const BYTES: &[(usize, Key)] = {
    use Key::*;
    &[
        (14, EyeSquintRight),
        (15, EyeSquintLeft),
        (16, EyeWideRight),
        (17, EyeWideLeft),
        (18, BrowPinchRight),
        (19, BrowPinchLeft),
        (20, BrowLowererRight),
        (21, BrowLowererLeft),
        (22, BrowInnerUpRight),
        (23, BrowInnerUpLeft),
        (24, BrowOuterUpRight),
        (25, BrowOuterUpLeft),
        (30, CheekSquintRight),
        (31, CheekSquintLeft),
        (32, CheekPuffRight),
        (33, CheekPuffLeft),
        (34, CheekSuckRight),
        (35, CheekSuckLeft),
        (36, JawOpen),
        (37, JawRight),
        (38, JawLeft),
        (39, JawForward),
        (43, MouthClosed),
        (44, LipSuckUpperRight),
        (45, LipSuckUpperLeft),
        (46, LipSuckLowerRight),
        (47, LipSuckLowerLeft),
        (50, LipFunnelUpperRight),
        (51, LipFunnelUpperLeft),
        (52, LipFunnelLowerRight),
        (53, LipFunnelLowerLeft),
        (54, LipPuckerUpperRight),
        (55, LipPuckerUpperLeft),
        (56, LipPuckerLowerRight),
        (57, LipPuckerLowerLeft),
        (58, MouthUpperUpRight),
        (59, MouthUpperUpLeft),
        (60, MouthUpperDeepenRight),
        (61, MouthUpperDeepenLeft),
        (62, NoseSneerRight),
        (63, NoseSneerLeft),
        (64, MouthLowerDownRight),
        (65, MouthLowerDownLeft),
        (66, MouthUpperRight),
        (67, MouthUpperLeft),
        (68, MouthLowerRight),
        (69, MouthLowerLeft),
        (70, MouthCornerPullRight),
        (71, MouthCornerPullLeft),
        (72, MouthCornerSlantRight),
        (73, MouthCornerSlantLeft),
        (74, MouthFrownRight),
        (75, MouthFrownLeft),
        (76, MouthStretchRight),
        (77, MouthStretchLeft),
        (78, MouthDimpleRight),
        (79, MouthDimpleLeft),
        (80, MouthRaiserUpper),
        (81, MouthRaiserLower),
        (82, MouthPressRight),
        (83, MouthPressLeft),
        (84, MouthTightenerRight),
        (85, MouthTightenerLeft),
        (86, TongueOut),
        (87, TongueUp),
        (88, TongueDown),
        (89, TongueRight),
        (90, TongueLeft),
        (93, TongueCurlUp),
    ]
};

#[cfg(test)]
mod tests;
