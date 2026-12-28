//! The plush shark, made here: one surface around body, back fins and tail together, so that they grow out of each
//! other, the side fins sewn on so that they can wave, and a picture painted from its side. Nose to +z, back to +y, from the
//! nose to the tail's root one unit long.
use crate::anim::smooth;
use crate::thing::{Material, Mesh, Picture};
use glam::{Vec2, Vec3, vec2, vec3, vec4};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Shark {
    pub body: Arc<Mesh>,
    /// At +x and at -x; each turns about its `ROOT`.
    pub fins: [Arc<Mesh>; 2],
}
/// The middle of a side fin's root, inside the body; the other one's x is the other way.
pub const ROOT: Vec3 = Vec3::new(0.085, -0.058, 0.098);

/// Through all points, without corners. Outside them as at the end.
fn curve(keys: &[(f32, f32)], x: f32) -> f32 {
    let n = keys.len();
    if x <= keys[0].0 {
        return keys[0].1;
    }
    if x >= keys[n - 1].0 {
        return keys[n - 1].1;
    }
    let i = keys.iter().rposition(|k| k.0 <= x).unwrap_or(0).min(n - 2);
    let slope = |i: usize| {
        let (a, b) = (keys[i.saturating_sub(1)], keys[(i + 1).min(n - 1)]);
        (b.1 - a.1) / (b.0 - a.0)
    };
    let (a, b) = (keys[i], keys[i + 1]);
    let w = b.0 - a.0;
    let t = (x - a.0) / w;
    let (t2, t3) = (t * t, t * t * t);
    a.1 * (2.0 * t3 - 3.0 * t2 + 1.0) + slope(i) * w * (t3 - 2.0 * t2 + t) + b.1 * (3.0 * t2 - 2.0 * t3) + slope(i + 1) * w * (t3 - t2)
}
fn z_of(t: f32) -> f32 {
    0.5 - t
}

/// Half its height along it. The very front is round: see `body`.
const HEIGHT: [(f32, f32); 11] = [
    (0.0, 0.054),
    (0.03, 0.067),
    (0.08, 0.091),
    (0.16, 0.120),
    (0.25, 0.138),
    (0.36, 0.147),
    (0.48, 0.140),
    (0.63, 0.113),
    (0.78, 0.076),
    (0.90, 0.046),
    (1.02, 0.031),
];
const MIDDLE: [(f32, f32); 7] = [(0.0, 0.028), (0.06, 0.020), (0.15, 0.009), (0.4, 0.003), (0.6, 0.004), (0.8, -0.005), (1.0, 0.004)];
const WIDE: [(f32, f32); 4] = [(0.0, 1.04), (0.3, 0.97), (0.7, 0.86), (1.0, 0.62)];

/// How far outside its body, about.
fn body(p: Vec3) -> f32 {
    let t = z_of(p.z);
    // The nose: its first bit is the front of an egg.
    const NOSE: f32 = 0.055;
    let q = |t: f32| {
        let r = curve(&HEIGHT, t.max(0.0));
        let r2 = r * r;
        // Its other end is in the tail.
        let k = if t < NOSE { 1.0 - t / NOSE } else { ((t - 0.86) / 0.15).max(0.0) };
        r2 * (1.0 - k * k)
    };
    let (w, m) = (curve(&WIDE, t), curve(&MIDDLE, t));
    let (x, y) = (p.x / w, p.y - m);
    let f = x * x + y * y - q(t);
    let slope = (q(t + 0.002) - q(t - 0.002)) / 0.004;
    f / vec3(2.0 * x / w, 2.0 * y, slope).length().max(0.02)
}

