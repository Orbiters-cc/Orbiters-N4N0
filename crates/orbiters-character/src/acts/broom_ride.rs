//! Out of the night on a grown, crooked broom: small and far away, round behind the page in one long banked turn, low over the
//! ground toward the viewer, and up on its brakes. Then it rides on: candles and leaves go by, a small winged ball teases it, is
//! caught and gets away, and it goes after it in a dive.
//!
//! The broom flies by itself ([`Ride`]): where it goes says how it turns, banks and noses up and down; the rider sits on what comes
//! out of that, and leans into it a moment later.
//!
//! Reactions (for live touch): it ducks and winks, sways like on a scooter, hops ahead, pats the handle, holds against a pull.
use super::common::over_to;
use super::kit::*;
use super::recycled;

mod make;
mod sky;
use sky::Air;

const INTRO: f32 = 4.6;
const IDLE: f32 = 18.0;

pub(super) const ACT: Act = Act {
    id: "broom-ride",
    intro_len: INTRO,
    idle_len: IDLE,
    echo: 0.0,
    crossfade: 0.6,
    brings: Brings::Nothing,
    still: Still { at: INTRO + 0.8, x: 0.0, low: 0.02, high: 2.05 },
    intro,
    idle,
};

const GRIP: Fingers = Fingers { thumb: 0.70, index: 0.84, middle: 0.88, ring: 0.90, little: 0.90, spread: -0.16 };
const FLAT: Fingers = Fingers { thumb: 0.10, index: 0.16, middle: 0.20, ring: 0.24, little: 0.28, spread: 0.15 };

/// Where it rides: the handle's middle above the ground, the nose toward the page and a little toward the viewer.
const LOW: f32 = 0.66;
const YAW: f32 = 24.0;
/// The rider sits across the handle, turned toward its nose.
const ACROSS: f32 = -62.0;
/// Where the hands are on the handle.
const FRONT: f32 = -0.355;
const BEHIND: f32 = 0.150;

fn rides_at(ctx: &Ctx) -> Vec3 {
    vec3(0.03, LOW + ctx.shin_longer().max(0.0) * 0.8, 0.02)
}

/// The broom at a moment.
#[derive(Clone, Copy)]
struct Ride {
    broom: Place,
    air: Air,
    /// + leaning to the viewer's side: degrees.
    bank: f32,
}
impl Ride {
    fn new(at: Vec3, yaw: f32, nose: f32, bank: f32, air: Air) -> Self {
        Self { broom: place(at, yaw, bank, nose), air, bank }
    }
}

/// The way in, and its speed there.
fn way_in(ctx: &Ctx, t: f32) -> Vec3 {
    let home = rides_at(ctx);
    let keys = [
        (0.00, vec3(-1.75, 2.35, -9.6)),
        (0.70, vec3(-0.10, 1.95, -6.6)),
        (1.45, vec3(0.98, 1.38, -3.6)),
        (2.05, vec3(0.92, 0.80, -1.05)),
        (2.60, vec3(0.40, 0.56, 0.46)),
        (3.15, vec3(-0.10, 0.76, 0.34)),
        (3.75, vec3(-0.02, 0.71, 0.06)),
        (4.30, vec3(0.03, LOW, 0.02)),
        (4.60, vec3(0.03, LOW, 0.02)),
    ];
    curve(t, &keys) - vec3(0.03, LOW, 0.02) + home
}
fn arrives(ctx: &Ctx, t: f32) -> Ride {
    // Measured over a little while: a broom has weight and does not turn at once.
    let speed = |t: f32| (way_in(ctx, (t + 0.13).max(0.26)) - way_in(ctx, (t - 0.13).max(0.0))) / 0.26;
    let heads = |t: f32| {
        let v = speed(t);
        let own = smooth(span(t, 2.25, 3.30));
        v.z.atan2(-v.x).to_degrees() * (1.0 - own) + (YAW + 3.0 * (1.0 - smooth(span(t, 3.2, 4.4)))) * own
    };
    let v = speed(t);
    let fast = (v.length() / 5.0).min(1.0);
    let turning = (heads(t + 0.14) - heads(t - 0.14)) / 0.28;
    let slope = v.y.atan2(vec3(v.x, 0.0, v.z).length().max(0.6)).to_degrees();
    // Into the turn; nose down with the way it goes, and up on the brakes.
    let bank = 52.0 * (turning * 0.42 / 52.0).tanh() * smooth(fast * 2.2);
    let nose = slope * 0.85 * (1.0 - smooth(span(t, 2.4, 2.9))) + 25.0 * window(t, 2.38, 3.75, 0.48) - 5.0 * window(t, 3.45, 4.35, 0.35);
    let slowing = smooth(span(t, 2.1, 3.7));
    let wind = 0.95 * (1.0 - slowing) + CRUISE * slowing;
    let air = Air { gone: -(INTRO - t) * PACE - 0.10 * (1.0 - span(t, 0.0, 3.5)).powi(2) * 4.0, wind, there: smooth(span(t, 0.05, 0.4)), time: t - INTRO };
    Ride::new(way_in(ctx, t), heads(t), nose, bank, air)
}

