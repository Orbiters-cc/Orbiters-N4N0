//! What is in the bag, and the bag: loaves with their cuts and the flour on them, a bottle, a glass and what is in it, cheese.
use crate::acts::common::*;
use crate::acts::kit::*;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

const CRUST: Vec3 = vec3(0.255, 0.078, 0.013);
const GOLD: Vec3 = vec3(0.50, 0.205, 0.045);
const CRUMB: Vec3 = vec3(0.90, 0.76, 0.52);
const FLOUR: Vec3 = vec3(0.92, 0.86, 0.74);

/// Half of a loaf, and how thick it is.
pub const HALF: f32 = 0.335;
const THICK: f32 = 0.036;
/// Where the bitten one ends.
pub const BITTEN: f32 = 0.262;

/// Smooth noise over a surface, about -1 to 1.
fn rough(a: f32, y: f32, seed: f32) -> f32 {
    ((a * 3.0 + y * 31.0 + seed).sin() + (a * 5.0 - y * 47.0 + 1.7 * seed).sin() + (a * 2.0 + y * 83.0 - seed).sin()) / 3.0
}
/// Rows round the y axis: where a point is and its color, for how far along and round.
fn turned(rows: usize, round: usize, stuff: Material, at: impl Fn(f32, f32) -> (Vec3, Vec3)) -> Arc<Mesh> {
    let mut m = rows_of(rows, round, at);
    m.materials.push(stuff);
    m.new()
}
fn rows_of(rows: usize, round: usize, at: impl Fn(f32, f32) -> (Vec3, Vec3)) -> Mesh {
    let mut m = Mesh::default();
    for k in 0..=rows {
        for i in 0..=round {
            let (p, c) = at(k as f32 / rows as f32, (i % round) as f32 / round as f32 * TAU);
            m.positions.push(p);
            m.colors.push(c.extend(1.0));
        }
    }
    let w = round as u32 + 1;
    for k in 0..rows as u32 {
        for i in 0..round as u32 {
            let a = k * w + i;
            m.indices.extend([a, a + 1, a + w, a + 1, a + w + 1, a + w]);
        }
    }
    m
}

/// A baguette standing on its end: five long cuts that opened in the oven, their lips dark, flour round them.
fn loaf(bitten: bool, seed: f32) -> Arc<Mesh> {
    let stuff = Material { rough: 0.72, ..Material::default() };
    turned(if bitten { 150 } else { 144 }, 44, stuff, move |v, a| {
        // The last rows of the bitten one go in to its middle.
        let (y, inside) = if bitten { (-HALF + (HALF + BITTEN) * (v / 0.95).min(1.0), ((v - 0.95) / 0.05).max(0.0)) } else { (-HALF + 2.0 * HALF * v, 0.0) };
        let u = (y / HALF).abs();
        let end = (1.0 - u.powi(5)).max(0.0).powf(0.62) * (1.0 - 0.12 * u);
        let mut r = THICK * end * (1.0 + 0.03 * rough(a, y, seed));
        // Flatter where it lay.
        let back = a.cos().min(0.0);
        r *= 1.0 + 0.16 * back;
        let mut c = CRUST.lerp(GOLD, (0.42 + 0.30 * rough(a, 0.6 * y, seed + 2.0) - 0.35 * u.powi(3) + 0.25 * back).clamp(0.0, 1.0));
        let across = if a > PI { a - TAU } else { a };
        let mut flour: f32 = 0.0;
        for i in 0..5 {
            let mid = (i as f32 - 2.0) * 0.118;
            // Along the loaf, a little to the side.
            let (dy, dx) = (y - mid, across * 0.034 - 0.004);
            let (s, k) = 0.52_f32.sin_cos();
            let (l, q) = ((dy * k + dx * s) / 0.056, (dx * k - dy * s) / 0.0115);
            let d = (l * l + q * q).sqrt();
            if d < 1.0 {
                let deep = 1.0 - d * d;
                // Torn crumb, lighter in its middle; along one lip the crust stands up.
                r += THICK * (0.10 * deep - 0.10 * (1.0 - (2.0 * d - 1.0).abs()));
                c = GOLD.lerp(CRUMB, (0.30 + 0.75 * deep + 0.12 * rough(a * 3.0, y * 2.0, seed)).min(0.95));
            } else if d < 1.55 {
                let lip = 1.0 - ((d - 1.0) / 0.55);
                let up = smooth(q / 0.7) * lip;
                r += THICK * 0.17 * up * (1.0 - l * l).max(0.0);
                c = c.lerp(CRUST * 0.30, 0.9 * up);
                flour = flour.max(0.55 * (1.0 - up) * lip * (0.5 + 0.5 * rough(a * 2.0, y * 1.5, seed + 5.0)));
            }
        }
        flour = flour.max(0.62 * smooth((rough(a * 0.7, y * 0.5, seed + 9.0) - 0.10) / 0.6) * smooth(0.6 + 0.4 * rough(a * 9.0, y * 5.0, seed)) * a.cos().max(0.0));
        c = c.lerp(FLOUR, flour);
        let bend = 0.022 * (y / HALF) * (y / HALF);
        let mut p = vec3(a.sin() * r + bend, y, a.cos() * r);
        if bitten && v > 0.93 {
            // Two bites and the torn edge between them.
            let teeth = 0.010 * (a * 7.0).cos() + 0.012 * (a * 2.0 + 0.6).cos();
            let x = 1.0 - inside;
            p = vec3(a.sin() * r * x + bend, y + teeth * x - 0.022 * inside * (1.0 + 0.4 * (a * 3.0).sin() * x), a.cos() * r * x);
            if inside > 0.0 {
                c = CRUMB * (0.92 + 0.10 * rough(a * 4.0, inside * 0.2, seed)) * (0.86 + 0.14 * x);
            }
        }
        (p, c)
    })
}

