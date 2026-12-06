//! How far VRChat's camera's picture moved since it was read (batch 1207): its translations follow it instead of hiding.
//!
//! Enzo's session (2026-12-05 20:45Z): the camera, held in his hands and passed from one to the other, was never still enough for the
//! old rule (most of seven patches unchanged in two frames in a row), so every translation read was hidden at once ("I don't see any
//! translation"). A held camera mostly turns a little: its picture slides. Each frame is made small and grey ([`Thumb`]); the slide
//! from the picture that was read is found by matching ([`Tracker`]), and the translations are drawn slid by as much. When no slide
//! matches (a fast turn to elsewhere, another scene) they hide until the picture is steady again, and it is read then.

use std::time::{Duration, Instant};

/// Pixels of the camera's picture per side of a [`Thumb`] cell.
const THUMB: u32 = 4;
/// Thumb pixels per side of a coarse cell (the search's first level).
const COARSE: usize = 4;
/// How far a frame may slide from the last one, in coarse cells, searched around the last slide.
const NEAR: i32 = 8;
/// How far the first search after a loss looks, in coarse cells (about a third of the picture's width).
const WIDE: i32 = 30;
/// The largest mean grey difference (0-255) of a match accepted, each picture's own mean grey taken off first (a world's eye adaptation or
/// bloom brightens the whole picture: still the same picture).
const MATCH_MAD: f32 = 16.0;
/// A match must be this much better than the usual candidate (its median): a plain picture matches anywhere, so nowhere.
const DISTINCT: f32 = 0.6;
/// ... and than the best candidate more than a cell away from it (a horizon or a row of bars matches all along itself: no slide).
const UNIQUE: f32 = 0.8;
/// A picture whose candidates differ by less than this on the median has too little detail to follow.
const DETAIL: f32 = 3.0;
/// The share of the picture the two must still have in common.
const OVERLAP: f32 = 0.45;
/// A picture is steady once it slid less than this (of its width) from frame to frame for [`STEADY_FOR`].
const STEADY_STEP: f32 = 0.006;
const STEADY_FOR: Duration = Duration::from_millis(200);

/// A frame made small and grey: one byte per [`THUMB`] x [`THUMB`] block.
#[derive(Clone, Debug)]
pub(crate) struct Thumb {
    w: usize,
    h: usize,
    px: Vec<u8>,
    coarse: Vec<u8>,
    cw: usize,
    ch: usize,
    /// The mean grey.
    mean: i32,
}

impl Thumb {
    /// From 4-byte pixels (`bgra`: blue first) of `size`, `stride` bytes a row.
    pub(crate) fn of(data: &[u8], stride: usize, size: [u32; 2], bgra: bool) -> Option<Self> {
        let (w, h) = ((size[0] / THUMB) as usize, (size[1] / THUMB) as usize);
        if w < COARSE * 8 || h < COARSE * 8 {
            return None;
        }
        let (rb, bb) = if bgra { (2, 0) } else { (0, 2) };
        let mut px = vec![0u8; w * h];
        for ty in 0..h {
            for tx in 0..w {
                let mut sum = 0u32;
                // Four of the block's sixteen pixels: enough for a grey that matches, a quarter of the reading.
                for (dx, dy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                    let i = (ty * THUMB as usize + dy) * stride + (tx * THUMB as usize + dx) * 4;
                    let Some(p) = data.get(i..i + 3) else { return None };
                    sum += (p[rb] as u32 * 77 + p[1] as u32 * 150 + p[bb] as u32 * 29) >> 8;
                }
                px[ty * w + tx] = (sum / 4) as u8;
            }
        }
        Some(Self::from_grey(w, h, px))
    }

    fn from_grey(w: usize, h: usize, px: Vec<u8>) -> Self {
        let (cw, ch) = (w / COARSE, h / COARSE);
        let mut coarse = vec![0u8; cw * ch];
        for cy in 0..ch {
            for cx in 0..cw {
                let mut sum = 0u32;
                for y in 0..COARSE {
                    for x in 0..COARSE {
                        sum += px[(cy * COARSE + y) * w + cx * COARSE + x] as u32;
                    }
                }
                coarse[cy * cw + cx] = (sum / (COARSE * COARSE) as u32) as u8;
            }
        }
        let mean = (px.iter().map(|&v| v as u64).sum::<u64>() / px.len().max(1) as u64) as i32;
        Self { w, h, px, coarse, cw, ch, mean }
    }
}

