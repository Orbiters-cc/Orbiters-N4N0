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

/// World sources need an observed margin. Uniform pixels along the boundary do
/// not establish what lies beyond a cut detector or physical eye.
pub(super) fn whole_box(b: &TextBox, area: [u32;4]) -> bool {
    b.corners.iter().all(|&p| inside(area,p))
}

/// Leave the outermost pixel centre free. A whole word with one clear pixel fits.
pub(super) fn inside(area: [u32; 4], p: [f32; 2]) -> bool {
    (0..2).all(|i| p[i] > area[i] as f32 + 0.5 && p[i] < area[i].saturating_add(area[i + 2]) as f32 - 0.5)
}

/// A detector pass ends at an internal crop or at the eye itself. At an internal
/// edge the missing pixels can be captured. Extend to the eye edge on each touched
/// axis. On the first pass, shift a small detection across the edge at the same detail.
pub(super) fn retry_at_crop(b: &TextBox, pass: [u32; 4], from: [u32; 2], eye: [u32; 2], ordinary: [u32; 4], zoom: bool) -> Option<[u32; 4]> {
    let bounds = b.bounds();
    let mut area = pass;
    let mut wider = false;
    let can_shift = zoom || ordinary == [pass[0] + from[0], pass[1] + from[1], pass[2], pass[3]];
    for i in 0..2 {
        let start = from[i] + pass[i];
        let end = start + pass[i + 2];
        let low = start > 0 && bounds[i] <= pass[i] as f32 + 0.5;
        let high = end < eye[i] && bounds[i + 2] >= (pass[i] + pass[i + 2]) as f32 - 0.5;
        let length = pass[i + 2];
        let (a, z) = if !(low || high) {
            (start, end)
        } else if can_shift && low != high && bounds[i + 2] - bounds[i] <= length as f32 * 0.5 {
            let a = if low { start.saturating_sub(length / 2) } else { (start + length / 2).min(eye[i] - length) };
            (a, a + length)
        } else {
            (0, eye[i])
        };
        area[i] = a;
        area[i + 2] = z - a;
        wider |= low || high;
    }
    wider.then_some(area)
}

/// One pass on the next look serves every crop edge detected in this look.
pub(super) fn include(retry: &mut Option<[u32; 4]>, area: [u32; 4]) {
    let Some(r) = retry else {
        *retry = Some(area);
        return;
    };
    for i in 0..2 {
        let end = (r[i] + r[i + 2]).max(area[i] + area[i + 2]);
        r[i] = r[i].min(area[i]);
        r[i + 2] = end - r[i];
    }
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
    fn a_cut_in_the_captured_middle_requests_the_missing_pixels_on_the_next_look() {
        let sizes = [[1000, 800], [1050, 810]];
        let views = sizes.map(|s: [u32; 2]| EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: s.map(|v| v as f32) });
        let [left, right] = crate::pipeline::world_read_areas(&views, None);
        assert_eq!(left, [150, 120, 700, 560]);
        assert_eq!(right, [31, 121, 861, 567]);
        // The detector uses crop-local coordinates. One word spans both sides of
        // the centre, another just the right side. Both are whole inside the eye.
        for (word, next) in [(rect(-2.0, 40.0, 702.0, 70.0), [0, 120, 1000, 560]), (rect(640.0, 40.0, 704.0, 70.0), [300, 120, 700, 560])] {
            let retry = retry_at_crop(&word, [0, 0, 700, 560], [150, 120], sizes[0], left, false);
            assert_eq!(retry, Some(next));
            assert_eq!(crate::pipeline::world_read_areas(&views, retry), [next, [0, 0, 1050, 810]]);
        }
        let pass = [0, 0, 1000, 560];
        let from = [0, 120];
        assert_eq!(retry_at_crop(&rect(30.0, 40.0, 980.0, 70.0), pass, from, sizes[0], left, false), None);
        assert_eq!(retry_at_crop(&rect(-2.0, 40.0, 1002.0, 70.0), pass, from, sizes[0], left, false), None, "already at the physical eye edges");
        // A diagonal line can reveal a cut on the other axis. One more look covers both.
        assert_eq!(retry_at_crop(&rect(30.0, 40.0, 980.0, 561.0), pass, from, sizes[0], left, false), Some([0, 0, 1000, 800]));
    }

    #[test]
    fn the_part_read_is_the_middle_of_what_both_eyes_see() {
        // A Quest Pro's eyes over Virtual Desktop: each sees 54 degrees outward and 40 inward.
        let raw = [[-1.376, 0.839, -1.376, 0.900], [-0.839, 1.376, -1.376, 0.900]];
        let mut views = raw.map(|r| EyeView { eye: IDENTITY, mirror: Mirror::whole_eye(r), size: [3168.0, 3456.0] });
        views[0].eye[0][3] = -0.032;
        views[1].eye[0][3] = 0.032;
        let [left, right] = crate::pipeline::world_read_areas(&views, None);
        let degrees = |k: usize, x: u32| { let (_, r) = views[k].ray([x as f32, 1500.0]); r[0].atan2(-r[2]).to_degrees() };
        // As far to the right as to the left of straight ahead, and all of it in the other eye's part, a sign half a metre away too.
        assert!((degrees(0, left[0]) + degrees(0, left[0] + left[2])).abs() < 0.5, "{left:?}");
        assert!(degrees(0, left[0] + left[2]) > 36.0);
        for x in [left[0] + 60, left[0] + left[2] - 60] {
            for metres in [0.5, 3.0, 40.0] {
                let (o, r) = views[0].ray([x as f32, 1500.0]);
                let there = views[1].project(add(o, scale(r, metres / -r[2]))).unwrap()[0];
                // (The furthest left at half a metre is out of the right eye itself.)
                assert!(there < 0.0 || there >= right[0] as f32 && there <= (right[0] + right[2]) as f32, "{x} at {metres} m: {there} in {right:?}");
            }
        }
        // No larger than before: a look costs the game no more.
        assert!(left[2] * left[3] <= 2218 * 2420 && right[2] <= 3168 * 82 / 100 + 1);
    }

    #[test]
    fn a_cut_in_the_zoom_pass_can_be_read_at_its_own_scale() {
        let size = [3000, 3400];
        let from = [450, 510];
        let pass = [540, 600, 960, 960];
        let b = rect(1420.0, 850.0, 1508.0, 880.0);
        let retry = retry_at_crop(&b, pass, from, size, [450, 510, 2100, 2380], true);
        assert_eq!(retry, Some([1470, 1110, 960, 960]));
    }

    #[test]
    fn a_world_source_touching_any_crop_edge_waits_for_a_whole_view() {
        let crop=[10,20,80,40];
        assert!(whole_box(&rect(11.,21.,89.,59.),crop));
        for b in [rect(10.5,23.,39.,55.),rect(43.,23.,89.5,55.),rect(43.,20.5,68.,55.),rect(43.,24.,68.,59.5)] {
            assert!(!whole_box(&b,crop));
            assert!(whole_box(&b,[0,0,120,100]));
        }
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
        let mut look =
            Look { pair: Pair { pictures: [rgba(64, 64, &pixels); 2], from: [[8, 8]; 2], views: [view; 2] }, area: [8, 8, 64, 64], zoom: None, shown: &[] };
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
            let mut clipped = Vec::new();
            let mut retry = Vec::new();
            let found = super::super::place_lines(&look, std::slice::from_ref(&full), &mut clipped, &mut retry);
            assert!(found.is_empty() && clipped.len() == 1);
            assert_eq!(retry.iter().map(|r| r.area).collect::<Vec<_>>(), [look.area], "keep the left read and widen the right capture");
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
