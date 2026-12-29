//! Drawn up out of a spinning floor sigil, rising from a crouch and sweeping the magic open into a caster stance.
use super::kit::*;
use super::recycled;

pub const ACT: Act = Act { id: "arcane-summon", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.7, brings: Brings::Nothing, still: Still { at: 2.14, x: 0.0, low: -0.15, high: 2.3 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[Hang::floats(Part::HandR, 0.9)], temper: Temper::Proud, reactions: OWN };

const INTRO: f32 = 3.8;
const IDLE: f32 = 10.0;

fn mark() -> Root {
    Root::at(Vec3::ZERO, -6.0)
}

fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.12, 10.0);
    [l.moved(0.09, -0.01, -12.0), r.moved(-0.07, 0.01, 8.0)]
}

/// Regal caster stand: right hand palm-up at chest height out to the side holding a floating flame (cleanly inside lane),
/// left arm relaxed back-side (away from hips' front), tail swept cleanly out to the left.
fn caster_pose() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.18);
    p.hips += vec3(0.0, -0.036, -0.02);
    p.pelvis += j(3.0, -4.0, 0.0);
    p.spine += j(-3.5, 4.0, 0.0);
    p.chest += j(-5.0, 5.0, 0.0);
    p.upper_chest += j(-2.0, 2.0, 0.0);
    p.neck += j(4.0, -3.0, -1.5);
    p.head += j(-2.5, -3.5, -2.0);
    p.arm_r = Arm {
        shrug: -1.0,
        reach: 4.0,
        fwd: 36.0,
        side: 10.0,
        twist: 10.0,
        elbow: 82.0,
        forearm: -66.0,
        wrist: -14.0,
        wrist_side: 6.0,
        fingers: Fingers { thumb: 0.14, index: 0.16, middle: 0.24, ring: 0.36, little: 0.46, spread: 0.42 },
    };
    p.arm_l = Arm {
        shrug: -3.0,
        reach: -8.0,
        fwd: -16.0,
        side: 14.0,
        twist: 12.0,
        elbow: 30.0,
        forearm: 18.0,
        wrist: 8.0,
        wrist_side: -4.0,
        fingers: Fingers { thumb: 0.18, index: 0.22, middle: 0.30, ring: 0.40, little: 0.46, spread: 0.16 },
    };
    p.tail = Tail { lift: 18.0, side: -32.0, curl: 26.0, sway: -22.0, ..Tail::default() };
    p
}

/// Deep gathered crouch inside the circle before rising.
fn crouch_pose() -> Pose {
    let mut p = stand::relaxed();
    p.hips = vec3(-0.02, -0.34, -0.04);
    p.pelvis = j(18.0, -10.0, 0.0);
    p = p.torso(j(28.0, -12.0, 0.0)).gaze(j(22.0, 4.0, 0.0));
    let crossed = Arm {
        shrug: 6.0,
        reach: 16.0,
        fwd: 42.0,
        side: -4.0,
        twist: 46.0,
        elbow: 108.0,
        forearm: 24.0,
        wrist: 12.0,
        wrist_side: 0.0,
        fingers: Fingers { thumb: 0.45, index: 0.55, middle: 0.65, ring: 0.72, little: 0.78, spread: -0.1 },
    };
    p.arm_l = crossed;
    p.arm_r = Arm { fwd: 48.0, elbow: 114.0, ..crossed };
    p.tail = Tail { lift: -12.0, side: -28.0, curl: 38.0, sway: -24.0, ..Tail::default() };
    p
}

/// Anticipation coil just before dispelling the circle.
fn coil_pose() -> Pose {
    let mut p = stand::relaxed();
    p.hips = vec3(0.01, -0.18, 0.02);
    p.pelvis = j(10.0, -14.0, -3.0);
    p = p.torso(j(14.0, -14.0, 0.0)).gaze(j(5.0, 12.0, 0.0));
    p.arm_l =
        Arm { shrug: 5.0, reach: 12.0, fwd: 36.0, side: 14.0, twist: 36.0, elbow: 96.0, forearm: 26.0, wrist: 10.0, wrist_side: 0.0, fingers: Fingers::CLAW };
    p.arm_r =
        Arm { shrug: 8.0, reach: 16.0, fwd: 64.0, side: 10.0, twist: 42.0, elbow: 104.0, forearm: -14.0, wrist: 6.0, wrist_side: 0.0, fingers: Fingers::CLAW };
    p.tail = Tail { lift: 4.0, side: -26.0, curl: 28.0, sway: -26.0, ..Tail::default() };
    p
}

/// Dynamic diagonal dispel sweep: right arm arcs high-forward, left arm counter-sweeps low-back.
fn dispel_pose() -> Pose {
    let mut p = stand::proud() + stand::shift(0.45);
    p.hips += vec3(0.0, -0.025, -0.03);
    p.pelvis += j(2.0, 4.0, 0.0);
    p.spine += j(-5.0, 8.0, -2.0);
    p.chest += j(-7.0, 10.0, -2.0);
    p.neck += j(5.0, -10.0, 1.0);
    p.head += j(-4.0, -10.0, -2.0);
    p.arm_l = Arm {
        shrug: 2.0,
        reach: -10.0,
        fwd: -16.0,
        side: 30.0,
        twist: -10.0,
        elbow: 38.0,
        forearm: -26.0,
        wrist: -12.0,
        wrist_side: 0.0,
        fingers: Fingers::OPEN,
    };
    p.arm_r =
        Arm { shrug: 8.0, reach: 6.0, fwd: 74.0, side: 22.0, twist: -18.0, elbow: 34.0, forearm: -56.0, wrist: -18.0, wrist_side: 6.0, fingers: Fingers::OPEN };
    p.tail = Tail { lift: 26.0, side: -32.0, curl: 12.0, sway: -28.0, ..Tail::default() };
    p
}

