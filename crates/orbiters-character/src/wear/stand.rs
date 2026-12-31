//! What of a body no device tells: which way it faces, how it leans and crouches, and where its feet are. Told from the head and
//! the hands, and from what trackers there are. Its feet stand where they are until the body has gone from over them, then step.
use super::body::{Body, HEAD, HIPS, leg, side};
use super::solve::{facing, upright_facing, wrap};
use super::Pose;
use crate::anim::smooth;
use glam::{Quat, Vec2, Vec3};

fn ease(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}
fn over(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}
fn on_ground(v: Vec2) -> Vec3 {
    Vec3::new(v.x, 0.0, v.y)
}
/// The ground's direction a body facing `yaw` looks in, and its right.
fn ahead(yaw: f32) -> Vec2 {
    Vec2::new(yaw.sin(), yaw.cos())
}
fn right(yaw: f32) -> Vec2 {
    Vec2::new(yaw.cos(), -yaw.sin())
}

/// A foot of ours.
#[derive(Clone, Copy, Debug, Default)]
pub struct Step {
    /// The sole's point under the ankle.
    pub at: Vec2,
    pub yaw: f32,
    from: (Vec2, f32),
    to: (Vec2, f32),
    /// How far through its step, 0 to 1; none while it stands.
    going: Option<f32>,
    long: f32,
    /// Since it came down.
    stood: f32,
}

/// What is known this moment.
pub struct Known<'a> {
    pub body: &'a Body,
    /// The head's joint.
    pub head: Pose,
    /// Wrists, where the hands are tracked.
    pub hands: [Option<Vec3>; 2],
    /// The hips, by a tracker, and how much that counts.
    pub hips: (Pose, f32),
    /// Ankles, the same.
    pub feet: [(Pose, f32); 2],
    /// Standing straight whatever the head does, its feet beside each other: to be calibrated by.
    pub straight: bool,
    pub dt: f32,
}

