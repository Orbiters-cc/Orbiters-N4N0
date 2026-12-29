//! A desktop card is a perspective transform in the game's own pixels.
//! There is no head pose or controller to carry it after losing the marks.
use crate::hand_player::{light, quad5};
use egui::{pos2, Pos2, Rect, Vec2};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub session: u64,
    pub window: u32,
    pub tag: Option<u8>,
    pub client: Vec2,
    /// To write down where it is, not to show anything on it: the card of a world that shares no video counts too (an avatar shows it by itself), and
    /// nothing is held still.
    pub recording: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub corners: [[f32; 2]; 4],
    pub room: Option<[f32; 3]>,
}

impl Card {
    pub fn find(target: Target, image: &quad5::Luma, bgra: &[u8], stride: usize) -> Option<Self> {
        let found = quad5::find_near_or_far(image, 4, 8)
            .into_iter()
            .find(|f| !f.no_world_video && f.marks_found() >= 4 && target.tag.map_or(f.local, |id| !f.local && f.id == id))?;
        let corners = found.corners();
        let room = light::sample_strided(bgra, image.width, image.height, stride, corners).map(|[b, g, r]| [r, g, b]);
        let corners = corners.map(|[x, y]| [x * target.client.x / image.width as f32, y * target.client.y / image.height as f32]);
        if corners.iter().flatten().any(|p| !p.is_finite()) {
            return None;
        }
        Some(Self { corners, room })
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    /// The card's place in the window with `rim` of its width more on every side, as the projection from the window's pixels to the picture that lies
    /// there (0 to 1 each way), its rows; the last one is above 0 on the card's side of the horizon.
    pub fn from_window(&self, rim: f32) -> Option<[[f32; 3]; 3]> {
        let (x, y) = (f64::from(rim), f64::from(rim * quad5::card::ASPECT));
        let on_card = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let card = quad5::Homography::from_points(&on_card, &self.corners.map(|c| c.map(f64::from)))?;
        let wider = [[-x, -y], [1. + x, -y], [1. + x, 1. + y], [-x, 1. + y]].map(|p| card.apply(p));
        let [a, b, c, d, e, f, g, h, i] = quad5::Homography::from_points(&wider, &on_card)?.0;
        // The same projection with its middle in front.
        let [mx, my] = card.apply([0.5, 0.5]);
        let near = g * mx + h * my + i;
        if !near.is_finite() || near.abs() < 1e-9 {
            return None;
        }
        Some([[a, b, c], [d, e, f], [g, h, i]].map(|row| row.map(|v| (v / near) as f32)))
    }

    pub fn bounds(&self, client: Vec2) -> Option<Rect> {
        let mut r = Rect::NOTHING;
        for [x, y] in self.corners {
            r.extend_with(pos2(x, y));
        }
        let r = Rect::from_min_max(r.min.floor(), r.max.ceil()).intersect(Rect::from_min_size(Pos2::ZERO, client));
        (r.width() >= 2. && r.height() >= 2.).then_some(r)
    }
}

/// The card followed from one picture of the window to the next by its marks: once found, only its surroundings are read, not the whole window.
/// Everything here is in the pixels of the picture read, `size`, which may be smaller than the window.
#[derive(Default)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub struct Follow {
    at: Option<Followed>,
}

struct Followed {
    target: Target,
    card: quad5::Homography,
    id: u8,
    /// Pictures since its tag was last read: its marks alone are anybody's.
    unread: u32,
    said: Card,
}

