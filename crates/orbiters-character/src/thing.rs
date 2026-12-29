//! Any mesh as something held, worn or lying about: modelled here in code, a cloth that is another shape every frame, or a
//! model a person brings along ([`crate::model_file`]), whose size, origin and direction nobody knows.
use crate::pictures::{self, Level};
use crate::rig::Part;
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Rows from the top, four bytes a pixel, sRGB. uv (0, 0) is the top left corner, as in glTF.
pub struct Picture {
    pub(crate) id: u64,
    /// With all its smaller sizes, so that nothing is left to work out where it is drawn.
    pub(crate) levels: Vec<Level>,
}
impl Picture {
    /// None where the bytes are not that many pixels.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Arc<Self>> {
        let right = width > 0 && height > 0 && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4;
        right.then(|| Arc::new(Self { id: fresh(), levels: pictures::levels(rgba, (width, height)) }))
    }
}

#[derive(Clone)]
pub struct Material {
    /// Linear; multiplies the picture and the vertices' colors.
    pub color: Vec4,
    pub picture: Option<Arc<Picture>>,
    pub metal: f32,
    /// 0 mirror, 1 chalk.
    pub rough: f32,
    pub glow: Vec3,
    /// Where the picture is clearer than this there is nothing.
    pub cut: f32,
    /// Short soft hair: light at the edges, no hard shade.
    pub plush: f32,
}
impl Default for Material {
    fn default() -> Self {
        Self { color: Vec4::ONE, picture: None, metal: 0.0, rough: 0.8, glow: Vec3::ZERO, cut: 0.0, plush: 0.0 }
    }
}

impl std::fmt::Debug for Mesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "mesh {} of {} triangles", self.id, self.indices.len() / 3)
    }
}
/// Built from `Mesh::default()` or a copy; `new` makes it ready to be drawn.
#[derive(Clone, Default)]
pub struct Mesh {
    pub(crate) id: u64,
    /// Another number for other corners' neighbours: a mesh that only moves keeps it.
    pub(crate) web: u64,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// One for each vertex, or none.
    pub uvs: Vec<Vec2>,
    /// Linear. One for each vertex, or none.
    pub colors: Vec<Vec4>,
    /// Triangles. Which way round does not matter.
    pub indices: Vec<u32>,
    /// Which triangles (their indices) have which material.
    pub parts: Vec<(Range<u32>, usize)>,
    pub materials: Vec<Material>,
    pub(crate) box_: [Vec3; 2],
}
impl Mesh {
    /// Fills in what is missing (normals, one part) and drops triangles that point nowhere.
    pub fn new(mut self) -> Arc<Self> {
        let n = self.positions.len();
        if self.materials.is_empty() {
            self.materials.push(Material::default());
        }
        if self.parts.is_empty() {
            self.parts.push((0..self.indices.len() as u32, 0));
        }
        for i in self.indices.chunks_mut(3) {
            if i.len() < 3 || i.iter().any(|k| *k as usize >= n) {
                i.fill(0);
            }
        }
        let (count, stuffs) = (self.indices.len() as u32 / 3 * 3, self.materials.len());
        for (r, m) in &mut self.parts {
            *r = r.start.min(count)..r.end.min(count);
            *m = (*m).min(stuffs - 1);
        }
        for p in &mut self.positions {
            if !p.is_finite() {
                *p = Vec3::ZERO;
            }
        }
        if self.normals.len() != n {
            self.normals = vec![Vec3::ZERO; n];
            for t in self.indices.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|k| self.positions[k as usize]);
                let f = (b - a).cross(c - a);
                for k in t {
                    self.normals[*k as usize] += f;
                }
            }
        }
        for v in &mut self.normals {
            *v = v.normalize_or(Vec3::Y);
        }
        if self.uvs.len() != n {
            self.uvs.clear();
        }
        if self.colors.len() != n {
            self.colors.clear();
        }
        let mut it = self.indices.iter().map(|k| self.positions[*k as usize]);
        let first = it.next().unwrap_or(Vec3::ZERO);
        self.box_ = it.fold([first; 2], |[a, b], p| [a.min(p), b.max(p)]);
        self.id = fresh();
        self.web = self.id;
        Arc::new(self)
    }
    /// Its corners are elsewhere now; it has as many, and the same triangles.
    pub(crate) fn moved(&mut self) {
        self.id = fresh();
    }
    /// Lowest and highest corner of what the triangles use.
    pub fn bounds(&self) -> [Vec3; 2] {
        self.box_
    }
    /// The first thing a ray meets: how far (in lengths of `dir`), and the surface's direction there, toward the ray.
    pub fn hit(&self, from: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let mut best: Option<(f32, Vec3)> = None;
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|k| self.positions[k as usize]);
            let (e, f) = (b - a, c - a);
            let p = dir.cross(f);
            let det = e.dot(p);
            if det.abs() < 1e-12 {
                continue;
            }
            let s = from - a;
            let u = s.dot(p) / det;
            let q = s.cross(e);
            let v = dir.dot(q) / det;
            let far = f.dot(q) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0 && best.is_none_or(|b| far < b.0) {
                let n = e.cross(f).normalize_or(-dir);
                best = Some((far, if n.dot(dir) > 0.0 { -n } else { n }));
            }
        }
        best
    }
}

