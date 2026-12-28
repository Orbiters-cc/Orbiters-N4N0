//! A person's own model as this program keeps it: one file of its own with everything that is seen of it, so that it is there
//! again when the file it came from, or a picture beside that one, is gone. What it is called and which one it is can be told
//! without reading all of it ([`about`]).
use crate::thing::{Material, Mesh, Picture};
use anyhow::{Context, ensure};
use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// Another one is not read, and is as good as none.
const VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"ORBKEPT\0";
/// The most such a file holds.
const MOST_BYTES: u64 = 256 << 20;
const LONGEST_NAME: usize = 400;
/// Before the name: the magic, the version, the mark, how long the name is, and how long what follows the name.
const HEAD: usize = 8 + 4 + 8 + 2 + 8;

/// Which model it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// The name of the file it was read from.
    pub name: String,
    /// `Plush::mark`.
    pub mark: u64,
}

#[derive(Serialize, Deserialize)]
struct Body {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    colors: Vec<Vec4>,
    indices: Vec<u32>,
    parts: Vec<(Range<u32>, u32)>,
    stuffs: Vec<Stuff>,
    /// PNG.
    pictures: Vec<Vec<u8>>,
}
#[derive(Serialize, Deserialize)]
struct Stuff {
    color: Vec4,
    picture: Option<u32>,
    metal: f32,
    rough: f32,
    glow: Vec3,
    cut: f32,
    plush: f32,
}

/// The whole file. Takes some tenths of a second where there are large pictures.
pub fn write(mesh: &Mesh, about: &About) -> anyhow::Result<Vec<u8>> {
    let mut seen: Vec<Arc<Picture>> = vec![];
    let stuffs = mesh
        .materials
        .iter()
        .map(|m| {
            let picture = m.picture.as_ref().map(|p| {
                seen.iter().position(|s| s.id == p.id).unwrap_or_else(|| {
                    seen.push(p.clone());
                    seen.len() - 1
                }) as u32
            });
            Stuff { color: m.color, picture, metal: m.metal, rough: m.rough, glow: m.glow, cut: m.cut, plush: m.plush }
        })
        .collect();
    let pictures = seen
        .iter()
        .map(|p| {
            let (pixels, w, h) = p.levels.first().context("a picture of nothing")?;
            let mut png = vec![];
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            image::ImageEncoder::write_image(PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive), pixels, *w, *h, image::ExtendedColorType::Rgba8)?;
            Ok(png)
        })
        .collect::<anyhow::Result<_>>()?;
    let body = postcard::to_stdvec(&Body {
        positions: mesh.positions.clone(),
        normals: mesh.normals.clone(),
        uvs: mesh.uvs.clone(),
        colors: mesh.colors.clone(),
        indices: mesh.indices.clone(),
        parts: mesh.parts.iter().map(|(r, m)| (r.clone(), *m as u32)).collect(),
        stuffs,
        pictures,
    })?;
    let mut name = about.name.clone();
    while name.len() > LONGEST_NAME {
        name.pop();
    }
    let mut out = MAGIC.to_vec();
    out.extend(VERSION.to_le_bytes());
    out.extend(about.mark.to_le_bytes());
    out.extend((name.len() as u16).to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend(name.as_bytes());
    out.extend(body);
    Ok(out)
}

/// What the head says, and where the body begins.
fn head(from: &mut impl Read) -> anyhow::Result<(About, u64)> {
    let mut head = [0u8; HEAD];
    from.read_exact(&mut head)?;
    ensure!(head[..8] == *MAGIC, "not a kept model");
    let word = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| head[at + i]));
    ensure!(word(8) as u32 == VERSION, "of another version");
    let long = usize::from(u16::from_le_bytes([head[20], head[21]]));
    ensure!(long <= LONGEST_NAME, "a name too long");
    let mut name = vec![0; long];
    from.read_exact(&mut name)?;
    Ok((About { name: String::from_utf8(name)?, mark: word(12) }, word(22)))
}

/// Which model a file holds; none where there is none, or one that cannot be read back.
pub fn about(path: &Path) -> Option<About> {
    let mut file = std::fs::File::open(path).ok()?;
    let long = file.metadata().ok()?.len();
    let (about, body) = head(&mut file).ok()?;
    (long <= MOST_BYTES && long.checked_sub((HEAD + about.name.len()) as u64) == Some(body)).then_some(about)
}

