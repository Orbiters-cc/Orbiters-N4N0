//! Effects as pictures facing the viewer: (distance to the eye, four corners), world metres.
use crate::frame::{Back, BackKind};
use crate::fx::*;
use crate::player::Player;
use glam::{Quat, Vec2, Vec3, Vec4};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Corner {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    /// Kind, 1 light added to 0 paint, seed, life or time.
    pub p: [f32; 4],
    pub q: f32,
}
pub(crate) type Quad = (f32, [Corner; 4]);

const UV: [[f32; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]];

pub(crate) struct Expand<'a> {
    pub p: &'a Player,
    pub u: f32,
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub quads: Vec<Quad>,
}

impl Expand<'_> {
    fn anchor(&self, a: Anchor, ago: f32) -> (Vec3, Quat) {
        match a {
            Anchor::At(p) => (p * self.u, Quat::IDENTITY),
            Anchor::On(part, o) => {
                let (p, q) = self.p.part_at(part, ago);
                (p + q * (o * self.u), q)
            }
        }
    }

    fn push(&mut self, c: [Vec3; 4], uv: [[f32; 2]; 4], color: [Vec4; 4], p: [f32; 4], q: f32) {
        let mid = (c[0] + c[1] + c[2] + c[3]) * 0.25;
        self.quads.push(((mid - self.eye).length(), std::array::from_fn(|k| Corner { pos: c[k].to_array(), uv: uv[k], color: color[k].to_array(), p, q })));
    }

    fn flat(&mut self, at: Vec3, x: Vec3, y: Vec3, color: Vec4, p: [f32; 4], q: f32) {
        self.push([at - x - y, at + x - y, at - x + y, at + x + y], UV, [color; 4], p, q);
    }

    /// Half its size, turned, drawn out along `stretch` (metres).
    fn dot(&mut self, at: Vec3, half: f32, angle: f32, stretch: Vec3, color: Vec4, p: [f32; 4]) {
        if color.w <= 0.001 || half <= 0.0 {
            return;
        }
        let s = Vec2::new(stretch.dot(self.right), stretch.dot(self.up));
        let (x, y) = if s.length() > half * 0.05 {
            let d = s.normalize();
            ((self.right * d.x + self.up * d.y) * (half + s.length() * 0.5), (self.right * -d.y + self.up * d.x) * half)
        } else {
            let (sn, cs) = angle.to_radians().sin_cos();
            ((self.right * cs + self.up * sn) * half, (self.up * cs - self.right * sn) * half)
        };
        self.flat(at, x, y, color, p, 0.0);
    }

    pub fn all(&mut self, fx: &[Fx]) {
        for x in fx {
            match x {
                Fx::Ground(_) => {}
                Fx::Sprite(s) => {
                    let at = self.anchor(s.at, 0.0).0;
                    self.dot(at, s.size * 0.5 * self.u, s.angle, s.stretch * self.u, s.color, [s.dot as i32 as f32, s.add, s.seed, 0.0]);
                }
                Fx::Emit(m) => self.emit(m),
                Fx::Ribbon(r) | Fx::Line(r, ..) => {
                    let pts: Vec<_> = r.points.iter().map(|p| (p.0 * self.u, p.1 * self.u, p.2)).collect();
                    self.band(&pts, r.add, r.weave, r.time);
                }
                Fx::Trail(t) => self.trail(t),
            }
        }
    }

    fn emit(&mut self, e: &Emitter) {
        for (k, age, life) in e.alive() {
            let h = |ch: u32| hash(e.seed, k, ch);
            let sym = |ch: u32| h(ch) * 2.0 - 1.0;
            let ball = Vec3::new(sym(1), sym(2), sym(3));
            let ball = ball / ball.length().max(1.0);
            // Where and how it was born.
            let ago = age * (1.0 - e.follow);
            let (p0, q0) = self.anchor(e.at, ago);
            let a = h(5) * std::f32::consts::TAU;
            let ring = Vec3::new(a.sin(), 0.0, a.cos());
            let on_it = if let Born::Body = e.born { self.p.skin_at(h(4), ago) } else { None };
            let o = match e.born {
                Born::Point | Born::Body => Vec3::ZERO,
                Born::Sphere(r) => ball * r,
                Born::Disc(r) => ring * r * h(6).sqrt(),
                Born::Circle(r) => ring * r,
                Born::Box(s) => Vec3::new(sym(1), sym(2), sym(3)) * s * 0.5,
            };
            let (mut at, away) =
                on_it.unwrap_or((p0 + q0 * (o * self.u), q0 * if o.length_squared() > 1e-9 { o.normalize() } else { ball.normalize_or(Vec3::Y) }));
            let burst = e.burst[0] + (e.burst[1] - e.burst[0]) * h(7);
            let wild = Vec3::new(sym(11), sym(12), sym(13)) * e.random;
            let v0 = away * burst + e.vel + wild;
            // With drag the speed dies as exp(-d t).
            let (go, fall, now, pulled) = if e.drag > 0.01 {
                let x = (-e.drag * age).exp();
                ((1.0 - x) / e.drag, (age - (1.0 - x) / e.drag) / e.drag, x, (1.0 - x) / e.drag)
            } else {
                (age, 0.5 * age * age, 1.0, age)
            };
            let mut v = v0 * now + e.pull * pulled;
            at += (v0 * go + e.pull * fall) * self.u;
            let x = age / life;
            if e.sway > 0.0 {
                let w = |c: u32| ((age * (0.5 + 0.8 * h(c)) + h(c + 1)) * std::f32::consts::TAU).sin();
                at += Vec3::new(w(20), w(22) * 0.5, w(24)) * e.sway * self.u * x.min(0.5) * 2.0;
            }
            if e.floor && at.y < 0.01 * self.u {
                at.y = 0.01 * self.u;
                v = Vec3::ZERO;
            }
            let [a, b, c] = e.size;
            let size = if x < 0.5 { a + (b - a) * x * 2.0 } else { b + (c - b) * (x * 2.0 - 1.0) } * (1.0 - e.vary * h(8));
            let c = if x < 0.5 { e.color[0].lerp(e.color[1], x * 2.0) } else { e.color[1].lerp(e.color[2], x * 2.0 - 1.0) };
            // Born and gone without a pop.
            let soft = (age / 0.04).min(1.0) * ((life - age) / 0.06).clamp(0.0, 1.0);
            let angle = h(9) * 360.0 * f32::from(e.spin != 0.0) + sym(10) * e.spin * age;
            self.dot(at, size * 0.5 * self.u, angle, v * e.stretch * self.u, c * Vec4::new(1.0, 1.0, 1.0, soft), [e.dot as i32 as f32, e.add, h(14), x]);
        }
    }

    pub fn mark(&mut self, d: &Decal) {
        if d.color.w <= 0.001 || d.grow <= 0.0 {
            return;
        }
        let at = (d.at + if d.upright { Vec3::ZERO } else { Vec3::Y * 0.003 }) * self.u;
        let (s, c) = d.angle.to_radians().sin_cos();
        let (ax, ay) = if d.upright { (self.right, self.up) } else { (-Vec3::X, -Vec3::Z) };
        let r = d.radius * self.u;
        self.flat(at, (ax * c + ay * s) * r, (ay * c - ax * s) * r, d.color, [(100 + d.mark as i32) as f32, d.add, d.seed, d.grow.min(1.0)], d.line);
    }

    fn band(&mut self, pts: &[(Vec3, f32, Vec4)], add: f32, weave: Weave, time: f32) {
        let mut along = 0.0;
        let side = |i: usize| {
            let d = pts[(i + 1).min(pts.len() - 1)].0 - pts[i.saturating_sub(1)].0;
            d.cross(self.eye - pts[i].0).normalize_or(self.right)
        };
        let sides: Vec<Vec3> = (0..pts.len()).map(side).collect();
        for i in 1..pts.len() {
            let (a, b) = (&pts[i - 1], &pts[i]);
            let next = along + (b.0 - a.0).length() / (a.1 + b.1).max(1e-5);
            let (sa, sb) = (sides[i - 1] * a.1 * 0.5, sides[i] * b.1 * 0.5);
            self.push([a.0 - sa, b.0 - sb, a.0 + sa, b.0 + sb], [[along, -1.0], [next, -1.0], [along, 1.0], [next, 1.0]], [a.2, b.2, a.2, b.2], [(200 + weave as i32) as f32, add, 0.0, time], 0.0);
            along = next;
        }
    }

    fn trail(&mut self, t: &Trail) {
        let n = (t.secs * 90.0).ceil().clamp(2.0, 120.0) as usize;
        let pts: Vec<_> = (0..=n)
            .map(|i| {
                let k = i as f32 / n as f32;
                let (p, q) = self.p.part_at(t.on, k * t.secs);
                (p + q * (t.offset * self.u), t.width * self.u * (1.0 - k).powf(0.7).max(0.02), t.color * Vec4::new(1.0, 1.0, 1.0, (1.0 - k) * (1.0 - k)))
            })
            .collect();
        self.band(&pts, t.add, t.weave, self.p.time);
    }

    pub fn back(&mut self, b: &Back) {
        if b.light <= 0.001 {
            return;
        }
        let at = b.at * self.u;
        let at = at + (at - self.eye).normalize_or(Vec3::Z) * 0.2 * self.u;
        let r = b.size * self.u;
        let kind = 300 + i32::from(b.kind == BackKind::Rain);
        self.flat(at, self.right * r, self.up * r, b.color.extend(b.light), [kind as f32, 1.0, 1.0, b.time], 0.0);
    }
}
