//! There is a red dot on the floor. It stalks it, tail and all, and pounces: got it! It has not got it. Where there is a pointer the
//! dot is that, and all of it goes by what the pointer does ([`Chase`]).
use super::common::*;
use super::kit::*;
use super::recycled;
use crate::chase::{BACK, Game, JUMP as LEAP};
use crate::frame::Light;
use std::f32::consts::{PI, TAU};

const INTRO: f32 = 7.4;
const IDLE: f32 = 15.0;
pub(super) const ACT: Act = Act { id: "red-dot", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Dot, still: Still { at: 2.75, x: 0.0, low: -0.22, high: 1.5 }, intro, idle };
const BACK_THERE: Root = Root { pos: vec3(0.06, 0.0, -0.42), yaw: -4.0, pitch: 0.0, lean: 0.0, stretch: 0.0, size: 0.0 };
const HERE: Root = Root { pos: vec3(0.01, 0.0, -0.06), yaw: 6.0, pitch: 0.0, lean: 0.0, stretch: 0.0, size: 0.0 };
const WAY: Way = Way {
    gait: Gait { step: 0.52, ..Gait::WALK },
    start: -0.72,
    steps: 4,
    left: true,
    from: vec3(1.25, 0.0, -1.60),
    via: vec3(0.20, 0.0, -1.25),
    to: BACK_THERE,
    stride: 0.60,
    turns: 0.55,
};
/// It is seen; down; the wind-up; the jump, and the landing; the look; there it is; and that hand.
const SEES: f32 = 1.10;
const DOWN: f32 = 1.70;
const JUMP: f32 = 3.15;
const LANDS: f32 = 3.50;
const PEEKS: f32 = 4.55;
const THERE: f32 = 5.20;
const SLAP: f32 = 6.20;

fn stance(ctx: &Ctx) -> [Foot; 2] {
    ctx.feet(&WAY.to, 1.0, 7.0)
}
/// Squat on its toes, the feet apart.
fn squat_feet(ctx: &Ctx, r: &Root) -> [Foot; 2] {
    let [a, b] = ctx.feet(r, 1.35, 16.0);
    [a, b.moved(-0.07, 0.0, 4.0)].map(|f| Foot { roll: 36.0, knee_out: 10.0, ..f })
}
/// How far down its hips go: for these legs.
fn deep(ctx: &Ctx) -> f32 {
    // Knees that are bent as they stand have less left.
    -(0.60 - 0.0045 * ctx.knee_at_rest().min(60.0)) * (ctx.body.thigh + ctx.body.shin) / 0.8945
}
/// Between its hands, on the floor before it.
fn spot(r: &Root) -> Vec3 {
    r.point(vec3(0.0, 0.0, 0.40))
}

/// Where the dot is: floor or fur, and how bright.
fn dot(f: &mut Frame, at: Vec3, glow: f32, t: f32) {
    if glow <= 0.01 {
        return;
    }
    let k = glow * (0.92 + 0.08 * (t * 37.0).sin());
    let red = vec3(1.0, 0.09, 0.07);
    f.fx.push(Fx::Ground(Decal { at: vec3(at.x, 0.004, at.z), radius: 0.050, color: red.extend(0.75 * k * (1.0 - smooth((at.y - 0.02) / 0.03))), add: 0.9, mark: Mark::Glow, grow: 1.0, line: 1.0, ..Decal::default() }));
    f.fx.push(Fx::Sprite(sprite(Anchor::At(at + vec3(0.0, 0.012, 0.012)), 0.040, vec4(1.0, 0.75, 0.70, 0.95 * k), Dot::Soft)));
    f.fx.push(Fx::Sprite(sprite(Anchor::At(at + vec3(0.0, 0.012, 0.010)), 0.105, red.extend(0.85 * k), Dot::Soft)));
}
/// Jittery, as from somebody's hand.
fn shaky(t: f32) -> Vec3 {
    vec3((t * 9.1).sin() + 0.6 * (t * 14.3).sin(), 0.0, (t * 7.7).sin() + 0.5 * (t * 16.1).cos()) * 0.008
}

