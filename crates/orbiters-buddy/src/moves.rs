//! What the body does out there: every movement as a frame of its own clock, in hip heights round the place under it. Where that place
//! is on the desktop is `buddy`'s. The picture's right is the stage's -X: `dir` is 1 to the picture's right.
use orbiters_character::acts::act;
use orbiters_character::acts::kit::Held as _;
use orbiters_character::acts::kit::*;
use orbiters_character::ctx::{Ctx, Phase};
use orbiters_character::gait::{Goal, Walker};
use std::f32::consts::{PI, TAU};

/// As it stands on the desktop, turned a little.
pub const FRONT: f32 = -8.0;

pub fn you(ctx: &Ctx) -> Vec3 {
    vec3(0.0, ctx.body.eyes, 7.0)
}
pub(crate) fn easy() -> Pose {
    let mut p = stand::relaxed();
    p.tail = Tail { lift: 8.0, sway: 18.0, ..Tail::default() };
    p
}

/// On its feet; with the idle of one of the app's animations, or at ease. `quiet` as in [`sitting`].
pub fn standing(ctx: &Ctx, hobby: Option<&str>, t: f32, quiet: f32) -> Frame {
    let a = act(hobby.unwrap_or("stroll-in")).unwrap_or(&orbiters_character::acts::ACTS[0]);
    let mut f = a.sample(Phase::Idle(t.rem_euclid(a.idle_len)), ctx);
    if hobby.is_none() {
        // The tail swings for a while, then hangs: it stands here for minutes.
        let s = t.rem_euclid(26.0);
        let k = 0.12 + 0.88 * (window(s, -1.0, 5.0, 2.0) + window(s, 15.0, 20.0, 2.0) + window(s, 25.0, 31.0, 2.0)).min(1.0);
        (f.pose.tail.sway, f.pose.tail.curl) = (f.pose.tail.sway * k, f.pose.tail.curl * k);
        if quiet > 0.0 {
            // The same, but less of it, round how it stands at the beginning.
            let still = a.sample(Phase::Idle(0.0), ctx).pose;
            f.pose = f.pose + (still - f.pose) * (0.7 * quiet);
        }
    }
    rests(&mut f, quiet);
    f
}
/// What its tail does by itself it leaves, too: each swing of that would be another picture.
fn rests(f: &mut Frame, quiet: f32) {
    let t = &mut f.pose.tail;
    t.still = t.still.max(quiet);
}
/// Shoulder against a window's side: the app's "too-cool", whose page begins where the window does. That one stands left of it.
pub fn leaning(ctx: &Ctx, t: f32, left: bool, quiet: f32) -> Frame {
    let f = standing(ctx, Some("too-cool"), t, quiet);
    if left { f } else { mirror(f) }
}
/// The same the other way round, for a frame with nothing but a body in it.
fn mirror(mut f: Frame) -> Frame {
    let turn = |q: &mut J| (q.yaw, q.lean) = (-q.yaw, -q.lean);
    (f.root.pos.x, f.root.yaw, f.root.lean) = (-f.root.pos.x, -f.root.yaw, -f.root.lean);
    let p = &mut f.pose;
    p.hips.x *= -1.0;
    [&mut p.pelvis, &mut p.spine, &mut p.chest, &mut p.upper_chest, &mut p.neck, &mut p.head].into_iter().for_each(turn);
    std::mem::swap(&mut p.arm_l, &mut p.arm_r);
    std::mem::swap(&mut p.leg_l, &mut p.leg_r);
    (p.tail.side, p.tail.sway) = (-p.tail.side, -p.tail.sway);
    p.tail.parts.iter_mut().for_each(|q| q[1] *= -1.0);
    f.feet.swap(0, 1);
    f.hands.swap(0, 1);
    f.hand_space.swap(0, 1);
    for g in &mut f.feet {
        (g.pos.x, g.yaw) = (-g.pos.x, -g.yaw);
    }
    for g in &mut f.hands {
        [&mut g.pos, &mut g.fingers, &mut g.palm].into_iter().for_each(|v| v.x *= -1.0);
    }
    f.look.at.x *= -1.0;
    let a = &mut f.face;
    std::mem::swap(&mut a.blink_l, &mut a.blink_r);
    std::mem::swap(&mut a.smile_l, &mut a.smile_r);
    std::mem::swap(&mut a.brow_up_l, &mut a.brow_up_r);
    std::mem::swap(&mut a.ear_back_l, &mut a.ear_back_r);
    f
}
/// Where it stands for that, from the side it leans on, hip heights: + to the picture's right.
pub fn beside(ctx: &Ctx, left: bool) -> f32 {
    if left { ctx.edge() } else { -ctx.edge() }
}

/// Walking somewhere, live ([`Walker`]): one frame further, round where it is by then, and how far that is from where it was, + to the
/// picture's right. `to`: how far it still is; `face`: how it stands there.
pub fn walks(w: &mut Walker, ctx: &Ctx, dt: f32, t: f32, to: f32, face: f32, speed: f32) -> (Frame, f32) {
    let goal = Goal::to(vec3(-to, 0.0, 0.0)).speed(speed).facing(face);
    let now = w.go(ctx, dt, &goal);
    let gone = vec3(now.root.pos.x, 0.0, 0.0);
    w.shift(-gone);
    let mut f = Frame::new(ctx);
    (f.root, f.feet) = (now.root, now.feet);
    f.pose = easy() + now.pose;
    drift(&mut f.pose, t.rem_euclid(14.0), 14.0, 3, 0.5);
    let ahead = now.root.point(vec3(0.0, ctx.body.eyes - 0.1, 3.0));
    f.look = Look { at: ahead.lerp(you(ctx) + now.root.pos, 1.0 - now.going), eyes: 1.0, head: 0.7, ..Look::default() };
    f.face = Face::default().smile(0.35).blink(blinks(t.rem_euclid(7.0), 7.0, 2, 4));
    breathe(&mut f.pose, &mut f.face, breath(t.rem_euclid(6.0), 6.0, 2), 0.8);
    shift(&mut f, -gone);
    (f, -gone.x)
}
/// The whole frame moved: for frames with nothing but a body in them.
pub fn shift(f: &mut Frame, by: Vec3) {
    f.root.pos += by;
    f.feet.iter_mut().for_each(|x| x.pos += by);
    for k in 0..2 {
        if f.hand_space[k] == Space::Stage {
            f.hands[k].pos += by;
        }
    }
    f.look.at += by;
}