/// Brown paper: four soft corners, its rim rolled and crumpled.
fn paper() -> Arc<Mesh> {
    let brown = vec3(0.40, 0.245, 0.120);
    const ROWS: [(f32, f32, f32); 10] = [(-0.170, 0.93, 0.95), (-0.163, 1.0, 1.0), (-0.09, 1.03, 0.95), (0.00, 0.98, 1.03), (0.06, 1.02, 0.96), (0.100, 1.05, 1.0), (0.122, 1.10, 1.06), (0.134, 1.07, 1.14), (0.124, 1.02, 0.8), (0.02, 0.86, 0.42)];
    let n = (ROWS.len() - 1) as f32;
    turned(ROWS.len() - 1, 64, Material { rough: 0.95, ..Material::default() }, move |v, a| {
        let k = (v * n).round() as usize;
        let (y, w, c) = ROWS[k];
        let (s, c2) = a.sin_cos();
        const P: f32 = 5.0;
        let sq = (s.abs().powf(P) + c2.abs().powf(P)).powf(-1.0 / P);
        let creases = 0.0040 * ((a * 7.0 + k as f32 * 2.1).sin() + (a * 13.0 - k as f32 * 1.3).sin());
        let rim = if (5..9).contains(&k) { 0.007 * (a * 5.0 + 1.0).sin() } else { 0.0 };
        (vec3(s * sq * (0.112 * w + creases), y + rim, c2 * sq * (0.076 * w + creases)), brown * c)
    })
}

