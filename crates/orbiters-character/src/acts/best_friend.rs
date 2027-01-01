//! Has lost its plush shark and looks for it everywhere. It was up on the page all the time, and comes down by itself.
//! Instead of the shark it may be any model a person brings ([`crate::extras::Extras::plush`]).
use super::kit::*;
use super::shark::{ROOT, shark};
use super::recycled;
use crate::thing::{Bend, Dent, Fit, Mesh, MeshProp, turn_of};
use std::f32::consts::TAU;
use std::sync::Arc;

const IDLE: f32 = 15.0;
const INTRO: f32 = 6.8;
const GAIT: Gait = Gait { step: 0.56, arms: 14.0, ..Gait::WALK };
const STEPS: u32 = 4;
const START: f32 = -1.02;
/// It lands on the head; it lands in the arms.
const BOP: f32 = 3.42;
const CATCH: f32 = 3.80;
/// Just before that ([`crate::extras::shows_at`]).
pub(crate) const SHOWS: f32 = BOP - 0.7;

pub const ACT: Act = Act { id: "best-friend", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Friend, still: Still { at: INTRO + 1.0, x: 0.0, low: 0.92, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[Hang::held(Part::UpperChest, 0.9)], temper: Temper::Gentle, reactions: OWN };

fn mark() -> Root {
    Root::at(vec3(-0.008, 0.0, 0.0), -8.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 0.8, 0.0);
    [l.moved(0.02, 0.0, 4.0), r]
}

/// A palm on it: where the skin is and which way that looks, and where the fingers go. In the friend's own space.
#[derive(Clone, Copy)]
struct Spot {
    at: Vec3,
    out: Vec3,
    fingers: Vec3,
}
/// Who is held: the plush shark, or a person's own model, made to fit in its arms.
pub struct Plush {
    /// Each in the same space, the middle at the origin; the second is the fin that waves, about `root`.
    parts: Vec<Arc<Mesh>>,
    fin: Option<Fin>,
    size: f32,
    /// Against the chest, pressed to it, shown to you.
    held: Place,
    near: Place,
    shown: Place,
    /// Across the head.
    lands: Place,
    /// Left and right.
    spots: [Spot; 2],
    /// How it hangs over the arm.
    droop: [Bend; 2],
    /// Its own middle to its lower side when it lies on the head.
    thick: f32,
}
impl std::fmt::Debug for Plush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a plush of {:?}", self.parts)
    }
}
struct Fin {
    part: usize,
    root: Vec3,
    /// Turned about this, from hanging to waving.
    axis: Vec3,
    from: f32,
    to: f32,
    tip: Vec3,
}
/// Nose and back along these.
fn lying(at: Vec3, nose: Vec3, back: Vec3) -> Place {
    let nose = nose.normalize();
    let back = (back - nose * nose.dot(back)).normalize();
    Place { at, turn: turn_of(back.cross(nose), back) }
}
/// From outside toward the axis: the skin there.
fn touch(m: &Mesh, at: Vec3, out: Vec3, else_at: f32) -> (Vec3, Vec3) {
    let out = out.normalize();
    match m.hit(at + out * 3.0, -out) {
        // A palm is broad: it lies on what is there all around, not on one triangle.
        Some((d, n)) => (at + out * (3.0 - d).max(0.0), (n + out * 1.5).normalize()),
        None => (at + out * else_at, out),
    }
}
impl Plush {
    /// Takes some tenths of a second.
    pub fn shark() -> Self {
        let s = shark();
        let z = |t: f32| 0.5 - t;
        let on = |t: f32, out: Vec3, fingers: Vec3| {
            let (at, out) = touch(&s.body, vec3(0.0, 0.0, z(t)), out, 0.1);
            Spot { at, out, fingers }
        };
        let tip = vec3(-0.226, -0.119, z(0.545));
        let spots = [on(0.76, vec3(-0.65, 0.75, 0.0), vec3(-0.45, -1.0, 0.25)), on(0.47, vec3(-0.30, -1.0, 0.0), vec3(-0.85, 0.65, -0.25))];
        let [a, b] = s.fins;
        Self {
            parts: vec![s.body, a, b],
            fin: Some(Fin { part: 2, root: ROOT * vec3(-1.0, 1.0, 1.0), axis: Vec3::X, from: 0.0, to: -1.85, tip }),
            size: 0.67,
            held: lying(vec3(0.032, -0.012, 0.250), vec3(0.50, 0.71, 0.50), vec3(-0.80, 0.55, -0.22)),
            near: lying(vec3(0.026, 0.006, 0.238), vec3(0.48, 0.73, 0.48), vec3(-0.82, 0.52, -0.22)),
            shown: lying(vec3(0.038, -0.010, 0.265), vec3(0.48, 0.68, 0.58), vec3(-0.80, 0.55, -0.24)),
            lands: lying(vec3(0.0, 0.0, 0.0), vec3(0.93, 0.10, 0.35), vec3(-0.1, 1.0, 0.0)),
            spots,
            droop: [Bend { at: vec3(0.0, 0.0, z(0.62)), out: -Vec3::Z, turn: vec3(0.0, 0.62, 0.0), soft: 0.40 }, Bend::default()],
            thick: 0.075,
        }
    }
    /// A person's own model ([`crate::model_file::read`]): any size, origin and direction; what is made of it is [`Fit`]'s. On a
    /// worker.
    pub fn new(model: &Mesh) -> Self {
        let fit = Fit::new(model, 0.54, 0.40);
        let mut m = (*fit.apply(model)).clone();
        // What is white in a file is far too bright in the page's light.
        m.materials.iter_mut().for_each(|s| s.color *= vec4(0.42, 0.42, 0.42, 1.0));
        let m = m.new();
        let h = fit.half;
        // Its back against the chest, a little to the side so that the chin has room, its head leaning to the cheek.
        // What is thin goes past the chin, beside it.
        let thin = smooth((0.11 - h.x) / 0.08);
        let at = vec3(0.022 + 0.045 * thin, -0.030 - 0.10 * (h.y - 0.2).max(0.0), 0.152 + h.z.clamp(0.035, 0.14));
        let lean = 9.0 + 9.0 * thin;
        let on = |y: f32, out: Vec3, fingers: Vec3| {
            let (at, out) = touch(&m, vec3(0.0, y * h.y, 0.0), out, h.x.min(h.z));
            Spot { at, out, fingers }
        };
        Self {
            fin: None,
            size: 1.0,
            held: place(at, -4.0, -4.0, lean),
            near: place(at + vec3(-0.004, 0.018, -0.014), -6.0, -5.0, lean + 3.0),
            shown: place(at + vec3(0.008, 0.0, 0.018), 4.0, -2.0, lean - 5.0),
            lands: place(Vec3::ZERO, 0.0, 80.0, 0.0),
            spots: [on(-0.08, vec3(-0.45, 0.0, 1.0), vec3(1.0, 0.25, 0.2)), on(-0.48, vec3(0.55, -0.1, 1.0), vec3(-1.0, 0.15, 0.2))],
            droop: Default::default(),
            thick: h.z,
            parts: vec![m],
        }
    }
    /// Another number for another model, the same on every start.
    pub fn mark(&self) -> u64 {
        let parts = self.parts.iter().flat_map(|m| {
            let every = (m.positions.len() / 2000).max(1);
            let colors = m.materials.iter().flat_map(|s| s.color.to_array());
            m.positions.iter().step_by(every).flat_map(|p| p.to_array()).chain(colors).chain([m.positions.len() as f32, m.indices.len() as f32])
        });
        crate::extras::mark_of(parts)
    }
    /// How large it is in these arms.
    fn sized(&self, ctx: &Ctx) -> f32 {
        self.size * (0.5 * (ctx.girth() + ctx.reach())).clamp(0.75, 1.3)
    }
    /// One of its places, before this chest.
    fn before(&self, ctx: &Ctx, p: Place) -> Place {
        let r = crate::measure::Body::REFERENCE.chest_front;
        let more = (p.at.z - r) * (self.sized(ctx) / self.size - 1.0);
        p.moved_to(ctx.at_chest(p.at) + Vec3::Z * more)
    }
    /// Here, its fin up by `wave`, pressed in by the hands by `tight`.
    fn put(&self, ctx: &Ctx, s: Place, wave: f32, tight: f32) -> Vec<MeshProp> {
        let size = self.sized(ctx);
        self.parts
            .iter()
            .enumerate()
            .map(|(k, m)| {
                let mut p = MeshProp::new(m, s.at, s.turn).keyed(700 + k as u64);
                p.size = Vec3::splat(size);
                if let Some(f) = self.fin.as_ref().filter(|f| f.part == k) {
                    let q = Quat::from_scaled_axis(f.axis * (f.from + (f.to - f.from) * wave));
                    p.turn = s.turn * q;
                    p.pos = s.at + s.turn * (f.root - q * f.root) * size;
                    return p;
                }
                if self.fin.is_some() && k > 0 {
                    return p;
                }
                p.bends[..2].copy_from_slice(&self.droop);
                for (d, s) in p.dents.iter_mut().zip(&self.spots) {
                    *d = Dent { at: s.at, push: s.out * -(0.010 + 0.022 * tight) / size, reach: 0.075 / size };
                }
                p
            })
            .collect()
    }
    /// The hands that hold it.
    fn arms(&self, ctx: &Ctx, s: Place, tight: f32) -> [Hand; 2] {
        let size = self.sized(ctx);
        let skin = self.put(ctx, s, 0.0, tight).swap_remove(0);
        [0, 1].map(|k| {
            let g = self.spots[k];
            // The palm is as far from its bone.
            let at = skin.shaped(g.at) * size + g.out * 0.020;
            s.grip(ctx, k, Space::Chest, at, g.fingers, -g.out, if k == 0 { vec3(-0.45, -1.0, 0.1) } else { vec3(0.55, -1.0, 0.1) })
        })
    }
    /// The right hand moves the fin; without one it stays where it is.
    fn at_fin(&self, ctx: &Ctx, s: Place, wave: f32) -> Option<Hand> {
        let f = self.fin.as_ref()?;
        let q = Quat::from_scaled_axis(f.axis * (f.from + (f.to - f.from) * wave));
        let tip = s.point((f.root + q * (f.tip - f.root)) * self.sized(ctx));
        // Its tip between the fingertips, the hand from where the arm comes.
        let (fingers, palm) = (vec3(-0.45, 0.45, 0.75).normalize(), vec3(-0.75, 0.20, -0.60).normalize());
        Some(hand_at(ctx, 1, Space::Chest, tip - fingers * 0.050 - palm * 0.018, fingers, palm, vec3(0.85, -0.7, 0.0)))
    }
}
const SOFT: Fingers = Fingers { thumb: 0.05, index: 0.26, middle: 0.28, ring: 0.30, little: 0.32, spread: 0.25 };

