//! Fingers pressing N4N0's parts (batch 1332): a fingertip that goes through the face of a part presses it there, without a trigger, and lets go on its
//! way back. While a finger is at a part it stands in for that hand's laser: the ray goes from the fingertip straight into the face and its trigger is the
//! touch itself, so a button, a row, a slider, a list dragged along and a key are pressed by the very code a laser presses them with.
//!
//! Never by accident: a press begins in front of the face, over the part, and goes through it. A hand that comes from behind, from beside it, or sweeps
//! along it presses nothing, one touch presses once, and a hand that holds the menu presses nothing with it.

use super::floating::space::{self, Hit, Quad, V3};
use orbiters_openvr::Matrix34;

/// A fingertip this near in front of a part is at it: the part shows it, and the laser steps aside.
pub const HOVER_M: f32 = 0.07;
/// So near when that hand's laser means another part: a hand resting before the keyboard goes on pointing at the page.
const HOVER_AIMING_M: f32 = 0.03;
/// It has to have been this far in front before it presses (again).
const ARM_M: f32 = 0.006;
/// And lets go this far in front.
const RELEASE_M: f32 = 0.010;
/// A key lets go as soon as the finger came back this far from its deepest, wherever that was: typing goes as fast as the finger.
const BACK_M: f32 = 0.015;
/// Deeper than this the hand went through, and touches no more.
const THROUGH_M: f32 = 0.12;
/// Going in, at least this much of the way is into the face: a hand that sweeps along it meant nothing.
const INTO: f32 = 0.2;
/// Past a part's edge it is still at it, when it was already.
const EDGE_M: f32 = 0.008;
/// A press stays where it went in until the finger has gone this far along the face: a finger never goes straight in.
const STEADY_M: f32 = 0.012;
/// From where the ray that stands in for the laser starts, in front of the face.
const RAY_M: f32 = 0.03;

/// A part a finger can touch.
#[derive(Clone, Copy, Debug)]
pub struct Face<K> {
    pub key: K,
    pub quad: Quad,
    /// A keyboard's: it lets go on the way back ([`BACK_M`]).
    pub keys: bool,
}

/// A finger at a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch<K> {
    pub key: K,
    /// In front of the face, pointing straight into it (its −Z), as a laser's tip.
    pub ray: Matrix34,
    /// How far in front of the face the fingertip is: below zero, past it.
    pub gap: f32,
    pub down: bool,
}

#[derive(Clone, Copy, Debug)]
struct Down<K> {
    key: K,
    deepest: f32,
    /// Where it went in, on the face, until it has gone along it.
    at: Option<[f32; 2]>,
}

/// One hand's finger from turn to turn.
#[derive(Clone, Copy, Debug)]
pub struct Finger<K> {
    /// The part it is at without touching it, where it was in that part's own space at the last turn, and whether a touch presses.
    near: Option<(K, V3, bool)>,
    down: Option<Down<K>>,
}

impl<K> Default for Finger<K> {
    fn default() -> Self {
        Self { near: None, down: None }
    }
}

impl<K: Copy + PartialEq> Finger<K> {
    /// A turn: the fingertip at `tip` (none: no hand, or one that holds something of ours), that hand's laser, and the parts there are for it.
    pub fn step(&mut self, tip: Option<V3>, laser: Option<(V3, V3)>, faces: &[Face<K>]) -> Option<Touch<K>> {
        let Some(tip) = tip.filter(|t| t.iter().all(|v| v.is_finite())) else {
            *self = Self::default();
            return None;
        };
        let local = |face: &Face<K>| space::apply(&space::inverse(&face.quad.transform), tip);
        if let Some(mut down) = self.down.take() {
            let Some(face) = faces.iter().find(|f| f.key == down.key) else {
                self.near = None;
                return None;
            };
            let at = local(face);
            let depth = -at[2];
            down.deepest = down.deepest.max(depth);
            if at[2] < RELEASE_M && depth < THROUGH_M && !(face.keys && down.deepest - depth > BACK_M) {
                let on = down.at.filter(|p| (at[0] - p[0]).hypot(at[1] - p[1]) < STEADY_M);
                down.at = on;
                self.down = Some(down);
                return Some(touch(face, on.map_or(at, |p| [p[0], p[1], at[2]]), true));
            }
            if depth >= THROUGH_M {
                return None;
            }
            // (Back in front, or not yet: until it is, no touch presses.)
            self.near = Some((face.key, at, at[2] > ARM_M));
            return Some(touch(face, at, false));
        }
        let was = self.near.take();
        // The nearest face in front of the finger that it is over; the one it was at, a little past its edges and its face.
        let (face, at) = faces
            .iter()
            .filter_map(|face| {
                let at = local(face);
                let same = was.is_some_and(|(key, _, _)| key == face.key);
                let margin = if same { EDGE_M } else { 0.0 };
                let over = at[0].abs() <= face.quad.width * 0.5 + margin && at[1].abs() <= face.quad.height * 0.5 + margin && face.quad.width > 0.0;
                let elsewhere = laser.is_some_and(|(from, way)| !means(face, from, way, faces));
                let reach = if elsewhere && !(same && at[2] < HOVER_AIMING_M) { HOVER_AIMING_M } else { HOVER_M };
                (over && at[2] < reach && (at[2] >= 0.0 || same && at[2] > -HOVER_M)).then_some((face, at))
            })
            .min_by(|(_, a), (_, b)| a[2].abs().total_cmp(&b[2].abs()))?;
        let (from, armed) = was.filter(|(key, _, _)| *key == face.key).map_or((at, false), |(_, from, armed)| (from, armed));
        if at[2] <= 0.0 {
            let into = from[2] - at[2];
            let along = (at[0] - from[0]).hypot(at[1] - from[1]);
            if !armed || into < INTO * along {
                // Along it, or not out since its last touch: it has to come back out first.
                self.near = Some((face.key, at, false));
                return Some(touch(face, at, false));
            }
            self.down = Some(Down { key: face.key, deepest: -at[2], at: Some([at[0], at[1]]) });
            return Some(touch(face, at, true));
        }
        self.near = Some((face.key, at, armed || at[2] > ARM_M));
        Some(touch(face, at, false))
    }

    /// Touching now.
    pub fn is_down(&self) -> bool {
        self.down.is_some()
    }

    /// At a part, or through its face.
    pub fn at(&self) -> Option<K> {
        self.down.map(|d| d.key).or(self.near.map(|(key, _, _)| key))
    }
}

/// Whether the laser means this face: it is the first it meets, or it meets none.
fn means<K: PartialEq>(face: &Face<K>, from: V3, way: V3, faces: &[Face<K>]) -> bool {
    let first = faces.iter().filter(|f| f.quad.width > 0.0).filter_map(|f| Some((f, f.quad.hit(from, way, 0.0)?))).min_by(|(_, a): &(_, Hit), (_, b)| a.distance.total_cmp(&b.distance));
    first.is_none_or(|(f, _)| f.key == face.key)
}

fn touch<K: Copy>(face: &Face<K>, at: V3, down: bool) -> Touch<K> {
    let mut ray = face.quad.transform;
    let from = space::apply(&ray, [at[0], at[1], RAY_M]);
    (0..3).for_each(|i| ray.m[i][3] = from[i]);
    Touch { key: face.key, ray, gap: at[2], down }
}

/// How wide the dot is that shows where the finger will touch, `gap` from the face: it closes in as the finger comes.
pub fn dot_width(gap: f32) -> f32 {
    let far = (gap / HOVER_M).clamp(0.0, 1.0);
    0.009 + 0.017 * far
}

#[cfg(test)]
mod tests;
