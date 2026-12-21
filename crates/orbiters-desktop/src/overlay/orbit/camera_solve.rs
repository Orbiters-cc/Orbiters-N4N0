//! **One solve per grip** (batch 1227, stream C): where VRChat's camera panel sits in the hand that holds it (or in the room while it
//! lies), from every look at N4N0's marks since the grip began, each look with the hand of the VRChat frame that drew it.
//!
//! Before this, each look was solved alone ([`super::camera_reposition`]'s `fit`), dated by the overlay's poll, and only trusted while
//! the head and the holding hand were still (`check_eye_window`: 1.2° / 10 mm over 140 ms; `steadiness`: 4 mm / 1° over the look's
//! window), then three agreeing looks were averaged. While the person turned, every look was refused, and the error of a single
//! frontal look (depth and tilt are weakly seen face on) came out sideways when the panel was later seen from the side.
//!
//! Here the panel is one rigid unknown per grip, `X` (hand to panel), with its size and one timing offset: every look adds its marks'
//! pixels in both eyes, the eye of its own compositor frame (`hmd_pose`), and the hand of the VRChat frame the picture is of (the
//! held camera's frame clock, [`super::vr::held_twin`]). A look taken while turning counts: its pixels are weighed by how far the
//! marks move on the picture in the uncertainty of the frame's moment ([`GripLook::timing_s`]) instead of being refused. Looks from
//! different sides fix depth and tilt together. A wrong look (a misread mark) is held down by a robust loss and dropped when it
//! disagrees alone; a change of grip (drift) shows as two looks in a row that disagree, and the solve starts over from them.
//!
//! The planar solve of a single look ([`solve_look`]) starts from both poses IPPE gives for a plane seen by four or more marks
//! (Collins & Bartoli 2014: a plane seen from the side has two poses that fit nearly as well, mirrored about the line of sight) and
//! from what was believed, refines each by damped Gauss-Newton (Levenberg-Marquardt) and keeps the best, with the runner-up's cost
//! (how ambiguous the look was). Across a grip the ambiguity is settled by all looks together.
//!
//! The solve also says how well the grip is known ([`Grip::bound_seen_mrad`], the 95 % bound of the panel's corners as the eyes see them) and what a
//! look at a given place would add ([`Grip::gain`]), so looks are taken only while they can change the answer.

use super::camera_reposition::{mark_units, MARKS, ODD_MARK, PICTURE_UNITS};
use crate::eye_mirror::Mirror;
use orbiters_openvr::Matrix34;
use std::collections::VecDeque;

pub type V3 = [f64; 3];
type M3 = [[f64; 3]; 3];

/// A mark's centre on a picture, its noise when still and sharp (pixels): the finder's sub-pixel centroid on the owner's 12-17 looks
/// fitted at 0.04-0.10 px RMS in the sandbox and 1.2-1.3 px systematic on his headset's pictures; the floor is between, and a look's
/// own residual raises it ([`Grip`] scales its bound by the fit).
pub const CENTRE_PX: f64 = 0.35;
/// The robust loss's scale (Cauchy), in noise units: a residual this many sigmas off counts half.
const ROBUST: f64 = 3.0;
/// A look whose marks sit this many sigmas off the grip (RMS) is wrong or the grip changed.
const OUTLIER_SIGMAS: f64 = 4.0;
/// Looks set aside in a row, before the grip is known, that start it over from them: a grip learnt from looks whose wide sigma (a
/// fast hand) let a wrong solve stand turns every sharp still look after it into an outlier (2026-12-21 sandbox film, fast run:
/// 132 set aside, 97 used, the tools 6 mrad off the panel the whole run while the old main stayed on it).
const ASIDE_RESTART: usize = 3;
/// Looks kept for one grip: the newest; older ones are folded whole into the solve's normal equations when dropped
/// ([`Grip::folded`]), so the window bounds the work a look costs, not what the grip remembers.
pub const LOOKS_KEPT: usize = 8;
/// Damped steps a new look gets from the last answer (the first six get more: the grip is still far).
const STEPS: usize = 3;
/// How far the grip may be from what the copy believed before any look (the prior's spread): a grip guessed at the take.
const PRIOR_M: f64 = 0.05;
const PRIOR_RAD: f64 = 0.17;
/// How far the drawing moment may be off the frame clock's (seconds): a constant for the grip, measured when the hand moves.
const LAG_PRIOR_S: f64 = 0.01;
/// The learnt lag is never trusted closer than this (seconds): a grip's own spread for it is too sure when its motion hardly told it
/// from the grip (a fast slide).
const LAG_FLOOR_S: f64 = 0.003;
/// How much of what the lag's average learnt stays at each grip ended (about the last five count).
const LAG_MEMORY: f64 = 0.8;
/// The panel's width when no look saw it with both eyes: held at the width known (log-scale spread), else free within 5 %.
const UNIT_FIXED: f64 = 0.002;
const UNIT_FREE: f64 = 0.05;
/// The grip is known when its corners' 95 % bound, as the eyes see it ([`Grip::bound_seen_mrad`]), is within this: a third of the
/// 3 mrad aim.
pub const KNOWN_MRAD: f64 = 1.0;
/// Half the distance between the eyes (metres): how a corner's error in depth shows, as the eyes' disparity.
const EYES_HALF_M: f64 = 0.032;
/// A look is worth taking while it would shrink the bound by at least this share (or the grip is not known yet).
pub const WORTH: f64 = 0.2;

