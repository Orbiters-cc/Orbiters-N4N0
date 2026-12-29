//! Large PNGs, read by several threads: a texture of 4096² with much detail in it takes one thread a third of a second to half of
//! one, and the avatar someone waits for cannot be painted before.
//!
//! What a PNG holds is one long stream, of which each part repeats pieces of the 32 KB before it. It is cut at places where a block of
//! it may begin; what a part repeats from before its own beginning is only noted, and filled in when the part before is there. That a
//! cut was a real one is certain: the part before must end at that very bit, all of them together must be exactly as long as the
//! picture, and the file's own sums must agree. Where anything is not so, or is not the plain kind nearly every texture is (no
//! palette, not interlaced), the `image` crate reads the file, as it does all others.
use super::{texture, Limits};
use image::RgbaImage;
use orbiters_character::clock::takes;
use orbiters_core::locks::*;

/// Compressed bytes a thread has to have before it is worth one.
const PART: usize = 1 << 20;
/// How far back a repetition may reach.
const WINDOW: usize = 1 << 15;

/// The threads that are of use to a file of so many bytes with so many pixels in it: there is work in both.
pub(crate) fn threads_for(bytes: u64, pixels: u64) -> usize {
    (bytes / PART as u64).max(pixels >> 23).clamp(1, 6) as usize
}

/// The picture; none when the `image` crate is to read it. `sizes`: of a very large one only the two smaller ones that are asked for
/// ([`texture::two_smaller`]), which are made as its lines come: all of it at once is a hundred megabytes nobody looks at.
/// `alone` is called when one thread goes on without the others.
pub(crate) fn read(file: Vec<u8>, limits: &Limits, threads: usize, sizes: bool, alone: &dyn Fn()) -> Option<(RgbaImage, Option<RgbaImage>)> {
    read_in_parts(file, limits, threads, PART / 2, sizes, alone)
}

fn read_in_parts(file: impl AsRef<[u8]>, limits: &Limits, threads: usize, part: usize, sizes: bool, alone: &dyn Fn()) -> Option<(RgbaImage, Option<RgbaImage>)> {
    let png = Png::of(file.as_ref())?;
    // (Its stream is all that is needed of it.)
    drop(file);
    let size = png.line() * png.height as usize;
    let parts = threads.min(png.stream.len() / part.max(1)).max(1);
    let raw = {
        let _t = takes("        inflated"); // i18n: not shown (a measurement)
        // (Where a cut was none after all, which is one in millions: from end to end.)
        inflate(&png.stream, size, limits, parts).or_else(|| inflate(&png.stream, size, limits, (parts > 1).then_some(1)?))?
    };
    limits.check("").ok()?;
    let _t = takes("        its lines"); // i18n: not shown (a measurement)
    let times = if sizes { texture::halves(png.width, png.height) } else { None };
    lines(&raw, &png, times, threads, limits, alone)
}

/// The bytes that are held at once at the most while a file of so many bytes is read here, beside the picture that comes of it; none where
/// the `image` crate is to read it. Of what stands before its lines.
pub(crate) fn needs(file: &mut (impl std::io::Read + std::io::Seek), bytes: u64) -> Option<u64> {
    let mut head = [0; 33];
    file.read_exact(&mut head).ok()?;
    let &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', _, _, _, _, b'I', b'H', b'D', b'R', a, b, c, d, e, f, g, h, bits, kind, 0, 0, 0, ..] = &head else { return None };
    let (w, h) = (u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]));
    let lines = (Pixels::of(kind, bits)?.bytes() as u64 * u64::from(w) + 1) * u64::from(h);
    loop {
        let mut next = [0; 8];
        file.read_exact(&mut next).ok()?;
        let [a, b, c, d, kind @ ..] = next;
        match &kind {
            b"IDAT" => break,
            b"tRNS" | b"acTL" | b"IEND" => return None,
            _ => file.seek_relative(i64::from(u32::from_be_bytes([a, b, c, d])) + 4).ok()?,
        }
    }
    // (The parts of the stream have a quarter more than they are thought to need.)
    Some(2 * bytes + lines + lines / 4)
}

/// What a pixel is, in bytes: they are what the filters of a PNG go by.
#[derive(Clone, Copy)]
enum Pixels {
    Rgb,
    Rgba,
    Grey,
    /// Two bytes a number, the higher first.
    GreyDeep,
    GreyAlpha,
    GreyAlphaDeep,
    RgbDeep,
    RgbaDeep,
}

impl Pixels {
    fn of(kind: u8, bits: u8) -> Option<Self> {
        Some(match (kind, bits) {
            (2, 8) => Self::Rgb,
            (6, 8) => Self::Rgba,
            (0, 8) => Self::Grey,
            (0, 16) => Self::GreyDeep,
            (4, 8) => Self::GreyAlpha,
            (4, 16) => Self::GreyAlphaDeep,
            (2, 16) => Self::RgbDeep,
            (6, 16) => Self::RgbaDeep,
            _ => return None,
        })
    }

    fn bytes(self) -> usize {
        match self {
            Self::Grey => 1,
            Self::GreyDeep | Self::GreyAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba | Self::GreyAlphaDeep => 4,
            Self::RgbDeep => 6,
            Self::RgbaDeep => 8,
        }
    }

