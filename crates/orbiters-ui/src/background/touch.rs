//! What the pointer does over a background that answers it (the koi's pond, the rain's mist, the dotted gas): where it is,
//! the places it went by and where it was pressed, each with its age. Kept only while the background moves: at rest nothing is
//! noted and nothing asks for a frame.

use egui::{Context, Pos2, Rect};

/// How many places a shader is told of (`alive_common.wgsl`, `finish_common.wgsl`).
pub const PLACES: usize = 16;
/// The last of them are presses, so that moving the pointer never pushes one out.
const PRESSES: usize = 6;
const WAKES: usize = PLACES - PRESSES;
/// Older than this, a place shows nowhere.
const FORGOTTEN: f64 = 10.0;
/// The pointer leaves a place behind after this far (of the window's height) and this long.
const FAR: f32 = 0.012;
const OFTEN: f64 = 0.06;
/// How long the pointer's own light takes to come and go.
const EASE: f64 = 0.25;
/// A place that is none.
const NONE: [f32; 4] = [0.0, 0.0, -1.0, 0.0];

/// The pointer as a shader is told of it. Lengths are in window heights, from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    pub at: [f32; 2],
    /// How much it is there, 0 to 1.
    pub here: f32,
    /// Place, age in seconds (negative: none), strength (1: a press).
    pub places: [[f32; 4]; PLACES],
}

impl Hand {
    pub const NONE: Hand = Hand { at: [0.0; 2], here: 0.0, places: [NONE; PLACES] };
}

/// Follows the pointer over one background.
#[derive(Default)]
pub struct Touching {
    places: [Option<([f32; 2], f64)>; PLACES],
    next_wake: usize,
    next_press: usize,
    left_at: Option<([f32; 2], f64)>,
    at: [f32; 2],
    here: f32,
    last: Option<f64>,
}

impl Touching {
    /// What the pointer does over `rect` in this frame; `on`: the background moves.
    pub fn follow(&mut self, ctx: &Context, rect: Rect, now: f64, on: bool) -> Hand {
        let (hover, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
        // A press on a button is the button's; one on the page itself (which only scrolls) is the background's too.
        let taken = pressed && {
            let under: Vec<egui::Id> = ctx.interaction_snapshot(|i| i.hovered.iter().copied().collect());
            under.into_iter().any(|id| ctx.read_response(id).is_some_and(|r| r.sense.senses_click()))
        };
        self.step(hover.filter(|p| rect.contains(*p)), pressed && !taken, rect, now, on)
    }

    fn step(&mut self, pointer: Option<Pos2>, pressed: bool, rect: Rect, now: f64, on: bool) -> Hand {
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last = Some(now);
        let pointer = pointer.filter(|_| on).map(|p| [(p.x - rect.left()) / rect.height().max(1.0), (p.y - rect.top()) / rect.height().max(1.0)]);
        let goal = if pointer.is_some() { 1.0 } else { 0.0 };
        self.here += (goal - self.here) * (1.0 - (-dt / EASE).exp()) as f32;
        match pointer {
            Some(at) => {
                self.at = at;
                if pressed {
                    self.places[WAKES + self.next_press] = Some((at, now));
                    self.next_press = (self.next_press + 1) % PRESSES;
                }
                let moved = self.left_at.is_none_or(|(l, t)| (l[0] - at[0]).hypot(l[1] - at[1]) > FAR && now - t > OFTEN);
                if moved {
                    // (Where it comes in it has not gone by yet.)
                    if self.left_at.is_some() {
                        self.places[self.next_wake] = Some((at, now));
                        self.next_wake = (self.next_wake + 1) % WAKES;
                    }
                    self.left_at = Some((at, now));
                }
            }
            None => self.left_at = None,
        }
        let places = std::array::from_fn(|i| match self.places[i] {
            Some((at, born)) if (0.0..FORGOTTEN).contains(&(now - born)) => [at[0], at[1], (now - born) as f32, if i >= WAKES { 1.0 } else { 0.6 }],
            _ => NONE,
        });
        Hand { at: self.at, here: self.here, places }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    /// A moving pointer never pushes out a press, a resting one leaves nothing, and a background at rest notes nothing.
    #[test]
    fn presses_outlive_the_pointer_s_way_and_rest_notes_nothing() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 400.0));
        let mut t = Touching::default();
        t.step(Some(pos2(300.0, 250.0)), true, rect, 0.0, true);
        let mut hand = Hand::NONE;
        for i in 1..60 {
            hand = t.step(Some(pos2(300.0 + 8.0 * i as f32, 250.0)), false, rect, 0.1 * f64::from(i), true);
        }
        let presses: Vec<_> = hand.places.iter().filter(|p| p[2] >= 0.0 && p[3] == 1.0).collect();
        assert_eq!(presses.len(), 1);
        assert!((presses[0][0] - 0.5).abs() < 1e-5 && (presses[0][1] - 0.5).abs() < 1e-5 && (presses[0][2] - 5.9).abs() < 1e-3, "{presses:?}");
        assert_eq!(hand.places.iter().filter(|p| p[2] >= 0.0 && p[3] < 1.0).count(), WAKES);
        // Held still, then at rest with the pointer moving and pressing: what there was ages out and nothing comes.
        for i in 0..120 {
            hand = t.step(Some(pos2(200.0 + 5.0 * i as f32, 200.0)), i == 5, rect, 6.0 + 0.1 * f64::from(i), false);
        }
        assert_eq!(hand.places, [NONE; PLACES]);
        assert!(hand.here < 0.01);
    }
}
