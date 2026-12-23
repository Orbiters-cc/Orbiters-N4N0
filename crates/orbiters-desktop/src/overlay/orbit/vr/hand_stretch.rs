//! The hand player's picture stretched by its two sides, as My Avatar's world video screen is (batch 1235, row 19; Toolkit, `HandScreenInstaller`: a
//! handle in the middle of each side, one hand carries, both stretch, each handle in its palm).
//!
//! The avatar's card itself has four widths and never stretches, and asked for another width it comes back before its owner. So the card stays in the
//! hand that carries it, and the picture over it grows or shrinks by its other side: nothing moves when a hand lets go. Only a picture made narrower than
//! its card asks for a smaller one. The width is kept for the next openings.

use crate::overlay::floating::space;
use orbiters_contracts::n4n0::player::WIDTHS;
use orbiters_openvr::Matrix34;
use std::path::PathBuf;

/// The narrowest and the widest picture (metres).
const WIDTH_M: [f32; 2] = [0.45, 2.0];
/// A hand takes a side this near its middle: a hand's breadth, from the tracked grip to the palm ([`super::hand_anchor::Anchor::local_grip`]'s own).
const REACH_M: f32 = 0.12;
/// Let go this near its card's own width, it is that width.
const SAME_M: f32 = 0.02;

/// The other hand's hold of the free side.
#[derive(Clone, Copy, Debug)]
struct Hold {
    hand: usize,
    /// Which way the free side lies (-1 left, 1 right), where the held side is, and how far past the free side the hand is, along the card.
    toward: f32,
    held: f32,
    past: f32,
}

#[derive(Default)]
pub struct Stretch {
    /// The width chosen (none: the card's own).
    kept: Option<f32>,
    /// Its middle, from the card's, along the card.
    offset: f32,
    hold: Option<Hold>,
    grips: [bool; 2],
    /// A grip closed at a side, still closed: it stretches once the other hand carries.
    ready: [bool; 2],
    size: Option<u8>,
    asked: Option<u8>,
    opened: bool,
    /// Where the width is kept (none: read nothing, write nothing).
    path: Option<PathBuf>,
}

/// The widest card no wider than the picture, or the narrowest there is.
fn card_for(width: f32) -> u8 {
    let by = |a: &usize, b: &usize| WIDTHS[*a].total_cmp(&WIDTHS[*b]);
    let fits = (0..WIDTHS.len()).filter(|i| WIDTHS[*i] <= width + 0.001).max_by(by);
    fits.or_else(|| (0..WIDTHS.len()).min_by(by)).unwrap_or(0) as u8
}

impl Stretch {
    pub fn load() -> Self {
        let path = orbiters_core::paths::local_data_root().join("hand-player-width.json");
        let kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<f32>(&b).ok()).filter(|w| (WIDTH_M[0]..=WIDTH_M[1]).contains(w));
        Self { kept, path: Some(path), ..Self::default() }
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let said = match self.kept {
            Some(w) => serde_json::to_vec(&w).map_err(std::io::Error::other).and_then(|b| std::fs::write(path, b)),
            None => std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        if let Err(e) = said {
            crate::overlay::vr_log::line(&format!("hand player: its width was not kept: {e}")); // i18n: not shown (diagnostics)
        }
    }

    pub fn width(&self, card: f32) -> f32 {
        self.kept.unwrap_or(card)
    }

    /// Where the picture is over its card at `card`.
    pub fn over(&self, card: &Matrix34) -> Matrix34 {
        space::offset(card, [self.offset, 0.0, 0.0])
    }

    pub fn held(&self) -> bool {
        self.hold.is_some()
    }

    /// The player closed: at its next opening the card is asked for the width kept.
    pub fn closed(&mut self) {
        *self = Self { kept: self.kept, path: self.path.take(), ..Self::default() };
    }

    /// The avatar's card is `size` now. The card to ask for, once an opening.
    pub fn card(&mut self, size: u8) -> Option<u8> {
        let changed = self.size.replace(size).is_some_and(|was| was != size);
        if changed {
            (self.offset, self.hold) = (0.0, None);
            // Another width chosen in VRChat's own menu is that width.
            if self.asked.take() != Some(size) && self.kept.is_some() {
                self.kept = None;
                self.save();
            }
        }
        if std::mem::replace(&mut self.opened, true) {
            return None;
        }
        let wanted = card_for(self.kept?);
        (wanted != size).then(|| { self.asked = Some(wanted); wanted })
    }

