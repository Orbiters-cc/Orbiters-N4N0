//! In from the rain, soaked to the skin. Looks at itself, and does what a dog would do. Somebody throws it a towel: it
//! catches one end, and the rest swings on round its neck.
use super::cloth::{Cloth, Limb, Threads, sheet};
use crate::cloth::{Film, Hold, Hung, Sheet};
use super::kit::*;
use super::recycled;
use crate::thing::{Material, Mesh, MeshProp, Picture};
use std::f32::consts::TAU;
use std::sync::{Arc, LazyLock};

const IDLE: f32 = 15.0;
const INTRO: f32 = 8.0;
const GAIT: Gait = Gait { step: 0.27, lean: 14.0, low: 0.07, lift: 0.10, arms: 0.0, ..Gait::RUN };
const STEPS: u32 = 7;
const START: f32 = -0.66;
/// The shake begins and ends; the towel comes in, is caught, its other end is caught too, it lies.
const SHAKE: f32 = 3.0;
const DONE: f32 = 4.35;
const THROWN: f32 = 4.85;
const TOWEL: f32 = 5.55;
const OTHER: f32 = TOWEL + 0.92;
const LIES: f32 = TOWEL + 1.50;

pub const ACT: Act = Act { id: "rainy-day", intro_len: INTRO, idle_len: IDLE, echo: 0.6, crossfade: 0.8, brings: Brings::Towel, still: Still { at: INTRO + 1.0, x: 0.0, low: 0.95, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Easy, reactions: OWN };

fn mark() -> Root {
    Root::at(vec3(0.0, 0.0, 0.0), 12.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.2, 10.0);
    [l.moved(0.03, 0.0, 0.0), r]
}

/// The towel's way over the shoulders, in the upper chest's axes, `s` along it from the nape (0) to the end on the
/// right (+) or on the left (-): where it is, and which way is out.
fn drape(s: f32) -> (Vec3, Vec3) {
    let side = s.signum();
    let k = [
        (0.0, vec3(0.0, 0.150, -0.105), vec3(0.0, 0.5, -0.9)),
        (0.075, vec3(0.072, 0.158, -0.072), vec3(0.15, 0.9, -0.4)),
        (0.150, vec3(0.100, 0.148, 0.002), vec3(0.2, 1.0, 0.1)),
        (0.225, vec3(0.100, 0.104, 0.092), vec3(0.15, 0.6, 0.8)),
        (0.320, vec3(0.095, 0.012, 0.156), vec3(0.1, 0.25, 1.0)),
        (0.440, vec3(0.092, -0.108, 0.178), vec3(0.05, 0.05, 1.0)),
        (0.700, vec3(0.094, -0.368, 0.168), vec3(0.05, 0.0, 1.0)),
    ];
    let a = s.abs();
    let i = k.windows(2).position(|w| a <= w[1].0).unwrap_or(k.len() - 2);
    let x = span(a, k[i].0, k[i + 1].0);
    let m = vec3(side, 1.0, 1.0);
    (k[i].1.lerp(k[i + 1].1, x) * m, (k[i].2.lerp(k[i + 1].2, x) * m).normalize())
}
const SHEET: Sheet = Sheet::TOWEL;
const CLOTH: Threads = Threads { rows: SHEET.rows, across: SHEET.across, long: SHEET.long, wide: SHEET.wide };
/// The rows in the hands, and how far from the middle those are.
const HELD: usize = 2;
const GRIP: f32 = CLOTH.long * (0.5 - HELD as f32 / 35.0);
/// `drape`, by the length of a cloth that lies there: what is `s` of it from the nape.
fn lying(s: f32) -> (Vec3, Vec3) {
    const D: f32 = 0.004;
    static WAY: LazyLock<Vec<f32>> = LazyLock::new(|| {
        let at = |i: usize| {
            let (p, out) = drape(i as f32 * D);
            p + out * 0.030
        };
        let mut v = vec![0.0];
        for i in 1..190 {
            v.push(v[i - 1] + at(i).distance(at(i - 1)));
        }
        v
    });
    let i = WAY.partition_point(|w| *w < s.abs()).clamp(1, WAY.len() - 1);
    let k = span(s.abs(), WAY[i - 1], WAY[i]);
    // Without the corners between its points.
    let s = ((i - 1) as f32 + k) * D * s.signum();
    let [(a, x), (b, y), (c, z)] = [-0.035, 0.0, 0.035].map(|d| drape(s + d));
    ((a + b * 2.0 + c) * 0.25, (x + y * 2.0 + z).normalize_or(Vec3::Y))
}
/// Lying round the neck, `slid` pulled toward the right by so much: gathered at the neck and in the fists.
fn laid(slid: f32) -> Vec<Vec3> {
    let mut v = Vec::with_capacity(CLOTH.rows * CLOTH.across);
    (0..CLOTH.rows).for_each(|r| v.extend(laid_row(slid, r)));
    v
}
fn laid_row(slid: f32, r: usize) -> [Vec3; CLOTH.across] {
    {
        let own = (r as f32 / (CLOTH.rows - 1) as f32 - 0.5) * CLOTH.long;
        let s = own + slid;
        let (at, out) = lying(s);
        let along = (lying(s + 0.014).0 - lying(s - 0.014).0).normalize_or(Vec3::Y);
        let out = (out - along * along.dot(out)).normalize_or(Vec3::Z);
        let side = along.cross(out);
        let near = |x: f32, w: f32| (-(x / w) * (x / w)).exp();
        let narrow = 0.94 - 0.44 * near(own.abs() - GRIP, 0.055) - 0.34 * near(s, 0.13) - 0.12 * near(s.abs() - 0.24, 0.10);
        let fold = CLOTH.wide * 0.34 * (1.0 - narrow * narrow).max(0.0).sqrt();
        std::array::from_fn(|k| {
            let x = k as f32 / (CLOTH.across - 1) as f32 - 0.5;
            // Folds that wander a little along it, and an outer edge that hangs lower than the inner.
            let wave = (x * TAU * 1.5 + 2.2 * s + 0.6).cos();
            at + side * x * CLOTH.wide * narrow + out * (0.020 + fold * (0.5 + 0.5 * wave) - 0.006 * (2.0 * x).powi(2) * narrow)
        })
    }
}
/// The towel: what it is made of, and the way it comes from `THROWN` to `LIES`, sixty pictures a second, in the upper chest's
/// axes.
pub struct Towel {
    film: Arc<Film>,
    /// Lying there: what stands for it until it is hung ([`crate::cloth`]).
    lies: Arc<Mesh>,
}
impl std::fmt::Debug for Towel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a towel's flight of {} pictures", self.film.pictures.len())
    }
}
impl Towel {
    /// Takes about a tenth of a second.
    pub(crate) fn new() -> Self {
        let stuff = Material { picture: terry(), color: vec4(0.36, 0.375, 0.36, 1.0), rough: 1.0, plush: 0.8, ..Material::default() };
        let lies = laid(0.0);
        Self { lies: sheet(&CLOTH, &lies, SHEET.thick, &stuff), film: Arc::new(Film { pictures: film(), rate: 60.0, lies }) }
    }
    fn at(&self, t: f32) -> Vec<Vec3> {
        let film = &self.film.pictures;
        let x = ((t - THROWN) * 60.0).clamp(0.0, film.len() as f32 - 1.0);
        let (i, k) = (x as usize, x.fract());
        let (a, b) = (&film[i], &film[(i + 1).min(film.len() - 1)]);
        a.iter().zip(b).map(|(a, b)| a.lerp(*b, k)).collect()
    }
}
fn film() -> Vec<Vec<Vec3>> {
    let w = CLOTH;
    let laid = laid(0.0);
    let last = w.rows - 1 - HELD;
    let ends = |p: &[Vec3], r: usize| p[w.at(r, w.across - 1)] - p[w.at(r, 0)];
    let body = [
        Limb(vec3(-0.095, -0.02, 0.018), vec3(0.095, -0.02, 0.018), 0.152),
        Limb(vec3(-0.080, -0.13, 0.022), vec3(0.080, -0.13, 0.022), 0.168),
        Limb(vec3(-0.060, -0.33, 0.025), vec3(0.060, -0.33, 0.025), 0.152),
        Limb(vec3(-0.150, 0.098, -0.020), vec3(0.150, 0.098, -0.020), 0.076),
        Limb(vec3(-0.075, 0.095, 0.030), vec3(0.075, 0.095, 0.030), 0.090),
        Limb(vec3(0.0, 0.10, -0.035), vec3(0.0, 0.30, 0.0), 0.085),
        Limb(vec3(0.0, 0.35, 0.0), vec3(0.0, 0.44, 0.0), 0.175),
    ];
    // In the air: loosely folded, one end first, the other above it. It opens as it falls.
    let flight = |from: Vec3| {
        let (away, bend, up) = (vec3(-0.10, 0.95, -0.22).normalize(), vec3(0.62, 0.10, -0.72).normalize(), vec3(-0.72, 0.12, -0.60).normalize());
        let mut at = from;
        let mut now = vec![];
        for r in 0..w.rows {
            for k in 0..w.across {
                now.push(at + up * (k as f32 / (w.across - 1) as f32 - 0.5) * w.wide);
            }
            let a = 1.52 * (r as f32 * 0.44 + 0.9).sin();
            at += (away * a.cos() + bend * a.sin()).normalize() * w.long / (w.rows - 1) as f32;
        }
        let mid = now.iter().sum::<Vec3>() / now.len() as f32;
        Cloth::new(w, now, move |p| {
            let q = p - mid;
            // Slower at its far end, so that it opens; and it turns over.
            vec3(0.42, 0.10, 0.10) + q * 1.4 + vec3(1.2, 1.6, -1.1).cross(q) + vec3(0.0, 0.0, 0.4) * (q.y * 15.0).sin()
        })
    };
    let steps = |a: f32, b: f32| ((b - a) / Cloth::STEP).round() as usize;
    let fly = |c: &mut Cloth, keep: &mut Vec<Vec<Vec3>>| {
        for i in 0..steps(THROWN, TOWEL) {
            if i % 2 == 0 {
                keep.push(c.now.clone());
            }
            // Air under it: it floats more than it falls, and flutters.
            let now = i as f32 * Cloth::STEP;
            c.step(&[], 3.6, |r, _| vec3(3.0 * (now * 9.0 + r as f32 * 0.33).sin(), 0.0, 7.0 * (now * 11.0 - r as f32 * 0.40).sin()));
        }
    };
    // Thrown so that its end is where the hand will be.
    let meet = vec3(-0.262, 0.355, 0.215);
    let mut c = flight(Vec3::ZERO);
    fly(&mut c, &mut vec![]);
    let from = meet - w.row(&c.now, HELD);
    let mut c = flight(from);
    let mut pictures = vec![];
    fly(&mut c, &mut pictures);

    let left = |t: f32| {
        let end = w.row(&laid, HELD);
        track(
            t - TOWEL,
            &[
                (0.0, meet, Ease::Hold),
                (0.16, meet + vec3(0.0, -0.050, 0.0), Ease::Out),
                (0.44, vec3(-0.290, 0.330, 0.090), Ease::InOut),
                (0.64, vec3(-0.180, 0.200, 0.205), Ease::InOut),
                (0.96, end + vec3(0.0, 0.035, 0.012), Ease::InOut),
                (1.12, end + vec3(0.0, 0.03, 0.01), Ease::Hold),
                (1.30, end, Ease::InOut),
            ],
        )
    };
    // Where the free end swings: on behind the neck and over the other shoulder.
    let swing = |t: f32| {
        track(
            t - TOWEL,
            &[
                (0.22, vec3(-0.46, 0.02, -0.04), Ease::Hold),
                (0.36, vec3(-0.20, 0.12, -0.27), Ease::Linear),
                (0.48, vec3(0.16, 0.34, -0.28), Ease::Linear),
                (0.60, vec3(0.33, 0.36, -0.06), Ease::Linear),
                (0.72, vec3(0.30, 0.20, 0.19), Ease::Linear),
                (0.92, vec3(0.13, -0.10, 0.26), Ease::Linear),
            ],
        )
    };
    let (mut side_l, mut side_r, mut from_r) = (ends(&c.now, HELD), Vec3::X, Vec3::ZERO);
    let (first_l, end_l, end_r) = (side_l, ends(&laid, HELD), ends(&laid, last));
    for i in 0..steps(TOWEL, LIES) {
        let t = TOWEL + i as f32 * Cloth::STEP;
        if i % 2 == 0 {
            pictures.push(c.now.clone());
        }
        // The fist gathers it.
        let turn = Ease::InOut.over(t, TOWEL + 0.2, TOWEL + 0.8);
        side_l = first_l.lerp(end_l, turn).normalize_or(Vec3::Y) * (CLOTH.wide - 0.065 * smooth((t - TOWEL) / 0.12));
        c.held = vec![(HELD, left(t), side_l)];
        if t >= OTHER {
            if from_r == Vec3::ZERO {
                from_r = w.row(&c.now, last);
                side_r = ends(&c.now, last);
            }
            let k = Ease::InOut.over(t, OTHER, TOWEL + 1.30);
            c.held.push((last, from_r.lerp(w.row(&laid, last), k), side_r.lerp(end_r, k)));
        }
        let guide = smooth((t - TOWEL - 0.20) / 0.12) - smooth((t - OTHER + 0.1) / 0.1);
        let to = swing(t);
        let calm = smooth((t - TOWEL - 0.60) / 0.3);
        c.step(&body, 1.2 + 5.0 * calm, |r, p| {
            let end = smooth((r as f32 - 22.0) / 11.0);
            (to - p) * 130.0 * end * guide
        });
    }
    pictures.push(c.now.clone());
    pictures
}
/// All of it: how it comes, how it lies.
fn towel_at(ctx: &Ctx, t: f32, slid: f32) -> Vec<Vec3> {
    let k = Ease::InOut.over(t, LIES - 0.42, LIES);
    if k >= 1.0 {
        return laid(slid);
    }
    let mut p = ctx.ready.towel().at(t);
    if k > 0.0 {
        p.iter_mut().zip(laid(slid)).for_each(|(a, b)| *a = a.lerp(b, k));
    }
    p
}
/// It was measured on one pair of shoulders: how much larger it is on these, and where.
fn shoulders(ctx: &Ctx) -> (Vec3, Vec3) {
    let (b, r) = (&ctx.body, &crate::measure::Body::REFERENCE);
    let k = (b.shoulder_half / r.shoulder_half).clamp(0.6, 1.8);
    // As deep as the chest is, for its ends lie on that.
    let size = vec3(k, k, (b.chest_front / r.chest_front).clamp(0.6 * k, 1.4 * k));
    (size, vec3(0.0, b.shoulders_up - r.shoulders_up * k, b.shoulders_ahead - r.shoulders_ahead * k))
}
/// It is there from now on: along its film as far as `led`, and in each hand as firmly as that.
fn hung(ctx: &Ctx, f: &mut Frame, at: f32, led: f32, firm: [f32; 2]) {
    let (grow, from) = shoulders(ctx);
    let towel = ctx.ready.towel();
    let p = MeshProp::new(&towel.lies, from, Quat::IDENTITY).keyed(71).worn(Part::UpperChest);
    f.meshes.push(MeshProp { size: grow, opacity: firm[0].max(firm[1]), ..p });
    // As much longer as the way round these shoulders is.
    let size = (grow.x * 0.35 + grow.y * 0.35 + grow.z * 0.3).max(0.5);
    let holds = [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let row = if k == 0 { HELD as f32 } else { (CLOTH.rows - 1 - HELD) as f32 };
        // Through the fist from the thumb down, before the palm.
        Some(Hold { on: [Part::HandL, Part::HandR][k], at: vec3(-s * 0.020, -0.012, 0.0), along: vec3(0.0, 0.0, -s), side: vec3(0.0, -1.0, 0.0), row, narrow: 0.5, firm: firm[k] })
    });
    f.cloth = Some(Hung { key: 71, sheet: SHEET, size, holds, film: towel.film.clone(), at, led, on: Part::UpperChest, grow, from });
}
/// Loops of cotton, and a green band before each end.
fn terry() -> Option<Arc<Picture>> {
    let (w, h) = (96u32, 512u32);
    let mut b = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = y as f32 / h as f32;
            let end = v.min(1.0 - v);
            let mut n = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263));
            n = (n ^ n >> 13).wrapping_mul(1_274_126_177);
            let grain = ((n ^ n >> 16) & 255) as f32 / 255.0 - 0.5;
            let band = (0.085..0.135).contains(&end) || (0.148..0.158).contains(&end);
            // The bands are woven flat: ribs, no loops.
            let c =
                if band { vec3(38.0, 150.0, 102.0) * (1.0 + 0.10 * (y as f32 * TAU / 4.0).sin()) } else { vec3(236.0, 236.0, 228.0) * (0.95 + 0.10 * grain) };
            let hem = if end < 0.012 { 0.90 } else { 1.0 };
            b.extend([(c.x * hem) as u8, (c.y * hem) as u8, (c.z * hem) as u8, 255]);
        }
    }
    Picture::new(w, h, b)
}
/// A fist round each end of what lies there.
fn grips(ctx: &Ctx, row: impl Fn(usize) -> Vec3) -> [Hand; 2] {
    let (size, from) = shoulders(ctx);
    [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let at = row(if k == 0 { HELD } else { CLOTH.rows - 1 - HELD }) * size + from;
        hand_at(ctx, k, Space::Chest, at + vec3(s * 0.012, 0.0, 0.020), vec3(-s * 0.95, 0.22, 0.12), vec3(-s * 0.12, 0.05, -1.0), vec3(s * 0.55, -0.95, -0.1))
    })
}
const FIST: Fingers = Fingers { thumb: 0.62, index: 0.80, middle: 0.84, ring: 0.86, little: 0.88, spread: -0.2 };

