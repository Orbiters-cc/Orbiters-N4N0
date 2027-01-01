//! Walks into the lane carrying a bamboo fishing rod, casts a bobber into a glowing floor ripple, and fishes. What it pulls out are up
//! to three of the person's own models in turn ([`crate::hat`]); without any, nothing ever bites for long.
use crate::linear::Linear as _;
use super::kit::*;
use super::recycled;
use crate::hat::Thing;
use std::sync::Arc;

const INTRO: f32 = 3.8;
/// Once round of it, and three: what is on the hook is another thing each time.
const CAST: f32 = 12.0;
const IDLE: f32 = 3.0 * CAST;
/// Just before that comes out of the water ([`crate::extras::shows_at`]).
pub const SHOWS: f32 = INTRO + 2.0;

pub const ACT: Act = Act { id: "pond-angler", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.6, brings: Brings::Catch, still: Still { at: INTRO + 1.0, x: -0.12, low: -0.25, high: 2.15 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[Hang::line(Part::HandR)], temper: Temper::Busy, reactions: OWN };

const GRIP_R: Fingers = Fingers { thumb: 0.78, index: 0.92, middle: 0.94, ring: 0.94, little: 0.94, spread: -0.18 };
const GRIP_L: Fingers = Fingers { thumb: 0.86, index: 0.92, middle: 0.94, ring: 0.94, little: 0.94, spread: -0.16 };

fn mark() -> Root {
    Root::at(vec3(0.01, 0.0, -0.04), -12.0)
}

fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.14, 10.0);
    [l.moved(0.09, -0.02, -8.0), r.moved(-0.07, 0.02, 12.0)]
}

fn ripple_pos() -> Vec3 {
    vec3(-0.14, 0.0, 0.44)
}

/// Exact hand orientation matching `rig.rs` `onto(-Vec3::Y, -Vec3::X, fingers, palm)` for HandR.
fn hand_r_basis(dir: Vec3) -> (Vec3, Vec3, Quat) {
    let z_axis = dir.normalize_or(Vec3::Z); // thumb side (+Z of HandR)
    // Palm looks roughly inward (-X) and slightly up so wrist stays neutral (< 35 deg).
    let want_palm = vec3(-0.88, 0.36, -0.18);
    let palm = (want_palm - z_axis * want_palm.dot(z_axis)).normalize_or(-Vec3::X);
    // Right-handed cross: palm x fingers = +z_axis => fingers = z_axis x palm.
    let fingers = z_axis.cross(palm).normalize_or(-Vec3::Y);
    // HandR local axes: +X = -palm, +Y = -fingers, +Z = z_axis.
    let rot = Quat::from_mat3(&glam::Mat3::from_cols(-palm, -fingers, z_axis));
    (fingers, palm, rot)
}

fn hand_l_basis(dir: Vec3) -> (Vec3, Vec3) {
    let z_axis = dir.normalize_or(Vec3::Z); // thumb side (+Z of HandL)
    // Palm looks roughly inward (+X) and slightly up.
    let want_palm = vec3(0.84, 0.44, -0.16);
    let palm = (want_palm - z_axis * want_palm.dot(z_axis)).normalize_or(Vec3::X);
    // For HandL: fingers x palm = +z_axis => fingers = palm x z_axis.
    let fingers = palm.cross(z_axis).normalize_or(-Vec3::Y);
    (fingers, palm)
}

/// Patient fishing stance: staggered feet, slight attentive forward lean, tail swept cleanly to the right.
fn rest_pose(_ctx: &Ctx) -> Pose {
    let mut p = stand::relaxed() + stand::shift(-0.22);
    p.hips += vec3(0.0, -0.06, 0.01);
    p.pelvis += j(5.0, -6.0, 1.5);
    p.spine += j(6.0, -4.0, 0.5);
    p.chest += j(4.5, -3.0, 0.0);
    p.upper_chest += j(2.0, -2.0, 0.0);
    p.neck += j(-6.5, 4.0, -1.0);
    p.head += j(-3.5, 5.0, -1.5);
    p.arm_r = Arm { shrug: -1.0, reach: 10.0, fwd: 44.0, side: 8.0, twist: 10.0, elbow: 76.0, forearm: 0.0, wrist: 0.0, wrist_side: 0.0, fingers: GRIP_R };
    p.arm_l = Arm { shrug: 0.0, reach: 14.0, fwd: 54.0, side: 6.0, twist: 20.0, elbow: 72.0, forearm: 0.0, wrist: 0.0, wrist_side: 0.0, fingers: GRIP_L };
    p.tail = Tail::hangs(1.0);
    p
}

