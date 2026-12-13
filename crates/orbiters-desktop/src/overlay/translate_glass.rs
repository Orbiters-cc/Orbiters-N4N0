//! The held translation screen as a pane of glass (batch 1206). Enzo, in his headset: "The translation doesn't align well with the text it
//! should translate", and "when moving the head, it makes the translation disappear".
//!
//! **Why it could not align.** Batch 1205 drew the picture read through the screen *on* the screen, 55 cm from the eyes, while the text it
//! shows is on a wall a few metres away. A photograph at 55 cm of a wall at 2 m matches the wall from one eye at one place only: the left
//! eye at the moment it was read. The right eye sees the screen 6 cm further right, so through it the wall's text and its picture part by
//! about 16 % of the screen's width, and every centimetre the head moves parts them more (his video, frame 2.0 s: the picture 2 % right and
//! below the real lines at the screen's edge after a small head move). No picture glued to the screen can register for both eyes.
//!
//! **What it does now.** The picture is put where its text is: both eyes' views through the screen are read, laid flat, and the shift
//! between them says how far behind the screen the text is ([`depth`]: for a plane parallel to the screen, a single scale). The picture is
//! then shown on that plane ([`glass_at`]), where the eyes see the text itself, so it stays on its lines from either eye and as the head
//! moves, as through glass. Only the part seen through the screen's frame from both eyes shows ([`seen_through`]: SteamVR's texture
//! bounds, every turn), so the frame stays a window on it, never a sticker past its edge.
//!
//! Moving the screen with a hand blurs what it showed ([`blurred`]: an eighth of its size, magnified by the compositor), and it reads
//! again where it is let go.

use orbiters_translate::geometry::{add, axis, dot, from_axes, origin, scale, sub, M34, V3};

/// The picture read through the screen, where its text is (standing space): a plane parallel to the screen when it was read, its outline
/// what the left eye saw through the screen then, `scale` times as far from that eye as the screen (1: on the screen itself).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub pose: M34,
    pub size: [f32; 2],
    pub scale: f32,
}

/// The plane of text `k` times as far from `eye` as the screen at `screen` (its pose and size): every ray from the eye through the
/// screen meets it where that ray's text is, for text on a plane parallel to the screen.
pub fn glass_at(eye: V3, screen: &M34, size: [f32; 2], k: f32) -> Glass {
    let at = add(eye, scale(sub(origin(screen), eye), k));
    Glass { pose: from_axes(axis(screen, 0), axis(screen, 1), axis(screen, 2), at), size: [size[0] * k, size[1] * k], scale: k }
}

/// The scales of the text's plane tried by [`depth`]: from just before the screen (a hand in front of it) to about 15 times as far.
const NEAREST_SCALE: f32 = 0.9;
const FARTHEST_SCALE: f32 = 15.0;
/// How alike the two eyes' pictures must be at the best scale (normalised correlation of their edges) and how much better than the
/// scales far from it, for the depth to be believed.
const MIN_MATCH: f32 = 0.35;
const MIN_LEAD: f32 = 0.12;

/// A flat grey picture (row by row) and its size.
pub struct Grey<'a> {
    pub pixels: &'a [f32],
    pub size: [u32; 2],
}

/// Grey levels of straight RGBA of `size` scaled down to `to` (box average).
pub fn grey_of(rgba: &[u8], size: [u32; 2], to: [u32; 2]) -> Vec<f32> {
    let (w, h) = (size[0].max(1) as usize, size[1].max(1) as usize);
    let (tw, th) = (to[0].max(1) as usize, to[1].max(1) as usize);
    let mut out = vec![0f32; tw * th];
    if rgba.len() < w * h * 4 {
        return out;
    }
    for ty in 0..th {
        let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1).min(h));
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1).min(w));
            let mut sum = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    sum += 0.299 * rgba[i] as f32 + 0.587 * rgba[i + 1] as f32 + 0.114 * rgba[i + 2] as f32;
                }
            }
            out[ty * tw + tx] = sum / ((y1 - y0) * (x1 - x0)) as f32;
        }
    }
    out
}

/// Edges of a grey picture (absolute horizontal and vertical differences): what text has much of, and what does not change with the two
/// eyes' slightly different brightness.
fn edges(g: &Grey) -> Vec<f32> {
    let (w, h) = (g.size[0] as usize, g.size[1] as usize);
    let mut out = vec![0f32; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let p = |dx: isize, dy: isize| g.pixels[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
            out[y * w + x] = (p(1, 0) - p(-1, 0)).abs() + (p(0, 1) - p(0, -1)).abs();
        }
    }
    out
}

