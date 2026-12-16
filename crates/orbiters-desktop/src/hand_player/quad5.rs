//! Finding hand player screens in a picture (VRChat's window, or a headset eye): the N4N0-Quad5 card of
//! notes-player-tech.md B.3, which the avatar draws on the screen in My video mode.
//!
//! The card (16:9, `u` across, `v` down, both 0..1; H = its height, W = 16/9 H) is a light field (#E0E0E0) with:
//! - on the left a 7 x 7 square tag: a dark ring of cells around 5 x 5 cells that carry 25 bits (light = 1, row by row
//!   from the top-left, high bit first): the magic 0x165, the broadcast's 8-bit id, their CRC-8;
//! - on the right the QR (read apart, once, by `orbiters-qr`);
//! - five marks: light discs in dark rings, four near the corners and one inside, which place the card exactly.
//!
//! Reading: the picture at a quarter of its size is cut into light and dark by the contrast of each small tile, dark
//! blobs shaped like a square are tried as the tag (light quiet zone around, dark ring, then the 25 bits, under each
//! of the four turns a card can be seen in: a mirrored card reads backwards and is refused), and the marks are then
//! looked for where the tag says they are, at full size, to place the card's corners to a fraction of a pixel.

/// Where things are on the card (B.3).
pub mod card {
    /// The card's width over its height.
    pub const ASPECT: f32 = 16.0 / 9.0;
    /// The tag's square: left, top, width (in `u`), height (in `v`).
    pub const TAG: [f32; 4] = [0.115, 0.210, 0.32625, 0.580];
    /// The QR's square, the same way.
    pub const QR: [f32; 4] = [0.595, 0.210, 0.32625, 0.580];
    /// The marks' centres M0..M4: top-left, top-right, bottom-right, bottom-left, inside.
    pub const MARKS: [[f32; 2]; 5] = [[0.048, 0.085], [0.952, 0.085], [0.952, 0.915], [0.048, 0.915], [0.518, 0.310]];
    /// A mark's light disc and dark ring radii, in card heights.
    pub const MARK_R: f32 = 0.032;
    pub const MOAT_R: f32 = 0.060;
    /// Light and dark, in sRGB.
    pub const LIGHT: u8 = 224;
    pub const DARK: u8 = 12;
}

/// The tag's 25 bits for broadcast `id` (`contracts n4n0::player::tag`, copied until that branch is on main).
pub fn tag_bits(id: u8) -> u32 {
    let high = (0x165u32 << 8) | id as u32;
    (high << 8) | crc8(high) as u32
}

/// CRC-8 of the tag's 17 high bits, most significant first (poly 0x07, init 0xFF).
pub fn crc8(bits17: u32) -> u8 {
    let mut crc: u8 = 0xFF;
    for i in (0..17).rev() {
        crc ^= (((bits17 >> i) & 1) as u8) << 7;
        crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
    }
    crc
}

/// The id carried by 25 bits, when they are a tag.
pub fn tag_id(bits: u32) -> Option<u8> {
    let high = bits >> 8;
    (high >> 8 == 0x165 && crc8(high) == (bits & 0xFF) as u8).then_some((high & 0xFF) as u8)
}

/// The tag of the card the avatar's screen shows its owner when it is on the world's video and the world shares no picture
/// (Toolkit's `N4N0HandPlayer.shader`, batch 1216): id 0 with its CRC's bits turned over, so never a broadcast's.
pub const NO_WORLD_VIDEO_BITS: u32 = 0x0165_0089;

/// What a tag's 25 bits say: a broadcast's id, or that the world shares no video picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Broadcast(u8),
    NoWorldVideo,
}

/// [`tag_id`], and the card that says the world shares no video picture.
pub fn tag_of(bits: u32) -> Option<Tag> {
    if bits == NO_WORLD_VIDEO_BITS {
        return Some(Tag::NoWorldVideo);
    }
    tag_id(bits).map(Tag::Broadcast)
}

/// A luma picture, one byte a pixel, rows top first.
#[derive(Clone)]
pub struct Luma {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Luma {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![0; width * height] }
    }

    /// From RGBA (Rec. 709 weights, integer).
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Self {
        let mut pixels = vec![0u8; width * height];
        for (i, px) in rgba.chunks_exact(4).take(width * height).enumerate() {
            pixels[i] = ((px[0] as u32 * 54 + px[1] as u32 * 183 + px[2] as u32 * 19) >> 8) as u8;
        }
        Self { width, height, pixels }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x]
    }

    /// Bilinear sample; `None` outside.
    pub fn sample(&self, x: f32, y: f32) -> Option<f32> {
        if !(x >= 0.0 && y >= 0.0 && x < (self.width - 1) as f32 && y < (self.height - 1) as f32) {
            return None;
        }
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |dx: usize, dy: usize| self.at(x0 + dx, y0 + dy) as f32;
        Some(p(0, 0) * (1.0 - fx) * (1.0 - fy) + p(1, 0) * fx * (1.0 - fy) + p(0, 1) * (1.0 - fx) * fy + p(1, 1) * fx * fy)
    }

    /// A box average down by `ds`.
    pub fn downsample(&self, ds: usize) -> Luma {
        let (w, h) = (self.width / ds, self.height / ds);
        let mut out = Luma::new(w, h);
        let n = (ds * ds) as u32;
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0u32;
                for dy in 0..ds {
                    let row = (y * ds + dy) * self.width + x * ds;
                    for dx in 0..ds {
                        sum += self.pixels[row + dx] as u32;
                    }
                }
                out.pixels[y * w + x] = (sum / n) as u8;
            }
        }
        out
    }
}

/// A plane-to-plane projection (row-major 3 x 3, the last element 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [f64; 9]);

impl Homography {
    /// The projection taking the four `from` points to the four `to` points.
    pub fn from_points(from: &[[f64; 2]], to: &[[f64; 2]]) -> Option<Self> {
        let n = from.len().min(to.len());
        if n < 4 {
            return None;
        }
        // Least squares on h (8 unknowns): normal equations, then Gaussian elimination.
        let mut ata = [[0f64; 8]; 8];
        let mut atb = [0f64; 8];
        for i in 0..n {
            let ([x, y], [u, v]) = (from[i], to[i]);
            let rows = [([x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y], u), ([0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y], v)];
            for (a, b) in rows {
                for r in 0..8 {
                    for c in 0..8 {
                        ata[r][c] += a[r] * a[c];
                    }
                    atb[r] += a[r] * b;
                }
            }
        }
        let h = solve8(ata, atb)?;
        Some(Self([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0]))
    }

