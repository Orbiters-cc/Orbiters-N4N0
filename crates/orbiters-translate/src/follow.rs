//! A line of text followed through the frames of a window (batch 2026-11-30 M, round 9): what keeps a translation on the screen
//! over the line it translates while the view moves under it, in VRChat's desktop mode.
//!
//! On a screen there is no headset: the view turns with the mouse and walks with the keys, and nothing outside VRChat says
//! where it looks. But a translation's world point is the very text it translates, and that text is in every frame of VRChat's
//! window: following its pixels is the projection of the world point, whatever moved (a turn, a look up, a step, a jump, a
//! crouch), with no camera model and whatever avatar is worn. [`locate`] finds a line's picture (its template, cut from the
//! look it was read in) in a region of a newer frame: normalised cross-correlation, coarse to fine, to a fraction of a pixel.
//! A match under [`TRUSTED`] is no match: the line went out of view or behind something, and the translation must not pretend
//! to be over it.

/// A grey picture, a byte a pixel, rows of `w`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gray {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// A match this good (normalised cross-correlation, -1 to 1) or better is the line.
pub const TRUSTED: f32 = 0.7;
/// A template with less contrast than this (grey levels, standard deviation) cannot be followed.
const FLAT: f32 = 4.0;

impl Gray {
    /// From BGRA rows of `stride` bytes (a capture's), `w` by `h`.
    pub fn from_bgra(bytes: &[u8], stride: u32, w: u32, h: u32) -> Self {
        Self::from_4(bytes, stride, w, h, [2, 1, 0])
    }

    /// From RGBA rows of `stride` bytes, `w` by `h`.
    pub fn from_rgba(bytes: &[u8], stride: u32, w: u32, h: u32) -> Self {
        Self::from_4(bytes, stride, w, h, [0, 1, 2])
    }

    fn from_4(bytes: &[u8], stride: u32, w: u32, h: u32, rgb: [usize; 3]) -> Self {
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            let row = (y * stride) as usize;
            for x in 0..w {
                let i = row + (x * 4) as usize;
                let p = bytes.get(i..i + 4).unwrap_or(&[0; 4]);
                px.push(((77 * p[rgb[0]] as u32 + 150 * p[rgb[1]] as u32 + 29 * p[rgb[2]] as u32) >> 8) as u8);
            }
        }
        Self { w, h, px }
    }

    /// A quarter of the size, each pixel the mean of sixteen, from BGRA rows of `stride` bytes, `w` by `h` (a Mac's capture, whose pixels are in memory the
    /// processor reads: 1440 rows at 60 a second, where Windows' graphics card does this).
    pub fn quarter_of_bgra(bytes: &[u8], stride: usize, w: usize, h: usize) -> Self {
        let (tw, th) = (w / 4, h / 4);
        let mut px = vec![0u8; tw * th];
        if tw == 0 || stride < w * 4 || bytes.len() < stride * (th * 4 - usize::from(th > 0)) + w * 4 * usize::from(th > 0) {
            return Self { w: tw as u32, h: th as u32, px };
        }
        for (y, out) in px.chunks_exact_mut(tw).enumerate() {
            let rows: [&[u8]; 4] = std::array::from_fn(|k| &bytes[(y * 4 + k) * stride..][..tw * 16]);
            let mut done = 0;
            #[cfg(target_arch = "aarch64")]
            {
                use std::arch::aarch64::*;
                while done + 4 <= tw {
                    // SAFETY: NEON is always there on this processor; sixteen pixels (64 bytes) from `done * 16` lie inside each row, and four bytes inside `out`.
                    unsafe {
                        let mut sums = [vdupq_n_u16(0); 3];
                        for row in rows {
                            let p = vld4q_u8(row.as_ptr().add(done * 16));
                            sums[0] = vpadalq_u8(sums[0], p.0);
                            sums[1] = vpadalq_u8(sums[1], p.1);
                            sums[2] = vpadalq_u8(sums[2], p.2);
                        }
                        // Sixteen pixels' sums of each colour, weighed as every grey here is.
                        let [b, g, r] = sums.map(|s| vpaddlq_u16(s));
                        let grey = vmlaq_n_u32(vmlaq_n_u32(vmulq_n_u32(g, 150), r, 77), b, 29);
                        let four = vmovn_u32(vshrq_n_u32::<12>(grey));
                        let four = vmovn_u16(vcombine_u16(four, four));
                        vst1_lane_u32::<0>(out.as_mut_ptr().add(done).cast(), vreinterpret_u32_u8(four));
                    }
                    done += 4;
                }
            }
            for (x, grey) in out.iter_mut().enumerate().skip(done) {
                let mut sums = [0u32; 3];
                for row in rows {
                    for p in row[x * 16..][..16].chunks_exact(4) {
                        for (s, v) in sums.iter_mut().zip(p) {
                            *s += u32::from(*v);
                        }
                    }
                }
                *grey = ((29 * sums[0] + 150 * sums[1] + 77 * sums[2]) >> 12) as u8;
            }
        }
        Self { w: tw as u32, h: th as u32, px }
    }

    pub fn at(&self, x: u32, y: u32) -> u8 {
        self.px[(y * self.w + x) as usize]
    }

    /// The part `[x, y, w, h]` (clipped to the picture).
    pub fn cut(&self, part: [u32; 4]) -> Gray {
        let (x0, y0) = (part[0].min(self.w), part[1].min(self.h));
        let (w, h) = (part[2].min(self.w - x0), part[3].min(self.h - y0));
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in y0..y0 + h {
            let row = (y * self.w) as usize;
            px.extend_from_slice(&self.px[row + x0 as usize..row + (x0 + w) as usize]);
        }
        Gray { w, h, px }
    }

    /// Half the size, each pixel the mean of four.
    pub fn half(&self) -> Gray {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let s = self.at(2 * x, 2 * y) as u32 + self.at(2 * x + 1, 2 * y) as u32 + self.at(2 * x, 2 * y + 1) as u32 + self.at(2 * x + 1, 2 * y + 1) as u32;
                px.push((s / 4) as u8);
            }
        }
        Gray { w, h, px }
    }
}