/// How it crouches before a jump, and what of it is left after the landing.
pub const PREP: f32 = 0.42;
pub const LAND: f32 = 0.62;
/// A jump: `air` seconds between crouch and landing, `up` hip heights to where it ends, `high` 0 a hop to 1 as high as it goes.
#[derive(Clone, Copy, Debug)]
pub struct Leap {
    pub air: f32,
    pub dir: f32,
    pub high: f32,
}
impl Leap {
    pub fn secs(&self) -> f32 {
        PREP + self.air + LAND
    }
    fn crouch() -> Pose {
        let mut p = easy();
        p.hips = vec3(0.0, -0.27, -0.07);
        p = p.torso(j(34.0, 0.0, 0.0)).gaze(j(-30.0, 0.0, 0.0));
        p = p.arms(Arm { fwd: -52.0, side: 20.0, elbow: 22.0, fingers: Fingers::RELAXED, ..Arm::default() });
        p.tail = Tail { lift: 22.0, curl: 24.0, ..Tail::default() };
        p
    }
    pub fn at(&self, ctx: &Ctx, t: f32) -> Frame {
        let mut f = Frame::new(ctx);
        let (up, down) = (PREP, PREP + self.air);
        let turn = -self.dir * (38.0 + 14.0 * self.high);
        let yaw = track(t, &[(0.0, FRONT, Ease::Hold), (up - 0.1, turn, Ease::InOut), (down + 0.1, turn, Ease::Hold), (down + LAND, FRONT, Ease::InOut)]);
        f.root = Root::at(Vec3::ZERO, yaw);
        // In the air the feet go with the body.
        let x = span(t, up, down);
        let flat = ctx.feet(&f.root, 1.0, 8.0);
        let fly = |k: usize| {
            // Pushed off long, drawn up, reached down again; one a little before the other.
            let lag = if k == 0 { 0.0 } else { 0.05 };
            let y = track(x, &[(0.0, 0.0, Ease::Linear), (0.10 + lag, 0.02, Ease::Out), (0.45 + lag, 0.26 - 0.04 * k as f32, Ease::InOut), (0.86 + lag, 0.03, Ease::InOut), (1.0, 0.0, Ease::Linear)]);
            let back = track(x, &[(0.0, 0.0, Ease::Linear), (0.12, -0.13, Ease::Out), (0.5 + lag, 0.04, Ease::InOut), (0.9, 0.05, Ease::InOut), (1.0, 0.0, Ease::Out)]);
            let roll = track(x, &[(0.0, 46.0, Ease::Linear), (0.14, 58.0, Ease::Out), (0.55, 24.0, Ease::InOut), (0.92, -6.0, Ease::InOut), (1.0, 0.0, Ease::Linear)]);
            let mut g = flat[k].moved(back, 0.0, 0.0);
            g.pos.y += y;
            g.roll = roll;
            g
        };
        f.feet = [0, 1].map(|k| {
            let mut g = if t > up && t < down { fly(k) } else { flat[k] };
            if t <= up {
                g.roll = 46.0 * Ease::In.over(t, up - 0.13, up);
            }
            g
        });
        let high = self.high;
        f.pose = overlap(t, Lag::default(), |t| {
            let mut go = easy();
            go.hips = vec3(0.0, 0.02, 0.03);
            go = go.torso(j(-8.0, 0.0, 0.0)).gaze(j(-14.0, 0.0, 0.0));
            go = go.arms(Arm { shrug: 14.0, fwd: 128.0, side: 24.0, elbow: 20.0, fingers: Fingers::OPEN, ..Arm::default() });
            let mut tuck = easy();
            tuck.hips = vec3(0.0, -0.06, 0.0);
            tuck = tuck.torso(j(16.0, 0.0, 0.0)).gaze(j(2.0, 0.0, 0.0));
            tuck = tuck.arms(Arm { shrug: 12.0, fwd: 52.0, side: 58.0, elbow: 44.0, fingers: Fingers::OPEN, ..Arm::default() });
            tuck.arm_r.fwd -= 26.0;
            tuck.tail = Tail { lift: 26.0, curl: 10.0, ..Tail::default() };
            let mut reach = easy();
            reach.hips = vec3(0.0, -0.03, -0.02);
            reach = reach.torso(j(8.0, 0.0, 0.0)).gaze(j(14.0, 0.0, 0.0));
            reach = reach.arms(Arm { shrug: 14.0, fwd: 26.0, side: 74.0, elbow: 24.0, wrist: -14.0, fingers: Fingers::OPEN, ..Arm::default() });
            let mut give = Self::crouch();
            give.hips.y = -0.20 - 0.10 * high;
            give = give.arms(Arm { fwd: 28.0, side: 40.0, elbow: 34.0, wrist: -12.0, fingers: Fingers::OPEN, ..Arm::default() });
            track(
                t,
                &[
                    (0.0, easy(), Ease::Hold),
                    (up - 0.14, Self::crouch(), Ease::InOut),
                    (up - 0.08, Self::crouch(), Ease::Hold),
                    (up + 0.05, go, Ease::In),
                    (up + self.air * 0.5, tuck, Ease::InOut),
                    (down - 0.02, reach, Ease::InOut),
                    (down + 0.11, give, Ease::Out),
                    (down + LAND, easy(), Ease::InOut),
                ],
            )
        });
        // Eyes on where it goes, then the smile of one who made it.
        let there = vec3(-self.dir * 1.2, if self.high > 0.35 && t < up + self.air * 0.6 { 3.4 } else { 0.2 }, 1.6);
        f.look = Look { at: there.lerp(you(ctx), Ease::InOut.over(t, down + 0.15, down + 0.4)), eyes: 1.0, head: 0.5, ..Look::default() };
        f.face = Face { wide: 0.4 * window(t, up, down, 0.1), ..Face::default() }.smile(0.3 + 0.4 * Ease::InOut.over(t, down, down + 0.3)).blink(blink_at(t, down + 0.12));
        f.face = f.face.ears(0.35 * window(t, up, down, 0.12), 0.0, 0.0);
        f
    }
}

/// Deep down before a jump out of the app's window: there the window hands it to the desktop. The one who draws it does not matter then,
/// as nothing of it moves.
pub const DOWN_AT: f32 = 0.32;
/// The jump out of the window, and the one back into it.
pub fn far_leap(air: f32, dir: f32) -> Leap {
    Leap { air, dir, high: 0.8 }
}
/// It has heard that it may go out, and cannot wait: up on its toes and down again, looking where it goes.
pub fn eager(ctx: &Ctx, t: f32) -> Frame {
    let mut f = Frame::new(ctx);
    let (x, y) = ((t * 2.1).fract(), 1.0 - (-t * 9.0).exp());
    // Down at first, then up and down round a little crouch.
    let up = 0.5 - 0.5 * (x * TAU).cos();
    let low = y * (0.55 - 0.42 * up * smooth((t - 0.2) / 0.5));
    f.root = Root::at(Vec3::ZERO, FRONT - 14.0 * y);
    f.feet = ctx.feet(&f.root, 1.0, 8.0);
    f.pose = easy();
    f.pose = f.pose + (Leap::crouch() - f.pose) * low;
    f.pose = f.pose.gaze(j(-16.0 * y, -6.0 * y, 4.0 * y));
    f.pose.tail = Tail { lift: 26.0, sway: 26.0 * (t * TAU * 1.7).sin(), curl: 10.0, ..Tail::default() };
    f.look = Look { at: you(ctx).lerp(vec3(-2.4, ctx.body.eyes + 1.2, 2.6), y), eyes: 1.0, head: 0.6, ..Look::default() };
    f.face = Face { wide: 0.35 * y, ..Face::default() }.smile(0.3 + 0.5 * y).brows(0.5 * y).ears(0.4 * y, 0.0, 0.0).blink(blink_at(t.rem_euclid(3.0), 1.7));
    f
}
/// The way from there down into its crouch, `t` seconds after it was let go, `waited` before; down there it stays.
pub fn lets_go(ctx: &Ctx, waited: f32, t: f32) -> Frame {
    eager(ctx, waited + t).mix(far_leap(1.0, 1.0).at(ctx, t.min(DOWN_AT)), smooth(t / 0.24))
}
/// Home again, in the app's window: as it comes to rest there. `clock` is the same for the one who brought it and the window that takes
/// it over ([`clock`]), so that both draw the same.
pub fn at_home(ctx: &Ctx, clock: f32) -> Frame {
    let leap = far_leap(1.0, 1.0);
    let mut f = leap.at(ctx, leap.secs());
    let t = clock.rem_euclid(60.0);
    f.pose.tail.sway *= (t * TAU / 2.0).sin();
    f.face = f.face.blink(blinks(t, 60.0, 14, 4));
    breathe(&mut f.pose, &mut f.face, breath(t, 60.0, 20), 0.8);
    f
}
/// Seconds that go on alike in every process, for [`at_home`].
pub fn clock() -> f32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (now.as_millis() % 60_000) as f32 / 1000.0
}