/// Dark green glass, a wine red foil, a cream label with a vine leaf and nobody's name.
pub const BOTTLE: f32 = 0.335;
const BODY: f32 = 0.043;
fn bottle() -> Arc<Mesh> {
    let glass = vec3(0.012, 0.045, 0.018);
    let foil = vec3(0.24, 0.010, 0.030);
    let cream = vec3(0.80, 0.73, 0.56);
    let ink = vec3(0.16, 0.025, 0.035);
    const SHAPE: [(f32, f32); 15] = [(0.0, 0.70), (0.004, 0.95), (0.012, 1.0), (0.05, 1.0), (0.198, 1.0), (0.212, 0.96), (0.226, 0.82), (0.238, 0.60), (0.250, 0.42), (0.262, 0.355), (0.310, 0.335), (0.313, 0.39), (0.322, 0.39), (0.325, 0.345), (BOTTLE, 0.340)];
    let r_at = |y: f32| {
        let i = SHAPE.windows(2).position(|w| y <= w[1].0).unwrap_or(SHAPE.len() - 2);
        let (a, b) = (SHAPE[i], SHAPE[i + 1]);
        BODY * (a.1 + (b.1 - a.1) * ((y - a.0) / (b.0 - a.0)).clamp(0.0, 1.0))
    };
    let mut m = Mesh::default();
    // As many rows as the label's print needs.
    const ROWS: usize = 134;
    const ROUND: usize = 72;
    let color = |y: f32, a: f32| {
        let across = if a > PI { a - TAU } else { a } * BODY;
        if y > 0.262 {
            return (foil, 1);
        }
        let (x, h) = (across, y - 0.115);
        if x.abs() > 0.050 || h.abs() > 0.052 {
            return (glass, 0);
        }
        let frame = (x.abs() > 0.044 && x.abs() < 0.0465) || (h.abs() > 0.0455 && h.abs() < 0.0480);
        // A leaf of five tips, and two lines where words would be.
        let (lx, ly) = (x, h - 0.016);
        let round = lx.atan2(ly);
        let leaf = (lx * lx + ly * ly).sqrt() < 0.0165 * (0.66 + 0.34 * (round * 5.0).cos()) || (lx.abs() < 0.0012 && ly < 0.0 && ly > -0.021);
        let line = ((h + 0.016).abs() < 0.0016 && x.abs() < 0.026) || ((h + 0.025).abs() < 0.0012 && x.abs() < 0.018);
        (if frame || leaf || line { ink } else { cream }, 2)
    };
    let mut which = vec![];
    for k in 0..=ROWS {
        let y = BOTTLE * k as f32 / ROWS as f32;
        for i in 0..=ROUND {
            let a = i as f32 / ROUND as f32 * TAU;
            let (c, w) = color(y, a);
            let r = r_at(y) + if w == 2 { 0.0006 } else { 0.0 };
            m.positions.push(vec3(a.sin() * r, y, a.cos() * r));
            m.colors.push(c.extend(1.0));
            which.push(w);
        }
    }
    let w = ROUND as u32 + 1;
    let mut parts: [Vec<u32>; 3] = Default::default();
    for k in 0..ROWS as u32 {
        for i in 0..ROUND as u32 {
            let a = k * w + i;
            parts[which[a as usize] as usize].extend([a, a + 1, a + w, a + 1, a + w + 1, a + w]);
        }
    }
    // Its mouth is dark.
    let top = m.positions.len() as u32;
    m.positions.push(vec3(0.0, BOTTLE - 0.002, 0.0));
    m.colors.push(vec4(0.01, 0.01, 0.01, 1.0));
    (0..ROUND as u32).for_each(|i| parts[0].extend([ROWS as u32 * w + i, ROWS as u32 * w + i + 1, top]));
    for (k, p) in parts.into_iter().enumerate() {
        let from = m.indices.len() as u32;
        m.indices.extend(p);
        m.parts.push((from..m.indices.len() as u32, k));
    }
    m.materials = vec![Material { rough: 0.10, ..Material::default() }, Material { rough: 0.35, metal: 0.5, ..Material::default() }, Material { rough: 0.85, ..Material::default() }];
    m.new()
}