// ---- small linear algebra (f64) ---------------------------------------------------------------------------------------------------------

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn mv(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
fn mt(m: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}
fn mm(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// The rotation `exp([w]x)` (Rodrigues).
pub fn exp3(w: V3) -> M3 {
    let th = norm(w);
    let k = [[0.0, -w[2], w[1]], [w[2], 0.0, -w[0]], [-w[1], w[0], 0.0]];
    let (a, b) = if th < 1e-8 { (1.0, 0.5) } else { (th.sin() / th, (1.0 - th.cos()) / (th * th)) };
    let k2 = mm(&k, &k);
    std::array::from_fn(|i| std::array::from_fn(|j| f64::from(u8::from(i == j)) + a * k[i][j] + b * k2[i][j]))
}

/// The rotation vector of `r`.
pub fn log3(r: &M3) -> V3 {
    let c = ((r[0][0] + r[1][1] + r[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let th = c.acos();
    let v = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    if th < 1e-7 {
        return mul(v, 0.5);
    }
    if th > std::f64::consts::PI - 1e-4 {
        // Near a half turn: the axis from the diagonal.
        let d = [r[0][0], r[1][1], r[2][2]];
        let i = (0..3).max_by(|&a, &b| d[a].total_cmp(&d[b])).unwrap_or(0);
        let mut axis = [0.0; 3];
        axis[i] = ((d[i] + 1.0) / 2.0).max(0.0).sqrt();
        for j in 0..3 {
            if j != i {
                axis[j] = (r[i][j] + r[j][i]) / (4.0 * axis[i].max(1e-9));
            }
        }
        let l = norm(axis).max(1e-12);
        return mul(axis, th / l);
    }
    mul(v, th / (2.0 * th.sin()))
}

/// Solves `a x = b` (n by n, partial pivoting).
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for k in 0..n {
        let p = (k..n).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))?;
        if !a[p][k].is_finite() || a[p][k].abs() < 1e-14 {
            return None;
        }
        a.swap(k, p);
        b.swap(k, p);
        for i in k + 1..n {
            let f = a[i][k] / a[k][k];
            if f == 0.0 {
                continue;
            }
            for j in k..n {
                a[i][j] -= f * a[k][j];
            }
            b[i] -= f * b[k];
        }
    }
    for i in (0..n).rev() {
        let rest: f64 = (i + 1..n).map(|k| a[i][k] * b[k]).sum();
        b[i] = (b[i] - rest) / a[i][i];
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

fn inverse(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let cols: Option<Vec<Vec<f64>>> = (0..n).map(|c| solve(a.to_vec(), (0..n).map(|i| f64::from(u8::from(i == c))).collect())).collect();
    let cols = cols?;
    Some((0..n).map(|i| (0..n).map(|j| cols[j][i]).collect()).collect())
}

/// A rigid pose (rotation and place), double precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub r: M3,
    pub t: V3,
}

impl Pose {
    pub const IDENTITY: Pose = Pose { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };

    pub fn of(m: &Matrix34) -> Self {
        let r = std::array::from_fn(|i| std::array::from_fn(|j| f64::from(m.m[i][j])));
        Self { r, t: std::array::from_fn(|i| f64::from(m.m[i][3])) }
    }

    pub fn m34(&self) -> Matrix34 {
        Matrix34 { m: std::array::from_fn(|i| [self.r[i][0] as f32, self.r[i][1] as f32, self.r[i][2] as f32, self.t[i] as f32]) }
    }

    pub fn then(&self, b: &Pose) -> Pose {
        Pose { r: mm(&self.r, &b.r), t: add(mv(&self.r, b.t), self.t) }
    }

    pub fn inv(&self) -> Pose {
        let r = mt(&self.r);
        Pose { r, t: mul(mv(&r, self.t), -1.0) }
    }

    pub fn at(&self, p: V3) -> V3 {
        add(mv(&self.r, p), self.t)
    }

    /// This pose moved by `d` in its own frame: turned by `d[0..3]` and shifted by `d[3..6]`.
    fn nudged(&self, d: &[f64]) -> Pose {
        Pose { r: mm(&self.r, &exp3([d[0], d[1], d[2]])), t: add(self.t, mv(&self.r, [d[3], d[4], d[5]])) }
    }

    pub fn apart_m(&self, b: &Pose) -> f64 {
        norm(sub(self.t, b.t))
    }

    pub fn turned_rad(&self, b: &Pose) -> f64 {
        norm(log3(&mm(&mt(&self.r), &b.r)))
    }
}

/// The spin (rad/s, the room's axes) and speed (m/s) that take `a` to `b` in `dt` seconds.
pub fn motion_between(a: &Matrix34, b: &Matrix34, dt: f64) -> ([f32; 3], [f32; 3]) {
    let (a, b) = (Pose::of(a), Pose::of(b));
    let spin = mul(log3(&mm(&b.r, &mt(&a.r))), 1.0 / dt);
    (spin.map(|v| v as f32), mul(sub(b.t, a.t), 1.0 / dt).map(|v| v as f32))
}

// ---- pictures -------------------------------------------------------------------------------------------------------------------------------

/// One eye's picture of a look: the eye as it stood (the compositor frame's), what the picture covers, its whole size, and N4N0's marks
/// found on it (pixels), in [`mark_units`]' order.
#[derive(Clone, Copy, Debug)]
pub struct EyeView {
    pub eye: Matrix34,
    pub mirror: Mirror,
    pub size: [f32; 2],
    pub marks: [Option<[f32; 2]>; MARKS],
}

impl EyeView {
    pub fn seen(&self) -> usize {
        self.marks.iter().flatten().count()
    }
}

struct Cam {
    inv: Pose,
    from: [f64; 2],
    span: [f64; 2],
    size: [f64; 2],
}

impl Cam {
    fn of(v: &EyeView) -> Self {
        Self {
            inv: Pose::of(&v.eye).inv(),
            from: v.mirror.from.map(f64::from),
            span: v.mirror.spans.map(f64::from),
            size: v.size.map(f64::from),
        }
    }

    /// A room point's pixel, and the pixel's derivative by the point (2 x 3); None behind the eye.
    fn pixel(&self, p: V3) -> Option<([f64; 2], [V3; 2])> {
        let v = self.inv.at(p);
        if v[2] > -1e-4 {
            return None;
        }
        let (k0, k1) = (self.size[0] / self.span[0], self.size[1] / self.span[1]);
        let q = [(v[0] / -v[2] - self.from[0]) * k0, (v[1] / v[2] - self.from[1]) * k1];
        let dv = [[-1.0 / v[2], 0.0, v[0] / (v[2] * v[2])], [0.0, 1.0 / v[2], -v[1] / (v[2] * v[2])]];
        let r = &self.inv.r;
        let d: [V3; 2] = std::array::from_fn(|a| {
            let k = if a == 0 { k0 } else { k1 };
            std::array::from_fn(|j| k * (dv[a][0] * r[0][j] + dv[a][1] * r[1][j] + dv[a][2] * r[2][j]))
        });
        Some((q, d))
    }

    /// A pixel as a tangent of the standard camera (x right, y down, looking ahead).
    fn tangent(&self, px: [f32; 2]) -> [f64; 2] {
        [self.from[0] + f64::from(px[0]) / self.size[0] * self.span[0], self.from[1] + f64::from(px[1]) / self.size[1] * self.span[1]]
    }

    /// Pixels a tangent (horizontally).
    fn sharpness(&self) -> f64 {
        (self.size[0] / self.span[0]).abs()
    }
}

/// The marks on the panel (its own frame, metres) at `unit` metres a panel unit.
fn mark_points(unit: f64) -> [V3; MARKS] {
    mark_units().map(|[u, v]| [f64::from(u) * unit, -f64::from(v) * unit, 0.0])
}

// ---- IPPE ------------------------------------------------------------------------------------------------------------------------------------

/// Both poses of a plane (its points `plane` on z = 0) seen at `image` (tangents of the standard camera: x right, y down, looking along +z):
/// IPPE, Collins & Bartoli 2014, "Infinitesimal Plane-Based Pose Estimation". Each pose takes the plane's points to the camera. Four
/// points or more, not on one line.
pub fn ippe(plane: &[[f64; 2]], image: &[[f64; 2]]) -> Option<[Pose; 2]> {
    let n = plane.len();
    if n < 4 || image.len() != n {
        return None;
    }
    let c = plane.iter().fold([0.0; 2], |a, p| [a[0] + p[0] / n as f64, a[1] + p[1] / n as f64]);
    let spread = (plane.iter().map(|p| (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sum::<f64>() / n as f64).sqrt().max(1e-9);
    let s = 1.0 / spread;
    // The homography from the centred, scaled plane to the image, h8 = 1 (the plane's middle is in front of the eye).
    let mut a = vec![vec![0.0; 8]; 8];
    let mut b = vec![0.0; 8];
    for (p, q) in plane.iter().zip(image) {
        let (x, y) = ((p[0] - c[0]) * s, (p[1] - c[1]) * s);
        let rows = [([x, y, 1.0, 0.0, 0.0, 0.0, -q[0] * x, -q[0] * y], q[0]), ([0.0, 0.0, 0.0, x, y, 1.0, -q[1] * x, -q[1] * y], q[1])];
        for (row, rhs) in rows {
            for i in 0..8 {
                b[i] += row[i] * rhs;
                for j in 0..8 {
                    a[i][j] += row[i] * row[j];
                }
            }
        }
    }
    let h = solve(a, b)?;
    // The homography's Jacobian at the plane's middle (by metres) and where the middle is seen.
    let v = [h[2], h[5]];
    let jac = [[(h[0] - h[6] * h[2]) * s, (h[1] - h[7] * h[2]) * s], [(h[3] - h[6] * h[5]) * s, (h[4] - h[7] * h[5]) * s]];
    // The turn taking the line of sight +z to the middle's direction.
    let p = {
        let l = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
        [v[0] / l, v[1] / l, 1.0 / l]
    };
    let axis = [-p[1], p[0], 0.0];
    let sin = norm(axis);
    let rv = if sin < 1e-12 { Pose::IDENTITY.r } else { exp3(mul(axis, sin.atan2(p[2]) / sin)) };
    let bm = [[rv[0][0] - v[0] * rv[2][0], rv[0][1] - v[0] * rv[2][1]], [rv[1][0] - v[1] * rv[2][0], rv[1][1] - v[1] * rv[2][1]]];
    let det = bm[0][0] * bm[1][1] - bm[0][1] * bm[1][0];
    if det.abs() < 1e-14 {
        return None;
    }
    let bi = [[bm[1][1] / det, -bm[0][1] / det], [-bm[1][0] / det, bm[0][0] / det]];
    let am: [[f64; 2]; 2] = std::array::from_fn(|i| std::array::from_fn(|j| bi[i][0] * jac[0][j] + bi[i][1] * jac[1][j]));
    let (p00, p01, p11) = (am[0][0].powi(2) + am[0][1].powi(2), am[0][0] * am[1][0] + am[0][1] * am[1][1], am[1][0].powi(2) + am[1][1].powi(2));
    let gamma = (0.5 * (p00 + p11 + ((p00 - p11).powi(2) + 4.0 * p01 * p01).sqrt())).sqrt();
    if !(gamma > 1e-12) {
        return None;
    }
    let rt = am.map(|row| row.map(|x| x / gamma));
    let b0 = (1.0 - rt[0][0].powi(2) - rt[1][0].powi(2)).max(0.0).sqrt();
    let mut b1 = (1.0 - rt[0][1].powi(2) - rt[1][1].powi(2)).max(0.0).sqrt();
    if -rt[0][0] * rt[0][1] - rt[1][0] * rt[1][1] < 0.0 {
        b1 = -b1;
    }
    let pose = |sign: f64| -> Option<Pose> {
        let c0 = [rt[0][0], rt[1][0], sign * b0];
        let c1 = [rt[0][1], rt[1][1], sign * b1];
        let c2 = cross(c0, c1);
        let local: M3 = std::array::from_fn(|i| [c0[i], c1[i], c2[i]]);
        let r = mm(&rv, &local);
        // The place, least squares over every point (algebraic: each point on its line of sight).
        let mut a = vec![vec![0.0; 3]; 3];
        let mut b = vec![0.0; 3];
        for (pp, q) in plane.iter().zip(image) {
            let rp = mv(&r, [pp[0], pp[1], 0.0]);
            for (row, rhs) in [([-1.0, 0.0, q[0]], rp[0] - q[0] * rp[2]), ([0.0, -1.0, q[1]], rp[1] - q[1] * rp[2])] {
                for i in 0..3 {
                    b[i] += row[i] * rhs;
                    for j in 0..3 {
                        a[i][j] += row[i] * row[j];
                    }
                }
            }
        }
        let t = solve(a, b)?;
        (t[2] > 0.0).then_some(Pose { r, t: [t[0], t[1], t[2]] })
    };
    Some([pose(1.0)?, pose(-1.0)?])
}

/// The standard camera (x right, y down, ahead +z) against the eye's own frame (x right, y up, ahead -z).
const FLIP: M3 = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];

/// The panel's two IPPE poses in the room from one eye's picture showing four marks or more.
fn ippe_in_room(view: &EyeView, unit: f64) -> Option<[Pose; 2]> {
    let cam = Cam::of(view);
    let points = mark_points(unit);
    let (plane, image): (Vec<[f64; 2]>, Vec<[f64; 2]>) =
        view.marks.iter().zip(points).filter_map(|(m, p)| m.map(|m| ([p[0], p[1]], cam.tangent(m)))).unzip();
    let poses = ippe(&plane, &image)?;
    let eye = Pose::of(&view.eye);
    Some(poses.map(|s| eye.then(&Pose { r: mm(&FLIP, &s.r), t: mv(&FLIP, s.t) })))
}

// ---- the grip: looks and their solve ------------------------------------------------------------------------------------------------

/// One look for a grip: its eyes' pictures, the hand that drew the panel (identity while the panel lies in the room), that hand's
/// spin (rad/s) and speed (m/s) in the room, and how uncertain the moment of the hand is (seconds).
#[derive(Clone, Debug)]
pub struct GripLook {
    pub views: Vec<EyeView>,
    pub hand: Matrix34,
    pub spin: [f32; 3],
    pub velocity: [f32; 3],
    pub timing_s: f32,
}

impl GripLook {
    pub fn lying(views: Vec<EyeView>) -> Self {
        Self { views, hand: Pose::IDENTITY.m34(), spin: [0.0; 3], velocity: [0.0; 3], timing_s: 0.0 }
    }

    fn odd(&self) -> bool {
        self.views.iter().any(|v| v.marks[ODD_MARK].is_some())
    }

    /// Both eyes show three marks or more: the panel's width is seen.
    pub fn stereo(&self) -> bool {
        self.views.len() == 2 && (0..MARKS).filter(|&k| self.views.iter().all(|v| v.marks[k].is_some())).count() >= 3
    }

    fn marks(&self) -> usize {
        self.views.iter().map(EyeView::seen).max().unwrap_or(0)
    }
}

/// What the grip is: the hand-to-panel pose, the log of the panel's unit (metres a panel unit) and the timing offset (seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    x: Pose,
    log_unit: f64,
    lag: f64,
}

impl State {
    fn moved(&self, d: &[f64]) -> State {
        State { x: self.x.nudged(&d[0..6]), log_unit: self.log_unit + d[6], lag: self.lag + d[7] }
    }
}

const N: usize = 8;

/// The normal equations of the grip's cost at a state: cost, J'WJ and J'Wr.
struct Normal {
    cost: f64,
    h: [[f64; N]; N],
    g: [f64; N],
    chi: f64,
    rows: usize,
    /// Found marks the state cannot put on their picture (behind the eye): such a state is refused.
    lost: usize,
    /// The marks' squared pixel residuals summed (unweighed) and how many (per axis).
    px: (f64, usize),
}

impl Normal {
    fn new() -> Self {
        Self { cost: 0.0, h: [[0.0; N]; N], g: [0.0; N], chi: 0.0, rows: 0, lost: 0, px: (0.0, 0) }
    }

    /// One residual pair (a mark's pixel, normalized by its sigma) with its Jacobian rows, robustly weighed.
    fn point(&mut self, r: [f64; 2], j: &[[f64; N]; 2]) {
        let r2 = r[0] * r[0] + r[1] * r[1];
        let c2 = ROBUST * ROBUST;
        let w = 1.0 / (1.0 + r2 / c2);
        self.cost += c2 * (1.0 + r2 / c2).ln();
        self.chi += w * r2;
        self.rows += 2;
        for a in 0..2 {
            for i in 0..N {
                self.g[i] += w * j[a][i] * r[a];
                for k in 0..N {
                    self.h[i][k] += w * j[a][i] * j[a][k];
                }
            }
        }
    }

    /// A plain (prior) residual with one row.
    fn prior(&mut self, r: f64, j: &[f64; N]) {
        self.cost += r * r;
        for i in 0..N {
            self.g[i] += j[i] * r;
            for k in 0..N {
                self.h[i][k] += j[i] * j[k];
            }
        }
    }
}

/// The hand of a look moved on by `lag` seconds at its spin and speed.
fn hand_at(look: &GripLook, lag: f64) -> (Pose, V3, V3) {
    let hand = Pose::of(&look.hand);
    let w = look.spin.map(f64::from);
    let v = look.velocity.map(f64::from);
    (Pose { r: mm(&exp3(mul(w, lag)), &hand.r), t: add(hand.t, mul(v, lag)) }, w, v)
}

/// One mark of one look: its predicted pixel, the pixel's derivative by the state's 8 parameters, and how fast it moves on the picture
/// with the moment (px/s).
fn mark_at(state: &State, look: &GripLook, cam: &Cam, q: V3) -> Option<([f64; 2], [[f64; N]; 2], f64)> {
    let (hand, w, v) = hand_at(look, state.lag);
    let a = hand.then(&state.x);
    let p = a.at(q);
    let (px, dp) = cam.pixel(p)?;
    // d p / d(turn) = A (-[q]x), d p / d(shift) = A, d p / d(log unit) = A q, d p / d(lag) = w x (p - hand) + v.
    let ar = &a.r;
    let cols: [V3; N] = {
        let qx = [[0.0, -q[2], q[1]], [q[2], 0.0, -q[0]], [-q[1], q[0], 0.0]];
        let mut c = [[0.0; 3]; N];
        for k in 0..3 {
            c[k] = std::array::from_fn(|i| -(0..3).map(|m| ar[i][m] * qx[m][k]).sum::<f64>());
            c[3 + k] = [ar[0][k], ar[1][k], ar[2][k]];
        }
        c[6] = mv(ar, q);
        c[7] = add(cross(w, sub(p, hand.t)), v);
        c
    };
    let jac: [[f64; N]; 2] = std::array::from_fn(|r| std::array::from_fn(|k| dot(dp[r], cols[k])));
    let speed = jac[0][7].hypot(jac[1][7]);
    Some((px, jac, speed))
}

/// What one look says, alone: the sigma of its pixels (noise and the moment's uncertainty) at the state.
fn look_sigma(state: &State, look: &GripLook) -> f64 {
    let unit = state.log_unit.exp();
    let mut fastest = 0.0f64;
    let mut sharp = 0.0f64;
    for view in &look.views {
        let cam = Cam::of(view);
        sharp = sharp.max(cam.sharpness());
        for (m, q) in view.marks.iter().zip(mark_points(unit)) {
            if m.is_some() {
                if let Some((_, _, speed)) = mark_at(state, look, &cam, q) {
                    fastest = fastest.max(speed);
                }
            }
        }
    }
    // The noise floor is set at the gates' sharpness (731 px a tangent); sharper pictures show the same centre error in more pixels.
    let floor = CENTRE_PX * (sharp / (1620.0 / 2.215)).max(1.0);
    (floor * floor + (fastest * f64::from(look.timing_s)).powi(2)).sqrt()
}

/// How a look was taken into the grip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    /// Used.
    Used,
    /// Its marks disagree with the grip alone: held down and kept aside (a misread mark).
    Outlier,
    /// This look and the one before disagree with the grip the same way: the grip changed; it was started again from them.
    Restarted,
    /// Not enough to measure from (fewer than three marks, behind the eye, no first pose).
    Unusable,
}

/// One grip's solve. See the module's note.
#[derive(Clone, Debug, Default)]
pub struct Grip {
    /// The newest looks (at most [`LOOKS_KEPT`]): each with its weight (0: set aside) and its pixels' sigma, fixed when it came.
    looks: VecDeque<(GripLook, f64, f64)>,
    state: Option<State>,
    /// What was believed before any look, with its spreads (metres, radians).
    prior: Option<(Pose, f64, f64)>,
    /// What the looks dropped from the window said, kept whole: their normal equations about the state of the last drop (a quadratic
    /// of the 8 parameters, nothing inverted), so a dropped look still counts as if it were there.
    folded: Option<Folded>,
    unit_known: f64,
    unit_seen: bool,
    odd_seen: bool,
    /// The covariance of the state's 8 parameters (scaled by the fit), when solved.
    cov: Option<Vec<Vec<f64>>>,
    /// How late VRChat draws against the frame clock, as earlier grips said it (seconds, spread, weight); a property of the setup, so
    /// it outlives a change of grip. None: nothing learnt yet, zero within `LAG_PRIOR_S`.
    lag_learnt: Option<(f64, f64, f64)>,
    /// The last look disagreed with the grip (a possible change of grip).
    suspect: Option<GripLook>,
    /// Looks set aside in a row by the window's check, before the grip is known ([`ASIDE_RESTART`]).
    aside: Vec<GripLook>,
    /// Tests only: another count than [`ASIDE_RESTART`] (`usize::MAX`: the solve as it was before 2026-12-21).
    #[cfg(test)]
    pub aside_restart: Option<usize>,
    pub used: u32,
    pub outliers: u32,
    pub restarts: u32,
    /// The RMS of the last solve's residuals, in pixels.
    pub rms_px: f64,
}

/// Dropped looks' information as a quadratic about a state: that state, its matrix (J'WJ summed) and its gradient there (J'Wr).
type Folded = (State, [[f64; N]; N], [f64; N]);

/// Everything the solve holds besides the looks.
#[derive(Clone, Copy)]
struct Priors<'a> {
    belief: Option<(Pose, f64, f64)>,
    folded: Option<&'a Folded>,
    unit: (f64, f64),
    lag: (f64, f64),
}

/// The 8 parameters from `centre` to `s` (in the steps' own terms: turn and shift in the panel's frame).
fn apart(s: &State, centre: &State) -> [f64; N] {
    let turn = log3(&mm(&mt(&centre.x.r), &s.x.r));
    let shift = mv(&mt(&centre.x.r), sub(s.x.t, centre.x.t));
    [turn[0], turn[1], turn[2], shift[0], shift[1], shift[2], s.log_unit - centre.log_unit, s.lag - centre.lag]
}

impl Grip {
    pub fn clear(&mut self) {
        self.learn_lag();
        let lag_learnt = self.lag_learnt;
        #[cfg(test)]
        let aside_restart = self.aside_restart;
        *self = Self::default();
        self.lag_learnt = lag_learnt;
        #[cfg(test)]
        {
            self.aside_restart = aside_restart;
        }
    }

    /// The lag this grip told, into the average over grips (weighed by how well each told it; earlier grips count less and less).
    fn learn_lag(&mut self) {
        let (Some(s), Some(cov)) = (self.state, &self.cov) else { return };
        if self.used < 8 {
            return;
        }
        let var = cov[7][7].max(1e-8);
        let (mean, weight) = self.lag_learnt.map_or((0.0, 1.0 / (LAG_PRIOR_S * LAG_PRIOR_S)), |(m, _, w)| (m, w * LAG_MEMORY));
        let total = weight + 1.0 / var;
        self.lag_learnt = Some(((mean * weight + s.lag / var) / total, (1.0 / total).sqrt().clamp(LAG_FLOOR_S, LAG_PRIOR_S), total));
    }

    fn lag_prior(&self) -> (f64, f64) {
        self.lag_learnt.map_or((0.0, LAG_PRIOR_S), |(lag, spread, _)| (lag, spread))
    }

    fn priors(&self) -> Priors<'_> {
        Priors {
            belief: self.prior,
            folded: self.folded.as_ref(),
            unit: (self.unit_known.max(1e-9).ln(), if self.unit_seen { UNIT_FREE } else { UNIT_FIXED }),
            lag: self.lag_prior(),
        }
    }

    /// What the copy believes before any look: the hand-to-panel pose (or the room's while lying) and the unit.
    pub fn believe(&mut self, x: &Matrix34, unit: f32) {
        if self.state.is_none() {
            self.prior = Some((Pose::of(x), PRIOR_M, PRIOR_RAD));
            self.unit_known = f64::from(unit);
        }
    }

    pub fn is_started(&self) -> bool {
        self.state.is_some()
    }

    pub fn looks(&self) -> usize {
        self.looks.len()
    }

    /// The grip (hand to panel, or the room's while lying) and the panel's unit.
    pub fn estimate(&self) -> Option<(Matrix34, f32)> {
        let s = self.state?;
        Some((s.x.m34(), s.log_unit.exp() as f32))
    }

    /// The drawing moment's offset learnt from the frame clock (seconds).
    pub fn lag_s(&self) -> Option<f32> {
        self.state.map(|s| s.lag as f32)
    }

    /// Whether a look saw the panel's width with both eyes.
    pub fn width_seen(&self) -> bool {
        self.unit_seen
    }

    /// Whether the fifth mark told the panel's way up in a look used.
    pub fn way_up_seen(&self) -> bool {
        self.odd_seen
    }

    /// The 95 % bound of the panel's corners in the hand (metres), when solved.
    pub fn bound_m(&self) -> Option<f64> {
        let s = self.state?;
        bound(&s, self.cov.as_ref()?)
    }

    /// The 95 % bound of the panel's corners as the eyes of the newest look see them (mrad): across the line of sight, and along it
    /// as the eyes' disparity shows a depth. An error in the panel's size mostly moves it along the line of sight, which the eyes
    /// hardly see: this, not the bound in metres, says whether the tools look right.
    pub fn bound_seen_mrad(&self) -> Option<f64> {
        self.bound_from_eyes(true)
    }

    /// [`Grip::bound_seen_mrad`] across the line of sight alone: how far off the panel's edges look to either eye (its depth left
    /// out, which a panel's size being uncertain mostly moves). Enough to put the tools where the eyes see the panel.
    pub fn bound_across_mrad(&self) -> Option<f64> {
        self.bound_from_eyes(false)
    }

    fn bound_from_eyes(&self, depth: bool) -> Option<f64> {
        let s = self.state?;
        let (look, ..) = self.looks.iter().rev().find(|(_, w, _)| *w > 0.0)?;
        let eye = look.views.first()?.eye;
        bound_seen(&s, self.cov.as_ref()?, &Pose::of(&look.hand), [f64::from(eye.m[0][3]), f64::from(eye.m[1][3]), f64::from(eye.m[2][3])], depth)
    }

    /// Known: way up told, and the corners within [`KNOWN_MRAD`] as seen.
    pub fn known(&self) -> bool {
        self.odd_seen && self.bound_seen_mrad().is_some_and(|b| b <= KNOWN_MRAD)
    }

    /// How much a look with these eyes, the hand there (and moving so), would shrink the bound: a share (0 nothing, 1 all).
    pub fn gain(&self, eyes: &[(Matrix34, Mirror, [f32; 2])], hand: &Matrix34, spin: [f32; 3], velocity: [f32; 3], timing_s: f32) -> f64 {
        let (Some(state), Some(cov)) = (self.state, self.cov.as_ref()) else { return 1.0 };
        let Some(before) = bound(&state, cov) else { return 1.0 };
        let unit = state.log_unit.exp();
        let mut look = GripLook { views: Vec::new(), hand: *hand, spin, velocity, timing_s };
        for (eye, mirror, size) in eyes {
            let view = EyeView { eye: *eye, mirror: *mirror, size: *size, marks: [None; MARKS] };
            let cam = Cam::of(&view);
            let marks = mark_points(unit).map(|q| {
                mark_at(&state, &look, &cam, q).map(|(px, ..)| [px[0] as f32, px[1] as f32]).filter(|p| p[0] >= 0.0 && p[1] >= 0.0 && p[0] <= size[0] && p[1] <= size[1])
            });
            look.views.push(EyeView { marks, ..view });
        }
        if look.marks() < 4 {
            return 0.0;
        }
        let Some(h) = inverse(cov) else { return 1.0 };
        let mut normal = Normal::new();
        normal.h = std::array::from_fn(|i| std::array::from_fn(|k| h[i][k]));
        let sigma = look_sigma(&state, &look);
        add_look(&mut normal, &state, &look, sigma, 1.0, true);
        let Some(after_cov) = inverse(&normal.h.iter().map(|r| r.to_vec()).collect::<Vec<_>>()) else { return 0.0 };
        bound(&state, &after_cov).map_or(0.0, |after| (1.0 - after / before).max(0.0))
    }

    /// Adds a look and solves again: a few damped steps from the last answer over the window and what the dropped looks said.
    pub fn add(&mut self, look: GripLook) -> Added {
        if look.marks() < 3 && !(look.views.len() == 2 && look.stereo()) {
            return Added::Unusable;
        }
        if self.state.is_none() {
            let Some(state) = self.first_state(&look) else { return Added::Unusable };
            self.state = Some(state);
        }
        let state = self.state.unwrap_or_else(|| unreachable!());
        let sigma = look_sigma(&state, &look);
        // Does the look agree with the grip as it stands (once the grip is known)?
        if self.known() {
            let off = look_rms(&state, &look, sigma);
            if off.is_none_or(|o| o > OUTLIER_SIGMAS) {
                if let Some(before) = self.suspect.take() {
                    // Two in a row: the grip changed (or the hand was given a wrong pose for a while). Start again from them.
                    let kept = (self.unit_known, self.unit_seen, self.used, self.outliers, self.restarts + 1);
                    self.clear();
                    (self.unit_known, self.unit_seen, self.used, self.outliers, self.restarts) = kept;
                    self.add(before);
                    self.add(look);
                    return Added::Restarted;
                }
                self.suspect = Some(look);
                self.outliers += 1;
                return Added::Outlier;
            }
        }
        self.suspect = None;
        self.odd_seen |= look.odd();
        self.unit_seen |= look.stereo();
        self.looks.push_back((look.clone(), 1.0, sigma));
        while self.looks.len() > LOOKS_KEPT {
            self.fold_oldest();
        }
        let steps = if self.used < 6 { 12 } else { STEPS };
        self.solve(steps);
        // The new look alone against the rest (the window's others were checked when they came): set aside, and the grip solved again.
        if self.looks.len() >= 3 {
            if let (Some(state), Some((l, _, s))) = (self.state, self.looks.back()) {
                if look_rms(&state, l, *s).is_none_or(|o| o > OUTLIER_SIGMAS) {
                    if let Some(last) = self.looks.back_mut() {
                        last.1 = 0.0;
                    }
                    self.outliers += 1;
                    self.aside.push(look);
                    #[cfg(test)]
                    let restart_after = self.aside_restart.unwrap_or(ASIDE_RESTART);
                    #[cfg(not(test))]
                    let restart_after = ASIDE_RESTART;
                    if self.aside.len() >= restart_after && !self.known() {
                        // Looks in a row that the grip cannot take: the grip is what is wrong. Start again from them.
                        let again = std::mem::take(&mut self.aside);
                        let kept = (self.unit_known, self.unit_seen, self.used, self.outliers, self.restarts + 1);
                        self.clear();
                        (self.unit_known, self.unit_seen, self.used, self.outliers, self.restarts) = kept;
                        for l in again {
                            self.add(l);
                        }
                        return Added::Restarted;
                    }
                    self.solve(12);
                    return Added::Outlier;
                }
            }
        }
        self.aside.clear();
        self.used += 1;
        Added::Used
    }

    /// The oldest look dropped from the window, its information kept: its normal equations and the folded ones', both taken about the
    /// state now, summed.
    fn fold_oldest(&mut self) {
        let Some((look, w, sigma)) = self.looks.pop_front() else { return };
        let Some(state) = self.state else { return };
        if w <= 0.0 {
            return;
        }
        let mut n = Normal::new();
        add_look(&mut n, &state, &look, sigma, w, false);
        if n.lost > 0 || n.rows == 0 {
            return;
        }
        if let Some((centre, h, g)) = &self.folded {
            let d = apart(&state, centre);
            for i in 0..N {
                n.g[i] += g[i];
                for k in 0..N {
                    n.h[i][k] += h[i][k];
                    n.g[i] += h[i][k] * d[k];
                }
            }
        }
        self.folded = Some((state, n.h, n.g));
    }

    /// A first pose for the grip from one look: every IPPE pose of each eye showing four marks, and what was believed, each refined
    /// on the look's pixels; the best.
    fn first_state(&self, look: &GripLook) -> Option<State> {
        let hand = Pose::of(&look.hand);
        if !(self.unit_known > 0.0) {
            return None;
        }
        let unit = self.unit_known;
        let seeds: Vec<Pose> = look.views.iter().filter(|v| v.seen() >= 4).filter_map(|v| ippe_in_room(v, unit)).flatten()
            .map(|room| hand.inv().then(&room)).chain(self.prior.map(|p| p.0)).collect();
        let lag = self.lag_prior();
        let priors = Priors { belief: None, folded: None, unit: (unit.ln(), if look.stereo() { UNIT_FREE } else { UNIT_FIXED }), lag };
        seeds.into_iter().filter_map(|x| {
            let mut s = State { x, log_unit: unit.ln(), lag: lag.0 };
            let one = [(look.clone(), 1.0, look_sigma(&s, look))];
            let (cost, _) = refine(&mut s, &one, priors, 20)?;
            Some((s, cost))
        }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(s, _)| s)
    }

    fn solve(&mut self, steps: usize) {
        let Some(mut state) = self.state else { return };
        self.looks.make_contiguous();
        let priors = self.priors();
        let looks = self.looks.as_slices().0;
        let Some((_, normal)) = refine(&mut state, looks, priors, steps) else { return };
        // The covariance at the solution, scaled by how well the pixels fit (never below the noise assumed).
        let dof = normal.rows.saturating_sub(6).max(1);
        let scale = (normal.chi / dof as f64).max(1.0);
        self.rms_px = normal.px.0.max(0.0).sqrt() / (normal.px.1.max(1) as f64).sqrt();
        self.cov = inverse(&normal.h.iter().map(|r| r.to_vec()).collect::<Vec<_>>()).map(|c| c.into_iter().map(|r| r.into_iter().map(|v| v * scale).collect()).collect());
        self.state = Some(state);
    }
}