    /// A line of them as the four colours of a picture. `before`: as it was told; the line above it and its own, to be filled.
    fn line(self, from: &[u8], raw: (&[u8], &mut [u8]), above: &[u8], to: &mut [u8]) -> Option<()> {
        let kind = *from.first()?;
        match self {
            Self::Rgb => return unfiltered::<3>(kind, &from[1..], above, to),
            Self::Rgba => return unfiltered::<4>(kind, &from[1..], above, to),
            _ => {}
        }
        let (above, line) = raw;
        match self.bytes() {
            1 => bytes::<1>(kind, &from[1..], above, line)?,
            2 => bytes::<2>(kind, &from[1..], above, line)?,
            4 => bytes::<4>(kind, &from[1..], above, line)?,
            6 => bytes::<6>(kind, &from[1..], above, line)?,
            _ => bytes::<8>(kind, &from[1..], above, line)?,
        }
        fn put<const N: usize>(line: &[u8], to: &mut [u8], of: impl Fn(&[u8; N]) -> [u8; 4]) {
            line.as_chunks::<N>().0.iter().zip(to.as_chunks_mut::<4>().0).for_each(|(p, to)| *to = of(p));
        }
        // (To the nearest of the 256.)
        let near = |high: u8, low: u8| ((u32::from(u16::from_be_bytes([high, low])) + 128) / 257) as u8;
        match self {
            Self::Grey => put::<1>(line, to, |&[v]| [v, v, v, 255]),
            Self::GreyAlpha => put::<2>(line, to, |&[v, a]| [v, v, v, a]),
            Self::GreyDeep => put::<2>(line, to, |&[a, b]| {
                let v = near(a, b);
                [v, v, v, 255]
            }),
            Self::GreyAlphaDeep => put::<4>(line, to, |&[a, b, c, d]| {
                let v = near(a, b);
                [v, v, v, near(c, d)]
            }),
            Self::RgbDeep => put::<6>(line, to, |p| [near(p[0], p[1]), near(p[2], p[3]), near(p[4], p[5]), 255]),
            Self::RgbaDeep => put::<8>(line, to, |p| [near(p[0], p[1]), near(p[2], p[3]), near(p[4], p[5]), near(p[6], p[7])]),
            Self::Rgb | Self::Rgba => {}
        }
        Some(())
    }
}

struct Png {
    width: u32,
    height: u32,
    pixels: Pixels,
    stream: Vec<u8>,
}

impl Png {
    /// The bytes of a line, with the one that says how it is told.
    fn line(&self) -> usize {
        self.pixels.bytes() * self.width as usize + 1
    }

    fn of(file: &[u8]) -> Option<Self> {
        let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
        let (mut head, mut stream) = (None, Vec::with_capacity(file.len()));
        loop {
            let (long, after) = rest.split_first_chunk::<4>()?;
            let long = u32::from_be_bytes(*long) as usize;
            let (chunk, after) = after.split_at_checked(long.checked_add(4)?)?;
            let (sum, after) = after.split_first_chunk::<4>()?;
            if crc32fast::hash(chunk) != u32::from_be_bytes(*sum) {
                return None;
            }
            rest = after;
            match &chunk[..4] {
                b"IHDR" => {
                    let &[_, _, _, _, a, b, c, d, e, f, g, h, bits, kind, 0, 0, 0] = chunk else { return None };
                    head = Some((u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]), Pixels::of(kind, bits)?));
                }
                b"IDAT" => stream.extend_from_slice(&chunk[4..]),
                b"IEND" => break,
                // One colour that is seen through, or a film.
                b"tRNS" | b"acTL" | b"fcTL" | b"fdAT" => return None,
                _ => {}
            }
        }
        let (width, height, pixels) = head?;
        (width > 0 && height > 0 && width <= super::texture::MAX_SIDE && height <= super::texture::MAX_SIDE).then_some(Self { width, height, pixels, stream })
    }
}

/// The pictures of all lines, by several threads where there is a line that does not depend on the one above it, as there nearly always
/// is.
fn lines(raw: &Raw, png: &Png, times: Option<u32>, threads: usize, limits: &Limits, alone: &dyn Fn()) -> Option<(RgbaImage, Option<RgbaImage>)> {
    let (w, h) = (png.width as usize, png.height as usize);
    let line = png.line();
    // So many lines are made to pixels at a time: what one line of the smallest picture is made of.
    let group = times.map_or(1, |t| t as usize * 2);
    let small = times.map_or(1, |t| t as usize);
    let (wide, tall) = (w / small, h / small);
    let mut two = vec![0u8; wide * tall * 4];
    let mut one = vec![0u8; if times.is_some() { two.len() / 4 } else { 0 }];
    let mut cuts = vec![0];
    for k in 1..threads {
        let first = (h * k / threads).max(cuts[cuts.len() - 1] + 2 * group);
        cuts.extend((first..h * (k + 1) / threads).find(|&y| raw.at(y * line) < 2));
    }
    if cuts.len() == 1 {
        alone();
    }
    // Each begins to write at the first whole group after its cut, and goes on to where the next one does.
    let from = |cut: usize| cut.div_ceil(group);
    let mut jobs = vec![];
    let (mut rest_two, mut rest_one) = (&mut two[..], &mut one[..]);
    for (k, &cut) in cuts.iter().enumerate() {
        let groups = from(cut)..cuts.get(k + 1).map_or(h / group, |&next| from(next));
        let (own_two, after) = rest_two.split_at_mut(groups.len() * group / small * wide * 4);
        rest_two = after;
        let (own_one, after) = rest_one.split_at_mut(if times.is_some() { groups.len() * wide / 2 * 4 } else { 0 });
        rest_one = after;
        jobs.push(std::sync::Mutex::new(Some((cut, groups, own_two, own_one))));
    }
    let done = side_by_side(&jobs, limits, |job| -> Option<()> {
        let (cut, groups, two, one) = job.locked().take()?;
        let wide = w * 4;
        // The line above, and those of a group.
        let mut now = vec![0u8; wide * (group + 1)];
        // And the last two as they are told, where that is another kind of pixel.
        let (mut told, mut before) = (vec![0u8; line - 1], vec![0u8; line - 1]);
        let mut crossing = vec![];
        let mut write = two.chunks_exact_mut((group / small * (w / small) * 4).max(1)).zip(one.chunks_exact_mut((w / group * 4).max(1)).map(Some).chain(std::iter::repeat_with(|| None)));
        for y in cut..groups.end * group {
            let at = y % group;
            let (above, own) = now.split_at_mut(wide * (at + 1));
            png.pixels.line(raw.get(y * line, line, &mut crossing), (&before, &mut told), &above[wide * at..], &mut own[..wide])?;
            std::mem::swap(&mut told, &mut before);
            if at + 1 == group {
                if y / group >= groups.start {
                    let (two, one) = write.next()?;
                    match (times, one) {
                        (Some(times), Some(one)) => texture::group_smaller(&now[wide..], wide, times as usize, two, one),
                        _ => two.copy_from_slice(&now[wide..]),
                    }
                }
                now.copy_within(wide * group.., 0);
            }
        }
        Some(())
    });
    drop(jobs);
    done.into_iter().collect::<Option<()>>()?;
    let two = RgbaImage::from_raw(wide as u32, tall as u32, two)?;
    Some((two, if times.is_some() { Some(RgbaImage::from_raw(wide as u32 / 2, tall as u32 / 2, one)?) } else { None }))
}

