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
    /// The descriptor's eyelids: blink, looking up, looking down.
    pub lids: [Option<ShapeAt>; 3],
    /// What only a person's own face moves, while the avatar is worn: the visemes and what a headset sees ([`Faces::told`]).
    told: Vec<ShapeAt>,
}

/// The names one shape goes by; the first an avatar has wins. A field may have several rows: each adds its shape.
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
        (Wide, &["EyesWide", "eyeWide", "EyeWideLeft", "EyeWide_L", "Fcl_EYE_Surprised", "びっくり"], 1.0),
        (Wide, &["EyeWideRight", "EyeWide_R"], 1.0),
        (Squint, &["Eye_Squeeze_Both"], 0.45),
        (Squint, &["LidLow_L", "eyeSquintLeft"], 0.6),
        (Squint, &["LidLow_R", "eyeSquintRight"], 0.6),
        (Angry, &["Eye_Angry_Both"], 1.0),
        (Sad, &["Sad", "Fcl_BRW_Sorrow", "困る"], 1.0),
        (BrowUpL, &["BrowUp_L", "browOuterUpLeft", "BrowUpLeft"], 1.0),
        (BrowUpR, &["BrowUp_R", "browOuterUpRight", "BrowUpRight"], 1.0),
        (BrowDownL, &["BrowDown_L", "browDownLeft"], 1.0),
        (BrowDownR, &["BrowDown_R", "browDownRight"], 1.0),
        (PupilsUp, &["PupilsBig_L"], 1.0),
        (PupilsUp, &["PupilsBig_R"], 1.0),
        (PupilsDown, &["PupilsSmall_L"], 1.0),
        (PupilsDown, &["PupilsSmall_R"], 1.0),
        (SmileL, &["Smile_L", "mouthSmileLeft", "mouth_smile_l"], 1.0),
        (SmileR, &["Smile_R", "mouthSmileRight", "mouth_smile_r"], 1.0),
        (Smile, &["Smile", "mouth_smile", "mouth_smile_1", "Fcl_MTH_Fun", "にっこり", "にやり"], 1.0),
        (Frown, &["Frown", "mouthFrown", "mouthFrownLeft", "MouthFrown_L"], 1.0),
        (Frown, &["mouthFrownRight", "MouthFrown_R"], 1.0),
        (Jaw, &["MouthOpen", "LipTrack_JawOpen", "jawOpen"], 1.0),
        (GrinL, &["Grin_L"], 1.0),
        (GrinR, &["Grin_R"], 1.0),
        (NoseSnarl, &["NoseSnarl", "noseSneer", "noseSneerLeft"], 1.0),
        (NoseSnarl, &["noseSneerRight"], 1.0),
        (Pucker, &["LipTrack_Pout_Pucker", "mouthPucker", "LipPucker"], 0.7),
        (CheekPuff, &["CheekPuff", "CheekPuffLeft"], 1.0),
        (CheekPuff, &["CheekPuffRight"], 1.0),
        (TongueOut, &["Blep", "LipTrack_TongueExtend", "tongueOut", "ぺろっ"], 1.0),
        (EarBackL, &["EarBack_L"], 1.0),
        (EarBackR, &["EarBack_R"], 1.0),
        (EarDownL, &["EarDown_L"], 1.0),
        (EarDownR, &["EarDown_R"], 1.0),
        (EarUpL, &["EarUp_L"], 1.0),
        (EarUpR, &["EarUp_R"], 1.0),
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
        if !(has(&shapes, FaceField::BlinkL) && has(&shapes, FaceField::BlinkR)) {
            shapes.retain(|s| !matches!(s.0, FaceField::BlinkL | FaceField::BlinkR));
            match c.eyelids[0] {
                Some(s) => shapes.push((FaceField::Blink, s, 1.0)),
                None => shapes.extend(named(BLINK).into_iter().flatten().map(|s| (FaceField::Blink, *s, 1.0))),
            }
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
        Self { shapes, lids: c.eyelids, told }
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

    /// Blend shape weights of a face.
    pub fn weights(&self, f: &Face, out: &mut Vec<(ShapeAt, f32)>) {
        for (field, s, k) in &self.shapes {
            let v = field.of(f) * k;
            if v.abs() > 1e-4 {
                out.push((*s, v));
            }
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
            // A closed eye is not wide or squinting.
            Wide => f.wide.clamp(0.0, 1.0) * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0)),
            Squint => f.squint.clamp(0.0, 1.0) * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0)),
            Angry => f.angry * (1.0 - f.blink_l.max(f.blink_r).clamp(0.0, 1.0) * 0.7),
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
