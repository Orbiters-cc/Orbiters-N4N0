//! What the face does by itself, as VRChat's does: it blinks, and its eyes never rest long on one point.
use crate::pose::Face;
use crate::rig::Shaped;
use glam::Vec2;

/// A face told from outside (the person's own: what a headset sees of it, what they say), for as long as it is told
/// ([`super::Wearer::face_told`]). Without it the avatar only blinks and looks about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceTold {
    /// Blend shapes, and how far each: 0 to 1, over what the avatar wears all the time.
    pub shaped: Vec<Shaped>,
    /// Where the left and the right eye look from straight ahead, degrees (right, up); none: they look about by themselves.
    pub eyes: Option<[Vec2; 2]>,
    /// The eyelids are told too: it does not blink by itself.
    pub lids: bool,
    /// How far the mouth is open, 0 to 1, of an avatar that opens it by its jaw's bone; 0 for one that does by its shapes.
    pub jaw: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Living {
    /// Since the last blink, and when the next is.
    blinked: f32,
    blinks: f32,
    /// Where the eyes are and go, degrees (right, up), and how long they stay.
    eyes: Vec2,
    to: Vec2,
    stay: f32,
    dice: u32,
}
impl Default for Living {
    fn default() -> Self {
        Self { blinked: 1.0, blinks: 2.5, eyes: Vec2::ZERO, to: Vec2::ZERO, stay: 1.0, dice: 0x2545_f491 }
    }
}

impl Living {
    /// 0 to 1.
    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        (self.dice >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The face, and where the eyes look from straight ahead: degrees, right and up.
    pub fn step(&mut self, dt: f32) -> (Face, Vec2) {
        self.blinked += dt;
        if self.blinked > self.blinks {
            (self.blinked, self.blinks) = (0.0, 2.2 + 4.0 * self.roll());
        }
        self.stay -= dt;
        if self.stay <= 0.0 {
            // Mostly near the middle, now and then farther off.
            let far = if self.roll() > 0.8 { 11.0 } else { 4.5 };
            self.to = Vec2::new((self.roll() * 2.0 - 1.0) * far, (self.roll() * 2.0 - 1.2) * far * 0.5);
            self.stay = 0.5 + 2.2 * self.roll();
        }
        self.eyes += (self.to - self.eyes) * (1.0 - (-dt / 0.022).exp());
        let shut = crate::anim::blink_at(self.blinked, 0.03);
        (Face { blink_l: shut, blink_r: shut, ..Face::default() }, self.eyes)
    }
}
