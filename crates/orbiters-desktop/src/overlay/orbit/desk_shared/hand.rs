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

    pub fn bounds(&self, client: Vec2) -> Option<Rect> {
        let mut r = Rect::NOTHING;
        for [x, y] in self.corners {
            r.extend_with(pos2(x, y));
        }
        let r = Rect::from_min_max(r.min.floor(), r.max.ceil()).intersect(Rect::from_min_size(Pos2::ZERO, client));
        (r.width() >= 2. && r.height() >= 2.).then_some(r)
    }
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

    #[test]
    fn only_the_requested_card_in_game_pixels_then_fade_and_reacquire() {
        let mut image = Luma::new(720, 480);
        let card = Homography([480., 25., 110., -18., 270., 90., 0.06, 0.02, 1.]);
        quad5::draw_card(&mut image, &card, Some(72), None);
        let target = Target { session: 1, window: 10, tag: Some(72), client: egui::vec2(1440., 960.) };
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
