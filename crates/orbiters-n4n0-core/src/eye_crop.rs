//! What VRChat's window shows of the left eye, found from the two pictures themselves (batch 1235, rows 20 and 21).
//!
//! The hand player's screen is read on VRChat's window, which our own video never covers, and placed with what that window shows of the eye: a crop
//! of it, whose size and place VRChat does not say. It used to be measured on the avatar's pattern where both the window and the compositor's eye
//! showed it, but on the eye our video lies on the pattern: in the owner's session the pattern was read 3700 times in five minutes and placed the
//! video not once, for want of the crop. The scene round it is on both pictures all the time: patches of the window are looked for on the eye, and
//! the crop that most of them agree on is taken. What our panels cover on the eye, and who moved between the two, disagrees and is left out.
//!
//! Nothing here keeps or sends a picture.

/// A grey picture, a byte a pixel, row after row.
#[derive(Clone, Copy)]
pub struct Grey<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
}

/// What a window shows of the eye's picture, as shares of it: where its top left corner is, and how far it goes right and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub from: [f32; 2],
    pub spans: [f32; 2],
}

/// A crop, how many patches agree on it of how many were found, and by how much they miss it (shares of the eye).
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub crop: Crop,
    pub agree: usize,
    pub found: usize,
    pub rms: f32,
}

/// How far the true crop may be from the guess: its size, and its place (shares of the window).
const SIZES: [f32; 2] = [0.80, 1.26];
const MOVED: f32 = 0.14;
/// The window's width when it is looked for whole, and when its patches are.
const COARSE_W: usize = 96;
const FINE_W: usize = 640;
/// A patch, half its side, and how far it is looked for round where the first search has it.
const PATCH: i32 = 18;
const REACH: i32 = 14;
const COLUMNS: usize = 11;
const ROWS: usize = 7;
/// How alike a patch and its place must be (1: the same but for brightness), and the whole of the window at first, where much may be covered.
const ALIKE: f32 = 0.86;
const ALIKE_WHOLE: f32 = 0.35;
/// Patches agree within this, in pixels of the search.
const AGREE_PX: f32 = 1.2;
const FEWEST: usize = 9;

/// A picture as numbers, drawn smaller.
struct Small {
    v: Vec<f32>,
    w: usize,
    h: usize,
}

impl Small {
    /// `of`'s part `crop` (shares of it) in `w` x `h` pixels, each the mean of what it covers. Outside of it: not a number.
    fn of(of: Grey, crop: Crop, w: usize, h: usize) -> Self {
        let mut v = vec![f32::NAN; w * h];
        let (pw, ph) = (of.width as f32, of.height as f32);
        let step = [crop.spans[0] * pw / w as f32, crop.spans[1] * ph / h as f32];
        // Few enough samples a pixel to be quick, enough not to alias.
        let n = [step[0], step[1]].map(|s| (s.ceil() as usize).clamp(1, 4));
        for (y, row) in v.chunks_exact_mut(w).enumerate() {
            for (x, out) in row.iter_mut().enumerate() {
                let (mut sum, mut whole) = (0.0, true);
                'cell: for j in 0..n[1] {
                    for i in 0..n[0] {
                        let px = crop.from[0] * pw + (x as f32 + (i as f32 + 0.5) / n[0] as f32) * step[0] - 0.5;
                        let py = crop.from[1] * ph + (y as f32 + (j as f32 + 0.5) / n[1] as f32) * step[1] - 0.5;
                        let Some(s) = sample(of, px, py) else {
                            whole = false;
                            break 'cell;
                        };
                        sum += s;
                    }
                }
                if whole {
                    *out = sum / (n[0] * n[1]) as f32;
                }
            }
        }
        Self { v, w, h }
    }

    fn at(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return f32::NAN;
        }
        self.v[y as usize * self.w + x as usize]
    }
}

