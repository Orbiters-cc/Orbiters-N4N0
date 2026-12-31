//! A magician of few words: an upturned silk hat on the left arm, a wand in the right hand, and something in the hat.
//!
//! What comes out are the person's own models, one to three of them ([`crate::hat`]), in turn, and each time in another way:
//! one is pulled out, shown and thrown back; one is stuck, comes with a jerk and is hugged; one comes by itself and flies round its
//! head. Without any, there are stars, a bow and a heart.
//!
//! Reactions (for live touch): it tips the hat, taps whoever touches it with the wand, holds on to the hat, spills stars and bows.
use crate::hat::Thing;
use crate::glam::Mat3;
use crate::thing::MeshProp;
use super::kit::*;
use super::recycled;
use std::sync::Arc;

mod enter;
mod make;

/// One trick, and three of them.
const TRICK: f32 = 12.0;
const IDLE: f32 = 3.0 * TRICK;
/// Just before the first thing comes out ([`crate::extras::shows_at`]).
pub const SHOWS: f32 = enter::SILK + 0.6;

pub(super) const ACT: Act = Act {
    id: "magic-hat",
    intro_len: enter::SILK,
    idle_len: IDLE,
    echo: 0.0,
    crossfade: 0.5,
    brings: Brings::Things,
    still: Still { at: enter::SILK + 2.9, x: 0.0, low: -0.05, high: 2.05 },
    intro: enter::silk,
    idle,
};

const HOLDS_WAND: Fingers = Fingers { thumb: 0.72, index: 0.80, middle: 0.92, ring: 0.94, little: 0.94, spread: -0.14 };
const HOLDS_BRIM: Fingers = Fingers { thumb: 0.22, index: 0.62, middle: 0.68, ring: 0.72, little: 0.76, spread: -0.08 };
const PINCHES: Fingers = Fingers { thumb: 0.38, index: 0.42, middle: 0.46, ring: 0.50, little: 0.52, spread: 0.10 };
const OFFERS: Fingers = Fingers { thumb: 0.12, index: 0.14, middle: 0.16, ring: 0.20, little: 0.26, spread: 0.35 };

fn mark() -> Root {
    Root::at(vec3(0.02, 0.0, 0.02), 14.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.12, 11.0);
    [l.moved(0.08, -0.02, -8.0), r.moved(-0.06, 0.02, 10.0)]
}

/// The right hand: where it is in the stage, where its fingers point and its palm looks, and how they are closed.
#[derive(Clone, Copy)]
struct Right {
    at: Vec3,
    fingers: Vec3,
    palm: Vec3,
    curl: Fingers,
    /// How far the wand is in it.
    wand: f32,
    /// The elbow raised to the side, as over a deep bag.
    high: f32,
    /// How far the wand leans in it from across the palm toward where the fingers point, degrees.
    leans: f32,
}
impl Right {
    fn to(self, o: Self, k: f32) -> Self {
        // Turned the short way round: straight from one to the other it could pass through nothing, and snap.
        let q = self.turn().slerp(o.turn(), k);
        Self { at: self.at.lerp(o.at, k), fingers: q * Vec3::Z, palm: q * Vec3::Y, curl: self.curl.mix(o.curl, k), wand: self.wand + (o.wand - self.wand) * k, high: self.high + (o.high - self.high) * k, leans: self.leans + (o.leans - self.leans) * k }
    }
    fn turn(&self) -> Quat {
        let z = self.fingers.normalize_or(Vec3::Z);
        let y = (self.palm - z * self.palm.dot(z)).normalize_or(z.any_orthonormal_vector());
        Quat::from_mat3(&Mat3::from_cols(y.cross(z), y, z))
    }
    fn by(self, by: Vec3) -> Self {
        Self { at: self.at + by, ..self }
    }
    /// Which way the wand in it points.
    fn way(&self) -> Vec3 {
        let q = self.turn();
        q * (Vec3::Z * self.leans.to_radians().sin() + Vec3::Y.cross(Vec3::Z) * self.leans.to_radians().cos())
    }
    /// With the wand pointing one way and the knuckles about the other.
    fn wand_along(at: Vec3, dir: Vec3, fingers: Vec3) -> Self {
        let z = dir.normalize_or(Vec3::Z);
        let fingers = (fingers - z * fingers.dot(z)).normalize_or(-Vec3::Y);
        Self { at, fingers, palm: fingers.cross(z), curl: HOLDS_WAND, wand: 1.0, high: 0.0, leans: 0.0 }
    }
    /// With the wand pointing that way, and the hand along the forearm: between its fingers the wand leans as far as that needs.
    fn wand(ctx: &Ctx, root: &Root, at: Vec3, dir: Vec3) -> Self {
        let (b, z) = (ctx.body, dir.normalize_or(Vec3::Z));
        let elbow = root.point(vec3(b.shoulder_half + 0.06, b.shoulders - 0.47 * b.arm, 0.02));
        let arm = ((at - elbow).normalize_or(Vec3::Z) + root.rot() * vec3(0.0, -0.22, 0.30)).normalize_or(Vec3::Z);
        // (Across the palm where the arm is across it.)
        let leans = 90.0 - arm.angle_between(z).to_degrees();
        let leans = (0.5 * (leans + (leans * leans + 100.0).sqrt())).min(58.0);
        let across = (arm - z * arm.dot(z)).normalize_or(-Vec3::Y);
        let (s, c) = leans.to_radians().sin_cos();
        let fingers = z * s + across * c;
        Self { at, fingers, palm: fingers.cross((z - fingers * s) / c), curl: HOLDS_WAND, wand: 1.0, high: 0.0, leans }
    }
}
/// From key to key, each reached by its own time.
fn hand_path(t: f32, keys: &[(f32, Right, Ease)]) -> Right {
    let mut now = keys[0].1;
    for w in keys.windows(2) {
        now = if t >= w[1].0 { w[1].1 } else if t > w[0].0 { w[0].1.to(w[1].1, w[1].2.at(span(t, w[0].0, w[1].0))) } else { now };
    }
    now
}

/// The wand on its own: over the hat, or flying.
#[derive(Clone, Copy)]
struct Loose {
    at: Vec3,
    way: Vec3,
    size: f32,
}

/// All that is not the body.
struct Scene {
    hat: Place,
    /// Squashed and stretched along its height: 1 as it is.
    tall: f32,
    right: Right,
    loose: Option<Loose>,
    glow: f32,
    thing: Option<(Arc<Thing>, Place, f32)>,
}

/// Where the hat is held: in the crook of the left arm, beside the waist.
fn hat_rest(ctx: &Ctx, root: &Root) -> Place {
    let b = ctx.body;
    place(root.point(vec3(-(b.waist_side * 1.15 + 0.085), 1.135, b.chest_front + 0.185)), root.yaw - 24.0, 13.0, -9.0)
}
/// Where the right hand catches the wand: beside the shoulder, the wand upright.
fn wand_up(ctx: &Ctx, root: &Root) -> Right {
    let b = ctx.body;
    Right::wand(ctx, root, root.point(vec3(b.shoulder_half + 0.13, b.shoulders - 0.12, b.chest_front + 0.20)), root.rot() * vec3(0.08, 0.94, 0.30))
}
/// The empty hand that waits for it.
fn waits(ctx: &Ctx, root: &Root) -> Right {
    Right { curl: Fingers::OPEN, wand: 0.0, ..wand_up(ctx, root).by(Vec3::Y * -0.03) }
}
/// The wand comes back up out of the hat at `c`, over once and into the hand, and is brought down to `rest`: the hand, the wand while
/// it is in the air, and how much it glows.
fn wand_back(ctx: &Ctx, root: &Root, hat: &Place, t: f32, c: f32, rest: Right) -> (Right, Option<Loose>, f32) {
    let io = Ease::InOut;
    let caught = c + 0.66;
    let (wait, up) = (waits(ctx, root), wand_up(ctx, root));
    let glow = window(t, caught, caught + 0.75, 0.25);
    let close = span(t, caught - 0.09, caught + 0.05);
    if t < caught {
        let k = span(t, c, caught);
        let (from, way) = (hat.point(Vec3::Y * make::MOUTH), hat.turn * Vec3::Y);
        let at = from.lerp(wait.at, 0.5 * (smooth(k) + k)) + Vec3::Y * 4.0 * 0.62 * k * (1.0 - k);
        let end = up.way();
        let way = Quat::from_axis_angle(root.rot() * Vec3::Z, std::f32::consts::TAU * smooth(k)) * way.lerp(end, k).normalize_or(Vec3::Y);
        return (Right { curl: wait.curl.mix(HOLDS_WAND, close), ..wait }, (t > c).then_some(Loose { at, way, size: 0.4 + 0.6 * smooth(k * 4.0) }), glow);
    }
    let low = Right { curl: Fingers::OPEN.mix(HOLDS_WAND, close), wand: 1.0, ..wait };
    (hand_path(t, &[(caught, low, io), (caught + 0.22, up.by(Vec3::Y * 0.02), io), (caught + 0.38, up.by(Vec3::Y * 0.02), io), (caught + 0.84, rest, io)]), None, glow)
}
fn wand_rest(ctx: &Ctx, root: &Root) -> Right {
    let b = ctx.body;
    Right::wand(ctx, root, root.point(vec3(b.waist_side * 1.10 + 0.05, 1.07, b.chest_front + 0.20)), root.rot() * vec3(-0.40, 0.10, 0.90))
}

