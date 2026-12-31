//! The cards beside it hang a little crooked. It takes one by the corner, and the other; steps back, thumb out, one eye shut; a hair
//! more. There. Until one slips again, and a cloud of dust with it. They are the page's own cards where it has some.
use super::common::*;
use super::kit::*;
use super::recycled;
use crate::ctx::Card;
use crate::frame::{Over, Reach, Turned};
use crate::hangs::Hangs;
use glam::{Vec2, vec2};
use std::sync::{Arc, OnceLock};

const INTRO: f32 = 11.3;
const IDLE: f32 = 18.0;
pub(super) const ACT: Act = Act { id: "bit-crooked", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: 3.35, x: -0.05, low: 0.95, high: 2.1 }, intro, idle };
const HERE: Root = Root { pos: vec3(0.04, 0.0, -0.26), yaw: -20.0, pitch: 0.0, lean: 0.0, stretch: 0.0, size: 0.0 };
const THERE: Root = Root { pos: vec3(0.17, 0.0, -1.05), yaw: -15.0, pitch: 0.0, lean: 0.0, stretch: 0.0, size: 0.0 };
const WAY: Way = Way {
    gait: Gait { step: 0.54, ..Gait::WALK },
    start: -0.78,
    steps: 4,
    left: true,
    from: vec3(1.25, 0.0, -1.55),
    via: vec3(0.20, 0.0, -1.30),
    to: HERE,
    stride: 0.62,
    turns: 0.55,
};
/// They slip as it walks by; it takes the one by the corner, and turns it; the other; back three steps; the thumb; up to it again;
/// and a fingertip.
const SLIPS: [f32; 3] = [0.55, 0.95, 1.20];
const TAKES: f32 = 2.75;
const TURNS: f32 = 2.85;
const OTHER: f32 = 4.20;
const AWAY: f32 = 5.25;
const THUMB: f32 = 6.95;
const BACK: f32 = 8.30;
const TIP: f32 = 9.80;
/// Backwards: shorter, and the toes first.
const BACKWARD: Gait = Gait { step: 0.50, arms: 9.0, lift: 0.075, heel: 18.0, toes: 2.0, lean: -2.0, ..Gait::WALK };
const UP_TO: Gait = Gait { step: 0.48, ..Gait::WALK };

fn feet(ctx: &Ctx, r: &Root) -> [Foot; 2] {
    ctx.feet(r, 1.0, 7.0)
}
fn walked(ctx: &Ctx, t: f32) -> Walked {
    // A walk's first foot leaves a little before its time.
    const EARLY: f32 = 0.35;
    let way = |a: Root, b: Root, start: f32, g: &Gait, t: f32| a.mix(b, along(t, start, 3, g));
    if t < AWAY - EARLY {
        WAY.walked(ctx, t, feet(ctx, &HERE))
    } else if t < BACK - EARLY {
        walk(ctx, t, AWAY, 3, false, &BACKWARD, feet(ctx, &THERE), |t| way(HERE, THERE, AWAY, &BACKWARD, t))
    } else {
        walk(ctx, t, BACK, 3, true, &UP_TO, feet(ctx, &HERE), |t| way(THERE, HERE, BACK, &UP_TO, t))
    }
}

