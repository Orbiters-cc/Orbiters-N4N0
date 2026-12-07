//! A panel edge and an eye define a plane in the room. Beyond the same edge
//! for both eyes, a whole quad can fly without covering the picture.

use super::*;

pub(super) struct PicturePath<'a> {
    pub(super) picture: &'a Plane,
    back: Matrix34,
    eyes: [V3; 2],
    half: [f32; 2],
}

impl<'a> PicturePath<'a> {
    pub fn new(picture: &'a Plane, eyes: [V3; 2], quad: &Quad) -> Self {
        let back = space::inverse(&picture.frame);
        Self { picture, back, eyes: eyes.map(|e| space::apply(&back, e)), half: [quad.width / 2., quad.height / 2.] }
    }

    fn local(&self, pose: &Matrix34) -> Matrix34 {
        space::compose(&self.back, pose)
    }

    fn side_gap(&self, local: &Matrix34, side: usize, eye: V3) -> f32 {
        let n = self.boundary(side, eye);
        let extent = self.half[0] * space::dot(n, space::axis(local, 0)).abs() + self.half[1] * space::dot(n, space::axis(local, 1)).abs();
        extent + space::dot(n, space::sub(eye, space::position(local)))
    }

    // Signed unit plane through an eye and a picture edge. Multiplying out the
    // projection denominator keeps an almost edge-on camera well conditioned.
    fn boundary(&self, side: usize, eye: V3) -> V3 {
        let axis = side % 2;
        let sign = if side < 2 { 1. } else { -1. };
        let extent = zones::CAMERA_HALF[axis] * self.picture.unit + 0.002;
        let mut n = [0.; 3];
        n[axis] = sign * eye[2].abs();
        // Keep the orientation of the plane continuous on each face.
        n[2] = (extent - sign * eye[axis]) * if eye[2] < 0. { -1. } else { 1. };
        space::unit(n).unwrap_or([0., 0., 1.])
    }

    fn constraints(&self, pose: &Matrix34, side: usize) -> [(V3, f32); 2] {
        let at = self.local(pose);
        self.eyes.map(|eye| {
            let n = self.boundary(side, eye);
            let extent = self.half[0] * space::dot(n, space::axis(&at, 0)).abs() + self.half[1] * space::dot(n, space::axis(&at, 1)).abs();
            (n, extent + space::dot(n, space::sub(eye, space::position(&at))) + 0.00005)
        })
    }

    pub(super) fn beyond(&self, pose: &Matrix34) -> bool {
        (0..2).all(|eye| (0..4).any(|s| self.constraints(pose, s)[eye].1 <= 0.00004))
    }

    pub fn clear_pose(&self, pose: Matrix34) -> Matrix34 {
        if self.beyond(&pose) {
            return pose;
        }
        let bounds = std::array::from_fn(|s| self.constraints(&pose, s));
        let correction = choices(bounds).map(|(_, delta)| delta).min_by(|a, b| space::length(*a).total_cmp(&space::length(*b)));
        translated(pose, space::rotate(&self.picture.frame, correction.unwrap_or_default()))
    }