/// Hand goals in Root space during rest/idle: `(right_hand_pos, rod_dir, left_hand_hold, left_hand_pos)`.
fn rod_kinematics(ctx: &Ctx, tug: f32, rest_shoulder: f32, breath_v: f32, sway: f32) -> (Vec3, Vec3, f32, Vec3) {
    let b = ctx.body;
    // Right hand holds the cork grip cleanly at waist-right, inside lane.
    let base_r = vec3(b.waist_side * 0.90 + 0.012 * sway, 1.0 + 0.02 + 0.012 * breath_v, b.chest_front + 0.16);
    let r_pos = base_r + vec3(-0.01, 0.14, -0.05) * tug + vec3(-0.04, 0.10, 0.04) * rest_shoulder;

    // Direction the bamboo rod points from the right palm (in Root axes): forward, up, and across toward the floor ripple.
    // During rest_shoulder (idle ~9.0s), swing the rod cleanly OUTSIDE the trunk on the pool side (-X) so the line never crosses the body!
    let base_dir = vec3(-0.40, 0.58 + 0.04 * breath_v, 0.71).normalize();
    let tug_dir = vec3(-0.22, 0.89, 0.40).normalize();
    let sh_dir = vec3(-0.68, 0.64, 0.36).normalize();
    let dir = base_dir.lerp(tug_dir, tug).lerp(sh_dir, rest_shoulder).normalize();

    // Left hand grips further up the bamboo shaft along the exact rod centerline.
    let (_, _, q_r) = hand_r_basis(dir);
    let s = b.arm / 0.56;
    let l_pos = r_pos + q_r * vec3(-0.022 * s, -0.012 * s, 0.145 * s);
    let l_hold = (1.0 - rest_shoulder * 1.35).clamp(0.0, 1.0);
    (r_pos, dir, l_hold, l_pos)
}

/// Local-space rod tip inside `Part::HandR` coordinates (matches `build_rod_worn`).
fn rod_tip_local(ctx: &Ctx, bend_extra: f32) -> Vec3 {
    let s = ctx.body.arm / 0.56;
    let palm_x = -0.018 * s;
    let palm_y = -0.010 * s;
    let tip_dip = (18.0 + 18.0 * bend_extra).to_radians();
    let seg_z = 0.68 * s + 0.11 * s * tip_dip.cos();
    let seg_y = palm_y - (0.058 + 0.070 * bend_extra) * s - 0.11 * s * tip_dip.sin();
    vec3(palm_x, seg_y, seg_z)
}

/// Builds the bamboo fishing rod worn on `Part::HandR` so its cork grip sits squarely inside the closed right fist
/// and extends forward along `+Z` through the closed left fist.
fn build_rod_worn(ctx: &Ctx, bend_extra: f32) -> Vec<Prop> {
    let s = ctx.body.arm / 0.56;
    let bamboo = vec3(0.38, 0.26, 0.09);
    let bamboo_tip = vec3(0.46, 0.34, 0.12);
    let cork = vec3(0.28, 0.17, 0.08);
    let brass = vec3(0.68, 0.50, 0.16);
    let reel_dark = vec3(0.12, 0.17, 0.22);
    let palm_x = -0.018 * s;
    let palm_y = -0.010 * s;

    let mut v = Vec::new();
    // Cork handle centered right through the closed right fist along +Z (extends ahead for left hand too).
    v.push(
        Prop::new(Solid::Cylinder, vec3(palm_x, palm_y, 0.06 * s), vec3(0.026 * s, 0.28 * s, 0.026 * s))
            .turned(0.0, 90.0, 0.0)
            .color(cork)
            .metal(0.0, 0.85)
            .worn(Part::HandR),
    );
    // Brass butt cap.
    v.push(
        Prop::new(Solid::Cylinder, vec3(palm_x, palm_y, -0.08 * s), vec3(0.032 * s, 0.022 * s, 0.032 * s))
            .turned(0.0, 90.0, 0.0)
            .color(brass)
            .metal(0.75, 0.25)
            .worn(Part::HandR),
    );
    // Small brass/slate spinning reel slung neatly underneath the rod between the two hands.
    v.push(
        Prop::new(Solid::Cylinder, vec3(palm_x, palm_y - 0.038 * s, 0.075 * s), vec3(0.044 * s, 0.026 * s, 0.044 * s))
            .turned(0.0, 0.0, 90.0)
            .color(reel_dark)
            .metal(0.6, 0.3)
            .worn(Part::HandR),
    );
    v.push(
        Prop::new(Solid::Cylinder, vec3(palm_x, palm_y - 0.038 * s, 0.075 * s), vec3(0.026 * s, 0.034 * s, 0.026 * s))
            .turned(0.0, 0.0, 90.0)
            .color(brass)
            .metal(0.8, 0.25)
            .worn(Part::HandR),
    );

    // Three tapered bamboo segments arcing gently downward (-Y in HandR space) toward the bobber.
    let segs = [
        (0.28 * s, 0.24 * s, 0.020 * s, 0.0f32, 0.0f32),
        (0.49 * s, 0.22 * s, 0.015 * s, -0.018 * s - 0.024 * bend_extra * s, 7.0 + 9.0 * bend_extra),
        (0.68 * s, 0.22 * s, 0.010 * s, -0.058 * s - 0.070 * bend_extra * s, 18.0 + 18.0 * bend_extra),
    ];
    for (i, &(z, len, diam, dy, dip)) in segs.iter().enumerate() {
        v.push(
            Prop::new(Solid::Cylinder, vec3(palm_x, palm_y + dy, z), vec3(diam, len, diam))
                .turned(0.0, 90.0 + dip, 0.0)
                .color(if i == 2 { bamboo_tip } else { bamboo })
                .metal(0.0, 0.55)
                .worn(Part::HandR),
        );
        v.push(
            Prop::new(Solid::Cylinder, vec3(palm_x, palm_y + dy * 0.55, z - len * 0.45), vec3(diam * 1.28, 0.010 * s, diam * 1.28))
                .turned(0.0, 90.0 + dip * 0.5, 0.0)
                .color(brass * 0.78)
                .metal(0.45, 0.35)
                .worn(Part::HandR),
        );
    }
    v
}