    pub fn apply(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let m = &self.0;
        let w = m[6] * x + m[7] * y + m[8];
        [(m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w]
    }
}

fn solve8(mut a: [[f64; 8]; 8], mut b: [f64; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let pivot = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let f = a[row][col] / a[col][col];
                for k in col..8 {
                    a[row][k] -= f * a[col][k];
                }
                b[row] -= f * b[col];
            }
        }
    }
    let mut x = [0f64; 8];
    for i in 0..8 {
        x[i] = b[i] / a[i][i];
    }
    Some(x)
}

/// A card found in a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The broadcast id its tag carries (0 on the card that says the world shares no video picture).
    pub id: u8,
    /// The card that says the world shares no video picture ([`NO_WORLD_VIDEO_BITS`]).
    pub no_world_video: bool,
    pub local: bool,
    /// None for the standard broadcast CRC. Its size travels in PlayState.
    pub size: Option<u8>,
    pub tag_corners: Option<[[f32; 2]; 4]>,
    /// Card coordinates (`u`, `v` in 0..1) to picture pixels.
    pub card: Homography,
    /// The marks found at full size (M0..M4), picture pixels.
    pub marks: [Option<[f32; 2]>; 5],
    /// How far the marks lie from where the final fit puts them (pixels, root mean square); 0 with fewer than 5.
    pub rms_px: f32,
}

impl Found {
    pub fn marks_found(&self) -> usize {
        self.marks.iter().flatten().count()
    }

    /// The card's corners in the picture: top-left, top-right, bottom-right, bottom-left.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|p| {
            let q = self.card.apply(p);
            [q[0] as f32, q[1] as f32]
        })
    }
}

/// Finds the cards in `picture`, reading at `1/ds` of its size (4 for a window or an eye, 8 for a very large eye).
/// At most `max` cards, the largest first.
pub fn find(picture: &Luma, ds: usize, max: usize) -> Vec<Found> {
    let small = picture.downsample(ds.max(1));
    let dark = threshold(&small);
    let mut found: Vec<Found> = Vec::new();
    for blob in dark_blobs(&dark, small.width, small.height) {
        if found.len() >= max {
            break;
        }
        let Some(quad) = quad_of(&blob) else { continue };
        // Back to full-size pixels (a small pixel's centre).
        let full = quad.map(|[x, y]| [(x + 0.5) * ds as f64, (y + 0.5) * ds as f64]);
        let full = refine_square(picture, full).unwrap_or(full);
        if let Some(f) = read_tag(picture, full) {
            if !found.iter().any(|g| g.id == f.id && close(g, &f)) {
                found.push(f);
            }
        }
    }
    found
}

/// [`find`], then, when it found nothing, again at half that size: a card held close (the largest screen a hand's length
/// away) has a tag so large that its dark middle is flat at the first size, and reads at the second (seen live, batch 1214).
pub fn find_near_or_far(picture: &Luma, ds: usize, max: usize) -> Vec<Found> {
    let found = find(picture, ds, max);
    if found.is_empty() && picture.width / (ds * 2) >= 64 {
        return find(picture, ds * 2, max);
    }
    found
}

fn close(a: &Found, b: &Found) -> bool {
    let (p, q) = (a.card.apply([0.5, 0.5]), b.card.apply([0.5, 0.5]));
    (p[0] - q[0]).hypot(p[1] - q[1]) < 8.0
}

/// Dark (true) where a pixel is darker than the middle of its neighbourhood's range; nothing in flat places.
fn threshold(small: &Luma) -> Vec<bool> {
    const TS: usize = 4;
    let (w, h) = (small.width, small.height);
    let (tw, th) = (w.div_ceil(TS), h.div_ceil(TS));
    let mut lo = vec![255u8; tw * th];
    let mut hi = vec![0u8; tw * th];
    for y in 0..h {
        for x in 0..w {
            let v = small.at(x, y);
            let t = (y / TS) * tw + x / TS;
            lo[t] = lo[t].min(v);
            hi[t] = hi[t].max(v);
        }
    }
    // Each tile takes the range of the 5 x 5 tiles around it: an edge on a tile's border is seen from both sides, and the
    // middle of a tag's cell still sees the cell's edge up to 80 pixels wide at a quarter size (a card 1600 pixels wide, as
    // the avatar's own render of it).
    let mut lo3 = lo.clone();
    let mut hi3 = hi.clone();
    for ty in 0..th {
        for tx in 0..tw {
            let (mut l, mut u) = (255u8, 0u8);
            for dy in ty.saturating_sub(2)..(ty + 3).min(th) {
                for dx in tx.saturating_sub(2)..(tx + 3).min(tw) {
                    l = l.min(lo[dy * tw + dx]);
                    u = u.max(hi[dy * tw + dx]);
                }
            }
            lo3[ty * tw + tx] = l;
            hi3[ty * tw + tx] = u;
        }
    }
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let t = (y / TS) * tw + x / TS;
            let (l, u) = (lo3[t], hi3[t]);
            if u.saturating_sub(l) >= 30 {
                out[y * w + x] = small.at(x, y) < ((l as u16 + u as u16) / 2) as u8;
            }
        }
    }
    out
}

/// A dark blob: its outline's pixels (small-picture coordinates).
struct Blob {
    outline: Vec<[f64; 2]>,
    area: usize,
}

fn dark_blobs(dark: &[bool], w: usize, h: usize) -> Vec<Blob> {
    let mut seen = vec![false; w * h];
    let mut blobs = Vec::new();
    let mut stack = Vec::new();
    // A card may fill most of the picture (a screen held close): its tag is a third of its area.
    let max_area = w * h / 3;
    for start in 0..w * h {
        if !dark[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut area, mut outline) = (0usize, Vec::new());
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            area += 1;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            let mut edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx >= w || ny >= h {
                    continue;
                }
                let j = ny * w + nx;
                if dark[j] {
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                } else {
                    edge = true;
                }
            }
            if edge && outline.len() < 4096 {
                outline.push([x as f64, y as f64]);
            }
        }
        let (bw, bh) = (x1 + 1 - x0, y1 + 1 - y0);
        let fill = area as f64 / (bw * bh) as f64;
        if bw >= 6 && bh >= 6 && area >= 24 && area <= max_area && bw.max(bh) <= 4 * bw.min(bh) && (0.18..=0.95).contains(&fill) {
            blobs.push(Blob { outline, area });
        }
    }
    blobs.sort_by(|a, b| b.area.cmp(&a.area));
    blobs
}

