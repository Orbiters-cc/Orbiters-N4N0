//! The face by meaning, on whatever blend shapes an avatar has: its descriptor's visemes and eyelids, and shapes known by
//! name, those of the usual bases, of face tracking (ARKit's and VRCFaceTracking's), of VRM and of MMD.
use crate::format::{Character, ShapeAt};
use crate::measure::norm;
use crate::pose::Face;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct Faces {
    /// Which shapes show which part of a face, and how far at 1.
    shapes: Vec<(FaceField, ShapeAt, f32)>,
    /// Those the avatar wears a part of all the time, and how much: only the rest of the way is left.
    worn: Vec<(ShapeAt, f32)>,
    /// The descriptor's eyelids: blink, looking up, looking down.
    pub lids: [Option<ShapeAt>; 3],
    /// What only a person's own face moves, while the avatar is worn: the visemes and what a headset sees ([`Faces::told`]).
    told: Vec<ShapeAt>,
}

/// The names one shape goes by; the first an avatar has wins. A field may have several rows: each adds its shape. One for both sides
/// stands last in both sides' rows: it moves as far as the side that moves more.
const NAMES: &[(FaceField, &[&str], f32)] = {
    use FaceField::*;
    &[
        (
            BlinkL,
            &["Blink_L", "eyeBlinkLeft", "EyeClosedLeft", "vrc.blink_left", "blink_left", "wink_left", "wink_l", "eye_close_l", "Fcl_EYE_Close_L", "ウィンク"],
            1.0,
        ),
        (
            BlinkR,
            &[
                "Blink_R",
                "eyeBlinkRight",
                "EyeClosedRight",
                "vrc.blink_right",
                "blink_right",
                "wink_right",
                "wink_r",
                "eye_close_r",
                "Fcl_EYE_Close_R",
                "ウィンク右",
            ],
            1.0,
        ),
        (Wide, &["EyesWide", "eyeWide", "EyeWideLeft", "EyeWide_L", "EyesWide_L", "Fcl_EYE_Surprised", "WideEyes", "びっくり"], 1.0),
        (Wide, &["EyeWideRight", "EyeWide_R", "EyesWide_R"], 1.0),
        (Squint, &["Eye_Squeeze_Both"], 0.45),
        (Squint, &["LidLow_L", "eyeSquintLeft", "EyeSqueeze_L", "EyesSquint", "EyeSquint", "Squint"], 0.6),
        (Squint, &["LidLow_R", "eyeSquintRight", "EyeSqueeze_R"], 0.6),
        (Angry, &["Eye_Angry_Both", "EyesAngry", "AngryEyes"], 1.0),
        (Sad, &["Sad", "EyesSad", "SadEyes", "Fcl_BRW_Sorrow", "困る"], 1.0),
        (BrowUpL, &["BrowUp_L", "browOuterUpLeft", "BrowUpLeft", "BrowRaise_L", "BrowUp", "BrowsUp", "EyebrowsUp", "browInnerUp"], 1.0),
        (BrowUpR, &["BrowUp_R", "browOuterUpRight", "BrowUpRight", "BrowRaise_R", "BrowUp", "BrowsUp", "EyebrowsUp", "browInnerUp"], 1.0),
        (BrowDownL, &["BrowDown_L", "browDownLeft", "BrowLowererLeft", "BrowAngry_L", "BrowDown", "BrowsDown", "EyebrowsDown"], 1.0),
        (BrowDownR, &["BrowDown_R", "browDownRight", "BrowLowererRight", "BrowAngry_R", "BrowDown", "BrowsDown", "EyebrowsDown"], 1.0),
        (PupilsUp, &["PupilsBig_L", "PupilsBig", "PupilBig", "PupilDilate", "PupilsDilate", "EyeDilation"], 1.0),
        (PupilsUp, &["PupilsBig_R"], 1.0),
        (PupilsDown, &["PupilsSmall_L", "PupilsSmall", "PupilSmall", "PupilConstrict", "PupilsConstrict", "EyeConstrict"], 1.0),
        (PupilsDown, &["PupilsSmall_R"], 1.0),
        (SmileL, &["Smile_L", "mouthSmileLeft", "mouth_smile_l", "MouthCornerPullLeft", "LipSmile_L"], 1.0),
        (SmileR, &["Smile_R", "mouthSmileRight", "mouth_smile_r", "MouthCornerPullRight", "LipSmile_R"], 1.0),
        (Smile, &["Smile", "mouth_smile", "mouth_smile_1", "Fcl_MTH_Fun", "にっこり", "にやり", "MouthHappy"], 1.0),
        (Frown, &["Frown", "mouthFrown", "mouthFrownLeft", "MouthFrown_L", "MouthSadLeft", "MouthSad_L", "MouthSad"], 1.0),
        (Frown, &["mouthFrownRight", "MouthFrown_R", "MouthSadRight", "MouthSad_R"], 1.0),
        (Jaw, &["MouthOpen", "LipTrack_JawOpen", "jawOpen", "OpenMouth"], 1.0),
        (GrinL, &["Grin_L", "Grin"], 1.0),
        (GrinR, &["Grin_R", "Grin"], 1.0),
        (NoseSnarl, &["NoseSnarl", "noseSneer", "noseSneerLeft", "NoseSneer_L", "Snarl"], 1.0),
        (NoseSnarl, &["noseSneerRight", "NoseSneer_R"], 1.0),
        (Pucker, &["LipTrack_Pout_Pucker", "mouthPucker", "LipPucker", "MouthPout", "Pucker", "Pout"], 0.7),
        (CheekPuff, &["CheekPuff", "CheekPuffLeft", "CheekPuff_L", "CheeksPuff"], 1.0),
        (CheekPuff, &["CheekPuffRight", "CheekPuff_R"], 1.0),
        (TongueOut, &["Blep", "LipTrack_TongueExtend", "tongueOut", "ぺろっ"], 1.0),
        (EarBackL, &["EarBack_L", "EarsBack_L", "EarBackLeft", "EarsBack", "EarBack"], 1.0),
        (EarBackR, &["EarBack_R", "EarsBack_R", "EarBackRight", "EarsBack", "EarBack"], 1.0),
        (EarDownL, &["EarDown_L", "EarsDown_L", "EarDownLeft", "EarsDown", "EarDown"], 1.0),
        (EarDownR, &["EarDown_R", "EarsDown_R", "EarDownRight", "EarsDown", "EarDown"], 1.0),
        (EarUpL, &["EarUp_L", "EarsUp_L", "EarUpLeft", "EarsUp", "EarUp"], 1.0),
        (EarUpR, &["EarUp_R", "EarsUp_R", "EarUpRight", "EarsUp", "EarUp"], 1.0),
        (Breath, &["Breathing"], 1.0),
        (Belly, &["BreathingBelly"], 1.0),
    ]
};
const BLINK: &[&str] = &["blink", "vrc.blink", "eye_close", "eyes_closed", "Fcl_EYE_Close", "まばたき"];
/// Which of VRChat's fifteen visemes says it.
const SAYS: &[(FaceField, usize)] = &[(FaceField::SayAa, 10), (FaceField::SayOh, 13), (FaceField::SayOu, 14)];

