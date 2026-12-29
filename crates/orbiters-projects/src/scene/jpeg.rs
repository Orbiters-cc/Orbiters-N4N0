//! A JPEG as the `image` crate writes it, to the byte, in a fraction of the time: someone waits for the avatar these pictures are of,
//! and what was kept before must stay what would be made now. Everything that is not worked out here (the head, with its tables) is
//! taken from that encoder itself, so there is one source of it.
//!
//! The transform is the one of `jfdctint.c`: this software is based in part on the work of the Independent JPEG Group.
use anyhow::{Context as _, Result};
use image::{codecs::jpeg::JpegEncoder, ExtendedColorType::Rgb8};

/// In what order the 64 numbers of a block are written.
#[rustfmt::skip]
const ZIGZAG: [u8; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10, 17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// `rgba` (its alpha is left out) as a JPEG.
pub fn encode(rgba: &image::RgbaImage, quality: u8) -> Result<Vec<u8>> {
    let (w, h) = rgba.dimensions();
    if let Some(tables) = Tables::of(w, h, quality) {
        return Ok(tables.write(rgba));
    }
    let rgb: Vec<u8> = rgba.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut bytes = vec![];
    JpegEncoder::new_with_quality(&mut bytes, quality).encode(&rgb, w, h, Rgb8).context("a JPEG")?; // i18n: not shown (the log)
    Ok(bytes)
}

/// How many bits, and which.
type Code = (u8, u16);

struct Tables {
    head: Vec<u8>,
    /// Of brightness, and of colour.
    quant: [[f32; 64]; 2],
    /// Of the first number of a block, and of the others.
    codes: [[[Code; 256]; 2]; 2],
}

impl Tables {
    /// Read from the head of a picture of one pixel. None: this is not the kind of file that is written here.
    fn of(w: u32, h: u32, quality: u8) -> Option<Self> {
        let (w, h) = (u16::try_from(w).ok().filter(|w| *w > 0)?, u16::try_from(h).ok().filter(|h| *h > 0)?);
        let mut head = vec![];
        JpegEncoder::new_with_quality(&mut head, quality).encode(&[0; 3], 1, 1, Rgb8).ok()?;
        let (mut quant, mut codes) = ([[0f32; 64]; 2], [[[(0, 0); 256]; 2]; 2]);
        let mut at = 2;
        loop {
            let &[0xff, kind, high, low] = head.get(at..at + 4)? else { return None };
            let end = at + 2 + usize::from(u16::from_be_bytes([high, low]));
            let body = head.get(at + 4..end)?;
            match kind {
                // Three planes, each as large as the picture.
                0xC0 => {
                    if *body != [8, 0, 1, 0, 1, 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1] {
                        return None;
                    }
                    head[at + 5..at + 7].copy_from_slice(&h.to_be_bytes());
                    head[at + 7..at + 9].copy_from_slice(&w.to_be_bytes());
                }
                0xDB => {
                    let table = quant.get_mut(usize::from(*body.first()?))?;
                    ZIGZAG.iter().zip(body.get(1..65)?).for_each(|(&i, &q)| table[usize::from(i)] = f32::from(q));
                }
                0xC4 => {
                    let table = codes.get_mut(usize::from(body[0] & 15))?.get_mut(usize::from(body[0] >> 4))?;
                    let mut values = body.get(17..)?.iter();
                    let mut code = 0u16;
                    for (long, &count) in (1u8..).zip(&body[1..17]) {
                        for &v in values.by_ref().take(usize::from(count)) {
                            table[usize::from(v)] = (long, code);
                            code += 1;
                        }
                        code <<= 1;
                    }
                }
                0xDA => {
                    let plain = *body == [3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0] && quant.iter().flatten().all(|q| *q > 0.);
                    head.truncate(end);
                    return plain.then_some(Self { head, quant, codes });
                }
                _ => {}
            }
            at = end;
        }
    }

    fn write(&self, rgba: &image::RgbaImage) -> Vec<u8> {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: this computer has it.
            return unsafe { self.write_wide(rgba) };
        }
        self.write_any(rgba)
    }

    /// The same sums (all of whole numbers but one division) with wider registers.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn write_wide(&self, rgba: &image::RgbaImage) -> Vec<u8> {
        self.write_any(rgba)
    }

    #[inline(always)]
    fn write_any(&self, rgba: &image::RgbaImage) -> Vec<u8> {
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        let mut out = Bits { to: Vec::with_capacity(self.head.len() + w * h / 2 + 1024), held: 0, count: 0 };
        out.to.extend_from_slice(&self.head);
        let pixels = rgba.as_raw();
        let mut before = [0i32; 3];
        for y in (0..h).step_by(8) {
            for x in (0..w).step_by(8) {
                // (Beyond the edge, the last pixel again.)
                let mut block = [[0u8; 32]; 8];
                for (i, row) in block.iter_mut().enumerate() {
                    let from = ((y + i).min(h - 1) * w + x) * 4;
                    if x + 8 <= w {
                        row.copy_from_slice(&pixels[from..from + 32]);
                    } else {
                        for (k, to) in row.chunks_exact_mut(4).enumerate() {
                            to.copy_from_slice(&pixels[from + k.min(w - 1 - x) * 4..][..4]);
                        }
                    }
                }
                for (k, plane) in planes(&block).into_iter().enumerate() {
                    let of = usize::from(k > 0);
                    let numbers = quantized(&transformed(plane), &self.quant[of]);
                    before[k] = out.block(&numbers, before[k], &self.codes[of]);
                }
            }
        }
        out.done()
    }
}

