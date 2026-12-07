use super::{edge, sighting, Engine, Look};
use crate::geometry::{self, add, scale};
use crate::ocr::{Line, Reader, Rgba, TextBox};
use crate::place::{in_box, Pair, Placed};
use crate::track::Sighting;

/// Check the actual rectangle the overlay would draw against the OCR run, including
/// its tilt. Two inconsistent stereo half-matches can fit a nearly edge-on plane.
fn source_fits(pair: &Pair, b: &TextBox, placed: &Placed) -> bool {
    let c = placed.corners();
    let order = if b.vertical { [1, 2, 3, 0] } else { [0, 1, 2, 3] };
    let [Some(a), Some(z), Some(end), Some(lower)] = order.map(|i| pair.views[0].project(c[i])) else { return false };
    let outline = [a, z, end, lower];
    let direction = |p: &[[f32; 2]; 4]| [0, 1].map(|i| p[1][i] + p[2][i] - p[0][i] - p[3][i]);
    let [x, y] = direction(&outline);
    let [u, v] = direction(&b.corners);
    let tolerance = 1.5 + 0.30 * b.thickness();
    x * u + y * v >= 12_f32.to_radians().cos() * x.hypot(y) * u.hypot(v)
        && outline.into_iter().zip(b.corners).all(|(q, p)| (q[0] - p[0]).hypot(q[1] - p[1]) <= tolerance)
}

/// Where these exact letters must be in the other eye if the proposed depth is right.
fn other_eye(pair: &Pair, b: &TextBox, placed: &Placed) -> Option<TextBox> {
    let mut other = b.clone();
    for (q, p) in other.corners.iter_mut().zip(b.corners) {
        let (o, ray) = pair.views[0].ray(p);
        let d = geometry::ray_plane(o, ray, placed.centre(), geometry::axis(&placed.pose, 2))?;
        *q = pair.views[1].project(add(o, scale(ray, d)))?;
    }
    Some(other)
}

/// A rail, beam or bank of bars can read like glyphs when the recogniser crops
/// out their ends. Test whether the same contrasted strokes run uninterrupted
/// through the purported glyphs and well beyond their box. The ends of actual
/// printed strokes (including a numeral made of parallel strokes) stay visible.
fn through_strokes(image: Rgba, from: [u32; 2], b: &TextBox) -> bool {
    for across in [false, true] {
        let profile = |at| -> Option<[f32; 32]> {
            let mut values = [0.0; 32];
            for (i, v) in values.iter_mut().enumerate() {
                let t = (i as f32 + 0.5) / 32.0;
                let [x, y] = in_box(b, if across { [t, at] } else { [at, t] });
                let (x, y) = (x - from[0] as f32, y - from[1] as f32);
                if x < 0.0 || y < 0.0 || x >= image.width as f32 || y >= image.height as f32 {
                    return None;
                }
                let [r, g, blue] = image.sample(x, y);
                *v = 0.30 * r + 0.59 * g + 0.11 * blue;
            }
            Some(values)
        };
        let Some(middle) = profile(0.5) else { continue };
        let mut sorted = middle;
        sorted.sort_unstable_by(f32::total_cmp);
        let contrast = sorted[30] - sorted[1];
        if contrast < 5.0 {
            continue;
        }
        let continues = |at| {
            profile(at).is_some_and(|p| {
                let difference = p.iter().zip(middle).map(|(v, m)| (v - m).abs()).sum::<f32>() / 32.0;
                difference < 0.12 * contrast && crate::place::ncc(&middle, &p) > 0.90
            })
        };
        if [-1.0, 1.0].into_iter().any(|sign| [-0.20, 0.0, 0.15, 0.30, 0.45, 0.60, 0.75].into_iter().all(|d| continues(0.5 + sign * d))) {
            return true;
        }
    }
    false
}

/// A mask can split a word. Keep the exposed suffix out of translation even if
/// the detector puts its centre just beyond the cover. Check the tight glyph run.
fn touches_cover(look: &Look, eye: usize, b: &TextBox) -> bool {
    let pad = (0.4 * b.thickness() / b.length().max(1.0)).min(0.5);
    look.shown
        .iter()
        .filter_map(|s| s.outline(&look.pair.views[eye]))
        .any(|cover| (0..=8).any(|i| [0.2, 0.5, 0.8].into_iter().any(|y| cover.contains(in_box(b, [-pad + (1.0 + 2.0 * pad) * i as f32 / 8.0, y])))))
}