// The cards.
/// How crooked one hangs when it hangs crooked, degrees: the side toward the character is down.
fn off(c: &Card) -> f32 {
    -(0.85 * c.most).min(4.6)
}
/// A place on a card as it hangs: -1 to 1 each way, + toward the character and up.
fn on(c: &Card, turn: f32, u: f32, v: f32) -> Vec2 {
    c.mid + Vec2::from_angle(turn.clamp(-c.most, c.most).to_radians()).rotate(c.half * vec2(u, v))
}
/// Slips off its nail and swings there: 0 to 1.
fn slips(t: f32, at: f32) -> f32 {
    if t <= at { 0.0 } else { Ease::In.over(t, at, at + 0.10) + 0.55 * wobble(t - at - 0.10, 2.6, 0.16) }
}
/// How high on a card's near side it takes hold: at its lower corner, or as near to that as it comes comfortably.
fn grip(ctx: &Ctx, c: &Card, lower: f32) -> f32 {
    let s = ctx.body.shoulders;
    ((c.mid.y - c.half.y).clamp(s - 0.36 - lower, s + 0.06) - c.mid.y).max(-c.half.y) / c.half.y.max(0.02)
}
/// The left hand under a card's near corner, palm up, as one lifts a frame that hangs down on that side; `off`: so far below it.
fn holds(ctx: &Ctx, c: &Card, turn: f32, v: f32, off: f32) -> Hand {
    let p = on(c, turn, 1.0, v);
    let at = vec3(p.x - 0.060, p.y - 0.022 - off, 0.050);
    // (Low down the fingers point along the arm.)
    let up = 0.42 - 0.75 * smooth((ctx.body.shoulders - 0.25 - p.y) / 0.30);
    let q = Quat::from_rotation_z(turn.to_radians());
    hand_at(ctx, 0, Space::Stage, at, q * vec3(-0.80, up, 0.30), q * vec3(0.20, 0.90, -0.35), vec3(-0.3, -1.0, 0.0))
}
/// One fingertip at the same place, from below.
fn tip(ctx: &Ctx, c: &Card, v: f32, up: f32) -> Hand {
    let p = on(c, 0.0, 1.0, v);
    Hand { elbow_out: 12.0, ..hand_at(ctx, 0, Space::Stage, vec3(p.x + 0.055, p.y - 0.10 + 0.035 * up, 0.08), vec3(-0.40, 0.88, 0.10), vec3(0.75, 0.32, -0.45), vec3(-0.55, -1.0, -0.2)) }
}
/// Its own two, where the page has none to give.
fn panels(f: &mut Frame, h: &Hangs, turns: [f32; 2]) {
    if h.own <= 0.01 {
        return;
    }
    let n = f.props.len();
    let green = vec3(0.10, 0.85, 0.40);
    for (c, turn) in [h.top, h.low].into_iter().zip(turns) {
        let q = Quat::from_rotation_z(turn.to_radians());
        let mut bar = |x: f32, y: f32, w: f32, h: f32, z: f32, color: Vec3, glow: f32| {
            let at = c.mid.extend(0.0) + q * vec3(x, y, z);
            f.props.push(part(Solid::Box, at, vec3(w, h, 0.010), color).turned(0.0, 0.0, -turn).glowing(color * glow));
        };
        let e = 0.012;
        bar(0.0, 0.0, 2.0 * c.half.x, 2.0 * c.half.y, -0.030, vec3(0.012, 0.028, 0.022), 0.0);
        for s in [-1.0, 1.0] {
            bar(0.0, s * c.half.y, 2.0 * c.half.x + e, e, -0.024, green * 0.55, 0.35);
            bar(s * c.half.x, 0.0, e, 2.0 * c.half.y, -0.024, green * 0.55, 0.35);
        }
        // Two lines of something on it.
        bar(0.15 * c.half.x, -0.45 * c.half.y, 1.3 * c.half.x, 0.030, -0.022, vec3(0.22, 0.30, 0.28), 0.0);
        bar(0.42 * c.half.x, -0.45 * c.half.y - 0.055, 0.75 * c.half.x, 0.020, -0.022, vec3(0.12, 0.17, 0.16), 0.0);
    }
    f.props[n..].iter_mut().for_each(|p| p.opacity *= h.own);
}
/// What it all comes to: for the page's cards, or drawn. `third` hangs too low to be reached; it follows by itself.
fn hang(f: &mut Frame, h: &Hangs, top: Turned, low: Turned, third: f32) {
    let (a, b) = (Turned { turn: top.turn.clamp(-h.top.most, h.top.most), ..top }, Turned { turn: low.turn.clamp(-h.low.most, h.low.most), ..low });
    f.cards = match h.given {
        0 => vec![],
        // One card is both of them, one after the other.
        1 => vec![Turned { turn: (a.turn + 0.6 * b.turn).clamp(-h.top.most, h.top.most), ..a }],
        n => [a, b, Turned { turn: third, ..Turned::default() }].into_iter().take(n).collect(),
    };
    panels(f, h, [a.turn, b.turn]);
}

