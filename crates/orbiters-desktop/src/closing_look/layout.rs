//! Where a closing menu's pictures lie: parts in one plane are made one picture, so that fire goes from one to the next and a grain of one
//! drifts over its neighbour, and each picture has room round it for what flies off.

use crate::space;
use orbiters_core::settings::ClosingEffect;
use orbiters_openvr::Matrix34;

/// Room round the picture, in units: left, top, right, bottom. `carried`: it rides a hand, and what flies off it lags to any side
/// ([`super::moves::reach`]).
pub fn margin(effect: ClosingEffect, carried: bool) -> [f32; 4] {
    match effect {
        ClosingEffect::Fire if carried => [195.0, 185.0, 195.0, 195.0],
        ClosingEffect::Dust if carried => [135.0, 150.0, 230.0, 135.0],
        ClosingEffect::Fire => [40.0, 110.0, 40.0, 16.0],
        ClosingEffect::Dust => [16.0, 110.0, 170.0, 50.0],
        ClosingEffect::Cells => [12.0; 4],
        // (The fireworks are drawn all around the person, by `overlay::closing_fireworks`.)
        _ => [0.0; 4],
    }
}

/// As [`margin`], but only what the menu itself and its flames need: no more than this is reckoned pixel by pixel, the rest is for what flies off.
pub fn flames(effect: ClosingEffect, lean: [f32; 2]) -> [f32; 4] {
    match effect {
        // They bend by 1.4 times the lean at most, and sway by some units; below they hang by 1.1 times it.
        ClosingEffect::Fire => {
            let (x, down) = (lean[0] * 1.4, lean[1].max(0.0) * 1.1);
            [40.0 + (-x).max(0.0), 110.0, 40.0 + x.max(0.0), 16.0 + down]
        }
        ClosingEffect::Dust => [0.0; 4],
        _ => margin(effect, false),
    }
}

/// More planes than these go without an effect: a menu has two or three.
pub const MOST_PLANES: usize = 4;
/// At most as many pixels for one picture with its room: past it, it is drawn smaller (a page at the largest sharpness with a wing).
pub const MOST_PIXELS: f32 = 6.0e6;
/// Two parts are in one plane when the second is within this of the first's, in metres, and turned from it by less than this (a cosine).
const SAME_PLANE_M: f32 = 0.008;
const SAME_WAY: f32 = 0.9995;

/// A part as SteamVR shows it: its middle's pose, its size there and in pixels, and the controller it rides, if it does.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub at: Matrix34,
    pub width_m: f32,
    pub px: [u32; 2],
    pub device: Option<u32>,
}

impl Shown {
    fn height_m(&self) -> f32 {
        self.width_m * self.px[1] as f32 / self.px[0].max(1) as f32
    }
}

/// Parts in one plane, made one picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    /// Which parts, in the order they were given (drawn in it), and each one's corner and size in the picture, in pixels.
    pub parts: Vec<(usize, [f32; 4])>,
    /// The picture's size, and the target's with its room; where the picture lies in the target.
    pub picture: [u32; 2],
    pub target: [u32; 2],
    pub offset: [u32; 2],
    /// The largest of them: where it goes the plane goes.
    pub lead: usize,
    /// Pixels a unit.
    pub sharp: f32,
    /// The picture's corner in the whole menu, in units.
    pub corner: [f32; 2],
    /// The target's middle and width in the room.
    pub at: [[f32; 4]; 3],
    pub width_m: f32,
    pub device: Option<u32>,
}