/// In the air without having wanted to: `v` hip heights a second (+ to the picture's right, + down), `tilt` degrees to the picture's left.
pub fn falling(ctx: &Ctx, t: f32, v: (f32, f32), tilt: f32) -> Frame {
    let mut f = Frame::new(ctx);
    let fast = clamp01(v.1.max(v.0.abs()) / 14.0);
    f.root = Root { lean: tilt, ..Root::at(Vec3::ZERO, -v.0.clamp(-6.0, 6.0) * 6.0) };
    let q = t * (2.0 + 1.4 * fast) * TAU;
    f.pose = easy();
    f.pose = f.pose.torso(j(10.0, 0.0, 6.0 * (q * 0.5).sin())).gaze(j(16.0, 0.0, 0.0));
    let (s, c) = q.sin_cos();
    f.pose.arm_l = Arm { shrug: 18.0, fwd: 40.0 + 26.0 * s, side: 96.0 + 24.0 * c, elbow: 30.0 + 14.0 * s, wrist: -16.0, fingers: Fingers::OPEN, ..Arm::default() };
    f.pose.arm_r = Arm { shrug: 18.0, fwd: 40.0 - 26.0 * s, side: 96.0 - 24.0 * c, elbow: 30.0 - 14.0 * s, wrist: -16.0, fingers: Fingers::OPEN, ..Arm::default() };
    let k = (q * 0.8).sin();
    f.pose.leg_l = Leg { fwd: 26.0 + 24.0 * k, side: 8.0, out: 8.0, knee: 44.0 - 16.0 * k, foot: -18.0 };
    f.pose.leg_r = Leg { fwd: 26.0 - 24.0 * k, side: 8.0, out: 8.0, knee: 44.0 + 16.0 * k, foot: -18.0 };
    f.pose.tail = Tail { lift: 44.0, curl: 26.0, ..Tail::default() };
    f.feet.iter_mut().for_each(|g| g.hold = 0.0);
    f.look = Look { at: vec3(-v.0.signum() * 0.5, -2.0, 2.0), eyes: 1.0, head: 0.35, ..Look::default() };
    f.face = Face { wide: 0.9, jaw: 0.35 + 0.1 * s, pupils: -0.25, ..Face::default() }.brows(0.7).ears(0.0, 0.0, 0.7);
    f
}

/// Down it comes: `hard` 0 a hop to 1 from the top of the screen.
pub fn landed(ctx: &Ctx, t: f32, hard: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 1.0 + 0.45 * hard, 14.0);
    let up = 0.45 + 0.75 * hard;
    let floor = Ease::InOut.over(t, 0.05, 0.16) * (1.0 - Ease::InOut.over(t, up - 0.1, up + 0.2)) * smooth((hard - 0.45) / 0.2);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut give = easy();
        give.hips = vec3(0.0, -0.16 - 0.32 * hard, -0.05 - 0.05 * hard);
        give = give.torso(j(22.0 + 24.0 * hard, 0.0, 0.0)).gaze(j(-14.0 - 12.0 * hard, 0.0, 0.0));
        give = give.arms(Arm { shrug: 6.0, fwd: 34.0, side: 36.0, elbow: 30.0, wrist: -14.0, fingers: Fingers::OPEN, ..Arm::default() });
        give.tail = Tail { lift: 30.0, curl: 30.0, ..Tail::default() };
        let mut p = track(t, &[(0.0, give * 0.55 + easy() * 0.45, Ease::Linear), (0.10, give, Ease::Out), (up, give, Ease::Hold), (up + 0.55, easy(), Ease::InOut)]);
        // It rides out the blow, then shakes it off.
        p.hips.y += 0.05 * wobble(t - 0.1, 1.6, 0.35) * (0.4 + hard);
        let shake = window(t, up + 0.35, up + 1.05, 0.15) * smooth((hard - 0.45) / 0.2);
        p.gaze(j(6.0, 26.0 * (t * 5.2 * TAU).sin(), 0.0) * shake)
    });
    for k in 0..2 {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let at = vec3(s * 0.15, 0.03, 0.30);
        f.hands[k] = hand(ctx, k, Space::Root, at, vec3(s * 0.2, -0.1, 1.0), vec3(0.0, -1.0, 0.0), vec3(s, 0.2, -0.3)).held(floor);
        f.hand_space[k] = Space::Root;
    }
    let seen = Ease::InOut.over(t, up + 0.2, up + 0.45);
    f.look = Look { at: vec3(0.0, 0.0, 1.5).lerp(you(ctx), seen), eyes: 1.0, head: 0.6, ..Look::default() };
    f.face = Face { wide: 0.7 * (1.0 - Ease::InOut.over(t, 0.25, 0.6)), jaw: 0.3 * window(t, -0.2, 0.4, 0.15), ..Face::default() };
    f.face = f.face.blink(0.9 * window(t, 0.02, 0.28, 0.08)).blink(window(t, up + 0.4, up + 0.95, 0.1) * hard).grin(0.6 * Ease::InOut.over(t, up + 0.6, up + 0.9)).smile(0.5 * seen).brows(0.4 * seen);
    f
}
pub fn landed_secs(hard: f32) -> f32 {
    1.05 + 0.75 * hard + if hard > 0.5 { 0.55 } else { 0.0 }
}

/// How it sits on an edge with `room` hip heights under it: with less than its legs are long they go ahead.
fn seated(ctx: &Ctx, room: f32) -> Pose {
    let b = &ctx.body;
    let foot = b.ankle + 0.04;
    let ahead = ((room - foot) / b.shin).clamp(0.12, 0.985).acos().to_degrees();
    let mut p = Pose {
        hips: vec3(0.0, ctx.seat() - 1.0, 0.02),
        pelvis: j(-5.0, 0.0, 0.0),
        spine: j(4.0, 0.0, 2.0),
        chest: j(3.0, 4.0, 2.0),
        upper_chest: j(3.0, 3.0, 1.0),
        neck: j(2.0, 3.0, 0.0),
        head: j(-3.0, 4.0, 5.0),
        ..Pose::default()
    };
    p = p.arms(Arm { shrug: 13.0, reach: 4.0, fwd: 2.0, side: 16.0, elbow: 8.0, fingers: Fingers { thumb: 0.3, spread: 0.2, ..fingers(0.42) }, ..Arm::default() });
    let at_rest = ctx.knee_at_rest();
    let leg = |fwd: f32| Leg { fwd, side: 3.0, out: 2.0, knee: (fwd - ahead - at_rest).max(4.0), foot: -14.0 + 0.45 * ahead };
    (p.leg_l, p.leg_r) = (leg(86.0), leg(83.0));
    p.tail = Tail { lift: 8.0, side: -10.0, sway: -44.0, curl: 10.0, ..Tail::default() };
    p
}
/// Hands on the edge beside the hips.
fn propped(ctx: &Ctx, hold: f32) -> [Hand; 2] {
    [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        hand(ctx, k, Space::Hips, vec3(s * 0.20, -0.115, 0.03), vec3(s * 0.3, -0.35, 0.9), vec3(0.0, -1.0, -0.3), vec3(s, 0.0, -0.7)).held(hold)
    })
}
pub const SIT: f32 = -24.0;
pub const DOWN: f32 = 1.15;
pub const UP: f32 = 1.0;

