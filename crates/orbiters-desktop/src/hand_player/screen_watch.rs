//! Find the player in VRChat's own window. The compositor mirror includes overlays,
//! so it can identify a card by tag or recover lateral slip from two exposed rings.
//! No image leaves this worker.

mod exposed_rings;

use super::quad5::{self, Homography, Luma};
use super::screen_pose;
use crate::eye_mirror::Mirror;
use orbiters_openvr::Matrix34;
use std::time::Instant;

/// The key of the card that says the world shares no video picture (a broadcast's key is its 8-bit tag).
pub const NO_WORLD_VIDEO: u16 = 0x100;
pub const LOCAL_VIDEO: u16 = 0x101;

fn card_key(card: &quad5::Found) -> u16 {
    if card.no_world_video { NO_WORLD_VIDEO } else if card.local { LOCAL_VIDEO } else { u16::from(card.id) }
}

/// A card to look for: its key (a broadcast's tag, or [`NO_WORLD_VIDEO`]), its screen's width in meters, and where it was
/// last placed in the room, if it was (it is then followed by its corner marks when its tag does not show).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub key: u16,
    pub width: f32,
    pub prior: Option<Matrix34>,
    /// Actual last placed width, kept through the independent material and
    /// size animation updates. None until the first placement.
    pub prior_width: Option<f32>,
}

/// A sighting: the screen's centre and turn in the room, when the picture was read; whether the head held still while it
/// was drawn (a moving one places it by as much as it turned meanwhile); the hands as they were then, each with whether
/// it held still.
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    pub width: f32,
    pub world: Matrix34,
    pub at: Instant,
    pub steady: bool,
    pub confirmed: bool,
    pub mirror: bool,
    pub room: Option<[f32; 3]>,
    /// The light its card says it stands in (the game's window only: the eye shows our picture over it).
    pub light: super::world_light::Seen,
    pub hands: [Option<(Matrix34, bool)>; 2],
    /// How far it can be off for what moved while it was drawn: in the left hand's space, the right's, and the room's.
    pub doubts: [Doubt; 3],
}

/// How far a sighting can be off for what moved while it was drawn: meters and degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Doubt {
    pub m: f32,
    pub deg: f32,
}

/// The eye and the hands at one moment.
#[derive(Clone, Copy, Debug)]
struct Then {
    eye: Matrix34,
    hands: [Option<Matrix34>; 2],
}

/// How far the screen seen at `world`, had it been drawn at `then`, would be elsewhere had it been drawn at one of `others` (the earliest and the latest it
/// can have been): in each hand's space, and in the room's. Farther away, the eye reads its depth and its turn less well.
fn doubts(world: &Matrix34, then: &Then, others: &[Then; 2]) -> [Doubt; 3] {
    use crate::space::{compose, inverse, length, position};
    let before_eye = compose(&inverse(&then.eye), world);
    let past = (length(position(&before_eye)) - 0.7).max(0.0);
    let mut out = [Doubt { m: past * 0.004, deg: past * 0.6 }; 3];
    for other in others {
        let there = compose(&other.eye, &before_eye);
        for (k, d) in out.iter_mut().enumerate() {
            let (a, b) = match k {
                2 => (*world, there),
                h => match (then.hands[h], other.hands[h]) {
                    (Some(a), Some(b)) => (compose(&inverse(&a), world), compose(&inverse(&b), &there)),
                    // Not tracked all along: it says nothing in this hand.
                    _ => { d.m = d.m.max(1.0); continue; }
                },
            };
            let (m, deg) = apart(&a, &b);
            d.m = d.m.max(m);
            d.deg = d.deg.max(deg);
        }
    }
    out
}

/// How far a sighting may stray from a rigid rectangle and still place the video (tangent units: about 0.6° at the eye).
pub const MOST_RESIDUAL: f32 = 0.01;
/// A card followed by its corners is taken only this near where it was (a hand's move between two reads, and more).
pub const TRACK_MOST_M: f32 = 0.35;
pub const TRACK_MOST_DEG: f32 = 35.0;

/// The card's corners (top-left, top-right, bottom-right, bottom-left) in the room, `width` wide, placed at `pose`.
fn corners_in_room(pose: &Matrix34, width: f32) -> [[f32; 3]; 4] {
    let h = width / quad5::card::ASPECT;
    [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]]
        .map(|[x, y]| std::array::from_fn(|i| pose.m[i][0] * x + pose.m[i][1] * y + pose.m[i][3]))
}

/// Where a point of the room lands on the picture (pixels), the eye at `eye`; `None` behind it.
fn on_picture(p: [f32; 3], eye: &Matrix34, mirror: &Mirror, whole: [f32; 2]) -> Option<[f64; 2]> {
    let d: [f32; 3] = std::array::from_fn(|i| p[i] - eye.m[i][3]);
    // Into the eye's axes (the transpose of its turn).
    let local: [f32; 3] = std::array::from_fn(|j| (0..3).map(|i| eye.m[i][j] * d[i]).sum());
    if local[2] > -0.02 {
        return None;
    }
    let t = [local[0] / -local[2], -local[1] / -local[2]];
    Some([f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * whole[0]), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * whole[1])])
}

/// How far apart two poses are: meters between their centres, degrees between their turns.
pub fn apart(a: &Matrix34, b: &Matrix34) -> (f32, f32) {
    let d = ((0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>()).sqrt();
    let trace: f32 = (0..3).map(|j| (0..3).map(|i| a.m[i][j] * b.m[i][j]).sum::<f32>()).sum();
    (d, ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees())
}

/// The card with tag `tag` on a picture `whole` pixels big covering `mirror` of the eye, which was at `eye` (the room's
/// space) when it was drawn; `width` meters wide. Its pose in the room, if it is there and reads as a rigid card.
pub fn look(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, tag: u8, width: f32) -> Option<(Matrix34, f32)> {
    look_all(picture, whole, mirror, eye, &[Aim { key: u16::from(tag), width, prior_width: None, prior: None }]).into_iter().next().map(|(_, world, residual, ..)| (world, residual))
}

/// [`look`] for several cards at once: each of `aims` found, with its pose and residual; a card whose tag does not show
/// is followed by its corners from its prior place.
pub fn look_all(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim]) -> Vec<(u16, Matrix34, f32, f32, bool)> {
    solve_cards(picture, whole, mirror, eye, aims, true)
}

fn solve_cards(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim], track: bool) -> Vec<(u16, Matrix34, f32, f32, bool)> {
    let cards = detect(picture, whole, mirror, eye, aims, track);
    place_cards(picture, whole, mirror, eye, aims, track, cards)
}

fn detect(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim], guided: bool) -> Vec<quad5::Found> {
    let predicted = |aim: &Aim| {
        if aim.prior_width != Some(aim.width) { return None; }
        let corners = corners_in_room(&aim.prior?, aim.width).into_iter()
            .map(|p| on_picture(p, eye, mirror, whole)).collect::<Option<Vec<_>>>()?;
        let prior = Homography::from_points(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]], &corners)?;
        quad5::near_prior(picture, &prior).filter(|f| card_key(f) == aim.key)
    };
    if guided {
        if let [aim] = aims {
            if let Some(card) = predicted(aim) { return vec![card]; }
        }
    }
    quad5::find_near_or_far(picture, if whole[0] >= 2400. { 8 } else { 4 }, 4)
}

fn place_cards(picture: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim], track: bool,
               cards: Vec<quad5::Found>) -> Vec<(u16, Matrix34, f32, f32, bool)> {
    let mut seen: Vec<(u16, Matrix34, f32, f32, bool)> = Vec::new();
    let place = |found: &quad5::Found, width: f32| {
        let tangents = found.corners().map(|[x, y]| mirror.tangent(x / whole[0], y / whole[1]));
        screen_pose::pose(tangents, width).filter(|p| p.residual <= MOST_RESIDUAL).map(|pose| (screen_pose::then(eye, &pose.local), pose.residual))
    };
    for found in cards {
        let key = card_key(&found);
        let Some(aim) = aims.iter().find(|a| a.key == key) else { continue };
        if seen.iter().any(|(k, ..)| *k == key) {
            continue;
        }
        // A perfect projection cannot distinguish a larger, further card.
        // Solve at the width on the image, never at the requested next width.
        let optical = found.size.map(|i| orbiters_contracts::n4n0::player::WIDTHS[i as usize]);
        let mut width = optical.unwrap_or(aim.width);
        if let Some((prior, old)) = aim.prior.zip(aim.prior_width) {
            // Header, service and animated geometry are asynchronous. During
            // a resize only, choose the scale consistent with the placed plane.
            // A plain translation must remain free to change the depth.
            if old != aim.width || old != width {
                let distance = |w| place(&found, w).map_or(f32::INFINITY, |(p, _)| apart(&prior, &p).0);
                for candidate in [old, aim.width] {
                    if distance(candidate) < distance(width) { width = candidate; }
                }
            }
        }
        if let Some((world, residual)) = place(&found, width) {
            // With five separate discs, Quad5's final fit uses no tag corners.
            // Compare against a second solve from the code alone. This can
            // confirm a relocation without waiting for another video frame.
            let confirmed = found.marks_found() == 5 && found.rms_px < 1.0 && found.tag_corners.is_some_and(|corners| {
                let t = corners.map(|[x,y]| mirror.tangent(x / whole[0], y / whole[1]));
                screen_pose::pose(t, width).is_some_and(|tag| {
                    let (d, angle) = apart(&world, &screen_pose::then(eye, &tag.local));
                    tag.residual <= MOST_RESIDUAL && d <= 0.008 && angle <= 1.25
                })
            });
            seen.push((key, world, residual, width, confirmed));
        }
    }
    if !track { return seen; }
    for aim in aims {
        if aim.prior_width.is_some_and(|w| w != aim.width) { continue; }
        let Some(prior) = aim.prior.filter(|_| !seen.iter().any(|(k, ..)| *k == aim.key)) else { continue };
        let Some(corners) = corners_in_room(&prior, aim.width).into_iter().map(|p| on_picture(p, eye, mirror, whole)).collect::<Option<Vec<_>>>() else { continue };
        let Some(card) = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners) else { continue };
        // Reach: a fifth of the card's height on the picture, at least 12 pixels.
        let tall = ((corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]) as f32).max(1.0);
        let Some(found) = quad5::track(picture, &card, (aim.key & 0xFF) as u8, (tall * 0.2).max(12.0)) else {
            // Window only. A clipped card may expose just one complete edge.
            // Two discs constrain a translation in a known plane, not a new
            // pose, a size change or a choice between multiple screens.
            if aims.len() == 1 && aim.prior_width == Some(aim.width) {
                if let Some(p) = clipped_translation(picture, &card, &corners, prior, aim.width, eye) {
                    seen.push((aim.key, p, 0., aim.width, false));
                }
            }
            continue;
        };
        if let Some((world, residual)) = place(&found, aim.width) {
            let (d, deg) = apart(&world, &prior);
            if d <= TRACK_MOST_M && deg <= TRACK_MOST_DEG {
                seen.push((aim.key, world, residual, aim.width, false));
            }
        }
    }
    seen
}