/// Flat and thick, along a bent line: half as wide and half as thick as said, a round end.
struct Fin {
    line: Vec<Vec3>,
    flat: Vec3,
    wide: Vec<(f32, f32)>,
    thick: Vec<(f32, f32)>,
    reach: f32,
    mid: Vec3,
}
impl Fin {
    fn new(b: [Vec3; 4], flat: Vec3, wide: &[(f32, f32)], thick: &[(f32, f32)]) -> Self {
        let line: Vec<Vec3> = (0..=14)
            .map(|i| {
                let t = i as f32 / 14.0;
                let u = 1.0 - t;
                b[0] * u * u * u + b[1] * 3.0 * u * u * t + b[2] * 3.0 * u * t * t + b[3] * t * t * t
            })
            .collect();
        let mid = (b[0] + b[3]) * 0.5;
        let reach = line.iter().map(|p| p.distance(mid)).fold(0.0, f32::max) + wide.iter().map(|w| w.1).fold(0.0, f32::max);
        Self { line, flat: flat.normalize(), wide: wide.to_vec(), thick: thick.to_vec(), reach, mid }
    }
    /// Along, across, through.
    fn on(&self, p: Vec3) -> (f32, f32, f32, f32) {
        let n = self.line.len() - 1;
        let way = |i: usize| (self.line[(i + 1).min(n)] - self.line[i.saturating_sub(1)]).normalize();
        // Square to the line's direction, which turns evenly: `s` then goes on without steps, on the outside of a bend too.
        let past = |i: usize| (p - self.line[i]).dot(way(i));
        let (first, last) = (past(0), past(n));
        let mut best = if first < 0.0 { (p.distance_squared(self.line[0]), 0, 0.0) } else { (f32::MAX, 0, 0.0) };
        if last > 0.0 && p.distance_squared(self.line[n]) < best.0 {
            best = (p.distance_squared(self.line[n]), n - 1, 1.0);
        }
        let mut a = first;
        for i in 0..n {
            let b = past(i + 1);
            if a >= 0.0 && b <= 0.0 {
                let u = a / (a - b).max(1e-9);
                let far = p.distance_squared(self.line[i].lerp(self.line[i + 1], u));
                if far < best.0 {
                    best = (far, i, u);
                }
            }
            a = b;
        }
        let (_, i, u) = best;
        let along = way(i).lerp(way(i + 1), u).normalize();
        let c = self.line[i].lerp(self.line[i + 1], u);
        let side = along.cross(self.flat).normalize();
        let up = side.cross(along);
        let v = p - c;
        let over = if (i == 0 && u == 0.0 && first < 0.0) || (i == n - 1 && u == 1.0) { v.dot(along) } else { 0.0 };
        ((i as f32 + u) / n as f32, v.dot(side), v.dot(up), over)
    }
    fn far(&self, p: Vec3) -> f32 {
        let around = p.distance(self.mid) - self.reach;
        if around > 0.08 {
            return around;
        }
        let (s, e, n, o) = self.on(p);
        let (a, b) = (curve(&self.wide, s), curve(&self.thick, s));
        // Rounder at its edges than an ellipse: a cushion.
        let g = vec3(e / a, n / b, o / b);
        let x2 = g.x * g.x;
        let f = x2 * x2 + g.y * g.y + g.z * g.z;
        let slope = vec3(4.0 * x2 * g.x / a, 2.0 * g.y / b, 2.0 * g.z / b).length();
        ((f - 1.0) / slope.max(1.0 / b)).max(-b)
    }
}