/// Low behind its front paws, chin up, everything in the tail.
fn stalks(ctx: &Ctx, s: f32) -> Pose {
    let mut p = Pose { hips: vec3(0.030 * s, 0.86 * deep(ctx), -0.10), ..Pose::default() };
    p.pelvis = j(38.0, 0.0, -6.0 * s);
    p = p.torso(j(56.0, 0.0, 3.0 * s));
    p.neck = j(-37.0, 0.0, 0.0);
    p.head = j(-45.0, 0.0, 0.0);
    p.arm_l = Arm { shrug: 14.0, fwd: 70.0, elbow: 30.0, fingers: PAW, ..Arm::default() };
    p.arm_r = p.arm_l;
    // Low and long behind it, as a cat's; only the tip gives it away.
    p.tail = Tail { side: 24.0 * s, lift: 8.0, ..Tail::trails(0.0) }.tip(0.0, 34.0 * s);
    p
}
const PAW: Fingers = Fingers { thumb: 0.15, index: 0.18, middle: 0.18, ring: 0.18, little: 0.2, spread: 0.25 };
/// Both hands on it.
fn holds(ctx: &Ctx) -> Pose {
    let mut p = Pose { hips: vec3(0.0, deep(ctx), -0.05), ..Pose::default() };
    p.pelvis = j(36.0, 0.0, 0.0);
    p = p.torso(j(60.0, 0.0, 0.0));
    p.neck = j(-37.0, 0.0, 0.0);
    p.head = j(-41.0, 0.0, 0.0);
    p.arm_l = Arm { shrug: 12.0, fwd: 62.0, elbow: 26.0, fingers: PAW, ..Arm::default() };
    p.arm_r = p.arm_l;
    p.tail = Tail { lift: -8.0, ..Tail::low_s(0.9) };
    p
}
/// A paw flat on its own nose; at 0 a little before it.
fn palm_on_nose(ctx: &Ctx, on: f32) -> Hand {
    let n = ctx.nose();
    let h = hand_at(ctx, 1, Space::Head, n + vec3(0.035, -0.045, 0.040 + 0.16 * (1.0 - on)), vec3(-0.45, 0.88, -0.10), vec3(-0.10, 0.10, -1.0), vec3(0.8, -1.0, 0.1));
    // (An arm that only just gets there has it as it comes.)
    let b = ctx.body;
    let far = (n + vec3(0.0, b.eyes - b.eyes_up, 0.0)).distance(vec3(b.shoulder_half, b.shoulders, 0.0)) / b.arm;
    Hand { turn: 0.9 * (1.0 - smooth((far - 0.70) / 0.25)), ..h }
}
/// Flat on the floor by a place: hands beside each other, or one on the other.
fn on_floor(ctx: &Ctx, r: &Root, k: usize, at: Vec3, up: f32) -> Hand {
    let s = sg(k);
    let q = r.rot();
    let h = hand_at(ctx, k, Space::Stage, at + q * vec3(s * 0.052, 0.024 + up, 0.0), q * vec3(-s * 0.22, 0.04, 0.97), q * vec3(0.0, -1.0, 0.04), q * vec3(s, 0.1, -0.2));
    Hand { elbow_out: -34.0, ..h }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = WAY.walked(ctx, t, stance(ctx));
    (f.root, f.feet) = (w.root, w.feet);
    let (back, here) = (squat_feet(ctx, &BACK_THERE), squat_feet(ctx, &HERE));
    let x = span(t, JUMP, LANDS);
    let over = Ease::InOut.at(x);
    if t > DOWN - 0.3 {
        // Feet apart, one after the other; heels up as it goes down.
        for k in 0..2 {
            let from = DOWN - 0.28 + 0.22 * k as f32;
            f.feet[k] = stepped(stance(ctx)[k], back[k], t, from, from + 0.42, 0.035);
        }
    }
    let air = (x * std::f32::consts::PI).sin();
    if t > JUMP {
        f.root = BACK_THERE.mix(HERE, over);
        for k in 0..2 {
            f.feet[k] = back[k].mix(here[k], over);
            f.feet[k].pos.y += 0.13 * air;
            f.feet[k].roll += 22.0 * air;
        }
    }
    let seen = spot(&BACK_THERE) + vec3(-0.03, 0.0, 0.10);
    let caught = spot(&HERE);
    let r = f.root;
    let wind = |t: f32| (t * 11.5).sin() * window(t, 2.15, JUMP - 0.22, 0.18);
    f.pose = overlap(t, Lag::default(), |t| {
        let easy = stand::relaxed();
        let mut sees = easy;
        sees.hips = vec3(0.0, -0.02, 0.01);
        sees = sees.torso(j(8.0, 0.0, 0.0)).gaze(j(13.0, 0.0, -7.0));
        sees.arm_l = Arm { shrug: 8.0, fwd: 12.0, side: 16.0, elbow: 34.0, fingers: Fingers::OPEN, ..Arm::default() };
        sees.arm_r = sees.arm_l;
        sees.tail = Tail::hangs(0.3).tip(40.0, 0.0);
        let mut load = stalks(ctx, 0.0);
        load.hips += vec3(0.0, -0.035, -0.045);
        let mut fly = stalks(ctx, 0.0);
        fly.hips = vec3(0.0, 0.52 * deep(ctx), 0.07);
        fly = fly.torso(j(-14.0, 0.0, 0.0)).gaze(j(9.0, 0.0, 0.0));
        fly.tail = Tail::trails(0.0);
        let mut thud = holds(ctx);
        thud.hips.y -= 0.02;
        thud = thud.torso(j(7.0, 0.0, 0.0));
        // Under this hand? Under that one?
        let mut peek = holds(ctx);
        peek = peek.torso(j(6.0, 7.0, 0.0)).gaze(j(-7.0, 3.0, 11.0));
        // Up a little, for a hand to its nose.
        let mut sits = holds(ctx);
        sits.pelvis = j(24.0, 0.0, 0.0);
        sits = sits.torso(j(-22.0, 0.0, 0.0));
        (sits.neck, sits.head) = (j(-28.0, 0.0, 0.0), j(-35.0, 0.0, 0.0));
        let mut hey = sits;
        hey.hips.y += 0.03;
        hey = hey.torso(j(-7.0, 0.0, 0.0)).gaze(j(-3.0, 0.0, 3.0));
        let mut slap = sits;
        slap.hips.y += 0.02;
        slap = slap.torso(j(-3.0, 3.0, 0.0)).gaze(j(6.0, 4.0, 6.0));
        let mut p = track(
            t,
            &[
                (SEES, easy, Ease::Hold),
                (SEES + 0.20, sees, Ease::InOut),
                (DOWN - 0.05, sees, Ease::Hold),
                (DOWN + 0.55, stalks(ctx, 0.0), Ease::InOut),
                (JUMP - 0.22, stalks(ctx, 0.0), Ease::Hold),
                (JUMP - 0.02, load, Ease::InOut),
                (JUMP + 0.18, fly, Ease::InOut),
                (LANDS + 0.04, thud, Ease::InOut),
                (LANDS + 0.35, holds(ctx), Ease::InOut),
                (PEEKS, holds(ctx), Ease::Hold),
                (PEEKS + 0.32, peek, Ease::InOut),
                (THERE, peek, Ease::Hold),
                (THERE + 0.24, hey, Ease::InOut),
                (SLAP - 0.24, hey, Ease::Hold),
                (SLAP, slap, Ease::InOut),
                (SLAP + 0.30, slap, Ease::Hold),
                (INTRO, holds(ctx), Ease::InOut),
            ],
        );
        p += stalks(ctx, wind(t)) + stalks(ctx, 0.0) * -1.0;
        p + WAY.walked(ctx, t, stance(ctx)).pose * (1.0 - smooth((t - DOWN + 0.45) / 0.3))
    });
    f.hand_space = [Space::Stage; 2];
    let lift = 0.115 * Ease::InOut.over(t, PEEKS, PEEKS + 0.34) * (1.0 - Ease::InOut.over(t, SLAP + 0.30, SLAP + 0.90));
    let nose = ctx.nose() + vec3(0.0, 0.010, 0.012);
    if t < JUMP + 0.06 {
        let k = Ease::InOut.over(t, DOWN + 0.12, DOWN + 0.55) * (1.0 - Ease::InOut.over(t, JUMP - 0.10, JUMP + 0.06));
        // One paw forward, and the other: nearer.
        let step = |a: f32| 0.045 * Ease::InOut.over(t, a, a + 0.3);
        let paw = |k: usize, z: f32, up: f32| on_floor(ctx, &r, k, r.point(vec3(sg(k) * 0.075, 0.0, 0.27 + z)), up);
        f.hands = [paw(0, step(2.15), 0.03 * window(t, 2.15, 2.45, 0.12)), paw(1, step(2.55), 0.03 * window(t, 2.55, 2.85, 0.12))].map(|h| h.held(k));
    } else {
        let k = Ease::InOut.over(t, LANDS - 0.20, LANDS);
        let on = |i: usize, up: f32| on_floor(ctx, &HERE, i, caught, up);
        // The right one is lifted like a lid; and then it goes for the nose.
        // (Between floor and nose, and back, the arm is its own.)
        let free = Ease::InOut.over(t, SLAP - 0.70, SLAP - 0.42) * (1.0 - Ease::InOut.over(t, SLAP + 0.62, SLAP + 1.0));
        f.hands = [on(0, 0.6 * lift).held(k), on(1, lift).held(k * (1.0 - free))];
        if t > SLAP - 0.42 && t < SLAP + 0.62 {
            let slap = Ease::InOut.over(t, SLAP - 0.42, SLAP - 0.12) * (1.0 - Ease::InOut.over(t, SLAP + 0.28, SLAP + 0.62));
            f.hands[1] = palm_on_nose(ctx, Ease::InOut.over(t, SLAP - 0.24, SLAP)).held(slap);
            f.hand_space[1] = Space::Head;
        }
    }
    // The dot: plays before it, is under its hands, is on its foot; and off again.
    let play = seen + vec3(0.16 * (1.0 - smooth((t - 0.9) / 0.5)) * (t * 4.0).sin(), 0.0, 0.05 * (t * 5.3).cos() * (1.0 - smooth((t - 0.9) / 0.5)));
    let gone = |a: f32| 1.0 - smooth((t - a) / 0.05);
    let own = mine(ctx);
    dot(&mut f, play + shaky(t), own * smooth((t - 0.15) / 0.2) * gone(LANDS - 0.06), t);
    // On fur it is only light: no pool of it on the floor.
    let on_nose = own * smooth((t - THERE + 0.12) / 0.05) * gone(SLAP - 0.05);
    if on_nose > 0.01 {
        for (size, c) in [(0.115, vec4(1.0, 0.09, 0.07, 0.85)), (0.045, vec4(1.0, 0.75, 0.70, 0.95))] {
            f.fx.push(Fx::Sprite(sprite(Anchor::On(Part::Head, nose + shaky(t) * 0.45 + vec3(0.0, 0.012, 0.055)), size, c * vec4(1.0, 1.0, 1.0, on_nose), Dot::Soft)));
        }
    }
    let away = caught + vec3(-0.10, 0.0, 0.16);
    dot(&mut f, away + shaky(t), own * smooth((t - SLAP - 0.10) / 0.05), t);
    f.fx.push(puff(t, LANDS - 0.02, caught));
    let keen = window(t, SEES, JUMP, 0.2);
    let glee = window(t, LANDS + 0.12, PEEKS + 0.05, 0.18);
    let puzzled = window(t, PEEKS + 0.20, THERE + 0.02, 0.15);
    let hey = window(t, THERE + 0.04, SLAP, 0.10);
    f.face = Face { wide: 0.45 * keen + 0.8 * hey, pupils: 0.8 * keen + 0.5 * hey, squint: 0.25 * window(t, JUMP - 0.1, LANDS, 0.08), tongue_out: 0.35 * window(t, 2.2, JUMP - 0.1, 0.2), brow_up_r: 0.6 * puzzled, sad: 0.25 * puzzled, jaw: 0.15 * hey, ..Face::default() }
        .smile(0.4 * (1.0 - puzzled) * (1.0 - hey))
        .grin(0.85 * glee)
        .brows(0.35 * glee + 0.7 * hey)
        .ears(0.35 * window(t, 2.2, LANDS, 0.2), 0.0, 0.85 * window(t, SEES, 2.2, 0.15) + 0.6 * hey + 0.4 * glee)
        .blink(blink_at(t, 0.85).max(blink_at(t, 1.75)).max(blink_at(t, PEEKS - 0.35)).max(blink_at(t, THERE - 0.22)).max(window(t, SLAP - 0.06, SLAP + 0.30, 0.06)));
    let y = you(ctx);
    let up = r.point(vec3(0.0, 1.0, 1.0));
    let look = if t < SEES - 0.1 { y } else if t < LANDS + 0.2 { seen } else if t < PEEKS - 0.05 { y } else if t < THERE { caught } else if t < SLAP + 0.30 { up } else { away };
    // The eyes go down to it, the face stays to be seen.
    f.look = Look { at: look, eyes: 1.0, head: if look == y { 0.35 } else { 0.10 }, cross: smooth((t - THERE - 0.05) / 0.2) * (1.0 - smooth((t - SLAP - 0.25) / 0.2)), ..Look::default() };
    let mut f = with_pointer(f, ctx);
    appears(&mut f, t);
    f
}
fn puff(t: f32, at: f32, place: Vec3) -> Fx {
    let c = vec4(0.62, 0.64, 0.62, 0.0);
    Fx::Emit(Emitter { now: t, at: Anchor::At(place), born: Born::Circle(0.12), start: at, secs: 0.04, count: 10, life: [0.35, 0.6], burst: [0.25, 0.5], vel: vec3(0.0, 0.08, 0.0), drag: 3.0, size: [0.03, 0.08, 0.11], color: [c + Vec4::W * 0.22, c + Vec4::W * 0.16, c], add: 0.2, dot: Dot::Smoke, spin: 50.0, seed: 7, floor: true, ..Emitter::default() })
}