/// What a pixel or a byte most likely is by the ones left of it, above it, and above the left one.
#[inline(always)]
fn paeth(left: i16, up: i16, corner: i16) -> i16 {
    let (a, b) = (up - corner, left - corner);
    let (pa, pb, pc) = (a.abs(), b.abs(), (a + b).abs());
    // (Without a branch: which it is follows no rule a processor could learn.)
    let other = if pb <= pc { up } else { corner };
    if pa <= pb && pa <= pc { left } else { other }
}

/// Every line is told by what it differs from the one above it or from the pixel before.
fn unfiltered<const N: usize>(kind: u8, from: &[u8], above: &[u8], to: &mut [u8]) -> Option<()> {
    match kind {
        0 => row::<N>(from, above, to, |_, _, _| 0),
        1 => row::<N>(from, above, to, |left, _, _| left),
        2 => row::<N>(from, above, to, |_, up, _| up),
        3 => row::<N>(from, above, to, |left, up, _| (left + up) >> 1),
        #[cfg(target_arch = "x86_64")]
        // Safety: every such processor has it.
        4 => unsafe { paeth_row::<N>(from, above, to) },
        #[cfg(not(target_arch = "x86_64"))]
        4 => row::<N>(from, above, to, paeth),
        _ => return None,
    }
    Some(())
}

/// The same of bytes, `N` to a pixel.
fn bytes<const N: usize>(kind: u8, from: &[u8], above: &[u8], to: &mut [u8]) -> Option<()> {
    fn each<const N: usize>(from: &[u8], above: &[u8], to: &mut [u8], guess: impl Fn(i16, i16, i16) -> i16) {
        let (mut left, mut corner) = ([0i16; N], [0i16; N]);
        for ((from, above), to) in from.as_chunks::<N>().0.iter().zip(above.as_chunks::<N>().0).zip(to.as_chunks_mut::<N>().0) {
            for k in 0..N {
                let up = i16::from(above[k]);
                left[k] = (i16::from(from[k]) + guess(left[k], up, corner[k])) & 255;
                corner[k] = up;
                to[k] = left[k] as u8;
            }
        }
    }
    match kind {
        0 => to.copy_from_slice(from),
        1 => each::<N>(from, above, to, |left, _, _| left),
        2 => to.iter_mut().zip(from).zip(above).for_each(|((to, v), up)| *to = v.wrapping_add(*up)),
        3 => each::<N>(from, above, to, |left, up, _| (left + up) >> 1),
        4 => each::<N>(from, above, to, paeth),
        _ => return None,
    }
    Some(())
}

/// [`row`] with [`paeth`], which most lines of a texture are told by, its four colours at once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
fn paeth_row<const N: usize>(from: &[u8], above: &[u8], to: &mut [u8]) {
    use std::arch::x86_64::*;
    let whole = if N == 3 { _mm_set1_epi32(255 << 24) } else { _mm_setzero_si128() };
    let zero = _mm_setzero_si128();
    let wide = |v: [u8; 4]| _mm_unpacklo_epi8(_mm_cvtsi32_si128(i32::from_le_bytes(v)), zero);
    let size = |v: __m128i| _mm_max_epi16(v, _mm_sub_epi16(zero, v));
    let either = |which: __m128i, a: __m128i, b: __m128i| _mm_or_si128(_mm_and_si128(which, a), _mm_andnot_si128(which, b));
    let (mut left, mut corner) = (zero, zero);
    for ((from, above), to) in from.as_chunks::<N>().0.iter().zip(above.as_chunks::<4>().0).zip(to.as_chunks_mut::<4>().0) {
        let up = wide(*above);
        let (a, b) = (_mm_sub_epi16(up, corner), _mm_sub_epi16(left, corner));
        let (pa, pb, pc) = (size(a), size(b), size(_mm_add_epi16(a, b)));
        let least = _mm_min_epi16(pc, _mm_min_epi16(pa, pb));
        let guess = either(_mm_cmpeq_epi16(least, pa), left, either(_mm_cmpeq_epi16(least, pb), up, corner));
        // (A byte's own carry goes nowhere: the half above it stays empty.)
        left = _mm_add_epi8(wide(std::array::from_fn(|k| if k < N { from[k] } else { 0 })), guess);
        corner = up;
        *to = _mm_cvtsi128_si32(_mm_or_si128(_mm_packus_epi16(left, left), whole)).to_le_bytes();
    }
}

#[inline(always)]
fn row<const N: usize>(from: &[u8], above: &[u8], to: &mut [u8], guess: impl Fn(i16, i16, i16) -> i16) {
    let (mut left, mut corner) = ([0i16; 4], [0i16; 4]);
    for ((from, above), to) in from.chunks_exact(N).zip(above.chunks_exact(4)).zip(to.chunks_exact_mut(4)) {
        let up: [i16; 4] = std::array::from_fn(|k| i16::from(above[k]));
        let is: [i16; 4] = std::array::from_fn(|k| if k < N { i16::from(from[k]) } else { 0 });
        let now: [i16; 4] = std::array::from_fn(|k| (is[k] + guess(left[k], up[k], corner[k])) & 255);
        for k in 0..4 {
            to[k] = now[k] as u8;
        }
        if N == 3 {
            to[3] = 255;
        }
        (left, corner) = (now, up);
    }
}