fn sample(of: Grey, x: f32, y: f32) -> Option<f32> {
    if x < 0.0 || y < 0.0 || x > (of.width - 1) as f32 || y > (of.height - 1) as f32 {
        return None;
    }
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(of.width - 1), (y0 + 1).min(of.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| f32::from(of.pixels[y * of.width + x]);
    Some((at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx) * (1.0 - fy) + (at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx) * fy)
}

/// How alike `a` round (`ax`, `ay`) and `b` round (`bx`, `by`) are, whatever their brightness and contrast; none where either is cut or flat.
fn alike(a: &Small, ax: i32, ay: i32, b: &Small, bx: i32, by: i32, half: [i32; 2], step: i32) -> Option<f32> {
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut j = -half[1];
    while j <= half[1] {
        let mut i = -half[0];
        while i <= half[0] {
            let (u, v) = (a.at(ax + i, ay + j), b.at(bx + i, by + j));
            n += 1.0;
            sa += u;
            sb += v;
            saa += u * u;
            sbb += v * v;
            sab += u * v;
            i += step;
        }
        j += step;
    }
    let (va, vb) = (saa - sa * sa / n, sbb - sb * sb / n);
    // (Not a number where a pixel was outside: no comparison holds.)
    (va > 6.0 * n && vb > 6.0 * n).then(|| (sab - sa * sb / n) / (va * vb).sqrt())
}

/// Whether a patch has something to hold it both ways: an edge alone slides along itself.
fn holds(a: &Small, x: i32, y: i32) -> bool {
    let (mut xx, mut yy, mut xy) = (0.0f32, 0.0, 0.0);
    for j in -PATCH..=PATCH {
        for i in -PATCH..=PATCH {
            let (gx, gy) = (a.at(x + i + 1, y + j) - a.at(x + i - 1, y + j), a.at(x + i, y + j + 1) - a.at(x + i, y + j - 1));
            xx += gx * gx;
            yy += gy * gy;
            xy += gx * gy;
        }
    }
    let n = ((2 * PATCH + 1) * (2 * PATCH + 1)) as f32;
    let weakest = (xx + yy - ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt()) / 2.0;
    weakest / n > 6.0
}

/// The window looked for whole on the eye, small: the guess moved and resized to where most of it is the same.
fn whole(window: Grey, eye: Grey, guess: Crop) -> Option<Crop> {
    let high = |w: usize| ((w * window.height) as f32 / window.width as f32).round().max(8.0) as usize;
    let h = high(COARSE_W);
    let small = Small::of(window, Crop { from: [0.0; 2], spans: [1.0; 2] }, COARSE_W, h);
    // The window in pieces, each judged alone: a panel of ours over the middle of the eye then spoils its own only.
    let pieces: Vec<[i32; 2]> = (0..3).flat_map(|j| (0..4).map(move |i| [(2 * i + 1) * COARSE_W as i32 / 8, (2 * j + 1) * h as i32 / 6])).collect();
    let half = [COARSE_W as i32 / 8 - 1, h as i32 / 6 - 1];
    // The best place within `room` pixels of `about`, and how alike the better part of the pieces are there: what is covered counts for nothing.
    let best_near = |about: Crop, room: i32| -> Option<(f32, Crop)> {
        // The eye with a margin all round, a pixel of it as large as one of the window at this size.
        let pixel = [about.spans[0] / COARSE_W as f32, about.spans[1] / h as f32];
        let from: [f32; 2] = std::array::from_fn(|k| about.from[k] - room as f32 * pixel[k]);
        let (w2, h2) = (COARSE_W + 2 * room as usize, h + 2 * room as usize);
        let there = Small::of(eye, Crop { from, spans: [pixel[0] * w2 as f32, pixel[1] * h2 as f32] }, w2, h2);
        let mut best: Option<(f32, Crop)> = None;
        for dy in -room..=room {
            for dx in -room..=room {
                let mut scores: Vec<f32> = pieces.iter().filter_map(|p| alike(&small, p[0], p[1], &there, p[0] + room + dx, p[1] + room + dy, half, 2)).collect();
                if scores.len() < 5 {
                    continue;
                }
                scores.sort_by(|a, b| b.total_cmp(a));
                let kept = (scores.len() * 3 / 5).max(4);
                let score = scores[..kept].iter().sum::<f32>() / kept as f32;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, Crop { from: [about.from[0] + dx as f32 * pixel[0], about.from[1] + dy as f32 * pixel[1]], spans: about.spans }));
                }
            }
        }
        best
    };
    let sized = |c: &Crop, by: [f32; 2]| Crop { from: std::array::from_fn(|k| c.from[k] + c.spans[k] * (1.0 - by[k]) / 2.0), spans: std::array::from_fn(|k| c.spans[k] * by[k]) };
    let better = |a: Option<(f32, Crop)>, b: Option<(f32, Crop)>| match (a, b) {
        (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
        (a, b) => a.or(b),
    };
    let steps = ((SIZES[1] - SIZES[0]) / 0.02) as usize;
    let mut best = (0..=steps).map(|i| SIZES[0] + i as f32 * 0.02).fold(None, |best, size| better(best, best_near(sized(&guess, [size; 2]), (MOVED * COARSE_W as f32).ceil() as i32)));
    // Its shape may be another than the guess's too: each way alone, near what was found.
    for (reach, by) in [(3, [0.88f32, 0.92, 0.96, 1.04, 1.08, 1.12]), (2, [0.97, 0.98, 0.99, 1.01, 1.02, 1.03])] {
        for k in [1, 0] {
            let about = best?.1;
            for by in by {
                let mut shape = [1.0; 2];
                shape[k] = by;
                best = better(best, best_near(sized(&about, shape), reach));
            }
        }
    }
    best.filter(|b| b.0 >= ALIKE_WHOLE).map(|b| b.1)
}

