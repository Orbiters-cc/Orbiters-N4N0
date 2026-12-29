//! A tail as somebody would draw it: the shapes one bends it into, and where a still one goes when something is in its way. It lies on the
//! ground instead of going through it, along a wall, round a leg. For animations and for poses: [`lay`] changes the frame's own
//! [`Tail`] and nothing else, so that whatever comes after it (a mix, a wave, the PhysBones) goes on as ever.
use crate::anim::smooth;
use crate::ctx::Ctx;
use crate::frame::Frame;
use crate::pose::{J, Tail, j};
use crate::rig::Part;
use glam::{Quat, Vec3, vec3};

/// How many parts [`Tail::parts`] has.
const PARTS: usize = 8;

impl Tail {
    /// More bend toward the tip: so many degrees in all, hardly any at the base. (+ up, + own right.)
    pub fn tip(self, up: f32, right: f32) -> Self {
        // 0, 1, 4, 9 ... 49 parts of 140.
        self.spread(up, right, |i| (i * i) as f32 / 140.0)
    }
    /// An S: the first half bends so far one way, the second half as far back.
    pub fn ess(self, up: f32, right: f32) -> Self {
        // (The base itself is `lift`'s, the turn in the middle is soft.)
        const S: [f32; PARTS] = [0.16, 0.34, 0.34, 0.16, -0.16, -0.30, -0.32, -0.22];
        self.spread(up, right, |i| S[i])
    }
    fn spread(mut self, up: f32, right: f32, share: impl Fn(usize) -> f32) -> Self {
        for (i, p) in self.parts.iter_mut().enumerate() {
            p[0] += up * share(i);
            p[1] += right * share(i);
        }
        self
    }
    /// What bone `i` of such a tail turns against the one before it, (up, right).
    pub(crate) fn turn_at(&self, shape: &Shape, rests: Rests, i: usize) -> [f32; 2] {
        // (Where nothing hangs on it any more a bend is not seen: it goes straight on.)
        let n = shape.shown();
        if i >= n {
            return [0.0; 2];
        }
        let share = PARTS as f32 / n.max(1) as f32;
        let (k, fr) = part_at(i, n);
        let (a, c) = (self.parts[k], self.parts[(k + 1).min(PARTS - 1)]);
        let one = |x: usize| (a[x] + (c[x] - a[x]) * fr) * share;
        let first = if i == 0 { [self.lift, self.side] } else { [0.0; 2] };
        [shape.at_rest(rests, i) + one(0) + self.curl / n as f32 + first[0], one(1) + self.sway / n as f32 + first[1]]
    }
    fn turns(&self, shape: &Shape, rests: Rests) -> Vec<[f32; 2]> {
        (0..shape.along.len()).map(|i| self.turn_at(shape, rests, i)).collect()
    }
}

/// Which part bone `i` of `n` is at, and how far on the way to the next.
fn part_at(i: usize, n: usize) -> (usize, f32) {
    let at = i as f32 / (n.max(2) - 1) as f32 * (PARTS - 1) as f32;
    ((at.floor() as usize).min(PARTS - 1), at.fract())
}

/// Changes of the parts that change the bones by `by`, as nearly as eight parts can.
fn parts_for(by: &[[f32; 2]]) -> [[f32; 2]; PARTS] {
    let n = by.len();
    let share = PARTS as f32 / n.max(1) as f32;
    // Least squares with as little change as does it: (A'A + e) x = A'b.
    let mut m = [[0.0f32; PARTS]; PARTS];
    let mut y = [[0.0f32; 2]; PARTS];
    for (i, b) in by.iter().enumerate() {
        let (k, fr) = part_at(i, n);
        let row = [(k, (1.0 - fr) * share), ((k + 1).min(PARTS - 1), fr * share)];
        for (a, wa) in row {
            for (c, wc) in row {
                m[a][c] += wa * wc;
            }
            for x in 0..2 {
                y[a][x] += wa * b[x];
            }
        }
    }
    for (i, r) in m.iter_mut().enumerate() {
        r[i] += 1e-3;
    }
    for i in 0..PARTS {
        for r in i + 1..PARTS {
            let q = m[r][i] / m[i][i];
            for c in i..PARTS {
                let v = m[i][c];
                m[r][c] -= q * v;
            }
            for x in 0..2 {
                y[r][x] -= q * y[i][x];
            }
        }
    }
    for i in (0..PARTS).rev() {
        for x in 0..2 {
            let rest: f32 = (i + 1..PARTS).map(|c| m[i][c] * y[c][x]).sum();
            y[i][x] = (y[i][x] - rest) / m[i][i];
        }
    }
    y
}

