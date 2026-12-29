//! Its feet when it is pulled off its place, or turns its back: they go one after the other, and stand where they stand. An
//! animation's own feet stay as they are, moved by what is said here.
use super::spring::Spring;
use crate::anim::{Ease, smooth, window};
use crate::frame::{Foot, Root};
use glam::{Quat, Vec3};

/// Beyond this from where it should be a foot is moved, while it is held and once it is not.
const HELD: f32 = 0.09;
const FREE: f32 = 0.05;
/// (Going home it goes all the way.)
const HOME: f32 = 0.003;
/// The longest step.
const LONG: f32 = 0.34;
/// How far one foot is turned against the other at most: outward and inward.
const OPEN: f32 = 62.0;
const SHUT: f32 = 30.0;

#[derive(Clone, Copy, Debug, Default)]
struct Swing {
    foot: usize,
    time: f32,
    secs: f32,
    from: (Vec3, f32),
    to: (Vec3, f32),
}

/// Where the feet are beside the animation's: along the ground, and turned.
#[derive(Clone, Copy, Debug, Default)]
pub struct Steps {
    off: [Vec3; 2],
    yaw: [f32; 2],
    /// How long the animation has it in the air.
    air: [f32; 2],
    swing: Option<Swing>,
    /// Where it would stand, and how it would be turned.
    pub goal: Vec3,
    pub turned: f32,
    body: Spring<Vec3>,
    turn: Spring<f32>,
    /// Since a foot came down.
    pub rest: f32,
    /// How many it has taken since it stood in its place.
    pub taken: u32,
    last: usize,
    /// How soon the next foot goes: 1 as it comes, 0 at leisure.
    pub hurry: f32,
}

/// What the steps do to the body at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Going {
    /// The body beside the animation's place, and turned.
    pub off: Vec3,
    pub turn: f32,
    /// Over the standing foot: -1 the left one, 1 the right one.
    pub over: f32,
    /// A foot on its way: 0 to 1 and back.
    pub up: f32,
}

impl Steps {
    pub fn at_home(&self) -> bool {
        self.swing.is_none() && self.off.iter().all(|o| o.length() < 1e-4) && self.yaw.iter().all(|y| y.abs() < 1e-2)
    }
    pub fn still(&self) -> bool {
        self.at_home() && self.body.still(1e-4) && self.turn.still(1e-2)
    }
    pub fn swings(&self) -> bool {
        self.swing.is_some()
    }
    /// Where it stands now, by its feet.
    pub fn stands(&self) -> Vec3 {
        (self.off[0] + self.off[1]) * 0.5
    }

