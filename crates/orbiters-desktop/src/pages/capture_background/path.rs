//! The way of a 3D capture's background through its stops (batch 1233, rows 27 and 28). A stop is a point of view and what is in focus from it: a
//! view the capture was taken from, or one of the person's own, focused on what it looks at or where the picture was clicked. The camera rests a
//! moment at each, goes on to the next with an eased move of its place, its look and its focus, and from the last back to the first, where the
//! loop began: no cut. It never quite stands still: a turn of a fraction of a degree about what is in focus goes on all the way through.
//!
//! Between two stops apart it goes where the capture was taken from ([`way`]: from recorded place to recorded place, smoothed), not straight
//! through what stands between them: that is where the splats look right, and where nothing is in the way.

use std::f32::consts::{PI, TAU};

/// How long it rests at a stop, seconds, before it goes on.
pub const REST: f32 = 3.0;
/// A move's time: at least, at most; and how fast the camera goes and turns on average (metres and radians a second).
pub const MOVE: (f32, f32) = (3.5, 20.0);
pub const PACE: f32 = 0.5;
pub const TURN: f32 = 0.14;
/// How long the loop around one stop is.
pub const ALONE: f32 = 16.0;
/// How far a camera turns from its point of view towards a point in focus off its middle: this share of the way, at most this.
pub const TOWARDS: f32 = 0.45;
pub const TOWARDS_MAX: f32 = 0.16;
/// What a camera turns about is this far ahead at most (metres): about a hill on the horizon, a degree would carry it across the room.
pub const AROUND: f32 = 12.0;
/// The turn that goes on throughout: its angle at most, and how far it takes the camera at most (metres).
const BREATH: f32 = 0.016;
const BREATH_M: f32 = 0.08;

/// A point of view: where the camera is, where it looks, and what is sharp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y: f32,
    /// How far ahead what is in focus is (metres along the look).
    pub focus: f32,
    /// The point in focus, where the picture was clicked; none: what the camera looks at.
    pub point: Option<[f32; 3]>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

/// The shortest turn from one bearing to another, -π to π.
fn turn(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

pub fn forward(yaw: f32, pitch: f32) -> [f32; 3] {
    [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()]
}

impl Stop {
    /// The same point of view.
    pub fn stands_with(&self, other: &Stop) -> bool {
        length(sub(self.eye, other.eye)) < 0.02 && turn(self.yaw, other.yaw).abs() < 0.01 && (self.pitch - other.pitch).abs() < 0.01
    }

    /// How the camera stands at it: turned a little towards its point in focus, that point's distance its focus.
    pub fn aimed(&self) -> Pose {
        let (mut yaw, mut pitch, mut focus) = (self.yaw, self.pitch, self.focus);
        if let Some(p) = self.point {
            let to = sub(p, self.eye);
            let d = length(to).max(1e-3);
            let (y, x) = (turn(yaw, to[0].atan2(to[2])), (to[1] / d).clamp(-1.0, 1.0).asin() - pitch);
            let off = (y * y + x * x).sqrt();
            let k = if off * TOWARDS > TOWARDS_MAX { TOWARDS_MAX / off } else { TOWARDS };
            yaw += y * k;
            pitch += x * k;
            let f = forward(yaw, pitch);
            focus = (0..3).map(|i| to[i] * f[i]).sum::<f32>().max(0.05);
        }
        Pose { eye: self.eye, yaw, pitch, fov_y: self.fov_y, focus }
    }
}

/// Where the camera is at a moment, and its focus (metres along its look).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y: f32,
    pub focus: f32,
}

impl Pose {
    /// Turned about what is in focus by `yaw` and `pitch`, `away` times as far from it.
    fn about(&self, yaw: f32, pitch: f32, away: f32) -> Pose {
        let f = forward(self.yaw, self.pitch);
        let ahead = self.focus.min(AROUND);
        let pivot: [f32; 3] = std::array::from_fn(|i| self.eye[i] + f[i] * ahead);
        let mut p = Pose { yaw: self.yaw + yaw, pitch: (self.pitch + pitch).clamp(-1.5, 1.5), focus: self.focus + ahead * (away - 1.0), ..*self };
        let f = forward(p.yaw, p.pitch);
        p.eye = std::array::from_fn(|i| pivot[i] - f[i] * ahead * away);
        p
    }
}