/// Computes the exact world-space tip of the rod matching the worn `Part::HandR` prop.
fn rod_tip_world(ctx: &Ctx, root: &Root, r_pos: Vec3, dir: Vec3, bend_extra: f32) -> Vec3 {
    let (_, _, q_local) = hand_r_basis(dir);
    let q_world = root.rot() * q_local;
    root.point(r_pos) + q_world * rod_tip_local(ctx, bend_extra)
}

/// Cute classic red-and-white bobber floating on the floor ripple.
fn push_bobber(f: &mut Frame, pos: Vec3, scale: f32) {
    if scale <= 0.01 {
        return;
    }
    let r = 0.058 * scale;
    f.props.push(
        Prop::new(Solid::Sphere, pos + vec3(0.0, r * 0.52, 0.0), Vec3::splat(r)).color(vec3(0.90, 0.14, 0.10)).metal(0.0, 0.25).glowing(vec3(0.20, 0.03, 0.02)),
    );
    f.props.push(Prop::new(Solid::Sphere, pos + vec3(0.0, r * 0.18, 0.0), vec3(r * 0.96, r * 0.78, r * 0.96)).color(vec3(0.93, 0.93, 0.91)).metal(0.0, 0.35));
    f.props.push(Prop::new(Solid::Cylinder, pos + vec3(0.0, r * 1.15, 0.0), vec3(r * 0.16, r * 0.55, r * 0.16)).color(vec3(0.95, 0.85, 0.25)).metal(0.0, 0.4));
}

/// Fishing line from the tip of the rod as it is drawn, `at` in the hand's axes, to the bobber.
fn push_line(f: &mut Frame, tip: Vec3, at: Vec3, bobber: Vec3, slack: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let col = vec4(0.75, 0.96, 1.0, 0.74 * alpha);
    let mut points = Vec::with_capacity(9);
    for i in 0..=8 {
        let u = i as f32 / 8.0;
        let sag = (u * std::f32::consts::PI).sin() * slack;
        let p = tip.lerp(bobber, u) - vec3(0.0, sag, 0.0);
        points.push((p, 0.0045, col));
    }
    f.fx.push(Fx::Line(Ribbon { points, add: 0.45, weave: Weave::Soft, time: 0.0 }, Part::HandR, at));
}