/// The lines of a picture as they are told, in the pieces they were read in: all of them once more in one would be twice the memory.
struct Raw(Vec<Piece>);
struct Piece {
    /// Where it begins in the whole.
    at: usize,
    bytes: Vec<u8>,
    /// So many of `bytes` are not of it: the window before it.
    skip: usize,
}
impl Raw {
    fn piece(&self, at: usize) -> (usize, &[u8]) {
        let i = self.0.partition_point(|p| p.at <= at) - 1;
        let p = &self.0[i];
        (i, &p.bytes[p.skip + at - p.at..])
    }

    fn at(&self, at: usize) -> u8 {
        self.piece(at).1[0]
    }

    /// So many bytes from there on. `crossing` holds them where they are of several pieces.
    fn get<'a>(&'a self, at: usize, long: usize, crossing: &'a mut Vec<u8>) -> &'a [u8] {
        let (mut i, piece) = self.piece(at);
        if let Some(all) = piece.get(..long) {
            return all;
        }
        crossing.clear();
        crossing.extend_from_slice(piece);
        while crossing.len() < long {
            i += 1;
            let p = &self.0[i];
            let next = &p.bytes[p.skip..];
            crossing.extend_from_slice(&next[..next.len().min(long - crossing.len())]);
        }
        crossing
    }
}

/// The stream of a PNG, which is `size` bytes long when it is whole.
fn inflate(stream: &[u8], size: usize, limits: &Limits, parts: usize) -> Option<Raw> {
    let (&[method, flags], data) = stream.split_first_chunk::<2>()?;
    if method & 15 != 8 || flags & 32 != 0 || u16::from_be_bytes([method, flags]) % 31 != 0 {
        return None;
    }
    // Where a part may begin, one near each of the places where the stream would be cut in equal ones.
    let bits = data.len() * 8;
    let near: Vec<usize> = (1..parts).map(|k| bits / parts * k).collect();
    let mut starts: Vec<usize> = side_by_side(&near, limits, |&at| begins(data, at, (at + bits / parts).min(bits))).into_iter().flatten().collect();
    starts.dedup();
    let spans: Vec<(usize, Option<usize>)> = std::iter::once(0).chain(starts.iter().copied()).zip(starts.iter().copied().map(Some).chain([None])).collect();
    let made = side_by_side(&spans, limits, |&(from, until)| {
        let share = (until.unwrap_or(bits) - from) as u64 * size as u64 / bits.max(1) as u64;
        Part::read(data, from, until, size, (share + share / 4) as usize)
    });
    let made: Vec<Part> = made.into_iter().collect::<Option<_>>()?;
    if made.iter().map(Part::len).sum::<usize>() != size {
        return None;
    }
    // What the last 32 KB before each part are.
    let mut windows = vec![vec![0u8; WINDOW]];
    for part in &made[..made.len() - 1] {
        let next = part.window(windows.last()?);
        windows.push(next);
    }
    let mut at = 0;
    let end = made.last()?.end.div_ceil(8);
    let jobs: Vec<_> = made.into_iter().zip(&windows).map(|(part, window)| {
        let from = at;
        at += part.len();
        std::sync::Mutex::new(Some((from, part, window)))
    }).collect();
    let done = side_by_side(&jobs, limits, |job| {
        let (from, part, window) = job.locked().take()?;
        let pieces = part.pieces(from, window);
        let sums = pieces.each_ref().map(|p| (sum(&p.bytes[p.skip..]), p.bytes.len() - p.skip));
        Some((pieces, sums))
    });
    let (mut pieces, mut sums) = (vec![], vec![]);
    for part in done {
        let (own, own_sums) = part?;
        pieces.extend(own.into_iter().filter(|p| p.bytes.len() > p.skip));
        sums.extend(own_sums);
    }
    let mut all = (1u32, 0u32);
    for ((a, b), long) in sums {
        const BASE: u64 = 65521;
        all = (((u64::from(all.0) + u64::from(a) + BASE - 1) % BASE) as u32, ((u64::from(all.1) + u64::from(b) + long as u64 % BASE * (u64::from(all.0) + BASE - 1)) % BASE) as u32);
    }
    (data.get(end..end + 4)? == (all.1 << 16 | all.0).to_be_bytes()).then_some(Raw(pieces))
}

/// Its two halves.
fn sum(bytes: &[u8]) -> (u32, u32) {
    let mut s = simd_adler32::Adler32::new();
    s.write(bytes);
    (s.finish() & 0xffff, s.finish() >> 16)
}

/// `f` of each on a thread of its own, the first on this one.
fn side_by_side<T: Sync, R: Send>(jobs: &[T], limits: &Limits, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let Some((first, others)) = jobs.split_first() else { return vec![] };
    std::thread::scope(|s| {
        let f = &f;
        let others: Vec<_> = others
            .iter()
            .map(|job| {
                s.spawn(move || {
                    limits.lower_priority();
                    f(job)
                })
            })
            .collect();
        let first = f(first);
        std::iter::once(first).chain(others.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))).collect()
    })
}

/// A part of the stream, read.
#[derive(Default)]
struct Part {
    /// After a window of 32 KB before it: bytes, and from 32768 on places in that window.
    noted: Vec<u16>,
    /// What follows once nothing of that window is repeated any more, after a window of its own.
    plain: Vec<u8>,
    /// At what bit it ends.
    end: usize,
}