fn sample(p: &[f32], w: usize, h: usize, x: f32, y: f32) -> Option<f32> {
    if x < 0.0 || y < 0.0 || x > (w - 1) as f32 || y > (h - 1) as f32 {
        return None;
    }
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let a = p[y0 * w + x0] * (1.0 - tx) + p[y0 * w + x1] * tx;
    let b = p[y1 * w + x0] * (1.0 - tx) + p[y1 * w + x1] * tx;
    Some(a * (1.0 - ty) + b * ty)
}

/// Where the right eye's flat picture shows what the left eye's shows at a pixel, for text `k` times as far from the left eye as the screen:
/// `right = scale * left + offset` (pixels of the flat pictures, both of `size`, laid on the screen at `screen` of `screen_m`).
pub fn right_of_left(eyes: [V3; 2], screen: &M34, screen_m: [f32; 2], size: [u32; 2], k: f32) -> Option<(f32, [f32; 2])> {
    let (c, x, y, n) = (origin(screen), axis(screen, 0), axis(screen, 1), axis(screen, 2));
    let [left, right] = eyes;
    // A point of the screen (metres along its axes) seen by the left eye, its text at scale k, seen by the right eye on the screen.
    let through = |s: [f32; 2]| -> Option<[f32; 2]> {
        let on = add(c, add(scale(x, s[0]), scale(y, s[1])));
        let text = add(left, scale(sub(on, left), k));
        let d = sub(text, right);
        let along = dot(d, n);
        if along.abs() < 1e-6 {
            return None;
        }
        let t = dot(sub(c, right), n) / along;
        if t <= 0.0 {
            return None;
        }
        let back = sub(add(right, scale(d, t)), c);
        Some([dot(back, x), dot(back, y)])
    };
    let px = |s: [f32; 2]| [(s[0] / screen_m[0] + 0.5) * size[0] as f32, (0.5 - s[1] / screen_m[1]) * size[1] as f32];
    let (a, b) = (through([0.0, 0.0])?, through([screen_m[0] / 2.0, 0.0])?);
    let (pa, pb) = (px(a), px(b));
    let factor = (pb[0] - pa[0]) / (size[0] as f32 / 2.0);
    let mid = [size[0] as f32 / 2.0, size[1] as f32 / 2.0];
    (factor.is_finite() && factor > 0.0).then(|| (factor, [pa[0] - factor * mid[0], pa[1] - factor * mid[1]]))
}

