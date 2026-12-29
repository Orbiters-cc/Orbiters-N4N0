//! Tears into the lane through a crackling vertical rift, braces hard, and leans into a cocky rebel stance with limb glitch slips.
use super::kit::*;
use super::recycled;
use crate::measure::Body;

pub const ACT: Act = Act { id: "glitch-warp", intro_len: INTRO, idle_len: IDLE, echo: 0.15, crossfade: 0.7, brings: Brings::Nothing, still: Still { at: 1.06, x: 0.0, low: -0.15, high: 2.3 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Cool, reactions: OWN };

const INTRO: f32 = 3.4;
const IDLE: f32 = 10.0;
const LAND: f32 = 1.18;

fn mark() -> Root {
    Root::at(Vec3::ZERO, 12.0)
}

fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.10, 12.0);
    [l.moved(0.13, -0.01, -12.0), r.moved(-0.08, 0.01, 15.0)]
}

/// Unmistakable cocky rebel lean-back silhouette:
/// bold wide weight lean back on right leg, head cocked sharply, right thumb casually hooked over the right shoulder,
/// left arm hanging loose & clear at the side (ZERO belly-claw, ZERO hands near hips' front), tail swept out to the left.
fn rebel_pose() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.76);
    p.hips += vec3(0.0, -0.032, -0.025);
    p.pelvis += j(-3.0, -6.0, 0.0);
    p.spine += j(-5.0, 6.0, -4.5);
    p.chest += j(-5.5, 8.0, -4.0);
    p.upper_chest += j(-2.0, 3.0, -2.0);
    p.neck += j(4.5, -8.0, 4.0);
    p.head += j(-3.0, -10.0, 10.0);
    // Left arm hanging super loose & relaxed clearly out to the side.
    p.arm_l =
        Arm { shrug: -4.0, reach: -5.0, fwd: -6.0, side: 15.0, twist: 8.0, elbow: 20.0, forearm: 14.0, wrist: 4.0, wrist_side: 0.0, fingers: Fingers::RELAXED };
    // Right arm: iconic thumb hooked casually back over the right shoulder (away from face & hips!).
    p.arm_r = Arm {
        shrug: 3.0,
        reach: -2.0,
        fwd: 44.0,
        side: 20.0,
        twist: -14.0,
        elbow: 122.0,
        forearm: -54.0,
        wrist: -12.0,
        wrist_side: 6.0,
        fingers: Fingers::THUMB_UP,
    };
    p.tail = Tail { lift: 12.0, side: -34.0, curl: 28.0, sway: -26.0, ..Tail::default() };
    p
}

/// The right fist beside its shoulder, the thumb over it: back, up and outward, so that it is seen from ahead.
fn thumb_over_shoulder(ctx: &Ctx, hold: f32) -> Hand {
    let b = &Body::REFERENCE;
    let at = vec3(b.shoulder_half + 0.075, b.shoulders_up + 0.115, 0.075);
    hand(ctx, 1, Space::Chest, at, vec3(-0.37, 0.86, 0.35), vec3(-0.60, 0.07, -0.80), vec3(0.45, -1.0, 0.25)).held(hold)
}

/// Forward-lunging phase-dash posture bursting out of the vertical rift.
fn dash_pose() -> Pose {
    let mut p = stand::relaxed();
    p.hips = vec3(0.0, -0.14, 0.04);
    p.pelvis = j(16.0, -8.0, 0.0);
    p = p.torso(j(20.0, -10.0, 4.0)).gaze(j(-14.0, 8.0, -3.0));
    p.arm_l =
        Arm { shrug: 6.0, reach: -8.0, fwd: -22.0, side: 24.0, twist: -10.0, elbow: 54.0, forearm: 18.0, wrist: -8.0, wrist_side: 0.0, fingers: Fingers::OPEN };
    p.arm_r =
        Arm { shrug: 8.0, reach: 12.0, fwd: 64.0, side: 14.0, twist: 18.0, elbow: 88.0, forearm: 28.0, wrist: -12.0, wrist_side: 0.0, fingers: Fingers::OPEN };
    p.tail = Tail { lift: 18.0, side: -28.0, curl: 18.0, sway: -20.0, ..Tail::default() };
    p
}