fn intro_body(t: f32) -> Pose {
    let mut p = track(
        t,
        &[
            (0.0, crouch_pose(), Ease::Hold),
            (0.95, crouch_pose(), Ease::InOut),
            (1.75, coil_pose(), Ease::InOut),
            (1.96, coil_pose() + Pose { hips: vec3(0.0, -0.05, 0.02), ..Pose::default() }, Ease::In),
            (2.42, dispel_pose(), Ease::Over(0.10)),
            (3.45, caster_pose(), Ease::InOut),
        ],
    );
    let ring = wobble(t - 2.38, 1.0, 0.55);
    p.chest.pitch -= 3.5 * ring;
    p.hips.y -= 0.012 * ring;
    p
}

/// Active weight curve over the idle so every 1.25 s step visibly shifts posture & weight between legs.
const IDLE_SHIFT: &[(f32, f32)] = &[(0.0, 0.0), (1.8, -0.45), (3.6, 0.12), (5.5, -0.68), (7.4, 0.16), (9.0, -0.18)];

fn idle_body(t: f32) -> Pose {
    let t = t.rem_euclid(IDLE);
    let mut p = caster_pose();

    // Constant visible weight shift between legs + gentle height rise passing through center.
    let ds = curve_loop(t, IDLE, IDLE_SHIFT);
    p = p + stand::shift(ds);
    p.hips.y += 0.014 * (1.0 - (ds + 0.25).abs().min(1.0));
    p.chest.yaw += 5.0 * wave(t, IDLE, 2, 0.15);

    // Action 1 (1.6..3.4s): Toss & catch the floating flame!
    let toss_env = window(t, 1.6, 3.4, 0.30);
    let dip = window(t, 1.65, 2.15, 0.18);
    let throw_up = window(t, 2.05, 2.65, 0.18);
    let catch = window(t, 2.80, 3.32, 0.18);
    p.arm_r.fwd += -10.0 * dip + 16.0 * throw_up - 8.0 * catch;
    p.arm_r.elbow += 14.0 * dip - 18.0 * throw_up + 12.0 * catch;
    p.arm_r.wrist += 16.0 * dip - 20.0 * throw_up + 14.0 * catch;
    p.arm_r.fingers = p.arm_r.fingers.mix(Fingers::OPEN, 0.75 * throw_up);
    p.head.pitch -= 12.0 * window(t, 2.15, 2.95, 0.22);
    p.chest.pitch -= 4.0 * toss_env;

    // Action 2 (4.5..6.4s): Roll & orbit the flame over the fingers!
    let roll_env = window(t, 4.5, 6.4, 0.35);
    let roll_ang = ((t - 4.5) / 1.9 * std::f32::consts::TAU).sin();
    p.arm_r.fwd += 10.0 * roll_env;
    p.arm_r.forearm += 44.0 * roll_ang * roll_env;
    p.arm_r.wrist += 18.0 * ((t - 4.5) / 1.9 * std::f32::consts::TAU).cos() * roll_env;
    p.arm_r.wrist_side += 14.0 * roll_ang * roll_env;
    p.arm_r.fingers = p.arm_r.fingers.mix(Fingers::OPEN, 0.55 * roll_env);
    p.chest.yaw -= 6.0 * roll_env;
    p.head.lean -= 5.0 * roll_env;

    // Action 3 (7.5..9.4s): Close the fist to snuff the flame, flick wrist, and snap open to relight!
    let snuff_env = window(t, 7.5, 9.4, 0.30);
    let closed = window(t, 7.75, 8.55, 0.14);
    let relight = window(t, 8.58, 9.25, 0.14);
    p.arm_r.fwd += 12.0 * closed - 4.0 * relight;
    p.arm_r.elbow += 16.0 * closed - 12.0 * relight;
    p.arm_r.forearm += 38.0 * closed - 16.0 * relight;
    p.arm_r.wrist += 12.0 * closed - 22.0 * relight;
    p.arm_r.fingers = p.arm_r.fingers.mix(Fingers::FIST, closed).mix(Fingers::OPEN, relight);
    p.arm_l.fwd += 8.0 * snuff_env;

    let n = noise3(t, IDLE, 5, 17);
    p.head += j(n.x * 1.6, n.y * 2.2, n.z * 1.4);
    p.arm_l.fwd += 3.0 * wave(t, IDLE, 2, 0.25);
    p.tail = p.tail
        + Tail::wave(6.0, 14.0, t / IDLE * 3.0, 0.85)
        + Tail { sway: 18.0 * wave(t, IDLE, 2, 0.2), lift: 6.0 * wave(t, IDLE, 3, 0.1), ..Tail::default() };
    p
}