/// The right hand with the wand's tip before the brim, and on it for a tap. `over`: the hand's place before it.
fn at_the_brim(ctx: &Ctx, root: &Root, over: Vec3) -> [Right; 2] {
    // (Longer arms have a longer wand: the hand is as much further off.)
    let held = |at: Vec3, way: Vec3| {
        let way = root.rot() * way.normalize();
        Right { high: (2.3 * (ctx.reach() - 1.0)).clamp(0.0, 0.8), ..Right::wand(ctx, root, at - way * make::TIP * (ctx.reach() - 1.0), way) }
    };
    [held(over, vec3(-0.80, -0.22, 0.10)), held(over - Vec3::Y * 0.075, vec3(-0.80, -0.52, 0.06))]
}

/// Puts it all into the frame. `left`: how much the left hand holds the hat, `right`: how much the right hand is where it says.
/// The left hand under the hat's brim, from the ground under it.
fn at_brim(ctx: &Ctx, root: &Root, hat: &Place) -> Hand {
    let back = root.rot().inverse();
    Place { at: back * (hat.at - root.pos), turn: back * hat.turn }.grip(ctx, 0, Space::Root, vec3(-0.150, 0.052, 0.045), vec3(0.45, 0.20, 0.87).normalize(), vec3(0.88, 0.18, -0.44).normalize(), vec3(-0.78, -0.62, -0.35))
}
fn set(f: &mut Frame, ctx: &Ctx, s: &Scene, left: f32, right: f32, seen: f32) {
    let m = make::made();
    // From the ground under it: whoever pulls it away pulls hat and wand along.
    f.hand_space = [Space::Root; 2];
    let back = f.root.rot().inverse();
    let own = |p: Vec3| back * (p - f.root.pos);
    f.hands[0] = at_brim(ctx, &f.root, &s.hat).held(left);
    f.hands[1] = hand_at(ctx, 1, Space::Root, own(s.right.at), back * s.right.fingers.normalize_or(Vec3::Z), back * s.right.palm.normalize_or(Vec3::Y), vec3(0.62, -0.85, -0.25).lerp(vec3(0.85, 0.42, 0.10), s.right.high)).held(right);
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(HOLDS_BRIM, left);
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(s.right.curl, right);
    let mut hat = MeshProp::new(&m.hat, s.hat.at, s.hat.turn).keyed(1);
    let wide = 1.0 / s.tall.max(0.2).sqrt();
    (hat.size, hat.opacity) = (vec3(wide, s.tall, wide), seen);
    f.meshes.push(hat);
    let size = ctx.reach();
    if s.right.wand > 0.02 {
        let mut w = MeshProp::new(&m.wand, vec3(-0.016, -0.010, 0.0) * size, Quat::from_rotation_x(s.right.leans.to_radians())).worn(Part::HandR).keyed(2);
        (w.size, w.opacity) = (Vec3::splat(size), (seen * right).min(1.0) * smooth(s.right.wand * 4.0));
        f.meshes.push(w);
        if s.glow > 0.02 {
            let tip = Anchor::On(Part::HandR, (vec3(-0.016, -0.010, 0.0) + Quat::from_rotation_x(s.right.leans.to_radians()) * Vec3::Z * make::TIP) * size);
            for (r, c) in [(0.15, vec4(1.6, 1.15, 0.45, 0.42)), (0.055, vec4(3.0, 2.6, 1.6, 0.9))] {
                f.fx.push(Fx::Sprite(Sprite { at: tip, size: r * (0.6 + 0.4 * s.glow), color: c * vec4(1.0, 1.0, 1.0, s.glow * right), dot: Dot::Soft, ..Sprite::default() }));
            }
        }
    }
    if let Some(l) = s.loose {
        let mut w = MeshProp::new(&m.wand, l.at, Quat::from_rotation_arc(Vec3::Z, l.way.normalize_or(Vec3::Z))).keyed(3);
        w.size = Vec3::splat(size * l.size);
        f.meshes.push(w);
    }
    if let Some((t, at, size)) = &s.thing {
        f.meshes.push(t.at(at.at, at.turn, *size));
    }
}

fn rest_pose() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.24);
    p.hips += vec3(0.0, -0.026, 0.0);
    p.pelvis += j(2.0, -4.0, 2.0);
    p.spine += j(-2.5, 4.0, -1.5);
    p.chest += j(-3.5, 4.0, -1.5);
    p.upper_chest += j(-1.5, 2.0, 0.0);
    p.neck += j(2.0, -4.0, -1.5);
    p.head += j(-2.0, -6.0, -3.5);
    p.arm_l = Arm { shrug: -2.0, reach: 10.0, fwd: 28.0, side: 12.0, twist: 22.0, elbow: 84.0, forearm: -12.0, fingers: HOLDS_BRIM, ..Arm::default() };
    p.arm_r = Arm { shrug: -2.0, reach: 6.0, fwd: 32.0, side: 14.0, twist: -8.0, elbow: 68.0, forearm: 10.0, fingers: HOLDS_WAND, ..Arm::default() };
    p.tail = Tail::low_s(1.0);
    p
}

/// A handful of glitter and stars out of the hat, `since` a moment; `k` how much.
fn burst(f: &mut Frame, at: Vec3, up: Vec3, since: f32, k: f32, seed: u32) {
    if !(0.0..1.6).contains(&since) {
        return;
    }
    let gold = [vec4(2.8, 2.1, 0.62, 0.98), vec4(2.2, 1.35, 0.42, 0.75), vec4(1.3, 0.6, 0.2, 0.0)];
    let green = [vec4(0.6, 2.4, 1.5, 0.90), vec4(0.3, 1.7, 1.0, 0.60), vec4(0.1, 0.8, 0.5, 0.0)];
    let base = Emitter { now: since, at: Anchor::At(at), born: Born::Disc(0.05), secs: 0.10, vel: up * 0.95, burst: [0.10, 0.42], random: 0.10, pull: vec3(0.0, -1.5, 0.0), drag: 1.5, spin: 130.0, ..Emitter::default() };
    for (n, life, size, color, dot, s) in [(20.0, [0.55, 1.15], 0.040, gold, Dot::Star, 0), (26.0, [0.40, 1.30], 0.026, gold, Dot::Spark, 1), (12.0, [0.50, 1.20], 0.030, green, Dot::Star, 2)] {
        f.fx.push(Fx::Emit(Emitter { count: (n * k) as u32, life, size: [size * 0.6, size, 0.0], color, dot, seed: seed + s, ..base }));
    }
    let white = [vec4(0.92, 0.92, 0.98, 0.42 * k), vec4(0.80, 0.82, 0.92, 0.20 * k), vec4(0.7, 0.7, 0.8, 0.0)];
    f.fx.push(Fx::Emit(Emitter { count: (9.0 * k) as u32, life: [0.45, 0.95], vel: up * 0.42, burst: [0.10, 0.26], pull: Vec3::ZERO, drag: 2.4, size: [0.05, 0.12, 0.17], color: white, add: 0.2, dot: Dot::Smoke, seed: seed + 3, ..base }));
}

/// When the wand taps the brim, in every trick.
const TAPS: [f32; 2] = [1.78, 2.18];