/// Hard braced skid-stop catching forward warp momentum on arrival.
fn brace_pose() -> Pose {
    let mut p = stand::relaxed();
    p.hips = vec3(0.02, -0.26, 0.05);
    p.pelvis = j(18.0, 8.0, -3.0);
    p = p.torso(j(20.0, 10.0, -3.0)).gaze(j(-16.0, -10.0, 2.0));
    p.arm_l =
        Arm { shrug: 5.0, reach: -6.0, fwd: -14.0, side: 26.0, twist: 8.0, elbow: 46.0, forearm: 22.0, wrist: -10.0, wrist_side: 0.0, fingers: Fingers::OPEN };
    p.arm_r =
        Arm { shrug: 8.0, reach: 10.0, fwd: 46.0, side: 18.0, twist: 16.0, elbow: 78.0, forearm: 32.0, wrist: -14.0, wrist_side: 0.0, fingers: Fingers::OPEN };
    p.tail = Tail { lift: 28.0, side: -32.0, curl: 32.0, sway: -24.0, ..Tail::default() };
    p
}

fn intro_body(t: f32) -> Pose {
    let mut p = track(
        t,
        &[
            (0.0, dash_pose(), Ease::Hold),
            (LAND - 0.04, dash_pose(), Ease::InOut),
            (1.36, brace_pose(), Ease::Out),
            (1.78, brace_pose(), Ease::InOut),
            (2.65, rebel_pose(), Ease::InOut),
            (3.40, rebel_pose(), Ease::InOut),
        ],
    );
    let ring = wobble(t - 1.24, 1.3, 0.52);
    p.hips.y -= 0.016 * ring;
    p.chest.pitch += 4.5 * ring;

    let shake_env = window(t, 2.05, 2.75, 0.16);
    if shake_env > 0.001 {
        let osc = ((t - 2.05) * 4.5 * std::f32::consts::TAU).sin();
        p.head.yaw += 24.0 * osc * shake_env;
        p.neck.yaw += 10.0 * osc * shake_env;
        p.head.lean += 8.0 * osc * shake_env;
        p.head.pitch += 6.0 * shake_env;
    }
    p
}

const IDLE_SHIFT: &[(f32, f32)] = &[(0.0, 0.0), (2.0, -0.42), (4.0, 0.08), (6.0, -0.28), (8.0, -0.82), (9.4, -0.10)];