/// Where the page is seen from: what is to be under the pointer lies on the line there.
const VIEWER: Vec3 = vec3(0.0, 1.34, 5.9);
fn before_it(p: Vec3, z: f32) -> Vec3 {
    if z <= p.z { p } else { p + (VIEWER - p) * ((z - p.z) / (VIEWER.z - p.z)) }
}
/// Where on the floor what the person has their pointer on is.
fn under_it(p: Vec3) -> Vec3 {
    let k = VIEWER.y / (VIEWER.y - p.y.min(0.6));
    VIEWER + (p - VIEWER) * k
}
/// The animation's own frame, or what it makes of the pointer.
fn with_pointer(f: Frame, ctx: &Ctx) -> Frame {
    let c = &ctx.chase;
    let mut f = f;
    f.look.at = f.look.at.lerp(before_it(c.at, 0.8), smooth(c.glow));
    let k = smooth(c.live);
    if k > 0.0 {
        f = f.mix(chases(ctx), k);
    }
    if c.glow > 0.0 {
        f.dot = Some(Light { at: c.at, glow: c.glow });
    }
    f
}
/// How much of the dot is the animation's own.
fn mine(ctx: &Ctx) -> f32 {
    1.0 - smooth(ctx.chase.glow.max(ctx.chase.live))
}
/// A paw at a place in the air, or on the ground where that is low; `up` lifted off it, `in_front` of the other.
fn paw(ctx: &Ctx, r: &Root, low: f32, k: usize, at: Vec3, up: f32, in_front: f32) -> Hand {
    let (s, b, q) = (sg(k), &ctx.body, r.rot());
    if at.y < 0.30 {
        // Over the floor, or flat on it.
        let up = up + (before_it(at, r.pos.z + 0.45).y - 0.10).max(0.0);
        let on = under_it(at);
        let on = vec3(on.x, 0.0, on.z.clamp(r.pos.z + 0.37, r.pos.z + 0.64));
        return on_floor(ctx, r, k, on - q * vec3(0.0, 0.0, 0.05), up + in_front);
    }
    let from = r.point(shoulder(ctx, k, low));
    let to = before_it(at, r.pos.z + 0.42 + 0.22 * low + in_front) - q * vec3(0.0, 0.055, 0.0) + vec3(0.0, up, 0.3 * up);
    // As far as it reaches; and not so near that the elbow does not know where to go.
    let to = from + (to - from).clamp_length(0.45 * b.arm, 0.93 * b.arm);
    hand_at(ctx, k, Space::Stage, to, q * vec3(-s * 0.12, 0.86, 0.35), q * vec3(-s * 0.05, -0.30, 1.0), -Vec3::Y).elbow(14.0)
}
/// About where its shoulders are, before where it stands.
fn shoulder(ctx: &Ctx, k: usize, low: f32) -> Vec3 {
    let b = &ctx.body;
    let crouched = 0.82 + 0.94 * deep(ctx) + 0.80 * (b.shoulders - 1.0);
    vec3(sg(k) * b.shoulder_half, b.shoulders + (crouched - b.shoulders) * low, 0.05 + 0.29 * low)
}
/// An elbow that falls as it does by itself, and so much out.
trait Elbow {
    fn elbow(self, out: f32) -> Self;
}
impl Elbow for Hand {
    fn elbow(self, out: f32) -> Self {
        Self { elbow_out: out, ..self }
    }
}
/// Up on its feet and at the ready, turned to a place.
fn ready(ctx: &Ctx, to: Vec3, high: f32) -> Pose {
    let mut p = stand::relaxed();
    let side = (to.x * 1.2).clamp(-1.0, 1.0);
    p.hips = vec3(0.05 * side, -0.035 + 0.035 * high, 0.0);
    let bow = ((ctx.body.shoulders - to.y) / 0.8).clamp(0.0, 1.0);
    p = p.torso(j(7.0 + 11.0 * bow - 11.0 * high, 17.0 * side, 4.0 * side)).gaze(j(4.0 * bow - 5.0 * high, 9.0 * side, 6.0 * side));
    p.arm_l = Arm { shrug: 9.0, fwd: 30.0, side: 14.0, twist: -22.0, elbow: 108.0, forearm: -20.0, wrist: 30.0, fingers: fingers(0.35), ..Arm::default() };
    p.arm_r = p.arm_l;
    p.tail = Tail::hangs(0.6).tip(18.0, 0.0);
    p
}
fn chases(ctx: &Ctx) -> Frame {
    let c = &ctx.chase;
    let f = game(ctx, c.game, c.t);
    // Out of what it did before, wherever it was in that.
    if c.over < 1.0 { game(ctx, c.was.0, c.was.1).mix(f, smooth(c.over)) } else { f }
}
fn game(ctx: &Ctx, game: Game, t: f32) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let (c, b, now) = (&ctx.chase, &ctx.body, ctx.chase.time);
    let low = smooth(c.low);
    let (at, x) = c.stands();
    let base = BACK_THERE.mix(HERE, at.y);
    let r = Root { pos: base.pos + Vec3::X * at.x, ..base };
    let air = (x * PI).sin();
    f.root = r;
    f.feet = squat_feet(ctx, &r).map(|f| Foot { pos: f.pos + Vec3::Y * 0.12 * air, roll: 36.0 * low + 24.0 * air, knee_out: 10.0 * low, ..f });
    f.hand_space = [Space::Stage; 2];

    let is = |g: Game| game == g;
    let leaps = is(Game::Pounces);
    // Hips from side to side, faster and faster.
    let wind = if leaps { window(t, 0.02, LEAP[0] - 0.08, 0.10) } else { 0.55 * c.keen * window(now.rem_euclid(2.6), 0.6, 1.9, 0.3) };
    let w = (now * 12.0).sin() * wind;
    let high = smooth((c.slow.y - b.shoulders) / 0.45);
    let to = vec3(c.slow.x - r.pos.x, c.slow.y, 0.0);
    let mut p = ready(ctx, to, high);
    let side = (to.x * 1.6).clamp(-1.0, 1.0);
    let mut q = holds(ctx).mix(stalks(ctx, 0.0), 0.75 * c.keen.max(f32::from(u8::from(leaps && t < LEAP[0]))));
    q.hips.x += 0.030 * side;
    q = q.torso(j(-14.0 * smooth((c.slow.y - 0.15) / 0.5), 11.0 * side, 0.0)).gaze(j(0.0, 14.0 * side, 9.0 * side));
    p = p.mix(q, low);
    p.hips.x += 0.028 * w;
    p.pelvis.lean -= 6.0 * w;
    p.tail += Tail::lash(now * 12.0 / std::f32::consts::TAU, 40.0 * wind).tip(0.0, 18.0 * (now * 2.1).sin());
    if leaps {
        // Down a little; long in the air; and flat on it.
        let load = window(t, LEAP[0] - 0.26, LEAP[0] + 0.02, 0.14);
        let thud = hit(t, LEAP[1] - 0.03, 0.07, 0.35);
        p.hips.y += -0.045 * load + 0.40 * -deep(ctx) * low * air - 0.03 * thud;
        p = p.torso(j(-12.0 * air * low + 7.0 * load + 5.0 * thud, 0.0, 0.0));
        p.tail = p.tail.mix(Tail::trails(0.0), air);
    }
    if is(Game::Returns) {
        p.hips.y += 0.25 * -deep(ctx) * low * air - 0.03 * window(t, BACK[0] - 0.2, BACK[0], 0.1);
    }

    // Both rest on the floor before it when it is down there, and before its chest when it is up.
    let bow = ((b.shoulders - to.y) / 0.8).clamp(0.0, 1.0);
    let home = |k: usize| {
        let (s, q) = (sg(k), r.rot());
        let floor = on_floor(ctx, &r, k, r.point(vec3(s * 0.075, 0.0, 0.36)), 0.10 * air);
        let at = r.point(vec3(s * (0.11 + 0.02 * high) + 0.03 * side, b.shoulders - 0.27 - 0.08 * bow + 0.08 * high, 0.27 + 0.08 * bow));
        let ready = hand_at(ctx, k, Space::Stage, at, q * vec3(-s * 0.18, 0.30, 0.94), q * vec3(-s * 0.10, -0.94, 0.30), -Vec3::Y).elbow(10.0);
        over_to(ready, floor, smooth((c.low - 0.15) / 0.75))
    };
    f.hands = [home(0), home(1)];
    let lap = c.aim;
    match game {
        Game::Pats(k) => {
            let hold = Ease::InOut.over(t, 0.0, 0.24) * (1.0 - Ease::InOut.over(t, 0.42, 0.90));
            let up = 0.13 * (1.0 - Ease::In.over(t, 0.20, 0.32));
            f.hands[k] = over_to(f.hands[k], paw(ctx, &r, c.low, k, lap, up, 0.0), hold);
            let s = hit(t, 0.29, 0.05, 0.22);
            p = p.torso(j(4.0 * s, -3.0 * sg(k) * s, 0.0));
        }
        Game::Pounces | Game::Slaps => {
            let slaps = is(Game::Slaps);
            let hold = if slaps { 1.0 - Ease::InOut.over(t, 1.95, 2.45) } else { Ease::InOut.over(t, LEAP[0], LEAP[1]) * (1.0 - Ease::InOut.over(t, 2.35, 2.85)) };
            // Under this hand? Hand on hand on hand.
            const ON: [f32; 5] = [0.30, 0.62, 0.90, 1.12, 1.30];
            let peek = if slaps { 0.0 } else { window(t, 1.62, 2.40, 0.28) };
            for k in 0..2 {
                let (mut up, mut over) = (if k == 1 { 0.115 * peek } else { 0.0 }, 0.018 * k as f32);
                if slaps {
                    for (i, a) in ON.iter().enumerate().filter(|(i, _)| i % 2 == k) {
                        up += 0.13 * window(t, a - 0.24, a + 0.02, 0.11);
                        if t > a - 0.12 {
                            over = 0.018 * (i as f32 + 2.0).min(4.0);
                        }
                    }
                }
                let side = vec3(sg(k) * (0.028 + 0.05 * peek * f32::from(u8::from(lap.y >= 0.10))), 0.0, 0.0);
                f.hands[k] = over_to(f.hands[k], paw(ctx, &r, c.low, k, lap + side, up, over), hold);
            }
            let beat: f32 = if slaps { ON.iter().map(|a| hit(t, *a, 0.05, 0.16)).sum() } else { 0.0 };
            p = p.torso(j(3.0 * beat + 4.0 * peek, 6.0 * peek, 0.0)).gaze(j(2.0 * beat + 7.0 * peek, 0.0, 10.0 * peek));
            f.fx.push(puff(t, if slaps { 99.0 } else { LEAP[1] - 0.02 }, vec3(at.x, 0.0, r.pos.z + 0.1)));
        }
        Game::Dizzy => {
            let k = window(t, 0.0, 2.45, 0.35);
            let (s, o) = (t * 5.2).sin_cos();
            p = p.torso(j(5.0 * o, 0.0, 7.0 * s) * k).gaze(j(9.0 * (t * 5.2 - 0.7).cos(), 0.0, 13.0 * (t * 5.2 - 0.7).sin()) * k);
            p.hips += vec3(0.035 * s, 0.0, 0.015 * o) * k;
            let shakes = window(t, 2.45, 3.05, 0.12);
            p = p.gaze(j(3.0, 17.0 * (t * 21.0).sin(), 0.0) * shakes);
            let r = 0.13 * b.head_side / 0.114;
            for i in 0..5 {
                let a = t * 4.6 + i as f32 * TAU / 5.0;
                let on = vec3(a.cos() * r, b.head_up + 0.075 + 0.012 * (a * 2.0).sin(), a.sin() * r - 0.02);
                f.fx.push(Fx::Sprite(sprite(Anchor::On(Part::Head, on), 0.034 + 0.008 * a.sin(), vec4(1.0, 0.85, 0.35, 0.95 * k), Dot::Star)));
            }
        }
        Game::Asks => {
            // That one there. Is that yours?
            let hold = window(t, 0.15, 2.6, 0.38);
            let k = usize::from(lap.x > r.pos.x);
            let taps = 0.035 * (hit(t, 0.9, 0.08, 0.18) + hit(t, 1.22, 0.08, 0.18));
            let goal = paw(ctx, &r, c.low, k, vec3(lap.x + sg(k) * 0.05, lap.y.max(0.33) - 0.03, 0.0), 0.0, taps - 0.05);
            f.hands[k] = over_to(f.hands[k], goal, hold);
            let a = if k == 0 { &mut p.arm_l } else { &mut p.arm_r };
            a.fingers = a.fingers.mix(Fingers::POINT, hold);
            p = p.gaze(j(-3.0, 0.0, 13.0 * sg(k)) * window(t, 0.5, 2.6, 0.3));
        }
        Game::Searches => {
            // There? There? On my paws? Well.
            let a = window(t, 0.15, 0.95, 0.2) - window(t, 0.95, 1.75, 0.2);
            p = p.torso(j(0.0, 14.0, 0.0) * a).gaze(j(0.0, 24.0, 5.0) * a);
            let sees = window(t, 1.75, 2.6, 0.24);
            for k in 0..2 {
                let s = sg(k);
                let at = shoulder(ctx, k, c.low);
                let palm = hand_at(ctx, k, Space::Stage, r.point(vec3(s * 0.10, at.y - 0.16, at.z + 0.27)), r.rot() * vec3(-s * 0.25, 0.60, 0.75), r.rot() * vec3(0.0, 0.75, -0.6), -Vec3::Y).elbow(10.0);
                f.hands[k] = over_to(f.hands[k], palm, sees);
            }
            p = p.gaze(j(9.0 * sees, 0.0, 0.0));
            let well = window(t, 2.6, 3.4, 0.22);
            p.arm_l.shrug += 13.0 * well;
            p.arm_r.shrug += 13.0 * well;
            p = p.gaze(j(-3.0, 0.0, 9.0) * well);
        }
        Game::Watches | Game::Returns => {}
    }
    f.pose = p;
    drift(&mut f.pose, now, 15.0, 163, 0.6);

    // The face, and where it looks.
    let y = you(ctx);
    let dot = before_it(c.at, 0.8);
    let glee = if leaps { window(t, LEAP[1] + 0.05, 1.62, 0.15) } else { 0.0 };
    let hm = match game {
        Game::Pounces => window(t, 1.65, 2.75, 0.15),
        Game::Slaps => window(t, 1.40, 2.4, 0.15),
        Game::Searches => window(t, 0.1, 3.3, 0.2),
        Game::Asks => window(t, 0.2, 2.6, 0.2),
        _ => 0.0,
    };
    let dizzy = if is(Game::Dizzy) { window(t, 0.0, 2.6, 0.25) } else { 0.0 };
    let keen = c.keen.max(if leaps && t < LEAP[1] { 1.0 } else { 0.0 });
    let quick = smooth((c.speed.length() - 0.8) / 1.2);
    f.face = Face {
        pupils: (0.55 + 0.35 * keen) * (1.0 - dizzy) - 0.5 * dizzy,
        wide: 0.25 + 0.2 * keen + 0.25 * quick,
        brow_up_r: 0.6 * hm,
        brow_down_l: 0.35 * hm,
        sad: if is(Game::Searches) { 0.35 * hm } else { 0.0 },
        tongue_out: 0.35 * keen * (1.0 - hm) + 0.45 * dizzy,
        jaw: 0.10 * quick + 0.10 * dizzy,
        ..Face::default()
    }
    .smile(0.45 * (1.0 - hm) * (1.0 - dizzy))
    .grin(0.8 * glee + 0.25 * quick)
    .brows(0.3 * glee + 0.25 * quick)
    .ears(0.30 * keen, 0.45 * dizzy, 0.6 * (1.0 - dizzy) + 0.3 * glee)
    .blink(0.35 * dizzy)
    .blink(blinks(now.rem_euclid(15.0), 15.0, 5, 23) * (1.0 - keen));
    breathe(&mut f.pose, &mut f.face, breath(now.rem_euclid(15.0), 15.0, 5), 0.8);
    let (look, head) = match game {
        Game::Pounces if t > LEAP[1] + 0.12 && t < 1.55 => (y, 0.30),
        Game::Pounces if (1.55..2.5).contains(&t) => (before_it(lap, 0.5), 0.35),
        Game::Slaps if t > 1.45 => (y, 0.35),
        Game::Asks if !(0.75..1.35).contains(&t) => (y, 0.45),
        Game::Searches if t < 0.95 => (vec3(1.6, b.eyes - 0.5, 1.6), 0.5),
        Game::Searches if t < 1.75 => (vec3(-1.6, b.eyes - 0.5, 1.6), 0.5),
        Game::Searches if t < 2.6 => (r.point(vec3(0.0, b.shoulders - 0.25, 0.45)), 0.3),
        Game::Searches | Game::Returns => (y, 0.4),
        Game::Dizzy => (r.point(vec3(0.6 * (t * 5.2).cos(), b.eyes + 0.5 * (t * 5.2).sin(), 1.4)), 0.0),
        _ => (dot, 0.30 + 0.25 * (1.0 - low)),
    };
    f.look = Look { at: look, eyes: 1.0, head, ..Look::default() };
    f
}