/// The four corners of a square-ish outline, in the picture's clockwise order.
fn quad_of(blob: &Blob) -> Option<[[f64; 2]; 4]> {
    let pts = &blob.outline;
    let n = pts.len() as f64;
    let c = pts.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
    let far = |from: [f64; 2]| pts.iter().copied().max_by(|a, b| (a[0] - from[0]).hypot(a[1] - from[1]).total_cmp(&(b[0] - from[0]).hypot(b[1] - from[1])));
    let c0 = far(c)?;
    let c2 = far(c0)?;
    let cross = |p: [f64; 2]| (c2[0] - c0[0]) * (p[1] - c0[1]) - (c2[1] - c0[1]) * (p[0] - c0[0]);
    let c1 = pts.iter().copied().max_by(|a, b| cross(*a).total_cmp(&cross(*b)))?;
    let c3 = pts.iter().copied().min_by(|a, b| cross(*a).total_cmp(&cross(*b)))?;
    // A diagonal splits an affine square into two equal triangles.
    // If even four times the smaller area cannot cover the larger,
    // the longest chord may be a side (a steeply foreshortened tag).
    // Find the four extrema after normalizing the outline's principal
    // axes instead. The full-resolution edges and checksum still decide.
    let (a, b) = (cross(c1), -cross(c3));
    let mut q = if 4. * a.min(b) < a.max(b) {
        let (_, [dx, dy]) = fit_line(pts);
        let axes = |[x, y]: [f64; 2]| [(x-c[0])*dx + (y-c[1])*dy, (y-c[1])*dx - (x-c[0])*dy];
        let mut lo = [0f64; 2];
        let mut hi = [0f64; 2];
        for &p in pts {
            let v = axes(p);
            for i in 0..2 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        if w < 1. || h < 1. { return None; }
        let mut best = [f64::NEG_INFINITY; 4];
        let mut corners = [c; 4];
        for &p in pts {
            let [u, v] = axes(p);
            let (x, y) = (u / w, v / h);
            for (i, score) in [-x-y, x-y, x+y, y-x].into_iter().enumerate() {
                if score > best[i] {
                    best[i] = score;
                    corners[i] = p;
                }
            }
        }
        corners
    } else {
        if a <= 1. || b <= 1. { return None; }
        // Clockwise on screen (y down).
        [c0, c3, c2, c1]
    };
    // Each corner pushed out by half a pixel from the centre: the outline runs through the edge pixels' centres.
    for p in q.iter_mut() {
        let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
        let d = dx.hypot(dy).max(1e-6);
        *p = [p[0] + dx / d * 0.7, p[1] + dy / d * 0.7];
    }
    Some(q)
}

/// Each side of a square found small, put where the full-size picture's edge is (the steepest change across it), and
/// the corners made again from the four lines.
fn refine_square(picture: &Luma, quad: [[f64; 2]; 4]) -> Option<[[f64; 2]; 4]> {
    let mut lines = Vec::with_capacity(4);
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len < 8.0 {
            return None;
        }
        // Outward normal (the quad runs clockwise on screen, y down).
        let (nx, ny) = (-dy / len, dx / len);
        let centre = [(quad[0][0] + quad[2][0]) / 2.0, (quad[0][1] + quad[2][1]) / 2.0];
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let (nx, ny) = if (mid[0] - centre[0]) * nx + (mid[1] - centre[1]) * ny < 0.0 { (-nx, -ny) } else { (nx, ny) };
        let reach = (len * 0.08).clamp(2.0, 10.0);
        let mut points = Vec::new();
        for k in 1..8 {
            let f = k as f64 / 8.0;
            let p = [a[0] + dx * f, a[1] + dy * f];
            // Along the normal: the place where light (outside) turns dark (inside) fastest.
            let mut best = (0.0f64, None);
            let steps = (reach * 4.0) as i32;
            for s in -steps..steps {
                let t = s as f64 / 4.0;
                let out = picture.sample((p[0] + nx * (t + 0.5)) as f32, (p[1] + ny * (t + 0.5)) as f32);
                let inn = picture.sample((p[0] + nx * (t - 0.5)) as f32, (p[1] + ny * (t - 0.5)) as f32);
                if let (Some(o), Some(i)) = (out, inn) {
                    let g = (o - i) as f64;
                    if g > best.0 {
                        best = (g, Some(t));
                    }
                }
            }
            if let (g, Some(t)) = best {
                if g > 12.0 {
                    points.push([p[0] + nx * t, p[1] + ny * t]);
                }
            }
        }
        if points.len() < 4 {
            return None;
        }
        lines.push(fit_line(&points));
    }
    let mut out = [[0.0; 2]; 4];
    for i in 0..4 {
        // Corner i is where side i-1 meets side i.
        out[i] = intersect(lines[(i + 3) % 4], lines[i])?;
        let moved = (out[i][0] - quad[i][0]).hypot(out[i][1] - quad[i][1]);
        if moved > 12.0 {
            return None;
        }
    }
    Some(out)
}

/// A line through points: (a point on it, its direction).
fn fit_line(points: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    let n = points.len() as f64;
    let c = points.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (p[0] - c[0], p[1] - c[1]);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
    }
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    (c, [angle.cos(), angle.sin()])
}

fn intersect((p, d): ([f64; 2], [f64; 2]), (q, e): ([f64; 2], [f64; 2])) -> Option<[f64; 2]> {
    let den = d[0] * e[1] - d[1] * e[0];
    if den.abs() < 1e-9 {
        return None;
    }
    let t = ((q[0] - p[0]) * e[1] - (q[1] - p[1]) * e[0]) / den;
    Some([p[0] + d[0] * t, p[1] + d[1] * t])
}

