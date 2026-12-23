//! A tracking system whose whole space moved at once (batch 1235): a headset recentred or given another floor, base stations that
//! settled anew. Told from people by three things together: it is faster than a body, everything of that system goes along as one
//! piece, and nothing of the other system goes with it.
//!
//! Both systems know which way is down, so a jump is a turn about the vertical and a step. Where nothing was seen while it
//! happened (a headset taken off and put on again), how far it went cannot be known from the devices themselves; that it did is
//! told from trackers that were on the body and are suddenly nowhere near the head.

use crate::calibrate::{angle, exp, length, quat_mul, rotate, sub, turn, Rigid, Seen};
use crate::lineup::{Device, Kind};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    /// The headset's system, or the other one.
    pub home: bool,
    /// Where a place of that system is after it, from where it was.
    pub by: Rigid,
    /// How far things around the person went, in metres.
    pub metres: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Noticed {
    Jump(Jump),
    /// It moved while the headset was not seen: nobody knows how far.
    Adrift,
}

/// Off from where a device was going by this much between two readings: no head or hand does it. Metres, radians.
const LEAP: f64 = 0.12;
const LEAP_TURN: f64 = 0.30;
/// The headset alone says it: more is asked.
const ALONE: f64 = 0.25;
const ALONE_TURN: f64 = 0.55;
/// Trackers that all agree say a smaller one.
const TOGETHER: f64 = 0.05;
const TOGETHER_TURN: f64 = 0.09;
/// Devices of one piece part by no more than this.
const ONE_PIECE: f64 = 0.06;
const ONE_PIECE_TURN: f64 = 0.10;
/// A longer gap says nothing of a leap.
const GAP: f64 = 0.12;
/// It must last this long: a tracker that loses itself for a moment comes back.
const LASTS: f64 = 0.25;
/// The headset not seen for this long may be somewhere else after.
const AWAY: f64 = 1.0;
/// Trackers on a body are this close to under the head, and no longer so once it jumped.
const ON_BODY: f64 = 0.75;
const OFF_BODY: f64 = 1.1;

#[derive(Clone, Copy)]
struct Track {
    seen: [Option<Seen>; 2],
    /// Where it was going, and where it is instead.
    leap: Option<(f64, Rigid, Rigid)>,
}

struct Waiting {
    at: f64,
    jump: Jump,
    /// Where each device of it was going to be, and where it went.
    parts: Vec<(u32, Rigid, Rigid)>,
}

#[derive(Default)]
pub struct Watch {
    tracks: HashMap<u32, Track>,
    waiting: Option<Waiting>,
    /// The headset was last seen then, and whether the trackers were on the body.
    head: Option<f64>,
    on_body: bool,
    back: Option<f64>,
}

/// The turn about the vertical in `q`.
fn level(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[2] * q[2]).sqrt();
    if n < 1e-9 { [1.0, 0.0, 0.0, 0.0] } else { [q[0] / n, 0.0, q[2] / n, 0.0] }
}