/// The model again.
pub fn read(path: &Path) -> anyhow::Result<(About, Arc<Mesh>)> {
    ensure!(std::fs::metadata(path)?.len() <= MOST_BYTES, "too large");
    let bytes = std::fs::read(path)?;
    let mut rest = &bytes[..];
    let (about, long) = head(&mut rest)?;
    ensure!(rest.len() as u64 == long, "cut short");
    let b: Body = postcard::from_bytes(rest)?;
    let pictures = b
        .pictures
        .iter()
        .map(|p| {
            let image = image::load_from_memory_with_format(p, image::ImageFormat::Png)?.into_rgba8();
            let (w, h) = image.dimensions();
            Picture::new(w, h, image.into_raw()).context("a picture of nothing")
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let materials = b
        .stuffs
        .into_iter()
        .map(|s| Material { color: s.color, picture: s.picture.and_then(|i| pictures.get(i as usize).cloned()), metal: s.metal, rough: s.rough, glow: s.glow, cut: s.cut, plush: s.plush })
        .collect();
    let mesh = Mesh {
        positions: b.positions,
        normals: b.normals,
        uvs: b.uvs,
        colors: b.colors,
        indices: b.indices,
        parts: b.parts.into_iter().map(|(r, m)| (r, m as usize)).collect(),
        materials,
        ..Mesh::default()
    };
    ensure!(!mesh.indices.is_empty() && !mesh.positions.is_empty(), "nothing to see");
    Ok((about, mesh.new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acts::Plush;
    use glam::{vec2, vec3, vec4};

    fn brick() -> Arc<Mesh> {
        let picture = Picture::new(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 90]);
        let at = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 3.0, 0.0), vec3(0.3, 0.3, 0.7)];
        Mesh {
            positions: at.to_vec(),
            uvs: vec![vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.5, 1.0), vec2(0.2, 0.2)],
            indices: vec![0, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0],
            parts: vec![(0..6, 0), (6..12, 1)],
            materials: vec![
                Material { picture: picture.clone(), cut: 0.4, ..Material::default() },
                Material { picture, color: vec4(0.2, 0.4, 0.6, 1.0), metal: 0.7, ..Material::default() },
            ],
            ..Mesh::default()
        }
        .new()
    }

    #[test]
    fn a_kept_model_comes_back_as_it_was_and_a_spoilt_file_is_none() {
        let path = std::env::temp_dir().join(format!("orbiters-kept-{}-{:?}.model", std::process::id(), std::thread::current().id()));
        let mesh = brick();
        let mark = Plush::new(&mesh).mark();
        let is = About { name: "Teddy ♥.glb".into(), mark };
        let bytes = write(&mesh, &is).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(about(&path), Some(is.clone()));
        let (again, back) = read(&path).unwrap();
        assert_eq!((again, &back.positions, &back.normals, &back.uvs, &back.indices, &back.parts), (is.clone(), &mesh.positions, &mesh.normals, &mesh.uvs, &mesh.indices, &mesh.parts));
        let [a, b] = [0, 1].map(|i| back.materials[i].picture.clone().unwrap());
        assert!(a.id == b.id && a.levels[0] == mesh.materials[0].picture.as_ref().unwrap().levels[0], "one picture, kept once");
        assert_eq!((back.materials[0].cut, back.materials[1].metal, back.materials[1].color), (0.4, 0.7, vec4(0.2, 0.4, 0.6, 1.0)));
        assert_eq!(Plush::new(&back).mark(), mark, "it is known again");
        // Cut short, of another version, another file, none.
        let mut other = bytes.clone();
        other[8] = 9;
        for spoilt in [&bytes[..bytes.len() - 3], &bytes[..12], &other, b"solid"] {
            std::fs::write(&path, spoilt).unwrap();
            assert!(about(&path).is_none() && read(&path).is_err());
        }
        std::fs::remove_file(&path).unwrap();
        assert!(about(&path).is_none() && read(&path).is_err());
        // A name longer than is kept ends between two letters.
        let long = write(&mesh, &About { name: "é".repeat(500), mark: 1 }).unwrap();
        assert_eq!(head(&mut &long[..]).unwrap().0.name, "é".repeat(200));
    }
}
