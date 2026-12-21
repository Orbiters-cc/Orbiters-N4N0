//! Tests of the grip solve (batch 1227, stream C). Every figure here is SIMULATED: synthetic pictures of the marks, drawn from the
//! seven calibration motions' poses (`calcheck::motions`), with pixel noise and dating error. None is film-true.

use super::*;
use crate::calcheck::motions::{self, Motion};
use crate::overlay::orbit::camera_reckon::{then, undone};
use crate::overlay::orbit::camera_reposition as rp;

/// A deterministic noise source (no dependency): an LCG and Box-Muller.
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        (-2.0 * self.uniform().ln()).sqrt() * (2.0 * std::f64::consts::PI * self.uniform()).cos()
    }
}

/// The owner's headset's eye, at half its mirror's size: up 0.900, down 1.376 tangents.
fn mirror() -> Mirror {
    Mirror::whole_eye([-1.25, 0.965, 0.9, -1.376])
}
const SIZE: [f32; 2] = [1620.0, 1665.0];
const IPD_HALF: f32 = 0.032;
/// VRChat's panel at its usual size (about 287 mm wide).
const UNIT: f32 = 0.287 / 410.0;

fn shift(x: f32) -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }
}

fn eyes_of(head: &Matrix34) -> [Matrix34; 2] {
    [then(head, &shift(-IPD_HALF)), then(head, &shift(IPD_HALF))]
}

/// The marks of the panel at `panel` (room) on the eye `eye`, with pixel noise `sigma`: none behind the panel's face, off the picture,
/// or seen within 8° of edge-on.
fn marks_on(eye: &Matrix34, panel: &Matrix34, unit: f32, sigma: f64, noise: &mut Noise) -> [Option<[f32; 2]>; MARKS] {
    let normal = [panel.m[0][2], panel.m[1][2], panel.m[2][2]];
    let to_eye = [eye.m[0][3] - panel.m[0][3], eye.m[1][3] - panel.m[1][3], eye.m[2][3] - panel.m[2][3]];
    let d = (to_eye[0].powi(2) + to_eye[1].powi(2) + to_eye[2].powi(2)).sqrt();
    let facing = (normal[0] * to_eye[0] + normal[1] * to_eye[1] + normal[2] * to_eye[2]) / d;
    if facing < 8f32.to_radians().sin() {
        return [None; MARKS];
    }
    mark_units().map(|at| {
        let p = rp::on_panel(panel, unit, at);
        let q = rp::project(eye, &mirror(), SIZE, p)?;
        let q = [q[0] + (sigma * noise.gauss()) as f32, q[1] + (sigma * noise.gauss()) as f32];
        (q[0] >= 0.0 && q[1] >= 0.0 && q[0] < SIZE[0] && q[1] < SIZE[1]).then_some(q)
    })
}

fn views_of(head: &Matrix34, panel: &Matrix34, unit: f32, sigma: f64, noise: &mut Noise) -> Vec<EyeView> {
    eyes_of(head).iter().map(|eye| EyeView { eye: *eye, mirror: mirror(), size: SIZE, marks: marks_on(eye, panel, unit, sigma, noise) }).collect()
}

/// The largest angle (mrad) at `eye_at` between where `a` and `b` put the panel's corners.
fn seen_mrad(a: &Matrix34, b: &Matrix34, unit_a: f32, unit_b: f32, eye_at: [f32; 3]) -> f64 {
    let half = [PICTURE_UNITS[0] / 2.0, PICTURE_UNITS[1] / 2.0];
    let mut worst = 0.0f64;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let at = [sx * half[0], sy * half[1]];
        let (p, q) = (rp::on_panel(a, unit_a, at), rp::on_panel(b, unit_b, at));
        let u: V3 = std::array::from_fn(|i| f64::from(p[i] - eye_at[i]));
        let v: V3 = std::array::from_fn(|i| f64::from(q[i] - eye_at[i]));
        let c = (dot(u, v) / (norm(u) * norm(v))).clamp(-1.0, 1.0);
        worst = worst.max(c.acos() * 1000.0);
    }
    worst
}

fn at_of(m: &Matrix34) -> [f32; 3] {
    [m.m[0][3], m.m[1][3], m.m[2][3]]
}

/// A turn of `deg` about `axis` and a shift, as a pose.
fn offset(axis: V3, deg: f64, by: V3) -> Matrix34 {
    Pose { r: exp3(mul(axis, deg.to_radians() / norm(axis))), t: by }.m34()
}

fn p95(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 * 0.95).ceil() as usize).clamp(1, v.len()) - 1]
}