// What it does with them.
/// The arm out straight toward them, thumb up before the open eye.
fn thumb(ctx: &Ctx, bob: f32) -> Hand {
    let b = &ctx.body;
    hand_at(ctx, 1, Space::Chest, vec3(0.012, b.eyes - b.shoulders + b.shoulders_up - 0.085 + bob, 0.86 * b.arm), vec3(-0.80, 0.10, 0.60), vec3(-0.62, 0.0, -0.78), vec3(0.75, -1.0, 0.0))
}
/// `much` of the right hand on its hip.
fn hip(f: &mut Frame, ctx: &Ctx, much: f32) {
    f.over.push(Over { hand: 1, hold: much, goal: Reach::To(Space::Hips, hand_on_hip(ctx, 1)) });
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(Fingers { thumb: -0.1, ..fingers(0.22) }, much);
}
/// Head to one side, as they hang: hm.
fn doubts() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.4);
    p = p.torso(j(2.0, -4.0, -3.0)).gaze(j(-2.0, -4.0, -14.0));
    p.tail = Tail::hangs(0.9).tip(22.0, 0.0);
    p
}
/// At it, with the left hand; `low`: down to the other one.
fn at_it(low: f32) -> Pose {
    let mut p = stand::relaxed();
    p.hips = vec3(-0.03 - 0.01 * low, -0.010 - 0.055 * low, 0.02);
    p = p.torso(j(5.0 + 9.0 * low, -5.0, -3.0 - 7.0 * low)).gaze(j(2.0 * low, -3.0, 4.0));
    // (By itself the arm is half way there: a hand turns over on no way.)
    p.arm_l = Arm { shrug: 5.0, reach: 6.0, fwd: 30.0 - 8.0 * low, side: 26.0, elbow: 84.0 - 44.0 * low, forearm: -55.0, wrist: -14.0, fingers: Fingers { spread: 0.12, ..fingers(0.16) }, ..Arm::default() };
    // Out against the arm that reaches.
    p.tail = Tail::counter(1.0);
    p
}
fn measures() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.35);
    p = p.torso(j(-3.0, -4.0, 2.0)).gaze(j(2.0, 0.0, 7.0));
    p.arm_r = Arm { shrug: 6.0, fwd: 80.0, elbow: 14.0, fingers: Fingers::THUMB_UP, ..Arm::default() };
    p.tail = Tail::hangs(1.0);
    p
}
fn content() -> Pose {
    let mut p = stand::relaxed() + stand::shift(-0.5);
    p = p.torso(j(-3.0, 4.0, 0.0)).gaze(j(-1.0, 2.0, 5.0));
    p.tail = Tail::low_s(0.9);
    p
}
fn winks(mut f: Face, k: f32) -> Face {
    f.blink_l = f.blink_l.max(0.96 * k);
    f.squint += 0.15 * k;
    f
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let h = ctx.hangs();
    let w = walked(ctx, t);
    (f.root, f.feet) = (w.root, w.feet);
    let bobs = window(t, THUMB + 0.45, BACK - 0.5, 0.15);
    f.pose = overlap(t, Lag::default(), |t| {
        let easy = stand::relaxed();
        // Backwards on soft knees.
        let mut soft = easy;
        soft.hips.y -= 0.03;
        let nods = content().gaze(j(11.0, 0.0, 0.0));
        track(
            t,
            &[
                (1.35, easy, Ease::Hold),
                (1.75, doubts(), Ease::InOut),
                (TAKES - 0.45, doubts(), Ease::Hold),
                (TAKES, at_it(0.0), Ease::InOut),
                (OTHER - 0.55, at_it(0.0), Ease::Hold),
                (OTHER, at_it(1.0), Ease::InOut),
                (OTHER + 0.40, at_it(1.0), Ease::Hold),
                (AWAY + 0.30, soft, Ease::InOut),
                (THUMB - 0.45, soft, Ease::Hold),
                (THUMB + 0.30, measures(), Ease::InOut),
                (BACK - 0.35, measures(), Ease::Hold),
                (BACK + 0.10, easy, Ease::InOut),
                (TIP - 0.50, easy, Ease::Hold),
                (TIP - 0.05, at_it(0.0), Ease::InOut),
                (TIP + 0.42, at_it(0.0), Ease::Hold),
                (TIP + 0.98, content(), Ease::InOut),
                (TIP + 1.14, nods, Ease::InOut),
                (INTRO, content(), Ease::InOut),
            ],
        ) + walked(ctx, t).pose * if t < AWAY { 1.0 - smooth((t - AWAY + 0.4) / 0.35) } else if t < BACK { smooth((t - AWAY) / 0.2) * (1.0 - smooth((t - AWAY - 1.6) / 0.4)) } else { smooth((t - BACK) / 0.2) }
    });
    // Down it hangs; up, too far; a hair back.
    let (a, b) = (off(&h.top), off(&h.low));
    let top = a * slips(t, SLIPS[0]) - a * 1.50 * Ease::InOut.over(t, TURNS, TURNS + 0.62) + a * 0.50 * Ease::Out.over(t, TIP, TIP + 0.10) - 0.10 * a * wobble(t - TIP - 0.10, 3.0, 0.2);
    let low = b * slips(t, SLIPS[1]) - b * Ease::InOut.over(t, OTHER + 0.04, OTHER + 0.26) - 0.35 * b * wobble(t - OTHER - 0.22, 3.0, 0.22);
    let third = -1.2 * slips(t, SLIPS[2]) + 1.2 * Ease::InOut.over(t, OTHER + 0.30, OTHER + 0.42) + 0.5 * wobble(t - OTHER - 0.40, 3.0, 0.2);
    // Hand on the corner: there, up with it, and down to the other.
    let (v, u) = (grip(ctx, &h.top, 0.0), grip(ctx, &h.low, 0.42));
    if t < 7.0 {
        let k = Ease::InOut.over(t, TAKES - 0.50, TAKES) * (1.0 - Ease::InOut.over(t, OTHER + 0.36, OTHER + 0.95));
        let far = 0.07 * (1.0 - Ease::InOut.over(t, TAKES - 0.12, TAKES + 0.04)) + 0.06 * window(t, TURNS + 0.72, OTHER, 0.16) + 0.06 * Ease::InOut.over(t, OTHER + 0.30, OTHER + 0.6);
        let over = Ease::InOut.over(t, OTHER - 0.48, OTHER - 0.02);
        f.hands[0] = over_to(holds(ctx, &h.top, top, v, far), holds(ctx, &h.low, low, u, far), over).held(k);
    } else {
        let k = Ease::InOut.over(t, TIP - 0.48, TIP - 0.06) * (1.0 - Ease::InOut.over(t, TIP + 0.18, TIP + 0.66));
        f.hands[0] = tip(ctx, &h.top, v, hit(t, TIP, 0.08, 0.2)).held(k);
        f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(Fingers::POINT, k);
    }
    f.hand_space = [Space::Stage, Space::Chest];
    let out = Ease::InOut.over(t, THUMB - 0.15, THUMB + 0.30) * (1.0 - Ease::InOut.over(t, BACK - 0.42, BACK + 0.02));
    f.hands[1] = thumb(ctx, 0.035 * (t * 6.5).sin() * bobs).held(out);
    // The other hand on its hip: while it looks and lifts, and when all is well.
    hip(&mut f, ctx, Ease::InOut.over(t, 1.30, 1.85) * (1.0 - Ease::InOut.over(t, AWAY - 0.15, AWAY + 0.40)) + Ease::InOut.over(t, TIP - 0.55, TIP - 0.02));
    hang(&mut f, &h, Turned { turn: top, ..Turned::default() }, Turned { turn: low, ..Turned::default() }, third);
    // (It is in front of them once it has come past the tabs.)
    f.front = f32::from(t > 1.0);
    let end = on(&h.top, 0.0, 1.0, v).extend(0.06);
    f.fx.push(sparks(t, TIP + 0.06, end, Dot::Spark, 9, vec3(0.45, 1.0, 0.65), 0.6));

    let hm = window(t, 1.45, TAKES - 0.2, 0.2);
    let shut = window(t, THUMB + 0.15, BACK - 0.25, 0.14);
    let oh = window(t, THUMB + 0.70, BACK - 0.1, 0.2);
    let works = window(t, TAKES - 0.2, TURNS + 0.75, 0.12) + window(t, TIP - 0.3, TIP + 0.15, 0.12);
    let there = window(t, OTHER + 0.2, AWAY + 0.5, 0.2);
    let done = smooth((t - TIP - 0.2) / 0.25);
    f.face = winks(
        Face { squint: 0.55 * hm, frown: 0.25 * hm, brow_down_l: 0.45 * hm + 0.4 * oh, brow_up_r: 0.6 * hm + 0.5 * oh, tongue_out: 0.35 * works.min(1.0), pucker: 0.25 * oh, ..Face::default() }
            .smile(0.35 * (1.0 - hm) * (1.0 - oh) + 0.2 * done)
            .grin(0.45 * done + 0.30 * there)
            .brows(0.45 * done)
            .ears(0.0, 0.0, 0.5 * (1.0 - hm))
            .blink(blink_at(t, 0.85).max(blink_at(t, 2.45)).max(blink_at(t, 5.2)).max(blink_at(t, TIP - 0.9)).max(blink_at(t, TIP + 0.7))),
        shut,
    );
    let at = |c: &Card| on(c, 0.0, 0.55, 0.0).extend(0.35);
    let look = if t < 1.25 || t > TIP + 0.45 { you(ctx) } else if t < OTHER - 0.55 { at(&h.top) } else if t < AWAY + 0.1 { at(&h.low) } else { at(&h.top) };
    f.look = Look { at: look, eyes: 1.0, head: 0.45, ..Look::default() };
    appears(&mut f, t);
    f
}