/// What is far off is drawn small and nearer instead, on the same line from the eye: it looks the same, and the stage ends a few
/// hip heights behind the lane.
fn far_off(f: &mut Frame, z: f32) {
    let c = f.camera;
    let away = c.height * 0.5 / (c.fov * 0.5).to_radians().tan();
    let eye = c.target + Quat::from_rotation_x(-c.pitch.to_radians()) * Vec3::Z * away;
    if z > -0.2 {
        return;
    }
    // Softly from the one to the other.
    let (far, most) = (eye.z - z, eye.z + 1.9);
    let k = (1.0 + (far / most).powi(8)).powf(-0.125);
    let k = k + (1.0 - k) * smooth(span(z, -2.6, -0.2));
    let to = |p: &mut Vec3| *p = eye + (*p - eye) * k;
    let mut hips = f.root.pos + Vec3::Y;
    to(&mut hips);
    f.root.pos = hips - Vec3::Y * k;
    f.root.size = k - 1.0;
    f.feet.iter_mut().for_each(|p| to(&mut p.pos));
    f.hands.iter_mut().for_each(|p| to(&mut p.pos));
    for m in &mut f.meshes {
        to(&mut m.pos);
        m.size *= k;
    }
    for p in &mut f.props {
        to(&mut p.pos);
        p.size *= k;
    }
    for x in &mut f.fx {
        match x {
            Fx::Sprite(Sprite { at: Anchor::At(at), size, .. }) => {
                to(at);
                *size *= k;
            }
            Fx::Ribbon(r) => r.points.iter_mut().for_each(|p| {
                to(&mut p.0);
                p.1 *= k;
            }),
            _ => {}
        }
    }
}

/// How windy it is on its way, and how many passes of the slowest things a second.
const CRUISE: f32 = 0.42;
const PACE: f32 = 1.0 / IDLE;
/// The dive after the ball.
const DIVE: f32 = 8.7;

fn rides(ctx: &Ctx, t: f32) -> Ride {
    let t = t.rem_euclid(IDLE);
    let d = t - DIVE;
    // Up first, then down after it, toward the viewer and the page; past its place, and back.
    let by = curve(d, &[(-0.6, Vec3::ZERO), (0.1, vec3(0.07, 0.075, -0.05)), (0.95, vec3(0.13, -0.11, 0.20)), (1.6, vec3(0.08, -0.04, 0.18)), (2.35, vec3(0.02, 0.085, 0.02)), (3.2, vec3(0.02, -0.012, 0.0)), (4.0, Vec3::ZERO)]);
    let nose = curve(d, &[(-0.7, 0.0), (0.05, 15.0), (0.75, -25.0), (1.35, -14.0), (2.05, 17.0), (2.75, -3.0), (3.6, 0.0)]);
    let yaw_at = |t: f32| {
        let d = t - DIVE;
        curve(d, &[(-0.6, 0.0), (0.2, 9.0), (1.05, -17.0), (1.7, -10.0), (2.5, 10.0), (3.4, 0.0)]) + 5.0 * wave(t, IDLE, 3, 0.0) + 2.5 * wave(t, IDLE, 5, 0.3)
    };
    let turning = (yaw_at(t + 0.15) - yaw_at(t - 0.15)) / 0.30;
    // The air is not a road.
    let rough = noise3(t, IDLE, 13, 61) * vec3(0.010, 0.013, 0.008) + vec3(0.026 * wave(t, IDLE, 2, 0.1), 0.028 * wave(t, IDLE, 5, 0.0), 0.03 * wave(t, IDLE, 3, 0.2));
    let snatch = window(t, 4.55, 5.35, 0.25) + window(t, 5.95, 6.75, 0.28);
    let dive = window(d, 0.15, 2.3, 0.55);
    let air = Air {
        // In the dive the whole sky goes by a good deal faster: one more pass.
        gone: t * PACE + Ease::InOut.over(d, 0.0, 2.6),
        wind: CRUISE + (1.0 - CRUISE) * dive + 0.05 * noise(t, IDLE, 9, 3),
        there: 1.0,
        time: t,
    };
    let up = 2.6 + 1.8 * wave(t, IDLE, 5, 0.17) + 1.0 * noise(t, IDLE, 15, 8);
    Ride::new(rides_at(ctx) + rough + by, YAW + yaw_at(t), up + nose, turning * 0.75 + 6.0 * snatch + 1.5 * noise(t, IDLE, 11, 5), air)
}

/// What the rider does on top of sitting there.
#[derive(Clone, Copy, Default)]
struct Rider {
    /// 0 upright, 1 low over the handle.
    low: f32,
    /// + thrown back.
    back: f32,
}