    /// The next width smaller (`step` -1) or larger (1) than the one shown.
    fn next(&self, size: u8, step: i32) -> Option<u8> {
        let now = self.width(*WIDTHS.get(size as usize)?);
        let of = |i: &usize| WIDTHS[*i];
        let mut all: Vec<usize> = (0..WIDTHS.len()).filter(|i| if step < 0 { of(i) < now - 0.01 } else { of(i) > now + 0.01 }).collect();
        all.sort_by(|a, b| of(a).total_cmp(&of(b)));
        if step < 0 { all.last() } else { all.first() }.map(|i| *i as u8)
    }

    pub fn can(&self, size: u8, step: i32) -> bool {
        self.next(size, step).is_some()
    }

    /// Smaller or Larger pressed: the card to ask for, if another.
    pub fn step(&mut self, size: u8, step: i32) -> Option<u8> {
        let next = self.next(size, step)?;
        self.kept = Some(WIDTHS[next as usize]);
        self.offset = 0.0;
        self.save();
        (next != size).then(|| { self.asked = Some(next); next })
    }

    /// A turn of the two hands: the card (`card` wide) at `at` is in `carrier`'s hand. The card to ask for, when the hands let the picture go narrower
    /// than it.
    pub fn turn(&mut self, grips: [Option<bool>; 2], hands: [Option<Matrix34>; 2], carrier: Option<usize>, at: Option<&Matrix34>, card: f32, size: u8) -> Option<u8> {
        let place = |h: usize| Some(space::position(&space::compose(&space::inverse(at?), &hands[h]?)));
        let half = self.width(card) / 2.0;
        for h in 0..2 {
            let Some(closed) = grips[h] else { continue };
            if closed && !self.grips[h] {
                self.ready[h] = place(h).is_some_and(|p| space::length([(p[0] - self.offset).abs() - half, p[1], p[2]]) <= REACH_M);
            } else if !closed {
                self.ready[h] = false;
            }
            self.grips[h] = closed;
        }
        if let Some(hold) = self.hold {
            if self.grips[hold.hand] && carrier == Some(1 - hold.hand) {
                if let Some(p) = place(hold.hand) {
                    let width = (hold.toward * (p[0] - hold.held) - hold.past).clamp(WIDTH_M[0], WIDTH_M[1]);
                    self.kept = Some(width);
                    self.offset = hold.held + hold.toward * width / 2.0;
                }
                return None;
            }
            return self.let_go(card, size);
        }
        let free = 1 - carrier?;
        let (carrying, other) = (place(carrier?)?, place(free)?);
        let toward = (other[0] - self.offset).signum();
        if self.ready[free] && (carrying[0] - self.offset).signum() != toward {
            self.hold = Some(Hold { hand: free, toward, held: self.offset - toward * half, past: toward * (other[0] - self.offset) - half });
            self.kept = Some(half * 2.0);
        }
        None
    }

    fn let_go(&mut self, card: f32, size: u8) -> Option<u8> {
        self.hold = None;
        self.ready = [false; 2];
        let width = self.width(card);
        if (width - card).abs() <= SAME_M {
            (self.kept, self.offset) = (Some(card), 0.0);
        }
        self.save();
        crate::overlay::vr_log::line(&format!("hand player: stretched to {width:.2} m over a card of {card:.2} m")); // i18n: not shown (a log's line)
        let wanted = card_for(self.width(card));
        (WIDTHS[wanted as usize] < card - 0.001 && wanted != size).then(|| { self.asked = Some(wanted); wanted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Option<Matrix34> {
        Some(Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.4]] })
    }

    const OPEN: [Option<bool>; 2] = [Some(false); 2];
    const LEFT: [Option<bool>; 2] = [Some(true), Some(false)];
    const BOTH: [Option<bool>; 2] = [Some(true); 2];