/// The avatar's own tail as it was modelled.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    /// From each bone to the next one, hip heights, and once more on from the last.
    pub along: Vec<Vec3>,
    /// Half its thickness at each bone, hip heights.
    pub thick: Vec<f32>,
    /// What each bone turns up, degrees, for one modelled as a rod to hang as a tail does.
    pub(crate) hangs: Vec<f32>,
    /// How much of its length has fur or skin on it: some have many bones more than that.
    pub seen: f32,
}
/// How a tail nobody asks anything of falls from hips turned like that: 1 as from one who stands, and 1 toward the feet along what
/// it lies on, on its back or its belly.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rests {
    hangs: f32,
    lies: f32,
}
impl Rests {
    pub fn of(pelvis: Quat) -> Self {
        let (up, back) = ((pelvis * Vec3::Y).y, (pelvis * Vec3::Z).y.abs());
        Self { hangs: smooth((up - 0.15) / 0.55), lies: smooth((back - 0.74) / 0.22) }
    }
}
impl Shape {
    fn at_rest(&self, r: Rests, i: usize) -> f32 {
        // (Round the first quarter of it.)
        let n = (self.shown() / 4).max(1);
        self.hangs[i] * r.hangs - if i < n { 84.0 / n as f32 * r.lies } else { 0.0 }
    }
    /// How many of its bones are in the part one sees.
    pub fn shown(&self) -> usize {
        let (end, mut had) = (self.long() * if self.seen > 0.0 { self.seen } else { 1.0 }, 0.0);
        let n = self.along.iter().take_while(|v| {
            let before = had < end - 1e-4;
            had += v.length();
            before || end < 1e-4
        });
        n.count().max(2).min(self.along.len())
    }
    /// All of it.
    pub fn long(&self) -> f32 {
        self.along.iter().map(|v| v.length()).sum()
    }
}

/// What a tail must not go through, hip heights in the stage's axes.
pub struct InTheWay<'a> {
    /// How high the ground is at a place: a seat, a step, 0.
    pub ground: &'a dyn Fn(Vec3) -> f32,
    /// Walls: the way out of them, and where they are along that.
    pub walls: &'a [(Vec3, f32)],
    /// Goes round its own legs and trunk.
    pub body: bool,
}
impl Default for InTheWay<'_> {
    fn default() -> Self {
        Self { ground: &|_| 0.0, walls: &[], body: true }
    }
}

fn joint(a: J) -> Quat {
    Quat::from_rotation_y(a.yaw.to_radians()) * Quat::from_rotation_x(a.pitch.to_radians()) * Quat::from_rotation_z(-a.lean.to_radians())
}
/// The pelvis as the frame turns it: what the tail grows from.
fn pelvis(f: &Frame) -> Quat {
    let r = &f.root;
    r.rot() * joint(j(r.pitch, 0.0, r.lean)) * joint(f.pose.pelvis)
}
fn bent(before: Quat, [up, right]: [f32; 2]) -> Quat {
    before * Quat::from_rotation_y(-right.to_radians()) * Quat::from_rotation_x(up.to_radians())
}