// It slips again; back with it; stay! Blown on, dusted, rubbed; and measured.
const SLIP: f32 = 2.2;
const HOLDS: f32 = 3.95;
const STAY: f32 = 5.35;
const BLOWS: f32 = 6.75;
const DUSTS: f32 = 9.00;
const DUSTED: f32 = 10.55;
const RUBS: f32 = 12.10;
const SHINES: f32 = 13.15;
const CHECKS: f32 = 14.35;
fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let h = ctx.hangs();
    f.root = HERE;
    f.feet = feet(ctx, &HERE);
    f.front = 1.0;
    let checks = |t: f32| Ease::InOut.over(t, CHECKS, CHECKS + 0.5) * (1.0 - Ease::InOut.over(t, CHECKS + 1.9, CHECKS + 2.45));
    let blow = |t: f32| window(t, BLOWS, BLOWS + 0.95, 0.18);
    f.pose = overlap(t, Lag::default(), |t| {
        let busy = Ease::InOut.over(t, HOLDS - 0.5, HOLDS) * (1.0 - Ease::InOut.over(t, SHINES + 0.35, SHINES + 0.95));
        let mut p = content() + stand::shift(0.08 * wave(t, IDLE, 1, 0.0));
        p = p.mix(at_it(0.0), busy);
        p = p.mix(measures().gaze(j(0.0, 0.0, 4.0)), checks(t));
        // It heard that.
        p = p.torso(j(-2.0, 0.0, 0.0) * window(t, SLIP + 0.12, SLIP + 0.9, 0.12));
        p.arm_l.shrug += 9.0 * window(t, SLIP + 0.10, SLIP + 0.75, 0.10);
        p.arm_r.shrug += 9.0 * window(t, SLIP + 0.10, SLIP + 0.75, 0.10);
        // A breath, and out with it.
        p = p.torso(j(-6.0, 0.0, 0.0) * window(t, BLOWS - 0.55, BLOWS + 0.02, 0.22) + j(7.0, -9.0, 0.0) * blow(t)).gaze(j(-7.0, 0.0, 0.0) * window(t, BLOWS - 0.55, BLOWS + 0.02, 0.22) + j(4.0, -8.0, 0.0) * blow(t));
        p = p.torso(j(0.0, 0.0, 1.5 * (t * 8.5).sin()) * window(t, DUSTS, DUSTED, 0.15));
        p = p.gaze(j(9.0, 0.0, 0.0) * window(t, CHECKS + 2.35, CHECKS + 2.70, 0.15));
        // It heard that too; it says stay; it dusts along.
        p.tail += Tail::puffed() * (0.4 * window(t, SLIP + 0.12, SLIP + 0.9, 0.12)) + Tail::flick(t - STAY, -30.0) + Tail::lash((t - DUSTS) * 1.35, 44.0 * window(t, DUSTS, DUSTED, 0.2));
        p
    });
    drift(&mut f.pose, t, IDLE, 151, 0.7);

    let a = off(&h.top);
    let s = (t * 17.0).sin() * window(t, DUSTS, DUSTED, 0.12);
    let top = a * slips(t, SLIP) - a * 1.12 * Ease::InOut.over(t, HOLDS + 0.06, HOLDS + 0.60) + a * 0.12 * Ease::InOut.over(t, HOLDS + 0.62, HOLDS + 0.85) + 0.35 * s - 0.10 * a * wobble(t - BLOWS - 0.2, 1.8, 0.2);
    let v = grip(ctx, &h.top, 0.0);
    // Its left hand: at the corner; a finger up; behind its back for the brush, and with it; a fingertip that rubs.
    let r = f.root;
    let spot = |t: f32| {
        let (s, c) = (t * 13.0).sin_cos();
        on(&h.top, 0.0, 0.72, (v + 0.25).min(0.8)).extend(0.050) + vec3(0.030 * s, 0.022 * c, 0.0)
    };
    let stay = {
        let p = on(&h.top, 0.0, 1.0, v);
        let wag = (t * 11.0).sin() * window(t, STAY - 0.15, STAY + 0.55, 0.12);
        Hand { elbow_out: 14.0, ..hand_at(ctx, 0, Space::Stage, vec3(p.x + 0.045 + 0.02 * wag, p.y + 0.01, 0.16), vec3(-0.12 + 0.30 * wag, 0.98, 0.0), vec3(-0.35, 0.0, 0.94), vec3(-0.3, -1.0, 0.0)) }
    };
    let behind = Place { at: r.point(vec3(-0.10, 0.93, -ctx.body.stand_half - 0.10)), turn: r.rot() * place(Vec3::ZERO, 0.0, 20.0, 60.0).turn };
    let over_it = {
        let y = |x: f32| on(&h.top, 0.0, 1.0, x);
        let p = y((v + 1.1).min(0.85)).lerp(y(v), Ease::InOut.over(t, DUSTS, DUSTED));
        place(vec3(p.x + 0.045 + 0.045 * s, p.y - 0.15, 0.11), 18.0, 14.0 + 9.0 * s.abs(), -24.0 - 22.0 * s)
    };
    let brush = behind.to(over_it, Ease::InOut.over(t, DUSTS - 0.62, DUSTS)).to(behind, Ease::InOut.over(t, DUSTED + 0.05, DUSTED + 0.65));
    // (Round its side.)
    let round = |a: f32| (span(t, a, a + 0.62) * std::f32::consts::PI).sin();
    let brush = brush.moved_to(brush.at - Vec3::X * 0.11 * (round(DUSTS - 0.62) + round(DUSTED + 0.05)));
    let gets = Ease::InOut.over(t, BLOWS + 1.0, DUSTS - 0.62);
    let has = window(t, DUSTS - 0.64, DUSTED + 0.68, 0.02);
    // (With the backs of its fingers.)
    let rub = hand_at(ctx, 0, Space::Stage, spot(t) + Vec3::Z * 0.02, vec3(-0.66, 0.74, 0.12), vec3(0.45, 0.25, 0.86), vec3(-0.3, -1.0, 0.0));
    let far = 0.07 * (1.0 - Ease::InOut.over(t, HOLDS - 0.12, HOLDS + 0.04));
    let mut hand = over_to(holds(ctx, &h.top, top, v, far), stay, Ease::InOut.over(t, STAY - 0.50, STAY - 0.12));
    hand = over_to(hand, grips(brush, over_it.turn, window(t, DUSTS - 0.45, DUSTED + 0.50, 0.35)), gets);
    hand = over_to(hand, rub, Ease::InOut.over(t, DUSTED + 0.72, RUBS));
    let k = Ease::InOut.over(t, HOLDS - 0.52, HOLDS) * (1.0 - Ease::InOut.over(t, SHINES + 0.05, SHINES + 0.65));
    f.hands[0] = hand.held(k);
    let points = window(t, STAY - 0.45, STAY + 1.0, 0.25);
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(Fingers::POINT, points).mix(GRIP, window(t, BLOWS + 1.0, DUSTED + 0.95, 0.25)).mix(Fingers { thumb: 0.45, ..fingers(0.62) }, window(t, DUSTED + 1.0, SHINES + 0.35, 0.35));
    if has > 0.01 {
        duster(&mut f, brush, has);
    }
    f.hands[1] = thumb(ctx, 0.03 * (t * 6.5).sin() * window(t, CHECKS + 0.45, CHECKS + 1.5, 0.15)).held(checks(t));
    f.hand_space = [Space::Stage, Space::Chest];
    hip(&mut f, ctx, 1.0 - Ease::InOut.over(t, CHECKS - 0.10, CHECKS + 0.45) * (1.0 - Ease::InOut.over(t, CHECKS + 1.95, CHECKS + 2.55)));

    let dust = 0.9 * Ease::Out.over(t, SLIP + 0.08, SLIP + 0.5) - 0.45 * Ease::InOut.over(t, BLOWS + 0.15, BLOWS + 0.85) - 0.45 * Ease::InOut.over(t, DUSTS + 0.1, DUSTED);
    let shine = span(t, SHINES, SHINES + 0.75);
    hang(&mut f, &h, Turned { turn: top, dust: dust.max(0.0), shine: if shine < 1.0 { shine } else { 0.0 }, ..Turned::default() }, Turned { turn: 0.25 * wobble(t - SLIP - 0.12, 2.6, 0.2), ..Turned::default() }, 0.0);
    // Dust: down with the card; off with a breath; and off with the feathers.
    let mid = on(&h.top, 0.0, 0.55, -0.7).extend(0.05);
    f.fx.push(motes(t, mid, vec3(0.45 * h.top.half.x, 0.04, 0.04), SLIP + 0.08, 0.15, 16, vec3(0.0, -0.10, 0.04), 1.0));
    f.fx.push(motes(t, on(&h.top, 0.0, 0.7, v * 0.5).extend(0.06), vec3(0.05, 0.10, 0.04), BLOWS + 0.12, 0.65, 26, vec3(-0.75, 0.12, 0.10), 1.0));
    f.fx.push(motes(t, on(&h.top, 0.0, 0.95, 0.0).extend(0.10), vec3(0.05, 0.7 * h.top.half.y, 0.04), DUSTS + 0.05, DUSTED - DUSTS, 22, vec3(0.08, -0.02, 0.10), 0.9));
    let gleam = on(&h.top, 0.0, 0.72, (v + 0.25).min(0.8)).extend(0.08);
    let star = hit(t, SHINES + 0.28, 0.10, 0.50);
    f.fx.push(Fx::Sprite(sprite(Anchor::At(gleam), 0.16 * star, vec4(1.0, 1.0, 1.0, star), Dot::Star)));

    let heard = window(t, SLIP + 0.10, SLIP + 1.0, 0.10);
    let sigh = window(t, SLIP + 1.05, HOLDS - 0.1, 0.2);
    let works = window(t, HOLDS - 0.2, HOLDS + 0.8, 0.12) + window(t, RUBS - 0.1, SHINES - 0.05, 0.15);
    let strict = window(t, STAY - 0.3, STAY + 0.75, 0.2);
    let draws = window(t, BLOWS - 0.55, BLOWS, 0.15);
    let shut = window(t, CHECKS + 0.35, CHECKS + 1.8, 0.15);
    let proud = window(t, SHINES + 0.1, SHINES + 1.2, 0.2) + window(t, CHECKS + 2.2, CHECKS + 3.3, 0.25);
    let quiet = (heard + sigh + strict + draws + blow(t)).min(1.0);
    f.face = winks(
        Face {
            wide: 0.5 * heard,
            squint: 0.35 * strict + 0.2 * works.min(1.0),
            frown: 0.3 * strict,
            brow_down_l: 0.35 * strict,
            brow_up_r: 0.5 * strict + 0.4 * shut,
            sad: 0.35 * sigh,
            tongue_out: 0.30 * works.min(1.0),
            jaw: 0.22 * draws,
            pucker: 0.95 * blow(t),
            breath: 0.7 * draws,
            ..Face::default()
        }
        .smile(0.5 * (1.0 - quiet))
        .grin(0.45 * proud + 0.25 * (1.0 - smooth((t - SLIP) / 0.1)) + 0.25 * smooth((t - 17.0) / 0.8))
        .brows(0.6 * heard + 0.4 * proud)
        .ears(0.0, 0.0, 0.45 + 0.5 * heard)
        .blink(blink_at(t, 1.3).max(blink_at(t, SLIP + 0.95)).max(0.9 * window(t, SLIP + 1.2, SLIP + 1.55, 0.12)).max(blink_at(t, STAY + 0.8)).max(blink_at(t, DUSTS - 0.5)).max(blink_at(t, DUSTED + 0.6)).max(blink_at(t, SHINES + 0.9)).max(blink_at(t, CHECKS + 2.1)).max(blink_at(t, 17.2))),
        shut,
    );
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 5) * (1.0 - (draws + blow(t)).min(1.0)), 1.0);
    let y = you(ctx);
    let card = on(&h.top, 0.0, 0.6, v * 0.5).extend(0.30);
    let at = glances(t, IDLE, &[(0.0, y), (SLIP + 0.55, card), (SHINES + 0.25, y), (CHECKS - 0.1, card), (CHECKS + 2.1, y)]);
    f.look.head = 0.42;
    toward_pointer(ctx, &mut f, at, 0.35);
    f
}