/// Across the handle, knees together and to the side, the trunk turned back a little toward the viewer.
fn sits(ctx: &Ctx, r: Rider) -> Pose {
    let mut p = Pose { pelvis: j(2.0 + 6.0 * r.low, 0.0, -3.0), spine: j(9.0, 12.0, 2.0), chest: j(7.0, 13.0, 2.0), upper_chest: j(4.0, 9.0, 1.0), neck: j(-5.0, 4.0, -1.0), head: j(-7.0, 4.0, -2.0), ..Pose::default() };
    p = p.torso(j(25.0 * r.low - 15.0 * r.back, -5.0 * r.low, -3.0 * r.low));
    p = p.gaze(j(-20.0 * r.low + 9.0 * r.back, 0.0, 0.0));
    let knee = (92.0f32).min(130.0 - ctx.knee_at_rest());
    p.leg_l = Leg { fwd: 74.0, side: -5.0, out: -6.0, knee, foot: -16.0 };
    p.leg_r = Leg { fwd: 78.0, side: -6.0, out: -5.0, knee, foot: -16.0 };
    let arm = Arm { shrug: -2.0 + 7.0 * r.low, reach: 8.0, fwd: 30.0, side: 14.0, elbow: 30.0, fingers: GRIP, ..Arm::default() };
    (p.arm_l, p.arm_r) = (arm, Arm { reach: 0.0, fwd: 6.0, side: 20.0, ..arm });
    // The tail is a rudder, on the wind behind it.
    p.tail = Tail { lift: 20.0 - 6.0 * r.low, side: 24.0, ..Tail::trails(0.7) }.ess(-8.0, 34.0);
    p
}

/// The whole of it on the broom: the body, its feet in the stirrups, its hands on the handle. `hands`: how much each holds on.
fn mount(f: &mut Frame, ctx: &Ctx, r: &Ride, hands: [f32; 2], pat: f32, seen: f32) {
    let b = &r.broom;
    let seat = make::shaft(0.02) + Vec3::Y * (make::thick(0.02) + ctx.seat() + 0.012);
    let turn = b.turn * Quat::from_rotation_y(ACROSS.to_radians());
    let (y, x, z) = turn.to_euler(crate::glam::EulerRot::YXZ);
    let hips = b.point(seat);
    f.root = Root { pos: hips - Vec3::Y, yaw: y.to_degrees(), pitch: x.to_degrees(), lean: -z.to_degrees(), ..Root::default() };
    f.skin.opacity = seen;
    // The feet, each in its stirrup, which hang from the handle's bands.
    let body = ctx.body;
    let yaw = y.to_degrees();
    for (k, s) in [(0usize, -1.0f32), (1, 1.0)] {
        let sway = 0.012 * noise(r.air.time, IDLE, 31, 70 + k as u32) * (0.6 + r.air.wind);
        let trail = 0.13 * r.air.wind;
        let own = vec3(s * (body.hip_half * 0.55 + 0.012) + sway + trail, -(body.thigh * 0.20 + body.shin * 0.955 + body.ankle), body.thigh * 0.93 - body.shin * 0.20 + if k == 0 { 0.035 } else { -0.015 } + sway);
        let sole = hips + turn * own;
        // Tipped with the broom, as far as an ankle goes along with that.
        let (_, tip, side) = (turn * Quat::from_rotation_y((s * 5.0f32).to_radians())).to_euler(crate::glam::EulerRot::YXZ);
        let (tip, side) = (tip.to_degrees(), -side.to_degrees());
        f.feet[k] = Foot { hold: 1.0, pos: sole, yaw: yaw + s * 5.0, roll: 13.0 + tip * 0.9, bank: s * side * 0.9, knee_out: -2.0 };
        // Under the ball of the foot.
        let ahead = Quat::from_rotation_y(f.feet[k].yaw.to_radians()) * Vec3::Z;
        let tread = sole + ahead * body.ball * 0.62 + Vec3::Y * 0.004;
        let band = b.point(make::shaft(if k == 0 { -0.115 } else { 0.085 }) - Vec3::Y * 0.018);
        let up = (band - tread).normalize();
        let side = (Quat::from_rotation_y(f.feet[k].yaw.to_radians()) * Vec3::X - up * 0.0).normalize();
        let ahead = side.cross(up).normalize();
        let side = up.cross(ahead);
        let q = Quat::from_mat3(&crate::glam::Mat3::from_cols(side, up, ahead));
        let size = (body.foot_half / 0.0845).clamp(0.55, 1.3) * 1.18;
        let mut m = crate::thing::MeshProp::new(&make::made().stirrup, tread, q).keyed(14 + k as u64);
        (m.size, m.opacity) = (Vec3::splat(size), seen);
        f.meshes.push(m);
        let top = tread + up * make::LOOP * size;
        let long = (band - top).length();
        let mut strap = Prop::new(Solid::Box, Vec3::ZERO, vec3(0.019, long + 0.02, 0.0055)).color(vec3(0.075, 0.036, 0.020)).metal(0.0, 0.62);
        strap.opacity = seen;
        f.props.extend(Place { at: (band + top) * 0.5, turn: q }.put(vec![strap]));
    }
    let on = |x: f32| make::shaft(x) + vec3(0.0, make::thick(x) * 0.7, make::thick(x) + 0.004);
    f.hand_space = [Space::Stage; 2];
    let grips = |b: &Place| [
        b.grip(ctx, 0, Space::Stage, on(FRONT) + Vec3::Y * pat, vec3(-0.20, -0.80, -0.56).normalize(), vec3(0.05, -0.57, -0.82).normalize(), vec3(-0.70, -0.45, -0.45)).held(hands[0]),
        b.grip(ctx, 1, Space::Stage, on(BEHIND), vec3(0.20, -0.84, -0.50).normalize(), vec3(-0.05, -0.52, -0.85).normalize(), vec3(0.70, -0.25, -0.65)).held(hands[1]),
    ];
    f.hands = grips(b);
    // On the way in the elbows are where they are once it is there: it sits on the broom as it will.
    let there = smooth(span(r.air.time, -1.0, -0.2));
    if there < 1.0 {
        let home = grips(&place(rides_at(ctx), YAW, 0.0, 0.0));
        for (h, o) in f.hands.iter_mut().zip(home) {
            let off = h.elbow_out - o.elbow_out;
            h.elbow_out = o.elbow_out + (off - 360.0 * (off / 360.0).round()) * there;
        }
    }
}