fn loves() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.35);
    p = p.torso(j(5.0, 0.0, 0.0));
    p.neck += j(8.0, 3.0, 2.0);
    p.head += j(1.0, 2.0, 9.0);
    p = p.arms(Arm { reach: 13.0, shrug: 9.0, fingers: SOFT, ..Arm::default() });
    p.tail = Tail::hangs(1.0);
    p
}

fn path(t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    Root { pos: vec3(0.12, 0.0, -2.15).lerp(mark().pos, k), ..mark() }
}
/// Falling: off the window's top, on the head, in an arc over the face into the arms. From the moment it lies on the
/// head it goes with the chest.
fn falls(w: &Plush, ctx: &Ctx, held: Place, t: f32) -> (Place, bool) {
    let size = w.sized(ctx) / w.size;
    let head = ctx.body.eyes + 0.115 * ctx.body.head_up / crate::measure::Body::REFERENCE.head_up + w.thick * size;
    let g = 6.5;
    if t < BOP {
        let d = BOP - t;
        let y = head + 0.5 * g * d * d + 0.9 * d;
        let turn = Quat::from_rotation_y(-1.2 * d) * Quat::from_rotation_z(0.9 * d);
        return (Place { at: vec3(0.015, y, 0.02), turn: turn * w.lands.turn }, false);
    }
    let x = (t - BOP) / (CATCH - BOP);
    let start = vec3(0.015, head - (ctx.body.shoulders - ctx.body.shoulders_up), 0.02);
    let at = start.lerp(held.at, x) + vec3(0.0, 0.62 * x * (1.0 - x), 0.42 * x * (1.0 - x));
    (Place { at, turn: w.lands.turn.slerp(held.turn, Ease::InOut.at(x)) }, true)
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let w = &**ctx.ready.plush();
    let [held, near] = [w.held, w.near].map(|p| w.before(ctx, p));
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let gone = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    f.root = gone.root;
    f.feet = gone.feet;
    let hug = |t: f32| window(t, 4.75, 6.5, 0.4);
    let ask = |t: f32| Ease::InOut.over(t, 2.45, 2.8) * (1.0 - Ease::InOut.over(t, BOP - 0.02, BOP + 0.14));
    f.pose = overlap(t, Lag::default(), |t| {
        let mut seek = stand::relaxed();
        seek = seek.torso(j(6.0, 0.0, 0.0));
        seek.arm_l =
            Arm { shrug: 4.0, fwd: 10.0, side: 20.0, elbow: 42.0, forearm: -10.0, fingers: Fingers { spread: 0.4, ..fingers(0.15) }, ..Arm::default() };
        seek.arm_r = seek.arm_l;
        seek.tail = Tail::low_s(0.6);
        // There? Bent over to that side. And there?
        let mut left = seek + stand::shift(0.6);
        left = left.torso(j(10.0, -22.0, -9.0));
        left.neck = j(6.0, -18.0, 0.0);
        left.head = j(8.0, -18.0, -6.0);
        // (Against the trunk that bends over.)
        left.tail = Tail::counter(1.0);
        let mut right = seek + stand::shift(-0.6);
        right = right.torso(j(8.0, 22.0, 9.0));
        right.neck = j(6.0, 18.0, 0.0);
        right.head = j(8.0, 18.0, 6.0);
        right.tail = Tail::counter(-1.0);
        // You have not seen it?
        let mut asks = seek;
        asks = asks.torso(j(-6.0, 0.0, 0.0)).gaze(j(4.0, 0.0, -12.0));
        let a = Arm {
            shrug: 22.0,
            fwd: 18.0,
            side: 26.0,
            elbow: 92.0,
            forearm: -76.0,
            wrist: -26.0,
            fingers: Fingers { spread: 0.6, ..fingers(0.1) },
            ..Arm::default()
        };
        asks = asks.arms(a);
        let mut bop = asks;
        bop.hips.y -= 0.045;
        bop.neck = j(16.0, 0.0, 0.0);
        bop.head = j(12.0, 0.0, 0.0);
        bop.tail = Tail::puffed() * 0.8;
        let catch = Arm {
            shrug: 14.0,
            fwd: 44.0,
            side: 22.0,
            elbow: 74.0,
            forearm: -30.0,
            wrist: -10.0,
            fingers: Fingers { spread: 0.5, ..fingers(0.1) },
            ..Arm::default()
        };
        let mut got = loves();
        got.hips.y -= 0.05;
        got = got.torso(j(5.0, 0.0, 0.0)).gaze(j(8.0, 0.0, -6.0));
        bop = bop.arms(catch);
        let mut p = track(
            t,
            &[
                (0.45, stand::relaxed(), Ease::Hold),
                (1.15, seek, Ease::InOut),
                (1.6, left, Ease::InOut),
                (1.85, left, Ease::Hold),
                (2.25, right, Ease::InOut),
                (2.42, right, Ease::Hold),
                (2.8, asks, Ease::InOut),
                (BOP, asks, Ease::Hold),
                (BOP + 0.13, bop, Ease::InOut),
                (CATCH - 0.05, bop, Ease::InOut),
                (CATCH + 0.12, got, Ease::InOut),
                (4.35, got, Ease::Hold),
                (4.8, loves(), Ease::InOut),
            ],
        );
        p += walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        p = squeeze(p, hug(t), ((t - 4.9) * 0.75 * TAU).sin());
        p
    });
    let close = held.to(near, hug(t));
    let (s, on) = if t < CATCH { falls(w, ctx, held, t) } else { (close, true) };
    let [l, r] = w.arms(ctx, close, hug(t));
    let k = Ease::InOut.over(t, CATCH - 0.16, CATCH + 0.04);
    f.hands = [l.held(k), r.held(k)];
    f.hand_space = [Space::Chest; 2];
    let y = you(ctx);
    let floor = |x: f32| vec3(x, 0.15, 1.6);
    let up = ctx.fit(Space::Stage, vec3(-0.05, 1.45, 0.35));
    f.look = Look {
        at: track(
            t,
            &[
                (1.15, y, Ease::Hold),
                (1.3, floor(-1.6), Ease::InOut),
                (1.85, floor(-1.6), Ease::Hold),
                (2.0, floor(1.6), Ease::InOut),
                (2.42, floor(1.6), Ease::Hold),
                (2.56, y, Ease::InOut),
                (BOP + 0.12, y, Ease::Hold),
                (BOP + 0.3, up, Ease::InOut),
                (4.4, up, Ease::Hold),
                (4.55, y, Ease::InOut),
            ],
        ),
        eyes: 1.0,
        head: 0.35 * (1.0 - window(t, 1.1, 2.6, 0.2)) * (1.0 - window(t, BOP, 4.5, 0.1)) * (1.0 - hug(t)),
        body: 0.0,
        ..Look::default()
    };
    let glad = Ease::InOut.over(t, 4.0, 4.25);
    let sorry = 1.0 - smooth((t - BOP) / 0.08);
    f.face = Face {
        sad: 0.8 * sorry * smooth((t - 0.8) / 0.5),
        wide: 0.8 * window(t, CATCH, 4.6, 0.1),
        pupils: 0.8 * glad,
        jaw: 0.4 * window(t, CATCH + 0.12, 4.6, 0.12),
        frown: 0.35 * ask(t),
        ..Face::default()
    }
    .ears(0.0, 0.5 * sorry * smooth((t - 1.0) / 0.5) + 0.5 * window(t, BOP, CATCH, 0.05), 0.4 * window(t, CATCH + 0.1, 5.0, 0.2))
    .smile(0.8 * glad)
    .grin(0.7 * window(t, 4.0, 4.9, 0.15))
    .brows(0.6 * ask(t))
    .blink(window(t, BOP, BOP + 0.24, 0.05).max(hug(t)).max(blink_at(t, 2.0)));
    if t >= BOP - 0.6 {
        // It gives way where it lands, on the head and in the arms.
        let squash = 0.16 * bump(t, BOP, 0.10) + 0.12 * bump(t, CATCH, 0.14);
        f.meshes = w.put(ctx, s, 0.0, hug(t));
        for m in &mut f.meshes {
            m.size *= vec3(1.0 + 0.5 * squash, 1.0 - squash, 1.0 + 0.3 * squash);
            m.on = on.then_some(Part::UpperChest);
        }
    }
    if f.meshes.is_empty() {
        f.meshes = w.put(ctx, s, 0.0, 0.0).into_iter().map(|m| MeshProp { opacity: 0.0, ..m }).collect();
    }
    f.skin.opacity = smooth(t / 0.4);
    hearts(ctx, &mut f, t, 4.9, 1.0);
    f
}
/// Up at once at `at`, gone after about three times `long`.
fn bump(t: f32, at: f32, long: f32) -> f32 {
    let x = (t - at) / long;
    if x <= 0.0 { 0.0 } else { (x * std::f32::consts::E * (-x).exp()).max(0.0) }
}
/// Eyes shut, cheek on it, turning from side to side.
fn squeeze(p: Pose, k: f32, turn: f32) -> Pose {
    let mut p = p.torso(j(3.0, 8.0 * turn, 3.0 * turn) * k);
    p.pelvis.yaw += 4.0 * turn * k;
    p.neck += j(4.0, 0.0, 2.0) * k;
    p.head += j(2.0, -6.0, 8.0) * k;
    p.arm_l.shrug += 7.0 * k;
    p.arm_r.shrug += 7.0 * k;
    p
}
fn hearts(ctx: &Ctx, f: &mut Frame, t: f32, at: f32, k: f32) {
    let c = vec4(0.95, 0.20, 0.30, 0.0);
    f.fx.push(Fx::Emit(Emitter {
        now: t,
        start: at,
        secs: 0.9,
        count: 3,
        at: Anchor::On(Part::Head, ctx.fit(Space::Head, vec3(0.06, 0.16, 0.05))),
        born: Born::Sphere(0.05),
        life: [1.1, 1.5],
        vel: vec3(0.03, 0.17, 0.0),
        sway: 0.03,
        size: [0.02, 0.045, 0.035],
        vary: 0.3,
        color: [c + Vec4::W * 0.8 * k, c + Vec4::W * 0.6 * k, c],
        add: 0.3,
        dot: Dot::Heart,
        seed: 3,
        ..Emitter::default()
    }));
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let w = &**ctx.ready.plush();
    let [held, near, shown] = [w.held, w.near, w.shown].map(|p| w.before(ctx, p));
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    let wave_on = |t: f32| Ease::InOut.over(t, 2.6, 3.2) * (1.0 - Ease::InOut.over(t, 5.6, 6.3));
    let hug = |t: f32| window(t, 9.2, 12.4, 0.6);
    let fin = window(t, 3.0, 5.7, 0.35) * (0.72 + 0.28 * ((t - 3.2) * 1.5 * TAU).sin());
    f.pose = overlap(t, Lag::default(), |t| {
        // Always a little from side to side, as one does with something small in the arms.
        let r = wave(t, IDLE, 4, 0.0);
        let mut p = loves();
        p = p.torso(j(0.0, 4.0 * r, 1.0 * r));
        p.pelvis.yaw += 2.5 * r;
        p = squeeze(p, hug(t), wave(t, IDLE, 9, 0.0));
        let k = wave_on(t);
        p = p.gaze(j(4.0, 0.0, -13.0) * k);
        // It waves along with the fin, and holds its friend too.
        p.tail = p.tail.mix(Tail::wraps(1.0), hug(t)) + Tail { side: -7.0 * r, ..Tail::default() } + Tail::lash((t - 3.2) * 1.5, 40.0 * k);
        p
    });
    drift(&mut f.pose, t, IDLE, 83, 0.8);
    // Shown to you while it waves.
    let k = wave_on(t);
    let mut s = held.to(near, hug(t)).to(shown, k);
    let waves = w.fin.is_some();
    if !waves {
        // Nothing on it to wave with: it hops up and nods.
        s.turn = Quat::from_rotation_z(0.16 * k * ((t - 3.2) * 1.5 * TAU).sin()) * s.turn;
    }
    let [l, r] = w.arms(ctx, s, hug(t));
    f.hands = [l, w.at_fin(ctx, s, fin).map_or(r, |h| r.mix(h, k))];
    f.hand_space = [Space::Chest; 2];
    let k = if waves { k } else { 0.0 };
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(Fingers { thumb: 0.4, index: 0.5, middle: 0.6, ring: 0.6, little: 0.6, spread: 0.0 }, k);
    f.face = Face { pupils: 0.5, ..Face::default() }.smile(0.8).grin(0.7 * k).brows(0.4 * k).blink(hug(t)).blink(blinks(t, IDLE, 5, 7)).ears(
        0.0,
        0.15 * hug(t),
        0.0,
    );
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.0);
    let y = you(ctx);
    let it = ctx.fit(Space::Stage, vec3(-0.1, 1.45, 0.4));
    let at = turns(t, IDLE, &[(0.0, y), (2.5, it), (3.4, y), (6.6, page(ctx)), (8.4, y), (13.0, it), (13.9, y)]);
    f.look.head = 0.35 * (1.0 - hug(t));
    toward_pointer(ctx, &mut f, at, 0.0);
    f.meshes = w.put(ctx, s, fin, hug(t)).into_iter().map(|m| m.worn(Part::UpperChest)).collect();
    hearts(ctx, &mut f, t, 9.9, 0.8);
    f
}

