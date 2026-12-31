//! How its body does what [`crate::prank`] thinks of: a window pulled along, an icon taken, carried and put down, two of them swapped, and
//! how it looks when that is done, or somebody sees it. As in [`crate::moves`]: hip heights round the place under it, `dir` 1 to the
//! picture's right, which is the stage's -X. Whatever it holds is given as the middle of its picture, there.
use crate::moves::{FRONT, HEAVE, HEAVED, easy, pushed, you};
use orbiters_character::acts::kit::*;
use orbiters_character::ctx::Ctx;
use orbiters_character::glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Facing this way along the ground.
pub fn faces(dir: f32) -> f32 {
    -84.0 * dir
}

/// How far ahead of it, and how high, it carries something half as large as `half`.
pub fn ahead(ctx: &Ctx, half: f32) -> f32 {
    let b = &ctx.body;
    (b.chest_front + 0.45 * b.arm + 0.7 * half).min(0.9 * b.arm).max(b.chest_front + 0.12)
}
/// The middle of what it carries while it is turned like `root`, `bob` up and down with its steps.
pub fn carried_at(ctx: &Ctx, root: &Root, half: f32, bob: f32) -> Vec3 {
    root.point(vec3(0.0, ctx.body.shoulders - crate::prank::HOLDS + bob, ahead(ctx, half)))
}

/// Both hands on something of which only the front is seen: under its lower edge, on the side of the body, as one holds a tray.
fn holds(ctx: &Ctx, f: &mut Frame, mid: Vec3, half: f32, on: f32) {
    let turn = f.root.rot();
    let back = turn.inverse();
    for k in 0..2 {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let at = mid + turn * vec3(s * 0.11, 0.0, -0.45 * half) - vec3(0.0, 0.86 * half, 0.0);
        let own = back * (at - f.root.pos);
        let mut h = hand_at(ctx, k, Space::Root, own, vec3(-s * 0.15, 0.30, 1.0), vec3(-s * 0.25, 1.0, -0.25), vec3(s * 0.75, -0.7, -0.1));
        (h.pos, h.fingers, h.palm) = (at, turn * h.fingers, turn * h.palm);
        f.hands[k] = h.held(on);
        f.hand_space[k] = Space::Stage;
        let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        *arm = arm.mix(Arm { shrug: 4.0, fwd: 62.0, side: 8.0, elbow: 50.0, fingers: Fingers { spread: 0.3, ..fingers(0.22) }, ..Arm::default() }, on);
    }
}
/// It reaches for something at its side and takes it, or puts it down: `on` 0 the arms hang, 1 they have it. `mid` is where that is now.
pub fn takes(ctx: &Ctx, t: f32, dir: f32, mid: Vec3, half: f32, on: f32) -> Frame {
    let mut f = Frame::new(ctx);
    let b = &ctx.body;
    f.root = Root::at(Vec3::ZERO, faces(dir));
    f.feet = ctx.feet(&f.root, 0.9, 8.0);
    // Down for what is low, on its toes for what is high.
    let low = Ease::InOut.at(on) * span(b.shoulders - 0.30 - mid.y, 0.0, 1.0);
    let high = Ease::InOut.at(on) * span(mid.y - b.shoulders, 0.05, 0.55 * b.arm);
    f.pose = easy();
    breathe(&mut f.pose, &mut f.face, breath(t.rem_euclid(6.0), 6.0, 2), 0.6);
    f.pose.hips += vec3(0.0, -0.30 * low + 0.035 * high, -0.14 * low);
    f.pose.pelvis.pitch += 14.0 * low;
    f.pose = f.pose.torso(j(4.0 * on + 42.0 * low - 8.0 * high, 0.0, 0.0)).gaze(j(-22.0 * low, 0.0, 0.0));
    f.feet.iter_mut().for_each(|g| g.roll = 26.0 * high);
    f.pose.tail = f.pose.tail.mix(Tail { lift: 26.0 + 16.0 * low, curl: 16.0, sway: 22.0 * (t * 2.2 * TAU).sin(), ..Tail::default() }, on);
    holds(ctx, &mut f, mid, half, smooth(on));
    f.look = Look { at: you(ctx).lerp(mid, on.max(0.4)), eyes: 1.0, head: 0.6, ..Look::default() };
    f.face = Face { wide: 0.35 * on, pupils: 0.35 * on, tongue_out: 0.0, ..f.face }.smile(0.45 * on).ears(0.0, 0.0, 0.45 * on).blink(blinks(t.rem_euclid(5.0), 5.0, 2, 11));
    f
}

