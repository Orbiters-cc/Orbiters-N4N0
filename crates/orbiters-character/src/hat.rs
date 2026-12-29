//! A person's own models, made into things that fit into a hat and onto a paw, for `magic-hat`: turned so that they come out of it on
//! end, and thinned out where they are far finer than they are seen. That takes up to some seconds: on a worker.
use crate::thing::{Mesh, MeshProp};
use glam::{Quat, Vec3, vec4};
use std::collections::HashMap;
use std::sync::Arc;

/// How many there can be.
pub const PLACES: usize = 3;
/// It is some hundred and fifty pixels large: more triangles than this are not seen, and are thinned out.
pub const TRIANGLES: usize = 20_000;
/// Its longest side, and at most the one after it.
const LONG: f32 = 0.33;
const WIDE: f32 = 0.25;

/// A model that is ready to come out of the hat.
pub struct Thing {
    /// Centered, as it lies in its file, small enough.
    pub mesh: Arc<Mesh>,
    /// How it comes out of the hat: its long way up.
    pub rises: Pose3,
    /// How it is shown on the paw: standing as its file has it, turned a little to be seen well.
    pub shown: Pose3,
    /// Another number for another model.
    pub key: u64,
}
/// A way to be turned, and what that comes to.
#[derive(Clone, Copy, Debug)]
pub struct Pose3 {
    pub turn: Quat,
    pub half: Vec3,
    /// How far under its middle a paw meets it.
    pub under: f32,
}

impl std::fmt::Debug for Thing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.mesh)
    }
}

impl Thing {
    /// None where it has no size.
    pub fn new(model: &Mesh) -> Option<Self> {
        let [a, b] = model.bounds();
        let s = b - a;
        if !s.is_finite() || s.max_element() <= 1e-9 {
            return None;
        }
        let thin = light(model);
        let model = thin.as_deref().unwrap_or(model);
        let (mid, mut sides) = ((a + b) * 0.5, s.to_array());
        sides.sort_by(f32::total_cmp);
        let size = (LONG / sides[2]).min(WIDE / sides[1].max(1e-9));
        let mut m = (*model).clone();
        m.positions.iter_mut().for_each(|p| *p = (*p - mid) * size);
        // What is white in a file is far too bright in the page's light.
        m.materials.iter_mut().for_each(|s| s.color *= vec4(0.46, 0.46, 0.46, 1.0));
        let mesh = m.new();
        // Something flat and round shows its face; something long comes out on end and is shown from its side.
        let flat = s.y < 0.42 * sides[2];
        let quarter = std::f32::consts::FRAC_PI_2;
        let (rises, shown) = if !flat {
            (Quat::IDENTITY, Quat::from_rotation_y(-0.30))
        } else if sides[1] > 0.62 * sides[2] {
            let up = Quat::from_rotation_x(quarter);
            (up, Quat::from_rotation_y(-0.25) * up)
        } else if s.z >= s.x {
            (Quat::from_rotation_x(-quarter), Quat::from_rotation_y(-0.95))
        } else {
            (Quat::from_rotation_z(quarter), Quat::from_rotation_y(0.55))
        };
        let pose = |turn: Quat| {
            let (mut half, mut under, mut low) = (Vec3::ZERO, f32::MAX, 0.0f32);
            for p in &mesh.positions {
                let p = turn * *p;
                half = half.max(p.abs());
                low = low.min(p.y);
                if p.x.abs() < 0.05 && p.z.abs() < 0.05 {
                    under = under.min(p.y);
                }
            }
            // Nothing over the paw, or only high up: it lies on its lowest edge.
            Pose3 { turn, half, under: if under < 0.35 * low { -under } else { -low } }
        };
        let every = (mesh.positions.len() / 1000).max(1);
        let colors = mesh.materials.iter().flat_map(|s| s.color.to_array());
        let key = crate::extras::mark_of(mesh.positions.iter().step_by(every).flat_map(|p| p.to_array()).chain(colors).chain([mesh.positions.len() as f32, mesh.indices.len() as f32]));
        Some(Self { rises: pose(rises), shown: pose(shown), mesh, key })
    }
    /// In the stage: its middle, how it is turned, how large.
    pub fn at(&self, at: Vec3, turn: Quat, size: f32) -> MeshProp {
        let mut p = MeshProp::new(&self.mesh, at, turn).keyed(900 + self.key % 1000);
        p.size = Vec3::splat(size);
        p
    }
}

