//! Skips into gentle winter flurries bundled in a crimson scarf, catches a snowflake on its nose, and cups palms catching snow.
use crate::linear::Linear as _;
use super::kit::*;
use super::recycled;

const INTRO: f32 = 4.0;
const IDLE: f32 = 14.0;

pub const ACT: Act = Act { id: "snow-nose", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.6, brings: Brings::Nothing, still: Still { at: INTRO + 4.4, x: 0.0, low: 1.0, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Playful, reactions: OWN };

const CUP_FINGERS: Fingers = Fingers { thumb: 0.16, index: 0.26, middle: 0.30, ring: 0.34, little: 0.38, spread: 0.14 };

fn mark() -> Root {
    Root::at(vec3(0.0, 0.0, 0.0), 8.0)
}

fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.12, 12.0);
    [l.moved(-0.04, -0.02, -8.0), r.moved(0.06, 0.02, 10.0)]
}

/// Cozy winter stance: bundled in a chunky knit scarf, both hands held mid-wide palms-up catching drifting flakes, chin tilted up.
fn rest_pose(_ctx: &Ctx) -> Pose {
    let mut p = stand::relaxed() + stand::shift(-0.18);
    p.hips += vec3(0.0, -0.045, 0.0);
    p.pelvis += j(2.0, -4.0, 1.5);
    p.spine += j(-3.0, 2.0, -1.0);
    p.chest += j(-4.0, 2.0, -1.0);
    p.upper_chest += j(-2.0, 1.0, 0.0);
    p.neck += j(-5.0, -2.0, -2.0);
    p.head += j(-6.0, -2.0, -3.0);
    let cup_arm =
        Arm { shrug: -2.0, reach: 8.0, fwd: 36.0, side: 16.0, twist: -14.0, elbow: 82.0, forearm: -62.0, wrist: -8.0, wrist_side: 0.0, fingers: CUP_FINGERS };
    p.arm_l = cup_arm;
    p.arm_r = Arm { fwd: 40.0, side: 14.0, ..cup_arm };
    p.tail = Tail::low_s(-1.0).tip(18.0, 0.0);
    p
}

/// Cozy chunky knit crimson-and-cream winter scarf worn cleanly outside the neck & chest fur on `Part::UpperChest`.
fn push_scarf_worn(f: &mut Frame, ctx: &Ctx, sway_deg: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let s = ctx.body.shoulder_half / 0.16;
    let cf = ctx.body.chest_front;
    let first = f.props.len();
    let crimson = vec3(0.40, 0.028, 0.040);
    let crimson_dark = vec3(0.26, 0.018, 0.028);
    let cream = vec3(0.42, 0.38, 0.32);

    // Chunky knit collar wrap resting clearly outside the neck fur.
    let mut collar = Prop::new(Solid::Torus, vec3(0.0, 0.165 * s, 0.028 * s), vec3(0.285 * s, 0.285 * s, 0.285 * s))
        .turned(0.0, 14.0, 0.0)
        .color(crimson)
        .metal(0.0, 0.92)
        .clear(alpha)
        .worn(Part::UpperChest);
    collar.bend = 0.36;
    f.props.push(collar);

    // Second snug cream stripe wrap slightly above.
    let mut wrap2 = Prop::new(Solid::Torus, vec3(0.0, 0.200 * s, 0.022 * s), vec3(0.255 * s, 0.255 * s, 0.255 * s))
        .turned(0.0, 10.0, 0.0)
        .color(cream)
        .metal(0.0, 0.92)
        .clear(alpha)
        .worn(Part::UpperChest);
    wrap2.bend = 0.28;
    f.props.push(wrap2);

    // Softly contoured knit scarf tail draping flush against the chest curve (segmented so it hangs naturally and sways gently!).
    let front_z = cf + 0.022 * s;
    f.props.push(
        Prop::new(Solid::Sphere, vec3(-0.056 * s, 0.145 * s, front_z), vec3(0.082 * s, 0.068 * s, 0.066 * s))
            .color(crimson_dark)
            .metal(0.0, 0.92)
            .clear(alpha)
            .worn(Part::UpperChest),
    );

    // Upper drape segment hugging chest downward (+8 deg pitch follows ribcage inward, never sticking stiffly out!).
    let sw1 = sway_deg * 0.65;
    let sw2 = sway_deg * 1.35;
    let dx1 = (sw1.to_radians()).sin() * 0.05 * s;
    let dx2 = (sw2.to_radians()).sin() * 0.10 * s;
    f.props.push(
        Prop::new(Solid::Box, vec3(-0.064 * s + dx1, 0.072 * s, front_z + 0.006 * s), vec3(0.068 * s, 0.115 * s, 0.018 * s))
            .turned(4.0, 8.0, 5.0 + sw1)
            .color(crimson)
            .metal(0.0, 0.92)
            .clear(alpha)
            .worn(Part::UpperChest),
    );
    // Lower draping tail segment with gentle delayed pendulum sway & cream woven band!
    f.props.push(
        Prop::new(Solid::Box, vec3(-0.070 * s + dx2, -0.022 * s, front_z - 0.006 * s), vec3(0.066 * s, 0.105 * s, 0.016 * s))
            .turned(4.0, 11.0, 4.0 + sw2)
            .color(crimson)
            .metal(0.0, 0.92)
            .clear(alpha)
            .worn(Part::UpperChest),
    );
    f.props.push(
        Prop::new(Solid::Box, vec3(-0.072 * s + dx2 * 1.12, -0.056 * s, front_z - 0.010 * s), vec3(0.068 * s, 0.024 * s, 0.018 * s))
            .turned(4.0, 11.0, 4.0 + sw2)
            .color(cream)
            .metal(0.0, 0.92)
            .clear(alpha)
            .worn(Part::UpperChest),
    );
    // Shorter second tail resting flush beside it.
    f.props.push(
        Prop::new(Solid::Box, vec3(-0.018 * s + dx1 * 0.6, 0.068 * s, front_z + 0.002 * s), vec3(0.054 * s, 0.125 * s, 0.016 * s))
            .turned(-5.0, 9.0, -6.0 + sw1 * 0.7)
            .color(crimson_dark)
            .metal(0.0, 0.92)
            .clear(alpha)
            .worn(Part::UpperChest),
    );
    // It lies round the neck, however high that is above this chest's own middle.
    let r = &crate::measure::Body::REFERENCE;
    let off = vec3(0.0, ctx.body.shoulders_up - r.shoulders_up * s * 0.16 / r.shoulder_half, 0.0);
    for p in &mut f.props[first..] {
        p.pos += off;
    }
}