// A clipped horizontal edge still measures a turn. In standing space,
// a yaw and a level walk preserve each ring's height. Intersect the two
// observed rays with those heights, then require the known edge length.
// Do not infer pitch, roll, height, size, or ownership from a pair.
fn clipped_level_edge(
    offsets: &[Option<[f32; 2]>; 5], prior: Matrix34, width: f32, eye: &Matrix34,
) -> Option<Matrix34> {
    use crate::space::{add, sub, scale, length, position, axis, from_axes};
    use quad5::card::{ASPECT, MARKS, MARK_R};
    let (left, right) = match offsets[..4] {
        [Some(_), Some(_), None, None] => (0, 1),
        [None, None, Some(_), Some(_)] => (3, 2),
        _ => return None,
    };
    let height = width / ASPECT;
    let centre = position(&prior);
    let origin = position(eye);
    let across = axis(&prior, 0);
    let up = axis(&prior, 1);
    let local = |i: usize| {
        let [u, v] = MARKS[i];
        add(scale(across, (u - 0.5) * width), scale(up, (0.5 - v) * height))
    };
    let intersect = |i: usize| {
        let [du, dv] = offsets[i]?;
        let p = add(centre, local(i));
        let ray = sub(add(p, add(scale(across, du * height), scale(up, -dv * height))), origin);
        // Horizontal rays make the intersection ill-conditioned.
        if ray[1].abs() < 0.15 * length(ray) { return None; }
        let k = (p[1] - origin[1]) / ray[1];
        (0.8..=1.2).contains(&k).then(|| add(origin, scale(ray, k)))
    };
    let a = intersect(left)?;
    let b = intersect(right)?;
    let edge = sub(b, a);
    let span = (MARKS[right][0] - MARKS[left][0]) * width;
    if (length(edge) - span).abs() > height * MARK_R * 0.5 || across[1].abs() > 0.8 { return None; }
    let yaw = across[2].atan2(across[0]) - edge[2].atan2(edge[0]);
    let (s, c) = yaw.sin_cos();
    if c < TRACK_MOST_DEG.to_radians().cos() { return None; }
    let turn = |[x,y,z]: [f32; 3]| [x*c + z*s, y, z*c - x*s];
    let mid = scale(add(sub(a, turn(local(left))), sub(b, turn(local(right)))), 0.5);
    if length(sub(mid, centre)) > TRACK_MOST_M { return None; }
    // A third visible mark must also project onto this plane. Compare
    // rays at the predicted depth, including when that mark is level with the eye.
    if let Some([du,dv]) = offsets[4] {
        let p = add(centre, local(4));
        let ray = sub(add(p, add(scale(across, du * height), scale(up, -dv * height))), origin);
        let predicted = sub(add(mid, turn(local(4))), origin);
        if length(crate::space::cross(predicted, ray)) > height * MARK_R * 0.5 * length(ray) { return None; }
    }
    Some(from_axes(turn(across), turn(up), turn(axis(&prior, 2)), mid))
}

fn clipped_translation(image: &Luma, card: &Homography, corners: &[[f64; 2]], mut prior: Matrix34, width: f32, eye: &Matrix34) -> Option<Matrix34> {
    use quad5::card::{ASPECT, MARKS, MARK_R};
    let unit = [[0.,0.], [1.,0.], [1.,1.], [0.,1.]];
    let uv = Homography::from_points(corners, &unit)?;
    let mut offsets = [None; 5];
    for (slot, mark) in offsets.iter_mut().zip(MARKS) {
        let [u, v] = mark.map(f64::from);
        let point = card.apply([u, v]);
        let up = card.apply([u, v - 0.05]);
        let tall = (point[0] - up[0]).hypot(point[1] - up[1]) as f32 / 0.05;
        if !(30.0..=image.height as f32 * 2.).contains(&tall) { continue; }
        // The nearest other ring is over 0.79 card heights away. Search
        // inside half that separation, using the rigid baseline check below.
        let Some(disc) = quad5::refine_mark_within(image, point.map(|x| x as f32), tall, tall * 0.35) else { continue };
        let found = uv.apply(disc.map(f64::from)).map(|x| x as f32);
        *slot = Some([(found[0] - mark[0]) * ASPECT, found[1] - mark[1]]);
    }
    if let Some(plane) = clipped_level_edge(&offsets, prior, width, eye) {
        return Some(plane);
    }
    // At arm's length the client can show just one outer ring and
    // the interior one. The tag is clipped. In the prior plane parallel
    // planes differ by a uniform scale about the eye, plus translation.
    // Hold orientation and physical width fixed. Reject rotation or shear
    // instead of letting an ambiguous pair change either axis.
    let mut outer = offsets[..4].iter().enumerate().filter_map(|(i, v)| v.map(|d| (i, d)));
    if let (Some((i, a)), None, Some(b)) = (outer.next(), outer.next(), offsets[4]) {
        let local = |j: usize| [(MARKS[j][0] - 0.5) * ASPECT, MARKS[j][1] - 0.5];
        let [x, y] = local(i);
        let [u, v] = local(4);
        let (dx, dy) = (u - x, v - y);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let scale = 1. + (dx * ex + dy * ey) / (dx * dx + dy * dy);
        let along = scale - 1.;
        // The depth change must stay inside the 20% search radius,
        // with transverse disagreement below a quarter disc.
        if !(0.8..=1.2).contains(&scale) || (ex - along * dx).hypot(ey - along * dy) > MARK_R / 4. {
            return None;
        }
        let offset = [(a[0] + b[0] - along * (x + u)) * 0.5, (a[1] + b[1] - along * (y + v)) * 0.5];
        let old = prior;
        for (row, camera) in prior.m.iter_mut().zip(eye.m) {
            let shift = width / ASPECT * (row[0] * offset[0] - row[1] * offset[1]);
            row[3] = camera[3] + (row[3] - camera[3] + shift) / scale;
        }
        return (apart(&old, &prior).0 <= TRACK_MOST_M).then_some(prior);
    }
    let mut offsets = offsets[..4].iter().flatten().copied();
    let first = offsets.next()?;
    let mut sum = first;
    let mut n = 1;
    for offset in offsets {
        // Same agreement as the exposed-ring mirror recovery. A change in
        // projected separation is a rotation/scale ambiguity. Wait for a tag.
        if (offset[0] - first[0]).hypot(offset[1] - first[1]) > MARK_R * 0.5 { return None; }
        sum[0] += offset[0];
        sum[1] += offset[1];
        n += 1;
    }
    if n < 2 { return None; }
    for row in &mut prior.m {
        row[3] += width / ASPECT / n as f32 * (row[0] * sum[0] - row[1] * sum[1]);
    }
    Some(prior)
}

#[cfg(test)]
pub(crate) fn mirror_cards(image: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim]) -> Vec<(u16, Matrix34, f32, f32, bool)> {
    let cards = detect(image, whole, mirror, eye, aims, false);
    place_mirror(image, whole, mirror, eye, aims, cards)
}

fn place_mirror(image: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aims: &[Aim],
                cards: Vec<quad5::Found>) -> Vec<(u16, Matrix34, f32, f32, bool)> {
    let mut found = place_cards(image, whole, mirror, eye, aims, false, cards);
    // A partial edge cannot identify which of several nearby cards it belongs to.
    if aims.len() == 1 && !found.iter().any(|r| r.4) {
        if let Some(p) = exposed_edge(image, whole, mirror, eye, &aims[0])
            .or_else(|| exposed_rings::recover(image, whole, mirror, eye, &aims[0])) {
            // A clipped tag and fewer than five marks can give a noisy
            // depth. Prefer the rigid plane if the two outer rings agree
            // with that solve within the original tracking angle and moat.
            let consistent = found.first().is_none_or(|r| {
                let (d, angle) = apart(&r.1, &p);
                d <= aims[0].width * quad5::card::MOAT_R / quad5::card::ASPECT && angle <= TRACK_MOST_DEG
            });
            if consistent {
                found.clear();
                found.push((aims[0].key, p, 0., aims[0].width, false));
            }
        }
    }
    found
}

