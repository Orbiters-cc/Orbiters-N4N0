//! How it comes: a hat falls, a silk whirls out of it and lies over somebody who was not there, and is whirled away again.
use super::*;
use crate::acts::sculpt::{Clay, Point, either};
use crate::thing::{Material, Mesh};
use std::f32::consts::TAU;

pub const SILK: f32 = 5.8;

/// How it goes on standing: the idle as it will be, still, up to its first picture.
fn ends(ctx: &Ctx, t: f32) -> (Pose, Scene) {
    let t = t.max(-0.4);
    (pose(ctx, t), scene(ctx, &mark(), t))
}
fn floor(x: f32, z: f32) -> Vec3 {
    vec3(x, make::MOUTH + 0.006, z)
}
/// The wand up out of the hat at `c`, and into the right hand.
fn wand_comes(ctx: &Ctx, root: &Root, t: f32, c: f32, rest: Right, hat: &Place, s: &mut Scene) {
    (s.right, s.loose, s.glow) = wand_back(ctx, root, hat, t, c, rest);
}

/// When the hat lands, the silk shoots up, lies over what is not there yet, is drawn away, and the hat is kicked up and caught.
const LANDS: f32 = 0.42;
const BURSTS: f32 = 1.10;
const LIES: f32 = 1.98;
const GOES: f32 = 2.62;
const GONE: f32 = 3.08;
const KICK: f32 = 3.62;
const CAUGHT: f32 = 4.16;

const ROWS: usize = 44;
const ROUND: usize = 72;