fn wind_in(f: &mut Frame, r: &Ride, t: f32) {
    // Ears laid back and trembling, the tail streaming, the head never quite still.
    let w = r.air.wind;
    let flap = |hz: f32, lag: f32| (t * hz * std::f32::consts::TAU - lag).sin();
    f.face.ear_back_l += w * (0.42 + 0.10 * flap(5.0, 0.0));
    f.face.ear_back_r += w * (0.42 + 0.10 * flap(5.5, 1.0));
    for (i, p) in f.pose.tail.parts.iter_mut().enumerate() {
        let k = i as f32 / 7.0;
        p[0] += (2.0 + 5.0 * k) * (0.45 + 0.75 * w) * flap(1.5, 4.2 * k);
        p[1] += (1.5 + 3.5 * k) * (0.45 + 0.55 * w) * flap(1.0, 3.6 * k + 1.0);
    }
    f.pose.head += j(0.5 * flap(3.5, 0.0), 0.4 * flap(4.5, 1.0), 0.6 * flap(2.5, 2.0)) * w;
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let r = arrives(ctx, t);
    let seen = span(t, 0.05, 0.35);
    let low = |t: f32| 1.0 - smooth(span(t, 2.15, 2.85));
    let back = |t: f32| window(t, 2.45, 3.55, 0.40);
    f.pose = overlap(t, Lag::default(), |u| {
        let mut p = sits(ctx, Rider { low: 0.12 + 0.80 * low(u), back: back(u) });
        // Its weight goes into the turn before the broom does, and comes out of it after.
        let into = arrives(ctx, (u + 0.10).max(0.0)).bank;
        p = p.torso(j(0.0, 0.0, 0.16 * into)).gaze(j(0.0, 0.0, -0.30 * into));
        p.tail.lift += 9.0 * back(u);
        p.tail.side -= 0.35 * into;
        p
    });
    mount(&mut f, ctx, &r, [1.0, 1.0], 0.0, seen);
    sky::broom(&mut f, &r.broom, r.air, seen);
    sky::ribbon(&mut f, &r.broom, r.air, seen);
    sky::dust(&mut f, t, 84.0, 0.12, |t| {
        let r = arrives(ctx, t);
        (r.broom, r.air)
    });
    far_off(&mut f, r.broom.at.z);
    // The sky is there when it is.
    let here = Air { there: smooth(span(t, 2.2, 3.6)), ..r.air };
    sky::candles(&mut f, here);
    sky::streaks(&mut f, &r.broom, Air { there: smooth(span(t, 1.7, 2.4)), ..r.air });
    sky::leaves(&mut f, &r.broom, Air { there: smooth(span(t, 2.0, 2.6)), wind: r.air.wind.max(0.8 * window(t, 2.0, 3.8, 0.4)), ..r.air });
    let brakes = window(t, 2.50, 3.45, 0.30);
    let glad = smooth(span(t, 3.1, 3.9));
    f.face = Face { squint: 0.40 * low(t), wide: 0.45 * brakes, jaw: 0.10 * brakes, ..Face::default() }.smile(0.45 + 0.30 * glad).grin(0.30 + 0.45 * brakes - 0.15 * glad).blink(blink_at(t, 3.55));
    f.face.ear_up_l = 0.35 * brakes;
    f.face.ear_up_r = 0.35 * brakes;
    let ahead = r.broom.point(vec3(-2.6, 0.6, 0.4));
    f.look = Look { at: ahead.lerp(ctx.you(), smooth(span(t, 1.75, 2.5))), eyes: 1.0, head: 0.62, ..Look::default() };
    wind_in(&mut f, &r, t - INTRO);
    f
}