fn fresh() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.5);
    p = p.torso(j(-3.0, -2.0, 0.0));
    p.neck += j(2.0, -3.0, 0.0);
    p.head += j(-2.0, -4.0, -5.0);
    p = p.arms(Arm { shrug: 2.0, reach: 4.0, fingers: FIST, ..Arm::default() });
    p.tail = Tail::low_s(-0.9);
    p
}
/// The wave that goes through it from the nose to the tail: `at` seconds into it, all of it `len` long.
fn shaking(p: Pose, at: f32, len: f32, k: f32) -> Pose {
    let w = |late: f32| {
        let x = at - late;
        window(x, 0.0, len - 0.28, 0.12) * (x * 4.8 * TAU).sin() * k
    };
    let (head, chest, hips, tail) = (w(0.0), w(0.09), w(0.18), w(0.28));
    let mut p = p;
    p.neck += j(0.0, 14.0 * head, 9.0 * head);
    p.head += j(4.0 * k * window(at, 0.0, len, 0.1), 21.0 * head, 14.0 * head);
    p.upper_chest += j(0.0, 9.5 * chest, 3.0 * chest);
    p.chest += j(0.0, 8.5 * chest, 3.0 * chest);
    p.spine += j(0.0, 6.0 * hips, 0.0);
    p.pelvis += j(0.0, 10.0 * hips, 2.0 * hips);
    // On through it, wider and later toward the tip: that is where the water flies off.
    p.tail.side += 8.0 * tail;
    for (i, part) in p.tail.parts.iter_mut().enumerate() {
        part[1] += (2.0 + 0.7 * i as f32) * w(0.29 + 0.028 * i as f32);
    }
    p.arm_l.fwd += 8.0 * chest;
    p.arm_r.fwd -= 8.0 * chest;
    p
}