fn p50(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[test]
fn ippe_gives_the_pose_and_its_mirror() {
    let mut noise = Noise(7);
    let plane: Vec<[f64; 2]> = mark_points(0.0007).iter().map(|p| [p[0], p[1]]).collect();
    for k in 0..200 {
        let w = [noise.gauss(), noise.gauss(), noise.gauss()];
        let truth = Pose { r: exp3(mul(w, 1.1 / norm(w).max(1e-9) * noise.uniform())), t: [0.2 * noise.gauss(), 0.2 * noise.gauss(), 0.4 + noise.uniform()] };
        // Seen from its front (the plane's normal towards the camera).
        if mv(&truth.r, [0.0, 0.0, 1.0])[2] > -0.2 {
            continue;
        }
        let image: Vec<[f64; 2]> = plane.iter().map(|p| {
            let s = truth.at([p[0], p[1], 0.0]);
            [s[0] / s[2], s[1] / s[2]]
        }).collect();
        let both = ippe(&plane, &image).unwrap_or_else(|| panic!("IPPE gave nothing for pose {k}"));
        let best = both.iter().map(|p| p.apart_m(&truth) + p.turned_rad(&truth)).fold(f64::INFINITY, f64::min);
        assert!(best < 1e-6, "pose {k}: IPPE {best:e} off the truth");
    }
}

/// The old one-look solve (`measure_known`, every gate of it), at a known width and way up, from a believed pose.
fn old_look(views: &[EyeView], believed: &Matrix34) -> Option<Matrix34> {
    let shot = |v: &EyeView| rp::EyeShot { size: v.size, mirror: v.mirror, eye: v.eye, markers: [None; 4], panel: None, marks: v.marks, frame: Some(1) };
    let (left, right) = (shot(&views[0]), views.get(1).map(shot));
    let known = rp::Known { width: true, way_up: true };
    rp::measure_known(&left, right.as_ref(), None, [shift(-IPD_HALF), shift(IPD_HALF)], rp::width_m(UNIT), Some((*believed, UNIT)), known).ok().map(|m| m.frame)
}

/// SIMULATED. One look at the panel turned 0 to 75° from facing the eyes, half a metre away, 0.35 px noise, believed 17 mm and 5° off.
#[test]
fn a_look_alone_is_right_from_the_side() {
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    let mut noise = Noise(11);
    eprintln!("viewing angle sweep (SIMULATED), mrad at the eye p50/p95 over 40 looks, old refused share; mono = left eye alone at the width known");
    eprintln!("deg | old stereo | new stereo | old mono | new mono");
    for deg in (0..=75).step_by(15) {
        let mut rows = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let mut refused = [0u32; 2];
        let mut seeable = 0usize;
        for k in 0..40 {
            let axis = if k % 2 == 0 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
            let truth = then(&Matrix34 { m: [[1.0, 0.0, 0.0, 0.05], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] }, &offset(axis, deg as f64 * if k % 4 < 2 { 1.0 } else { -1.0 }, [0.0; 3]));
            let believed = then(&truth, &offset([0.3, 1.0, 0.2], 5.0, [0.012, -0.010, 0.006]));
            let views = views_of(&head, &truth, UNIT, CENTRE_PX, &mut noise);
            let eye_at = at_of(&head);
            if views.iter().map(EyeView::seen).sum::<usize>() >= 3 {
                seeable += 1;
            }
            for (i, set) in [&views[..], &views[..1]].into_iter().enumerate() {
                match old_look(set, &believed) {
                    Some(f) => rows[2 * i].push(seen_mrad(&f, &truth, UNIT, UNIT, eye_at)),
                    None => refused[i] += 1,
                }
                if let Some(s) = solve_look(set, &[believed], UNIT, i == 0) {
                    rows[2 * i + 1].push(seen_mrad(&s.frame, &truth, s.unit, UNIT, eye_at));
                }
            }
        }
        eprintln!("{deg:3} | {:.2}/{:.2} ({:.0}% refused) | {:.2}/{:.2} | {:.2}/{:.2} ({:.0}% refused) | {:.2}/{:.2}",
            p50(rows[0].clone()), p95(rows[0].clone()), f64::from(refused[0]) * 2.5, p50(rows[1].clone()), p95(rows[1].clone()),
            p50(rows[2].clone()), p95(rows[2].clone()), f64::from(refused[1]) * 2.5, p50(rows[3].clone()), p95(rows[3].clone()));
        assert_eq!(rows[1].len(), seeable, "the new solve answers every stereo look with three marks seen at {deg}°");
        assert!(p95(rows[1].clone()) < 2.0, "stereo at {deg}°: {:.2} mrad", p95(rows[1].clone()));
        assert!(p95(rows[3].clone()) < 4.0, "mono at {deg}°: {:.2} mrad", p95(rows[3].clone()));
        if !rows[0].is_empty() {
            assert!(p95(rows[1].clone()) <= p95(rows[0].clone()) + 0.3, "new no worse than old in stereo at {deg}°");
        }
    }
}

/// One simulated run of a motion: looks every `every_s`, VRChat's hand known to the solver within `date_sigma_s`, the panel drawn at the
/// hand `drawn_late_s` before the moment the solver is told. Old: one-look solves, the stillness gates and three agreeing; new: the grip.
struct Run {
    /// Grip error (mrad at the eye) after 1, 3, 10 looks used and at the end; NaN: none yet.
    after: [f64; 4],
    used: f64,
    placement: Vec<f64>,
    step: f64,
    looks: usize,
    /// Mean time the solve took a look (this build: tests are unoptimized, so an upper bound).
    us_per_look: f64,
    /// The error shown (glides included) at the first frame, after 100 ms, 300 ms and 1 s.
    at_times: [f64; 4],
    /// The first correction: looks taken and milliseconds from the start.
    first_put: Option<(usize, f32)>,
    /// Mean time of one `Grip::gain` (the pacing's question, asked at most every 100 ms once known), microseconds.
    us_gain: f64,
}

/// The poses at a moment: head, right hand, the hand's spin and velocity (room).
#[derive(Clone, Copy)]
struct Moment {
    head: Matrix34,
    hand: Matrix34,
    w: [f32; 3],
    v: [f32; 3],
}

fn run(motion: Motion, fast: bool, new: bool, every_s: f32, date_sigma_s: f64, drawn_late_s: f32, seed: u64) -> Run {
    let at = |t: f32| {
        let m = motions::at(motion, fast, t);
        Moment { head: m.head.matrix(), hand: m.hands[1].matrix(), w: m.hands[1].w, v: m.hands[1].v }
    };
    let first = motions::at(motion, fast, 0.0);
    let grip = then(&undone(&first.hands[1].matrix()), &first.panel.matrix());
    run_on(&at, &[(0.0, 8.0)], grip, new, every_s, date_sigma_s, drawn_late_s, seed)
}

/// The grip run over the poses `at` gives, a look every `every_s` within `spans` (seconds), the panel held at `grip`.
#[allow(clippy::too_many_arguments)]
fn run_on(at: &dyn Fn(f32) -> Moment, spans: &[(f32, f32)], grip: Matrix34, new: bool, every_s: f32, date_sigma_s: f64, drawn_late_s: f32, seed: u64) -> Run {
    run_from(at, spans, grip, new, every_s, date_sigma_s, drawn_late_s, seed, &FIRST_OFF, &mut Grip::default())
}

/// The grip believed at a session's first grab: 17 mm and 5° off (nightly.48's openings without a kept fit).
const FIRST_OFF: (V3, f64, V3) = ([0.3, 1.0, 0.2], 5.0, [0.012, -0.010, 0.006]);
/// A later session: the grip kept from an earlier one, 0.2 mm and 0.02° off (stream B's kept fit at opening).
const KEPT_OFF: (V3, f64, V3) = ([0.3, 1.0, 0.2], 0.02, [0.0002, 0.0, 0.0]);

/// [`run_on`] from a believed grip `off` the truth, the solve `solver` as an earlier grip left it (its drawing lag learnt).
#[allow(clippy::too_many_arguments)]
fn run_from(at: &dyn Fn(f32) -> Moment, spans: &[(f32, f32)], grip: Matrix34, new: bool, every_s: f32, date_sigma_s: f64, drawn_late_s: f32, seed: u64, off: &(V3, f64, V3), solver: &mut Grip) -> Run {
    let mut noise = Noise(seed);
    let lying = false;
    let believed = then(&grip, &offset(off.0, off.1, off.2));
    solver.clear();
    solver.believe(&believed, UNIT);
    // What is shown: glided from where it was onto each put, as the app does (`rp::correction_glide`).
    let mut glide: Option<(f32, Matrix34, f32)> = None;
    let mut at_times = [f64::NAN; 4];
    let mut first_put = None;
    let start = spans[0].0;
    let mut estimate = (believed, UNIT);
    let mut old: Vec<(f32, Matrix34)> = Vec::new();
    let (mut used, mut looks) = (0usize, 0usize);
    let mut after = [f64::NAN; 4];
    let mut placement = Vec::new();
    let mut step = 0.0f64;
    let mut spent = 0.0f64;
    let mut gains = (0.0f64, 0usize);
    let mut t = spans[0].0;
    let end = spans[spans.len() - 1].1;
    while t < end {
        if !spans.iter().any(|(a, b)| (*a..*b).contains(&t)) {
            t += every_s;
            continue;
        }
        let m = at(t);
        let drawn = at(t - drawn_late_s);
        let hand_drawn = drawn.hand;
        let panel = then(&hand_drawn, &grip);
        let head = m.head;
        let views = views_of(&head, &panel, UNIT, CENTRE_PX, &mut noise);
        looks += 1;
        let before = estimate;
        if new {
            let dated = (date_sigma_s * noise.gauss()) as f32;
            let told = at(t + dated);
            let look = GripLook { views, hand: if lying { Pose::IDENTITY.m34() } else { told.hand }, spin: told.w, velocity: told.v, timing_s: (date_sigma_s as f32).max(0.002) };
            if solver.known() {
                let eyes: Vec<(Matrix34, Mirror, [f32; 2])> = eyes_of(&head).iter().map(|e| (*e, mirror(), SIZE)).collect();
                let took = std::time::Instant::now();
                std::hint::black_box(solver.gain(&eyes, &told.hand, [0.0; 3], [0.0; 3], 0.004));
                gains.0 += took.elapsed().as_secs_f64();
                gains.1 += 1;
            }
            let took = std::time::Instant::now();
            let added = solver.add(look);
            spent += took.elapsed().as_secs_f64();
            if added == Added::Used {
                used += 1;
            }
            // As the app puts it (`Keeper::grip_put`, `rp::grip_puts`).
            if let (true, Some(b), Some(e)) = (solver.way_up_seen(), solver.bound_across_mrad(), solver.estimate()) {
                let moved = seen_mrad(&then(&m.hand, &estimate.0), &then(&m.hand, &e.0), estimate.1, e.1, at_of(&head));
                if rp::grip_puts(solver.used, b, moved as f32) {
                    estimate = e;
                }
            }
        } else if views.iter().any(|v| v.seen() >= 3) {
            // The hand at the moment the picture is dated (generously exact), the stillness gates over the drawing window.
            let hand = m.hand;
            let believed_room = then(&hand, &estimate.0);
            if let Some(room) = old_look(&views, &believed_room) {
                let still = (0..15).all(|k| {
                    let s = t - 0.130 + 0.01 * k as f32;
                    let a = at(s);
                    let mid = at(t - 0.088);
                    let (pa, pm) = (then(&a.hand, &grip), then(&mid.hand, &grip));
                    let (ha, hm) = (a.head, mid.head);
                    rp::apart_m(&pa, &pm) <= rp::AGREE_M && rp::turned_deg(&pa, &pm) <= rp::AGREE_DEG
                        && rp::apart_m(&ha, &hm) <= 0.010 && rp::turned_deg(&ha, &hm) <= 1.2
                });
                if still {
                    used += 1;
                    old.push((t, then(&undone(&hand), &room)));
                    old.retain(|(s, _)| t - s <= 1.5);
                    if old.len() >= rp::KEEP_AGREEING {
                        let last = &old[old.len() - rp::KEEP_AGREEING..];
                        let agree = last.iter().all(|(_, a)| last.iter().all(|(_, b)| rp::apart_m(a, b) <= rp::AGREE_M && rp::turned_deg(a, b) <= rp::AGREE_DEG));
                        if agree {
                            let mut mean = last[last.len() - 1].1;
                            for i in 0..3 {
                                mean.m[i][3] = last.iter().map(|(_, g)| g.m[i][3]).sum::<f32>() / last.len() as f32;
                            }
                            estimate = (mean, UNIT);
                        }
                    }
                }
            }
        }
        let hand_now = m.hand;
        if estimate.0 != before.0 {
            // Glided from what was shown onto the new put.
            let shown_before = glide.map_or(before.0, |(t0, rel, over)| rp::eased(&before.0, &rel, 1.0 - (t - t0) / over));
            let eye_m = f32::hypot(f32::hypot(head.m[0][3] - then(&hand_now, &estimate.0).m[0][3], head.m[1][3] - then(&hand_now, &estimate.0).m[1][3]), head.m[2][3] - then(&hand_now, &estimate.0).m[2][3]);
            let mrad = rp::seen_mrad(&then(&hand_now, &shown_before), &then(&hand_now, &estimate.0), eye_m);
            glide = rp::correction_glide(mrad).map(|over| (t, then(&undone(&estimate.0), &shown_before), over.as_secs_f32()));
            first_put.get_or_insert((looks, (t - start) * 1000.0));
        }
        let shown_grip = match glide {
            Some((t0, rel, over)) if t - t0 < over => rp::eased(&estimate.0, &rel, 1.0 - (t - t0) / over),
            _ => estimate.0,
        };
        let shown = then(&hand_now, &shown_grip);
        let truth = then(&hand_now, &grip);
        let err = seen_mrad(&shown, &truth, estimate.1, UNIT, at_of(&head));
        for (k, after_s) in [0.0f32, 0.1, 0.3, 1.0].into_iter().enumerate() {
            if at_times[k].is_nan() && t - start >= after_s - 1e-4 {
                at_times[k] = if k == 0 { seen_mrad(&then(&hand_now, &believed), &truth, UNIT, UNIT, at_of(&head)) } else { err };
            }
        }
        if used > 3 {
            step = step.max(seen_mrad(&then(&hand_now, &before.0), &shown, before.1, estimate.1, at_of(&head)));
        }
        placement.push(err);
        for (i, n) in [1usize, 3, 10].into_iter().enumerate() {
            if used >= n && after[i].is_nan() {
                after[i] = err;
            }
        }
        t += every_s;
    }
    after[3] = *placement.last().unwrap_or(&f64::NAN);
    Run { after, used: used as f64 / looks.max(1) as f64, placement, step, looks, us_per_look: spent * 1e6 / looks.max(1) as f64, at_times, first_put, us_gain: gains.0 * 1e6 / gains.1.max(1) as f64 }
}

const PLAYED: [Motion; 6] = [Motion::WristRoll, Motion::WristFlicks, Motion::HeadOrbit, Motion::Both, Motion::StickTurn, Motion::Sideways];

/// SIMULATED. The seven motions (snap turn as the stick turn: neither moves the hand), slow and fast, a look every 40 ms, the hand dated
/// within 3 ms. Per motion old vs new: grip error after 1, 3, 10 looks used and at the end, share of looks used, p50/p95 placement, the
/// largest correction step.
#[test]
fn the_grip_holds_while_turning() {
    eprintln!("motion | old: after 1/3/10/end mrad, used %, p50/p95, step | new: the same (SIMULATED)");
    for motion in PLAYED {
        for fast in [false, true] {
            let o = run(motion, fast, false, 0.04, 0.003, 0.0, 3);
            let n = run(motion, fast, true, 0.04, 0.003, 0.0, 3);
            eprintln!("{:>12} {} | {:.2}/{:.2}/{:.2}/{:.2}, {:.0}%, {:.2}/{:.2}, {:.1} | {:.2}/{:.2}/{:.2}/{:.2}, {:.0}%, {:.2}/{:.2}, {:.1} | {:.0} us a look, gain {:.0} us ({})",
                motion.name(), if fast { "fast" } else { "slow" },
                o.after[0], o.after[1], o.after[2], o.after[3], o.used * 100.0, p50(o.placement.clone()), p95(o.placement.clone()), o.step,
                n.after[0], n.after[1], n.after[2], n.after[3], n.used * 100.0, p50(n.placement.clone()), p95(n.placement.clone()), n.step, n.us_per_look, n.us_gain, if cfg!(debug_assertions) { "debug" } else { "release" });
            assert!(n.used > 0.8, "{} fast {fast}: the new solve used {:.0}% of the looks", motion.name(), n.used * 100.0);
            // A fast slide dates each look within 3 ms at about a metre a second: millimetres a look, averaged over the window.
            assert!(n.after[3] < 2.0, "{} fast {fast}: the grip ends {:.2} mrad off", motion.name(), n.after[3]);
            let tail = &n.placement[n.placement.len() / 2..];
            assert!(p95(tail.to_vec()) < 2.5, "{} fast {fast}: second half p95 {:.2} mrad", motion.name(), p95(tail.to_vec()));
            assert!(o.used > 0.5 || p95(n.placement.clone()) < p95(o.placement.clone()), "{} fast {fast}: no better than the old", motion.name());
            // The first grip of a session learns how late VRChat draws while the hand moves; moving fast, its bound reaches the put
            // later (a rough put first), so ten looks may still be a few mrad off.
            assert!(n.after[2] < if fast { 8.0 } else { 3.0 }, "{} fast {fast}: after ten looks {:.2} mrad", motion.name(), n.after[2]);
            assert!(n.looks > 150);
        }
    }
}

/// SIMULATED. VRChat draws the panel at a hand 15 ms older than the frame clock says: the grip learns the offset while the wrist turns
/// and stays on.
#[test]
fn a_drawing_late_by_a_constant_is_learnt() {
    for motion in [Motion::WristRoll, Motion::WristFlicks] {
        let n = run(motion, true, true, 0.04, 0.002, 0.015, 5);
        let tail = &n.placement[n.placement.len() / 2..];
        eprintln!("{} fast, drawn 15 ms late: end {:.2} mrad, second half p95 {:.2} (SIMULATED)", motion.name(), n.after[3], p95(tail.to_vec()));
        assert!(p95(tail.to_vec()) < 2.5, "{}: {:.2}", motion.name(), p95(tail.to_vec()));
    }
}

#[test]
fn a_wrong_look_is_held_down_and_a_new_grip_starts_over() {
    let mut noise = Noise(9);
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    let hand = |deg: f64| then(&Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.35], [0.0, 0.0, 1.0, -0.42]] }, &offset([0.2, 1.0, 0.1], deg, [0.0; 3]));
    let grip = offset([0.0, 0.0, 1.0], 3.0, [0.0, 0.05, -0.12]);
    let mut solver = Grip::default();
    solver.believe(&then(&grip, &offset([1.0, 0.0, 0.0], 4.0, [0.01, 0.0, 0.0])), UNIT);
    for k in 0..12 {
        let h = hand(-30.0 + 5.0 * k as f64);
        let mut views = views_of(&head, &then(&h, &grip), UNIT, CENTRE_PX, &mut noise);
        if k == 8 {
            // A misread mark: 9 px off on the left eye.
            if let Some(m) = views[0].marks[1].as_mut() {
                m[0] += 9.0;
            }
        }
        let added = solver.add(GripLook { views, hand: h, spin: [0.0; 3], velocity: [0.0; 3], timing_s: 0.002 });
        if k == 8 {
            assert_eq!(added, Added::Outlier, "the misread look");
        }
    }
    let (x, _) = solver.estimate().expect("a grip");
    assert!(solver.known(), "known after 11 good looks, bound {:?}", solver.bound_m());
    assert!(seen_mrad(&then(&hand(0.0), &x), &then(&hand(0.0), &grip), UNIT, UNIT, [0.0, 1.6, 0.0]) < 0.8);
    // The person lets go and takes it again elsewhere, VRChat still saying it is held (no release seen): two looks in a row disagree.
    let regrip = offset([0.0, 1.0, 0.0], 25.0, [0.03, 0.02, -0.10]);
    let mut restarted = false;
    for k in 0..8 {
        let h = hand(-10.0 + 4.0 * k as f64);
        let views = views_of(&head, &then(&h, &regrip), UNIT, CENTRE_PX, &mut noise);
        restarted |= solver.add(GripLook { views, hand: h, spin: [0.0; 3], velocity: [0.0; 3], timing_s: 0.002 }) == Added::Restarted;
    }
    assert!(restarted);
    let (x, _) = solver.estimate().expect("a grip");
    assert!(seen_mrad(&then(&hand(0.0), &x), &then(&hand(0.0), &regrip), UNIT, UNIT, [0.0, 1.6, 0.0]) < 1.0);
}

