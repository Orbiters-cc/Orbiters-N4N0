//! Moonwalks in from behind the tabs, eyes shut, to music only it hears. Caught, it stops for two beats, then does not
//! care at all.
use super::kit::*;
use super::recycled;
use std::f32::consts::{PI, TAU};

/// Seconds a beat: 100 a minute.
const BEAT: f32 = 0.6;
const IDLE_BEATS: f32 = 28.0;
const IDLE: f32 = IDLE_BEATS * BEAT;
/// Beats of the intro: the glide ends, the turn hits, it is caught, it goes on.
const GLIDE: f32 = 3.0;
const HIT: f32 = 4.0;
const CAUGHT: f32 = 6.0;
const GO_ON: f32 = 8.0;
/// How far one beat of the glide carries it.
const SLIDE: f32 = 0.27;

pub const ACT: Act = Act { id: "headphones-on", intro_len: 10.0 * BEAT, idle_len: IDLE, echo: 0.0, crossfade: 0.6, brings: Brings::Nothing, still: Still { at: 15.45, x: 0.0, low: 0.95, high: 2.15 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Cool, reactions: OWN };

fn mark() -> Root {
    Root::at(Vec3::ZERO, -10.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.15, 12.0);
    [l.moved(0.03, 0.0, -4.0), r]
}

/// Headphones: a band over the head behind the ears, two cups with a lit ring that breathes with the beat.
fn headphones(ctx: &Ctx, pulse: f32) -> Vec<Prop> {
    let dark = vec3(0.018, 0.02, 0.022);
    let light = vec3(0.12, 1.0, 0.5) * (0.5 + 1.1 * pulse);
    let mut v = vec![];
    // Cups over the cheeks below the ears; the band leans back a little.
    let (w, h, low) = (0.112, 0.165, vec3(0.0, 0.075, -0.012));
    let n = 13;
    for i in 0..n {
        let a = PI * i as f32 / (n - 1) as f32;
        let at = low + vec3(w * a.cos(), h * a.sin(), -0.05 * a.sin());
        let along = vec3(-w * a.sin(), h * a.cos(), 0.0).normalize();
        v.push(
            Prop::new(Solid::Box, at, vec3(0.045, 0.014, 0.034))
                .color(dark)
                .metal(0.4, 0.35)
                .turned(0.0, 0.0, -along.y.atan2(along.x).to_degrees())
                .worn(Part::Head),
        );
    }
    for s in [-1.0, 1.0] {
        let at = low + vec3(s * (w + 0.004), -0.012, 0.0);
        v.push(Prop::new(Solid::Cylinder, at, vec3(0.105, 0.05, 0.105)).color(dark).metal(0.35, 0.4).turned(0.0, 0.0, 90.0).worn(Part::Head));
        v.push(Prop::new(Solid::Torus, at + Vec3::X * s * 0.026, Vec3::splat(0.082)).color(dark).glowing(light).turned(0.0, 0.0, 90.0).worn(Part::Head));
    }
    // On this head.
    let (b, r) = (&ctx.body, &crate::measure::Body::REFERENCE);
    let k = (b.head_side / r.head_side).max(b.head_up / r.head_up).clamp(0.5, 2.5);
    for p in &mut v {
        p.pos = ctx.fit(Space::Head, p.pos);
        p.size *= k;
    }
    v
}

/// The dance at beat `b`: down on every beat, over to one side on even ones and to the other on odd ones.
fn groove(b: f32, k: f32) -> Pose {
    let down = (0.5 + 0.5 * (b * TAU).cos()).powf(1.6);
    let side = {
        let s = (b * PI).cos();
        s.signum() * s.abs().powf(0.7)
    };
    let late = ((b - 0.16) * PI).cos();
    let mut p = stand::relaxed() + stand::shift(0.62 * side * k);
    p.hips.y -= (0.012 + 0.05 * down) * k;
    p.hips.z += 0.012 * down * k;
    p.pelvis += j(5.0 * down, -5.0 * side, 0.0) * k;
    p = p.torso(j(4.0 * down, 9.0 * late, 3.0 * side) * k);
    // The head says yes a little after the beat.
    let nod = (0.5 + 0.5 * ((b - 0.10) * TAU).cos()).powf(1.4);
    p.neck += j(5.0 * nod - 2.0, -4.0 * late, 0.0) * k;
    p.head += j(9.0 * nod - 4.0, -4.0 * late, 5.0 * late) * k;
    // The free arm rocks from the elbow and snaps on the odd beats.
    let snap = (b * 0.5 - 0.5).rem_euclid(1.0);
    let hit = if snap > 0.82 { Ease::In.over(snap, 0.82, 1.0) } else { 1.0 - Ease::Out.over(snap, 0.0, 0.3) };
    p.arm_l = Arm {
        shrug: 3.0 + 5.0 * down * k,
        reach: 4.0,
        fwd: 16.0 + 6.0 * hit * k,
        side: 13.0 + 3.0 * side * k,
        twist: 12.0,
        elbow: 74.0 + 20.0 * hit * k,
        forearm: -12.0,
        wrist: 18.0 - 26.0 * hit * k,
        ..Arm::default()
    };
    p.arm_l.fingers = Fingers { thumb: 0.75, index: 0.25, middle: 0.35, ring: 0.7, little: 0.8, spread: 0.1 }
        .mix(Fingers { thumb: 0.55, index: 0.15, middle: 0.95, ring: 0.85, little: 0.9, spread: 0.0 }, hit);
    // The other one swings beside and behind the hip, a little late: before it, its shadow would lie on the body.
    let loose = ((b - 0.3) * PI).cos();
    p.arm_r = Arm {
        shrug: 3.0 + 5.0 * down * k,
        reach: 2.0,
        fwd: -31.0 + 8.0 * loose * k,
        side: 18.0 - 2.0 * side * k,
        twist: 0.0,
        elbow: 50.0 + 9.0 * loose * k,
        wrist: 6.0 - 8.0 * loose * k,
        fingers: fingers(0.35),
        ..Arm::default()
    };
    // The beat goes down it: against the hips at the root, a quarter later at the tip, which ticks up on it.
    p.tail = Tail::hangs(0.7).tip(14.0 * hit * k, 0.0) + Tail::lash(b * 0.5 + 0.60, 88.0 * k);
    p
}
/// Heels answer: the foot without weight comes up on the beat between.
fn heels(f: &mut Frame, b: f32, k: f32) {
    let s = (b * PI).cos();
    let up = |x: f32| 20.0 * smooth(x) * k;
    f.feet[0].roll += up(s);
    f.feet[1].roll += up(-s);
}
const LISTEN: Fingers = Fingers { thumb: 0.3, index: 0.12, middle: 0.2, ring: 0.3, little: 0.4, spread: 0.3 };
/// Two fingers on the cup.
fn on_cup(ctx: &Ctx, hold: f32) -> Hand {
    hand(ctx, 1, Space::Head, vec3(0.172, 0.062, 0.03), vec3(-0.1, 0.42, -0.9), vec3(-1.0, 0.0, 0.1), vec3(0.6, -0.75, 0.5)).held(hold)
}

/// The glide: one foot pushes from its toes and stays, the other slides back flat; then they change.
fn glide(ctx: &Ctx, b: f32) -> (Root, [Foot; 2], f32) {
    let (i, x) = (b.floor(), b.rem_euclid(1.0));
    let go = Ease::InOut.at(x) * 0.6 + x * 0.4;
    let at = |b: f32| (GLIDE - b) * SLIDE + 0.02;
    let c = at(i + go);
    let root = Root::at(vec3(c, 0.0, 0.0), 82.0);
    let [l, r] = ctx.feet(&root, 0.75, 3.0);
    let half = SLIDE * 0.5;
    let (c0, c1) = (at(i), at(i + 1.0));
    let push = c0 - half;
    let slid = (c0 + half) + ((c1 - half) - (c0 + half)) * go;
    let heel = |down: f32| 48.0 * down;
    // Change over: the heel that was up falls as the other rises.
    let change = Ease::InOut.over(x, 0.72, 1.0);
    let put = |mut f: Foot, x: f32, roll: f32, y: f32| {
        f.pos.x += x - c;
        f.pos.y = y;
        f.roll = roll;
        f
    };
    let odd = i.rem_euclid(2.0) > 0.5;
    let pusher = |f| put(f, push, heel(1.0 - change), 0.0);
    let slider = |f| put(f, slid, heel(change), 0.008);
    let feet = if odd { [pusher(l), slider(r)] } else { [slider(l), pusher(r)] };
    (root, feet, x)
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let b = t / BEAT;
    // The music stops for the two beats it is caught; from then on it is in step again.
    let song = |b: f32| {
        if b < CAUGHT {
            b
        } else if b < GO_ON {
            CAUGHT + 0.12 * Ease::Out.over(b, CAUGHT, CAUGHT + 0.2) * (1.0 - Ease::InOut.over(b, GO_ON - 0.4, GO_ON))
        } else {
            b - 2.0
        }
    };
    let turn = Ease::Strong.over(b, GLIDE, HIT - 0.1);
    let (g_root, g_feet, _) = glide(ctx, b.min(GLIDE - 0.001));
    f.root = g_root.mix(mark(), turn);
    f.root.yaw = track(b, &[(GLIDE, 82.0, Ease::Hold), (GLIDE + 0.25, 92.0, Ease::InOut), (HIT - 0.08, -16.0, Ease::Strong), (HIT + 0.5, -10.0, Ease::InOut)]);
    let home = stance(ctx);
    for k in 0..2 {
        // The feet step round one after the other.
        let (a, z) = if k == 1 { (GLIDE + 0.05, GLIDE + 0.62) } else { (GLIDE + 0.42, HIT) };
        let x = span(b, a, z);
        f.feet[k] = g_feet[k].mix(home[k], Ease::InOut.at(x));
        f.feet[k].pos.y += 0.05 * (x * PI).sin();
        f.feet[k].roll += 18.0 * (x * PI).sin();
    }
    let dancing = Ease::InOut.over(b, HIT - 0.4, HIT);
    let alive = 1.0 - window(b, CAUGHT, GO_ON - 0.1, 0.12);
    heels(&mut f, song(b), dancing * alive.max(0.35));
    let shrug = |t: f32| window(t, 6.95 * BEAT, 7.95 * BEAT, 0.16);
    let point = |t: f32| Ease::InOut.over(t, 7.72 * BEAT, 8.05 * BEAT) * (1.0 - Ease::InOut.over(t, 8.95 * BEAT, 9.6 * BEAT));
    f.pose = overlap(t, Lag::default(), |t| {
        let b = t / BEAT;
        // Gliding: bent forward over the feet, chin in, the arm rocking against the legs.
        let mut slide = stand::relaxed();
        slide.hips = vec3(0.0, -0.055, -0.03);
        slide.pelvis = j(6.0, 0.0, 0.0);
        slide = slide.torso(j(13.0 + 3.0 * (b * TAU).cos(), 12.0 * (b * PI).cos(), 0.0));
        slide.neck = j(8.0 - 5.0 * ((b - 0.1) * TAU).cos(), 0.0, 0.0);
        slide.head = j(4.0 - 7.0 * ((b - 0.1) * TAU).cos(), 0.0, 0.0);
        slide.arm_l = Arm {
            fwd: 10.0 + 24.0 * (b * PI).cos(),
            side: 11.0,
            twist: 14.0,
            elbow: 50.0 + 12.0 * (b * PI).cos(),
            wrist: 10.0,
            fingers: fingers(0.3),
            ..Arm::default()
        };
        slide.arm_r = Arm { fwd: 40.0, side: 40.0, elbow: 120.0, fingers: LISTEN, ..Arm::default() };
        // It comes gliding, and the tail after it.
        slide.tail = Tail::trails(0.0) + Tail::lash(b * 0.5, 40.0);
        let mut p = slide.mix(groove(song(b), 1.0), Ease::InOut.over(b, GLIDE + 0.2, HIT - 0.05));
        // Into the turn: a wind-up, and a stop that arrives with the beat.
        p.pelvis.yaw += 8.0 * window(b, GLIDE, GLIDE + 0.5, 0.2);
        p = p.torso(j(0.0, 16.0, 0.0) * window(b, GLIDE - 0.1, GLIDE + 0.45, 0.2) - j(0.0, 14.0, 0.0) * window(b, GLIDE + 0.45, HIT + 0.1, 0.25));
        // Caught: up goes the spine, everything else stays where it was.
        let start = window(t, CAUGHT * BEAT, 7.0 * BEAT, 0.08);
        p = p.torso(j(-7.0, 0.0, 0.0) * start).gaze(j(-6.0, 0.0, -4.0) * start);
        p.arm_l.shrug += 7.0 * start;
        p.arm_r.shrug += 7.0 * start;
        // Oh well.
        let s = shrug(t);
        p = p.gaze(j(-3.0, 0.0, 13.0) * s).torso(j(-3.0, 0.0, 2.0) * s);
        let up = Arm {
            shrug: 26.0,
            fwd: 16.0,
            side: 24.0,
            elbow: 92.0,
            forearm: -78.0,
            wrist: -26.0,
            fingers: Fingers { spread: 0.6, ..fingers(0.1) },
            ..Arm::default()
        };
        p.arm_l = p.arm_l.mix(up, s);
        p.arm_r = p.arm_r.mix(Arm { side: 20.0, ..up }, s);
        p.arm_r.fingers = p.arm_r.fingers.mix(LISTEN, 1.0 - Ease::InOut.over(b, 6.75, 7.0));
        // You.
        let k = point(t);
        p.arm_l.fingers = p.arm_l.fingers.mix(Fingers { thumb: -0.25, ..Fingers::POINT }, k);
        p = p.torso(j(3.0, 9.0, 0.0) * k).gaze(j(1.0, -9.0, 7.0) * k);
        p
    });
    f.hands[1] = on_cup(ctx, 1.0 - Ease::InOut.over(b, 6.7, 7.25));
    f.hand_space = [Space::Chest, Space::Head];
    // A shot on the beat: the finger jumps up, and comes back to you.
    let shot = Ease::Out.over(t, 8.05 * BEAT, 8.2 * BEAT) * (1.0 - 0.75 * Ease::InOut.over(t, 8.3 * BEAT, 8.85 * BEAT));
    let up = (14.0 + 62.0 * shot).to_radians();
    f.hands[0] = hand(
        ctx,
        0,
        Space::Chest,
        vec3(-0.27, -0.04 + 0.13 * shot, 0.40 - 0.05 * shot),
        vec3(0.06, up.sin(), up.cos()),
        vec3(1.0, 0.0, -0.05),
        vec3(-0.5, -0.9, 0.0),
    )
    .held(point(t));
    // Eyes shut; one opens; both; the head has not moved yet.
    let shut_l = track(t, &[((CAUGHT - 0.35) * BEAT, 1.0, Ease::Hold), (CAUGHT * BEAT, 0.0, Ease::InOut)]);
    let shut_r = track(t, &[((CAUGHT + 0.25) * BEAT, 1.0, Ease::Hold), ((CAUGHT + 0.4) * BEAT, 0.0, Ease::InOut)]);
    let seen = window(t, (CAUGHT + 0.2) * BEAT, 7.05 * BEAT, 0.08);
    let glad = Ease::InOut.over(t, 6.95 * BEAT, 7.3 * BEAT);
    f.face = Face { blink_l: shut_l, blink_r: shut_r, wide: 0.75 * seen, pupils: -0.3 * seen, ..Face::default() }
        .smile(0.7)
        .grin(0.7 * glad * (1.0 - 0.5 * smooth((t - 5.4) / 0.6)))
        .blink(blink_at(t, 7.1 * BEAT));
    f.face.blink_r = f.face.blink_r.max(window(t, 8.0 * BEAT, 8.55 * BEAT, 0.08));
    f.face.say_ou = 0.5 * window(t, 0.2, GLIDE * BEAT, 0.2) * (0.5 + 0.5 * (b * TAU).cos());
    f.face = f.face.ears(0.0, 0.0, 0.45 * seen);
    f.look = Look { at: you(ctx), eyes: 1.0, head: 0.65 * Ease::InOut.over(t, (CAUGHT + 0.1) * BEAT, (CAUGHT + 0.55) * BEAT), body: 0.0, ..Look::default() };
    f.skin.opacity = smooth(t / 0.4);
    f.props = headphones(ctx, beat_light(b) * alive);
    notes(&mut f, t, (1.0 - span(t, CAUGHT * BEAT - 0.1, CAUGHT * BEAT + 0.05)).max(span(t, GO_ON * BEAT, 6.0)), false);
    f
}

fn beat_light(b: f32) -> f32 {
    (1.0 - b.rem_euclid(1.0)).powi(3)
}
/// A few notes that rise beside the head.
fn notes(f: &mut Frame, t: f32, k: f32, looped: bool) {
    let c = vec4(0.25, 1.0, 0.55, 0.0);
    let e = Emitter {
        at: Anchor::On(Part::Head, vec3(0.14, 0.14, 0.0)),
        born: Born::Sphere(0.05),
        life: [1.5, 2.1],
        vel: vec3(0.05, 0.24, 0.0),
        sway: 0.04,
        size: [0.03, 0.055, 0.045],
        vary: 0.3,
        color: [c + Vec4::W * 0.55 * k, c + Vec4::W * 0.4 * k, c],
        dot: Dot::Note,
        seed: 8,
        ..Emitter::default()
    };
    f.fx.push(Fx::Emit(if looped { Emitter { now: t, period: IDLE, count: 5, ..e } } else { Emitter { now: t, start: 0.3, secs: 5.7, count: 8, ..e } }));
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let b = t / BEAT;
    f.root = mark();
    f.feet = stance(ctx);
    // Smaller than when it came: this one stays for an hour. For eight beats it forgets where it is.
    let lost = |b: f32| window(b, 13.6, 22.4, 1.4);
    let size = |b: f32| 0.62 + 0.38 * lost(b);
    heels(&mut f, b, size(b));
    f.pose = overlap(t, Lag::default(), |t| {
        let b = t / BEAT;
        let mut p = groove(b, size(b));
        let l = lost(b);
        // Lost in it: chin up, shoulders rolling one after the other.
        p = p.gaze(j(-9.0, 0.0, 4.0) * l);
        p.arm_l.shrug += 8.0 * l * (b * PI).sin();
        p.arm_r.shrug -= 8.0 * l * (b * PI).sin();
        p.arm_l.reach += 9.0 * l * (b * PI).cos();
        p.arm_r.fingers = p.arm_r.fingers.mix(LISTEN, l);
        p
    });
    f.hands[1] = on_cup(ctx, Ease::InOut.over(b, 12.6, 13.8) * (1.0 - Ease::InOut.over(b, 22.0, 23.2)));
    f.hand_space[1] = Space::Head;
    let l = lost(b);
    f.face =
        Face { say_oh: 0.55 * l * window(b.rem_euclid(4.0), 0.1, 1.6, 0.4), say_aa: 0.5 * l * window(b.rem_euclid(4.0), 2.0, 3.6, 0.4), ..Face::default() }
            .smile(0.75)
            .blink(blinks(t, IDLE, 5, 29))
            .blink(Ease::InOut.over(b, 13.4, 14.2) * (1.0 - Ease::InOut.over(b, 21.8, 22.4)))
            .brows(0.5 * l);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 6), 0.8);
    let you = you(ctx);
    let at = glances(t, IDLE, &[(0.0, you), (3.4, page(ctx)), (5.6, you), (6.8, vec3(1.6, ctx.body.eyes + 0.5, 4.0)), (8.0, you)]);
    f.look.head = 0.55 * (1.0 - l);
    toward_pointer(ctx, &mut f, at, 0.0);
    f.props = headphones(ctx, beat_light(b) * 0.7);
    notes(&mut f, t, 0.55, true);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("what-was-that", &[], Arms::Right, 2.7, what),
    Reaction::click("turns-it-up", &[], Arms::Both, 2.9, louder),
    Reaction::click("points-at-its-ears", &[], Arms::Any, 2.6, cannot_hear),
    Reaction::click("dances-at-you", &[], Arms::Both, 2.8, dances),
    Reaction::pulled("sets-them-straight", &[], Arms::Both, 2.7, straightens),
    Reaction::pulled("back-on-the-beat", &[], Arms::Any, 2.9, snaps),
    Reaction::pulled("dances-at-you", &[], Arms::Both, 2.8, dances),
    // Shared ones.
    recycled::ONE_ROUND,
    recycled::FOR_YOU,
    recycled::QUICK_TOES,
    recycled::CHAMPION,
    recycled::THE_SPOT,
    recycled::NO_LEGS,
];