/// The mean grey difference of `b` against `a` slid by `d` (b at x is a at x - d), over what they share, every `step`th pixel, `b` made
/// `off` darker first (the two means' difference); `None` when they share too little.
#[allow(clippy::too_many_arguments)]
fn mad(a: &[u8], b: &[u8], w: usize, h: usize, d: (i32, i32), step: usize, off: i32) -> Option<f32> {
    let (x0, x1) = (d.0.max(0) as usize, (w as i32 + d.0.min(0)).max(0) as usize);
    let (y0, y1) = (d.1.max(0) as usize, (h as i32 + d.1.min(0)).max(0) as usize);
    if x1 <= x0 || y1 <= y0 || ((x1 - x0) * (y1 - y0)) as f32 <= OVERLAP * (w * h) as f32 {
        return None;
    }
    let (mut sum, mut n) = (0u32, 0u32);
    for y in (y0..y1).step_by(step) {
        let (rb, ra) = (y * w, (y as i32 - d.1) as usize * w);
        for x in (x0..x1).step_by(step) {
            sum += (b[rb + x] as i32 - off - a[ra + (x as i32 - d.0) as usize] as i32).unsigned_abs();
            n += 1;
        }
    }
    (n > 0).then(|| sum as f32 / n as f32)
}

/// The slide of `b` from `a` in thumb pixels, searched within `radius` coarse cells of `around` (thumb pixels), with how well it matched;
/// `None` when nothing matches clearly.
fn slide(a: &Thumb, b: &Thumb, around: [f32; 2], radius: i32) -> Option<[f32; 2]> {
    if a.w != b.w || a.h != b.h {
        return None;
    }
    let off = b.mean - a.mean;
    let c = ((around[0] / COARSE as f32).round() as i32, (around[1] / COARSE as f32).round() as i32);
    let mut scores: Vec<((i32, i32), f32)> = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
    for dy in c.1 - radius..=c.1 + radius {
        for dx in c.0 - radius..=c.0 + radius {
            if let Some(m) = mad(&a.coarse, &b.coarse, a.cw, a.ch, (dx, dy), 1, off) {
                scores.push(((dx, dy), m));
            }
        }
    }
    let &((cx, cy), coarse_best) = scores.iter().min_by(|x, y| x.1.total_cmp(&y.1))?;
    // The best other valley: a candidate no worse than its neighbours, more than two cells from the best (the best's own valley slopes
    // gently in a soft picture). Bars or a horizon make a trough of equal valleys all along them: a tie, no slide.
    let side = 2 * radius + 1;
    let mut grid = vec![f32::INFINITY; (side * side) as usize];
    for &((x, y), m) in &scores {
        grid[((y - c.1 + radius) * side + (x - c.0 + radius)) as usize] = m;
    }
    let at = |x: i32, y: i32| if (0..side).contains(&x) && (0..side).contains(&y) { grid[(y * side + x) as usize] } else { f32::INFINITY };
    let elsewhere = scores
        .iter()
        .filter(|((x, y), _)| (x - cx).abs().max((y - cy).abs()) > 2)
        .filter(|((x, y), m)| {
            let (gx, gy) = (x - c.0 + radius, y - c.1 + radius);
            [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)].iter().all(|(dx, dy)| *m <= at(gx + dx, gy + dy))
        })
        .map(|s| s.1)
        .min_by(f32::total_cmp);
    let mut all: Vec<f32> = scores.iter().map(|s| s.1).collect();
    all.sort_by(f32::total_cmp);
    let median = all[all.len() / 2];
    if coarse_best > MATCH_MAD || median < DETAIL || coarse_best > DISTINCT * median || elsewhere.is_some_and(|e| coarse_best >= UNIQUE * e) {
        return None;
    }
    // Refined on the thumb, every second pixel, around the coarse match; then a parabola through the neighbours for less than a pixel.
    let (fx, fy) = (cx * COARSE as i32, cy * COARSE as i32);
    let r = COARSE as i32 / 2 + 1;
    let mut fine: Option<((i32, i32), f32)> = None;
    for dy in fy - r..=fy + r {
        for dx in fx - r..=fx + r {
            if let Some(m) = mad(&a.px, &b.px, a.w, a.h, (dx, dy), 2, off) {
                if fine.is_none_or(|(_, b)| m < b) {
                    fine = Some(((dx, dy), m));
                }
            }
        }
    }
    let ((dx, dy), m) = fine?;
    if m > MATCH_MAD {
        return None;
    }
    let part = |minus: Option<f32>, plus: Option<f32>| match (minus, plus) {
        (Some(l), Some(r)) if l + r - 2.0 * m > 1e-3 => ((l - r) / (2.0 * (l + r - 2.0 * m))).clamp(-0.5, 0.5),
        _ => 0.0,
    };
    let sx = part(mad(&a.px, &b.px, a.w, a.h, (dx - 1, dy), 2, off), mad(&a.px, &b.px, a.w, a.h, (dx + 1, dy), 2, off));
    let sy = part(mad(&a.px, &b.px, a.w, a.h, (dx, dy - 1), 2, off), mad(&a.px, &b.px, a.w, a.h, (dx, dy + 1), 2, off));
    Some([dx as f32 + sx, dy as f32 + sy])
}

