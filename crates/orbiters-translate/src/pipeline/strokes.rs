//! Source-relative stroke contrast from an accepted stereo reading. Never persist these descriptors.
use super::{edge, source, EyeView, Look, Placed, TextBox};
use crate::{geometry, place};

const COLS: usize = 12;
const ROWS: usize = 6;
const N: usize = COLS * ROWS;

#[derive(Clone, Debug)]
pub struct SourceStrokes {
    tiles: [Option<Tile>; 4],
}

#[derive(Clone, Debug)]
struct Tile {
    channel: usize,
    /// Zero-mean, contrast-normalised source samples, common to both eyes.
    pattern: [i8; N],
}

fn tile(placed: &Placed, i: usize) -> Placed {
    let x = if i % 2 == 0 { -0.25 } else { 0.25 };
    let y = if i < 2 { 0.25 } else { -0.25 };
    let centre = geometry::apply(&placed.pose, [placed.width * x, placed.height * y, 0.]);
    let mut pose = placed.pose;
    for k in 0..3 {
        pose[k][3] = centre[k];
    }
    Placed { pose, width: placed.width * 0.5, height: placed.height * 0.5, ..*placed }
}

fn projection(face: &Placed, view: &EyeView) -> Option<TextBox> {
    let [Some(a), Some(b), Some(c), Some(d)] = face.corners().map(|p| view.project(p)) else { return None };
    Some(TextBox { corners: [a, b, c, d], vertical: false, score: 1. })
}

fn clear(look: &Look, k: usize, b: &TextBox) -> bool {
    b.corners.iter().all(|&p| edge::inside(edge::capture(&look.pair, k), p))
        && !look.shown.iter().filter_map(|s| s.outline(&look.pair.views[k])).any(|mask| source::overlaps(&b.corners, &mask.0))
}

fn samples(look: &Look, k: usize, b: &TextBox, shift: [f32; 2]) -> [[f32; 3]; N] {
    std::array::from_fn(|i| {
        let uv = [((i % COLS) as f32 + 0.5) / COLS as f32, ((i / COLS) as f32 + 0.5) / ROWS as f32];
        let p = place::in_box(b, uv);
        look.pair.pictures[k].sample(p[0] + shift[0] - look.pair.from[k][0] as f32, p[1] + shift[1] - look.pair.from[k][1] as f32)
    })
}

impl SourceStrokes {
    pub(crate) fn read(look: &Look, source: &Placed) -> Option<Self> {
        let mut tiles = Vec::with_capacity(4);
        for i in 0..4 {
            let face = tile(source, i);
            let mut eye = Vec::with_capacity(2);
            for k in 0..2 {
                let b = projection(&face, &look.pair.views[k])?;
                if !clear(look, k, &b) {
                    return None;
                }
                eye.push(samples(look, k, &b, [0.; 2]));
            }
            // Choose the strongest jointly visible channel. Exposure and hue may differ by eye.
            let mut best = None;
            for channel in 0..3 {
                let left = eye[0].map(|p| p[channel]);
                let right = eye[1].map(|p| p[channel]);
                if place::ncc(&left, &right) < 0.6 {
                    continue;
                }
                let levels: [f32; N] = std::array::from_fn(|j| (left[j] + right[j]) * 0.5);
                let mean = levels.iter().sum::<f32>() / N as f32;
                let scale = levels.iter().map(|v| (v - mean).abs()).fold(0., f32::max);
                if scale < 1. || best.as_ref().is_some_and(|(contrast, _)| scale <= *contrast) {
                    continue;
                }
                best = Some((scale, Tile { channel, pattern: levels.map(|v| ((v - mean) * 127. / scale).round() as i8) }));
            }
            tiles.push(best.map(|(_, tile)| tile));
        }
        // Whitespace in one quadrant is normal. Require witnesses spanning the source
        // in both directions, so a single isolated textured corner cannot speak for it.
        let has = |i: usize| tiles[i].is_some();
        if !(has(0) || has(1)) || !(has(2) || has(3)) || !(has(0) || has(2)) || !(has(1) || has(3)) {
            return None;
        }
        Some(Self { tiles: tiles.try_into().ok()? })
    }

    /// Surviving strokes in even one quadrant or eye veto removal. For texture, triangulate
    /// each visible replacement quadrant: a nearer hand is not the surface of an extinguished sign.
    pub(crate) fn absent(&self, look: &Look, placed: &Placed, flat: bool) -> bool {
        for (i, t) in self.tiles.iter().enumerate() {
            let face = tile(placed, i);

            for k in 0..2 {
                let Some(b) = projection(&face, &look.pair.views[k]) else { return false };
                if !clear(look, k, &b) {
                    return false;
                }
                let Some(t) = t else { continue };
                let pattern = t.pattern.map(f32::from);
                for dy in [-1., 0., 1.] {
                    for dx in [-1., 0., 1.] {
                        let observed = samples(look, k, &b, [dx, dy]).map(|p| p[t.channel]);
                        if place::ncc(&pattern, &observed) >= 0.30 {
                            return false;
                        }
                    }
                }
            }
            if !flat && !replacement_visible(look, &face) {
                return false;
            }
        }
        true
    }
}

fn replacement_visible(look: &Look, face: &Placed) -> bool {
    let pair = &look.pair;
    let Some(left) = projection(face, &pair.views[0]) else { return false };
    let Some((distance, _)) = place::stereo_distance(pair, &left, [0., 1.]) else { return false };
    let (eye, axis) = pair.views[0].ray(place::in_box(&left, [0.5; 2]));
    let expected = geometry::dot(geometry::sub(face.centre(), eye), axis);
    let at = |d| pair.views[1].project(geometry::add(eye, geometry::scale(axis, d)));
    let (Some(a), Some(b)) = (at(distance), at(expected)) else { return false };
    // A measured foreground disparity beyond one pixel is an occluder. Within one
    // pixel we cannot distinguish it from the old plane; surviving strokes still veto it.
    if distance < expected && (a[0] - b[0]).hypot(a[1] - b[1]) > 1. {
        return false;
    }
    let right = left.corners.map(|p| {
        let (_, ray) = pair.views[0].ray(p);
        pair.views[1].project(geometry::add(eye, geometry::scale(ray, distance / geometry::dot(ray, axis))))
    });
    let [Some(a), Some(b), Some(c), Some(d)] = right else { return false };
    let right = TextBox { corners: [a, b, c, d], ..left.clone() };
    clear(look, 1, &right) && place::agrees_at(pair, &left, &right)
}
