use crate::geometry::{self, add, dot, scale, EyeView};
use crate::ocr::{Rgba, TextBox};
use crate::place::{Pair, Placed, FURTHEST, NEAREST};

/// All coordinates are in the whole eye unless explicitly local to the detector picture.
pub(super) fn intersect(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let start = [a[0].max(b[0]), a[1].max(b[1])];
    let end = [0, 1].map(|i| a[i].saturating_add(a[i + 2]).min(b[i].saturating_add(b[i + 2])));
    [start[0], start[1], end[0].saturating_sub(start[0]), end[1].saturating_sub(start[1])]
}

pub(super) fn capture(pair: &Pair, eye: usize) -> [u32; 4] {
    let p = pair.pictures[eye];
    let [x, y] = pair.from[eye];
    let [w, h] = pair.views[eye].size;
    intersect([0, 0, w as u32, h as u32], [x, y, p.width, p.height])
}

/// Leave the outermost pixel centre free. A whole word with one clear pixel fits.
pub(super) fn inside(area: [u32; 4], p: [f32; 2]) -> bool {
    (0..2).all(|i| p[i] > area[i] as f32 + 0.5 && p[i] < area[i].saturating_add(area[i + 2]) as f32 - 0.5)
}

/// A DB box has generous padding. When only that padding runs off the detector pass, a
/// continuous strip of background at the border distinguishes a whole nearby word from cut ink.
/// Inspect the actual outermost row/column before recognition can trim off the broken glyph.
pub(super) fn cuts_ink(p: Rgba, area: [u32; 4], b: &TextBox) -> bool {
    let bounds = b.bounds();
    // Both JPEG noise and texture can vary along a clear border. Compare it to the
    // contrast of this candidate's lettering, including low-contrast signs.
    let contrast = std::cell::LazyCell::new(|| {
        let [tl, tr, _, bl] = b.corners;
        let mut low = [255u8; 3];
        let mut high = [0u8; 3];
        for i in 0..32 {
            for j in 0..8 {
                let [x, y] = [0, 1].map(|k| tl[k] + (tr[k] - tl[k]) * (i as f32 + 0.5) / 32.0 + (bl[k] - tl[k]) * (j as f32 + 0.5) / 8.0);
                let (x, y) = (x.floor() as i32, y.floor() as i32);
                if x < area[0] as i32 || y < area[1] as i32 || x >= (area[0] + area[2]) as i32 || y >= (area[1] + area[3]) as i32 {
                    continue;
                }
                let at = (y as usize * p.width as usize + x as usize) * 4;
                for c in 0..3 {
                    low[c] = low[c].min(p.pixels[at + c]);
                    high[c] = high[c].max(p.pixels[at + c]);
                }
            }
        }
        (0..3).map(|c| high[c].saturating_sub(low[c])).max().unwrap_or(0)
    });
    for axis in 0..2 {
        let along = 1 - axis;
        let first = area[axis];
        let last = first + area[axis + 2] - 1;
        for (edge, touches) in [(first, bounds[axis] <= first as f32 + 0.5), (last, bounds[axis + 2] >= last as f32 + 0.5)] {
            if !touches {
                continue;
            }
            // Only the segment of the border inside this rotated box belongs to the candidate.
            let at = edge as f32 + 0.5;
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for i in 0..4 {
                let (a, z) = (b.corners[i], b.corners[(i + 1) % 4]);
                if a[axis] == z[axis] || at < a[axis].min(z[axis]) || at > a[axis].max(z[axis]) {
                    continue;
                }
                let t = (at - a[axis]) / (z[axis] - a[axis]);
                let hit = a[along] + t * (z[along] - a[along]);
                lo = lo.min(hit);
                hi = hi.max(hit);
            }
            if lo > hi {
                continue;
            }
            let start = ((lo - 0.5).ceil() as u32).max(area[along]);
            let end = ((hi - 0.5).floor() as u32).min(area[along] + area[along + 2] - 1);
            let mut low = [255u8; 3];
            let mut high = [0u8; 3];
            for t in start..=end {
                let [x, y] = if axis == 0 { [edge, t] } else { [t, edge] };
                let i = (y as usize * p.width as usize + x as usize) * 4;
                for c in 0..3 {
                    low[c] = low[c].min(p.pixels[i + c]);
                    high[c] = high[c].max(p.pixels[i + c]);
                    // Allow small differences in an otherwise clear strip (filtering and capture noise).
                    if high[c] - low[c] > (8u8).max(*contrast / 8) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// For a measured line use the fitted plane, projecting the OCR corners themselves. With no
/// depth match, both endpoints of the stereo search must fit: disparity along a ray is monotonic.
pub(super) fn fits_right(pair: &Pair, b: &TextBox, placed: &Placed) -> bool {
    let area = capture(pair, 1);
    let right = &pair.views[1];
    let left = &pair.views[0];
    let axis = left.ray(b.centre()).1;
    b.corners.iter().all(|&px| {
        let (o, ray) = left.ray(px);
        let fits = |t| right.project(add(o, scale(ray, t))).is_some_and(|p| inside(area, p));
        if placed.measured {
            geometry::ray_plane(o, ray, placed.centre(), geometry::axis(&placed.pose, 2)).is_some_and(fits)
        } else {
            let cosine = dot(ray, axis).max(1e-3);
            fits(NEAREST / cosine) && fits(FURTHEST / cosine)
        }
    })
}

/// A known source (whose translated label may have a different width) must fit in each eye.
pub fn whole_source(placed: &Placed, views: &[EyeView; 2], areas: [[u32; 4]; 2]) -> bool {
    let corners = placed.corners();
    (0..2).all(|k| {
        let [w, h] = views[k].size;
        let area = intersect(areas[k], [0, 0, w as u32, h as u32]);
        corners.iter().all(|&c| views[k].project(c).is_some_and(|p| inside(area, p)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Mirror, IDENTITY};
    use crate::ocr::{Line, Reader};
    use crate::pipeline::{rgba, seen, sightings, Look};
    use crate::track::{Seen, Tracker};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> TextBox {
        TextBox { corners: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], score: 1.0, vertical: false }
    }

    #[test]
    fn detector_padding_at_an_edge_is_allowed_only_when_the_border_is_clear() {
        let mut pixels = vec![16; 64 * 64 * 4];
        let area = [8, 8, 48, 48];
        let b = rect(2.0, 2.0, 62.0, 62.0);
        for (x, y) in [(8, 31), (55, 30), (32, 8), (33, 55)] {
            let i = (y * 64 + x) * 4;
            pixels[i..i + 3].fill(200);
            assert!(cuts_ink(rgba(64, 64, &pixels), area, &b));
            pixels[i..i + 3].fill(16);
            assert!(!cuts_ink(rgba(64, 64, &pixels), area, &b));
        }
    }

    #[test]
    fn a_near_sign_can_cross_only_the_other_eyes_edge() {
        let pixels = vec![32; 80 * 80 * 4];
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [80.0; 2] };
        let mut pair = Pair { pictures: [rgba(80, 80, &pixels); 2], from: [[0; 2]; 2], views: [view; 2] };
        pair.views[1].eye[0][3] = 0.064;
        let mut plane = Placed { pose: IDENTITY, width: 0.4, height: 0.1, measured: true, distance: 0.5 };
        plane.pose[2][3] = -0.5;
        let word = rect(4.0, 25.0, 30.0, 35.0);
        assert!(!fits_right(&pair, &word, &plane));
        plane.pose[2][3] = -2.0;
        assert!(fits_right(&pair, &word, &plane));
        plane.measured = false;
        assert!(!fits_right(&pair, &word, &plane), "unknown disparity can still cut this word");
        assert!(fits_right(&pair, &rect(15.0, 25.0, 65.0, 35.0), &plane));
    }

    #[test]
    fn partial_words_in_either_eye_never_seed_a_track_or_count_against_its_label() {
        let pixels = vec![32; 64 * 64 * 4];
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [80.0; 2] };
        let mut look = Look {
            pair: Pair { pictures: [rgba(64, 64, &pixels); 2], from: [[8, 8]; 2], views: [view; 2] },
            area: [8, 8, 64, 64],
            zoom: None,
            shown: &[],
        };
        let line = |b| Line { boxed: b, text: "Exit".into(), confidence: 1.0, reader: Reader::Main, glyphs: vec![] };
        let full = line(rect(9.0, 28.0, 71.0, 38.0));
        let read = |look: &Look, l: &Line| {
            let mut clipped = Vec::new();
            let found = sightings(look, std::slice::from_ref(l), &mut clipped);
            (found, clipped)
        };
        for b in [rect(8.0, 28.0, 71.0, 38.0), rect(9.0, 28.0, 72.0, 38.0), rect(9.0, 8.0, 71.0, 38.0), rect(9.0, 28.0, 71.0, 72.0)] {
            let (found, clipped) = read(&look, &line(b));
            assert!(found.is_empty() && clipped.len() == 1);
        }
        // Most of the image width, with just one clear column on each side.
        let (found, clipped) = read(&look, &full);
        assert_eq!(found.len(), 1);
        assert!(clipped.is_empty());
        let mut tracker = Tracker::default();
        for t in [0.0, 0.4] {
            tracker.update(t, found.clone(), &|_| Seen::Open);
        }
        let id = tracker.tracks[0].id;
        // Only the right crop clips the source. It still fits the whole compositor texture.
        look.pair.from[1][0] = 15;
        for t in [5.0, 10.0, 30.0] {
            let (found, clipped) = read(&look, &full);
            assert!(found.is_empty() && clipped.len() == 1);
            tracker.update(t, found, &|track| seen(&look, track, &clipped));
            let known = tracker.get(id).expect("the same anchored label stays");
            assert_eq!(known.misses, 0);
            assert_eq!(known.last_seen, 0.4);
        }
        look.pair.from[1][0] = 8;
        let (found, clipped) = read(&look, &full);
        tracker.update(31.0, found, &|track| seen(&look, track, &clipped));
        assert_eq!(tracker.get(id).unwrap().last_seen, 31.0);

        // A separate ambiguity: when the entire anchored rectangle fits the main read,
        // a clipped zoom detection should protect just the known sign it intersects.
        // The fitted 3D rectangle can extend past the original OCR run at an angle.
        let whole_eye = vec![32; 80 * 80 * 4];
        look.pair.pictures = [rgba(80, 80, &whole_eye); 2];
        look.pair.from = [[0; 2]; 2];
        look.area = [0, 0, 80, 80];
        let known = tracker.get(id).unwrap();
        assert_eq!(seen(&look, known, &[]), Seen::Open);
        assert_eq!(seen(&look, known, std::slice::from_ref(&full.boxed)), Seen::Masked);
        assert_eq!(seen(&look, known, &[rect(9.0, 60.0, 17.0, 69.0)]), Seen::Open);
    }
}