fn ear_cup(m: &Moment, k: usize, off: f32) -> Hand {
    let s = sg(k);
    hand(m.ctx, k, Space::Head, vec3(s * (0.172 + off), 0.062, 0.03), vec3(-s * 0.1, 0.42, -0.9), vec3(-s, 0.0, 0.1), vec3(s * 0.6, -0.75, 0.5))
}
fn what(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.2, 0.38);
    let asks = window(t, 0.55, 1.95, 0.16);
    // The cup away from the ear, and the ear to whoever that was.
    let face = Face { jaw: 0.28 * window(t, 0.62, 0.95, 0.12), squint: 0.3 * asks, brow_up_r: 0.85 * asks, brow_down_l: 0.35 * asks, ..Face::default() }.ears(0.0, 0.0, 0.6 * asks);
    Does { head: 0.6, ..Does::at(m.you, face) }
        .arm(1, up, fingers(0.25), Space::Head, ear_cup(m, 1, 0.055))
        .gaze(j(3.0 * asks, -13.0 * asks, 7.0 * asks))
        .torso(j(8.0 * asks, -5.0 * asks, 0.0))
}
fn louder(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.4, 0.42);
    let beat = (t * std::f32::consts::TAU / BEAT * 0.5).sin().powi(2) * window(t, 0.5, 2.3, 0.3);
    let face = Face::default().blink(0.95 * window(t, 0.4, 2.2, 0.2)).smile(0.8).brows(0.4 * beat);
    let press = 0.008 * beat;
    Does { head: 0.4, ..Does::at(m.you, face) }
        .arm(0, up, fingers(0.2), Space::Head, ear_cup(m, 0, -press))
        .arm(1, up, fingers(0.2), Space::Head, ear_cup(m, 1, -press))
        .gaze(j(9.0 * beat, 0.0, 0.0))
        .torso(j(3.0 * beat, 0.0, 0.0))
        .hips(0.0, -0.012 * beat, 0.0)
}
fn cannot_hear(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.1, 0.4);
    let tap = window(t, 0.5, 0.74, 0.1) + window(t, 0.82, 1.06, 0.1);
    let no = (t * 11.0).sin() * window(t, 1.05, 1.9, 0.2);
    let goal = hand(m.ctx, a, Space::Head, vec3(s * (0.24 - 0.03 * tap), 0.07, 0.05), vec3(-s, 0.12, -0.05), vec3(0.0, 0.0, 1.0), vec3(s * 0.8, -0.7, 0.2));
    let face = Face { pucker: 0.25 * up, ..Face::default() }.brows(0.7 * up).smile(0.45);
    Does::at(m.you, face).arm(a, up, Fingers::POINT, Space::Head, goal).gaze(j(0.0, 9.0 * no, s * 5.0 * up)).shrug(5.0 * up)
}
fn dances(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.3, 0.36);
    let b = (t / BEAT * std::f32::consts::PI).sin();
    let face = Face::default().smile(0.6).grin(0.75).brows(0.35).ears(0.0, 0.0, 0.4);
    let mut d = Does::at(m.you, face).torso(j(0.0, 9.0 * b * k, -5.0 * b * k)).gaze(j(3.0 * (b * b) * k, -6.0 * b * k, 6.0 * b * k)).hips(0.03 * b * k, -0.02 * k + 0.012 * b * b * k, 0.0).tail(wag(t, 0.5 * k));
    for a in 0..2 {
        let s = sg(a);
        // Two finger pistols, one after the other.
        let out = 0.5 + 0.5 * s * b;
        let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.17, -0.02 + 0.05 * out, 0.23 + 0.13 * out), vec3(-s * 0.1, 0.15 + 0.25 * out, 1.0), vec3(-s, 0.0, 0.05), vec3(s * 0.8, -0.8, -0.2));
        d = d.arm(a, k, Fingers { thumb: 0.0, ..Fingers::POINT }, Space::Chest, goal);
    }
    d
}
fn straightens(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.1, 0.42);
    let to = (t * 9.0).sin() * window(t, 0.45, 1.35, 0.2);
    let face = Face { squint: 0.35 * up, ..Face::default() }.brows(0.35 * up).smile(0.6 * smooth((t - 1.4) / 0.2)).blink(blink_at(t, 1.5));
    let at = |k: usize| {
        let h = ear_cup(m, k, 0.0);
        Hand { pos: h.pos + vec3(0.0, 0.012 * to * sg(k), 0.0), ..h }
    };
    Does::at(m.you, face).arm(0, up, fingers(0.25), Space::Head, at(0)).arm(1, up, fingers(0.25), Space::Head, at(1)).gaze(j(2.0 * up, 0.0, 6.0 * to))
}
fn snaps(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.3, 0.4);
    let b = (t / BEAT * std::f32::consts::PI).sin().powi(2);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.25, 0.10 + 0.05 * b, 0.20), vec3(-s * 0.3, 0.8, 0.4), vec3(-s * 0.9, 0.0, 0.4), vec3(s * 0.7, -0.9, 0.0));
    let face = Face::default().blink(0.5 * up).smile(0.6).brows(0.3 * b);
    // Three beats, and it is in again.
    Does { head: 0.5, ..Does::at(m.you, face) }.arm(a, up, Fingers { thumb: 0.5, index: 0.1 + 0.2 * b, middle: 0.35 + 0.5 * b, ring: 0.8, little: 0.85, ..Fingers::default() }, Space::Chest, goal).gaze(j(9.0 * b * up, 0.0, -s * 4.0 * up)).hips(0.0, -0.015 * b * up, 0.0)
}
