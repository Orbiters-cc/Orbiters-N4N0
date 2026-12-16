//! A diagonal move towards the viewer can expose three rings while the
//! movie covers the tag. Fit the three ray depths from their known distances.
//! This is continuation of one known card only, never discovery.
use super::{Aim, Luma, Matrix34, Mirror, TRACK_MOST_DEG, TRACK_MOST_M, apart, on_picture, quad5};
use crate::space::{add, apply, axis, compose, cross, dot, from_axes, inverse, length, scale, sub, unit};
use quad5::card::{ASPECT, MARKS};

/// Limit the broad search to a small patch even on a large headset image.
/// Return to the original pixels for the final centre.
fn ring(image: &Luma, at: [f32; 2], tall: f32) -> Option<[f32; 2]> {
    let step = (tall / 200.).ceil().max(1.);
    let height = tall / step;
    let radius = (height * 0.53).ceil() as usize;
    let side = radius * 2 + 1;
    let origin = at.map(|a| a.round() - radius as f32 * step);
    let mut patch = Luma::new(side, side);
    for y in 0..side {
        let v = origin[1] + y as f32 * step;
        if !(0.0..image.height as f32).contains(&v) { continue; }
        for x in 0..side {
            let u = origin[0] + x as f32 * step;
            if (0.0..image.width as f32).contains(&u) {
                patch.pixels[y * side + x] = image.at(u as usize, v as usize);
            }
        }
    }
    quad5::refine_ring(&patch, [radius as f32; 2], height, height * 0.45, true, |coarse| {
        let near = std::array::from_fn(|i| origin[i] + step * coarse[i]);
        quad5::refine_ring(image, near, tall, 0.0, true, Some)
    })
}

pub(super) fn recover(image: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aim: &Aim) -> Option<Matrix34> {
    let prior = aim.prior?;
    if aim.prior_width != Some(aim.width) { return None; }
    let local = compose(&inverse(eye), &prior);
    let point = |[u, v]: [f32; 2]| [(u - 0.5) * aim.width, (0.5 - v) * aim.width / ASPECT, 0.];
    let projected = |uv| on_picture(apply(&prior, point(uv)), eye, mirror, whole).map(|p| p.map(|x| x as f32));
    let mut hits = [None; 4];
    for (i, hit) in hits.iter_mut().enumerate() {
        let mark = MARKS[i];
        let at = projected(mark)?;
        let other = projected([mark[0], 1. - mark[1]])?;
        let tall = (at[0] - other[0]).hypot(at[1] - other[1]) / (1. - 2. * MARKS[0][1]);
        if !(64.0..=whole[1] * 1.5).contains(&tall) { continue; }
        let Some([x, y]) = ring(image, at, tall) else { continue };
        let [u, v] = mirror.tangent((x + 0.5) / whole[0], (y + 0.5) / whole[1]);
        *hit = Some([u, -v, -1.]);
    }
    let missing = hits.iter().position(Option::is_none).unwrap_or(3);
    let index = |i: usize| (missing + 1 + i) % 4;
    let rays = [hits[index(0)]?, hits[index(1)]?, hits[index(2)]?];
    let marks = [0, 1, 2].map(|i| point(MARKS[index(i)]));
    let mut depth = marks.map(|p| -apply(&local, p)[2]);
    // Newton's method on the three squared side lengths, starting at
    // the last sighting to select the nearby solution of the triangle.
    for _ in 0..10 {
        let xyz = [0, 1, 2].map(|i| scale(rays[i], depth[i]));
        let mut jac = [[0.; 3]; 3];
        let mut err = [0.; 3];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let edge = sub(xyz[i], xyz[j]);
            let want = sub(marks[i], marks[j]);
            jac[i][i] = dot(edge, rays[i]);
            jac[i][j] = -dot(edge, rays[j]);
            err[i] = (dot(want, want) - dot(edge, edge)) * 0.5;
        }
        if err.iter().all(|e| e.abs() < aim.width.powi(2) * 0.00001) { break; }
        let det = dot(jac[0], cross(jac[1], jac[2]));
        if det.abs() < 1e-10 { return None; }
        for i in 0..3 {
            depth = add(depth, scale(cross(jac[(i + 1) % 3], jac[(i + 2) % 3]), err[i] / det));
        }
        if !depth.iter().all(|d| (0.05..=8.).contains(d)) { return None; }
    }
    let xyz = [0, 1, 2].map(|i| scale(rays[i], depth[i]));
    let dir = |a: usize| {
        let i = if marks[0][a] != marks[1][a] { 0 } else { 2 };
        unit(scale(sub(xyz[i], xyz[1]), marks[i][a] - marks[1][a]))
    };
    let x = dir(0)?;
    let z = unit(cross(x, dir(1)?))?;
    let y = cross(z, x);
    let centre = sub(xyz[1], add(scale(x, marks[1][0]), scale(y, marks[1][1])));
    let pose = from_axes(x, y, z, centre);
    if dot(axis(&pose, 2), centre) >= 0. || (0..3).any(|i| length(sub(apply(&pose, marks[i]), xyz[i])) > aim.width * 0.001) {
        return None;
    }
    let world = compose(eye, &pose);
    let (shift, turn) = apart(&prior, &world);
    (shift < TRACK_MOST_M && turn < TRACK_MOST_DEG).then_some(world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::corners_in_room;
    use quad5::Homography;

    #[test]
    fn a_diagonal_move_under_the_movie_needs_three_agreeing_rings() {
        let eye = Matrix34::IDENTITY;
        let mirror = Mirror { from: [-0.8, -0.45], spans: [1.6, 0.9] };
        let whole = [1600., 900.];
        let width = 0.6;
        let mut prior = Matrix34::IDENTITY;
        prior.m[2][3] = -1.;
        let aim = Aim { key: 42, width, prior_width: Some(width), prior: Some(prior) };
        let mut moved = prior;
        moved.m[0][3] = 0.09;
        moved.m[1][3] = -0.07;
        moved.m[2][3] = -0.96;
        let pix = corners_in_room(&moved, width).map(|p| on_picture(p, &eye, &mirror, whole).unwrap());
        let mut im = Luma::new(1600, 900);
        im.pixels.fill(120);
        let unit = [[0.,0.], [1.,0.], [1.,1.], [0.,1.]];
        quad5::draw_card(&mut im, &Homography::from_points(&unit, &pix).unwrap(), Some(42), None);
        for row in 281..619 { im.pixels[row * 1600 + 500..row * 1600 + 1100].fill(42); }
        let hits = super::super::mirror_cards(&im, whole, &mirror, &eye, &[aim]);
        assert_eq!(hits.len(), 1, "three exposed rings");
        let p = hits[0].1;
        let (delta, turn) = apart(&p, &moved);
        assert!(delta < 0.005 && turn < 2., "delta={delta} turn={turn}");
        assert!(recover(&im, whole, &mirror, &eye, &Aim { prior_width: Some(0.9), ..aim }).is_none());
        for row in 600..720 { im.pixels[row * 1600 + 1100..row * 1600 + 1240].fill(42); }
        assert!(recover(&im, whole, &mirror, &eye, &aim).is_none());
    }
}