// The brush.
/// The feathers: tongues in rings round the stick, the fluff at their tips lighter.
fn plume() -> &'static Arc<Mesh> {
    static M: OnceLock<Arc<Mesh>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = Mesh::default();
        let (deep, tip) = (vec3(0.36, 0.05, 0.30), vec3(0.92, 0.42, 0.72));
        for i in 0..150 {
            let h = |c: u32| crate::fx::hash(9, i, c);
            let y = 0.012 + 0.125 * (i as f32 / 150.0);
            let round = i as f32 * 2.399;
            let out = 1.25 - 0.95 * (i as f32 / 150.0) + 0.55 * (h(1) - 0.5);
            let dir = vec3(round.sin() * out.sin(), out.cos(), round.cos() * out.sin());
            let long = 0.075 + 0.055 * h(2);
            let side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
            let base = m.positions.len() as u32;
            for k in 0..=6 {
                let x = k as f32 / 6.0;
                // It hangs over at its tip.
                let at = Vec3::Y * y + dir * long * x - Vec3::Y * (0.030 + 0.045 * h(4)) * x * x;
                let w = (0.011 + 0.005 * h(3)) * (x * 2.85).sin().max(0.04);
                let c = deep.lerp(tip, x * x).extend(1.0);
                for s in [-1.0, 0.0, 1.0] {
                    m.positions.push(at + side * w * s + dir.cross(side) * 0.004 * (1.0 - s * s) as f32);
                    m.normals.push((dir * 0.5 + dir.cross(side) * -0.6 + side * 0.35 * s + Vec3::Y * 0.2).normalize());
                    m.colors.push(c);
                }
            }
            for k in 0..6u32 {
                for s in 0..2u32 {
                    let a = base + k * 3 + s;
                    m.indices.extend([a, a + 1, a + 3, a + 1, a + 4, a + 3]);
                }
            }
        }
        m.materials.push(Material { rough: 0.95, plush: 0.8, ..Material::default() });
        m.new()
    })
}
/// Built up along y from the hand's place.
fn duster(f: &mut Frame, p: Place, there: f32) {
    let n = f.props.len();
    let mut feathers = MeshProp::new(plume(), p.point(Vec3::Y * 0.115), p.turn);
    feathers.opacity = there;
    f.meshes.push(feathers);
    let wood = vec3(0.42, 0.20, 0.07);
    f.props.extend(p.put(vec![
        part(Solid::Cylinder, vec3(0.0, 0.03, 0.0), vec3(0.018, 0.25, 0.018), wood).metal(0.0, 0.4),
        part(Solid::Sphere, vec3(0.0, -0.10, 0.0), vec3(0.028, 0.028, 0.028), wood).metal(0.0, 0.4),
        part(Solid::Cylinder, vec3(0.0, 0.120, 0.0), vec3(0.026, 0.022, 0.026), vec3(0.40, 0.28, 0.10)).metal(0.4, 0.55),
    ]));
    f.props[n..].iter_mut().for_each(|p| p.opacity *= there);
}
/// Everything here is in the stage's own axes: the edge does not move with it.
fn grips(p: Place, turn: Quat, out: f32) -> Hand {
    // (Behind its back the hand lies as the arm has it.)
    Hand { hold: 1.0, pos: p.at + p.turn * vec3(-0.024, 0.0, -0.019), turn: 0.9 * out, fingers: turn * vec3(-0.60, 0.15, 0.75), palm: turn * vec3(0.78, 0.0, 0.62), elbow_out: 0.0 }
}
const GRIP: Fingers = Fingers { thumb: 0.5, index: 0.75, middle: 0.8, ring: 0.85, little: 0.88, spread: -0.1 };
#[allow(clippy::too_many_arguments)]
fn motes(now: f32, at: Vec3, room: Vec3, start: f32, secs: f32, count: u32, vel: Vec3, k: f32) -> Fx {
    let c = vec4(0.72, 0.70, 0.62, 0.0);
    Fx::Emit(Emitter { now, at: Anchor::At(at), born: Born::Box(room), start, secs, count, life: [0.7, 1.4], vel, random: 0.10, sway: 0.05, drag: 0.8, pull: vec3(0.0, -0.06, 0.0), size: [0.03, 0.075, 0.11], color: [c, c + Vec4::W * 0.26 * k, c], add: 0.2, dot: Dot::Smoke, spin: 40.0, seed: 5, ..Emitter::default() })
}