/// The planes `parts` lie in, and the whole menu's size, in units of `unit_m` metres.
pub fn planes(parts: &[Shown], unit_m: f32, effect: ClosingEffect) -> (Vec<Plane>, [f32; 2]) {
    let mut largest: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].width_m > 0.0 && parts[i].px[0] > 0 && parts[i].px[1] > 0).collect();
    largest.sort_by(|&a, &b| (parts[b].width_m * parts[b].height_m()).total_cmp(&(parts[a].width_m * parts[a].height_m())));
    // Each plane by its largest part, which gives its axes and its sharpness.
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in largest {
        let part = &parts[i];
        let with = groups.iter().position(|(first, _)| {
            let first = &parts[*first];
            let to = space::compose(&space::inverse(&first.at), &part.at).m;
            first.device == part.device && to[0][0] > SAME_WAY && to[1][1] > SAME_WAY && to[2][3].abs() < SAME_PLANE_M
        });
        match with {
            Some(n) => groups[n].1.push(i),
            None if groups.len() < MOST_PLANES => groups.push((i, vec![i])),
            None => {}
        }
    }
    let Some(&(main, _)) = groups.first() else { return (Vec::new(), [0.0; 2]) };
    // Every plane's box in metres: in its own axes (right and down from its largest part's middle), and where its corner is in the main one's.
    let boxes: Vec<([f32; 4], [f32; 2])> = groups
        .iter()
        .map(|(first, with)| {
            let own = with.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, &i| {
                let r = rect(&parts[*first], &parts[i]);
                [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])]
            });
            let corner = space::compose(&parts[*first].at, &moved(own[0], -own[1]));
            let in_main = space::compose(&space::inverse(&parts[main].at), &corner).m;
            (own, [in_main[0][3], -in_main[1][3]])
        })
        .collect();
    let mut whole = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (own, corner) in &boxes {
        whole = [whole[0].min(corner[0]), whole[1].min(corner[1]), whole[2].max(corner[0] + own[2] - own[0]), whole[3].max(corner[1] + own[3] - own[1])];
    }
    let planes = groups
        .iter()
        .zip(&boxes)
        .map(|((first, with), (own, corner))| {
            let size_u = [(own[2] - own[0]) / unit_m, (own[3] - own[1]) / unit_m];
            let lead = *first;
            let first = &parts[lead];
            let room = margin(effect, first.device.is_some());
            let full = (size_u[0] + room[0] + room[2]) * (size_u[1] + room[1] + room[3]);
            // Pixels a metre: the largest part's own, so that it is shown as it was.
            let own_sharp = first.px[0] as f32 / first.width_m;
            let per_m = own_sharp.min((MOST_PIXELS / full).sqrt() / unit_m);
            let sharp = per_m * unit_m;
            let px = |m: f32| ((m * per_m).round() as u32).max(1);
            let picture = [px(own[2] - own[0]), px(own[3] - own[1])];
            let room = room.map(|r| (r * sharp).round() as u32);
            let target = [picture[0] + room[0] + room[2], picture[1] + room[1] + room[3]];
            // The target's middle, from the largest part's.
            let middle = [own[0] + (target[0] as f32 / 2.0 - room[0] as f32) / per_m, own[1] + (target[1] as f32 / 2.0 - room[1] as f32) / per_m];
            let mut order = with.clone();
            order.sort_unstable();
            Plane {
                parts: order
                    .into_iter()
                    .map(|i| {
                        let r = rect(first, &parts[i]);
                        (i, [((r[0] - own[0]) * per_m).round(), ((r[1] - own[1]) * per_m).round(), px(r[2] - r[0]) as f32, px(r[3] - r[1]) as f32])
                    })
                    .collect(),
                picture,
                target,
                offset: [room[0], room[1]],
                lead,
                sharp,
                corner: [(corner[0] - whole[0]) / unit_m, (corner[1] - whole[1]) / unit_m],
                at: space::compose(&first.at, &moved(middle[0], -middle[1])).m,
                width_m: target[0] as f32 / per_m,
                device: first.device,
            }
        })
        .collect();
    (planes, [(whole[2] - whole[0]) / unit_m, (whole[3] - whole[1]) / unit_m])
}

/// The place `x` along and `y` up from the middle of a face `width_m` wide, bent by `bend` as SteamVR bends an overlay (how much of a full turn its
/// width goes round, 0 flat; its middle stays and its sides come forward), and the way it faces there: in the face's own space.
pub fn on_face(x: f32, y: f32, width_m: f32, bend: f32) -> Matrix34 {
    if bend < 0.001 {
        return moved(x, y);
    }
    let radius = width_m / (std::f32::consts::TAU * bend);
    let (s, c) = (x / radius).sin_cos();
    Matrix34 { m: [[c, 0.0, -s, radius * s], [0.0, 1.0, 0.0, y], [s, 0.0, c, radius * (1.0 - c)]] }
}