/// How far behind the screen the text it was read through is: the scale `k` of [`glass_at`], from the two eyes' flat pictures of the
/// screen (`left`, `right`: grey, the same size, laid on the screen at `screen` of `screen_m` from `eyes`, left then right). Each scale
/// tried maps the left picture's edges onto the right's ([`right_of_left`]); the one that matches best is the text's. None when nothing
/// matches well enough (no text, a picture too plain to tell).
pub fn depth(left: &Grey, right: &Grey, eyes: [V3; 2], screen: &M34, screen_m: [f32; 2]) -> Option<f32> {
    if left.size != right.size || left.size[0] < 16 || left.size[1] < 16 {
        return None;
    }
    let (w, h) = (left.size[0] as usize, left.size[1] as usize);
    let (el, er) = (edges(left), edges(right));
    // Only where the left picture has edges (text): a plain wall matches at any scale.
    let strong: Vec<usize> = {
        let mut sorted: Vec<f32> = el.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let cut = sorted.get(sorted.len() / 6).copied().unwrap_or(0.0).max(6.0);
        (0..el.len()).filter(|&i| el[i] >= cut).collect()
    };
    if strong.len() < 40 {
        return None;
    }
    let score = |k: f32| -> Option<f32> {
        let (f, o) = right_of_left(eyes, screen, screen_m, left.size, k)?;
        let (mut sa, mut sb, mut saa, mut sbb, mut sab, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        for &i in &strong {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            let Some(b) = sample(&er, w, h, f * x + o[0] - 0.5, f * y + o[1] - 0.5) else { continue };
            let a = el[i];
            (sa, sb, saa, sbb, sab, n) = (sa + a, sb + b, saa + a * a, sbb + b * b, sab + a * b, n + 1.0);
        }
        if n < strong.len() as f32 * 0.5 {
            return None;
        }
        let cov = sab / n - (sa / n) * (sb / n);
        let va = saa / n - (sa / n).powi(2);
        let vb = sbb / n - (sb / n).powi(2);
        (va > 1e-6 && vb > 1e-6).then(|| cov / (va * vb).sqrt())
    };
    // Even steps of 1 - 1/k (even steps of shift between the eyes), then finer about the best.
    let to_k = |t: f32| 1.0 / (1.0 - t);
    let (t0, t1) = (1.0 - 1.0 / NEAREST_SCALE, 1.0 - 1.0 / FARTHEST_SCALE);
    let steps = 120;
    let tried: Vec<(f32, f32)> = (0..=steps).filter_map(|i| {
        let t = t0 + (t1 - t0) * i as f32 / steps as f32;
        score(to_k(t)).map(|s| (t, s))
    }).collect();
    let &(best_t, best) = tried.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    // The best must stand out from the scales well away from it (a stripe pattern matches many).
    let step = (t1 - t0) / steps as f32;
    let far: Vec<f32> = tried.iter().filter(|(t, _)| (t - best_t).abs() > 6.0 * step).map(|(_, s)| *s).collect();
    let typical = if far.is_empty() { 0.0 } else { far.iter().sum::<f32>() / far.len() as f32 };
    if best < MIN_MATCH || best - typical < MIN_LEAD {
        return None;
    }
    let mut finest = (best_t, best);
    for i in -10..=10 {
        let t = best_t + step * i as f32 / 10.0;
        if let Some(s) = score(to_k(t)).filter(|s| *s > finest.1) {
            finest = (t, s);
        }
    }
    Some(to_k(finest.0))
}

/// The part of `glass`'s picture seen through the rectangle `outer` (pose and size: the screen's frame, its outer edge) from both `eyes`:
/// texture bounds `[u0, v0, u1, v1]` (0 to 1 from its top left). Seen by both, neither eye sees the picture past the frame. None when
/// nothing of it is.
pub fn seen_through(glass: &Glass, outer: &M34, outer_size: [f32; 2], eyes: [V3; 2]) -> Option<[f32; 4]> {
    let (g0, gx, gy, gn) = (origin(&glass.pose), axis(&glass.pose, 0), axis(&glass.pose, 1), axis(&glass.pose, 2));
    let (c, x, y) = (origin(outer), scale(axis(outer, 0), outer_size[0] / 2.0), scale(axis(outer, 1), outer_size[1] / 2.0));
    let corners = [add(sub(c, x), y), add(add(c, x), y), sub(add(c, x), y), sub(sub(c, x), y)];
    let mut bounds = [0.0f32, 0.0, 1.0, 1.0];
    for eye in eyes {
        let (mut u0, mut v0, mut u1, mut v1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for corner in corners {
            let d = sub(corner, eye);
            let along = dot(d, gn);
            if along.abs() < 1e-6 {
                return None;
            }
            let t = dot(sub(g0, eye), gn) / along;
            if t <= 0.0 {
                return None;
            }
            let p = sub(add(eye, scale(d, t)), g0);
            let (u, v) = (dot(p, gx) / glass.size[0] + 0.5, 0.5 - dot(p, gy) / glass.size[1]);
            (u0, v0, u1, v1) = (u0.min(u), v0.min(v), u1.max(u), v1.max(v));
        }
        bounds = [bounds[0].max(u0), bounds[1].max(v0), bounds[2].min(u1), bounds[3].min(v1)];
    }
    (bounds[2] - bounds[0] > 0.01 && bounds[3] - bounds[1] > 0.01).then_some(bounds)
}

/// Where the overlay showing `bounds` of `glass`'s picture lies, and how wide it is: the part's own middle on the plane, its width.
/// SteamVR makes the overlay's height from its width and the bounded part's shape.
pub fn placed(glass: &Glass, bounds: [f32; 4]) -> (M34, f32) {
    let (u, v) = ((bounds[0] + bounds[2]) / 2.0 - 0.5, (bounds[1] + bounds[3]) / 2.0 - 0.5);
    let at = add(origin(&glass.pose), sub(scale(axis(&glass.pose, 0), u * glass.size[0]), scale(axis(&glass.pose, 1), v * glass.size[1])));
    let mut pose = glass.pose;
    for (row, value) in pose.iter_mut().zip(at) {
        row[3] = value;
    }
    (pose, glass.size[0] * (bounds[2] - bounds[0]))
}

/// What a carried screen shows: its picture an eighth of its size, softened once more; the compositor's magnification blurs it the rest
/// of the way (cheap: a few thousand pixels, once as the screen is taken). Straight RGBA, its size.
pub fn blurred(rgba: &[u8], size: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
    let (w, h) = (size[0].max(1) as usize, size[1].max(1) as usize);
    let to = [(w / 8).max(2), (h / 8).max(2)];
    let mut small = vec![0f32; to[0] * to[1] * 4];
    if rgba.len() >= w * h * 4 {
        for ty in 0..to[1] {
            for tx in 0..to[0] {
                let (x0, x1, y0, y1) = (tx * w / to[0], ((tx + 1) * w / to[0]).min(w), ty * h / to[1], ((ty + 1) * h / to[1]).min(h));
                let mut sum = [0f32; 4];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * w + x) * 4;
                        for k in 0..4 {
                            sum[k] += rgba[i + k] as f32;
                        }
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)).max(1) as f32;
                for k in 0..4 {
                    small[(ty * to[0] + tx) * 4 + k] = sum[k] / n;
                }
            }
        }
    }
    // A 3 x 3 average, twice.
    for _ in 0..2 {
        let before = small.clone();
        for y in 0..to[1] {
            for x in 0..to[0] {
                let mut sum = [0f32; 4];
                let mut n = 0.0;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                        if xx < 0 || yy < 0 || xx >= to[0] as i32 || yy >= to[1] as i32 {
                            continue;
                        }
                        let i = (yy as usize * to[0] + xx as usize) * 4;
                        for k in 0..4 {
                            sum[k] += before[i + k];
                        }
                        n += 1.0;
                    }
                }
                for k in 0..4 {
                    small[(y * to[0] + x) * 4 + k] = sum[k] / n;
                }
            }
        }
    }
    (small.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect(), [to[0] as u32, to[1] as u32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::geometry::IDENTITY;

    const SCREEN: [f32; 2] = [0.288, 0.18];

    fn screen_at(z: f32) -> M34 {
        let mut m = IDENTITY;
        m[2][3] = z;
        m
    }

    /// A wall of text `wall` metres before the eyes (looking along -Z), seen flat through a screen 0.55 m away by an eye at `eye`: its grey
    /// picture of `size`, laid on the screen.
    fn seen(eye: V3, wall: f32, size: [u32; 2]) -> Vec<f32> {
        let screen = screen_at(-0.55);
        let mut out = vec![0f32; (size[0] * size[1]) as usize];
        for py in 0..size[1] {
            for px in 0..size[0] {
                let s = [((px as f32 + 0.5) / size[0] as f32 - 0.5) * SCREEN[0], (0.5 - (py as f32 + 0.5) / size[1] as f32) * SCREEN[1]];
                let on = add(origin(&screen), [s[0], s[1], 0.0]);
                let d = sub(on, eye);
                let t = (-wall - eye[2]) / d[2];
                let hit = add(eye, scale(d, t));
                // "Text": short strokes of varying width on lines 6 cm apart.
                let (u, v) = (hit[0] * 100.0, hit[1] * 100.0);
                let line = (v.rem_euclid(6.0)) < 2.2;
                let stroke = ((u * 1.7).sin() + (u * 0.63).sin() * 0.8 + (u * 2.9 + v).sin() * 0.5) > 0.4;
                out[(py * size[0] + px) as usize] = if line && stroke { 220.0 } else { 40.0 };
            }
        }
        out
    }

    /// The text's depth comes from the two eyes' views through the screen: a wall at 2 m behind a screen at 0.55 m is found at that scale.
    #[test]
    fn the_text_s_depth_comes_from_the_two_eyes() {
        let size = [240, 150];
        let eyes = [[-0.032, 0.0, 0.0], [0.032, 0.0, 0.0]];
        for wall in [1.2f32, 2.0, 4.0] {
            let (l, r) = (seen(eyes[0], wall, size), seen(eyes[1], wall, size));
            let k = depth(&Grey { pixels: &l, size }, &Grey { pixels: &r, size }, eyes, &screen_at(-0.55), SCREEN).expect("text to match");
            let found = 0.55 * k;
            assert!((found - wall).abs() < wall * 0.12, "wall at {wall} m found at {found} m");
        }
        // A plain picture says nothing.
        let plain = vec![80f32; 240 * 150];
        assert_eq!(depth(&Grey { pixels: &plain, size }, &Grey { pixels: &plain, size }, eyes, &screen_at(-0.55), SCREEN), None);
    }

    /// Enzo's "doesn't align": a picture on the screen matches its text from the eye that read it only. On the text's plane it matches from
    /// the other eye and after the head moved: a point of the text is where the picture shows it.
    #[test]
    fn on_the_text_s_plane_the_picture_stays_on_its_text_as_the_head_moves() {
        let left: V3 = [-0.032, 0.0, 0.0];
        let screen = screen_at(-0.55);
        let wall = 2.0;
        let glass = glass_at(left, &screen, SCREEN, wall / 0.55);
        assert!((origin(&glass.pose)[2] + wall).abs() < 1e-4, "{:?}", origin(&glass.pose));
        // A letter on the wall seen by the left eye through the screen's point (5 cm right, 3 cm up) at read time.
        let through = [0.05, 0.03, -0.55];
        let letter = add(left, scale(sub(through, left), wall / 0.55));
        // On the glass, the picture's pixel for that screen point is at the letter's own place: from any eye, the two coincide.
        let on_glass = add(origin(&glass.pose), [0.05 * glass.scale, 0.03 * glass.scale, 0.0]);
        assert!(orbiters_translate::geometry::norm(sub(on_glass, letter)) < 1e-4, "{on_glass:?} {letter:?}");
        // Drawn on the screen instead, the right eye sees it 4.7 cm off its letter on the screen's plane (16 % of its width).
        let right: V3 = [0.032, 0.0, 0.0];
        let seen_from_right = |p: V3| add(right, scale(sub(p, right), -0.55 / (p[2] - right[2])));
        let off = orbiters_translate::geometry::norm(sub(seen_from_right(letter), through));
        assert!(off > 0.04, "{off}");
    }

    /// The part shown is what both eyes see through the frame: less than the whole picture, another part when the head moved aside, and
    /// none when the frame is not before the picture.
    #[test]
    fn only_what_is_seen_through_the_frame_shows() {
        let left: V3 = [-0.032, 0.0, 0.0];
        let screen = screen_at(-0.55);
        let glass = glass_at(left, &screen, SCREEN, 2.0 / 0.55);
        let eyes = [left, [0.032, 0.0, 0.0]];
        let b = seen_through(&glass, &screen, SCREEN, eyes).unwrap();
        // The left eye read it: it sees all of it through the screen; the right eye, 6.4 cm to its right, sees further left behind it.
        assert!(b[0] < 1e-4 && b[2] < 0.9 && b[1] < 1e-4 && b[3] > 1.0 - 1e-4, "{b:?}: the right eye trims its right side");
        // The head 10 cm to the right: through the window it sees what is further left behind it, as through glass.
        let moved = [[0.068, 0.0, 0.0], [0.132, 0.0, 0.0]];
        let m = seen_through(&glass, &screen, SCREEN, moved).unwrap();
        assert!(m[0] < 1e-4 && m[2] < b[2] - 0.1, "{m:?}");
        let (pose, width) = placed(&glass, m);
        assert!((width - glass.size[0] * (m[2] - m[0])).abs() < 1e-5);
        assert!(origin(&pose)[0] < origin(&glass.pose)[0], "its middle moved with the part shown");
        // Behind the head: nothing.
        assert_eq!(seen_through(&glass, &screen_at(0.55), SCREEN, eyes), None);
    }

    /// The right eye's picture of text at scale k is the left's shifted by the eyes' distance times (1 - 1/k) on the screen.
    #[test]
    fn the_right_eye_s_shift_grows_with_the_text_s_distance() {
        let eyes = [[-0.032, 0.0, 0.0], [0.032, 0.0, 0.0]];
        let size = [960, 600];
        let (f, o) = right_of_left(eyes, &screen_at(-0.55), SCREEN, size, 1.0).unwrap();
        assert!((f - 1.0).abs() < 1e-4 && o[0].abs() < 0.01 && o[1].abs() < 0.01, "on the screen: no shift ({f}, {o:?})");
        let (_, far) = right_of_left(eyes, &screen_at(-0.55), SCREEN, size, 1000.0).unwrap();
        let expected = 0.064 / SCREEN[0] * 960.0;
        assert!((far[0] - expected).abs() < 1.0, "very far: the eyes' distance ({} px, {expected})", far[0]);
    }

    #[test]
    fn a_carried_screen_s_picture_is_soft() {
        // A sharp edge: half black, half white.
        let (w, h) = (96u32, 64u32);
        let mut rgba = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 0 } else { 255 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (b, size) = blurred(&rgba, [w, h]);
        assert_eq!(size, [12, 8]);
        let at = |x: u32| b[((4 * size[0] + x) * 4) as usize];
        assert!(at(5) > 20 && at(5) < 235 && at(6) > 20 && at(6) < 235, "the edge spreads: {} {}", at(5), at(6));
        assert!(at(0) < 10 && at(11) > 245);
    }
}