/// Up for something, `air` seconds until it has it, and down with it: off the ground after [`crate::moves::OFF`]. `on` as in [`takes`].
pub fn leaps_for(ctx: &Ctx, t: f32, air: f32, dir: f32, mid: Vec3, half: f32, on: f32) -> Frame {
    use crate::moves::{OFF, pounces};
    let up = pounces(ctx, t, air, 0.0, mid);
    let mut f = up.clone();
    let down = smooth((t - OFF - air) / (0.5 * air).max(0.12));
    // (It goes up as it goes for the pointer, turned to the icon, and gathers itself on the way down.)
    f.root = Root::at(Vec3::ZERO, FRONT + (faces(dir) - FRONT) * Ease::InOut.over(t, 0.0, OFF + 0.6 * air));
    let flat = ctx.feet(&f.root, 0.9, 8.0);
    for k in 0..2 {
        f.feet[k] = Foot { hold: up.feet[k].hold, roll: up.feet[k].roll, ..flat[k] };
    }
    let mut falls = easy();
    falls = falls.torso(j(10.0, 0.0, 0.0));
    falls.leg_l = Leg { fwd: 34.0, side: 5.0, out: 5.0, knee: 52.0, foot: -20.0 };
    falls.leg_r = Leg { fwd: 16.0, side: 5.0, out: 5.0, knee: 40.0, foot: -24.0 };
    falls.tail = Tail { lift: 58.0, curl: 20.0, ..Tail::default() };
    f.pose = f.pose.mix(falls, down);
    holds(ctx, &mut f, mid, half, smooth(on));
    f.look = Look { at: mid.lerp(vec3(0.0, 0.0, 1.0), 0.6 * down), eyes: 1.0, head: 0.6, ..Look::default() };
    f.face = f.face.smile(0.6 * on);
    f
}
/// Down with it: the ground gives it back.
pub fn lands_with(ctx: &Ctx, t: f32, dir: f32, mid: Vec3, half: f32) -> Frame {
    let mut f = takes(ctx, t, dir, mid, half, 1.0);
    let give = curve(t, &[(0.0, 0.35), (0.10, 1.0), (0.26, 0.8), (0.55, 0.0)]);
    f.pose.hips += vec3(0.0, -0.24 * give, -0.05 * give);
    f.pose = f.pose.torso(j(20.0 * give, 0.0, 0.0)).gaze(j(-10.0 * give, 0.0, 0.0));
    f.pose.tail.lift += 20.0 * give;
    f.face.wide = f.face.wide.max(0.7 * give);
    f
}
/// How low what it carries goes with it as it lands, hip heights.
pub fn gives(t: f32) -> f32 {
    curve(t, &[(0.0, 0.08), (0.12, 0.26), (0.28, 0.18), (0.55, 0.0)])
}

/// What it carries, laid over how it walks (or stands): quick, low and pleased with itself. `t` since it has it.
pub fn carries(ctx: &Ctx, f: &mut Frame, t: f32, mid: Vec3, half: f32) {
    f.pose = f.pose.torso(j(-4.0, 0.0, 0.0));
    f.pose.tail = f.pose.tail.mix(Tail { lift: 34.0, curl: 18.0, sway: 24.0 * (t * 1.8 * TAU).sin(), ..Tail::default() }, 0.7);
    holds(ctx, f, mid, half, 1.0);
    // Now and then a look at you: nobody has seen anything.
    let looks = window(t.rem_euclid(3.4), 1.5, 2.4, 0.22);
    f.look = Look { at: f.look.at.lerp(you(ctx), looks), eyes: 1.0, head: 0.55, ..Look::default() };
    f.face = Face { squint: 0.35 * (1.0 - looks), wide: 0.3 * looks, ..f.face }.grin(0.45).ears(0.3 * looks, 0.0, 0.35 * (1.0 - looks));
}