impl Faces {
    pub fn find(c: &Character) -> Self {
        let mut by_name: HashMap<String, Vec<ShapeAt>> = HashMap::new();
        for (m, mesh) in c.meshes.iter().enumerate() {
            for (i, s) in mesh.shapes.iter().enumerate() {
                let of = by_name.entry(norm(&s.name)).or_default();
                // The first of a name in each mesh.
                if of.iter().all(|a| a.0 != m) {
                    of.push((m, i));
                }
            }
        }
        let named = |names: &[&str]| names.iter().find_map(|n| by_name.get(&norm(n)));
        let mut shapes = vec![];
        for (f, names, k) in NAMES {
            shapes.extend(named(names).into_iter().flatten().map(|s| (*f, *s, *k)));
        }
        let has = |shapes: &[(FaceField, ShapeAt, f32)], f: FaceField| shapes.iter().any(|s| s.0 == f);
        let viseme = |k: usize| c.visemes.get(k).copied().flatten();
        for (f, k) in SAYS {
            shapes.extend(viseme(*k).map(|s| (*f, s, 1.0)));
        }
        // By what they do, not by their name alone: an avatar may have its viewer's left in it, and one that shuts both eyes is no wink.
        // Where that cannot be told the names say it, unless a blink does move: a packed file has no movement of what was left out here.
        let sides = [FaceField::BlinkL, FaceField::BlinkR]
            .map(|f| shapes.iter().filter(|s| s.0 == f).filter_map(|s| side(c, s.1)).reduce(|a, b| if b.abs() > a.abs() { b } else { a }));
        let blinks = c.eyelids[0].map_or_else(|| named(BLINK).cloned().unwrap_or_default(), |s| vec![s]);
        if matches!(sides, [Some(l), Some(r)] if l > ONE_SIDE && r < -ONE_SIDE) {
            shapes.iter_mut().for_each(|s| s.0 = match s.0 { FaceField::BlinkL => FaceField::BlinkR, FaceField::BlinkR => FaceField::BlinkL, f => f });
        } else if sides.iter().any(|s| s.map_or_else(|| blinks.iter().any(|b| side(c, *b).is_some()), |s| s.abs() < ONE_SIDE)) {
            shapes.retain(|s| !matches!(s.0, FaceField::BlinkL | FaceField::BlinkR));
        }
        if !(has(&shapes, FaceField::BlinkL) && has(&shapes, FaceField::BlinkR)) {
            shapes.retain(|s| !matches!(s.0, FaceField::BlinkL | FaceField::BlinkR));
            shapes.extend(blinks.into_iter().map(|s| (FaceField::Blink, s, 1.0)));
        }
        if has(&shapes, FaceField::SmileL) || has(&shapes, FaceField::SmileR) {
            shapes.retain(|s| s.0 != FaceField::Smile);
        }
        if !has(&shapes, FaceField::Jaw) {
            shapes.extend(viseme(10).map(|s| (FaceField::Jaw, s, 0.8)));
        }
        let mut told: Vec<ShapeAt> = c.visemes.iter().flatten().copied().chain(crate::tracked::Tracked::find(c).shapes()).collect();
        told.sort_unstable();
        told.dedup();
        let worn = shapes.iter().map(|s| s.1).filter_map(|(m, i)| Some(((m, i), c.meshes.get(m)?.shapes.get(i)?.weight.clamp(0.0, 1.0)))).filter(|w| w.1 > 0.0).collect();
        Self { shapes, worn, lids: c.eyelids, told }
    }