fn idle_body(t: f32) -> Pose {
    let t = t.rem_euclid(IDLE);
    let mut p = rebel_pose();

    // Constant cool weight shift between legs.
    let ds = curve_loop(t, IDLE, IDLE_SHIFT);
    p = p + stand::shift(ds);
    p.hips.y += 0.014 * (1.0 - (ds + 0.35).abs().min(1.0));

    // Action 1 (1.5..3.5s): Short glitch slip of the LEFT arm -> notices it -> briskly shakes wrist twice to clear it (smooth enough for zero pop).
    let slip1 = window(t, 1.50, 2.06, 0.10);
    let slip1_jolt = slip1 * ((t - 1.50) * 4.0 * std::f32::consts::TAU).sin();
    let notice1 = window(t, 1.85, 3.45, 0.28);
    let shake1 = window(t, 2.35, 3.25, 0.16) * ((t - 2.35) * 3.2 * std::f32::consts::TAU).sin();
    p.arm_l.fwd += 32.0 * notice1 + 12.0 * slip1;
    p.arm_l.side += 12.0 * slip1 + 8.0 * notice1 + 10.0 * slip1_jolt;
    p.arm_l.elbow += 66.0 * notice1 + 18.0 * slip1_jolt - 8.0 * shake1.abs();
    p.arm_l.forearm += -44.0 * notice1 + 32.0 * shake1;
    p.arm_l.wrist += 22.0 * shake1;
    p.arm_l.fingers = p.arm_l.fingers.mix(Fingers::CLAW, slip1).mix(Fingers::OPEN, window(t, 2.35, 3.25, 0.16));
    p.chest += j(4.0 * notice1, -8.0 * notice1, 3.0 * notice1);
    p.head += j(10.0 * notice1, -12.0 * notice1, -8.0 * notice1);

    // Action 2 (4.7..6.6s): Short glitch slip of the RIGHT shoulder & head -> squints & rolls it back into place!
    let slip2 = window(t, 4.75, 5.28, 0.10);
    let slip2_jolt = slip2 * ((t - 4.75) * 4.2 * std::f32::consts::TAU).sin();
    let roll2 = window(t, 5.30, 6.45, 0.24);
    let roll_osc = ((t - 5.30) / 1.15 * std::f32::consts::TAU).sin() * roll2;
    p.arm_r.shrug += 12.0 * slip2 + 12.0 * roll_osc;
    p.arm_r.side += 9.0 * slip2_jolt;
    p.arm_r.elbow -= 20.0 * slip2 + 14.0 * roll2;
    p.head.yaw += 14.0 * slip2_jolt;
    p.head.lean += -14.0 * slip2 + 12.0 * roll_osc;

    // Action 3 (7.4..9.3s): Drops thumb-shoulder arm loosely & leans casually across toward Home cards!
    let lean_h = window(t, 7.4, 9.3, 0.38);
    let loose_r =
        Arm { shrug: -3.0, reach: -2.0, fwd: 8.0, side: 16.0, twist: 8.0, elbow: 34.0, forearm: 16.0, wrist: 6.0, wrist_side: 0.0, fingers: Fingers::RELAXED };
    p.arm_r = p.arm_r.mix(loose_r, lean_h);
    p.hips.z += 0.035 * lean_h;
    p.torso_add(j(8.0 * lean_h, -12.0 * lean_h, 4.0 * lean_h));

    let n = noise3(t, IDLE, 5, 151);
    p.head += j(n.x * 1.4, n.y * 1.8, n.z * 1.3);
    p.tail = p.tail
        + Tail::wave(5.5, 14.0, t / IDLE * 3.0, 0.85)
        + Tail { sway: 18.0 * wave(t, IDLE, 2, 0.2), lift: 6.0 * wave(t, IDLE, 3, 0.1), ..Tail::default() };
    p
}

trait TorsoAdd {
    fn torso_add(&mut self, add: J);
}
impl TorsoAdd for Pose {
    fn torso_add(&mut self, add: J) {
        self.spine += add * 0.35;
        self.chest += add * 0.40;
        self.upper_chest += add * 0.25;
    }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let base_feet = stance(ctx);

    let dash = Ease::InOut.over(t, 0.36, LAND);
    let dash_pos = vec3(0.0, 0.24 * (1.0 - dash), -0.78 * (1.0 - dash));
    let mut root = mark();
    root.pos = dash_pos;
    root.yaw = track(t, &[(0.0, -8.0, Ease::Hold), (0.36, -8.0, Ease::Hold), (LAND, 12.0, Ease::InOut)]);
    f.root = root;

    let in_air = t < LAND;
    let toe_hang = 28.0 * (1.0 - Ease::InOut.over(t, LAND - 0.14, LAND));
    f.feet = base_feet.map(|mut ft| {
        ft.pos += dash_pos;
        if in_air {
            ft.roll = toe_hang;
        }
        ft
    });

    f.pose = overlap(t, Lag::default().times(0.95), intro_body);

    f.skin.opacity = Ease::Out.over(t, 0.44, 0.58);
    f.skin.dissolve = 1.0 - Ease::Out.over(t, 0.46, 0.78);
    f.skin.dissolve_way = 0.0;
    f.skin.edge = vec3(0.25, 2.2, 2.6);
    f.skin.edge_width = 1.15;

    let g_dash = 0.62 * window(t, 0.44, 1.24, 0.12);
    let g_t1 = 0.34 * window(t, 1.38, 1.56, 0.04);
    let g_t2 = 0.20 * window(t, 1.80, 1.96, 0.04);
    let glitch = g_dash.max(g_t1).max(g_t2);
    f.skin.glitch = glitch;
    f.skin.rim = vec3(2.2, 0.35, 1.65) * (0.58 * glitch);
    let smear_k = window(t, 0.52, 1.08, 0.14);
    f.skin.smear = vec3(0.0, 0.08, -0.42) * smear_k;