#[derive(Clone, Copy, PartialEq)]
enum Trick {
    // With things.
    Throw,
    Hug,
    Float,
    // Without.
    Stars,
    Bow,
    Heart,
}
fn trick(ctx: &Ctx, t: f32) -> (Trick, f32, Option<Arc<Thing>>) {
    let t = t.rem_euclid(IDLE);
    let k = ((t / TRICK) as usize).min(2);
    let u = t - k as f32 * TRICK;
    let there = ctx.ready.things();
    match there.len() {
        0 => ([Trick::Stars, Trick::Bow, Trick::Heart][k], u, None),
        n => ([Trick::Throw, Trick::Hug, Trick::Float][k], u, Some(there[k % n].clone())),
    }
}

/// The throw: when it leaves the hand and falls into the hat again. The hug: when it comes loose. The flight: up, and back in.
const THROWN: f32 = 7.90;
const FALLS: f32 = 8.62;
const LOOSE: f32 = 4.95;
const LIFTS: f32 = 2.75;
const DIVES: f32 = 8.95;

fn hat_moves(ctx: &Ctx, root: &Root, t: f32) -> (Place, f32) {
    let (what, u, _) = trick(ctx, t);
    let b = hat_rest(ctx, root);
    let tap = TAPS.map(|at| window(u, at - 0.07, at + 0.24, 0.09)).iter().sum::<f32>();
    let after = |at: f32| if u > at { wobble(u - at, 2.4, 0.30) } else { 0.0 };
    let (mut by, mut nod, mut tall) = (vec3(0.010 * wave(t, IDLE, 6, 0.0), 0.012 * breath(t, IDLE, 9) - 0.012 * tap, 0.0), -5.0 * tap, 1.0);
    match what {
        Trick::Throw => {
            // Something moves about in there; then an arm does.
            let stir = window(u, 2.45, 3.45, 0.2) + window(u, 4.45, 5.25, 0.2);
            by += vec3(0.008 * (u * 31.0).sin(), 0.007 * (u * 27.0).sin(), 0.0) * stir;
            by += vec3(-0.01, -0.085, 0.035) * window(u, 3.45, 5.75, 0.45);
            nod += 9.0 * window(u, 3.6, 5.6, 0.4) + 4.0 * (u * 23.0).sin() * stir;
            // It goes under what falls, and gives when that lands.
            by += vec3(0.05, 0.05, 0.02) * window(u, THROWN - 0.1, FALLS + 0.35, 0.35);
            let l = after(FALLS);
            by.y -= 0.085 * l;
            tall -= 0.16 * l;
            nod += 14.0 * window(u, 9.0, 9.75, 0.25);
        }
        Trick::Hug => {
            let tug = [3.85, 4.35].map(|at| window(u, at, at + 0.30, 0.13)).iter().sum::<f32>();
            nod += 9.0 * window(u, 3.0, 5.0, 0.4) - 8.0 * tug;
            by += vec3(0.02, 0.055, 0.02) * tug - vec3(0.0, 0.03, 0.0) * window(u, 4.6, LOOSE, 0.12);
            by += vec3(-0.01, -0.085, 0.035) * window(u, 2.3, 5.2, 0.45) + vec3(-0.075, -0.115, -0.02) * window(u, 5.2, 9.3, 0.6);
            tall += 0.16 * tug - 0.10 * window(u, 4.6, LOOSE + 0.05, 0.12);
            let l = after(LOOSE);
            by.y -= 0.06 * l;
            tall -= 0.13 * l;
            nod += 8.0 * window(u, 8.9, 10.2, 0.4);
        }
        Trick::Float => {
            nod += 6.0 * window(u, 2.4, 4.0, 0.4);
            tall += 0.05 * window(u, LIFTS - 0.3, LIFTS + 0.5, 0.25);
            by.y += 0.04 * window(u, DIVES - 0.7, DIVES + 0.4, 0.35);
            let l = after(DIVES);
            by.y -= 0.075 * l;
            tall -= 0.15 * l;
        }
        Trick::Stars => {
            let l = after(2.36);
            by.y -= 0.05 * l;
            tall -= 0.12 * l;
        }
        Trick::Bow => {
            let bow = window(u, 3.6, 6.9, 0.65);
            by += vec3(0.0, -0.17, 0.07) * bow;
            nod += 10.0 * bow;
        }
        Trick::Heart => {
            let peer = window(u, 2.9, 7.6, 0.55);
            by += vec3(0.02, 0.07, 0.03) * peer;
            nod += 17.0 * peer;
            let l = after(5.55);
            by.y -= 0.04 * l;
            tall -= 0.10 * l;
        }
    }
    (Place { at: b.at + root.rot() * by, turn: b.turn * Quat::from_rotation_x(nod.to_radians()) }, tall)
}

/// A thing on its way out of the hat: 0 out of sight, 1 over the brim. Small where it is narrow.
fn out_of(hat: &Place, thing: &Thing, h: f32) -> (Vec3, f32) {
    let wide = thing.rises.half.x.max(thing.rises.half.z).max(0.01);
    let fits = (make::WIDE * 0.80 / wide).min(1.0).min(0.105 / thing.rises.half.y.max(0.01));
    let size = fits + (1.0 - fits) * smooth((h - 0.30) / 0.70);
    let up = make::MOUTH + thing.rises.half.y + 0.03;
    (hat.point(Vec3::Y * (-0.045 + (up + 0.045) * h)), size)
}