/// A template's own sums, the same wherever it is laid: of its pixels, and of their squares.
fn sums(t: &Gray) -> [f64; 2] {
    let (sum, squares) = t.px.iter().fold((0u64, 0u64), |(s, q), p| (s + u64::from(*p), q + u64::from(*p) * u64::from(*p)));
    [sum as f64, squares as f64]
}

/// The normalised cross-correlation of `t` (its [`sums`]) with `r` placed at `(x, y)` in it (both wholly inside); `None` for a
/// flat template or region. Summed in whole numbers a row at a time: exact, and many pixels at once.
fn ncc(t: &Gray, of_t: [f64; 2], r: &Gray, x: u32, y: u32) -> Option<f32> {
    let n = f64::from(t.w * t.h);
    let [st, stt] = of_t;
    let vt = stt - st * st / n;
    if vt <= f64::from(FLAT * FLAT) * n {
        return None;
    }
    let mut all = [0u64; 3];
    for ty in 0..t.h {
        let trow = (ty * t.w) as usize;
        let rrow = ((y + ty) * r.w + x) as usize;
        let mut row = [0u32; 3];
        for (a, b) in t.px[trow..trow + t.w as usize].iter().zip(&r.px[rrow..rrow + t.w as usize]) {
            row[0] += u32::from(*b);
            row[1] += u32::from(u16::from(*b) * u16::from(*b));
            row[2] += u32::from(u16::from(*a) * u16::from(*b));
        }
        all.iter_mut().zip(row).for_each(|(all, row)| *all += u64::from(row));
    }
    let [sr, srr, str_] = all.map(|v| v as f64);
    let vr = srr - sr * sr / n;
    if vr <= 1e-3 {
        return None;
    }
    Some(((str_ - st * sr / n) / (vt * vr).sqrt()) as f32)
}

/// The best placement of `t` in `r` with its corner within `[x0, x1] x [y0, y1]` (clipped to where it fits), and its score.
fn best(t: &Gray, r: &Gray, x0: i32, x1: i32, y0: i32, y1: i32) -> Option<(i32, i32, f32)> {
    if t.w > r.w || t.h > r.h {
        return None;
    }
    let (mx, my) = ((r.w - t.w) as i32, (r.h - t.h) as i32);
    let own = sums(t);
    let mut out: Option<(i32, i32, f32)> = None;
    for y in y0.max(0)..=y1.min(my) {
        for x in x0.max(0)..=x1.min(mx) {
            if let Some(s) = ncc(t, own, r, x as u32, y as u32) {
                if out.is_none_or(|o| s > o.2) {
                    out = Some((x, y, s));
                }
            }
        }
    }
    out
}