    let ghost_k = window(t, 0.48, 1.36, 0.12);
    if ghost_k > 0.02 {
        f.ghosts = vec![
            Ghost { ago: 0.05, skin: Skin { opacity: 0.46 * ghost_k, fill: vec4(0.22, 1.9, 2.4, 0.88), glitch: 0.35, ..Skin::default() } },
            Ghost { ago: 0.10, skin: Skin { opacity: 0.32 * ghost_k, fill: vec4(2.2, 0.30, 1.55, 0.88), glitch: 0.55, ..Skin::default() } },
            Ghost { ago: 0.15, skin: Skin { opacity: 0.20 * ghost_k, fill: vec4(0.30, 2.0, 0.95, 0.85), glitch: 0.70, ..Skin::default() } },
        ];
    }

    let rift_a = window(t, 0.05, 1.28, 0.18);
    if rift_a > 0.01 {
        let rift_h = 2.08 * ctx.tall() * Ease::Out.over(t, 0.05, 0.42);
        f.fx.push(Fx::beam(
            vec3(-0.04, 0.06, -0.58),
            vec3(-0.04, 0.06 + rift_h, -0.58),
            [0.14 * rift_a, 0.10 * rift_a],
            vec4(0.24, 2.05, 2.5, 0.92 * rift_a),
            Weave::Bolt,
            t * 6.0,
        ));
        f.fx.push(Fx::beam(
            vec3(0.05, 0.08, -0.56),
            vec3(0.05, 0.08 + rift_h * 0.95, -0.56),
            [0.11 * rift_a, 0.08 * rift_a],
            vec4(2.3, 0.30, 1.60, 0.86 * rift_a),
            Weave::Bolt,
            t * 7.5 + 1.3,
        ));
    }

    // The rift shines on its back as it comes out.
    f.light.lamp = vec3(0.0, 1.0, -0.6);
    f.light.lamp_color = vec3(0.35, 0.45, 0.75) * rift_a;

    let pad_a = window(t, 0.08, 2.05, 0.28);
    if pad_a > 0.01 {
        f.fx.push(Fx::Ground(Decal {
            at: Vec3::ZERO,
            radius: 0.42 * ctx.girth(),
            color: vec4(0.25, 1.9, 2.4, 0.65 * pad_a),
            mark: Mark::Tech,
            grow: Ease::Out.over(t, 0.08, 0.48),
            ..Decal::default()
        }));
    }
    f.fx.push(Fx::dust(Vec3::ZERO, t - LAND, 0.68, 161));
    let imp = span(t, LAND, 1.75);
    if imp > 0.0 && imp < 1.0 {
        f.fx.push(Fx::Ground(Decal {
            at: Vec3::ZERO,
            radius: (0.18 + 0.34 * Ease::Out.at(imp)) * ctx.girth(),
            color: vec4(2.2, 0.35, 1.65, 0.80 * (1.0 - imp)),
            mark: Mark::Ripple,
            grow: 1.0,
            line: 1.1,
            ..Decal::default()
        }));
    }

    f.fx.push(Fx::Emit(Emitter {
        now: t,
        at: Anchor::At(vec3(0.0, 1.0, -0.50)),
        born: Born::Box(vec3(0.18, 0.85, 0.08)),
        start: 0.08,
        secs: 0.85,
        count: 38,
        life: [0.3, 0.7],
        vel: vec3(0.0, 0.15, 0.55),
        burst: [0.18, 0.55],
        drag: 2.2,
        size: [0.022, 0.026, 0.0],
        color: [vec4(0.3, 2.2, 2.6, 0.95), vec4(2.3, 0.35, 1.65, 0.75), vec4(0.2, 1.2, 2.0, 0.0)],
        dot: Dot::Square,
        spin: 90.0,
        seed: 163,
        ..Emitter::default()
    }));

    let rain_k = window(t, 0.05, 1.75, 0.25);
    if rain_k > 0.01 {
        f.backs.push(Back {
            kind: BackKind::Rain,
            at: vec3(0.0, 1.05, 0.0),
            size: 0.58,
            color: vec3(0.20, 1.15, 1.45),
            light: 0.14 * rain_k,
            time: t * 2.2,
            ..Back::default()
        });
    }