fn scene(ctx: &Ctx, root: &Root, t: f32) -> Scene {
    let b = ctx.body;
    let (what, u, thing) = trick(ctx, t);
    let (hat, tall) = hat_moves(ctx, root, t);
    let up = hat.turn * Vec3::Y;
    let turn = root.rot();
    let on = |x: f32, y: f32, z: f32| root.point(vec3(x, y, z));
    let io = Ease::InOut;

    let air = vec3(0.012 * wave(t, IDLE, 6, 0.1), 0.012 * breath(t, IDLE, 9), 0.0);
    let rest = wand_rest(ctx, root).by(air);
    // Over the brim, its tip at the near edge; down on it for a tap.
    let over = hat.point(vec3(0.17, 0.30, 0.10)) + turn * vec3(0.13, 0.05, 0.02);
    let [aims, taps] = at_the_brim(ctx, root, over);
    let mut keys = vec![(0.0, rest, io), (0.95, rest, io), (1.50, aims, io)];
    for at in TAPS {
        keys.push((at, taps, Ease::In));
        keys.push((at + 0.20, aims, Ease::Out));
    }
    let raise = Right::wand(ctx, root, on(b.shoulder_half + 0.17, b.shoulders - 0.02, b.chest_front + 0.18), turn * vec3(-0.10, 0.90, 0.35));

    // The hand over the hat and in it.
    let mouth = hat.point(Vec3::Y * make::MOUTH);
    let into = |deep: f32, curl: Fingers| Right { at: mouth + up * (0.105 - 0.72 * deep), fingers: -up, palm: turn * vec3(-0.75, 0.0, -0.65), curl, wand: 0.0, high: 1.0, leans: 0.0 };
    // Flat under a thing beside the chest.
    let offer = Right { at: on(b.shoulder_half + 0.125, b.shoulders - 0.25, b.chest_front + 0.25), fingers: turn * vec3(-0.30, 0.18, 0.93), palm: turn * vec3(0.05, 0.97, -0.18), curl: OFFERS, wand: 0.0, high: 0.0, leans: 0.0 };
    // The wand let fall into the hat, and thrown back by it.
    let slides = (up * 0.82 + turn * vec3(0.52, 0.0, 0.10)).normalize();
    let drops = Right { high: 0.4, ..Right::wand_along(mouth + slides * 0.27, -slides, turn * vec3(-0.62, 0.15, 0.75)) };
    let mut loose = None;
    let mut wand_goes = |keys: &mut Vec<(f32, Right, Ease)>, t0: f32| {
        keys.push((t0, drops, io));
        keys.push((t0 + 0.16, Right { curl: Fingers::OPEN, ..drops.by(Vec3::Y * 0.02) }, Ease::Out));
        let k = (u - t0 - 0.03) / 0.30;
        if (0.0..1.0).contains(&k) {
            loose = Some(Loose { at: drops.at - slides * (0.24 * k * k) - up * (0.05 * k * k), way: -slides.lerp(up, k), size: 1.0 - 0.72 * smooth(span(k, 0.30, 1.0)) });
        }
        t0 + 0.03
    };
    let mut gone = None;
    let mut comes = None;
    let mut held: Option<(Place, f32)> = None;

    match (what, &thing) {
        (Trick::Throw, Some(th)) => {
            gone = Some(wand_goes(&mut keys, 3.95));
            // Down to the elbow, about in there, and out with it.
            keys.extend([(4.52, into(0.13, Fingers::RELAXED), io), (4.70, into(0.19, PINCHES).by(turn * Vec3::X * 0.02), io), (4.88, into(0.14, Fingers::RELAXED).by(turn * Vec3::X * -0.02), io), (5.08, into(0.19, PINCHES), io)]);
            let above = on(0.07, b.shoulders - 0.11, b.chest_front + 0.24);
            let rise = |u: f32| {
                let h = 0.02 + 0.98 * io.over(u, 5.08, 5.72);
                let (at, size) = out_of(&hat, th, h);
                (at.lerp(above, io.over(u, 5.42, 5.95)), size)
            };
            let hold = offer;
            let on_palm = |hand: Vec3| hand + Vec3::Y * (th.shown.under + 0.022);
            // Let go of from above, caught from below.
            let hop = io.over(u, 5.98, 6.38);
            let peep = window(u, 2.62, 3.42, 0.26) * (1.0 + 0.10 * (u * 9.0).sin());
            if u < 5.08 {
                let (at, size) = out_of(&hat, th, 0.40 * peep);
                held = (u > 2.5 && u < 3.55).then_some((Place { at, turn: hat.turn * Quat::from_rotation_y(0.9 * (u * 5.0).sin() * peep) * th.rises.turn }, size));
            } else if u < THROWN {
                let (at, size) = rise(u);
                let show = window(u, 6.5, 7.6, 0.4) * ((u - 6.5) * 2.6).sin() * 0.75;
                let dip = dips(u);
                let at = at.lerp(on_palm(hold.at + dip), hop) + Vec3::Y * 0.16 * 4.0 * hop * (1.0 - hop);
                held = Some((Place { at, turn: (hat.turn * th.rises.turn).slerp(turn * Quat::from_rotation_y(show) * th.shown.turn, hop) }, size));
            } else if u < FALLS + 0.10 {
                // Thrown: a parabola from the paw to the hat's mouth, with a turn and a half.
                let k = (u - THROWN) / (FALLS - THROWN);
                let from = on_palm(hold.at + dips(THROWN));
                let kk = k.min(1.0);
                let at = from.lerp(mouth, kk) + Vec3::Y * 4.0 * 0.50 * kk * (1.0 - kk) - up * (0.16 * (k - 1.0).max(0.0) * 8.0);
                let spin = Quat::from_rotation_z(-std::f32::consts::TAU * kk) * Quat::from_rotation_y(2.0 * kk);
                let end = make::WIDE * 0.8 / th.shown.half.max_element().max(0.01);
                let size = 1.0 + (end.min(1.0) - 1.0) * smooth(span(k, 0.62, 1.0));
                held = Some((Place { at, turn: turn * spin * th.shown.turn }, size * (1.0 - 0.5 * span(k, 1.0, 1.14))));
            }
            if u > 5.0 && u < 6.4 {
                // The hand is at its top, then round its side and under it.
                let (at, size) = rise(u.max(5.08));
                let top = Right { at: at + up * (th.rises.half.y * size * 0.82 + 0.02), ..into(0.0, PINCHES) };
                let grabs = into(0.19, PINCHES).to(top, io.over(u, 5.05, 5.30));
                let to = grabs.to(offer, hop).by(turn * vec3(0.13, 0.05, 0.0) * 4.0 * hop * (1.0 - hop));
                keys = vec![(0.0, to, io)];
            } else if u >= 6.4 {
                keys = vec![(0.0, offer.by(dips(u)), io)];
                if u > 8.3 {
                    let open = Right { curl: Fingers::OPEN, ..offer };
                    keys = vec![(8.3, open.by(dips(8.3)), io), (9.35, waits(ctx, root), io), (9.45, waits(ctx, root), io)];
                }
            }
            comes = Some(9.40);
        }
        (Trick::Hug, Some(th)) => {
            gone = Some(wand_goes(&mut keys, 2.75));
            keys.extend([(3.34, into(0.14, Fingers::RELAXED), io), (3.70, into(0.19, PINCHES), io), (3.98, into(0.145, PINCHES), Ease::Out), (4.22, into(0.19, PINCHES), io), (4.48, into(0.135, PINCHES), Ease::Out), (4.88, into(0.195, PINCHES), io)]);
            // Before the chest, its back against it, the cheek over it.
            let way = if th.shown.half.y > 0.6 * th.shown.half.x { th.shown } else { th.rises };
            let snug = root.point(vec3(0.075, b.shoulders - 0.02 - 0.30 * way.half.y, b.chest_front + 0.060 + way.half.z.min(0.12)));
            let seen = root.point(vec3(0.060, b.shoulders - 0.09, b.chest_front + 0.29));
            let hugs = |u: f32| io.over(u, 6.15, 6.75) * (1.0 - io.over(u, 8.45, 9.0));
            let rock = 0.018 * ((u - 6.6) * 3.3).sin() * hugs(u);
            if u >= 4.5 {
                let free = Ease::Out.over(u, LOOSE - 0.10, LOOSE + 0.24);
                let (a, size) = out_of(&hat, th, 0.05 + 0.95 * free);
                let there = seen.lerp(snug, hugs(u)) + turn * vec3(rock, 0.0, 0.0);
                // Up with a jerk, then over to the chest; at the end back over the mouth, and down.
                let mut at = a.lerp(there, io.over(u, LOOSE + 0.16, 5.75)) + Vec3::Y * 0.12 * window(u, LOOSE, 5.55, 0.25);
                let back = io.over(u, 9.0, 9.55);
                let down = Ease::In.over(u, 9.55, 10.0);
                let (over, _) = out_of(&hat, th, 1.0);
                let (low, small) = out_of(&hat, th, 1.0 - down);
                at = at.lerp(over, back);
                let (at, size) = if down > 0.0 { (low, small) } else { (at, size) };
                let level = io.over(u, LOOSE + 0.16, 5.75) * (1.0 - back);
                let lean = Quat::from_rotation_z(0.16 * hugs(u) + rock * 3.0);
                let q = (hat.turn * th.rises.turn).slerp(turn * lean * Quat::from_rotation_y(0.35 * (1.0 - hugs(u)) * ((u - 5.7) * 3.0).sin()) * way.turn, level);
                if u > 4.88 && u < 10.05 {
                    held = Some((Place { at, turn: q }, size));
                }
                if u > 4.88 && u < 10.18 {
                    let top = Right { at: at + up * (th.rises.half.y * size * 0.82 + 0.02), ..into(0.0, PINCHES) };
                    // Round its front from below, palm to the chest.
                    let h = way.half;
                    let front = Right { at: at + turn * vec3(0.45 * h.x + 0.02, -0.42 * h.y, h.z + 0.028), fingers: turn * vec3(-0.86, 0.42, 0.10), palm: turn * vec3(-0.12, 0.12, -0.98), curl: Fingers { thumb: 0.1, index: 0.30, middle: 0.32, ring: 0.34, little: 0.36, spread: 0.2 }, wand: 0.0, high: 0.0, leans: 0.0 };
                    let k = io.over(u, LOOSE + 0.12, 5.75) * (1.0 - back);
                    let top = into(0.195, PINCHES).to(top, io.over(u, 4.86, 5.04));
                    let to = top.to(front, k).by(turn * vec3(0.10, 0.0, 0.05) * 4.0 * k * (1.0 - k));
                    // Two pats on the brim once it is in.
                    let pat = Right { at: hat.point(vec3(0.15, make::MOUTH + 0.055 + 0.03 * ((u - 10.0) * 14.0).cos(), 0.05)), fingers: turn * vec3(-0.85, -0.10, 0.5), palm: -up, curl: OFFERS, wand: 0.0, high: 0.0, leans: 0.0 };
                    keys = vec![(0.0, to.to(pat, io.over(u, 9.75, 10.05)), io)];
                }
            }
            if u >= 10.18 {
                let pat = Right { at: hat.point(vec3(0.15, make::MOUTH + 0.06, 0.05)), fingers: turn * vec3(-0.85, -0.10, 0.5), palm: -up, curl: OFFERS, wand: 0.0, high: 0.0, leans: 0.0 };
                keys = vec![(10.18, pat, io), (10.58, waits(ctx, root), io), (10.6, waits(ctx, root), io)];
            }
            comes = Some(10.50);
        }
        (Trick::Float, Some(th)) => {
            let centre = |u: f32| flight(ctx, root, &hat, th, u);
            if u > LIFTS - 0.1 && u < DIVES + 0.05 {
                let (at, size, q) = centre(u);
                held = Some((Place { at, turn: q }, size));
            }
            // The wand leads: where it points, the thing goes.
            let (at, ..) = centre(u.clamp(LIFTS, DIVES));
            let hand = raise.at + (at - raise.at) * 0.16;
            let leads = Right::wand(ctx, root, hand, (at - hand).normalize_or(Vec3::Y).lerp(Vec3::Y, 0.50));
            let mut show = raise;
            if u > LIFTS {
                show = raise.to(leads, io.over(u, LIFTS, LIFTS + 0.5));
            }
            keys.push((LIFTS, show, io));
            keys.push((8.35, show, io));
            keys.push((8.62, raise.by(Vec3::Y * 0.09), io));
            keys.push((DIVES - 0.02, taps.by(Vec3::Y * 0.02), Ease::In));
            keys.push((DIVES + 0.30, aims, Ease::Out));
            keys.push((9.95, raise.by(turn * vec3(0.05, 0.05, 0.0)), io));
            keys.push((10.75, raise.by(turn * vec3(0.05, 0.05, 0.0)), io));
            keys.push((11.6, rest, io));
        }
        (Trick::Bow, _) => {
            let wide = Right::wand(ctx, root, on(b.shoulder_half + 0.24, b.shoulders + 0.02, 0.14), turn * vec3(0.45, 0.80, 0.30));
            keys.extend([(3.55, raise, io), (4.35, wide, io), (6.45, wide, io), (7.6, rest, io)]);
        }
        (Trick::Heart, _) => keys.extend([(3.2, rest.by(turn * vec3(0.0, 0.03, 0.0)), io), (5.9, rest.by(turn * vec3(0.0, 0.03, 0.0)), io), (6.4, rest.by(turn * vec3(0.05, 0.12, 0.03)), io), (8.2, rest, io)]),
        _ => keys.extend([(3.0, raise, io), (4.9, raise, io), (5.9, rest, io)]),
    }
    let mut right = hand_path(u, &keys);
    if gone.is_some_and(|g| u > g) {
        right.wand = 0.0;
    }
    // Back out of the hat with a spring, over once, and into the open hand.
    let mut caught = 0.0;
    if let Some(c) = comes.filter(|c| u > *c) {
        (right, loose, caught) = wand_back(ctx, root, &hat, u, c, rest);
    }
    let glow = TAPS.map(|at| window(u, at - 0.35, at + 0.6, 0.30)).iter().fold(0.0f32, |a, b| a.max(*b)).max(match what {
        Trick::Float => window(u, LIFTS - 0.3, 9.4, 0.4),
        Trick::Stars | Trick::Bow => 0.6 * window(u, 2.3, 5.6, 0.5),
        _ => caught,
    });
    let thing = held.and_then(|(at, size)| thing.map(|t| (t, at, size)));
    Scene { hat, tall, right, loose, glow, thing }
}
/// The paw dips before a throw and follows through after it.
fn dips(u: f32) -> Vec3 {
    let d = curve(u, &[(7.35, 0.0), (7.70, -0.090), (THROWN, 0.085), (8.15, 0.13), (8.6, 0.05), (9.0, 0.0)]);
    vec3(-0.15 * d, d, 0.05 * d)
}
/// The thing in the air: up out of the hat, round the head, a nod before the nose, and down again.
fn flight(ctx: &Ctx, root: &Root, hat: &Place, th: &Thing, u: f32) -> (Vec3, f32, Quat) {
    let b = ctx.body;
    let h = Ease::InOut.over(u, LIFTS, LIFTS + 1.15);
    let (low, size) = out_of(hat, th, h);
    let wide = th.shown.half.x.max(th.shown.half.z);
    let y = b.eyes + 0.05;
    // Once and a half round, wider behind the head than before it.
    let turns = Ease::InOut.over(u, 3.95, 7.55);
    let a = -0.62 + std::f32::consts::TAU * turns;
    let r = vec3(b.head_side + wide + 0.17, 0.0, b.head_front.max(b.head_back) + wide + 0.13);
    let round = vec3(r.x * a.sin(), y - 0.19 * a.cos() + 0.02 * (u * 4.0).sin(), r.z * a.cos());
    let at = low.lerp(root.point(round), Ease::InOut.over(u, LIFTS + 0.75, LIFTS + 1.75));
    let (over, _) = out_of(hat, th, 1.0);
    let back = Ease::InOut.over(u, 7.70, 8.55);
    let down = Ease::In.over(u, DIVES - 0.30, DIVES);
    let at = at.lerp(over + Vec3::Y * 0.10, back);
    let (at, size) = if down > 0.0 {
        let (low, small) = out_of(hat, th, 1.0 - down);
        (at.lerp(low, smooth(down * 3.0)), size.min(small))
    } else {
        (at, size)
    };
    // It turns as it goes, and leans into its round.
    let q = root.rot() * Quat::from_rotation_y(a * 1.0 + 0.6) * Quat::from_rotation_z(0.22 * window(u, 4.2, 7.6, 0.5)) * th.shown.turn;
    let k = Ease::InOut.over(u, LIFTS + 0.5, LIFTS + 1.4) * (1.0 - back);
    (at, size, (hat.turn * th.rises.turn).slerp(q, k))
}