fn set_hand_along_rod(f: &mut Frame, r_pos: Vec3, dir: Vec3, l_hold: f32, l_pos: Vec3, r_hold: f32) {
    let (fingers_r, palm_r, _) = hand_r_basis(dir);
    f.hand_space[1] = Space::Root;
    f.hands[1] = Hand { hold: r_hold, pos: r_pos, turn: 1.0, fingers: fingers_r, palm: palm_r, elbow_out: -12.0 };

    let (fingers_l, palm_l) = hand_l_basis(dir);
    f.hand_space[0] = Space::Root;
    f.hands[0] = Hand { hold: l_hold, pos: l_pos, turn: 1.0, fingers: fingers_l, palm: palm_l, elbow_out: -14.0 };
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let pool = ripple_pos();
    // Hidden at 0.00 beyond the window's tabs edge.
    let start_x = OUTSIDE;
    let end_root = mark();
    let walk_start = 0.16;
    let walk_steps = 3;
    let gait = Gait { step: 0.42, bounce: 0.028, arms: 20.0, crouch: 0.06, ..Gait::HAPPY };
    let walk_done = walk_end(walk_start, walk_steps, &gait);

    let path = |u: f32| -> Root {
        let s = travel(u, walk_start, walk_done, 0.15, 0.25);
        let pos = vec3(start_x, 0.0, -0.06).lerp(end_root.pos, s);
        let yaw = (-82.0f32).mix(end_root.yaw, Ease::InOut.over(u, walk_done - 0.50, walk_done + 0.08));
        Root::at(pos, yaw)
    };

    f.root = path(t);
    f.skin.opacity = span(t, 0.08, 0.28);

    let walked = walk(ctx, t, walk_start, walk_steps, false, &gait, stance(ctx), path);
    f.feet = walked.feet;

    let wind = window(t, 1.42, 2.15, 0.26);
    let flick = window(t, 1.98, 2.62, 0.22);
    let settle_in = Ease::InOut.over(t, 2.30, 3.25);

    let body_at = |u: f32| -> Pose {
        let w = window(u, 1.42, 2.15, 0.26);
        let fl = window(u, 1.98, 2.62, 0.22);
        let mut p = rest_pose(ctx);
        let walking = 1.0 - Ease::InOut.over(u, walk_done - 0.25, walk_done + 0.20);
        // Keep hips slightly lowered during walk so knees stay bent and feet always reach.
        p.hips.y -= 0.015 * walking;
        p = p.torso(j(-4.0 * walking, 6.0 * walking, 0.0));
        p.hips += vec3(0.02, -0.025, -0.03) * w + vec3(-0.02, -0.055, 0.04) * fl;
        p = p.torso(j(-16.0 * w + 14.0 * fl, 14.0 * w - 12.0 * fl, 4.0 * w));
        p = p.gaze(j(-7.0 * w + 5.0 * fl, -8.0 * w + 5.0 * fl, 0.0));
        p.tail = p.tail.mix(Tail::counter(-0.8), w) + Tail::whip(u - 2.15, 34.0);
        p
    };

    let base_pose = overlap(t, Lag::default(), body_at);
    let walk_blend = 1.0 - Ease::InOut.over(t, walk_done - 0.12, walk_done + 0.18);
    f.pose = base_pose + walked.pose * walk_blend;
    f.pose.arm_r.fingers = GRIP_R;
    f.pose.arm_l.fingers = Fingers::RELAXED.mix(GRIP_L, Ease::InOut.over(t, 1.30, 1.62));

    // Smooth rod hand IK across carry -> wind-up -> cast -> fishing rest.
    let b = ctx.body;
    let carry_r = vec3(b.waist_side * 0.92, 1.04, b.chest_front + 0.14);
    let carry_dir = vec3(-0.18, 0.72, 0.67).normalize();
    let wind_r = vec3(b.waist_side * 1.02, 1.18, b.chest_front + 0.08);
    let wind_dir = vec3(-0.04, 0.94, 0.34).normalize();
    let flick_r = vec3(b.waist_side * 0.85, 1.02, b.chest_front + 0.22);
    let flick_dir = vec3(-0.46, 0.36, 0.81).normalize();
    let (rest_r, rest_dir, _, rest_l) = rod_kinematics(ctx, 0.0, 0.0, 0.0, 0.0);

    let r_pos = track(
        t,
        &[
            (0.0, carry_r, Ease::Linear),
            (1.42, carry_r, Ease::InOut),
            (1.94, wind_r, Ease::InOut),
            (2.34, flick_r, Ease::Over(0.08)),
            (3.25, rest_r, Ease::InOut),
        ],
    );
    let dir = track(
        t,
        &[
            (0.0, carry_dir, Ease::Linear),
            (1.42, carry_dir, Ease::InOut),
            (1.94, wind_dir, Ease::InOut),
            (2.34, flick_dir, Ease::Over(0.08)),
            (3.25, rest_dir, Ease::InOut),
        ],
    )
    .normalize();
    let l_hold = Ease::InOut.over(t, 1.52, 2.08);
    let (_, _, q_r_now) = hand_r_basis(dir);
    let s = b.arm / 0.56;
    let l_pos = (r_pos + q_r_now * vec3(-0.022 * s, -0.012 * s, 0.145 * s)).lerp(rest_l, settle_in);
    let r_hold = span(t, 0.08, 0.26);
    set_hand_along_rod(&mut f, r_pos, dir, l_hold, l_pos, r_hold);

    if t > 0.08 {
        let bend = 0.60 * flick;
        for mut p in build_rod_worn(ctx, bend) {
            p.opacity *= f.skin.opacity;
            f.props.push(p);
        }
    }

    // Glowing floor pool ripple opens quietly as character arrives.
    let pool_open = Ease::Out.over(t, 0.85, 1.55);
    if pool_open > 0.01 {
        f.fx.push(Fx::Ground(Decal {
            at: pool,
            radius: 0.28 * pool_open,
            color: vec4(0.18, 0.82, 0.92, 0.55 * pool_open),
            add: 0.75,
            mark: Mark::Ripple,
            angle: t * 20.0,
            grow: pool_open,
            ..Decal::default()
        }));
    }

    // Bobber flies from exact rod tip to pool during 2.24..2.52 and splashes down!
    let tip = rod_tip_world(ctx, &f.root, r_pos, dir, 0.60 * flick);
    let splash_t = 2.52;
    if t >= 2.22 {
        let cast_u = Ease::Out.over(t, 2.22, splash_t);
        let arc_y = (cast_u * std::f32::consts::PI).sin() * 0.30;
        let bob_y = if t < splash_t { tip.y.mix(0.015, cast_u) + arc_y } else { 0.015 - 0.028 * wobble(t - splash_t, 2.2, 0.35) };
        let bob_p = if t < splash_t { vec3(tip.x.mix(pool.x, cast_u), bob_y, tip.z.mix(pool.z, cast_u)) } else { vec3(pool.x, bob_y, pool.z) };
        push_bobber(&mut f, bob_p, 1.0);
        push_line(&mut f, tip, rod_tip_local(ctx, 0.60 * flick), bob_p + vec3(0.0, 0.06, 0.0), 0.04 * (1.0 - cast_u) + 0.015, 1.0);
    }

    if t >= splash_t {
        let dt = t - splash_t;
        let ring_a = (1.0 - span(dt, 0.0, 0.85)).powi(2);
        if ring_a > 0.01 {
            f.fx.push(Fx::Ground(Decal {
                at: pool,
                radius: 0.08 + 0.26 * Ease::Out.over(dt, 0.0, 0.85),
                color: vec4(0.45, 0.95, 1.0, 0.75 * ring_a),
                add: 0.85,
                mark: Mark::Ring,
                ..Decal::default()
            }));
        }
        f.fx.push(Fx::Emit(Emitter {
            now: dt,
            at: Anchor::At(pool + vec3(0.0, 0.02, 0.0)),
            born: Born::Circle(0.04),
            count: 14,
            life: [0.35, 0.65],
            vel: vec3(0.0, 0.85, 0.0),
            burst: [0.18, 0.42],
            pull: vec3(0.0, -3.4, 0.0),
            size: [0.026, 0.022, 0.006],
            color: [vec4(0.65, 0.98, 1.0, 0.9), vec4(0.35, 0.85, 1.0, 0.6), vec4(0.2, 0.7, 1.0, 0.0)],
            dot: Dot::Bubble,
            floor: true,
            seed: 101,
            ..Emitter::default()
        }));
    }

    let look_pool = Ease::InOut.over(t, 1.25, 2.85);
    let look_at = (pool + vec3(0.0, 0.18, 0.0)).lerp(ctx.you(), 1.0 - look_pool * 0.75);
    f.look = Look { at: look_at, eyes: 1.0, head: 0.55, body: 0.0, ..Look::default() };
    let excited = window(t, 1.94, 2.90, 0.20);
    let mut face = Face::default().smile(0.45 + 0.35 * Ease::Out.over(t, 2.6, 3.6)).grin(0.45 * excited).blink(blink_at(t, 1.32).max(blink_at(t, 3.18)));
    face.wide = 0.35 * excited;
    face.ear_up_l = 0.25 * wind + 0.30 * excited;
    face.ear_up_r = 0.25 * wind + 0.30 * excited;
    f.face = face;
    f
}