/// Eight numbers worked on side by side.
type Lane = [i32; 8];

/// Brightness, blue and red of a block, each by columns: `[x][y]`.
#[inline(always)]
fn planes(block: &[[u8; 32]; 8]) -> [[Lane; 8]; 3] {
    let mut out = [[[0; 8]; 8]; 3];
    const HALF: i32 = (1 << 15) - 1;
    const MIDDLE: i32 = (128 << 16) + HALF;
    for (y, row) in block.iter().enumerate() {
        let c: [Lane; 3] = std::array::from_fn(|k| std::array::from_fn(|x| i32::from(row[x * 4 + k])));
        for x in 0..8 {
            let [r, g, b] = [c[0][x], c[1][x], c[2][x]];
            out[0][x][y] = ((19595 * r + 38469 * g + 7471 * b + HALF) >> 16) & 255;
            out[1][x][y] = ((-11059 * r - 21709 * g + 32768 * b + MIDDLE) >> 16) & 255;
            out[2][x][y] = ((32768 * r - 27439 * g - 5329 * b + MIDDLE) >> 16) & 255;
        }
    }
    out
}

/// One way of the transform: eight lines at a time. `down` and `ends`: by how many bits the sums are made smaller, and how the plain
/// ones of them are finished.
#[inline(always)]
fn pass<const DOWN: i32>(s: &[Lane; 8], ends: impl Fn(i32, bool) -> i32) -> [Lane; 8] {
    let mut out = [[0; 8]; 8];
    for i in 0..8 {
        let (t0, t1, t2, t3) = (s[0][i] + s[7][i], s[1][i] + s[6][i], s[2][i] + s[5][i], s[3][i] + s[4][i]);
        let (t10, t12, t11, t13) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
        out[0][i] = ends(t10 + t11, true);
        out[4][i] = ends(t10 - t11, false);
        let z = (t12 + t13) * 4433 + (1 << (DOWN - 1));
        out[2][i] = (z + t12 * 6270) >> DOWN;
        out[6][i] = (z - t13 * 15137) >> DOWN;

        let (t0, t1, t2, t3) = (s[0][i] - s[7][i], s[1][i] - s[6][i], s[2][i] - s[5][i], s[3][i] - s[4][i]);
        let (t12, t13) = (t0 + t2, t1 + t3);
        // (The same rounding both ways, as that encoder has it.)
        let z = (t12 + t13) * 9633 + (1 << 10);
        let (t12, t13) = (z - t12 * 3196, z - t13 * 16069);
        let z = (t0 + t3) * -7373;
        let (a, d) = (t0 * 12299 + z + t12, t3 * 2446 + z + t13);
        let z = (t1 + t2) * -20995;
        let (b, c) = (t1 * 25172 + z + t13, t2 * 16819 + z + t12);
        out[1][i] = a >> DOWN;
        out[3][i] = b >> DOWN;
        out[5][i] = c >> DOWN;
        out[7][i] = d >> DOWN;
    }
    out
}

/// Eight times the block's frequencies, `[down][across]`.
#[inline(always)]
fn transformed(columns: [Lane; 8]) -> [Lane; 8] {
    let across = pass::<11>(&columns, |v, first| (if first { v - 1024 } else { v }) << 2);
    let turned: [Lane; 8] = std::array::from_fn(|y| std::array::from_fn(|x| across[x][y]));
    pass::<15>(&turned, |v, _| (v + 2) >> 2)
}

#[inline(always)]
fn quantized(block: &[Lane; 8], by: &[f32; 64]) -> [i32; 64] {
    let mut out = [0; 64];
    for (y, row) in block.iter().enumerate() {
        for x in 0..8 {
            let v = (row[x] / 8) as f32 / by[y * 8 + x];
            // (To the nearest, a half away from nothing. No sum here is so large or so close to a half that this is not that.)
            out[y * 8 + x] = (v + 0.5f32.copysign(v)) as i32;
        }
    }
    out
}