/// What it makes of it.
#[derive(Clone, Copy, Debug)]
pub struct Guess {
    pub hips: Quat,
    pub chest: Quat,
    /// Where the hips' joint is without a tracker.
    pub ankles: [Pose; 2],
    /// How far each heel is up, 0 to 1.
    pub heels: [f32; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Stand {
    begun: bool,
    /// Which way the hips face, radians.
    pub yaw: f32,
    /// How far the chest is turned on them.
    twist: f32,
    /// Horizontal part of the trunk's own up.
    lean: Vec2,
    /// What is over the feet, how it moves, metres a second.
    middle: Vec2,
    speed: Vec2,
    pub feet: [Step; 2],
    /// How each foot is rolled, + onto its toes, radians.
    rolls: [f32; 2],
    turning: f32,
    /// How far it lies.
    down: f32,
    /// Which way head and hands say it faces, whatever a tracker on the hips has to say.
    pub says: f32,
    /// It is walking rather than bending over: both take the head ahead.
    walks: f32,
    /// How far it is bending over its feet, how far ahead of those the head usually is, and where they were.
    bends: f32,
    usual: Vec2,
    planted: Vec2,
    /// How far it sits, how long its head has stayed low, and how low that was.
    sits: f32,
    rest: f32,
    low: f32,
}

/// Of the way from the hips to the head, where the body's weight is.
const WEIGHT: f32 = 0.36;
/// No foot rolls onto its heel or its toes faster than this, radians a second.
const ROLLS: f32 = 10.0;

impl Stand {
    /// Which way the body faces, by head and hands: from the head's yaw, how far off that.
    fn hands_say(&self, k: &Known, yaw: f32) -> f32 {
        let arm = k.body.own_arm * k.body.scale;
        let neck = over(k.head.at);
        let f = ahead(yaw);
        let mut e = f;
        if let [Some(l), Some(r)] = k.hands {
            // The line between the hands is about that between the shoulders, unless they cross.
            let across = over(r - l);
            let turned = Vec2::new(-across.y, across.x);
            let apart = across.length() / arm;
            if turned.dot(f) > 0.0 {
                e += turned.normalize_or_zero() * 1.6 * smooth((apart - 0.15) / 0.5) * smooth(turned.normalize_or_zero().dot(f) / 0.35);
            }
        }
        for h in k.hands.into_iter().flatten() {
            let v = (over(h) - neck) / arm;
            if v.dot(f) > 0.0 {
                e += v * 0.35;
            }
        }
        (e.perp_dot(f)).atan2(e.dot(f)).clamp(-1.1, 1.1)
    }

    pub fn step(&mut self, k: &Known) -> Guess {
        if k.straight {
            return self.straight(k);
        }
        let b = k.body;
        let dt = k.dt.clamp(0.0, 0.1);
        let stood = b.stood(HEAD);
        let trunk = b.stood(HEAD).y - b.stood(HIPS).y;
        let legs = b.long(leg(0) + 1) + b.long(leg(0) + 2);
        let head_yaw = facing(k.head.turn);
        let (f, u) = (k.head.turn * Vec3::Z, k.head.turn * Vec3::Y);
        let (hips, held) = k.hips;

        // Which way it faces.
        let hands = self.hands_say(k, head_yaw);
        let says = head_yaw + hands;
        if !self.begun {
            (self.yaw, self.says) = (says, says);
        }
        self.says += wrap(says - self.says) * ease(dt, 0.2);
        let moving = smooth((self.speed.length() - 0.15) / 0.5);
        let off = wrap(says - self.yaw);
        let free = 0.52 * (1.0 - moving);
        let past = off.signum() * (off.abs() - free).max(0.0);
        let before = self.yaw;
        self.yaw += past * ease(dt, 0.14) + (off - past) * ease(dt, 3.0 - 2.5 * moving);
        if held > 0.0 {
            self.yaw += wrap(facing(hips.turn) - self.yaw) * held;
        }
        self.yaw = wrap(self.yaw);
        self.turning += (wrap(self.yaw - before) / dt.max(1e-3) - self.turning) * ease(dt, 0.1);
        let twist = wrap(says - self.yaw) * 0.55 + wrap(head_yaw - self.yaw) * 0.12;
        self.twist += (twist.clamp(-0.7, 0.7) - self.twist) * ease(dt, 0.07);

        // How far down the head is, and what of that the trunk's lean can have done.
        let drop = (stood.y - k.head.at.y).max(0.0);
        let far = (drop / legs).min(1.2);
        let mut most = 0.0f32;
        for _ in 0..3 {
            // (Leaning, the hips go behind the feet, and legs that slant are not as high.)
            let slant = legs - (legs * legs - (WEIGHT * trunk * most).powi(2)).max(0.0).sqrt();
            most = (1.0 - (drop - slant + 0.012 * trunk).max(0.0) / trunk).clamp(-0.05, 1.0).acos().sin();
        }
        // On the way to the floor there comes a height at which a trunk no longer stands on hips.
        let least_hips = b.unit * 0.14;
        let must = ((k.head.at.y - least_hips) / trunk).clamp(0.0, 1.0).acos().sin();
        let lying = smooth((must - 0.5) / 0.45);
        self.down += (lying - self.down) * if self.begun { ease(dt, 0.12) } else { 1.0 };
        // Crouching, people bend ahead some; looking down, more.
        let nod = (-f.y).asin().max(0.0);
        let usual = (0.62 * smooth(far / 0.5) + 0.45 * smooth((nod - 0.35) / 0.8) * smooth(far / 0.12)).min(most);
        // Face up on the floor it lies on its back.
        let back = smooth((f.y - 0.55) / 0.3) * self.down;
        let face = ahead(self.yaw);
        let planted = {
            let of = |i: usize| over(k.feet[i].0.at).lerp(self.feet[i].at, 1.0 - k.feet[i].1);
            let sure = k.feet[0].1.min(k.feet[1].1);
            ((of(0) + of(1)) * 0.5, sure)
        };
        let leads = (over(k.head.at) - planted.0) / ((1.0 - WEIGHT) * trunk);
        // Someone who bends over their feet comes down along a circle; someone who walks off does not.
        let ahead_now = over(k.head.at) - planted.0;
        if !self.begun {
            (self.usual, self.planted) = (ahead_now, planted.0);
        }
        // (Its feet are seldom just under it.)
        self.usual -= planted.0 - self.planted;
        self.planted = planted.0;
        self.usual += (ahead_now - self.usual) * ease(dt, 0.35) * (1.0 - moving) * (1.0 - smooth(far / 0.10));
        let bends = (1.0 - smooth((far - 0.45) / 0.2)) * {
            let s = ((ahead_now - self.usual).length() / ((1.0 - WEIGHT) * trunk)).min(1.0);
            let round = trunk * (1.0 - (1.0 - s * s).sqrt());
            smooth(((drop - 0.01 * trunk) / round.max(0.004) - 0.35) / 0.35) * smooth((s - 0.08) / 0.12)
        };
        self.bends += (bends - self.bends) * ease(dt, 0.05);
        let walks = moving * (1.0 - bends);
        self.walks += (walks - self.walks) * ease(dt, if walks > self.walks { 0.10 } else { 0.30 });
        let leads = leads.clamp_length_max(most);
        let trust = if self.begun { (0.72 + 0.23 * bends * moving) * (1.0 - self.walks) * (1.0 - self.down) } else { 0.0 };
        let trust = trust + (0.8 - trust).max(0.0) * planted.1 * (1.0 - self.down);
        let lean = (face * usual).lerp(leads, trust);
        // Whoever stays low without looking down has sat down: on the floor soon, on a chair after a while.
        let quiet = (far - self.low).abs() < 0.05 && self.speed.length() < 0.2 && nod < 0.75;
        if quiet && far > 0.30 {
            self.rest += dt;
        } else {
            self.rest = (self.rest - 4.0 * dt).max(0.0);
            self.low += (far - self.low) * ease(dt, 0.15);
        }
        let long = 2.5 - 2.15 * smooth((far - 0.66) / 0.14);
        let sits = smooth((far - 0.26) / 0.08) * smooth((self.rest - long) / 0.3) * (1.0 - self.down);
        // So low, still looking ahead, nobody stands on their feet for long.
        let sits = sits.max(smooth((far - 0.66) / 0.15) * smooth((0.9 - nod) / 0.3) * (1.0 - self.down));
        // Once down they may move their head about; getting up or walking off ends it.
        let sits = if self.sits > 0.5 && self.speed.length() < 0.6 { sits.max(smooth((far - 0.26) / 0.08)) } else { sits };
        // A tracker on the hips tells how low those are.
        let sits = sits + (smooth((0.74 - hips.at.y / b.unit) / 0.34) * (1.0 - self.down) - sits) * held;
        self.sits += (sits - self.sits) * ease(dt, 0.28 - 0.16 * smooth((far - 0.65) / 0.15));
        // Its hips stay behind its feet: those go ahead first.
        let feet_ahead = [0, 1].map(|i| (over(k.feet[i].0.at).lerp(self.feet[i].at, 1.0 - k.feet[i].1) - over(k.head.at)).dot(face));
        let feet_ahead = feet_ahead[0].min(feet_ahead[1]);
        let behind = ((0.34 * b.unit - feet_ahead) / trunk).clamp(0.10, 0.75);
        let upright = face * behind + (leads - face * leads.dot(face)) * 0.4;
        let lean = lean.lerp(upright.clamp_length_max(most.max(0.10)), self.sits);
        // Nor does anybody's thigh go through their shin: low down the hips are behind the feet.
        let mut lean = lean;
        for _ in 0..3 {
            let hips = k.head.at.y - trunk * (1.0 - lean.length_squared().min(0.98)).sqrt();
            let apart = ((0.38 * legs).powi(2) - (hips - b.stood(leg(0) + 2).y).powi(2)).max(0.0).sqrt();
            let least = ((apart - feet_ahead) / trunk).min(0.85) * (1.0 - self.down) * smooth(apart / (0.1 * legs));
            lean += face * (least - lean.dot(face)).max(0.0);
        }
        let along = (face * (1.0 - back) - face * back + over(u) * 0.8 * self.down).normalize_or(face);
        let lean = if must > lean.length() { lean.lerp(along * must, smooth(must / 0.25)) } else { lean };
        self.lean += (lean.clamp_length_max(0.995) - self.lean) * if self.begun { ease(dt, 0.09) } else { 1.0 };
        let up = Vec3::new(self.lean.x, (1.0 - self.lean.length_squared()).max(0.0).sqrt(), self.lean.y);
        // Hips lean less than the chest, the more so the less they have to: a back bends too.
        let low = Vec3::Y.lerp(up, 0.72 + 0.28 * self.down).normalize_or(Vec3::Y);
        let high = Vec3::Y.lerp(up, 1.12 - 0.12 * self.down).normalize_or(up);
        let g_hips = upright_facing(self.yaw, low);
        let g_chest = upright_facing(self.yaw + self.twist, high);

        // The hips under that, as straight as the trunk is.
        let hips_now = (k.head.at - up * trunk).lerp(hips.at, held);
        let middle = over(hips_now.lerp(k.head.at, WEIGHT));
        // Lying it is the hips that the legs follow.
        // Sitting it is where they will be, upright under the head.
        let middle = middle.lerp(over(hips_now), self.down).lerp(over(k.head.at.lerp(hips.at, held)), self.sits);
        if self.begun && dt > 0.0 {
            let v = (middle - self.middle) / dt;
            // (Who goes by their stick runs at 4 m/s, and two steps of that may fall into one frame and none into the next.)
            if v.length() * dt < 0.12 + 6.0 * dt {
                self.speed += (v - self.speed) * ease(dt, 0.09);
            } else {
                // Somewhere else at once: it is there.
                self.speed = Vec2::ZERO;
                self.begun = false;
            }
        }
        self.middle = middle;
        self.walk(k, middle, far, hips_now);
        self.begun = true;
        let (mut ankles, mut heels) = ([Pose::HERE; 2], [0.0; 2]);
        for i in 0..2 {
            (ankles[i], heels[i]) = self.ankle(b, i, far, hips_now, dt);
        }
        Guess { hips: g_hips, chest: g_chest, ankles, heels }
    }

    /// How fast the body goes over the ground, metres a second.
    pub fn fast(&self) -> f32 {
        self.speed.length()
    }

    fn straight(&mut self, k: &Known) -> Guess {
        let b = k.body;
        let head_yaw = facing(k.head.turn);
        let says = if self.begun { self.yaw + wrap(head_yaw - self.yaw) * ease(k.dt, 0.18) } else { head_yaw };
        *self = Self { begun: true, yaw: says, says, ..Self::default() };
        let up = Quat::from_rotation_y(says);
        // Under the neck, wherever the nose points.
        let under = k.head.at - up * (b.stood(HEAD) - Vec3::Y * b.stood(HEAD).y);
        self.middle = over(under);
        let ankles = [0, 1].map(|i| {
            let at = b.stood(leg(i) + 2);
            self.feet[i] = Step { at: over(under + up * at), yaw: says, stood: 1.0, ..Step::default() };
            Pose::new(on_ground(over(under + up * at)) + Vec3::Y * at.y, up)
        });
        Guess { hips: up, chest: up, ankles, heels: [0.0; 2] }
    }

    fn walk(&mut self, k: &Known, middle: Vec2, far: f32, hips: Vec3) {
        let b = k.body;
        let dt = k.dt.clamp(0.0, 0.1);
        let ground = (b.stood(leg(0) + 2).x.abs()).max(0.09 * b.unit);
        // Low down the feet are wider apart, their toes further out.
        let wide = ground * (1.0 + (0.5 - 0.4 * self.sits) * smooth(far / 0.45));
        let out = 0.10 + (0.18 - 0.10 * self.sits) * smooth(far / 0.5);
        let ankle_back = b.stood(leg(0) + 2).z;
        let place = |s: &Self, i: usize, yaw: f32, middle: Vec2| {
            let sg = side(i);
            let behind = ahead(yaw) * b.unit * (0.95 * s.down - 0.46 * s.sits);
            (middle + right(yaw) * sg * wide * (1.0 - 0.3 * s.down) + ahead(yaw) * ankle_back - behind, yaw + sg * out * (1.0 - s.down))
        };
        if !self.begun {
            for i in 0..2 {
                let (at, yaw) = place(self, i, self.yaw, middle);
                self.feet[i] = Step { at, yaw, stood: 1.0, ..Step::default() };
            }
            return;
        }
        // How far ahead of the hip a foot may come down for the leg to reach it.
        let legs = b.long(leg(0) + 1) + b.long(leg(0) + 2);
        let high = hips.y + b.off[leg(0)].y - b.stood(leg(0) + 2).y;
        let reach = (over(hips), (legs * legs - high * high).max(0.0).sqrt() + 0.05 * b.unit);
        let fast = self.speed.length();
        let long = 0.36 - 0.10 * smooth(fast / 1.6) - 0.05 * smooth(self.turning.abs() / 4.0);
        for s in &mut self.feet {
            s.stood += dt;
        }
        for i in 0..2 {
            // One that a tracker holds stands where that says.
            let (p, held) = k.feet[i];
            if held > 0.99 {
                self.feet[i] = Step { at: over(p.at), yaw: facing(p.turn), stood: 1.0, ..Step::default() };
                continue;
            }
            let Some(t) = self.feet[i].going else { continue };
            // On the way it still goes to where the body will be.
            let left = (1.0 - t) * self.feet[i].long;
            let to = self.lands(&place, i, middle, reach, left);
            let s = &mut self.feet[i];
            let share = ease(dt, 0.06) * (1.0 - smooth((t - 0.6) / 0.4));
            s.to = (s.to.0.lerp(to.0, share), s.to.1 + wrap(to.1 - s.to.1) * share);
            let t = t + dt / s.long;
            if t >= 1.0 {
                (s.at, s.yaw) = s.to;
                (s.going, s.stood) = (None, 0.0);
            } else {
                s.going = Some(t);
                // Up first, then ahead.
                let x = smooth((t - 0.08) / 0.84);
                s.at = s.from.0.lerp(s.to.0, x);
                s.yaw = s.from.1 + wrap(s.to.1 - s.from.1) * x;
            }
        }
        // Which one has to go.
        let near = 0.13 * b.unit;
        let mut worst = (0.0f32, None);
        for i in 0..2 {
            let s = &self.feet[i];
            if s.going.is_some() || k.feet[i].1 > 0.99 {
                continue;
            }
            let (at, yaw) = place(self, i, self.yaw, middle + self.speed * 0.08);
            let miss = s.at.distance(at) / near;
            let turned = wrap(yaw - s.yaw).abs() / 0.60;
            // Standing long enough a foot also puts small things right.
            let patience = 1.0 - 0.45 * smooth((s.stood - 0.7) / 0.8) * (1.0 - smooth(fast / 0.12));
            // One the leg hardly reaches any more is left behind.
            let hip = over(hips) + right(self.yaw) * side(i) * b.off[leg(i)].x.abs();
            let miss = miss.max(1.4 * smooth((s.at.distance(hip) / b.unit - 0.36) / 0.15) * if fast > 0.1 { 1.0 } else { 0.0 });
            let mut need = (miss * miss + turned * turned).sqrt() / patience;
            // The one that is behind goes first, and never the one that has just come down.
            need *= 1.0 + 0.4 * (-(s.at - middle).dot(self.speed) / (near * fast.max(0.3))).clamp(-1.0, 1.0) * smooth(fast / 0.4);
            // (Going aside, the one on that side: nobody crosses their legs for a step.)
            let aside = self.speed.dot(right(self.yaw));
            need *= 1.0 + 0.6 * side(i) * aside.signum() * smooth((aside.abs() - 0.08) / 0.2) * (1.0 - smooth((self.speed.dot(ahead(self.yaw)).abs() - 0.2) / 0.3));
            need *= (0.6 + 0.4 * smooth(s.stood / 0.12)) * (1.0 - 0.55 * self.bends * (1.0 - self.walks));
            if need > worst.0 {
                worst = (need, Some(i));
            }
        }
        let (need, Some(i)) = worst else { return };
        let other = &self.feet[1 - i];
        // Two feet in the air only when it is far behind.
        let waits = other.going.is_some_and(|t| t < if need > 3.2 { 0.55 } else { 0.92 });
        if need > 1.0 && !waits {
            let to = self.lands(&place, i, middle, reach, long);
            let s = &mut self.feet[i];
            // (Nobody flings a foot far from their chair: that takes a second a metre. Standing, a foot has to keep up.)
            let long = long.max(s.at.distance(to.0) * (1.0 - smooth(fast / 0.8)) * self.sits);
            (s.from, s.to, s.going, s.long) = ((s.at, s.yaw), to, Some(0.0), long);
        }
    }

    /// Where foot `i` is to come down in `left` seconds.
    fn lands(&self, place: &impl Fn(&Self, usize, f32, Vec2) -> (Vec2, f32), i: usize, middle: Vec2, (hips, reach): (Vec2, f32), left: f32) -> (Vec2, f32) {
        let on = left + 0.26 * smooth(self.speed.length() / 0.5);
        // Someone who only bends or sways comes back.
        let speed = self.speed * (0.25 + 0.75 * self.walks);
        let yaw = self.yaw + (self.turning * left).clamp(-0.5, 0.5);
        let (at, turn) = place(self, i, yaw, middle + (speed * on).clamp_length_max(0.7));
        let hip = hips + speed * left + right(yaw) * side(i) * 0.09;
        let at = hip + (at - hip).clamp_length_max(reach);
        // Going aside it comes down beside the other foot, not across it, unless they hurry.
        let other = &self.feet[1 - i];
        let there = if other.going.is_some() { other.to.0 } else { other.at };
        let out = right(yaw) * side(i);
        let crossed = (0.13 * 0.94 - (at - there).dot(out)).max(0.0);
        let hurry = smooth((self.speed.length() - 0.9) / 0.6);
        // (Only when the way is aside: turning, a foot may go round the other.)
        let aside = smooth((self.speed.dot(right(yaw)).abs() - 0.10) / 0.2);
        (at + out * crossed * aside * (1.0 - hurry), turn)
    }

    /// Where a foot's ankle is: down, or on its way; its heel up where the leg would not reach or folds too far.
    fn ankle(&mut self, b: &Body, i: usize, far: f32, hips: Vec3, dt: f32) -> (Pose, f32) {
        let was = self.rolls[i];
        let s = self.feet[i];
        let l = leg(i);
        let high = b.stood(l + 2).y;
        let legs = b.long(l + 1) + b.long(l + 2);
        let ball = if b.has(l + 3) { Vec3::new(0.0, b.stood(l + 3).y, b.stood(l + 3).z - b.stood(l + 2).z) } else { Vec3::Z * b.ball };
        let yaw = Quat::from_rotation_y(s.yaw);
        let mut lift = 0.0;
        let mut roll = 0.0f32;
        if let Some(t) = s.going {
            let way = s.from.0.distance(s.to.0);
            let arc = (std::f32::consts::PI * t).sin();
            // (It parts from the ground slowly: a straight leg that is shortened at once kicks its knee out.)
            lift = arc * arc * (0.035 * b.unit + 0.10 * way).min(0.10 * b.unit);
            // It leaves by the toes and comes down on the heel.
            let ahead_of = smooth(way / 0.35);
            roll = ahead_of * (0.55 * (1.0 - smooth(t / 0.55)) * smooth(t / 0.25) - 0.20 * smooth((t - 0.5) / 0.3) * (1.0 - smooth((t - 0.8) / 0.2)));
        }
        // In a deep squat the heels come up; lying, the feet lie on their backs.
        roll = roll.max(0.55 * smooth((far - 0.52) / 0.3) * (1.0 - self.down.max(self.sits)));
        let put = |roll: f32| {
            let lay = Quat::from_rotation_x(roll);
            // On the toes' own joint, for those stay flat; or on the heel.
            let pivot = if roll > 0.0 { ball } else { Vec3::Z * -b.heel };
            Pose::new(on_ground(s.at) + Vec3::Y * lift + yaw * (pivot + lay * (Vec3::Y * high - pivot)), yaw * lay)
        };
        let joint = |k: &Pose| {
            // The hip's own joint is beside the middle.
            let from = hips + Quat::from_rotation_y(self.yaw) * b.off[l];
            from.distance(k.at)
        };
        let mut p = put(roll);
        if self.down < 0.5 && joint(&p) > legs * 0.985 {
            // On its toes it still reaches, or on its heel if it is ahead.
            let before = (s.at - over(hips)).dot(ahead(self.yaw)) > 0.04 * b.unit;
            let flat = if before { roll.min(0.0) } else { roll.max(0.0) };
            let (mut least, mut most) = (flat, if before { -0.40 } else { 0.95 });
            for _ in 0..9 {
                roll = (least + most) * 0.5;
                if joint(&put(roll)) > legs * 0.985 { least = roll } else { most = roll }
            }
            roll = most;
        }
        // (A leg that is just too short had its foot on the heel, 20 degrees, from one picture to the next.)
        roll = was + (roll - was).clamp(-ROLLS * dt, ROLLS * dt);
        p = put(roll);
        if self.down > 0.0 {
            let back = smooth(self.down);
            let face_down = put(0.0).turn * Quat::from_rotation_x(1.45);
            let flat = Pose::new(on_ground(s.at) + Vec3::Y * (0.10 * b.unit), face_down);
            p = p.toward(flat, back);
        }
        self.rolls[i] = roll;
        (p, (roll / 0.6).clamp(0.0, 1.0))
    }
}