/// 2026-12-21 sandbox film, fast run: the grip was learnt in fast motion and never known; the sharp still looks after it were set
/// aside (132 aside, 97 used), the tools about 6 mrad off the panel for the rest of the run. Here the fast looks are drawn with a
/// grip 2 degrees and 8 mm off (a slip in the hand, or VRChat's late drawing taken as a grip), at several datings and spins; the
/// still looks show the true grip. Three set aside in a row now start the grip over. The solve as it was is the control.
fn fast_then_still(aside_restart: Option<usize>, seed: u64, spin: f64, timing_s: f32) -> (bool, usize, usize, f64) {
    let mut noise = Noise(seed);
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    let hand = |deg: f64| then(&Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.35], [0.0, 0.0, 1.0, -0.42]] }, &offset([0.2, 1.0, 0.1], deg, [0.0; 3]));
    let grip = offset([0.0, 0.0, 1.0], 3.0, [0.0, 0.05, -0.12]);
    let skewed = then(&grip, &offset([1.0, 0.3, 0.0], 2.0, [0.008, 0.0, 0.0]));
    let mut solver = Grip { aside_restart, ..Grip::default() };
    solver.believe(&grip, UNIT);
    let w = [0.2f64, 1.0, 0.1];
    let wn = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    let spin_v = w.map(|x| (x / wn * spin) as f32);
    for k in 0..24 {
        let h = hand(-40.0 + 3.5 * k as f64);
        let views = views_of(&head, &then(&h, &skewed), UNIT, CENTRE_PX, &mut noise);
        solver.add(GripLook { views, hand: h, spin: spin_v, velocity: [0.0; 3], timing_s });
    }
    let (mut used, mut aside, mut restarted) = (0, 0, false);
    for k in 0..16 {
        let h = hand(-10.0 + 1.5 * k as f64);
        let views = views_of(&head, &then(&h, &grip), UNIT, CENTRE_PX, &mut noise);
        match solver.add(GripLook { views, hand: h, spin: [0.0; 3], velocity: [0.0; 3], timing_s: 0.002 }) {
            Added::Used => used += 1,
            Added::Outlier => aside += 1,
            Added::Restarted => restarted = true,
            Added::Unusable => {}
        }
    }
    let (x, _) = solver.estimate().expect("a grip");
    (restarted, used, aside, seen_mrad(&then(&hand(0.0), &x), &then(&hand(0.0), &grip), UNIT, UNIT, [0.0, 1.6, 0.0]))
}

