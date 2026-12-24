//! Which part of the eye each look reads. The whole part both eyes see is made two to three times smaller for the detector, where
//! small print is found in pieces, another piece each look, that never agree. So once a view has been read whole, and while the head
//! stays where it is, looks read a part of it at its own scale: where a line is still unread, else what has not been looked at closely
//! yet. Such a look takes no longer than a whole one. Until batch 1235 the close part was always straight ahead, and came on top of
//! the whole one every other look.

use crate::geometry::{self, axis, dot, norm, origin, sub, EyeView, V3};
use crate::ocr::TextBox;

/// A part of the eye read at its own scale, pixels a side (the detector's own input).
pub const SIDE: u32 = 960;
/// A view narrower than this is read closely enough whole.
const FROM: u32 = 1500;
/// A line looked at closely this often in one view is left.
const TRIES: u8 = 3;
/// The head within this of where it was: the same view.
const SAME_TURN_DEG: f32 = 4.0;
const SAME_STEP_M: f32 = 0.1;
/// In one view the whole is read again at least every so many looks (a sign may have changed, a person come before it).
const WHOLE_EVERY: u8 = 3;

/// A line found and not followed yet: which way it lies, and its size in the left eye.
#[derive(Clone, Debug)]
struct Spot {
    ray: V3,
    size: [f32; 2],
    tries: u8,
}

/// What a look reads: `area` (whole-eye pixels), and `zoom` within it at its own scale too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub area: [u32; 4],
    pub zoom: Option<[u32; 4]>,
}

#[derive(Default)]
pub struct Tiles {
    /// Where the left eye was when this view was first read.
    view: Option<EyeView>,
    /// Looks at this view.
    looks: u32,
    since_whole: u8,
    /// The next whole look has a closer part with it.
    due: bool,
    explored: u32,
    spots: Vec<Spot>,
}

impl Tiles {
    fn same(&self, view: &EyeView) -> bool {
        self.view.is_some_and(|v| {
            v.size == view.size && norm(sub(origin(&v.eye), origin(&view.eye))) < SAME_STEP_M
                && dot(axis(&v.eye, 2), axis(&view.eye, 2)) > SAME_TURN_DEG.to_radians().cos()
        })
    }

    /// Whether lines of this view wait for a closer look.
    pub fn waiting(&self) -> bool {
        self.spots.iter().any(|s| s.tries < TRIES)
    }

    /// The next look's part of `whole` (the ordinary part of the left eye). `need_whole`: the look has something to check in it.
    pub fn next(&mut self, view: &EyeView, whole: [u32; 4], gaze: V3, need_whole: bool) -> Part {
        if !self.same(view) {
            *self = Self { view: Some(*view), due: self.due, ..Self::default() };
        }
        let n = self.looks;
        self.looks += 1;
        if whole[2].min(whole[3]) < SIDE || whole[2] <= FROM || need_whole {
            self.since_whole = 0;
            return Part { area: whole, zoom: None };
        }
        // A new view is read whole, and once more with its closest look: large lines are followed after two looks.
        if n < 2 {
            self.since_whole = 0;
            // (A head on the move has a new view at every look: every other one has the closer part, as ever.)
            let zoom = (n == 1 || self.due).then(|| self.close(view, whole, gaze)).flatten();
            self.due = zoom.is_none();
            return Part { area: whole, zoom };
        }
        self.since_whole += 1;
        if self.since_whole < WHOLE_EVERY {
            if let Some(area) = self.close(view, whole, gaze) {
                return Part { area, zoom: None };
            }
        }
        self.since_whole = 0;
        Part { area: whole, zoom: None }
    }