/// Search in the last known plane. A narrow uncovered strip can show
/// just the card boundary, long before either ring becomes visible. Require
/// its whole projected span including both ends. Once the moats clear the
/// movie, require both rings and use their subpixel positions instead.
fn exposed_edge(image: &Luma, whole: [f32; 2], mirror: &Mirror, eye: &Matrix34, aim: &Aim) -> Option<Matrix34> {
    use quad5::card::{ASPECT, MARKS, MARK_R, MOAT_R};
    if aim.prior_width.is_some_and(|w| w != aim.width) { return None; }
    let prior = aim.prior?;
    let corners = corners_in_room(&prior, aim.width).into_iter()
        .map(|p| on_picture(p, eye, mirror, whole)).collect::<Option<Vec<_>>>()?;
    let unit = [[0.,0.], [1.,0.], [1.,1.], [0.,1.]];
    let card = Homography::from_points(&unit, &corners)?;
    let uv = Homography::from_points(&corners, &unit)?;
    let tall = (corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]) as f32;
    if !(30.0..=whole[1] * 2.).contains(&tall) { return None; }
    let scale = [ASPECT, 1.];
    for edge in 0..4 {
        let axis = 1 - edge % 2;
        let sign = if edge == 1 || edge == 2 { 1. } else { -1. };
        let outside = if sign > 0. { 1. } else { 0. };
        let sample = |out: f32, along: f32| {
            let mut point = [along; 2];
            point[axis] = outside + sign * out / (tall * scale[axis]);
            let [x, y] = card.apply(point.map(f64::from));
            image.sample(x as f32 - 0.5, y as f32 - 0.5)
        };
        // Leave the edge pixel and bilinear footprint clear of the movie.
        // Search one projected dimension, then the whole tag is exposed.
        for px in 3..=(tall * scale[axis]).ceil() as usize {
            let shift = px as f32;
            let contrast = |v| Some(sample(shift - 1., v)? - sample(shift + 1., v)?);
            let Some(c) = contrast(0.5) else { continue };
            if c.abs() < 40. { continue; }
            // Select the gradient maximum, not the first antialiased pixel
            // on its inner shoulder.
            if let Some((a,b)) = sample(shift, 0.5).zip(sample(shift + 2., 0.5)) {
                if (a - b) * c.signum() > c.abs() { continue; }
            }
            let matches = |v| contrast(v).is_some_and(|d| d * c.signum() >= 28.);
            if !(1..=7).all(|i| matches(0.1 + i as f32 * 0.1)) { continue; }
            let mut delta = [0.; 2];
            delta[axis] = sign * shift / tall;
            let clear = (MARKS[edge][axis] - outside).abs() * scale[axis] + MOAT_R;
            if shift / tall >= clear {
                let offset = |index: usize| {
                    let mark = MARKS[index];
                    let probe = [mark[0] + delta[0] / ASPECT, mark[1] + delta[1]];
                    let at = card.apply(probe.map(f64::from)).map(|x| x as f32);
                    let disc = quad5::refine_mark_within(image, at, tall, tall * MOAT_R)?;
                    let found = uv.apply(disc.map(f64::from)).map(|x| x as f32);
                    if sign * (found[axis] - outside) * scale[axis] < MOAT_R { return None; }
                    Some([(found[0] - mark[0]) * ASPECT, found[1] - mark[1]])
                };
                let (Some(a), Some(b)) = (offset(edge), offset((edge + 1) % 4)) else { continue };
                if (a[0]-b[0]).hypot(a[1]-b[1]) > MARK_R * 0.5 { continue; }
                delta = [(a[0]+b[0])*0.5, (a[1]+b[1])*0.5];
            } else {
                // Dark trim (1.2% of height) against a light background or
                // the bright field against a darker one. Reject a rising
                // edge into the bright field or an arbitrary long line.
                let Some(inner) = sample(shift - 1., 0.5) else { continue };
                if c < 0. && inner > 65. || c > 0. && inner < 140. { continue; }
                let span = tall * scale[1-axis];
                let end = |v: f32, dir: f32| {
                    let near = sample(shift - 1., v + dir * 6. / span)?;
                    let far = sample(shift - 1., v - dir * 3. / span)?;
                    Some((near - far) * c.signum() >= 28.)
                };
                if end(0., 1.) != Some(true) || end(1., -1.) != Some(true) { continue; }
                // A bright-to-dark transition can be the *inner* trim.
                if c > 0. && sample(shift + 0.006 * tall, 0.5).is_some_and(|x| x < 65.)
                    && sample(shift + 0.012 * tall + 2., 0.5).is_some_and(|x| x > 90.) {
                    delta[axis] += sign * 0.012;
                }
            }
            let mut pose = prior;
            for row in &mut pose.m {
                row[3] += aim.width / ASPECT * (row[0] * delta[0] - row[1] * delta[1]);
            }
            return Some(pose);
        }
    }
    None
}

/// While the eye is still clear, reserve one short opportunity to establish
/// the window projection. Publishing the first mirror sighting immediately
/// can put an opaque movie over the only calibration target. Conversely a
/// failed pairing must never keep extending the wait for eye-only playback.
#[derive(Default)]
struct Pairing {
    began: Option<Instant>,
    last: Option<Instant>,
}

impl Pairing {
    fn start(&mut self, now: Instant) {
        self.began.get_or_insert(now);
    }

    fn warming(&self, now: Instant) -> bool {
        self.began.is_some_and(|t| now.duration_since(t).as_millis() < 800)
    }

    // The full eye can expose the tag before the narrower window does.
    // Give either source the same single opportunity to pair before
    // publishing an opaque movie. A missing window cannot benefit.
    fn reserve_eye(&mut self, now: Instant, window_live: bool, has_prior: bool) -> bool {
        if !window_live || has_prior { return false; }
        self.start(now);
        self.warming(now)
    }

    fn due(&self, now: Instant, has_prior: bool) -> bool {
        // The three independent pictures must span at least 180 ms.
        // Keep trying while the card has not been located. An open movie
        // normally hides the tag, so a full eye read then is rarely useful.
        let ms = if has_prior && !self.warming(now) { 2000 } else { 90 };
        self.last.is_none_or(|t| now.duration_since(t).as_millis() >= ms)
    }
}

#[derive(Default)]
struct Calibration {
    last: Option<Instant>,
    first: Option<(Instant, u16, [[f32; 2]; 4], [[f32; 2]; 4])>,
    count: usize,
    // Candidate crops can agree even when the subject moves in both images.
    crops: Vec<(Instant, u16, Mirror)>,
}

/// A colour reading is independent of a successful tag solve. When the video
/// covers the card we can still measure the scene around the overlay we drew.
/// Never feed this projection back to placement, confirmation or grab tracking.
#[cfg(any(test, windows))]
#[derive(Clone, Copy)]
struct RoomSample {
    key: u16,
    width: f32,
    at: Instant,
    rgb: [f32; 3],
}

#[cfg(any(test, windows))]
impl RoomSample {
    fn around(aim: &Aim, at: Instant, sample: impl FnOnce(f32, &Matrix34) -> Option<[f32; 3]>) -> Option<Self> {
        let width = aim.prior_width.unwrap_or(aim.width);
        let rgb = sample(width, aim.prior.as_ref()?)?;
        Some(Self { key: aim.key, width, at, rgb })
    }

    fn fresh(&self, key: u16, now: Instant, width: f32) -> Option<[f32; 3]> {
        (self.key == key && self.width == width && now.saturating_duration_since(self.at).as_millis() <= 900).then_some(self.rgb)
    }
}

impl Sighting {
    pub fn fresh_room(&self, now: Instant, width: f32) -> Option<[f32; 3]> {
        // Quiet check interval plus maximum accepted delivery age.
        self.room.filter(|_| self.width == width && now.saturating_duration_since(self.at).as_millis() <= 900)
    }
}

impl Calibration {
    fn observe(&mut self, at: Instant, client: (&quad5::Found, [f32; 2]), eye: (&quad5::Found, [f32; 2]),
               mirror: &Mirror, initial: &Mirror) -> Option<Mirror> {
        let ((window, [w, h]), (other, [ew, eh])) = (client, eye);
        if card_key(window) != card_key(other) || window.size != other.size { return None; }
        let corners = window.corners().map(|[x, y]| [x / w, y / h]);
        let rays = other.corners().map(|[x, y]| mirror.tangent(x / ew, y / eh));
        let key = card_key(window);
        if let Some(fit) = self.pair(at, key, corners, rays, initial) {
            return Some(fit);
        }
        self.moving_pair(at, key, corners, rays, initial)
    }

    /// The wearer may be moving the card independently of our hands. Validate
    /// the transform between sources, not a particular location of the card.
    /// A single asynchronous exposure (or a duplicate) cannot set the crop.
    fn moving_pair(&mut self, at: Instant, key: u16, client: [[f32; 2]; 4], eye: [[f32; 2]; 4], initial: &Mirror) -> Option<Mirror> {
        let fit = fit_crop(client, eye, initial)?;
        if self.crops.last().is_some_and(|(t, ..)| at <= *t) { return None; }
        self.crops.retain(|(t, k, _)| *k == key && at.duration_since(*t).as_millis() <= 1800);
        let mut agreeing = Vec::new();
        for &(t, _, candidate) in &self.crops {
            let close = (0..2).all(|axis| {
                let origin = candidate.from[axis] - fit.from[axis];
                let end = origin + candidate.spans[axis] - fit.spans[axis];
                origin.abs().max(end.abs()) <= 0.008
            });
            if close { agreeing.push((t, candidate)); }
        }
        self.crops.push((at, key, fit));
        if agreeing.len() < 2 || at.duration_since(agreeing[0].0).as_millis() < 180 { return None; }
        let mut mean = fit;
        for axis in 0..2 {
            for (_, m) in &agreeing {
                mean.from[axis] += m.from[axis];
                mean.spans[axis] += m.spans[axis];
            }
            mean.from[axis] /= (agreeing.len() + 1) as f32;
            mean.spans[axis] /= (agreeing.len() + 1) as f32;
        }
        Some(mean)
    }

    fn pair(&mut self, now: Instant, key: u16, client: [[f32; 2]; 4], eye: [[f32; 2]; 4], initial: &Mirror) -> Option<Mirror> {
        if self.last.is_some_and(|last| now <= last) { return None; }
        self.last = Some(now);
        // A rigid translation between two exposures also fits an exact crop.
        // Require repeatable corners in both sources over more than the draw latency.
        let stable = |a: [[f32; 2]; 4], b: [[f32; 2]; 4], tolerance: f32|
            a.into_iter().zip(b).all(|([x,y],[u,v])| (x-u).hypot(y-v) <= tolerance);
        let same = self.first.filter(|(at, k, w, e)| *k == key && now.duration_since(*at).as_millis() <= 800
            && stable(*w, client, 0.002) && stable(*e, eye, 0.003));
        let Some((at, ..)) = same else {
            self.first = Some((now, key, client, eye));
            self.count = 1;
            return None;
        };
        self.count += 1;
        if self.count < 3 || now.duration_since(at).as_millis() < 180 { return None; }
        fit_crop(client, eye, initial)
    }
}