/// Cupped palm-up hand placement in Root space, staying well inside the lane and smoothly bringing both palms together to inspect snow.
fn apply_catch_hands(f: &mut Frame, ctx: &Ctx, hold: f32, together: f32, shake_wave: f32, breath_v: f32, sway: f32) {
    let b = ctx.body;
    let open_r = vec3(b.waist_side * 1.18 + 0.012 * sway, b.shoulders - 0.28 + 0.014 * breath_v, b.chest_front + 0.20);
    let open_l = vec3(-b.waist_side * 1.18 + 0.012 * sway, b.shoulders - 0.26 + 0.014 * breath_v, b.chest_front + 0.20);

    let cup_r = vec3(0.068, b.shoulders - 0.24, b.chest_front + 0.27);
    let cup_l = vec3(-0.068, b.shoulders - 0.24, b.chest_front + 0.27);

    let r_pos = open_r.lerp(cup_r, together) + vec3(0.022 * shake_wave, 0.014 * shake_wave.abs(), 0.0);
    let l_pos = open_l.lerp(cup_l, together) + vec3(-0.022 * shake_wave, 0.014 * shake_wave.abs(), 0.0);

    // Palm-up cupped orientations with neutral relaxed wrists (< 55 deg).
    let fr = vec3(-0.18 - 0.25 * together, 0.14, 0.97).normalize();
    let pr = vec3(-0.34 - 0.18 * together, 0.92, -0.18).normalize();
    let fl = vec3(0.18 + 0.25 * together, 0.14, 0.97).normalize();
    let pl = vec3(0.34 + 0.18 * together, 0.92, -0.18).normalize();

    f.hand_space[1] = Space::Root;
    f.hands[1] = Hand { hold, pos: r_pos, turn: 1.0, fingers: fr, palm: pr, elbow_out: 10.0 };
    f.hand_space[0] = Space::Root;
    f.hands[0] = Hand { hold, pos: l_pos, turn: 1.0, fingers: fl, palm: pl, elbow_out: 10.0 };
}