    /// Find a common corridor for the two eyes at each end. Adjacent sides
    /// meet at a corner. Opposite sides can go around either end of the picture.
    /// The corners clear a sphere enclosing the rotating quad at either depth.
    pub fn route(&self, from: &Matrix34, to: &Matrix34) -> Option<Vec<V3>> {
        let (a, b) = (self.local(from), self.local(to));
        let (start, end) = (space::position(&a), space::position(&b));
        let flat_edge = |side: usize| {
            let axis = side % 2;
            let gap = if side == 1 { zones::CAMERA_CLUSTER_GAP } else { 0. };
            (zones::CAMERA_HALF[axis] + gap) * self.picture.unit + self.half[axis]
        };
        let flat_distance = |point: V3, side| point[side % 2] * if side < 2 { 1. } else { -1. };
        let flat_clear = |point| (0..4).any(|s| flat_distance(point, s) >= flat_edge(s) - 1e-5);
        let protect_flat = flat_clear(start) && flat_clear(end);
        let clear = |p: &Matrix34, s| {
            self.eyes.iter().all(|&eye| self.side_gap(p, s, eye) <= 0.) && (!protect_flat || flat_distance(space::position(p), s) >= flat_edge(s) - 1e-5)
        };
        let radius = self.half[0].hypot(self.half[1]);
        let corner = |sides: [usize; 2], z: f32| {
            // The intersection is a wedge in 3D, not a corner on a fixed
            // panel-parallel slice. Choose the closer feasible point in that
            // wedge, particularly when looking along the panel.
            let mut near = space::scale(space::add(start, end), 0.5);
            near[2] = z;
            let constrain = |candidate: &mut V3| {
                let mut worst = 0.0_f32;
                for side in sides {
                    for eye in self.eyes {
                        let n = self.boundary(side, eye);
                        let gap = radius + 0.002 - space::dot(n, space::sub(*candidate, eye));
                        worst = worst.max(gap);
                        if gap > 0.0 {
                            *candidate = space::add(*candidate, space::scale(n, gap));
                        }
                    }
                    if protect_flat {
                        let gap = flat_edge(side) - flat_distance(*candidate, side);
                        worst = worst.max(gap);
                        if gap > 0. {
                            candidate[side % 2] += if side < 2 { gap } else { -gap };
                        }
                    }
                }
                worst
            };
            for _ in 0..12 {
                if constrain(&mut near) < 0.00005 {
                    return Some(near);
                }
            }
            None
        };
        let mut best = None;
        for s in (0..4).filter(|&s| clear(&a, s)) {
            for e in (0..4).filter(|&e| clear(&b, e)) {
                if s == e {
                    return Some(vec![]);
                }
                for around in [(s + 1) % 4, (s + 3) % 4] {
                    let mids = if s % 2 != e % 2 {
                        let Some(mid) = corner([s, e], (start[2] + end[2]) / 2.) else { continue };
                        vec![mid]
                    } else {
                        let (Some(first), Some(last)) = (corner([s, around], start[2]), corner([around, e], end[2])) else { continue };
                        vec![first, last]
                    };
                    let mut length = 0.;
                    let mut last = start;
                    for p in mids.iter().chain([&end]) {
                        length += space::length(space::sub(*p, last));
                        last = *p;
                    }
                    if best.as_ref().is_none_or(|(d, _)| length < *d) {
                        best = Some((length, mids));
                    }
                }
            }
        }
        best.map(|(_, points)| points.into_iter().map(|p| space::apply(&self.picture.frame, p)).collect())
    }
}

fn translated(mut frame: Matrix34, shift: V3) -> Matrix34 {
    for (row, delta) in frame.m.iter_mut().zip(shift) {
        row[3] += delta;
    }
    frame
}

// Closest translation satisfying two half spaces. The optimum touches zero,
// one or both planes. No travel along a nearly parallel camera axis.
fn shortest([(a, x), (b, y)]: [(V3, f32); 2]) -> Option<V3> {
    let c = space::dot(a, b).clamp(-1., 1.);
    let da = x.max(0.);
    if c * da >= y {
        return Some(space::scale(a, da));
    }
    let db = y.max(0.);
    if c * db >= x {
        return Some(space::scale(b, db));
    }
    let cross = space::cross(a, b);
    let den = space::dot(cross, cross);
    if den < 1e-10 {
        return None;
    }
    Some(space::scale(space::add(space::scale(space::cross(b, cross), x), space::scale(space::cross(cross, a), y)), 1. / den))
}

// Each eye may clear a different edge, especially when looking along the panel.
fn choices(bounds: [[(V3, f32); 2]; 4]) -> impl Iterator<Item = (usize, V3)> {
    (0..16).filter_map(move |pair| Some((pair, shortest([bounds[pair / 4][0], bounds[pair % 4][1]])?)))
}