/// Reads a candidate square as the tag: quiet zone, ring, bits, under each turn. A card seen in a mirror runs the other
/// way round and its bits never make a tag.
fn read_tag(picture: &Luma, quad: [[f64; 2]; 4]) -> Option<Found> {
    // The tag's corners in tag coordinates (0..1), the picture's clockwise order from top-left.
    let unit = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    for turn in 0..4 {
        let to: Vec<[f64; 2]> = (0..4).map(|k| quad[(k + turn) % 4]).collect();
        let h = Homography::from_points(&unit, &to)?;
        let at = |s: f64, t: f64| {
            let p = h.apply([s, t]);
            picture.sample(p[0] as f32, p[1] as f32)
        };
        // The quiet zone around (light) and the ring (dark).
        // A close screen can have a complete tag but only part of its white
        // margin in the client crop. Sample halfway into the margin on that
        // side only when the outer point is off-image. Still require all four
        // light references, all eight dark points and the complete checksum.
        let quiet: Vec<f32> = [(-0.08, 0.5), (1.08, 0.5), (0.5, -0.08), (0.5, 1.08)]
            .into_iter()
            .filter_map(|(s, t)| at(s, t).or_else(|| at((s + s.clamp(0., 1.)) / 2., (t + t.clamp(0., 1.)) / 2.)))
            .collect();
        let ring: Vec<f32> = [(0.5, 0.5), (3.5, 0.5), (6.5, 0.5), (0.5, 3.5), (6.5, 3.5), (0.5, 6.5), (3.5, 6.5), (6.5, 6.5)]
            .iter()
            .filter_map(|&(c, r)| at(c / 7.0, r / 7.0))
            .collect();
        if quiet.len() < 4 || ring.len() < 8 {
            return None;
        }
        let q_mean = quiet.iter().sum::<f32>() / 4.0;
        let r_mean = ring.iter().sum::<f32>() / 8.0;
        let r_max = ring.iter().copied().fold(0.0, f32::max);
        if q_mean < 45.0 || q_mean - r_mean < 28.0 || r_max > q_mean - 10.0 {
            return None;
        }
        let mut cells = [0f32; 25];
        for (i, cell) in cells.iter_mut().enumerate() {
            let (r, c) = ((i / 5) as f64, (i % 5) as f64);
            *cell = at((c + 1.5) / 7.0, (r + 1.5) / 7.0)?;
        }
        let threshold = (q_mean + r_mean) / 2.0;
        let bits = cells.iter().fold(0u32, |acc, &v| (acc << 1) | (v > threshold) as u32);
        let Some((id, local, size)) = screen_code(bits) else { continue };
        let mut found = place_card(picture, h, id);
        found.no_world_video = bits == NO_WORLD_VIDEO_BITS;
        found.local = local;
        found.size = size;
        return Some(found);
    }
    None
}

/// Try only the predicted tag and its five surrounding discs before scanning
/// the whole window. A projected tag is useful for identity, never as an
/// independent geometric confirmation. Do not retain any predicted corners.
pub(super) fn near_prior(picture: &Luma, prior: &Homography) -> Option<Found> {
    let [x, y, w, h] = card::TAG.map(f64::from);
    let quad = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| prior.apply(p));
    let mut found = read_tag(picture, quad)?;
    found.tag_corners = None;
    (found.marks_found() == 5 && found.rms_px < 1.).then_some(found)
}

/// Decode the optical size carried in the same header block as the size command.
fn screen_code(bits: u32) -> Option<(u8, bool, Option<u8>)> {
    use orbiters_n4n0::player::{LOCAL_MASK, SIZE_MASK};
    if let Some(tag) = tag_of(bits) {
        return Some((match tag { Tag::Broadcast(id) => id, Tag::NoWorldVideo => 0 }, false, None));
    }
    let id = (bits >> 8) as u8;
    let mask = bits ^ tag_bits(id);
    if let Some(size) = SIZE_MASK.iter().position(|&b| u32::from(b) == mask) {
        return Some((id, false, Some(size as u8)));
    }
    let size = LOCAL_MASK.iter().position(|&b| u32::from(b) == mask)?;
    (id == 0).then_some((0, true, Some(size as u8)))
}

/// Under a steep view a circular mark can be only a few pixels wide
/// across its minor axis. The ordinary circular moat test then samples
/// background. Reuse that same test in a small patch of the card plane,
/// where both the disc and the dark ring really are circular.
fn oblique_mark(picture: &Luma, card: &Homography, uv: [f64; 2]) -> Option<[f32; 2]> {
    let point = |x: f64, y: f64| card.apply([uv[0] + x / f64::from(card::ASPECT), uv[1] + y]);
    let [x, y] = point(0., 0.);
    let [a, b] = point(0.01, 0.);
    let [c, d] = point(0., 0.01);
    let (a, b, c, d) = (a - x, b - y, c - x, d - y);
    let area = (a * d - b * c).abs();
    // sum of squared singular values / determinant = aspect + 1/aspect.
    // Once aspect reaches 1.5, the narrow side of the moat at 4.6%
    // lies inside the nominal 3.2% disc on its long axis.
    if area < 0.1 || a*a + b*b + c*c + d*d < (1.5 + 1./1.5) * area { return None; }
    const SCALE: f32 = 200.;
    const MID: usize = 32;
    let centre = [MID as f32; 2];
    let project = |u: f32, v: f32| point(f64::from((u - centre[0]) / SCALE), f64::from((v - centre[1]) / SCALE)).map(|k| k as f32);
    let mut patch = Luma::new(2 * MID + 1, 2 * MID + 1);
    for (i, dst) in patch.pixels.iter_mut().enumerate() {
        let [u, v] = project((i % patch.width) as f32, (i / patch.width) as f32);
        *dst = picture.sample(u, v).unwrap_or(0.).round() as u8;
    }
    let [u, v] = refine_mark_within(&patch, centre, SCALE, SCALE * 0.085)?;
    // Padding must not stand in for an unseen dark ring. The four corners
    // enclose every spoke of the moat in this rectified patch.
    let radius = SCALE * card::MOAT_R;
    for x in [u - radius, u + radius] {
        for y in [v - radius, v + radius] {
            let [a, b] = project(x, y);
            picture.sample(a, b)?;
        }
    }
    Some(project(u, v))
}