    pub(crate) fn has_ears(&self) -> bool {
        use FaceField::*;
        self.shapes.iter().any(|s| matches!(s.0, EarBackL | EarBackR | EarDownL | EarDownR | EarUpL | EarUpR))
    }

    /// Which shape shows which part of a face, and how far, for a look at it.
    pub fn picks(&self) -> impl Iterator<Item = (String, ShapeAt, f32)> + '_ {
        self.shapes.iter().map(|(f, s, k)| (format!("{f:?}"), *s, *k))
    }

    /// Without what only a person's own face moves: nobody tells the avatar on Home one, and every shape kept takes memory.
    pub fn by_itself(mut self) -> Self {
        self.told.clear();
        self
    }

    /// Blend shape weights of a face, after those the eyes gave the lids ([`crate::rig::Rig::eyes_to`]). No shape goes further than it was
    /// made to: neither where two parts of a face move the same one, nor where some of it is worn already.
    pub fn weights(&self, f: &Face, out: &mut Vec<(ShapeAt, f32)>) {
        // What a lid follows the eye with is part of the way it has when it shuts.
        let open = 1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0);
        out.iter_mut().filter(|o| self.lids[1..].contains(&Some(o.0))).for_each(|o| o.1 *= open);
        let from = out.len();
        for (field, s, k) in &self.shapes {
            let v = (field.of(f) * k).min(1.0);
            if v.abs() > 1e-4 {
                match out[from..].iter_mut().find(|o| o.0 == *s) {
                    Some(o) => o.1 = o.1.max(v),
                    None => out.push((*s, v)),
                }
            }
        }
        for (s, w) in &self.worn {
            out[from..].iter_mut().filter(|o| o.0 == *s).for_each(|o| o.1 *= 1.0 - w);
        }
    }

    /// Every shape a face may move; no other needs keeping.
    pub fn used(&self) -> impl Iterator<Item = ShapeAt> + '_ {
        self.shapes.iter().map(|s| s.1).chain(self.lids.into_iter().skip(1).flatten()).chain(self.told.iter().copied())
    }

    /// The blend shapes the engine ever moves: a face's, and those the avatar wears all the time. Of the others only the name matters:
    /// `mesh` leaves them out, and so does what is sent to another computer (`packed`).
    pub fn needed(&self, c: &Character) -> HashSet<ShapeAt> {
        let worn = c.meshes.iter().enumerate().flat_map(|(m, mesh)| (0..mesh.shapes.len()).filter(|i| mesh.shapes[*i].weight != 0.0).map(move |i| (m, i)));
        self.used().chain(worn).collect()
    }
}

