//! A tracking system whose whole space moved at once (batch 1235): a headset recentred or given another floor, base stations that
//! settled anew. Told from people by three things together: it is faster than a body, everything of that system goes along as one
//! piece, and nothing of the other system goes with it.
//!
//! Both systems know which way is down, so a jump is a turn about the vertical and a step. Where nothing was seen while it
//! happened (a headset taken off and put on again), how far it went cannot be known from the devices themselves; that it did is
//! told from trackers that were on the body and are suddenly nowhere near the head.
//!
//! A streamed headset's devices are not told of it together: each one's readings take their own time. The headset's leap is kept
//! for a moment, until each hand has made the same one, or has not.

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
/// An older reading is no longer where the device is.
const GAP: f64 = 0.12;
/// Across a longer gap nobody knows where it was going.
const LOST: f64 = 0.2;
/// How quickly a head or a hand gets faster or slower, in metres and radians a second, each second.
const QUICKENS: (f64, f64) = (12.0, 50.0);
/// It must last this long: a tracker that loses itself for a moment comes back.
const LASTS: f64 = 0.25;
/// A hand's readings come this much after the headset's or before them, at the most.
const APART: f64 = 0.2;
/// A device's speed is that of this long: one step says little, where its readings shake.
const SPEED: f64 = 0.05;
/// The headset stays where it leapt to for this long before that is measured: a pose foretold from the last step goes too far first.
const SETTLED: f64 = 0.045;
/// Slower than this, in radians a second, a device hardly turns.
const CALM: f64 = 1.5;
/// Between two readings of a streamed headset, in seconds, and how unevenly they come.
const STEP: f64 = 1.0 / 90.0;
const UNEVEN: f64 = 0.02;
/// Everything that goes at the same moment, the other system too: that is the computer.
const MOMENT: f64 = 0.03;
/// The headset not seen for this long may be somewhere else after.
const AWAY: f64 = 1.0;
/// Trackers on a body are this close to under the head, and no longer so once it jumped.
const ON_BODY: f64 = 0.75;
const OFF_BODY: f64 = 1.1;

/// A device that is not where it was going.
#[derive(Clone, Copy)]
struct Leap {
    at: f64,
    going: Rigid,
    is: Rigid,
    /// As much of it, in metres and radians, may be how it was moving: its readings do not come as evenly as they were taken, and
    /// after a moment without any a quick turn has gone on.
    may: (f64, f64),
}

impl Leap {
    fn size(&self) -> (f64, f64) {
        (length(sub(self.is.t, self.going.t)), angle(self.going.q, self.is.q))
    }

    /// More than a body does, whatever it was doing.
    fn beyond(&self, metres: f64, turn: f64) -> bool {
        let (m, t) = self.size();
        m - self.may.0 > metres || t - self.may.1 > turn
    }
}

#[derive(Default)]
struct Track {
    /// Its readings of the last moment, oldest first.
    seen: Vec<Seen>,
    /// Of its last reading, however small.
    leap: Option<Leap>,
    /// Its last ones that are too large for a body, oldest first; none once they are part of a jump.
    leaps: Vec<Leap>,
    /// Seen without a gap since then, and where it was before that.
    since: f64,
    before: Option<Rigid>,
}

impl Track {
    /// Forgets its leaps once it was seen for `old` since the last of them: until then a later one may undo them. While nothing comes
    /// from it nothing is known, and they wait.
    fn forget(&mut self, now: f64, old: f64) {
        let Some(last) = self.leaps.last() else { return };
        let seen = self.seen.last().map_or(now, |s| s.at);
        if seen - last.at > old || now - last.at > old + AWAY || self.leaps.len() > 12 {
            self.leaps.clear();
        }
    }
}

/// Leaps one after the other as one: from where the first began, by all of them.
fn together(leaps: &[Leap]) -> Option<Leap> {
    let (first, rest) = leaps.split_first()?;
    Some(rest.iter().fold(*first, |all, l| Leap { at: l.at, is: l.is.then(&l.going.inverse()).then(&all.is), may: (all.may.0 + l.may.0, all.may.1 + l.may.1), ..all }))
}

/// Where a device is going that went from `p` to `l`, `part` of that step later.
fn on(p: &Rigid, l: &Rigid, part: f64) -> Rigid {
    let spun = turn(p.q, l.q).map(|x| x * part);
    Rigid { q: quat_mul(exp(spun), l.q), t: std::array::from_fn(|k| l.t[k] + (l.t[k] - p.t[k]) * part) }
}