/// The level jump that takes every `from` to its `to`, and how far the worst is from it.
fn piece(parts: &[(u32, Rigid, Rigid)]) -> (Rigid, f64, f64) {
    let n = parts.len() as f64;
    let turned: f64 = {
        // An average of angles, about the first.
        let first = turn(parts[0].1.q, parts[0].2.q)[1];
        let away = |a: f64| (a - first + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        first + parts.iter().map(|(_, a, b)| away(turn([1.0, 0.0, 0.0, 0.0], level(quat_mul(b.q, [a.q[0], -a.q[1], -a.q[2], -a.q[3]])))[1])).sum::<f64>() / n
    };
    let q = exp([0.0, turned, 0.0]);
    let mut t = [0.0; 3];
    for (_, a, b) in parts {
        let to = rotate(q, a.t);
        (0..3).for_each(|k| t[k] += (b.t[k] - to[k]) / n);
    }
    let by = Rigid { q, t };
    let off = parts.iter().map(|(_, a, b)| length(sub(by.apply(a.t), b.t))).fold(0.0, f64::max);
    let off_turn = parts.iter().map(|(_, a, b)| angle(quat_mul(q, a.q), b.q)).fold(0.0, f64::max);
    (by, off, off_turn)
}

impl Watch {
    /// One turn: each device's last reading, and the line-up in use (it says whether trackers are on the body).
    pub fn turn(&mut self, now: f64, devices: &[Device], seen: impl Fn(u32) -> Option<Seen>, space: Option<&Rigid>) -> Option<Noticed> {
        let head = devices.iter().find(|d| d.kind == Kind::Head)?;
        self.tracks.retain(|i, _| devices.iter().any(|d| d.index == *i));
        for d in devices.iter().filter(|d| d.kind != Kind::Fixed) {
            let track = self.tracks.entry(d.index).or_insert(Track { seen: [None; 2], leap: None });
            let Some(is) = seen(d.index).filter(|s| now - s.at < GAP) else { continue };
            let [before, last] = track.seen;
            if last.is_some_and(|l| is.at <= l.at) {
                continue;
            }
            track.leap = None;
            if let (Some(p), Some(l)) = (before, last) {
                let (gone, gap) = (l.at - p.at, is.at - l.at);
                if gone > 1e-4 && gone < GAP && gap < GAP {
                    // Where it was going: on as it went, no further than the last step again.
                    let part = (gap / gone).min(2.0);
                    let spun = turn(p.pose.q, l.pose.q).map(|x| x * part);
                    let going = Rigid { q: quat_mul(exp(spun), l.pose.q), t: std::array::from_fn(|k| l.pose.t[k] + (l.pose.t[k] - p.pose.t[k]) * part) };
                    track.leap = Some((is.at, going, is.pose));
                }
            }
            // Across a leap there is no speed.
            let leapt = track.leap.is_some_and(|(_, a, b)| length(sub(a.t, b.t)) > TOGETHER || angle(a.q, b.q) > TOGETHER_TURN);
            track.seen = [last.filter(|l| is.at - l.at < GAP && !leapt), Some(is)];
        }
        if let Some(noticed) = self.away(now, devices, head, space) {
            return Some(noticed);
        }
        if let Some(w) = &self.waiting {
            // It comes back, or everything goes on to somewhere else: that was no jump, or not the whole of it.
            if let Some(again) = self.leapt(now, devices, head).filter(|x| x.jump.home == w.jump.home) {
                let both = again.jump.by.then(&w.jump.by);
                let at = w.parts[0].1;
                let left = length(sub(both.apply(at.t), at.t)) + 0.5 * angle(both.q, Rigid::IDENTITY.q);
                self.waiting = (left > 0.5 * w.jump.metres.max(TOGETHER)).then(|| Waiting { jump: Jump { by: both, metres: left, ..w.jump }, parts: w.parts.clone(), at: now });
                return None;
            }
            if now - w.at < LASTS {
                return None;
            }
            let w = self.waiting.take()?;
            let here = w.parts.iter().any(|(i, ..)| self.tracks.get(i).is_some_and(|t| t.seen[1].is_some_and(|s| now - s.at < GAP)));
            return here.then_some(Noticed::Jump(w.jump));
        }
        self.waiting = self.leapt(now, devices, head);
        None
    }

    fn leapt(&self, now: f64, devices: &[Device], head: &Device) -> Option<Waiting> {
        let of = |home: bool| -> Vec<(u32, Rigid, Rigid)> {
            devices
                .iter()
                .filter(|d| (d.system == head.system) == home && d.kind != Kind::Fixed)
                .filter_map(|d| self.tracks.get(&d.index)?.leap.filter(|(at, ..)| now - at < 0.03).map(|(_, a, b)| (d.index, a, b)))
                .collect()
        };
        let size = |p: &(u32, Rigid, Rigid)| (length(sub(p.2.t, p.1.t)), angle(p.1.q, p.2.q));
        let (home, other) = (of(true), of(false));
        let calm = |parts: &[(u32, Rigid, Rigid)]| parts.iter().all(|p| size(p).0 < LEAP * 0.6 && size(p).1 < LEAP_TURN * 0.8);
        let whole = |parts: Vec<(u32, Rigid, Rigid)>, home: bool| -> Option<Waiting> {
            let (by, off, off_turn) = piece(&parts);
            let metres = parts.iter().map(|p| size(p).0).fold(0.0, f64::max);
            (off < ONE_PIECE && off_turn < ONE_PIECE_TURN && by.finite()).then_some(Waiting { at: now, jump: Jump { home, by, metres }, parts })
        };
        if let Some(at_head) = home.iter().find(|p| p.0 == head.index).map(size) {
            let (most, most_turn) = if home.len() > 1 { (LEAP, LEAP_TURN) } else { (ALONE, ALONE_TURN) };
            if (at_head.0 > most || at_head.1 > most_turn) && calm(&other) {
                return whole(home, true);
            }
        }
        // Two of them or more, all of them, and the headset looking on.
        let there = devices.iter().filter(|d| d.system != head.system && d.kind != Kind::Fixed && self.tracks.get(&d.index).is_some_and(|t| t.seen[1].is_some_and(|s| now - s.at < GAP))).count();
        let leap = |p: &(u32, Rigid, Rigid)| size(p).0 > TOGETHER || size(p).1 > TOGETHER_TURN;
        if other.len() >= 2 && other.len() == there && other.iter().all(leap) && calm(&home) && !home.is_empty() {
            return whole(other, false).filter(|w| {
                // Feet and hips do not go the same way to a few centimetres, unless it is the room that does.
                let (_, off, off_turn) = piece(&w.parts);
                off < 0.4 * w.jump.metres.max(TOGETHER) && off_turn < ONE_PIECE_TURN
            });
        }
        None
    }

    /// The headset seen again after a while, and the trackers of the body nowhere near it.
    fn away(&mut self, now: f64, devices: &[Device], head: &Device, space: Option<&Rigid>) -> Option<Noticed> {
        let last = |i: u32| self.tracks.get(&i).and_then(|t| t.seen[1]).filter(|s| now - s.at < GAP).map(|s| s.pose);
        let Some(at) = last(head.index) else { return None };
        if self.head.is_some_and(|t| now - t > AWAY) {
            self.back = self.on_body.then_some(now);
        }
        self.head = Some(now);
        let space = space?;
        let theirs: Vec<[f64; 3]> = devices.iter().filter(|d| d.system != head.system && d.kind == Kind::Tracker).filter_map(|d| Some(space.apply(last(d.index)?.t))).collect();
        if theirs.len() < 2 {
            return None;
        }
        let n = theirs.len() as f64;
        let middle: [f64; 3] = std::array::from_fn(|k| theirs.iter().map(|p| p[k]).sum::<f64>() / n);
        let flat = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
        let worn = theirs.iter().all(|p| flat(*p, middle) < ON_BODY);
        let off = flat(at.t, middle);
        match self.back {
            // A moment to put it on, then a moment to be sure.
            Some(since) if now - since > 2.0 => {
                self.back = None;
                self.on_body = worn && off < ON_BODY;
                (worn && off > OFF_BODY).then_some(Noticed::Adrift)
            }
            Some(_) => None,
            None => {
                self.on_body = worn && off < ON_BODY;
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "jump_tests.rs"]
mod tests;