fn path(t: f32) -> Root {
    let k = travel(t, START, walk_end(START, STEPS, &GAIT), 0.05, 0.35);
    Root { pos: vec3(0.30, 0.0, -2.0).lerp(mark().pos, k), ..mark() }
}
/// Water that falls off it. `k` how much there is.
fn drips(f: &mut Frame, now: f32, k: f32) {
    let c = vec4(0.55, 0.75, 0.90, 0.0);
    f.fx.push(Fx::Emit(Emitter {
        now: now + 10.0,
        period: 20.0,
        count: 420,
        at: Anchor::On(Part::Hips, Vec3::ZERO),
        born: Born::Body,
        life: [0.35, 0.6],
        pull: vec3(0.0, -4.5, 0.0),
        size: [0.008, 0.010, 0.007],
        vary: 0.4,
        color: [c + Vec4::W * 0.8 * k, c + Vec4::W * 0.8 * k, c],
        add: 0.35,
        dot: Dot::Soft,
        stretch: 0.02,
        floor: true,
        seed: 21,
        ..Emitter::default()
    }));
}
fn spray(f: &mut Frame, now: f32, start: f32, secs: f32, count: u32, k: f32, on: Part, at: Vec3) {
    let c = vec4(0.62, 0.80, 0.95, 0.0);
    f.fx.push(Fx::Emit(Emitter {
        now,
        start,
        secs,
        count,
        at: Anchor::On(on, at),
        born: Born::Sphere(0.10),
        life: [0.3, 0.6],
        burst: [0.7 * k, 1.9 * k],
        random: 0.3,
        vel: vec3(0.0, 0.35, 0.3),
        pull: vec3(0.0, -4.0, 0.0),
        size: [0.012, 0.014, 0.006],
        vary: 0.6,
        color: [c + Vec4::W * 0.9, c + Vec4::W * 0.8, c],
        add: 0.4,
        dot: Dot::Soft,
        stretch: 0.035,
        seed: 5 + on as u32,
        ..Emitter::default()
    }));
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    let shake = |t: f32| window(t, SHAKE, DONE, 0.12);
    f.pose = overlap(t, Lag::default(), |t| {
        // Head in, arms over it, for all the good it does.
        let mut run = stand::relaxed();
        run = run.torso(j(10.0, 0.0, 0.0)).gaze(j(6.0, 0.0, 0.0));
        let over = Arm {
            shrug: 22.0,
            fwd: 118.0,
            side: 40.0,
            twist: 30.0,
            elbow: 104.0,
            wrist: 14.0,
            fingers: Fingers { spread: 0.0, ..fingers(0.15) },
            ..Arm::default()
        };
        run = run.arms(over);
        run.arm_r = Arm { fwd: 132.0, elbow: 92.0, ..over };
        run.arm_l = Arm { fwd: 114.0, side: 46.0, elbow: 96.0, ..over };
        // Out of the rain with it as well.
        run.tail = Tail::tucked(-0.6);
        // Stands there, arms held away from itself, and drips.
        let mut wet = stand::relaxed();
        wet.hips.y -= 0.02;
        wet = wet.torso(j(8.0, 0.0, 0.0));
        wet.neck = j(12.0, 0.0, 0.0);
        wet.head = j(16.0, 0.0, 0.0);
        let hang = Arm {
            shrug: 13.0,
            fwd: 8.0,
            side: 30.0,
            elbow: 30.0,
            forearm: 40.0,
            wrist: 34.0,
            fingers: Fingers { spread: 0.5, ..fingers(0.25) },
            ..Arm::default()
        };
        wet = wet.arms(hang);
        // Heavy with water.
        wet.tail = Tail::tucked(-0.7).brisk(-1.0);
        // One hand is flicked dry. As if.
        let mut up = wet;
        up = up.torso(j(-4.0, 0.0, 0.0));
        up.neck = j(4.0, 0.0, 0.0);
        up.head = j(2.0, 0.0, 6.0);
        let mut load = wet;
        load.hips = vec3(0.0, -0.11, -0.02);
        load.pelvis = j(10.0, 0.0, 0.0);
        load = load.torso(j(20.0, 0.0, 0.0));
        load.neck = j(2.0, 0.0, 0.0);
        load.head = j(-6.0, 0.0, 0.0);
        load = load.arms(Arm { shrug: 6.0, fwd: 6.0, side: 34.0, elbow: 26.0, fingers: Fingers { spread: 0.6, ..fingers(0.1) }, ..Arm::default() });
        load.tail = Tail::hangs(-0.5);
        // Dry, tall, and not sure where front is.
        let mut dizzy = stand::relaxed();
        dizzy.hips.y += 0.012;
        dizzy = dizzy.torso(j(-6.0, 0.0, 5.0)).gaze(j(-2.0, 0.0, 12.0));
        dizzy = dizzy.arms(Arm { side: 24.0, fwd: 4.0, elbow: 24.0, fingers: Fingers { spread: 0.5, ..fingers(0.15) }, ..Arm::default() });
        dizzy.tail = Tail::low_s(-0.8);
        let mut sway = dizzy;
        sway = sway.torso(j(2.0, 0.0, -10.0)).gaze(j(2.0, 0.0, -22.0));
        // Something comes from over there. A hand goes up, has it, and takes it round; the head makes room.
        let mut sees = stand::relaxed() + stand::shift(-0.3);
        sees = sees.torso(j(-3.0, -9.0, 0.0)).gaze(j(-17.0, -13.0, 0.0));
        sees = sees.arms(Arm { shrug: 4.0, side: 20.0, fwd: 10.0, elbow: 34.0, fingers: Fingers { spread: 0.5, ..fingers(0.12) }, ..Arm::default() });
        sees.arm_l.shrug = 12.0;
        sees.tail = Tail::hangs(-0.6).tip(34.0, 0.0);
        let mut got = sees + stand::shift(0.5);
        got = got.torso(j(-1.0, 8.0, 3.0)).gaze(j(2.0, 6.0, 0.0));
        let mut under = got;
        under.hips.y -= 0.025;
        under = under.torso(j(7.0, 4.0, 0.0)).gaze(j(9.0, 18.0, 4.0));
        under.arm_r = Arm { shrug: 8.0, side: 22.0, fwd: 30.0, elbow: 70.0, fingers: Fingers { spread: 0.4, ..fingers(0.15) }, ..Arm::default() };
        let mut p = track(
            t,
            &[
                (1.10, run, Ease::Hold),
                (1.72, wet, Ease::InOut),
                (2.15, wet, Ease::Hold),
                (2.42, up, Ease::InOut),
                (2.62, up, Ease::Hold),
                (SHAKE - 0.02, load, Ease::InOut),
                (DONE - 0.18, load, Ease::Hold),
                (DONE + 0.14, dizzy, Ease::InOut),
                (DONE + 0.52, sway, Ease::InOut),
                (TOWEL - 0.18, sees, Ease::InOut),
                (TOWEL + 0.04, got, Ease::InOut),
                (TOWEL + 0.18, got, Ease::Hold),
                (TOWEL + 0.46, under, Ease::InOut),
                (TOWEL + 0.74, under, Ease::Hold),
                (TOWEL + 1.28, fresh(), Ease::InOut),
            ],
        );
        p += walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        // The flick, from the wrist, twice.
        let fl = window(t, 2.18, 2.72, 0.14);
        p.arm_r = p.arm_r.mix(
            Arm {
                shrug: 8.0,
                fwd: 34.0,
                side: 34.0,
                elbow: 82.0,
                forearm: 20.0,
                wrist: 30.0 - 62.0 * (0.5 - 0.5 * ((t - 2.2) * 4.6 * TAU).cos()),
                fingers: Fingers { spread: 0.3, ..fingers(0.12) },
                ..Arm::default()
            },
            fl,
        );
        shaking(p, t - SHAKE, DONE - SHAKE, 1.0)
    });
    // Both hands are where the cloth is: where it will be when they get there, then with it.
    let pull = 0.055 * window(t, LIES, INTRO - 0.1, 0.25) * ((t - LIES) * 1.7 * TAU).sin();
    let at = |t: f32| {
        let points = towel_at(ctx, t, pull);
        grips(ctx, |r| CLOTH.row(&points, r))
    };
    let [l, r] = [at(t.max(TOWEL))[0], at(t.max(OTHER))[1]];
    let mut up = l;
    // The open hand is behind the cloth, which comes to lie in its palm; the fist then has it in its middle.
    let palm = vec3(-0.45, -0.25, 0.85);
    let open = hand_at(
        ctx,
        0,
        Space::Chest,
        l.pos - palm.normalize() * 0.040 * (1.0 - smooth((t - TOWEL - 0.04) / 0.16)),
        vec3(-0.25, 0.90, 0.35),
        palm,
        vec3(-0.6, -0.9, 0.0),
    );
    let k = Ease::InOut.over(t, TOWEL + 0.22, TOWEL + 0.86);
    let (from, to) = ((open.fingers, open.palm), (up.fingers, up.palm));
    up = open.mix(up, k);
    // (With its thumb up half way: the other way round no forearm turns.)
    let half = (vec3(0.45, 0.80, 0.35), vec3(0.80, -0.30, -0.10));
    (up.fingers, up.palm) = turned_over(turned_over(from, half, k), turned_over(half, to, k), k);
    let (kl, kr) = (Ease::InOut.over(t, TOWEL - 0.36, TOWEL - 0.02), Ease::InOut.over(t, OTHER - 0.30, OTHER - 0.02));
    f.hands = [up.held(kl), r.held(kr)];
    f.hand_space = [Space::Chest; 2];
    let reach = Fingers { spread: 0.6, ..fingers(0.10) };
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(reach, kl).mix(FIST, smooth((t - TOWEL + 0.05) / 0.12));
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(reach, kr).mix(FIST, smooth((t - OTHER + 0.10) / 0.12));
    let wet = 1.0 - Ease::InOut.over(t, SHAKE + 0.25, DONE - 0.1);
    f.skin.gloss = 0.85 * wet;
    let y = you(ctx);
    let me = f.root.point(ctx.fit(Space::Root, vec3(0.0, 0.7, 0.5)));
    let one_hand = f.root.point(ctx.fit(Space::Root, vec3(0.35, 1.25, 0.4)));
    let (over, end) = (f.root.point(vec3(-0.45, ctx.body.eyes + 0.58, 0.6)), f.root.point(ctx.fit(Space::Root, vec3(0.35, 1.25, 0.45))));
    let caught = f.root.point(ctx.fit(Space::Root, vec3(-0.45, 1.6, 0.5)));
    f.look = Look {
        at: track(
            t,
            &[
                (1.4, y, Ease::Hold),
                (1.6, me, Ease::InOut),
                (2.15, me, Ease::Hold),
                (2.3, one_hand, Ease::InOut),
                (2.62, one_hand, Ease::Hold),
                (2.74, y, Ease::InOut),
                (THROWN - 0.06, y, Ease::Hold),
                (THROWN + 0.10, over, Ease::InOut),
                (TOWEL - 0.05, over, Ease::Hold),
                (TOWEL + 0.15, caught, Ease::InOut),
                (TOWEL + 0.35, caught, Ease::Hold),
                (OTHER - 0.25, end, Ease::InOut),
                (OTHER + 0.08, end, Ease::Hold),
                (OTHER + 0.30, y, Ease::InOut),
            ],
        ),
        eyes: 1.0,
        head: track(
            t,
            &[
                (1.35, 0.5, Ease::Hold),
                (1.6, 0.0, Ease::InOut),
                (2.62, 0.0, Ease::Hold),
                (2.85, 0.5, Ease::InOut),
                (SHAKE, 0.4, Ease::InOut),
                (SHAKE + 0.2, 0.0, Ease::InOut),
                (OTHER, 0.0, Ease::Hold),
                (OTHER + 0.5, 0.5, Ease::InOut),
            ],
        ),
        body: 0.0,
        ..Look::default()
    };
    let sorry = window(t, 0.0, SHAKE, 0.2);
    let s = shake(t);
    let glad = Ease::InOut.over(t, OTHER, OTHER + 0.4);
    f.face = Face {
        sad: 0.6 * sorry,
        frown: 0.5 * window(t, 1.5, SHAKE, 0.2),
        jaw: 0.35 * s + 0.3 * window(t, THROWN + 0.12, TOWEL + 0.1, 0.10),
        wide: 0.6 * window(t, THROWN + 0.05, TOWEL + 0.15, 0.10) + 0.35 * window(t, DONE + 0.15, DONE + 0.8, 0.1),
        tongue_out: 0.35 * s,
        ..Face::default()
    }
    .ears(0.0, 0.75 * sorry, 0.5 * window(t, DONE, TOWEL + 0.2, 0.15))
    .smile(0.7 * glad)
    .grin(0.55 * glad * (1.0 - smooth((t - INTRO + 0.5) / 0.4)))
    .brows(-0.3 * window(t, 1.5, SHAKE, 0.2))
    .blink(s)
    .blink(0.5 * window(t, 0.0, 1.5, 0.2))
    .blink(blink_at(t, 2.05).max(blink_at(t, DONE + 0.45)).max(blink_at(t, DONE + 0.7)).max(blink_at(t, OTHER + 0.12)));
    let show = smooth(t / 0.4);
    f.skin.opacity = show;
    drips(&mut f, t, wet * show);
    // Rain follows it in for the first moments.
    let rain = 1.0 - smooth((t - 0.9) / 0.5);
    if rain > 0.0 {
        let c = vec4(0.45, 0.62, 0.78, 0.0);
        f.fx.push(Fx::Emit(Emitter {
            now: t,
            start: -0.6,
            secs: 1.9,
            count: 90,
            at: Anchor::On(Part::Root, vec3(0.0, 2.3 * ctx.tall(), 0.0)),
            born: Born::Box(vec3(0.6, 0.1, 0.5)),
            life: [0.35, 0.5],
            vel: vec3(0.0, -4.6, 0.0),
            size: [0.010, 0.010, 0.010],
            color: [c + Vec4::W * 0.35 * rain, c + Vec4::W * 0.35 * rain, c],
            add: 0.6,
            dot: Dot::Streak,
            stretch: 0.045,
            seed: 31,
            ..Emitter::default()
        }));
    }
    spray(&mut f, t, SHAKE + 0.06, 0.8, 70, 1.0, Part::Head, vec3(0.0, 0.06, 0.0));
    spray(&mut f, t, SHAKE + 0.18, 0.8, 60, 0.9, Part::Chest, Vec3::ZERO);
    spray(&mut f, t, SHAKE + 0.32, 0.8, 50, 0.8, Part::Hips, Vec3::ZERO);
    spray(&mut f, t, 2.28, 0.3, 14, 0.5, Part::HandR, Vec3::ZERO);
    // What ran off it, and dries.
    let pool = Ease::Out.over(t, 1.2, 3.2) * (1.0 - smooth((t - 4.4) / 2.2));
    f.fx.push(Fx::Ground(Decal {
        at: mark().pos + vec3(0.0, 0.002, 0.03),
        radius: 0.52 * (0.5 + 0.5 * Ease::Out.over(t, 1.0, 3.0)),
        color: vec4(0.060, 0.105, 0.135, 0.9 * pool),
        add: 0.35,
        mark: Mark::Glow,
        seed: 2.0,
        ..Decal::default()
    }));
    f.fx.push(Fx::Ground(Decal {
        at: mark().pos + vec3(0.05, 0.003, 0.08),
        radius: 0.10 + 0.22 * (t * 1.6).fract(),
        color: vec4(0.4, 0.6, 0.7, 0.28 * pool * (1.0 - (t * 1.6).fract())),
        mark: Mark::Ripple,
        ..Decal::default()
    }));
    if t >= THROWN {
        // Once it is round the neck it is on its own.
        let led = 1.0 - smooth((t - OTHER + 0.1) / (LIES - OTHER));
        hung(ctx, &mut f, t - THROWN, led, [smooth((t - TOWEL) / 0.2), smooth((t - OTHER) / 0.2)]);
    }
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    // Rubs its neck dry with the towel; later a sneeze that has been coming for a while.
    const SNEEZE: f32 = 10.6;
    let rub = |t: f32| window(t, 3.0, 6.0, 0.4);
    let coming = |t: f32| Ease::InOut.over(t, 9.3, SNEEZE - 0.08) * (1.0 - Ease::In.over(t, SNEEZE - 0.08, SNEEZE + 0.03));
    let achoo = |t: f32| Ease::In.over(t, SNEEZE - 0.08, SNEEZE + 0.05) * (1.0 - Ease::InOut.over(t, SNEEZE + 0.12, SNEEZE + 0.8));
    let saw = |t: f32| ((t - 3.2) * 1.45 * TAU).sin() * rub(t);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = fresh() + stand::shift(0.12 * wave(t, IDLE, 2, 0.1));
        let (r, s) = (rub(t), saw(t));
        p = p.torso(j(5.0 * r, -7.0 * s, 0.0)).gaze(j(7.0 * r, 6.0 * s, 5.0 * s));
        p.arm_l.shrug += 5.0 * r + 5.0 * s;
        p.arm_r.shrug += 5.0 * r - 5.0 * s;
        let (c, a) = (coming(t), achoo(t));
        p = p.torso(j(-9.0 * c + 20.0 * a, 0.0, 0.0)).gaze(j(-15.0 * c + 17.0 * a, 0.0, 0.0));
        p.arm_l.shrug += 12.0 * c + 6.0 * a;
        p.arm_r.shrug += 12.0 * c + 6.0 * a;
        p.hips.y -= 0.03 * a;
        // Ears and head once more after it.
        p = shaking(p, t - SNEEZE - 0.75, 0.75, 0.42);
        // Against the towel; stiff with the sneeze that comes; and that goes out at its tip.
        p.tail += Tail { side: -9.0 * s, ..Tail::default() }.tip(0.0, -24.0 * saw(t - 0.12)) + Tail::puffed() * (0.55 * c) + Tail::whip(t - SNEEZE, 44.0);
        p
    });
    drift(&mut f.pose, t, IDLE, 47, 0.8);
    let slid = 0.075 * saw(t);
    f.hands = grips(ctx, |r| laid_row(slid, r).iter().sum::<Vec3>() / CLOTH.across as f32);
    f.hand_space = [Space::Chest; 2];
    let (r, c, a) = (rub(t), coming(t), achoo(t));
    f.face = Face { jaw: 0.35 * c + 0.45 * a, nose_snarl: 0.4 * c, ..Face::default() }
        .smile(0.6 * (1.0 - c) * (1.0 - a))
        .brows(0.6 * c)
        .blink(0.75 * r)
        .blink(0.6 * c)
        .blink(a)
        .blink(window(t, SNEEZE + 0.8, SNEEZE + 1.4, 0.1))
        .blink(blinks(t, IDLE, 4, 57))
        .ears(0.35 * a, 0.0, 0.2 * c);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.0);
    let y = you(ctx);
    let at = glances(t, IDLE, &[(0.0, y), (6.6, page(ctx)), (8.4, y), (9.4, vec3(0.4, ctx.body.eyes + 1.2, 4.0)), (SNEEZE + 0.9, y)]);
    f.look.head = 0.5 * (1.0 - r) * (1.0 - c) * (1.0 - a);
    toward_pointer(ctx, &mut f, at, 0.0);
    hung(ctx, &mut f, INTRO, 0.0, [1.0; 2]);
    spray(&mut f, t, SNEEZE + 0.8, 0.4, 14, 0.6, Part::Head, vec3(0.0, 0.06, 0.0));
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("shakes-the-water-off", &[], Arms::None, 2.3, shakes).with(sprays),
    Reaction::click("hides-in-its-towel", &[], Arms::Busy, 2.9, hides),
    Reaction::click("dries-its-neck", &[Spot::Back, Spot::ShoulderL, Spot::ShoulderR, Spot::Head, Spot::Chest, Spot::HandL, Spot::HandR], Arms::Busy, 2.6, dries),
    Reaction::click("a-drop-on-its-nose", &[], Arms::None, 2.8, drop_on).with(a_drop),
    Reaction::pulled("tugs-its-towel-tight", &[], Arms::Busy, 2.5, tightens),
    Reaction::pulled("shakes-the-water-off", &[], Arms::None, 2.3, shakes).with(sprays),
    Reaction::pulled("shivers", &[], Arms::Busy, 2.7, shivers),
    // Shared ones.
    recycled::QUICK_TOES,
    recycled::SNUGGLES,
    recycled::ACHOO,
    recycled::PEEKS,
    recycled::THE_SPOT,
];
fn both(d: Does, by: Vec3) -> Does {
    d.nudge(0, vec3(-by.x, by.y, by.z)).nudge(1, by)
}
fn shakes(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.2, 1.3, 0.2);
    let after = window(t, 1.35, 2.1, 0.2);
    let face = Face { wide: 0.35 * after, ..Face::default() }.blink(window(t, 0.12, 1.3, 0.12)).smile(0.8 * after).ears(0.5 * k, 0.0, 0.6 * after);
    let mut d = Does::at(m.you, face);
    d.add = shaking(Pose::default(), t - 0.22, 1.15, 0.62);
    (d.add.arm_l.fwd, d.add.arm_r.fwd) = (0.0, 0.0);
    d.shrug(5.0 * k).hips(0.0, -0.014 * k, 0.0)
}
fn sprays(m: &Moment, w: f32, f: &mut Frame) {
    let n = f.fx.len();
    spray(f, m.t, 0.35, 0.75, 34, 0.75, Part::Head, vec3(0.0, 0.08, 0.0));
    spray(f, m.t, 0.45, 0.70, 22, 0.6, Part::Chest, Vec3::ZERO);
    f.fx[n..].iter_mut().for_each(|x| x.fade(w));
}
fn hides(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.4);
    let peeps = window(t, 1.0, 2.1, 0.2);
    let face = Face { squint: 0.4 * up * (1.0 - peeps), wide: 0.4 * peeps, ..Face::default() }.blink(0.9 * window(t, 0.3, 1.05, 0.16)).smile(0.7).ears(0.0, 0.7 * up * (1.0 - peeps), 0.4 * peeps);
    both(Does { head: 0.6, ..Does::at(m.you, face) }, vec3(-0.015, 0.085, 0.03) * up).gaze(j(10.0 * up - 4.0 * peeps, 0.0, m.side * 7.0 * peeps)).shrug(10.0 * up).torso(j(4.0 * up, 0.0, 0.0)).hips(0.0, -0.012 * up, 0.0)
}
fn dries(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.05, 0.35);
    let to = ((t - 0.1) * 1.6 * TAU).sin() * window(t, 0.2, 1.95, 0.3);
    let face = Face { tongue_out: 0.2 * k, ..Face::default() }.blink(0.9 * window(t, 0.25, 1.8, 0.2)).smile(0.8).ears(0.0, 0.4 * k, 0.0);
    Does { head: 0.5, ..Does::at(m.you, face) }
        .nudge(0, vec3(-0.012, 0.045 * to, 0.0))
        .nudge(1, vec3(0.012, -0.045 * to, 0.0))
        .torso(j(5.0 * k, -5.0 * to, 0.0))
        .gaze(j(8.0 * k, 4.0 * to, 6.0 * to))
        .shrug(4.0 * k)
}
/// One more came down.
fn drop_on(m: &Moment) -> Does {
    let t = m.t;
    let up = 1.0 - smooth((t - 0.62) / 0.12);
    let hit = window(t, 0.66, 1.15, 0.08);
    let cross = window(t, 0.95, 1.7, 0.18);
    let shakes = (t * 4.6 * TAU).sin() * window(t, 1.65, 2.25, 0.15);
    let above = own(m, vec3(0.0, m.ctx.body.height + 0.7, 0.8));
    let face = Face { nose_snarl: 0.6 * hit, wide: 0.3 * cross, ..Face::default() }.blink(hit).brows(0.4 * up).smile(0.65 * smooth((t - 2.1) / 0.25)).ears(0.4 * hit, 0.0, 0.3 * up);
    Does { head: 0.6, cross: 0.8 * cross, ..Does::at(m.you.lerp(above, up * smooth(t / 0.2)), face) }.gaze(j(-4.0 * up + 6.0 * hit, 12.0 * shakes, 5.0 * shakes)).torso(j(-2.0 * up + 3.0 * hit, 0.0, 0.0)).shrug(6.0 * hit)
}
fn a_drop(m: &Moment, w: f32, f: &mut Frame) {
    let nose = m.ctx.nose();
    let c = vec4(0.62, 0.80, 0.95, 0.0);
    let x = m.t / 0.66;
    if x < 1.0 {
        let y = 0.75 * (1.0 - x * x);
        f.fx.push(Fx::Sprite(Sprite { at: Anchor::On(Part::Head, nose + vec3(0.0, y, 0.0)), size: 0.026, color: c + Vec4::W * 0.95 * w, add: 0.4, ..Sprite::default() }));
    }
    f.fx.push(
        Fx::Emit(Emitter {
            now: m.t - 0.66,
            at: Anchor::On(Part::Head, nose),
            born: Born::Point,
            count: 9,
            life: [0.25, 0.45],
            vel: vec3(0.0, 0.5, 0.25),
            burst: [0.15, 0.4],
            pull: vec3(0.0, -3.6, 0.0),
            size: [0.012, 0.012, 0.006],
            color: [c + Vec4::W * 0.95, c + Vec4::W * 0.8, c],
            add: 0.4,
            dot: Dot::Soft,
            stretch: 0.03,
            seed: 41,
            ..Emitter::default()
        })
        .faded(w),
    );
}
/// Down with both ends, chin up: ready.
fn tightens(m: &Moment) -> Does {
    let t = m.t;
    let pull = track(t, &[(0.1, 0.0, Ease::Hold), (0.45, -0.5, Ease::InOut), (0.68, 1.0, Ease::InOut), (0.95, 0.75, Ease::InOut), (1.7, 0.75, Ease::Hold), (2.1, 0.0, Ease::InOut)]);
    let k = window(t, 0.5, 1.9, 0.2);
    let face = Face { squint: 0.4 * k, brow_down_l: 0.4 * k, brow_down_r: 0.4 * k, breath: 0.8 * k, ..Face::default() }.smile(0.35 * k).grin(0.4 * k).ears(0.0, 0.0, 0.5 * k);
    both(Does::at(m.you, face), vec3(0.006, -0.055, 0.03) * pull).torso(j(-5.0 * k, 0.0, 0.0)).gaze(j(-5.0 * k, 0.0, m.side * 4.0 * k)).shrug(-4.0 * pull)
}
fn shivers(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.75, 0.3);
    let brr = (t * 9.0 * TAU).sin() * window(t, 0.25, 1.5, 0.25);
    let face = Face { squint: 0.4 * k, sad: 0.35 * k, jaw: 0.07 + 0.06 * brr, ..Face::default() }.blink(0.5 * k).grin(0.5 * k).smile(0.7 * smooth((t - 1.7) / 0.3)).ears(0.0, 0.8 * k, 0.0);
    both(Does::at(m.you, face), vec3(-0.018, 0.035, -0.005) * k).torso(j(8.0 * k, 1.1 * brr, 0.0)).gaze(j(2.0 * k, 1.4 * brr, 0.0)).shrug(13.0 * k + 0.8 * brr).hips(0.0, -0.022 * k, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_towel_stays_whole_and_ends_where_it_lies() {
        let f = film();
        let step = CLOTH.long / (CLOTH.rows - 1) as f32;
        for (i, p) in f.iter().enumerate() {
            let long = (1..CLOTH.rows).map(|r| CLOTH.row(p, r).distance(CLOTH.row(p, r - 1)) / step).fold(0.0, f32::max);
            assert!(long.is_finite() && long < 1.35, "torn at {}: {long}", THROWN + i as f32 / 60.0);
        }
        let (end, lies) = (&f[f.len() - 1], laid(0.0));
        let far = end.iter().zip(&lies).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        assert!(far < 0.12, "{far} from where it is laid");
    }
}