const TOUCHED: Touched = Touched {
    hangs: &[Hang::empty(Part::HandL), Hang::empty(Part::HandR)],
    temper: Temper::Busy,
    reactions: &[
        Reaction::click("now-i-am-crooked", &[], Arms::None, 2.8, crooked),
        Reaction::click("frames-you", &[], Arms::Both, 3.2, frames),
        Reaction::click("holds-on-to-the-page", &[], Arms::Left, 2.6, holds_it),
        Reaction::click("straightens-you-too", &[], Arms::Right, 3.0, straightens).nth(3, 99),
        Reaction::pulled("now-i-am-crooked", &[], Arms::None, 2.8, crooked),
        Reaction::pulled("holds-on-to-the-page", &[], Arms::Left, 2.6, holds_it),
        Reaction::pulled("frames-you", &[], Arms::Both, 3.2, frames),
        // Shared ones.
        recycled::ACHOO,
        recycled::INSPECTS,
        recycled::STRAIGHTER,
        recycled::KNUCKLES,
        recycled::ACHOO_AFTER,
    ],
};
/// It stays the way it was pushed, all of it out of true; notices; and comes upright bit by bit.
fn crooked(m: &Moment) -> Does {
    let t = m.t;
    let k = Ease::Out.over(t, 0.0, 0.25) * (1.0 - 0.35 * Ease::Out.over(t, 1.25, 1.40) - 0.35 * Ease::Out.over(t, 1.60, 1.75) - 0.30 * Ease::Out.over(t, 1.95, 2.10));
    let sees = window(t, 0.45, 1.3, 0.15);
    let done = window(t, 2.1, 2.8, 0.15);
    let face = Face { squint: 0.3 * sees, ..Face::default() }.brows(0.7 * sees + 0.4 * done).grin(0.6 * done).smile(0.3).ears(0.0, 0.0, 0.5 * done).blink(blink_at(t, 0.7));
    Does { head: 0.4, ..Does::at(m.you, face) }.torso(j(0.0, 0.0, -m.side * 12.0 * k)).gaze(j(0.0, 0.0, -m.side * 12.0 * k)).hips(m.side * 0.035 * k, 0.0, 0.0).tail(wag(t, done))
}
/// Thumbs and fingers make a frame, and you are in it.
fn frames(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.6, 0.40);
    let near = 0.05 * window(t, 1.0, 2.2, 0.35);
    let b = &m.ctx.body;
    let y = b.eyes - b.shoulders + b.shoulders_up - 0.03;
    let l = hand_at(m.ctx, 0, Space::Chest, vec3(-0.165, y - 0.135, 0.36 + near), vec3(0.10, 0.98, 0.0), vec3(0.15, 0.0, 1.0), vec3(-1.0, -0.6, 0.0));
    let r = hand_at(m.ctx, 1, Space::Chest, vec3(0.165, y + 0.115, 0.36 + near), vec3(-0.10, -0.98, 0.0), vec3(-0.15, 0.0, 1.0), vec3(1.0, 0.35, 0.0));
    let shape = Fingers { thumb: -0.1, index: 0.0, middle: 0.7, ring: 0.8, little: 0.85, spread: 0.1 };
    let mut face = Face::default().grin(0.5 * k).smile(0.4 * k).brows(0.4 * k).ears(0.0, 0.0, 0.5 * k);
    face.blink_l = 0.95 * window(t, 0.6, 2.2, 0.14);
    Does { head: 0.8, ..Does::at(m.you, face) }.arm(0, k, shape, Space::Chest, l).arm(1, k, shape, Space::Chest, r).torso(j(4.0 * k, 0.0, 0.0)).gaze(j(0.0, 0.0, 8.0 * window(t, 1.0, 2.2, 0.3)))
}
/// If it goes, the page goes too.
fn holds_it(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.02, 1.95, 0.38);
    let to = m.root.rot().inverse() * (vec3(m.ctx.edge() + 0.0, m.ctx.body.shoulders + 0.06, 0.12) - m.root.pos);
    let goal = hand_at(m.ctx, 0, Space::Root, to, vec3(-0.55, 0.62, 0.35), vec3(0.50, 0.05, 0.80), vec3(-0.45, -1.0, 0.0));
    let scare = window(t, 0.05, 0.9, 0.12);
    let phew = window(t, 1.0, 1.7, 0.18);
    let face = Face { wide: 0.7 * scare, jaw: 0.15 * scare, pucker: 0.6 * phew, ..Face::default() }.brows(0.8 * scare).blink(0.9 * phew).ears(0.4 * scare, 0.0, 0.3 * phew).smile(0.4 * smooth((t - 1.6) / 0.3));
    Does { head: 0.7, ..Does::at(m.you.lerp(vec3(m.ctx.edge(), 1.5, 0.5), window(t, 0.05, 1.0, 0.1)), face) }.arm(0, k, Fingers { spread: 0.25, ..fingers(0.12) }, Space::Root, goal).torso(j(2.0 * k, 0.0, -6.0 * k)).hips(-0.02 * k, -0.02 * k, 0.0).shrug(6.0 * scare)
}
/// A finger, with great care: tap, tap.
fn straightens(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.3, 0.38);
    let taps = hit(t, 0.85, 0.07, 0.16) + hit(t, 1.2, 0.07, 0.16);
    let goal = hand(m.ctx, 1, Space::Chest, vec3(0.16 - 0.03 * taps, 0.12, 0.43), vec3(-0.45, 0.35, 0.80), vec3(-0.55, -0.75, 0.0), vec3(0.9, -1.0, 0.0));
    let done = window(t, 1.6, 2.8, 0.2);
    let face = Face { squint: 0.5 * window(t, 0.3, 1.5, 0.15), tongue_out: 0.35 * window(t, 0.4, 1.5, 0.12), ..Face::default() }.grin(0.7 * done).brows(0.5 * done).ears(0.0, 0.0, 0.5 * done);
    Does { head: 0.8, ..Does::at(m.you, face) }.arm(1, k, Fingers::POINT, Space::Chest, goal).torso(j(5.0 * k, 0.0, 0.0)).gaze(j(9.0 * hit(t, 1.8, 0.12, 0.2), 0.0, 9.0 * window(t, 0.3, 1.5, 0.2)))
}