/// Up a little, and over to the same side at the tip as where it hangs: halfway there it is still bent.
fn proud() -> Tail {
    Tail::raised(0.7).tip(0.0, -92.0)
}

fn pose(ctx: &Ctx, t: f32) -> Pose {
    let (what, u, _) = trick(ctx, t);
    let sway = wave(t, IDLE, 5, 0.0);
    let tap = TAPS.map(|at| window(u, at - 0.09, at + 0.24, 0.11)).iter().sum::<f32>();
    let aim = window(u, 1.0, 2.7, 0.45);
    let mut p = rest_pose() + stand::shift(0.26 * sway);
    p = p.torso(j(2.0 * aim + 1.5 * tap, -7.0 * aim, -2.0 * aim)).gaze(j(5.0 * aim, 0.0, 3.0 * aim));
    let knee = |p: &mut Pose, d: f32| p.hips.y -= d;
    match what {
        Trick::Throw => {
            let stirs = window(u, 2.55, 3.6, 0.3);
            let digs = window(u, 3.75, 5.5, 0.4);
            let shows = window(u, 6.0, 7.6, 0.45);
            let dip = window(u, 7.40, THROWN, 0.22);
            let up = window(u, THROWN - 0.05, FALLS + 0.1, 0.22);
            let lands = window(u, FALLS - 0.02, FALLS + 0.45, 0.14);
            let glad = window(u, 8.9, 11.2, 0.5);
            p = p + stand::shift(0.30 * shows - 0.28 * digs + 0.25 * glad);
            p = p.torso(j(-4.0, -4.0, 5.0) * stirs + j(9.0, -13.0, -5.0) * digs + j(-5.0, 9.0, 3.0) * shows + j(7.0, 4.0, 3.0) * dip + j(-10.0, 1.0, -2.0) * up + j(7.0, -5.0, -2.0) * lands + j(-4.0, 0.0, 0.0) * glad);
            // Up in the air while the arm looks for it.
            p = p.gaze(j(6.0, 0.0, -7.0) * stirs + j(-17.0, 9.0, 8.0) * window(u, 4.35, 5.15, 0.25) + j(0.0, -4.0, 7.0) * shows + j(-13.0, 0.0, 0.0) * up + j(9.0, 0.0, 0.0) * lands);
            knee(&mut p, 0.035 * digs + 0.060 * dip - 0.012 * up + 0.050 * lands);
            // Against the throw; and it shows off a little.
            p.tail = p.tail.mix(Tail::counter(1.0), dip.max(up)).mix(proud(), 0.55 * glad);
        }
        Trick::Hug => {
            let digs = window(u, 2.6, 4.9, 0.4);
            let tug = [3.80, 4.30].map(|at| window(u, at, at + 0.34, 0.15)).iter().sum::<f32>();
            let gather = window(u, 4.58, LOOSE - 0.02, 0.16);
            let reel = window(u, LOOSE - 0.03, 5.65, 0.20);
            let looks = window(u, 5.5, 6.35, 0.3);
            let hug = window(u, 6.1, 8.8, 0.55);
            let back = window(u, 8.9, 10.4, 0.4);
            p = p + stand::shift(-0.30 * digs + 0.32 * ((u - 6.6) * 3.3).sin() * hug + 0.15 * reel);
            p = p.torso(j(9.0, -13.0, -5.0) * digs + j(-13.0, 7.0, 5.0) * tug + j(7.0, -4.0, -2.0) * gather + j(-15.0, 9.0, 5.0) * reel + j(2.0, 0.0, 0.0) * looks + j(3.0, 0.0, 3.5 * ((u - 6.6) * 3.3).sin()) * hug + j(6.0, -9.0, -3.0) * back);
            p = p.gaze(j(4.0, 0.0, 0.0) * digs + j(5.0, 0.0, 6.0) * tug + j(-4.0, 0.0, 0.0) * reel + j(14.0, 2.0, 10.0) * hug + j(8.0, -3.0, 0.0) * back);
            p = p.arms(Arm { shrug: 7.0 * hug + 6.0 * tug, ..Arm::default() });
            knee(&mut p, 0.030 * digs + 0.022 * tug + 0.075 * gather - 0.015 * reel + 0.012 * hug);
            p.tail = p.tail.mix(Tail::counter(1.0), tug.max(reel).min(1.0)).mix(Tail::wraps(1.0), hug);
        }
        Trick::Float => {
            let calls = window(u, 2.35, 4.2, 0.5);
            let round = window(u, 4.0, 7.7, 0.6);
            let a = std::f32::consts::TAU * Ease::InOut.over(u, 3.95, 7.55);
            let strikes = window(u, DIVES - 0.12, DIVES + 0.42, 0.15);
            let bows = window(u, 9.75, 11.3, 0.45);
            p = p + stand::shift(0.32 * calls - 0.30 * a.sin() * round);
            p = p.torso(j(-5.0, 3.0, 2.0) * calls + j(-4.0 + 3.0 * a.cos(), 7.0 * a.sin(), 3.0 * a.sin()) * round + j(11.0, -7.0, -3.0) * strikes + j(15.0, 3.0, 0.0) * bows);
            p = p.gaze(j(-5.0, 0.0, -4.0) * calls + j(-6.0, 0.0, 0.0) * round + j(3.0, 0.0, 0.0) * bows);
            knee(&mut p, 0.045 * strikes + 0.045 * bows);
            // The tip goes round with it.
            p.tail = p.tail.tip(16.0 * a.cos() * round, 26.0 * a.sin() * round);
        }
        Trick::Stars => {
            let glad = window(u, 2.35, 5.6, 0.45);
            p = p + stand::shift(0.35 * glad);
            p = p.torso(j(-7.0, 7.0, 3.0) * glad).gaze(j(-7.0, 0.0, -5.0) * glad);
            p.tail = p.tail.mix(proud(), 0.6 * glad);
        }
        Trick::Bow => {
            let bow = window(u, 3.75, 6.8, 0.70);
            p = p + stand::shift(0.36 * bow);
            p = p.torso(j(25.0, 9.0, 0.0) * bow).gaze(j(-13.0, 0.0, 7.0) * bow);
            knee(&mut p, 0.10 * bow);
            p.tail = p.tail.mix(Tail::trails(0.6), bow);
        }
        Trick::Heart => {
            let peer = window(u, 2.9, 5.7, 0.55);
            let glad = window(u, 5.6, 9.4, 0.40);
            p = p + stand::shift(-0.36 * peer + 0.2 * glad);
            p = p.torso(j(13.0, -14.0, -6.0) * peer + j(-8.0, -2.0, 2.0) * glad).gaze(j(16.0, -6.0, 9.0) * peer + j(-7.0, 0.0, -7.0) * glad);
            knee(&mut p, 0.030 * peer);
            p.tail = p.tail.mix(Tail::hangs(0.6), peer) + Tail::lash(u * 1.4, 46.0 * glad);
        }
    }
    let _ = ctx;
    p
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    f.pose = overlap(t, Lag::default(), |t| pose(ctx, t));
    let s = scene(ctx, &f.root, t);
    let (what, u, _) = trick(ctx, t);
    let up = s.hat.turn * Vec3::Y;
    let mouth = s.hat.point(Vec3::Y * make::MOUTH);
    let b = ctx.body;

    // What is to see.
    let seed = 611;
    for at in TAPS {
        let tip = mouth + f.root.rot() * vec3(0.10, 0.03, 0.05);
        if (0.0..0.7).contains(&(u - at)) {
            f.fx.push(Fx::Emit(Emitter { now: u - at, at: Anchor::At(tip), born: Born::Point, count: 12, life: [0.25, 0.65], burst: [0.12, 0.45], pull: vec3(0.0, -0.9, 0.0), drag: 2.0, size: [0.018, 0.026, 0.0], color: [vec4(2.8, 2.1, 0.7, 0.95), vec4(2.0, 1.2, 0.4, 0.6), vec4(1.0, 0.5, 0.2, 0.0)], dot: Dot::Spark, spin: 90.0, seed: 640 + (at * 10.0) as u32, ..Emitter::default() }));
        }
    }
    let dust = |f: &mut Frame, from: f32, to: f32| {
        // Glitter behind what flies, left where it was.
        let mut n = (((u - 1.0).max(from)) * 42.0).ceil() as u32;
        while (n as f32) / 42.0 <= u.min(to) {
            let born = n as f32 / 42.0;
            let age = u - born;
            let e = |k: u32| super::sculpt::either(n, k, 71);
            if let Some((_, p, _)) = scene(ctx, &f.root.clone(), t - age).thing {
                let k = age / (0.45 + 0.5 * super::sculpt::chance(n, 9, 71));
                if k < 1.0 {
                    let at = p.at + vec3(e(1), e(2), e(3)) * 0.075 - Vec3::Y * 0.10 * age * age;
                    f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: (0.022 + 0.022 * super::sculpt::chance(n, 4, 71)) * (1.0 - 0.5 * k), angle: 90.0 * e(5) + 80.0 * age, color: vec4(2.6, 1.8, 0.6, 0.85 * smooth(k * 8.0) * (1.0 - k)), dot: if n % 3 == 0 { Dot::Star } else { Dot::Spark }, ..Sprite::default() }));
                }
            }
            n += 1;
        }
    };
    match what {
        Trick::Throw => {
            burst(&mut f, mouth, up, u - FALLS, 0.8, seed);
            burst(&mut f, mouth, up, u - 9.40, 0.35, seed + 10);
            dust(&mut f, THROWN, FALLS);
        }
        Trick::Hug => {
            burst(&mut f, mouth, up, u - LOOSE, 1.0, seed + 20);
            burst(&mut f, mouth, up, u - 10.0, 0.3, seed + 30);
            burst(&mut f, mouth, up, u - 10.50, 0.35, seed + 10);
            if let Some((_, p, _)) = &s.thing {
                for (i, at) in [6.9, 7.5, 8.05].into_iter().enumerate() {
                    heart(&mut f, p.at + vec3(0.07 - 0.07 * i as f32, 0.14, 0.12), u - at, 0.060);
                }
            }
        }
        Trick::Float => {
            burst(&mut f, mouth, up, u - LIFTS, 0.45, seed + 40);
            burst(&mut f, mouth, up, u - DIVES, 1.0, seed + 50);
            dust(&mut f, LIFTS + 0.5, DIVES);
        }
        Trick::Stars => {
            burst(&mut f, mouth, up, u - 2.36, 1.7, seed + 60);
            burst(&mut f, mouth, up, u - 2.62, 0.9, seed + 70);
        }
        Trick::Bow => {
            burst(&mut f, mouth, up, u - 2.36, 0.4, seed + 80);
            burst(&mut f, mouth, up, u - 6.4, 0.9, seed + 90);
        }
        Trick::Heart => {
            burst(&mut f, mouth, up, u - 5.55, 0.6, seed + 100);
            let k = Ease::Out.over(u, 5.50, 7.9);
            let on = span(u, 5.50, 5.72) * (1.0 - span(u, 7.5, 8.2));
            let at = mouth + vec3(0.06 * (k * 5.0).sin() + 0.06 * k, 0.56 * k, 0.12 * k);
            for (size, a, dot) in [(0.120, 0.96, Dot::Heart), (0.34, 0.22, Dot::Soft)] {
                f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: size * (0.7 + 0.3 * smooth(k * 3.0)) * (1.0 + 0.06 * (u * 8.0).sin()), angle: 12.0 * (k * 4.5).sin(), color: vec4(2.2, 0.55, 1.05, a * on), add: 0.85, dot, ..Sprite::default() }));
            }
        }
    }

    // Its face, and what it looks at.
    let w = |a: f32, z: f32, r: f32| window(u, a, z, r);
    let at_thing = s.thing.as_ref().map(|(_, p, _)| p.at);
    let look = glances(t, IDLE, &[(0.0, ctx.you()), (0.9, mouth), (2.55, ctx.you()), (10.9, ctx.page()), (11.8, ctx.you()), (12.9, mouth), (14.55, ctx.you()), (22.9, ctx.you()), (24.9, mouth), (26.55, ctx.you()), (35.0, ctx.you())]);
    let see = |k: f32, at: Vec3| look.lerp(at, k);
    let mut face = Face::default().smile(0.52).blink(blinks(t, IDLE, 9, 67));
    let mut wide = 0.0;
    let happy;
    let mut open = 0.0f32;
    let look = match (what, at_thing) {
        (Trick::Throw, at) => {
            let peeps = w(2.62, 3.45, 0.2);
            wide = 0.55 * peeps + 0.35 * w(THROWN, FALLS, 0.15);
            open = 0.12 * peeps + 0.20 * w(THROWN, FALLS, 0.15) + 0.12 * w(8.9, 10.2, 0.3);
            happy = w(6.0, 7.7, 0.4).max(w(FALLS, 11.0, 0.3));
            face.squint = 0.35 * w(4.3, 5.2, 0.25);
            face.tongue_out = 0.35 * w(4.45, 5.15, 0.2);
            let track = peeps.max(w(5.2, 6.5, 0.3)).max(w(7.5, FALLS + 0.1, 0.25));
            let ceiling = f.root.point(vec3(0.35, b.eyes + 0.75, 1.6));
            see(track, at.unwrap_or(mouth)).lerp(ceiling, w(4.3, 5.1, 0.25)).lerp(mouth, w(FALLS, 9.6, 0.25))
        }
        (Trick::Hug, at) => {
            let tug = w(3.8, 4.15, 0.12) + w(4.3, 4.65, 0.12);
            face.squint = 0.55 * tug.min(1.0);
            face.cheek_puff = 0.5 * w(3.6, 4.9, 0.25);
            wide = 0.75 * w(LOOSE, 5.9, 0.15);
            open = 0.28 * w(LOOSE, 5.6, 0.15);
            let hug = w(6.35, 8.6, 0.4);
            happy = w(5.6, 9.2, 0.35);
            let shut = 0.93 * w(6.6, 8.35, 0.35);
            face.blink_l = face.blink_l.max(shut);
            face.blink_r = face.blink_r.max(shut);
            face.sad = 0.0;
            see(w(3.0, 5.0, 0.3), mouth).lerp(at.unwrap_or(mouth), w(LOOSE, 9.9, 0.2) * (1.0 - 0.6 * hug)).lerp(mouth, w(9.7, 10.7, 0.25))
        }
        (Trick::Float, at) => {
            // Behind the head it is lost, and found on the other side.
            let turns = Ease::InOut.over(u, 3.95, 7.55);
            let behind = window(turns, 0.36, 0.72, 0.10);
            wide = 0.35 * w(LIFTS, 4.6, 0.3) + 0.25 * behind;
            happy = w(3.3, 8.6, 0.5).max(w(DIVES + 0.1, 11.4, 0.3));
            open = 0.10 * w(LIFTS, 4.4, 0.3);
            see(w(2.4, DIVES + 0.2, 0.3) * (1.0 - behind), at.unwrap_or(mouth)).lerp(ctx.you(), w(9.5, 11.5, 0.3))
        }
        (Trick::Heart, _) => {
            let peer = w(2.9, 5.6, 0.4);
            let k = Ease::Out.over(u, 5.50, 7.9);
            face.brow_up_r = 0.5 * peer;
            face.brow_down_l = 0.3 * peer;
            wide = 0.7 * w(5.55, 6.9, 0.2);
            open = 0.2 * w(5.55, 6.6, 0.2);
            happy = w(5.7, 9.6, 0.4);
            see(peer, mouth).lerp(mouth + vec3(0.06, 0.56 * k, 0.12), w(5.55, 7.9, 0.2))
        }
        _ => {
            happy = w(2.4, 6.6, 0.4);
            see(w(2.3, 3.6, 0.3), mouth + Vec3::Y * 0.5)
        }
    };
    (face.wide, face.jaw) = (wide, open);
    face = face.smile(0.52 + 0.33 * happy).grin(0.42 * happy).brows(0.30 * happy + 0.5 * wide);
    face.ear_up_l = (0.35 * happy + 0.6 * wide).min(0.7);
    face.ear_up_r = face.ear_up_l;
    f.face = face;
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 9), 1.0);
    f.light.lamp = mouth + up * 0.14 + vec3(0.0, 0.0, 0.05);
    f.light.lamp_color = vec3(0.20, 0.15, 0.05) * s.glow + vec3(0.18, 0.05, 0.10) * if what == Trick::Heart { w(5.5, 8.0, 0.3) } else { 0.0 };
    set(&mut f, ctx, &s, 1.0, 1.0, 1.0);
    toward_pointer(ctx, &mut f, look, 0.58);
    f
}