/// A stemmed glass, from the table up: (height, radius).
const GLASS: [(f32, f32); 15] = [(0.0, 0.036), (0.003, 0.034), (0.007, 0.012), (0.014, 0.0050), (0.080, 0.0045), (0.086, 0.009), (0.094, 0.021), (0.104, 0.031), (0.118, 0.0385), (0.134, 0.0415), (0.150, 0.0415), (0.168, 0.0390), (0.186, 0.0355), (0.200, 0.0330), (RIM, 0.0315)];
pub const RIM: f32 = 0.208;
fn bowl(y: f32) -> f32 {
    let i = GLASS.windows(2).position(|w| y <= w[1].0).unwrap_or(GLASS.len() - 2);
    let (a, b) = (GLASS[i], GLASS[i + 1]);
    a.1 + (b.1 - a.1) * ((y - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) - 0.0022
}
/// What is in it lies level whatever the glass does. `up`: where up is for the glass; `level`: how high it stands in it.
fn wine(level: f32, up: Vec3) -> Arc<Mesh> {
    let (rows, round) = (8usize, 28usize);
    let up = vec3(up.x, up.y.max(0.22), up.z);
    let stuff = Material { rough: 0.45, metal: 1.0, glow: vec3(0.030, 0.0, 0.002), ..Material::default() };
    let mut m = rows_of(rows + 1, round, move |v, a| {
        let k = v * (rows + 1) as f32;
        let (s, c) = a.sin_cos();
        let slope = -(up.x * s + up.z * c) / up.y;
        let mut top = level;
        for _ in 0..5 {
            top = (level + slope * bowl(top)).clamp(0.0885, RIM - 0.006);
        }
        let deep = vec3(0.105, 0.001, 0.007);
        if k > rows as f32 + 0.5 {
            // The middle of its face.
            (vec3(0.0, level, 0.0), deep * 1.5)
        } else {
            let y = 0.0875 + (top - 0.0875) * (k / rows as f32);
            let r = bowl(y).max(0.001);
            (vec3(s * r, y, c * r), deep * if k > rows as f32 - 0.5 { 2.2 } else { 1.0 })
        }
    });
    // Its face shows no pale sheen from the side: it is as dark as the rest of it.
    m.normals = m.positions.iter().map(|p| vec3(6.0 * p.x, 0.12, 6.0 * p.z + 0.55).normalize()).collect();
    m.materials.push(stuff);
    m.new()
}

/// A wedge of brie on its side: white bloom outside, soft and yellow where it is cut, and a little on its way out.
fn brie() -> Arc<Mesh> {
    let mut m = Mesh::default();
    const ANGLE: f32 = 0.70;
    let (long, high) = (0.130, 0.050);
    let (rind, soft) = (vec3(0.86, 0.83, 0.75), vec3(0.90, 0.62, 0.20));
    let mut face = |n: usize, w: usize, f: &dyn Fn(f32, f32) -> (Vec3, Vec3)| {
        let base = m.positions.len() as u32;
        for i in 0..=n {
            for k in 0..=w {
                let (p, c) = f(i as f32 / n as f32, k as f32 / w as f32);
                m.positions.push(p);
                m.colors.push(c.extend(1.0));
            }
        }
        let s = w as u32 + 1;
        for i in 0..n as u32 {
            for k in 0..w as u32 {
                let a = base + i * s + k;
                m.indices.extend([a, a + 1, a + s, a + 1, a + s + 1, a + s]);
            }
        }
    };
    let at = |r: f32, a: f32, y: f32| vec3((a * ANGLE).sin() * r * long, y * high, long * 0.5 - (a * ANGLE).cos() * r * long);
    // Below, above, the round outside, and the two cuts, that bulge.
    let bloom = |x: f32, y: f32| rind * (0.94 + 0.06 * rough(x * 9.0, y * 0.5, 3.0));
    for y in [-0.5, 0.5] {
        face(14, 12, &|u, v| (at(u, v - 0.5, y * (1.0 - 0.10 * u.powi(12))), bloom(u, v)));
    }
    face(6, 14, &|u, v| (at(1.0 + 0.03 * (u * PI).sin(), v - 0.5, u - 0.5), bloom(v, u)));
    for s in [-0.5, 0.5] {
        face(14, 8, &|u, v| {
            let edge = (v * PI).sin();
            let ooze = 0.008 * edge.powf(0.7) * (1.0 + 0.5 * (u * 11.0).sin());
            let p = at(u, s, v - 0.5) + vec3((s * ANGLE).cos() * s.signum(), 0.0, (s * ANGLE).sin() * s.signum()) * ooze * smooth(u * 6.0);
            (p, if edge < 0.30 { rind } else { soft * (0.96 + 0.05 * rough(u * 8.0, v * 0.3, 1.0)) })
        });
    }
    m.materials.push(Material { rough: 0.6, ..Material::default() });
    m.new()
}

/// A light scarf, striped blue and white, lying loosely round the neck: the ring, and its two ends with the knot between.
const NAVY: Vec3 = vec3(0.012, 0.022, 0.085);
const WHITE: Vec3 = vec3(0.78, 0.77, 0.72);
fn stripe(x: f32) -> Vec3 {
    if x.rem_euclid(1.0) < 0.45 { NAVY } else { WHITE }
}
fn scarf() -> Arc<Mesh> {
    let cloth = Material { rough: 0.95, plush: 0.25, ..Material::default() };
    turned(96, 20, cloth, |v, a| {
        // Round the neck, lower and fuller in front.
        let on = v * TAU;
        let front = 0.5 + 0.5 * on.cos();
        let out = vec3(on.sin(), 0.0, on.cos());
        let folds = 1.0 + 0.10 * (a * 3.0 + 2.0 * (on * 2.0).sin()).cos();
        let (wide, high) = ((0.015 + 0.004 * front) * folds, (0.030 + 0.008 * front) * folds);
        let ring = vec3(on.sin() * 0.112, 0.024 - 0.058 * front, on.cos() * 0.106 + 0.022);
        (ring + out * (a.cos() * wide + 0.10 * a.sin() * high) + Vec3::Y * a.sin() * high, stripe(v * 26.0))
    })
}
fn end(long: f32, seed: f32) -> Arc<Mesh> {
    let cloth = Material { rough: 0.95, plush: 0.25, ..Material::default() };
    turned(40, 16, cloth, move |v, a| {
        let w = 0.010 + 0.026 * smooth(v * 2.2);
        let shut = if v < 0.001 || v > 0.999 { 0.0 } else { 1.0 };
        let wave = 0.006 * (v * 7.0 + seed).sin() * v;
        (vec3(a.sin() * w * shut, -long * v, a.cos() * 0.0055 * shut + wave + 0.004 * (a.sin() * 5.0 + seed).cos() * v), stripe(v * long / 0.020 + 0.2))
    })
}

struct Things {
    whole: Arc<Mesh>,
    bitten: Arc<Mesh>,
    paper: Arc<Mesh>,
    bottle: Arc<Mesh>,
    glass: Arc<Mesh>,
    brie: Arc<Mesh>,
    scarf: Arc<Mesh>,
    ends: [Arc<Mesh>; 2],
}
fn things() -> &'static Things {
    static M: OnceLock<Things> = OnceLock::new();
    M.get_or_init(|| Things {
        whole: loaf(false, 4.0),
        bitten: loaf(true, 1.0),
        paper: paper(),
        bottle: bottle(),
        glass: lathe(&GLASS.map(|(y, r)| (r, y, Vec3::splat(0.22))), (0.0, 1.0), Material { rough: 0.04, ..Material::default() }),
        brie: brie(),
        scarf: scarf(),
        ends: [end(0.150, 0.0), end(0.115, 2.0)],
    })
}

