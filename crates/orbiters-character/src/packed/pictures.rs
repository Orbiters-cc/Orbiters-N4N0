//! An avatar's pictures: each small, for the first moment, and each as sharp as the engine draws it. JPEGs; what else is in a picture
//! (where one sees through it, how it shines) goes beside its colours, exact.
use super::limits;
use crate::format::*;
use crate::pictures::half_size;
use anyhow::{Context, Result, ensure};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, ImageReader};
use std::io::Cursor;

/// Longest sides. The engine draws no picture larger than the second.
pub const SMALL: u32 = 256;
pub const SHARP: u32 = 1024;
const SMALL_QUALITY: u8 = 80;
const SHARP_QUALITY: u8 = 90;
/// Of a JPEG with another picture beside it.
const APART: &[u8; 4] = b"N4AP";

/// What the engine reads of a picture besides its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fourth {
    /// No material shows it.
    Unused,
    /// Nothing: whatever is there is left out.
    Nothing,
    /// Where one sees through it. Colours there are nobody's to see.
    Clear,
    /// A number of its own, and the colours count everywhere.
    Number,
}

pub(super) fn fourths(c: &Character) -> Vec<Fourth> {
    let mut all = vec![Fourth::Unused; c.pictures.len()];
    let mut uses = |p: Option<usize>, how: Fourth| {
        if let Some(f) = p.and_then(|p| all.get_mut(p)) {
            *f = match (*f, how) {
                (Fourth::Unused, how) => how,
                (a, b) if a == b => a,
                _ => Fourth::Number,
            };
        }
    };
    for m in &c.materials {
        uses(m.picture, if m.alpha == Alpha::Opaque { Fourth::Nothing } else { Fourth::Clear });
        uses(m.normal_picture, Fourth::Nothing);
        uses(m.emission_picture, Fourth::Nothing);
        uses(m.surface_picture, Fourth::Number);
        m.rims.iter().for_each(|r| uses(r.picture, Fourth::Number));
    }
    all
}

/// Small and sharp. `None` where there is nothing to send: nobody shows it, or it cannot be read (the engine draws white then).
pub(super) fn made(p: &Picture, fourth: Fourth) -> Result<Option<[Vec<u8>; 2]>> {
    let Some((pixels, w, h)) = (fourth != Fourth::Unused).then(|| image::load_from_memory(&p.data).ok()).flatten().map(|i| {
        let i = i.into_rgba8();
        let (w, h) = i.dimensions();
        (i.into_raw(), w, h)
    }) else {
        return Ok(None);
    };
    ensure!(w > 0 && h > 0, "a picture of nothing");
    // As it is, where the engine would get the same: a JPEG is not made worse by a second one.
    let as_it_is = w.max(h) <= SHARP && image::guess_format(&p.data).is_ok_and(|f| f == ImageFormat::Jpeg) && p.data.len() <= limits::SHARP_BYTES as usize;
    let sharp = halved((pixels, w, h), SHARP);
    let data = if as_it_is { p.data.clone() } else { written(&sharp, fourth, SHARP_QUALITY)? };
    let small = written(&halved(sharp, SMALL), fourth, SMALL_QUALITY)?;
    Ok(Some([small, data]))
}

type Pixels = (Vec<u8>, u32, u32);

/// The engine's own way to make a picture smaller, so that it gets what it would have made.
fn halved(mut p: Pixels, most: u32) -> Pixels {
    while p.1.max(p.2) > most {
        p = half_size(&p.0, p.1, p.2);
    }
    p
}

fn written((pixels, w, h): &Pixels, fourth: Fourth, quality: u8) -> Result<Vec<u8>> {
    let whole = fourth == Fourth::Nothing || pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let filled = (fourth == Fourth::Clear && !whole).then(|| filled(pixels, *w, *h));
    let colours: Vec<u8> = filled.as_deref().unwrap_or(pixels).as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut jpeg = vec![];
    JpegEncoder::new_with_quality(&mut jpeg, quality).encode(&colours, *w, *h, ExtendedColorType::Rgb8)?;
    if whole {
        return Ok(jpeg);
    }
    let mut out = APART.to_vec();
    out.extend((jpeg.len() as u32).to_le_bytes());
    out.extend(jpeg);
    let beside: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
    PngEncoder::new_with_quality(&mut out, CompressionType::Default, FilterType::Adaptive).write_image(&beside, *w, *h, ExtendedColorType::L8)?;
    Ok(out)
}