/// More than this share of a movement on one side is that side's.
const ONE_SIDE: f32 = 0.4;
/// Which side of the body a shape moves: -1 all of it on its left, 1 on its right, about 0 both. None where it cannot be told: nothing moves, or no bone
/// of it is found.
pub fn side(c: &Character, (m, i): ShapeAt) -> Option<f32> {
    let mesh = c.meshes.get(m)?;
    let world = |b: usize| c.skeleton.world[b];
    let (mut by, mut all) = (0.0, 0.0);
    for (v, offset, _) in &mesh.shapes.get(i)?.offsets {
        let v = *v as usize;
        // Where its corner is as the avatar stands, by the bone that holds most of it.
        let most = (0..4).max_by(|a, b| mesh.weights[v][*a].total_cmp(&mesh.weights[v][*b])).unwrap_or(0);
        let j = mesh.joints[v][most] as usize;
        let (Some(&b), Some(bind)) = (mesh.skin_bones.get(j), mesh.bind_poses.get(j)) else { continue };
        let x = (world(b) * *bind).transform_point3(mesh.positions[v]).x;
        by += offset.length() * x.signum();
        all += offset.length();
    }
    (all > 0.0).then(|| by / all)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaceField {
    BlinkL,
    BlinkR,
    Blink,
    Wide,
    Squint,
    Angry,
    Sad,
    BrowUpL,
    BrowUpR,
    BrowDownL,
    BrowDownR,
    PupilsUp,
    PupilsDown,
    Smile,
    SmileL,
    SmileR,
    Frown,
    Jaw,
    GrinL,
    GrinR,
    NoseSnarl,
    Pucker,
    CheekPuff,
    TongueOut,
    SayAa,
    SayOh,
    SayOu,
    EarBackL,
    EarBackR,
    EarDownL,
    EarDownR,
    EarUpL,
    EarUpR,
    Breath,
    Belly,
}
impl FaceField {
    fn of(self, f: &Face) -> f32 {
        use FaceField::*;
        match self {
            BlinkL => f.blink_l.clamp(0.0, 1.0),
            BlinkR => f.blink_r.clamp(0.0, 1.0),
            // One shape for both eyes: only what both do.
            Blink => f.blink_l.min(f.blink_r).clamp(0.0, 1.0),
            // A closed eye is not wide, squinting or drawn down angrily: that is the same lid.
            Wide => f.wide.clamp(0.0, 1.0) * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0)),
            Squint => f.squint.clamp(0.0, 1.0) * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0)),
            Angry => f.angry * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0)),
            Sad => f.sad,
            BrowUpL => f.brow_up_l,
            BrowUpR => f.brow_up_r,
            BrowDownL => f.brow_down_l,
            BrowDownR => f.brow_down_r,
            PupilsUp => f.pupils.max(0.0),
            PupilsDown => (-f.pupils).max(0.0),
            Smile => (f.smile_l + f.smile_r + f.grin_l + f.grin_r) * 0.5,
            SmileL => f.smile_l,
            SmileR => f.smile_r,
            Frown => f.frown,
            Jaw => f.jaw,
            GrinL => f.grin_l,
            GrinR => f.grin_r,
            NoseSnarl => f.nose_snarl,
            Pucker => f.pucker,
            CheekPuff => f.cheek_puff,
            TongueOut => f.tongue_out,
            SayAa => f.say_aa,
            SayOh => f.say_oh,
            SayOu => f.say_ou,
            EarBackL => f.ear_back_l,
            EarBackR => f.ear_back_r,
            EarDownL => f.ear_down_l,
            EarDownR => f.ear_down_r,
            EarUpL => f.ear_up_l,
            EarUpR => f.ear_up_r,
            Breath => f.breath,
            Belly => f.belly,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{Build, character};

    /// A made-up face whose shapes of a name are called something else.
    fn face(names: &[(&str, &str)], change: impl Fn(&mut Character)) -> (Character, Faces) {
        let mut c = character(Build::HUMAN);
        for s in c.meshes.iter_mut().flat_map(|m| &mut m.shapes) {
            if let Some((_, to)) = names.iter().find(|n| n.0 == s.name) {
                s.name = (*to).into();
            }
        }
        change(&mut c);
        let f = Faces::find(&c);
        (c, f)
    }
    fn shape(c: &Character, name: &str) -> ShapeAt {
        c.meshes.iter().enumerate().find_map(|(m, mesh)| Some((m, mesh.shapes.iter().position(|s| s.name == name)?))).unwrap()
    }
    /// How far a shape goes in a face, the lids at `lids` for where the eyes look.
    fn goes(f: &Faces, of: &Face, s: ShapeAt, lids: Option<(ShapeAt, f32)>) -> f32 {
        let mut out: Vec<_> = lids.into_iter().collect();
        f.weights(of, &mut out);
        out.iter().filter(|o| o.0 == s).map(|o| o.1).sum()
    }

    #[test]
    fn a_wink_shuts_the_eye_it_means_whatever_the_shapes_are_called() {
        let wink = Face { blink_l: 0.95, ..Face::default() };
        let (c, f) = face(&[], |_| {});
        let [l, r] = ["Blink_L", "Blink_R"].map(|n| shape(&c, n));
        assert_eq!((goes(&f, &wink, l, None), goes(&f, &wink, r, None)), (0.95, 0.0));
        // Its viewer's left and right.
        let (_, f) = face(&[("Blink_L", "Blink_R"), ("Blink_R", "Blink_L")], |_| {});
        assert_eq!((goes(&f, &wink, l, None), goes(&f, &wink, r, None)), (0.95, 0.0));
        // One that shuts both eyes is no wink: they stay open in one, and shut once in a blink.
        let (mut c, f) = face(&[("Blink_R", "blink")], |c| {
            let mut both = c.meshes[l.0].shapes[l.1].clone();
            both.offsets.extend(c.meshes[r.0].shapes[r.1].offsets.clone());
            both.name = "Blink_R".into();
            c.meshes[l.0].shapes.push(both);
        });
        assert_eq!((goes(&f, &wink, l, None), goes(&f, &wink, r, None)), (0.0, 0.0));
        assert_eq!(goes(&f, &Face::default().blink(1.0), r, None), 1.0);
        // And so it is in a packed file, where such a wink is left with its name alone.
        let needed = f.by_itself().needed(&c);
        for (m, mesh) in c.meshes.iter_mut().enumerate() {
            mesh.shapes.iter_mut().enumerate().filter(|(i, _)| !needed.contains(&(m, *i))).for_each(|(_, s)| s.offsets.clear());
        }
        assert_eq!(goes(&Faces::find(&c), &Face::default().blink(1.0), r, None), 1.0);
    }

    #[test]
    fn no_shape_goes_further_than_it_was_made_to() {
        let (c, mut f) = face(&[], |c| {
            c.meshes.iter_mut().flat_map(|m| &mut m.shapes).filter(|s| s.name == "Blink_R").for_each(|s| s.weight = 0.2);
        });
        let shut = Face::default().blink(1.0);
        // A fifth of it is worn all the time.
        assert!((goes(&f, &shut, shape(&c, "Blink_R"), None) - 0.8).abs() < 1e-6);
        // The lid that follows an eye down lets go of it as the eye shuts, whichever does.
        let down = shape(&c, "EyeWideLeft");
        f.lids[2] = Some(down);
        assert_eq!(goes(&f, &Face::default(), down, Some((down, 0.7))), 0.7);
        assert!(goes(&f, &Face { blink_l: 1.0, ..Face::default() }, down, Some((down, 0.7))) < 1e-6);
        // A smile and a grin together are one whole smile.
        assert_eq!(goes(&f, &Face::default().smile(0.7).grin(0.6), shape(&c, "Smile"), None), 1.0);
    }

    #[test]
    fn one_shape_for_both_sides_serves_each() {
        let (c, f) = face(&[("EyeWideLeft", "Ears Back"), ("EyeWideRight", "Brows Up")], |_| {});
        let look = Face { ear_back_l: 0.4, ear_back_r: 0.6, brow_up_l: 0.5, ..Face::default() };
        assert_eq!((goes(&f, &look, shape(&c, "Ears Back"), None), goes(&f, &look, shape(&c, "Brows Up"), None)), (0.6, 0.5));
    }
}