/// A look's marks against the state: their residuals added to `normal` (weighed by `w`); `hypothetical`: the predicted pixels are the
/// found ones (no residual, information only).
fn add_look(normal: &mut Normal, state: &State, look: &GripLook, sigma: f64, w: f64, hypothetical: bool) {
    let unit = state.log_unit.exp();
    let points = mark_points(unit);
    let sw = w.sqrt() / sigma;
    for view in &look.views {
        let cam = Cam::of(view);
        for (m, q) in view.marks.iter().zip(points) {
            let Some(found) = m else { continue };
            let Some((px, jac, _)) = mark_at(state, look, &cam, q) else {
                normal.lost += 1;
                continue;
            };
            let d = [px[0] - f64::from(found[0]), px[1] - f64::from(found[1])];
            normal.px.0 += d[0] * d[0] + d[1] * d[1];
            normal.px.1 += 2;
            let r = if hypothetical { [0.0, 0.0] } else { [d[0] * sw, d[1] * sw] };
            let j = jac.map(|row| row.map(|v| v * sw));
            normal.point(r, &j);
        }
    }
}

fn add_priors(normal: &mut Normal, state: &State, priors: Priors) {
    if let Some((p, m, rad)) = priors.belief {
        let turn = log3(&mm(&mt(&p.r), &state.x.r));
        for k in 0..3 {
            let mut j = [0.0; N];
            j[k] = 1.0 / rad;
            normal.prior(turn[k] / rad, &j);
        }
        let off = sub(state.x.t, p.t);
        for k in 0..3 {
            let mut j = [0.0; N];
            for c in 0..3 {
                j[3 + c] = state.x.r[k][c] / m;
            }
            normal.prior(off[k] / m, &j);
        }
    }
    if let Some((centre, h, g)) = priors.folded {
        let d = apart(state, centre);
        for i in 0..N {
            normal.g[i] += g[i];
            normal.cost += 2.0 * g[i] * d[i];
            for k in 0..N {
                normal.h[i][k] += h[i][k];
                normal.g[i] += h[i][k] * d[k];
                normal.cost += d[i] * h[i][k] * d[k];
            }
        }
    }
    let (unit, lag) = (priors.unit, priors.lag);
    let mut j = [0.0; N];
    j[6] = 1.0 / unit.1;
    normal.prior((state.log_unit - unit.0) / unit.1, &j);
    let mut j = [0.0; N];
    j[7] = 1.0 / lag.1;
    normal.prior((state.lag - lag.0) / lag.1, &j);
}

