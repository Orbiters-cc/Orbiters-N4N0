//! The small copy of a picture that Unity's import left in the project's `Library`: it is there in a millisecond or two, where the
//! file itself takes up to half a second. The avatar's first picture is made of these ([`super::quick`]).
use super::*;
use anyhow::bail;
use image::RgbaImage;
use std::path::Path;

/// How Unity keeps the pixels: its `TextureFormat`.
#[derive(Clone, Copy, PartialEq)]
enum Pixels {
    Rgb,
    Rgba,
    Argb,
    Bgra,
    Red,
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl Pixels {
    fn of(format: usize) -> Result<Self> {
        Ok(match format {
            3 => Self::Rgb,
            4 => Self::Rgba,
            5 => Self::Argb,
            10 => Self::Bc1,
            12 => Self::Bc3,
            14 => Self::Bgra,
            25 => Self::Bc7,
            26 => Self::Bc4,
            27 => Self::Bc5,
            63 => Self::Red,
            n => bail!("imported as format {n}"),
        })
    }

    /// The bytes of a pixel, or of a block of 4 by 4.
    fn step(self) -> (usize, bool) {
        match self {
            Self::Red => (1, false),
            Self::Rgb => (3, false),
            Self::Rgba | Self::Argb | Self::Bgra => (4, false),
            Self::Bc1 | Self::Bc4 => (8, true),
            Self::Bc3 | Self::Bc5 | Self::Bc7 => (16, true),
        }
    }

    fn bytes(self, (w, h): (usize, usize)) -> usize {
        let (step, blocks) = self.step();
        step * if blocks { w.div_ceil(4) * h.div_ceil(4) } else { w * h }
    }

    fn pixel(self, b: &[u8]) -> [u8; 4] {
        match self {
            Self::Red => [b[0], b[0], b[0], 255],
            Self::Rgb => [b[0], b[1], b[2], 255],
            Self::Argb => [b[1], b[2], b[3], b[0]],
            Self::Bgra => [b[2], b[1], b[0], b[3]],
            _ => [b[0], b[1], b[2], b[3]],
        }
    }

    fn block(self, b: &[u8]) -> [[u8; 4]; 16] {
        match self {
            Self::Bc7 => b.try_into().map(bc7::block).unwrap_or([[0; 4]; 16]),
            Self::Bc1 => std::array::from_fn(|i| {
                let [r, g, b, _] = frames::colour(b, i, true);
                [r, g, b, 255]
            }),
            Self::Bc3 => std::array::from_fn(|i| {
                let [r, g, bl, _] = frames::colour(&b[8..], i, false);
                [r, g, bl, frames::alpha(b, i)]
            }),
            Self::Bc5 => std::array::from_fn(|i| [frames::alpha(b, i), frames::alpha(&b[8..], i), 0, 255]),
            _ => std::array::from_fn(|i| {
                let v = frames::alpha(b, i);
                [v, v, v, 255]
            }),
        }
    }
}

/// Whether the import left the picture's colours as its file has them; what is made of the file itself knows nothing else.
pub(super) fn is_as_its_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::read_to_string(prefab::meta_path(path)) else { return false };
    let says = |k: &str| meta.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix(": "));
    let is = |k: &str, v: &str| says(k).is_none_or(|x| x == v);
    let see_through = || {
        use image::ImageDecoder as _;
        image::ImageReader::open(path).ok().and_then(|r| r.with_guessed_format().ok()?.into_decoder().ok()).is_none_or(|d| d.color_type().has_alpha())
    };
    is("convertToNormalMap", "0") && is("flipGreenChannel", "0") && is("swizzle", "50462976") && !is_from_grey(says("alphaUsage")) && (is("alphaUsage", "1") || !see_through())
}

fn is_from_grey(alpha: Option<&str>) -> bool {
    alpha == Some("2")
}

/// The picture the import wrote to `file`, in the smallest of its sizes that has `side` pixels.
pub(super) fn small(file: &Path, side: u32) -> Result<RgbaImage> {
    let a = scene::artifact::Artifact::open(file, "", 1 << 30)?;
    let (v, at, there) = a.picture()?;
    let n = |k: &str| v.get(k).as_i64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let (w, h) = (n("m_Width"), n("m_Height"));
    ensure!((1..=16384).contains(&w) && (1..=16384).contains(&h), "imported as {w}x{h}");
    let how = Pixels::of(n("m_TextureFormat"))?;
    let size = |l: usize| ((w >> l).max(1), (h >> l).max(1));
    let level = (0..n("m_MipCount").clamp(1, 15)).rev().find(|&l| size(l).0.max(size(l).1) >= side as usize).unwrap_or(0);
    let before: usize = (0..level).map(|l| how.bytes(size(l))).sum();
    let (w, h) = size(level);
    let len = how.bytes((w, h));
    // (None there: it streams from another file.)
    ensure!((before + len) as u64 <= there, "imported without its pixels");
    let bytes = a.bytes(at + before as u64, len)?;
    let mut all = vec![0; w * h * 4];
    let (step, blocks) = how.step();
    // Unity's first row is the lowest.
    let row = |y: usize| (h - 1 - y) * w * 4;
    if blocks {
        for (k, b) in bytes.chunks_exact(step).enumerate() {
            let (x, y) = (k % w.div_ceil(4) * 4, k / w.div_ceil(4) * 4);
            for (i, p) in how.block(b).iter().enumerate() {
                let (x, y) = (x + i % 4, y + i / 4);
                if x < w && y < h {
                    all[row(y) + x * 4..][..4].copy_from_slice(p);
                }
            }
        }
    } else {
        for (y, line) in bytes.chunks_exact(w * step).enumerate() {
            for (to, b) in all[row(y)..][..w * 4].chunks_exact_mut(4).zip(line.chunks_exact(step)) {
                to.copy_from_slice(&how.pixel(b));
            }
        }
    }
    // A bump map is kept in two of its colours, whichever: its file has all three (Unity's `UnpackNormalmapRGorAG`).
    if matches!(n("m_LightmapFormat"), 3 | 4) {
        for p in all.chunks_exact_mut(4) {
            let x = (u32::from(p[0]) * u32::from(p[3]) / 255) as u8;
            let [a, b] = [x, p[1]].map(|v| f32::from(v) / 127.5 - 1.);
            let z = (1. - a * a - b * b).max(0.).sqrt();
            p.copy_from_slice(&[x, p[1], ((z + 1.) * 127.5) as u8, 255]);
        }
    }
    let (mut w, mut h) = (w as u32, h as u32);
    while w.max(h) >= side * 2 {
        (all, w, h) = orbiters_character::pictures::half_size(&all, w, h);
    }
    RgbaImage::from_raw(w, h, all).context("an imported picture cut short")
}
