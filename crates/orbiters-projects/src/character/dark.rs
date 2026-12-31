//! A shader nobody here knows is shown by the picture most likely to be its own. Where that comes out black, and the shader's file
//! names something that does not, that is shown: an eye is never a black ball only because its iris is called something else.
use super::*;

/// What else such a material may be shown by, the likeliest first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Instead {
    pub picture: Option<String>,
    pub tiling: [f32; 2],
    pub offset: [f32; 2],
    /// As the Inspector shows it, and linear of one that glows.
    pub color: [f32; 4],
    /// It lights what is there, and does not take its place.
    pub glows: bool,
}

/// As bright (linear) is black still, and as much of what one sees must be brighter to be something.
const BLACK: f32 = 0.02;
const SOME: f32 = 0.03;
const SIDE: u32 = 1024;

/// Pictures of the character that were looked at, by their place in it.
pub(super) type Seen = HashMap<usize, Option<(Vec<u8>, (u32, u32))>>;

pub(super) fn settle(c: &mut Character, dark: Vec<(usize, Vec<Instead>)>, loader: &mut Loader, pictures: &mut Seen) -> Result<()> {
    // (One that does not hold together is refused in a moment, and why is said there.)
    if dark.is_empty() || c.check().is_err() {
        return Ok(());
    }
    for (at, others) in dark {
        loader.limits.check("looking at what came out black")?;
        let m = &c.materials[at];
        let own = m.picture.and_then(|p| looked(pictures, c, p));
        if m.emission.iter().any(|v| *v > BLACK) || (m.picture.is_some() && own.is_none()) || seen(c, at, own, linear(m.color), m.tiling, m.offset) > SOME {
            continue;
        }
        let placed = (m.pictures().next().is_some()).then_some((m.tiling, m.offset));
        for o in others {
            // (All pictures of a material are placed alike here: a glow is not worth moving what it lies on.)
            if o.glows && placed.is_some_and(|p| p != (o.tiling, o.offset)) {
                continue;
            }
            let path = o.picture.as_ref().map(|g| loader.assets.path(g));
            // (It is made anew when that file changes.)
            loader.files.extend(path.iter().flatten().cloned());
            let made = match path {
                None => None,
                Some(path) => match path.and_then(|p| picture(&p, loader.limits)) {
                    Some(made) => Some(made),
                    None => continue,
                },
            };
            let pixels = made.as_ref().map(|p| (p.as_raw().as_slice(), p.dimensions()));
            if seen(c, at, pixels, if o.glows { o.color } else { linear(o.color) }, o.tiling, o.offset) <= SOME {
                continue;
            }
            let picture = match made {
                None => None,
                Some(img) => {
                    c.pictures.push(paint::encoded(&img, SIDE)?);
                    let (at, size) = (c.pictures.len() - 1, img.dimensions());
                    pictures.insert(at, Some((img.into_raw(), size)));
                    Some(at)
                }
            };
            let m = &mut c.materials[at];
            if o.glows {
                (m.emission, m.emission_picture) = ([0, 1, 2].map(|i| o.color[i]), picture);
                (m.tiling, m.offset) = (o.tiling, o.offset);
            } else {
                (m.picture, m.tiling, m.offset) = (picture, o.tiling, o.offset);
                m.color = [o.color[0], o.color[1], o.color[2], m.color[3]];
            }
            break;
        }
    }
    Ok(())
}

/// One of its pictures, as it is seen: looked into once.
pub(super) fn looked<'a>(pictures: &'a mut Seen, c: &Character, picture: usize) -> Option<(&'a [u8], (u32, u32))> {
    let made = pictures.entry(picture).or_insert_with(|| orbiters_character::stage::decoded(&c.pictures[picture].data, u32::MAX));
    made.as_ref().map(|(pixels, size)| (pixels.as_slice(), *size))
}

fn linear(c: [f32; 4]) -> [f32; 4] {
    let l = scene::material::srgb_to_linear;
    [l(c[0]), l(c[1]), l(c[2]), c[3]]
}

fn picture(path: &std::path::Path, limits: &Limits) -> Option<image::RgbaImage> {
    let img = scene::texture::decode(path, limits.max_texture_bytes).ok().filter(|i| i.width() > 0 && i.height() > 0)?;
    let k = SIDE as f32 / img.width().max(img.height()) as f32;
    Some(if k < 1. { scene::texture::thumbnail(&img, ((img.width() as f32 * k) as u32).max(1), ((img.height() as f32 * k) as u32).max(1)) } else { img })
}

/// How much of what a material is on is not black with this picture and colour (linear): of 1.
fn seen(c: &Character, material: usize, picture: Option<(&[u8], (u32, u32))>, tint: [f32; 4], tiling: [f32; 2], offset: [f32; 2]) -> f32 {
    let (mut bright, mut all) = (0., 0.);
    soft::places(c, material, |uv, size| {
        let at = picture.map_or([1.; 3], |(pixels, side)| {
            let i = soft::texel(uv, tiling, offset, side);
            [0, 1, 2].map(|k| pixels.get(i + k).map_or(1., |v| scene::material::srgb_to_linear(f32::from(*v) / 255.)))
        });
        all += size;
        if (0..3).any(|k| at[k] * tint[k] > BLACK) {
            bright += size;
        }
    });
    if all > 0. { bright / all } else { 1. }
}
