//! How deep a cloth is in the body, against every triangle of the avatar as it is drawn. For tests and for looking: it is slow.
use crate::mesh::Model;
use crate::player::Player;
use crate::rig::Rig;
use crate::skeleton::Skeleton;
use glam::{Mat4, Vec3};

/// The avatar's triangles without hands and tail, and what of its corners they use.
pub struct Flesh {
    corners: Vec<(Vec3, [u16; 4], [f32; 4])>,
    triangles: Vec<[u32; 3]>,
    binds: Vec<(usize, Mat4)>,
    now: Vec<Vec3>,
    /// Every place of the cloth that was under the skin when last looked, and how deep.
    pub under: Vec<(Vec3, f32)>,
}

/// What was found of a cloth in one frame. Hip heights.
#[derive(Clone, Copy, Debug, Default)]
pub struct Depth {
    /// The deepest any of what is seen of it is under the skin.
    pub deep: f32,
    pub at: Vec3,
    /// How much of its outer side is.
    pub share: f32,
    /// How much longer than it is a thread along it is at most.
    pub stretch: f32,
}

impl Flesh {
    pub fn new(model: &Model, rig: &Rig, s: &Skeleton) -> Self {
        let hands: Vec<usize> = rig.arm_bones().iter().filter_map(|a| a[3]).collect();
        let off = |b: usize| hands.iter().any(|h| s.under(b, *h)) || rig.tails.iter().any(|t| t.first().is_some_and(|r| s.under(b, *r)));
        let off: Vec<bool> = model.binds.iter().map(|(b, _)| off(*b)).collect();
        let mut number = vec![u32::MAX; model.vertices.len()];
        let (mut corners, mut triangles) = (vec![], vec![]);
        for t in model.indices.chunks_exact(3) {
            let kept = t.iter().all(|i| {
                let v = &model.vertices[*i as usize];
                v.pos[1] > 0.95 * rig.unit && !v.joints.iter().zip(v.weights).any(|(j, w)| w > 20_000 && off[usize::from(*j)])
            });
            if kept {
                triangles.push([t[0], t[1], t[2]].map(|i| {
                    let n = &mut number[i as usize];
                    if *n == u32::MAX {
                        *n = corners.len() as u32;
                        let v = &model.vertices[i as usize];
                        corners.push((Vec3::from(v.pos), v.joints, v.weights.map(|w| f32::from(w) / 65535.0)));
                    }
                    *n
                }));
            }
        }
        Self { under: vec![], now: vec![Vec3::ZERO; corners.len()], corners, triangles, binds: model.binds.clone() }
    }

    /// The skin nearest to a place, as of the last look: where, which way is out there, and the bone it is most on.
    pub fn nearest(&self, p: Vec3) -> (Vec3, Vec3, usize) {
        let of = |t: &[u32; 3]| t.map(|i| self.now[i as usize]);
        let t = self.triangles.iter().min_by(|a, b| nearest(p, of(a)).total_cmp(&nearest(p, of(b)))).unwrap_or(&[0; 3]);
        let [a, b, c] = of(t);
        let (_, joints, weights) = self.corners[t[0] as usize];
        let k = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b])).unwrap_or(0);
        ((a + b + c) / 3.0, (b - a).cross(c - a).normalize_or_zero(), self.binds[usize::from(joints[k])].0)
    }

    /// The cloth `p` has on, against its body in this frame.
    pub fn look(&mut self, p: &Player) -> Option<Depth> {
        let cloth = p.cloth()?;
        let u = p.rig.unit;
        let palette: Vec<Mat4> = self.binds.iter().map(|(b, m)| p.skel.world[*b] * *m).collect();
        for (at, (v, joints, weights)) in self.now.iter_mut().zip(&self.corners) {
            *at = joints.iter().zip(weights).filter(|(_, w)| **w > 0.0).map(|(j, w)| palette[usize::from(*j)].transform_point3(*v) * *w).sum::<Vec3>() / u;
        }
        // The outer side, which is seen: half of the mesh's corners.
        let mesh = &cloth.weave.mesh;
        let seen = &mesh.positions[..];
        let (low, high) = seen.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let far = Vec3::splat(0.12);
        let near: Vec<[Vec3; 3]> = self
            .triangles
            .iter()
            .map(|t| t.map(|i| self.now[i as usize]))
            .filter(|[a, b, c]| a.min(*b).min(*c).cmple(high + far).all() && a.max(*b).max(*c).cmpge(low - far).all())
            .collect();
        let grid = Cells::new(&near, low - far, high + far);
        let mut d = Depth { stretch: cloth.stretch(), ..Depth::default() };
        let sides = seen.len() / 2;
        // (All its points and a fifth of what is between them.) Both sides are drawn: of each place the one that is farther out counts.
        let places: Vec<usize> = (0..sides).step_by(5).collect();
        let count = places.len();
        let found: Vec<(f32, usize)> = std::thread::scope(|s| {
            let parts: Vec<_> = places
                .chunks(count.div_ceil(4))
                .map(|c| {
                    let (near, grid) = (&near, &grid);
                    s.spawn(move || c.iter().map(|&i| (grid.under(near, seen[i]).min(grid.under(near, seen[i + sides])), i)).collect::<Vec<_>>())
                })
                .collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
        });
        self.under.clear();
        for (deep, i) in found {
            if deep > 0.0 {
                self.under.push((seen[i], deep));
                d.share += 1.0;
            }
            if deep > d.deep {
                (d.deep, d.at) = (deep, seen[i]);
            }
        }
        d.share /= count.max(1) as f32;
        Some(d)
    }
}