/// A move from a stop to the next, after the rest at it.
struct Leg {
    from: Pose,
    to: Pose,
    /// When its rest begins, and how long its move takes.
    at: f32,
    takes: f32,
    /// The places it goes through, and how far each is along it.
    way: Vec<([f32; 3], f32)>,
}

/// The whole loop.
pub struct Path {
    legs: Vec<Leg>,
    seconds: f32,
    /// One stop: how far it swings either way.
    swing: f32,
}

/// Slow at both ends, its speed and its change of speed 0 there.
fn eased(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * k * (k * (k * 6.0 - 15.0) + 10.0)
}

impl Path {
    /// Through `stops` in their order and back to the first; `recorded` is where the capture was taken from. One stop: the camera swings
    /// `swing` radians either way about what is in focus.
    pub fn new(stops: &[Stop], recorded: &[[f32; 3]], swing: f32) -> Path {
        let poses: Vec<Pose> = stops.iter().map(Stop::aimed).collect();
        if poses.len() < 2 {
            let legs = poses.iter().map(|p| Leg { from: *p, to: *p, at: 0.0, takes: 0.0, way: vec![(p.eye, 0.0)] }).collect();
            return Path { legs, seconds: ALONE, swing };
        }
        let mut at = 0.0;
        let legs = (0..poses.len())
            .map(|i| {
                let (from, to) = (poses[i], poses[(i + 1) % poses.len()]);
                let way = measured(way(from.eye, to.eye, recorded));
                let far = way.last().map_or(0.0, |w| w.1);
                let turned = (turn(from.yaw, to.yaw).powi(2) + (to.pitch - from.pitch).powi(2)).sqrt();
                let takes = (far / PACE).max(turned / TURN).clamp(MOVE.0, MOVE.1);
                let leg = Leg { from, to, at, takes, way };
                at += REST + takes;
                leg
            })
            .collect();
        Path { legs, seconds: at, swing }
    }

    /// How long the loop is, seconds.
    pub fn seconds(&self) -> f32 {
        self.seconds
    }

    /// The camera `t` seconds into the loop (which goes round).
    pub fn at(&self, t: f32) -> Option<Pose> {
        let t = t.rem_euclid(self.seconds.max(1e-3));
        if self.legs.len() < 2 {
            let p = self.legs.first()?.from;
            let (yaw, pitch, away) = super::pose(t / self.seconds, self.swing);
            return Some(p.about(yaw, pitch, away));
        }
        let leg = self.legs.iter().rev().find(|l| l.at <= t)?;
        let k = eased((t - leg.at - REST) / leg.takes);
        let (a, b) = (&leg.from, &leg.to);
        // The focus goes evenly in what a lens is turned by: one over the distance.
        let p = Pose {
            eye: along(&leg.way, k),
            yaw: a.yaw + turn(a.yaw, b.yaw) * k,
            pitch: a.pitch + (b.pitch - a.pitch) * k,
            fov_y: a.fov_y + (b.fov_y - a.fov_y) * k,
            focus: 1.0 / (1.0 / a.focus.max(0.05) * (1.0 - k) + 1.0 / b.focus.max(0.05) * k),
        };
        let rounds = (self.seconds / 13.0).round().max(1.0);
        let turned = BREATH.min(BREATH_M / p.focus.min(AROUND));
        let phase = TAU * rounds * t / self.seconds;
        Some(p.about(turned * phase.sin(), 0.3 * turned * (2.0 * phase).sin(), 1.0))
    }

    /// Which stop the camera is at, or on its way from, `t` seconds into the loop.
    pub fn from_stop(&self, t: f32) -> usize {
        let t = t.rem_euclid(self.seconds.max(1e-3));
        self.legs.iter().rposition(|l| l.at <= t).unwrap_or(0)
    }

    /// When stop `i` is at rest: the middle of its rest.
    pub fn rests_at(&self, i: usize) -> f32 {
        if self.legs.len() < 2 { 0.0 } else { self.legs.get(i).map_or(0.0, |l| l.at + 0.5 * REST) }
    }
}