/// The `of` best placements of `t` in `r`, none beside another.
fn best_of(t: &Gray, r: &Gray, of: usize) -> Vec<(i32, i32, f32)> {
    let mut out: Vec<(i32, i32, f32)> = Vec::new();
    if t.w > r.w || t.h > r.h {
        return out;
    }
    let own = sums(t);
    for y in 0..=(r.h - t.h) {
        for x in 0..=(r.w - t.w) {
            let Some(s) = ncc(t, own, r, x, y).filter(|s| out.len() < of || out.last().is_some_and(|l| *s > l.2)) else { continue };
            let (x, y) = (x as i32, y as i32);
            match out.iter().position(|o| (o.0 - x).abs() <= 2 && (o.1 - y).abs() <= 2) {
                Some(i) if out[i].2 >= s => continue,
                Some(i) => drop(out.remove(i)),
                None if out.len() == of => drop(out.pop()),
                None => {}
            }
            out.insert(out.partition_point(|o| o.2 > s), (x, y, s));
        }
    }
    out
}

/// Where `template` lies in `region`: its corner's place in the region (pixels, to a fraction) and how well it matches
/// (normalised cross-correlation). The whole region is searched at a quarter of the size, then the best refined at half and at
/// full size, then to a fraction of a pixel from its neighbours. `None` when the template is flat or the region too small.
pub fn locate(template: &Gray, region: &Gray) -> Option<([f32; 2], f32)> {
    locate_of(template, region, 1)
}

/// [`locate`] where the region is large and other text in it may look as alike at a quarter of the size: the best `of` places there are each looked at closer.
pub fn locate_of(template: &Gray, region: &Gray, of: usize) -> Option<([f32; 2], f32)> {
    if template.w < 8 || template.h < 8 || template.w > region.w || template.h > region.h {
        return None;
    }
    let (t1, r1) = (template.half(), region.half());
    let (t2, r2) = (t1.half(), r1.half());
    // Coarse: everywhere, when the template is still large enough at a quarter.
    let (mut x, mut y) = if t2.w >= 4 && t2.h >= 3 {
        let places = if of > 1 && t2.w >= 16 && t2.h >= 8 {
            // Large enough for an eighth, a sixteenth of the work: the best few of those go on.
            let mut few: Vec<_> = best_of(&t2.half(), &r2.half(), of).into_iter().filter_map(|(x, y, _)| best(&t2, &r2, 2 * x - 2, 2 * x + 2, 2 * y - 2, 2 * y + 2)).collect();
            few.sort_by(|a, b| b.2.total_cmp(&a.2));
            few.truncate(of / 4);
            few
        } else if of > 1 {
            best_of(&t2, &r2, of)
        } else {
            best(&t2, &r2, 0, i32::MAX, 0, i32::MAX).into_iter().collect()
        };
        let closer = places.into_iter().filter_map(|(x, y, _)| best(&t1, &r1, 2 * x - 2, 2 * x + 2, 2 * y - 2, 2 * y + 2));
        let (x, y, _) = closer.reduce(|a, b| if b.2 > a.2 { b } else { a })?;
        (2 * x, 2 * y)
    } else {
        let (x, y, _) = best(&t1, &r1, 0, i32::MAX, 0, i32::MAX)?;
        (2 * x, 2 * y)
    };
    let (bx, by, score) = best(template, region, x - 2, x + 2, y - 2, y + 2)?;
    (x, y) = (bx, by);
    // A fraction of a pixel: a parabola through each axis' neighbours.
    let frac = |m: Option<f32>, c: f32, p: Option<f32>| match (m, p) {
        (Some(m), Some(p)) if m + p - 2.0 * c < -1e-6 => (0.5 * (m - p) / (m + p - 2.0 * c)).clamp(-0.5, 0.5),
        _ => 0.0,
    };
    let own = sums(template);
    let at = |dx: i32, dy: i32| {
        let (px, py) = (x + dx, y + dy);
        (px >= 0 && py >= 0 && px as u32 + template.w <= region.w && py as u32 + template.h <= region.h).then(|| ncc(template, own, region, px as u32, py as u32)).flatten()
    };
    let fx = frac(at(-1, 0), score, at(1, 0));
    let fy = frac(at(0, -1), score, at(0, 1));
    Some(([x as f32 + fx, y as f32 + fy], score))
}