/// The ball: where it is, how much it is there, how far its wings are folded. In the stage, over an idle.
struct Ball {
    at: Vec3,
    way: Vec3,
    seen: f32,
    folded: f32,
}
const CATCH: f32 = 6.42;
const LET_GO: f32 = 7.95;
fn ball(ctx: &Ctx, t: f32, palm: Vec3) -> Ball {
    let b = ctx.body;
    let (e, s) = (b.eyes - 0.16, b.shoulder_half);
    // Between the head and the snout there is more room on some than on others.
    let near = b.head_front + 0.16;
    let at = |t: f32| {
        let free = curve(
            t,
            &[
                (1.55, vec3(-1.25, 1.85, -0.9)),
                (2.05, vec3(-0.44, e + 0.16, near)),
                (2.35, vec3(-0.33, e - 0.02, near + 0.10)),
                (2.90, vec3(-0.30, e + 0.03, near + 0.10)),
                (3.25, vec3(-0.05, e - 0.13, near + 0.24)),
                (3.55, vec3(0.34, e + 0.02, near - 0.05)),
                (3.85, vec3(0.20, e + 0.12, -0.36)),
                (4.15, vec3(-0.30, e + 0.10, -0.16)),
                (4.45, vec3(-0.16, e - 0.10, near + 0.18)),
                (4.75, vec3(s + 0.16, e - 0.07, near + 0.13)),
                (5.02, vec3(s + 0.17, e - 0.06, near + 0.14)),
                // Out of its fingers.
                (5.20, vec3(s + 0.30, e + 0.18, near - 0.10)),
                (5.60, vec3(s + 0.16, e + 0.13, near + 0.02)),
                (6.05, vec3(s + 0.17, e + 0.02, near + 0.12)),
                (CATCH, vec3(s + 0.15, e - 0.01, near + 0.13)),
            ],
        );
        let hum = vec3((t * 7.0).sin(), (t * 11.0).sin(), (t * 8.3).cos()) * 0.010;
        let away = curve(
            t,
            &[
                (LET_GO, Vec3::ZERO),
                (LET_GO + 0.18, vec3(0.05, 0.07, 0.10)),
                (LET_GO + 0.42, vec3(-0.06, -0.10, 0.30)),
                (LET_GO + 0.72, vec3(-0.48, -0.26, 0.38)),
                (LET_GO + 1.15, vec3(-1.10, -0.35, 0.30)),
                (LET_GO + 1.70, vec3(-1.9, -0.10, 0.0)),
            ],
        );
        let held = smooth(span(t, CATCH - 0.10, CATCH + 0.02));
        (free + hum * (1.0 - held)).lerp(palm, held) + away
    };
    let way = at(t + 0.05) - at(t - 0.05);
    Ball {
        at: at(t),
        way: if way.length() > 0.02 { way } else { vec3(-0.3, 0.0, 1.0) },
        seen: span(t, 1.60, 1.85) * (1.0 - span(t, LET_GO + 0.95, LET_GO + 1.35)),
        folded: window(t, CATCH - 0.02, LET_GO - 0.25, 0.22),
    }
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let r = rides(ctx, t);
    let d = t - DIVE;
    let b = ctx.body;

    let missed = |t: f32| window(t, 4.42, 6.30, 0.36);
    let takes = |t: f32| Ease::InOut.over(t, 5.80, 6.20) * (1.0 - Ease::InOut.over(t, 8.08, 8.55));
    let low = |t: f32| window(t - DIVE, -0.25, 2.05, 0.60);
    let up = |t: f32| window(t - DIVE, 1.65, 3.05, 0.45);
    let pats = window(t, 13.4, 15.3, 0.40);
    let waves = |t: f32| window(t, 15.0, 17.2, 0.45);

    f.pose = overlap(t, Lag::default(), |u| {
        let mut p = sits(ctx, Rider { low: 0.12 + 0.88 * low(u) + 0.10 * window(u, 13.3, 15.4, 0.4), back: 0.8 * up(u) - 0.10 * missed(u) });
        let into = rides(ctx, u + 0.12).bank;
        p = p.torso(j(0.0, 0.0, 0.20 * into)).gaze(j(0.0, 0.0, -0.32 * into));
        // After the ball with the whole trunk.
        p = p.torso(j(6.0, 4.0, 4.0) * window(u, 4.82, 5.40, 0.24) + j(4.0, 4.0, 4.0) * window(u, 6.0, 6.75, 0.28) + j(-3.0, 4.0, 3.0) * waves(u) + j(-5.0 + 2.5 * (u * 21.0).sin(), 3.0, 2.0) * window(u, 11.0, 12.9, 0.4));
        // Head on one side at what it has in its hand.
        p = p.gaze(j(4.0, 5.0, 9.0) * window(u, 6.7, 8.1, 0.4) + j(0.0, 0.0, -7.0) * window(u, 2.4, 3.3, 0.3) + j(-2.0, 0.0, 6.0) * waves(u));
        p.tail += Tail { lift: 9.0 * up(u), ..Tail::default() }.tip(24.0 * window(u, 2.1, 3.4, 0.4), 0.0) + Tail::whip(u - CATCH, 40.0);
        p.tail.side -= 0.30 * into;
        p
    });

    // The right hand lets go for the ball, and for a wave.
    let off = missed(t).max(takes(t)).max(waves(t));
    mount(&mut f, ctx, &r, [1.0, 1.0 - off], pats * 0.050 * (0.5 - 0.5 * ((t - 13.4) * 11.0).cos()), 1.0);
    f.pose.arm_l.fingers = GRIP.mix(FLAT, pats);

    // Its goals: at the ball, then the ball on its palm before the shoulder, then a wave.
    let near = b.head_front + 0.16;
    let snap = Ease::InOut.over(t, 4.94, 5.12);
    let shows = Ease::InOut.over(t, 6.52, 7.25);
    let ready = vec3(b.shoulder_half + 0.17, b.shoulders - 0.17, b.chest_front + 0.10);
    let palm_at = curve(
        t,
        &[
            (4.30, ready),
            (4.80, ready + vec3(0.02, -0.02, -0.03)),
            (5.10, vec3(b.shoulder_half + 0.17, b.eyes - 0.23, near + 0.09)),
            (5.45, ready + vec3(0.03, 0.05, 0.03)),
            (6.02, ready + vec3(0.02, 0.0, 0.0)),
            (CATCH, vec3(b.shoulder_half + 0.16, b.eyes - 0.17, near + 0.08)),
            (7.05, vec3(b.shoulder_half + 0.15, b.shoulders - 0.12, b.chest_front + 0.24)),
            (LET_GO, vec3(b.shoulder_half + 0.15, b.shoulders - 0.13, b.chest_front + 0.24)),
            (LET_GO + 0.25, vec3(b.shoulder_half + 0.15, b.shoulders - 0.12, b.chest_front + 0.24)),
        ],
    );
    let (grabs, offers) = (vec3(-0.25, 0.10, 0.96).normalize(), vec3(-0.10, 0.58, 0.81).normalize());
    let (points, faces) = turned_over((vec3(-0.10, 0.97, 0.16), grabs), (vec3(-0.12, 0.80, -0.55), offers), shows);
    let reach = hand_at(ctx, 1, Space::Stage, palm_at, points, faces, vec3(0.42, -1.0, -0.25));
    let hi = (t * 9.5).sin() * waves(t);
    let wave_hand = hand_at(ctx, 1, Space::Stage, vec3(b.shoulder_half + 0.25 + 0.035 * hi, b.shoulders + 0.10, 0.22), vec3(0.18 + 0.32 * hi, 0.95, 0.05).normalize(), vec3(0.0, -0.05, 1.0), vec3(0.5, -1.0, -0.1));
    let goal = over_to(reach, wave_hand, waves(t));
    f.over.push(Over { hand: 1, hold: off, goal: Reach::To(Space::Stage, goal) });
    let closed = (snap * window(t, 4.9, 5.6, 0.18)).max(window(t, CATCH - 0.08, 7.05, 0.14));
    let open = Fingers { thumb: 0.05, index: 0.10, middle: 0.12, ring: 0.16, little: 0.20, spread: 0.55 };
    let cups = Fingers { thumb: 0.34, index: 0.52, middle: 0.56, ring: 0.58, little: 0.60, spread: 0.0 };
    f.pose.arm_r.fingers = GRIP.mix(open.mix(cups, closed), off);

    let palm = palm_at + faces * 0.052;
    let ball = ball(ctx, t, palm);
    sky::ball(&mut f, ball.at, ball.way, 0.035, t, ball.folded, ball.seen);

    sky::broom(&mut f, &r.broom, r.air, 1.0);
    sky::ribbon(&mut f, &r.broom, r.air, 1.0);
    sky::dust(&mut f, t, 62.0, -9.0, |t| {
        let r = rides(ctx, t);
        (r.broom, r.air)
    });
    sky::candles(&mut f, r.air);
    sky::streaks(&mut f, &r.broom, r.air);
    sky::leaves(&mut f, &r.broom, r.air);

    let sees = window(t, 1.95, 8.6, 0.30);
    let caught = window(t, 6.45, 8.0, 0.30);
    let oops = window(t, 5.05, 5.75, 0.20);
    let laugh = window(t, 11.0, 13.2, 0.45);
    let speed = low(t);
    f.face = Face { squint: 0.42 * speed + 0.25 * caught, wide: 0.35 * window(t, 2.1, 3.3, 0.25) + 0.40 * oops + 0.30 * up(t), jaw: 0.16 * oops + 0.12 * laugh, ..Face::default() }
        .smile(0.45 + 0.35 * caught + 0.30 * laugh + 0.25 * waves(t) + 0.2 * pats)
        .grin(0.35 * speed + 0.45 * caught + 0.50 * laugh)
        .blink(blinks(t, IDLE, 4, 41));
    f.face.blink_r = f.face.blink_r.max(0.95 * window(t, 15.75, 16.45, 0.13));
    f.face.ear_up_l = 0.45 * window(t, 2.0, 3.4, 0.25) + 0.3 * oops + 0.3 * caught;
    f.face.ear_up_r = f.face.ear_up_l;
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.0);
    wind_in(&mut f, &r, t);

    let ahead = r.broom.point(vec3(-2.4, 0.2, 1.6));
    let look = glances(t, IDLE, &[(0.0, ctx.you()), (1.0, ctx.page()), (11.4, ctx.you()), (13.5, ctx.you())]);
    // Behind its head it loses sight of it, and finds it again on the other side.
    let behind = window(t, 3.72, 4.32, 0.12);
    let at = ball.at.lerp(vec3(-0.6, b.eyes, 1.6), behind);
    let look = look.lerp(at, sees * (1.0 - 0.0)).lerp(ahead, window(d, -0.1, 2.0, 0.35)).lerp(r.broom.point(vec3(FRONT, 0.10, 0.30)), 0.8 * window(t, 13.5, 15.0, 0.3));
    toward_pointer(ctx, &mut f, look, 0.62);
    f
}
const TOUCHED: Touched = Touched {
    hangs: &[Hang::seat(Part::Hips, 0.95)],
    temper: Temper::Playful,
    reactions: &[
        Reaction::click("broom-duck-wink", &[Spot::Head, Spot::EarL, Spot::EarR, Spot::Nose], Arms::None, 2.2, rx_duck_wink).with(rx_gold_sparks),
        Reaction::click("broom-scooter-sway", &[Spot::Chest, Spot::ShoulderL, Spot::ShoulderR], Arms::Right, 2.6, rx_scooter_sway).eased(0.3, 0.55),
        Reaction::click("broom-lurch-grin", &[Spot::Back, Spot::Tail], Arms::None, 2.2, rx_lurch_grin).with(rx_gold_sparks),
        Reaction::click("broom-pat-handle", &[Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR], Arms::None, 2.5, rx_pat_handle).with(rx_open_hand),
        Reaction::pulled("broom-stubborn-tilt", &[Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR], Arms::None, 2.3, rx_stubborn_tilt).with(rx_gold_sparks),
        Reaction::pulled("broom-buck-save", &[Spot::Chest, Spot::Head, Spot::Back], Arms::None, 2.3, rx_lurch_grin).with(rx_gold_sparks),
        Reaction::pulled("broom-tail-spark", &[Spot::Tail, Spot::EarL, Spot::EarR], Arms::None, 2.6, rx_whose_tail).with(rx_gold_sparks),
        // Shared ones.
        recycled::HIC,
        recycled::TEETH,
        recycled::WHEW,
        recycled::AWAKE,
        recycled::THE_SPOT,
    ],
};