fn nearest(p: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let n = ab.cross(ac);
    let l = n.length_squared();
    if l > 1e-16 {
        let (v, w) = (ap.cross(ac).dot(n) / l, ab.cross(ap).dot(n) / l);
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            return ap.dot(n).abs() / l.sqrt();
        }
    }
    let on = |a: Vec3, b: Vec3| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        p.distance(a + ab * t)
    };
    on(a, b).min(on(b, c)).min(on(c, a))
}

/// The triangles by where they are.
struct Cells {
    from: Vec3,
    n: [usize; 3],
    of: Vec<Vec<u32>>,
}
impl Cells {
    const WIDE: f32 = 0.025;
    fn new(t: &[[Vec3; 3]], from: Vec3, to: Vec3) -> Self {
        let n = ((to - from) / Self::WIDE).ceil().max(Vec3::ONE).to_array().map(|v| v as usize);
        let mut s = Self { from, n, of: vec![vec![]; n[0] * n[1] * n[2]] };
        for (i, [a, b, c]) in t.iter().enumerate() {
            let (p, q) = (s.cell(a.min(*b).min(*c)), s.cell(a.max(*b).max(*c)));
            for z in p[2]..=q[2] {
                for y in p[1]..=q[1] {
                    for x in p[0]..=q[0] {
                        s.of[(z * n[1] + y) * n[0] + x].push(i as u32);
                    }
                }
            }
        }
        s
    }
    fn cell(&self, p: Vec3) -> [usize; 3] {
        let c = (p - self.from) / Self::WIDE;
        std::array::from_fn(|k| (c[k].max(0.0) as usize).min(self.n[k] - 1))
    }
    /// How far under the skin a place is; 0 outside.
    fn under(&self, t: &[[Vec3; 3]], p: Vec3) -> f32 {
        let c = self.cell(p);
        for r in 1..=4usize {
            let mut best = (f32::MAX, false);
            for z in c[2].saturating_sub(r)..(c[2] + r + 1).min(self.n[2]) {
                for y in c[1].saturating_sub(r)..(c[1] + r + 1).min(self.n[1]) {
                    for x in c[0].saturating_sub(r)..(c[0] + r + 1).min(self.n[0]) {
                        for i in &self.of[(z * self.n[1] + y) * self.n[0] + x] {
                            let [a, b, c] = t[*i as usize];
                            let d = nearest(p, [a, b, c]);
                            // (Of an edge's two sides either may say so: then it is looked at properly.)
                            let behind = (b - a).cross(c - a).dot(p - a) < 0.0;
                            if d < best.0 - 1e-5 {
                                best = (d, behind);
                            } else if d < best.0 + 1e-5 {
                                best.1 |= behind;
                            }
                        }
                    }
                }
            }
            if best.0 < r as f32 * Self::WIDE {
                return if best.1 && inside(t, p) { best.0 } else { 0.0 };
            }
        }
        // (Nothing near: far outside, or in the very middle.)
        if inside(t, p) { 0.1 } else { 0.0 }
    }
}

/// Inside is where the surface goes round it, however many pieces that is in.
fn inside(t: &[[Vec3; 3]], p: Vec3) -> bool {
    let mut round = 0.0;
    for [a, b, c] in t {
        // (The solid angle it is seen under.)
        let (x, y, z) = (*a - p, *b - p, *c - p);
        let (l, m, n) = (x.length(), y.length(), z.length());
        round += 2.0 * x.dot(y.cross(z)).atan2(l * m * n + x.dot(y) * n + y.dot(z) * l + z.dot(x) * m);
    }
    round.abs() > std::f32::consts::TAU
}
