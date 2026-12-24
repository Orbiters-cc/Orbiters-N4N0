//! How a closing menu's hand moves it, for what flies off it. The picture lies in the menu's plane and goes with the hand, so what has come off
//! has to be drawn against that: it keeps the speed it had there as it came off, the air slows it, and the menu goes on without it. What the
//! shader is given is where each place of the picture has gone since, for a row of moments it may have come off at ([`Flow`]): all noughts for a
//! menu that is still or stands in the room, which so looks as it did before this.

use crate::space::{self, V3};
use orbiters_core::settings::ClosingEffect;
use orbiters_openvr::Matrix34;

/// How many moments, from the menu's closing to now, the shader is told of; between two of them it goes straight.
pub const MOMENTS: usize = 32;
/// The menu's own speed is taken over this long (seconds), its change of speed over a little more: tracking trembles.
const SPEED_OVER: f32 = 0.035;
const CHANGE_OVER: f32 = 0.06;
/// Faster than this (metres a second) counts as this: a pose that jumped is no swing.
const FASTEST: f32 = 3.0;
/// Flames lean by this much of the menu's speed (seconds) and of its change of speed (seconds squared), and at most this far, in units.
const LEAN: [f32; 2] = [0.14, 0.006];
const LEAN_MOST: f32 = 75.0;
/// A lean of about this many units is halved, and less hardly shows: tracking trembles, and a hand is never quite still.
const LEAN_FROM: f32 = 6.0;

/// How quickly the air slows what flies off, a second.
fn drag(effect: ClosingEffect) -> f32 {
    match effect {
        ClosingEffect::Dust => 9.0,
        _ => 14.0,
    }
}

/// What flies off lags by this many times the way the menu made without it: an ember lives a third of a second, too short for the bare way to show.
fn stream(effect: ClosingEffect) -> f32 {
    match effect {
        ClosingEffect::Fire => 1.6,
        _ => 1.0,
    }
}

/// How far what flies off may lag, in units: never quite reached, and within the room round the picture ([`super::layout::margin`]).
pub fn reach(effect: ClosingEffect) -> f32 {
    match effect {
        ClosingEffect::Dust => 120.0,
        _ => 180.0,
    }
}

/// What the shader is told of the menu's movement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flow {
    /// For each moment, first the closing, last now: how far a place of the picture that let go then is from its place now, right and down, as
    /// two rows to multiply (x, y, 1) with, in units from the target's middle.
    pub moved: [[f32; 4]; 2 * MOMENTS],
    /// Which way flames lean, in units; and the most a grain lags ([`reach`]).
    pub lean: [f32; 4],
}

impl Default for Flow {
    fn default() -> Self {
        Self { moved: [[0.0; 4]; 2 * MOMENTS], lean: [0.0, 0.0, 1.0, 0.0] }
    }
}

/// Three rows of four, as a pose; here also how fast each of its numbers changes.
type Rows = [[f32; 4]; 3];

#[derive(Clone, Copy, Debug)]
struct Mark {
    at: f32,
    pose: Rows,
    speed: Rows,
}

/// Where the plane was, since the menu closed.
#[derive(Clone, Debug, Default)]
pub struct Moves {
    marks: Vec<Mark>,
    /// How its speed changes, metres a second each second.
    change: V3,
}

impl Moves {
    /// The plane's middle is at `pose`, `at` seconds after the first one said.
    pub fn add(&mut self, at: f32, pose: &Matrix34) {
        let Some(last) = self.marks.last().copied() else {
            self.marks.push(Mark { at, pose: pose.m, speed: [[0.0; 4]; 3] });
            return;
        };
        let dt = at - last.at;
        if dt < 0.001 {
            // Twice in one turn: the later is where it is.
            if let Some(last) = self.marks.last_mut() {
                last.pose = pose.m;
            }
            return;
        }
        let mut now = each(&pose.m, &last.pose, |p, l| (p - l) / dt);
        let fast = space::length([now[0][3], now[1][3], now[2][3]]);
        if fast > FASTEST {
            now = now.map(|row| row.map(|v| v * FASTEST / fast));
        }
        // The first two poses say its speed as it closed: nothing to ease from.
        let k = if self.marks.len() == 1 { 1.0 } else { 1.0 - (-dt / SPEED_OVER).exp() };
        let speed = each(&last.speed, &now, |s, n| s + (n - s) * k);
        if self.marks.len() > 1 {
            let k = 1.0 - (-dt / CHANGE_OVER).exp();
            self.change = std::array::from_fn(|i| self.change[i] + ((speed[i][3] - last.speed[i][3]) / dt - self.change[i]) * k);
        }
        self.marks.push(Mark { at, pose: pose.m, speed });
    }