/// From the tag's projection to the card's, refined by the marks.
fn place_card(picture: &Luma, tag: Homography, id: u8) -> Found {
    let [tu, tv, tw, th] = card::TAG.map(|v| v as f64);
    // Card (u, v) to tag (s, t), then through the tag's projection.
    let via_tag = |u: f64, v: f64| tag.apply([(u - tu) / tw, (v - tv) / th]);
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let projected: Vec<[f64; 2]> = corners.iter().map(|c| via_tag(c[0], c[1])).collect();
    let mut card_h = Homography::from_points(&corners, &projected).expect("a square's projection");
    let mut marks: [Option<[f32; 2]>; 5] = [None; 5];
    // The marks nearest the tag first (M4, then the left ones), then the far ones, each fit helping place the next.
    for order in [[4usize, 0, 3], [1, 2, usize::MAX]] {
        for &m in order.iter().filter(|&&m| m < 5) {
            let [u, v] = card::MARKS[m].map(|x| x as f64);
            let p = card_h.apply([u, v]);
            // A card height in pixels here (from the projection), for the mark's size.
            let up = card_h.apply([u, v - 0.05]);
            let height_px = ((p[0] - up[0]).hypot(p[1] - up[1]) / 0.05) as f32;
            marks[m] = refine_mark(picture, [p[0] as f32, p[1] as f32], height_px)
                .or_else(|| oblique_mark(picture, &card_h, [u, v]));
        }
        // Refit through the tag's corners and the marks found.
        let mut from: Vec<[f64; 2]> = Vec::new();
        let mut to: Vec<[f64; 2]> = Vec::new();
        for (k, c) in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].iter().enumerate() {
            from.push([tu + c[0] * tw, tv + c[1] * th]);
            to.push(tag.apply(*c));
            let _ = k;
        }
        for (m, found) in marks.iter().enumerate() {
            if let Some(p) = found {
                // A mark counts as much as the four tag corners together: it is found to a fraction of a pixel.
                for _ in 0..4 {
                    from.push(card::MARKS[m].map(|x| x as f64));
                    to.push([p[0] as f64, p[1] as f64]);
                }
            }
        }
        if let Some(h) = Homography::from_points(&from, &to) {
            card_h = h;
        }
    }
    // With four marks or more, the marks alone place the card.
    let found: Vec<(usize, [f32; 2])> = marks.iter().enumerate().filter_map(|(m, p)| p.map(|p| (m, p))).collect();
    let mut rms_px = 0.0;
    if found.len() >= 4 {
        let from: Vec<[f64; 2]> = found.iter().map(|(m, _)| card::MARKS[*m].map(|x| x as f64)).collect();
        let to: Vec<[f64; 2]> = found.iter().map(|(_, p)| [p[0] as f64, p[1] as f64]).collect();
        if let Some(h) = Homography::from_points(&from, &to) {
            card_h = h;
            let sq: f64 = from.iter().zip(&to).map(|(f, t)| { let q = h.apply(*f); (q[0] - t[0]).powi(2) + (q[1] - t[1]).powi(2) }).sum();
            rms_px = (sq / from.len() as f64).sqrt() as f32;
        }
    }
    let tag_corners = corners.map(|[u,v]| via_tag(u,v).map(|p| p as f32));
    Found { id, no_world_video: false, local: false, size: None, tag_corners: Some(tag_corners), card: card_h, marks, rms_px }
}

/// A card already followed, found again by its four corner marks alone where `prior` (card coordinates to picture pixels)
/// says it was, each looked for within `reach_px` of there: what is left to read when our own video lies over its middle
/// (the eye reads the headset's picture with our overlays in it; the video leaves holes over the corner marks, batch 1216).
/// The fifth mark counts when it shows too. `None` with fewer than four marks.
pub fn track(picture: &Luma, prior: &Homography, id: u8, reach_px: f32) -> Option<Found> {
    let mut marks: [Option<[f32; 2]>; 5] = [None; 5];
    for (m, slot) in marks.iter_mut().enumerate() {
        let [u, v] = card::MARKS[m].map(|x| x as f64);
        let p = prior.apply([u, v]);
        let up = prior.apply([u, v - 0.05]);
        let height_px = ((p[0] - up[0]).hypot(p[1] - up[1]) / 0.05) as f32;
        *slot = refine_mark_within(picture, [p[0] as f32, p[1] as f32], height_px, reach_px);
    }
    if marks[..4].iter().any(Option::is_none) {
        return None;
    }
    // The fifth lies under the video: what looks like it there (a bright spot ringed by dark, 155 px off in the sandbox's
    // eye) would bend the card. It counts only where the four corners put it, within a third of its disc.
    let corners: Vec<[f64; 2]> = (0..4).map(|m| card::MARKS[m].map(|x| x as f64)).collect();
    let at: Vec<[f64; 2]> = marks[..4].iter().flatten().map(|p| [p[0] as f64, p[1] as f64]).collect();
    let by_corners = Homography::from_points(&corners, &at)?;
    if let Some(p) = marks[4] {
        let [u, v] = card::MARKS[4].map(|x| x as f64);
        let q = by_corners.apply([u, v]);
        let up = by_corners.apply([u, v - 0.05]);
        let disc_px = (q[0] - up[0]).hypot(q[1] - up[1]) / 0.05 * f64::from(card::MARK_R);
        if (q[0] - f64::from(p[0])).hypot(q[1] - f64::from(p[1])) > disc_px / 3.0 {
            marks[4] = None;
        }
    }
    let found: Vec<(usize, [f32; 2])> = marks.iter().enumerate().filter_map(|(m, p)| p.map(|p| (m, p))).collect();
    let from: Vec<[f64; 2]> = found.iter().map(|(m, _)| card::MARKS[*m].map(|x| x as f64)).collect();
    let to: Vec<[f64; 2]> = found.iter().map(|(_, p)| [p[0] as f64, p[1] as f64]).collect();
    let h = Homography::from_points(&from, &to)?;
    let sq: f64 = from.iter().zip(&to).map(|(f, t)| { let q = h.apply(*f); (q[0] - t[0]).powi(2) + (q[1] - t[1]).powi(2) }).sum();
    let rms_px = (sq / from.len() as f64).sqrt() as f32;
    Some(Found { id, no_world_video: false, local: false, size: None, tag_corners: None, card: h, marks, rms_px })
}

/// A mark's light disc near `at` (full-size pixels), a card being `height_px` tall there: the centre of the light blob
/// ringed by dark, weighted by how light each pixel is above the threshold.
fn refine_mark(picture: &Luma, at: [f32; 2], height_px: f32) -> Option<[f32; 2]> {
    refine_mark_within(picture, at, height_px, 0.0)
}

/// [`refine_mark`], the disc looked for within `within` pixels of `at` (at least its ring's radius).
pub(super) fn refine_mark_within(picture: &Luma, at: [f32; 2], height_px: f32, within: f32) -> Option<[f32; 2]> {
    refine_ring(picture, at, height_px, within, false, Some)
}

