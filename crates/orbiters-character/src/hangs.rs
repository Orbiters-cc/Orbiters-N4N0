//! The cards that hang beside the character, as it knows them: the page's own ([`crate::ctx::Around::cards`]) as they come and go
//! and move about, without a jerk, or two of its own where the page gives none ([`crate::acts`] draws those).
use crate::ctx::Card;
use crate::measure::Body;
use glam::Vec2;

#[derive(Clone, Copy, Debug, Default)]
pub struct Hangs {
    /// The one at its shoulder and the one at its hip: the same one, if the page has only that.
    pub top: Card,
    pub low: Card,
    /// How many the page gives.
    pub given: usize,
    /// How much its own two are there.
    pub own: f32,
    known: bool,
}

impl Hangs {
    /// Its own, beside the edge of its lane.
    pub fn stand_ins(edge: f32, b: &Body) -> [Card; 2] {
        let k = b.shoulders / Body::REFERENCE.shoulders;
        let card = |y: f32, w: f32, h: f32| Card { mid: Vec2::new(edge - 0.045 - w, y * k), half: Vec2::new(w, h), most: 6.0 };
        [card(1.60, 0.36, 0.29), card(0.97, 0.38, 0.14)]
    }

    pub fn step(&mut self, cards: &[Card], edge: f32, b: &Body, dt: f32) {
        self.given = cards.len();
        let want = match cards {
            [] => Self::stand_ins(edge, b),
            [a] => [*a, *a],
            [a, b, ..] => [*a, *b],
        };
        let own = if cards.is_empty() { 1.0 } else { 0.0 };
        if !self.known {
            (self.top, self.low, self.own, self.known) = (want[0], want[1], own, true);
            return;
        }
        let k = 1.0 - (-dt * 12.0).exp();
        for (c, w) in [(&mut self.top, want[0]), (&mut self.low, want[1])] {
            c.mid = c.mid.lerp(w.mid, k);
            c.half = c.half.lerp(w.half, k);
            c.most += (w.most - c.most) * k;
        }
        self.own += (own - self.own).clamp(-dt / 0.3, dt / 0.3);
    }
}
