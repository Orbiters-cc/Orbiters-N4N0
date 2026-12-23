//! Rows of one sign that stand close together: how high each one's own part is. The ink measured round a row of a slanted list takes
//! in the next one, and its translation then covers it, as large as both, and the next row is never read again (batch 1235).

use crate::geometry::{axis, dot, sub};
use crate::ocr::TextBox;
use crate::place::{in_box, Placed};
use crate::runs::RUN_HEIGHT;
use crate::track::LetterBody;

/// Another row, as seen from the middle of the one measured: how far down it is, and half its letters' height.
type Other = (f32, f32);

/// What of `ends` (the top and bottom measured, down from the row's middle) is the row's own, given half its letters' height: halfway
/// to the letters of the rows above and below, and never onto them (its own letters may have been measured too high). `None`: all of it.
fn own_part(ends: [f32; 2], half: f32, others: impl Iterator<Item = Other>) -> Option<[f32; 2]> {
    let mut kept = ends;
    for (off, other) in others {
        // (Beside it, or the same row read twice.)
        let least = half.min(other);
        if off.abs() < 1.4 * least { continue; }
        let edge = (0.5 * (half + off.abs() - other)).max(1.3 * half).min((off.abs() - other).max(1.3 * least));
        if off < 0.0 { kept[0] = kept[0].max(-edge) } else { kept[1] = kept[1].min(edge) }
    }
    (kept != ends && kept[1] - kept[0] >= 0.8 * half).then_some(kept)
}

/// The letters' place in the row after its height went from the whole to the part from `a` to `b` of it.
fn body_within(body: &mut Option<LetterBody>, [a, b]: [f32; 2]) {
    if let Some(l) = body.as_mut() {
        [l.top, l.bottom] = [l.top, l.bottom].map(|v| ((v - a) / (b - a)).clamp(0.0, 1.0));
        if l.bottom - l.top < 0.2 { *body = None; }
    }
}

/// `cover`, the ink measured from the line `own` of the eye's picture, kept off the other lines read in the same look.
pub(crate) fn in_picture(cover: TextBox, own: &TextBox, others: &[TextBox], body: &mut Option<LetterBody>) -> TextBox {
    let (w, h) = (own.length(), own.thickness());
    if own.vertical || w < 1.0 || h < 1.0 { return cover; }
    let [tl, tr, _, bl] = own.corners;
    let along = [(tr[0] - tl[0]) / w, (tr[1] - tl[1]) / w];
    let down = [(bl[0] - tl[0]) / h, (bl[1] - tl[1]) / h];
    let c = own.centre();
    let from = |p: [f32; 2], axis: [f32; 2]| (p[0] - c[0]) * axis[0] + (p[1] - c[1]) * axis[1];
    let half = |b: &TextBox| 0.5 * b.thickness() / RUN_HEIGHT;
    let ends = [from(cover.corners[0], down), from(cover.corners[3], down)];
    let near = others.iter().filter(|o| !o.vertical && from(o.centre(), along).abs() < 0.5 * (w + o.length()));
    let Some(kept) = own_part(ends, half(own), near.map(|o| (from(o.centre(), down), half(o)))) else { return cover };
    let part = kept.map(|v| (v - ends[0]) / (ends[1] - ends[0]).max(1.0));
    body_within(body, part);
    let [a, b] = part;
    TextBox { corners: [[0.0, a], [1.0, a], [1.0, b], [0.0, b]].map(|p| in_box(&cover, p)), ..cover }
}

/// Where `o` is from the middle of `row`, along it and down from it, if the two lie on one sign, the same way up.
fn on_its_sign(row: &Placed, o: &Placed) -> Option<[f32; 2]> {
    if row.width < row.height || o.width < o.height { return None; }
    let [right, up, out] = [0, 1, 2].map(|i| axis(&row.pose, i));
    let to = sub(o.centre(), row.centre());
    let one = dot(up, axis(&o.pose, 1)) > 0.985 && dot(out, axis(&o.pose, 2)) > 0.9 && dot(to, out).abs() < 0.5 * (row.height + o.height);
    one.then(|| [dot(to, right), -dot(to, up)])
}

/// Whether `o` is a row just above or below `row` on one sign.
pub(crate) fn next_to(row: &Placed, o: &Placed) -> bool {
    let high = row.height.max(o.height);
    on_its_sign(row, o).is_some_and(|[along, down]| along.abs() < 0.5 * (row.width + o.width) && (0.4 * high..2.5 * high).contains(&down.abs()))
}

/// The rows of one look kept off each other and off `followed`, those known already. Twice: a row measured two rows high would push its
/// neighbours off their own letters, so they are held against what is left of it.
pub(crate) fn part(rows: &mut [(&mut Placed, &mut Option<LetterBody>)], followed: &[Placed]) {
    let first: Vec<_> = {
        let known: Vec<_> = rows.iter().map(|r| *r.0).chain(followed.iter().copied()).collect();
        rows.iter().map(|r| { let mut p = *r.0; in_room(&mut p, &mut None, known.iter()); p }).chain(followed.iter().copied()).collect()
    };
    for (p, body) in rows { in_room(p, body, first.iter()); }
}