/// `part`'s box in `first`'s plane: left, top, right, bottom, in metres from its middle, down positive.
fn rect(first: &Shown, part: &Shown) -> [f32; 4] {
    let to = space::compose(&space::inverse(&first.at), &part.at).m;
    let (x, y, w, h) = (to[0][3], -to[1][3], part.width_m, part.height_m());
    [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
}

fn moved(x: f32, y: f32) -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, 0.0]] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(x: f32, y: f32, z: f32, width_m: f32, px: [u32; 2]) -> Shown {
        Shown { at: Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] }, width_m, px, device: None }
    }

    /// A page with its pills over it is one picture of the page's own sharpness, and shows where the page did.
    #[test]
    fn parts_of_one_plane_are_one_picture_that_lies_where_they_did() {
        let unit = 0.001;
        let page = part(0.1, 1.5, -1.0, 0.704, [1408, 1000]);
        let pill = part(0.1 + 0.252, 1.5 + 0.27, -1.0, 0.2, [400, 80]);
        let (planes, whole) = planes(&[page, pill], unit, ClosingEffect::Fire);
        assert_eq!(planes.len(), 1);
        let p = &planes[0];
        assert_eq!((p.parts[0].0, p.parts[1].0, p.sharp.round()), (0, 1, 2.0), "drawn in the order given");
        assert_eq!(p.parts[0].1[2..], [1408.0, 1000.0], "its own pixels");
        assert_eq!([p.picture[0], p.target[0] - p.picture[0], p.target[1] - p.picture[1]], [1408, 160, 252]);
        assert!((whole[0] - 704.0).abs() < 0.5 && (whole[1] - 540.0).abs() < 0.5, "{whole:?}");
        // The page's middle in the target, back in the room.
        let r = p.parts[0].1;
        let m_per_px = p.width_m / p.target[0] as f32;
        let x = p.at[0][3] + (p.offset[0] as f32 + r[0] + r[2] / 2.0 - p.target[0] as f32 / 2.0) * m_per_px;
        let y = p.at[1][3] - (p.offset[1] as f32 + r[1] + r[3] / 2.0 - p.target[1] as f32 / 2.0) * m_per_px;
        assert!((x - 0.1).abs() < 0.001 && (y - 1.5).abs() < 0.001, "{x} {y}");
    }

    /// Behind another, or on a hand, a part is a picture of its own; the effect still goes over all of them as one menu.
    #[test]
    fn other_planes_are_pictures_of_their_own_in_one_menu() {
        let mut held = part(0.0, 1.0, -0.5, 0.1, [100, 100]);
        held.device = Some(3);
        let (planes, whole) = planes(&[part(0.0, 1.5, -1.0, 0.7, [700, 500]), part(-0.6, 1.5, -1.1, 0.3, [300, 500]), held], 0.001, ClosingEffect::Dust);
        assert_eq!(planes.len(), 3);
        assert_eq!(planes.iter().map(|p| p.device).collect::<Vec<_>>(), [None, None, Some(3)]);
        assert!(planes[1].corner[0].abs() < 0.5 && (planes[0].corner[0] - 400.0).abs() < 0.5, "{planes:?}");
        assert!((whole[0] - 1100.0).abs() < 0.5, "{whole:?}");
    }

    #[test]
    fn a_bent_face_comes_forward_at_its_sides_and_looks_inwards_there() {
        assert_eq!(on_face(0.3, 0.1, 2.0, 0.0).m, moved(0.3, 0.1).m);
        for x in [-1.0, -0.4, 0.0, 0.7] {
            let (at, as_pointed_at) = (on_face(x, 0.2, 2.0, 0.1).m, crate::overlay::floating::space::Quad { transform: moved(0.0, 0.0), width: 2.0, height: 1.0 }.point(0.1, [x / 2.0 + 0.5, 0.3]));
            assert!((0..3).all(|k| (at[k][3] - as_pointed_at[k]).abs() < 1e-5), "where a laser meets it: {at:?} {as_pointed_at:?}");
            assert!(x == 0.0 || (at[0][2] * x < 0.0 && at[2][3] > 0.0), "{at:?}");
        }
    }

    #[test]
    fn a_very_large_picture_is_drawn_smaller_and_nothing_makes_none() {
        let (large, _) = planes(&[part(0.0, 0.0, 0.0, 0.7, [4096, 3000])], 0.001, ClosingEffect::Dust);
        assert!(large[0].target[0] as f32 * large[0].target[1] as f32 <= MOST_PIXELS * 1.01, "{large:?}");
        assert!(planes(&[part(0.0, 0.0, 0.0, 0.0, [0, 0])], 0.001, ClosingEffect::Fire).0.is_empty());
    }
}