impl Part {
    fn read(data: &[u8], from: usize, until: Option<usize>, most: usize, room: usize) -> Option<Self> {
        let mut bits = Bits::at(data, from);
        let mut part = Self::default();
        // (What is not written to is not taken from the computer either.)
        let room = room.min(most) + ROOM;
        if from == 0 {
            part.plain = vec![0; WINDOW + room];
        } else {
            part.noted = (0..WINDOW as u16).map(|i| i | 1 << 15).collect();
            part.noted.resize(WINDOW + room.min(1 << 20), 0);
            let mut at = WINDOW;
            let last = blocks(&mut bits, &mut part.noted, &mut at, WINDOW + most, until, |out| out.iter().all(|v| *v < 256))?;
            part.noted.truncate(at);
            if last != Ended::Plain {
                part.end = bits.position();
                return Some(part);
            }
            part.plain = vec![0; WINDOW + room];
            part.plain.iter_mut().zip(&part.noted[at - WINDOW..]).for_each(|(to, v)| *to = *v as u8);
        }
        let mut at = WINDOW;
        blocks(&mut bits, &mut part.plain, &mut at, WINDOW + most, until, |_| false)?;
        part.plain.truncate(at);
        part.end = bits.position();
        Some(part)
    }

    fn noted(&self) -> &[u16] {
        self.noted.get(WINDOW..).unwrap_or_default()
    }

    fn plain(&self) -> &[u8] {
        self.plain.get(WINDOW..).unwrap_or_default()
    }

    fn len(&self) -> usize {
        self.noted().len() + self.plain().len()
    }

    /// The 32 KB before what follows it.
    fn window(&self, before: &[u8]) -> Vec<u8> {
        if self.plain.len() >= WINDOW {
            return self.plain[self.plain.len() - WINDOW..].to_vec();
        }
        self.noted[self.noted.len() - WINDOW..].iter().map(|v| resolved(*v, before)).collect()
    }

    /// Its bytes, which begin there in the whole: those that were noted, and the others.
    fn pieces(self, at: usize, before: &[u8]) -> [Piece; 2] {
        let noted = Piece { at, bytes: self.noted().iter().map(|v| resolved(*v, before)).collect(), skip: 0 };
        let plain = Piece { at: at + noted.bytes.len(), skip: WINDOW.min(self.plain.len()), bytes: self.plain };
        [noted, plain]
    }
}

fn resolved(v: u16, before: &[u8]) -> u8 {
    if v < 1 << 15 { v as u8 } else { before[usize::from(v) & (WINDOW - 1)] }
}

struct Bits<'a> {
    data: &'a [u8],
    /// The next byte to be taken in.
    next: usize,
    held: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn at(data: &'a [u8], bit: usize) -> Self {
        let mut b = Self { data, next: bit / 8, held: 0, count: 0 };
        b.fill();
        b.drop((bit % 8) as u32);
        b
    }

    fn position(&self) -> usize {
        self.next * 8 - self.count as usize
    }

    /// At least 56 bits are held after it. Past the end they are nothing.
    #[inline(always)]
    fn fill(&mut self) {
        if let Some(eight) = self.data.get(self.next..).and_then(|d| d.first_chunk::<8>()) {
            self.held |= u64::from_le_bytes(*eight) << self.count;
            self.next += ((63 - self.count) >> 3) as usize;
            self.count |= 56;
        } else {
            while self.count < 56 {
                self.held |= u64::from(self.data.get(self.next).copied().unwrap_or(0)) << self.count;
                self.next += 1;
                self.count += 8;
            }
        }
    }

    #[inline(always)]
    fn drop(&mut self, bits: u32) {
        self.held >>= bits;
        self.count -= bits;
    }

    #[inline(always)]
    fn take(&mut self, bits: u32) -> usize {
        let v = self.held & ((1 << bits) - 1);
        self.drop(bits);
        v as usize
    }
}

/// What a code stands for: how many bits it takes (0..5), how many more follow it (5..10), a number (10..26), and its kind.
/// Nothing at all: no code.
type Entry = u32;
const BYTE: Entry = 1 << 31;
const END: Entry = 1 << 30;
/// Its number is where the table for its further bits begins.
const FURTHER: Entry = 1 << 29;
const fn entry(kind: Entry, number: u32, more: u32) -> Entry {
    kind | number << 10 | more << 5
}

const FIRST: u32 = 12;
const LONGEST: u32 = 15;

struct Codes {
    long: Vec<Entry>,
    far: Vec<Entry>,
}

fn long_entry(symbol: usize) -> Entry {
    match symbol as u32 {
        s @ 0..256 => entry(BYTE, s, 0),
        256 => END,
        s @ 257..265 => entry(0, s - 254, 0),
        s @ 265..285 => {
            let more = (s - 261) / 4;
            entry(0, ((4 + (s - 261) % 4) << more) + 3, more)
        }
        285 => entry(0, 258, 0),
        _ => 0,
    }
}

fn far_entry(symbol: usize) -> Entry {
    match symbol as u32 {
        s @ 0..4 => entry(0, s + 1, 0),
        s @ 4..30 => {
            let more = s / 2 - 1;
            entry(0, ((2 + s % 2) << more) + 1, more)
        }
        _ => 0,
    }
}

/// None when the lengths are not those of a code. `lone`: one code alone is one, or none at all.
fn table(lengths: &[u8], lone: bool, of: impl Fn(usize) -> Entry) -> Option<Vec<Entry>> {
    let mut counts = [0u32; 16];
    lengths.iter().for_each(|&l| counts[usize::from(l)] += 1);
    counts[0] = 0;
    let used: u32 = (1..16).map(|l| counts[l] << (15 - l)).sum();
    if used != 1 << 15 && !(lone && counts.iter().sum::<u32>() <= 1 && used <= 1 << 14) {
        return None;
    }
    let mut next = [0u32; 16];
    for l in 1..16 {
        next[l] = (next[l - 1] + counts[l - 1]) << 1;
    }
    let mut out = vec![0; 1 << FIRST];
    for (symbol, &l) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
        let l = u32::from(l);
        let code = (next[l as usize].reverse_bits() >> (32 - l)) as usize;
        next[l as usize] += 1;
        // (A symbol that stands for nothing has no entry, and so ends the reading.)
        let e = Some(of(symbol)).filter(|e| *e != 0).map_or(0, |e| e | l);
        if l <= FIRST {
            // (The tables of longer ones follow it.)
            out[code..1 << FIRST].iter_mut().step_by(1 << l).for_each(|to| *to = e);
        } else {
            let first = code & ((1 << FIRST) - 1);
            if out[first] == 0 {
                out[first] = entry(FURTHER, out.len() as u32, 0);
                out.resize(out.len() + (1 << (LONGEST - FIRST)), 0);
            }
            let at = (out[first] >> 10 & 0xffff) as usize;
            out[at + (code >> FIRST)..at + (1 << (LONGEST - FIRST))].iter_mut().step_by(1 << (l - FIRST)).for_each(|to| *to = e);
        }
    }
    Some(out)
}

