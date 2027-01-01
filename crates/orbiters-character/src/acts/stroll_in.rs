//! The pattern others copy: walks in from the side, stops, settles, stands at ease.
use super::kit::*;
use super::recycled;

pub const ACT: Act = Act { id: "stroll-in", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.9, brings: Brings::Nothing, still: Still { at: 0.72, x: -0.45, low: -0.08, high: 2.15 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Easy, reactions: OWN };

const INTRO: f32 = 3.4;
const IDLE: f32 = 12.0;
const GAIT: Gait = Gait { step: 0.57, ..Gait::WALK };
const STEPS: u32 = 5;
/// Weight over the idle: mostly on the right leg, once onto the left and back.
const SIDE: &[(f32, f32)] = &[(0.0, 0.9), (4.2, 0.98), (5.7, -0.5), (9.4, -0.6), (10.9, 0.86)];
/// Before 0: it is already walking when the picture opens.
const START: f32 = -1.21;
/// The feet it ends on and keeps: the left one, free of weight, a little ahead and turned out.
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.1, 8.0);
    [l.moved(0.09, -0.03, -14.0), r.moved(-0.03, 0.0, 2.0)]
}

/// Where it stands in the end: turned a little toward Home's content, on its left.
fn mark() -> Root {
    Root::at(Vec3::ZERO, -9.0)
}

fn path(t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    // Out from beside the page, and round towards the viewer; the last turn of the body comes with the last foot.
    let (pos, yaw) = bend(vec3(-2.16, 0.0, -1.75), vec3(-0.45, 0.0, -1.00), mark().pos, k);
    Root { pos, yaw: yaw + (mark().yaw - yaw) * smooth((k - 0.72) / 0.28), ..Root::default() }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    // The walk is layered on the way it carries itself; everything arrives from the hips outward.
    let stop = 1.62;
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = stand::relaxed() + walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        // The trunk goes on a little when the feet have stopped, and comes back.
        let give = wobble(t - stop + 0.25, 0.85, 0.42);
        p.hips += vec3(0.0, -0.016 * give, 0.022 * give);
        p = p.torso(j(5.0 * give, 0.0, 0.0));
        p.arm_l.fwd += 9.0 * give;
        p.arm_r.fwd += 6.0 * give;
        // Then the weight goes onto the right leg.
        p + stand::shift(0.9) * Ease::InOut.over(t, 1.95, 2.95)
    });
    f.face =
        Face::default().smile(0.45 * smooth((t - 2.0) / 0.5)).ears(0.0, 0.0, 0.10 * window(t, 1.5, 2.5, 0.2)).blink(blink_at(t, 0.5).max(blink_at(t, 1.72)));
    breathe(&mut f.pose, &mut f.face, window(t, 1.75, 3.35, 0.75), 1.0);
    // It looks where it goes, then at you before the body has turned.
    let ahead = f.root.point(vec3(0.0, ctx.body.eyes, 3.0));
    let you = vec3(0.1, ctx.body.eyes, 7.0);
    f.look = Look { at: ahead.lerp(you, Ease::InOut.over(t, 0.35, 0.85)), eyes: 1.0, head: 0.85, body: 0.0, ..Look::default() };
    // It runs on a little when the feet have stopped, then falls beside the leg that rests.
    f.pose.tail += Tail::whip(t - 1.66, 34.0) + Tail::low_s(-0.9) * Ease::InOut.over(t, 2.05, 3.15);
    // It comes out of the dark behind the page, which hides nothing by itself.
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    // Two changes of weight in a loop, three breaths, small wandering that never repeats within it.
    let side = curve_loop(t, IDLE, SIDE);
    let n = noise3(t, IDLE, 5, 4);
    f.pose = overlap(t, Lag::default(), |t| {
        let side = curve_loop(t, IDLE, SIDE);
        let mut p = stand::relaxed() + stand::shift(side);
        // It rises a little while the weight passes over.
        p.hips.y += 0.012 * (1.0 - side.abs() / 0.7).max(0.0);
        p
    });
    f.pose.head = f.pose.head + j(n.x * 1.3, n.y * 1.6, n.z * 1.2);
    f.pose.arm_l.fwd += n.y * 1.2;
    f.pose.arm_r.fwd += n.z * 1.2;
    f.pose.arm_l.fingers = f.pose.arm_l.fingers + fingers(0.05 * noise(t, IDLE, 3, 8));
    f.pose.arm_r.fingers = f.pose.arm_r.fingers + fingers(0.05 * noise(t, IDLE, 3, 9));
    // Always beside the leg that rests, so it changes sides with the weight, after it. The tip goes up at the page, and flicks with the ear.
    f.pose.tail += Tail::low_s(-(curve_loop(t - 0.30, IDLE, SIDE) / 0.6).clamp(-1.0, 1.0)) + Tail::default().tip(26.0 * window(t, 4.75, 6.9, 0.5), 0.0) + Tail::flick(t - 7.36, 34.0);
    f.face = Face { ear_back_l: 0.16 * window(t, 7.3, 7.62, 0.12), ..Face::default() }.smile(0.45 - 0.2 * smooth(side.abs())).blink(blinks(t, IDLE, 4, 5));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 3), 1.0);
    let eyes = ctx.body.eyes;
    let seen =
        glances(t, IDLE, &[(0.0, vec3(0.1, eyes, 7.0)), (4.6, ctx.page()), (7.0, vec3(0.1, eyes, 7.0)), (9.3, ctx.tabs()), (10.6, vec3(0.1, eyes, 7.0))]);
    f.look.head = 0.6;
    toward_pointer(ctx, &mut f, seen, 0.7);
    f
}

