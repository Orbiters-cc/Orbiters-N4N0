//! Where the avatar's player screen is, from its card seen on one eye's picture ([`super::quad5`]): the card is a flat
//! 16:9 rectangle of a known width (contracts `WIDTHS`), so its four corners on the picture give its place and turn in
//! front of that eye. The overlay's video goes exactly over it.
//!
//! Tangents are the eye's own (right, down, as `camera_track::Mirror` gives them). The homography from the card's plane
//! (meters) to the tangents, `[r1 r2 t]` up to a scale, is taken apart as a pinhole camera's with an identity matrix.

use super::quad5::{card, Homography};
use orbiters_openvr::Matrix34;

/// The card's place in the eye's space (OpenVR's: x right, y up, -z ahead): its centre, x along its width, y up its
/// height, z out of its face towards the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPose {
    pub local: Matrix34,
    /// How far the corners land from where the solved pose puts them, in tangent units (radians, near the middle).
    pub residual: f32,
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The card's pose from its corners' tangents (top-left, top-right, bottom-right, bottom-left), `width` meters wide.
/// `None` when the corners make no rigid rectangle in front of the eye (too skewed, behind, or farther than 8 m).
pub fn pose(tangents: [[f32; 2]; 4], width: f32) -> Option<CardPose> {
    let (w, h) = (f64::from(width), f64::from(width / card::ASPECT));
    // Card plane: X right, Y down, from its centre.
    let plane = [[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]];
    let seen = tangents.map(|t| [f64::from(t[0]), f64::from(t[1])]);
    let hom = Homography::from_points(&plane, &seen)?;
    let m = hom.0;
    let (h1, h2, h3) = ([m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]);
    let scale = 2.0 / (norm(h1) + norm(h2));
    if !scale.is_finite() {
        return None;
    }
    // In front: the centre's depth (forward, the third of right-down-forward) is positive.
    let sign = if h3[2] * scale > 0.0 { scale } else { -scale };
    let mut r1 = h1.map(|x| x * sign);
    let r2 = h2.map(|x| x * sign);
    let t = h3.map(|x| x * sign);
    // Orthonormal axes, closest to what was seen.
    let n1 = norm(r1);
    r1 = r1.map(|x| x / n1);
    let d: f64 = (0..3).map(|i| r1[i] * r2[i]).sum();
    let mut r2 = std::array::from_fn::<f64, 3, _>(|i| r2[i] - d * r1[i]);
    let n2 = norm(r2);
    r2 = r2.map(|x| x / n2);
    let r3 = cross(r1, r2);
    if !(0.05..=8.0).contains(&t[2]) || !n2.is_finite() {
        return None;
    }
    // How well the rigid rectangle lands on the corners.
    let mut residual = 0.0f64;
    for (p, s) in plane.iter().zip(seen) {
        let c: [f64; 3] = std::array::from_fn(|i| r1[i] * p[0] + r2[i] * p[1] + t[i]);
        if c[2] <= 0.01 {
            return None;
        }
        residual = residual.max(((c[0] / c[2] - s[0]).powi(2) + (c[1] / c[2] - s[1]).powi(2)).sqrt());
    }
    // Right-down-forward to OpenVR's right-up-back: y and z change sign. The card's up is minus its down.
    let flip = |v: [f64; 3]| [v[0] as f32, -v[1] as f32, -v[2] as f32];
    let (x, down, toward, at) = (flip(r1), flip(r2), flip(r3), flip(t));
    let up = down.map(|v| -v);
    // r1 x r2 points into the card, away from the eye: its face is the other way.
    let face = toward.map(|v| -v);
    let local = Matrix34 { m: std::array::from_fn(|i| [x[i], up[i], face[i], at[i]]) };
    Some(CardPose { local, residual: residual as f32 })
}

/// `a` then `b`: `b` placed in `a`'s space (an eye's pose in the world, then a pose in front of the eye).
pub fn then(a: &Matrix34, b: &Matrix34) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a.m[i][k] * b.m[k][j]).sum::<f32>() + if j == 3 { a.m[i][3] } else { 0.0 })) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The corners' tangents of a card `width` wide at `local` (OpenVR eye space).
    fn seen(local: &Matrix34, width: f32) -> [[f32; 2]; 4] {
        let h = width / card::ASPECT;
        [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]].map(|[x, y]| {
            let v: [f32; 3] = std::array::from_fn(|i| local.m[i][0] * x + local.m[i][1] * y + local.m[i][3]);
            [v[0] / -v[2], -v[1] / -v[2]]
        })
    }

    fn turned(yaw: f32, pitch: f32, at: [f32; 3]) -> Matrix34 {
        let (cy, sy, cp, sp) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
        // Yaw about y, then pitch about x; the card faces +z (towards an eye at the origin looking down -z).
        let r = [[cy, sy * sp, sy * cp], [0.0, cp, -sp], [-sy, cy * sp, cy * cp]];
        Matrix34 { m: std::array::from_fn(|i| [r[i][0], r[i][1], r[i][2], at[i]]) }
    }

    #[test]
    fn a_card_held_in_front_is_placed_where_it_is() {
        for (yaw, pitch, at) in [(0.0, 0.0, [0.0, 0.0, -0.7]), (0.5, -0.3, [0.15, -0.2, -0.55]), (-0.7, 0.4, [-0.3, 0.1, -1.4])] {
            let truth = turned(yaw, pitch, at);
            let got = pose(seen(&truth, 0.6), 0.6).expect("a pose");
            for i in 0..3 {
                for j in 0..4 {
                    assert!((got.local.m[i][j] - truth.m[i][j]).abs() < 1e-3, "yaw {yaw} pitch {pitch}: {:?} against {:?}", got.local.m, truth.m);
                }
            }
            assert!(got.residual < 1e-4);
        }
    }

    #[test]
    fn a_skewed_outline_or_one_behind_the_eye_places_nothing() {
        let truth = turned(0.0, 0.0, [0.0, 0.0, -0.7]);
        let mut corners = seen(&truth, 0.6);
        corners[2][0] += 0.25;
        assert!(pose(corners, 0.6).is_none_or(|p| p.residual > 0.01));
        assert!(pose(seen(&turned(0.0, 0.0, [0.0, 0.0, -20.0]), 0.6), 0.6).is_none(), "farther than 8 m");
    }

    #[test]
    fn a_pose_in_front_of_an_eye_goes_into_the_world() {
        let eye = turned(1.0, 0.0, [1.0, 1.6, 2.0]);
        let card = turned(0.0, 0.0, [0.0, 0.0, -1.0]);
        let world = then(&eye, &card);
        // One meter ahead of the eye, which faces -z turned by its yaw.
        let ahead = [eye.m[0][3] - eye.m[0][2], eye.m[1][3] - eye.m[1][2], eye.m[2][3] - eye.m[2][2]];
        for i in 0..3 {
            assert!((world.m[i][3] - ahead[i]).abs() < 1e-5);
        }
    }
}