/// A look's RMS residual against the state, in sigmas; None when none of its marks can be predicted.
fn look_rms(state: &State, look: &GripLook, sigma: f64) -> Option<f64> {
    let (sq, n) = pixel_squares(state, look)?;
    Some((sq / n as f64).sqrt() / sigma)
}

/// The sum of a look's squared pixel residuals (per axis) and how many.
fn pixel_squares(state: &State, look: &GripLook) -> Option<(f64, usize)> {
    let unit = state.log_unit.exp();
    let mut sq = 0.0;
    let mut n = 0;
    for view in &look.views {
        let cam = Cam::of(view);
        for (m, q) in view.marks.iter().zip(mark_points(unit)) {
            let Some(found) = m else { continue };
            let (px, ..) = mark_at(state, look, &cam, q)?;
            sq += (px[0] - f64::from(found[0])).powi(2) + (px[1] - f64::from(found[1])).powi(2);
            n += 2;
        }
    }
    (n > 0).then_some((sq, n))
}

/// Damped Gauss-Newton (Levenberg-Marquardt) on the looks' robust cost (each look with its weight and sigma) and the priors, from
/// `state`: the cost reached and the normal equations there.
fn refine(state: &mut State, looks: &[(GripLook, f64, f64)], priors: Priors, iterations: usize) -> Option<(f64, Normal)> {
    let normal_at = |s: &State| {
        let mut n = Normal::new();
        for (look, w, sigma) in looks {
            if *w > 0.0 {
                add_look(&mut n, s, look, *sigma, *w, false);
            }
        }
        add_priors(&mut n, s, priors);
        n
    };
    let mut current = normal_at(state);
    if current.rows == 0 || current.lost > 0 {
        return None;
    }
    let mut lambda = 1e-3;
    for _ in 0..iterations {
        let mut a: Vec<Vec<f64>> = current.h.iter().map(|r| r.to_vec()).collect();
        for i in 0..N {
            a[i][i] += lambda * a[i][i].max(1e-9);
        }
        let Some(step) = solve(a, current.g.iter().map(|v| -v).collect()) else { break };
        let next = state.moved(&step);
        let trial = normal_at(&next);
        if trial.rows > 0 && trial.lost == 0 && trial.cost < current.cost {
            // Converged: the step is below a micrometre and a microradian, or the cost no longer falls by a part in a hundred thousand.
            let small = step.iter().take(6).all(|v| v.abs() < 1e-6) || current.cost - trial.cost < 1e-5 * current.cost;
            *state = next;
            current = trial;
            lambda = (lambda / 3.0).max(1e-9);
            if small {
                break;
            }
        } else {
            lambda *= 5.0;
            if lambda > 1e8 {
                break;
            }
        }
    }
    Some((current.cost, current))
}