/// Where it goes in the idle: from place to place, in jumps, and round and round.
fn plays(t: f32, home: Vec3) -> Vec3 {
    let round = window(t, 7.2, 10.2, 0.5);
    let a = (t - 7.2) * 4.4;
    let d = |x: f32, z: f32| vec3(x, 0.0, z);
    let k = curve_loop(t, IDLE, &[(0.0, d(-0.10, 0.16)), (2.6, d(-0.10, 0.16)), (2.8, d(0.15, 0.12)), (4.15, d(0.15, 0.12)), (4.3, d(-0.13, 0.05)), (5.3, d(-0.13, 0.05)), (5.45, d(0.05, 0.20)), (7.0, d(0.0, 0.14)), (10.4, d(0.0, 0.14)), (11.6, d(0.0, 0.05)), (12.75, d(0.0, 0.05)), (12.9, d(-0.10, 0.16)), (IDLE, d(-0.10, 0.16))]);
    home + k + vec3(a.cos() * 0.13, 0.0, a.sin() * 0.07) * round
}
fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = HERE;
    f.feet = squat_feet(ctx, &HERE);
    let home = spot(&HERE);
    let at = plays(t, home);
    // Two pats that come too late, and one with both.
    const PATS: [(usize, f32); 2] = [(1, 4.12), (0, 5.27)];
    const BOTH: f32 = 12.72;
    let pat = |t: f32, at: f32| Ease::InOut.over(t, at - 0.42, at) * (1.0 - Ease::InOut.over(t, at + 0.45, at + 0.95));
    let wind = window(t, 11.2, BOTH - 0.3, 0.3) * (t * std::f32::consts::TAU * 1.6).sin();
    f.pose = overlap(t, Lag::default(), |t| {
        let to = plays(t - 0.06, home) - home;
        let mut p = holds(ctx);
        p.hips.x += 0.10 * to.x;
        p = p.torso(j(0.0, 26.0 * to.x, 0.0)).gaze(j(0.0, 34.0 * to.x, 20.0 * to.x));
        p = p.torso(j(5.0, 0.0, 0.0) * (pat(t, PATS[0].1) + pat(t, PATS[1].1) + pat(t, BOTH)));
        // The tip never leaves off; missed, and missed: it is not pleased.
        p.tail = p.tail.tip(0.0, 26.0 * wave(t, IDLE, 9, 0.0)) + Tail::flick(t - PATS[0].1 - 0.25, 44.0) + Tail::flick(t - PATS[1].1 - 0.25, -44.0);
        p
    });
    f.pose.tail += Tail::lash(t * 1.6, 40.0 * window(t, 11.2, BOTH - 0.3, 0.3)) + Tail::whip(t - BOTH, 34.0);
    f.pose.hips.x += 0.018 * wind;
    drift(&mut f.pose, t, IDLE, 161, 0.5);
    f.hand_space = [Space::Stage; 2];
    f.hands = [0, 1].map(|k| {
        let rest = on_floor(ctx, &HERE, k, home + HERE.rot() * vec3(sg(k) * 0.06, 0.0, -0.04), 0.0);
        let mut h = rest;
        for (who, a) in PATS {
            if who == k {
                let there = on_floor(ctx, &HERE, k, plays(a - 0.10, home) - HERE.rot() * vec3(sg(k) * 0.052, 0.0, 0.03), 0.10 * window(t, a - 0.36, a, 0.16));
                h = over_to(h, there, pat(t, a));
            }
        }
        over_to(h, on_floor(ctx, &HERE, k, home + vec3(0.0, 0.0, 0.03), 0.09 * window(t, BOTH - 0.36, BOTH, 0.16)), pat(t, BOTH))
    });
    dot(&mut f, at + shaky(t), mine(ctx), t);
    let missed: f32 = [PATS[0].1, PATS[1].1, BOTH].iter().map(|a| window(t, a + 0.08, a + 0.9, 0.12)).sum();
    let keen = window(t, 11.0, BOTH, 0.3);
    f.face = Face { pupils: 0.55 + 0.3 * keen, wide: 0.25 * keen + 0.4 * missed, brow_up_r: 0.5 * missed, tongue_out: 0.35 * keen, ..Face::default() }
        .smile(0.45 * (1.0 - 0.7 * missed))
        .grin(0.25 * (1.0 - missed))
        .ears(0.0, 0.0, 0.6 + 0.2 * keen)
        .blink(blink_at(t, 1.6).max(blink_at(t, 4.5)).max(blink_at(t, 6.4)).max(blink_at(t, 10.8)).max(blink_at(t, 13.6)));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 5), 0.7);
    let looks = window(t, 13.4, 14.7, 0.15) + window(t, 0.6, 2.0, 0.15);
    let mut to = at;
    to = to.lerp(you(ctx), smooth(looks));
    toward_pointer(ctx, &mut f, to, 0.35);
    f.look.head = 0.10 + 0.30 * smooth(looks);
    with_pointer(f, ctx)
}

