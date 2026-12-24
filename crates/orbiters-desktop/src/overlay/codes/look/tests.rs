//! Codes in pictures of two eyes made for a known room: read, and placed where they hang.

use super::*;
use orbiters_translate::geometry::{axis, norm, rotation, sub, IDENTITY};
use orbiters_translate::picture::{plain_room, render_eye, Picture, Sign};

/// Quest Pro's eyes as SteamVR gives them, 64 mm apart, and their pictures' size there.
const RAW: [[f32; 4]; 2] = [[-1.376, 0.839, -1.376, 0.900], [-0.839, 1.376, -1.376, 0.900]];
const SIZE: [u32; 2] = [1620, 1800];

fn eyes() -> ([M34; 2], [[f32; 4]; 2]) {
    ([-0.032, 0.032].map(|x| [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]), RAW)
}

/// A white poster with a code of `text`: four modules of quiet border, `wide` metres the code alone.
fn poster(text: &str, wide: f32, pose: M34) -> Sign {
    let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
    let (n, colors) = (code.width(), code.to_colors());
    let (module, border) = (12, 4);
    let side = (n + 2 * border) * module;
    let mut picture = Picture::new(side as u32, side as u32, [240, 240, 240, 255]);
    for y in 0..side {
        for x in 0..side {
            let (mx, my) = ((x / module).wrapping_sub(border), (y / module).wrapping_sub(border));
            if mx < n && my < n && colors[my * n + mx] == qrcode::Color::Dark {
                picture.rgba[(y * side + x) * 4..][..3].copy_from_slice(&[18, 18, 18]);
            }
        }
    }
    Sign { picture, pose, width: wide * (n + 2 * border) as f32 / n as f32 }
}

/// What the thread does with one look at `signs` from a head at the origin: the links and their places.
fn look(signs: &[Sign]) -> Vec<(String, Option<Spot>)> {
    let views = views(&IDENTITY, &eyes(), [SIZE; 2]);
    let parts = areas(&views);
    let whole = views.each_ref().map(|v| render_eye(v, SIZE, &plain_room, signs));
    let cut = [whole[0].crop(parts[0]), whole[1].crop(parts[1])];
    let pair = Pair { pictures: cut.each_ref().map(|p| p.view()), from: parts.map(|p| [p[0], p[1]]), views };
    let links = links_in(&pair.pictures[0], false);
    let at: Vec<Corners> = links.iter().map(|(_, at)| *at).collect();
    links.into_iter().map(|(url, _)| url).zip(spots(&pair, &at, axis(&IDENTITY, 1))).collect()
}

fn at(yaw: f32, pitch: f32, place: [f32; 3]) -> M34 {
    compose(&rotation([0.0, 1.0, 0.0], yaw.to_radians(), place), &rotation([1.0, 0.0, 0.0], pitch.to_radians(), [0.0; 3]))
}

#[test]
fn a_poster_s_code_is_placed_where_it_hangs() {
    for (wide, pose) in [(0.3, at(0.0, 0.0, [0.1, 0.0, -1.2])), (0.5, at(30.0, 0.0, [-0.3, 0.1, -2.0])), (1.0, at(-20.0, 0.0, [0.4, -0.2, -4.0])), (0.6, at(0.0, -50.0, [0.0, -0.5, -1.4]))] {
        let sign = poster("https://orbiters.cc/a", wide, pose);
        let found = look(std::slice::from_ref(&sign));
        let [(url, spot)] = found.as_slice() else { panic!("{} codes read of one {wide} m wide", found.len()) };
        assert_eq!(url, "https://orbiters.cc/a");
        let spot = spot.unwrap_or_else(|| panic!("the code {wide} m wide has no place"));
        let away = norm([pose[0][3], pose[1][3], pose[2][3]]);
        let off = norm(sub(geometry::origin(&spot.pose), geometry::origin(&pose)));
        assert!(off < 0.03 * away + 0.01, "{wide} m wide at {away:.1} m: {off:.3} m off");
        assert!((spot.side / wide - 1.0).abs() < 0.12, "{wide} m wide: told {:.3}", spot.side);
        let tilt = geometry::dot(axis(&spot.pose, 2), axis(&pose, 2)).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(tilt < 20.0, "{wide} m wide: its face {tilt:.0} degrees off");
        assert!(axis(&spot.pose, 1)[1] > 0.4, "its words stand upright");
    }
}

/// Two posters on two walls: each on its own.
#[test]
fn two_codes_side_by_side_have_each_its_place() {
    let near = poster("https://orbiters.cc/a", 0.4, at(35.0, 0.0, [-0.5, 0.0, -1.6]));
    let far = poster("https://example.org/b", 0.9, at(-10.0, 0.0, [0.7, 0.0, -3.2]));
    let found = look(&[near.clone(), far.clone()]);
    for (url, sign) in [("https://orbiters.cc/a", &near), ("https://example.org/b", &far)] {
        let spot = found.iter().find(|(u, _)| u == url).and_then(|(_, s)| *s).unwrap_or_else(|| panic!("{url} is placed"));
        let off = norm(sub(geometry::origin(&spot.pose), geometry::origin(&sign.pose)));
        assert!(off < 0.12, "{url}: {off:.3} m off");
    }
}

/// Text that is no link gets no mark; nothing in view gives nothing.
#[test]
fn only_links_are_marked() {
    assert!(look(&[poster("WIFI:S:somewhere;T:WPA;P:secret;;", 0.5, at(0.0, 0.0, [0.0, 0.0, -1.5]))]).is_empty());
    assert!(look(&[]).is_empty());
}

/// What is read stays within each eye's picture, the same size wherever the head is, and little of it.
#[test]
fn a_look_reads_the_middle_only() {
    for size in [[1620, 1800], [3168, 3456]] {
        let parts = areas(&views(&IDENTITY, &eyes(), [size; 2]));
        for [x, y, w, h] in parts {
            assert!(x + w <= size[0] && y + h <= size[1] && w > 0 && h > 0, "{x} {y} {w} {h} of {size:?}");
        }
        assert!((parts[0][2] * parts[0][3]) as f32 <= 0.32 * (size[0] * size[1]) as f32);
        assert_eq!(parts, areas(&views(&at(40.0, 10.0, [1.0, 1.6, 2.0]), &eyes(), [size; 2])));
    }
}

/// The recorded head nearest a picture's time, in the same world only.
#[cfg(windows)]
#[test]
fn a_picture_takes_the_head_of_its_time_and_world() {
    let now = Instant::now();
    let head = |x: f32| at(0.0, 0.0, [x, 0.0, 0.0]);
    let mut s = Shared { epoch: 7, ..Default::default() };
    s.heads.extend((0..5).map(|k| (now + Duration::from_millis(100 * k), head(k as f32), head(10.0 + k as f32))));
    assert_eq!(head_near(&s, 7, now + Duration::from_millis(230)), Some((head(2.0), head(12.0))));
    assert_eq!(head_near(&s, 6, now), None, "the world was begun again since");
}
