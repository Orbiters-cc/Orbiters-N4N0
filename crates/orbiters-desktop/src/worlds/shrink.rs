//! A picture file made small without the whole picture in memory: a PNG's rows go one at a time into the small picture. Eight
//! 8K screenshots read at once (a folder's first thumbnails) held 1.4 GB: each its file, its pixels and their copy with alpha.
//!
//! What cannot be read by rows (a JPEG, an interlaced or animated PNG) is decoded whole as before, as many at once as [`WHOLE`]
//! allows: small ones all together, 8K ones one after another.
//!
//! The small pictures are byte for byte those of [`bundle::downscale`] and [`super::downscale_premultiplied`] of the whole
//! picture: the ones kept on the disk stay as they are.

use super::{decode_png, read_bounded, MAX_PICTURE_FILE, MAX_PIXELS, MAX_SIDE};
use orbiters_core::locks::*;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Condvar, Mutex};

/// A small picture: its width, its height, its bytes.
type Small = (u32, u32, Vec<u8>);

/// A screenshot (or another device's picture of one) at most `width` wide, RGB.
pub(super) fn shot(path: &Path, width: u32) -> Option<Small> {
    // A picture file of at most 256 MB, bounded before any allocation.
    if std::fs::metadata(path).ok()?.len() > MAX_PICTURE_FILE {
        return None;
    }
    if let Some(small) = png_rows(path, width, false) {
        return Some(small);
    }
    let _room = WHOLE.room_for(path);
    let bytes = read_bounded(path, MAX_PICTURE_FILE)?;
    if let Some((w, h, rgba)) = decode_png(&bytes) {
        return Some(shrunk(w, h, rgba.as_chunks::<4>().0, width, false));
    }
    let image = super::decode_bounded(&bytes)?;
    drop(bytes);
    let (w, h) = (image.width(), image.height());
    // A JPEG's own pixels: their copy with alpha was larger than they are.
    Some(match image {
        image::DynamicImage::ImageRgb8(rgb) => shrunk(w, h, rgb.as_raw().as_chunks::<3>().0, width, false),
        other => shrunk(w, h, other.to_rgba8().as_raw().as_chunks::<4>().0, width, false),
    })
}

/// A picture with transparency at most `width` wide, RGBA premultiplied by its alpha.
pub(super) fn layer(path: &Path, width: u32) -> Option<Small> {
    if let Some(small) = png_rows(path, width, true) {
        return Some(small);
    }
    let _room = WHOLE.room_for(path);
    let (w, h, rgba) = decode_png(&std::fs::read(path).ok()?)?;
    Some(shrunk(w, h, rgba.as_chunks::<4>().0, width, true))
}