/// From its feet onto the edge.
pub fn sits_down(ctx: &Ctx, t: f32, room: f32) -> Frame {
    let mut f = Frame::new(ctx);
    const HOP: f32 = 0.46;
    const SEAT: f32 = 0.74;
    f.root = Root::at(Vec3::ZERO, track(t, &[(0.05, FRONT, Ease::Hold), (SEAT, SIT, Ease::InOut)]));
    f.feet = ctx.stand(&Root::at(Vec3::ZERO, FRONT));
    for g in &mut f.feet {
        g.roll += 34.0 * Ease::In.over(t, HOP - 0.12, HOP);
        g.pos.y += 0.10 * Ease::In.over(t, HOP, HOP + 0.16);
        // (Let go while the hips are still high: down there a foot under them has no room, and the knee folds any way it can.)
        g.hold = 1.0 - Ease::InOut.over(t, HOP - 0.06, HOP + 0.08);
    }
    f.pose = overlap(t, Lag::default(), |t| {
        // Where will it sit? A look down over the shoulder, hands go back for the edge.
        let mut load = easy();
        load.hips = vec3(0.0, -0.17, -0.09);
        load = load.torso(j(24.0, 0.0, 0.0)).gaze(j(6.0, -14.0, 0.0));
        load = load.arms(Arm { fwd: -36.0, side: 20.0, elbow: 24.0, fingers: Fingers::RELAXED, ..Arm::default() });
        let mut fly = seated(ctx, room);
        fly.hips.y = -0.42;
        fly = fly.torso(j(10.0, 0.0, 0.0)).arms(Arm { shrug: 10.0, fwd: -8.0, side: 38.0, elbow: 20.0, fingers: Fingers::OPEN, ..Arm::default() });
        (fly.leg_l.fwd, fly.leg_r.fwd) = (64.0, 54.0);
        let mut p = track(t, &[(0.0, easy(), Ease::Hold), (HOP - 0.05, load, Ease::InOut), (HOP + 0.15, fly, Ease::InOut), (SEAT, seated(ctx, room), Ease::In)]);
        let give = wobble(t - SEAT, 1.5, 0.34);
        p.hips.y -= 0.016 * give;
        p = p.torso(j(7.0 * give, 0.0, 0.0)).gaze(j(5.0 * wobble(t - SEAT - 0.06, 1.4, 0.34), 0.0, 0.0));
        p.leg_l.knee -= 22.0 * wobble(t - SEAT, 1.1, 0.25);
        p.leg_r.knee -= 18.0 * wobble(t - SEAT - 0.05, 1.1, 0.25);
        p
    });
    f.hands = propped(ctx, Ease::InOut.over(t, HOP + 0.02, SEAT + 0.04));
    f.look = Look { at: vec3(-0.4, 0.0, 0.9).lerp(you(ctx), Ease::InOut.over(t, SEAT, SEAT + 0.3)), eyes: 1.0, head: 0.5, ..Look::default() };
    f.face = Face::default().smile(0.5 * Ease::InOut.over(t, SEAT, SEAT + 0.3)).blink(blink_at(t, SEAT + 0.02));
    f
}

const ROUND: f32 = 32.0;
/// Sitting there: legs that swing, a look down between them, a stretch, a yawn. `quiet` (0 to 1): nobody has been near for a while,
/// it mostly just sits.
pub fn sitting(ctx: &Ctx, t: f32, room: f32, quiet: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, SIT);
    f.feet.iter_mut().for_each(|g| g.hold = 0.0);
    // Left alone it does what it does only every other round.
    let round = (t / ROUND).rem_euclid(2.0);
    let k = if round < 1.0 { 1.0 } else { 1.0 - quiet };
    let t = t.rem_euclid(ROUND);
    let under = |t: f32| k * window(t, 6.0, 8.6, 0.6);
    let back = |t: f32| k * Ease::InOut.over(t, 13.0, 14.2) * (1.0 - Ease::InOut.over(t, 20.5, 21.6));
    let yawn = |t: f32| k * window(t, 25.5, 28.3, 0.6);
    let kick = |t: f32| k * Ease::InOut.over(t, 10.2, 10.7) * (1.0 - Ease::InOut.over(t, 12.0, 12.7));
    let far = clamp01((room - 0.25) / 0.35);
    // It is mostly at rest: legs and tail swing for a while, then hang.
    let stir = (1.0 - 0.75 * quiet) * k;
    let legs = |t: f32| 0.05 * (1.0 - quiet) + 0.95 * stir * (window(t, 1.5, 7.5, 1.2) + window(t, 21.8, 25.4, 1.0));
    let tail = |t: f32| 0.05 * (1.0 - quiet) + 0.95 * stir * (window(t, 4.5, 9.5, 1.2) + window(t, 16.0, 19.5, 1.0));
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = seated(ctx, room);
        p = p.torso(j(17.0 * under(t) - 11.0 * kick(t) - 14.0 * back(t) - 8.0 * yawn(t), 0.0, 1.5 * wave(t, ROUND, 3, 0.2)));
        p = p.gaze(j(15.0 * under(t) + 6.0 * back(t) - 16.0 * yawn(t), 0.0, 5.0 * under(t) - 8.0 * back(t)));
        // Legs by turns, sometimes livelier, still when it leans back.
        let lively = (0.55 + 0.45 * wave(t, ROUND, 2, 0.1)) * legs(t) * (1.0 - kick(t)) * (1.0 - 0.75 * back(t)) * (0.35 + 0.65 * far);
        let (s, late) = (wave(t, ROUND, 22, 0.0), wave(t, ROUND, 22, 0.12));
        p.leg_l.knee -= 15.0 * s * lively;
        p.leg_r.knee += 15.0 * s * lively;
        p.leg_l.foot += 9.0 * late * lively;
        p.leg_r.foot -= 9.0 * late * lively;
        let toes = (t * 9.0).sin() * window(t, 10.6, 12.2, 0.3);
        let k = kick(t);
        p.leg_l.knee += (12.0 - p.leg_l.knee) * k;
        p.leg_r.knee += (16.0 - p.leg_r.knee) * k;
        p.leg_l.foot += (14.0 + 15.0 * toes) * k;
        p.leg_r.foot += (14.0 - 15.0 * toes) * k;
        // One ankle over the other while it leans back.
        p.leg_r.side += -9.0 * back(t);
        p.leg_l.side += -4.0 * back(t);
        p.leg_r.knee -= 14.0 * back(t);
        p.arm_l.elbow += 6.0 * back(t);
        p.tail += Tail { sway: 18.0 * wave(t, ROUND, 9, 0.1) * tail(t), curl: 12.0 * wave(t, ROUND, 5, 0.3) * (0.3 * (1.0 - quiet) + 0.7 * tail(t)), ..Tail::default() };
        p
    });
    drift(&mut f.pose, t, ROUND, 71, 0.6 - 0.4 * quiet);
    rests(&mut f, quiet);
    f.hands = propped(ctx, 1.0);
    for (k, h) in f.hands.iter_mut().enumerate() {
        h.pos += vec3(if k == 0 { -0.05 } else { 0.05 }, 0.0, -0.17) * back(t);
    }
    // A hand before the yawn.
    let mouth = hand(ctx, 1, Space::Head, vec3(0.02, -0.06, 0.25), vec3(-0.75, 0.55, 0.1), vec3(0.0, 0.1, -1.0), vec3(0.7, -0.7, 0.1));
    f.hands[1] = Hand { hold: 1.0 - k * window(t, 25.2, 28.5, 0.5), ..f.hands[1] };
    if yawn(t) > 0.0 && t > 25.7 && t < 28.0 {
        f.hand_space[1] = Space::Head;
        f.hands[1] = mouth.held(k * window(t, 25.7, 28.0, 0.45));
    }
    let y = yawn(t);
    f.face = Face { jaw: 0.75 * y, wide: 0.0, ..Face::default() }.smile(0.55 * (1.0 - y)).grin(0.4 * kick(t)).brows(0.15 + 0.35 * under(t) + 0.4 * y).blink(blinks(t, ROUND, 9, 37)).blink(0.95 * smooth((y - 0.4) / 0.4)).blink(0.45 * back(t));
    f.face = f.face.ears(0.3 * y, 0.0, 0.2 * under(t));
    f.face.ear_back_r += 0.3 * window(t, 17.2, 17.5, 0.11);
    breathe(&mut f.pose, &mut f.face, breath(t, ROUND, 8), 1.1);
    let you = you(ctx);
    let down = vec3(-0.35, -0.5, 0.9);
    let at = glances(t, ROUND, &[(0.0, you), (3.0, vec3(-3.0, 1.0, 4.0)), (5.9, down), (8.4, you), (10.3, down), (12.0, you), (14.0, vec3(0.6, 3.0, 4.0)), (18.0, vec3(3.0, 1.2, 4.0)), (21.0, you), (29.0, vec3(-2.0, 0.7, 4.0)), (31.0, you)]);
    f.look = Look { at, eyes: 1.0, head: 0.55 - 0.3 * under(t) - 0.4 * y, ..Look::default() };
    f
}