/// One that is far finer than it is seen, thinned out; none: it may stay as it is.
pub fn light(model: &Mesh) -> Option<Arc<Mesh>> {
    (model.indices.len() / 3 > TRIANGLES).then(|| thinned(model, TRIANGLES).new())
}
/// The model with fewer triangles: what lies in one small cell becomes one point, unless it looks another way, or has another
/// place in the picture. The cells grow until it is light enough.
fn thinned(m: &Mesh, most: usize) -> Mesh {
    let [a, b] = m.bounds();
    let long = (b - a).max_element().max(1e-9);
    let mut cells = 220.0f32;
    loop {
        let out = gathered(m, a, long / cells);
        if out.indices.len() / 3 <= most || cells < 6.0 {
            return out;
        }
        cells *= 0.80;
    }
}
fn gathered(m: &Mesh, from: Vec3, cell: f32) -> Mesh {
    let mut of: HashMap<[i32; 6], u32> = HashMap::new();
    let mut out = Mesh::default();
    out.materials.clone_from(&m.materials);
    let mut many: Vec<f32> = vec![];
    let to: Vec<u32> = (0..m.positions.len())
        .map(|i| {
            let (p, n) = (m.positions[i], m.normals.get(i).copied().unwrap_or(Vec3::Y));
            let c = ((p - from) / cell).as_ivec3();
            let k = n.abs();
            let side = if k.x > k.y && k.x > k.z { 0 } else if k.y > k.z { 2 } else { 4 } + i32::from(if k.x > k.y && k.x > k.z { n.x } else if k.y > k.z { n.y } else { n.z } < 0.0);
            let uv = m.uvs.get(i).map_or([0, 0], |u| [(u.x * 24.0).floor() as i32, (u.y * 24.0).floor() as i32]);
            let at = *of.entry([c.x, c.y, c.z, side, uv[0], uv[1]]).or_insert_with(|| {
                out.positions.push(Vec3::ZERO);
                out.normals.push(Vec3::ZERO);
                out.uvs.extend(m.uvs.get(i));
                out.colors.extend(m.colors.get(i));
                many.push(0.0);
                many.len() as u32 - 1
            });
            out.positions[at as usize] += p - from;
            out.normals[at as usize] += n;
            many[at as usize] += 1.0;
            at
        })
        .collect();
    out.positions.iter_mut().zip(&many).for_each(|(p, n)| *p = from + *p / *n);
    out.normals.iter_mut().for_each(|n| *n = n.normalize_or(Vec3::Y));
    let mut seen = std::collections::HashSet::new();
    for (r, stuff) in &m.parts {
        let start = out.indices.len() as u32;
        for t in m.indices[r.start as usize..r.end as usize].chunks_exact(3) {
            let t = [t[0], t[1], t[2]].map(|i| to[i as usize]);
            let mut s = t;
            s.sort_unstable();
            if s[0] != s[1] && s[1] != s[2] && seen.insert(s) {
                out.indices.extend(t);
            }
        }
        out.parts.push((start..out.indices.len() as u32, *stuff));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_file::read;
    use glam::vec3;
    fn folder() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hat-things-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// A box of these sides, far from its origin, `many` by `many` squares a side.
    fn block(sides: Vec3, many: u32) -> String {
        let mut s = String::from("o block\n");
        let mut n = 0;
        for f in 0..6 {
            for i in 0..=many {
                for j in 0..=many {
                    let (u, v) = (i as f32 / many as f32, j as f32 / many as f32);
                    let e = (f % 2) as f32;
                    let p = [vec3(e, u, v), vec3(u, e, v), vec3(u, v, e)][f / 2] * sides + vec3(900.0, -40.0, 7.0);
                    s += &format!("v {} {} {}\n", p.x, p.y, p.z);
                }
            }
            for i in 0..many {
                for j in 0..many {
                    let a = n + i * (many + 1) + j + 1;
                    s += &format!("f {} {} {} {}\n", a, a + 1, a + many + 2, a + many + 1);
                }
            }
            n += (many + 1) * (many + 1);
        }
        s
    }

    #[test]
    fn any_size_and_direction_fits_the_hat() {
        let d = folder();
        for (k, sides) in [vec3(1.0, 2.0, 1.0), vec3(4500.0, 1400.0, 1800.0), vec3(0.002, 0.0002, 0.0021), vec3(0.1, 0.1, 9.0), vec3(1.0, 0.0, 1.0)].into_iter().enumerate() {
            let p = d.join(format!("a_{k}.OBJ"));
            std::fs::write(&p, block(sides, 2)).unwrap();
            let t = Thing::new(&read(&p).unwrap()).unwrap_or_else(|| panic!("{sides}"));
            for q in [t.rises, t.shown] {
                assert!(q.half.max_element() <= LONG * 0.71 && q.half.max_element() > 0.05, "{sides} {q:?}");
                assert!(q.under >= 0.0 && q.under <= q.half.y + 1e-4, "{sides} {q:?}");
            }
            // It comes out on end.
            assert!(t.rises.half.y >= t.rises.half.x.max(t.rises.half.z) * 0.5 - 1e-4, "{sides} {:?}", t.rises);
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_heavy_one_is_thinned_and_keeps_its_shape() {
        let d = folder();
        let p = d.join("heavy.obj");
        // 6 sides of 130 by 130 squares: 202 800 triangles.
        std::fs::write(&p, block(vec3(1.0, 2.0, 1.0), 130)).unwrap();
        let clock = std::time::Instant::now();
        let m = read(&p).unwrap();
        assert_eq!(m.indices.len() / 3, 202_800);
        let t = Thing::new(&m).unwrap();
        println!("{} triangles in {:?}", t.mesh.indices.len() / 3, clock.elapsed());
        assert!((4_000..=TRIANGLES).contains(&(t.mesh.indices.len() / 3)));
        assert!((t.rises.half - vec3(0.25, 0.5, 0.25) * LONG).abs().max_element() < 0.004, "{:?}", t.rises);
        // The same as far as anyone sees: kept so, it is no other one the next time.
        let kept = Thing::new(&light(&m).unwrap()).unwrap();
        assert_eq!(kept.key, t.key);
        std::fs::remove_dir_all(d).unwrap();
    }
}