/// Fit an axis-aligned crop directly from a card visible in both pictures before
/// playback covers it. Window coordinates are normalized, eye coordinates tangents.
/// The camera tune supplies a scale sanity check, never a placement on its own.
fn fit_crop(window: [[f32; 2]; 4], eye: [[f32; 2]; 4], initial: &Mirror) -> Option<Mirror> {
    let mut fitted = Mirror { from: [0.; 2], spans: [0.; 2] };
    for axis in 0..2 {
        let w = window.iter().map(|p| p[axis]).sum::<f32>() * 0.25;
        let e = eye.iter().map(|p| p[axis]).sum::<f32>() * 0.25;
        let variance = window.iter().map(|p| (p[axis] - w).powi(2)).sum::<f32>();
        if variance < 0.01 { return None; }
        let cov = window.iter().zip(eye).map(|(p, q)| (p[axis] - w) * (q[axis] - e)).sum::<f32>();
        let scale = cov / variance;
        if !(0.65..=1.45).contains(&(scale / initial.spans[axis])) { return None; }
        fitted.spans[axis] = scale;
        fitted.from[axis] = e - scale * w;
        if (window.iter().zip(eye)).any(|(p, q)| (fitted.from[axis] + p[axis] * scale - q[axis]).abs() > 0.006) {
            return None;
        }
    }
    // The client is a resampled crop. Its pixels need not subtend equal
    // horizontal and vertical angles. Check the physical rectangle against
    // the independent eye projection instead of assuming square pixels.
    let ratio = fitted.spans[0] * initial.spans[1] / (fitted.spans[1] * initial.spans[0]);
    if (ratio - 1.).abs() >= 0.035 {
        let projected = window.map(|[x, y]| fitted.tangent(x, y));
        for corners in [eye, projected] {
            if screen_pose::pose(corners, 0.6)?.residual > MOST_RESIDUAL { return None; }
        }
    }
    Some(fitted)
}

// When the display requests a burst, take the newest window image
// every turn. Even the slow retry must drain the two-frame pool before
// its 95 ms freshness cutoff. No requests means no texture read.
pub(super) fn poll_interval(active: bool, misses: u32, viewer: bool, slow: bool) -> std::time::Duration {
    use std::time::Duration;
    if active && viewer {
        return Duration::from_millis(if slow || misses >= 10 { 80 } else { 50 });
    }
    Duration::from_millis(if !active || misses >= 10 { 50 } else { 11 })
}

#[cfg(windows)]
pub use reader::ScreenWatch;

#[cfg(windows)]
mod reader {
    use super::*;
    use orbiters_core::locks::*;
    use orbiters_openvr::compositor::{Eye, MirrorSource};
    use orbiters_openvr::mirror::EyeReader;
    use orbiters_openvr::{HeadPoseSource, Pose, MAX_DEVICES};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// When VRChat drew the picture read, before it is read: from 130 ms to 10 ms, 88 ms the middle (`camera_reposition`'s
    /// DRAWN_*, measured in the sandbox).
    const DRAWN_EARLIEST_S: f32 = 0.130;
    const DRAWN_MID_S: f32 = 0.088;
    const DRAWN_LATEST_S: f32 = 0.010;
    /// Held still over that window: the head (it places the card), and a hand (it may carry it).
    const HEAD_STILL_DEG: f32 = 2.5;
    const HEAD_STILL_M: f32 = 0.02;
    const HAND_STILL_DEG: f32 = 3.0;
    const HAND_STILL_M: f32 = 0.015;

    /// Reads until dropped.
    pub struct ScreenWatch {
        /// The cards looked for, and the hands' device indices (they change with the broadcasts, sizes and controllers).
        aim: Arc<Mutex<(Vec<Aim>, [Option<u32>; 2], u64, bool)>>,
        seen: Arc<Mutex<Vec<(u16, Sighting)>>>,
        surround: Arc<Mutex<Vec<RoomSample>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    fn still(a: &Pose, b: &Pose, most_deg: f32, most_m: f32) -> bool {
        a.pose_is_valid && b.pose_is_valid && {
            let (d, deg) = apart(&a.device_to_absolute, &b.device_to_absolute);
            d <= most_m && deg <= most_deg
        }
    }

    /// A client-area capture excludes SteamVR overlays even when another window covers the game.
    /// Drain the frame pool, discard stale/minimized frames, and never read desktop pixels.
    #[derive(Default)]
    struct Window {
        frames: Option<crate::window_frames::Frames>,
        tried: Option<Instant>,
        last: u64,
    }

    impl Window {
        fn read(&mut self, reader: &EyeReader, now: Instant) -> Option<(Luma, [f32; 2], Instant, &[u8], usize)> {
            use crate::window_frames::Frames;
            if self.frames.as_ref().is_some_and(|f| !f.alive()) {
                self.frames = None;
            }
            if self.frames.is_none() && self.tried.is_none_or(|t| now.duration_since(t) > Duration::from_secs(3)) {
                self.tried = Some(now);
                let (device, context) = reader.device();
                match Frames::open_on(Some((device.clone(), context.clone()))) {
                    Ok(f) => self.frames = Some(f),
                    Err(e) => crate::vr_log::line(&format!("hand player: window capture unavailable: {e}")), // i18n: not shown (diagnostics)
                }
            }
            let frames = self.frames.as_mut()?;
            let earliest = orbiters_core::clock::now_ns().saturating_sub(95_000_000).max(self.last + 1);
            let (ns, (bgra, _, _, stride, left, top, [w, h])) = frames.next_since(earliest)?;
            let (w, h) = (w as usize, h as usize);
            if w < 64 || h < 64 { return None; }
            let mut luma = Luma::new(w, h);
            for (y, dst) in luma.pixels.chunks_exact_mut(w).enumerate() {
                let start = (top as usize + y) * stride + left as usize * 4;
                for (p, src) in dst.iter_mut().zip(bgra.get(start..start + w * 4)?.chunks_exact(4)) {
                    *p = ((54 * u32::from(src[2]) + 183 * u32::from(src[1]) + 19 * u32::from(src[0])) >> 8) as u8;
                }
            }
            self.last = ns;
            let age = Duration::from_nanos(orbiters_core::clock::now_ns().saturating_sub(ns));
            if age > Duration::from_millis(95) { return None; }
            let start = top as usize * stride + left as usize * 4;
            Some((luma, [w as f32, h as f32], Instant::now().checked_sub(age)?, bgra.get(start..)?, stride))
        }
    }

    /// Reject a turn that returned to its starting pose between the end samples too.
    fn stable(early: &Pose, mid: &Pose, late: &Pose, deg: f32, m: f32) -> bool {
        still(early, late, deg, m) && still(early, mid, deg, m) && still(mid, late, deg, m)
    }

    impl ScreenWatch {
        pub fn finished(&self) -> bool {
            self.thread.as_ref().is_none_or(|thread| thread.is_finished())
        }