const TOUCHED: Touched = Touched {
    hangs: &[],
    temper: Temper::Busy,
    reactions: &[
        Reaction::click("is-that-you", &[], Arms::None, 3.0, is_that_you),
        Reaction::click("bats-at-you", &[], Arms::Right, 2.4, bats),
        Reaction::click("ssh-it-is-right-there", &[], Arms::Right, 3.0, ssh),
        Reaction::click("a-wiggle-and-got-you", &[], Arms::Both, 3.0, got_you).with(got_you_fx).nth(3, 99),
        Reaction::pulled("bats-at-you", &[], Arms::Right, 2.4, bats),
        Reaction::pulled("ssh-it-is-right-there", &[], Arms::Right, 3.0, ssh),
        Reaction::pulled("is-that-you", &[], Arms::None, 3.0, is_that_you),
        // Shared ones.
        recycled::HIC,
        recycled::CHAMPION,
        recycled::TEETH,
        recycled::THE_SPOT,
    ],
};
/// Slowly: it looks at the floor, at you, at the floor. It narrows its eyes.
fn is_that_you(m: &Moment) -> Does {
    let t = m.t;
    let floor = own(m, vec3(0.0, 0.0, 0.5));
    let look = if (0.75..1.15).contains(&t) { floor } else { m.you };
    let knows = window(t, 1.35, 2.7, 0.2);
    let face = Face { squint: 0.75 * knows, brow_down_l: 0.6 * knows, brow_up_r: 0.6 * knows, pupils: -0.2 * knows, ..Face::default() }.brows(0.5 * window(t, 0.05, 0.7, 0.12)).smile(0.4 * knows).ears(0.0, 0.0, 0.7);
    Does { head: 0.6, ..Does::at(look, face) }.gaze(j(-4.0 * knows, 0.0, 14.0 * knows)).torso(j(-5.0 * knows, 0.0, 0.0)).tail(wag(t, 0.6 * knows))
}
/// A paw held up before its shoulders, toward you: `p` from between them, however far it leans.
fn before(m: &Moment, k: usize, p: Vec3, fingers: Vec3) -> Hand {
    let b = &m.ctx.body;
    let up = 1.0 + 0.94 * deep(m.ctx) + 0.80 * (b.shoulders - 1.0);
    let q = m.root.rot();
    hand_at(m.ctx, k, Space::Stage, own(m, vec3(p.x, up + p.y, 0.16 + p.z)), q * fingers, q * vec3(0.0, -0.25, 1.0), q * vec3(sg(k), -0.8, 0.0))
}
/// Pat. Pat pat. At the glass.
fn bats(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.04, 1.8, 0.30);
    let p = hit(t, 0.35, 0.07, 0.13) + hit(t, 0.72, 0.07, 0.13) + hit(t, 0.95, 0.07, 0.13);
    let goal = before(m, 1, vec3(0.15, 0.10 - 0.07 * p, 0.34 + 0.12 * p), vec3(-0.05, 0.9 - 0.4 * p, 0.25 + 0.5 * p));
    let face = Face { pupils: 0.7 * k, tongue_out: 0.25 * k, ..Face::default() }.grin(0.6 * k).brows(0.4 * k).ears(0.25 * p, 0.0, 0.5);
    Does { head: 0.8, ..Does::at(m.you, face) }.arm(1, k, PAW, Space::Stage, goal).torso(j(-9.0 * k, -5.0 * k, 0.0)).gaze(j(-5.0 * k, 0.0, 0.0)).tail(wag(t, k))
}
/// A finger on its lips, and then down there.
fn ssh(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.4, 0.36);
    let l = lips(m.ctx);
    let hush = hand_at(m.ctx, 1, Space::Head, l + vec3(0.035, -0.055, 0.045), vec3(-0.35, 0.92, 0.0), vec3(-0.80, -0.25, -0.35), vec3(0.8, -1.0, 0.0));
    let face = Face { pucker: 0.6 * k, wide: 0.3 * k, ..Face::default() }.brows(0.6 * k).ears(0.0, 0.2 * k, 0.3);
    let look = if t > 1.35 && t < 1.95 { own(m, vec3(0.0, 0.0, 0.5)) } else { m.you };
    Does { head: 0.6, ..Does::at(look, face) }.arm(1, k, Fingers::POINT, Space::Head, hush).gaze(j(-3.0 * k, 0.0, 6.0 * k)).shrug(6.0 * k).torso(j(-6.0 * k, 0.0, 0.0))
}
const GOT: f32 = 1.35;
/// The dot can wait: hips, tail, and at you with both paws.
fn got_you(m: &Moment) -> Does {
    let t = m.t;
    let wind = (t * 13.0).sin() * window(t, 0.15, 1.1, 0.15);
    let on = Ease::InOut.over(t, GOT - 0.18, GOT) * (1.0 - Ease::InOut.over(t, 2.15, 2.65));
    let face = Face { pupils: 0.8 * window(t, 0.05, GOT, 0.15), ..Face::default() }.grin(0.95 * on).brows(0.5 * on).ears(0.4 * window(t, 0.1, GOT, 0.15), 0.0, 0.7 * on);
    let mut d = Does { head: 0.8, ..Does::at(m.you, face) };
    for a in 0..2 {
        let s = sg(a);
        let goal = before(m, a, vec3(s * 0.16, 0.10, 0.46), vec3(s * 0.10, 0.90, 0.25));
        d = d.arm(a, on, PAW, Space::Stage, goal);
    }
    d.torso(j(-14.0 * on, 0.0, 3.0 * wind)).hips(0.028 * wind, 0.06 * on, 0.06 * on).gaze(j(6.0 * on, 0.0, 0.0)).tail(Tail { sway: 38.0 * wind, lift: 14.0 * on, ..wag(t, on) })
}
fn got_you_fx(m: &Moment, w: f32, f: &mut Frame) {
    smack(f, m.t, GOT - 0.02, (m.palms[0] + m.palms[1]) * 0.5 + Vec3::Z * 0.06, w, 3);
}