/// Helical magic ribbon rising around the character during materialization.
fn helix(ctx: &Ctx, t: f32, phase_off: f32, color: Vec4, alpha: f32) -> Fx {
    let n = 22;
    let progress = Ease::InOut.over(t, 0.35, 2.05);
    let top_y = 0.1 + 2.05 * progress;
    let bot_y = (top_y - 1.15).max(0.02);
    let mut points = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let y = bot_y + (top_y - bot_y) * u;
        let ang = y * 4.4 + t * 4.2 + phase_off;
        let r = (0.39 - 0.10 * (y / 2.1).clamp(0.0, 1.0) + 0.12 * Ease::Out.over(t, 2.0, 2.55)) * ctx.girth();
        let taper = (u * std::f32::consts::PI).sin().powf(0.6);
        let c = Vec4::new(color.x, color.y, color.z, color.w * alpha * taper);
        points.push((vec3(ang.cos() * r, y * ctx.tall(), ang.sin() * r), 0.042 * taper + 0.008, c));
    }
    Fx::Ribbon(Ribbon { points, add: 1.0, weave: Weave::Flow, time: t * 2.4 })
}

fn floor_trace(ctx: &Ctx, f: &mut Frame, angle: f32, alpha: f32, scale: f32) {
    if alpha <= 0.003 {
        return;
    }
    f.fx.push(Fx::Ground(Decal {
        at: Vec3::ZERO,
        radius: 0.44 * scale * ctx.girth(),
        angle,
        color: vec4(0.25, 1.75, 1.05, alpha),
        mark: Mark::MagicCircle,
        grow: scale,
        line: 1.05,
        ..Decal::default()
    }));
}

/// Exact root-space position of the open palm-up caster hand during idle (cleanly inside lane, away from chest/hips).
fn flame_hand_pos(ctx: &Ctx, t: f32) -> Vec3 {
    let t = t.rem_euclid(IDLE);
    let mut pos = vec3(0.24, 1.18 + 0.016 * wave(t, IDLE, 3, 0.0), 0.28);
    // Action 1 (1.6..3.4s): Dip -> toss up -> catch!
    let dip = window(t, 1.60, 2.15, 0.16);
    let toss = window(t, 2.05, 2.70, 0.18);
    let catch = window(t, 2.85, 3.35, 0.16);
    pos += vec3(0.0, -0.08 * dip + 0.10 * toss - 0.06 * catch, 0.04 * toss);
    // Action 2 (4.5..6.4s): Gently lifted forward while rolling wrist to orbit the flame.
    let roll = window(t, 4.5, 6.4, 0.35);
    pos += vec3(-0.02, 0.06, 0.08) * roll;
    // Action 3 (7.5..9.4s): Pulls slightly in when closing fist to snuff, snaps out-up on relight!
    let closed = window(t, 7.75, 8.55, 0.14);
    let relight = window(t, 8.58, 9.25, 0.14);
    pos += vec3(-0.04 * closed + 0.02 * relight, -0.03 * closed + 0.05 * relight, 0.06 * relight);
    ctx.fit(Space::Root, pos)
}

fn caster_hand(ctx: &Ctx, t: f32, hold: f32) -> Hand {
    let t = t.rem_euclid(IDLE);
    let pos = flame_hand_pos(ctx, t);
    let roll_env = window(t, 4.5, 6.4, 0.35);
    let roll_a = ((t - 4.5) / 1.9 * std::f32::consts::TAU).sin() * roll_env;
    let closed = window(t, 7.75, 8.55, 0.14);
    Hand {
        hold,
        pos,
        turn: 1.0,
        fingers: vec3(0.22 + 0.30 * roll_a, 0.12 - 0.25 * closed, 0.94).normalize(),
        palm: vec3(-0.18 + 0.55 * roll_a - 0.45 * closed, 0.96 - 0.35 * closed, 0.18).normalize(),
        elbow_out: 10.0,
    }
}