/// One hand on each of two things, which go round each other: `a` and `b` where they are now. `on` as in [`takes`], `turn` how fast they go.
pub fn swaps(ctx: &Ctx, t: f32, a: Vec3, b: Vec3, half: f32, on: f32, turn: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 1.15, 12.0);
    f.pose = easy();
    breathe(&mut f.pose, &mut f.face, breath(t.rem_euclid(6.0), 6.0, 2), 0.6);
    let mid = (a + b) * 0.5;
    let low = on * span(ctx.body.shoulders - 0.35 - a.y.min(b.y), 0.0, 1.0);
    f.pose.hips += vec3(0.0, -0.05 * on - 0.18 * low, -0.05 * low);
    // It bends to where the lower one is, and leans after them.
    f.pose = f.pose.torso(j(16.0 * low, 0.0, 9.0 * turn * on)).gaze(j(-8.0 * low, 0.0, -7.0 * turn * on));
    f.pose.tail = f.pose.tail.mix(Tail { lift: 30.0, curl: 14.0, side: 20.0 * turn, ..Tail::default() }, on);
    for (k, at) in [a, b].into_iter().enumerate() {
        // (Its left is the picture's right: `a` is the left hand's.)
        let out = (at - vec3(0.0, ctx.body.shoulders, 0.0)).normalize_or(-Vec3::X);
        let pos = at + vec3(0.0, -0.80 * half, 0.05);
        let s = if k == 0 { -1.0 } else { 1.0 };
        f.hands[k] = hand_at(ctx, k, Space::Root, pos, vec3(out.x, 0.35 + 0.4 * out.y.max(0.0), 0.45), vec3(0.0, 0.9, -0.3), vec3(s * 0.7, -0.7, 0.2)).held(smooth(on));
        f.hand_space[k] = Space::Stage;
        let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        *arm = arm.mix(Arm { fwd: 40.0, side: 50.0, elbow: 40.0, fingers: Fingers { spread: 0.4, ..fingers(0.25) }, ..Arm::default() }, on);
    }
    f.look = Look { at: you(ctx).lerp(vec3(a.x, a.y, 1.2).lerp(vec3(mid.x, mid.y, 1.2), 0.3), 0.9 * on), eyes: 1.0, head: 0.6, ..Look::default() };
    f.face = Face { squint: 0.25 * on, tongue_out: 0.35 * on * (1.0 - turn.abs()).max(0.4), ..f.face }.smile(0.5 * on).ears(0.0, 0.0, 0.3 * on);
    f
}