    fn edges(s: &Stretch, card: &Matrix34, wide: f32) -> [f32; 2] {
        let middle = space::position(&s.over(card))[0];
        [middle - s.width(wide) / 2.0, middle + s.width(wide) / 2.0]
    }

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    /// The left hand carries, the right takes the right side and pulls it: that side stays in its palm, the other where it is, and nothing moves as it is
    /// let go, wherever the carrying hand then goes.
    #[test]
    fn the_other_hand_stretches_it_and_it_stays_so() {
        let mut s = Stretch::default();
        assert_eq!(s.card(0), None);
        let card = at(0.0).unwrap();
        let mut turn = |s: &mut Stretch, grips, right: f32| s.turn(grips, [at(-0.33), at(right)], Some(0), Some(&card), 0.6, 0);
        assert_eq!(turn(&mut s, LEFT, 0.8), None);
        assert!(near(edges(&s, &card, 0.6), [-0.3, 0.3]));
        assert_eq!(turn(&mut s, LEFT, 0.35), None);
        assert_eq!(turn(&mut s, BOTH, 0.35), None);
        assert!(s.held() && near(edges(&s, &card, 0.6), [-0.3, 0.3]), "taking it moves nothing");
        for right in [0.4, 0.62, 0.55] {
            assert_eq!(turn(&mut s, BOTH, right), None);
            assert!(near(edges(&s, &card, 0.6), [-0.3, right - 0.05]), "{right}");
        }
        assert_eq!(turn(&mut s, LEFT, 0.55), None, "no other card: it would come back before the eyes");
        assert!(!s.held() && near(edges(&s, &card, 0.6), [-0.3, 0.5]));
        // Taken again at the side where it is now, and made narrow.
        assert_eq!(turn(&mut s, BOTH, 0.55), None);
        assert_eq!(turn(&mut s, BOTH, 0.35), None);
        assert!(near(edges(&s, &card, 0.6), [-0.3, 0.3]));
        turn(&mut s, LEFT, 0.35);
        assert_eq!((s.width(0.6), s.offset), (0.6, 0.0));
    }

    /// Narrower than its card, it asks for the widest that fits, and stays as wide as it was made on it; the next opening asks for the same.
    #[test]
    fn made_narrower_than_its_card_it_asks_for_a_smaller_one() {
        let mut s = Stretch::default();
        assert_eq!(s.card(2), None);
        let card = at(0.0).unwrap();
        for (grips, right) in [(LEFT, 0.45), (BOTH, 0.45), (BOTH, 0.25)] {
            assert_eq!(s.turn(grips, [at(-0.45), at(right)], Some(0), Some(&card), 0.9, 2), None);
        }
        assert_eq!(s.turn(LEFT, [at(-0.45), at(0.25)], Some(0), Some(&card), 0.9, 2), Some(0));
        assert_eq!(s.card(2), None, "not there yet");
        assert_eq!(s.card(0), None);
        assert!((s.width(0.6) - 0.7).abs() < 1e-4 && s.offset == 0.0);
        s.closed();
        assert_eq!(s.card(2), Some(0));
        assert_eq!(s.card(2), None, "asked once");
        assert_eq!(s.card(0), None);
        assert!((s.width(0.6) - 0.7).abs() < 1e-4);
        assert_eq!(s.card(3), None);
        assert_eq!(s.width(1.3), 1.3, "chosen in VRChat's menu");
    }

    #[test]
    fn smaller_and_larger_go_on_from_the_width_shown() {
        let mut s = Stretch { kept: Some(0.7), ..Default::default() };
        assert!(s.can(0, -1) && s.can(0, 1));
        assert_eq!(s.step(0, -1), None, "its card is that wide already");
        assert_eq!(s.width(0.6), 0.6);
        assert_eq!(s.step(0, 1), Some(2));
        assert_eq!(s.width(0.6), 0.9);
        let widest = Stretch { kept: Some(1.6), ..Default::default() };
        assert!(!widest.can(3, 1) && widest.can(3, -1));
    }

    /// A hand that closes elsewhere, one hand alone, and a card in no hand stretch nothing.
    #[test]
    fn only_two_hands_at_its_sides_stretch_it() {
        let card = at(0.0).unwrap();
        let cases = [(Some(0), 0.5, "away from it"), (None, 0.33, "in the room"), (Some(1), 0.33, "carried by the hand that closes")];
        for (carrier, right, what) in cases {
            let mut s = Stretch::default();
            s.card(0);
            for (grips, right) in [(OPEN, right), (BOTH, right), (BOTH, right + 0.3)] {
                assert_eq!(s.turn(grips, [at(-0.9), at(right)], carrier, Some(&card), 0.6, 0), None);
            }
            assert!(!s.held() && s.width(0.6) == 0.6, "{what}");
        }
    }
}
