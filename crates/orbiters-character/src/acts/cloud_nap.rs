//! Rides a puffy little cumulus cloud down into the lane and perches high on it with one knee drawn up.
use crate::linear::Linear as _;
use super::kit::*;
use super::recycled;

const INTRO: f32 = 3.6;
const IDLE: f32 = 14.0;

pub const ACT: Act = Act { id: "cloud-nap", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.6, brings: Brings::Nothing, still: Still { at: INTRO + 4.2, x: 0.0, low: 0.4, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[Hang::floats(Part::Hips, 1.3), Hang::floats(Part::HandR, 0.45)], temper: Temper::Gentle, reactions: OWN };

/// Hovering seat height of the cloud's top surface (in hip heights), high enough that the dangling paw clears the floor.
const CLOUD_TOP: f32 = 0.78;

/// What the tail lies on of it.
fn cushion(at: Vec3) -> crate::tail::Block {
    crate::tail::Block { mid: at - Vec3::Y * 0.15, half: vec3(0.38, 0.13, 0.26), yaw: 0.0, round: 0.12 }
}
fn mark(ctx: &Ctx, cloud_y: f32) -> Root {
    // Character's hips sit right on top of the cloud cushion: neutral hips are at y = 1.0,
    // so setting root.pos.y = cloud_y - 0.94 places hips right on the cloud top; one that is thicker sits higher.
    Root::at(vec3(0.0, cloud_y - 1.0 + above(ctx), 0.02), -20.0)
}

/// The hips above the cloud's top.
fn above(ctx: &Ctx) -> f32 {
    0.06 + ctx.seat() - 0.135
}

/// Sculpted fluffy cumulus cloud centered around `at`, narrow enough for the lane (~0.68 across).
fn push_cloud(f: &mut Frame, at: Vec3, tilt_z: f32, squish: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let sx = 1.0 + 0.14 * squish;
    let sy = (1.0 - 0.18 * squish).max(0.70);
    let q = Quat::from_rotation_z(-tilt_z.to_radians());

    // Linear matte-cloud colors so every pillowy contour & shadow reads cleanly with zero white bloom behind UI text.
    let top_col = vec3(0.32, 0.35, 0.41);
    let mid_col = vec3(0.23, 0.27, 0.35);
    let low_col = vec3(0.13, 0.17, 0.26);
    let soft_glow = vec3(0.012, 0.016, 0.024);

    let puffs: [(Vec3, Vec3, Vec3); 9] = [
        // Main center seat cushion
        (vec3(0.00, -0.12, -0.02), vec3(0.40, 0.22, 0.34), top_col),
        // Right & left bolster puffs
        (vec3(0.17, -0.13, 0.00), vec3(0.27, 0.20, 0.25), top_col),
        (vec3(-0.18, -0.12, 0.01), vec3(0.27, 0.21, 0.25), top_col),
        // Outer rounded lobes
        (vec3(0.28, -0.17, -0.03), vec3(0.19, 0.15, 0.19), mid_col),
        (vec3(-0.29, -0.16, -0.01), vec3(0.21, 0.16, 0.20), mid_col),
        // Front cushion rim (pulled slightly back so the tucked right foot rests on top rather than sinking in)
        (vec3(0.09, -0.17, 0.08), vec3(0.22, 0.15, 0.18), mid_col),
        (vec3(-0.10, -0.16, 0.08), vec3(0.22, 0.15, 0.18), mid_col),
        // Soft shaded underbelly
        (vec3(0.06, -0.24, -0.03), vec3(0.30, 0.15, 0.26), low_col),
        (vec3(-0.08, -0.24, -0.01), vec3(0.28, 0.15, 0.24), low_col),
    ];

    for (offset, size, col) in puffs {
        let local = vec3(offset.x * sx, offset.y * sy, offset.z * sx);
        let pos = at + q * local;
        let sz = vec3(size.x * sx, size.y * sy, size.z * sx);
        f.props.push(Prop::new(Solid::Sphere, pos, sz).turned(0.0, 0.0, tilt_z).color(col).metal(0.0, 0.92).glowing(soft_glow).clear(alpha));
    }
}

/// Seated perch pose: right knee drawn up high, left leg dangling naturally, tail swept to right (picture-left).
fn perch_pose(ctx: &Ctx, dangle: f32, knee_tuck: f32) -> Pose {
    let mut p = Pose::default();
    p.hips = vec3(0.0, 0.0, 0.0);
    p.pelvis = j(-10.0, 6.0, -4.0);
    p.spine = j(8.0, -4.0, 2.5);
    p.chest = j(7.0, -3.0, 2.0);
    p.upper_chest = j(3.0, -2.0, 1.0);
    p.neck = j(-5.0, 4.0, -3.0);
    p.head = j(-4.0, 6.0, -4.0);

    // Right leg: knee drawn up cozily with paw resting neatly on the cloud rim.
    p.leg_r = Leg { fwd: 82.0 + 36.0 * knee_tuck, side: 18.0 + 6.0 * knee_tuck, out: 18.0, knee: 86.0 + (44.0f32).min(66.0 - ctx.knee_at_rest()) * knee_tuck, foot: -28.0 - 12.0 * knee_tuck };
    // Left leg: seated forward, dangling freely off the cloud edge with gentle swing.
    p.leg_l = Leg { fwd: 74.0 + 5.0 * dangle, side: 8.0, out: -6.0, knee: 68.0 - 14.0 * dangle, foot: -22.0 + 10.0 * dangle };

    // Arms (IK guides them cleanly onto the cloud puff and raised right knee, these are natural fallbacks).
    p.arm_r = Arm {
        shrug: -2.0,
        reach: 8.0,
        fwd: 42.0,
        side: 14.0,
        twist: 18.0,
        elbow: 82.0,
        forearm: 32.0,
        wrist: 10.0,
        wrist_side: 0.0,
        fingers: Fingers { thumb: 0.16, index: 0.24, middle: 0.30, ring: 0.36, little: 0.42, spread: 0.12 },
    };
    p.arm_l = Arm {
        shrug: 4.0,
        reach: 4.0,
        fwd: 12.0,
        side: 24.0,
        twist: -10.0,
        elbow: 24.0,
        forearm: 38.0,
        wrist: -46.0,
        wrist_side: 0.0,
        fingers: Fingers { thumb: 0.06, index: 0.08, middle: 0.10, ring: 0.12, little: 0.14, spread: 0.42 },
    };
    // Over the side of the cloud.
    p.tail = Tail { side: 26.0, ..Tail::over_edge(1.0) };
    p
}

/// Free dangling feet (`hold: 0.0`) so legs follow `pose.leg_l` / `pose.leg_r` cleanly while perched.
fn free_feet(ctx: &Ctx, root: &Root) -> [Foot; 2] {
    let [mut l, mut r] = ctx.stand(root);
    l.hold = 0.0;
    r.hold = 0.0;
    [l, r]
}

/// Places left hand pressing palm-down into the left cloud cushion, and right hand draped lightly over the drawn-up right knee.
fn apply_perch_hands(f: &mut Frame, ctx: &Ctx, left_hold: f32, right_hold: f32, pat_y: f32, wisp_reach: f32, wisp_hold: f32) {
    let b = ctx.body;
    // Left palm rests visibly on the outer left cloud bolster (Root space: y = 0.94 is cloud top).
    let cloud_palm_l = vec3(-(b.hip_side * 1.68).min(0.30), 1.02 - above(ctx) + pat_y, 0.08);
    f.hand_space[0] = Space::Root;
    f.hands[0] = Hand {
        hold: left_hold,
        pos: cloud_palm_l,
        turn: 1.0,
        fingers: vec3(-0.38, -0.14, 0.91).normalize(),
        palm: vec3(0.08, -0.99, -0.06).normalize(),
        elbow_out: -16.0,
    };

    // Right hand rests across the top of the drawn-up right knee, or lifts smoothly to pluck/cup the stray cloud wisp.
    let knee_rest_r = vec3(b.hip_side * 0.95, 1.0 + 0.15 * ctx.wide().max(0.8), b.thigh * 0.72);
    let pluck_pos = vec3(b.shoulder_half * 1.45, b.eyes - 0.04, 0.28);
    let blow_pos = vec3(0.05, b.eyes - 0.18, 0.36);
    let r_pos = knee_rest_r.lerp(pluck_pos, wisp_reach).lerp(blow_pos, wisp_hold);

    let f_knee = vec3(-0.35, -0.55, 0.76).normalize();
    let p_knee = vec3(-0.35, -0.82, -0.45).normalize();
    let f_cup = vec3(-0.42, 0.35, 0.84).normalize();
    let p_cup = vec3(-0.20, 0.92, -0.32).normalize();
    // (It picks the wisp with its thumb to it, and turns it up into its palm.)
    let picks = turned_over((f_knee, p_knee), (vec3(-0.30, 0.80, 0.50), vec3(-0.85, 0.0, -0.50)), wisp_reach);
    let (fingers, palm) = turned_over(picks, (f_cup, p_cup), wisp_hold);

    f.hand_space[1] = Space::Root;
    f.hands[1] = Hand {
        hold: right_hold,
        pos: r_pos,
        turn: 1.0,
        fingers,
        palm,
        elbow_out: -16.0,
    };
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    // Empty lane at 0.00: cloud + rider descend cleanly from above the top of the frame.
    let drop = Ease::Out.over(t, 0.14, 1.72);
    let bounce = if t > 1.55 { -0.095 * wobble(t - 1.55, 1.35, 0.36) } else { 0.0 };
    let cloud_y = (2.68f32).mix(CLOUD_TOP, drop) + bounce;
    let cloud_x = 0.24 * (1.0 - drop) * (t * 2.4).sin();
    let tilt_z = 8.0 * (1.0 - drop) * (t * 2.8).cos() + 5.0 * wobble(t - 1.55, 1.1, 0.42);
    let squish = 0.85 * window(t, 1.48, 2.15, 0.22);
    let vis = span(t, 0.08, 0.28);

    let mut root = mark(ctx, cloud_y);
    root.pos.x = cloud_x;
    root.lean = tilt_z * 0.45;
    f.root = root;
    f.skin.opacity = vis;
    f.feet = free_feet(ctx, &f.root);

    let pat = window(t, 2.35, 2.85, 0.12) * 0.055 * ((t - 2.35) * 14.0).sin().max(0.0);

    let body_at = |u: f32| -> Pose {
        let dr = Ease::Out.over(u, 0.14, 1.72);
        let kt = Ease::InOut.over(u, 2.05, 3.05);
        let br = window(u, 1.45, 2.10, 0.24);
        let dang = (u * 3.2).sin() * (1.0 - dr * 0.65);
        let mut p = perch_pose(ctx, dang, kt);
        // While floating down, lean excitedly forward holding the cloud edge.
        p = p.torso(j(10.0 * (1.0 - dr) - 6.0 * br, 0.0, 0.0));
        p.hips.y -= 0.03 * br;
        // Arms spread slightly for air balance on the bouncy settle.
        p.arm_r.side += 24.0 * br;
        p.arm_r.fwd -= 12.0 * br;
        p
    };

    f.pose = overlap(t, Lag::default(), body_at);
    let r_hold = Ease::InOut.over(t, 2.30, 3.10);
    let l_hold = Ease::InOut.over(t, 0.45, 1.15);
    apply_perch_hands(&mut f, ctx, l_hold, r_hold, pat, 0.0, 0.0);

    // Sculpted cloud right under the character's hips.
    push_cloud(&mut f, vec3(cloud_x, cloud_y, 0.02), tilt_z, squish, vis);
    f.tail_meets = Some(cushion(vec3(cloud_x, cloud_y, 0.02)));

    // Soft cloud puffs on descent brake.
    if t >= 1.50 {
        f.fx.push(Fx::Emit(Emitter {
            now: t - 1.50,
            at: Anchor::At(vec3(0.0, CLOUD_TOP - 0.16, 0.02)),
            born: Born::Circle(0.24),
            count: 14,
            life: [0.55, 1.05],
            vel: vec3(0.0, -0.06, 0.0),
            burst: [0.16, 0.34],
            drag: 2.2,
            size: [0.06, 0.13, 0.02],
            color: [vec4(0.85, 0.90, 0.98, 0.42), vec4(0.75, 0.84, 0.96, 0.24), vec4(0.65, 0.76, 0.92, 0.0)],
            add: 0.15,
            dot: Dot::Smoke,
            seed: 311,
            ..Emitter::default()
        }));
    }

    f.look = Look { at: ctx.you(), eyes: 1.0, head: 0.55, body: 0.0, ..Look::default() };
    let brake_grin = window(t, 1.45, 2.45, 0.22);
    let mut face = Face::default().smile(0.55 + 0.25 * Ease::Out.over(t, 2.5, 3.5)).grin(0.35 * brake_grin).blink(blink_at(t, 1.25).max(blink_at(t, 2.95)));
    face.wide = 0.28 * brake_grin;
    face.ear_up_l = 0.30 * (1.0 - drop);
    face.ear_up_r = 0.30 * (1.0 - drop);
    f.face = face;
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    // Action 1 (2.0..6.4 s): Actually dozes off! Head slowly sinks to one shoulder with eyes closed & drooped ears,
    // then the cloud gives a gentle hiccup-dip at 4.55 s -> wakes up with a sudden wide-eyed start and pats the cloud sheepishly!
    let doze = window(t, 2.00, 4.70, 0.55);
    let nod_heavy = window(t, 2.55, 4.65, 0.45);
    let dip = track(t, &[(4.48, 0.0, Ease::Linear), (4.78, 1.0, Ease::In), (5.26, -0.18, Ease::Over(0.18)), (5.76, 0.0, Ease::InOut)]);
    let wake_startle = window(t, 4.58, 5.50, 0.20);
    let pat_env = window(t, 5.45, 6.65, 0.22);
    let pat_y = pat_env * 0.075 * ((t - 5.45) * 9.5).sin().max(0.0);

    // Action 2 (8.4..12.5 s): Stray cloud puff floats up -> pluck -> cup before mouth -> blow it toward Home!
    let wisp_reach = window(t, 8.40, 10.40, 0.72);
    let wisp_hold = window(t, 9.85, 11.70, 0.50);
    let blow_puff = window(t, 10.50, 11.25, 0.16);

    let air = breath(t, IDLE, 3);
    let bob = 0.024 * wave(t, IDLE, 2, 0.0) - 0.11 * dip;
    let cloud_y = CLOUD_TOP + bob;
    let tilt_z = 2.6 * wave(t, IDLE, 1, 0.12) + 8.5 * dip;
    let squish = 0.55 * dip.max(0.0) + 0.25 * pat_env * (-((t - 5.45) * 9.5).sin()).max(0.0);

    let mut root = mark(ctx, cloud_y);
    root.lean = tilt_z * 0.45;
    f.root = root;
    f.feet = free_feet(ctx, &f.root);

    let body_at = |u: f32| -> Pose {
        let dz = window(u, 2.00, 4.70, 0.55);
        let nh = window(u, 2.55, 4.65, 0.45);
        let fl = window(u, 4.58, 5.50, 0.20);
        let pt = window(u, 5.45, 6.65, 0.22);
        let wr = window(u, 8.40, 10.40, 0.72);
        let wh = window(u, 9.85, 11.70, 0.50);
        let bl = window(u, 10.50, 11.25, 0.16);
        let dang = 0.65 * wave(u, IDLE, 3, 0.0) * (1.0 - 0.7 * dz) + 1.15 * fl;
        let mut p = perch_pose(ctx, dang, 1.0 - 0.26 * fl);
        p.hips.y -= 0.025 * dz;
        p = p.torso(j(13.0 * dz - 12.0 * fl + 6.0 * pt + 5.0 * bl, 6.0 * wr - 10.0 * bl, 5.0 * nh - 5.0 * fl + 3.0 * wave(u, IDLE, 1, 0.25)));
        // The head sinks to the shoulder during the nap, its sleeping face still to be seen, then snaps upright on wake!
        p = p.gaze(j(15.0 * nh - 12.0 * fl + 10.0 * pt + 6.0 * wh, 10.0 * wr - 16.0 * bl, 27.0 * nh + 4.0 * pt - 5.0 * wh));
        let flail_arm = Arm {
            shrug: 14.0,
            reach: 0.0,
            fwd: 26.0,
            side: 44.0,
            twist: -12.0,
            elbow: 46.0,
            forearm: 10.0,
            wrist: -12.0,
            wrist_side: 0.0,
            fingers: Fingers::OPEN,
        };
        p.arm_l = p.arm_l.mix(flail_arm, fl * 0.85);
        p.arm_r = p.arm_r.mix(flail_arm, fl * 0.85);
        // It sleeps as well, wakes with a start, and its tip goes after the wisp.
        p.tail += Tail { lift: -5.0 * dz, brisk: -0.9 * dz, ..Tail::default() }.tip(34.0 * wr.max(wh) - 16.0 * dz, 0.0) + Tail::puffed() * (0.75 * fl) + Tail::flick(u - 10.7, 34.0);
        p
    };

    f.pose = overlap(t, Lag::default(), body_at);
    let wisp_active = wisp_reach.max(wisp_hold);
    if wisp_active > 0.01 {
        let cup = Fingers { thumb: 0.22, index: 0.36, middle: 0.40, ring: 0.42, little: 0.44, spread: 0.18 };
        f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(cup, wisp_active);
    }

    let l_hold = (1.0 - wake_startle * 1.15).clamp(0.0, 1.0);
    let r_hold = (1.0 - wake_startle * 1.15).clamp(0.0, 1.0);
    apply_perch_hands(&mut f, ctx, l_hold, r_hold, pat_y, wisp_reach, wisp_hold);

    push_cloud(&mut f, vec3(0.0, cloud_y, 0.02), tilt_z, squish, 1.0);
    f.tail_meets = Some(cushion(vec3(0.0, cloud_y, 0.02)));

    // Soft sleepy sigh puff while dozing, plus wake-up hiccup puff beneath cloud!
    if t >= 4.55 && t <= 6.00 {
        f.fx.push(Fx::Emit(Emitter {
            now: t - 4.55,
            at: Anchor::At(vec3(0.0, cloud_y - 0.18, 0.02)),
            born: Born::Circle(0.18),
            count: 10,
            life: [0.45, 0.90],
            vel: vec3(0.0, -0.15, 0.0),
            burst: [0.18, 0.34],
            drag: 2.0,
            size: [0.05, 0.11, 0.02],
            color: [vec4(0.85, 0.90, 0.98, 0.45), vec4(0.74, 0.84, 0.96, 0.22), vec4(0.65, 0.75, 0.92, 0.0)],
            add: 0.15,
            dot: Dot::Smoke,
            seed: 317,
            ..Emitter::default()
        }));
    }

    // Stray floating cloud wisp during Action 2 (8.2..12.4 s).
    if t >= 8.20 && t <= 12.60 {
        let appear = span(t, 8.20, 8.85);
        let blow_u = Ease::Out.over(t, 10.65, 12.35);
        let fade_out = 1.0 - span(t, 11.75, 12.55);
        let wisp_alpha = appear * fade_out;
        let b = ctx.body;
        let float_pos = f.root.point(vec3(b.shoulder_half * 1.65, b.eyes + 0.02 + 0.04 * (t * 3.0).sin(), 0.22));
        let hand_pos = f.root.point(f.hands[1].pos + vec3(-0.02, 0.055, 0.02));
        let blown_pos = hand_pos + vec3(-0.55 * blow_u, 0.26 * blow_u + 0.05 * (blow_u * 6.0).sin(), 0.10 * blow_u);
        let caught = Ease::InOut.over(t, 9.15, 9.55);
        let wp = if t < 10.65 { float_pos.lerp(hand_pos, caught) } else { blown_pos };
        let sz = 0.072 * (1.0 - 0.35 * blow_u) * wisp_alpha.sqrt();
        if sz > 0.008 {
            f.props.push(
                Prop::new(Solid::Sphere, wp, Vec3::splat(sz))
                    .color(vec3(0.42, 0.46, 0.54))
                    .metal(0.0, 0.90)
                    .glowing(vec3(0.05, 0.08, 0.14))
                    .clear(0.88 * wisp_alpha),
            );
            f.props.push(
                Prop::new(Solid::Sphere, wp + vec3(sz * 0.42, sz * 0.12, 0.0), Vec3::splat(sz * 0.68))
                    .color(vec3(0.36, 0.42, 0.50))
                    .metal(0.0, 0.90)
                    .clear(0.82 * wisp_alpha),
            );
        }
        if t >= 10.65 && t <= 12.40 {
            f.fx.push(Fx::Emit(Emitter {
                now: t - 10.65,
                at: Anchor::At(hand_pos),
                born: Born::Point,
                secs: 0.45,
                count: 10,
                life: [0.45, 0.85],
                vel: vec3(-0.45, 0.18, 0.08),
                random: 0.12,
                size: [0.020, 0.032, 0.005],
                color: [vec4(0.88, 0.94, 1.0, 0.70), vec4(0.70, 0.86, 1.0, 0.38), vec4(0.6, 0.8, 1.0, 0.0)],
                dot: Dot::Spark,
                seed: 329,
                ..Emitter::default()
            }));
        }
    }

    // Face & gaze: sleepy closed eyes during nap -> startled wide eyes on wake -> warm sheepish grin!
    let sleep_blink = blinks(t, IDLE, 3, 29).max(0.96 * nod_heavy);
    let mut face = Face::default().smile(0.55 * (1.0 - 0.5 * nod_heavy) + 0.32 * pat_env).blink(sleep_blink);
    face.wide = 0.82 * wake_startle;
    face.jaw = 0.28 * wake_startle + 0.10 * nod_heavy;
    face.squint = 0.45 * pat_env;
    face.cheek_puff = 0.72 * blow_puff;
    face.pucker = 0.78 * blow_puff;
    face.ear_down_l = 0.46 * nod_heavy;
    face.ear_down_r = 0.46 * nod_heavy;
    face.ear_up_l = 0.48 * wake_startle + 0.25 * wisp_reach;
    face.ear_up_r = 0.48 * wake_startle + 0.25 * wisp_reach;
    f.face = face;
    breathe(&mut f.pose, &mut f.face, air, 1.0 + 0.35 * doze);

    let base_look = glances(t, IDLE, &[(0.0, ctx.you()), (6.8, ctx.page()), (12.4, ctx.you())]);
    let wisp_target = f.root.point(f.hands[1].pos).lerp(ctx.page(), Ease::InOut.over(t, 10.60, 11.20));
    let default_look =
        base_look.lerp(vec3(0.0, cloud_y, 0.4), wake_startle).lerp(vec3(-0.15, cloud_y + 0.1, 0.35), pat_env).lerp(wisp_target, wisp_reach.max(wisp_hold));
    // Reduce head look-at while head is nodded asleep so it really drops onto the chest!
    toward_pointer(ctx, &mut f, default_look, 0.52 * (1.0 - 0.90 * doze));
    f
}

// Touched.
use std::f32::consts::TAU;
const OWN: &[Reaction] = &[
    Reaction::click("cloud-bounces", &[], Arms::None, 2.4, bounces),
    Reaction::click("pats-its-cloud", &[], Arms::Left, 2.7, pats),
    Reaction::click("dangles-its-foot", &[], Arms::None, 2.8, dangles),
    Reaction::click("nearly-nods-off", &[Spot::Head, Spot::EarL, Spot::EarR, Spot::Nose, Spot::ShoulderL, Spot::ShoulderR, Spot::Back], Arms::None, 3.4, nods_off).nth(1, 2),
    Reaction::pulled("holds-on-to-the-cloud", &[], Arms::Busy, 2.7, holds_on),
    Reaction::pulled("cloud-sways", &[], Arms::None, 2.8, sways),
    Reaction::pulled("blows-a-little-cloud", &[], Arms::None, 2.7, puffs).with(little_cloud),
    // Shared ones.
    recycled::YAWNS,
    recycled::AWAKE,
    recycled::HIC,
    recycled::WISHES,
    recycled::SNUGGLES_AFTER,
];
fn bounces(m: &Moment) -> Does {
    let t = m.t;
    let k = smooth(t / 0.12);
    let up = wobble(t, 1.7, 0.34) * k;
    let on = window(t, 0.05, 1.8, 0.25);
    let face = Face { wide: 0.6 * window(t, 0.05, 0.6, 0.12), jaw: 0.2 * on, ..Face::default() }.smile(0.8).grin(0.7 * smooth((t - 0.5) / 0.2)).ears(0.0, 0.0, 0.6 * on);
    let mut d = Does::at(m.you, face).hips(0.0, -0.10 * up, 0.0).torso(j(-2.0 * on, 0.0, m.side * 4.0 * up)).gaze(j(3.0 * up, 0.0, m.side * 5.0 * on)).shrug(5.0 * up.abs()).tail(Tail { lift: 14.0 * up, ..Tail::default() } + wag(t, 0.5 * on));
    d.add.leg_l.knee += 16.0 * up;
    d
}
/// There, there: it was the cloud that was meant.
fn pats(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.1, 0.35);
    let beat = (0.5 - 0.5 * (t * 2.6 * TAU).cos()) * window(t, 0.4, 1.8, 0.2);
    let there = 1.0 - smooth((t - 1.6) / 0.2);
    let at = m.palms[0];
    let face = Face { squint: 0.25 * k, ..Face::default() }.smile(0.75).brows(0.35 * k * there).blink(blink_at(t, 1.62));
    Does { head: 0.6, ..Does::at(m.you.lerp(at, there), face) }
        .nudge(0, vec3(-0.01, 0.055 * beat, 0.02) * k)
        .hips(0.0, -0.012 * beat, 0.0)
        .torso(j(3.0 * k, -5.0 * k, -5.0 * k))
        .gaze(j(4.0 * k * there, 0.0, -6.0 * k))
}
fn dangles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.3, 0.35);
    let swing = (t * 1.35 * TAU).sin() * k;
    let hums = window(t, 0.35, 1.9, 0.2);
    let face = Face { pucker: 0.4 * hums, ..Face::default() }.smile(0.7).blink(0.9 * hums).ears(0.0, 0.0, 0.3 * k);
    let mut d = Does::at(m.you, face).torso(j(-2.0 * k, 0.0, 3.0 * (t * 0.68 * TAU).sin() * k)).gaze(j(-3.0 * k, 0.0, 9.0 * (t * 0.68 * TAU).sin() * k)).tail(wag(t, 0.5 * k));
    (d.add.leg_l.knee, d.add.leg_l.fwd, d.add.leg_l.foot) = (22.0 * swing, 3.0 * swing, 10.0 * swing);
    d
}
/// Too comfortable: a yawn, the chin sinks, and up it comes.
fn nods_off(m: &Moment) -> Does {
    let t = m.t;
    let yawn = window(t, 0.15, 1.35, 0.4);
    let sinks = track(t, &[(1.2, 0.0, Ease::Hold), (2.15, 1.0, Ease::InOut), (2.3, 1.0, Ease::Hold), (2.52, 0.0, Ease::InOut)]);
    let up = window(t, 2.4, 3.2, 0.16);
    let face = Face { jaw: 0.75 * yawn, wide: 0.6 * up, squint: 0.3 * yawn, ..Face::default() }.blink((0.95 * yawn).max(sinks)).smile(0.6 * up).ears(0.25 * yawn, 0.5 * sinks, 0.6 * up);
    Does { head: 0.5, ..Does::at(m.you, face) }
        .gaze(j(-11.0 * yawn + 21.0 * sinks - 4.0 * up, 0.0, 12.0 * sinks))
        .torso(j(-6.0 * yawn + 8.0 * sinks - 3.0 * up, 0.0, 0.0))
        .shrug(9.0 * yawn - 4.0 * sinks + 5.0 * up)
}
fn holds_on(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.55, 0.22);
    let phew = window(t, 1.5, 2.45, 0.24);
    let sway = wobble(t, 1.3, 0.5) * smooth(t / 0.15);
    let b = m.ctx.body;
    let face = Face { wide: 0.75 * k, jaw: 0.25 * k, pucker: 0.55 * phew, ..Face::default() }.brows(0.7 * k).ears(0.0, 0.5 * k, 0.0).blink(0.9 * window(t, 1.55, 2.0, 0.14)).smile(0.6 * phew);
    // The right hand from the knee down to the rim.
    let rim = Hand { hold: 1.0, pos: vec3((b.hip_side * 1.6).min(0.29), 1.0 - above(m.ctx), 0.10), fingers: vec3(0.38, -0.14, 0.91), palm: vec3(-0.08, -0.99, -0.06), elbow_out: 16.0, ..Hand::default() };
    Does { head: 0.7, ..Does::at(m.you.lerp(m.root.point(vec3(m.side * 0.3, 0.2, 0.6)), 1.0 - smooth((t - 0.9) / 0.2)), face) }
        .arm(1, window(t, 0.0, 2.0, 0.34), Fingers { spread: 0.3, ..fingers(0.3) }, Space::Root, rim)
        .torso(j(8.0 * k, 0.0, m.side * 7.0 * sway))
        .shrug(8.0 * k - 5.0 * phew)
        .hips(0.012 * m.side * sway, -0.012 * k, 0.0)
}
fn sways(m: &Moment) -> Does {
    let t = m.t;
    let k = smooth(t / 0.2) * (1.0 - smooth((t - 1.9) / 0.6));
    let to = (t * 0.95 * TAU).sin() * k * m.side;
    let face = Face { wide: 0.35 * k * (1.0 - smooth((t - 0.8) / 0.3)), ..Face::default() }.smile(0.75).grin(0.5 * smooth((t - 0.9) / 0.3)).ears(0.0, 0.0, 0.4 * k);
    let mut d = Does::at(m.you, face).hips(0.05 * to, -0.012 * to.abs(), 0.0).torso(j(0.0, 0.0, -9.0 * to)).gaze(j(0.0, 0.0, 6.0 * to)).tail(Tail { side: -16.0 * to, lift: 8.0 * k, ..Tail::default() });
    d.add.pelvis.lean += 5.0 * to;
    d.add.leg_l.knee -= 10.0 * to;
    d
}
fn puffs(m: &Moment) -> Does {
    let t = m.t;
    let fills = window(t, 0.15, 0.95, 0.3);
    let blow = window(t, 0.95, 1.65, 0.13);
    let sees = smooth((t - 1.2) / 0.25) * (1.0 - smooth((t - 2.05) / 0.25));
    let face = Face { cheek_puff: 0.8 * fills + 0.4 * blow, pucker: 0.9 * blow, ..Face::default() }.blink(0.4 * fills).brows(0.5 * sees).smile(0.7 * smooth((t - 1.7) / 0.25));
    let goes = m.root.point(vec3(0.25 * m.side, m.ctx.body.eyes + 0.12, 0.7));
    Does { head: 0.6, ..Does::at(m.you.lerp(goes, sees), face) }.gaze(j(-6.0 * fills + 4.0 * blow, 0.0, 0.0)).torso(j(-4.0 * fills + 4.0 * blow, 0.0, 0.0)).shrug(6.0 * fills - 3.0 * blow)
}
fn little_cloud(m: &Moment, w: f32, f: &mut Frame) {
    let nose = m.ctx.nose();
    f.fx.push(
        Fx::Emit(Emitter {
            now: m.t - 1.0,
            at: Anchor::On(Part::Head, nose + vec3(0.0, -0.05, 0.03)),
            born: Born::Sphere(0.015),
            secs: 0.45,
            count: 16,
            life: [0.9, 1.5],
            vel: vec3(0.16 * m.side, 0.10, 0.22),
            random: 0.05,
            drag: 1.2,
            size: [0.035, 0.10, 0.085],
            color: [vec4(0.80, 0.86, 0.96, 0.0), vec4(0.80, 0.87, 0.98, 0.62), vec4(0.68, 0.78, 0.92, 0.0)],
            add: 0.1,
            dot: Dot::Smoke,
            seed: 331,
            ..Emitter::default()
        })
        .faded(w),
    );
}
