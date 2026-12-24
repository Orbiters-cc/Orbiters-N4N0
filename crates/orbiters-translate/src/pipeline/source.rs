use super::{edge, sighting, Engine, Look};
use crate::geometry::{self, add, scale};
use crate::ocr::{Line, Reader, Rgba, TextBox};
use crate::place::{in_box, Pair, Placed};
use crate::spelling::Spelling;
use crate::track::{Colours, Sighting};

/// Check the actual rectangle the overlay would draw against the OCR run, including
/// its tilt. Two inconsistent stereo half-matches can fit a nearly edge-on plane.
fn source_fits(pair: &Pair, b: &TextBox, placed: &Placed) -> bool {
    let c = placed.corners();
    // The fitted plane can also extrapolate beyond its witnesses. The board film
    // submitted a 9.15 m quad at 93 m, outside the range searched by stereo.
    let view = &pair.views[0];
    if !(crate::place::NEAREST..=crate::place::FURTHEST).contains(&placed.distance) {
        return false;
    }
    let inverse = geometry::inverse(&view.eye);
    if !c.iter().all(|&p| {
        let depth = -geometry::apply(&inverse, p)[2];
        depth <= crate::place::FURTHEST && geometry::norm(geometry::sub(p, geometry::origin(&view.eye))) >= crate::place::NEAREST
    }) {
        return false;
    }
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

const INK_SIDE: f32 = 0.12;
/// How much of a line's box is left off above and below where the other eye reads it. The box is half as high again as its letters
/// ([`crate::runs::RUN_HEIGHT`]). Until batch 1235 it was made another 44 % higher: on a sign with rows close together the other eye was
/// given three rows at once and read none of them (five pictures from the owner's headset: 7 of 25 lines read passed both eyes).
const EYE_CROP: f32 = 0.08;

/// The measured surface may be much wider than its projection in one eye.
/// Allow for every glyph, any spaces between their peaks, and both ink margins.
fn letters_span_cover(line: &Line, read: &Placed, cover: &Placed) -> bool {
    let (along, across, run) = if line.boxed.vertical { (cover.height, cover.width, read.height) } else { (cover.width, cover.height, read.width) };
    let Some((_, first, _)) = line.glyphs.first() else { return true };
    let (_, last, _) = line.glyphs.last().unwrap();
    let centres = 0.5 * (last[0] + last[1] - first[0] - first[1]);
    let h = across / crate::runs::RUN_HEIGHT;
    let letter = crate::runs::WIDEST_LETTER * h;
    let occupied = (centres * run + letter).max(line.glyphs.len() as f32 * letter);
    along <= occupied + 2.0 * INK_SIDE * h
}

/// CTC peaks locate letters along a run. Their box can be shorter than the
/// visible strokes (especially after an adjacent overlay was blanked). Size the
/// actual cover from those strokes. Sample in line coordinates so rotated text
/// keeps its baseline. If the surface has no distinguishable ink, keep the OCR box.
#[cfg(test)]
fn ink_box(pair: &Pair, b: &TextBox, colours: Colours) -> TextBox {
    measure_ink(pair, b, colours, false, "", &mut None)
}

/// The scan lines of one row of text among `found`, those with ink on from it: rows of a sign can stand so close that no scan line
/// between them is empty (an accent above, a tail below, the box a degree off the text's own slope). Outward from the box's middle,
/// the ink thins to the row's edge and grows again where the next row begins: the row ends where it was thinnest. Until batch 1235
/// it went on, and a row 26 px high got a cover of 57 to 170 px, over its neighbours and with the translation as large.
fn own_rows(ink: &[usize], found: Option<(usize, usize)>) -> Option<(usize, usize)> {
    let (first, end) = found?;
    let n = ink.len();
    let most = *ink[n / 3..(2 * n).div_ceil(3)].iter().max()?;
    let thin = |k: usize| 3 * ink[k] < most;
    // From the middle to `last`, going one way.
    let stop = |order: &mut dyn Iterator<Item = usize>| {
        let mut thinnest: Option<usize> = None;
        for k in order {
            // (The tails of "g" and "p" are wider at their end too, but never as wide as a row is.)
            if thinnest.is_some() && 5 * ink[k] >= 3 * most { return thinnest; }
            if thin(k) && thinnest.is_none_or(|t| ink[k] < ink[t]) { thinnest = Some(k); }
        }
        None
    };
    // (The letters' own middle can be thin too, "二" or "ニ": the search starts at their band's edges.)
    let (upper, lower) = (n * 5 / 13, n * 8 / 13);
    let y0 = stop(&mut (first..upper.max(first)).rev()).map_or(first, |t| t + 1);
    let y1 = stop(&mut (lower.min(end)..end)).unwrap_or(end);
    (y0 < y1).then_some((y0, y1))
}

fn measure_ink(pair: &Pair, b: &TextBox, colours: Colours, wider: bool,
    word: &str, body: &mut Option<crate::track::LetterBody>) -> TextBox {
    // When the connected strokes reach the first search boundary, find their actual
    // end before sizing the cover. The seed remains the original OCR row, so scanning
    // farther across an empty gap cannot annex a neighbouring line.
    if !word.is_empty() && !b.vertical {
        let inset=0.5*(1.-1./crate::runs::RUN_HEIGHT);
        *body=Some(crate::track::LetterBody{letter:None,top:inset,bottom:1.-inset});
    }
    let cross_pad = if wider { 1.0 } else { 0.3 };
    let cross_span = 1.0 + 2.0 * cross_pad;
    let h = b.thickness().max(1.0);
    let w = b.length().max(1.0);
    let pad = (if wider { h } else { 0.5 * h } / w).min(0.5);
    let nx = (w * (1.0 + 2.0 * pad)).ceil().clamp(12.0, 256.0) as usize;
    let ny = (cross_span * h).ceil().clamp(12.0, 96.0) as usize;
    let bg = colours.background.map(f32::from);
    let stroke = geometry::sub(colours.text.map(f32::from), bg);
    let contrast = geometry::dot(stroke, stroke);
    if contrast < 16.0 {
        return b.clone();
    }
    let inv_contrast = contrast.recip();
    let u = |i: usize| (1.0 + 2.0 * pad) * i as f32 / nx as f32 - pad;
    let v = |i: usize| cross_span * i as f32 / ny as f32 - cross_pad;
    let mut samples = vec![false; nx * ny];
    let mut ys = vec![0usize; ny];
    let mut row_peak = vec![0.0_f32; ny];
    let image = pair.pictures[0];
    let from = pair.from[0];
    for (j, row) in samples.chunks_exact_mut(nx).enumerate() {
        for (i, sample) in row.iter_mut().enumerate() {
            let (along, across) = ((u(i) + u(i + 1)) * 0.5, (v(j) + v(j + 1)) * 0.5);
            let [x, y] = in_box(b, [along, across]);
            let (x, y) = (x - from[0] as f32, y - from[1] as f32);
            if x < 0.0 || y < 0.0 || x >= image.width as f32 || y >= image.height as f32 {
                continue;
            }
            let level = geometry::dot(geometry::sub(image.sample(x, y), bg), stroke) * inv_contrast;
            *sample = level >= 0.42;
            if *sample && (0.0..=1.0).contains(&along) {
                ys[j] += 1;
                row_peak[j] = row_peak[j].max(level.min(1.0));
            }
        }
    }
    // Start with the OCR row. Follow its strokes past the detector edge, but
    // stop at the first clear scan line. A detached descender above the word or
    // an icon beside it must not set the word's height or either end.
    let extent = |counts: &[usize], coordinate: &dyn Fn(usize) -> f32| -> Option<(usize, usize)> {
        let mut inside = (0..counts.len()).filter(|&i| (0.0..=1.0).contains(&(0.5 * (coordinate(i) + coordinate(i + 1)))) && counts[i] > 0);
        let mut first = inside.next()?;
        let mut end = inside.last().unwrap_or(first) + 1;
        while first > 0 && counts[first - 1] > 0 {
            first -= 1;
        }
        while end < counts.len() && counts[end] > 0 {
            end += 1;
        }
        Some((first, end))
    };
    let mut on_search_edge = || if wider { b.clone() } else { measure_ink(pair, b, colours, true, word, body) };
    let Some((y0, y1)) = own_rows(&ys, extent(&ys, &v)) else { return b.clone() };
    if y0 == 0 || y1 == ny { return on_search_edge(); }
    let mut xs = vec![0usize; nx];
    for row in samples[y0 * nx..y1 * nx].chunks_exact(nx) {
        for (count, ink) in xs.iter_mut().zip(row) {
            *count += usize::from(*ink);
        }
    }
    let Some((x0, x1)) = extent(&xs, &u) else { return b.clone() };
    if x0 == 0 || x1 == nx { return on_search_edge(); }
    // A partially lit edge sample straddles the stroke. Count its coverage
    // instead of charging a whole row to the letter height on both edges.
    let step = v(1) - v(0);
    let first = v(y0) + (1.0 - row_peak[y0]) * step;
    let end = v(y1) - (1.0 - row_peak[y1 - 1]) * step;
    let ink_h = (end - first) * h;
    if ink_h < 0.30 * h || u(x1) - u(x0) < 0.45 {
        return b.clone();
    }
    let side = INK_SIDE * ink_h / w;
    // Leave the centre of the first clear sample between the cover and any
    // adjacent shape, even when only one sample separates their strokes.
    let middle = |i| 0.5 * (u(i) + u(i + 1));
    let left = xs[..x0].iter().rposition(|&n| n > 0).map_or(u(x0) - side, |i| (u(x0) - side).max(middle(i + 1)));
    let right = xs[x1..].iter().position(|&n| n > 0).map_or(u(x1) + side, |i| (u(x1) + side).min(middle(x1 + i - 1)));
    let top = 0.5 * (crate::runs::RUN_HEIGHT - 1.0) * ink_h / h;
    if !word.is_empty() && !b.vertical {
        // Use an individual letter only when separated ink bands and OCR give the
        // same count. Joined lettering uses the entire source run in the painter.
        let mut bands = Vec::new();
        let mut i = x0;
        while i < x1 {
            let begin = i;
            while i < x1 && xs[i] > 0 { i += 1; }
            if i > begin {
                let mut ink_rows = (y0..y1).filter(|&j| samples[j * nx + begin..j * nx + i].contains(&true));
                if let Some(y) = ink_rows.next() {
                    bands.push((y, ink_rows.last().unwrap_or(y) + 1));
                }
            }
            while i < x1 && xs[i] == 0 { i += 1; }
        }
        let chars = word.chars().filter(|c| !c.is_whitespace());
        if chars.clone().count() == bands.len() {
            // Prefer a capital, otherwise the highest ascender or x-height.
            // At the same top choose the letter ending nearest the top: an
            // adjacent descender must not set the baseline of a lowercase row.
            let reference = chars.zip(bands).filter(|(c, _)| c.is_alphabetic())
                .min_by_key(|(c, (y, z))| (!c.is_uppercase(), *y, *z));
            if let Some((letter, (y, z))) = reference {
                let fraction = |j| ((v(j) - (first - top)) / (end - first + 2. * top)).clamp(0., 1.);
                *body = Some(crate::track::LetterBody { letter: Some(letter), top: fraction(y), bottom: fraction(z) });
            }
        }
    }
    let corners = [[left, first - top], [right, first - top], [right, end + top], [left, end + top]].map(|p| in_box(b, p));
    TextBox { corners, ..b.clone() }
}

/// Leave space for the error between capture and display without displacing either the
/// text or its far edge. Stop at the first contrasting pixel column, mask or capture edge.
fn leading_room(look: &Look, source: &Placed, colours: Colours) -> f32 {
    if source.width < source.height { return 0.; }
    let view = &look.pair.views[0];
    let [Some(a), Some(b), Some(c), Some(d)] = source.corners().map(|p| view.project(p)) else { return 0. };
    let rect = TextBox { corners: [a,b,c,d], vertical: false, score: 1. };
    let length = rect.length();
    let height = rect.thickness();
    if length < 1. || height < 1. { return 0.; }
    // near17j rest-before: 2–5 px of displacement plus 3 px of feather on 43–57 px covers.
    let budget = (0.20 * height).floor().min(64.) as u32;
    let masks: Vec<_> = look.shown.iter().filter_map(|s| s.outline(view)).collect();
    let area = edge::capture(&look.pair, 0);
    let bg = colours.background.map(f32::from);
    let from = look.pair.from[0];
    let contrast = (0..3).map(|k| colours.background[k].abs_diff(colours.text[k])).max().unwrap_or(0);
    let threshold = (0.20 * f32::from(contrast)).max(12.);
    let rows = height.ceil().clamp(2., 96.) as u32;
    let clear = (1..=budget).take_while(|&column| (0..=rows).all(|row| {
        let p = in_box(&rect, [-(column as f32) / length, row as f32 / rows as f32]);
        if !edge::inside(area, p) || masks.iter().any(|m| m.contains(p)) { return false; }
        let rgb = look.pair.pictures[0].sample(p[0] - from[0] as f32, p[1] - from[1] as f32);
        (0..3).all(|ch| (rgb[ch] - bg[ch]).abs() < threshold)
    })).count();
    source.width * clear as f32 / length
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

/// A strong stroke can continue in a second shade beyond what looks like its
/// endpoint. Find separate, uninterrupted bands that do this together. A gap
/// before another character ends its stroke, as does the edge of a printed bar.
fn continuing_ink(image: Rgba, from: [u32; 2], b: &TextBox, colours: Colours) -> bool {
    let bg = colours.background.map(f32::from);
    let stroke = geometry::sub(colours.text.map(f32::from), bg);
    let contrast = geometry::dot(stroke, stroke);
    if contrast < 16.0 {
        return false;
    }
    let h = b.thickness().max(1.0);
    let step = h / b.length().max(1.0);
    let level = |u, v| {
        let [x, y] = in_box(b, [u, v]);
        let (x, y) = (x - from[0] as f32, y - from[1] as f32);
        if x < 0.0 || y < 0.0 || x >= image.width as f32 || y >= image.height as f32 {
            return 0.0;
        }
        geometry::dot(geometry::sub(image.sample(x, y), bg), stroke) / contrast
    };
    for (end, sign) in [(0.0, -1.0), (1.0, 1.0)] {
        let mut last_band = None;
        for row in 0..40 {
            let v = (row as f32 + 0.5) / 40.0;
            let mut inside = 0.0f32;
            let mut outside = 0.0f32;
            // In the recorded stereo crops the unlit tail extends about 50 px
            // beyond a 162 px high fitted cover: test 0.30 heights past its edge.
            let continuous = (0..=17).all(|i| {
                let d = -0.55 + i as f32 * 0.05;
                let u = end + sign * d * step;
                // The few pixels across a stroke can slope slightly within the
                // OCR rectangle. Use the strongest of three adjacent samples.
                let ink = [-0.025, 0.0, 0.025].map(|dv| level(u, v + dv)).into_iter().fold(0.0, f32::max);
                if d < -0.10 {
                    inside = inside.max(ink);
                }
                if d > 0.15 {
                    outside = outside.max(ink);
                }
                ink > 0.12
            });
            if continuous && inside > 0.60 && outside < 0.65 * inside {
                // Two dark-to-light stroke ends against a lit surface can both
                // pass the along-stroke test. Outside the cover there must also
                // be a strip of background *between* their continuing bands.
                if last_band.is_some_and(|last| row - last >= 4 && (last + 1..row).any(|gap| {
                    let v = (gap as f32 + 0.5) / 40.0;
                    [0.20, 0.25, 0.30].into_iter().all(|d| level(end + sign * d * step, v) <= 0.12)
                })) {
                    return true;
                }
                last_band = Some(row);
            }
        }
    }
    false
}

pub(super) fn overlaps(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
    // Both outlines are convex. A narrow, rotated cover can pass between all
    // sample points even though it cuts the letters in two.
    [a, b].into_iter().all(|p| {
        p.iter().zip(p.iter().cycle().skip(1)).all(|(p, q)| {
            let axis = [q[1] - p[1], p[0] - q[0]];
            let extent = |c: &[[f32; 2]]| {
                c.iter().map(|p| p[0] * axis[0] + p[1] * axis[1]).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let (lo, hi) = extent(a);
            let (other_lo, other_hi) = extent(b);
            lo <= other_hi && other_lo <= hi
        })
    })
}

/// Check the detector box before splitting it into runs. Its margins above and
/// below the letters can touch another row. A cover crossing its own glyph band,
/// including its ends, makes the whole read incomplete.
pub(super) fn masked_row(b: &TextBox, hidden: &[crate::ocr::Polygon]) -> bool {
    if hidden.is_empty() {
        return false;
    }
    let half = 0.5 * crate::runs::letter_height(b) / b.thickness().max(1.0);
    let ribbon = [[0., 0.5 - half], [1., 0.5 - half], [1., 0.5 + half], [0., 0.5 + half]].map(|p| in_box(b, p));
    hidden.iter().any(|h| overlaps(&ribbon, &h.0))
}

/// How much of the letters' height a neighbour's label may lie over, above or below.
const GRAZE: f32 = 0.15;

/// A mask can split a word even when its centre is beyond the cover.
fn touches_cover(look: &Look, eye: usize, b: &TextBox) -> bool {
    let pad = (0.4 * b.thickness() / b.length().max(1.0)).min(0.5);
    // The letters' own band of the run's box: the row above can be translated already, and its label then reaches into the room
    // round these letters (batch 1235: such rows were never read again).
    // A label that only grazes them, by less than a sixth of their height, hides nothing the reader needs.
    let edge = 0.5 * (1.0 - 1.0 / crate::runs::RUN_HEIGHT) + GRAZE / crate::runs::RUN_HEIGHT;
    let run = [[-pad, edge], [1.0 + pad, edge], [1.0 + pad, 1.0 - edge], [-pad, 1.0 - edge]].map(|p| in_box(b, p));
    look.shown.iter().filter_map(|s| s.outline(&look.pair.views[eye])).any(|cover| overlaps(&run, &cover.0))
}

/// Check the spelling on the entire measured ink when either OCR run has a
/// doubtful letter or the strokes extend beyond the box used to recognise it.
fn whole_word(model: &mut crate::ocr::Recogniser, look: &Look, line: &Line, right: &Line, both: &Spelling, placed: &Placed, cover: &TextBox) -> anyhow::Result<(Spelling,f32)> {
    let score = line.confidence.min(right.confidence);
    let original = || (both.clone(), score);
    let larger = cover.thickness() / crate::runs::RUN_HEIGHT > line.boxed.thickness();
    if !larger && both.surely(super::SURE) {
        return Ok(original());
    }
    let Some(other) = other_eye(&look.pair,cover,placed) else { return Ok(original()) };
    let mut words = Vec::with_capacity(2);
    for (k,mut b) in [cover.clone(),other].into_iter().enumerate() {
        let area = edge::capture(&look.pair,k);
        if !b.corners.iter().all(|&p| edge::inside(area,p)) { return Ok(original()); }
        let [x,y] = look.pair.from[k];
        if look.shown.iter().filter_map(|s| s.outline(&look.pair.views[k])).any(|m| overlaps(&b.corners,&m.0)) {
            return Ok(original());
        }
        for p in &mut b.corners { p[0] -= x as f32; p[1] -= y as f32; }
        let read = model.read(look.pair.pictures[k], &[b])?;
        let runs = crate::runs::split(&read[0]);
        let [word] = runs.as_slice() else { return Ok(original()) };
        if word.confidence < super::LEAST { return Ok(original()); }
        words.push((word.letters(), word.confidence));
    }
    let mut whole = Spelling::new(&words[0].0);
    if !whole.join_eye(&words[1].0) { return Ok(original()); }
    let whole_score = words[0].1.min(words[1].1);
    if whole_score <= score { return Ok(original()); }
    // The first reading's letters count too, where it is the same words.
    whole.join_eye(&both.letters());
    Ok((whole,whole_score))
}

/// A split detector result is not a reading of the whole old line. Give its measured
/// span the same recognition, stereo, ink and overlay checks as an ordinary detection.
pub(super) fn read_span(engine: &mut Engine, look: &Look, span: &Placed, reader: Reader, vertical: bool) -> anyhow::Result<Option<Sighting>> {
    let eye = &look.pair.views[0];
    let [Some(a),Some(b),Some(c),Some(d)] = span.corners().map(|p| eye.project(p)) else { return Ok(None) };
    let mut boxed = TextBox { corners:[a,b,c,d], score:1., vertical };
    if !boxed.corners.iter().all(|&p| edge::inside(edge::capture(&look.pair,0),p))
        || look.shown.iter().filter_map(|s| s.outline(eye)).any(|m| overlaps(&boxed.corners,&m.0)) { return Ok(None); }
    let [x,y] = look.pair.from[0];
    for p in &mut boxed.corners { p[0] -= x as f32; p[1] -= y as f32; }
    engine.ensure_recogniser(reader);
    let model = match reader { Reader::Main => Some(&mut engine.main), Reader::Korean => engine.korean.as_mut(), Reader::Cyrillic => engine.cyrillic.as_mut() };
    let Some(model) = model else { return Ok(None) };
    let raw = model.read(look.pair.pictures[0], &[boxed])?;
    let mut parts = crate::runs::split(&raw[0]);
    let [line] = parts.as_mut_slice() else { return Ok(None) };
    if line.confidence < super::LEAST { return Ok(None); }
    for p in &mut line.boxed.corners { p[0] += x as f32; p[1] += y as f32; }
    let plane = crate::place::Plane { point:span.centre(), normal:geometry::axis(&span.pose,2) };
    let Some(placed) = crate::place::on_plane(eye,&line.boxed,&plane,span.measured) else { return Ok(None) };
    Ok(verify(engine,look,vec![(line,placed)])?.pop())
}

/// Independent spelling of a disputed source on its known surface. This can only veto an
/// apparent replacement: every word the normal path can show still needs its usual stereo proof.
pub(super) fn corroborates(engine: &mut Engine, look: &Look, span: &Placed, reader: Reader, vertical: bool, expected: &str) -> anyhow::Result<bool> {
    engine.ensure_recogniser(reader);
    let model = match reader {
        Reader::Main => Some(&mut engine.main),
        Reader::Korean => engine.korean.as_mut(),
        Reader::Cyrillic => engine.cyrillic.as_mut(),
    };
    let Some(model) = model else { return Ok(false) };
    for k in 0..2 {
        let eye = &look.pair.views[k];
        let [Some(a),Some(b),Some(c),Some(d)] = span.corners().map(|p| eye.project(p)) else { return Ok(false) };
        let mut boxed = TextBox { corners:[a,b,c,d], score:1., vertical };
        if !boxed.corners.iter().all(|&p| edge::inside(edge::capture(&look.pair,k),p))
            || look.shown.iter().filter_map(|s| s.outline(eye)).any(|m| overlaps(&boxed.corners,&m.0)) { return Ok(false); }
        let [ox,oy] = look.pair.from[k];
        let input = look.pair.pictures[k];
        let [x,y,z,t] = boxed.bounds();
        let (x,y) = (x.floor() as u32,y.floor() as u32);
        let (w,h) = (z.ceil() as u32-x,t.ceil() as u32-y);
        if w == 0 || h == 0 { return Ok(false); }
        let pair = Pair { views:[*eye;2],pictures:[input;2],from:[[ox,oy];2] };
        let colours = super::colours(&pair,&boxed);
        let channel = (0..3).max_by_key(|&i| colours.text[i].abs_diff(colours.background[i])).unwrap();
        let bg = f32::from(colours.background[channel]);
        let contrast = f32::from(colours.text[channel])-bg;
        if contrast == 0. { return Ok(false); }
        // OCR also sees these native pixels as dark ink on paper. This prevents a second
        // soft, low-contrast crop from simply repeating the first crop's confused letter.
        let mut pixels = Vec::with_capacity((4*w*h) as usize);
        for row in y..y+h {
            for col in x..x+w {
                let at = (4*((row-oy)*input.width + col-ox)) as usize;
                let ink = ((f32::from(input.pixels[at+channel])-bg)/contrast).clamp(0.,1.);
                let value = (255.*(1.-ink)).round() as u8;
                pixels.extend_from_slice(&[value,value,value,255]);
            }
        }
        for p in &mut boxed.corners { p[0] -= x as f32; p[1] -= y as f32; }
        let words = model.read(super::rgba(w,h,&pixels), &[boxed])?;
        let parts = crate::runs::split(&words[0]);
        let spelling = parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
        if let Some(record) = engine.record_stereo.as_mut() {
            record.push(([x as f32,y as f32,z,t],spelling.clone(),words[0].confidence,expected.to_owned(),0.,
                if k == 0 { "disputed span: left / proposed" } else { "disputed span: right / proposed" }));
        }
        if parts.len() != 1 || parts[0].confidence < super::LEAST || !crate::spelling::same_line(expected, &crate::track::key(&spelling)) { return Ok(false); }
    }
    Ok(true)
}

/// Re-read at the proposed depth and scale. The recognition crop includes the
/// ordinary padding around letters; its *source* must fit in the captured right eye.
pub(super) fn verify(engine: &mut Engine, look: &Look, placed: Vec<(&Line, Placed)>) -> anyhow::Result<Vec<Sighting>> {
    let pair = &look.pair;
    let mut accepted = Vec::new();
    let mut candidates = Vec::new();
    let rows: Vec<_> = placed.iter().map(|(l, _)| l.boxed.clone()).collect();
    for (line, placed) in placed {
        // Why a line is given up before the other eye is read (a lab's count).
        let lost = |engine: &mut Engine, why| if let Some(record) = engine.record_stereo.as_mut() {
            record.push((line.boxed.bounds(), line.text.clone(), line.confidence, String::new(), 0.0, why));
        };
        if touches_cover(look, 0, &line.boxed) { lost(engine, "beside a cover"); continue; }
        if through_strokes(pair.pictures[0], pair.from[0], &line.boxed) { lost(engine, "strokes run through"); continue; }
        let why = std::cell::Cell::new("other eye unmatched");
        let project = |p: Placed| {
            if !source_fits(pair, &line.boxed, &p) {
                why.set("plane leaves its box");
                return None;
            }
            let right = other_eye(pair, &line.boxed, &p)?;
            if touches_cover(look, 1, &right) { why.set("beside a cover, other eye"); return None; }
            crate::place::agrees_at(pair, &line.boxed, &right).then_some((p, right))
        };
        // A shared sign plane can fit its neighbours while shearing this line.
        // Try the same centre depth with an eye-parallel rectangle. Both halves
        // must independently land on the strokes in the opposite eye again.
        let Some((placed, right)) = project(placed).or_else(|| {
            let plane = crate::place::Plane { point: placed.centre(), normal: geometry::axis(&pair.views[0].eye, 2) };
            project(crate::place::on_plane(&pair.views[0], &line.boxed, &plane, placed.measured)?)
        }) else {
            lost(engine, if placed.measured { why.get() } else { "other eye unmatched, depth not measured" });
            continue;
        };
        let [x, y] = pair.from[1];
        let area = edge::capture(pair, 1);
        // (A column of upright letters is boxed by its letters' width: its neighbours stand further off.)
        let (side, cut) = if right.vertical { (0.25, -0.22) } else { (0.1, EYE_CROP) };
        let pad = side * right.thickness() / right.length().max(1.0);
        let corners = [[-pad, cut], [1.0 + pad, cut], [1.0 + pad, 1.0 - cut], [-pad, 1.0 - cut]].map(|[a, z]| {
            let p = in_box(&right, [a, z]);
            [p[0].clamp(area[0] as f32, (area[0] + area[2] - 1) as f32) - x as f32, p[1].clamp(area[1] as f32, (area[1] + area[3] - 1) as f32) - y as f32]
        });
        candidates.push((line, placed, TextBox { corners, ..right }));
    }
    // The right reader uses a padded recognition rectangle. A cover outside its
    // word band can still touch those input pixels. Apply the same fill as on the
    // left, only when a crop actually reaches a visible overlay.
    let [rx,ry] = pair.from[1];
    let padding_masks: Vec<_> = look.shown.iter().filter_map(|s| s.outline(&pair.views[1])).map(|mut p| {
        for v in &mut p.0 { v[0] -= rx as f32; v[1] -= ry as f32; }
        p
    }).filter(|p| candidates.iter().any(|(_,_,b)| overlaps(&b.corners,&p.0))).collect();
    let filled = (!padding_masks.is_empty()).then(|| super::blank(pair.pictures[1], &padding_masks));
    let right_input = filled.as_deref().map_or(pair.pictures[1], |pixels| Rgba { pixels, ..pair.pictures[1] });
    // Keep the original reader's script, and batch all boxes of that reader.
    for reader in [Reader::Main, Reader::Korean, Reader::Cyrillic] {
        let group: Vec<_> = candidates.iter().filter(|(l, _, _)| l.reader == reader).collect();
        if group.is_empty() {
            continue;
        }
        let boxes: Vec<_> = group.iter().map(|(_, _, b)| b.clone()).collect();
        engine.ensure_recogniser(reader);
        let model = match reader {
            Reader::Main => Some(&mut engine.main),
            Reader::Korean => engine.korean.as_mut(),
            Reader::Cyrillic => engine.cyrillic.as_mut(),
        };
        let Some(model) = model else { continue };
        let reads = model.read(right_input, &boxes)?;
        for ((line, placed, _), other) in group.into_iter().zip(reads) {
            let mut outcome = |stage| {
                if let Some(record) = engine.record_stereo.as_mut() {
                    record.push((line.boxed.bounds(), line.text.clone(), line.confidence, other.text.clone(), other.confidence, stage));
                }
            };
            // Both eyes use the same glyph-run boundaries. A trailing arrow is
            // outside the word in either eye; a second run is ambiguous here.
            let runs = crate::runs::split(&other);
            if runs.is_empty() { outcome("right glyph runs"); continue }
            let mut both = Spelling::new(&line.letters());
            // One unsure letter, or a wide gap, parts a line in one eye and not in the other: its runs together are the line then.
            let whole = (runs.len() > 1).then(|| Line {
                confidence: runs.iter().map(|r| r.confidence).fold(1.0, f32::min),
                text: runs.iter().map(|r| r.text.as_str()).collect(),
                glyphs: runs.iter().flat_map(|r| r.glyphs.iter().cloned()).collect(),
                ..other.clone()
            });
            let agreed = runs.iter().chain(&whole).find(|r| r.confidence >= super::LEAST && both.join_eye(&r.letters()));
            if let Some(other) = agreed {
                let colours = super::colours(pair, &line.boxed);
                let mut body=None;
                let cover = measure_ink(pair, &line.boxed, colours, false, &line.text, &mut body);
                let cover = crate::rows::in_picture(cover, &line.boxed, &rows, &mut body);
                if continuing_ink(pair.pictures[0], pair.from[0], &cover, colours) {
                    if let Some(other_cover) = other_eye(pair, &cover, placed) {
                        if continuing_ink(pair.pictures[1], pair.from[1], &other_cover, colours) { outcome("continuing ink"); continue; }
                    }
                }
                let plane = crate::place::Plane { point: placed.centre(), normal: geometry::axis(&placed.pose, 2) };
                let Some(fit) = crate::place::on_plane(&pair.views[0], &cover, &plane, placed.measured) else { outcome("source plane"); continue };
                let left=edge::intersect(look.area,edge::capture(pair,0));
                if !edge::whole_box(&cover,left) || !other_eye(pair,&cover,&fit)
                    .is_some_and(|b| edge::whole_box(&b,edge::capture(pair,1))) {
                    outcome("source touches crop edge"); continue;
                }
                if !source_fits(pair, &cover, &fit) { outcome("source projection or depth"); continue; }
                if !letters_span_cover(line, placed, &fit) { outcome("glyph run does not explain ink"); continue; }
                let (both, confidence) = whole_word(model, look, line, other, &both, placed, &cover)?;
                let text = both.text();
                let mut s = sighting(look, line, fit, colours);
                if text == line.text { s.letter_body = body; }
                s.text = text;
                s.letters = both.letters();
                // This is the rectangle already fitted to the visible source. Its ink
                // margins include the paint feather. A further blind left translation
                // can put the cover over an icon that is not itself an OCR track.
                s.ink_bounded = true;
                s.leading_room = leading_room(look, &fit, colours);
                s.confidence = confidence;
                outcome("accepted");
                accepted.push(s);
            } else {
                outcome("right confidence or words disagree");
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
    #[ignore = "requires near17m stereo source and paint patches"]
    fn near17m_source_capital_and_baseline_set_the_translated_capital() {
        use crate::picture::Picture;
        // First contiguous occupied x band is the initial capital in these paired photographs.
        fn strokes(pic:&Picture) -> (f32,f32,f32) {
            let bg:[i32;3]=std::array::from_fn(|k|{
                let mut v:Vec<_>=pic.rgba.chunks_exact(4).map(|p|p[k]).collect();
                let mid=v.len()/2;i32::from(*v.select_nth_unstable(mid).1)
            });
            let delta=|p:&[u8]|(0..3).map(|k|(i32::from(p[k])-bg[k]).pow(2)).sum::<i32>();
            let peak=pic.rgba.chunks_exact(4).map(delta).max().unwrap();
            let ink=|x,y| 4*delta(&pic.pixel(x,y))>=peak;
            let col=|x| (0..pic.height).any(|y|ink(x,y));
            let x=(0..pic.width).find(|&x|col(x)).unwrap();
            let end=(x..pic.width).find(|&x|!col(x)).unwrap_or(pic.width);
            let mut rows=(0..pic.height).filter(|&y|(x..end).any(|x|ink(x,y)));
            let first=rows.next().unwrap();let last=rows.last().unwrap_or(first);
            let whole=(0..pic.height).rfind(|&y|(0..pic.width).any(|x|ink(x,y))).unwrap();
            (first as f32,last as f32+1.,whole as f32+1.)
        }
        let folder=std::path::PathBuf::from(std::env::var_os("ORBITERS_NEAR17M_PATCHES").unwrap());
        let mut differences=Vec::new();
        for (capture,[l,t,r,b]) in [(27062349,[10.46,7.28,84.72,37.41]),(222416268,[11.85,9.02,85.44,35.40])] {
            for eye in ["left","right"] {
                let read=|kind| Picture::load_png(&folder.join(format!("46248-{capture}-8-{kind}-{eye}.png"))).unwrap();
                let image=read("after");
                let (src_top,src_base,_)=strokes(&image);
                let old=strokes(&read("before"));
                let view=EyeView{eye:IDENTITY,mirror:Mirror::whole_eye([-1.,1.,-1.,1.]),size:[image.width as f32,image.height as f32]};
                let pair=Pair{pictures:[image.view();2],from:[[0,0];2],views:[view;2]};
                let rect=TextBox{score:1.,vertical:false,corners:[[l,t],[r,t],[r,b],[l,b]]};
                let colours=super::super::colours(&pair,&rect);
                let mut body=None;
                let fitted=measure_ink(&pair,&rect,colours,false,"Rain",&mut body);
                assert_eq!(body.unwrap().letter,Some('R'));
                let mut painter=crate::paint::Painter::default();
                let plan=painter.world_word("Rain","La pluie",body,fitted.length(),fitted.thickness(),f32::INFINITY,0.,None,|_,_|[f32::INFINITY;2]).unwrap();
                let painted=plan.paint(&mut painter,colours);
                let scale=painted.quad_height/painted.height as f32;
                let y=fitted.bounds()[1]-painted.top_extra_px as f32*scale;
                let (first,last,whole)=strokes(&Picture{width:painted.width,height:painted.height,rgba:painted.rgba});
                let cap=(last-first)*scale;let base=y+last*scale;
                println!("{capture} {eye}: source cap {} baseline {src_base}; filmed cap {} baseline {}; current cap {cap:.2} baseline {base:.2}, descent {:.2}",
                    src_base-src_top,old.1-old.0,old.1,(whole-last)*scale);
                differences.push((capture,eye,(cap-(src_base-src_top)).abs(),(base-src_base).abs()));
            }
        }
        assert!(differences.iter().all(|&(_,_,height,baseline)| height<=1. && baseline<=1.),
            "projected capital height and baseline errors in headset pixels: {differences:?}");
    }

    #[test]
    #[ignore = "requires ORBITERS_ANCHOR_WORD_PHOTOS and ORBITERS_TRANSLATE_MODELS"]
    fn a_dim_word_in_the_filmed_board_keeps_its_spelling() {
        let dir = std::path::PathBuf::from(std::env::var("ORBITERS_ANCHOR_WORD_PHOTOS").unwrap());
        use crate::picture::Picture;
        use crate::geometry::{EyeView,Mirror,IDENTITY};
        use crate::ocr::TextBox;
        let mut engine = Engine::load(2).unwrap();
        let mut total = 0;
        let mut missed = Vec::new();
        for frame in ["h9-rest-before-005","h9-rest-after-005","h10-strafe-turn-009","h11-long-turn-009","h12-clip1-003","h12-clip2-002","h12-clip2-003"] {
            let path = dir.join(format!("r0-{frame}-left.png"));
            let image = Picture::load_png(&path).unwrap();
            let coords = std::fs::read_to_string(path.with_extension("txt")).unwrap();
            let v: Vec<f32> = coords.split_whitespace().map(|n| n.parse().unwrap()).collect();
            let h = v[3] - v[1];
            for pad in [0.,0.12,0.22,-0.10,-0.18] {
                let (x,y,z,b) = (v[0]-pad*h,v[1]-pad*h,v[2]+pad*h,v[3]+pad*h);
                let area = [TextBox {corners:[[x,y],[z,y],[z,b],[x,b]], score:1., vertical:false}];
                let raw = engine.main.read(image.view(),&area).unwrap().remove(0);
                let photo = image.view();
                let eye = EyeView {eye:IDENTITY, mirror:Mirror::whole_eye([-1.,1.,-1.,1.]),size:[photo.width as f32,photo.height as f32]};
                let look = Look { pair:Pair {pictures:[photo;2],views:[eye;2],from:[[0,0];2]},area:[0,0,photo.width,photo.height],zoom:None,shown:&[] };
                let placed = Placed {pose:crate::motion::moved_by([0.,0.,-2.]),width:1.,height:0.2,distance:2.,measured:true};
                let cover = ink_box(&look.pair,&area[0],super::super::colours(&look.pair,&area[0]));
                let word = whole_word(&mut engine.main,&look,&raw,&raw,&crate::spelling::Spelling::new(&raw.letters()),&placed,&cover).map(|w| (w.0.text(),w.1)).unwrap();
                println!("{frame} margin {pad} raw {:?} {:.3} world {word:?}",raw.text,raw.confidence);
                if word.0.trim() != if frame.starts_with("h10-") { "Il y a" } else { "Twilight" } { missed.push((frame,pad,word)); }
                total += 1;
            }
        }
        assert_eq!(total,35);
        assert!(missed.is_empty(), "wrong readings {missed:?}");
    }

    #[test]
    fn a_cover_cutting_the_detector_row_with_its_centre_outside_is_incomplete() {
        let b = TextBox { corners: [[10., 10.], [190., 10.], [190., 50.], [10., 50.]], score: 1., vertical: false };
        let mask = |x, y| crate::ocr::Polygon(vec![[x, y], [x + 5., y], [x + 5., y + 6.], [x, y + 6.]]);
        assert!(masked_row(&b, &[mask(25., 27.)]), "a cut suffix can't establish its own line");
        assert!(!masked_row(&b, &[mask(25., 10.)]), "another row touching detector padding leaves the word whole");
    }

    #[test]
    fn two_stroke_ends_on_a_lighter_surface_do_not_make_two_continuing_bands() {
        let b = TextBox { corners: [[20.,20.],[80.,20.],[80.,60.],[20.,60.]], score: 1., vertical: false };
        for separate_tails in [false, true] {
            let rgba: Vec<_> = (0..120*80).flat_map(|i| {
                let (x, y) = (i % 120, i / 120);
                let band = (26..32).contains(&y) || (46..52).contains(&y);
                let v = if (52..80).contains(&x) && band { 230 }
                    else if x >= 80 && (!separate_tails || band) { 75 } else { 5 };
                [v,v,v,255]
            }).collect();
            let image = super::super::rgba(120,80,&rgba);
            assert_eq!(continuing_ink(image,[0;2],&b,Colours { background:[5;3], text:[230;3] }), separate_tails);
        }
    }

    #[test]
    fn connected_strokes_cut_by_the_measurement_window_keep_their_full_height() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [160.;2] };
        let row = TextBox { corners: [[31.,50.],[126.,50.],[126.,70.],[31.,70.]], score: 1., vertical: false };
        let rgba: Vec<_> = (0..160*160).flat_map(|i| {
            let (x, y) = (i % 160, i / 160);
            let ink = (32..125).contains(&x) && x % 9 < 5
                && ((41..81).contains(&y) || (87..103).contains(&y));
            if ink { [240,240,240,255] } else { [10,10,10,255] }
        }).collect();
        let image = super::super::rgba(160,160,&rgba);
        let pair = Pair { pictures: [image;2], views: [view;2], from: [[0;2];2] };
        let fitted = ink_box(&pair,&row,Colours { background:[10;3], text:[240;3] });
        // Forty pixels of source, plus the same half-height of total feather room
        // as a fully detected row. The next line is separated by six empty pixels.
        assert!((58.0..=62.0).contains(&fitted.thickness()), "{fitted:?}");
        assert!((fitted.centre()[1] - 61.).abs() < 1.);
    }

    #[test]
    fn lowercase_body_comes_from_the_ascender_or_x_height_above_the_baseline() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1., 1., -1., 1.]), size: [80.; 2] };
        let row = TextBox { corners: [[20., 25.], [56., 25.], [56., 49.], [20., 49.]], score: 1., vertical: false };
        for (text, ascender, expected) in [("pay", false, 'a'), ("ply", true, 'l')] {
            let pixels: Vec<_> = (0..6400).flat_map(|i| {
                let (x, y) = (i % 80, i / 80);
                let descending = ((21..30).contains(&x) || (46..55).contains(&x)) && (30..51).contains(&y);
                let body = (34..42).contains(&x) && ((if ascender { 24 } else { 30 })..44).contains(&y);
                [if descending || body { 255 } else { 0 }; 4]
            }).collect();
            let picture = super::super::rgba(80, 80, &pixels);
            let pair = Pair { pictures: [picture; 2], from: [[0; 2]; 2], views: [view; 2] };
            let mut witness = None;
            let source = measure_ink(&pair, &row, Colours { background: [0; 3], text: [255; 3] }, false, text, &mut witness);
            let witness = witness.unwrap();
            assert_eq!(witness.letter, Some(expected));
            let baseline = source.bounds()[1] + witness.bottom * source.thickness();
            assert!((baseline - 44.).abs() <= 1., "{text}: {baseline}");
        }
    }

    #[test]
    fn leading_cover_stops_before_a_differently_coloured_icon() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [160.;2] };
        let row = TextBox { corners: [[60.,50.],[130.,50.],[130.,90.],[60.,90.]], score: 1., vertical: false };
        let plane = crate::place::Plane { point: [0.,0.,-2.], normal: [0.,0.,1.] };
        let source = crate::place::on_plane(&view,&row,&plane,true).unwrap();
        let colours = Colours { background: [10;3], text: [220,90,10] };
        for icon in [false,true] {
            let rgba: Vec<_> = (0..160*160).flat_map(|i| {
                if icon && i % 160 < 57 && (58..80).contains(&(i/160)) { [0,20,255,255] } else { [10,10,10,255] }
            }).collect();
            let picture = super::super::rgba(160,160,&rgba);
            let look = Look { pair: Pair { pictures: [picture;2], views: [view;2], from: [[0;2];2] },
                area: [0,0,160,160], shown: &[], zoom: None };
            let pixels = leading_room(&look,&source,colours) / source.width * 70.;
            if icon { assert!((1.5..=3.1).contains(&pixels), "{pixels}"); }
            else { assert!((7.0..=8.1).contains(&pixels), "{pixels}"); }
        }
    }

    #[test]
    fn neighbouring_ink_does_not_set_word_height_or_take_its_edge_margin() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [80.0; 2] };
        let b = TextBox { corners: [[23., 28.], [56., 28.], [56., 52.], [23., 52.]], score: 1.0, vertical: false };
        let pixels: Vec<_> = (0..6400)
            .flat_map(|i| {
                let (x, y) = (i % 80, i / 80);
                let word = (24..55).contains(&x) && x % 8 < 6 && (30..50).contains(&y);
                let icon = (10..23).contains(&x) && (32..47).contains(&y);
                let previous_row = (30..48).contains(&x) && (18..24).contains(&y);
                [if word || icon || previous_row { 255 } else { 0 }; 4]
            })
            .collect();
        let eye = super::super::rgba(80, 80, &pixels);
        let pair = Pair { pictures: [eye; 2], from: [[0; 2]; 2], views: [view; 2] };
        let cover = ink_box(&pair, &b, Colours { background: [0; 3], text: [255; 3] });
        assert!((23.0..=24.0).contains(&cover.corners[0][0]), "left {:?} crosses the icon or the word", cover.corners[0]);
        assert!(cover.corners[1][0] >= 54.0);
        assert!((29.0..=31.0).contains(&cover.thickness()), "20 pixels of ink plus its measured vertical padding: {cover:?}");
    }

    #[test]
    fn a_row_ends_where_the_next_one_begins_though_a_tail_joins_them() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [120.0; 2] };
        let b = TextBox { corners: [[23., 45.], [97., 45.], [97., 75.], [23., 75.]], score: 1.0, vertical: false };
        // Three rows 20 px high and 5 px apart; a tail and an accent leave no clear scan line between them.
        let pixels: Vec<_> = (0..120 * 120)
            .flat_map(|i| {
                let (x, y) = (i % 120, i / 120);
                let row = (24..96).contains(&x) && x % 8 < 6 && [25, 50, 75].iter().any(|&t| (t..t + 20).contains(&y));
                let joined = (40..43).contains(&x) && (25..95).contains(&y);
                [if row || joined { 255 } else { 0 }; 4]
            })
            .collect();
        let eye = super::super::rgba(120, 120, &pixels);
        let pair = Pair { pictures: [eye; 2], from: [[0; 2]; 2], views: [view; 2] };
        let cover = ink_box(&pair, &b, Colours { background: [0; 3], text: [255; 3] });
        assert!((28.0..=38.0).contains(&cover.thickness()), "20 pixels of ink, half as much again: {cover:?}");
        let middle = cover.centre()[1];
        assert!((57.0..=63.0).contains(&middle), "{middle}");
    }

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
    #[ignore = "requires ORBITERS_TRANSLATE_MODELS"]
    fn both_recorded_eyes_read_the_controls_but_they_are_not_a_world_source() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let pics = ["left", "right"].map(|eye| crate::picture::Picture::load_png(&data.join(format!("near17h-board-{eye}.png"))).unwrap());
        let views = [(-0.032, -1.376, 0.839), (0.032, -0.839, 1.376)].map(|(x, left, right)| {
            let mut eye = IDENTITY;
            eye[0][3] = x;
            EyeView { eye, mirror: Mirror::whole_eye([left, right, -1.376, 0.900]), size: [3168., 3456.] }
        });
        let from = [[1310, 1260], [520, 1260]];
        let look = Look { pair: Pair { pictures: [pics[0].view(), pics[1].view()], from, views }, area: [1310, 1260, 750, 660], shown: &[], zoom: None };
        let mut engine = Engine::load(2).unwrap();
        // Supply the region the moving detector mistook for a glyph. Pixels in
        // both eyes come from the saved stereo PNGs, with no synthetic disparity.
        let b = TextBox { corners: [[420., 365.], [580., 365.], [580., 486.], [420., 486.]], score: 1., vertical: false };
        for pic in &pics {
            let line = engine.main.read(pic.view(), std::slice::from_ref(&b)).unwrap().remove(0);
            println!("controls OCR {:?} {:.4}", line.text, line.confidence);
            assert!(line.text == "三" && line.confidence > 0.95);
        }
        let mut lines = crate::runs::split(&engine.main.read(pics[0].view(), &[b]).unwrap()[0]);
        for l in &mut lines {
            for xy in &mut l.boxed.corners {
                xy[0] += from[0][0] as f32;
                xy[1] += from[0][1] as f32;
            }
        }
        let proposed = super::super::placements(&look, &lines, &mut Vec::new(), &mut Vec::new());
        assert_eq!(proposed.len(), 1, "the recorded shape reaches stereo verification");
        let (l, p) = proposed[0];
        let colours = super::super::colours(&look.pair, &l.boxed);
        let cover = ink_box(&look.pair, &l.boxed, colours);
        let right = other_eye(&look.pair, &cover, &p).unwrap();
        let tails = [continuing_ink(pics[0].view(), from[0], &cover, colours), continuing_ink(pics[1].view(), from[1], &right, colours)];
        assert_eq!(tails, [true, true], "each recorded eye shows separate strokes continuing past the fitted glyph");
        let accepted = verify(&mut engine, &look, proposed).unwrap();
        assert!(accepted.is_empty(), "controls accepted: {accepted:?}");
    }

    #[test]
    fn one_letter_must_explain_the_physical_ink_after_stereo_fitting() {
        let b = TextBox { corners: [[0., 0.], [160., 0.], [160., 110.], [0., 110.]], score: 1., vertical: false };
        let single = Line { text: "三".into(), confidence: 0.96, boxed: b, reader: Reader::Main, glyphs: vec![("三".into(), [0.42, 0.51], 0.96)] };
        let p = Placed { pose: IDENTITY, width: 0.845, height: 0.429, measured: true, distance: 4.22 };
        for (width, height) in [(0.845, 0.429), (0.961, 0.421)] {
            let sliders = Placed { width, height, ..p };
            assert!(!letters_span_cover(&single, &sliders, &sliders));
        }
        let square = Placed { width: 0.30, ..p };
        assert!(letters_span_cover(&single, &square, &square));
        let spaced = Line { text: "Go".into(), glyphs: vec![("G".into(), [0.05, 0.12], 0.97), ("o".into(), [0.85, 0.93], 0.98)], ..single };
        assert!(letters_span_cover(&spaced, &p, &p));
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
        let far = crate::place::on_plane(&view, &b, &crate::place::Plane { point: [0., 0., -93.], normal: [0., 0., 1.] }, true).unwrap();
        assert!(!source_fits(&pair, &b, &far), "even a perfect angular fit cannot place a line beyond the disparity search");
        for bad in [Placed { width: p.width * 3.0, ..p }, Placed { pose: rotation([0., 0., 1.], 60_f32.to_radians(), p.centre()), ..p }] {
            assert!(!source_fits(&pair, &b, &bad));
        }
        pair.pictures[1] = super::super::rgba(80, 80, &occluded);
        assert!(!crate::place::agrees_at(&pair, &b, &b));
    }
}