/// A broad search alongside a movie also sees its pixels and QR modules.
/// Require the outer light paper too, beyond the dark rim.
pub(super) fn refine_ring(picture: &Luma, at: [f32; 2], height_px: f32, within: f32, paper: bool,
                          confirm: impl Fn([f32; 2]) -> Option<[f32; 2]>) -> Option<[f32; 2]> {
    let disc = card::MARK_R * height_px;
    let moat = card::MOAT_R * height_px;
    if disc < 1.5 {
        return None;
    }
    // Where the card is known to a fraction of its ring, a window a little larger than the ring; followed, one that also
    // holds a disc `within` away.
    let (within, reach) = if within <= moat { (moat, (moat * 1.4).ceil() as i32) } else { (within, (within + moat * 1.2).ceil() as i32) };
    let (cx, cy) = (at[0].round() as i32, at[1].round() as i32);
    // The window, cut at the picture's sides (a card near the eye's side: its corner marks were never followed there, as a
    // window past the side was refused, batch 1216); a disc cut by a side touches the window's border and is not taken.
    let (x0, y0) = ((cx - reach).max(1), (cy - reach).max(1));
    let (x1, y1) = ((cx + reach).min(picture.width as i32 - 2), (cy + reach).min(picture.height as i32 - 2));
    if x1 - x0 < 2 * (moat as i32) || y1 - y0 < 2 * (moat as i32) {
        return None;
    }
    let (wide, tall) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let get = |x: usize, y: usize| picture.at(x0 as usize + x, y0 as usize + y);
    let (mut lo, mut hi) = (255u8, 0u8);
    for y in 0..tall {
        for x in 0..wide {
            let v = get(x, y);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if hi.saturating_sub(lo) < 28 {
        return None;
    }
    let thr = (lo as f32 + hi as f32) / 2.0;
    // Light blobs of the window; the one not touching its border, of a disc's size, nearest the prediction.
    let mut label = vec![0u32; wide * tall];
    let mut candidates: Vec<(f32, [f32; 2])> = Vec::new();
    let mut next = 0u32;
    let mut stack = Vec::new();
    for sy in 0..tall {
        for sx in 0..wide {
            let i = sy * wide + sx;
            if label[i] != 0 || (get(sx, sy) as f32) <= thr {
                continue;
            }
            next += 1;
            label[i] = next;
            stack.push(i);
            let (mut n, mut wsum, mut xs, mut ys, mut border) = (0usize, 0f32, 0f32, 0f32, false);
            while let Some(j) = stack.pop() {
                let (x, y) = (j % wide, j / wide);
                let v = get(x, y) as f32 - thr;
                n += 1;
                wsum += v;
                xs += v * x as f32;
                ys += v * y as f32;
                if x == 0 || y == 0 || x + 1 == wide || y + 1 == tall {
                    border = true;
                }
                for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                    if nx < wide && ny < tall {
                        let k = ny * wide + nx;
                        if label[k] == 0 && (get(nx, ny) as f32) > thr {
                            label[k] = next;
                            stack.push(k);
                        }
                    }
                }
            }
            let expected = std::f32::consts::PI * disc * disc;
            if border || wsum <= 0.0 || (n as f32) < expected * 0.3 || (n as f32) > expected * 3.0 {
                continue;
            }
            let c = [x0 as f32 + xs / wsum, y0 as f32 + ys / wsum];
            let d = (c[0] - at[0]).hypot(c[1] - at[1]);
            if d < within {
                candidates.push((d, c));
            }
        }
    }
    // The nearest whose ring around it is dark: eight spokes at the ring's middle (in a wide window, what else is light
    // there, a video's bright spots, has no such ring).
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let r = (disc + moat) / 2.0;
    candidates.into_iter().map(|(_, c)| c).filter(|c| {
        let dark = (0..8)
            .filter(|k| {
                let a = *k as f32 * std::f32::consts::FRAC_PI_4;
                picture.sample(c[0] + r * a.cos(), c[1] + r * a.sin()).is_some_and(|v| v < thr)
            })
            .count();
        dark >= 6 && (!paper || (0..8)
            .filter(|k| {
                let a = *k as f32 * std::f32::consts::FRAC_PI_4;
                let outer = moat + disc * 0.34;
                picture.sample(c[0] + outer * a.cos(), c[1] + outer * a.sin()).is_some_and(|v| v > thr)
            })
            .count() >= 4)
    }).find_map(confirm)
}

/// Draws a card into `picture` through `place` (card coordinates to picture pixels), as the avatar does: for tests, and
/// as the reference of what the avatar must draw. `qr`: 625 modules, row-major, dark = true.
pub fn draw_card(picture: &mut Luma, place: &Homography, id: Option<u8>, qr: Option<&[bool]>) {
    draw_card_tag(picture, place, id.map(tag_bits), qr);
}

/// [`draw_card`] with the tag's 25 bits as they are (the card that says the world shares no video picture).
pub fn draw_card_tag(picture: &mut Luma, place: &Homography, bits: Option<u32>, qr: Option<&[bool]>) {
    // The inverse projection, picture to card, by solving from the corners the other way round.
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let projected: Vec<[f64; 2]> = corners.iter().map(|c| place.apply(*c)).collect();
    let back = Homography::from_points(&projected, &corners).expect("invertible");
    let (x0, x1) = projected.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[0]), a.1.max(p[0])));
    let (y0, y1) = projected.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
    for y in (y0.floor().max(0.0) as usize)..(y1.ceil().min(picture.height as f64) as usize) {
        for x in (x0.floor().max(0.0) as usize)..(x1.ceil().min(picture.width as f64) as usize) {
            // 4 samples a pixel, for edges as a camera sees them.
            let mut sum = 0u32;
            let mut inside = 0;
            for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let [u, v] = back.apply([x as f64 + ox, y as f64 + oy]);
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                inside += 1;
                sum += card_luma(u, v, bits, qr) as u32;
            }
            if inside > 0 {
                let old = picture.pixels[y * picture.width + x] as u32;
                picture.pixels[y * picture.width + x] = ((sum + old * (4 - inside)) / 4) as u8;
            }
        }
    }
}

