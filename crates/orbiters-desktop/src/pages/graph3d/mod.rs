//! A graph in space, as Explore groups and the friends' graph draw it: where it is looked at from and how a person moves that
//! ([`Rig`]), and its marks on the GPU ([`gpu`]). First of Explore groups alone (batch 1233, row 26).
pub(crate) mod gpu;

use egui::{vec2, PointerButton, Rect, Ui, Vec2};
use orbiters_core::group_explore::space::P3;
use orbiters_ui::anim;

/// How tall the view is seen (radians): narrow enough that balls at the sides stay round.
const FOV: f32 = 0.72;
const TURN: f32 = 0.0052;
/// How fast a turn, a move and a zoom run out once let go (a second).
const DRAG: f32 = 4.2;
const ZOOM_CATCH: f32 = 14.0;
const FLIGHT: f64 = 0.6;
const DIST: (f32, f32) = (60.0, 14_000.0);
/// The part of the stage's height and width what is framed takes.
const FRAMED: f32 = 0.84;

pub(crate) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn along(a: P3, d: P3, k: f32) -> P3 {
    [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k]
}
pub(crate) fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where the picture is looked at from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    /// The point looked at, about which it turns.
    pub at: P3,
}

/// A camera's axes, worked out once a frame.
pub(crate) struct Eye {
    pub right: P3,
    pub up: P3,
    pub ahead: P3,
    from: P3,
    pub focal: f32,
    middle: Vec2,
}

impl Camera {
    pub fn eye(&self, stage: Vec2) -> Eye {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        let ahead = [-sy * cp, -sp, -cy * cp];
        Eye { right: [cy, 0.0, -sy], up: [-sy * sp, cp, -cy * sp], ahead, from: along(self.at, ahead, -self.dist), focal: 0.5 * stage.y / (0.5 * FOV).tan(), middle: stage * 0.5 }
    }
}

impl Eye {
    /// A place on the stage (points from its corner) and how far ahead it is; `None` behind the eye or right before it.
    pub fn see(&self, p: P3) -> Option<(Vec2, f32)> {
        let d = sub(p, self.from);
        let z = dot(d, self.ahead);
        (z > 12.0).then(|| (self.middle + vec2(dot(d, self.right), -dot(d, self.up)) * (self.focal / z), z))
    }
}

/// Where a graph is looked at from, moved by the person and by what still runs out.
pub(crate) struct Rig {
    pub camera: Option<Camera>,
    /// Radians and points a second, once let go.
    pub spin: Vec2,
    slide: Vec2,
    /// How much nearer it still goes (the logarithm of the distance), and towards which point of the stage.
    nearer: f32,
    towards: Vec2,
    pub flight: Option<(Camera, Camera, f64)>,
    last: f64,
    /// The person turned it once: the words on how to are no longer needed.
    pub turned: bool,
}

impl Default for Rig {
    fn default() -> Self {
        Self { camera: None, spin: Vec2::ZERO, slide: Vec2::ZERO, nearer: 0.0, towards: Vec2::ZERO, flight: None, last: 0.0, turned: false }
    }
}

impl Rig {
    /// The camera from which `kept` fill the stage, but for the outermost `aside` of them on each side.
    pub fn framed(kept: &[P3], turn: (f32, f32), stage: Vec2, aside: f32) -> Option<Camera> {
        if kept.is_empty() {
            return None;
        }
        let n = kept.len() as f32;
        let mut camera = Camera { yaw: turn.0, pitch: turn.1, dist: 1.0, at: kept.iter().fold([0.0; 3], |a, p| along(a, *p, 1.0 / n)) };
        let nth = |mut v: Vec<f32>, q: f32| {
            v.sort_by(f32::total_cmp);
            v[((v.len() - 1) as f32 * q).round() as usize]
        };
        let half = (stage * 0.5 * FRAMED).max(Vec2::splat(20.0));
        for _ in 0..3 {
            let eye = camera.eye(stage);
            let seen: Vec<P3> = kept.iter().map(|p| { let d = sub(*p, camera.at); [dot(d, eye.right), dot(d, eye.up), dot(d, eye.ahead)] }).collect();
            // Its middle in the middle, then as near as its sides allow at the depth they are at.
            let mid = |k: usize| 0.5 * (nth(seen.iter().map(|p| p[k]).collect(), aside) + nth(seen.iter().map(|p| p[k]).collect(), 1.0 - aside));
            let (x, y) = (mid(0), mid(1));
            camera.dist = nth(seen.iter().map(|p| ((p[0] - x).abs() * eye.focal / half.x).max((p[1] - y).abs() * eye.focal / half.y) - p[2]).collect(), 1.0 - aside).clamp(DIST.0 * 2.0, DIST.1);
            camera.at = along(along(camera.at, eye.right, x), eye.up, y);
        }
        Some(camera)
    }