struct Waiting {
    at: f64,
    /// The first of it was seen then.
    began: f64,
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
    /// Why the headset's leap is no jump so far, and one that never became one: metres and why.
    why: &'static str,
    missed: Option<(f64, &'static str)>,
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

/// The jump of `parts`, where they went as one piece.
fn whole(now: f64, parts: Vec<(u32, Rigid, Rigid)>, home: bool) -> Option<Waiting> {
    let (by, off, off_turn) = piece(&parts);
    let metres = parts.iter().map(|(_, a, b)| length(sub(b.t, a.t))).fold(0.0, f64::max);
    // The headset and its hands that agree to centimetres on where they went half a metre: a hand's turn is told less well.
    let turned = ONE_PIECE_TURN + if home && parts.len() > 1 { (0.3 * (metres - LEAP)).clamp(0.0, 0.12) } else { 0.0 };
    (off < ONE_PIECE && off_turn < turned && by.finite()).then_some(Waiting { at: now, began: now, jump: Jump { home, by, metres }, parts })
}

impl Watch {
    /// The headset leapt further than a head does and it was taken for no jump: how far in metres, and why. Once each, for the log.
    pub fn missed(&mut self) -> Option<(f64, &'static str)> {
        self.missed.take()
    }

    /// One turn: each device's last reading, and the line-up in use (it says whether trackers are on the body).
    pub fn turn(&mut self, now: f64, devices: &[Device], seen: impl Fn(u32) -> Option<Seen>, space: Option<&Rigid>) -> Option<Noticed> {
        let head = devices.iter().find(|d| d.kind == Kind::Head)?;
        self.tracks.retain(|i, _| devices.iter().any(|d| d.index == *i));
        for d in devices.iter().filter(|d| d.kind != Kind::Fixed) {
            let track = self.tracks.entry(d.index).or_default();
            let Some(is) = seen(d.index).filter(|s| now - s.at < GAP) else { continue };
            let last = track.seen.last().copied();
            if last.is_some_and(|l| is.at <= l.at) {
                continue;
            }
            if last.is_none_or(|l| is.at - l.at >= LOST) {
                (track.since, track.before) = (is.at, last.map(|l| l.pose));
                track.seen.clear();
            }
            track.leap = None;
            if let [p, .., l] = track.seen[..] {
                let (gone, gap) = (l.at - p.at, is.at - l.at);
                if gone > 1e-4 {
                    // Where it was going: on as it went, no further than all that was seen of it again.
                    let going = on(&p.pose, &l.pose, (gap / gone).min(2.0));
                    let mut leap = Leap { at: is.at, going, is: is.pose, may: (0.0, 0.0) };
                    let size = leap.size();
                    if size.0 > TOGETHER || size.1 > TOGETHER_TURN {
                        // On as it went for no time at all, or for as long as nothing came and a little more.
                        let most = (gap + UNEVEN + STEP) / gone.max(STEP);
                        let near = (0..=30).map(|k| Leap { going: on(&p.pose, &l.pose, most * f64::from(k) / 30.0), ..leap }.size()).fold(size, |a, b| (a.0.min(b.0), a.1.min(b.1)));
                        let faster = 0.5 * gap * gap;
                        leap.may = (size.0 - near.0 + QUICKENS.0 * faster, size.1 - near.1 + QUICKENS.1 * faster);
                    }
                    track.leap = Some(leap);
                }
            }
            let leapt = track.leap.filter(|l| l.size().0 > TOGETHER || l.size().1 > TOGETHER_TURN);
            // Of a device that hardly turned, a small one is its readings' shaking, and says nothing.
            let calm = matches!(track.seen[..], [p, .., l] if angle(p.pose.q, l.pose.q) < CALM * (l.at - p.at).max(STEP));
            track.leaps.extend(leapt.filter(|l| !calm || l.beyond(0.4 * TOGETHER, 0.4 * TOGETHER_TURN)));
            if let Some(leap) = leapt {
                // It goes on as fast as it was going: the next reading may be back already.
                let by = leap.is.then(&leap.going.inverse());
                track.seen.iter_mut().for_each(|s| s.pose = by.then(&s.pose));
            }
            track.seen.push(is);
            while track.seen.len() > 2 && is.at - track.seen[0].at > SPEED {
                track.seen.remove(0);
            }
        }
        let leapt = self.head_leapt(head);
        for (i, track) in &mut self.tracks {
            // A hand's may have come before the headset's.
            track.forget(now, if *i == head.index { 1.5 * APART } else { 2.0 * APART });
        }
        if let Some(l) = leapt.filter(|_| self.waiting.is_none() && self.tracks[&head.index].leaps.is_empty()) {
            self.missed = Some((l.size().0, self.why));
        }
        if let Some(noticed) = self.away(now, devices, head, space) {
            return Some(noticed);
        }
        if self.waiting.as_ref().is_some_and(|w| w.jump.home && self.went_back(head, w)) {
            self.missed = self.waiting.take().map(|w| (w.jump.metres, "it went back")); // i18n: not shown (the log)
            self.tracks.values_mut().for_each(|t| t.leaps.clear());
            return None;
        }
        if let Some(home) = self.waiting.as_ref().map(|w| w.jump.home) {
            // It comes back, or everything goes on to somewhere else: that was no jump, or not the whole of it.
            let again = self.leapt(now, devices, head).filter(|x| x.jump.home == home);
            let w = self.waiting.as_ref()?;
            if let Some(again) = again {
                let both = again.jump.by.then(&w.jump.by);
                let at = w.parts[0].1;
                let left = length(sub(both.apply(at.t), at.t)) + 0.5 * angle(both.q, Rigid::IDENTITY.q);
                self.waiting = (left > 0.5 * w.jump.metres.max(TOGETHER)).then(|| Waiting { jump: Jump { by: both, metres: left, ..w.jump }, parts: w.parts.clone(), at: now, began: w.began });
                return None;
            }
            if now - w.at < LASTS || home && self.head_leapt(head).is_some() && now - w.at < 2.0 * LASTS {
                return None;
            }
            let here = w.parts.iter().any(|(i, ..)| self.tracks.get(i).is_some_and(|t| t.seen.last().is_some_and(|s| now - s.at < GAP)));
            if !here && now - w.at < AWAY && w.jump.metres > 1.2 * ALONE {
                // Nothing comes just now: it is told once something does. A smaller one may still have been a quick turn.
                return None;
            }
            let w = self.waiting.take()?;
            if home && self.came_back(head, &w) {
                self.missed = Some((w.jump.metres, "it was back after a silence")); // i18n: not shown (the log)
                return None;
            }
            if !here {
                self.missed = Some((w.jump.metres, "nothing came after it")); // i18n: not shown (the log)
            }
            return here.then_some(Noticed::Jump(w.jump));
        }
        self.waiting = self.leapt(now, devices, head);
        None
    }

    /// It was not seen for a moment since it jumped, and went on from where it had been before.
    fn came_back(&self, head: &Device, w: &Waiting) -> bool {
        let Some(track) = self.tracks.get(&head.index).filter(|t| t.since > w.began) else { return false };
        let (Some(before), Some(is)) = (track.before, track.seen.last()) else { return false };
        let far = |from: Rigid| length(sub(from.t, is.pose.t)) + 0.5 * angle(from.q, is.pose.q);
        far(w.jump.by.inverse().then(&before)) < far(before)
    }

    /// What the headset did since undoes the jump, however little that says by itself: nothing is to be put right.
    fn went_back(&self, head: &Device, w: &Waiting) -> bool {
        let Some(l) = self.tracks.get(&head.index).and_then(|t| together(&t.leaps)) else { return false };
        let was = w.jump.by.inverse().then(&l.going);
        let far = |from: &Rigid| length(sub(from.t, l.is.t)) + 0.5 * angle(from.q, l.is.q);
        far(&was) < 0.5 * far(&l.going)
    }

    /// The headset's leaps of the last moment as one, where they are more than a head does.
    fn head_leapt(&self, head: &Device) -> Option<Leap> {
        together(&self.tracks.get(&head.index)?.leaps).filter(|l| l.beyond(LEAP, LEAP_TURN))
    }

    /// The headset's space jumped: the headset did, and each hand seen did the same, a little before or after it.
    fn home_leapt(&mut self, now: f64, devices: &[Device], head: &Device) -> Option<Waiting> {
        let first = self.tracks.get(&head.index)?.leaps.first()?.at;
        let leapt = self.head_leapt(head)?;
        let (by, ..) = piece(&[(head.index, leapt.going, leapt.is)]);
        self.why = "the headset did not stay"; // i18n: not shown (the log)
        if self.tracks[&head.index].seen.last().is_none_or(|s| s.at - leapt.at < SETTLED) {
            return None;
        }
        self.why = "a hand did not go along"; // i18n: not shown (the log)
        let still_time = self.tracks[&head.index].seen.last().is_some_and(|s| s.at - leapt.at < APART);
        let mut parts = vec![(head.index, leapt.going, leapt.is)];
        // How many of its leaps each device spent on it.
        let mut spent = vec![(head.index, usize::MAX)];
        for d in devices.iter().filter(|d| d.kind != Kind::Fixed && d.index != head.index) {
            let Some(track) = self.tracks.get(&d.index) else { continue };
            if d.system != head.system {
                // The other system went too, at that very moment.
                if track.leaps.iter().any(|l| (l.at - leapt.at).abs() < MOMENT && (l.size().0 >= LEAP * 0.6 || l.size().1 >= LEAP_TURN * 0.8)) {
                    return None;
                }
                continue;
            }
            // Not seen when it happened.
            let Some(last) = track.seen.last().filter(|s| s.at > first - GAP) else { continue };
            // Of what it did, whatever is most like the headset's: a quick hand leaps a little by itself.
            let n = track.leaps.len();
            let runs = (0..n).flat_map(|a| (a + 1..=n).map(move |b| (a, b))).filter_map(|(a, b)| Some((b, together(&track.leaps[a..b])?)));
            let off = |l: &Leap| length(sub(by.apply(l.going.t), l.is.t)) + 0.5 * angle(quat_mul(by.q, l.going.q), l.is.q);
            match runs.min_by(|x, y| off(&x.1).total_cmp(&off(&y.1))).filter(|(_, l)| off(l) < 3.0 * ONE_PIECE + 0.3 * (leapt.size().0 - 2.0 * LEAP).max(0.0)) {
                Some((n, l)) => {
                    parts.push((d.index, l.going, l.is));
                    spent.push((d.index, n));
                }
                None if still_time => return None,
                // Lost meanwhile: it says nothing.
                None if now - last.at >= GAP || track.since > first => {}
                None => return None,
            }
        }
        let (most, most_turn) = if parts.len() > 1 { (LEAP, LEAP_TURN) } else { (ALONE, ALONE_TURN) };
        if !leapt.beyond(most, most_turn) {
            self.why = "the headset alone, and not far"; // i18n: not shown (the log)
            return None;
        }
        self.why = "they did not go as one piece"; // i18n: not shown (the log)
        let whole = Waiting { began: first, ..whole(now, parts, true)? };
        for (i, n) in spent {
            if let Some(track) = self.tracks.get_mut(&i) {
                // What came after may be its way back.
                track.leaps.drain(..n.min(track.leaps.len()));
            }
        }
        Some(whole)
    }

    fn leapt(&mut self, now: f64, devices: &[Device], head: &Device) -> Option<Waiting> {
        if let Some(home) = self.home_leapt(now, devices, head) {
            return Some(home);
        }
        let of = |home: bool| -> Vec<(u32, Rigid, Rigid)> {
            devices
                .iter()
                .filter(|d| (d.system == head.system) == home && d.kind != Kind::Fixed)
                .filter_map(|d| self.tracks.get(&d.index)?.leap.filter(|l| now - l.at < MOMENT && (home || l.beyond(TOGETHER, TOGETHER_TURN))).map(|l| (d.index, l.going, l.is)))
                .collect()
        };
        let size = |p: &(u32, Rigid, Rigid)| (length(sub(p.2.t, p.1.t)), angle(p.1.q, p.2.q));
        let (home, other) = (of(true), of(false));
        let calm = |parts: &[(u32, Rigid, Rigid)]| parts.iter().all(|p| size(p).0 < LEAP * 0.6 && size(p).1 < LEAP_TURN * 0.8);
        // Two of them or more, all of them, and the headset looking on.
        let there = devices.iter().filter(|d| d.system != head.system && d.kind != Kind::Fixed && self.tracks.get(&d.index).is_some_and(|t| t.seen.last().is_some_and(|s| now - s.at < GAP))).count();
        let leap = |p: &(u32, Rigid, Rigid)| size(p).0 > TOGETHER || size(p).1 > TOGETHER_TURN;
        if other.len() >= 2 && other.len() == there && other.iter().all(leap) && calm(&home) && !home.is_empty() {
            return whole(now, other, false).filter(|w| {
                // Feet and hips do not go the same way to a few centimetres, unless it is the room that does.
                let (_, off, off_turn) = piece(&w.parts);
                off < 0.4 * w.jump.metres.max(TOGETHER) && off_turn < ONE_PIECE_TURN
            });
        }
        None
    }

    /// The headset seen again after a while, and the trackers of the body nowhere near it.
    fn away(&mut self, now: f64, devices: &[Device], head: &Device, space: Option<&Rigid>) -> Option<Noticed> {
        let last = |i: u32| self.tracks.get(&i).and_then(|t| t.seen.last()).filter(|s| now - s.at < GAP).map(|s| s.pose);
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
