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

    // Right, top, left, bottom. The boundary at depth z is the line from
    // the eye through that edge of the picture, with 2 mm of room on the picture.
    fn edge(&self, side: usize, eye: V3) -> (V3, f32) {
        let axis = side % 2;
        let sign = if side < 2 { 1. } else { -1. };
        let edge = zones::CAMERA_HALF[axis] * self.picture.unit + 0.002;
        let mut normal = [0.; 3];
        normal[axis] = sign;
        normal[2] = (edge - sign * eye[axis]) / eye[2];
        (normal, edge)
    }

    fn local(&self, pose: &Matrix34) -> Matrix34 {
        space::compose(&self.back, pose)
    }

    fn side_gap(&self, pose: &Matrix34, side: usize, eye: V3) -> f32 {
        if eye[2].abs() < 0.001 {
            return f32::INFINITY;
        }
        let (normal, edge) = self.edge(side, eye);
        let centre = space::position(pose);
        let axes = [space::axis(pose, 0), space::axis(pose, 1)];
        let depth_extent = self.half[0] * axes[0][2].abs() + self.half[1] * axes[1][2].abs();
        if (eye[2] - centre[2]) * eye[2].signum() <= depth_extent {
            return f32::INFINITY;
        }
        let extent = self.half[0] * space::dot(normal, axes[0]).abs() + self.half[1] * space::dot(normal, axes[1]).abs();
        edge + extent - space::dot(normal, centre)
    }

    pub fn clear(&self, pose: &Matrix34) -> bool {
        let local = self.local(pose);
        self.eyes.iter().all(|&eye| (0..4).any(|s| self.side_gap(&local, s, eye) <= 0.))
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
            let mut at = [0., 0., z];
            for side in sides {
                let sign = if side < 2 { 1. } else { -1. };
                let limit = self
                    .eyes
                    .iter()
                    .map(|&eye| {
                        let (normal, edge) = self.edge(side, eye);
                        edge - normal[2] * z + radius * space::length(normal)
                    })
                    .fold(f32::NEG_INFINITY, f32::max);
                at[side % 2] = sign * if protect_flat { limit.max(flat_edge(side)) } else { limit };
            }
            at
        };
        let mut best = None;
        for s in (0..4).filter(|&s| clear(&a, s)) {
            for e in (0..4).filter(|&e| clear(&b, e)) {
                if s == e {
                    return Some(vec![]);
                }
                for around in [(s + 1) % 4, (s + 3) % 4] {
                    let mids = if s % 2 != e % 2 {
                        vec![corner([s, e], (start[2] + end[2]) / 2.)]
                    } else {
                        vec![corner([s, around], start[2]), corner([around, e], end[2])]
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

/// Keep the hand layout rigid. If any part overlaps, move the whole group the
/// shortest distance along a panel axis that clears a common edge in both eyes.
pub(super) fn clear_hand_layout(hand: Plane, picture: &Plane, eyes: [V3; 2], places: &[Placed]) -> Option<Plane> {
    // A tilted panel can put one corner of the hand layout across the
    // eye-parallel plane through the projection centre. Move only far enough
    // in panel depth for every corner to project forward from both eyes.
    let mut hand = hand;
    let mut depth = [f32::NEG_INFINITY, f32::INFINITY];
    for placed in places.iter().filter(|p| on_the_hand(p.zone)) {
        let q = hand.camera_quad(placed);
        let path = PicturePath::new(picture, eyes, &q);
        let pose = path.local(&q.transform);
        let extent = path.half[0] * pose.m[2][0].abs() + path.half[1] * pose.m[2][1].abs();
        for eye in path.eyes {
            if eye[2].abs() < 0.001 {
                return None;
            }
            let limit = eye[2] - pose.m[2][3];
            if eye[2] > 0. {
                depth[1] = depth[1].min(limit - extent - 0.002);
            } else {
                depth[0] = depth[0].max(limit + extent + 0.002);
            }
        }
    }
    if depth[0] > depth[1] {
        return None;
    }
    let displacement = space::scale(space::axis(&picture.frame, 2), 0.0_f32.clamp(depth[0], depth[1]));
    for (row, delta) in hand.frame.m.iter_mut().zip(displacement) {
        row[3] += delta;
    }
    let mut gaps = [0.0_f32; 4];
    let mut clear = true;
    for placed in places.iter().filter(|p| on_the_hand(p.zone)) {
        let quad = hand.camera_quad(placed);
        let path = PicturePath::new(picture, eyes, &quad);
        clear &= path.clear(&quad.transform);
        let pose = path.local(&quad.transform);
        for (side, gap) in gaps.iter_mut().enumerate() {
            for eye in path.eyes {
                *gap = gap.max(path.side_gap(&pose, side, eye));
            }
        }
    }
    if clear {
        return Some(hand);
    }
    let (side, gap) = gaps.into_iter().enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
    if !gap.is_finite() {
        return None;
    }
    let shift = space::scale(space::axis(&picture.frame, side % 2), if side < 2 { gap + 1e-5 } else { -gap - 1e-5 });
    let mut out = hand;
    for (row, delta) in out.frame.m.iter_mut().zip(shift) {
        row[3] += delta;
    }
    Some(out)
}