/// What the window shows of the eye, near `guess`; none where the two pictures do not say it plainly.
pub fn find(window: Grey, eye: Grey, guess: Crop) -> Option<Fit> {
    if window.width < COARSE_W || window.height < 48 || eye.width < COARSE_W || eye.height < 48 || window.pixels.len() < window.width * window.height || eye.pixels.len() < eye.width * eye.height {
        return None;
    }
    if !guess.spans.iter().all(|s| (0.05..=2.0).contains(s)) {
        return None;
    }
    let mut crop = whole(window, eye, guess)?;
    let mut fit = None;
    // Again from nearly where it is, until it stays: a patch is then compared with itself at its own size.
    for _ in 0..5 {
        let done = patches(window, eye, crop)?;
        let moved = (0..2).map(|k| (done.crop.from[k] - crop.from[k]).abs().max((done.crop.spans[k] - crop.spans[k]).abs())).fold(0.0, f32::max);
        crop = done.crop;
        fit = Some(done);
        if moved < 0.0005 {
            break;
        }
    }
    fit
}

fn patches(window: Grey, eye: Grey, about: Crop) -> Option<Fit> {
    let w = FINE_W.min(window.width);
    let h = ((w * window.height) as f32 / window.width as f32).round() as usize;
    let small = Small::of(window, Crop { from: [0.0; 2], spans: [1.0; 2] }, w, h);
    let there = Small::of(eye, about, w, h);
    let edge = PATCH + 2;
    // Each patch found: where it is in the window and on the eye, in pixels of the search.
    let mut found: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let x = edge + ((w as i32 - 2 * edge) * column as i32) / (COLUMNS as i32 - 1);
            let y = edge + ((h as i32 - 2 * edge) * row as i32) / (ROWS as i32 - 1);
            if !holds(&small, x, y) {
                continue;
            }
            let score = |dx: i32, dy: i32, step: i32| alike(&small, x, y, &there, x + dx, y + dy, [PATCH; 2], step).unwrap_or(-1.0);
            let mut best = (-1.0f32, 0, 0);
            for dy in (-REACH..=REACH).step_by(2) {
                for dx in (-REACH..=REACH).step_by(2) {
                    let s = score(dx, dy, 3);
                    if s > best.0 {
                        best = (s, dx, dy);
                    }
                }
            }
            let (_, cx, cy) = best;
            best.0 = -1.0;
            for dy in cy - 2..=cy + 2 {
                for dx in cx - 2..=cx + 2 {
                    let s = score(dx, dy, 1);
                    if s > best.0 {
                        best = (s, dx, dy);
                    }
                }
            }
            let (top, dx, dy) = best;
            // At the search's edge the best may lie beyond it.
            if top < ALIKE || dx.abs() >= REACH || dy.abs() >= REACH {
                continue;
            }
            // Between the pixels, from the two beside it.
            let between = |before: f32, after: f32| {
                let bend = before - 2.0 * top + after;
                if bend < -1e-6 { ((before - after) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 }
            };
            let fx = between(score(dx - 1, dy, 1), score(dx + 1, dy, 1));
            let fy = between(score(dx, dy - 1, 1), score(dx, dy + 1, 1));
            found.push(([x as f32, y as f32], [(x + dx) as f32 + fx, (y + dy) as f32 + fy]));
        }
    }
    if found.len() < FEWEST {
        return None;
    }
    // The line most of them are on, each way: from every two far enough apart.
    let line = |a: &([f32; 2], [f32; 2]), b: &([f32; 2], [f32; 2]), k: usize| {
        let far = b.0[k] - a.0[k];
        (far.abs() > 0.3 * [w, h][k] as f32).then(|| {
            let slope = (b.1[k] - a.1[k]) / far;
            [a.1[k] - slope * a.0[k], slope]
        })
    };
    let misses = |p: &([f32; 2], [f32; 2]), l: &[[f32; 2]; 2]| (0..2).map(|k| (l[k][0] + l[k][1] * p.0[k] - p.1[k]).powi(2)).sum::<f32>().sqrt();
    let mut best: Option<(usize, [[f32; 2]; 2])> = None;
    for (i, a) in found.iter().enumerate() {
        for b in &found[i + 1..] {
            let (Some(x), Some(y)) = (line(a, b, 0), line(a, b, 1)) else { continue };
            let l = [x, y];
            let n = found.iter().filter(|p| misses(p, &l) <= AGREE_PX).count();
            if best.as_ref().is_none_or(|b| n > b.0) {
                best = Some((n, l));
            }
        }
    }
    let (_, mut lines) = best?;
    let mut agree: Vec<&([f32; 2], [f32; 2])> = Vec::new();
    for _ in 0..3 {
        agree = found.iter().filter(|p| misses(p, &lines) <= AGREE_PX).collect();
        if agree.len() < FEWEST {
            return None;
        }
        let n = agree.len() as f32;
        for k in 0..2 {
            let (from, to) = (agree.iter().map(|p| p.0[k]).sum::<f32>() / n, agree.iter().map(|p| p.1[k]).sum::<f32>() / n);
            let spread = agree.iter().map(|p| (p.0[k] - from).powi(2)).sum::<f32>();
            // All on one side of the picture: its size is not told.
            if (spread / n).sqrt() < 0.14 * [w, h][k] as f32 {
                return None;
            }
            let slope = agree.iter().map(|p| (p.0[k] - from) * (p.1[k] - to)).sum::<f32>() / spread;
            lines[k] = [to - slope * from, slope];
        }
    }
    // Most of what was found says the same, or nothing does.
    if agree.len() * 2 < found.len() {
        return None;
    }
    let pixel = [about.spans[0] / w as f32, about.spans[1] / h as f32];
    let rms = (agree.iter().map(|p| misses(p, &lines).powi(2)).sum::<f32>() / agree.len() as f32).sqrt() * pixel[0].max(pixel[1]);
    // From pixels' middles to their edges: a pixel's middle lies half of it in.
    let crop = Crop {
        from: std::array::from_fn(|k| about.from[k] + (lines[k][0] - lines[k][1] * 0.5 + 0.5) * pixel[k]),
        spans: std::array::from_fn(|k| lines[k][1] * [w, h][k] as f32 * pixel[k]),
    };
    Some(Fit { crop, agree: agree.len(), found: found.len(), rms })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room: soft light, walls and things of every size, the same each time.
    fn room(seed: u32, w: usize, h: usize) -> Vec<u8> {
        let mut s = seed.wrapping_mul(0x9E37_79B9) | 1;
        let mut next = |most: usize| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize % most
        };
        let mut v: Vec<f32> = (0..w * h).map(|i| 60.0 + 50.0 * ((i % w) as f32 / w as f32) + 20.0 * ((i / w) as f32 / h as f32)).collect();
        for _ in 0..260 {
            let (x, y) = (next(w), next(h));
            let (rw, rh) = (next(w / 8) + 6, next(h / 8) + 6);
            let (light, lean) = (next(200) as f32 - 100.0, next(60) as f32 / 100.0 - 0.3);
            for j in 0..rh.min(h - y) {
                let off = (lean * j as f32) as isize;
                for i in 0..rw {
                    let at = x as isize + i as isize + off;
                    if (0..w as isize).contains(&at) {
                        let p = &mut v[(y + j) * w + at as usize];
                        *p = *p * 0.4 + (90.0 + light) * 0.6;
                    }
                }
            }
        }
        v.into_iter().map(|p| p.clamp(0.0, 255.0) as u8).collect()
    }

    /// What a window `w` x `h` shows of `eye` by `crop`, in its own tones, with a little noise.
    fn window_of(eye: Grey, crop: Crop, w: usize, h: usize) -> Vec<u8> {
        let small = Small::of(eye, crop, w, h);
        let mut n = 7u32;
        small.v.iter().map(|v| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((v / 255.0).powf(0.8) * 230.0 + 12.0 + (n >> 24) as f32 / 64.0).clamp(0.0, 255.0) as u8
        }).collect()
    }

    fn cover(v: &mut [u8], w: usize, at: [usize; 4], seed: u32) {
        let own = room(seed, at[2], at[3]);
        for j in 0..at[3] {
            v[(at[1] + j) * w + at[0]..][..at[2]].copy_from_slice(&own[j * at[2]..][..at[2]]);
        }
    }

    const EYE: [usize; 2] = [1100, 1200];
    const TRUE: Crop = Crop { from: [0.171, 0.302], spans: [0.704, 0.363] };

    fn off(a: &Crop, b: &Crop) -> f32 {
        (0..2).map(|k| (a.from[k] - b.from[k]).abs().max((a.from[k] + a.spans[k] - b.from[k] - b.spans[k]).abs())).fold(0.0, f32::max)
    }

    /// From a guess as far off as the window's own numbers can be, and with our video over a third of the eye's middle and someone walking by: the crop to
    /// a thousandth of the eye, half a millimetre on a screen held at arm's length.
    #[test]
    fn the_scene_says_what_the_window_shows_of_the_eye() {
        for seed in 1..=4 {
            let mut eye = room(seed, EYE[0], EYE[1]);
            let window = window_of(Grey { pixels: &eye, width: EYE[0], height: EYE[1] }, TRUE, 960, 540);
            cover(&mut eye, EYE[0], [380, 480, 330, 190], 77);
            cover(&mut eye, EYE[0], [800, 420, 90, 260], 78);
            let (window, eye) = (Grey { pixels: &window, width: 960, height: 540 }, Grey { pixels: &eye, width: EYE[0], height: EYE[1] });
            for guess in [
                TRUE,
                Crop { from: [0.14, 0.30], spans: [0.72, 0.405] },
                Crop { from: [0.23, 0.36], spans: [0.62, 0.32] },
                Crop { from: [0.13, 0.25], spans: [0.80, 0.42] },
            ] {
                let began = std::time::Instant::now();
                let fit = find(window, eye, guess).unwrap_or_else(|| panic!("room {seed} from {guess:?}: not found"));
                println!("room {seed} from {guess:?}: {:.5} of the eye off, {} of {} agree, rms {:.5}, {:?}", off(&fit.crop, &TRUE), fit.agree, fit.found, fit.rms, began.elapsed());
                assert!(off(&fit.crop, &TRUE) < 0.0012, "room {seed} from {guess:?}: {fit:?}");
            }
        }
    }

    /// Two pictures of different rooms, an empty room, a wall of one edge, or the eye all covered: nothing is said.
    #[test]
    fn nothing_is_said_where_the_pictures_do_not_say_it() {
        let eye = room(5, EYE[0], EYE[1]);
        let eye = Grey { pixels: &eye, width: EYE[0], height: EYE[1] };
        let other = room(6, 960, 540);
        assert!(find(Grey { pixels: &other, width: 960, height: 540 }, eye, TRUE).is_none());
        let flat = vec![40u8; 960 * 540];
        assert!(find(Grey { pixels: &flat, width: 960, height: 540 }, eye, TRUE).is_none());
        let edge: Vec<u8> = (0..EYE[0] * EYE[1]).map(|i| if i % EYE[0] < EYE[0] / 2 { 40 } else { 180 }).collect();
        let edge = Grey { pixels: &edge, width: EYE[0], height: EYE[1] };
        let window = window_of(edge, TRUE, 960, 540);
        assert!(find(Grey { pixels: &window, width: 960, height: 540 }, edge, TRUE).is_none(), "an edge slides along itself");
        assert!(find(Grey { pixels: &flat[..10], width: 960, height: 540 }, eye, TRUE).is_none(), "cut short");
    }
}