/// A line followed: where its template's corner was found last (client pixels), how fast it moved (pixels a second), when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Followed {
    pub at: [f32; 2],
    pub velocity: [f32; 2],
    pub when: f64,
    pub score: f32,
}

/// How far a newer frame is searched about where a line can be (pixels): at least this, and half as far again as it moved at its
/// speed since the last frame (its speed changing: a turn slowing, reversing), up to the most; a line lost is looked for this
/// far about its last place.
pub const SEARCH_LEAST: f32 = 24.0;
pub const SEARCH_MOST: f32 = 240.0;
/// How long a line lost (out of view for a moment, the view turning faster than it is followed) is looked for again about its
/// last place before it is given up until the text is read again. Meanwhile its translation does not show.
pub const RECOVER_S: f64 = 1.0;
// Each line keeps the picture it was read with. Cutting it again from the newest frame whenever it is found less alike (0.9)
// was measured (round 9): walking to a sign it was never lost, but each cut moved it a little off its text, 11.5 px median and
// 30 px p95 of a 1080p window walking, 18 to 22 px p95 looking up and down or flicking. A line that changed too much goes and
// is read again: a translation never stays beside its text.

/// A line followed: where it was found last and whether it was found in the latest frame (`seen`; not seen, its translation does
/// not show: it never stays where its text is not).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub last: Followed,
    pub seen: bool,
    /// The next search goes as far as the follower goes (the first after a look, which took a moment to read: the view may have
    /// moved meanwhile).
    pub wide: bool,
}

impl Track {
    /// A line read at `at` (its template's corner, client pixels) at `now`.
    pub fn new(at: [f32; 2], now: f64) -> Self {
        Self { last: Followed { at, velocity: [0.0; 2], when: now, score: 1.0 }, seen: true, wide: true }
    }

    /// Where its corner may be at `now`, `[x0, y0, x1, y1]`: between where it was and where its speed puts it, with room for a
    /// change of speed; lost or wide, anywhere [`SEARCH_MOST`] about its last place.
    pub fn span(&self, now: f64) -> [f32; 4] {
        let l = &self.last;
        if self.wide || !self.seen {
            return [l.at[0] - SEARCH_MOST, l.at[1] - SEARCH_MOST, l.at[0] + SEARCH_MOST, l.at[1] + SEARCH_MOST];
        }
        let dt = (now - l.when).clamp(0.0, 0.25) as f32;
        let to = [l.at[0] + l.velocity[0] * dt, l.at[1] + l.velocity[1] * dt];
        let room = (SEARCH_LEAST + 0.5 * l.velocity[0].hypot(l.velocity[1]) * dt).min(SEARCH_MOST);
        [l.at[0].min(to[0]) - room, l.at[1].min(to[1]) - room, l.at[0].max(to[0]) + room, l.at[1].max(to[1]) + room]
    }

    /// The part of a frame of `size` to search at `now` for a template of `t` pixels: `[x, y, w, h]`, inside the frame. `None`
    /// when the template no longer fits in it.
    pub fn region(&self, now: f64, size: [u32; 2], t: [u32; 2]) -> Option<[u32; 4]> {
        if t[0] > size[0] || t[1] > size[1] {
            return None;
        }
        let [x0, y0, x1, y1] = self.span(now);
        let (mx, my) = ((size[0] - t[0]) as f32, (size[1] - t[1]) as f32);
        let (x0, y0) = (x0.round().clamp(0.0, mx), y0.round().clamp(0.0, my));
        let (x1, y1) = (x1.round().clamp(x0, mx), y1.round().clamp(y0, my));
        Some([x0 as u32, y0 as u32, (x1 - x0) as u32 + t[0], (y1 - y0) as u32 + t[1]])
    }