    fn when(&self, at: f32) -> Option<Mark> {
        let after = self.marks.partition_point(|m| m.at <= at);
        let (Some(a), Some(b)) = (self.marks.get(after.saturating_sub(1)), self.marks.get(after.min(self.marks.len().saturating_sub(1)))) else { return None };
        let k = if b.at > a.at { ((at - a.at) / (b.at - a.at)).clamp(0.0, 1.0) } else { 0.0 };
        let mix = |a: f32, b: f32| a + (b - a) * k;
        Some(Mark { at, pose: each(&a.pose, &b.pose, mix), speed: each(&a.speed, &b.speed, mix) })
    }

    /// What flies off now, the effect having begun at `began` (in [`Moves::add`]'s time), a unit being `unit_m` metres.
    pub fn flow(&self, effect: ClosingEffect, began: f32, unit_m: f32) -> Flow {
        let mut flow = Flow::default();
        flow.lean[2] = reach(effect);
        let Some(now) = self.marks.last() else { return flow };
        if self.marks.len() < 2 || unit_m <= 0.0 {
            return flow;
        }
        let back = space::inverse(&Matrix34 { m: now.pose });
        let (drag, stream) = (drag(effect), stream(effect));
        let long = (now.at - began).max(0.0);
        for n in 0..MOMENTS - 1 {
            let at = began + long * n as f32 / (MOMENTS - 1) as f32;
            let Some(then) = self.when(at) else { continue };
            let flew = (1.0 - (-drag * (now.at - at).max(0.0)).exp()) / drag;
            let there = Matrix34 { m: each(&then.pose, &then.speed, |p, s| p + s * flew) };
            let r = space::compose(&back, &there).m;
            let rows = [[r[0][0] - 1.0, -r[0][1], r[0][3] / unit_m, 0.0], [-r[1][0], r[1][1] - 1.0, -r[1][3] / unit_m, 0.0]];
            if rows.iter().flatten().all(|v| v.is_finite()) {
                (flow.moved[2 * n], flow.moved[2 * n + 1]) = (rows[0].map(|v| v * stream), rows[1].map(|v| v * stream));
            }
        }
        // The last moment is now: what lets go now has not moved.
        let along = |v: V3| {
            let v = space::rotate(&back, v);
            [v[0] / unit_m, -v[1] / unit_m]
        };
        let (speed, change) = (along([now.speed[0][3], now.speed[1][3], now.speed[2][3]]), along(self.change));
        let lean: [f32; 2] = std::array::from_fn(|i| -(speed[i] * LEAN[0] + change[i] * LEAN[1]));
        let far = lean[0].hypot(lean[1]);
        if far.is_finite() {
            let k = far / (far + LEAN_FROM) / (1.0 + (far / LEAN_MOST).powi(2)).sqrt();
            (flow.lean[0], flow.lean[1]) = (lean[0] * k, lean[1] * k);
        }
        flow
    }
}

