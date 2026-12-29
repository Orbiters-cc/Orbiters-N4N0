//! The corners a face has moved, from one picture to the next. A tracked face moves dozens of shapes of thousands of corners, most of them
//! hardly or not at all since the last picture: only what changed is worked out, and only those corners go to the card.
use crate::format::ShapeAt;
use crate::mesh::Morphs;
use crate::rig::Shaped;
use glam::Vec4;
use std::ops::Range;

/// A change of a shape smaller than this waits for more: at a shape's far end, some tenths of a millimetre.
const LEAST: f32 = 1.0 / 400.0;
/// After so many changed pictures it is worked out from nothing, whatever adding and taking away has left of a rounding.
const AGAIN: u32 = 20_000;

/// A shape as it stands, and as it is wanted now.
#[derive(Clone, Copy, Debug)]
struct Shape {
    at: ShapeAt,
    is: f32,
    wanted: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Moved {
    /// Offsets of place and normal for every corner that moves ([`Morphs`]).
    corners: Vec<[Vec4; 2]>,
    /// Sorted by the shape.
    shapes: Vec<Shape>,
    changed: u32,
}

impl Moved {
    pub fn corners(&self) -> &[[Vec4; 2]] {
        &self.corners
    }

    /// Goes to these weights (several of one shape add up). Answers which corners are others than before.
    pub fn go(&mut self, m: &Morphs, shaped: &[Shaped]) -> Range<usize> {
        self.corners.resize(m.slots, [Vec4::ZERO; 2]);
        self.shapes.iter_mut().for_each(|s| s.wanted = 0.0);
        for (at, w) in shaped.iter().filter(|s| s.1.is_finite()) {
            match self.shapes.binary_search_by_key(at, |s| s.at) {
                Ok(i) => self.shapes[i].wanted += w,
                Err(i) if m.of(at).is_some() => self.shapes.insert(i, Shape { at: *at, is: 0.0, wanted: *w }),
                Err(_) => {}
            }
        }
        let mut touched = usize::MAX..0;
        if self.changed >= AGAIN {
            self.changed = 0;
            self.corners.fill([Vec4::ZERO; 2]);
            self.shapes.iter_mut().for_each(|s| s.is = 0.0);
            touched = 0..m.slots;
        }
        let mut any = false;
        for s in &mut self.shapes {
            let by = s.wanted - s.is;
            if by == 0.0 || (by.abs() < LEAST && s.wanted != 0.0) {
                continue;
            }
            s.is = s.wanted;
            any = true;
            for (slot, p, n) in m.of(&s.at).into_iter().flatten() {
                let slot = *slot as usize;
                let c = &mut self.corners[slot];
                c[0] += p.extend(0.0) * by;
                c[1] += n.extend(0.0) * by;
                touched = touched.start.min(slot)..touched.end.max(slot + 1);
            }
        }
        self.changed += u32::from(any);
        if any && self.shapes.iter().all(|s| s.is == 0.0) {
            // Nothing moves it: exactly as it was made.
            self.corners.fill([Vec4::ZERO; 2]);
            self.changed = 0;
            touched = 0..m.slots;
        }
        if touched.is_empty() { 0..0 } else { touched }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::Faces;
    use crate::made_up::{character, Build};
    use crate::mesh::Model;
    use crate::skeleton::Skeleton;

    #[test]
    fn a_face_that_moves_on_ends_where_one_worked_out_at_once_does() {
        let c = character(Build::Short);
        let (s, faces) = (Skeleton::new(&c.skeleton), Faces::find(&c));
        let m = Model::new(&c, &s, &faces, 0.0).unwrap().morphs;
        let all: Vec<_> = faces.used().collect();
        assert!(m.slots > 0 && all.len() > 3);
        let same = |moved: &Moved, shaped: &[Shaped]| {
            let mut whole = vec![];
            m.fill(shaped, &mut whole);
            moved.corners().iter().zip(&whole).all(|(a, b)| (0..2).all(|k| a[k].abs_diff_eq(Vec4::from(b[k]), 1e-4)))
        };
        let mut moved = Moved::default();
        let mut last = vec![];
        for i in 0..400 {
            last = all.iter().enumerate().filter(|(k, _)| (i / 7 + k) % 3 > 0).map(|(k, s)| (*s, ((i * (k + 2)) as f32 * 0.05).sin().abs())).collect();
            // (One of them twice, as a lid that both blinks and follows the eye.)
            last.push((all[0], 0.25));
            moved.go(&m, &last);
        }
        // What waits for more is no farther off than that.
        moved.go(&m, &last.iter().map(|s| (s.0, s.1 + 0.01)).collect::<Vec<_>>());
        moved.go(&m, &last);
        assert!(same(&moved, &last));
        assert_eq!(moved.go(&m, &last), 0..0, "the same again is no work");
        assert_eq!(moved.go(&m, &[]), 0..m.slots);
        assert!(moved.corners().iter().all(|c| *c == [Vec4::ZERO; 2]));
        assert_eq!(moved.go(&m, &[((99, 99), 1.0), (all[0], f32::NAN)]), 0..0, "a shape that is not kept moves nothing");
        let one = moved.go(&m, &[(all[0], 1.0)]);
        assert!(!one.is_empty() && one.len() <= m.slots);
    }
}
