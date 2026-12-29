//! The body by meaning. Angles in degrees, lengths in hip heights. Zero everywhere is the neutral pose: standing
//! straight, legs straight, arms hanging straight down, palms to the thighs, fingers straight, eyes ahead.
//!
//! Signs, the same everywhere: **pitch +** forward (nod, bow), **yaw +** toward the character's own right,
//! **lean +** toward its own right. Limbs are mirrored: the same numbers on both sides are the same gesture, so
//! `side +` is always away from the body.
use crate::linear;

linear! {
    /// A joint of the trunk.
    pub struct J { pub pitch: f32, pub yaw: f32, pub lean: f32 }
}
impl Default for J {
    fn default() -> Self {
        j(0.0, 0.0, 0.0)
    }
}
pub const fn j(pitch: f32, yaw: f32, lean: f32) -> J {
    J { pitch, yaw, lean }
}

linear! {
    /// Fingers. Curl 0 straight, 1 closed fist, down to about -0.2 bent back.
    pub struct Fingers {
        pub thumb: f32, pub index: f32, pub middle: f32, pub ring: f32, pub little: f32,
        /// 0 as modelled, 1 fanned wide, -1 pressed together.
        pub spread: f32,
    }
}
impl Default for Fingers {
    fn default() -> Self {
        fingers(0.0)
    }
}
/// All fingers curled alike.
pub const fn fingers(curl: f32) -> Fingers {
    Fingers { thumb: curl, index: curl, middle: curl, ring: curl, little: curl, spread: 0.0 }
}
impl Fingers {
    pub const RELAXED: Self = Self { thumb: 0.15, index: 0.18, middle: 0.26, ring: 0.32, little: 0.36, spread: 0.0 };
    pub const FIST: Self = Self { thumb: 0.8, index: 1.0, middle: 1.0, ring: 1.0, little: 1.0, spread: -0.3 };
    pub const OPEN: Self = Self { thumb: -0.1, index: 0.0, middle: 0.0, ring: 0.02, little: 0.03, spread: 0.7 };
    pub const POINT: Self = Self { thumb: 0.7, index: 0.0, middle: 0.95, ring: 1.0, little: 1.0, spread: 0.0 };
    pub const THUMB_UP: Self = Self { thumb: -0.3, index: 1.0, middle: 1.0, ring: 1.0, little: 1.0, spread: 0.0 };
    pub const CLAW: Self = Self { thumb: 0.35, index: 0.42, middle: 0.42, ring: 0.42, little: 0.42, spread: 0.9 };
}

linear! {
    /// An arm. `fwd` and `side` together swing the upper arm from hanging down toward that direction by the length of
    /// (fwd, side): (90, 0) points ahead, (0, 90) straight out (T-pose), (180, 0) or (0, 180) up, (-30, 0) behind,
    /// (64, 64) up to shoulder height, diagonally ahead.
    pub struct Arm {
        /// Shoulder (clavicle) up +, down -. About -10 to 30.
        pub shrug: f32,
        /// Shoulder forward +, back -. About -20 to 25.
        pub reach: f32,
        pub fwd: f32,
        pub side: f32,
        /// Turns the upper arm about itself: + inward (a bent forearm goes across the belly), - outward.
        pub twist: f32,
        /// 0 straight, 90 square, up to about 145.
        pub elbow: f32,
        /// Turns the forearm: + palm turns to face back or down (pronation), - palm to face ahead or up. -90 to 90.
        pub forearm: f32,
        /// + bends the hand toward the palm, - toward its back.
        pub wrist: f32,
        /// + bends the hand toward the thumb, - toward the little finger.
        pub wrist_side: f32,
        pub fingers: Fingers,
    }
}
impl Default for Arm {
    fn default() -> Self {
        crate::linear::Linear::zero()
    }
}

linear! {
    /// A leg. `fwd` and `side` swing the thigh as an arm's do. Only seen where the foot's goal has a weight below 1:
    /// feet are held by goals (`Foot`) unless told otherwise.
    pub struct Leg {
        pub fwd: f32,
        pub side: f32,
        /// Turns the whole leg about itself, + toes outward.
        pub out: f32,
        /// 0 straight, + bends (heel to the back).
        pub knee: f32,
        /// + toes up, - toes down.
        pub foot: f32,
    }
}
impl Default for Leg {
    fn default() -> Self {
        crate::linear::Linear::zero()
    }
}