#[test]
fn still_looks_set_aside_in_a_row_start_a_wrong_grip_over() {
    let mut stuck = 0;
    for (spin, timing_s) in [(0.0, 0.002f32), (2.0, 0.006), (4.0, 0.012), (4.0, 0.03)] {
        for seed in [21, 22] {
            let old = fast_then_still(Some(usize::MAX), seed, spin, timing_s);
            let new = fast_then_still(None, seed, spin, timing_s);
            eprintln!("spin {spin} timing {timing_s} seed {seed}: as it was: restarted {} used {} aside {} off {:.2} mrad | now: restarted {} used {} aside {} off {:.2} mrad", old.0, old.1, old.2, old.3, new.0, new.1, new.2, new.3);
            if old.2 >= 8 {
                stuck += 1;
                assert!(new.3 < 1.5, "spin {spin} timing {timing_s} seed {seed}: started over onto the panel: {:.2} mrad", new.3);
            }
            assert!(new.3 <= old.3 + 0.1, "never worse than without the restart");
        }
    }
    assert!(stuck > 0, "the stuck grip is reproduced at least once");
}

#[test]
fn a_look_from_where_it_was_seen_adds_little_once_known() {
    let mut noise = Noise(13);
    let head_at = |yaw: f64| then(&Matrix34 { m: [[1.0, 0.0, 0.0, 0.12], [0.0, 1.0, 0.0, 1.35], [0.0, 0.0, 1.0, -0.54]] }, &then(&offset([0.0, 1.0, 0.0], yaw, [0.0; 3]), &Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.25], [0.0, 0.0, 1.0, 0.5]] }));
    let panel = Matrix34 { m: [[1.0, 0.0, 0.0, 0.12], [0.0, 1.0, 0.0, 1.35], [0.0, 0.0, 1.0, -0.54]] };
    let mut solver = Grip::default();
    solver.believe(&then(&panel, &offset([0.0, 1.0, 0.0], 3.0, [0.01, 0.0, 0.0])), UNIT);
    let eyes = |head: &Matrix34| eyes_of(head).map(|e| (e, mirror(), SIZE)).to_vec();
    assert_eq!(solver.gain(&eyes(&head_at(0.0)), &Pose::IDENTITY.m34(), [0.0; 3], [0.0; 3], 0.0), 1.0, "nothing known yet");
    for _ in 0..6 {
        solver.add(GripLook::lying(views_of(&head_at(0.0), &panel, UNIT, CENTRE_PX, &mut noise)));
    }
    let same = solver.gain(&eyes(&head_at(0.0)), &Pose::IDENTITY.m34(), [0.0; 3], [0.0; 3], 0.0);
    let side = solver.gain(&eyes(&head_at(40.0)), &Pose::IDENTITY.m34(), [0.0; 3], [0.0; 3], 0.0);
    eprintln!("gain after six looks face on: again face on {same:.3}, from 40° {side:.3}; bound {:.2} mm", solver.bound_m().unwrap_or(f64::NAN) * 1000.0);
    assert!(same < WORTH, "{same}");
    assert!(side > same);
}