/// The mean grey difference of coarse cells under which a picture with too little detail to measure a slide counts as unchanged (a plain
/// wall with a small sign held still: the adversarial pass found such a picture never steady, so never read).
const SAME_MAD: f32 = 1.5;

/// `b` is `a` unchanged where `a` slid by `around` (thumb pixels), for a picture too plain for [`slide`]: its coarse cells differ by under
/// [`SAME_MAD`] on average, the two means' difference taken off.
fn unchanged(a: &Thumb, b: &Thumb, around: [f32; 2]) -> bool {
    if a.w != b.w || a.h != b.h {
        return false;
    }
    let d = ((around[0] / COARSE as f32).round() as i32, (around[1] / COARSE as f32).round() as i32);
    mad(&a.coarse, &b.coarse, a.cw, a.ch, d, 1, b.mean - a.mean).is_some_and(|m| m <= SAME_MAD)
}

/// The camera's picture followed from the one last read: where its translations are now, and whether it is steady enough to read again.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    read: Option<Thumb>,
    last: Option<Thumb>,
    last_at: Option<Instant>,
    /// The slide from the picture read, thumb pixels; `None` once lost.
    from_read: Option<[f32; 2]>,
    /// The last slide from the picture read that was found (where a lost picture is looked for again).
    found: [f32; 2],
    steady_since: Option<Instant>,
}

/// What a frame says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Followed {
    /// How far the picture read slid, as parts of the picture's width and height (right and down positive): `None` when it is lost (its
    /// translations hide), or before any picture was read.
    pub(crate) shift: Option<[f32; 2]>,
    /// Steady for [`STEADY_FOR`]: a read now sees what stays.
    pub(crate) steady: bool,
}

impl Tracker {
    /// A new frame.
    pub(crate) fn frame(&mut self, now: Instant, thumb: Thumb) -> Followed {
        // The step since the last frame: from the slide from the picture read while it is followed (one match a frame, not two).
        let was = self.from_read;
        if let (Some(read), Some(from)) = (&self.read, was) {
            // Too plain to measure but unchanged: where it was.
            self.from_read = slide(read, &thumb, from, NEAR).or_else(|| unchanged(read, &thumb, from).then_some(from));
        }
        let step = match (was, self.from_read) {
            (Some(a), Some(b)) => Some([b[0] - a[0], b[1] - a[1]]),
            _ => self.last.as_ref().and_then(|last| slide(last, &thumb, [0.0, 0.0], NEAR).or_else(|| unchanged(last, &thumb, [0.0, 0.0]).then_some([0.0, 0.0]))),
        };
        let still = step.is_some_and(|s| s[0].hypot(s[1]) < STEADY_STEP * thumb.w as f32);
        if still {
            // A picture that does not change comes rarely (Spout hands it over about once a second): steady from the frame before.
            self.steady_since.get_or_insert(self.last_at.unwrap_or(now));
        } else {
            self.steady_since = None;
        }
        if let Some(f) = self.from_read {
            self.found = f;
        }
        let shift = self.from_read.map(|s| [s[0] / thumb.w as f32, s[1] / thumb.h as f32]);
        self.last = Some(thumb);
        self.last_at = Some(now);
        Followed { shift, steady: self.steady_since.is_some_and(|t| now.saturating_duration_since(t) >= STEADY_FOR) }
    }

    /// The last frame was read (its translations are those shown now): slides are measured from it.
    pub(crate) fn read_now(&mut self) {
        self.read = self.last.clone();
        self.from_read = self.read.as_ref().map(|_| [0.0, 0.0]);
        self.found = [0.0, 0.0];
    }

    /// Lost: the picture read no longer matches (its translations hide until the next read).
    pub(crate) fn lost(&self) -> bool {
        self.read.is_some() && self.from_read.is_none()
    }

    /// A frame lost after a read is looked for widely once (a fast turn and back): the slide found, as [`Followed::shift`] (the
    /// translations show there at once, not at the read's place for a frame: the adversarial pass's finding 1).
    pub(crate) fn search_again(&mut self) -> Option<[f32; 2]> {
        let (read, last) = (self.read.as_ref()?, self.last.as_ref()?);
        self.from_read = slide(read, last, self.found, NEAR).or_else(|| slide(read, last, [0.0, 0.0], WIDE));
        let f = self.from_read?;
        self.found = f;
        Some([f[0] / last.w as f32, f[1] / last.h as f32])
    }
}