fn clear_mount(hand: Plane, picture: &Plane, eyes: [V3; 2], places: &[Placed], side: Option<usize>, reserve: f32) -> (Plane, Option<usize>, f32) {
    let mut limits = [[([0.; 3], f32::NEG_INFINITY); 2]; 4];
    let mut clear = true;
    for placed in places.iter().filter(|p| on_the_hand(p.zone)) {
        let mut q = hand.camera_quad(placed);
        q.width += 2. * reserve;
        q.height += 2. * reserve;
        let path = PicturePath::new(picture, eyes, &q);
        clear &= path.beyond(&q.transform);
        for (s, pair) in limits.iter_mut().enumerate() {
            for (bound, (n, d)) in pair.iter_mut().zip(path.constraints(&q.transform, s)) {
                *bound = (n, bound.1.max(d));
            }
        }
    }
    if clear {
        return (hand, side, 0.);
    }
    let choice = choices(limits)
        .map(|(s, d)| {
            // Stay beside the same edge through the small motions of a held camera.
            let cost = space::length(d) + if side.is_some_and(|old| old != s) { 0.015 } else { 0. };
            (s, d, cost)
        })
        .min_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((s, d, _)) = choice {
        (Plane { frame: translated(hand.frame, space::rotate(&picture.frame, d)), ..hand }, Some(s), space::length(d))
    } else {
        (hand, None, f32::INFINITY)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Mount {
    pub(super) dock: usize,
    edge: Option<usize>,
}

// Lay the nearest edge of the controls alongside the wrist. Keep the whole
// group upright and the original spacing on each of the four attachments.
pub(super) fn wrist_dock(hand: Plane, places: &[Placed], dock: usize) -> Plane {
    if dock == 0 {
        return hand;
    }
    let rect = places.iter().filter(|p| p.zone.in_camera_cluster()).fold(egui::Rect::NOTHING, |r, p| r.union(p.rect));
    if !rect.is_positive() {
        return hand;
    }
    let u = hand.unit;
    let foot = space::apply(&hand.frame, [0., -zones::CAMERA_CLUSTER_FOOT * u, 0.]);
    let wrist = space::sub(foot, [0., CAMERA_OVER_HAND_M, 0.]);
    // Coordinates of the edge to anchor (top, left, right), in the layout.
    let (x, y, dx, dy) = match dock {
        1 => (rect.center().x, rect.top(), 0., -0.035),
        2 => (rect.left(), rect.center().y, 0.035, 0.),
        _ => (rect.right(), rect.center().y, -0.035, 0.),
    };
    let edge = space::apply(&hand.frame, [x * u, -y * u, 0.]);
    let anchor = space::add(wrist, space::rotate(&hand.frame, [dx, dy, 0.]));
    Plane { frame: translated(hand.frame, space::sub(anchor, edge)), ..hand }
}

pub(super) fn hand_mount(hand: Plane, picture: &Plane, eyes: [V3; 2], places: &[Placed], memory: &mut Option<Mount>) -> Plane {
    let old = memory.unwrap_or_default();
    let mut best = (hand, Mount::default(), f32::INFINITY);
    for dock in 0..4 {
        let base = wrist_dock(hand, places, dock);
        let same = dock == old.dock;
        let edge = if same { old.edge } else { None };
        // Returning above the hand must clear the picture through a small
        // wrist motion in either direction. A change of dock gets a flight.
        let reserve = if dock == 0 && !same { 0.015 } else { 0. };
        let (plane, edge, correction) = clear_mount(base, picture, eyes, places, edge, reserve);
        let preference = if dock == 0 { 0. } else { 0.035 };
        let cost = correction + preference + if same { 0. } else { 0.025 };
        if cost < best.2 {
            best = (plane, Mount { dock, edge }, cost);
        }
        if dock == 0 && correction == 0. {
            break;
        }
    }
    *memory = Some(best.1);
    best.0
}

#[cfg(test)]
pub(super) fn clear_hand_layout(hand: Plane, picture: &Plane, eyes: [V3; 2], places: &[Placed]) -> Option<Plane> {
    Some(hand_mount(hand, picture, eyes, places, &mut None))
}