        pub fn start(source: MirrorSource, head: HeadPoseSource, adapter: Option<u32>, eye_to_head: Matrix34, raw: [f32; 4], share: f32, moved: [f32; 2]) -> Self {
            let aim = Arc::new(Mutex::new((Vec::<Aim>::new(), [None::<u32>; 2], 0u64, false)));
            let seen = Arc::new(Mutex::new(Vec::new()));
            let ambient = Arc::new(Mutex::new(Vec::<RoomSample>::new()));
            let samples = ambient.clone();
            let stop = Arc::new(AtomicBool::new(false));
            let (a, s, st) = (aim.clone(), seen.clone(), stop.clone());
            let mirror = Mirror::whole_eye(raw);
            let thread = std::thread::Builder::new()
                .name("hand player screen".into()) // i18n: not shown (thread name)
                .spawn(move || {
                    let reader = match EyeReader::new(adapter) {
                        Ok(reader) => reader,
                        Err(err) => {
                            crate::vr_log::line(&format!("hand player: reader failed: {err:?}")); // i18n: not shown (diagnostic)
                            return;
                        }
                    };
                    let mut early = [Pose::default(); MAX_DEVICES];
                    let mut mid = [Pose::default(); MAX_DEVICES];
                    let mut late = [Pose::default(); MAX_DEVICES];
                    let mut window = Window::default();
                    let mut calibration = Calibration::default();
                    let mut pairing = Pairing::default();
                    let mut stages = [0u32; 6]; // tags, matches, steady, attempts, pairs, fits
                    let mut misses = 0u32;
                    let mut counts = [0u32; 4]; // polls, fresh window frames, window solves, mirror solves
                    let mut calibrated = None::<([f32; 2], Mirror)>;
                    // What the scene says the window shows: the tag alone says it only while no video of ours lies on it.
                    let mut scene = super::super::window_crop::WindowCrop::new(raw);
                    let mut searching = false;
                    let mut trying_since = None::<Instant>;
                    let mut last_log = None::<Instant>;
                    let mut last_eye = None::<Instant>;
                    let mut idle = None::<Instant>;
                    let mut generation = 0;
                    while !st.load(Ordering::Relaxed) {
                        let began = Instant::now();
                        let (aims, hands, epoch, viewer) = a.locked().clone();
                        if generation != epoch {
                            // (What the window shows of the eye does not change with the world or the avatar: it stays known.)
                            generation = epoch;
                            calibration = Calibration::default();
                            pairing = Pairing::default();
                            misses = 0;
                        }
                        if aims.is_empty() {
                            trying_since = None;
                            misses = 0;
                            if idle.get_or_insert(began).elapsed() > Duration::from_secs(2) {
                                window = Window::default();
                            }
                        } else {
                            if idle.take().is_some() && aims.iter().all(|a| a.prior.is_none()) {
                                pairing = Pairing::default();
                                calibration = Calibration::default();
                            }
                            let _capture = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::Capture);
                            let mut found = Vec::new();
                            let mut rooms = Vec::new();
                            let mut lights = Vec::new();
                            let mut surround = Vec::new();
                            let project = |width, world: &Matrix34, whole, crop: &Mirror, eye: &Matrix34| {
                                let mut corners = [[0.0; 2]; 4];
                                for (out, corner) in corners.iter_mut().zip(corners_in_room(world, width)) {
                                    *out = on_picture(corner, eye, crop, whole)?.map(|v| v as f32);
                                }
                                Some(corners)
                            };
                            let mut source_name = "window";
                            let mut captured = began;
                            let mut read_poses = |at: Instant, mid_s: f32| {
                                let then = |poses: &[Pose; MAX_DEVICES]| Then { eye: screen_pose::then(&poses[0].device_to_absolute, &eye_to_head),
                                    hands: hands.map(|d| d.map(|d| d as usize).filter(|&d| d < MAX_DEVICES && poses[d].pose_is_valid).map(|d| poses[d].device_to_absolute)) };
                                let read = |out: &mut [Pose; MAX_DEVICES], ago: f32| head.poses_at(-(ago + at.elapsed().as_secs_f32()), out);
                                if read(&mut early, DRAWN_EARLIEST_S) && read(&mut mid, mid_s) && read(&mut late, DRAWN_LATEST_S) && mid[0].pose_is_valid {
                                    Some((screen_pose::then(&mid[0].device_to_absolute, &eye_to_head),
                                        stable(&early[0], &mid[0], &late[0], HEAD_STILL_DEG, HEAD_STILL_M),
                                        hands.map(|d| {
                                            let d = d? as usize;
                                            (d < MAX_DEVICES && mid[d].pose_is_valid).then(|| (mid[d].device_to_absolute, stable(&early[d], &mid[d], &late[d], HAND_STILL_DEG, HAND_STILL_M)))
                                        }),
                                        (then(&mid), [then(&early), then(&late)])))
                                } else { None }
                            };
                            let mut poses = None;
                            let mut paired_image = None;
                            if window.frames.as_ref().is_none_or(|f| !f.alive()) {
                                calibrated = None;
                                scene.gone();
                                calibration = Calibration::default();
                                pairing = Pairing::default();
                            }
                            // Its place asked again, or not known yet: what the window shows is looked at again too.
                            let lost = aims.iter().all(|a| a.prior.is_none());
                            if lost && !searching {
                                scene.again();
                            }
                            searching = lost;
                            counts[0] += 1;
                            if let Some((luma, whole, at, bgra, stride)) = window.read(&reader, began) {
                                counts[1] += 1;
                                let initial = Mirror::window(raw, whole[0] / whole[1], share, moved);
                                scene.window(whole);
                                if scene.turn() {
                                    crate::vr_log::line(&format!("hand player: what the window shows of the eye, from the scene: {:?}", scene.known())); // i18n: not shown (diagnostics)
                                }
                                poses = read_poses(at, 0.045);
                                if let Some((eye, steady, _, (_, [early, late]))) = poses {
                                    captured = at - Duration::from_millis(45);
                                    if calibrated.as_ref().is_some_and(|(size, _)| *size != whole) {
                                        calibrated = None;
                                        calibration = Calibration::default();
                                        pairing = Pairing::default();
                                    }
                                    if let Some(crop) = scene.known() {
                                        calibrated = Some((whole, crop));
                                    }
                                    let has_prior = aims.iter().any(|a| a.prior.is_some());
                                    let eye_due = !viewer || last_eye.is_none_or(|t| began.duration_since(t) >= Duration::from_millis(if has_prior { 400 } else { 200 }));
                                    let pair_due = calibrated.is_none() && steady && eye_due && pairing.due(began, has_prior && !viewer);
                                    let crop = calibrated.as_ref().map_or(&initial, |(_, crop)| crop);
                                    let cards = detect(&luma, whole, crop, &eye, &aims, !pair_due);
                                    let pair = cards.iter().find(|f| aims.iter().any(|a| a.key == card_key(f)));
                                    stages[0] += u32::from(!cards.is_empty());
                                    stages[1] += u32::from(pair.is_some());
                                    stages[2] += u32::from(steady);
                                    if let Some(card) = pair.filter(|_| pair_due) {
                                        pairing.start(began);
                                        pairing.last = Some(began);
                                        if viewer { last_eye = Some(began); }
                                        stages[3] += 1;
                                        if let Ok(picture) = reader.read_part(source, Eye::Left, None) {
                                            let (w, h) = (picture.width, picture.height);
                                            let image = Luma::from_rgba(w as usize, h as usize, &picture.rgba);
                                            let tags = quad5::find_near_or_far(&image, if w >= 2400 { 8 } else { 4 }, 4);
                                            if let Some(other) = tags.iter().find(|f| card_key(f) == card_key(card) && f.size == card.size) {
                                                stages[4] += 1;
                                                calibrated = calibration.observe(at, (card, whole), (other, [w as f32, h as f32]), &mirror, &initial).map(|m| (whole, m));
                                                stages[5] += u32::from(calibrated.is_some());
                                            }
                                            paired_image = Some((picture, image, tags));
                                        }
                                    }
                                    let turned = apart(&early.eye, &late.eye).1;
                                    if steady && scene.due(began, turned) {
                                        let eye_now = paired_image.as_ref().map(|(p, ..): &(orbiters_openvr::mirror::EyePicture, Luma, Vec<quad5::Found>)| (p.rgba.clone(), [p.width as usize, p.height as usize]))
                                            .or_else(|| reader.read_part(source, Eye::Left, None).ok().map(|p| { let size = [p.width as usize, p.height as usize]; (p.rgba, size) }));
                                        if let Some((rgba, size)) = eye_now {
                                            scene.measure(began, at, turned, luma.pixels.clone(), [luma.width, luma.height], rgba, size, &initial);
                                        }
                                    }
                                    // Even a zero residual cannot validate an assumed crop origin.
                                    // Use the mirror directly until both projections agree.
                                    if let Some((_, crop)) = &calibrated {
                                        // Where the marks put each card on the picture: nearer than its solved pose says.
                                        let marked: Vec<_> = cards.iter().map(|f| (card_key(f), f.corners())).collect();
                                        found = place_cards(&luma, whole, crop, &eye, &aims, true, cards);
                                        let sample = |width, world: &Matrix34| {
                                            project(width, world, whole, crop, &eye).and_then(|corners| {
                                                super::super::light::sample_strided(bgra, whole[0] as usize, whole[1] as usize, stride, corners)
                                                    .map(|[b, g, r]| [r, g, b])
                                            })
                                        };
                                        for (key, world, _, width, _) in &found {
                                            rooms.push(sample(*width, world));
                                            let corners = marked.iter().find(|(k, _)| k == key).map(|(_, c)| *c).or_else(|| project(*width, world, whole, crop, &eye));
                                            lights.push(corners.map_or(Default::default(), |c| super::super::world_light::read(bgra, whole[0] as usize, whole[1] as usize, stride, c)));
                                        }
                                        for aim in &aims {
                                            if !found.iter().any(|(key, ..)| *key == aim.key) {
                                                if let Some(value) = RoomSample::around(aim, captured, sample) {
                                                    surround.push(value);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if !found.is_empty() {
                                counts[2] += 1;
                                trying_since = None;
                            }
                            // A mirror can identify a card by tag, or follow an exposed edge.
                            // Never fit a movie's bright spots to a prior.
                            let reserving = calibrated.is_none() && pairing.warming(began) && aims.iter().all(|a| a.prior.is_none());
                            if found.is_empty() && !reserving && trying_since.get_or_insert(began).elapsed() >= Duration::from_millis(100)
                                && (paired_image.is_some() || last_eye.is_none_or(|t| began.duration_since(t) >= Duration::from_millis(if viewer { 400 } else { 200 }))) {
                                last_eye = Some(began);
                                source_name = "mirror";
                                let fallback = paired_image.or_else(|| {
                                    let picture = reader.read_part(source, Eye::Left, None).ok()?;
                                    let luma = Luma::from_rgba(picture.width as usize, picture.height as usize, &picture.rgba);
                                    let tags = quad5::find_near_or_far(&luma, if picture.width >= 2400 { 8 } else { 4 }, 4);
                                    Some((picture, luma, tags))
                                });
                                if let Some((picture, luma, tags)) = fallback {
                                    captured = began - Duration::from_secs_f32(DRAWN_MID_S);
                                    poses = read_poses(began, DRAWN_MID_S);
                                    if let Some((eye, ..)) = poses {
                                        let whole = [picture.whole[0] as f32, picture.whole[1] as f32];
                                        found = place_mirror(&luma, whole, &mirror, &eye, &aims, tags);
                                        if !found.is_empty() && calibrated.is_none() && pairing.reserve_eye(
                                            began, window.last != 0 && window.frames.as_ref().is_some_and(|f| f.alive()),
                                            aims.iter().any(|a| a.prior.is_some()),
                                        ) {
                                            found.clear();
                                        }
                                        counts[3] += u32::from(!found.is_empty());
                                        let sample = |width, world: &Matrix34| {
                                            project(width, world, whole, &mirror, &eye).and_then(|corners| {
                                                super::super::light::sample(&picture.rgba, picture.width as usize, picture.height as usize, corners)
                                            })
                                        };
                                        for (_, world, _, width, _) in &found {
                                            rooms.push(sample(*width, world));
                                        }
                                        for aim in &aims {
                                            if !found.iter().any(|(key, ..)| *key == aim.key) {
                                                if let Some(value) = RoomSample::around(aim, captured, sample) {
                                                    surround.push(value);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            misses = if found.is_empty() { misses.saturating_add(1) } else { 0 };
                            if last_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                                last_log = Some(began);
                                if viewer {
                                    let measured = found.first().map(|(_, _, residual, width, confirmed)| (*width, *residual, *confirmed));
                                    crate::vr_log::line(&format!("hand viewer: width/residual/confirmed {measured:?}, crop {:?}, paired samples {}", calibrated.map(|(_, m)| m), calibration.crops.len())); // i18n: not shown (diagnostics)
                                }
                                crate::vr_log::line(&format!("hand player: {source_name} {} of {}, age {} ms, read and solve {} ms, crop measured {}, polls/window/placed/mirror {counts:?}, tags/matched/still/attempts/paired/fitted {stages:?}, ambient readings {} direct {} projected", found.len(), aims.len(), captured.elapsed().as_millis(), began.elapsed().as_millis(), calibrated.is_some(), rooms.iter().flatten().count(), surround.len())); // i18n: not shown (diagnostics)
                                counts = [0; 4];
                                stages = [0; 6];
                            }
                            if let Some((_, steady, hands, (mid, others))) = poses {
                                let request = a.locked();
                                if request.2 != epoch { continue; }
                                if !surround.is_empty() {
                                    let mut recent = samples.locked();
                                    recent.retain(|r| r.at.elapsed().as_millis() <= 900);
                                    for value in surround {
                                        recent.retain(|r| r.key != value.key);
                                        recent.push(value);
                                    }
                                }
                                let mut seen = s.locked();
                                drop(request);
                                // (None were read from the mirror.)
                                lights.resize(found.len(), super::super::world_light::Seen::Nothing);
                                for (((key, world, _, width, confirmed), room), light) in found.into_iter().zip(rooms).zip(lights) {
                                    seen.retain(|(k, _)| *k != key);
                                    seen.push((key, Sighting { width, world, at: captured, steady, confirmed, mirror: source_name == "mirror", hands, room, light, doubts: doubts(&world, &mid, &others) }));
                                }
                            }
                        }
                        let interval = poll_interval(!aims.is_empty(), misses, viewer, began.elapsed().as_millis() > 40);
                        std::thread::park_timeout(interval.saturating_sub(began.elapsed()));
                    }
                })
                .map_err(|e| crate::vr_log::line(&format!("hand player: reader spawn failed: {e}"))) // i18n: not shown (diagnostics)
                .ok();
            Self { aim, seen, surround: ambient, stop, thread }
        }

        /// The cards to look for (none, and the eye is not read), and the hands' devices.
        pub fn aim(&self, aims: &[Aim], hands: [Option<u32>; 2], viewer: bool) {
            let mut aim = self.aim.locked();
            if aim.0 != aims || aim.1 != hands || aim.3 != viewer {
                let resume = aim.0.is_empty() && !aims.is_empty();
                *aim = (aims.to_vec(), hands, aim.2, viewer);
                if resume {
                    if let Some(t) = &self.thread { t.thread().unpark(); }
                }
            }
        }

        pub fn room(&self, key: u16, now: Instant, width: f32) -> Option<[f32; 3]> {
            self.surround.locked().iter().find_map(|s| s.fresh(key, now, width))
        }

        pub fn invalidate(&self) {
            let mut aim = self.aim.locked();
            aim.0.clear();
            aim.2 = aim.2.wrapping_add(1);
            self.seen.locked().clear();
            self.surround.locked().clear();
            if let Some(t) = &self.thread { t.thread().unpark(); }
        }

        /// The newest sighting of each card, once.
        pub fn take(&self) -> Vec<(u16, Sighting)> {
            std::mem::take(&mut *self.seen.locked())
        }

        /// Only during teardown (before the borrowed SteamVR client dies).
        pub fn finish(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                t.thread().unpark();
                let _ = t.join();
            }
        }
    }

    impl Drop for ScreenWatch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
#[path = "production_frames.rs"]
pub(crate) mod production_frames;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_crop_uses_the_same_card_as_the_eye_and_rejects_mismatches() {
        let raw = [-1.25, 1.15, -1.2, 1.1];
        let initial = Mirror::window(raw, 1.6, 0.716, [0.; 2]);
        let actual = Mirror::window(raw, 1.6, 0.81, [0.03, -0.02]);
        let client = [[0.1, 0.17], [0.78, 0.13], [0.8, 0.82], [0.13, 0.9]];
        let mut tangents = client.map(|[x, y]| actual.tangent(x, y));
        let fit = fit_crop(client, tangents, &initial).unwrap();
        for i in 0..2 {
            assert!((fit.from[i] - actual.from[i]).abs() < 1e-5);
            assert!((fit.spans[i] - actual.spans[i]).abs() < 1e-5);
        }
        tangents[0][1] += 0.1;
        assert!(fit_crop(client, tangents, &initial).is_none());
    }
    use crate::hand_player::quad5::{card, Homography};

    fn turned(yaw: f32, at: [f32; 3]) -> Matrix34 {
        let (c, s) = (yaw.cos(), yaw.sin());
        Matrix34 { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
    }

    #[test]
    fn the_owner_s_card_on_an_eye_picture_is_placed_in_the_room() {
        // A 1600 x 1600 eye of about 100° each way; the eye 1.6 m up, turned a little; the card 0.6 m wide, 0.8 m ahead.
        let (size, raw) = (1600usize, [-1.2f32, 1.2, -1.2, 1.2]);
        let mirror = Mirror::whole_eye(raw);
        let eye = turned(0.3, [0.5, 1.6, 0.2]);
        let local = turned(-0.35, [0.05, -0.1, -0.8]);
        let width = 0.6;
        let h = width / card::ASPECT;
        // The card's corners on the picture.
        let corners = [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]].map(|[x, y]| {
            let v: [f32; 3] = std::array::from_fn(|i| local.m[i][0] * x + local.m[i][1] * y + local.m[i][3]);
            let t = [v[0] / -v[2], -v[1] / -v[2]];
            [f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * size as f32), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * size as f32)]
        });
        let place = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners).unwrap();
        let mut picture = Luma::new(size, size);
        picture.pixels.fill(118);
        quad5::draw_card(&mut picture, &place, Some(42), None);
        let (world, residual) = look(&picture, [size as f32; 2], &mirror, &eye, 42, width).expect("found and placed");
        let truth = screen_pose::then(&eye, &local);
        for i in 0..3 {
            assert!((world.m[i][3] - truth.m[i][3]).abs() < 0.02, "centre {:?} against {:?} (residual {residual})", world.m, truth.m);
            for j in 0..3 {
                assert!((world.m[i][j] - truth.m[i][j]).abs() < 0.05, "turn {:?} against {:?}", world.m, truth.m);
            }
        }
        // Another broadcast's card is not the owner's.
        assert!(look(&picture, [size as f32; 2], &mirror, &eye, 43, width).is_none());
        // Looked for among others, it is found under its own tag only.
        let aims = [Aim { key: 7, width: 0.9, prior_width: None, prior: None }, Aim { key: 42, width, prior_width: None, prior: None }];
        let all = look_all(&picture, [size as f32; 2], &mirror, &eye, &aims);
        assert_eq!(all.iter().map(|(t, ..)| *t).collect::<Vec<_>>(), [42]);
    }

    /// Batch 1216 ([24]): our video over the card, a hole left at each corner mark. Its tag hidden, the card is followed from
    /// where it was last placed (3 cm and 4° off) and placed again where it is, within 1.5 cm; with no prior it is not found.
    /// A look-alike of the fifth mark in the video does not bend it (it did in the sandbox: no sighting but in peeks).
    #[test]
    fn under_our_video_a_card_followed_is_placed_again_by_its_corners() {
        let (size, raw) = (1600usize, [-1.2f32, 1.2, -1.2, 1.2]);
        let mirror = Mirror::whole_eye(raw);
        let eye = turned(0.3, [0.5, 1.6, 0.2]);
        let local = turned(-0.3, [0.05, -0.1, -0.7]);
        let width = 0.6;
        let h = width / card::ASPECT;
        let corners = [[-width / 2.0, h / 2.0], [width / 2.0, h / 2.0], [width / 2.0, -h / 2.0], [-width / 2.0, -h / 2.0]].map(|[x, y]| {
            let v: [f32; 3] = std::array::from_fn(|i| local.m[i][0] * x + local.m[i][1] * y + local.m[i][3]);
            let t = [v[0] / -v[2], -v[1] / -v[2]];
            [f64::from((t[0] - mirror.from[0]) / mirror.spans[0] * size as f32), f64::from((t[1] - mirror.from[1]) / mirror.spans[1] * size as f32)]
        });
        let place = Homography::from_points(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], &corners).unwrap();
        let back = Homography::from_points(&corners, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).unwrap();
        let mut picture = Luma::new(size, size);
        picture.pixels.fill(118);
        quad5::draw_card(&mut picture, &place, Some(42), None);
        // The video: stripes of every shade, but for the holes (0.11 card heights round each corner mark).
        for y in 0..size {
            for x in 0..size {
                let [u, v] = back.apply([x as f64 + 0.5, y as f64 + 0.5]);
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                let hole = card::MARKS[..4].iter().any(|m| ((u - f64::from(m[0])) * f64::from(card::ASPECT)).hypot(v - f64::from(m[1])) < 0.11_f64);
                if !hole {
                    picture.pixels[y * size + x] = ((x / 9 + y / 13) % 7 * 36) as u8;
                    // In the video, a bright spot ringed by dark a little below the fifth mark: it looks like the mark.
                    let lookalike = ((u - f64::from(card::MARKS[4][0])) * f64::from(card::ASPECT)).hypot(v - f64::from(card::MARKS[4][1]) - 0.12);
                    if lookalike < f64::from(card::MOAT_R) {
                        picture.pixels[y * size + x] = if lookalike < f64::from(card::MARK_R) { 235 } else { 8 };
                    }
                }
            }
        }
        let truth = screen_pose::then(&eye, &local);
        assert!(look(&picture, [size as f32; 2], &mirror, &eye, 42, width).is_none(), "the tag is under the video");
        let off = screen_pose::then(&truth, &Matrix34 { m: [[0.9976, 0.0, 0.0698, 0.03], [0.0, 1.0, 0.0, 0.01], [-0.0698, 0.0, 0.9976, 0.0]] });
        let found = look_all(&picture, [size as f32; 2], &mirror, &eye, &[Aim { key: 42, width, prior_width: None, prior: Some(off) }]);
        let (_, world, ..) = found.first().expect("followed by its corners");
        let (d, deg) = apart(world, &truth);
        assert!(d < 0.015 && deg < 2.0, "{d} m, {deg}°");
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use quad5 as q;
    use std::time::Duration;
    use Matrix34 as M;

    #[test]
    fn no_window() {
        let size = 1600usize;
        let eye = M::IDENTITY;
        let raw = [-1.2, 1.2, -1.2, 1.2];
        let m = Mirror::whole_eye(raw);
        let mut im = q::Luma::new(size, size);
        im.pixels.fill(118);
        let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let pix = corners.map(|[u, v]| [800. + (u - 0.5) * 500., 800. + (v - 0.5) * 281.25]);
        let place = q::Homography::from_points(&corners, &pix).unwrap();
        q::draw_card(&mut im, &place, Some(42), None);
        let read = |im: &q::Luma| look(im, [1600.; 2], &m, &eye, 42, 0.6);
        let (world, _) = read(&im).expect("uncovered");
        // x shift of 60 mm at 0.8 m. Original movie still covers the tag.
        let moved = pix.map(|[u, v]| [u + 50., v]);
        let mut im = q::Luma::new(size, size);
        im.pixels.fill(118);
        q::draw_card(&mut im, &q::Homography::from_points(&corners, &moved).unwrap(), Some(42), None);
        assert!(read(&im).is_some());
        for row in 659..942 {
            im.pixels[row * size + 550..row * size + 1050].fill(42);
        }
        assert!(read(&im).is_none());

        let aim = Aim { key: 42, width: 0.6, prior_width: None, prior: Some(world) };
        let shifted = exposed_edge(&im, [1600.; 2], &m, &eye, &aim).expect("two uncovered rings");
        println!("no_window error {:.3}mm", (shifted.m[0][3] - 0.06).abs() * 1000.);
        assert!((shifted.m[0][3] - 0.06).abs() < 0.002);
        for row in 800..942 {
            im.pixels[row * size + 1050..row * size + 1110].fill(42);
        }
        assert!(exposed_edge(&im, [1600.; 2], &m, &eye, &aim).is_none());
    }

    #[test]
    fn trim_and_vertical_shifts_reject_the_movie_boundary() {
        let mirror = Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]);
        let mut prior = M::IDENTITY;
        prior.m[2][3] = -0.8;
        let aim = Aim { key: 42, width: 0.6, prior_width: Some(0.6), prior: Some(prior) };
        let mut im = q::Luma::new(1600, 1600);
        let edge = |im: &q::Luma| exposed_edge(im, [1600.; 2], &mirror, &M::IDENTITY, &aim);
        for movie in [12, 42, 224] {
            im.pixels.fill(118);
            for row in 659..942 { im.pixels[row*1600+550..row*1600+1050].fill(movie); }
            assert!(edge(&im).is_none());
        }
        // Render the shader's 1.2%-of-height trim as well as the field.
        for axis in [0, 1] {
            for mm in [-45., -35., -20., -10., -5., 5., 10., 20., 35., 45.] {
                im.pixels.fill(118);
                let mut centre = [800., 800.];
                centre[axis] += mm / 1.2;
                for y in 610..990 {
                    for x in 500..1100 {
                        let dx = x as f32 + 0.5 - centre[0];
                        let dy = y as f32 + 0.5 - centre[1];
                        let inset = (250. - dx.abs()).min(140.625 - dy.abs());
                        if inset >= 0. {
                            im.pixels[y*1600+x] = if inset < 0.012 * 281.25 { 20 } else {
                                q::card_luma((0.5 + dx / 500.) as f64, (0.5 + dy / 281.25) as f64, None, None)
                            };
                        }
                    }
                }
                for row in 659..942 { im.pixels[row*1600+550..row*1600+1050].fill(42); }
                let p = edge(&im).unwrap_or_else(|| panic!("axis={axis} shift={mm}"));
                let offset = p.m[axis][3] * if axis == 0 { 1000. } else { -1000. };
                assert!((offset - mm).abs() < 2., "axis={axis} shift={mm} measured={offset}");
            }
        }
    }

    #[test]
    fn crop() {
        let raw = [-1.2, 1.2, -1.2, 1.2];
        let m = Mirror::window(raw, 1.6, 0.716, [0.; 2]);
        let real = Mirror::window(raw, 1.6, 0.81, [0.03, -0.02]);
        let exact = [[-0.375, -0.2109375], [0.375, -0.2109375], [0.375, 0.2109375], [-0.375, 0.2109375]];
        let norm = |m: Mirror| exact.map(|[x, y]| [(x - m.from[0]) / m.spans[0], (y - m.from[1]) / m.spans[1]]);
        let project = |m: Mirror, pts: [[f32; 2]; 4]| screen_pose::pose(pts.map(|[u, v]| m.tangent(u, v)), 0.6).unwrap();
        let missed = project(m, norm(real));
        println!(
            "uncalibrated actual_share=.81 x={:.4} z={:.4} residual={:.6}",
            missed.local.m[0][3], missed.local.m[2][3], missed.residual
        );
        let moved = exact.map(|[x, y]| [x + 0.05, y]);
        let wrong = fit_crop(norm(m), moved, &m).unwrap();
        let p = project(wrong, norm(m));
        println!("pair 40mm offset accepted x={:.4} residual={:.6}", p.local.m[0][3], p.residual);
        assert!(p.local.m[0][3] > 0.039);

        let mut cal = Calibration::default();
        let start = Instant::now();
        assert!(cal.pair(start, 42, norm(m), moved, &m).is_none());
        for ms in [100, 200] {
            assert!(cal.pair(start + Duration::from_millis(ms), 42, norm(real), exact, &m).is_none());
        }
        let fixed = cal.pair(start + Duration::from_millis(300), 42, norm(real), exact, &m).unwrap();
        let p = project(fixed, norm(real));
        println!("crop corrected x={:.6} z={:.6}", p.local.m[0][3], p.local.m[2][3]);
        assert!(p.local.m[0][3].abs() < 0.001 && (p.local.m[2][3] + 0.8).abs() < 0.001);
    }

    #[test]
    fn mixed_peers_and_independent_geometry_updates() {
        use orbiters_contracts::n4n0::player::WIDTHS;
        use orbiters_n4n0::player::SIZE_MASK;
        let mirror = Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]);
        let unit = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let mut prior = M::IDENTITY;
        prior.m[2][3] = -0.8;
        let mut im = q::Luma::new(1600, 1600);
        let mut worst = 0f32;
        for (old_index, old) in WIDTHS.into_iter().enumerate() {
            for (index, width) in WIDTHS.into_iter().enumerate() {
                let aim = Aim { key: 42, width, prior_width: Some(old), prior: Some(prior) };
                for (mask, physical) in [
                    (0, width), (0, old), (SIZE_MASK[index], old), (SIZE_MASK[old_index], width),
                ] {
                    im.pixels.fill(118);
                    let wide = physical as f64 * 500. / 0.6;
                    let pix = unit.map(|[u,v]| [800. + (u - 0.5) * wide, 800. + (v - 0.5) * wide * 9. / 16.]);
                    let bits = q::tag_bits(42) ^ u32::from(mask);
                    if mask == 0 { assert_eq!(q::tag_of(bits), Some(q::Tag::Broadcast(42))); }
                    q::draw_card_tag(&mut im, &q::Homography::from_points(&unit, &pix).unwrap(), Some(bits), None);
                    let aim = if old == width { Aim { prior: None, prior_width: None, ..aim } } else { aim };
                    let hits = look_all(&im, [1600.; 2], &mirror, &M::IDENTITY, &[aim]);
                    let (_, p, _, observed, _) = hits[0];
                    assert_eq!(observed, physical, "old={old} new={width} mask={mask}");
                    worst = worst.max((p.m[2][3] + 0.8).abs() * 1000.);
                }
            }
        }
        println!("mixed peer 64 geometry/word combinations worst depth error={worst:.3}mm");
        assert!(worst < 3.);
    }

    #[test]
    fn resize_arrives_late() {
        use orbiters_n4n0::player::{LOCAL_MASK, SIZE_MASK};
        let m = Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]);
        let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        for (key, id, masks) in [(42, 42, SIZE_MASK), (LOCAL_VIDEO, 0, LOCAL_MASK)] {
            let aim = Aim { key, width: 0.9, prior_width: None, prior: None };
            for (size, width) in [(0, 0.6), (0, 0.6), (2, 0.9)] {
                let mut im = q::Luma::new(1600, 1600);
                im.pixels.fill(118);
                let wide = width as f64 / 0.6 * 500.;
                let pix = corners.map(|[u, v]| [800. + (u - 0.5) * wide, 800. + (v - 0.5) * wide * 9. / 16.]);
                let place = q::Homography::from_points(&corners, &pix).unwrap();
                q::draw_card_tag(&mut im, &place, Some(q::tag_bits(id) ^ u32::from(masks[size])), None);
                let found = look_all(&im, [1600.; 2], &m, &M::IDENTITY, &[aim]);
                let (_, world, _, observed, _) = found[0];
                assert_eq!(observed, width);
                println!("resize key={key} width={observed} z={:.5}", world.m[2][3]);
                assert!((world.m[2][3] + 0.8).abs() < 0.003);
            }
        }
    }