/// A model of any size, origin and direction made one to hold: centered, its longest way upright, its front to +z. The
/// stage is left-handed: a file of a right-handed kind (glTF) needs its x turned round when it is read, or its writing
/// is mirrored.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// Turns the model, about its middle.
    pub turn: Quat,
    pub size: f32,
    /// The model's middle, in its own space.
    pub middle: Vec3,
    /// Half its sides once fitted.
    pub half: Vec3,
}
impl Fit {
    /// `long`: what its longest side becomes. `wide`: what its second longest side may be at most; round things would be
    /// too thick for the arms otherwise.
    pub fn new(mesh: &Mesh, long: f32, wide: f32) -> Self {
        let [a, b] = mesh.bounds();
        let s = (b - a).max(Vec3::splat(1e-9));
        let top = s.max_element();
        // Models stand on y and look along +z, as glTF wants it. What is about as tall as long stays as it stands: a teddy
        // bear with its arms out. What lies along z has its head there (an animal, a fish): up with it, belly to the
        // viewer. What lies along x is seen from its side: up with that end, still from its side.
        let turn = if s.y >= top * 0.8 {
            Quat::IDENTITY
        } else if s.z >= s.x {
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        } else {
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
        };
        let around = turn * s;
        let around = around.abs();
        let second = around.element_sum() - around.max_element() - around.min_element();
        let size = (long / top).min(wide / second.max(1e-9));
        Self { turn, size, middle: (a + b) * 0.5, half: around * size * 0.5 }
    }
    /// The model with that built in, so that everything else can count on it.
    pub fn apply(&self, m: &Mesh) -> Arc<Mesh> {
        Mesh {
            // Not by the matrix: a small model far from its origin would lose what digits it has.
            positions: m.positions.iter().map(|p| self.turn * (*p - self.middle) * self.size).collect(),
            normals: m.normals.iter().map(|n| self.turn * *n).collect(),
            uvs: m.uvs.clone(),
            colors: m.colors.clone(),
            indices: m.indices.clone(),
            parts: m.parts.clone(),
            materials: m.materials.clone(),
            ..Mesh::default()
        }
        .new()
    }
}

/// Something soft pressed in: around `at`, as far as `reach`, the surface goes along `push`. In the mesh's space.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dent {
    pub at: Vec3,
    pub push: Vec3,
    pub reach: f32,
}
/// A part of it turned: what lies beyond `at` in direction `out` turns about `at` by `turn` (axis times radians), all of
/// it from `soft` on. In the mesh's space. Later ones turn what the earlier have moved.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bend {
    pub at: Vec3,
    pub out: Vec3,
    pub turn: Vec3,
    pub soft: f32,
}

/// The key of a thing that says its own, apart from the meshes' own.
pub(crate) fn own_key(key: u64) -> u64 {
    key | 1 << 63
}