fn each(a: &Rows, b: &Rows, f: impl Fn(f32, f32) -> f32) -> Rows {
    std::array::from_fn(|i| std::array::from_fn(|j| f(a[i][j], b[i][j])))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const UNIT: f32 = 0.0009;

    fn at(x: f32, y: f32) -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, -0.5]] }
    }

    /// A plane moved as `path` says, seen `hz` times a second for `long` seconds.
    pub fn moved(path: impl Fn(f32) -> Matrix34, hz: f32, long: f32) -> Moves {
        let mut moves = Moves::default();
        // It moved before it closed too.
        for n in -3..=(long * hz).round() as i32 {
            let t = n as f32 / hz;
            moves.add(t, &path(t));
        }
        moves
    }

    /// Where a place of the picture that let go at the row's moment `n` is now, as the shader reckons it.
    fn lag(flow: &Flow, n: usize, q: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| {
            let r = flow.moved[2 * n + i];
            r[0] * q[0] + r[1] * q[1] + r[2]
        })
    }

    #[test]
    fn a_menu_that_stands_still_or_in_the_room_moves_nothing() {
        for effect in [ClosingEffect::Fire, ClosingEffect::Dust] {
            let still = moved(|_| at(0.2, 1.1), 72.0, 0.5).flow(effect, 0.0, UNIT);
            assert!(still.moved.iter().flatten().chain(&still.lean[..2]).all(|v| v.abs() < 1e-3), "{still:?}");
            assert_eq!(Moves::default().flow(effect, 0.0, UNIT).moved, Flow::default().moved);
        }
    }

    /// It lags against the movement, less at first than the whole way back since it had the hand's speed, and what lets go now has not moved.
    #[test]
    fn what_let_go_streams_away_against_the_movement_whatever_the_rate() {
        for (way, sign) in [([0.6, 0.0], [-1.0, 0.0]), ([-0.6, 0.0], [1.0, 0.0]), ([0.0, 0.6], [0.0, 1.0]), ([0.0, -0.6], [0.0, -1.0])] {
            let mut seen = Vec::new();
            for hz in [17.0, 45.0, 72.0, 144.0] {
                let moves = moved(|t| at(way[0] * t, 1.1 + way[1] * t), hz, 0.5);
                let flow = moves.flow(ClosingEffect::Dust, 0.0, UNIT);
                let now = moves.marks.last().unwrap().at;
                let first = lag(&flow, 0, [100.0, -50.0]);
                // Left alone it would lag by the whole of the way less what the air let it keep.
                let whole = 0.6 * (now - (1.0 - (-9.0 * now).exp()) / 9.0) / UNIT;
                for i in 0..2 {
                    assert!((first[i] - sign[i] * whole).abs() < whole * 0.02, "{way:?} at {hz} Hz: {first:?}, {whole}");
                    assert!(sign[i] == 0.0 || (flow.lean[i] * sign[i] > 20.0 && flow.lean[i].abs() < LEAN_MOST), "flames lean the same way: {:?}", flow.lean);
                }
                assert_eq!(lag(&flow, MOMENTS - 1, [100.0, -50.0]), [0.0; 2]);
                let mid = lag(&flow, MOMENTS / 2, [0.0; 2]);
                assert!(mid[0].hypot(mid[1]) < first[0].hypot(first[1]) * 0.75);
                seen.push(first[0].hypot(first[1]) / now);
            }
        }
    }

    #[test]
    fn a_turn_leaves_the_far_side_behind_more_than_the_near_one() {
        // About a point 300 units left of the picture's middle, 90 degrees a second, counterclockwise.
        let moves = moved(
            |t| {
                let (s, c) = (1.57 * t).sin_cos();
                let far = 300.0 * UNIT;
                Matrix34 { m: [[c, -s, 0.0, far * c], [s, c, 0.0, far * s], [0.0, 0.0, 1.0, 0.0]] }
            },
            72.0,
            0.4,
        );
        let flow = moves.flow(ClosingEffect::Dust, 0.0, UNIT);
        let (near, far) = (lag(&flow, 0, [-280.0, 0.0]), lag(&flow, 0, [300.0, 0.0]));
        assert!(far[1] > 100.0 && near[1].abs() < 15.0, "the far side went up, its dust stays below: {near:?} {far:?}");
    }

    /// Tracking trembles by a fraction of a millimetre, and a pose may jump: neither shows.
    #[test]
    fn trembling_and_a_jump_are_bounded() {
        let mut chance = 7u32;
        let mut tremble = || {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (chance >> 16) as f32 / 65535.0 - 0.5
        };
        let mut moves = Moves::default();
        for n in 0..36 {
            moves.add(n as f32 / 72.0, &at(tremble() * 0.0006, 1.0 + tremble() * 0.0006));
            let flow = moves.flow(ClosingEffect::Dust, 0.0, UNIT);
            for n in 0..MOMENTS {
                let l = lag(&flow, n, [200.0, 200.0]);
                assert!(l[0].hypot(l[1]) < 4.0, "{l:?}");
            }
            assert!(flow.lean[0].hypot(flow.lean[1]) < 5.0, "{:?}", flow.lean);
        }
        moves.add(0.51, &at(4.0, 1.0));
        let flow = moves.flow(ClosingEffect::Fire, 0.0, UNIT);
        assert!(flow.moved.iter().flatten().all(|v| v.is_finite()) && flow.lean[0].hypot(flow.lean[1]) <= LEAN_MOST);
    }
}