/// Re-read at the proposed depth and scale. The recognition crop includes the
/// ordinary padding around letters; its *source* must fit in the captured right eye.
pub(super) fn verify(engine: &mut Engine, look: &Look, placed: Vec<(&Line, Placed)>) -> anyhow::Result<Vec<Sighting>> {
    let pair = &look.pair;
    let mut accepted = Vec::new();
    let mut candidates = Vec::new();
    for (line, placed) in placed {
        if !source_fits(pair, &line.boxed, &placed) || touches_cover(look, 0, &line.boxed) || through_strokes(pair.pictures[0], pair.from[0], &line.boxed) {
            continue;
        }
        let Some(right) = other_eye(pair, &line.boxed, &placed) else { continue };
        if touches_cover(look, 1, &right) || !crate::place::agrees_at(pair, &line.boxed, &right) {
            continue;
        }
        let [x, y] = pair.from[1];
        let area = edge::capture(pair, 1);
        let pad = 0.25 * right.thickness() / right.length().max(1.0);
        let corners = [[-pad, -0.22], [1.0 + pad, -0.22], [1.0 + pad, 1.22], [-pad, 1.22]].map(|[a, z]| {
            let p = in_box(&right, [a, z]);
            [p[0].clamp(area[0] as f32, (area[0] + area[2] - 1) as f32) - x as f32, p[1].clamp(area[1] as f32, (area[1] + area[3] - 1) as f32) - y as f32]
        });
        candidates.push((line, placed, TextBox { corners, ..right }));
    }
    // Keep the original reader's script, and batch all boxes of that reader.
    for reader in [Reader::Main, Reader::Korean, Reader::Cyrillic] {
        let group: Vec<_> = candidates.iter().filter(|(l, _, _)| l.reader == reader).collect();
        if group.is_empty() {
            continue;
        }
        let boxes: Vec<_> = group.iter().map(|(_, _, b)| b.clone()).collect();
        let model = match reader {
            Reader::Main => Some(&mut engine.main),
            Reader::Korean => engine.korean.as_mut(),
            Reader::Cyrillic => engine.cyrillic.as_mut(),
        };
        let Some(model) = model else { continue };
        let reads = model.read(pair.pictures[1], &boxes)?;
        for ((line, placed, _), other) in group.into_iter().zip(reads) {
            if other.confidence >= super::LEAST && crate::track::key(&other.text) == crate::track::key(&line.text) {
                let mut s = sighting(look, line, *placed);
                s.confidence = s.confidence.min(other.confidence);
                accepted.push(s);
            }
        }
    }
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{rotation, EyeView, Mirror, IDENTITY};

    #[test]
    fn a_slice_of_parallel_rails_is_not_a_printed_glyph() {
        let b = TextBox { corners: [[32., 22.], [64., 22.], [64., 58.], [32., 58.]], score: 1.0, vertical: false };
        for extends in [false, true] {
            let pixels: Vec<_> = (0..96 * 80)
                .flat_map(|i| {
                    let (x, y) = (i % 96, i / 96);
                    let on = ((25..28).contains(&y) || (38..41).contains(&y) || (51..54).contains(&y)) && (extends || (34..62).contains(&x));
                    [if on { 155 } else { 40 }; 4]
                })
                .collect();
            assert_eq!(through_strokes(super::super::rgba(96, 80, &pixels), [0; 2], &b), extends, "three bounded printed strokes still count as glyphs");
        }
    }

    #[test]
    fn both_halves_must_match_at_the_drawn_depth_tilt_and_size() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [80.0; 2] };
        let b = TextBox { corners: [[16., 31.], [64., 31.], [64., 49.], [16., 49.]], score: 1.0, vertical: false };
        let pixels: Vec<_> = (0..6400).flat_map(|i| [((i * 17 + (i % 80) * (i % 80)) % 251) as u8; 4]).collect();
        let mut occluded = pixels.clone();
        for row in occluded.chunks_exact_mut(80 * 4) {
            row[40 * 4..].fill(32);
        }
        let eye = super::super::rgba(80, 80, &pixels);
        let mut pair = Pair { pictures: [eye; 2], from: [[0; 2]; 2], views: [view; 2] };
        let p = crate::place::on_plane(&view, &b, &crate::place::Plane { point: [0., 0., -2.], normal: [0., 0., 1.] }, true).unwrap();
        assert!(source_fits(&pair, &b, &p) && crate::place::agrees_at(&pair, &b, &other_eye(&pair, &b, &p).unwrap()));
        for bad in [Placed { width: p.width * 3.0, ..p }, Placed { pose: rotation([0., 0., 1.], 60_f32.to_radians(), p.centre()), ..p }] {
            assert!(!source_fits(&pair, &b, &bad));
        }
        pair.pictures[1] = super::super::rgba(80, 80, &occluded);
        assert!(!crate::place::agrees_at(&pair, &b, &b));
    }
}