/// Where the camera's translations (drawn for the picture read) show over its screen when that picture slid by `shift` (parts of its width
/// and height, right and down positive): the part of their texture still over the screen (`u0, v0, u1, v1`), and where that part's middle
/// lies from the screen's middle (parts of its width and height, right and **up** positive, as the panel's axes).
pub(crate) fn crop(shift: [f32; 2]) -> ([f32; 4], [f32; 2]) {
    let s = [shift[0].clamp(-0.95, 0.95), shift[1].clamp(-0.95, 0.95)];
    let (u0, u1) = ((-s[0]).max(0.0), (1.0 - s[0]).min(1.0));
    let (v0, v1) = ((-s[1]).max(0.0), (1.0 - s[1]).min(1.0));
    let mid = [(u0 + u1) / 2.0 + s[0] - 0.5, -((v0 + v1) / 2.0 + s[1] - 0.5)];
    ([u0, v0, u1, v1], mid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with text-like detail: words of several greys on a few panels, never repeating (blocks placed by a fixed pseudo-random
    /// sequence in the world, the picture a window on it at `at`).
    fn scene(w: usize, h: usize, at: [i32; 2]) -> Thumb {
        let mut seed = 0x2545_f491_u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let (ww, wh) = (w as i64 + 400, h as i64 + 300);
        let mut world = vec![90u8; (ww * wh) as usize];
        for _ in 0..900 {
            let (x, y) = (next(ww as u64) as i64, next(wh as u64) as i64);
            let (bw, bh) = (3 + next(22) as i64, 2 + next(7) as i64);
            let g = next(256) as u8;
            for yy in y..(y + bh).min(wh) {
                for xx in x..(x + bw).min(ww) {
                    world[(yy * ww + xx) as usize] = g;
                }
            }
        }
        let mut px = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let (wx, wy) = (x as i64 - at[0] as i64 + 200, y as i64 - at[1] as i64 + 150);
                px[y * w + x] = world[(wy.clamp(0, wh - 1) * ww + wx.clamp(0, ww - 1)) as usize];
            }
        }
        Thumb::from_grey(w, h, px)
    }

    #[test]
    fn a_slide_is_found_within_a_pixel() {
        let a = scene(480, 270, [0, 0]);
        for d in [[0, 0], [7, -3], [-25, 11], [38, 20], [-60, -30]] {
            let b = scene(480, 270, d);
            let s = slide(&a, &b, [0.0, 0.0], WIDE).unwrap_or_else(|| panic!("{d:?} not found"));
            assert!((s[0] - d[0] as f32).abs() <= 1.0 && (s[1] - d[1] as f32).abs() <= 1.0, "{d:?}: {s:?}");
        }
    }

    #[test]
    fn a_plain_picture_or_another_scene_matches_nowhere() {
        let plain = Thumb::from_grey(480, 270, vec![120; 480 * 270]);
        assert_eq!(slide(&plain, &plain, [0.0, 0.0], NEAR), None, "a plain picture has no slide");
        let a = scene(480, 270, [0, 0]);
        let other = Thumb::from_grey(480, 270, (0..480 * 270).map(|i| ((i * 2_654_435_761u64 as usize) >> 7) as u8).collect());
        assert_eq!(slide(&a, &other, [0.0, 0.0], WIDE), None, "another scene");
    }

    /// The whole picture brighter (eye adaptation, bloom): still the same picture, the same slide.
    #[test]
    fn a_brighter_picture_slides_the_same() {
        let a = scene(480, 270, [0, 0]);
        let mut b = scene(480, 270, [12, -5]);
        b.px.iter_mut().for_each(|v| *v = v.saturating_add(30).min(255));
        let b = Thumb::from_grey(480, 270, b.px.clone());
        let s = slide(&a, &b, [0.0, 0.0], NEAR).expect("found");
        assert!((s[0] - 12.0).abs() <= 1.0 && (s[1] + 5.0).abs() <= 1.0, "{s:?}");
    }

    /// Horizontal bars match all along themselves: no sideways slide can be told, so none is said.
    #[test]
    fn bars_alone_tell_no_slide() {
        let bars = |at: i32| Thumb::from_grey(480, 270, (0..480 * 270).map(|i| if ((i / 480) as i32 + at) / 6 % 2 == 0 { 200 } else { 30 }).collect());
        assert_eq!(slide(&bars(0), &bars(0), [0.0, 0.0], NEAR), None);
    }

    /// Enzo's held camera: the picture slides a few pixels every frame; the translations follow it, and it counts as steady only once it
    /// stops sliding.
    #[test]
    fn a_held_camera_is_followed_and_read_once_steady() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        t.frame(at(0), scene(480, 270, [0, 0]));
        t.read_now();
        let mut x = 0;
        for k in 1..=20u64 {
            x += 3;
            let f = t.frame(at(k * 16), scene(480, 270, [x, 0]));
            let s = f.shift.expect("followed");
            assert!((s[0] - x as f32 / 480.0).abs() < 2.0 / 480.0, "{k}: {s:?}");
            assert!(!f.steady, "sliding is never steady");
        }
        let mut steady = false;
        for k in 21..=40u64 {
            steady = t.frame(at(k * 16), scene(480, 270, [x, 0])).steady;
        }
        assert!(steady, "still for 300 ms: steady");
        assert!(!t.lost());
    }

    #[test]
    fn a_turn_away_is_lost_and_found_again_widely() {
        let mut t = Tracker::default();
        let t0 = Instant::now();
        t.frame(t0, scene(480, 270, [0, 0]));
        t.read_now();
        let other = Thumb::from_grey(480, 270, (0..480 * 270).map(|i| ((i * 2_654_435_761u64 as usize) >> 7) as u8).collect());
        assert_eq!(t.frame(t0 + Duration::from_millis(16), other).shift, None);
        assert!(t.lost());
        t.frame(t0 + Duration::from_millis(32), scene(480, 270, [90, 10]));
        let shift = t.search_again().expect("found again");
        assert!(!t.lost(), "back on the text read, a third of the picture over");
        assert!((shift[0] - 90.0 / 480.0).abs() < 2.0 / 480.0 && (shift[1] - 10.0 / 270.0).abs() < 2.0 / 270.0, "{shift:?}: shown where found");
    }

    /// The adversarial pass's finding 2: a plain picture (a small sign on a bare wall) has no slide to measure, yet held still it is steady
    /// and read, and its translations stay; moved off to another picture it is lost.
    #[test]
    fn a_plain_picture_held_still_is_read() {
        let plain = |v: u8| Thumb::from_grey(480, 270, vec![v; 480 * 270]);
        let mut t = Tracker::default();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        t.frame(ms(0), plain(90));
        assert!(t.frame(ms(250), plain(92)).steady, "unchanged (a little brighter) for 250 ms: steady");
        t.read_now();
        let f = t.frame(ms(300), plain(91));
        assert_eq!(f.shift, Some([0.0, 0.0]), "its translations stay");
        assert!(!t.lost());
        let away = t.frame(ms(316), scene(480, 270, [0, 0]));
        assert_eq!(away.shift, None, "another picture: lost");
    }

    /// The crop keeps the translations over the screen: slid right by a quarter, the texture's left three quarters show, their middle an
    /// eighth right of the screen's.
    #[test]
    fn the_crop_stays_over_the_screen() {
        let (b, mid) = crop([0.25, 0.0]);
        assert_eq!(b, [0.0, 0.0, 0.75, 1.0]);
        assert!((mid[0] - 0.125).abs() < 1e-6 && mid[1].abs() < 1e-6, "{mid:?}");
        let (b, mid) = crop([0.0, 0.2]);
        assert_eq!(b, [0.0, 0.0, 1.0, 0.8]);
        assert!((mid[1] + 0.1).abs() < 1e-6, "slid down: its middle is below: {mid:?}");
        let (b, mid) = crop([-0.1, -0.1]);
        assert_eq!(b, [0.1, 0.1, 1.0, 1.0]);
        assert!((mid[0] + 0.05).abs() < 1e-6 && (mid[1] - 0.05).abs() < 1e-6, "{mid:?}");
        assert_eq!(crop([0.0, 0.0]), ([0.0, 0.0, 1.0, 1.0], [0.0, 0.0]));
    }

    #[test]
    fn a_frame_is_made_small_and_grey() {
        let (w, h) = (1920u32, 1080u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        for (i, p) in data.chunks_mut(4).enumerate() {
            let x = i as u32 % w;
            p.copy_from_slice(if x < w / 2 { &[255, 255, 255, 255] } else { &[0, 0, 0, 255] });
        }
        let t = Thumb::of(&data, (w * 4) as usize, [w, h], true).unwrap();
        assert_eq!((t.w, t.h), (480, 270));
        assert_eq!(t.px[10], 255);
        assert_eq!(t.px[400], 0);
    }
}