/// A recorded pose: position and quaternion (w, x, y, z) as a room matrix.
fn pose_of(v: &[f32]) -> Matrix34 {
    let (w, x, y, z) = (v[3], v[4], v[5], v[6]);
    Matrix34 { m: [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y), v[0]],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x), v[1]],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y), v[2]],
    ] }
}

/// Between two recorded poses (shift linear, turn along the shortest arc).
fn between(a: &Matrix34, b: &Matrix34, f: f64) -> Matrix34 {
    let (pa, pb) = (Pose::of(a), Pose::of(b));
    let turn = log3(&mm(&mt(&pa.r), &pb.r));
    Pose { r: mm(&pa.r, &exp3(mul(turn, f))), t: std::array::from_fn(|i| pa.t[i] + (pb.t[i] - pa.t[i]) * f) }.m34()
}

/// RECORDED POSES, SIMULATED MARKS. The head and right hand of the sandbox turn 1219-0644 (carry "frame", per overlay frame at the
/// recorded frame times, as `camera-solve/extract_poses.py` writes them; path in ORBITERS_SOLVE_POSES), the marks drawn from them with
/// the same noise as above. Stick and snap turns are left out: they turn VRChat's world, not the poses recorded.
#[test]
#[ignore = "needs the recorded poses (ORBITERS_SOLVE_POSES)"]
fn the_grip_on_recorded_turns() {
    let path = std::env::var("ORBITERS_SOLVE_POSES").expect("ORBITERS_SOLVE_POSES");
    let text = std::fs::read_to_string(path).expect("the poses");
    let first = motions::at(Motion::WristRoll, false, 0.0);
    let grip = then(&undone(&first.hands[1].matrix()), &first.panel.matrix());
    let mut lines = text.lines().peekable();
    eprintln!("RECORDED POSES, SIMULATED MARKS. motion | old: after 1/3/10/end mrad, used %, p50/p95, step | new: the same | looks with 3 marks");
    while let Some(head) = lines.next() {
        let mut words = head.split_whitespace();
        assert_eq!(words.next(), Some("seg"));
        let name = words.next().unwrap_or("").to_string();
        let n: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        let frames: Vec<(f32, Matrix34, Matrix34)> = (0..n).filter_map(|_| lines.next()).map(|l| {
            let v: Vec<f32> = l.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            (v[0], pose_of(&v[1..8]), pose_of(&v[8..15]))
        }).collect();
        if name.starts_with("stick-turn") || name.starts_with("snap-turn") || frames.len() < 10 {
            continue;
        }
        let place = |t: f32| -> (Matrix34, Matrix34) {
            let k = frames.partition_point(|f| f.0 <= t).clamp(1, frames.len() - 1);
            let (a, b) = (&frames[k - 1], &frames[k]);
            let f = f64::from(((t - a.0) / (b.0 - a.0).max(1e-4)).clamp(0.0, 1.0));
            (between(&a.1, &b.1, f), between(&a.2, &b.2, f))
        };
        let at = |t: f32| {
            let (head, hand) = place(t);
            let (w, v) = motion_between(&place(t - 0.01).1, &place(t + 0.01).1, 0.02);
            Moment { head, hand, w, v }
        };
        let span = [(frames[0].0 + 0.15, frames[frames.len() - 1].0 - 0.05)];
        let seeable = {
            let mut noise = Noise(1);
            let (mut k, mut all) = (0, 0);
            let mut t = span[0].0;
            while t < span[0].1 {
                let m = at(t);
                all += 1;
                if views_of(&m.head, &then(&m.hand, &grip), UNIT, CENTRE_PX, &mut noise).iter().any(|v| v.seen() >= 3) {
                    k += 1;
                }
                t += 0.04;
            }
            f64::from(k) / f64::from(all.max(1)) * 100.0
        };
        let o = run_on(&at, &span, grip, false, 0.04, 0.003, 0.0, 3);
        let nn = run_on(&at, &span, grip, true, 0.04, 0.003, 0.0, 3);
        eprintln!("{name:>18} | {:.2}/{:.2}/{:.2}/{:.2}, {:.0}%, {:.2}/{:.2}, {:.1} | {:.2}/{:.2}/{:.2}/{:.2}, {:.0}%, {:.2}/{:.2}, {:.1} | {seeable:.0}%",
            o.after[0], o.after[1], o.after[2], o.after[3], o.used * 100.0, p50(o.placement.clone()), p95(o.placement.clone()), o.step,
            nn.after[0], nn.after[1], nn.after[2], nn.after[3], nn.used * 100.0, p50(nn.placement.clone()), p95(nn.placement.clone()), nn.step);
    }
}