/// The silk at a moment. `tip`: where the tip of an ear is under it, from the ground below the body.
fn silk_at(ctx: &Ctx, t: f32, from: Vec3, root: &Root, tip: Vec3) -> Option<Arc<Mesh>> {
    if !(BURSTS..GONE + 0.02).contains(&t) {
        return None;
    }
    let b = ctx.body;
    let top = b.height + 0.025;
    // Ears that stand up hold it like two poles, a little higher than they are.
    let eared = tip.y > b.height - 0.10;
    let ear = tip.x.abs().clamp(0.05, 0.20);
    let peak = tip.y.max(b.height) + 0.060;
    let top = if eared { top - 0.035 } else { top };
    // From the crown of the head to the ground, as a cloth hangs over somebody who holds both arms out: how far to the sides, to
    // the front, and how high.
    let sh = b.shoulder_half;
    let hangs = [
        (0.0, 0.0, top),
        (0.050, 0.045, top - 0.004),
        (0.095, 0.085, top - 0.018),
        (0.130, 0.120, top - 0.050),
        (0.155, 0.145, top - 0.115),
        (0.165, 0.155, top - 0.200),
        (0.185, 0.150, b.shoulders + 0.110),
        (sh + 0.055, 0.135, b.shoulders + 0.055),
        (sh + 0.145, 0.135, b.shoulders + 0.030),
        (sh + 0.215, 0.140, b.shoulders - 0.010),
        (sh + 0.245, 0.150, b.shoulders - 0.100),
        (sh + 0.240, 0.175, b.shoulders - 0.330),
        (sh + 0.235, 0.215, 0.90),
        (sh + 0.240, 0.250, 0.58),
        (sh + 0.255, 0.285, 0.28),
        (sh + 0.285, 0.320, 0.012),
    ];
    let hang = |v: f32| {
        let x = v * (hangs.len() - 1) as f32;
        let i = (x as usize).min(hangs.len() - 2);
        let k = x - i as f32;
        let (a, b) = (hangs[i], hangs[i + 1]);
        (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
    };
    let nods = curve(t, &[(LIES + 0.18, 0.0), (LIES + 0.34, 20.0), (LIES + 0.44, 20.0), (LIES + 0.62, -4.0)]);
    let settle = wobble(t - LIES, 2.6, 0.22);
    let mut c = Clay::default();
    c.of(Material { rough: 0.36, color: Vec4::ONE, ..Material::default() });
    let mouth = from + Vec3::Y * make::MOUTH;
    c.skin(ROWS, ROUND, true, |i, j| {
        let v = match ROWS - 1 - i { 0 => 1.0, 1 => 0.984, _ => i as f32 / (ROWS - 3) as f32 * 0.983 };
        let a = j as f32 / ROUND as f32 * TAU;
        let (sin, cos) = a.sin_cos();
        // 1. A whirl out of the hat, narrow below and wide above, its edges flying.
        let whirl = |rise: f32| {
            let y1 = 1.78 * rise * (1.0 - v);
            let twist = a * 3.0 + v * 8.0 - t * 17.0;
            let wide = 0.045 + (0.13 + 0.27 * rise) * (1.0 - v).powf(1.5) * rise;
            let r1 = wide * (v * 7.0).min(1.0) * (1.0 + 0.34 * twist.sin() + 0.12 * (twist * 2.3).sin());
            let snake = vec3((y1 * 3.0 - t * 11.0).sin(), 0.0, (y1 * 2.7 - t * 9.0).cos()) * 0.06 * smooth(y1 * 1.5);
            mouth + snake + vec3(r1 * cos, y1 + 0.13 * (a * 3.0 - t * 17.0).sin() * (1.0 - v).powi(3) * rise * (v * 7.0).min(1.0), r1 * sin * 0.9)
        };
        let one = whirl(Ease::Out.over(t, BURSTS, BURSTS + 0.40));
        // 2. It opens over the place, as wide as a tent.
        let open = root.pos + Vec3::Y * (top + 0.10);
        let r2 = 0.50 * (v * 1.35).min(1.0).powf(0.8) + 0.07 * (v - 0.7).max(0.0);
        let wave = (a * 4.0 + t * 12.0 - v * 5.0).sin() * 0.055 * v + (a * 7.0 - t * 9.0).sin() * 0.030 * v;
        let two = open + vec3(r2 * cos, -0.42 * v.powf(1.7) + wave, r2 * sin);
        // 3. It lies over somebody.
        let (x3, z3, y) = hang(v);
        let low = smooth(((b.shoulders + 0.04 - y) / 0.45).clamp(0.0, 1.0));
        let fold = (a * 8.0 + 0.6).sin() + 0.7 * (a * 13.0 + 2.1).sin() + 0.4 * (a * 19.0 + 4.0).sin();
        let blows = 0.018 * (a * 3.0 + t * 7.0 - v * 6.0).sin() * low;
        // Deeper toward the ground, and with sharp valleys.
        let deep = (0.05 + 0.10 * smooth((b.shoulders - y) / b.shoulders)) * low;
        let puff = 1.0 + deep * (1.0 - (1.6 - fold).max(0.0).powf(1.3) * 0.62) + 0.010 * fold * (1.0 - low) * smooth(v * 6.0) + 0.05 * settle * low;
        let head = smooth(((y - b.shoulders - 0.03) / 0.10).clamp(0.0, 1.0));
        let q = Quat::from_rotation_y(root.yaw.to_radians() + (nods * head).to_radians());
        let muzzle = 0.055 * head * (sin.max(0.0)).powi(6) * (-((y - (b.eyes - 0.07)) / 0.075).powi(2)).exp();
        // The ears hold it up like two poles.
        let (px, pz) = (x3 * cos * puff, z3 * sin * puff + muzzle + blows);
        let poles = [ear, -ear].map(|e| (-(((px - e) / 0.068).powi(2) + (pz / 0.095).powi(2))).exp()).iter().sum::<f32>();
        // Between the hands and the head it sags, and from the hands it falls.
        let three = root.pos + vec3(0.0, y + 0.03 * settle * (1.0 - v) + if eared { (peak - y).max(0.0) * poles.min(1.0) * head } else { 0.0 }, 0.0) + q * vec3(px, 0.0, pz);

        // From one to the next, the middle first, the hem last.
        let to_two = Ease::InOut.over(t, BURSTS + 0.26 + 0.10 * v, BURSTS + 0.58 + 0.10 * v);
        let to_three = Ease::InOut.over(t, BURSTS + 0.50 + 0.10 * v, LIES - 0.10 + 0.10 * v);
        let mut at = one.lerp(two, to_two).lerp(three, to_three);
        // 4. Whirled off by its hem and back into the hat.
        let off = Ease::InOut.over(t, GOES + 0.14 * (1.0 - v), GOES + 0.16 + 0.14 * (1.0 - v));
        if off > 0.0 {
            at = at.lerp(whirl(1.0 - 0.98 * Ease::In.over(t, GOES + 0.12, GONE)), off);
        }
        let shade = 0.80 + 0.10 * (fold * low).clamp(-1.6, 1.6);
        let color = if i >= ROWS - 2 { vec3(1.0, 0.62, 0.20) } else { vec3(0.012, 0.150, 0.105) * shade };
        Point::new(at, color)
    });
    Some(c.done())
}

pub fn silk(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let end = mark();
    let feet = stance(ctx);
    let b = ctx.body;
    let (rest, mut s) = ends(ctx, t - SILK);
    f.root = end;

    // ---- The hat: falls, stands, hiccups; then up from a foot into the arm ----
    let lies = floor(-0.165, 0.36);
    let fall = Ease::In.over(t, 0.02, LANDS);
    let mut at = lies + Vec3::Y * 2.25 * (1.0 - fall);
    let bounce = |from: f32, high: f32, long: f32| {
        let k = (t - from) / long;
        if (0.0..1.0).contains(&k) { 4.0 * high * k * (1.0 - k) } else { 0.0 }
    };
    at.y += bounce(LANDS, 0.13, 0.26) + bounce(LANDS + 0.26, 0.030, 0.13) + bounce(0.93, 0.035, 0.14);
    let hit = |x: f32| wobble(t - x, 4.0, 0.30);
    let gather = window(t, BURSTS - 0.20, BURSTS + 0.03, 0.08);
    let mut tall = 1.0 - 0.22 * hit(LANDS) - 0.08 * hit(LANDS + 0.26) - 0.10 * hit(1.07) - 0.26 * gather + 0.24 * window(t, BURSTS, BURSTS + 0.34, 0.12);
    // Full of silk again: it swallows.
    tall += 0.20 * window(t, GOES + 0.1, GONE, 0.12) - 0.20 * wobble(t - GONE, 3.4, 0.28);
    let shakes = window(t, 0.90, BURSTS, 0.08) + window(t, GOES, GONE, 0.10);
    let tip = 26.0 * (1.0 - fall) + 7.0 * wobble(t - LANDS, 2.1, 0.20) + 3.0 * (t * 46.0).sin() * shakes;
    let stands = place(at - Vec3::Y * make::MOUTH * (1.0 - tall.min(1.0)), -24.0 + 260.0 * (1.0 - fall), 4.0 * wobble(t - LANDS, 1.7, 0.2), tip);
    let mut waits = stands.turn;
    let hat = if t < KICK {
        stands
    } else {
        // Over backwards once in the air, and the arm goes down with it.
        let k = span(t, KICK, CAUGHT);
        let mut h = stands.to(s.hat, k);
        h.at += Vec3::Y * (4.0 * 0.44 * k * (1.0 - k) - 0.080 * wobble(t - CAUGHT, 2.0, 0.34));
        h.at += vec3(-0.12, 0.0, 0.03) * 4.0 * k * (1.0 - k);
        waits = h.turn;
        h.turn = Quat::from_axis_angle(vec3(0.94, 0.0, 0.34).normalize(), -TAU * smooth(k)) * h.turn;
        tall -= 0.14 * wobble(t - CAUGHT, 3.0, 0.32);
        h
    };
    s.hat = hat;
    s.tall = tall;

    // ---- The body: there under the silk, then all of it at once ----
    let body = |t: f32| {
        let tada = Ease::Out.over(t, GOES + 0.16, GOES + 0.52) * (1.0 - Ease::InOut.over(t, KICK - 0.28, KICK + 0.10));
        let over = window(t, GOES + 0.30, GOES + 0.62, 0.14);
        let mut hidden = stand::relaxed();
        hidden.arm_l = Arm { side: 74.0, twist: 40.0, elbow: 30.0, ..Arm::default() };
        hidden.arm_r = hidden.arm_l;
        hidden.tail = Tail { lift: -20.0, ..Tail::tucked(0.8) };
        let mut wide = stand::relaxed() + stand::shift(-0.35);
        wide = wide.torso(j(-13.0, 6.0, 4.0)).gaze(j(1.0, -4.0, -4.0));
        wide.arm_l = Arm { shrug: 3.0, fwd: 16.0, side: 62.0, twist: -62.0, elbow: 66.0, forearm: 0.0, fingers: OFFERS, ..Arm::default() };
        wide.arm_r = Arm { shrug: 6.0, fwd: 18.0, side: 80.0, twist: -70.0, elbow: 62.0, forearm: 0.0, fingers: OFFERS, ..Arm::default() };
        wide.tail = Tail { lift: 40.0, side: 26.0, curl: 24.0, sway: 10.0, ..Tail::default() };
        wide.hips.y += 0.008 * over;
        let mut p = hidden.mix(wide, tada).mix(rest, Ease::InOut.over(t, KICK - 0.25, CAUGHT + 0.20));
        // Down for the kick, up with the hat, and down under it when it comes.
        let (sink, kick, lands) = (window(t, KICK - 0.34, KICK - 0.02, 0.14), window(t, KICK - 0.06, KICK + 0.34, 0.13), window(t, CAUGHT - 0.02, CAUGHT + 0.42, 0.13));
        p = p + stand::shift(0.95 * window(t, KICK - 0.40, KICK + 0.42, 0.22));
        p = p.torso(j(9.0, -4.0, -5.0) * sink + j(-8.0, 5.0, 4.0) * kick + j(7.0, -6.0, -3.0) * lands);
        p = p.gaze(j(12.0, 0.0, 6.0) * sink + j(-10.0, 0.0, 0.0) * kick + j(5.0, 0.0, 0.0) * lands);
        p.hips.y -= 0.045 * sink + 0.040 * lands;
        p
    };
    f.pose = overlap(t, Lag::default(), body);
    f.feet = feet;
    // The toe goes under the crown and up.
    let (back, up) = (window(t, KICK - 0.36, KICK - 0.06, 0.13), window(t, KICK - 0.09, KICK + 0.36, 0.11));
    let under = lies - feet[0].pos;
    f.feet[0].pos += vec3(-0.02, 0.055, -0.10) * back + vec3(under.x * 0.70, 0.17, under.z * 0.62) * up;
    f.feet[0].roll += 24.0 * back - 16.0 * up;

    // ---- What is seen of it ----
    let shows = Ease::InOut.over(t, GOES + 0.06, GOES + 0.34);
    f.skin.opacity = f32::from(u8::from(t > GOES + 0.04));
    f.skin.dissolve = 1.0 - shows;
    f.skin.dissolve_way = -1.0;
    f.skin.edge = vec3(2.2, 1.3, 0.45);

    // ---- Hands, wand, silk ----
    let left = Ease::InOut.over(t, KICK + 0.10, CAUGHT - 0.05);
    let right = Ease::InOut.over(t, KICK + 0.25, CAUGHT + 0.25);
    let before = s.right;
    wand_comes(ctx, &end, t, CAUGHT + 0.06, before, &hat, &mut s);
    set(&mut f, ctx, &s, left, right, span(t, 0.0, 0.08));
    // The hand waits for the hat as that will lie in it, it does not turn over with it.
    f.hands[0] = at_brim(ctx, &end, &Place { at: hat.at, turn: waits }).held(left);
    // It is made anew for every picture.
    let tip = if (BURSTS..GONE).contains(&t) { end.rot().inverse() * (ctx.place(&f, Part::EarTipR) - end.pos) } else { Vec3::ZERO };
    let cloth = silk_at(ctx, t, lies, &end, tip).unwrap_or_else(|| make::made().hat.clone());
    let mut p = MeshProp::new(&cloth, Vec3::ZERO, Quat::IDENTITY).keyed(7);
    p.opacity = f32::from(u8::from((BURSTS..GONE).contains(&t)));
    if p.opacity > 0.0 {
        f.meshes.push(p);
    }

    let mouth = hat.point(Vec3::Y * make::MOUTH);
    f.fx.push(Fx::dust(vec3(lies.x, 0.0, lies.z), t - LANDS, 0.55, 601));
    burst(&mut f, mouth, Vec3::Y * 1.5, t - BURSTS, 1.6, 811);
    burst(&mut f, mouth, Vec3::Y, t - GONE, 1.5, 821);
    burst(&mut f, mouth, hat.turn * Vec3::Y, t - CAUGHT, 0.45, 831);
    // Glitter all round it as the silk goes.
    if (0.0..1.8).contains(&(t - GOES - 0.12)) {
        for n in 0..70u32 {
            let e = |k: u32| either(n, k, 97);
            let h = 0.05 + 1.85 * (n as f32 / 69.0);
            let age = t - GOES - 0.14 - 0.20 * h / 1.9;
            let k = age / (0.75 + 0.35 * e(1));
            if (0.0..1.0).contains(&k) {
                let a = e(2) * 3.14;
                let r = 0.30 + 0.24 * Ease::Out.at(k) * (1.0 + 0.5 * e(3));
                let at = end.pos + vec3(r * a.sin(), h - 0.16 * age * age, r * 0.8 * a.cos());
                f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: (0.030 + 0.016 * e(4)) * (1.0 - 0.6 * k), angle: 180.0 * e(5) + 120.0 * age, color: vec4(2.7, 1.9, 0.65, 0.95 * smooth(k * 9.0) * (1.0 - k)), dot: if n % 3 == 0 { Dot::Star } else { Dot::Spark }, ..Sprite::default() }));
            }
        }
    }

    // ---- Its face ----
    let glad = Ease::Out.over(t, GOES + 0.2, GOES + 0.5) * (1.0 - 0.6 * Ease::InOut.over(t, SILK - 1.0, SILK));
    f.face = Face::default().smile(0.52 + 0.33 * glad).grin(0.55 * glad).brows(0.35 * glad);
    f.face.jaw = 0.20 * window(t, GOES + 0.25, KICK - 0.1, 0.2);
    f.face.blink_r = 0.92 * window(t, SILK - 0.75, SILK - 0.42, 0.10);
    f.face.squint = 0.3 * window(t, SILK - 0.85, SILK - 0.35, 0.10);
    let look = ctx.you().lerp(hat.at, window(t, KICK - 0.42, CAUGHT + 0.30, 0.16)).lerp(mouth + Vec3::Y * 0.7, window(t, CAUGHT + 0.12, CAUGHT + 0.62, 0.15));
    f.light.lamp = mouth + Vec3::Y * 0.3;
    f.light.lamp_color = vec3(0.45, 0.32, 0.12) * (window(t, BURSTS, BURSTS + 0.6, 0.15) + window(t, GONE - 0.15, GONE + 0.5, 0.15)) + vec3(0.20, 0.15, 0.05) * s.glow;
    let _ = b;
    toward_pointer(ctx, &mut f, look, 0.58 * Ease::InOut.over(t, GOES + 0.3, GOES + 0.7));
    f
}