    #[test]
    fn room_sample_survives_an_opaque_video_without_refreshing_the_card() {
        let start = Instant::now();
        let mut pose = M::IDENTITY;
        pose.m[2][3] = -0.75;
        let mut aim = Aim { key: LOCAL_VIDEO, width: 0.6, prior_width: Some(0.6), prior: None };
        assert!(RoomSample::around(&aim, start, |_, _| unreachable!()).is_none());
        aim.prior = Some(pose);
        let mut picture = [1, 27, 50, 255].repeat(400 * 400);
        for y in 155..245 {
            picture[4 * (y * 400 + 120)..4 * (y * 400 + 280)].fill(255);
        }
        let mirror = Mirror::whole_eye([-1., 1., -1., 1.]);
        let mut light = crate::hand_player::light::Lighting::default();
        let mut tint = [1.; 3];
        let mut last = None;
        for tick in 0..=1800 {
            let now = start + Duration::from_secs_f32(tick as f32 / 90.);
            if tick % 18 == 0 {
                last = RoomSample::around(&aim, now, |width, pose| {
                    let corners = corners_in_room(pose, width).map(|p| {
                        on_picture(p, &M::IDENTITY, &mirror, [400.; 2]).unwrap().map(|c| c as f32)
                    });
                    crate::hand_player::light::sample(&picture, 400, 400, corners)
                });
            }
            let room = last.and_then(|s| s.fresh(LOCAL_VIDEO, now, 0.6));
            if let Some(rgb) = light.adapt(now, room, true, false) {
                tint = rgb;
            }
        }
        assert!(tint[0] < 0.6 && tint[2] > tint[0] + 0.02);
        let last = last.unwrap();
        assert!(last.fresh(LOCAL_VIDEO, last.at, 0.9).is_none());
        assert!(last.fresh(5, last.at, 0.6).is_none());
        assert!(last.fresh(LOCAL_VIDEO, last.at + Duration::from_secs(1), 0.6).is_none());
        assert_eq!(light.adapt(last.at, Some(last.rgb), false, false), Some([1.; 3]));
    }

