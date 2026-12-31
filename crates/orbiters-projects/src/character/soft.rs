//! Whether a material that is mixed with what lies behind it is seen through, or only has soft edges. A faint shine over an eye must not
//! cover it; hair and fur whose picture is all or nothing but for a pixel at its edge look right cut out, and are drawn so.
use super::*;

/// A material that may be seen through.
pub(super) struct Maybe {
    pub material: usize,
    /// What it is if it is not.
    pub crisp: Alpha,
    /// Below this alpha its shader draws nothing of it.
    pub least: f32,
}

/// As many places of a material are looked at, and no fewer than one of each triangle.
const PLACES: f32 = 4096.;
/// Less than this is nothing, and as much is all.
const NOTHING: f32 = 0.01;
const ALL: f32 = 0.9;

/// Seen through is what is neither there nor gone over more than half of what one sees of it.
pub(super) fn settle(c: &mut Character, maybe: Vec<Maybe>, limits: &Limits) -> Result<()> {
    let _t = takes("    seen through or cut out");
    // (One that does not hold together is refused in a moment, and why is said there.)
    if maybe.is_empty() || c.check().is_err() {
        return Ok(());
    }
    let mut pictures = HashMap::<usize, Option<(Vec<u8>, (u32, u32))>>::new();
    for x in maybe {
        limits.check("looking at what is seen through")?;
        let m = &c.materials[x.material];
        let picture = match m.picture {
            Some(p) => pictures.entry(p).or_insert_with(|| orbiters_character::stage::decoded(&c.pictures[p].data, u32::MAX)).as_ref(),
            None => None,
        };
        let (between, all) = seen(c, x.material, picture);
        let m = &mut c.materials[x.material];
        if between > all {
            m.cutoff = x.least.clamp(0., 1.);
        } else {
            m.alpha = x.crisp;
        }
    }
    Ok(())
}

/// How much of what a material is on, in its triangles' size, is half there, and how much is all there.
fn seen(c: &Character, material: usize, picture: Option<&(Vec<u8>, (u32, u32))>) -> (f32, f32) {
    let m = &c.materials[material];
    let (mut between, mut all) = (0., 0.);
    places(c, material, |uv, size| {
        let there = picture.map_or(1., |(pixels, side)| pixels.get(texel(uv, m.tiling, m.offset, *side) + 3).map_or(1., |a| f32::from(*a) / 255.));
        match there * m.color[3] {
            ALL.. => all += size,
            NOTHING.. => between += size,
            _ => {}
        }
    });
    (between, all)
}

/// Where in the bytes of a picture so large the pixel at `uv` begins.
pub(super) fn texel(uv: Vec2, tiling: [f32; 2], offset: [f32; 2], (w, h): (u32, u32)) -> usize {
    // (Pictures' rows run down, Unity's v up.)
    let at = Vec2::new(uv.x * tiling[0] + offset[0], 1. - (uv.y * tiling[1] + offset[1]));
    let along = |x: f32, n: u32| ((x.rem_euclid(1.) * n as f32) as u32).min(n - 1);
    (along(at.y, h) * w + along(at.x, w)) as usize * 4
}

/// `each` place of what a material is on that is looked at: its UV, and how much of the triangles' size it stands for.
pub(super) fn places(c: &Character, material: usize, mut each: impl FnMut(Vec2, f32)) {
    let triangles = || {
        c.meshes.iter().flat_map(move |mesh| {
            let of = mesh.submeshes.iter().filter(move |s| s.material == material);
            of.flat_map(|s| mesh.indices[s.first as usize..(s.first + s.count) as usize].as_chunks::<3>().0).map(move |t| {
                let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
                (t.map(|i| mesh.uvs[i as usize]), (b - a).cross(c - a).length())
            })
        })
    };
    let whole: f32 = triangles().map(|t| t.1).filter(|s| s.is_finite()).sum();
    for ([a, b, c], size) in triangles().filter(|t| t.1.is_finite() && t.1 > 0.) {
        let n = (size / whole * PLACES).ceil().max(1.);
        for i in 0..n as u32 {
            // (Spread evenly, and the same each time.)
            let [mut x, mut y] = [0.754_877_7, 0.569_840_3].map(|k: f32| (0.5 + k * i as f32).fract());
            if x + y > 1. {
                (x, y) = (1. - x, 1. - y);
            }
            each(a + (b - a) * x + (c - a) * y, size / n);
        }
    }
}