/// What is on the hook this time: the person's own things in turn, or nothing.
fn caught(ctx: &Ctx, turn: usize) -> Option<&Arc<Thing>> {
    let there = ctx.ready.catch();
    there.get(turn % there.len().max(1))
}
/// It hangs under the bobber, turns a little on the line, and is as large as there is room for over the water.
fn hang_it(f: &mut Frame, thing: &Arc<Thing>, bobber: Vec3, t: f32, up: f32) {
    let (half, swings) = (thing.shown.half, 7.0 * ((t - 3.3) * 3.6).sin() * (1.0 - span(t, 3.3, 6.2)));
    let size = (bobber.y / (2.0 * half.y + 0.02)).clamp(0.0, 1.0) * smooth(up * 5.0);
    let way = Quat::from_rotation_z(swings.to_radians());
    let turns = Quat::from_rotation_y((30.0 * ((t - 3.3) * 1.5).sin()).to_radians());
    f.meshes.push(thing.at(bobber - way * Vec3::Y * (half.y + 0.01) * size, way * turns * thing.shown.turn, size));
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    let own = caught(ctx, (t / CAST) as usize);
    let t = t.rem_euclid(CAST);
    f.touched = TOUCHED;
    let pool = ripple_pos();
    f.root = mark();
    f.feet = stance(ctx);

    // Action 1 (2.2..4.8 s): Bobber dips twice, excited rod tug + splash, sheepish laugh.
    let bite_dip1 = window(t, 2.15, 2.55, 0.10);
    let bite_dip2 = window(t, 2.52, 2.92, 0.10);
    // (With something of the person's own on the hook: up with it, a good look, to you with it, and back it goes.)
    let tug = |u: f32| match own {
        None => track(u, &[(2.62, 0.0, Ease::Linear), (3.12, 1.0, Ease::InOut), (3.55, 0.72, Ease::InOut), (4.35, 0.0, Ease::InOut)]),
        Some(_) => track(u, &[(2.62, 0.0, Ease::Linear), (3.32, 1.0, Ease::InOut), (3.75, 0.88, Ease::InOut), (5.80, 0.88, Ease::Linear), (6.60, 0.0, Ease::InOut)]),
    };
    let tug_pull = tug(t);
    let proud = if own.is_some() { window(t, 3.45, 6.05, 0.35) } else { 0.0 };
    let sheepish = if own.is_some() { 0.0 } else { window(t, 3.70, 4.95, 0.28) };

    // Action 2 (7.4..10.6 s): Rests rod upward against right shoulder briefly while peeking curiously at Home.
    let sh_rest = window(t, 7.40, 10.60, 0.55);

    let air = breath(t, CAST, 3);
    let sway = wave(t, CAST, 1, 0.0);

    let body_at = |u: f32| -> Pose {
        let tp = tug(u);
        let sh = window(u, 7.40, 10.60, 0.55);
        let sw = wave(u, CAST, 1, 0.0);
        let mut p = rest_pose(ctx) + stand::shift(0.26 * sw + 0.40 * sh);
        p.hips += vec3(0.025, -0.02, -0.04) * tp + vec3(0.02, 0.02, -0.02) * sh;
        p = p.torso(j(-12.0 * tp - 5.0 * sh, 10.0 * tp - 10.0 * sh, 4.0 * sw));
        p = p.gaze(j(-7.0 * tp + 2.0 * sh, -4.0 * tp - 14.0 * sh, -5.0 * sh));
        if sh > 0.01 {
            let casual_l = Arm {
                shrug: -3.0,
                reach: -4.0,
                fwd: -6.0,
                side: 18.0,
                twist: 10.0,
                elbow: 44.0,
                forearm: 16.0,
                wrist: 6.0,
                wrist_side: 0.0,
                fingers: Fingers::RELAXED,
            };
            p.arm_l = p.arm_l.mix(casual_l, sh);
        }
        // Patient, but for the tip; dead still when something nibbles; out against the pull; small when it was nothing; at ease again.
        let bites = window(u, 2.10, 2.80, 0.12);
        p.tail = p.tail.mix(Tail::counter(-1.0), tp).mix(Tail::tucked(0.7), 0.85 * window(u, 3.80, 5.15, 0.35)).mix(Tail::low_s(-1.0), sh);
        p.tail += Tail { still: 0.8 * bites, ..Tail::default() }.tip(24.0 * bites, 0.0) + Tail::flick(u - 1.1, 30.0) + Tail::flick(u - 6.2, -28.0);
        p
    };

    f.pose = overlap(t, Lag::default(), body_at);
    f.pose.arm_r.fingers = GRIP_R;
    f.pose.arm_l.fingers = GRIP_L.mix(Fingers::RELAXED, sh_rest);

    let (r_pos, dir, l_hold, l_pos) = rod_kinematics(ctx, tug_pull, sh_rest, air, sway);
    set_hand_along_rod(&mut f, r_pos, dir, l_hold, l_pos, 1.0);

    f.props.extend(build_rod_worn(ctx, 0.80 * tug_pull));

    f.fx.push(Fx::Ground(Decal {
        at: pool,
        radius: 0.28 + 0.05 * (bite_dip1 + bite_dip2),
        color: vec4(0.18, 0.82, 0.92, 0.50 + 0.22 * (bite_dip1 + bite_dip2)),
        add: 0.72,
        mark: Mark::Ripple,
        angle: (t / CAST) * 360.0,
        grow: 0.85 + 0.15 * wave(t, CAST, 2, 0.0),
        ..Decal::default()
    }));

    let tip = rod_tip_world(ctx, &f.root, r_pos, dir, 0.80 * tug_pull);
    let gentle_bob = 0.008 * wave(t, CAST, 4, 0.15);
    let bob_y = (0.015 + gentle_bob - 0.055 * (bite_dip1 + bite_dip2) + 0.16 * tug_pull).max(-0.025);
    let mut bob_p = vec3(pool.x + 0.015 * wave(t, CAST, 2, 0.0), bob_y, pool.z);
    if let Some(thing) = own.filter(|_| tug_pull > 0.0) {
        // Up on the line, more and more under the rod's tip.
        bob_p = bob_p.lerp(vec3(tip.x, bob_p.y, tip.z), 0.35 * tug_pull) + Vec3::Y * 0.98 * tug_pull;
        hang_it(&mut f, thing, bob_p, t, tug_pull);
    }
    push_bobber(&mut f, bob_p, 1.0);
    push_line(&mut f, tip, rod_tip_local(ctx, 0.80 * tug_pull), bob_p + vec3(0.0, 0.06, 0.0), 0.022 * (1.0 - tug_pull * 0.85), 1.0);

    // Out of the water, and what was on the hook into it again.
    for (at, seed) in [(2.86, 202), (6.42, 203)].into_iter().take(if own.is_some() { 2 } else { 1 }).filter(|(at, _)| (0.0..=1.24).contains(&(t - at))) {
        f.fx.push(Fx::Emit(Emitter {
            now: t - at,
            at: Anchor::At(pool + vec3(0.0, 0.02, 0.0)),
            born: Born::Circle(0.04),
            count: 16,
            life: [0.35, 0.70],
            vel: vec3(0.0, 1.05, 0.0),
            burst: [0.16, 0.36],
            pull: vec3(0.0, -3.5, 0.0),
            size: [0.026, 0.020, 0.006],
            color: [vec4(0.70, 0.98, 1.0, 0.95), vec4(0.32, 0.88, 1.0, 0.65), vec4(0.2, 0.7, 1.0, 0.0)],
            dot: Dot::Bubble,
            floor: true,
            seed,
            ..Emitter::default()
        }));
    }

    let mut face = Face::default().smile(0.45 + 0.30 * sheepish).grin(0.55 * tug_pull.max(proud)).blink(blinks(t, CAST, 3, 17));
    face.wide = 0.55 * (bite_dip1.max(bite_dip2) + tug_pull * 0.7).min(1.0) * (1.0 - proud);
    face.jaw = 0.25 * tug_pull * (1.0 - proud);
    face.squint = 0.42 * sheepish + 0.22 * sh_rest;
    face.ear_up_l = 0.38 * (bite_dip2 + tug_pull).min(1.0);
    face.ear_up_r = 0.38 * (bite_dip2 + tug_pull).min(1.0);
    face.ear_down_l = 0.25 * sheepish;
    face.ear_down_r = 0.25 * sheepish;
    f.face = face;
    breathe(&mut f.pose, &mut f.face, air, 1.0);

    let watch_bobber = (bite_dip1 + bite_dip2 + tug_pull).clamp(0.0, 1.0);
    let bobber = pool + vec3(0.0, 0.15, 0.0);
    let default_look = turns(t, CAST, &[(0.0, bobber), (5.2, ctx.you()), (10.6, bobber)])
        .lerp(bobber, watch_bobber)
        .lerp(bob_p - Vec3::Y * 0.12, proud)
        .lerp(ctx.you(), sheepish.max(window(t, 4.35, 5.75, 0.25) * proud))
        .lerp(ctx.page(), sh_rest);
    toward_pointer(ctx, &mut f, default_look, 0.55);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("shushes-you", &[], Arms::Left, 2.8, shushes),
    Reaction::click("the-line-jerks", &[], Arms::None, 2.6, jerks).with(rings),
    Reaction::click("looks-for-the-fish", &[], Arms::None, 2.8, looks_for_it).with(rings),
    Reaction::click("there-it-was", &[], Arms::Left, 2.9, there_it_was),
    Reaction::pulled("holds-its-rod", &[], Arms::None, 2.4, holds_on_to_it),
    Reaction::pulled("looks-for-the-fish", &[], Arms::None, 2.8, looks_for_it).with(rings),
    Reaction::pulled("the-line-jerks", &[], Arms::None, 2.6, jerks).with(rings),
    // Shared ones.
    recycled::YAWNS,
    recycled::HIC,
    recycled::PEEKS,
    recycled::THE_SPOT,
    recycled::WHEW_AFTER,
];