/// Hands on a window's side `arm` ahead, walking backwards with it: `dir` is where it goes, and it faces the other way. In time with
/// [`pushed`].
pub fn pulling(ctx: &Ctx, t: f32, dir: f32, arm: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, faces(-dir));
    let x = t / HEAVE;
    let n = x.floor();
    let u = x - n;
    let gone = pushed(t);
    let flat = ctx.feet(&f.root, 0.8, 8.0);
    // Where the foot of step n comes down, behind it, against where the body is now.
    let place = |n: f32| gone - if n < 0.0 { HEAVED * n.max(-2.0) - 0.16 } else { HEAVED * (n + 1.0) + 0.08 };
    let on = |k: usize, along: f32| flat[k].moved(along, 0.0, 0.0);
    let k = n as usize % 2;
    f.feet[k] = on(k, place(n - 2.0)).mix(on(k, place(n)), Ease::InOut.over(u, 0.0, 0.30));
    f.feet[k].pos.y += 0.09 * window(u, 0.0, 0.30, 0.14);
    f.feet[1 - k] = on(1 - k, place(n - 1.0));
    // Heels in, toes up, as it throws its weight back.
    let drive = window(u, 0.24, 0.95, 0.26);
    f.feet[1 - k].roll = -10.0 * drive;
    f.pose = easy();
    f.pose.hips = vec3(0.0, -0.20 - 0.04 * drive, -0.10 - 0.07 * drive);
    f.pose.pelvis = j(6.0, 0.0, 0.0);
    // Now and then over its shoulder: where is it going?
    let looks = window(t.rem_euclid(3.0), 1.3, 2.2, 0.25);
    f.pose = f.pose.torso(j(-10.0 - 10.0 * drive, 5.0 * (n * PI).cos() * drive, 0.0)).gaze(j(10.0 + 4.0 * drive, 40.0 * looks * dir, 0.0));
    f.pose.tail = Tail { lift: 30.0, sway: 24.0 * (x * PI).sin(), curl: 14.0, ..Tail::default() };
    let turn = f.root.rot();
    for k in 0..2 {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let own = vec3(s * 0.05, ctx.body.shoulders - 0.36 - 0.16 * k as f32, arm - 0.015);
        // (Round the edge: the thumb before it, the fingers behind.)
        let mut h = hand_at(ctx, k, Space::Root, own, vec3(-s * 0.15, 0.25, 1.0), vec3(-s, 0.05, 0.1), vec3(s * 0.7, -0.7, -0.2));
        (h.pos, h.fingers, h.palm) = (f.root.point(own), turn * h.fingers, turn * h.palm);
        f.hands[k] = h;
        f.hand_space[k] = Space::Stage;
        let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        *arm = Arm { shrug: 2.0 - 6.0 * drive, reach: 8.0, fwd: 66.0, side: 4.0, elbow: 16.0, fingers: fingers(0.62), ..Arm::default() };
    }
    let ahead = f.root.point(vec3(0.0, 1.2, 2.0));
    f.look = Look { at: ahead.lerp(vec3(-dir * 4.0, 1.1, 1.6), looks), eyes: 1.0, head: 0.3, ..Look::default() };
    f.face = Face { squint: 0.65 * drive, cheek_puff: 0.6 * (1.0 - drive), ..Face::default() }.grin(0.55 * drive).blink(0.35 * drive).ears(0.4 * drive, 0.0, 0.2);
    f
}