/// The marks are looked for this far from where they were, in the card's height.
const REACH: f32 = 0.2;
/// Read around the card, in its height: the reach, and the ring of a mark that far away.
const AROUND: f32 = 0.3;
/// The tag is read again after this many pictures, and the card is given up when it cannot be for this many more.
const TAG_EVERY: u32 = 60;
const TAG_WITHIN: u32 = 120;
/// Corners that all moved less than this (the window's pixels) did not move: a mark's place is read to a fraction of a pixel, and trembles by it.
const STILL: f32 = 0.6;

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Follow {
    pub fn found(&self) -> bool {
        self.at.is_some()
    }

    fn corners(card: &quad5::Homography) -> [[f32; 2]; 4] {
        [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|p| card.apply(p).map(|v| v as f32))
    }

    /// The part of a picture of `size` to read for `target`: left, top, width, height.
    pub fn part(&mut self, target: Target, size: [usize; 2]) -> [usize; 4] {
        self.at.take_if(|f| f.target != target);
        let Some(f) = &self.at else { return [0, 0, size[0], size[1]] };
        let corners = Self::corners(&f.card);
        let more = AROUND * (corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]) + 8.;
        let span = |axis: usize| {
            let (low, high) = corners.iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c[axis]), h.max(c[axis])));
            let (from, to) = ((low - more).max(0.) as usize, ((high + more).max(0.) as usize).min(size[axis]));
            (from, to.saturating_sub(from))
        };
        let ((x, w), (y, h)) = (span(0), span(1));
        if w < 64 || h < 64 {
            self.at = None;
            return [0, 0, size[0], size[1]];
        }
        [x, y, w, h]
    }

    /// The card in the part of the picture [`Self::part`] asked for (BGRA, rows `stride` bytes apart), in the window's pixels.
    pub fn read(&mut self, target: Target, size: [usize; 2], [x, y, w, h]: [usize; 4], bgra: &[u8], stride: usize) -> Option<Card> {
        if w < 64 || h < 64 || stride < w * 4 || bgra.len() < stride.checked_mul(h - 1)?.checked_add(w * 4)? {
            return None;
        }
        let mut image = quad5::Luma::new(w, h);
        for (row, out) in bgra.chunks(stride).zip(image.pixels.chunks_exact_mut(w)) {
            for (px, l) in row.chunks_exact(4).zip(out) {
                *l = ((u32::from(px[0]) * 19 + u32::from(px[1]) * 183 + u32::from(px[2]) * 54) >> 8) as u8;
            }
        }
        let (dx, dy) = (x as f64, y as f64);
        let tagged = |image: &quad5::Luma| {
            quad5::find_near_or_far(image, 4, 8).into_iter().find(|f| {
                let its = if f.no_world_video { target.recording } else { target.tag.map_or(f.local, |id| !f.local && f.id == id) };
                its && f.marks_found() >= 4
            })
        };
        let followed = self.at.take().filter(|f| f.target == target);
        let (found, unread) = match &followed {
            None => (tagged(&image)?, 0),
            Some(was) => {
                let prior = moved(&was.card, -dx, -dy);
                let corners = Self::corners(&prior);
                let tall = (corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]);
                match (was.unread >= TAG_EVERY).then(|| tagged(&image)).flatten() {
                    Some(found) => (found, 0),
                    None if was.unread >= TAG_EVERY + TAG_WITHIN => return None,
                    None => (quad5::track(&image, &prior, was.id, (tall * REACH).max(12.))?, was.unread + 1),
                }
            }
        };
        let room = light::sample_strided(bgra, w, h, stride, found.corners()).map(|[b, g, r]| [r, g, b]);
        let card = moved(&found.card, dx, dy);
        let corners = Self::corners(&card).map(|[px, py]| [px * target.client.x / size[0] as f32, py * target.client.y / size[1] as f32]);
        if corners.iter().flatten().any(|p| !p.is_finite()) {
            return None;
        }
        let still = followed.filter(|_| !target.recording).map(|f| f.said.corners).filter(|was| was.iter().flatten().zip(corners.iter().flatten()).all(|(a, b)| (a - b).abs() < STILL));
        let said = Card { corners: still.unwrap_or(corners), room };
        self.at = Some(Followed { target, card, id: found.id, unread, said });
        Some(said)
    }
}

/// `card` seen from a picture whose corner lies elsewhere: all of it `dx`, `dy` further.
fn moved(card: &quad5::Homography, dx: f64, dy: f64) -> quad5::Homography {
    let [a, b, c, d, e, f, g, h, i] = card.0;
    quad5::Homography([a + dx * g, b + dx * h, c + dx * i, d + dy * g, e + dy * h, f + dy * i, g, h, i])
}

#[derive(Default)]
pub struct Screen {
    last: Option<(Card, Instant, Instant)>,
}

// The headset's hand_anchor::opacity timings, without controller extrapolation.
const REVEAL: Duration = Duration::from_millis(45);
const CONFIRM: Duration = Duration::from_millis(320);
const FADE: Duration = Duration::from_millis(155);

impl Screen {
    pub fn seen(&mut self, card: Card, at: Instant) {
        let first = self.last.filter(|(_, _, last)| at.saturating_duration_since(*last) < CONFIRM + FADE).map_or(at, |(_, first, _)| first);
        self.last = Some((card, first, at));
    }