fn shushes(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.3, 0.42);
    let b = m.ctx.body;
    let goal = hand(m.ctx, 0, Space::Head, vec3(-0.015, 0.0, 0.18), vec3(0.12, 1.0, -0.05), vec3(0.9, 0.0, -0.3), vec3(-0.6, -0.8, 0.2));
    let goal = Hand { pos: vec3(-0.012, b.head_up * 0.10, b.head_front + 0.05), ..goal };
    let shh = window(t, 0.6, 1.6, 0.18);
    // To whoever that is; then a look at the water.
    let water = smooth((t - 1.65) / 0.2);
    let face = Face { pucker: 0.85 * shh, squint: 0.25 * up, ..Face::default() }.brows(0.4 * shh).smile(0.35 * (1.0 - shh));
    Does { head: 0.7, ..Does::at(m.you.lerp(ripple_pos(), water), face) }.arm(0, up, Fingers::POINT, Space::Head, goal).torso(j(5.0 * up, 0.0, 0.0)).gaze(j(4.0 * up, 0.0, 6.0 * up)).shrug(4.0 * up)
}
fn jerks(m: &Moment) -> Does {
    let t = m.t;
    let pull = track(t, &[(0.18, 0.0, Ease::Hold), (0.32, 1.0, Ease::InOut), (0.55, 0.25, Ease::InOut), (0.72, 0.9, Ease::InOut), (1.0, 0.0, Ease::InOut)]);
    let back = window(t, 0.85, 1.75, 0.25);
    let face = Face { wide: 0.7 * window(t, 0.2, 1.3, 0.12), jaw: 0.35 * window(t, 0.25, 1.2, 0.14), ..Face::default() }.brows(0.7 * window(t, 0.2, 1.4, 0.14)).smile(0.6 * smooth((t - 1.4) / 0.3)).ears(0.0, 0.0, 0.7);
    let by = vec3(0.0, -0.07, 0.07) * pull + vec3(0.0, 0.05, -0.06) * back;
    Does { head: 0.75, ..Does::at(ripple_pos().lerp(m.you, smooth((t - 1.85) / 0.25)), face) }
        .nudge(0, by)
        .nudge(1, by)
        .torso(j(9.0 * pull - 9.0 * back, 0.0, 0.0))
        .hips(0.0, -0.03 * back, 0.03 * pull - 0.045 * back)
        .shrug(5.0 * pull)
}
fn rings(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(Fx::Emit(
        Emitter {
            now: m.t - 0.3,
            at: Anchor::At(ripple_pos() + vec3(0.0, 0.02, 0.0)),
            born: Born::Circle(0.04),
            count: 9,
            life: [0.3, 0.6],
            vel: vec3(0.0, 0.8, 0.0),
            burst: [0.1, 0.3],
            pull: vec3(0.0, -3.5, 0.0),
            size: [0.024, 0.018, 0.006],
            color: [vec4(0.70, 0.98, 1.0, 0.95 * w), vec4(0.32, 0.88, 1.0, 0.65 * w), vec4(0.2, 0.7, 1.0, 0.0)],
            dot: Dot::Bubble,
            floor: true,
            seed: 511,
            ..Emitter::default()
        },
    ));
}
fn looks_for_it(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.1, 0.42);
    let to = track(t, &[(0.6, 0.0, Ease::Hold), (0.95, -1.0, Ease::InOut), (1.25, -1.0, Ease::Hold), (1.6, 1.0, Ease::InOut)]);
    let face = Face { squint: 0.45 * k, ..Face::default() }.brows(0.45 * k).ears(0.0, 0.0, 0.5 * k).smile(0.1);
    Does { head: 0.85, ..Does::at(ripple_pos() + vec3(0.22 * to, 0.0, 0.0), face) }.torso(j(17.0 * k, 0.0, 3.0 * to * k)).gaze(j(5.0 * k, 0.0, 9.0 * to * k)).hips(0.0, -0.045 * k, -0.02 * k)
}
fn there_it_was(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.42);
    let jab = window(t, 0.55, 0.85, 0.13) + window(t, 0.95, 1.25, 0.13);
    let tells = smooth((t - 1.3) / 0.22);
    // Down at the water, twice, and then to whoever that is: did you see that?
    let goal = hand(m.ctx, 0, Space::Chest, vec3(-0.20, -0.13 - 0.03 * jab, 0.30 + 0.03 * jab), vec3(0.05, -0.75, 0.65), vec3(0.35, -0.6, -0.7), vec3(-0.9, -0.4, -0.2));
    let face = Face { wide: 0.5 * up, jaw: 0.22 * (jab + 0.6 * tells * up), ..Face::default() }.brows(0.8 * up).grin(0.5 * tells).smile(0.4).ears(0.0, 0.0, 0.6 * up);
    Does { head: 0.75, ..Does::at(ripple_pos().lerp(m.you, tells), face) }.arm(0, up, Fingers::POINT, Space::Chest, goal).torso(j(6.0 * up * (1.0 - tells), -5.0 * up, 0.0)).gaze(j(0.0, 0.0, -6.0 * tells * up))
}
fn holds_on_to_it(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.8, 0.3);
    let face = Face { squint: 0.4 * k, brow_down_l: 0.4 * k, brow_down_r: 0.4 * k, cheek_puff: 0.3 * k, ..Face::default() }.blink(blink_at(t, 1.4));
    let by = vec3(-0.03, 0.02, -0.08) * k;
    // Mine.
    Does { head: 0.6, ..Does::at(m.you, face) }.nudge(0, by).nudge(1, by).torso(j(4.0 * k, 9.0 * k, 0.0)).gaze(j(3.0 * k, -7.0 * k, 0.0)).shrug(8.0 * k)
}