    /// What was still says it exactly; a hand that moved, and a head that turned, by as much as they did.
    #[test]
    fn a_sighting_is_doubted_by_what_moved() {
        let turned = |yaw: f32, at: [f32; 3]| {
            let (s, c) = yaw.sin_cos();
            M { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
        };
        let at = |x: f32, deg: f32| { let mut m = turned(deg.to_radians(), [x, 1.4, 0.0]); m.m[2][3] = 0.0; m };
        let then = |eye: M, x: f32| Then { eye, hands: [Some(at(x, 0.0)), None] };
        let world = turned(0.0, [0.1, 1.3, -0.6]);
        let still = then(at(0.0, 0.0), 0.2);
        let d = doubts(&world, &still, &[still, still]);
        assert!(d[0].m < 1e-5 && d[2].m < 1e-5 && d[0].deg < 0.1, "{d:?}");
        assert!(d[1].m >= 1.0, "a hand not tracked says nothing");
        let d = doubts(&world, &still, &[then(at(0.0, 0.0), 0.17), then(at(0.0, 0.0), 0.21)]);
        assert!((d[0].m - 0.03).abs() < 1e-4 && d[2].m < 1e-5, "{d:?}");
        let d = doubts(&world, &still, &[then(at(0.0, 2.0), 0.2), still]);
        assert!((d[2].m - 0.021).abs() < 0.002 && (d[2].deg - 2.0).abs() < 0.05, "{d:?}");
        let far = doubts(&turned(0.0, [0.0, 1.4, -3.0]), &still, &[still, still]);
        assert!(far[2].m > 0.005 && far[2].deg > 1.0, "{far:?}");
    }

    #[test]
    fn room_sample() {
        let start = Instant::now();
        let sight = Sighting {
            width: 0.6,
            world: M::IDENTITY,
            at: start,
            steady: true,
            confirmed: false,
            mirror: false,
            room: Some([0.; 3]),
            light: Default::default(),
            hands: [None; 2],
            doubts: Default::default(),
        };
        assert_eq!(sight.fresh_room(start, 0.9), None);
        for hz in [72, 90, 120] {
            let mut l = crate::hand_player::light::Lighting::default();
            let mut tint = [1.; 3];
            for i in 0..=hz * 90 {
                let now = start + Duration::from_secs_f32(i as f32 / hz as f32);
                if let Some(c) = l.adapt(now, sight.fresh_room(now, 0.6), true, false) {
                    tint = c;
                }
                if i == hz {
                    assert!(tint[0] < 0.9);
                }
                if i == hz * 5 || i == hz * 90 {
                    println!("room {hz}Hz {}s multiplier {}", i / hz, tint[0]);
                    assert!(tint[0] >= 0.995);
                }
            }
        }
    }
}

#[cfg(test)]
mod live_cards {
    use super::*;