/// The card's shade at (u, v).
pub fn card_luma(u: f64, v: f64, bits: Option<u32>, qr: Option<&[bool]>) -> u8 {
    let aspect = card::ASPECT as f64;
    for [mu, mv] in card::MARKS {
        let d = ((u - mu as f64) * aspect).hypot(v - mv as f64);
        if d <= card::MARK_R as f64 {
            return card::LIGHT;
        }
        if d <= card::MOAT_R as f64 {
            return card::DARK;
        }
    }
    let [tu, tv, tw, th] = card::TAG.map(|x| x as f64);
    let (s, t) = ((u - tu) / tw, (v - tv) / th);
    if (0.0..1.0).contains(&s) && (0.0..1.0).contains(&t) {
        let (c, r) = ((s * 7.0) as usize, (t * 7.0) as usize);
        if c == 0 || r == 0 || c == 6 || r == 6 {
            return card::DARK;
        }
        let Some(bits) = bits else { return card::LIGHT };
        let i = (r - 1) * 5 + (c - 1);
        return if (bits >> (24 - i)) & 1 == 1 { card::LIGHT } else { card::DARK };
    }
    let [qu, qv, qw, qh] = card::QR.map(|x| x as f64);
    let (s, t) = ((u - qu) / qw, (v - qv) / qh);
    if let (Some(qr), true) = (qr, (0.0..1.0).contains(&s) && (0.0..1.0).contains(&t)) {
        let (c, r) = ((s * 25.0) as usize, (t * 25.0) as usize);
        return if qr.get(r * 25 + c).copied().unwrap_or(false) { 14 } else { card::LIGHT };
    }
    card::LIGHT
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of a busy world: smooth shades and blocks of every brightness.
    fn world(width: usize, height: usize, seed: u32) -> Luma {
        let mut l = Luma::new(width, height);
        let mut s = seed;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        for y in 0..height {
            for x in 0..width {
                l.pixels[y * width + x] = (60.0 + 40.0 * ((x as f32 * 0.01).sin() + (y as f32 * 0.013).cos())) as u8;
            }
        }
        for _ in 0..60 {
            let (bx, by, bw, bh, v) = (rnd() as usize % width, rnd() as usize % height, 10 + rnd() as usize % 120, 10 + rnd() as usize % 90, (rnd() % 256) as u8);
            for y in by..(by + bh).min(height) {
                for x in bx..(bx + bw).min(width) {
                    l.pixels[y * width + x] = v;
                }
            }
        }
        l
    }

    /// A card `width_px` wide, centred at (cx, cy), turned by `yaw` (seen at an angle: its far side shorter) and rolled.
    fn place(cx: f64, cy: f64, width_px: f64, yaw_deg: f64, roll_deg: f64) -> Homography {
        let (w, h) = (width_px, width_px / card::ASPECT as f64);
        let shrink = yaw_deg.to_radians().cos();
        let taper = 1.0 - 0.25 * yaw_deg.to_radians().sin();
        let pts = [[-w / 2.0 * shrink, -h / 2.0], [w / 2.0 * shrink, -h / 2.0 * taper], [w / 2.0 * shrink, h / 2.0 * taper], [-w / 2.0 * shrink, h / 2.0]];
        let (sr, cr) = roll_deg.to_radians().sin_cos();
        let to: Vec<[f64; 2]> = pts.iter().map(|p| [cx + p[0] * cr - p[1] * sr, cy + p[0] * sr + p[1] * cr]).collect();
        Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &to).unwrap()
    }

    fn corner_error(found: &Found, truth: &Homography) -> f64 {
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
            .iter()
            .map(|c| {
                let (a, b) = (found.card.apply(*c), truth.apply(*c));
                (a[0] - b[0]).hypot(a[1] - b[1])
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn the_tag_is_the_contract_s() {
        assert_eq!(crc8(0x165 << 8 | 7), 0x63);
        assert_eq!(crc8(0x165 << 8 | 42), 0xA0);
        for id in [0u8, 7, 42, 199, 255] {
            assert_eq!(tag_id(tag_bits(id)), Some(id));
        }
        // One bit wrong anywhere is no tag.
        for bit in 0..25 {
            assert_eq!(tag_id(tag_bits(42) ^ (1 << bit)), None, "bit {bit}");
        }
    }

    #[test]
    fn a_card_is_found_and_placed_to_a_pixel_at_sizes_and_angles() {
        for (width, yaw, roll) in [(220.0, 0.0, 0.0), (320.0, 20.0, 5.0), (480.0, 35.0, -12.0), (720.0, 0.0, 30.0), (400.0, 45.0, 0.0)] {
            let mut pic = world(1920, 1080, 7);
            let truth = place(900.0, 520.0, width, yaw, roll);
            draw_card(&mut pic, &truth, Some(42), None);
            let found = find(&pic, 4, 4);
            assert_eq!(found.len(), 1, "width {width} yaw {yaw} roll {roll}");
            let f = &found[0];
            assert_eq!(f.id, 42);
            assert!(f.marks_found() >= 4, "width {width} yaw {yaw}: {} marks", f.marks_found());
            let err = corner_error(f, &truth);
            assert!(err < 1.5, "width {width} yaw {yaw} roll {roll}: corners {err:.2} px off");
        }
    }

    #[test]
    fn a_mirrored_card_is_never_read() {
        let mut pic = world(1920, 1080, 11);
        // Left and right swapped: what a mirror shows.
        let mirrored = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &[[1200.0, 300.0], [800.0, 300.0], [800.0, 525.0], [1200.0, 525.0]]).unwrap();
        draw_card(&mut pic, &mirrored, Some(42), None);
        assert!(find(&pic, 4, 4).is_empty());
    }

    #[test]
    fn busy_pictures_give_no_false_card() {
        for seed in 1..40 {
            assert!(find(&world(1920, 1080, seed), 4, 4).is_empty(), "seed {seed}");
        }
    }

    #[test]
    fn three_cards_in_one_picture_are_told_apart() {
        let mut pic = world(1920, 1080, 3);
        for (id, x) in [(7u8, 350.0), (42, 950.0), (199, 1550.0)] {
            draw_card(&mut pic, &place(x, 540.0, 420.0, 10.0, 0.0), Some(id), None);
        }
        let mut ids: Vec<u8> = find(&pic, 4, 4).iter().map(|f| f.id).collect();
        ids.sort();
        assert_eq!(ids, vec![7, 42, 199]);
    }

    /// The avatar's own render of the card (agent A's PlayerFaceShot, broadcast 42), as is and seen small at an angle in a
    /// busy picture: the two sides read the same contract.
    #[test]
    fn the_avatar_s_rendered_card_is_read() {
        let png = image::load_from_memory(include_bytes!("fixtures/card-avatar-42.png")).expect("a picture").to_rgba8();
        let (w, h) = (png.width() as usize, png.height() as usize);
        let card = Luma::from_rgba(w, h, png.as_raw());
        // As rendered, with the world's mid grey around it: the render is the card edge to edge, and a mark is only
        // looked for with its whole surroundings in the picture.
        let pad = 80;
        let mut framed = Luma { width: w + 2 * pad, height: h + 2 * pad, pixels: vec![118; (w + 2 * pad) * (h + 2 * pad)] };
        for y in 0..h {
            framed.pixels[(y + pad) * framed.width + pad..][..w].copy_from_slice(&card.pixels[y * w..][..w]);
        }
        let found = find(&framed, 4, 4);
        assert_eq!(found.iter().map(|f| f.id).collect::<Vec<_>>(), vec![42], "as rendered");
        assert_eq!(found[0].marks_found(), 5);
        // Small, turned, in a world.
        let mut pic = world(1920, 1080, 9);
        let truth = place(1000.0, 560.0, 420.0, 25.0, 8.0);
        let back = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|c| truth.apply(c)), &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).unwrap();
        for y in 0..1080 {
            for x in 0..1920 {
                let [u, v] = back.apply([x as f64 + 0.5, y as f64 + 0.5]);
                if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                    if let Some(l) = card.sample((u * (w - 1) as f64) as f32, (v * (h - 1) as f64) as f32) {
                        pic.pixels[y * 1920 + x] = l as u8;
                    }
                }
            }
        }
        let found = find(&pic, 4, 4);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, 42);
        assert!(corner_error(&found[0], &truth) < 2.5, "{:.2} px", corner_error(&found[0], &truth));
    }

    /// Batch 1216: the avatar's screen on the world's video with no picture from the world shows its owner the card whose tag
    /// says so; it is read as that, never as broadcast 0.
    #[test]
    fn the_card_that_says_the_world_shares_no_picture_is_read_as_that() {
        assert_eq!(tag_of(NO_WORLD_VIDEO_BITS), Some(Tag::NoWorldVideo));
        assert_eq!(tag_id(NO_WORLD_VIDEO_BITS), None, "never broadcast 0");
        assert_eq!(NO_WORLD_VIDEO_BITS, tag_bits(0) ^ 0xFF);
        for id in 0..=255u8 {
            assert_eq!(tag_of(tag_bits(id)), Some(Tag::Broadcast(id)));
        }
        let mut pic = world(1920, 1080, 11);
        let truth = place(900.0, 520.0, 520.0, 20.0, -6.0);
        draw_card_tag(&mut pic, &truth, Some(NO_WORLD_VIDEO_BITS), None);
        let found = find(&pic, 4, 4);
        assert_eq!(found.len(), 1);
        assert!(found[0].no_world_video && found[0].id == 0);
        assert!(corner_error(&found[0], &truth) < 1.5);
        let mut plain = world(1920, 1080, 11);
        draw_card(&mut plain, &truth, Some(0), None);
        assert!(find(&plain, 4, 4).iter().all(|f| !f.no_world_video), "broadcast 0 is a broadcast");
    }

    /// Batch 1216 ([24]): our video lies over the card but for a hole at each corner mark (the eye reads the headset's picture with
    /// our overlays in it). The tag is hidden, so the card is not found afresh; followed from where it was, its corner marks
    /// still place it to a pixel, within a reach that covers a hand's move between two reads. A covered corner places nothing.
    #[test]
    fn under_our_video_the_corner_marks_alone_keep_following_it() {
        let truth = place(980.0, 540.0, 560.0, 18.0, 7.0);
        let covered_at = |truth: &Homography, hole_over: [bool; 4]| {
            let mut pic = world(1920, 1080, 21);
            draw_card(&mut pic, truth, Some(42), None);
            // The video: busy, bright and dark, over the card's whole face but for a hole of 0.11 card heights round each corner mark.
            let video = world(1920, 1080, 77);
            let back = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|c| truth.apply(c)), &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).unwrap();
            for y in 0..1080 {
                for x in 0..1920 {
                    let [u, v] = back.apply([x as f64 + 0.5, y as f64 + 0.5]);
                    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                        continue;
                    }
                    let hole = (0..4).any(|m| !hole_over[m] && ((u - card::MARKS[m][0] as f64) * card::ASPECT as f64).hypot(v - card::MARKS[m][1] as f64) < 0.11);
                    if !hole {
                        pic.pixels[y * 1920 + x] = video.pixels[y * 1920 + x];
                    }
                }
            }
            pic
        };
        let covered = |hole_over: [bool; 4]| covered_at(&truth, hole_over);
        let pic = covered([false; 4]);
        assert!(find_near_or_far(&pic, 4, 4).is_empty(), "the tag is under the video");
        // Where it was a moment ago: 40 px off and turned a little.
        let prior = place(1020.0, 515.0, 545.0, 14.0, 4.0);
        let found = track(&pic, &prior, 42, 90.0).expect("followed by its corners");
        assert_eq!(found.id, 42);
        assert!(found.marks[..4].iter().all(Option::is_some));
        assert!(corner_error(&found, &truth) < 1.5, "{:.2} px", corner_error(&found, &truth));
        // Too far from where it was for the reach: not taken for something else.
        assert!(track(&pic, &place(1400.0, 300.0, 545.0, 14.0, 4.0), 42, 90.0).is_none_or(|f| corner_error(&f, &truth) < 1.5));
        // A corner covered: nothing placed.
        assert!(track(&covered([false, false, true, false]), &prior, 42, 90.0).is_none());
        // Near the eye's side, its right marks 60 px from it (a reach past the side was refused: in the sandbox the right
        // corners were never followed, only the peeks placed it).
        let side = place(1607.0, 540.0, 560.0, 0.0, 0.0);
        let found = track(&covered_at(&side, [false; 4]), &place(1597.0, 545.0, 560.0, 2.0, 1.0), 42, 90.0).expect("followed by the side");
        assert!(corner_error(&found, &side) < 1.5, "{:.2} px", corner_error(&found, &side));
    }

    #[test]
    fn a_mark_hidden_by_a_hand_still_leaves_the_card_placed() {
        let mut pic = world(1920, 1080, 5);
        let truth = place(960.0, 540.0, 480.0, 15.0, 0.0);
        draw_card(&mut pic, &truth, Some(9), None);
        // Something dark over M1 (top-right).
        let m1 = truth.apply([0.952, 0.085]);
        for y in (m1[1] - 25.0) as usize..(m1[1] + 25.0) as usize {
            for x in (m1[0] - 25.0) as usize..(m1[0] + 25.0) as usize {
                pic.pixels[y * 1920 + x] = 40;
            }
        }
        let found = find(&pic, 4, 4);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].marks_found(), 4);
        assert!(corner_error(&found[0], &truth) < 2.0);
    }
}

/// Manual probe: the finder on every picture in `QUAD5_PROBE_DIR` (captures of the avatar's card in VRChat), what it finds.
/// `cargo test -p orbiters-desktop quad5_probe -- --ignored --nocapture`
#[cfg(test)]
mod probe {
    use super::*;

    #[test]
    #[ignore]
    fn quad5_probe() {
        let Ok(dir) = std::env::var("QUAD5_PROBE_DIR") else { return };
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        names.sort();
        for path in names {
            let Ok(img) = image::open(&path) else { continue };
            let rgba = img.to_rgba8();
            let luma = Luma::from_rgba(rgba.width() as usize, rgba.height() as usize, rgba.as_raw());
            let began = std::time::Instant::now();
            let found = find_near_or_far(&luma, 4, 4);
            let ms = began.elapsed().as_millis();
            let says: Vec<String> = found.iter().map(|f| format!("id {} marks {} rms {:.1}", f.id, f.marks_found(), f.rms_px)).collect();
            println!("PROBE {} {}x{} {} ms: {:?}", path.file_name().unwrap().to_string_lossy(), rgba.width(), rgba.height(), ms, says);
        }
    }
}