/// Seconds that takes.
pub const CAUGHT: f32 = 3.6;
pub const STARTLED: f32 = 2.6;
/// Somebody watched it do that. It stands still, then its hands go behind its back: who, me?
pub fn caught(ctx: &Ctx, t: f32) -> Frame {
    let b = &ctx.body;
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 0.95, 12.0);
    f.pose = easy();
    breathe(&mut f.pose, &mut f.face, breath(t, 6.0, 2), 0.6);
    let still = Ease::Out.over(t, 0.0, 0.12) * (1.0 - Ease::InOut.over(t, 0.75, 1.15));
    let hides = Ease::InOut.over(t, 0.7, 1.15) * (1.0 - Ease::InOut.over(t, CAUGHT - 0.55, CAUGHT - 0.05));
    f.pose = f.pose.torso(j(-3.0 * still, 0.0, 0.0));
    f.pose.hips.y += 0.02 * still;
    for k in 0..2 {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let pos = vec3(s * 0.03, 0.10 + 0.03 * k as f32, -(b.waist_front + 0.10));
        f.hands[k] = hand_at(ctx, k, Space::Hips, pos, vec3(-s, -0.35, -0.1), vec3(0.0, 0.0, -1.0), vec3(s, 0.1, -0.9)).held(hides);
        f.hand_space[k] = Space::Hips;
        let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        *arm = arm.mix(Arm { fwd: -34.0, side: 26.0, twist: 34.0, elbow: 62.0, fingers: Fingers::RELAXED, ..Arm::default() }, hides).mix(Arm { shrug: 16.0, fwd: 12.0, side: 20.0, elbow: 48.0, fingers: Fingers::OPEN, ..Arm::default() }, still);
    }
    // Up on its toes and down again, looking at the sky.
    let away = hides * window(t, 1.0, 2.9, 0.25);
    let rocks = away * (0.5 - 0.5 * ((t - 1.0) * 1.1 * TAU).cos());
    f.feet.iter_mut().for_each(|g| g.roll = 22.0 * rocks);
    f.pose.hips.y += 0.035 * rocks;
    f.pose = f.pose.gaze(j(-14.0 * away, 26.0 * away, 7.0 * away));
    f.pose.tail = f.pose.tail.mix(Tail { lift: 62.0, curl: 6.0, ..Tail::default() }, still).mix(Tail { lift: 12.0, curl: 26.0, side: 20.0 * (t * 0.9 * TAU).sin(), ..Tail::default() }, hides);
    f.look = Look { at: you(ctx).lerp(vec3(-2.6, b.eyes + 1.6, 3.0), away), eyes: 1.0, head: 0.5, ..Look::default() };
    f.face = Face { wide: 0.95 * still, pupils: -0.35 * still, pucker: 0.75 * away, ..f.face }.brows(0.8 * still + 0.45 * away).ears(0.0, 0.25 * away, 0.6 * still).smile(0.55 * hides * (1.0 - away));
    f
}
/// What it had is taken from it: its hands fly up, it takes a step back, looks where that went, and at you.
pub fn startled(ctx: &Ctx, t: f32) -> Frame {
    let b = &ctx.body;
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 1.15, 12.0);
    f.pose = easy();
    breathe(&mut f.pose, &mut f.face, breath(t, 5.0, 3), 0.8);
    let up = Ease::Out.over(t, 0.0, 0.13) * (1.0 - Ease::InOut.over(t, 0.95, 1.55));
    let hop = window(t, 0.03, 0.30, 0.10);
    f.pose.hips.y += 0.07 * hop - 0.03 * up;
    f.feet.iter_mut().for_each(|g| g.pos.y += 0.05 * hop);
    f.pose = f.pose.torso(j(-9.0 * up, 0.0, 0.0)).gaze(j(4.0 * up, 0.0, 0.0));
    let shake = (t * 7.0 * TAU).sin() * window(t, 0.1, 0.6, 0.12);
    f.pose = f.pose.arms(Arm::default());
    let easy = easy();
    let open = Arm { shrug: 18.0, fwd: 46.0, side: 40.0 + 3.0 * shake, elbow: 104.0, forearm: -36.0, wrist: -26.0, fingers: Fingers::OPEN, ..Arm::default() };
    (f.pose.arm_l, f.pose.arm_r) = (easy.arm_l.mix(open, up), easy.arm_r.mix(open, up));
    // Then it understands, and thinks that is funny.
    let gets_it = Ease::InOut.over(t, 1.05, 1.6) * (1.0 - Ease::InOut.over(t, STARTLED - 0.4, STARTLED));
    f.pose = f.pose.gaze(j(0.0, 0.0, 12.0 * gets_it));
    f.pose.tail = f.pose.tail.mix(Tail { lift: 66.0, curl: 0.0, ..Tail::default() }, up).mix(Tail { lift: 28.0, curl: 16.0, sway: 24.0 * (t * 2.0 * TAU).sin(), ..Tail::default() }, gets_it);
    f.look = Look { at: vec3(-1.2, b.eyes - 0.2, 3.0).lerp(you(ctx), Ease::InOut.over(t, 0.5, 0.9)), eyes: 1.0, head: 0.55, ..Look::default() };
    f.face = Face { wide: up, jaw: 0.45 * up, pupils: -0.3 * up, ..f.face }.brows(0.8 * up).ears(0.0, 0.0, 0.8 * up).smile(0.7 * gets_it).blink(blinks(t, STARTLED, 2, 5) * gets_it);
    f
}
