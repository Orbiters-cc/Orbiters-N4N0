//! Pictures Unity keeps in its own files (`.asset`): one picture, or a stack of them that a shader plays as a film. An eye that
//! moves is often drawn so, and has no other picture. Only the frame asked for is read out of the file.
use super::*;
use anyhow::bail;
use image::RgbaImage;
use std::io::{Read as _, Seek as _, SeekFrom};

#[derive(Clone, Copy, PartialEq)]
enum Pixels {
    Rgb,
    Rgba,
    Bc1,
    Bc3,
    Bc7,
}

impl Pixels {
    fn bytes(self, w: usize, h: usize) -> usize {
        let blocks = w.div_ceil(4) * h.div_ceil(4);
        match self {
            Self::Rgb => w * h * 3,
            Self::Rgba => w * h * 4,
            Self::Bc1 => blocks * 8,
            Self::Bc3 | Self::Bc7 => blocks * 16,
        }
    }
}

/// Frame `frame` of the file, and whether its colours are sRGB.
pub(super) fn read(path: &std::path::Path, frame: u32) -> Result<(RgbaImage, bool)> {
    let mut file = std::fs::File::open(path)?;
    let mut head = vec![];
    file.by_ref().take(16 << 10).read_to_end(&mut head)?;
    const DATA: &[u8] = b"_typelessdata: ";
    let data = head.windows(DATA.len()).position(|w| w == DATA).context("a Unity picture without its pixels")? + DATA.len();
    let text = std::str::from_utf8(&head[..data])?;
    let n = |k: &str| text.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix(": ")?.trim().parse::<usize>().ok());
    let (w, h) = (n("m_Width").unwrap_or(0), n("m_Height").unwrap_or(0));
    ensure!((1..=8192).contains(&w) && (1..=8192).contains(&h), "a Unity picture of {w}x{h}");
    let depth = n("m_Depth").unwrap_or(1).max(1);
    let pixels = match (n("m_TextureFormat").or_else(|| n("m_Format").filter(|_| n("m_ColorSpace").is_none())), n("m_Format")) {
        (Some(3), _) | (None, Some(3 | 7)) => Pixels::Rgb,
        (Some(4), _) | (None, Some(4 | 8)) => Pixels::Rgba,
        (Some(10), _) | (None, Some(96 | 97)) => Pixels::Bc1,
        (Some(12), _) | (None, Some(100 | 101)) => Pixels::Bc3,
        (Some(25), _) | (None, Some(108 | 109)) => Pixels::Bc7,
        (a, b) => bail!("a Unity picture of format {}", a.or(b).unwrap_or(0)),
    };
    let one = n("image data").unwrap_or(0) / depth;
    let size = pixels.bytes(w, h);
    ensure!(one >= size, "a Unity picture cut short");
    let mut hex = vec![0; size * 2];
    file.seek(SeekFrom::Start((data + (frame as usize % depth) * one * 2) as u64))?;
    file.read_exact(&mut hex)?;
    let digit = |c: u8| (c as char).to_digit(16).context("a damaged Unity picture").map(|d| d as u8);
    let bytes = hex.chunks_exact(2).map(|c| Ok(digit(c[0])? << 4 | digit(c[1])?)).collect::<Result<Vec<u8>>>()?;
    let (bytes, pixels) = if pixels == Pixels::Bc7 { (whole(&bytes, w, h), Pixels::Rgba) } else { (bytes, pixels) };
    // Unity's first row is the lowest.
    let img = RgbaImage::from_fn(w as u32, h as u32, |x, y| image::Rgba(pixel(&bytes, pixels, w, x as usize, h - 1 - y as usize)));
    Ok((img, n("m_ColorSpace") != Some(0)))
}

/// Every pixel of a picture in BC7, its blocks read once.
fn whole(b: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; w * h * 4];
    for (k, b) in b.chunks_exact(16).enumerate() {
        let (x, y) = (k % w.div_ceil(4) * 4, k / w.div_ceil(4) * 4);
        for (i, p) in bc7::block(b.try_into().unwrap()).iter().enumerate() {
            let (x, y) = (x + i % 4, y + i / 4);
            if x < w && y < h {
                out[(y * w + x) * 4..][..4].copy_from_slice(p);
            }
        }
    }
    out
}

fn pixel(b: &[u8], how: Pixels, w: usize, x: usize, y: usize) -> [u8; 4] {
    let block = y / 4 * w.div_ceil(4) + x / 4;
    let at = y % 4 * 4 + x % 4;
    match how {
        Pixels::Rgb => {
            let i = (y * w + x) * 3;
            [b[i], b[i + 1], b[i + 2], 255]
        }
        Pixels::Rgba | Pixels::Bc7 => {
            let i = (y * w + x) * 4;
            [b[i], b[i + 1], b[i + 2], b[i + 3]]
        }
        Pixels::Bc1 => colour(&b[block * 8..], at, true),
        Pixels::Bc3 => {
            let b = &b[block * 16..];
            let [r, g, bl, _] = colour(&b[8..], at, false);
            [r, g, bl, alpha(b, at)]
        }
    }
}

/// One value of a block of 4 by 4 with two values and what lies between them.
pub(super) fn alpha(b: &[u8], at: usize) -> u8 {
    let (lo, hi) = (u32::from(b[0]), u32::from(b[1]));
    let bits = (0..6).fold(0u64, |a, i| a | u64::from(b[2 + i]) << (8 * i));
    let k = (bits >> (3 * at) & 7) as u32;
    let a = match k {
        0 => lo,
        1 => hi,
        _ if lo > hi => ((8 - k) * lo + (k - 1) * hi) / 7,
        6 => 0,
        7 => 255,
        _ => ((6 - k) * lo + (k - 1) * hi) / 5,
    };
    a as u8
}

/// One pixel of a block of 4 by 4 with two colours and what lies between them.
pub(super) fn colour(b: &[u8], at: usize, clear: bool) -> [u8; 4] {
    let c = [u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]])];
    let full = c.map(|c| {
        let (r, g, b) = (u32::from(c >> 11), u32::from(c >> 5 & 63), u32::from(c & 31));
        [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
    });
    let k = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) >> (2 * at) & 3;
    let mix = |a: u32, b: u32| {
        let v: [u8; 3] = std::array::from_fn(|i| ((a * full[0][i] + b * full[1][i]) / (a + b)) as u8);
        [v[0], v[1], v[2], 255]
    };
    match k {
        0 => mix(1, 0),
        1 => mix(0, 1),
        _ if clear && c[0] <= c[1] => if k == 2 { mix(1, 1) } else { [0; 4] },
        2 => mix(2, 1),
        _ => mix(1, 2),
    }
}