    /// What the search of `region` found (its corner in the region, and the match), at `now`.
    pub fn found(&mut self, region: [u32; 4], hit: Option<([f32; 2], f32)>, now: f64) {
        self.wide = false;
        match hit {
            Some((p, score)) if score >= TRUSTED => {
                let at = [region[0] as f32 + p[0], region[1] as f32 + p[1]];
                self.last = moved(&self.last, at, score, now);
                self.seen = true;
            }
            _ => self.seen = false,
        }
    }

    /// Where its translation goes now (its corner), when it was found in the latest frame.
    pub fn shown(&self) -> Option<[f32; 2]> {
        self.seen.then_some(self.last.at)
    }

    /// Lost too long: given up until the text is read again.
    pub fn given_up(&self, now: f64) -> bool {
        !self.seen && now - self.last.when > RECOVER_S
    }
}

/// A new place found at `now` (client pixels, score): the line's speed learnt from it (a little smoothed; none after a gap).
pub fn moved(last: &Followed, at: [f32; 2], score: f32, now: f64) -> Followed {
    let dt = (now - last.when) as f32;
    let velocity = if dt > 1e-3 && dt < 0.25 {
        let v = [(at[0] - last.at[0]) / dt, (at[1] - last.at[1]) / dt];
        [0.5 * last.velocity[0] + 0.5 * v[0], 0.5 * last.velocity[1] + 0.5 * v[1]]
    } else {
        [0.0; 2]
    };
    Followed { at, velocity, when: now, score }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with texture at several scales and nothing repeating (noise, blurred, with sharp strokes over it).
    pub(crate) fn scene(w: u32, h: u32, seed: u32) -> Gray {
        let mut s = seed.wrapping_mul(2654435761).wrapping_add(12345);
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let raw: Vec<u32> = (0..w * h).map(|_| next() % 256).collect();
        let mut px = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                // A 5 x 5 box blur of the noise: blotches a few pixels wide.
                let (mut sum, mut n) = (0u32, 0u32);
                for yy in y.saturating_sub(2)..(y + 3).min(h) {
                    for xx in x.saturating_sub(2)..(x + 3).min(w) {
                        sum += raw[(yy * w + xx) as usize];
                        n += 1;
                    }
                }
                px[(y * w + x) as usize] = (sum / n) as u8;
            }
        }
        // Strokes: short dark bars, as letters make.
        for _ in 0..(w * h / 400) {
            let (x, y, l, vertical) = (next() % w, next() % h, 3 + next() % 9, next() % 2 == 0);
            for k in 0..l {
                let (px_, py_) = if vertical { (x, y + k) } else { (x + k, y) };
                if px_ < w && py_ < h {
                    px[(py_ * w + px_) as usize] = 20;
                }
            }
        }
        Gray { w, h, px }
    }

    /// A Mac's capture made smaller in one go is the picture the rest of the follower was measured on: each quarter pixel within two greys of the halved halves'.
    #[test]
    fn a_quarter_of_a_capture_is_what_halving_it_twice_gives() {
        for (w, h, more) in [(64u32, 32u32, 0u32), (87, 45, 28), (16, 4, 64), (3, 3, 0)] {
            let stride = w * 4 + more;
            let mut bgra = vec![0u8; (stride * h) as usize];
            let mut seed = 7u32;
            for (i, b) in bgra.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *b = ((seed >> 24) as u8 / 2).wrapping_add((i % 97) as u8);
            }
            let quarter = Gray::quarter_of_bgra(&bgra, stride as usize, w as usize, h as usize);
            assert_eq!((quarter.w, quarter.h), (w / 4, h / 4));
            for y in 0..quarter.h {
                for x in 0..quarter.w {
                    let mut sum = 0.0;
                    for (dx, dy) in (0..16).map(|k| (k % 4, k / 4)) {
                        let at = ((y * 4 + dy) * stride + (x * 4 + dx) * 4) as usize;
                        sum += 0.114 * f64::from(bgra[at]) + 0.587 * f64::from(bgra[at + 1]) + 0.299 * f64::from(bgra[at + 2]);
                    }
                    let got = f64::from(quarter.at(x, y));
                    assert!((got - sum / 16.0).abs() <= 2.0, "{w}x{h} at {x},{y}: {got} for {}", sum / 16.0);
                }
            }
        }
        // Rows that end early (a frame of another size) give an empty picture, never a read past them.
        assert_eq!(Gray::quarter_of_bgra(&[0; 100], 256, 64, 32).px.iter().max(), Some(&0));
    }

    #[test]
    fn a_line_is_found_where_the_view_moved_it_to_a_fraction_of_a_pixel() {
        let world = scene(900, 500, 3);
        let template = world.cut([300, 200, 180, 40]);
        for (dx, dy) in [(0i32, 0i32), (37, -12), (-110, 45), (5, 75), (-150, -80)] {
            let region = world.cut([(300 - 160) as u32, (200 - 120) as u32, 500, 280]);
            // The template is at (160, 120) in the region; the "view moved" so the line is at +dx, +dy: cut the region elsewhere.
            let region_moved = world.cut([(300 - 160 - dx) as u32, (200 - 120 - dy) as u32, 500, 280]);
            let (at, score) = locate(&template, &region_moved).expect("found");
            assert!(score > 0.99, "{score}");
            assert!((at[0] - (160 + dx) as f32).abs() < 0.5 && (at[1] - (120 + dy) as f32).abs() < 0.5, "{at:?} for {dx},{dy}");
            let _ = region;
        }
    }

    #[test]
    fn a_line_out_of_view_is_not_found() {
        let template = scene(900, 500, 3).cut([300, 200, 180, 40]);
        let other = scene(500, 280, 99);
        let found = locate(&template, &other).map(|f| f.1).unwrap_or(-1.0);
        assert!(found < TRUSTED, "{found}");
        // A flat region (a wall) is no place for it either.
        let wall = Gray { w: 500, h: 280, px: vec![90; 500 * 280] };
        assert!(locate(&template, &wall).is_none_or(|f| f.1 < TRUSTED));
    }

    #[test]
    fn the_search_spans_where_a_line_was_and_where_its_speed_puts_it() {
        let mut t = Track::new([100.0, 100.0], 1.0);
        assert_eq!(t.span(1.0), [100.0 - SEARCH_MOST, 100.0 - SEARCH_MOST, 100.0 + SEARCH_MOST, 100.0 + SEARCH_MOST], "first: wide");
        t.found([0, 0, 0, 0], Some(([100.0, 100.0], 1.0)), 1.0);
        assert_eq!(t.span(1.016), [100.0 - SEARCH_LEAST, 100.0 - SEARCH_LEAST, 100.0 + SEARCH_LEAST, 100.0 + SEARCH_LEAST], "still: the least");
        t.found([0, 0, 0, 0], Some(([160.0, 100.0], 1.0)), 1.016);
        let [x0, _, x1, _] = t.span(1.032);
        assert!(x0 < 160.0 - SEARCH_LEAST && x1 > 160.0 + 0.5 * 1875.0 * 0.016, "back where it was (a reversal) and on at its speed: {x0} {x1}");
    }

    #[test]
    fn a_lost_line_is_hidden_looked_for_again_and_given_up_after_a_while() {
        let mut t = Track::new([100.0, 100.0], 0.0);
        t.found([0, 0, 0, 0], Some(([100.0, 100.0], 1.0)), 0.0);
        t.found([0, 0, 0, 0], Some(([0.0, 0.0], 0.2)), 0.1);
        assert_eq!(t.shown(), None, "not found: its translation does not show");
        assert_eq!(t.span(0.2)[0], 100.0 - SEARCH_MOST, "looked for widely about its last place");
        assert!(!t.given_up(0.9));
        t.found([50, 60, 0, 0], Some(([10.0, 5.0], 0.95)), 0.5);
        assert_eq!(t.shown(), Some([60.0, 65.0]), "found again");
        t.found([0, 0, 0, 0], None, 0.6);
        assert!(t.given_up(0.5 + RECOVER_S + 0.01));
        // The region stays inside the frame, and a template that no longer fits has none.
        let r = t.region(0.7, [960, 540], [100, 30]).expect("fits");
        assert!(r[0] + r[2] <= 960 && r[1] + r[3] <= 540, "{r:?}");
        assert_eq!(t.region(0.7, [960, 540], [1000, 30]), None);
    }
}

#[cfg(test)]
#[path = "follow_measure.rs"]
mod measure;