    pub fn fly(&mut self, ctx: &egui::Context, to: Camera, now: f64) {
        (self.spin, self.slide, self.nearer) = (Vec2::ZERO, Vec2::ZERO, 0.0);
        match self.camera.filter(|_| anim::is_live(ctx)) {
            Some(from) => self.flight = Some((from, to, now)),
            None => self.camera = Some(to),
        }
    }

    /// The camera at `now`, moved by the person and by what still runs out; whether it moves on.
    pub fn steer(&mut self, ui: &Ui, resp: &egui::Response, stage: Rect, now: f64) -> bool {
        let dt = (now - self.last).clamp(0.0, 0.05) as f32;
        self.last = now;
        let live = anim::is_live(ui.ctx());
        let Some(mut c) = self.camera else { return false };
        let shift = ui.input(|i| i.modifiers.shift);
        let turning = resp.dragged_by(PointerButton::Primary) && !shift;
        let moving = resp.dragged() && !turning;
        let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0) } else { 0.0 };
        if turning || moving || scroll.abs() > 0.01 {
            self.flight = None;
        }
        if let Some((from, to, at)) = self.flight {
            let t = ((now - at) / FLIGHT).clamp(0.0, 1.0) as f32;
            let k = t * t * (3.0 - 2.0 * t);
            let mix = |a: f32, b: f32| a + (b - a) * k;
            c = Camera { yaw: mix(from.yaw, to.yaw), pitch: mix(from.pitch, to.pitch), dist: (mix(from.dist.ln(), to.dist.ln())).exp(), at: along(from.at, sub(to.at, from.at), k) };
            self.camera = Some(c);
            if t >= 1.0 {
                (self.camera, self.flight) = (Some(to), None);
            }
            return true;
        }
        // Pressed: it holds still, or follows the pointer.
        if resp.is_pointer_button_down_on() {
            (self.spin, self.slide) = (Vec2::ZERO, Vec2::ZERO);
        }
        let (mut turn, mut slide) = (Vec2::ZERO, Vec2::ZERO);
        if turning {
            turn = resp.drag_delta() * TURN;
            self.turned = true;
        } else if moving {
            slide = resp.drag_delta();
            self.turned = true;
        } else if resp.drag_stopped() && live {
            // (The pointer's own speed: held still before it is let go, nothing runs on.)
            let v = ui.input(|i| i.pointer.velocity());
            if resp.drag_stopped_by(PointerButton::Primary) && !shift { self.spin = v * TURN } else { self.slide = v }
        }
        if !turning && !moving {
            turn = self.spin * dt;
            slide = self.slide * dt;
            let k = (-DRAG * dt).exp();
            self.spin *= k;
            self.slide *= k;
            if self.spin.length() < 0.012 {
                self.spin = Vec2::ZERO;
            }
            if self.slide.length() < 3.0 {
                self.slide = Vec2::ZERO;
            }
        }
        c.yaw -= turn.x;
        c.pitch = (c.pitch + turn.y).clamp(-1.45, 1.45);
        let eye = c.eye(stage.size());
        let unit = c.dist / eye.focal;
        c.at = along(along(c.at, eye.right, -slide.x * unit), eye.up, slide.y * unit);
        if scroll.abs() > 0.01 {
            self.nearer += scroll * 0.0025;
            self.towards = resp.hover_pos().map_or(Vec2::ZERO, |p| p - stage.center());
        }
        if self.nearer != 0.0 {
            self.turned = true;
            let step = if !live || self.nearer.abs() < 0.002 { self.nearer } else { self.nearer * (1.0 - (-ZOOM_CATCH * dt).exp()) };
            self.nearer -= step;
            let was = c.dist;
            c.dist = (c.dist * (-step).exp()).clamp(DIST.0, DIST.1);
            // What is under the pointer stays under it.
            let k = (was - c.dist) / eye.focal;
            c.at = along(along(c.at, eye.right, self.towards.x * k), eye.up, -self.towards.y * k);
        }
        self.camera = Some(c);
        self.spin != Vec2::ZERO || self.slide != Vec2::ZERO || self.nearer != 0.0
    }

    /// A press on nearer or farther, by `k` times.
    pub fn zoom(&mut self, k: f32) {
        self.nearer += k.ln();
        self.towards = Vec2::ZERO;
    }

    /// It turns or flies: nothing is pointed at.
    pub fn busy(&self) -> bool {
        self.flight.is_some() || self.spin.length() > 0.2
    }
}