fn heart(f: &mut Frame, from: Vec3, since: f32, size: f32) {
    if (0.0..1.3).contains(&since) {
        let k = since / 1.3;
        f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(from + vec3(0.03 * (since * 5.0).sin(), 0.42 * k, 0.03)), size: size * smooth(k * 6.0), angle: 14.0 * (since * 5.0).sin(), color: vec4(2.1, 0.5, 0.95, 0.95 * smooth(k * 6.0) * (1.0 - k)), add: 0.8, dot: Dot::Heart, ..Sprite::default() }));
    }
}
const TOUCHED: Touched = Touched {
    hangs: &[Hang::held(Part::HandL, 0.55)],
    temper: Temper::Proud,
    reactions: &[
        Reaction::click("hat-tip-flourish", &[Spot::Head, Spot::EarL, Spot::EarR, Spot::Nose], Arms::None, 2.6, rx_hat_tip),
        Reaction::click("hat-wand-zap", &[Spot::Chest, Spot::ShoulderL, Spot::ShoulderR], Arms::Right, 2.7, rx_wand_zap).with(rx_zap_wand).eased(0.3, 0.5),
        Reaction::click("hat-clutch-peek", &[Spot::Back, Spot::Tail], Arms::None, 2.2, rx_clutch_peek),
        Reaction::click("hat-wand-twirl", &[Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR], Arms::None, 2.4, rx_wand_twirl).with(rx_wand_stars),
        Reaction::pulled("hat-confetti-bow", &[Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR], Arms::None, 2.3, rx_confetti_bow).with(rx_hat_stars),
        Reaction::pulled("hat-magic-save", &[Spot::Chest, Spot::Head, Spot::Back], Arms::None, 2.4, rx_nearly_dropped),
        Reaction::pulled("hat-tail-star", &[Spot::Tail, Spot::EarL, Spot::EarR], Arms::None, 2.8, rx_out_of_there),
        // Shared ones.
        recycled::TEETH,
        recycled::BOWS,
        recycled::HIC,
        recycled::WHEW_AFTER,
    ],
};