/// Floating emerald-gold mystic flame perched directly ABOVE the caster palm in world +Y!
fn push_hand_flame(f: &mut Frame, world_pos: Vec3, scale: f32, t: f32) {
    if scale <= 0.02 {
        return;
    }
    // It shines on the hand and the face over it.
    f.light.lamp = world_pos;
    f.light.lamp_color = vec3(0.10, 0.20, 0.09) * scale;
    f.light.glare = vec3(0.30, 1.0, 0.76) * scale.min(1.0);
    let pulse = 1.0 + 0.10 * (t * 7.5).sin();
    let s = scale * pulse;
    // Outer emerald flame tongue rising vertically in world +Y.
    f.fx.push(Fx::Sprite(Sprite {
        at: Anchor::At(world_pos + vec3(0.0, 0.04 * s, 0.0)),
        size: 0.22 * s,
        angle: 6.0 * (t * 5.0).sin(),
        color: vec4(0.32, 2.2, 1.25, 0.94 * scale.min(1.0)),
        dot: Dot::Flame,
        seed: (t * 2.0).fract(),
        ..Sprite::default()
    }));
    // Bright warm gold core.
    f.fx.push(Fx::Sprite(Sprite {
        at: Anchor::At(world_pos + vec3(0.0, 0.01 * s, 0.01)),
        size: 0.11 * s,
        color: vec4(2.6, 2.0, 0.65, 0.96 * scale.min(1.0)),
        dot: Dot::Soft,
        ..Sprite::default()
    }));
    // Tiny orbiting gold spark.
    let ang = t * 4.8;
    f.fx.push(Fx::Sprite(Sprite {
        at: Anchor::At(world_pos + vec3(ang.cos() * 0.075 * s, 0.02 + ang.sin() * 0.025, ang.sin() * 0.075 * s)),
        size: 0.052 * s,
        color: vec4(2.4, 1.85, 0.55, 0.88 * scale.min(1.0)),
        dot: Dot::Spark,
        ..Sprite::default()
    }));
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    f.pose = overlap(t, Lag::default().times(1.15), intro_body);
    f.hand_space[1] = Space::Root;
    f.hands[1] = caster_hand(ctx, 0.0, Ease::InOut.over(t, 2.95, 3.60));

    let dis = 1.0 - Ease::InOut.over(t, 0.50, 1.70);
    f.skin.dissolve = dis;
    f.skin.dissolve_way = -1.0;
    f.skin.edge = vec3(0.45, 2.3, 1.35);
    f.skin.edge_width = 1.25;
    let rim_k = window(t, 0.45, 2.65, 0.45);
    f.skin.rim = vec3(0.25, 1.5, 0.95) * (0.75 * rim_k);

    let reveal = Ease::Out.over(t, 1.90, 2.55);
    // The circle lights it from below and behind until it is swept open.
    let own = 1.0 - reveal;
    f.light.dim = 0.65 * own;
    f.light.rim_r = vec3(0.4, 1.6, 1.1) * own;
    f.light.rim_l = vec3(1.4, 1.0, 0.4) * own;
    f.light.ground = vec3(0.0, 0.5, 0.2) * own;

    let cam_push = window(t, 0.35, 2.75, 0.7);
    f.camera.height = 2.3 - 0.14 * cam_push;
    f.camera.pitch = 4.0 + 3.5 * (1.0 - Ease::InOut.over(t, 0.5, 2.6));
    f.camera.shake = 0.18 * window(t, 2.02, 2.36, 0.10);

    let awake = Ease::Out.over(t, 1.48, 1.68);
    let focus = window(t, 1.62, 2.45, 0.20);
    let blink = (1.0 - awake).max(blink_at(t, 2.88));
    f.face = Face {
        wide: 0.16 * focus,
        squint: 0.16 * Ease::InOut.over(t, 2.65, 3.35) + 0.14 * focus,
        brow_down_l: 0.24 * focus,
        brow_down_r: 0.20 * focus,
        brow_up_r: 0.14 * Ease::InOut.over(t, 2.6, 3.4),
        ..Face::default()
    }
    .smile(0.48 * Ease::InOut.over(t, 2.55, 3.35))
    .ears(0.0, 0.16 * (1.0 - awake), 0.24 * window(t, 1.75, 2.55, 0.22))
    .blink(blink);
    breathe(&mut f.pose, &mut f.face, window(t, 1.65, 3.6, 0.7), 1.0);

    let down = vec3(0.0, 0.35, 1.2);
    let you = ctx.you();
    f.look = Look { at: down.lerp(you, Ease::Out.over(t, 1.45, 2.05)), eyes: 1.0, head: 0.75, body: 0.0, ..Look::default() };

    let grow = Ease::Out.over(t, 0.05, 0.65);
    let sigil_a =
        track(t, &[(0.0, 0.0, Ease::Hold), (0.45, 0.92, Ease::Out), (2.05, 0.98, Ease::Linear), (2.95, 0.048, Ease::Out), (4.5, 0.048, Ease::Linear)]);
    floor_trace(ctx, &mut f, t * 28.0, sigil_a, grow);

    // Caster flame ignites cleanly directly ABOVE the right palm in world +Y (2.95..3.55s) matching idle seamlessly!
    let flame_in = Ease::Out.over(t, 2.95, 3.55);
    let base_flame = f.root.point(flame_hand_pos(ctx, 0.0) + vec3(0.0, 0.11, 0.02));
    push_hand_flame(&mut f, base_flame, flame_in, t);

    let inner_a = window(t, 0.25, 2.60, 0.35);
    if inner_a > 0.01 {
        f.fx.push(Fx::Ground(Decal {
            at: Vec3::ZERO,
            radius: 0.32 * grow * ctx.girth(),
            angle: -t * 52.0,
            color: vec4(2.1, 1.45, 0.38, 0.85 * inner_a),
            mark: Mark::Ring,
            grow,
            line: 0.85,
            ..Decal::default()
        }));
    }

    let hel_a = window(t, 0.38, 2.45, 0.35);
    if hel_a > 0.01 {
        f.fx.push(helix(ctx, t, 0.0, vec4(0.3, 2.0, 1.15, 0.9), hel_a));
        f.fx.push(helix(ctx, t, std::f32::consts::PI, vec4(2.2, 1.55, 0.42, 0.75), hel_a));
    }

    let trail_a = window(t, 1.92, 2.72, 0.18);
    if trail_a > 0.01 {
        for part in [Part::HandL, Part::HandR] {
            f.fx.push(Fx::Trail(Trail {
                on: part,
                offset: Vec3::ZERO,
                secs: 0.28,
                width: 0.09,
                color: vec4(0.35, 2.0, 1.15, 0.75 * trail_a),
                add: 1.0,
                weave: Weave::Core,
            }));
        }
    }

    let rip = span(t, 2.02, 2.75);
    if rip > 0.0 && rip < 1.0 {
        f.fx.push(Fx::Ground(Decal {
            at: Vec3::ZERO,
            radius: (0.22 + 0.44 * Ease::Out.at(rip)) * ctx.girth(),
            color: vec4(0.45, 2.1, 1.25, 0.80 * (1.0 - rip)),
            mark: Mark::Ripple,
            grow: 1.0,
            line: 1.05,
            ..Decal::default()
        }));
    }

    f.fx.push(Fx::Emit(Emitter {
        now: t,
        at: Anchor::At(vec3(0.0, 0.05, 0.0)),
        born: Born::Circle(0.38 * ctx.girth()),
        start: 0.15,
        secs: 1.85,
        count: 52,
        life: [0.65, 1.25],
        vel: vec3(0.0, 1.15, 0.0),
        random: 0.12,
        sway: 0.06,
        size: [0.02, 0.04, 0.0],
        color: [vec4(0.4, 2.2, 1.3, 0.9), vec4(2.1, 1.55, 0.45, 0.75), vec4(0.3, 1.5, 0.9, 0.0)],
        dot: Dot::Spark,
        spin: 90.0,
        seed: 41,
        ..Emitter::default()
    }));

    f.fx.push(Fx::Emit(Emitter {
        now: t - 2.04,
        at: Anchor::On(Part::Chest, vec3(0.0, 0.05, 0.12)),
        born: Born::Sphere(0.12),
        count: 30,
        life: [0.45, 0.9],
        burst: [0.45, 1.15],
        drag: 2.8,
        pull: vec3(0.0, 0.35, 0.0),
        size: [0.024, 0.032, 0.0],
        color: [vec4(2.4, 1.8, 0.55, 0.95), vec4(0.35, 2.0, 1.15, 0.7), vec4(0.2, 1.2, 0.8, 0.0)],
        dot: Dot::Spark,
        stretch: 0.025,
        seed: 73,
        ..Emitter::default()
    }));

    let halo_k = window(t, 1.98, 2.52, 0.18);
    if halo_k > 0.01 {
        f.backs.push(Back {
            kind: BackKind::Halo,
            at: vec3(0.0, 1.08 * ctx.tall(), 0.0),
            size: 0.46 + 0.16 * Ease::Out.over(t, 2.0, 2.52),
            color: vec3(0.25, 1.3, 0.75),
            light: 0.16 * halo_k,
            ..Back::default()
        });
    }
    f.flash = vec4(0.65, 1.0, 0.85, 0.08 * window(t, 2.00, 2.30, 0.08));
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    f.pose = overlap(t, Lag::default(), idle_body);
    f.hand_space[1] = Space::Root;
    f.hands[1] = caster_hand(ctx, t, 1.0);

    // Compute the floating flame directly ABOVE the open palm in world +Y across all 3 signature idle actions!
    let hand_w = f.root.point(flame_hand_pos(ctx, t));
    let mut flame_pos = hand_w + vec3(0.0, 0.11 + 0.018 * wave(t, IDLE, 4, 0.0), 0.02);
    let mut flame_scale = 1.0f32;

    // Action 1 (2.10..2.98s): Flame arcs HIGH straight up above the tossed palm and drops cleanly back!
    let u_toss = span(t, 2.10, 2.98);
    if u_toss > 0.0 && u_toss < 1.0 {
        let arc = 4.0 * u_toss * (1.0 - u_toss);
        flame_pos.y += 0.36 * arc;
        flame_pos.x += 0.02 * (u_toss * std::f32::consts::PI).sin();
        flame_scale = 1.0 + 0.24 * arc;
    }

    // Action 2 (4.6..6.3s): Flame orbits smoothly around the rolling open fingers!
    let roll_env = window(t, 4.6, 6.3, 0.25);
    if roll_env > 0.005 {
        let a = (t - 4.6) / 1.7 * std::f32::consts::TAU * 2.0;
        flame_pos += vec3(a.cos() * 0.095, 0.03 + a.sin() * 0.055, a.sin() * 0.06) * roll_env;
    }

    // Action 3 (7.78..8.60s): Snuffed inside closed fist, then snaps bright on relight (8.60s)!
    let snuffed = window(t, 7.78, 8.60, 0.10);
    let flare = window(t, 8.60, 9.10, 0.12);
    flame_scale *= (1.0 - snuffed) * (1.0 + 0.35 * flare);

    push_hand_flame(&mut f, flame_pos, flame_scale, t);

    // Soft looping embers rising continuously off the floating flame.
    if snuffed < 0.5 {
        f.fx.push(Fx::Emit(Emitter {
            at: Anchor::At(flame_pos),
            born: Born::Sphere(0.03),
            life: [0.45, 0.85],
            vel: vec3(0.0, 0.30, 0.0),
            sway: 0.03,
            size: [0.015, 0.022, 0.0],
            color: [vec4(2.4, 1.9, 0.55, 0.85), vec4(0.35, 2.0, 1.15, 0.55), vec4(0.2, 1.2, 0.8, 0.0)],
            dot: Dot::Spark,
            seed: 95,
            ..Emitter::looping(t, IDLE, 18)
        }));
    }
    // Catch puff (2.98s) & relight burst (8.60s) + snuff smoke wisp (7.90s).
    f.fx.push(Fx::Emit(Emitter {
        now: t - 2.98,
        at: Anchor::At(hand_w + vec3(0.0, 0.10, 0.02)),
        born: Born::Sphere(0.04),
        count: 9,
        life: [0.35, 0.7],
        burst: [0.14, 0.38],
        drag: 2.0,
        size: [0.016, 0.022, 0.0],
        color: [vec4(2.4, 1.9, 0.55, 0.9), vec4(0.35, 2.0, 1.15, 0.6), vec4(0.2, 1.2, 0.8, 0.0)],
        dot: Dot::Spark,
        seed: 96,
        ..Emitter::default()
    }));
    f.fx.push(Fx::Emit(Emitter {
        now: t - 7.90,
        at: Anchor::At(hand_w + vec3(0.0, 0.08, 0.02)),
        born: Born::Sphere(0.03),
        count: 6,
        life: [0.45, 0.85],
        vel: vec3(0.0, 0.24, 0.0),
        size: [0.03, 0.07, 0.11],
        color: [vec4(0.55, 0.68, 0.62, 0.24), vec4(0.45, 0.55, 0.50, 0.14), vec4(0.4, 0.45, 0.42, 0.0)],
        add: 0.0,
        dot: Dot::Smoke,
        seed: 97,
        ..Emitter::default()
    }));
    f.fx.push(Fx::Emit(Emitter {
        now: t - 8.60,
        at: Anchor::At(hand_w + vec3(0.0, 0.10, 0.02)),
        born: Born::Sphere(0.04),
        count: 14,
        life: [0.35, 0.75],
        burst: [0.22, 0.55],
        drag: 2.4,
        size: [0.018, 0.028, 0.0],
        color: [vec4(2.6, 2.0, 0.65, 0.95), vec4(0.35, 2.1, 1.2, 0.7), vec4(0.2, 1.2, 0.8, 0.0)],
        dot: Dot::Spark,
        seed: 98,
        ..Emitter::default()
    }));

    let trace_a = 0.045 + 0.015 * wave(t, IDLE, 2, 0.0) + 0.035 * flare;
    floor_trace(ctx, &mut f, 106.4, trace_a, 1.0);

    let play_f = window(t, 1.9, 3.2, 0.25).max(window(t, 4.7, 6.2, 0.28)).max(flare);
    let ear_twitch = 0.26 * window(t, 2.2, 3.0, 0.16) + 0.22 * window(t, 8.5, 9.2, 0.16);
    f.face = Face { squint: 0.14 + 0.14 * play_f, brow_up_r: 0.14 + 0.18 * play_f, ear_up_l: ear_twitch, ear_up_r: ear_twitch * 0.7, ..Face::default() }
        .smile(0.45 + 0.20 * play_f)
        .blink(blinks(t, IDLE, 3, 11));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 3), 1.1);

    let eyes = ctx.body.eyes;
    let seen = glances(
        t,
        IDLE,
        &[
            (0.0, ctx.you()),
            (1.95, vec3(0.36, eyes + 0.18, 1.2)),
            (3.15, ctx.you()),
            (4.65, vec3(0.34, eyes - 0.30, 1.2)),
            (6.25, ctx.page()),
            (7.55, vec3(0.32, eyes - 0.32, 1.2)),
            (9.25, ctx.you()),
        ],
    );
    f.look.head = 0.62;
    toward_pointer(ctx, &mut f, seen, 0.62);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("flame-flares", &[], Arms::Right, 2.3, flares).with(flares_up),
    Reaction::click("shields-its-flame", &[], Arms::Left, 2.8, shields),
    Reaction::click("sparks-at-you", &[], Arms::Right, 2.3, sparks).with(spits),
    Reaction::click("flame-hops", &[Spot::HandR, Spot::ArmR, Spot::ShoulderR, Spot::Back, Spot::Tail], Arms::Right, 2.2, hops),
    Reaction::click("snuffs-it-and-lights-it", &[], Arms::Right, 3.2, snuffs).with(goes_out).nth(3, 99),
    Reaction::pulled("catches-the-flame", &[], Arms::Right, 2.4, catches),
    Reaction::pulled("blows-it-back-to-life", &[], Arms::Right, 3.0, revives).with(grows_back),
    Reaction::pulled("flame-goes-round-it", &[], Arms::Right, 2.8, goes_round),
    Reaction::pulled("shields-its-flame", &[Spot::HandR, Spot::ArmR, Spot::HandL], Arms::Left, 2.8, shields),
    // Shared ones.
    recycled::WISHES,
    recycled::BOWS,
    recycled::ACHOO,
    recycled::WHEW_AFTER,
];