/// Asleep where it sits: the head goes down by nods, breath gets long; ears twitch in a dream.
pub fn asleep(ctx: &Ctx, t: f32, room: f32) -> Frame {
    let mut f = sitting(ctx, 0.0, room, 0.0);
    let deep = Ease::InOut.over(t, 1.0, 7.0);
    // Nearly off, and up again, twice.
    let nod = Ease::In.over(t, 1.6, 2.6) * (1.0 - Ease::Out.over(t, 2.6, 2.95)) * 0.5 + Ease::In.over(t, 3.6, 4.8) * (1.0 - Ease::Out.over(t, 4.8, 5.15)) * 0.7;
    let gone = (Ease::InOut.over(t, 5.6, 7.6) + nod).min(1.0);
    let air = breath(t, 5.2, 1);
    f.pose = f.pose.torso(j(13.0, 0.0, 5.0) * gone).gaze(j(27.0, 4.0, 11.0) * gone + j(-3.0, 0.0, 0.0) * air * deep);
    f.pose.arm_l.shrug -= 10.0 * deep;
    f.pose.arm_r.shrug -= 10.0 * deep;
    f.pose.leg_l.knee += 2.0 * (t * 0.7).sin() * (1.0 - deep);
    f.face = Face::default().smile(0.25).blink(blink_at(t, 0.6)).blink(Ease::InOut.over(t, 1.0, 2.2) * (1.0 - 0.7 * window(t, 2.55, 3.4, 0.15)) * (1.0 - 0.5 * window(t, 4.75, 5.5, 0.15)));
    f.face.jaw = 0.10 * deep * (1.0 - air);
    let dream = (t / 13.0).fract() * 13.0;
    f.face = f.face.ears(0.0, 0.35 * deep, 0.0);
    f.face.ear_back_l += 0.5 * window(dream, 9.0, 9.3, 0.1) * deep;
    f.face.ear_back_r += 0.4 * window(dream, 9.5, 9.75, 0.1) * deep;
    breathe(&mut f.pose, &mut f.face, air, 1.0 + 0.9 * deep);
    f.look = Look { at: vec3(-0.2, 0.0, 1.6), eyes: 1.0 - deep, head: 0.3 * (1.0 - deep), ..Look::default() };
    rests(&mut f, deep);
    f
}

/// From the edge onto its feet: a push of the hands, legs drawn up under it.
pub fn gets_up(ctx: &Ctx, t: f32, room: f32) -> Frame {
    let mut f = Frame::new(ctx);
    const PUSH: f32 = 0.26;
    const FEET: f32 = 0.52;
    // The feet hang before it until the hips are up. Held under them any sooner they have no room there, and the legs fold into a knot.
    const HELD: [f32; 2] = [0.46, 0.62];
    f.root = Root::at(Vec3::ZERO, track(t, &[(0.1, SIT, Ease::Hold), (FEET, FRONT, Ease::InOut)]));
    f.feet = ctx.stand(&Root::at(Vec3::ZERO, FRONT));
    for g in &mut f.feet {
        g.hold = Ease::InOut.over(t, HELD[0], HELD[1]);
        g.pos.y += 0.07 * (1.0 - Ease::In.over(t, PUSH + 0.1, HELD[1] + 0.04));
        g.roll = 20.0 * (1.0 - Ease::InOut.over(t, PUSH, FEET));
    }
    f.pose = overlap(t, Lag::default().times(0.7), |t| {
        let mut push = seated(ctx, room);
        push = push.torso(j(20.0, 0.0, 0.0)).gaze(j(-6.0, 0.0, 0.0));
        (push.leg_l.knee, push.leg_r.knee) = (push.leg_l.knee + 14.0, push.leg_r.knee + 18.0);
        let mut squat = easy();
        squat.hips = vec3(0.0, -0.40, -0.06);
        squat = squat.torso(j(36.0, 0.0, 0.0)).gaze(j(-24.0, 0.0, 0.0));
        squat = squat.arms(Arm { fwd: 30.0, side: 28.0, elbow: 40.0, fingers: Fingers::OPEN, ..Arm::default() });
        // (As they are once they stand there.)
        let under = Leg { fwd: 76.0, knee: 110.0, ..Leg::default() };
        (squat.leg_l, squat.leg_r) = (under, under);
        track(t, &[(0.0, seated(ctx, room), Ease::Hold), (PUSH, push, Ease::InOut), (FEET, squat, Ease::InOut), (UP - 0.05, easy(), Ease::InOut)])
    });
    f.hands = propped(ctx, 1.0 - Ease::InOut.over(t, PUSH + 0.05, FEET));
    f.look = Look { at: you(ctx), eyes: 1.0, head: 0.5, ..Look::default() };
    f.face = Face::default().smile(0.35);
    f
}

/// Seconds a step takes while it pushes, and how far a step goes, hip heights.
pub const HEAVE: f32 = 0.68;
pub const HEAVED: f32 = 0.19;
/// How far it has pushed after so long.
pub fn pushed(t: f32) -> f32 {
    let x = t.max(0.0) / HEAVE;
    let n = x.floor();
    HEAVED * (n + Ease::InOut.over(x - n, 0.30, 0.92))
}
/// Hands on a window's side `arm` ahead, feet working. It stops where `until` says it has pushed enough, seconds.
pub fn pushing(ctx: &Ctx, t: f32, dir: f32, arm: f32) -> Frame {
    let mut f = Frame::new(ctx);
    let yaw = -84.0 * dir;
    f.root = Root::at(Vec3::ZERO, yaw);
    let x = t / HEAVE;
    let n = x.floor();
    let u = x - n;
    let gone = pushed(t);
    let flat = ctx.feet(&f.root, 0.75, 6.0);
    // Where the foot of step n comes down, along the way, against where the body is now.
    let place = |n: f32| if n < 0.0 { HEAVED * n.max(-2.0) - 0.10 } else { HEAVED * (n + 1.0) - 0.30 } - gone;
    let on = |k: usize, along: f32| flat[k].moved(along, 0.0, 0.0);
    let k = n as usize % 2;
    f.feet[k] = on(k, place(n - 2.0)).mix(on(k, place(n)), Ease::InOut.over(u, 0.02, 0.34));
    f.feet[k].pos.y += 0.10 * window(u, 0.02, 0.34, 0.15);
    f.feet[k].roll = 24.0 * window(u, 0.0, 0.3, 0.12);
    f.feet[1 - k] = on(1 - k, place(n - 1.0));
    // The heel behind rises as it drives.
    f.feet[1 - k].roll = 30.0 * Ease::InOut.over(u, 0.25, 0.85) * (1.0 - smooth((u - 0.93) / 0.07));
    f.feet[1 - k].roll += 24.0 * smooth((u - 0.93) / 0.07);
    let drive = window(u, 0.22, 0.95, 0.28);
    f.pose = easy();
    f.pose.hips = vec3(0.0, -0.17 + 0.035 * drive, 0.04 + 0.05 * drive);
    f.pose.pelvis = j(20.0, 0.0, 0.0);
    f.pose = f.pose.torso(j(27.0 + 7.0 * drive, 6.0 * (n * PI).cos() * drive, 0.0)).gaze(j(-32.0 + 22.0 * drive, 0.0, 0.0));
    f.pose = f.pose.arms(Arm { shrug: 6.0, fwd: 78.0, side: 4.0, elbow: 24.0, ..Arm::default() });
    f.pose.tail = Tail { lift: 18.0, sway: 26.0 * (x * PI).sin(), curl: 10.0, ..Tail::default() };
    for k in 0..2 {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let at = f.root.point(vec3(s * 0.12, ctx.body.shoulders - 0.24 - 0.03 * k as f32, arm - 0.015));
        f.hands[k] = hand_at(ctx, k, Space::Root, vec3(s * 0.12, ctx.body.shoulders - 0.24 - 0.03 * k as f32, arm - 0.015), vec3(s * 0.25, 1.0, 0.15), vec3(0.0, 0.0, 1.0), vec3(s * 0.8, -0.6, 0.0));
        f.hands[k].pos = at;
        f.hand_space[k] = Space::Stage;
        f.hands[k].fingers = f.root.rot() * f.hands[k].fingers;
        f.hands[k].palm = f.root.rot() * f.hands[k].palm;
    }
    f.pose.arm_l.fingers = Fingers { spread: 0.6, ..fingers(-0.08) };
    f.pose.arm_r.fingers = f.pose.arm_l.fingers;
    f.look = Look { at: f.root.point(vec3(0.0, 1.2, 2.0)), eyes: 1.0, head: 0.3, ..Look::default() };
    f.face = Face { angry: 0.25 * drive, squint: 0.7 * drive, cheek_puff: 0.7 * (1.0 - drive), jaw: 0.0, ..Face::default() }.grin(0.5 * drive).blink(0.5 * drive).ears(0.5, 0.0, 0.0);
    f
}