/// `row` kept off the other rows of its sign, as known in the room: one look finds this row, another the next.
fn in_room<'a>(row: &mut Placed, body: &mut Option<LetterBody>, others: impl Iterator<Item = &'a Placed>) {
    let half = |p: &Placed| 0.5 * p.height / RUN_HEIGHT;
    let near = others.filter_map(|o| on_its_sign(row, o).filter(|[along, _]| along.abs() < 0.5 * (row.width + o.width)).map(|[_, down]| (down, half(o))));
    let tall = row.height;
    let Some(kept) = own_part([-0.5 * tall, 0.5 * tall], half(row), near) else { return };
    body_within(body, kept.map(|v| v / tall + 0.5));
    let (up, down) = (axis(&row.pose, 1), 0.5 * (kept[0] + kept[1]));
    for i in 0..3 { row.pose[i][3] -= up[i] * down; }
    row.height = kept[1] - kept[0];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::moved_by;

    #[test]
    fn a_slanted_rows_cover_leaves_the_next_rows_letters_free() {
        // Rows of 30 px letters 48 px apart, ten degrees up to the right, the middle one measured two rows high.
        let (s, c) = (-10.0_f32).to_radians().sin_cos();
        let row = |off: f32, half: f32| TextBox {
            corners: [[-140.0, off - half], [140.0, off - half], [140.0, off + half], [-140.0, off + half]].map(|[x, y]| [500.0 + x * c - y * s, 500.0 + x * s + y * c]),
            score: 1.0, vertical: false,
        };
        let rows = [row(-48.0, 22.5), row(0.0, 22.5), row(48.0, 22.5)];
        let mut body = Some(LetterBody { letter: None, top: 0.25, bottom: 0.75 });
        let cover = in_picture(row(6.0, 45.0), &rows[1], &rows, &mut body);
        assert!((cover.thickness() - 48.0).abs() < 0.5 && (cover.length() - 280.0).abs() < 0.5, "{cover:?}");
        assert!((cover.centre()[1] - 500.0).abs() < 0.5, "round its own letters");
        assert!(body.is_some_and(|b| b.top < 0.25 && b.bottom > 0.9), "its letters are where they were: {body:?}");
        // A line alone, or beside another on the same row, keeps what was measured.
        assert_eq!(in_picture(row(6.0, 45.0), &rows[1], &rows[1..2], &mut body).corners, row(6.0, 45.0).corners);
    }

    #[test]
    fn a_row_measured_two_rows_high_gives_its_neighbours_their_letters_back() {
        // Three rows of 0.02 m letters 0.03 m apart, the middle one measured as high as two.
        let row = |y: f32, height: f32| Placed { pose: moved_by([0.0, y, -2.5]), width: 0.4, height, measured: true, distance: 2.5 };
        let mut rows = [row(0.03, 0.03), row(0.0, 0.065), row(-0.03, 0.03)];
        let mut bodies = [None; 3];
        part(&mut rows.iter_mut().zip(&mut bodies).collect::<Vec<_>>(), &[]);
        for (i, r) in rows.iter().enumerate() {
            let [top, bottom] = [r.centre()[1] + 0.5 * r.height, r.centre()[1] - 0.5 * r.height];
            let letters = 0.03 * (1.0 - i as f32);
            assert!(top >= letters + 0.0099 && bottom <= letters - 0.0099, "row {i} keeps its own letters: {top} {bottom}");
            for other in [-0.03, 0.0, 0.03].into_iter().filter(|o| (o - letters).abs() > 0.01) {
                // (A graze is allowed: a sixth of a letter, `source::GRAZE`.)
                assert!(bottom >= other + 0.007 || top <= other - 0.007, "row {i} leaves the letters at {other}: {top} {bottom}");
            }
        }
    }

    #[test]
    fn a_row_found_in_another_look_keeps_its_place_from_the_next_ones_label() {
        let row = |x: f32, y: f32, z: f32, height: f32| Placed { pose: moved_by([x, y, z]), width: 0.4, height, measured: true, distance: 2.5 };
        let mut wide = row(0.0, 0.0, -2.5, 0.10);
        in_room(&mut wide, &mut None, [row(0.05, -0.066, -2.5, 0.06), row(0.0, 0.0, -2.5, 0.09)].iter());
        assert!(0.5 * wide.height - wide.centre()[1] < 0.066 - 0.02 + 0.001, "off the letters below: {wide:?}");
        assert!((wide.centre()[1] + 0.5 * wide.height - 0.05).abs() < 1e-4, "nothing above it: its top stays");
        for other in [row(0.6, -0.066, -2.5, 0.06), row(0.0, -0.066, -3.5, 0.06), row(0.0, -0.3, -2.5, 0.06)] {
            let mut alone = row(0.0, 0.0, -2.5, 0.10);
            in_room(&mut alone, &mut None, std::iter::once(&other));
            assert_eq!(alone.height, 0.10, "{other:?} is no row beside it");
        }
    }
}