/// Its flame, `by` times as big and bright.
fn flame(f: &mut Frame, m: &Moment, by: f32) {
    f.light.lamp_color *= by;
    for x in &mut f.fx {
        if let Fx::Sprite(s) = x
            && let Anchor::At(at) = s.at
            && at.distance(m.palms[1]) < 0.9
        {
            // (It grows upward from where it sits.)
            s.at = Anchor::At(at + vec3(0.0, 0.10 * s.size * (by - 1.0), 0.0));
            s.size *= by;
            s.color.w *= by.min(1.0);
        }
    }
}
fn burst(f: &mut Frame, at: Vec3, since: f32, way: Vec3, count: u32, share: f32) {
    f.fx.push(
        Fx::Emit(Emitter {
            now: since,
            at: Anchor::At(at),
            born: Born::Sphere(0.03),
            count,
            life: [0.4, 0.95],
            vel: way,
            burst: [0.12, 0.42],
            drag: 1.6,
            size: [0.016, 0.026, 0.0],
            color: [vec4(2.6, 2.0, 0.65, 0.95), vec4(0.35, 2.1, 1.2, 0.75), vec4(0.2, 1.2, 0.8, 0.0)],
            dot: Dot::Spark,
            seed: 311,
            ..Emitter::default()
        })
        .faded(share),
    );
}
/// Where the flame sits.
fn seat(m: &Moment) -> Vec3 {
    m.palms[1] + vec3(0.0, 0.13, 0.02)
}
fn flares(m: &Moment) -> Does {
    let t = m.t;
    let up = track(t, &[(0.12, 0.0, Ease::Hold), (0.42, 1.0, Ease::InOut), (1.2, 0.7, Ease::InOut), (1.9, 0.0, Ease::InOut)]);
    let sees = 1.0 - smooth((t - 0.95) / 0.2);
    let face = Face { squint: 0.35 * up, brow_up_r: 0.7 * (1.0 - sees), ..Face::default() }.smile(0.55).blink(0.25 * (1.0 - sees));
    Does::at(m.you.lerp(seat(m), 0.85 * sees), face)
        .nudge(1, vec3(0.03, 0.07, 0.05) * up)
        .torso(j(-4.0 * up, 5.0 * up, 0.0))
        .gaze(j(-3.0 * (1.0 - sees), 0.0, 6.0 * (1.0 - sees)))
        .tail(Tail { sway: 10.0 * up, curl: 12.0 * up, ..Tail::default() })
}
fn flares_up(m: &Moment, w: f32, f: &mut Frame) {
    let up = track(m.t, &[(0.18, 0.0, Ease::Hold), (0.40, 1.0, Ease::InOut), (0.9, 0.75, Ease::InOut), (1.7, 0.0, Ease::InOut)]);
    flame(f, m, 1.0 + (1.0 + 0.12 * (m.t * 21.0).sin()) * up * w);
    burst(f, seat(m), m.t - 0.3, vec3(0.0, 0.75, 0.0), 18, w);
}
fn shields(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.3, 0.42);
    let peeks = smooth((t - 1.0) / 0.2) * (1.0 - smooth((t - 2.0) / 0.3));
    // The free hand round the flame, the shoulder between it and whoever that is.
    let over = m.root.rot() * vec3(-0.10, 0.02, 0.10);
    let goal = Hand { hold: 1.0, pos: seat(m) + over, fingers: m.root.rot() * vec3(0.55, 0.55, 0.35), palm: m.root.rot() * vec3(0.55, -0.15, -0.75), elbow_out: 24.0, ..Hand::default() };
    let face = Face { squint: 0.45 * up, brow_up_l: 0.6 * peeks, cheek_puff: 0.25 * up, ..Face::default() }.smile(0.15 + 0.4 * peeks).ears(0.25 * up, 0.0, 0.0);
    Does::at(seat(m).lerp(m.you, peeks), face)
        .arm(0, up, fingers(0.22), Space::Stage, goal)
        .nudge(1, vec3(0.0, 0.0, -0.05) * up)
        .torso(j(7.0 * up, 13.0 * up, 0.0))
        .gaze(j(3.0 * up - 4.0 * peeks, 0.0, -5.0 * up))
        .shrug(5.0 * up)
}
fn sparks(m: &Moment) -> Does {
    let t = m.t;
    let wind = window(t, 0.08, 0.5, 0.2);
    let out = track(t, &[(0.42, 0.0, Ease::Hold), (0.62, 1.0, Ease::InOut), (1.25, 0.8, Ease::InOut), (1.8, 0.0, Ease::InOut)]);
    let face = Face { squint: 0.3, ..Face::default() }.smile(0.4).grin(0.55 * out).brows(0.4 * out).blink(blink_at(t, 1.35));
    Does::at(m.you, face)
        .nudge(1, vec3(-0.02, 0.05, 0.13) * out + vec3(0.03, -0.03, -0.08) * wind)
        .torso(j(5.0 * out - 3.0 * wind, 9.0 * wind - 6.0 * out, 0.0))
        .gaze(j(0.0, 0.0, 7.0 * out))
}
fn spits(m: &Moment, w: f32, f: &mut Frame) {
    let out = track(m.t, &[(0.45, 0.0, Ease::Hold), (0.62, 1.0, Ease::InOut), (1.2, 0.0, Ease::InOut)]);
    flame(f, m, 1.0 + 0.55 * out * w);
    let way = (m.you - seat(m)).normalize_or(Vec3::Z);
    burst(f, seat(m), m.t - 0.55, way * 1.5 + vec3(0.0, 0.35, 0.0), 20, w);
    burst(f, seat(m), m.t - 0.75, way * 1.1 + vec3(0.0, 0.6, 0.0), 10, w);
}
/// Off the palm and down again.
fn hop(t: f32, from: f32, secs: f32) -> f32 {
    let x = ((t - from) / secs).clamp(0.0, 1.0);
    // (Slowly off and softly in: it is a flame, not a ball.)
    smooth(x / 0.5) * (1.0 - smooth((x - 0.5) / 0.5))
}
fn hops(m: &Moment) -> Does {
    let t = m.t;
    let h = hop(t, 0.10, 1.05);
    let gives = window(t, 1.02, 1.5, 0.2);
    let there = 1.0 - smooth((t - 1.35) / 0.2);
    let face = Face { wide: 0.7 * h, jaw: 0.25 * h, ..Face::default() }.brows(0.8 * h).smile(0.65 * (1.0 - there)).blink(0.8 * window(t, 1.4, 1.75, 0.1));
    Does::at(m.you.lerp(seat(m) + Vec3::Y * 0.42 * h, there), face)
        .lifts(vec3(0.05 * (t * 5.0).sin() * h, 0.40 * h, 0.02 * h))
        .nudge(1, vec3(0.02 * h, 0.04 * h - 0.07 * gives, 0.03 * h))
        .torso(j(-5.0 * h + 3.0 * gives, 3.0 * h, 0.0))
        .gaze(j(-6.0 * h, 0.0, 0.0))
        .hips(0.0, -0.016 * gives, 0.0)
}
fn catches(m: &Moment) -> Does {
    let t = m.t;
    // It slips off to the outside, and the hand goes after it.
    let away = window(t, 0.05, 1.25, 0.42);
    let after = window(t, 0.22, 1.42, 0.42);
    let relief = smooth((t - 1.45) / 0.25);
    let off = vec3(0.12, 0.17, 0.05);
    let face = Face { wide: 0.75 * away, jaw: 0.3 * away, ..Face::default() }.brows(0.8 * away).smile(0.6 * relief).blink(0.9 * window(t, 1.5, 1.95, 0.12));
    Does::at((seat(m) + off * away).lerp(m.you, relief), face)
        .lifts(off * (away - after) + Vec3::Y * 0.10 * away)
        .nudge(1, off * 0.8 * after)
        .torso(j(3.0 * after, -7.0 * after, 6.0 * after))
        .shrug(6.0 * away - 5.0 * relief * window(t, 1.4, 2.3, 0.3))
}
fn grows_back(m: &Moment, w: f32, f: &mut Frame) {
    let k = track(m.t, &[(0.0, 0.0, Ease::Hold), (0.30, 1.0, Ease::InOut), (1.45, 0.85, Ease::InOut), (1.75, -0.55, Ease::InOut), (2.6, 0.0, Ease::InOut)]);
    flame(f, m, 1.0 - 0.72 * k * w);
    burst(f, seat(m), m.t - 1.62, vec3(0.0, 0.7, 0.0), 16, w);
}
fn revives(m: &Moment) -> Does {
    let t = m.t;
    let near = window(t, 0.15, 2.3, 0.45);
    let blows = window(t, 0.95, 1.65, 0.16);
    let glad = smooth((t - 1.75) / 0.2);
    let face = Face { pucker: 0.95 * blows, cheek_puff: 0.5 * blows, sad: 0.45 * near * (1.0 - glad), wide: 0.35 * window(t, 1.65, 2.2, 0.12), ..Face::default() }.smile(0.75 * glad).brows(0.4 * near);
    Does::at(seat(m).lerp(m.you, smooth((t - 2.05) / 0.25)), face)
        .nudge(1, vec3(-0.09, 0.09, 0.0) * near)
        .torso(j(4.0 * near, 5.0 * near, 0.0))
        .gaze(j(5.0 * near - 4.0 * window(t, 0.7, 1.0, 0.14), 0.0, 6.0 * near))
}
fn goes_round(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.3, 0.5);
    let a = (t - 0.05) / 2.25 * std::f32::consts::TAU;
    let by = vec3(-0.17 * (1.0 - a.cos()), 0.12 + 0.13 * (a * 0.5).sin(), 0.12 * a.sin()) * k;
    let face = Face { brow_up_r: 0.5 * k, ..Face::default() }.smile(0.45 + 0.2 * k).brows(0.2 * k);
    Does::at((seat(m) + m.root.rot() * by).lerp(m.you, smooth((t - 2.0) / 0.25)), face)
        .lifts(by)
        .nudge(1, vec3(0.0, 0.03, 0.03) * k)
        .gaze(j(0.0, 0.0, 5.0 * a.sin() * k))
}
fn snuffs(m: &Moment) -> Does {
    let t = m.t;
    let shut = window(t, 0.15, 1.75, 0.2);
    let opens = window(t, 1.72, 2.5, 0.2);
    let face = Face { blink_l: 0.45 * shut, blink_r: 0.45 * shut, brow_down_l: 0.4 * shut, brow_down_r: 0.4 * shut, ..Face::default() }.smile(0.6 * opens).brows(0.5 * opens);
    Does::at(m.you, face)
        .nudge(1, vec3(-0.02, -0.06, 0.0) * shut + vec3(0.02, 0.07, 0.06) * opens)
        .gaze(j(2.0 * shut - 3.0 * opens, 0.0, -9.0 * shut + 6.0 * opens))
        .torso(j(-3.0 * shut, 0.0, 0.0))
        .shrug(-2.0 * shut)
}
fn goes_out(m: &Moment, w: f32, f: &mut Frame) {
    let gone = window(m.t, 0.22, 1.82, 0.10);
    flame(f, m, 1.0 + (0.6 * window(m.t, 1.8, 2.5, 0.16) - gone) * w);
    f.fx.push(
        Fx::Emit(Emitter {
            now: m.t - 0.3,
            at: Anchor::At(seat(m)),
            born: Born::Sphere(0.02),
            count: 7,
            life: [0.6, 1.1],
            vel: vec3(0.0, 0.26, 0.0),
            size: [0.03, 0.07, 0.11],
            color: [vec4(0.55, 0.68, 0.62, 0.26), vec4(0.45, 0.55, 0.50, 0.15), vec4(0.4, 0.45, 0.42, 0.0)],
            add: 0.0,
            dot: Dot::Smoke,
            seed: 312,
            ..Emitter::default()
        })
        .faded(w),
    );
    burst(f, seat(m), m.t - 1.78, vec3(0.0, 0.6, 0.0), 22, w);
}