/// SIMULATED. The first second of a grab, per motion: the error shown (glides included) at the first frame, after 100 ms, 300 ms and
/// 1 s, and the first correction (looks, ms), old vs new; a session's first grab (believed 17 mm / 5° off) and a later one (the grip
/// kept, 0.2 mm / 0.02° off, the drawing lag learnt by the grab before).
#[test]
fn the_first_second_of_a_grab() {
    eprintln!("first second (SIMULATED): motion session | old: 0/100/300/1000 ms mrad, first put looks@ms | new: the same");
    for motion in PLAYED {
        for fast in [false, true] {
            let at = |t: f32| {
                let m = motions::at(motion, fast, t);
                Moment { head: m.head.matrix(), hand: m.hands[1].matrix(), w: m.hands[1].w, v: m.hands[1].v }
            };
            let first = motions::at(motion, fast, 0.0);
            let grip = then(&undone(&first.hands[1].matrix()), &first.panel.matrix());
            let mut solver = Grip::default();
            for (session, off) in [("first", FIRST_OFF), ("later", KEPT_OFF)] {
                let o = run_from(&at, &[(0.0, 2.0)], grip, false, 0.04, 0.003, 0.0, 7, &off, &mut Grip::default());
                let n = run_from(&at, &[(0.0, 2.0)], grip, true, 0.04, 0.003, 0.0, 7, &off, &mut solver);
                let said = |r: &Run| format!("{:.2}/{:.2}/{:.2}/{:.2}, {}", r.at_times[0], r.at_times[1], r.at_times[2], r.at_times[3],
                    r.first_put.map_or("none".to_string(), |(l, ms)| format!("{l}@{ms:.0}")));
                eprintln!("{:>14} {} {session} | {} | {}", motion.name(), if fast { "fast" } else { "slow" }, said(&o), said(&n));
                if session == "later" {
                    // The kept grip stays right from the first frame: nothing the looks do spoils it.
                    assert!(n.at_times.iter().all(|e| *e < 1.0), "{} fast {fast}: a kept grip spoilt: {:?}", motion.name(), n.at_times);
                } else {
                    assert!(n.at_times[2] < 10.0 && n.at_times[3] < 2.0, "{} fast {fast}: first grab {:?}", motion.name(), n.at_times);
                }
            }
        }
    }
}