/// Where things stand in the bag, from its own middle.
pub const LOAF: Place = Place { at: vec3(-0.052, 0.190, 0.004), turn: Quat::from_xyzw(0.0, 0.0, 0.0, 1.0) };
pub fn leans(z: f32, x: f32) -> Quat {
    Quat::from_rotation_z(z) * Quat::from_rotation_x(x)
}
/// The bitten loaf in it: its middle, and its turn.
pub fn front_loaf() -> Place {
    Place { at: LOAF.at, turn: leans(0.20, 0.03) }
}
pub fn bottle_in() -> Place {
    Place { at: vec3(0.056, -0.075, 0.012), turn: leans(-0.05, 0.02) }
}
fn within(p: Place, q: Place) -> Place {
    Place { at: p.point(q.at), turn: p.turn * q.turn }
}
fn put(f: &mut Frame, mesh: &Arc<Mesh>, p: Place, key: u64) {
    f.meshes.push(MeshProp::new(mesh, p.at, p.turn).worn(Part::UpperChest).keyed(key));
}
/// The bag with two loaves and the cheese; `bottle` too where nobody has it in a hand.
pub fn bag(f: &mut Frame, p: Place, bottle: bool) {
    let t = things();
    put(f, &t.paper, p, 70);
    put(f, &t.bitten, within(p, front_loaf()), 71);
    put(f, &t.whole, within(p, Place { at: vec3(-0.012, 0.150, -0.026), turn: leans(0.09, -0.05) * Quat::from_rotation_y(0.7) }), 72);
    put(f, &t.brie, within(p, Place { at: vec3(0.008, 0.150, 0.046), turn: Quat::from_rotation_z(-0.18) * Quat::from_rotation_y(0.85) * Quat::from_rotation_x(-1.40) }), 73);
    if bottle {
        self::bottle_at(f, within(p, bottle_in()));
    }
}
pub fn bottle_at(f: &mut Frame, p: Place) {
    put(f, &things().bottle, p, 74);
}
/// The glass by its foot, with so much in it (0 none, 1 as it is poured), rocked by `slosh`.
pub fn glass(f: &mut Frame, p: Place, full: f32, slosh: Vec3, k: f32) {
    if full > 0.01 {
        let up = (p.turn.inverse() * Vec3::Y + slosh).normalize_or(Vec3::Y);
        f.meshes.push(MeshProp { opacity: k, ..MeshProp::new(&wine(0.090 + 0.040 * full, up), p.at, p.turn).worn(Part::UpperChest).keyed(75) });
    }
    f.meshes.push(MeshProp { opacity: 0.07 * k, ..MeshProp::new(&things().glass, p.at, p.turn).worn(Part::UpperChest).keyed(76) });
    let rim = Prop { bend: 0.045, ..part(Solid::Torus, Vec3::Y * RIM, Vec3::splat(0.063), Vec3::splat(0.9)).metal(0.0, 0.05).clear(0.40 * k) };
    let stem = part(Solid::Cylinder, Vec3::Y * 0.046, vec3(0.0075, 0.080, 0.0075), Vec3::splat(0.8)).metal(0.0, 0.05).clear(0.45 * k);
    f.props.extend(at_chest(p, vec![rim, stem]));
    f.fx.push(Fx::Sprite(Sprite { add: 0.9, ..sprite(Anchor::On(Part::UpperChest, p.point(vec3(0.020, 0.158, 0.036))), 0.030, vec4(1.0, 1.0, 1.0, 0.40 * k), Dot::Soft) }));
}
/// How far its front edge goes over its middle, and that has to stay under the lips.
const UNDER: f32 = 0.049;
/// `swing`: how far its ends are swung, in degrees to its own right and ahead.
pub fn worn_scarf(f: &mut Frame, ctx: &Ctx, swing: (f32, f32)) {
    let r = &crate::measure::Body::REFERENCE;
    let k = (ctx.body.shoulder_half / r.shoulder_half).clamp(0.7, 1.5);
    let t = things();
    let at = ctx.at_chest(Vec3::ZERO) + vec3(0.0, ctx.body.shoulders_up + 0.070 * k, 0.0);
    // Under the chin, however low that is on it: as far under as on the body it was made for. What it goes down it goes out over the chest.
    let low = (at.y + UNDER - mouth(ctx).y).clamp(0.0, 0.09);
    let at = vec3(0.0, at.y - low, 0.004 + 0.5 * low);
    let mut put = |m: &Arc<Mesh>, p: Vec3, q: Quat, key: u64| f.meshes.push(MeshProp { size: Vec3::splat(k), ..MeshProp::new(m, at + p * k, q).worn(Part::Clothes).keyed(key) });
    put(&t.scarf, Vec3::ZERO, Quat::IDENTITY, 78);
    let knot = vec3(0.045, -0.046, (ctx.body.chest_front + 0.012) / k);
    let (x, z) = (swing.0.to_radians(), swing.1.to_radians());
    put(&t.ends[0], knot + vec3(0.004, -0.004, 0.002), Quat::from_rotation_z(0.16 + x) * Quat::from_rotation_x(-0.10 - z), 79);
    put(&t.ends[1], knot + vec3(0.000, -0.002, 0.006), Quat::from_rotation_z(-0.22 + 0.8 * x) * Quat::from_rotation_x(-0.16 - z), 80);
    f.props.push(part(Solid::Sphere, at + knot * k, vec3(0.036, 0.030, 0.026) * k, NAVY).metal(0.0, 0.95).worn(Part::Clothes));
}