    let cyber_k = window(t, 0.05, 2.1, 0.30);
    f.light.rim_l = vec3(0.2, 2.4, 2.4) * cyber_k;
    f.light.rim_r = vec3(3.0, 0.4, 2.2) * cyber_k;
    f.camera.shake = 0.24 * window(t, LAND, 1.44, 0.06);
    f.flash = vec4(0.75, 0.95, 1.0, 0.05 * window(t, 0.44, 0.66, 0.05));

    let shake_f = window(t, 2.05, 2.72, 0.14);
    let cool = Ease::InOut.over(t, 2.65, 3.30);
    f.face = Face {
        squint: 0.20 * window(t, 0.5, 1.9, 0.2) + 0.52 * shake_f + 0.16 * cool,
        brow_down_l: 0.25 * window(t, 0.5, 2.0, 0.2),
        brow_down_r: 0.20 * window(t, 0.5, 2.0, 0.2),
        brow_up_l: 0.16 * cool,
        smile_r: 0.52 * cool,
        smile_l: 0.26 * cool,
        ..Face::default()
    }
    .ears(0.18 * window(t, 0.5, 2.1, 0.2), 0.18 * shake_f, 0.12 * cool)
    .blink(blink_at(t, 1.88).max(blink_at(t, 2.86)));
    breathe(&mut f.pose, &mut f.face, window(t, 1.9, 3.35, 0.55), 0.95);

    f.hands[1] = thumb_over_shoulder(ctx, Ease::InOut.over(t, 1.9, 2.65));
    f.hand_space[1] = Space::Chest;
    f.look = Look { at: ctx.you(), eyes: 1.0, head: 0.65, body: 0.0, ..Look::default() };
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    f.pose = overlap(t, Lag::default().times(0.85), idle_body);

    // Its slip shakes the hand loose for a moment; it hangs while the body leans over to the cards.
    f.hands[1] = thumb_over_shoulder(ctx, (1.0 - window(t, 7.4, 9.3, 0.38)) * (1.0 - 0.35 * window(t, 4.75, 5.28, 0.10)));
    f.hand_space[1] = Space::Chest;

    // Action 1 (1.58..1.98s) & Action 2 (4.80..5.20s): Short crisp glitch slips with local pixel sparks + brief chromatic echo!
    let slip1 = window(t, 1.56, 2.00, 0.06);
    let slip2 = window(t, 4.80, 5.22, 0.06);
    let g = (0.28 * slip1).max(0.24 * slip2);
    f.skin.glitch = g;
    f.skin.rim = vec3(0.3, 1.6, 2.2) * (0.40 * g);
    if g > 0.04 {
        f.ghosts = vec![Ghost { ago: 0.04, skin: Skin { opacity: 0.38 * (g / 0.28), fill: vec4(2.2, 0.30, 1.6, 0.85), glitch: 0.45, ..Skin::default() } }];
    }

    // Pixel sparks popping off the glitching left hand (1.62s) and right shoulder (4.86s)!
    f.fx.push(Fx::Emit(Emitter {
        now: t - 1.62,
        at: Anchor::On(Part::HandL, Vec3::ZERO),
        born: Born::Sphere(0.05),
        count: 9,
        life: [0.25, 0.55],
        burst: [0.16, 0.48],
        drag: 2.2,
        size: [0.016, 0.020, 0.0],
        color: [vec4(0.3, 2.1, 2.5, 0.90), vec4(2.2, 0.35, 1.6, 0.65), vec4(0.2, 1.2, 1.8, 0.0)],
        dot: Dot::Square,
        seed: 173,
        ..Emitter::default()
    }));
    f.fx.push(Fx::Emit(Emitter {
        now: t - 4.86,
        at: Anchor::On(Part::ShoulderR, Vec3::ZERO),
        born: Born::Sphere(0.06),
        count: 9,
        life: [0.25, 0.55],
        burst: [0.18, 0.48],
        drag: 2.2,
        size: [0.016, 0.020, 0.0],
        color: [vec4(2.2, 0.35, 1.6, 0.90), vec4(0.3, 2.1, 2.5, 0.65), vec4(0.2, 1.2, 1.8, 0.0)],
        dot: Dot::Square,
        seed: 175,
        ..Emitter::default()
    }));