/// What is written bit by bit.
struct Bits {
    to: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// At most 32 at a time.
    #[inline(always)]
    fn push(&mut self, bits: u32, count: u32) {
        self.held = self.held << count | u64::from(bits);
        self.count += count;
        if self.count >= 32 {
            self.count -= 32;
            let four = (self.held >> self.count) as u32;
            // A byte of ones is followed by an empty one.
            if (!four).wrapping_sub(0x0101_0101) & four & 0x8080_8080 == 0 {
                self.to.extend_from_slice(&four.to_be_bytes());
            } else {
                four.to_be_bytes().into_iter().for_each(|b| self.byte(b));
            }
        }
    }

    fn byte(&mut self, b: u8) {
        self.to.push(b);
        if b == 0xff {
            self.to.push(0);
        }
    }

    /// Writes one, and says what its first number was: the next one's is told from there.
    #[inline(always)]
    fn block(&mut self, block: &[i32; 64], before: i32, codes: &[[Code; 256]; 2]) -> i32 {
        let first = block[0];
        let (long, value) = told(first - before);
        let (count, code) = codes[0][long as usize];
        self.push(u32::from(code) << long | value, u32::from(count) + long);
        // Which of the others are not nothing: they are few.
        let mut there = 0u64;
        for (k, &i) in ZIGZAG.iter().enumerate() {
            there |= u64::from(block[i as usize & 63] != 0) << k;
        }
        let last = there >> 63 != 0;
        there &= !1;
        let mut at = 0;
        while there != 0 {
            let k = there.trailing_zeros();
            there &= there - 1;
            let mut empty = k - at - 1;
            at = k;
            while empty > 15 {
                let (count, code) = codes[1][0xF0];
                self.push(u32::from(code), u32::from(count));
                empty -= 16;
            }
            let (long, value) = told(block[ZIGZAG[k as usize & 63] as usize & 63]);
            let (count, code) = codes[1][(empty << 4 | long) as usize & 255];
            self.push(u32::from(code) << long | value, u32::from(count) + long);
        }
        if !last {
            let (count, code) = codes[1][0];
            self.push(u32::from(code), u32::from(count));
        }
        first
    }

    fn done(mut self) -> Vec<u8> {
        self.push(0x7f, 7);
        while self.count >= 8 {
            self.count -= 8;
            self.byte((self.held >> self.count) as u8);
        }
        self.to.extend_from_slice(&[0xff, 0xd9]);
        self.to
    }
}

/// How many bits a number takes, and those bits.
#[inline(always)]
fn told(v: i32) -> (u32, u32) {
    let long = 32 - v.unsigned_abs().leading_zeros();
    (long, (if v < 0 { v - 1 } else { v }) as u32 & ((1 << long) - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise, smooth shades, hard edges and flat colours, by the picture's own number.
    fn picture(w: u32, h: u32, kind: u32) -> image::RgbaImage {
        let mut seed = 0x9E37_79B9u32 ^ kind.wrapping_mul(77) ^ w << 9 ^ h;
        image::RgbaImage::from_fn(w, h, |x, y| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = seed.to_le_bytes();
            image::Rgba(match kind {
                0 => n,
                1 => [(x * 3 + y) as u8, (y * 2) as u8, (x + y * 5 / 3) as u8, 255],
                2 => [if (x / 5 + y / 3) % 2 == 0 { 255 } else { 0 }; 4],
                3 => [200, 31, 90, 255],
                4 => [(n[0] & 7) + (x / 4) as u8, 128 + (n[1] & 3), if n[2] > 250 { 255 } else { 0 }, n[3]],
                _ => [255; 4],
            })
        })
    }

    #[test]
    fn it_is_what_the_image_crate_writes_to_the_byte() {
        for (w, h) in [(1, 1), (8, 8), (7, 9), (16, 3), (129, 77)] {
            for kind in 0..6 {
                for quality in [90, 75, 100, 30, 1] {
                    let img = picture(w, h, kind);
                    let rgb: Vec<u8> = img.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
                    let mut theirs = vec![];
                    JpegEncoder::new_with_quality(&mut theirs, quality).encode(&rgb, w, h, Rgb8).unwrap();
                    let tables = Tables::of(w, h, quality).expect("that encoder's head is read");
                    assert!(tables.write(&img) == theirs, "{w}x{h}, kind {kind}, quality {quality}");
                    assert!(tables.write_any(&img) == theirs, "without wide registers: {w}x{h}, kind {kind}, quality {quality}");
                    assert!(encode(&img, quality).unwrap() == theirs);
                }
            }
        }
    }

    #[test]
    fn a_picture_no_jpeg_can_hold_is_an_error() {
        assert!(encode(&image::RgbaImage::new(0, 4), 90).is_err());
        assert!(encode(&image::RgbaImage::new(70000, 1), 90).is_err());
    }
}