/// A corner's position (in the hand) by the state's 8 parameters.
fn corner_jacobian(state: &State, q: V3) -> [[f64; N]; 3] {
    let r = &state.x.r;
    let qx = [[0.0, -q[2], q[1]], [q[2], 0.0, -q[0]], [-q[1], q[0], 0.0]];
    let mut jac = [[0.0; N]; 3];
    for i in 0..3 {
        for k in 0..3 {
            jac[i][k] = -(0..3).map(|m| r[i][m] * qx[m][k]).sum::<f64>();
            jac[i][3 + k] = r[i][k];
        }
        jac[i][6] = mv(r, q)[i];
    }
    jac
}

/// The panel's corners on the plane (metres).
fn corners_at(state: &State) -> [V3; 4] {
    let unit = state.log_unit.exp();
    let half = [f64::from(PICTURE_UNITS[0]) / 2.0 * unit, f64::from(PICTURE_UNITS[1]) / 2.0 * unit];
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(sx, sy)| [sx * half[0], sy * half[1], 0.0])
}

/// [`Grip::bound_seen_mrad`]: the corners' covariance in the room, split across and along the line of sight from `eye`.
fn bound_seen(state: &State, cov: &[Vec<f64>], hand: &Pose, eye: V3, depth: bool) -> Option<f64> {
    let mut worst = 0.0f64;
    for q in corners_at(state) {
        let jac = corner_jacobian(state, q);
        // In the room: the hand's turn on each row.
        let room: [[f64; N]; 3] = std::array::from_fn(|i| std::array::from_fn(|k| (0..3).map(|m| hand.r[i][m] * jac[m][k]).sum()));
        let mut c = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                c[i][j] = (0..N).map(|a| room[i][a] * (0..N).map(|b| cov[a][b] * room[j][b]).sum::<f64>()).sum();
            }
        }
        let ray = sub(hand.at(state.x.at(q)), eye);
        let d = norm(ray);
        if !(d > 1e-3) {
            return None;
        }
        let u = mul(ray, 1.0 / d);
        let along = dot(u, mv(&c, u));
        let across = c[0][0] + c[1][1] + c[2][2] - along;
        let disparity = if depth { along.max(0.0) * (2.0 * EYES_HALF_M / (d * d)).powi(2) } else { 0.0 };
        let seen = across.max(0.0) / (d * d) + disparity;
        if !seen.is_finite() {
            return None;
        }
        worst = worst.max(seen.sqrt());
    }
    Some(2.0 * worst * 1000.0)
}