fn join(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

const CORNER: f32 = 0.147;
fn lip_up(t: f32) -> f32 {
    curve(&[(0.0, -0.062), (0.07, -0.0635), (0.095, -0.065), (0.115, -0.068), (CORNER, -0.0755)], t)
}
fn lip_low(t: f32) -> f32 {
    curve(&[(0.0, -0.090), (0.107, -0.090), (0.117, -0.0885), (0.127, -0.087), (0.136, -0.083), (CORNER, -0.0765)], t)
}

struct Shape {
    fins: Vec<Fin>,
    back: Vec<Fin>,
}
impl Shape {
    fn new() -> Self {
        let fin = |s: f32| {
            Fin::new(
                [
                    vec3(s * 0.050, -0.050, z_of(0.400)),
                    vec3(s * 0.125, -0.072, z_of(0.410)),
                    vec3(s * 0.188, -0.099, z_of(0.462)),
                    vec3(s * 0.234, -0.123, z_of(0.552)),
                ],
                vec3(s * -0.40, -1.0, -0.10),
                &[(0.0, 0.066), (0.35, 0.058), (0.6, 0.043), (0.85, 0.026), (1.0, 0.012)],
                &[(0.0, 0.025), (0.4, 0.023), (0.8, 0.016), (1.0, 0.009)],
            )
        };
        let x = Vec3::X;
        Self {
            fins: vec![fin(1.0), fin(-1.0)],
            back: vec![
                Fin::new(
                    [vec3(0.0, 0.07, z_of(0.500)), vec3(0.0, 0.17, z_of(0.530)), vec3(0.0, 0.245, z_of(0.572)), vec3(0.0, 0.312, z_of(0.640))],
                    x,
                    &[(0.0, 0.112), (0.3, 0.090), (0.6, 0.059), (0.85, 0.034), (1.0, 0.016)],
                    &[(0.0, 0.034), (0.4, 0.028), (0.8, 0.018), (1.0, 0.012)],
                ),
                Fin::new(
                    [vec3(0.0, 0.03, z_of(0.800)), vec3(0.0, 0.065, z_of(0.808)), vec3(0.0, 0.092, z_of(0.820)), vec3(0.0, 0.115, z_of(0.834))],
                    x,
                    &[(0.0, 0.038), (0.5, 0.028), (1.0, 0.010)],
                    &[(0.0, 0.015), (1.0, 0.009)],
                ),
                Fin::new(
                    [vec3(0.0, 0.164, z_of(1.080)), vec3(0.0, 0.075, z_of(0.978)), vec3(0.0, -0.030, z_of(0.978)), vec3(0.0, -0.114, z_of(1.080))],
                    x,
                    &[(0.0, 0.013), (0.12, 0.030), (0.35, 0.043), (0.5, 0.041), (0.65, 0.043), (0.88, 0.030), (1.0, 0.013)],
                    &[(0.0, 0.011), (0.3, 0.020), (0.5, 0.024), (0.7, 0.020), (1.0, 0.011)],
                ),
            ],
        }
    }
    /// Body, back fins and tail.
    fn trunk(&self, p: Vec3) -> f32 {
        let b = body(p);
        let b = join(b, self.back[0].far(p), 0.045);
        let b = join(b, self.back[1].far(p), 0.020);
        join(b, self.back[2].far(p), 0.050)
    }
    fn far(&self, p: Vec3) -> f32 {
        let mut d = self.trunk(p);
        let t = z_of(p.z);
        if t < CORNER + 0.03 && p.y < -0.035 && p.y > -0.12 {
            // The mouth goes in from the skin by this much, all along.
            let deep = 0.040 * smooth((CORNER + 0.008 - t) / 0.055) - 0.004;
            let hole = (t - CORNER).max(p.y - lip_up(t)).max(lip_low(t) - p.y).max(-(body(p) + deep));
            d = -join(-d, hole, 0.006);
        }
        d
    }
}
fn slope(far: &dyn Fn(Vec3) -> f32, p: Vec3) -> Vec3 {
    let h = 0.0015;
    let d = |v: Vec3| far(p + v * h) - far(p - v * h);
    vec3(d(Vec3::X), d(Vec3::Y), d(Vec3::Z)) / (2.0 * h)
}

/// The surface where `far` is nothing, in cells of `h`.
fn skin(far: &dyn Fn(Vec3) -> f32, lo: Vec3, hi: Vec3, h: f32) -> (Vec<Vec3>, Vec<u32>) {
    const B: usize = 6;
    let n = ((hi - lo) / h).ceil();
    let n = [n.x, n.y, n.z].map(|v| (v as usize).div_ceil(B) * B + 1);
    let id = |x: usize, y: usize, z: usize| x + n[0] * (y + n[1] * z);
    let at = |x: usize, y: usize, z: usize| lo + vec3(x as f32, y as f32, z as f32) * h;
    let mut d = vec![f32::NAN; n[0] * n[1] * n[2]];
    let mut near = vec![];
    for z in (0..n[2] - 1).step_by(B) {
        for y in (0..n[1] - 1).step_by(B) {
            for x in (0..n[0] - 1).step_by(B) {
                let r = B as f32 * h * 0.5;
                if far(at(x, y, z) + r).abs() > r * 1.733 * 1.7 {
                    continue;
                }
                near.push([x, y, z]);
                for k in 0..=B {
                    for j in 0..=B {
                        for i in 0..=B {
                            let c = id(x + i, y + j, z + k);
                            if d[c].is_nan() {
                                d[c] = far(at(x + i, y + j, z + k));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut points = vec![];
    let mut cells: HashMap<usize, u32> = HashMap::new();
    let all = |near: &[[usize; 3]]| -> Vec<[usize; 3]> {
        near.iter().flat_map(|c| (0..B * B * B).map(|i| [c[0] + i % B, c[1] + i / B % B, c[2] + i / B / B])).collect()
    };
    let every = all(&near);
    for &[x, y, z] in &every {
        let corner = |i: usize| (d[id(x + (i & 1), y + (i >> 1 & 1), z + (i >> 2))], at(x + (i & 1), y + (i >> 1 & 1), z + (i >> 2)));
        let (mut sum, mut count) = (Vec3::ZERO, 0.0);
        for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            let ((da, pa), (db, pb)) = (corner(a), corner(b));
            if (da < 0.0) != (db < 0.0) {
                sum += pa.lerp(pb, da / (da - db));
                count += 1.0;
            }
        }
        if count > 0.0 {
            cells.insert(id(x, y, z), points.len() as u32);
            points.push(sum / count);
        }
    }
    let mut quads = vec![];
    for &[x, y, z] in &every {
        let a = d[id(x, y, z)] < 0.0;
        for (q, [u, v]) in [([1, 0, 0], [[0, 1, 0], [0, 0, 1]]), ([0, 1, 0], [[0, 0, 1], [1, 0, 0]]), ([0, 0, 1], [[1, 0, 0], [0, 1, 0]])] {
            if (d[id(x + q[0], y + q[1], z + q[2])] < 0.0) == a {
                continue;
            }
            let c = |i: usize, j: usize| {
                let w = [0, 1, 2].map(|k| [x, y, z][k].wrapping_sub(u[k] * i + v[k] * j));
                cells.get(&id(w[0], w[1], w[2])).copied()
            };
            if let [Some(p), Some(q), Some(r), Some(s)] = [c(0, 0), c(1, 0), c(1, 1), c(0, 1)] {
                quads.extend([p, q, r, p, r, s]);
            }
        }
    }
    // Onto the surface; twice more after they have spread evenly along it, or thin edges are left with steps.
    for turn in 0..3 {
        if turn > 0 {
            let mut sum = vec![(Vec3::ZERO, 0.0f32); points.len()];
            for t in quads.chunks_exact(3) {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    sum[a].0 += points[b];
                    sum[a].1 += 1.0;
                    sum[b].0 += points[a];
                    sum[b].1 += 1.0;
                }
            }
            for (p, (s, n)) in points.iter_mut().zip(sum) {
                *p = p.lerp(s / n.max(1.0), 0.6);
            }
        }
        for p in &mut points {
            for _ in 0..2 {
                let g = slope(far, *p);
                let by = g * far(*p) / g.length_squared().max(0.1);
                *p -= by.clamp_length_max(h);
            }
        }
    }
    (points, quads)
}

/// Cuts triangles where `of` changes its sign, so that a color can end there in a clean line. True: above.
fn cut(points: &mut Vec<Vec3>, tris: &[u32], of: &dyn Fn(Vec3) -> f32) -> (Vec<u32>, Vec<u32>) {
    let mut v: Vec<f32> = points.iter().map(|p| of(*p)).collect();
    let mut made: HashMap<(u32, u32), u32> = HashMap::new();
    let (mut above, mut below) = (vec![], vec![]);
    for t in tris.chunks_exact(3) {
        let up: Vec<bool> = t.iter().map(|k| v[*k as usize] > 0.0).collect();
        let count = up.iter().filter(|u| **u).count();
        if count == 3 || count == 0 {
            if count == 3 { &mut above } else { &mut below }.extend(t);
            continue;
        }
        // The one alone on its side.
        let i = (0..3).find(|i| up[*i] == (count == 1)).unwrap_or(0);
        let [a, b, c] = [t[i], t[(i + 1) % 3], t[(i + 2) % 3]];
        let mut mid = |a: u32, b: u32| {
            *made.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let (va, vb) = (v[a as usize], v[b as usize]);
                points.push(points[a as usize].lerp(points[b as usize], va / (va - vb)));
                v.push(0.0);
                points.len() as u32 - 1
            })
        };
        let (p, q) = (mid(a, b), mid(a, c));
        let (one, two) = if count == 1 { (&mut above, &mut below) } else { (&mut below, &mut above) };
        one.extend([a, p, q]);
        two.extend([p, b, c, p, c, q]);
    }
    (above, below)
}

// The picture: the side view above, plain cloths below.
const W: u32 = 1024;
const H: u32 = 640;
const T0: f32 = -0.02;
const T1: f32 = 1.18;
const Y0: f32 = -0.22;
const Y1: f32 = 0.36;
const BODY: f32 = 0.80;
fn uv_body(p: Vec3) -> Vec2 {
    vec2((z_of(p.z) - T0) / (T1 - T0), (Y1 - p.y) / (Y1 - Y0) * BODY)
}
/// A cloth: 0 the fins', 1 the mouth's, 2 the teeth's.
fn uv_cloth(k: u32, x: f32, y: f32) -> Vec2 {
    let w = [0.6, 0.2, 0.2][k as usize];
    vec2([0.0, 0.6, 0.8][k as usize] + 0.01 + (w - 0.02) * x.clamp(0.0, 1.0), BODY + 0.02 + (0.96 - BODY) * y.clamp(0.0, 1.0))
}

/// Where its belly begins: it runs out in a point where the body thins to the tail.
fn edge(t: f32) -> f32 {
    curve(
        &[
            (0.0, 0.009),
            (0.018, 0.001),
            (0.034, -0.008),
            (0.074, -0.029),
            (0.123, -0.050),
            (0.183, -0.066),
            (0.259, -0.076),
            (0.353, -0.077),
            (0.43, -0.081),
            (0.50, -0.087),
            (0.57, -0.094),
            (0.63, -0.101),
            (0.68, -0.106),
            (0.74, -0.16),
        ],
        t,
    )
}
/// Along each: t, y.
#[allow(clippy::approx_constant)] // 0.318 is a place on the fish, and near 1/π by chance.
const GILLS: [[(f32, f32); 4]; 6] = [
    [(0.208, 0.014), (0.210, -0.007), (0.207, -0.063), (0.203, -0.069)],
    [(0.234, 0.002), (0.232, -0.022), (0.230, -0.065), (0.226, -0.071)],
    [(0.258, -0.007), (0.256, -0.036), (0.257, -0.067), (0.254, -0.073)],
    [(0.279, -0.019), (0.278, -0.043), (0.280, -0.069), (0.277, -0.075)],
    [(0.296, -0.034), (0.297, -0.053), (0.299, -0.070), (0.296, -0.075)],
    [(0.317, -0.046), (0.319, -0.060), (0.321, -0.071), (0.318, -0.075)],
];
const EYE: Vec2 = Vec2::new(0.1195, -0.012);

fn paint() -> Option<Arc<Picture>> {
    let rgb = |r: f32, g: f32, b: f32| vec3(r, g, b) / 255.0;
    let blue = rgb(96.0, 123.0, 140.0);
    let back = rgb(116.0, 146.0, 167.0);
    let light = rgb(138.0, 170.0, 194.0);
    let belly = rgb(217.0, 210.0, 203.0);
    let grey = rgb(178.0, 171.0, 168.0);
    let line = rgb(26.0, 32.0, 40.0);
    let any = |k: u32| {
        let mut x = k.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
        x = (x ^ x >> 15).wrapping_mul(0x85eb_ca6b);
        x = (x ^ x >> 13).wrapping_mul(0xc2b2_ae35);
        (x ^ x >> 16) as f32 / u32::MAX as f32
    };
    // One unit in pixels, along and up.
    let (px, py) = (W as f32 / (T1 - T0), H as f32 * BODY / (Y1 - Y0));
    let cover = |d: f32, soft: f32| (0.5 - d / soft).clamp(0.0, 1.0);
    let to_line = |p: Vec2, a: Vec2, b: Vec2| {
        let u = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        (p.distance(a + (b - a) * u), u)
    };
    let mut c = vec![Vec3::ZERO; (W * H) as usize];
    let at = |i: u32, j: u32| vec2((i as f32 + 0.5) / px + T0, Y1 - (j as f32 + 0.5) / py);
    let rows = (H as f32 * BODY) as u32;
    for j in 0..rows {
        for i in 0..W {
            let p = at(i, j);
            let top = blue.lerp(back, smooth((p.y - 0.02) / 0.11));
            c[(j * W + i) as usize] = belly.lerp(top, cover(edge(p.x) - p.y, 1.6 / py));
        }
    }
    let mut dab = |lo: Vec2, hi: Vec2, of: &dyn Fn(Vec2, Vec3) -> Vec3| {
        let (i0, i1) = ((((lo.x - T0) * px).max(0.0)) as u32, (((hi.x - T0) * px).max(0.0) as u32).min(W - 1));
        let (j0, j1) = ((((Y1 - hi.y) * py).max(0.0)) as u32, (((Y1 - lo.y) * py).max(0.0) as u32).min(rows - 1));
        for j in j0..=j1 {
            for i in i0..=i1 {
                let q = &mut c[(j * W + i) as usize];
                *q = of(at(i, j), *q);
            }
        }
    };
    // Short strokes of a dry brush, most of them along it.
    for k in 0..330 {
        let r = |n: u32| any(k * 16 + n);
        let a = vec2(0.03 + 1.12 * r(0), Y0 + (Y1 - Y0) * r(1));
        let under = a.y < edge(a.x);
        if (a.y - edge(a.x)).abs() < 0.012 || (under && r(5) > 0.75) {
            continue;
        }
        let long = 0.010 + 0.020 * r(2);
        let tilt = -0.12 + 0.35 * (r(3) - 0.5) - if a.y > 0.15 { 0.3 } else { 0.0 };
        let b = a + vec2(long, long * tilt);
        let (color, much) = if under { (grey, 0.55) } else { (light, 0.15 + 0.45 * r(4) * r(4)) };
        dab(a - 0.01, b + 0.02, &|p, c| {
            let (d, u) = to_line(p, a, b);
            let w = 0.0016 * (0.4 + 0.9 * (u * 3.0).min(1.0) - 0.6 * u);
            c.lerp(color, much * cover(d - w, 0.0016))
        });
    }
    for g in GILLS {
        let g = g.map(|(t, y)| vec2(t, y));
        dab(g[2] - 0.03, g[1] + vec2(0.03, 0.05), &|p, c| {
            let d = g.windows(2).enumerate().map(|(i, w)| {
                let (d, u) = to_line(p, w[0], w[1]);
                d - 0.0017 * if i == 0 { 0.5 + 0.5 * u } else { 1.0 }
            });
            c.lerp(line, 0.95 * cover(d.fold(1.0, f32::min), 1.5 / py))
        });
    }
    // The eye: an oval that leans back a little, its rim, its glint.
    let lean = Vec2::from_angle(-0.06);
    dab(EYE - 0.05, EYE + 0.05, &|p, c| {
        let q = vec2(lean.x, -lean.y).rotate(p - EYE);
        let oval = |a: f32, b: f32| (vec2(q.x / a, q.y / b).length() - 1.0) * a.min(b);
        let soft = 1.5 / py;
        let mut c = c.lerp(rgb(158.0, 60.0, 42.0), cover(oval(0.0172, 0.0122), soft));
        c = c.lerp(rgb(17.0, 17.0, 19.0), cover(oval(0.0143, 0.0095), soft));
        c.lerp(rgb(236.0, 238.0, 240.0), cover((q - vec2(0.0068, 0.0012)).length() - 0.0031, soft))
    });
    // The cloths.
    for j in rows..H {
        for i in 0..W {
            let u = i as f32 / W as f32;
            c[(j * W + i) as usize] = if u < 0.6 {
                blue.lerp(back, 0.45)
            } else if u < 0.8 {
                rgb(172.0, 92.0, 80.0)
            } else {
                rgb(232.0, 229.0, 220.0)
            };
        }
    }
    for k in 0..26 {
        let r = |n: u32| any(9000 + k * 16 + n);
        let a = vec2(20.0 + 540.0 * r(0), rows as f32 + 12.0 + (H - rows) as f32 * 0.8 * r(1));
        let b = a + vec2(14.0 + 26.0 * r(2), 5.0 * (r(3) - 0.5));
        for j in (a.y as u32).saturating_sub(8).max(rows)..(a.y as u32 + 8).min(H) {
            for i in (a.x as u32).saturating_sub(6)..b.x as u32 + 6 {
                let q = &mut c[(j * W + i) as usize];
                *q = q.lerp(light, 0.5 * cover(to_line(vec2(i as f32, j as f32), a, b).0 - 1.8, 1.8));
            }
        }
    }
    Picture::new(W, H, c.iter().flat_map(|c| [(c.x * 255.0) as u8, (c.y * 255.0) as u8, (c.z * 255.0) as u8, 255]).collect())
}

#[derive(Default)]
struct Maker {
    m: Mesh,
}
impl Maker {
    fn add(&mut self, points: &[Vec3], tris: &[u32], of: &dyn Fn(Vec3) -> (Vec3, Vec2, f32)) {
        let mut at: HashMap<u32, u32> = HashMap::new();
        for k in tris {
            let i = *at.entry(*k).or_insert_with(|| {
                let p = points[*k as usize];
                let (n, uv, shade) = of(p);
                self.m.positions.push(p);
                self.m.normals.push(n);
                self.m.uvs.push(uv);
                self.m.colors.push((Vec3::splat(shade)).extend(1.0));
                self.m.positions.len() as u32 - 1
            });
            self.m.indices.push(i);
        }
    }
    /// A band of felt teeth along a lip. `down`: which way they stand.
    fn teeth(&mut self, lip: &dyn Fn(f32) -> f32, down: f32, count: f32) {
        // The lip's line on the skin, from corner to corner.
        let on = |x: f32| {
            let (mut a, mut b) = (0.0, CORNER);
            for _ in 0..24 {
                let t = (a + b) * 0.5;
                if body(vec3(x, lip(t), z_of(t))) > 0.0 { a = t } else { b = t }
            }
            vec3(x, lip(b), z_of(b))
        };
        let wide = {
            let (mut a, mut b) = (0.0, 0.2);
            for _ in 0..24 {
                let x = (a + b) * 0.5;
                if body(vec3(x, lip(CORNER), z_of(CORNER))) < 0.0 { a = x } else { b = x }
            }
            a
        };
        const N: usize = 400;
        let raw: Vec<Vec3> = (0..=N).map(|i| on(wide * 0.985 * ((i as f32 / N as f32 * 2.0 - 1.0) * std::f32::consts::FRAC_PI_2).sin())).collect();
        let mut long = vec![0.0];
        for w in raw.windows(2) {
            long.push(long[long.len() - 1] + w[0].distance(w[1]));
        }
        let total = long[N];
        const M: usize = 260;
        const R: usize = 10;
        let start = self.m.positions.len() as u32;
        for i in 0..=M {
            let s = i as f32 / M as f32;
            let k = long.iter().rposition(|l| *l <= s * total).unwrap_or(0).min(N - 1);
            let f = ((s * total - long[k]) / (long[k + 1] - long[k]).max(1e-6)).min(1.0);
            let p = raw[k].lerp(raw[k + 1], f);
            let e = 1e-3;
            let g = |v: Vec3| body(p + v * e) - body(p - v * e);
            let out = vec3(g(Vec3::X), g(Vec3::Y), g(Vec3::Z)).normalize();
            // Along the skin, and a little inward: they hang from the lip.
            let (long, down) = (down.abs(), down.signum());
            let way = (Vec3::Y * down - out * out.y * down).normalize_or(Vec3::Y * down);
            let ends = smooth(s / 0.10) * smooth((1.0 - s) / 0.10);
            let tooth = (s * count).fract() * 2.0 - 1.0;
            let round = (1.0 - tooth * tooth).max(0.0).sqrt();
            let deep = long * (0.0040 + 0.0090 * round) * (0.35 + 0.65 * ends);
            let thick = 0.0034 * (0.55 + 0.45 * round) * (0.5 + 0.5 * ends);
            let (top, end) = (p - way * 0.0035 + out * 0.0008, p + way * deep - out * 0.0015);
            for r in 0..R {
                let a = r as f32 / R as f32 * std::f32::consts::TAU;
                let (c, o) = (a.cos(), a.sin());
                self.m.positions.push(top.lerp(end, 0.5 + 0.5 * c) + out * o * thick);
                self.m.normals.push((way * c * 0.7 + out * o).normalize());
                self.m.uvs.push(uv_cloth(2, 0.5, 0.5));
                let gap = 1.0 - 0.35 * (1.0 - round).powi(3);
                self.m.colors.push(Vec3::splat(gap).extend(1.0));
            }
        }
        for i in 0..M as u32 {
            for r in 0..R as u32 {
                let (a, b) = (start + i * R as u32 + r, start + i * R as u32 + (r + 1) % R as u32);
                self.m.indices.extend([a, b, a + R as u32, b, b + R as u32, a + R as u32]);
            }
        }
    }
}

pub fn shark() -> Shark {
    let s = Shape::new();
    let stuff = Material { color: vec4(0.32, 0.32, 0.32, 1.0), picture: paint(), rough: 1.0, plush: 1.0, ..Material::default() };
    let far = |p: Vec3| s.far(p);
    let (mut points, all) = skin(&far, vec3(-0.20, -0.20, -0.68), vec3(0.20, 0.36, 0.53), 0.0075);
    let (inside, rest) = cut(&mut points, &all, &|p| if z_of(p.z) < CORNER + 0.03 && p.y < -0.035 { -0.005 - body(p) } else { -1.0 });
    let mut m = Maker::default();
    let n = |p: Vec3| slope(&far, p).normalize_or(Vec3::Y);
    m.add(&points, &rest, &|p| (n(p), uv_body(p), 1.0));
    m.add(&points, &inside, &|p| (n(p), uv_cloth(1, 0.5, 0.5), 1.0 - 0.55 * smooth((-body(p) - 0.006) / 0.045)));
    m.teeth(&lip_up, -1.0, 19.0);
    // The lower ones lie over the lip, as the upper do.
    m.teeth(&lip_low, -0.8, 21.0);
    m.m.materials = vec![stuff.clone()];
    let fins = [0, 1].map(|k| {
        let f = &s.fins[k];
        let far = |p: Vec3| f.far(p);
        let (points, all) = skin(&far, f.mid - f.reach - 0.01, f.mid + f.reach + 0.01, 0.0065);
        let mut m = Maker::default();
        m.add(&points, &all, &|p| {
            let (along, across, through, _) = f.on(p);
            (slope(&far, p).normalize_or(Vec3::Y), uv_cloth(0, along, 0.5 + across * 5.0 + through * 8.0), 1.0)
        });
        m.m.materials = vec![stuff.clone()];
        m.m.new()
    });
    Shark { body: m.m.new(), fins }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_shark_is_whole() {
        let m = shark().body;
        let [lo, hi] = m.bounds();
        assert!((lo.x + hi.x).abs() < 0.01 && hi.z > 0.49 && lo.z < -0.55, "{lo} {hi}");
        // Nothing left of the coarse steps, no hole: straight through it from every side one comes to the skin.
        let s = Shape::new();
        let out = m.positions.iter().filter(|p| s.far(**p).abs() > 0.012).count();
        assert!(out == 0, "{out} points beside the surface");
        for i in 0..20 {
            assert!(m.hit(vec3(0.0, 1.0, 0.4 - 0.05 * i as f32), -Vec3::Y).is_some());
        }
    }
}