// Touched.
use std::f32::consts::TAU;
const OWN: &[Reaction] = &[
    Reaction::click("two-fingers-from-the-brow", &[], Arms::Any, 2.4, salutes),
    Reaction::click("whistles-as-if-nothing-was", &[], Arms::Both, 3.2, whistles).eased(0.36, 0.5),
    Reaction::click("a-little-bow", &[], Arms::Any, 2.7, bows),
    Reaction::click("a-little-step", &[], Arms::Both, 3.0, dances).standing().eased(0.34, 0.5),
    Reaction::pulled("after-you", &[], Arms::Any, 2.7, after_you),
    Reaction::pulled("dusts-its-hands", &[], Arms::Both, 2.5, dusts),
    Reaction::pulled("stretches", &[], Arms::Both, 3.1, stretches).eased(0.36, 0.55),
    // Shared ones.
    recycled::THERE_IT_IS,
    recycled::TOO_SLOW,
    recycled::ONE_ROUND,
    recycled::TEETH,
    recycled::FOR_YOU,
    recycled::TICKLISH,
    recycled::NO_LEGS,
];
fn salutes(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 1.95, 0.42);
    let flick = track(t, &[(0.68, 0.0, Ease::Hold), (0.92, 1.0, Ease::InOut), (1.6, 0.8, Ease::InOut)]);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.19 + 0.08 * flick), 0.27 + 0.03 * flick, 0.20 + 0.08 * flick), vec3(s * (-0.45 + 0.75 * flick), 1.0, 0.1 + 0.2 * flick), vec3(-s * 0.5, 0.1, 0.8), vec3(s * 0.6, -0.8, 0.0));
    let mut face = Face::default().smile(0.75).brows(0.3 * flick);
    if s < 0.0 { face.blink_l = window(t, 0.75, 1.25, 0.1) } else { face.blink_r = window(t, 0.75, 1.25, 0.1) }
    Does::at(m.you, face).arm(a, up, Fingers { thumb: 0.6, index: 0.02, middle: 0.04, ring: 0.85, little: 0.9, spread: 0.0 }, Space::Chest, goal).gaze(j(5.0 * window(t, 0.4, 0.9, 0.18) - 3.0 * flick, 0.0, s * 6.0 * up))
}
/// Hands behind its back, up on its toes and down.
fn whistles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.7, 0.42);
    let rock = (t * 0.95 * TAU).sin() * window(t, 0.35, 2.5, 0.3);
    let blow = window(t, 0.45, 1.05, 0.12) + window(t, 1.2, 2.0, 0.12);
    let away = window(t, 0.25, 2.1, 0.22);
    let at = own(m, vec3(-m.side * 1.0, m.ctx.body.eyes + 0.8, 1.6));
    let face = Face { pucker: 0.8 * blow, ..Face::default() }.brows(0.6 * away).smile(0.55 * (1.0 - away)).ears(0.0, 0.0, 0.3 * k).blink(blink_at(t, 2.1));
    let back = Arm { shrug: -1.0, reach: -9.0, fwd: -24.0, side: 12.0, twist: 34.0, elbow: 48.0, forearm: 20.0, wrist: 6.0, fingers: Fingers::RELAXED, ..Arm::default() };
    let mut d = Does { head: 0.6, ..Does::at(m.you.lerp(at, away), face) }.loose(0, k, back).loose(1, k, back).torso(j(-3.0 * k + 2.0 * rock, 0.0, 0.0)).hips(0.0, 0.010 * rock.max(0.0), 0.012 * rock).tail(wag(t, 0.35 * k));
    d.toes = [11.0 * rock.max(0.0), 11.0 * rock.max(0.0)];
    d
}
fn bows(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.2, 0.42);
    let down = window(t, 0.35, 1.75, 0.42);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.035, 0.0, 0.215), vec3(-s * 0.9, 0.28, -0.2), vec3(-s * 0.15, 0.0, -1.0), vec3(s * 0.8, -0.6, 0.1));
    let face = Face::default().blink(0.95 * window(t, 0.5, 1.5, 0.2)).smile(0.75).ears(0.0, 0.3 * down, 0.0);
    let mut d = Does { head: 0.6 * (1.0 - down), ..Does::at(m.you, face) }.arm(a, up, fingers(0.12), Space::Chest, goal).torso(j(25.0 * down, 0.0, 0.0)).gaze(j(9.0 * down, 0.0, 0.0)).hips(0.0, -0.012 * down, -0.045 * down).tail(Tail { lift: 14.0 * down, ..Tail::default() });
    d.add.pelvis.pitch += 9.0 * down;
    d
}
/// It has a tune in its head.
fn dances(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.55, 0.35);
    let x = t * 1.45;
    let to = (x * TAU * 0.5).sin() * k;
    let dip = (0.5 - 0.5 * (x * TAU).cos()) * k;
    let face = Face::default().smile(0.7).grin(0.6 * k).blink(0.7 * window(t, 0.5, 1.6, 0.2)).ears(0.0, 0.0, 0.3 * dip);
    let arm = |s: f32| Arm { shrug: 2.0 + 4.0 * s * to, fwd: 20.0 + 9.0 * s * to, side: 14.0, elbow: 82.0 + 10.0 * dip, forearm: 6.0, wrist: 4.0, fingers: fingers(0.55), ..Arm::default() };
    let mut d = Does::at(m.you, face).loose(0, k, arm(-1.0)).loose(1, k, arm(1.0)).hips(0.042 * to, -0.022 * dip, 0.0).torso(j(2.0 * k, 5.0 * to, -6.0 * to)).gaze(j(3.0 * dip, 0.0, 7.0 * to)).tail(wag(t, 0.7 * k));
    d.add.pelvis.lean += 3.0 * to;
    d.toes = [14.0 * to.max(0.0), 14.0 * (-to).max(0.0)];
    d
}
fn after_you(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(0));
    let s = sg(a);
    let up = window(t, 0.0, 2.2, 0.45);
    let out = smooth((t - 0.35) / 0.45);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.12 + 0.20 * out), -0.10 + 0.03 * out, 0.25), vec3(s * (0.1 + 0.75 * out), 0.12, 0.75), vec3(-s * 0.25, 0.95, -0.1), vec3(s * 0.5, -1.0, -0.1));
    let there = window(t, 0.55, 1.35, 0.2);
    let face = Face { blink_l: 0.2, blink_r: 0.2, ..Face::default() }.brows(0.55 * out * up).smile(0.6);
    Does { head: 0.65, ..Does::at(m.you.lerp(own(m, vec3(s * 1.0, m.ctx.body.eyes - 0.35, 1.0)), there), face) }.arm(a, up, Fingers { spread: 0.2, ..fingers(0.08) }, Space::Chest, goal).torso(j(6.0 * up, s * 7.0 * out * up, 0.0)).gaze(j(3.0 * up, 0.0, s * 6.0 * up)).hips(-s * 0.012 * up, -0.006 * up, 0.0)
}
/// So. That was that.
fn dusts(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.95, 0.42);
    let x = (t - 0.45) * 2.2;
    let clap = (x * TAU).sin() * window(t, 0.45, 1.45, 0.15);
    let g = |s: f32| {
        let k = usize::from(s > 0.0);
        hand(m.ctx, k, Space::Chest, vec3(s * 0.024, -0.03 + s * 0.045 * clap, 0.27), vec3(-s * 0.12, 0.35, 0.9), vec3(-s, 0.0, 0.0), vec3(s * 0.8, -0.8, 0.0))
    };
    let done = smooth((t - 1.45) / 0.2);
    let face = Face { squint: 0.15, ..Face::default() }.smile(0.45 + 0.35 * done).brows(0.4 * done).blink(blink_at(t, 1.48));
    Does { head: 0.6, ..Does::at(m.you.lerp((m.palms[0] + m.palms[1]) * 0.5, 0.75 * (1.0 - done)), face) }.arm(0, up, fingers(0.06), Space::Chest, g(-1.0)).arm(1, up, fingers(0.06), Space::Chest, g(1.0)).torso(j(2.0 * up, 2.0 * clap, 0.0)).gaze(j(0.0, 0.0, 6.0 * done))
}
fn stretches(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.6, 0.45);
    let back = window(t, 0.45, 2.0, 0.5);
    let ah = window(t, 1.7, 2.7, 0.25);
    // Its hands in the small of its back.
    let behind = |s: f32| {
        let side = m.ctx.body.hip_side;
        hand(m.ctx, usize::from(s > 0.0), Space::Hips, vec3(s * side * 0.95, 0.12, -0.17), vec3(-s * 0.95, -0.16, -0.10), vec3(-s * 0.1, 0.0, 1.0), vec3(s * 0.65, -0.85, -0.50))
    };
    let face = Face { jaw: 0.25 * back, squint: 0.2 * back, ..Face::default() }.blink(0.95 * window(t, 0.5, 1.95, 0.25)).smile(0.4 + 0.4 * ah).ears(0.2 * back, 0.3 * back, 0.0);
    Does { head: 0.4, ..Does::at(m.you, face) }.arm(0, k, fingers(0.2), Space::Hips, behind(-1.0)).arm(1, k, fingers(0.2), Space::Hips, behind(1.0)).torso(j(-15.0 * back + 2.0 * ah, 0.0, 0.0)).gaze(j(-7.0 * back, 0.0, m.side * 8.0 * back)).hips(0.0, 0.0, 0.03 * back).shrug(4.0 * back - 5.0 * ah).tail(Tail { lift: 14.0 * back, curl: 16.0 * back, ..Tail::default() })
}