/// The grip's thread gives the turn what the solve gives, without the turn ever waiting: same looks, same answer; a clear forgets it at once.
#[test]
fn the_solve_on_its_own_thread_answers_as_the_solve() {
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    let truth = Matrix34 { m: [[1.0, 0.0, 0.0, 0.05], [0.0, 1.0, 0.0, 1.5], [0.0, 0.0, 1.0, -0.5]] };
    let believed = then(&truth, &offset([0.3, 1.0, 0.2], 3.0, [0.006, -0.004, 0.003]));
    let (mut noise_a, mut noise_b) = (Noise(5), Noise(5));
    let worker = GripWorker::default();
    let mut direct = Grip::default();
    direct.believe(&believed, UNIT);
    for _ in 0..12 {
        let began = std::time::Instant::now();
        worker.look((None, 7), (believed, UNIT), GripLook::lying(views_of(&head, &truth, UNIT, CENTRE_PX, &mut noise_a)));
        assert!(began.elapsed() < std::time::Duration::from_millis(5), "handing a look over took {:?}", began.elapsed());
        direct.add(GripLook::lying(views_of(&head, &truth, UNIT, CENTRE_PX, &mut noise_b)));
        // Within the queue: wait for each so none is dropped (the turn never waits; a full queue drops the newest).
        let waited = std::time::Instant::now();
        let before = worker.said().solved;
        while worker.said().solved == before && waited.elapsed() < std::time::Duration::from_secs(20) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let said = worker.said();
    assert_eq!(said.of, Some((None, 7)));
    assert_eq!(said.used, direct.used);
    assert_eq!(said.dropped, 0);
    let (a, b) = (said.estimate.expect("an answer").0, direct.estimate().expect("an answer").0);
    assert!(Pose::of(&a).apart_m(&Pose::of(&b)) < 1e-9 && Pose::of(&a).turned_rad(&Pose::of(&b)) < 1e-9, "the thread's answer is the solve's");
    eprintln!("on its own thread: {:.0} us a look (most {:.0}), {} used", said.us_mean, said.us_most, said.used);
    worker.clear();
    assert_eq!(worker.said().of, None, "a clear forgets the grip at once");
    assert!(worker.said().estimate.is_none());
}