/// Held up by the scruff or by a hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Scruff,
    HandL,
    HandR,
    /// By both hands, which hold on themselves.
    Both,
}
/// 1 where its arms do not reach over its head.
fn short(ctx: &Ctx) -> f32 {
    let b = &ctx.body;
    1.0 - span(b.shoulders + 0.95 * b.arm - b.top, 0.02, 0.16)
}
impl Held {
    /// Where on the body, round the hips' middle in the character's axes: it swings about this.
    pub fn at(self, ctx: &Ctx) -> Vec3 {
        let b = &ctx.body;
        match self {
            Held::Scruff => vec3(0.0, b.shoulders + 0.08, -0.07),
            Held::HandL => vec3(-b.shoulder_half + 0.02, b.shoulders + 1.2 * b.arm, 0.03),
            Held::HandR => vec3(b.shoulder_half - 0.02, b.shoulders + 1.2 * b.arm, 0.03),
            // Over its head; arms too short for that hold on in front of the face.
            Held::Both => {
                let (long, face) = (0.95 * b.arm, 0.5 * (b.top - b.shoulders) + 0.10);
                let z = 0.08 + (face - 0.08) * short(ctx);
                vec3(0.0, b.shoulders + (long * long - (z - 0.08) * (z - 0.08)).max(0.04 * long).sqrt(), z)
            }
        }
    }
    /// The slant, degrees, at which it hangs still: with its middle under its hand.
    pub fn rest(self, ctx: &Ctx) -> f32 {
        let at = self.at(ctx);
        match self {
            Held::HandL | Held::HandR => (-at.x / (at.y - 0.95).max(0.3)).atan().to_degrees(),
            _ => 0.0,
        }
    }
}
/// Hanging from the pointer: `tilt` degrees to the picture's left, `swing` how fast that changes (degrees a second).
pub fn carried(ctx: &Ctx, t: f32, held: Held, tilt: f32, swing: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root { lean: tilt, ..Root::at(Vec3::ZERO, -6.0) };
    f.feet.iter_mut().for_each(|g| g.hold = 0.0);
    let late = (swing * 0.05).clamp(-16.0, 16.0);
    let kick = window(t, 0.05, 1.5, 0.35);
    let (s, c) = (t * 2.3 * TAU).sin_cos();
    f.pose = easy();
    f.pose.hips = Vec3::ZERO;
    f.pose = f.pose.torso(j(9.0, 0.0, -0.5 * late));
    f.pose.leg_l = Leg { fwd: 34.0 + 16.0 * s * kick, side: 5.0 + 0.5 * late, out: 6.0, knee: 42.0 - 14.0 * c * kick, foot: -24.0 };
    f.pose.leg_r = Leg { fwd: 28.0 - 16.0 * s * kick, side: 5.0 - 0.5 * late, out: 6.0, knee: 48.0 + 14.0 * c * kick, foot: -24.0 };
    let paw = Arm { shrug: 16.0, fwd: 44.0, side: 12.0, twist: 26.0, elbow: 82.0, wrist: 42.0, fingers: Fingers::RELAXED, ..Arm::default() };
    f.pose = f.pose.arms(paw);
    f.pose.arm_l.side += 0.8 * late + 22.0 * s * kick;
    f.pose.arm_r.side -= 0.8 * late + 22.0 * s * kick;
    f.pose.tail = Tail { lift: -12.0, curl: 46.0, sway: 16.0 * (t * 1.1).sin() + late, ..Tail::default() };
    f.pose = f.pose.gaze(j(6.0, 0.0, -0.6 * late));
    if held != Held::Scruff {
        let k = usize::from(held == Held::HandR);
        let up = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        *up = Arm { shrug: 26.0, fwd: 40.0, side: 160.0, elbow: 6.0, fingers: Fingers::FIST, ..Arm::default() };
        let s = if k == 0 { 1.0 } else { -1.0 };
        f.pose = f.pose.torso(j(-4.0, 0.0, 9.0 * s)).gaze(j(0.0, 0.0, -6.0 * s));
    }
    // What is this? Up at the hand, then at you: put me down, please.
    let up = window(t, 0.1, 1.3, 0.2);
    let bored = Ease::InOut.over(t, 5.0, 6.0);
    f.look = Look { at: you(ctx).lerp(vec3(0.0, 4.0, 2.0), up), eyes: 1.0, head: 0.5, ..Look::default() };
    f.face = Face { wide: 0.7 * window(t, 0.0, 1.2, 0.15), jaw: 0.25 * window(t, 0.0, 0.7, 0.12), ..Face::default() }.smile(0.3 - 0.3 * bored).blink(blinks(t, 9.0, 3, 6)).blink(0.35 * bored).ears(0.2 + 0.3 * bored, 0.0, 0.0).brows(0.4 * (1.0 - bored));
    breathe(&mut f.pose, &mut f.face, breath(t, 8.0, 3), 1.0);
    f
}

/// A jump at the pointer: it has seen it, crouches, wiggles, and is about to go. `to`: where that is, seen from the place under it.
pub const EYES: f32 = 2.3;
pub fn eyes_it(ctx: &Ctx, t: f32, to: Vec3) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 1.15, 10.0);
    let down = Ease::InOut.over(t, 0.55, 1.15);
    let wiggle = window(t, 1.15, EYES - 0.12, 0.2);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut low = easy();
        low.hips = vec3(0.0, -0.30, -0.14);
        low = low.torso(j(46.0, 0.0, 0.0)).gaze(j(-34.0, 0.0, 0.0));
        low = low.arms(Arm { fwd: 8.0, side: 16.0, elbow: 58.0, wrist: -10.0, fingers: Fingers::RELAXED, ..Arm::default() });
        low.tail = Tail { lift: 42.0, curl: 18.0, ..Tail::default() };
        track(t, &[(0.0, easy(), Ease::Linear), (0.55, easy(), Ease::Hold), (1.15, low, Ease::InOut)])
    });
    // The hips go from side to side, quicker and quicker, the tail behind them.
    let s = ((t - 1.15).max(0.0).powf(1.25) * 2.7 * TAU).sin() * wiggle;
    f.pose.hips.x += 0.075 * s;
    f.pose.pelvis.lean += 9.0 * s;
    f.pose.pelvis.yaw += 5.0 * s;
    f.pose.tail.side += 26.0 * s;
    f.pose.tail.sway *= 1.0 - down;
    // First only the eyes, then the head, and the ears turn to it.
    let saw = Ease::Out.over(t, 0.0, 0.18);
    let head = Ease::InOut.over(t, 0.16, 0.5);
    f.look = Look { at: you(ctx).lerp(to, saw), eyes: 1.0, head: 0.85 * head, ..Look::default() };
    f.face = Face { wide: 0.45 * saw, pupils: 0.55 * down, ..Face::default() }.ears(0.0, 0.0, 0.5 * head).smile(0.35 * down).brows(0.3 * saw * (1.0 - down));
    f
}