/// The 95 % bound of the panel's four corners (metres, the largest), from the state's covariance.
fn bound(state: &State, cov: &[Vec<f64>]) -> Option<f64> {
    let mut worst = 0.0f64;
    for q in corners_at(state) {
        let jac = corner_jacobian(state, q);
        let trace: f64 = jac.iter().map(|row| (0..N).map(|a| row[a] * (0..N).map(|b| cov[a][b] * row[b]).sum::<f64>()).sum::<f64>()).sum();
        if !trace.is_finite() {
            return None;
        }
        worst = worst.max(trace.max(0.0).sqrt());
    }
    Some(2.0 * worst)
}

// ---- one look alone ------------------------------------------------------------------------------------------------------------------

/// One look solved alone (the panel in the room).
#[derive(Clone, Copy, Debug)]
pub struct Solved {
    pub frame: Matrix34,
    pub unit: f32,
    pub rms_px: f32,
    /// The best other pose that fits (a different one, by 2° or 5 mm), and how much worse it fits (its cost over the best's): near 1, the
    /// look alone cannot tell them apart.
    pub rival: Option<(Matrix34, f64)>,
}

/// One look's panel in the room: from `seeds` (what was believed) and both IPPE poses of each eye that shows four marks, each refined by
/// damped Gauss-Newton on the look's pixels (its width free when both eyes see three marks or more and `free_unit`); the best.
pub fn solve_look(views: &[EyeView], seeds: &[Matrix34], unit: f32, free_unit: bool) -> Option<Solved> {
    let look = GripLook::lying(views.to_vec());
    if look.marks() < 3 {
        return None;
    }
    let unit = f64::from(unit);
    let spread = if free_unit && look.stereo() { UNIT_FREE } else { UNIT_FIXED };
    let starts: Vec<Pose> = views.iter().filter(|v| v.seen() >= 4).filter_map(|v| ippe_in_room(v, unit)).flatten().chain(seeds.iter().map(Pose::of)).collect();
    let priors = Priors { belief: None, folded: None, unit: (unit.ln(), spread), lag: (0.0, LAG_PRIOR_S) };
    let mut found: Vec<(State, f64)> = starts.into_iter().filter_map(|x| {
        let mut s = State { x, log_unit: unit.ln(), lag: 0.0 };
        let one = [(look.clone(), 1.0, look_sigma(&s, &look))];
        let (cost, _) = refine(&mut s, &one, priors, 30)?;
        Some((s, cost))
    }).collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (best, cost) = *found.first()?;
    let rival = found.iter().skip(1).find(|(s, _)| s.x.apart_m(&best.x) > 0.005 || s.x.turned_rad(&best.x) > 2f64.to_radians())
        .map(|(s, c)| (s.x.m34(), c / cost.max(1e-12)));
    let (sq, n) = pixel_squares(&best, &look)?;
    Some(Solved { frame: best.x.m34(), unit: best.log_unit.exp() as f32, rms_px: (2.0 * sq / n as f64).sqrt() as f32, rival })
}