/// The hat goes up high, the wand out wide, and under them a small bow.
fn rx_hat_tip(m: &Moment) -> Does {
    let t = m.t;
    let up = on(t, 0.0, 2.05, 0.42);
    let bow = on(t, 0.5, 1.65, 0.36);
    let face = Face::default().smile(0.76).grin(0.6 * up).brows(0.5 * up).blink(0.9 * on(t, 0.75, 1.35, 0.14)).ears(0.0, 0.0, 0.5 * up);
    Does::at(m.you, face)
        .nudge(0, vec3(-0.10 * up, 0.27 * up, 0.02 * up))
        .nudge(1, vec3(0.17 * up, -0.15 * up, 0.0))
        .torso(j(-4.0 * up + 17.0 * bow, 0.0, -4.0 * up))
        .gaze(j(9.0 * bow, 0.0, 0.0))
        .tail(wag(t, 0.7 * up))
}

/// The wand on the brim: once, twice. Something comes out.
const ZAPS: [f32; 2] = [0.66, 1.06];
fn zap_hand(m: &Moment) -> (Right, f32) {
    let tap: f32 = ZAPS.iter().map(|&at| on(m.t, at - 0.17, at + 0.17, 0.17)).sum();
    // (The hat is where the hand under its brim has it.)
    let hat = m.palms[0] + hat_rest(m.ctx, &m.root).turn * vec3(0.32, 0.25, 0.055);
    let [aims, taps] = at_the_brim(m.ctx, &m.root, hat + m.root.rot() * vec3(0.13, 0.05, 0.02));
    (aims.to(taps, tap), on(m.t, 0.0, 1.62, 0.44))
}
fn rx_wand_zap(m: &Moment) -> Does {
    let t = m.t;
    let (hand, k) = zap_hand(m);
    let after = on(t, ZAPS[1] + 0.08, 2.4, 0.22);
    let goal = hand_at(m.ctx, 1, Space::Stage, hand.at, hand.fingers, hand.palm, m.root.rot() * vec3(0.62, -0.85, -0.25).lerp(vec3(0.85, 0.42, 0.10), hand.high));
    let hat = m.palms[0] + m.root.rot() * vec3(0.12, 0.12, 0.0);
    let face = Face { squint: 0.35 * k * (1.0 - after), wide: 0.4 * on(t, ZAPS[1] + 0.08, 1.6, 0.14), ..Face::default() }.smile(0.6 + 0.2 * after).grin(0.8 * after).brows(0.6 * after).ears(0.0, 0.0, 0.5 * k.max(after));
    Does { head: 0.8, ..Does::at(m.you.lerp(hat, k * (1.0 - after)), face) }
        .arm(1, k, HOLDS_WAND, Space::Stage, goal)
        .torso(j(3.0 * k - 5.0 * after, -7.0 * k, 0.0))
        .tail(wag(t, 0.8 * after))
}