/// Off the ground after so long; the arms reach up for it from there on.
pub const OFF: f32 = 0.20;
/// Up at the pointer: `air` seconds from the ground to where its hands have it.
pub fn pounces(ctx: &Ctx, t: f32, air: f32, dir: f32, to: Vec3) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT - 14.0 * dir * Ease::InOut.over(t, 0.0, OFF));
    let x = span(t, OFF, OFF + air);
    let flat = ctx.feet(&f.root, 1.15, 10.0);
    f.feet = [0, 1].map(|k| {
        let mut g = flat[k];
        g.roll = 50.0 * Ease::In.over(t, 0.04, OFF);
        // In the air the legs hang from the hips.
        g.hold = 1.0 - smooth(x / 0.18);
        g
    });
    f.pose = overlap(t, Lag::default(), |t| {
        let x = span(t, OFF, OFF + air);
        let mut low = easy();
        low.hips = vec3(0.0, -0.30, -0.14);
        low = low.torso(j(46.0, 0.0, 0.0)).gaze(j(-34.0, 0.0, 0.0)).arms(Arm { fwd: -34.0, side: 20.0, elbow: 24.0, fingers: Fingers::RELAXED, ..Arm::default() });
        let mut long = easy();
        long = long.torso(j(-7.0, 0.0, 0.0)).gaze(j(-22.0, 0.0, 0.0)).arms(Arm { shrug: 22.0, fwd: 150.0, side: 14.0, elbow: 14.0, wrist: -14.0, fingers: Fingers::OPEN, ..Arm::default() });
        let mut p = low.mix(long, Ease::Out.over(t, 0.03, OFF + 0.45 * air));
        p.tail = Tail { lift: 20.0 - 46.0 * x, curl: 10.0, ..Tail::default() };
        p.leg_l = Leg { fwd: -14.0 + 40.0 * x, side: 4.0, out: 4.0, knee: 20.0 + 30.0 * x, foot: -34.0 };
        p.leg_r = Leg { fwd: 6.0 + 14.0 * x, side: 4.0, out: 4.0, knee: 34.0 - 8.0 * x, foot: -34.0 };
        p
    });
    f.look = Look { at: to, eyes: 1.0, head: 0.7, ..Look::default() };
    f.face = Face { wide: 0.6, pupils: 0.5, jaw: 0.22 * smooth(x), ..Face::default() }.ears(0.15, 0.0, 0.4).smile(0.4);
    f
}

/// Hanging from the pointer by its own hands: `tilt` and `swing` as in [`carried`], `slips` 0 to 1 as it can hold on no longer.
/// `arrow`: half as wide as what it holds on to, hip heights.
pub fn hangs(ctx: &Ctx, t: f32, held: Held, tilt: f32, swing: f32, slips: f32, arrow: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.root = Root { lean: tilt, ..Root::at(Vec3::ZERO, FRONT) };
    f.feet.iter_mut().for_each(|g| g.hold = 0.0);
    let late = (swing * 0.06).clamp(-22.0, 22.0);
    // It kicks as it gets there, a little now and then, and hard when its hands slip.
    let kick = (window(t, -0.2, 1.3, 0.4) + 0.35 * window((t - 2.6).rem_euclid(3.4), 0.0, 1.2, 0.3)).max(slips);
    let (s, c) = (t * (1.7 + 0.9 * slips) * TAU).sin_cos();
    f.pose = easy();
    f.pose.hips = Vec3::ZERO;
    f.pose = f.pose.torso(j(-5.0, 0.0, -0.35 * late));
    f.pose.leg_l = Leg { fwd: 8.0 + 30.0 * s * kick, side: 5.0 + 0.7 * late, out: 6.0, knee: 26.0 - 20.0 * c * kick, foot: -30.0 };
    f.pose.leg_r = Leg { fwd: 14.0 - 30.0 * s * kick, side: 5.0 - 0.7 * late, out: 6.0, knee: 34.0 + 20.0 * c * kick, foot: -30.0 };
    f.pose.tail = Tail { lift: -8.0, curl: 30.0, sway: 14.0 * (t * 1.3).sin() + 1.4 * late, ..Tail::default() };
    let at = held.at(ctx);
    for k in 0..2 {
        let side = if k == 0 { -1.0 } else { 1.0 };
        let holds = match held {
            Held::HandL => k == 0,
            Held::HandR => k == 1,
            _ => true,
        };
        let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
        if !holds {
            // The other one is held out for balance, and reaches up again now and then.
            let tries = window(t.rem_euclid(3.0), 0.9, 1.9, 0.3);
            *arm = Arm { shrug: 4.0, fwd: 26.0, side: 34.0 + 12.0 * s * kick - 0.8 * late * side, elbow: 52.0, wrist: -8.0, fingers: Fingers::RELAXED, ..Arm::default() }
                .mix(Arm { shrug: 18.0, fwd: 112.0, side: 34.0, elbow: 58.0, fingers: Fingers::OPEN, ..Arm::default() }, tries);
            continue;
        }
        *arm = Arm { shrug: 28.0, fwd: 150.0, side: 20.0, elbow: 12.0, fingers: Fingers::FIST, ..Arm::default() };
        // One a little over the other, both round it.
        let two = f32::from(held == Held::Both);
        let to = at + vec3(two * side * (0.35 * arrow + 0.015), two * side * -0.03 - 0.03 * slips * (t * 11.0 + k as f32 * 2.0).sin().abs(), 0.0);
        // (From the hips, which lean with it: its hands stay where they hold on, however it swings.)
        f.hands[k] = hand_at(ctx, k, Space::Hips, to - Vec3::Y, vec3(0.15 * -side, 1.0, 0.1), vec3(-side, 0.0, -0.25), vec3(side, -0.4, 0.2)).held(1.0);
        f.hand_space[k] = Space::Hips;
    }
    // Up at its hands, then at you: look where I am.
    let up = window(t, -0.2, 0.9, 0.25).max(window(t.rem_euclid(4.2), 2.4, 3.4, 0.3)).max(slips);
    f.look = Look { at: you(ctx).lerp(vec3(at.x, at.y + 0.6, 1.6), up), eyes: 1.0, head: 0.55, ..Look::default() };
    f.pose = f.pose.gaze(j(-4.0 - 16.0 * f32::from(held == Held::Both) * short(ctx), 0.0, -0.5 * late));
    f.face = Face { wide: 0.35 + 0.55 * slips, jaw: 0.25 * window(t, 0.0, 0.8, 0.2) + 0.3 * slips, ..Face::default() }
        .smile(0.6 * (1.0 - slips))
        .grin(0.5 * window(t, 0.3, 2.4, 0.3) * (1.0 - slips))
        .blink(blinks(t.rem_euclid(9.0), 9.0, 3, 6) * (1.0 - slips))
        .ears(0.25 * slips, 0.0, 0.3)
        .brows(0.4 + 0.3 * slips);
    breathe(&mut f.pose, &mut f.face, breath(t.rem_euclid(8.0), 8.0, 3), 1.0);
    f
}