fn rx_duck_wink(m: &Moment) -> Does {
    let t = m.t;
    let duck = on(t, 0.05, 1.65, 0.26);
    let mut face = Face::default().smile(0.76).grin(0.4 * duck).ears(0.0, 0.25 * duck, 0.45 * duck);
    face.blink_r = on(t, 0.65, 1.30, 0.12);
    Does::at(m.you, face)
        .lifts(vec3(0.0, -0.08 * duck, 0.04 * duck))
        .torso(j(12.0 * duck, 0.0, -m.side * 8.0 * duck))
        .hips(0.0, -0.06 * duck, 0.0)
        .tail(wag(t, 0.85 * duck))
}

/// Look, one hand! That arm is up in the air, and the broom goes from side to side under it.
fn rx_scooter_sway(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.06, 2.1, 0.32);
    let sw = (t * 6.0).sin() * k;
    let face = Face { wide: 0.35 * on(t, 0.05, 0.6, 0.14), ..Face::default() }.smile(0.74).grin(0.7 * k).brows(0.4 * k).ears(0.0, 0.0, 0.45 * k);
    let up = Arm { shrug: 14.0, fwd: 28.0, side: 128.0 + 9.0 * sw, elbow: 42.0 - 16.0 * sw, fingers: Fingers::OPEN, ..Arm::default() };
    Does::at(m.you, face)
        .loose(1, on(t, 0.02, 1.95, 0.34), up)
        .lifts(vec3(0.08 * sw, 0.04 * sw.abs(), 0.0))
        .hips(0.05 * sw, -0.02 * k, 0.0)
        .torso(j(-3.0 * k, 5.0 * sw, 11.0 * sw))
        .tail(wag(t, 0.8 * k))
}