/// The wand goes round twice in the air, and leaves stars there.
fn rx_wand_twirl(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.0, 1.95, 0.36);
    let a = 2.0 * std::f32::consts::TAU * Ease::InOut.over(t, 0.18, 1.70);
    let face = Face::default().smile(0.76).grin(0.55 * k).brows(0.45 * k).ears(0.0, 0.0, 0.5 * k);
    Does { head: 0.7, ..Does::at(m.you.lerp(m.palms[1] + vec3(0.0, 0.2, 0.0), 0.7 * on(t, 0.1, 1.5, 0.25)), face) }
        .nudge(1, vec3(0.03 + 0.11 * a.sin(), 0.05 + 0.11 * (1.0 - a.cos()) - 0.08, 0.06) * k)
        .torso(j(-2.0 * k, 4.0 * a.sin() * k, 3.0 * a.sin() * k))
        .tail(wag(t, 0.8 * k))
}

/// Its hat: close to the chest with it, half away from you, and a look over it.
fn rx_clutch_peek(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.02, 1.75, 0.34);
    let mut face = Face { squint: 0.25 * k, ..Face::default() }.smile(0.62).ears(0.0, 0.5 * k, 0.2 * k);
    face.brow_up_r = 0.75 * k;
    Does::at(m.you, face)
        .nudge(0, vec3(0.13, 0.10, -0.05) * k)
        .nudge(1, vec3(-0.10, -0.12, 0.03) * k)
        .torso(j(5.0 * k, 20.0 * k, 0.0))
        .gaze(j(4.0 * k, 0.0, -5.0 * k))
        .shrug(8.0 * k)
}

/// A bow as after the last trick of the evening, everything out to the sides.
fn rx_confetti_bow(m: &Moment) -> Does {
    let t = m.t;
    let out = on(t, 0.0, 1.95, 0.36);
    let k = on(t, 0.30, 1.65, 0.36);
    let face = Face::default().smile(0.80).grin(0.60 * out).blink(0.9 * on(t, 0.6, 1.3, 0.15)).ears(0.0, 0.3 * k, 0.3 * out);
    Does { look_k: 1.0 - 0.8 * k, ..Does::at(m.you, face) }
        .nudge(0, vec3(-0.12 * out, 0.05 * out, 0.02 * out))
        .nudge(1, vec3(0.18 * out, -0.10 * out, 0.02 * out))
        .torso(j(27.0 * k, 0.0, 0.0))
        .gaze(j(12.0 * k, 0.0, 0.0))
        .hips(0.0, -0.04 * k, -0.04 * k)
        .tail(wag(t, 0.9 * k))
}

/// Oh, oh: the hat hops in its hand, once, twice, less. It has it.
fn rx_nearly_dropped(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.0, 1.25, 0.16);
    let hop = (t * 9.5).sin().powi(2) * (-t * 1.6).exp();
    let phew = on(t, 1.25, 2.2, 0.25);
    let face = Face { wide: 0.7 * k * (1.0 - phew), ..Face::default() }.smile(0.45 + 0.3 * phew).grin(0.7 * phew).brows(0.8 * k).ears(0.0, 0.0, 0.6 * k);
    Does { head: 0.85, ..Does::at(m.you.lerp(m.palms[0], k), face) }
        .nudge(0, vec3(0.05 * (t * 9.5).sin() * (-t * 1.6).exp(), 0.17 * hop, 0.02) * k)
        .nudge(1, vec3(0.06 * k, 0.06 * k * hop, 0.0))
        .torso(j(-3.0 * k, 0.0, 6.0 * (t * 9.5).sin() * (-t * 1.6).exp()))
        .hips(0.0, -0.03 * k, 0.0)
        .tail(wag(t, 0.8 * phew))
}

/// Did that come out of there? A look into the hat. No. And one at you: you, then.
fn rx_out_of_there(m: &Moment) -> Does {
    let t = m.t;
    let looks = on(t, 0.02, 1.5, 0.36);
    let you = on(t, 1.45, 2.45, 0.25);
    let deeper = on(t, 0.65, 1.35, 0.2);
    let hat = m.palms[0] + m.root.rot() * vec3(0.12, 0.03, 0.0);
    let mut face = Face { squint: 0.4 * you, wide: 0.35 * deeper, ..Face::default() }.smile(0.5 + 0.25 * you).ears(0.0, 0.0, 0.6 * looks);
    face.brow_up_r = 0.7 * you;
    Does { head: 0.95, ..Does::at(m.you.lerp(hat, looks), face) }
        .nudge(0, vec3(0.11, 0.09 + 0.03 * deeper, -0.01) * looks)
        .gaze(j(6.0 * deeper, 0.0, 6.0 * you))
        .torso(j(6.0 * looks + 4.0 * deeper, 0.0, 0.0))
        .tail(wag(t, 0.7 * you))
}

/// Behind the wand's tip while that goes round.
fn rx_wand_stars(m: &Moment, share: f32, f: &mut Frame) {
    if share > 0.05 && m.t > 0.18 {
        stars(m.t - 0.18, Anchor::On(Part::HandR, vec3(-0.06, 0.10, 0.12)), share, f);
    }
}
/// The wand leans in the hand as it does for the animation's own taps, and with the second one there are the stars.
fn rx_zap_wand(m: &Moment, share: f32, f: &mut Frame) {
    let (hand, k) = zap_hand(m);
    let k = smooth(k) * share;
    for w in f.meshes.iter_mut().filter(|w| w.on == Some(Part::HandR) && w.key == 2) {
        let (was, to) = (w.turn, w.turn.slerp(Quat::from_rotation_x(hand.leans.to_radians()), k));
        for x in &mut f.fx {
            if let Fx::Sprite(Sprite { at: Anchor::On(Part::HandR, at), .. }) = x {
                *at = w.pos + to * was.inverse() * (*at - w.pos);
            }
        }
        w.turn = to;
    }
    rx_hat_stars(m, share, f);
}
fn rx_hat_stars(m: &Moment, share: f32, f: &mut Frame) {
    // (Where the wand taps it: with the second one.)
    let since = m.t - ZAPS[1];
    if share > 0.05 && since > 0.0 {
        stars(since, Anchor::On(Part::HandL, vec3(0.06, 0.14, 0.04)), share, f);
    }
}
fn stars(since: f32, at: Anchor, share: f32, f: &mut Frame) {
    if since < 1.3 {
        f.fx.push(Fx::Emit(Emitter {
            now: since,
            at,
            born: Born::Circle(0.08),
            count: 16,
            life: [0.45, 0.90],
            vel: vec3(0.0, 0.68, 0.08),
            burst: [0.16, 0.38],
            drag: 1.6,
            size: [0.022, 0.036, 0.0],
            color: [vec4(2.8, 2.2, 0.60, 0.96 * share), vec4(2.2, 1.4, 0.50, 0.55 * share), vec4(1.2, 0.6, 0.2, 0.0)],
            dot: Dot::Star,
            spin: 110.0,
            seed: 691,
            ..Emitter::default()
        }));
    }
}