    let notice1 = window(t, 1.8, 3.3, 0.25);
    let notice2 = window(t, 4.9, 6.4, 0.24);
    let lean_f = window(t, 7.4, 9.2, 0.38);
    f.face = Face {
        squint: 0.16 + 0.24 * notice1 + 0.28 * notice2,
        brow_down_l: 0.22 * notice1,
        brow_down_r: 0.18 * notice2,
        brow_up_l: 0.18 + 0.16 * lean_f,
        smile_r: 0.54 + 0.16 * lean_f,
        smile_l: 0.26 + 0.14 * notice2,
        ear_back_l: 0.24 * slip1,
        ear_back_r: 0.24 * slip2,
        ear_up_l: 0.20 * lean_f,
        ear_up_r: 0.16 * lean_f,
        ..Face::default()
    }
    .blink(blinks(t, IDLE, 3, 179).max(blink_at(t, 5.15)));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 3), 1.1);

    let eyes = ctx.body.eyes;
    let seen = glances(
        t,
        IDLE,
        &[
            (0.0, ctx.you()),
            (1.75, vec3(-0.36, eyes - 0.38, 1.1)),
            (3.35, ctx.you()),
            (4.95, vec3(0.45, eyes - 0.18, 1.1)),
            (6.25, ctx.you()),
            (7.55, ctx.page()),
            (9.20, ctx.you()),
        ],
    );
    f.look.head = 0.60;
    toward_pointer(ctx, &mut f, seen, 0.60);
    f
}