    /// Goes on by `dt`; `held`: something pulls at it. `firm`: which of the animation's feet stand on the ground now.
    pub fn step(&mut self, root: &Root, feet: &mut [Foot; 2], firm: [bool; 2], held: bool, dt: f32) -> Going {
        for k in 0..2 {
            // In the air by the animation it comes back unseen.
            if !firm[k] && self.swing.is_none_or(|s| s.foot != k) {
                self.air[k] += dt;
                let left = (-dt * 9.0 * smooth(self.air[k] / 0.25)).exp();
                self.off[k] *= left;
                self.yaw[k] *= left;
            } else {
                self.air[k] = 0.0;
            }
        }
        self.rest += dt;
        // Where a foot belongs when the body is turned by `turn` at the goal.
        let place = |k: usize, turn: f32| {
            let from = (feet[k].pos - root.pos) * Vec3::new(1.0, 0.0, 1.0);
            self.goal + Quat::from_rotation_y(turn.to_radians()) * from - from
        };
        if self.swing.is_none() && firm[0] && firm[1] {
            let limit = if held { HELD } else if self.goal == Vec3::ZERO && self.turned == 0.0 { HOME } else { FREE };
            let turning = (self.turned - (self.yaw[0] + self.yaw[1]) * 0.5).abs() > 4.0;
            // How each foot can be turned now, against the other.
            let to = [0, 1].map(|k| {
                let (sg, other) = (if k == 0 { -1.0 } else { 1.0 }, self.yaw[1 - k]);
                let by = (self.turned - other) * sg;
                other + sg * by.clamp(-SHUT, OPEN)
            });
            let miss = [0, 1].map(|k| (place(k, to[k]) - self.off[k]).length() + (to[k] - self.yaw[k]).abs() * 0.004);
            if miss[0].max(miss[1]) > limit {
                let way = Quat::from_rotation_y(-(root.yaw + self.turn.x).to_radians()) * (place(0, to[0]) + place(1, to[1]) - self.off[0] - self.off[1]);
                let lead = if turning { self.turned - (self.yaw[0] + self.yaw[1]) * 0.5 } else { way.x };
                let mut k = if (miss[0] - miss[1]).abs() > limit * 0.8 {
                    usize::from(miss[1] > miss[0])
                } else if lead.abs() > 0.03 {
                    // To a side the foot on that side goes first.
                    usize::from(lead > 0.0)
                } else {
                    1 - self.last
                };
                if miss[k] <= limit * 0.5 {
                    k = 1 - k;
                }
                let pause = if held { 0.02 } else { 0.05 + 0.12 * (1.0 - self.hurry) };
                if self.rest > pause {
                    let mut go = place(k, to[k]) - self.off[k];
                    go = go.clamp_length_max(LONG);
                    let far = go.length() + (to[k] - self.yaw[k]).abs() * 0.004;
                    let secs = (0.26 + 0.42 * far).min(0.44) * (1.18 - 0.30 * self.hurry);
                    self.swing = Some(Swing { foot: k, time: 0.0, secs, from: (self.off[k], self.yaw[k]), to: (self.off[k] + go, to[k]) });
                    self.taken += 1;
                }
            }
        }
        let mut going = Going::default();
        if let Some(s) = &mut self.swing {
            s.time += dt;
            let x = (s.time / s.secs).min(1.0);
            let k = Ease::InOut.at(x);
            self.off[s.foot] = s.from.0.lerp(s.to.0, k);
            self.yaw[s.foot] = s.from.1 + (s.to.1 - s.from.1) * k;
            let up = 16.0 * x * x * (1.0 - x) * (1.0 - x);
            let far = (s.to.0 - s.from.0).length() + (s.to.1 - s.from.1).abs() * 0.0025;
            let f = &mut feet[s.foot];
            f.pos.y += (0.028 + 0.10 * far.min(0.4)) * up;
            // Heel first off the ground, heel first on it where it goes ahead.
            let ahead = (Quat::from_rotation_y(-(f.yaw + self.yaw[s.foot]).to_radians()) * (s.to.0 - s.from.0)).z;
            f.roll += 20.0 * window(x, 0.0, 0.62, 0.3) * (1.0 - smooth(f.roll / 40.0)) - (40.0 * ahead).clamp(-4.0, 9.0) * window(x, 0.55, 1.0, 0.22);
            going.up = up;
            going.over = if s.foot == 0 { 1.0 } else { -1.0 } * smooth(x / 0.35) * smooth((1.0 - x) / 0.35);
            if x >= 1.0 {
                (self.off[s.foot], self.yaw[s.foot]) = s.to;
                self.last = s.foot;
                self.swing = None;
                self.rest = 0.0;
            }
        }
        if self.at_home() && self.goal == Vec3::ZERO && self.turned == 0.0 {
            (self.off, self.yaw, self.taken) = ([Vec3::ZERO; 2], [0.0; 2], 0);
        }
        // The body goes with its feet, a little before the one on its way comes down.
        let to = |a: usize| self.swing.filter(|s| s.foot == a).map_or((self.off[a], self.yaw[a]), |s| (self.off[a].lerp(s.to.0, 0.55), self.yaw[a] + (s.to.1 - self.yaw[a]) * 0.55));
        let (l, r) = (to(0), to(1));
        self.body.toward((l.0 + r.0) * 0.5, 10.5, 0.95, dt);
        self.turn.toward((l.1 + r.1) * 0.5, 8.5, 0.95, dt);
        for k in 0..2 {
            feet[k].pos += self.off[k];
            feet[k].yaw += self.yaw[k];
        }
        going.off = self.body.x;
        going.turn = self.turn.x;
        going
    }
}