// ---- the solve's own thread -------------------------------------------------------------------------------------------------------------

/// What the overlay's turn reads of the grip solved on its own thread ([`GripWorker`]): a copy, taken under a lock held for the copy only.
#[derive(Clone, Copy, Debug, Default)]
pub struct GripSaid {
    /// The holding (hand, generation) the grip is of; None: no grip.
    pub of: Option<(Option<usize>, u32)>,
    pub estimate: Option<(Matrix34, f32)>,
    pub width_seen: bool,
    pub way_up_seen: bool,
    pub bound_m: Option<f64>,
    pub bound_across_mrad: Option<f64>,
    pub bound_seen_mrad: Option<f64>,
    pub known: bool,
    /// A look from where the newest was taken would shrink the bound by less than [`WORTH`]: only checks are worth taking.
    pub settled: bool,
    pub used: u32,
    pub outliers: u32,
    pub restarts: u32,
    pub looks: usize,
    pub rms_px: f64,
    pub lag_s: Option<f32>,
    /// Looks solved so far (the turn sees a new answer by it).
    pub solved: u64,
    /// Looks dropped because the queue was full (the solve fell behind; never waited for).
    pub dropped: u64,
    /// The time a look took on the solve's thread, mean over the last 64 (microseconds, wall clock: an upper bound of its CPU time),
    /// and the most.
    pub us_mean: f32,
    pub us_most: f32,
}