fn rx_lurch_grin(m: &Moment) -> Does {
    let t = m.t;
    let hop = on(t, 0.05, 1.75, 0.26);
    let face = Face { wide: 0.45 * on(t, 0.05, 0.7, 0.14), ..Face::default() }.smile(0.78).grin(0.55 * hop).ears(0.0, 0.0, 0.55 * hop);
    Does::at(m.you, face)
        .lifts(vec3(-0.08 * hop, 0.10 * hop, 0.06 * hop))
        .hips(-0.05 * hop, 0.08 * hop, 0.04 * hop)
        .torso(j(-10.0 * hop, m.side * 12.0 * hop, 0.0))
        .tail(wag(t, 0.9 * hop))
}

/// Good broom: the hand that holds it opens, goes a little farther out, past the knee, and pats it there three times. And a look at
/// you: it likes that.
fn pats(t: f32) -> (f32, f32) {
    // (Up between them; it lies flat on the handle at each.)
    let open = on(t, 0.0, 1.95, 0.30);
    let up = (0.5 - 0.5 * ((t - 0.12) / 0.56 * std::f32::consts::TAU).cos()).powf(0.8) * on(t, 0.12, 1.80, 0.06);
    (open, up)
}
fn rx_pat_handle(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.06, 2.05, 0.32);
    let (open, up) = pats(t);
    let out = make::shaft(FRONT - 0.12) - make::shaft(FRONT);
    let down = 1.0 - smooth((t - 1.55) / 0.3);
    let face = Face::default().smile(0.74).grin(0.5 * (1.0 - down)).brows(0.35 * k).ears(0.0, 0.0, 0.45 * k);
    Does { head: 0.8, ..Does::at(m.you.lerp(m.palms[0], down * k), face) }
        .nudge(0, out * open + vec3(-0.01, 0.105, 0.03) * up)
        .torso(j(7.0 * k, -8.0 * k, 0.0))
        .tail(wag(t, 0.8 * k))
}
fn rx_open_hand(m: &Moment, share: f32, f: &mut Frame) {
    let a = &mut f.pose.arm_l;
    a.fingers = a.fingers.mix(fingers(0.12), pats(m.t).0 * share);
}