/// Gentle looping ambient snowfall confined to the lane width so it never clutters the UI text.
fn push_snowfall(ctx: &Ctx, f: &mut Frame, now: f32, period: f32, alpha: f32) {
    let high = ctx.body.height + 0.31;
    if alpha <= 0.01 {
        return;
    }
    f.fx.push(Fx::Emit(Emitter {
        now,
        at: Anchor::At(vec3(0.0, high, 0.12)),
        born: Born::Box(vec3(0.68, 0.10, 0.45)),
        start: 0.0,
        secs: if period > 0.0 { 0.0 } else { 4.2 },
        count: if period > 0.0 { 36 } else { 22 },
        period,
        life: [3.2, 4.6],
        vel: vec3(-0.04, -0.46, 0.02),
        random: 0.05,
        sway: 0.09,
        spin: 55.0,
        size: [0.022, 0.028, 0.012],
        vary: 0.4,
        color: [vec4(0.85, 0.94, 1.0, 0.0), vec4(0.88, 0.96, 1.0, 0.72 * alpha), vec4(0.80, 0.92, 1.0, 0.0)],
        add: 0.35,
        dot: Dot::Snow,
        seed: 91,
        ..Emitter::default()
    }));
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let b = ctx.body;
    // 0.00: completely empty lane!
    let start_x = OUTSIDE;
    let end_root = mark();
    let walk_start = 0.14;
    let walk_steps = 3;
    let gait = Gait { step: 0.40, bounce: 0.036, arms: 24.0, crouch: 0.048, ..Gait::HAPPY };
    let walk_done = walk_end(walk_start, walk_steps, &gait); // ~1.34 s

    let path = |u: f32| -> Root {
        let s = travel(u, walk_start, walk_done, 0.15, 0.25);
        let pos = vec3(start_x, 0.0, -0.04).lerp(end_root.pos, s);
        let yaw = (-78.0f32).mix(end_root.yaw, Ease::InOut.over(u, walk_done - 0.50, walk_done + 0.14));
        Root::at(pos, yaw)
    };

    f.root = path(t);
    f.skin.opacity = span(t, 0.08, 0.26);

    let walked = walk(ctx, t, walk_start, walk_steps, false, &gait, stance(ctx), path);
    f.feet = walked.feet;

    // 1.50..2.45: looks up catching flakes -> hero flake lands right on nose at 2.35..3.00 -> puffs cheeks & blows it off at 2.95!
    let nose_freeze = window(t, 2.25, 3.25, 0.26);
    let blow_puff = window(t, 2.88, 3.38, 0.14);

    let body_at = |u: f32| -> Pose {
        let nf = window(u, 2.25, 3.25, 0.26);
        let bl = window(u, 2.88, 3.38, 0.14);
        let wonder = window(u, 1.38, 2.35, 0.30);
        let walking = 1.0 - Ease::InOut.over(u, walk_done - 0.22, walk_done + 0.20);
        let mut p = rest_pose(ctx);
        p.hips.y -= 0.02 * walking + 0.02 * nf;
        p = p.torso(j(-6.0 * wonder - 5.0 * nf + 6.0 * bl, 6.0 * wonder, -3.0 * nf));
        p = p.gaze(j(-12.0 * wonder + 5.0 * nf - 4.0 * bl, 0.0, -5.0 * nf));
        p
    };

    let base_pose = overlap(t, Lag::default(), body_at);
    let walk_blend = 1.0 - Ease::InOut.over(t, walk_done - 0.10, walk_done + 0.18);
    f.pose = base_pose + walked.pose * walk_blend;
    let hands_in = Ease::InOut.over(t, 1.48, 2.18);
    f.pose.arm_l.fingers = Fingers::RELAXED.mix(CUP_FINGERS, hands_in);
    f.pose.arm_r.fingers = Fingers::RELAXED.mix(CUP_FINGERS, hands_in);
    apply_catch_hands(&mut f, ctx, hands_in, 0.0, 0.0, 0.0, 0.0);

    // Cozy crimson scarf worn on UpperChest!
    let vis = f.skin.opacity;
    push_scarf_worn(&mut f, ctx, 4.0 * (1.0 - hands_in) * (t * 6.0).sin(), vis);
    push_snowfall(ctx, &mut f, t - 0.08, 0.0, span(t, 0.08, 0.45));

    // Hero sparkling snowflake drifts onto the exact tip of the snout (`Anchor::On(Part::Head, nose_tip)` while perched!)
    // and eyes genuinely CROSS looking straight at the tip of the nose!
    if t >= 1.65 && t <= 3.90 {
        let drop_u = Ease::InOut.over(t, 1.65, 2.32);
        let blow_u = Ease::Out.over(t, 2.98, 3.85);
        let nose_local = ctx.nose();
        let a = span(t, 1.65, 1.95) * (1.0 - span(t, 3.45, 3.88));
        let anchor = if t >= 2.32 && t < 2.98 {
            Anchor::On(Part::Head, nose_local)
        } else if t < 2.32 {
            let start_off = vec3(0.14 * (1.0 - drop_u) + 0.03 * (t * 4.0).sin() * (1.0 - drop_u), 0.36 * (1.0 - drop_u), 0.04 * (1.0 - drop_u));
            Anchor::On(Part::Head, nose_local + start_off)
        } else {
            Anchor::On(Part::Head, nose_local + vec3(-0.36 * blow_u, 0.32 * blow_u, 0.24 * blow_u))
        };
        f.fx.push(Fx::Sprite(Sprite {
            at: anchor,
            size: 0.062 * (1.0 - 0.3 * blow_u),
            angle: t * 44.0,
            color: vec4(0.95, 1.05, 1.25, 0.96 * a),
            add: 0.55,
            dot: Dot::Snow,
            ..Sprite::default()
        }));
    }

    // Close nose-tip target makes BOTH eyes converge inward (cross-eyed!) directly at the perched snowflake!
    let nose_look = f.root.point(vec3(0.0, b.eyes - 0.06 * b.head_up / crate::measure::Body::REFERENCE.head_up, b.head_front));
    let sky_look = vec3(0.0, b.height + 0.9, 2.5);
    let wonder = window(t, 1.38, 2.20, 0.28);
    let look_at = ctx.you().lerp(sky_look, wonder * 0.75).lerp(nose_look, nose_freeze);
    f.look = Look { at: look_at, eyes: 1.0, head: 0.45 * (1.0 - 0.55 * nose_freeze), body: 0.0, ..Look::default() };

    let mut face = Face::default().smile(0.60 + 0.25 * Ease::Out.over(t, 3.15, 3.85)).blink(blink_at(t, 1.42).max(blink_at(t, 3.55)));
    face.wide = 0.55 * nose_freeze * (1.0 - blow_puff);
    face.squint = 0.35 * blow_puff;
    face.cheek_puff = 0.78 * blow_puff;
    face.pucker = 0.80 * blow_puff;
    face.ear_up_l = 0.35 * nose_freeze;
    face.ear_up_r = 0.35 * nose_freeze;
    f.face = face;
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let b = ctx.body;
    f.root = mark();
    f.feet = stance(ctx);

    // Action 1 (2.4..6.2 s): Hero snowflake lands right on the nose -> cute surprise -> puffs cheeks & blows it upward!
    let nose_freeze = window(t, 3.20, 5.20, 0.42);
    let blow_puff = window(t, 4.55, 5.25, 0.16);
    let laugh = window(t, 5.10, 6.25, 0.26);

    // Action 2 (8.4..12.4 s): Cups both palms together inspecting a tiny freshly caught snow mound, then shakes chilly fingers!
    let cup_together = window(t, 8.40, 11.45, 0.62);
    let shake_env = window(t, 11.15, 12.25, 0.22);
    let shake_wave = shake_env * ((t - 11.15) * 16.0).sin();

    let air = breath(t, IDLE, 3);
    let sway = wave(t, IDLE, 1, 0.0);

    let body_at = |u: f32| -> Pose {
        let nf = window(u, 3.20, 5.20, 0.42);
        let bl = window(u, 4.55, 5.25, 0.16);
        let ct = window(u, 8.40, 11.45, 0.62);
        let sw = wave(u, IDLE, 1, 0.0);
        let mut p = rest_pose(ctx) + stand::shift(0.24 * sw - 0.18 * nf + 0.18 * ct);
        p.hips += vec3(0.0, -0.02 * nf - 0.02 * ct, -0.02 * nf);
        p = p.torso(j(-6.0 * nf + 6.0 * bl + 10.0 * ct, 4.0 * ct, -3.5 * nf + 2.5 * sw));
        p = p.gaze(j(5.0 * nf - 5.0 * bl + 16.0 * ct, 0.0, -5.0 * nf + 4.0 * ct));
        // It holds still for the flake, laughs, comes close in the cold of the snow, and shakes with the fingers.
        p.tail = p.tail.mix(Tail::tucked(-0.8), 0.85 * ct) + Tail::puffed() * (0.45 * nf) + Tail::lash(u * 2.0, 34.0 * window(u, 5.10, 6.25, 0.26) + 30.0 * window(u, 11.15, 12.25, 0.22));
        p
    };

    f.pose = overlap(t, Lag::default(), body_at);
    let loose_shake = Fingers::OPEN;
    f.pose.arm_l.fingers = CUP_FINGERS.mix(loose_shake, shake_env * 0.65);
    f.pose.arm_r.fingers = CUP_FINGERS.mix(loose_shake, shake_env * 0.65);
    apply_catch_hands(&mut f, ctx, 1.0, cup_together, shake_wave, air, sway);

    push_scarf_worn(&mut f, ctx, 5.5 * sway + 4.5 * blow_puff, 1.0);
    push_snowfall(ctx, &mut f, t, IDLE, 1.0);

    // Action 1 hero snowflake anchored right onto the tip of the snout (`Anchor::On(Part::Head, nose_local)`)!
    if t >= 2.35 && t <= 6.05 {
        let drop_u = Ease::InOut.over(t, 2.35, 3.48);
        let blow_u = Ease::Out.over(t, 4.78, 5.95);
        let nose_local = ctx.nose();
        let a = span(t, 2.35, 2.75) * (1.0 - span(t, 5.50, 6.00));
        let anchor = if t >= 3.48 && t < 4.78 {
            Anchor::On(Part::Head, nose_local)
        } else if t < 3.48 {
            let start_off = vec3(-0.12 * (1.0 - drop_u) + 0.03 * (t * 3.8).sin() * (1.0 - drop_u), 0.36 * (1.0 - drop_u), 0.04 * (1.0 - drop_u));
            Anchor::On(Part::Head, nose_local + start_off)
        } else {
            Anchor::On(Part::Head, nose_local + vec3(-0.42 * blow_u, 0.34 * blow_u, 0.24 * blow_u))
        };
        f.fx.push(Fx::Sprite(Sprite {
            at: anchor,
            size: 0.062 * (1.0 - 0.25 * blow_u),
            angle: t * 44.0,
            color: vec4(0.95, 1.08, 1.28, 0.96 * a),
            add: 0.55,
            dot: Dot::Snow,
            ..Sprite::default()
        }));
    }

    // Action 2 tiny sculpted snow tuft resting right in the cupped palms (`8.80..11.35`) + sparkle burst on shake!
    if cup_together > 0.25 {
        let tuft_s = span(cup_together, 0.25, 0.78);
        let tuft_pos = f.root.point(vec3(0.0, b.shoulders - 0.20, b.chest_front + 0.28));
        f.props.push(
            Prop::new(Solid::Sphere, tuft_pos, vec3(0.088, 0.052, 0.074) * tuft_s)
                .color(vec3(0.42, 0.48, 0.56))
                .metal(0.0, 0.88)
                .glowing(vec3(0.04, 0.07, 0.12)),
        );
    }
    if t >= 11.20 && t <= 12.60 {
        f.fx.push(Fx::Emit(Emitter {
            now: t - 11.20,
            at: Anchor::At(f.root.point(vec3(0.0, b.shoulders - 0.22, b.chest_front + 0.26))),
            born: Born::Sphere(0.08),
            secs: 0.35,
            count: 14,
            life: [0.40, 0.80],
            vel: vec3(0.0, 0.22, 0.10),
            burst: [0.18, 0.42],
            pull: vec3(0.0, -1.2, 0.0),
            size: [0.022, 0.018, 0.004],
            color: [vec4(0.90, 0.98, 1.0, 0.90), vec4(0.75, 0.90, 1.0, 0.50), vec4(0.65, 0.85, 1.0, 0.0)],
            dot: Dot::Snow,
            seed: 97,
            ..Emitter::default()
        }));
    }

    let mut face = Face::default().smile(0.60 + 0.25 * laugh + 0.18 * cup_together).grin(0.42 * laugh).blink(blinks(t, IDLE, 3, 93));
    face.wide = 0.52 * nose_freeze * (1.0 - blow_puff);
    face.squint = 0.42 * laugh + 0.25 * cup_together;
    face.cheek_puff = 0.78 * blow_puff;
    face.pucker = 0.82 * blow_puff;
    face.ear_up_l = 0.35 * nose_freeze + 0.20 * cup_together;
    face.ear_up_r = 0.35 * nose_freeze + 0.20 * cup_together;
    f.face = face;
    breathe(&mut f.pose, &mut f.face, air, 1.0);

    let base_look = glances(t, IDLE, &[(0.0, ctx.you()), (6.6, ctx.page()), (12.8, ctx.you())]);
    // Close nose-tip target converges BOTH eyes inward (cross-eyed!) onto the perched snowflake!
    let nose_look = f.root.point(vec3(0.0, b.eyes - 0.06 * b.head_up / crate::measure::Body::REFERENCE.head_up, b.head_front));
    let hands_look = vec3(0.0, b.shoulders - 0.20, 1.25);
    let default_look = base_look.lerp(nose_look, nose_freeze).lerp(hands_look, cup_together);
    toward_pointer(ctx, &mut f, default_look, 0.55 * (1.0 - 0.55 * nose_freeze));
    f
}