    /// The part to read closely next: the one with the most unread lines, nearest to where the head looks; else the next one never
    /// looked at closely in this view. `None`: nothing is left to look at closely.
    fn close(&mut self, view: &EyeView, whole: [u32; 4], gaze: V3) -> Option<[u32; 4]> {
        let eye = origin(&view.eye);
        let at = |ray: V3| view.project(geometry::add(eye, geometry::scale(ray, 10.0)));
        let ahead = at(gaze).unwrap_or([view.size[0] * 0.5, view.size[1] * 0.5]);
        let place = |c: [f32; 2]| -> [u32; 4] {
            let [x, y] = [0, 1].map(|i| (c[i] - SIDE as f32 * 0.5).clamp(whole[i] as f32, (whole[i] + whole[i + 2] - SIDE) as f32) as u32);
            [x, y, SIDE, SIDE]
        };
        let spots: Vec<_> = self.spots.iter().enumerate().filter(|(_, s)| s.tries < TRIES).filter_map(|(i, s)| at(s.ray).map(|p| (i, p, s))).collect();
        let inside = |t: [u32; 4], p: [f32; 2], s: &Spot| (0..2).all(|i| p[i] - 0.5 * s.size[i] >= t[i] as f32 && p[i] + 0.5 * s.size[i] <= (t[i] + t[i + 2]) as f32);
        let worth = |t: [u32; 4]| -> f32 {
            spots.iter().filter(|(_, p, s)| inside(t, *p, s)).map(|(_, p, s)| {
                let off = (p[0] - ahead[0]).hypot(p[1] - ahead[1]) / SIDE as f32;
                1.0 / ((1.0 + f32::from(s.tries)) * (1.0 + off * off))
            }).sum()
        };
        if let Some((tile, _)) = spots.iter().map(|(_, p, _)| place(*p)).map(|t| (t, worth(t))).filter(|t| t.1 > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)) {
            let taken: Vec<usize> = spots.iter().filter(|(_, p, s)| inside(tile, *p, s)).map(|(i, ..)| *i).collect();
            for i in taken { self.spots[i].tries += 1; }
            return Some(tile);
        }
        // Straight ahead first, then round it.
        let step = [0, 1].map(|i| (whole[i + 2] - SIDE) as f32 * 0.5);
        let mut parts = vec![place(ahead)];
        let mut others: Vec<[f32; 2]> = (0..9).map(|k| [0, 1].map(|i| whole[i] as f32 + SIDE as f32 * 0.5 + step[i] * if i == 0 { (k % 3) as f32 } else { (k / 3) as f32 })).collect();
        others.sort_by(|a, b| (a[0] - ahead[0]).hypot(a[1] - ahead[1]).total_cmp(&(b[0] - ahead[0]).hypot(b[1] - ahead[1])));
        // (The nearest of the nine is the one straight ahead, or nearly.)
        parts.extend(others.into_iter().skip(1).map(place));
        let next = parts.get(self.explored as usize).copied();
        self.explored += 1;
        next
    }

    /// What a look that read `area` leaves unread there.
    pub fn read(&mut self, view: &EyeView, area: [u32; 4], unread: &[TextBox]) {
        if !self.same(view) { return; }
        let eye = origin(&view.eye);
        let mut old = std::mem::take(&mut self.spots);
        for b in unread {
            let r = b.bounds();
            let ray = view.ray(b.centre()).1;
            let size = [r[2] - r[0], r[3] - r[1]];
            // (A piece of a line and the whole of it are one.)
            let near = |s: &Spot| view.project(geometry::add(eye, geometry::scale(s.ray, 10.0))).is_some_and(|p| {
                let c = b.centre();
                (p[1] - c[1]).abs() < 0.6 * size[1].max(s.size[1]) && (p[0] - c[0]).abs() < 0.5 * size[0].max(s.size[0])
            });
            let tries = old.iter().filter(|s| near(s)).map(|s| s.tries).max().unwrap_or(0);
            let size = old.iter().filter(|s| near(s)).fold(size, |a, s| [a[0].max(s.size[0]), a[1].max(s.size[1])]);
            old.retain(|s| !near(s));
            self.spots.push(Spot { ray, size, tries });
        }
        // What was not in the part read is as unread as it was.
        self.spots.extend(old.into_iter().filter(|s| {
            view.project(geometry::add(eye, geometry::scale(s.ray, 10.0))).is_some_and(|p| (0..2).any(|i| p[i] < area[i] as f32 || p[i] > (area[i] + area[i + 2]) as f32))
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Mirror, IDENTITY};

    const WHOLE: [u32; 4] = [700, 500, 2200, 2400];
    const AHEAD: V3 = [0.0, 0.0, -1.0];

    fn view() -> EyeView {
        EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]), size: [3400.0; 2] }
    }

    fn line(x: f32, y: f32) -> TextBox {
        TextBox { corners: [[x - 90.0, y - 9.0], [x + 90.0, y - 9.0], [x + 90.0, y + 9.0], [x - 90.0, y + 9.0]], score: 1.0, vertical: false }
    }

    fn holds(a: [u32; 4], p: [f32; 2]) -> bool {
        (0..2).all(|i| p[i] >= a[i] as f32 && p[i] <= (a[i] + a[i + 2]) as f32)
    }

    #[test]
    fn unread_lines_are_looked_at_closely_wherever_they_are_then_left() {
        let (v, mut t) = (view(), Tiles::default());
        assert_eq!(t.next(&v, WHOLE, AHEAD, false), Part { area: WHOLE, zoom: None }, "the first look is the quick one");
        let far = [2700.0, 2600.0];
        t.read(&v, WHOLE, &[line(far[0], far[1])]);
        let mut close = 0;
        for n in 0..12 {
            let p = t.next(&v, WHOLE, AHEAD, false);
            let part = p.zoom.unwrap_or(p.area);
            assert!(p.area == WHOLE || p.zoom.is_none(), "one pass in a closer look: {p:?}");
            if part != WHOLE && holds(part, far) { close += 1; }
            if n < 1 { assert!(close == 1, "the unread line comes before what is straight ahead"); }
            t.read(&v, p.area, &if holds(p.area, far) { vec![line(far[0], far[1])] } else { vec![] });
        }
        assert!(!t.waiting());
        assert!((TRIES as usize..=TRIES as usize + 3).contains(&close), "{close}");
    }

    #[test]
    fn a_view_with_nothing_unread_is_gone_over_once_and_then_read_whole() {
        let (v, mut t) = (view(), Tiles::default());
        let parts: Vec<_> = (0..40).map(|_| { let p = t.next(&v, WHOLE, AHEAD, false); t.read(&v, p.area, &[]); p }).collect();
        for corner in [[720.0, 520.0], [2880.0, 520.0], [720.0, 2880.0], [2880.0, 2880.0], [1800.0, 1700.0]] {
            assert!(parts.iter().any(|p| { let a = p.zoom.unwrap_or(p.area); a != WHOLE && holds(a, corner) }), "{corner:?}");
        }
        assert!(parts[25..].iter().all(|p| *p == Part { area: WHOLE, zoom: None }), "then the scene can rest");
    }

    #[test]
    fn a_turning_head_gets_a_closer_part_every_other_look_and_checks_read_the_whole() {
        let (v, mut t) = (view(), Tiles::default());
        let mut zooms = 0;
        for n in 0..10 {
            let a = (n as f32 * 10.0).to_radians();
            let turned = EyeView { eye: [[a.cos(), 0.0, a.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-a.sin(), 0.0, a.cos(), 0.0]], ..v };
            let p = t.next(&turned, WHOLE, [-a.sin(), 0.0, -a.cos()], false);
            assert_eq!(p.area, WHOLE);
            zooms += u32::from(p.zoom.is_some());
        }
        assert_eq!(zooms, 5);
        for _ in 0..4 { assert_eq!(t.next(&v, WHOLE, AHEAD, true), Part { area: WHOLE, zoom: None }); }
    }
}