// Touched.
use std::f32::consts::TAU;
const OWN: &[Reaction] = &[
    Reaction::click("glitches", &[], Arms::None, 2.0, slips).with(slip),
    Reaction::click("is-not-quite-there", &[], Arms::None, 2.4, fades_out).with(fade),
    Reaction::click("snaps-its-fingers", &[], Arms::Left, 2.4, snaps).with(snap),
    Reaction::click("stands-there-twice", &[Spot::Chest, Spot::Back, Spot::ShoulderL, Spot::ShoulderR, Spot::Head], Arms::None, 2.6, twice).with(doubles),
    Reaction::pulled("starts-again", &[], Arms::None, 2.8, reboots).with(dark),
    Reaction::pulled("cracks-its-neck", &[], Arms::None, 2.5, cracks).with(slip),
    Reaction::pulled("rubs-out-the-noise", &[], Arms::Left, 2.6, shakes_hand).with(noise_off),
    // Shared ones.
    recycled::ONE_ROUND,
    recycled::KNUCKLES,
    recycled::TOO_SLOW,
    recycled::TEETH,
    recycled::HIC_AGAIN,
];
fn squares(m: &Moment, w: f32, f: &mut Frame, since: f32, at: Anchor, count: u32) {
    f.fx.push(
        Fx::Emit(Emitter {
            now: since,
            at,
            born: Born::Sphere(0.05),
            count,
            life: [0.25, 0.6],
            burst: [0.2, 0.55],
            drag: 2.0,
            size: [0.016, 0.020, 0.0],
            color: [vec4(0.3, 2.1, 2.5, 0.90), vec4(2.2, 0.35, 1.6, 0.65), vec4(0.2, 1.2, 1.8, 0.0)],
            dot: Dot::Square,
            seed: 181 + m.nth,
            ..Emitter::default()
        })
        .faded(w),
    );
}
fn torn(f: &mut Frame, by: f32) {
    f.skin.glitch = f.skin.glitch.max(by);
    f.skin.rim += vec3(0.3, 1.6, 2.2) * (0.5 * by);
}
fn bursts(t: f32) -> f32 {
    window(t, 0.10, 0.42, 0.06) + 0.7 * window(t, 0.62, 0.84, 0.05)
}
fn slips(m: &Moment) -> Does {
    let t = m.t;
    let g = bursts(t);
    let cool = smooth((t - 0.9) / 0.2);
    let face = Face { squint: 0.35, brow_down_l: 0.4 * g, brow_up_r: 0.7 * cool, ..Face::default() }.blink(0.3 * cool).smile(0.2 + 0.4 * cool).ears(0.5 * g, 0.0, 0.0);
    Does::at(m.you, face).hips(0.02 * m.side * g, 0.0, 0.0).torso(j(0.0, 7.0 * m.side * g, -4.0 * m.side * g)).gaze(j(-4.0 * cool, 0.0, m.side * (8.0 * cool - 6.0 * g)))
}
fn slip(m: &Moment, w: f32, f: &mut Frame) {
    torn(f, 0.30 * bursts(m.t) * w);
    squares(m, w, f, m.t - 0.14, Anchor::On(Part::UpperChest, vec3(0.1 * m.side, 0.05, 0.12)), 10);
}
/// Whatever that was, it went through.
fn fades_out(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.2, 0.2);
    let cool = window(t, 1.1, 2.1, 0.25);
    let face = Face { blink_l: 0.3, blink_r: 0.3, brow_up_l: 0.8 * cool, ..Face::default() }.smile(0.55 * cool);
    let at = m.root.point(vec3(m.side * 0.2, m.ctx.body.shoulders - 0.1, 0.5));
    Does { head: 0.65, ..Does::at(m.you.lerp(at, window(t, 0.2, 1.05, 0.16)), face) }.hips(-0.035 * m.side * k, -0.01 * k, 0.0).torso(j(-4.0 * k, 0.0, -6.0 * m.side * k)).gaze(j(-5.0 * cool, 0.0, 7.0 * cool))
}
fn fade(m: &Moment, w: f32, f: &mut Frame) {
    let k = window(m.t, 0.05, 1.15, 0.12) * w;
    f.skin.opacity *= 1.0 - 0.42 * k;
    torn(f, 0.16 * k);
}
fn snaps(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.95, 0.4);
    let hit = smooth((t - 0.78) / 0.07);
    let goal = hand(m.ctx, 0, Space::Chest, vec3(-0.31, 0.11 + 0.02 * hit, 0.22), vec3(0.25, 0.9, 0.35), vec3(0.75, -0.1, -0.6), vec3(-0.8, -0.7, 0.1));
    let g = Fingers { thumb: 0.55, index: 0.12, middle: 0.35 + 0.5 * hit, ring: 0.75, little: 0.8, spread: 0.0 };
    let face = Face { brow_up_l: 0.7 * hit, squint: 0.25, ..Face::default() }.smile(0.3 + 0.4 * hit).blink(blink_at(t, 0.80));
    Does::at(m.you, face).arm(0, up, g, Space::Chest, goal).gaze(j(-4.0 * hit, 0.0, -7.0 * hit)).torso(j(0.0, 4.0 * up, 0.0))
}
fn snap(m: &Moment, w: f32, f: &mut Frame) {
    torn(f, 0.26 * window(m.t, 0.82, 1.15, 0.05) * w);
    squares(m, w, f, m.t - 0.82, Anchor::At(m.palms[0] + vec3(0.0, 0.10, 0.02)), 14);
}
fn twice(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.7, 0.3);
    let to = (t * 0.75 * TAU).sin() * k;
    let face = Face { squint: 0.3, ..Face::default() }.brows(0.4 * k).smile(0.6).ears(0.0, 0.0, 0.5 * k);
    Does::at(m.you, face).hips(0.045 * to * m.side, -0.012 * k, 0.0).torso(j(0.0, 0.0, 7.0 * to * m.side)).gaze(j(0.0, 0.0, -4.0 * to * m.side))
}
/// What it did a moment ago stands beside it.
fn doubles(m: &Moment, w: f32, f: &mut Frame) {
    let k = window(m.t, 0.1, 1.75, 0.25) * w;
    if k > 0.02 {
        f.ghosts.push(Ghost { ago: 0.16, skin: Skin { opacity: 0.45 * k, fill: vec4(0.25, 1.7, 2.1, 0.85), glitch: 0.3, ..Skin::default() } });
        f.ghosts.push(Ghost { ago: 0.30, skin: Skin { opacity: 0.32 * k, fill: vec4(2.1, 0.30, 1.6, 0.85), glitch: 0.4, ..Skin::default() } });
    }
    torn(f, 0.10 * k);
}
/// Off, and on again.
fn reboots(m: &Moment) -> Does {
    let t = m.t;
    let off = track(t, &[(0.05, 0.0, Ease::Hold), (0.55, 1.0, Ease::InOut), (1.15, 1.0, Ease::Hold), (1.42, 0.0, Ease::InOut)]);
    let on = window(t, 1.3, 2.4, 0.18);
    let face = Face { wide: 0.6 * window(t, 1.35, 1.85, 0.12), brow_up_r: 0.6 * smooth((t - 1.9) / 0.2), ..Face::default() }.blink(off.max(blink_at(t, 1.72))).smile(0.55 * smooth((t - 1.8) / 0.25)).ears(0.0, 0.7 * off, 0.6 * on);
    Does { head: 0.7, ..Does::at(m.you, face) }.gaze(j(19.0 * off - 4.0 * on, 0.0, 5.0 * off)).torso(j(12.0 * off - 3.0 * on, 0.0, 0.0)).shrug(-5.0 * off + 3.0 * on).hips(0.0, -0.02 * off, 0.0)
}
fn dark(m: &Moment, w: f32, f: &mut Frame) {
    let off = window(m.t, 0.35, 1.3, 0.2) * w;
    f.skin.fill = f.skin.fill.lerp(vec4(0.02, 0.10, 0.14, 0.75), 0.6 * off);
    torn(f, 0.22 * w * (window(m.t, 0.2, 0.5, 0.07) + window(m.t, 1.18, 1.5, 0.07)));
    squares(m, w, f, m.t - 1.25, Anchor::On(Part::Chest, Vec3::ZERO), 16);
}
fn cracks(m: &Moment) -> Does {
    let t = m.t;
    let a = track(t, &[(0.1, 0.0, Ease::Hold), (0.5, 1.0, Ease::InOut), (0.78, 1.0, Ease::Hold), (1.18, -1.0, Ease::InOut), (1.45, -1.0, Ease::Hold), (1.85, 0.0, Ease::InOut)]);
    let face = Face { squint: 0.35, ..Face::default() }.blink(0.95 * window(t, 0.3, 1.5, 0.2)).smile(0.55 * smooth((t - 1.6) / 0.25)).brows(0.3 * smooth((t - 1.6) / 0.25));
    Does { head: 0.7, ..Does::at(m.you, face) }.gaze(j(3.0 * a.abs(), 4.0 * a, 20.0 * a * m.side)).torso(j(0.0, 0.0, -4.0 * a * m.side)).shrug(4.0 * a.abs())
}
fn shakes_hand(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.0, 0.4);
    let shake = (t * 5.2 * TAU).sin() * window(t, 0.45, 1.25, 0.18);
    let sees = 1.0 - smooth((t - 1.5) / 0.2);
    let goal = hand(m.ctx, 0, Space::Chest, vec3(-0.20 + 0.012 * shake, 0.03, 0.27), vec3(0.30, 0.55, 0.75), vec3(0.35 + 0.35 * shake, 0.55, -0.75), vec3(-0.75, -0.9, 0.1));
    let face = Face { squint: 0.4 * sees, brow_down_l: 0.4 * sees, brow_up_r: 0.6 * (1.0 - sees), ..Face::default() }.smile(0.5 * (1.0 - sees));
    Does { head: 0.65, ..Does::at(m.you.lerp(m.palms[0], sees), face) }.arm(0, up, fingers(0.1), Space::Chest, goal).torso(j(3.0 * up, -4.0 * up, 0.0))
}
fn noise_off(m: &Moment, w: f32, f: &mut Frame) {
    torn(f, 0.20 * window(m.t, 0.4, 1.1, 0.12) * w);
    squares(m, w, f, m.t - 0.5, Anchor::At(m.palms[0]), 10);
    squares(m, w, f, m.t - 0.85, Anchor::At(m.palms[0]), 10);
}