/// The colours where nothing is seen taken from what is seen around them: otherwise a JPEG mixes one into the other along every edge.
fn filled(pixels: &[u8], w: u32, h: u32) -> Vec<u8> {
    // Each level half the last, every place the middle of what is known under it (its fourth number: whether anything is).
    let first = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| if p[3] > 0 { [f32::from(p[0]), f32::from(p[1]), f32::from(p[2]), 1.0] } else { [0.0; 4] })
        .collect::<Vec<_>>();
    let mut levels = vec![(first, w as usize, h as usize)];
    while let Some((p, w, h)) = levels.last().filter(|l| l.1.max(l.2) > 1) {
        let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
        let mut next = vec![[0f32; 4]; nw * nh];
        for (i, from) in p.iter().enumerate().filter(|(_, p)| p[3] > 0.0) {
            let to = &mut next[i / w / 2 * nw + i % w / 2];
            to.iter_mut().zip(from).for_each(|(a, b)| *a += b);
        }
        next.iter_mut().filter(|p| p[3] > 0.0).for_each(|p| *p = [p[0] / p[3], p[1] / p[3], p[2] / p[3], 1.0]);
        levels.push((next, nw, nh));
    }
    while let Some((below, bw, _)) = levels.pop() {
        let Some((p, w, _)) = levels.last_mut() else {
            return below.iter().zip(pixels.as_chunks::<4>().0).flat_map(|(c, p)| [c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, p[3]]).collect();
        };
        let w = *w;
        p.iter_mut().enumerate().filter(|(_, p)| p[3] == 0.0).for_each(|(i, p)| *p = below[i / w / 2 * bw + i % w / 2]);
    }
    pixels.to_vec()
}

/// All of them after one another, each with its length; nothing for one that is not sent.
pub(super) fn together(small: &[Option<[Vec<u8>; 2]>]) -> Vec<u8> {
    let mut out = vec![];
    for p in small {
        let bytes = p.as_ref().map_or(&[][..], |p| &p[0]);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    }
    out
}

pub(super) fn apart(mut b: &[u8], n: usize) -> Result<Vec<&[u8]>> {
    let mut out = vec![];
    for _ in 0..n {
        let (long, rest) = b.split_first_chunk::<4>().context("cut short")?;
        let (one, rest) = rest.split_at_checked(u32::from_le_bytes(*long) as usize).context("cut short")?;
        out.push(one);
        b = rest;
    }
    ensure!(b.is_empty(), "more pictures than it has");
    Ok(out)
}

/// The two parts of a picture whose fourth number is beside it.
fn parts(b: &[u8]) -> Result<Option<(&[u8], &[u8])>> {
    let Some(b) = b.strip_prefix(APART) else { return Ok(None) };
    let (long, b) = b.split_first_chunk::<4>().context("cut short")?;
    Ok(Some(b.split_at_checked(u32::from_le_bytes(*long) as usize).context("cut short")?))
}

/// How large it says it is, read before any of it is decoded.
fn said(b: &[u8], format: ImageFormat, most: u32) -> Result<(u32, u32)> {
    ensure!(image::guess_format(b)? == format, "another kind of picture");
    let (w, h) = ImageReader::with_format(Cursor::new(b), format).into_dimensions()?;
    ensure!((1..=most).contains(&w) && (1..=most).contains(&h), "a picture too large");
    Ok((w, h))
}

/// A picture that came, as the engine takes it. Only its first lines are looked at: [`pixels`] or the engine decodes it.
pub(super) fn whole(b: &[u8], linear: bool, most: u32) -> Result<Picture> {
    let (width, height) = match parts(b)? {
        None => said(b, ImageFormat::Jpeg, most)?,
        Some((jpeg, beside)) => {
            let size = said(jpeg, ImageFormat::Jpeg, most)?;
            ensure!(said(beside, ImageFormat::Png, most)? == size, "two parts of two sizes");
            size
        }
    };
    Ok(Picture { width, height, linear, data: b.into() })
}

type Decoded = (Vec<u8>, (u32, u32));

/// The pixels of a picture in two parts; `None` where it is a file like any other.
pub(crate) fn pixels(b: &[u8]) -> Option<Result<Decoded>> {
    let both = parts(b).transpose()?;
    Some(both.and_then(|(jpeg, beside)| {
        let size = said(jpeg, ImageFormat::Jpeg, SHARP)?;
        let read = |b: &[u8], format| -> Result<image::DynamicImage> {
            let mut r = ImageReader::with_format(Cursor::new(b), format);
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(32 << 20);
            r.limits(limits);
            Ok(r.decode()?)
        };
        ensure!(said(beside, ImageFormat::Png, SHARP)? == size, "two parts of two sizes");
        let (colours, beside) = (read(jpeg, ImageFormat::Jpeg)?.into_rgb8(), read(beside, ImageFormat::Png)?.into_luma8());
        ensure!(colours.dimensions() == size && beside.dimensions() == size, "not as large as it says");
        Ok((colours.as_raw().as_chunks::<3>().0.iter().zip(beside.as_raw()).flat_map(|(c, a)| [c[0], c[1], c[2], *a]).collect(), size))
    }))
}