/// Where the first tail's bones are as the frame poses them, before a PhysBone moves them, and its end: hip heights.
pub fn line(ctx: &Ctx, f: &Frame) -> Vec<Vec3> {
    let Some(shape) = ctx.tail() else { return vec![] };
    let mut q = pelvis(f);
    let mut at = ctx.place(f, Part::TailBase);
    let mut all = vec![at];
    for (t, v) in f.pose.tail.turns(shape, Rests::of(pelvis(f))).into_iter().zip(&shape.along) {
        q = bent(q, t);
        at += q * *v;
        all.push(at);
    }
    all
}

/// How far a line of points is from a straight one: the angle its pieces turn by in all, degrees.
pub fn bend(line: &[Vec3]) -> f32 {
    line.windows(3).map(|p| (p[1] - p[0]).angle_between(p[2] - p[1]).to_degrees()).filter(|a| a.is_finite()).sum()
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Capsule(pub Vec3, pub Vec3, pub f32);
impl Capsule {
    /// The way out of it and how far, for a ball there.
    pub fn out(&self, p: Vec3, r: f32) -> Option<Vec3> {
        let d = self.1 - self.0;
        let k = ((p - self.0).dot(d) / d.length_squared().max(1e-8)).clamp(0.0, 1.0);
        let v = p - (self.0 + d * k);
        let far = v.length();
        (far < self.2 + r).then(|| v / far.max(1e-4) * (self.2 + r - far))
    }
}
pub(crate) const ROUND: usize = 7;
/// Its own trunk and legs: `at` says where a part is, all in one measure with `unit` a hip height.
pub(crate) fn body(b: &crate::measure::Body, unit: f32, at: impl Fn(Part) -> Vec3) -> [Capsule; ROUND] {
    use Part::*;
    let wide = (b.hip_side / crate::measure::Body::REFERENCE.hip_side).clamp(0.7, 1.6) * unit;
    let [l, r] = [(ThighL, ShinL, FootL, BallL), (ThighR, ShinR, FootR, BallR)].map(|(hip, knee, ankle, ball)| {
        let (h, k, a, b) = (at(hip), at(knee), at(ankle), at(ball));
        [Capsule(h, k, 0.075 * wide), Capsule(k, a, 0.050 * wide), Capsule(a, b, 0.035 * wide)]
    });
    [Capsule(at(Hips), at(Chest), b.waist_front * 0.85 * unit), l[0], l[1], l[2], r[0], r[1], r[2]]
}

/// Bends the frame's tail so that it goes round what is there and lies on what is under it. Every bone goes on the way it was
/// bent as far as it can. Costs nothing without a tail, little with one: once a frame is fine.
pub fn lay(ctx: &Ctx, f: &mut Frame, around: &InTheWay) {
    go(ctx, f, around, None);
}

/// Bends the tail along a line that is given, whatever it was modelled like: `way(k)` is where it points at `k` of the length one sees (0 the
/// root, 1 the tip), in the stage's axes. As far as what is in the way lets it, as in [`lay`].
pub fn draw(ctx: &Ctx, f: &mut Frame, around: &InTheWay, way: &dyn Fn(f32) -> Vec3) {
    go(ctx, f, around, Some(way));
}

fn go(ctx: &Ctx, f: &mut Frame, around: &InTheWay, drawn: Option<&dyn Fn(f32) -> Vec3>) {
    let Some(shape) = ctx.tail() else { return };
    let n = shape.shown();
    let was = f.pose.tail.turns(shape, Rests::of(pelvis(f)));
    let body = around.body.then(|| body(&ctx.body, 1.0, |p| ctx.place(f, p)));
    let trunk = pelvis(f);
    let (mut own, mut q) = (trunk, trunk);
    let mut at = ctx.place(f, Part::TailBase);
    let mut by = vec![[0.0f32; 2]; n];
    let mut any = drawn.is_some();
    let whole = shape.along[..n].iter().map(|v| v.length()).sum::<f32>().max(1e-5);
    let mut gone = 0.0;
    for i in 0..n {
        own = bent(own, was[i]);
        let v = shape.along[i];
        let long = v.length();
        if long < 1e-5 {
            q = bent(q, was[i]);
            continue;
        }
        // The way it is bent, and where that leads.
        let wish = drawn.map_or(own * v / long, |way| way((gone + long * 0.5) / whole).normalize_or(-Vec3::Z));
        gone += long;
        let r = shape.thick[i];
        let mut dir = wish;
        for _ in 0..6 {
            let mut end = at + dir * long;
            let mut moved = false;
            // (Inside the body it begins; from the second bone on it is outside.)
            if i > 0 {
                for c in body.iter().flatten() {
                    if let Some(out) = c.out(end, r * 0.55) {
                        end += out;
                        moved = true;
                    }
                }
            }
            for (way, wall) in around.walls {
                let far = end.dot(*way) - wall - r * 0.7;
                if far < 0.0 {
                    end -= *way * far;
                    moved = true;
                }
            }
            // Fur gives: it lies a little lower than it is thick.
            let low = (around.ground)(end) + r * 0.75 - end.y;
            if low > 0.0 {
                end.y += low;
                moved = true;
            }
            if !moved {
                break;
            }
            any = true;
            let to = end - at;
            // Straight into what is in the way: aside then, the way the tail leans, or on behind the body.
            let flat = vec3(dir.x, 0.0, dir.z);
            dir = if to.length() > 0.25 * long {
                to.normalize()
            } else if flat.length() > 0.1 {
                flat.normalize()
            } else {
                let back = trunk * vec3(0.35 * f.pose.tail.sway.signum(), 0.0, -1.0);
                vec3(back.x, 0.0, back.z).normalize_or(-Vec3::Z)
            };
        }
        // The two turns that lead there from the bone before it: about its own side axis, then about its own up.
        let to = q.inverse() * dir;
        let v = v / long;
        let t = turns_to(v, to, was[i]);
        by[i] = [t[0] - was[i][0], t[1] - was[i][1]];
        q = bent(q, t);
        at += q * shape.along[i];
    }
    if any {
        // What the first bone turns more than the next is its own: eight parts would smear it over the others of a finer tail.
        if n > 1 {
            let [up, right] = [0, 1].map(|x| by[0][x] - by[1][x]);
            f.pose.tail.lift += up;
            f.pose.tail.side += right;
            by[0] = by[1];
        }
        for (p, a) in f.pose.tail.parts.iter_mut().zip(parts_for(&by)) {
            p[0] += a[0];
            p[1] += a[1];
        }
    }
}

/// (up, right) that turn `v` onto `to`, the nearer way from what they were.
fn turns_to(v: Vec3, to: Vec3, was: [f32; 2]) -> [f32; 2] {
    let near = |a: f32, b: f32| a - 360.0 * ((a - b) / 360.0).round();
    let far = v.y.hypot(v.z).max(1e-5);
    // v.y cos u - v.z sin u = to.y
    let (mid, off) = ((-v.z).atan2(v.y), (to.y / far).clamp(-1.0, 1.0).acos());
    let all = [mid + off, mid - off].map(|u| {
        let up = near(u.to_degrees(), was[0]);
        let p = Quat::from_rotation_x(up.to_radians()) * v;
        // Straight up or down there is no right of it.
        let right = if to.x.hypot(to.z) < 0.02 { was[1] } else { near(-(to.x.atan2(to.z) - p.x.atan2(p.z)).to_degrees(), was[1]) };
        [up, right]
    });
    let far = |t: &[f32; 2]| (t[0] - was[0]).abs() + (t[1] - was[1]).abs();
    if far(&all[0]) <= far(&all[1]) { all[0] } else { all[1] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{Build, character};
    use crate::rig::Rig;
    use std::sync::Arc;

    fn ctx() -> Ctx {
        let (rig, rest) = Rig::new(&character(Build::DIGITIGRADE)).expect("a body");
        Ctx::new(Arc::new(rig), Arc::new(rest))
    }

    #[test]
    fn the_line_is_where_the_bones_are() {
        let ctx = ctx();
        let mut f = Frame::new(&ctx);
        f.root.yaw = 30.0;
        f.pose.pelvis = j(-8.0, 5.0, 6.0);
        f.pose.tail = Tail { lift: 12.0, side: 20.0, curl: 40.0, sway: -30.0, ..Tail::default() }.tip(30.0, 25.0).ess(-20.0, 40.0);
        let l = line(&ctx, &f);
        let tip = ctx.place(&f, Part::TailTip);
        assert!(l[l.len() - 2].distance(tip) < 2e-3, "{} and {tip}", l[l.len() - 2]);
        assert!(bend(&l) > 60.0);
    }

    #[test]
    fn it_lies_on_the_ground_and_along_a_wall() {
        let ctx = ctx();
        for (lift, side, sway) in [(-90.0, 0.0, 0.0), (-60.0, 40.0, 60.0), (-100.0, -20.0, 30.0), (0.0, 0.0, -120.0)] {
            let mut f = Frame::new(&ctx);
            f.pose.hips.y = -0.62;
            f.pose.tail = Tail { lift, side, sway, ..Tail::default() };
            lay(&ctx, &mut f, &InTheWay { walls: &[(Vec3::Z, -0.45)], ..InTheWay::default() });
            for p in line(&ctx, &f).iter().skip(2) {
                assert!(p.y > 0.0 && p.z > -0.47, "{lift} {side} {sway}: {p}");
            }
        }
    }

    #[test]
    fn with_nothing_in_its_way_it_stays_as_it_was() {
        let ctx = ctx();
        let mut f = Frame::new(&ctx);
        f.pose.tail = Tail { lift: 20.0, curl: 50.0, ..Tail::default() };
        let was = f.pose.tail;
        lay(&ctx, &mut f, &InTheWay::default());
        assert_eq!(f.pose.tail.parts, was.parts);
    }

    #[test]
    fn it_goes_along_a_line_that_is_drawn() {
        let ctx = ctx();
        let mut f = Frame::new(&ctx);
        f.root.yaw = -40.0;
        f.pose.pelvis = j(12.0, 0.0, -6.0);
        f.pose.tail = Tail { lift: 30.0, curl: 50.0, ..Tail::default() };
        // Down from the root, up and to its right at the tip.
        let way = |k: f32| {
            let (up, right) = ((-60.0 + 130.0 * k).to_radians(), (50.0 * k).to_radians());
            vec3(right.sin() * up.cos(), up.sin(), -right.cos() * up.cos())
        };
        draw(&ctx, &mut f, &InTheWay::default(), &way);
        let l = line(&ctx, &f);
        let whole: f32 = l.windows(2).map(|p| p[0].distance(p[1])).sum();
        let mut gone = 0.0;
        for p in l.windows(2) {
            let long = p[0].distance(p[1]);
            let off = (p[1] - p[0]).angle_between(way((gone + long * 0.5) / whole)).to_degrees();
            gone += long;
            assert!(off < 4.0, "{off} degrees off at {gone}");
        }
    }

    #[test]
    fn as_many_bones_as_there_are() {
        for n in [2, 3, 5, 7, 8, 14] {
            let by: Vec<[f32; 2]> = (0..n).map(|i| [10.0 + 20.0 * (i as f32 / n as f32), -5.0]).collect();
            let t = Tail { parts: parts_for(&by), ..Tail::default() };
            for (a, b) in t.turns(&Shape { along: vec![Vec3::ZERO; n], thick: vec![0.0; n], hangs: vec![0.0; n], seen: 1.0 }, Rests::default()).iter().zip(&by) {
                assert!((a[0] - b[0]).abs() < 1.0 && (a[1] - b[1]).abs() < 1.0, "{n}: {a:?} {b:?}");
            }
        }
    }
}