enum Job {
    Look { epoch: u64, of: (Option<usize>, u32), copy: (Matrix34, f32), look: Box<GripLook> },
}

#[derive(Default)]
struct Shared {
    said: std::sync::Mutex<GripSaid>,
    epoch: std::sync::atomic::AtomicU64,
    tx: std::sync::Mutex<Option<std::sync::mpsc::SyncSender<Job>>>,
}

/// The grip's solve on its own thread, below normal priority: the overlay's turn hands it looks without ever waiting (a full queue drops
/// the look) and reads its answer ([`GripSaid`]) without waiting for it.
#[derive(Default)]
pub struct GripWorker {
    shared: std::sync::Arc<Shared>,
}

/// A copy starts with no grip and its own thread: two keepers never share one solve.
impl Clone for GripWorker {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for GripWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GripWorker").field("said", &self.said()).finish()
    }
}

/// Looks waiting for the solve at most: beyond, the newest is dropped (a second's looks at the grab's pace).
const QUEUE: usize = 4;

impl GripWorker {
    pub fn said(&self) -> GripSaid {
        *self.shared.said.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A look for the holding `of`, the copy believed in it before any look. Never waits.
    pub fn look(&self, of: (Option<usize>, u32), copy: (Matrix34, f32), look: GripLook) {
        use std::sync::atomic::Ordering;
        let mut tx = self.shared.tx.lock().unwrap_or_else(|e| e.into_inner());
        if tx.is_none() {
            let (send, receive) = std::sync::mpsc::sync_channel(QUEUE);
            let shared = std::sync::Arc::downgrade(&self.shared);
            if std::thread::Builder::new().name("camera-grip-solve".into()).spawn(move || solve_loop(&shared, &receive)).is_err() {
                return;
            }
            *tx = Some(send);
        }
        let job = Job::Look { epoch: self.shared.epoch.load(Ordering::Relaxed), of, copy, look: Box::new(look) };
        if let Some(Err(std::sync::mpsc::TrySendError::Full(_))) = tx.as_ref().map(|t| t.try_send(job)) {
            self.shared.said.lock().unwrap_or_else(|e| e.into_inner()).dropped += 1;
        }
    }

    /// Forgets the grip at once: looks already queued are dropped by the solve.
    pub fn clear(&self) {
        use std::sync::atomic::Ordering;
        self.shared.epoch.fetch_add(1, Ordering::Relaxed);
        let mut said = self.shared.said.lock().unwrap_or_else(|e| e.into_inner());
        *said = GripSaid { solved: said.solved, dropped: said.dropped, us_mean: said.us_mean, us_most: said.us_most, ..GripSaid::default() };
    }
}

/// The solve's thread: one grip, its holding and the clear it belongs to; ends when the worker is dropped.
fn solve_loop(shared: &std::sync::Weak<Shared>, jobs: &std::sync::mpsc::Receiver<Job>) {
    use std::sync::atomic::Ordering;
    below_normal_priority();
    let mut grip = Grip::default();
    let mut of: Option<(u64, (Option<usize>, u32))> = None;
    let mut times: VecDeque<f32> = VecDeque::new();
    while let Ok(Job::Look { epoch, of: holding, copy, look }) = jobs.recv() {
        let Some(shared) = shared.upgrade() else { return };
        if epoch != shared.epoch.load(Ordering::Relaxed) {
            continue;
        }
        let began = std::time::Instant::now();
        if of != Some((epoch, holding)) {
            grip.clear();
            of = Some((epoch, holding));
        }
        grip.believe(&copy.0, copy.1);
        let eyes: Vec<(Matrix34, Mirror, [f32; 2])> = look.views.iter().map(|v| (v.eye, v.mirror, v.size)).collect();
        let (hand, spin, velocity, timing) = (look.hand, look.spin, look.velocity, look.timing_s);
        grip.add(*look);
        let known = grip.known();
        let settled = known && grip.gain(&eyes, &hand, spin, velocity, timing) < WORTH;
        let spent = began.elapsed().as_secs_f32() * 1e6;
        times.push_back(spent);
        while times.len() > 64 {
            times.pop_front();
        }
        let mut said = shared.said.lock().unwrap_or_else(|e| e.into_inner());
        if epoch != shared.epoch.load(Ordering::Relaxed) {
            continue;
        }
        *said = GripSaid {
            of: grip.is_started().then_some(holding),
            estimate: grip.estimate(),
            width_seen: grip.width_seen(),
            way_up_seen: grip.way_up_seen(),
            bound_m: grip.bound_m(),
            bound_across_mrad: grip.bound_across_mrad(),
            bound_seen_mrad: grip.bound_seen_mrad(),
            known,
            settled,
            used: grip.used,
            outliers: grip.outliers,
            restarts: grip.restarts,
            looks: grip.looks(),
            rms_px: grip.rms_px,
            lag_s: grip.lag_s(),
            solved: said.solved + 1,
            dropped: said.dropped,
            us_mean: times.iter().sum::<f32>() / times.len() as f32,
            us_most: times.iter().copied().fold(0.0, f32::max),
        };
    }
}

fn below_normal_priority() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: the calling thread's pseudo-handle.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

#[cfg(test)]
#[path = "camera_solve_tests.rs"]
mod tests;