/// How it takes what became of that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// It let go by itself: hands on its hips, chin up.
    Proud,
    /// Shaken off: its arms crossed, a look up at you, and away.
    Huffy,
    /// Missed: it looks at its hands, then as if nothing had been.
    Missed,
    /// Seen as it put something elsewhere; and what it held was taken from it.
    Caught,
    Startled,
}
pub fn mood_secs(m: Mood) -> f32 {
    match m {
        Mood::Missed => 3.0,
        Mood::Caught => crate::tricks::CAUGHT,
        Mood::Startled => crate::tricks::STARTLED,
        _ => 3.4,
    }
}
pub fn takes_it(ctx: &Ctx, t: f32, mood: Mood) -> Frame {
    match mood {
        Mood::Caught => return crate::tricks::caught(ctx, t),
        Mood::Startled => return crate::tricks::startled(ctx, t),
        _ => {}
    }
    let mut f = Frame::new(ctx);
    f.root = Root::at(Vec3::ZERO, FRONT);
    f.feet = ctx.feet(&f.root, 1.05, 12.0);
    let len = mood_secs(mood);
    // (Its hands it looks at only for a moment.)
    let until = if mood == Mood::Missed { 1.9 } else { len };
    let on = Ease::InOut.over(t, 0.1, 0.55) * (1.0 - Ease::InOut.over(t, until - 0.5, until));
    f.pose = easy();
    breathe(&mut f.pose, &mut f.face, breath(t, 6.0, 2), 1.0);
    let b = &ctx.body;
    let both = |f: &mut Frame, at: &dyn Fn(f32) -> [Vec3; 3], fingers: Fingers, bend: Arm| {
        for k in 0..2 {
            let s = if k == 0 { -1.0 } else { 1.0 };
            let [pos, point, palm] = at(s);
            f.hands[k] = hand_at(ctx, k, Space::Hips, pos, point, palm, vec3(s, -0.1, -0.5)).held(on);
            f.hand_space[k] = Space::Hips;
            let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
            *arm = arm.mix(Arm { fingers, ..bend }, on);
        }
    };
    match mood {
        Mood::Proud => {
            both(&mut f, &|s| [vec3(s * (b.waist_side + 0.05), 0.07, 0.04), vec3(-s * 0.2, -0.5, 0.8), vec3(-s, 0.0, 0.0)], Fingers::RELAXED, Arm { fwd: -10.0, side: 42.0, elbow: 82.0, ..Arm::default() });
            f.pose = f.pose.torso(j(-7.0 * on, 0.0, 0.0)).gaze(j(-7.0 * on, 6.0 * on, 0.0));
            f.pose.tail = f.pose.tail.mix(Tail { lift: 46.0, curl: 20.0, sway: 26.0 * (t * 1.6 * TAU).sin(), ..Tail::default() }, on);
            f.face = f.face.smile(0.75 * on).blink(0.85 * window(t, 0.8, 2.0, 0.2)).ears(0.0, 0.0, 0.5 * on);
            f.look = Look { at: you(ctx), eyes: 1.0, head: 0.3, ..Look::default() };
        }
        Mood::Huffy => {
            // Up at you first, then away with the nose in the air.
            let away = Ease::InOut.over(t, 1.2, 1.6) * (1.0 - Ease::InOut.over(t, len - 0.6, len - 0.1));
            let front = b.chest_front + 0.055;
            f.pose = f.pose.torso(j(-3.0 * on, 5.0 * away, 0.0)).gaze(j(-8.0 * away, 34.0 * away, 0.0));
            for k in 0..2 {
                let s = if k == 0 { -1.0 } else { 1.0 };
                let pos = vec3(-s * 0.10, -0.10 + 0.045 * s, front + 0.02 * s);
                f.hands[k] = hand_at(ctx, k, Space::Chest, pos, vec3(-s, 0.12, 0.1), vec3(0.0, 0.1, -1.0), vec3(s, -0.6, 0.2)).held(on);
                f.hand_space[k] = Space::Chest;
                let arm = if k == 0 { &mut f.pose.arm_l } else { &mut f.pose.arm_r };
                *arm = arm.mix(Arm { fwd: 34.0, side: 8.0, twist: 50.0, elbow: 96.0, fingers: Fingers::RELAXED, ..Arm::default() }, on);
            }
            let flick = window(t, 1.3, 2.6, 0.15) * (t * 3.0 * TAU).sin();
            f.pose.tail = f.pose.tail.mix(Tail { lift: 14.0, curl: 10.0, side: 30.0 * flick, ..Tail::default() }, on);
            f.face = f.face.ears(0.7 * on, 0.0, 0.0).blink(0.35 * on).blink(window(t, 1.35, 2.5, 0.12)).brows(-0.5 * on);
            f.look = Look { at: you(ctx).lerp(vec3(-3.0, b.eyes + 1.2, 3.0), away), eyes: 1.0 - 0.4 * away, head: 0.5, ..Look::default() };
        }
        Mood::Missed => {
            let looks = window(t, 0.15, 1.5, 0.25);
            both(&mut f, &|s| [vec3(s * 0.13, 0.30, b.chest_front + 0.24), vec3(-s * 0.35, 0.35, 1.0), vec3(-s * 0.2, 0.9, -0.3)], Fingers::OPEN, Arm { fwd: 40.0, side: 10.0, elbow: 80.0, ..Arm::default() });
            f.pose = f.pose.torso(j(6.0 * looks, 0.0, 0.0)).gaze(j(16.0 * looks, 0.0, 6.0 * looks));
            let away = window(t, 1.5, 2.6, 0.2);
            f.pose = f.pose.gaze(j(-4.0 * away, -24.0 * away, 0.0));
            f.pose.tail = f.pose.tail.mix(Tail { lift: -14.0, curl: 24.0, ..Tail::default() }, on);
            f.face = f.face.ears(0.4 * looks, 0.0, 0.0).brows(0.6 * looks).smile(0.35 * away).blink(blinks(t, len, 2, 7));
            f.look = Look { at: vec3(0.0, b.eyes - 0.6, 0.9).lerp(vec3(3.0, b.eyes + 0.3, 3.0), away), eyes: 1.0, head: 0.6, ..Look::default() };
        }
        Mood::Caught | Mood::Startled => {}
    }
    f
}

/// Keeping its balance on something that moves: laid over whatever it does. `k` how hard, + thrown to the picture's right.
pub fn balance(f: &mut Frame, k: f32, t: f32, feet: bool) {
    let a = k.abs().min(1.0);
    if a < 0.004 {
        return;
    }
    let s = k.clamp(-1.0, 1.0);
    let wave = (t * 2.6 * TAU).sin();
    // Own left is the picture's right: thrown there, the trunk leans there and the arms go out.
    f.pose = f.pose.torso(j(3.0 * a, 0.0, -21.0 * s)).gaze(j(0.0, 0.0, 11.0 * s));
    f.pose.hips.x += if feet { 0.05 * s } else { 0.0 };
    f.pose.hips.y -= if feet { 0.05 * a } else { 0.0 };
    f.pose.arm_l = f.pose.arm_l.mix(Arm { shrug: 12.0, fwd: 14.0, side: 74.0 + 18.0 * wave, elbow: 22.0, wrist: -12.0, fingers: Fingers::OPEN, ..Arm::default() }, a * 0.85);
    f.pose.arm_r = f.pose.arm_r.mix(Arm { shrug: 12.0, fwd: 14.0, side: 74.0 - 18.0 * wave, elbow: 22.0, wrist: -12.0, fingers: Fingers::OPEN, ..Arm::default() }, a * 0.85);
    f.hands.iter_mut().for_each(|h| h.hold *= 1.0 - if feet { a } else { 0.0 });
    f.face.wide = f.face.wide.max(0.8 * a);
    f.face.jaw = f.face.jaw.max(0.25 * a);
}

/// Where a foot is between two stands: it is lifted and set down, never drawn over the ground, one after the other.
pub fn restep(was: &Frame, now: &mut Frame, x: f32) {
    for k in 0..2 {
        let (a, b) = (was.feet[k], now.feet[k]);
        if a.hold < 0.5 || b.hold < 0.5 {
            now.feet[k] = a.mix(b, smooth(x));
            continue;
        }
        let far = vec3(a.pos.x - b.pos.x, 0.0, a.pos.z - b.pos.z).length() + (a.yaw - b.yaw).abs() / 260.0;
        let u = span(x, 0.42 * k as f32, 0.58 + 0.42 * k as f32);
        let mut f = a.mix(b, Ease::InOut.at(u));
        if far > 0.012 {
            f.pos.y += (0.02 + 0.10 * far.min(0.5)) * (u * PI).sin();
        }
        now.feet[k] = f;
    }
}