#[derive(Clone, Debug)]
pub struct MeshProp {
    pub mesh: Arc<Mesh>,
    /// Where the mesh's origin is, how it is turned, how large it is.
    pub pos: Vec3,
    pub turn: Quat,
    pub size: Vec3,
    pub color: Vec3,
    /// 0 is not drawn, only made ready: have a large one there from the start of an act, or its first picture is late.
    pub opacity: f32,
    /// Worn: `pos` and `turn` are then measured from this part of the body, in the character's axes, and go with it.
    pub on: Option<Part>,
    /// Two frames that fade into each other have the same thing when this is the same: it then stays solid. A mesh made
    /// anew every frame needs a number of its own here.
    pub key: u64,
    pub dents: [Dent; 4],
    pub bends: [Bend; 4],
}
impl MeshProp {
    pub fn new(mesh: &Arc<Mesh>, pos: Vec3, turn: Quat) -> Self {
        Self {
            mesh: mesh.clone(),
            pos,
            turn,
            size: Vec3::ONE,
            color: Vec3::ONE,
            opacity: 1.0,
            on: None,
            key: mesh.id,
            dents: Default::default(),
            bends: Default::default(),
        }
    }
    pub fn worn(mut self, on: Part) -> Self {
        self.on = Some(on);
        self
    }
    pub fn keyed(mut self, key: u64) -> Self {
        self.key = own_key(key);
        self
    }
    pub(crate) fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.size, self.turn, self.pos)
    }
    pub(crate) fn same(&self, o: &Self) -> bool {
        self.key == o.key && self.on == o.on
    }
    /// On its way from here to `o`, one and the same thing.
    pub(crate) fn toward(&self, o: &Self, t: f32) -> Self {
        let mut r = o.clone();
        r.pos = self.pos.lerp(o.pos, t);
        r.turn = self.turn.slerp(o.turn, t);
        r.size = self.size.lerp(o.size, t);
        r.color = self.color.lerp(o.color, t);
        r.opacity = self.opacity + (o.opacity - self.opacity) * t;
        for (d, a) in r.dents.iter_mut().zip(&self.dents) {
            // A dent only one of them has grows or goes where it is.
            if a.reach > 0.0 && d.reach > 0.0 {
                d.at = a.at.lerp(d.at, t);
                d.reach = a.reach + (d.reach - a.reach) * t;
                d.push = a.push.lerp(d.push, t);
            } else if a.reach > 0.0 {
                *d = Dent { push: a.push * (1.0 - t), ..*a };
            } else {
                d.push *= t;
            }
        }
        for (b, a) in r.bends.iter_mut().zip(&self.bends) {
            b.turn = a.turn.lerp(b.turn, t);
            if a.soft > 0.0 && b.soft <= 0.0 {
                *b = Bend { turn: a.turn * (1.0 - t), ..*a };
            }
        }
        r
    }
    /// Where a point of the mesh is once bent and pressed in, in the mesh's space: as the graphics card does it.
    pub fn shaped(&self, mut p: Vec3) -> Vec3 {
        for b in self.bends.iter().filter(|b| b.soft > 0.0) {
            let k = crate::anim::smooth((p - b.at).dot(b.out) / b.soft);
            p = b.at + Quat::from_scaled_axis(b.turn * k) * (p - b.at);
        }
        let q = p;
        for d in self.dents.iter().filter(|d| d.reach > 0.0) {
            p += d.push * (-(q - d.at).length_squared() / (d.reach * d.reach)).exp();
        }
        p
    }
}

/// Axes to a turn, whatever they are.
pub fn turn_of(x: Vec3, y: Vec3) -> Quat {
    let y = y.normalize_or(Vec3::Y);
    let x = (x - y * x.dot(y)).normalize_or(y.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block(at: Vec3, s: Vec3) -> Mesh {
        let positions = (0..8).map(|i| at + s * Vec3::new((i & 1) as f32 - 0.5, (i >> 1 & 1) as f32 - 0.5, (i >> 2 & 1) as f32 - 0.5)).collect();
        let indices = vec![0, 1, 2, 1, 3, 2, 4, 6, 5, 5, 6, 7, 0, 4, 1, 1, 4, 5, 2, 3, 6, 3, 7, 6, 0, 2, 4, 2, 6, 4, 1, 5, 3, 3, 5, 7];
        Mesh { positions, indices, ..Mesh::default() }
    }
    #[test]
    fn any_model_ends_upright_and_centered() {
        for (s, up) in [(Vec3::new(1.0, 2.0, 0.5), Vec3::Y), (Vec3::new(30.0, 40.0, 120.0), Vec3::Z), (Vec3::new(0.012, 0.002, 0.003), Vec3::X)] {
            let m = block(Vec3::new(400.0, -3.0, 7.0) * s, s).new();
            let f = Fit::new(&m, 0.6, 0.5);
            let [a, b] = f.apply(&m).bounds();
            assert!((a + b).length() < 1e-3, "middle {a} {b}");
            assert!((b.y - a.y - 0.6).abs() < 1e-3, "height {}", b.y - a.y);
            assert!((f.turn * up - Vec3::Y).length() < 1e-4);
            assert!((b - a - f.half * 2.0).length() < 1e-3);
        }
    }
    #[test]
    fn a_ball_is_not_too_thick() {
        let m = block(Vec3::ZERO, Vec3::splat(9.0)).new();
        assert!((Fit::new(&m, 0.6, 0.3).half.y - 0.15).abs() < 1e-4);
    }
    #[test]
    fn a_ray_finds_the_near_side() {
        let m = block(Vec3::ZERO, Vec3::ONE).new();
        let (d, n) = m.hit(Vec3::new(0.1, 0.1, 3.0), -Vec3::Z).unwrap();
        assert!((d - 2.5).abs() < 1e-4 && (n - Vec3::Z).length() < 1e-4);
        assert!(m.hit(Vec3::new(2.0, 0.1, 3.0), -Vec3::Z).is_none());
    }
    #[test]
    fn broken_models_do_not_break_it() {
        let m = Mesh { positions: vec![Vec3::NAN, Vec3::X], indices: vec![0, 1, 9, 0], parts: vec![(0..99, 7)], ..Mesh::default() }.new();
        assert_eq!(m.parts, vec![(0..3, 0)]);
        assert!(Fit::new(&m, 0.6, 0.3).size.is_finite());
        assert!(Fit::new(&Mesh::default().new(), 0.6, 0.3).size.is_finite());
    }
}