/// A PNG made small from its rows as they are read. `None` for what is no such PNG, and for one that is damaged or cut short
/// anywhere, its last bytes included: what [`decode_png`] refuses is refused here.
fn png_rows(path: &Path, width: u32, premultiplied: bool) -> Option<Small> {
    let file = std::fs::File::open(path).ok()?;
    // Read in large parts: eight files read at once from a hard disk, a little of each in turn, are read at the speed of its arm.
    let part = file.metadata().ok()?.len().clamp(4 << 10, 2 << 20) as usize;
    let mut decoder = png::Decoder::new(BufReader::with_capacity(part, file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if info.interlaced || info.animation_control.is_some() || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let color = reader.output_color_type().0;
    let mut small = Shrink::new(w, h, width, premultiplied);
    while let Some(row) = reader.next_row().ok()? {
        let row = row.data();
        match color {
            png::ColorType::Rgba => small.row(row.as_chunks::<4>().0),
            png::ColorType::Rgb => small.row(row.as_chunks::<3>().0),
            png::ColorType::GrayscaleAlpha => small.row(row.as_chunks::<2>().0),
            png::ColorType::Grayscale => small.row(row.as_chunks::<1>().0),
            png::ColorType::Indexed => return None,
        }
    }
    Some(small.done())
}

/// The same of a whole picture. An empty one (or one of fewer pixels than its size says) gives an empty one.
fn shrunk<P: Pixel>(w: u32, h: u32, pixels: &[P], width: u32, premultiplied: bool) -> Small {
    if w == 0 || h == 0 || (pixels.len() as u64) < u64::from(w) * u64::from(h) {
        return (0, 0, Vec::new());
    }
    let mut small = Shrink::new(w, h, width, premultiplied);
    for row in pixels.chunks_exact(w as usize).take(h as usize) {
        small.row(row);
    }
    small.done()
}

/// A pixel as a file gives it, as red, green, blue and alpha.
trait Pixel: Copy {
    fn rgba(self) -> [u32; 4];
}
impl Pixel for [u8; 4] {
    fn rgba(self) -> [u32; 4] {
        self.map(u32::from)
    }
}
impl Pixel for [u8; 3] {
    fn rgba(self) -> [u32; 4] {
        [self[0].into(), self[1].into(), self[2].into(), 255]
    }
}
impl Pixel for [u8; 2] {
    fn rgba(self) -> [u32; 4] {
        [self[0].into(), self[0].into(), self[0].into(), self[1].into()]
    }
}
impl Pixel for [u8; 1] {
    fn rgba(self) -> [u32; 4] {
        [self[0].into(), self[0].into(), self[0].into(), 255]
    }
}

/// The small picture as the rows of the large one come: a box filter in whole steps.
struct Shrink {
    height: u32,
    factor: u32,
    size: (u32, u32),
    premultiplied: bool,
    /// The sums of the row of small pixels being made.
    sums: Vec<[u32; 4]>,
    /// The next row to come.
    y: u32,
    out: Vec<u8>,
}

impl Shrink {
    fn new(width: u32, height: u32, max_width: u32, premultiplied: bool) -> Self {
        let factor = width.div_ceil(max_width.max(1)).max(1);
        let size = ((width / factor).max(1), (height / factor).max(1));
        let room = size.0 as usize * size.1 as usize * if premultiplied { 4 } else { 3 };
        Self { height, factor, size, premultiplied, sums: vec![[0; 4]; size.0 as usize], y: 0, out: Vec::with_capacity(room) }
    }

    fn row<P: Pixel>(&mut self, row: &[P]) {
        let (y, factor) = (self.y, self.factor);
        self.y += 1;
        // What is left under the last whole step is not in the small picture.
        if y / factor >= self.size.1 {
            return;
        }
        let last = y + 1 == self.height;
        // (A picture lower than one step: its last row stands for those missing.)
        let times = if last { factor - y % factor } else { 1 };
        for (sum, step) in self.sums.iter_mut().zip(row.chunks_exact(factor as usize)) {
            let mut of = [0u32; 4];
            for p in step {
                let [r, g, b, a] = p.rgba();
                let by = if self.premultiplied { a } else { 1 };
                of = [of[0] + r * by, of[1] + g * by, of[2] + b * by, of[3] + a];
            }
            for (sum, of) in sum.iter_mut().zip(of) {
                *sum += of * times;
            }
        }
        if last || (y + 1) % factor == 0 {
            let n = factor * factor;
            for sum in &mut self.sums {
                let [r, g, b, a] = std::mem::take(sum);
                if self.premultiplied {
                    self.out.extend([r / (255 * n), g / (255 * n), b / (255 * n), a / n].map(|v| v as u8));
                } else {
                    self.out.extend([r / n, g / n, b / n].map(|v| v as u8));
                }
            }
        }
    }

    fn done(self) -> Small {
        (self.size.0, self.size.1, self.out)
    }
}

/// The pictures decoded whole at one time, by the memory they take.
static WHOLE: Room = Room::new(160 << 20);

/// A number of bytes several threads share, each given its part in the order it asked. What is larger than all of it is given
/// all of it.
struct Room {
    all: u64,
    state: Mutex<Taken>,
    freed: Condvar,
}

struct Taken {
    bytes: u64,
    /// The next to ask, and the next to be given its part.
    asked: u64,
    given: u64,
}

struct Part<'a> {
    of: &'a Room,
    bytes: u64,
}

impl Room {
    const fn new(all: u64) -> Self {
        Self { all, state: Mutex::new(Taken { bytes: 0, asked: 0, given: 0 }), freed: Condvar::new() }
    }

    /// Room for the picture at `path` decoded whole, from what its first bytes say of its size: its file, its pixels, and a PNG's
    /// copy with alpha.
    fn room_for(&self, path: &Path) -> Part<'_> {
        let file = std::fs::metadata(path).map_or(0, |m| m.len());
        let read = image::ImageReader::open(path).and_then(image::ImageReader::with_guessed_format).ok();
        let each = if read.as_ref().and_then(image::ImageReader::format) == Some(image::ImageFormat::Jpeg) { 3 } else { 8 };
        let pixels = read.and_then(|r| r.into_dimensions().ok()).map_or(0, |(w, h)| u64::from(w) * u64::from(h));
        self.take(file + pixels * each)
    }

    fn take(&self, bytes: u64) -> Part<'_> {
        let bytes = bytes.min(self.all);
        let mut state = self.state.locked();
        let mine = state.asked;
        state.asked += 1;
        while state.given != mine || state.bytes + bytes > self.all {
            state = self.freed.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.given += 1;
        state.bytes += bytes;
        drop(state);
        // The one behind may fit too.
        self.freed.notify_all();
        Part { of: self, bytes }
    }
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        self.of.state.locked().bytes -= self.bytes;
        self.of.freed.notify_all();
    }
}

#[cfg(test)]
mod tests;