linear! {
    /// The tail's rest pose; its PhysBone swings on top of it. All zero is the shape it was modelled in, or, where that is a
    /// rod, the one a tail hangs in. What it does by itself comes on top ([`crate::tail`]).
    /// Ignored by an avatar without a tail.
    pub struct Tail {
        /// Base up +, down -.
        pub lift: f32,
        /// Base toward the own right +.
        pub side: f32,
        /// Bend spread over the whole length: tip up +.
        pub curl: f32,
        /// Bend spread over the whole length: tip toward the own right +.
        pub sway: f32,
        /// More bend for each of eight parts from base to tip: (up, right).
        pub parts: [[f32; 2]; 8],
        /// How awake it is by itself ([`crate::tail`]): -1 drowsy, 0 at ease, 1 excited.
        pub brisk: f32,
        /// How little it does by itself: 0 all, 1 nothing.
        pub still: f32,
    }
}
impl Default for Tail {
    fn default() -> Self {
        crate::linear::Linear::zero()
    }
}
impl Tail {
    /// A wave running from base to tip: `amp` degrees a part, `phase` in turns, `length` waves along the tail.
    pub fn wave(amp_up: f32, amp_side: f32, phase: f32, length: f32) -> Self {
        let mut t = Self::default();
        for (i, p) in t.parts.iter_mut().enumerate() {
            let along = i as f32 / 7.0;
            let s = ((phase - along * length) * std::f32::consts::TAU).sin() * (0.35 + 0.65 * along);
            *p = [amp_up * s, amp_side * s];
        }
        t
    }
}

linear! {
    /// The whole body. Blend it with `mix`, layer it with `+`.
    pub struct Pose {
        /// The hips' offset from where they are in the neutral stand, in hip heights, in the character's axes:
        /// x own right, y up, z ahead. With the feet held by goals, y -0.05 bends the knees a little.
        pub hips: glam::Vec3,
        pub pelvis: J,
        pub spine: J,
        pub chest: J,
        pub upper_chest: J,
        pub neck: J,
        pub head: J,
        pub arm_l: Arm,
        pub arm_r: Arm,
        pub leg_l: Leg,
        pub leg_r: Leg,
        pub tail: Tail,
    }
}
impl Default for Pose {
    fn default() -> Self {
        crate::linear::Linear::zero()
    }
}

impl Pose {
    /// The same turn shared by spine, chest and upper chest: a bend or twist of the whole trunk.
    pub fn torso(mut self, add: J) -> Self {
        self.spine += add * 0.35;
        self.chest += add * 0.4;
        self.upper_chest += add * 0.25;
        self
    }

    /// The same turn shared by neck and head.
    pub fn gaze(mut self, add: J) -> Self {
        self.neck += add * 0.4;
        self.head += add * 0.6;
        self
    }

    /// Both arms alike.
    pub fn arms(mut self, a: Arm) -> Self {
        self.arm_l = a;
        self.arm_r = a;
        self
    }
}

linear! {
    /// The face by meaning, 0 to 1 unless said. What an avatar does not have is left out.
    pub struct Face {
        pub blink_l: f32, pub blink_r: f32,
        /// Eyes wide open.
        pub wide: f32,
        /// Lower lids up, a smiling or doubting eye.
        pub squint: f32,
        pub angry: f32,
        pub sad: f32,
        pub brow_up_l: f32, pub brow_up_r: f32,
        pub brow_down_l: f32, pub brow_down_r: f32,
        /// + large pupils, - small.
        pub pupils: f32,
        pub smile_l: f32, pub smile_r: f32,
        pub frown: f32,
        /// Mouth open.
        pub jaw: f32,
        /// Smile that shows the teeth.
        pub grin_l: f32, pub grin_r: f32,
        pub nose_snarl: f32,
        pub pucker: f32,
        pub cheek_puff: f32,
        pub tongue_out: f32,
        /// Mouth shapes of speech.
        pub say_aa: f32, pub say_oh: f32, pub say_ou: f32,
        /// Ears: back, down, up.
        pub ear_back_l: f32, pub ear_back_r: f32,
        pub ear_down_l: f32, pub ear_down_r: f32,
        pub ear_up_l: f32, pub ear_up_r: f32,
        /// The chest full of air, and the belly.
        pub breath: f32,
        pub belly: f32,
    }
}
impl Default for Face {
    fn default() -> Self {
        crate::linear::Linear::zero()
    }
}
impl Face {
    pub fn blink(mut self, v: f32) -> Self {
        self.blink_l = self.blink_l.max(v);
        self.blink_r = self.blink_r.max(v);
        self
    }
    pub fn smile(mut self, v: f32) -> Self {
        self.smile_l += v;
        self.smile_r += v;
        self
    }
    pub fn grin(mut self, v: f32) -> Self {
        self.grin_l += v;
        self.grin_r += v;
        self
    }
    pub fn brows(mut self, up: f32) -> Self {
        if up >= 0.0 {
            self.brow_up_l += up;
            self.brow_up_r += up;
        } else {
            self.brow_down_l -= up;
            self.brow_down_r -= up;
        }
        self
    }
    pub fn ears(mut self, back: f32, down: f32, up: f32) -> Self {
        self.ear_back_l += back;
        self.ear_back_r += back;
        self.ear_down_l += down;
        self.ear_down_r += down;
        self.ear_up_l += up;
        self.ear_up_r += up;
        self
    }
}