fn measured(points: Vec<[f32; 3]>) -> Vec<([f32; 3], f32)> {
    let mut far = 0.0;
    let mut last = points.first().copied();
    points
        .into_iter()
        .map(|p| {
            far += last.map_or(0.0, |l| length(sub(p, l)));
            last = Some(p);
            (p, far)
        })
        .collect()
}

/// The place `k` (0 to 1) of the way's length along it.
fn along(way: &[([f32; 3], f32)], k: f32) -> [f32; 3] {
    let Some(((first, _), (last, total))) = way.first().copied().zip(way.last().copied()) else { return [0.0; 3] };
    if total < 1e-5 {
        return mix(first, last, k);
    }
    let d = k * total;
    let i = way.partition_point(|w| w.1 < d).clamp(1, way.len() - 1);
    let ((a, da), (b, db)) = (way[i - 1], way[i]);
    mix(a, b, ((d - da) / (db - da).max(1e-6)).clamp(0.0, 1.0))
}

/// How many recorded places a way is looked for among at most.
const PLACES: usize = 400;
/// The points of a smoothed way, and how often it is smoothed.
const POINTS: usize = 65;
const SMOOTHED: usize = 40;

/// The places from `from` to `to`: the shortest way from recorded place to recorded place, long gaps between two of them dear, smoothed;
/// straight when nothing recorded is of help.
fn way(from: [f32; 3], to: [f32; 3], recorded: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if length(sub(to, from)) < 0.05 {
        return vec![from, to];
    }
    let step = recorded.len().div_ceil(PLACES).max(1);
    let mut places: Vec<[f32; 3]> = vec![from, to];
    places.extend(recorded.iter().step_by(step));
    let n = places.len();
    // What counts as near: about three places on, as they follow each other.
    let mut gaps: Vec<f32> = places[2..].windows(2).map(|w| length(sub(w[1], w[0]))).collect();
    gaps.sort_by(f32::total_cmp);
    let near = (3.0 * gaps.get(gaps.len() / 2).copied().unwrap_or(0.0)).clamp(0.25, 1.5);
    let cost = |a: usize, b: usize| {
        let d = length(sub(places[a], places[b]));
        d * (1.0 + (d / near).powi(2))
    };
    let (mut best, mut back, mut done) = (vec![f32::INFINITY; n], vec![0usize; n], vec![false; n]);
    best[0] = 0.0;
    loop {
        let Some(i) = (0..n).filter(|i| !done[*i] && best[*i].is_finite()).min_by(|a, b| best[*a].total_cmp(&best[*b])) else { break };
        if i == 1 {
            break;
        }
        done[i] = true;
        for j in 0..n {
            let c = best[i] + cost(i, j);
            if !done[j] && c < best[j] {
                (best[j], back[j]) = (c, i);
            }
        }
    }
    let mut points = vec![to];
    let mut i = 1;
    while i != 0 {
        i = back[i];
        points.push(places[i]);
    }
    points.reverse();
    let rough = measured(points);
    let mut smooth: Vec<[f32; 3]> = (0..POINTS).map(|i| along(&rough, i as f32 / (POINTS - 1) as f32)).collect();
    for _ in 0..SMOOTHED {
        let before = smooth.clone();
        for i in 1..POINTS - 1 {
            smooth[i] = std::array::from_fn(|k| 0.25 * before[i - 1][k] + 0.5 * before[i][k] + 0.25 * before[i + 1][k]);
        }
    }
    smooth
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(x: f32, z: f32, yaw: f32) -> Stop {
        Stop { eye: [x, 1.6, z], yaw, pitch: 0.0, fov_y: 1.0, focus: 3.0, point: None }
    }

    /// From frame to frame nothing jumps, the last frame's next is the first: at 24 pictures a second the camera moves less than 5 cm and
    /// turns less than a degree, round the loop's end too.
    #[test]
    fn the_loop_has_no_cut_and_goes_slowly() {
        let recorded: Vec<[f32; 3]> = (0..60).map(|i| [i as f32 * 0.1, 1.6, 0.0]).collect();
        for stops in [vec![stop(0.0, 0.0, 3.0)], vec![stop(0.0, 0.0, 3.0), stop(4.0, 0.0, -3.0)], vec![stop(0.0, 0.0, 0.0), stop(2.0, 0.5, 1.5), stop(5.0, 0.0, 2.9)]] {
            let path = Path::new(&stops, &recorded, 0.05);
            let n = (path.seconds() * 24.0).round() as usize;
            for i in 0..n {
                let (a, b) = (path.at(i as f32 / 24.0).unwrap(), path.at((i + 1) as f32 / n as f32 * path.seconds()).unwrap());
                assert!(length(sub(a.eye, b.eye)) < 0.05, "{} stops, frame {i}: {a:?} {b:?}", stops.len());
                assert!(turn(a.yaw, b.yaw).abs() < 0.0175, "{} stops, frame {i}: {a:?} {b:?}", stops.len());
                assert!((1.0 / a.focus - 1.0 / b.focus).abs() < 0.02);
            }
        }
    }

    /// At each stop's rest the camera is there, but for the breath.
    #[test]
    fn it_rests_at_every_stop_in_their_order() {
        let stops = [stop(0.0, 0.0, 0.0), stop(2.0, 0.5, 1.5), stop(5.0, 0.0, 2.9)];
        let path = Path::new(&stops, &[], 0.05);
        let mut last = -1.0;
        for (i, s) in stops.iter().enumerate() {
            let at = path.rests_at(i);
            assert!(at > last, "in their order");
            last = at;
            let p = path.at(at).unwrap();
            assert!(length(sub(p.eye, s.eye)) < 0.1 && turn(p.yaw, s.yaw).abs() < 0.02, "{i}: {p:?}");
        }
    }

    /// Two points in focus from one point of view: the camera stays, turns a little towards each, and pulls the focus from one to the other.
    #[test]
    fn two_points_in_focus_from_one_view_pull_the_focus() {
        let at = |x: f32, z: f32| Stop { point: Some([x, 1.6, z]), ..stop(0.0, 0.0, 0.0) };
        let (near, far) = (at(-0.6, 1.5), at(2.0, 9.0));
        let (a, b) = (near.aimed(), far.aimed());
        assert!(a.yaw < 0.0 && b.yaw > 0.0 && a.yaw.abs() <= TOWARDS_MAX && b.yaw <= TOWARDS_MAX);
        assert!((1.4..1.7).contains(&a.focus) && (8.5..9.3).contains(&b.focus), "{a:?} {b:?}");
        let path = Path::new(&[near, far], &[], 0.05);
        assert!((path.seconds() - 2.0 * (REST + MOVE.0)).abs() < 1e-3);
        for i in 0..200 {
            let p = path.at(i as f32 * 0.1).unwrap();
            assert!(length(sub(p.eye, near.eye)) < 0.1 && p.focus > 1.4 && p.focus < 9.3, "{p:?}");
        }
    }

    /// Round a corner the capture was taken from, it goes the way it was taken from, not straight across.
    #[test]
    fn it_goes_where_the_capture_was_taken_from() {
        let mut recorded: Vec<[f32; 3]> = (0..=30).map(|i| [i as f32 * 0.15, 1.6, 0.0]).collect();
        recorded.extend((1..=30).map(|i| [4.5, 1.6, i as f32 * 0.15]));
        let points = way([0.0, 1.6, 0.0], [4.5, 1.6, 4.5], &recorded);
        let nearest = |p: &[f32; 3]| recorded.iter().map(|r| length(sub(*r, *p))).fold(f32::MAX, f32::min);
        assert!(points.iter().map(nearest).fold(0.0, f32::max) < 0.6, "it stays by what was recorded");
        let middle = points[POINTS / 2];
        assert!(middle[0] > 3.6 && middle[2] < 0.9, "by the corner: {middle:?}");
        assert_eq!((points[0], points[POINTS - 1]), ([0.0, 1.6, 0.0], [4.5, 1.6, 4.5]), "from the one to the other");
        // Nothing recorded: straight.
        let straight = way([0.0, 1.6, 0.0], [2.0, 1.6, 0.0], &[]);
        assert!(straight.iter().all(|p| (p[1] - 1.6).abs() < 1e-5 && p[2].abs() < 1e-5));
    }
}