#[inline(always)]
fn look_up(table: &[Entry], held: u64) -> Entry {
    let e = table[held as usize & ((1 << FIRST) - 1)];
    if e & FURTHER == 0 { e } else { table[(e >> 10 & 0xffff) as usize + (held >> FIRST) as usize % (1 << (LONGEST - FIRST))] }
}

impl Codes {
    fn fixed() -> Option<Self> {
        let long: Vec<u8> = (0..288).map(|i| if i < 144 { 8 } else if i < 256 { 9 } else if i < 280 { 7 } else { 8 }).collect();
        Some(Self { long: table(&long, false, long_entry)?, far: table(&[5; 32], false, far_entry)? })
    }

    /// As a block brings them along.
    fn read(bits: &mut Bits) -> Option<Self> {
        bits.fill();
        let (long, far, own) = (bits.take(5) + 257, bits.take(5) + 1, bits.take(4) + 4);
        if long > 286 || far > 30 {
            return None;
        }
        const ORDER: [u8; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let mut lengths = [0u8; 19];
        for &i in &ORDER[..own] {
            bits.fill();
            lengths[usize::from(i)] = bits.take(3) as u8;
        }
        if lengths.iter().filter(|l| **l > 0).map(|l| 128u32 >> l).sum::<u32>() != 128 {
            return None;
        }
        let own = table(&lengths, false, |s| entry(BYTE, s as u32, 0))?;
        let (mut all, mut at) = ([0u8; 320], 0);
        while at < long + far {
            bits.fill();
            let e = look_up(&own, bits.held);
            bits.drop(e & 31);
            let (value, times) = match (e >> 10 & 0xffff) as u8 {
                l @ 0..16 => (l, 1),
                16 => (*all.get(at.checked_sub(1)?)?, 3 + bits.take(2)),
                17 => (0, 3 + bits.take(3)),
                _ => (0, 11 + bits.take(7)),
            };
            all.get_mut(at..at + times).filter(|_| at + times <= long + far)?.fill(value);
            at += times;
        }
        if all[256] == 0 {
            return None;
        }
        Some(Self { long: table(&all[..long], false, long_entry)?, far: table(&all[long..long + far], true, far_entry)? })
    }
}

/// The first bit from `from` on where a block with its own codes may begin.
fn begins(data: &[u8], from: usize, to: usize) -> Option<usize> {
    (from..to).find(|&at| {
        let Some(eight) = data.get(at / 8..).and_then(|d| d.first_chunk::<8>()) else { return false };
        let v = u64::from_le_bytes(*eight) >> (at % 8);
        // Not the last, with codes of its own, no more of them than there are.
        v & 7 == 4 && v >> 3 & 31 <= 29 && v >> 8 & 31 <= 29 && Codes::read(&mut Bits::at(data, at + 3)).is_some()
    })
}

#[derive(PartialEq)]
enum Ended {
    /// At the bit that was asked for, or at the stream's own end.
    There,
    /// What it wrote last is enough to go on from.
    Plain,
}

/// Reads blocks to `out` from `at` on, `most` long at the most, up to the bit `until` or the last block.
fn blocks<T: Copy + Default + From<u8>>(bits: &mut Bits, out: &mut Vec<T>, at: &mut usize, most: usize, until: Option<usize>, plain: impl Fn(&[T]) -> bool) -> Option<Ended> {
    loop {
        let here = bits.position();
        if here > bits.data.len() * 8 {
            return None;
        }
        match until {
            Some(until) if here == until => return Some(Ended::There),
            Some(until) if here > until => return None,
            _ => {}
        }
        if *at >= 2 * WINDOW && plain(&out[*at - WINDOW..*at]) {
            return Some(Ended::Plain);
        }
        bits.fill();
        let last = bits.take(1) == 1;
        match bits.take(2) {
            0 => {
                let from = bits.position().div_ceil(8);
                let head = bits.data.get(from..from + 4)?;
                let long = u16::from_le_bytes([head[0], head[1]]);
                if long != !u16::from_le_bytes([head[2], head[3]]) {
                    return None;
                }
                let long = usize::from(long);
                let bytes = bits.data.get(from + 4..from + 4 + long)?;
                if *at + long > most {
                    return None;
                }
                if out.len() < *at + long {
                    out.resize((*at + long).max(out.len() + out.len() / 2).min(most + ROOM), T::default());
                }
                out[*at..*at + long].iter_mut().zip(bytes).for_each(|(to, b)| *to = T::from(*b));
                *at += long;
                *bits = Bits::at(bits.data, (from + 4 + long) * 8);
            }
            1 => block(bits, &Codes::fixed()?, out, at, most)?,
            2 => {
                let codes = Codes::read(bits)?;
                block(bits, &codes, out, at, most)?;
            }
            _ => return None,
        }
        if last {
            return until.is_none().then_some(Ended::There);
        }
    }
}

/// So much more than is needed is there while a block is read: what one turn of it writes.
const ROOM: usize = 300;

fn block<T: Copy + Default + From<u8>>(bits: &mut Bits, codes: &Codes, out: &mut Vec<T>, at: &mut usize, most: usize) -> Option<()> {
    let mut to = *at;
    loop {
        if to + ROOM > out.len() {
            if to > most || bits.position() > bits.data.len() * 8 {
                return None;
            }
            out.resize((out.len() + out.len() / 2).clamp(to + ROOM, most.max(to) + ROOM), T::default());
        }
        bits.fill();
        let mut e = look_up(&codes.long, bits.held);
        // Three bytes are no more than 45 of the 56 bits.
        if e & BYTE != 0 {
            bits.drop(e & 31);
            out[to] = T::from((e >> 10) as u8);
            to += 1;
            e = look_up(&codes.long, bits.held);
            if e & BYTE != 0 {
                bits.drop(e & 31);
                out[to] = T::from((e >> 10) as u8);
                to += 1;
                e = look_up(&codes.long, bits.held);
                if e & BYTE != 0 {
                    bits.drop(e & 31);
                    out[to] = T::from((e >> 10) as u8);
                    to += 1;
                    continue;
                }
            }
            bits.fill();
        }
        if e == 0 {
            return None;
        }
        bits.drop(e & 31);
        if e & END != 0 {
            *at = to;
            return (to <= most).then_some(());
        }
        // At the most 15 bits and 5 more, then 15 and 13 more.
        let long = (e >> 10 & 0xffff) as usize + bits.take(e >> 5 & 31);
        let e = look_up(&codes.far, bits.held);
        if e == 0 {
            return None;
        }
        bits.drop(e & 31);
        let far = (e >> 10 & 0xffff) as usize + bits.take(e >> 5 & 31);
        let from = to.checked_sub(far)?;
        if far >= long {
            out.copy_within(from..from + long, to);
        } else if far == 1 {
            let v = out[from];
            out[to..to + long].fill(v);
        } else {
            for i in 0..long {
                out[to + i] = out[from + i];
            }
        }
        to += long;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder as _};
    use std::time::Duration;

    fn limits() -> Limits {
        Limits::new(Duration::from_secs(60))
    }

    /// Shades, noise and flat places next to each other, as textures have them.
    fn pixels(w: u32, h: u32, n: usize) -> Vec<u8> {
        let mut seed = 0x2545_F491_4F6C_DD1Du64 ^ u64::from(w) << 8 ^ n as u64;
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let r = seed.to_le_bytes();
            let c = match (x / 37 + y / 29) % 4 {
                0 => [r[0], r[1], r[2], r[3]],
                1 => [(x + y) as u8 ^ (r[0] & 3), (x * 2) as u8, y as u8, 255],
                2 => [9, 9, 9, 255],
                _ => [(x * y / 50) as u8, r[1] & 15, 128, (y * 3) as u8],
            };
            c.into_iter().take(n)
        }).collect()
    }

    fn written(w: u32, h: u32, n: usize, how: CompressionType, filter: FilterType) -> Vec<u8> {
        let mut out = vec![];
        let color = if n == 3 { ExtendedColorType::Rgb8 } else { ExtendedColorType::Rgba8 };
        PngEncoder::new_with_quality(&mut out, how, filter).write_image(&pixels(w, h, n), w, h, color).unwrap();
        out
    }

    /// Streams of every kind of block, codes of every length, and repetitions near and far.
    #[test]
    fn a_stream_is_what_was_written_in_it() {
        use std::io::Write as _;
        let mut seed = 77u64;
        for kind in 0..6 {
            // (The higher, the more uneven: some codes are then as long as they may be.)
            let bytes: Vec<u8> = (0..50_000).map(|i| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let r = (seed >> 40) as u32;
                match kind {
                    0 => r as u8,
                    1 => (r.trailing_zeros() * 9) as u8,
                    2 => ((r & 0xffff) * (r >> 16 & 0xff) >> 16) as u8,
                    3 => if i / 700 % 3 == 0 { r as u8 } else { (i % 3) as u8 },
                    4 => (i / 997 * 31 + i % 7) as u8,
                    _ => 5,
                }
            }).collect();
            for level in [0, 1, 6, 9] {
                let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::new(level));
                z.write_all(&bytes).unwrap();
                let stream = z.finish().unwrap();
                for parts in [1, 4] {
                    let read = inflate(&stream, bytes.len(), &limits(), parts).or_else(|| inflate(&stream, bytes.len(), &limits(), 1));
                    let read = read.unwrap_or_else(|| panic!("nothing: kind {kind}, level {level}, {parts} parts"));
                    let read: Vec<u8> = read.0.iter().flat_map(|p| p.bytes[p.skip..].iter().copied()).collect();
                    let at = read.iter().zip(&bytes).position(|(a, b)| a != b).or((read.len() != bytes.len()).then_some(read.len()));
                    assert_eq!(at, None, "kind {kind}, level {level}, {parts} parts");
                }
            }
        }
    }

    #[test]
    fn it_is_what_the_image_crate_reads_in_however_many_parts() {
        let (mut read, mut cut) = (0, 0);
        for (w, h) in [(1, 1), (61, 40), (400, 330)] {
            for n in [3, 4] {
                for how in [CompressionType::Fast, CompressionType::Default, CompressionType::Best, CompressionType::Uncompressed] {
                    for filter in [FilterType::NoFilter, FilterType::Sub, FilterType::Up, FilterType::Avg, FilterType::Paeth, FilterType::Adaptive] {
                        // (The large ones, which are of several blocks: some of them, for the time it takes.)
                        if w > 200 && (n == 4 || !matches!(how, CompressionType::Default)) {
                            continue;
                        }
                        let file = written(w, h, n, how, filter);
                        let theirs = image::load_from_memory(&file).unwrap().into_rgba8();
                        for parts in [1, 2, 5] {
                            assert!(read_in_parts(&file, &limits(), parts, 1, false, &|| ()) == Some((theirs.clone(), None)), "{w}x{h} of {n}, {how:?} {filter:?} in {parts}");
                            read += 1;
                        }
                        let png = Png::of(&file).unwrap();
                        let data = &png.stream[2..];
                        cut += usize::from(begins(data, data.len() * 4, data.len() * 8).is_some());
                    }
                }
            }
        }
        assert_eq!(read, (2 * 2 * 4 + 1) * 6 * 3);
        assert!(cut > 2, "some of them can be read in parts: {cut}");
    }

    #[test]
    fn a_file_that_is_not_whole_or_not_plain_is_left_to_the_image_crate() {
        let whole = written(400, 330, 3, CompressionType::Default, FilterType::Adaptive);
        let read = |f: &[u8], parts| read_in_parts(f, &limits(), parts, 1, false, &|| ());
        assert!(read(&whole, 4).is_some());
        for parts in [1, 4] {
            assert!(read(&whole[..whole.len() / 2], parts).is_none());
            assert!(read(&[], parts).is_none());
            // One bit wrong anywhere: in the file's own sum of it first, and then with that sum made right again.
            for at in (60..whole.len() - 20).step_by(whole.len() / 23) {
                let mut f = whole.clone();
                f[at] ^= 16;
                assert!(read(&f, parts).is_none());
                let (kind, long) = (37, u32::from_be_bytes(f[33..37].try_into().unwrap()) as usize);
                if at < kind + 4 + long {
                    let sum = crc32fast::hash(&f[kind..kind + 4 + long]).to_be_bytes();
                    f[kind + 4 + long..kind + 8 + long].copy_from_slice(&sum);
                    assert!(read(&f, parts).is_none(), "wrong at {at}");
                }
            }
        }
        // One that is seen through where it has a certain colour.
        let mut small = vec![];
        PngEncoder::new(&mut small).write_image(&[7; 48], 4, 4, ExtendedColorType::Rgb8).unwrap();
        assert!(read(&small, 2).is_some());
        let mut chunk = b"tRNS\0\x07\0\x07\0\x07".to_vec();
        chunk.extend(crc32fast::hash(&chunk).to_be_bytes());
        small.splice(33..33, 6u32.to_be_bytes().into_iter().chain(chunk));
        assert!(image::load_from_memory(&small).unwrap().into_rgba8()[(0, 0)][3] == 0 && read(&small, 2).is_none());
    }

    #[test]
    fn a_very_large_one_comes_in_its_two_smaller_sizes() {
        for (w, h, n) in [(4096, 12, 3), (8, 4096, 4), (8192, 8, 4)] {
            let file = written(w, h, n, CompressionType::Default, FilterType::Adaptive);
            let theirs = image::load_from_memory(&file).unwrap().into_rgba8();
            let (two, one) = texture::two_smaller(&theirs, w.max(h) / 2048).unwrap();
            for parts in [1, 3, 6] {
                assert!(read_in_parts(&file, &limits(), parts, 1, true, &|| ()) == Some((two.clone(), Some(one.clone()))), "{w}x{h} in {parts}");
                assert!(read_in_parts(&file, &limits(), parts, 1, false, &|| ()) == Some((theirs.clone(), None)));
            }
        }
    }

    #[test]
    fn grey_ones_and_those_of_sixteen_bits_are_read_too() {
        let (w, h) = (61, 90);
        let mut kinds = 0;
        for (n, color) in [(1, ExtendedColorType::L8), (2, ExtendedColorType::La8), (2, ExtendedColorType::L16), (4, ExtendedColorType::La16), (6, ExtendedColorType::Rgb16), (8, ExtendedColorType::Rgba16)] {
            for filter in [FilterType::NoFilter, FilterType::Sub, FilterType::Up, FilterType::Avg, FilterType::Paeth, FilterType::Adaptive] {
                let mut file = vec![];
                PngEncoder::new_with_quality(&mut file, CompressionType::Default, filter).write_image(&pixels(w * n, h, 1), w, h, color).unwrap();
                let theirs = image::load_from_memory(&file).unwrap().into_rgba8();
                for parts in [1, 4] {
                    assert!(read_in_parts(&file, &limits(), parts, 1, false, &|| ()) == Some((theirs.clone(), None)), "{color:?} {filter:?} in {parts}");
                }
                kinds += 1;
            }
        }
        assert_eq!(kinds, 36);
    }

    #[test]
    fn what_a_file_needs_is_known_from_its_head() {
        let needs = |file: &[u8]| super::needs(&mut std::io::Cursor::new(file), file.len() as u64);
        for (n, color) in [(1, ExtendedColorType::L8), (3, ExtendedColorType::Rgb8), (8, ExtendedColorType::Rgba16)] {
            let mut file = vec![];
            PngEncoder::new(&mut file).write_image(&vec![9; 40 * 30 * n], 40, 30, color).unwrap();
            let lines = (40 * n as u64 + 1) * 30;
            assert_eq!(needs(&file), Some(2 * file.len() as u64 + lines + lines / 4));
            // Another chunk before the stream is stepped over; one that leaves the file to the `image` crate is seen.
            let with = |kind: &[u8; 4]| [&file[..33], &6u32.to_be_bytes(), kind, &[0; 10], &file[33..]].concat();
            assert!(needs(&with(b"iTXt")).is_some());
            assert_eq!((needs(&with(b"tRNS")), needs(&file[..40]), needs(&file[..20])), (None, None, None));
        }
    }

    #[test]
    fn lines_are_the_same_where_they_go_from_one_piece_to_the_next() {
        let piece = |at: usize, skip: usize, bytes: &[u8]| Piece { at, skip, bytes: [&vec![255; skip], bytes].concat() };
        let raw = Raw(vec![piece(0, 3, &[0, 1, 2]), piece(3, 0, &[3]), piece(4, 5, &[4, 5, 6, 7])]);
        for at in 0..8u8 {
            assert_eq!(raw.at(at.into()), at);
            for to in at..=8 {
                let long = usize::from(to - at);
                assert_eq!(raw.get(at.into(), long, &mut vec![1, 2, 3]), (at..to).collect::<Vec<_>>());
            }
        }
    }
}