/// Who was that? Round to its own tail, and to you again: ah.
fn rx_whose_tail(m: &Moment) -> Does {
    let t = m.t;
    let round = on(t, 0.05, 1.35, 0.34);
    let ah = on(t, 1.3, 2.3, 0.25);
    let tail = own(m, vec3(0.75, m.ctx.body.shoulders - 0.45, -0.45));
    let face = Face { squint: 0.35 * ah, wide: 0.3 * round, ..Face::default() }.smile(0.55 + 0.2 * ah).grin(0.6 * ah).brows(0.45 * round).ears(0.0, 0.0, 0.5);
    Does { head: 0.9, ..Does::at(m.you.lerp(tail, round), face) }
        .torso(j(2.0 * round, 17.0 * round, 3.0 * ah))
        .gaze(j(0.0, 0.0, 6.0 * ah))
        .tail(wag(t, 0.35 + 0.65 * ah))
}

fn rx_stubborn_tilt(m: &Moment) -> Does {
    let t = m.t;
    let k = on(t, 0.06, 1.95, 0.28);
    let wob = (t * 5.5).sin() * k;
    let face = Face { squint: 0.3 * k, ..Face::default() }.smile(0.76).grin(0.5 * k).ears(0.0, 0.0, 0.5 * k);
    Does::at(m.you, face)
        .lifts(vec3(0.06 * wob, 0.12 * k, 0.0))
        .hips(0.04 * wob, 0.07 * k, 0.0)
        .torso(j(-8.0 * k, 8.0 * wob, 12.0 * wob))
        .tail(wag(t, 0.95 * k))
}

fn rx_gold_sparks(m: &Moment, share: f32, f: &mut Frame) {
    if share > 0.05 && m.t < 1.3 {
        f.fx.push(Fx::Emit(Emitter {
            now: m.t,
            at: Anchor::On(Part::Hips, vec3(0.42, -0.05, 0.0)),
            born: Born::Sphere(0.06),
            count: 16,
            life: [0.40, 0.85],
            vel: vec3(0.22, 0.24, 0.04),
            burst: [0.16, 0.38],
            drag: 1.8,
            size: [0.018, 0.030, 0.0],
            color: [vec4(2.6, 2.0, 0.55, 0.95 * share), vec4(2.0, 1.3, 0.35, 0.55 * share), vec4(1.0, 0.6, 0.2, 0.0)],
            dot: Dot::Spark,
            seed: 491,
            ..Emitter::default()
        }));
    }
}