    fn recorded_crop() -> Mirror {
        // Independent, stationary pair from oscstart. Simulate the eye API
        // using intrinsics estimated from the three views (see fixture notes).
        let read = |data: &[u8]| {
            let pixels = image::load_from_memory(data).unwrap().to_luma8();
            let im = Luma { width: pixels.width() as usize, height: pixels.height() as usize, pixels: pixels.into_raw() };
            quad5::find_near_or_far(&im, 4, 4).remove(0)
        };
        let window = read(include_bytes!("fixtures/live-pair-window.png"));
        let eye = read(include_bytes!("fixtures/live-pair-eye.png"));
        assert_eq!(card_key(&window), card_key(&eye));
        let client = window.corners().map(|[x, y]| [x / 1280., y / 720.]);
        let rays = eye.corners().map(|[x, y]| [(x - 982.) / 713., (y - 683.) / 757.]);
        let initial = Mirror::window([-982./713., 602./713., -683./757., 1045./757.], 16. / 9., 0.716, [0.; 2]);
        let mut cal = Calibration::default();
        let start = Instant::now();
        let mut sample = |ms| cal.pair(start + std::time::Duration::from_millis(ms), card_key(&eye), client, rays, &initial);
        assert!(sample(0).is_none());
        assert!(sample(90).is_none());
        let crop = sample(180).unwrap();
        println!("recorded crop spans {:?} origin {:?}", crop.spans, crop.from);
        crop
    }

    #[test]
    fn recorded_window_cards() {
        let crop = recorded_crop();
        for (name, data) in [
            ("start", &include_bytes!("fixtures/live-start.png")[..]),
            ("stop", &include_bytes!("fixtures/live-stop.png")[..]),
            ("turn", &include_bytes!("fixtures/live-turn.png")[..]),
            ("drop", &include_bytes!("fixtures/live-drop.png")[..]),
            ("covered", &include_bytes!("fixtures/live-covered.png")[..]),
            ("side", &include_bytes!("fixtures/live-side.png")[..]),
        ] {
            let pixels = image::load_from_memory(data).unwrap().to_luma8();
            let im = Luma { width: pixels.width() as usize, height: pixels.height() as usize, pixels: pixels.into_raw() };
            let tags = quad5::find_near_or_far(&im, 4, 4);
            let found = tags.first().map_or_else(Vec::new, |card| {
                let aim = Aim { key: card_key(card), width: 0.6, prior: None, prior_width: None };
                look_all(&im, [1280.,720.], &crop, &Matrix34::IDENTITY, &[aim])
            });
            println!("live {name}: tags {:?} placed {:?}", tags.iter().map(|t| (card_key(t),t.marks_found(),t.rms_px)).collect::<Vec<_>>(), found.iter().map(|r| (r.0,r.2,r.4)).collect::<Vec<_>>());
            match name {
                "start" | "stop" | "turn" => {
                    assert_eq!(found.len(), 1, "{name}");
                    let key = found[0].0;
                    let width = found[0].3;
                    let aim = Aim { key, width, prior: Some(found[0].1), prior_width: Some(width) };
                    let repeated = look_all(&im, [1280.,720.], &crop, &Matrix34::IDENTITY, &[aim]);
                    assert_eq!(repeated.len(), 1);
                    assert!(apart(&found[0].1, &repeated[0].1).0 < 0.002);
                    let guided = quad5::near_prior(&im, &tags[0].card).unwrap();
                    assert_eq!(card_key(&guided), key);
                    assert!(guided.tag_corners.is_none());
                }
                "side" | "covered" | "drop" => assert!(found.is_empty(), "{name}"),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn clipped_after_drop_corrects_only_the_existing_plane() {
        let pixels = image::load_from_memory(include_bytes!("fixtures/live-drop.png")).unwrap().to_luma8();
        let im = Luma { width: 1280, height: 720, pixels: pixels.into_raw() };
        let crop = recorded_crop();
        // Measured lower ring centres in the recording. The whole top
        // half and the header have left the client crop.
        let width = 0.6;
        let px = (1130. - 357.) / (0.952 - 0.048);
        let mpp = width / px;
        let mut reference = Matrix34::IDENTITY;
        reference.m[0][3] = (743.5 + 1280. * crop.from[0] / crop.spans[0]) * mpp;
        reference.m[1][3] = -(crop.from[1] + 210.5 / 720. * crop.spans[1]) * 1280. * mpp / crop.spans[0]
            + (0.915 - 0.5) * width / quad5::card::ASPECT;
        reference.m[2][3] = -1280. * mpp / crop.spans[0];
        for mm in [-35., -20., -10., 5., 20., 35.] {
            let mut prior = reference;
            prior.m[0][3] += mm * 0.001;
            prior.m[1][3] -= mm * 0.0005;
            let mut aim = Aim { key: LOCAL_VIDEO, width, prior: Some(prior), prior_width: Some(width) };
            let find = |aim| look_all(&im, [1280.,720.], &crop, &Matrix34::IDENTITY, &[aim]);
            let found = find(aim);
            assert_eq!(found.len(), 1, "{mm} mm");
            assert!(apart(&reference, &found[0].1).0 < 0.002);
            assert!(!found[0].4);
            aim.prior_width = Some(width * 2.);
            assert!(find(aim).is_empty());
        }
    }
}

#[test]
fn a_moving_friends_card_can_calibrate_the_clean_window_despite_an_outlier() {
    let crop = Mirror { from: [-0.8, -0.5], spans: [1.6, 1.] };
    let start = Instant::now();
    let mut cal = Calibration::default();
    for i in 0..4 {
        let x = 0.1 + i as f32 * 0.04;
        let points = [[x, 0.3], [x + 0.4, 0.3], [x + 0.4, 0.66], [x, 0.66]];
        let eye = points.map(|[u,v]| crop.tangent(u + if i == 1 { 0.05 } else { 0. }, v));
        let result = cal.moving_pair(start + std::time::Duration::from_millis(i * 200), 42, points, eye, &crop);
        if i < 3 { assert!(result.is_none()); }
        else {
            let fit = result.unwrap();
            for [u,v] in points {
                let [a,b] = fit.tangent(u,v);
                let [c,d] = crop.tangent(u,v);
                assert!((a-c).hypot(b-d) < 0.001);
            }
        }
    }
}