    pub fn visible(&self, now: Instant) -> Option<(Card, u8)> {
        let (card, first, last) = self.last?;
        let incoming = (now.saturating_duration_since(first).as_secs_f32() / REVEAL.as_secs_f32()).min(1.);
        let loss = now.saturating_duration_since(last).saturating_sub(CONFIRM);
        let alpha = (255. * incoming * (1. - loss.as_secs_f32() / FADE.as_secs_f32())).round() as u8;
        (alpha > 0).then_some((card, alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quad5::{Homography, Luma};

    fn bgra(image: &Luma) -> Vec<u8> {
        image.pixels.iter().flat_map(|l| [*l, *l, *l, 255]).collect()
    }

    /// The part a look asks for, cut out of the whole picture as the graphics card gives it: rows with room at their end.
    fn cut(whole: &[u8], size: [usize; 2], [x, y, w, h]: [usize; 4]) -> (Vec<u8>, usize) {
        let stride = w * 4 + 64;
        let mut out = vec![0; stride * h];
        for row in 0..h {
            let from = ((y + row) * size[0] + x) * 4;
            out[row * stride..][..w * 4].copy_from_slice(&whole[from..from + w * 4]);
        }
        (out, stride)
    }

    /// A made-up walk: the card sways, tilts and comes nearer, and is found within 2 of the window's pixels in every picture, from its surroundings alone.
    #[test]
    fn a_swaying_card_is_followed_from_its_surroundings_alone() {
        let size = [1280, 720];
        let target = Target { session: 1, window: 10, tag: Some(72), client: egui::vec2(2560., 1440.), recording: false };
        let mut follow = Follow::default();
        let mut least = usize::MAX;
        for n in 0..90 {
            let t = n as f64 / 60.;
            let (sway, bob, near) = (40. * (t * 6.).sin(), 18. * (t * 12.).sin(), 1. + 0.1 * (t * 3.).sin());
            let truth = Homography([640. * near, 14., 300. + sway, 6. * (t * 5.).cos(), 360. * near, 210. + bob, 0.03 * (t * 4.).sin(), 0.02, 1.]);
            let mut image = Luma::new(size[0], size[1]);
            image.pixels.fill(90);
            quad5::draw_card(&mut image, &truth, Some(72), None);
            let part = follow.part(target, size);
            if n > 0 {
                least = least.min(size[0] * size[1] - part[2] * part[3]);
            }
            let (bytes, stride) = cut(&bgra(&image), size, part);
            let card = follow.read(target, size, part, &bytes, stride).unwrap_or_else(|| panic!("lost at picture {n}"));
            for (corner, uv) in card.corners.into_iter().zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]) {
                let at = truth.apply(uv);
                let off = (f64::from(corner[0]) - 2. * at[0]).hypot(f64::from(corner[1]) - 2. * at[1]);
                assert!(off < 2., "{off} pixels off at picture {n}");
            }
        }
        assert!(least > size[0] * size[1] / 4, "the whole window is read only to find it");
    }

    /// Marks alone are anybody's: a card whose tag turned into another's is given up, and one of the marks hidden loses it at once.
    #[test]
    fn a_card_that_became_another_s_or_lost_a_mark_is_not_followed() {
        let size = [1280, 720];
        let target = Target { session: 1, window: 10, tag: Some(72), client: egui::vec2(1280., 720.), recording: false };
        let place = Homography([640., 0., 300., 0., 360., 200., 0., 0., 1.]);
        let drawn = |id| {
            let mut image = Luma::new(size[0], size[1]);
            image.pixels.fill(90);
            quad5::draw_card(&mut image, &place, Some(id), None);
            image
        };
        let read = |follow: &mut Follow, image: &Luma| {
            let part = follow.part(target, size);
            let (bytes, stride) = cut(&bgra(image), size, part);
            follow.read(target, size, part, &bytes, stride)
        };
        let (own, other) = (drawn(72), drawn(9));
        let mut follow = Follow::default();
        assert!(read(&mut follow, &other).is_none());
        assert!(read(&mut follow, &own).is_some());
        let kept = (0..400).take_while(|_| read(&mut follow, &other).is_some()).count();
        assert!((TAG_EVERY as usize..400).contains(&kept), "{kept}");
        assert!(read(&mut follow, &own).is_some());
        let mut hidden = own.clone();
        for y in 200..270 {
            hidden.pixels[y * size[0] + 300..][..70].fill(90);
        }
        assert!(read(&mut follow, &hidden).is_none() && !follow.found());
        // Another window or another video: nothing is taken over from the one before.
        assert!(read(&mut follow, &own).is_some());
        assert_eq!(follow.part(Target { session: 2, ..target }, size), [0, 0, 1280, 720]);
    }

    /// Without a video the avatar shows its owner the card of a world that shares none. Our picture never goes on that one, and a recording follows it, with
    /// the small movements the picture holds still.
    #[test]
    fn a_recording_follows_the_card_of_a_world_without_video_and_holds_nothing_still() {
        let size = [1280, 720];
        let shown = Target { session: 1, window: 10, tag: None, client: egui::vec2(1280., 720.), recording: false };
        let recording = Target { recording: true, ..shown };
        let look = |follow: &mut Follow, target, left: f64, tag| {
            let mut image = Luma::new(size[0], size[1]);
            image.pixels.fill(90);
            quad5::draw_card_tag(&mut image, &Homography([640., 0., left, 0., 360., 200., 0., 0., 1.]), Some(tag), None);
            let part = follow.part(target, size);
            let (bytes, stride) = cut(&bgra(&image), size, part);
            follow.read(target, size, part, &bytes, stride)
        };
        assert!(look(&mut Follow::default(), shown, 300., quad5::NO_WORLD_VIDEO_BITS).is_none());
        let small_step = |target, tag| {
            let mut follow = Follow::default();
            let before = look(&mut follow, target, 300., tag).unwrap().corners[0][0];
            look(&mut follow, target, 300.4, tag).unwrap().corners[0][0] - before
        };
        let own = quad5::tag_bits(0) ^ u32::from(orbiters_n4n0::player::LOCAL_MASK[1]);
        assert_eq!(small_step(shown, own), 0.);
        let step = small_step(recording, quad5::NO_WORLD_VIDEO_BITS);
        assert!((0.2..0.6).contains(&step), "{step}");
    }

    #[test]
    fn a_pixel_of_the_window_finds_its_place_on_the_screen() {
        let card = Card { corners: [[40., 20.], [240., 40.], [230., 140.], [60., 120.]], room: None };
        let at = |rows: [[f32; 3]; 3], [x, y]: [f32; 2]| {
            let [u, v, near] = rows.map(|r| r[0] * x + r[1] * y + r[2]);
            (near > 0.).then_some([u / near, v / near])
        };
        let exact = card.from_window(0.).unwrap();
        for (corner, want) in card.corners.into_iter().zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]) {
            let got = at(exact, corner).unwrap();
            assert!((got[0] - want[0] as f32).abs() < 1e-3 && (got[1] - want[1] as f32).abs() < 1e-3, "{got:?}");
        }
        // A rim: the corners of the card lie inside the picture.
        let wider = card.from_window(0.02).unwrap();
        let [u, v] = at(wider, card.corners[0]).unwrap();
        assert!((0.01..0.03).contains(&u) && (0.02..0.05).contains(&v), "{u} {v}");
        assert!(Card { corners: [[5., 5.]; 4], room: None }.from_window(0.).is_none());
    }

    #[test]
    fn only_the_requested_card_in_game_pixels_then_fade_and_reacquire() {
        let mut image = Luma::new(720, 480);
        let card = Homography([480., 25., 110., -18., 270., 90., 0.06, 0.02, 1.]);
        quad5::draw_card(&mut image, &card, Some(72), None);
        let target = Target { session: 1, window: 10, tag: Some(72), client: egui::vec2(1440., 960.), recording: false };
        for tag in [None, Some(0), Some(71)] {
            assert!(Card::find(Target { tag, ..target }, &image, &[], 0).is_none());
        }
        let found = Card::find(target, &image, &[], 0).unwrap();
        for (corner, uv) in found.corners.into_iter().zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]) {
            let at = card.apply(uv);
            for c in 0..2 {
                assert!((corner[c] as f64 - 2. * at[c]).abs() < 5.);
            }
        }
        let local = quad5::tag_bits(0) ^ u32::from(orbiters_n4n0::player::LOCAL_MASK[1]);
        quad5::draw_card_tag(&mut image, &card, Some(local), None);
        assert!(Card::find(Target { tag: None, ..target }, &image, &[], 0).is_some());
        assert!(Card::find(Target { tag: Some(0), ..target }, &image, &[], 0).is_none());
        let mut screen = Screen::default();
        let t = Instant::now();
        screen.seen(found, t);
        let opacity = |ms| screen.visible(t + Duration::from_millis(ms)).map_or(0, |(_, a)| a);
        assert_eq!([opacity(0), opacity(45), opacity(320), opacity(475)], [0, 255, 255, 0]);
        assert!((110..150).contains(&opacity(400)));
        screen.seen(found, t + Duration::from_secs(1));
        assert!(screen.visible(t + Duration::from_secs(1)).is_none());
    }
}