// Touched.
use std::f32::consts::TAU;
const OWN: &[Reaction] = &[
    Reaction::click("blows-snow-at-you", &[], Arms::Busy, 2.8, blows).with(flurry),
    Reaction::click("makes-a-snowball", &[], Arms::Busy, 3.5, kneads).with(ball),
    Reaction::click("a-snowball-hits-it", &[], Arms::None, 3.4, is_hit).with(snowball).eased(0.05, 0.5),
    // (Whoever goes on: the next one is a snowball.)
    Reaction::click("a-snowball-hits-it", &[], Arms::None, 3.4, is_hit).with(snowball).eased(0.05, 0.5).nth(2, 3),
    Reaction::click("one-on-its-tongue", &[], Arms::None, 2.9, tastes).with(falls_on),
    Reaction::click("into-its-scarf", &[], Arms::None, 2.6, snuggles),
    Reaction::pulled("shakes-the-snow-off", &[], Arms::None, 2.3, shakes).with(snow_off),
    Reaction::pulled("warms-its-paws", &[], Arms::Busy, 3.2, warms).with(steam),
    Reaction::pulled("tightens-its-scarf", &[], Arms::Busy, 2.7, tightens),
    // Shared ones.
    recycled::QUICK_TOES,
    recycled::ARMS_WIDE,
    recycled::ACHOO,
    recycled::TICKLISH,
    recycled::NO_LEGS,
];
/// Both palms up side by side, `up` from the chest to the mouth.
fn cupped(m: &Moment, up: f32, near: f32) -> [Hand; 2] {
    [-1.0f32, 1.0].map(|s| {
        let k = usize::from(s > 0.0);
        hand(m.ctx, k, Space::Chest, vec3(s * (0.052 - 0.02 * near), 0.02 + 0.13 * up, 0.27), vec3(-s * 0.45, 0.18, 0.95), vec3(-s * 0.40, 0.92, -0.18), vec3(s * 0.65, -0.9, 0.1))
    })
}
fn mid(m: &Moment) -> Vec3 {
    (m.palms[0] + m.palms[1]) * 0.5
}
fn blows(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.1, 0.45);
    let lifts = smooth((t - 0.3) / 0.5);
    let fills = window(t, 0.35, 1.0, 0.25);
    let blow = window(t, 0.98, 1.65, 0.12);
    let [l, r] = cupped(m, lifts, 0.0);
    let face = Face { cheek_puff: 0.75 * fills + 0.45 * blow, pucker: 0.9 * blow, ..Face::default() }.blink(0.3 * fills).brows(0.35 * fills).smile(0.8 * smooth((t - 1.65) / 0.25)).ears(0.0, 0.0, 0.5 * up);
    Does { head: 0.6, ..Does::at(m.you, face) }.arm(0, up, CUP_FINGERS, Space::Chest, l).arm(1, up, CUP_FINGERS, Space::Chest, r).gaze(j(-5.0 * fills + 5.0 * blow, 0.0, 0.0)).torso(j(-4.0 * fills + 5.0 * blow, 0.0, 0.0)).shrug(5.0 * fills)
}
fn flakes(m: &Moment, w: f32, f: &mut Frame, since: f32, at: Anchor, vel: Vec3, count: u32) {
    f.fx.push(
        Fx::Emit(Emitter {
            now: since,
            at,
            born: Born::Sphere(0.05),
            secs: 0.3,
            count,
            life: [0.6, 1.2],
            vel,
            burst: [0.08, 0.32],
            random: 0.08,
            drag: 1.3,
            pull: vec3(0.0, -0.45, 0.0),
            sway: 0.05,
            spin: 70.0,
            size: [0.016, 0.024, 0.008],
            vary: 0.5,
            color: [vec4(0.90, 0.98, 1.0, 0.0), vec4(0.88, 0.96, 1.0, 0.95), vec4(0.75, 0.90, 1.0, 0.0)],
            add: 0.35,
            dot: Dot::Snow,
            seed: 101 + m.nth,
            ..Emitter::default()
        })
        .faded(w),
    );
}
fn flurry(m: &Moment, w: f32, f: &mut Frame) {
    flakes(m, w, f, m.t - 1.0, Anchor::At(mid(m) + vec3(0.0, 0.05, 0.03)), vec3(0.0, 0.28, 0.75), 34);
}
fn kneads(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.95, 0.42);
    let press = (0.5 - 0.5 * ((t - 0.45) * 1.9 * TAU).cos()) * window(t, 0.45, 1.6, 0.15);
    let shows = window(t, 1.75, 2.75, 0.3);
    let b = |s: f32| {
        // One over the other while it is made, both under it when it is shown.
        let roll = 1.0 - shows;
        let over = s * roll;
        let k = usize::from(s > 0.0);
        hand(m.ctx, k, Space::Chest, vec3(s * 0.045, 0.05 + 0.10 * shows + over * (0.062 - 0.018 * press), 0.27 + 0.05 * shows), vec3(-s * 0.55, 0.15, 0.85), vec3(-s * 0.3 * shows - s * 0.25, 0.92 * (shows - over), -0.18), vec3(s * 0.75, -0.8, 0.1))
    };
    let face = Face { tongue_out: 0.3 * window(t, 0.4, 1.6, 0.2), squint: 0.25 * (1.0 - shows), ..Face::default() }.smile(0.6 + 0.3 * shows).grin(0.6 * shows).brows(0.6 * shows).ears(0.0, 0.0, 0.7 * shows);
    let at = m.you.lerp(mid(m), 1.0 - smooth((t - 1.75) / 0.2));
    Does { head: 0.7, ..Does::at(at, face) }.arm(0, up, CUP_FINGERS, Space::Chest, b(-1.0)).arm(1, up, CUP_FINGERS, Space::Chest, b(1.0)).torso(j(5.0 * (1.0 - shows) * up, 0.0, 2.0 * press)).gaze(j(0.0, 0.0, 8.0 * shows)).tail(wag(t, 0.8 * shows))
}
fn ball(m: &Moment, w: f32, f: &mut Frame) {
    let t = m.t;
    let big = smooth((t - 0.45) / 1.1) * (1.0 - smooth((t - 2.62) / 0.14)) * smooth(w * 1.6 - 0.3);
    let at = mid(m) + vec3(0.0, 0.045 * window(t, 1.75, 3.2, 0.3), 0.055);
    if big > 0.03 {
        f.props.push(Prop::new(Solid::Sphere, at, Vec3::splat(0.052 * big)).color(vec3(0.42, 0.48, 0.56)).metal(0.0, 0.88).glowing(vec3(0.04, 0.07, 0.12)));
    }
    // Pressed a little too hard.
    flakes(m, w, f, t - 2.62, Anchor::At(at), vec3(0.0, 0.25, 0.05), 26);
}
/// When the ball that is thrown at it lands on its nose, and when what stays there is shaken off.
const HIT: f32 = 0.42;
const OFF: f32 = 1.72;
fn is_hit(m: &Moment) -> Does {
    let t = m.t;
    let hit = window(t, HIT - 0.04, 1.02, 0.14);
    let sees = window(t, 0.98, 1.52, 0.16);
    let shake = window(t, 1.50, 2.12, 0.16);
    let laugh = smooth((t - 2.05) / 0.25);
    let nose = own(m, vec3(0.0, m.ctx.body.eyes - 0.06 * m.ctx.body.head_up / crate::measure::Body::REFERENCE.head_up, m.ctx.body.head_front));
    let face = Face { wide: 0.6 * sees, cheek_puff: 0.5 * hit, squint: 0.35 * laugh, ..Face::default() }
        .blink((0.95 * hit).max(0.9 * shake))
        .smile(0.8 * laugh)
        .grin(0.7 * laugh)
        .ears(0.6 * hit, 0.0, 0.5 * sees + 0.4 * laugh);
    Does { head: 0.5, cross: sees, ..Does::at(m.you.lerp(nose, sees), face) }
        .gaze(j(-15.0 * hit + 3.0 * sees, 17.0 * (t * 3.4 * TAU).sin() * shake, 5.0 * hit * m.side))
        .torso(j(-7.0 * hit, 5.0 * (t * 3.4 * TAU - 0.6).sin() * shake, 0.0))
        .hips(0.0, -0.012 * hit, -0.025 * hit)
        .shrug(9.0 * hit)
        .tail(wag(t, 0.7 * laugh))
}
fn snowball(m: &Moment, w: f32, f: &mut Frame) {
    let t = m.t;
    let nose = m.ctx.nose();
    let snow = |at: Vec3, size: Vec3| Prop::new(Solid::Sphere, at, size).color(vec3(0.42, 0.48, 0.56)).metal(0.0, 0.88).glowing(vec3(0.04, 0.07, 0.12)).worn(Part::Head);
    if t < HIT {
        // From before it, low on one side: thrown by whoever is at the screen.
        let x = (t / HIT).clamp(0.0, 1.0);
        let from = nose + vec3(0.40 * m.side, -0.30, 1.35);
        f.props.push(snow(from.lerp(nose, x) + Vec3::Y * 0.60 * x * (1.0 - x), Vec3::splat(0.095) * smooth(x * 6.0)));
        return;
    }
    // What stays on its nose, until it is shaken off.
    let left = (1.0 - smooth((t - OFF) / 0.10)) * w;
    if left > 0.02 {
        for (at, size) in [(vec3(0.0, 0.018, 0.0), vec3(0.074, 0.050, 0.060)), (vec3(0.022, 0.034, -0.012), vec3(0.040, 0.034, 0.038)), (vec3(-0.024, 0.026, -0.006), vec3(0.036, 0.030, 0.036))] {
            f.props.push(snow(nose + at, size * left));
        }
    }
    flakes(m, w, f, t - HIT, Anchor::On(Part::Head, nose), vec3(0.0, 0.30, 0.25), 38);
    flakes(m, w, f, t - OFF, Anchor::On(Part::Head, nose), vec3(0.0, 0.18, 0.15), 22);
}
fn tastes(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.45, 0.35);
    let got = window(t, 1.18, 1.5, 0.1);
    let mm = smooth((t - 1.55) / 0.25);
    let above = own(m, vec3(0.08, m.ctx.body.height + 0.8, 0.9));
    let out = window(t, 0.35, 1.3, 0.16);
    let face = Face { tongue_out: 0.95 * out, jaw: 0.42 * out, squint: 0.3 * out, ..Face::default() }.blink((0.9 * got).max(0.95 * window(t, 1.6, 2.2, 0.16))).smile(0.4 + 0.5 * mm).ears(0.0, 0.3 * up, 0.5 * got);
    Does { head: 0.75, ..Does::at(m.you.lerp(above, up), face) }.gaze(j(-7.0 * up + 3.0 * mm, 0.0, 5.0 * (t * 1.2 * TAU).sin() * window(t, 0.5, 1.2, 0.2) + 7.0 * mm)).torso(j(-6.0 * up, 0.0, 0.0)).shrug(6.0 * window(t, 1.5, 2.3, 0.2)).tail(wag(t, 0.6 * mm))
}
fn falls_on(m: &Moment, w: f32, f: &mut Frame) {
    let x = (m.t / 1.2).min(1.0);
    let a = (1.0 - smooth((m.t - 1.2) / 0.08)) * smooth(m.t / 0.2) * w;
    let nose = m.ctx.nose();
    let at = nose + vec3(0.07 * (m.t * 5.0).sin() * (1.0 - x), -0.045 + 0.42 * (1.0 - x), 0.01);
    f.fx.push(Fx::Sprite(Sprite { at: Anchor::On(Part::Head, at), size: 0.05, angle: m.t * 60.0, color: vec4(0.95, 1.08, 1.28, 0.95 * a), add: 0.5, dot: Dot::Snow, ..Sprite::default() }));
}
fn snuggles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.1, 0.4);
    let rub = (t * 1.3 * TAU).sin() * window(t, 0.4, 1.8, 0.25);
    let face = Face { cheek_puff: 0.3 * k, ..Face::default() }.blink(0.95 * window(t, 0.3, 1.55, 0.2)).smile(0.85).ears(0.0, 0.5 * k, 0.0);
    Does { head: 0.4, ..Does::at(m.you, face) }.gaze(j(13.0 * k, 7.0 * rub, 3.0 * rub)).torso(j(4.0 * k, 0.0, 0.0)).shrug(15.0 * k).hips(0.0, -0.014 * k, 0.0).tail(wag(t, 0.4 * k))
}
fn shakes(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.15, 1.25, 0.2);
    let w = |late: f32| ((t - late) * 3.6 * TAU).sin() * window(t - late, 0.15, 1.2, 0.2);
    let after = window(t, 1.3, 2.1, 0.2);
    let face = Face { wide: 0.3 * after, ..Face::default() }.blink(window(t, 0.05, 1.25, 0.12)).smile(0.8 * after).ears(0.5 * k, 0.0, 0.6 * after);
    Does::at(m.you, face).gaze(j(5.0 * k, 19.0 * w(0.0), 9.0 * w(0.0))).torso(j(2.0 * k, 9.0 * w(0.08), 0.0)).shrug(5.0 * k).hips(0.0, -0.012 * k, 0.0).tail(Tail { sway: 22.0 * w(0.2), ..Tail::default() })
}
fn snow_off(m: &Moment, w: f32, f: &mut Frame) {
    flakes(m, w, f, m.t - 0.35, Anchor::On(Part::Head, vec3(0.0, 0.14, 0.02)), vec3(0.0, 0.35, 0.10), 30);
    flakes(m, w, f, m.t - 0.5, Anchor::On(Part::UpperChest, vec3(0.0, 0.10, 0.05)), vec3(0.0, 0.2, 0.12), 20);
}
fn warms(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.65, 0.45);
    let rub = (t * 3.0 * TAU).sin() * (window(t, 0.45, 1.15, 0.15) + window(t, 1.85, 2.4, 0.15));
    let blow = window(t, 1.2, 1.8, 0.14);
    let g = |s: f32| {
        let k = usize::from(s > 0.0);
        hand(m.ctx, k, Space::Chest, vec3(s * 0.026, 0.12 + 0.02 * blow, 0.25 + s * 0.026 * rub), vec3(-s * 0.08, 0.72, 0.65), vec3(-s, 0.0, 0.0), vec3(s * 0.8, -0.8, 0.0))
    };
    let face = Face { pucker: 0.75 * blow, jaw: 0.10 * blow, squint: 0.25 * up, ..Face::default() }.blink(0.5 * blow).smile(0.65).ears(0.0, 0.45 * up, 0.0);
    Does { head: 0.55, ..Does::at(m.you.lerp(mid(m), 0.8 * window(t, 0.3, 1.9, 0.2)), face) }.arm(0, up, fingers(0.10), Space::Chest, g(-1.0)).arm(1, up, fingers(0.10), Space::Chest, g(1.0)).shrug(9.0 * up).torso(j(5.0 * up, 0.0, 0.0)).hips(0.0, -0.012 * up, 0.0)
}
fn steam(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(
        Fx::Emit(Emitter {
            now: m.t - 1.2,
            at: Anchor::At(mid(m) + vec3(0.0, 0.10, 0.02)),
            born: Born::Sphere(0.02),
            secs: 0.5,
            count: 9,
            life: [0.6, 1.0],
            vel: vec3(0.0, 0.20, 0.10),
            random: 0.05,
            size: [0.03, 0.075, 0.06],
            color: [vec4(0.80, 0.86, 0.96, 0.0), vec4(0.78, 0.85, 0.95, 0.26), vec4(0.70, 0.80, 0.92, 0.0)],
            add: 0.1,
            dot: Dot::Smoke,
            seed: 107,
            ..Emitter::default()
        })
        .faded(w),
    );
}
fn tightens(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.15, 0.45);
    let pull = track(t, &[(0.6, 0.0, Ease::Hold), (0.85, 1.0, Ease::InOut), (1.1, 0.5, Ease::InOut), (1.35, 1.0, Ease::InOut), (1.8, 0.8, Ease::InOut)]);
    let g = |s: f32| {
        let k = usize::from(s > 0.0);
        hand(m.ctx, k, Space::Chest, vec3(s * (0.075 + 0.03 * pull), 0.085 - 0.035 * pull, 0.21), vec3(-s * 0.9, 0.30, 0.1), vec3(-s * 0.1, 0.0, -1.0), vec3(s * 0.75, -0.75, 0.0))
    };
    let k = smooth((t - 1.1) / 0.25);
    let face = Face { squint: 0.2 * up, ..Face::default() }.smile(0.45 + 0.35 * k).brows(0.4 * k).ears(0.0, 0.0, 0.5 * k).blink(blink_at(t, 1.15));
    Does { head: 0.65, ..Does::at(m.you, face) }.arm(0, up, Fingers { thumb: 0.5, ..fingers(0.7) }, Space::Chest, g(-1.0)).arm(1, up, Fingers { thumb: 0.5, ..fingers(0.7) }, Space::Chest, g(1.0)).gaze(j(-6.0 * up, 0.0, 3.0 * pull)).torso(j(-3.0 * up, 0.0, 0.0)).shrug(-3.0 * pull)
}