// Touched.
use crate::touch::Spot as On;
const OWN: &[Reaction] = &[
    Reaction::click("asks-its-friend", &[], Arms::Busy, 3.0, asks_it),
    Reaction::click("hides-behind-its-friend", &[], Arms::Busy, 2.9, hides),
    Reaction::click("its-friend-nips-you", &[], Arms::Busy, 2.3, nips),
    Reaction::click("hugs-it-tighter", &[On::Chest, On::Back, On::ShoulderL, On::ShoulderR, On::Head], Arms::None, 2.7, hugs).with(loves_it),
    Reaction::pulled("holds-on-to-it", &[], Arms::None, 2.6, holds_on),
    Reaction::pulled("sees-if-it-is-all-right", &[], Arms::Busy, 3.0, checks),
    Reaction::pulled("rocks-it", &[], Arms::None, 3.0, rocks).with(loves_it),
    // Shared ones.
    recycled::WISHES,
    recycled::PEEKS,
    recycled::STRAIGHTER,
    recycled::AT_ITS_FEET,
    recycled::SNUGGLES_AFTER,
];
fn it(m: &Moment) -> Vec3 {
    (m.palms[0] + m.palms[1]) * 0.5 + vec3(0.0, 0.16, 0.0)
}
fn both(d: Does, by: Vec3) -> Does {
    d.nudge(0, by).nudge(1, by)
}
/// Its ear at the plush: what do you say? Then it passes that on.
fn asks_it(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.75, 0.35);
    let hears = window(t, 0.3, 1.6, 0.22);
    let nods = window(t, 1.75, 2.6, 0.2) * (0.5 - 0.5 * ((t - 1.75) * 2.4 * TAU).cos());
    let y = 1.0 - smooth((t - 1.55) / 0.2);
    let face = Face { squint: 0.3 * hears, brow_up_l: 0.5 * hears, ..Face::default() }.smile(0.35 + 0.45 * (1.0 - y)).ears(0.0, 0.0, 0.6 * hears).blink(blink_at(t, 1.62));
    let d = Does { head: 0.35 + 0.3 * (1.0 - y), ..Does::at(m.you.lerp(it(m), 0.7 * y), face) };
    both(d, vec3(0.0, 0.115, 0.01) * up).gaze(j(6.0 * hears + 9.0 * nods, -5.0 * hears, 13.0 * hears)).shrug(5.0 * up)
}
fn hides(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.4);
    let peeps = window(t, 0.95, 2.1, 0.22);
    let face = Face { wide: 0.45 * peeps, ..Face::default() }.blink(0.85 * window(t, 0.25, 1.0, 0.16)).smile(0.6 * peeps).ears(0.0, 0.6 * up * (1.0 - peeps), 0.4 * peeps);
    let d = Does { head: 0.5, ..Does::at(m.you, face) };
    both(d, vec3(-0.03 * m.side, 0.20, 0.035) * up).gaze(j(9.0 * up, 0.0, m.side * (4.0 * up + 9.0 * peeps))).torso(j(4.0 * up, 0.0, m.side * 4.0 * peeps)).shrug(8.0 * up).hips(0.0, -0.015 * up, 0.0)
}
/// Twice, with a sound one can nearly hear.
fn nips(m: &Moment) -> Does {
    let t = m.t;
    let out = window(t, 0.35, 0.72, 0.17) + 0.8 * window(t, 0.86, 1.2, 0.16);
    let k = window(t, 0.0, 1.7, 0.3);
    let face = Face { jaw: 0.35 * out, squint: 0.35 * k, ..Face::default() }.smile(0.5).grin(0.8 * k).brows(0.35 * k).ears(0.0, 0.0, 0.5 * k);
    // It leans into each bite, a little askew.
    let by = |s: f32| vec3(0.03 * m.side * out, 0.075 * k + 0.02 * s * m.side * out, 0.03 * k + 0.12 * out);
    Does::at(m.you, face).nudge(0, by(-1.0)).nudge(1, by(1.0)).torso(j(-3.0 * k + 8.0 * out, 0.0, 0.0)).gaze(j(2.0 * k, 0.0, m.side * 6.0 * k)).tail(wag(t, 0.7 * k))
}
fn hugs(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.2, 0.4);
    let sways = (t * 0.9 * TAU).sin() * k;
    let face = Face::default().blink(window(t, 0.25, 2.0, 0.2)).smile(0.9).ears(0.0, 0.35 * k, 0.0);
    both(Does::at(m.you, face), vec3(0.0, 0.03, -0.02) * k).torso(j(4.0 * k, 5.0 * sways, 3.0 * sways)).gaze(j(7.0 * k, 0.0, 9.0 * k)).shrug(8.0 * k).tail(wag(t, 0.5 * k))
}
fn loves_it(m: &Moment, w: f32, f: &mut Frame) {
    hearts(m.ctx, f, m.t, 0.7, w);
}
/// Nobody takes that away.
fn holds_on(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.6, 0.25);
    let phew = window(t, 1.55, 2.4, 0.22);
    let face = Face { wide: 0.7 * k, sad: 0.45 * k, pucker: 0.5 * phew, ..Face::default() }.brows(0.6 * k).ears(0.3 * k, 0.4 * k, 0.0).blink(0.9 * window(t, 1.6, 2.05, 0.14)).smile(0.6 * phew);
    let d = Does { head: 0.6, ..Does::at(m.you, face) };
    both(d, vec3(-0.03 * m.side, 0.035, -0.02) * k).torso(j(7.0 * k, -m.side * 16.0 * k, 0.0)).gaze(j(3.0 * k, m.side * 9.0 * k, 0.0)).shrug(9.0 * k - 4.0 * phew).hips(0.0, -0.018 * k, 0.0)
}
fn checks(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.95, 0.36);
    let sees = 1.0 - smooth((t - 1.75) / 0.2);
    let turns = (t * 1.1 * TAU).sin() * window(t, 0.45, 1.6, 0.25);
    let face = Face { sad: 0.4 * k, wide: 0.25 * k, ..Face::default() }.brows(0.5 * k).smile(0.8 * (1.0 - sees)).blink(blink_at(t, 1.78));
    let mut d = Does { head: 0.55, ..Does::at(m.you.lerp(it(m), sees), face) };
    d = d.nudge(0, vec3(0.0, 0.03 + 0.028 * turns, 0.045) * k).nudge(1, vec3(0.0, 0.03 - 0.028 * turns, 0.045) * k);
    d.gaze(j(9.0 * k, 0.0, 7.0 * turns)).torso(j(3.0 * k, 0.0, 0.0))
}
fn rocks(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.5, 0.42);
    let to = ((t - 0.1) * 0.85 * TAU).sin() * k;
    let face = Face { pucker: 0.35 * window(t, 0.7, 1.5, 0.2), ..Face::default() }.blink(0.95 * window(t, 0.4, 2.1, 0.25)).smile(0.6).ears(0.0, 0.3 * k, 0.0);
    both(Does { head: 0.4, ..Does::at(m.you, face) }, vec3(0.05 * to, 0.03 * k + 0.02 * to * to, 0.0)).hips(0.030 * to, 0.0, 0.0).torso(j(3.0 * k, 0.0, 5.0 * to)).gaze(j(8.0 * k, 0.0, 6.0 * k - 3.0 * to)).shrug(4.0 * k)
}
