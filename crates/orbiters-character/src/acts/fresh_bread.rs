//! Home from the bakery: the loaf has lost its end on the way. A bottle, a cork, a glass; to you; ah. Hic. Pardon.
use super::common::*;
use super::kit::*;
use super::recycled;

mod bakery;
use bakery::*;

const INTRO: f32 = 10.6;
const IDLE: f32 = 18.0;
pub(super) const ACT: Act = Act { id: "fresh-bread", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: TOAST + 0.45, x: 0.0, low: 0.90, high: 2.12 }, intro, idle };
const WAY: Way = Way {
    gait: Gait { step: 0.57, bounce: 0.014, lift: 0.07, ..Gait::WALK },
    start: -0.48,
    steps: 4,
    left: true,
    from: vec3(1.25, 0.0, -1.55),
    via: vec3(0.10, 0.0, -1.05),
    to: Root { pos: vec3(0.01, 0.0, 0.0), yaw: 6.0, pitch: 0.0, lean: 0.0, stretch: 0.0, size: 0.0 },
    stride: 0.62,
    turns: 0.55,
};
/// The nose finds it; the bottle out of the bag, looked at; the cork; poured; the bottle back; the glass; to you; the sip; and that.
const SNIFF: f32 = 1.85;
const GRAB: f32 = 3.20;
const SHOW: f32 = 3.80;
const POP: f32 = 4.25;
const POUR: f32 = 4.90;
const STOP: f32 = 5.65;
const BACK: f32 = 6.45;
const TAKE: f32 = 6.98;
const TOAST: f32 = 7.44;
const SIP: f32 = 8.30;
const HIC: f32 = 9.60;

fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&WAY.to, 1.0, 9.0);
    [l, r.moved(0.05, 0.0, 5.0)]
}
/// In the crook of its left arm; lifted to the nose; and the loaf's end at its teeth.
fn hugged(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(-0.130, -0.150, 0.275)), 14.0, -3.0, -5.0)
}
fn smelt(ctx: &Ctx) -> Place {
    let p = hugged(ctx);
    Place { at: p.at + vec3(0.030, 0.045 + 0.4 * (mouth(ctx).y - ctx.fit(Space::Chest, vec3(0.0, 0.155, 0.0)).y), 0.0), ..place(Vec3::ZERO, 14.0, -10.0, 0.0) }
}
fn at_teeth(ctx: &Ctx, on: f32) -> Place {
    let p = place(Vec3::ZERO, 10.0, -9.0, 9.0);
    let l = front_loaf();
    let end = l.at + l.turn * vec3(0.016, BITTEN - 0.012 * on, 0.0);
    p.moved_to(mouth(ctx) + vec3(-0.012, -0.030, 0.012) - p.turn * end)
}
fn arm(ctx: &Ctx, p: Place) -> Hand {
    // Its forearm round the bag's outer side, the open hand flat on the lower corner in front: it is carried against the body.
    p.grip(ctx, 0, Space::Chest, vec3(-0.128, -0.120, 0.020), vec3(0.10, -0.12, 1.0), vec3(0.90, 0.42, -0.04), vec3(-0.90, -0.9, -0.2))
}
/// The glass: in the fingers that hold the bag, then in the right hand, at its lips, and toward you.
fn waits(p: Place) -> Place {
    place(p.point(vec3(-0.066, -0.200, 0.108)), 0.0, 0.0, 0.0)
}
fn held_glass(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.185, -0.125, 0.300)), 0.0, 4.0, 3.0)
}
fn at_lips(ctx: &Ctx, tip: f32) -> Place {
    let p = place(Vec3::ZERO, 0.0, -tip, 0.0);
    p.moved_to(mouth(ctx) + vec3(0.0, -0.006, 0.004) - p.turn * vec3(0.0, RIM, -0.030))
}
fn to_you(ctx: &Ctx) -> Place {
    place(ctx.fit(Space::Chest, vec3(0.175, 0.020, 0.430)), 0.0, 8.0, -5.0)
}
fn on_glass(ctx: &Ctx, p: Place) -> Hand {
    p.grip(ctx, 1, Space::Chest, vec3(0.034, 0.060, -0.018), vec3(-0.62, 0.18, 0.76), vec3(-0.74, 0.05, -0.66), vec3(0.85, -1.0, 0.0))
}
const STEM: Fingers = Fingers { thumb: 0.36, index: 0.55, middle: 0.60, ring: 0.70, little: 0.55, spread: 0.05 };

/// The bottle: up out of the bag, its label to you, and over the glass.
fn stands(p: Place) -> Place {
    let b = bottle_in();
    Place { at: p.point(b.at), turn: p.turn * b.turn }
}
fn up_out(p: Place) -> Place {
    let b = stands(p);
    let (at, turn) = (b.at + vec3(0.085, 0.165, 0.045), Quat::from_rotation_z(-0.30) * b.turn);
    Place { at, turn }
}
fn shown(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.165, -0.215, 0.350)), 4.0, 3.0, 7.0)
}
fn pours(p: Place, tilt: f32) -> Place {
    let b = place(Vec3::ZERO, 0.0, 0.0, -tilt);
    b.moved_to(waits(p).point(vec3(0.010, RIM + 0.024, 0.0)) - b.turn * vec3(0.0, BOTTLE, 0.0))
}
fn on_bottle(ctx: &Ctx, p: Place) -> Hand {
    p.grip(ctx, 1, Space::Chest, vec3(0.044, 0.222, -0.004), vec3(-0.18, 0.10, 0.97), vec3(-0.97, 0.0, -0.18), vec3(0.85, -0.9, 0.0))
}
const ROUND_NECK: Fingers = Fingers { thumb: 0.45, index: 0.62, middle: 0.66, ring: 0.70, little: 0.74, spread: 0.0 };

fn carries() -> Pose {
    let mut p = stand::relaxed() + stand::shift(-0.4);
    p = p.torso(j(-2.0, 0.0, 2.0)).gaze(j(1.0, 0.0, 0.0));
    p.arm_l = Arm { shrug: 5.0, reach: 5.0, fingers: Fingers { spread: 0.10, ..fingers(0.30) }, ..Arm::default() };
    p.tail = Tail::low_s(0.9);
    p
}
/// Chewing: the jaw's round, 0 to 1.
fn chew(t: f32) -> f32 {
    0.5 - 0.5 * (t * std::f32::consts::TAU * 2.0).cos()
}
/// Nose first over the bag, and in it all goes: two breaths from `a` on.
fn sniffs(p: Pose, t: f32, a: f32, nose: f32) -> Pose {
    let snff = window(t, a + 0.25, a + 0.55, 0.13) + window(t, a + 0.62, a + 1.05, 0.18);
    p.torso(j(5.0, -4.0, -3.0) * nose + j(-3.5, 0.0, 0.0) * snff).gaze(j(9.0, -9.0, -4.0) * nose + j(-5.0, 0.0, 0.0) * snff)
}
/// Head back with the glass, and everything warm after it.
fn drinks(p: Pose, k: f32, after: f32) -> Pose {
    p.gaze(j(-7.0, 0.0, 0.0) * k + j(-5.0, 0.0, 8.0) * after).torso(j(-4.0, 0.0, 0.0) * k + j(-2.0, 0.0, 0.0) * after)
}
/// Oh. Was that it? Head down between its shoulders, a look to one side and a crooked smile.
fn pardon(p: Pose, k: f32) -> Pose {
    let mut p = p.torso(j(3.0, 0.0, 0.0) * k).gaze(j(5.0, 6.0, 7.0) * k);
    p.arm_l.shrug += 6.0 * k;
    p.arm_r.shrug += 9.0 * k;
    p.tail = p.tail.mix(Tail::tucked(0.9), 0.85 * k);
    p
}
fn pardon_face(k: f32) -> Face {
    Face { sad: 0.35 * k, smile_l: 0.55 * k, smile_r: 0.15 * k, squint: 0.15 * k, ..Face::default() }.brows(0.45 * k).ears(0.25 * k, 0.45 * k, 0.0)
}

fn cork(f: &mut Frame, t: f32, from: Vec3) {
    let x = t - POP;
    if (0.0..0.8).contains(&x) {
        let at = from + vec3(0.30, 1.35, 0.35) * x + vec3(0.0, -2.4, 0.0) * x * x;
        f.props.push(part(Solid::Cylinder, at, vec3(0.020, 0.036, 0.020), vec3(0.55, 0.36, 0.19)).metal(0.0, 0.9).turned(0.0, 760.0 * x, 420.0 * x).clear(1.0 - smooth((x - 0.62) / 0.15)).worn(Part::UpperChest));
    }
    f.fx.push(sparks(t, POP, Anchor::On(Part::UpperChest, from), Dot::Spark, 7, vec3(1.0, 0.85, 0.6), 0.35));
}
/// Out of the bottle's mouth, thin and dark, into what is there already.
fn stream(f: &mut Frame, from: Vec3, to: Vec3, k: f32, end: f32) {
    if k <= 0.0 || end >= 1.0 {
        return;
    }
    let n = 9;
    let at = |x: f32| from.lerp(to, x) + vec3(-0.010, 0.0, 0.0) * (x * (1.0 - x)) * 4.0;
    for i in 0..n {
        let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        if a > k || b < end {
            continue;
        }
        let (p, q) = (at(a), at(b));
        let way = q - p;
        let lean = way.x.atan2(-way.y).to_degrees();
        f.props.push(part(Solid::Cylinder, (p + q) * 0.5, vec3(0.0085 - 0.003 * a, way.length() * 1.5, 0.0085 - 0.003 * a), vec3(0.13, 0.002, 0.010)).metal(0.9, 0.08).turned(0.0, 0.0, lean).worn(Part::UpperChest));
    }
}
/// Rocks what is in the glass.
fn sloshes(t: f32, at: f32, k: f32) -> Vec3 {
    let x = wobble(t - at, 2.6, 0.55) * k;
    vec3(0.30 * x, 0.0, 0.16 * x)
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = WAY.walked(ctx, t, stance(ctx));
    (f.root, f.feet) = (w.root, w.feet);
    hopped(&mut f, t, HIC, 1.0);
    let nose = |t: f32| window(t, SNIFF, SNIFF + 1.15, 0.40);
    let sip = |t: f32| Ease::InOut.over(t, SIP - 0.45, SIP) * (1.0 - Ease::InOut.over(t, SIP + 0.55, SIP + 1.0));
    let after = |t: f32| window(t, SIP + 0.55, HIC - 0.02, 0.25);
    let sorry = |t: f32| Ease::InOut.over(t, HIC + 0.35, HIC + 0.75);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = carries().mix(stand::relaxed(), 0.3 * (1.0 - smooth((t - 1.4) / 0.4)));
        p.arm_l = carries().arm_l;
        p += WAY.walked(ctx, t, stance(ctx)).pose;
        p = sniffs(p, t, SNIFF, nose(t));
        // The bottle comes up, and with the cork the shoulders jump.
        let works = window(t, GRAB - 0.3, STOP + 0.3, 0.35);
        p = p.torso(j(3.0, 3.0, 0.0) * works).gaze(j(6.0, 0.0, 0.0) * works);
        p.arm_r.shrug += 8.0 * works;
        let pop = hit(t, POP, 0.07, 0.35);
        p = p.torso(j(-4.0, 0.0, 0.0) * pop).gaze(j(-8.0, 0.0, 4.0) * pop);
        let pours = window(t, POUR - 0.2, STOP + 0.1, 0.25);
        p = p.torso(j(3.0, 0.0, 4.0) * pours).gaze(j(6.0, 0.0, -5.0) * pours);
        let toast = window(t, TOAST - 0.25, SIP - 0.45, 0.25);
        p = p.torso(j(3.0, -5.0, 0.0) * toast).gaze(j(-4.0, 3.0, 8.0) * toast);
        p = drinks(p, sip(t), after(t));
        p = pardon(p, sorry(t));
        hic(p, t, HIC, 1.15)
    });
    let b = hugged(ctx).to(smelt(ctx), nose(t));
    f.hands[0] = arm(ctx, b);
    let bottle = places(
        t,
        &[
            (GRAB, stands(b), Ease::Hold),
            (GRAB + 0.32, up_out(b), Ease::InOut),
            (SHOW, shown(ctx), Ease::InOut),
            (POP + 0.12, shown(ctx), Ease::Hold),
            (POUR - 0.10, pours(b, 78.0), Ease::InOut),
            (POUR + 0.10, pours(b, 106.0), Ease::InOut),
            (STOP - 0.10, pours(b, 111.0), Ease::Linear),
            (STOP + 0.12, pours(b, 70.0), Ease::InOut),
            (BACK - 0.35, up_out(b), Ease::InOut),
            (BACK, stands(b), Ease::InOut),
        ],
    );
    bag(&mut f, b, false);
    bottle_at(&mut f, bottle);
    let full = Ease::InOut.over(t, POUR + 0.10, STOP) * (1.0 - 0.35 * smooth((t - SIP) / 0.6));
    let g = if t < TAKE {
        waits(b)
    } else {
        places(
            t,
            &[
                (TAKE, waits(b), Ease::Hold),
                (TOAST, to_you(ctx), Ease::InOut),
                (SIP - 0.50, to_you(ctx), Ease::Hold),
                (SIP - 0.02, at_lips(ctx, 30.0), Ease::InOut),
                (SIP + 0.42, at_lips(ctx, 56.0), Ease::InOut),
                (SIP + 0.62, at_lips(ctx, 34.0), Ease::InOut),
                (SIP + 1.10, held_glass(ctx), Ease::InOut),
            ],
        )
    };
    let jumps = hit(t, HIC, 0.09, 0.35);
    let g = g.moved_to(g.at + vec3(0.01, 0.045, 0.02) * jumps);
    glass(&mut f, g, full, sloshes(t, TOAST, 0.7) + sloshes(t, HIC, 1.6), 1.0);
    // The right hand: at the bottle, on its way over, and at the glass.
    let (one, two) = (on_bottle(ctx, bottle), on_glass(ctx, g));
    let over = Ease::InOut.over(t, BACK + 0.08, TAKE);
    f.hands[1] = if t < BACK + 0.08 { one } else { over_to(one, Hand { pos: two.pos + vec3(0.03, 0.0, 0.05) * (over * (1.0 - over) * 4.0), ..two }, over) };
    f.hands[1] = f.hands[1].held(Ease::InOut.over(t, GRAB - 0.55, GRAB - 0.05));
    f.hand_space = [Space::Chest; 2];
    let shut = |a: f32, b: f32| smooth((t - a) / 0.16) * (1.0 - smooth((t - b) / 0.16));
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(Fingers { spread: 0.2, ..fingers(0.10) }, window(t, GRAB - 0.45, TAKE, 0.25)).mix(ROUND_NECK, shut(GRAB - 0.10, BACK + 0.02)).mix(STEM, smooth((t - TAKE + 0.12) / 0.16));
    f.pose.arm_r.fingers.thumb = f.pose.arm_r.fingers.thumb * (1.0 - hit(t, POP - 0.05, 0.08, 0.3));
    let neck = shown(ctx).point(Vec3::Y * (BOTTLE + 0.012));
    if t > POP - 0.6 && t < POP {
        f.props.push(part(Solid::Cylinder, bottle.point(Vec3::Y * (BOTTLE + 0.006)), vec3(0.020, 0.030, 0.020), vec3(0.55, 0.36, 0.19)).metal(0.0, 0.9).turned(4.0, 3.0, 7.0).clear(smooth((t - POP + 0.6) / 0.2)).worn(Part::UpperChest));
    }
    cork(&mut f, t, neck);
    let surface = waits(b).point(Vec3::Y * (0.092 + 0.04 * full));
    stream(&mut f, bottle.point(Vec3::Y * BOTTLE), surface, Ease::In.over(t, POUR + 0.02, POUR + 0.20), Ease::In.over(t, STOP - 0.08, STOP + 0.08));
    let gait = 1.0 - smooth((t - 1.5) / 0.4);
    worn_scarf(&mut f, ctx, (5.0 * (t * 5.5).sin() * gait + 6.0 * wobble(t - HIC, 1.6, 0.4), 10.0 * gait + 12.0 * hit(t, HIC, 0.10, 0.4)));
    // It comes in with its mouth full.
    let chews = 1.0 - smooth((t - 1.45) / 0.2);
    f.fx.push(crumbs(t, 0.55, Anchor::On(Part::Head, lips(ctx)), 6));
    f.fx.push(crumbs(t, 1.10, Anchor::On(Part::Head, lips(ctx)), 5));
    steam(&mut f, t, 0.0, b, 0.4 * smooth(t / 0.6));
    f.fx.push(hic_bubble(ctx, t, HIC));
    let bliss = window(t, SNIFF + 0.2, SNIFF + 1.0, 0.2) + 0.95 * window(t, SIP + 0.05, HIC - 0.05, 0.2);
    let careful = window(t, POUR - 0.3, STOP + 0.1, 0.2);
    let h = hit(t, HIC, 0.05, 0.35);
    let wink = window(t, TOAST + 0.10, TOAST + 0.55, 0.12);
    f.face = Face {
        jaw: 0.16 * chews * chew(t) + 0.45 * h + 0.10 * window(t, SIP - 0.15, SIP + 0.5, 0.15),
        cheek_puff: 0.50 * chews + 0.3 * window(t, SIP + 0.55, SIP + 0.9, 0.1),
        breath: 0.9 * window(t, SNIFF + 0.2, SNIFF + 1.1, 0.3),
        pucker: 0.5 * window(t, SIP - 0.1, SIP + 0.55, 0.12),
        tongue_out: 0.30 * careful,
        wide: 0.45 * hit(t, POP, 0.06, 0.35) + 0.85 * h,
        pupils: -0.3 * h,
        ..Face::default()
    }
    .smile(0.5 * (1.0 - smooth((t - HIC) / 0.1)))
    .grin(0.45 * window(t, POP + 0.05, POP + 0.6, 0.12) + 0.5 * window(t, TOAST - 0.1, SIP - 0.4, 0.15))
    .brows(0.5 * bliss.min(1.0) + 0.7 * h + 0.3 * wink)
    .ears(0.0, 0.2 * bliss.min(1.0), 0.45 * (1.0 - bliss.min(1.0)) * (1.0 - sorry(t)) + 0.35 * h)
    .blink(0.96 * bliss.min(1.0))
    .blink(blink_at(t, 1.2).max(blink_at(t, 3.5)).max(blink_at(t, 6.2)).max(blink_at(t, HIC + 0.45)))
        + pardon_face(sorry(t));
    f.face.blink_l = f.face.blink_l.max(0.95 * wink);
    let y = you(ctx);
    let at = |p: Vec3| f.root.point(p + vec3(0.0, ctx.body.shoulders - ctx.body.shoulders_up, 0.0));
    let look = if t < SNIFF - 0.1 { y } else if t < GRAB - 0.45 { at(b.at + Vec3::Y * 0.25) } else if t < SHOW - 0.05 { at(bottle.at + Vec3::Y * 0.2) } else if t < POP + 0.02 { y } else if t < POP + 0.35 { at(neck + vec3(0.25, 0.6, 0.6)) } else if t < TAKE + 0.05 { at(waits(b).at + Vec3::Y * 0.15) } else if t < HIC + 0.45 { y } else if t < HIC + 0.90 { ctx.tabs() } else { y };
    f.look = Look { at: look, eyes: 1.0, head: 0.35, ..Look::default() };
    appears(&mut f, t);
    f
}
fn crumbs(t: f32, at: f32, from: Anchor, count: u32) -> Fx {
    let c = vec4(0.72, 0.42, 0.16, 1.0);
    Fx::Emit(Emitter { now: t, at: from, born: Born::Sphere(0.015), start: at, secs: 0.05, count, life: [0.55, 0.8], burst: [0.10, 0.28], vel: vec3(0.0, 0.15, 0.10), pull: vec3(0.0, -3.4, 0.0), size: [0.010, 0.009, 0.006], vary: 0.6, color: [c, c, c * vec4(1.0, 1.0, 1.0, 0.0)], add: 0.0, dot: Dot::Soft, floor: true, seed: 3 + count, ..Emitter::default() })
}
fn steam(f: &mut Frame, now: f32, period: f32, p: Place, k: f32) {
    let c = vec4(0.72, 0.78, 0.80, 0.0);
    f.fx.push(Fx::Emit(Emitter { now: now + 2.0, at: Anchor::On(Part::UpperChest, p.point(vec3(-0.06, 0.34, 0.02))), born: Born::Disc(0.05), count: if period > 0.0 { (period * 12.0) as u32 } else { 144 }, secs: if period > 0.0 { 0.0 } else { 13.0 }, period, life: [0.9, 1.6], vel: vec3(0.0, 0.15, 0.01), sway: 0.035, size: [0.04, 0.09, 0.14], follow: 0.8, vary: 0.4, color: [c, c + Vec4::W * 0.045 * k, c], add: 0.35, dot: Dot::Smoke, spin: 25.0, seed: 8, ..Emitter::default() }));
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = WAY.to;
    f.feet = stance(ctx);
    // Its nose in the glass; a sip; the hiccup, and a small one after it; a bite off the loaf in the bag; and to you.
    const SWIRL: f32 = 1.5;
    const SIPS: f32 = 4.2;
    const HICS: [f32; 2] = [6.5, 7.75];
    const CROC: f32 = 11.1;
    const YOURS: f32 = 15.3;
    HICS.iter().zip([1.0, 0.5]).for_each(|(&at, k)| hopped(&mut f, t, at, k));
    let sip = |t: f32| Ease::InOut.over(t, SIPS - 0.55, SIPS) * (1.0 - Ease::InOut.over(t, SIPS + 0.8, SIPS + 1.3));
    let sorry = |t: f32| Ease::InOut.over(t, HICS[0] + 0.3, HICS[0] + 0.7) * (1.0 - Ease::InOut.over(t, 8.9, 9.6));
    let croc = |t: f32| Ease::InOut.over(t, CROC - 0.85, CROC - 0.12) * (1.0 - Ease::InOut.over(t, CROC + 0.35, CROC + 1.1));
    let bites = window(t, CROC - 0.28, CROC + 0.10, 0.12);
    let tears = |t: f32| hit(t, CROC + 0.10, 0.10, 0.40);
    let yours = |t: f32| Ease::InOut.over(t, YOURS - 0.5, YOURS) * (1.0 - Ease::InOut.over(t, YOURS + 0.75, YOURS + 1.4));
    let nose = |t: f32| window(t, SWIRL + 0.55, SWIRL + 1.75, 0.35);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = carries() + stand::shift(0.14 * wave(t, IDLE, 1, 0.0));
        p.arm_r.shrug += 4.0;
        let snff = window(t, SWIRL + 0.75, SWIRL + 1.45, 0.25);
        p = p.gaze(j(8.0, 0.0, 0.0) * nose(t) + j(-5.0, 0.0, 0.0) * snff).torso(j(-3.0, 0.0, 0.0) * snff);
        p = drinks(p, sip(t), window(t, SIPS + 0.8, HICS[0] - 0.05, 0.35));
        p = pardon(p, sorry(t));
        // Down to the loaf, teeth in it, and a tug.
        p = p.torso(j(5.0, 0.0, 0.0) * croc(t)).gaze(j(5.0, 0.0, 6.0) * croc(t) + j(-9.0, 7.0, 5.0) * tears(t)).torso(j(-4.0, 3.0, 0.0) * tears(t));
        p = p.gaze(j(-4.0, 0.0, 6.0) * window(t, CROC + 0.9, CROC + 3.0, 0.4));
        p = p.torso(j(3.0, -5.0, 0.0) * yours(t)).gaze(j(-4.0, 3.0, 8.0) * yours(t));
        // The tip has a nose too; against the tug at the crust; and glad of the bite.
        p.tail = p.tail.mix(Tail::counter(1.0), tears(t)) + Tail::default().tip(24.0 * nose(t) + 24.0 * yours(t), 0.0) + Tail::lash(t * 1.7, 44.0 * window(t, CROC + 0.55, CROC + 3.2, 0.5));
        p = hic(p, t, HICS[0], 1.15);
        hic(p, t, HICS[1], 0.55)
    });
    drift(&mut f.pose, t, IDLE, 81, 0.7);
    let b = hugged(ctx).to(at_teeth(ctx, bites), croc(t));
    let b = b.moved_to(b.at + vec3(-0.02, -0.035, 0.01) * tears(t));
    f.hands[0] = arm(ctx, b);
    bag(&mut f, b, true);
    let whirl = window(t, SWIRL - 0.6, SWIRL + 0.5, 0.35);
    let (s, c) = (t * 9.0).sin_cos();
    let mut g = held_glass(ctx);
    g = Place { at: g.at + vec3(0.012 * s, 0.03, 0.012 * c) * whirl, turn: g.turn * Quat::from_rotation_z(0.10 * s * whirl) * Quat::from_rotation_x(0.10 * c * whirl) };
    g = g.to(at_lips(ctx, 16.0).moved_to(at_lips(ctx, 16.0).at + vec3(0.0, -0.022, 0.026)), nose(t));
    let tip = 26.0 + 30.0 * window(t, SIPS, SIPS + 0.75, 0.35);
    g = g.to(at_lips(ctx, tip), sip(t));
    g = g.to(place(ctx.at_chest(vec3(0.315, -0.120, 0.235)), 0.0, 0.0, 8.0), croc(t));
    g = g.to(to_you(ctx), yours(t));
    let jumps = hit(t, HICS[0], 0.09, 0.35) + 0.5 * hit(t, HICS[1], 0.09, 0.35);
    g = g.moved_to(g.at + vec3(0.01, 0.045, 0.02) * jumps);
    let slosh = sloshes(t, HICS[0], 1.6) + sloshes(t, HICS[1], 0.8) + sloshes(t, YOURS, 0.7) + vec3(0.26 * c, 0.0, -0.26 * s) * whirl;
    glass(&mut f, g, 0.65, slosh, 1.0);
    f.hands[1] = on_glass(ctx, g);
    f.hand_space = [Space::Chest; 2];
    f.pose.arm_r.fingers = STEM;
    let swing = wobble(t - HICS[0], 1.6, 0.4) + 0.5 * wobble(t - HICS[1], 1.6, 0.4);
    worn_scarf(&mut f, ctx, (1.2 * wave(t, IDLE, 3, 0.1) + 6.0 * swing, 12.0 * (hit(t, HICS[0], 0.10, 0.4) + 0.5 * hit(t, HICS[1], 0.10, 0.4))));
    f.fx.push(crumbs(t, CROC + 0.10, Anchor::On(Part::Head, lips(ctx)), 9));
    HICS.iter().for_each(|&at| f.fx.push(hic_bubble(ctx, t, at)));
    steam(&mut f, t, IDLE, b, 0.4);
    let chews = window(t, CROC + 0.35, CROC + 3.3, 0.2);
    let h = hit(t, HICS[0], 0.05, 0.35) + 0.6 * hit(t, HICS[1], 0.05, 0.3);
    let bliss = window(t, SWIRL + 0.7, SWIRL + 1.6, 0.25) + window(t, SIPS + 0.1, SIPS + 1.9, 0.25) + window(t, CROC + 0.9, CROC + 2.0, 0.25);
    let wink = window(t, YOURS + 0.10, YOURS + 0.55, 0.12);
    f.face = Face {
        jaw: 0.60 * bites + 0.16 * chews * chew(t) + 0.45 * h + 0.10 * window(t, SIPS - 0.15, SIPS + 0.75, 0.15),
        cheek_puff: 0.45 * chews + 0.3 * window(t, SIPS + 0.8, SIPS + 1.2, 0.1),
        breath: 0.8 * window(t, SWIRL + 0.7, SWIRL + 1.5, 0.3),
        pucker: 0.5 * window(t, SIPS - 0.1, SIPS + 0.8, 0.12),
        nose_snarl: 0.4 * tears(t),
        wide: 0.85 * h,
        pupils: -0.3 * h,
        ..Face::default()
    }
    .smile(0.55 * (1.0 - sorry(t)) * (1.0 - h.min(1.0)) * (1.0 - bites))
    .grin(0.5 * yours(t))
    .brows(0.5 * bliss + 0.7 * h + 0.3 * wink)
    .ears(0.0, 0.2 * bliss, 0.45 * (1.0 - bliss) * (1.0 - sorry(t)) + 0.35 * h)
    .blink(0.96 * bliss.min(1.0))
    .blink(blink_at(t, 0.8).max(blink_at(t, HICS[0] + 0.45)).max(blink_at(t, HICS[1] + 0.40)).max(blink_at(t, 9.9)).max(blink_at(t, 14.2)).max(blink_at(t, 17.2)))
        + pardon_face(sorry(t));
    f.face.blink_l = f.face.blink_l.max(0.95 * wink);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 5), 0.8);
    let chest = |p: Vec3| f.root.point(p + vec3(0.0, ctx.body.shoulders - ctx.body.shoulders_up, 0.0));
    let (y, wine, bread) = (you(ctx), f.root.point(vec3(0.25, ctx.body.eyes - 0.35, 1.1)), chest(hugged(ctx).at + vec3(-0.05, 0.35, 0.1)));
    let at = glances(t, IDLE, &[(0.0, y), (SWIRL - 0.5, wine), (SIPS + 0.9, y), (HICS[0] + 0.45, ctx.tabs()), (HICS[1] - 0.25, y), (CROC - 1.0, bread), (CROC + 0.5, y)]);
    f.look.head = 0.35;
    toward_pointer(ctx, &mut f, at, 0.4);
    f
}

const TOUCHED: Touched = Touched {
    hangs: &[Hang::own(Part::HandR)],
    temper: Temper::Easy,
    reactions: &[
        Reaction::click("sante", &[], Arms::None, 2.7, sante).with(clink),
        Reaction::click("hic-pardon", &[], Arms::None, 2.8, hic_pardon).with(hic_pardon_fx),
        Reaction::click("only-water", &[], Arms::Right, 3.0, only_water),
        Reaction::click("smell-that", &[], Arms::None, 3.0, smell_that),
        Reaction::click("hic-hic-hic", &[], Arms::None, 3.4, three).with(three_fx).nth(3, 99),
        Reaction::pulled("mind-the-bag", &[], Arms::None, 2.6, mind_the_bag),
        Reaction::pulled("hic-pardon", &[], Arms::None, 2.8, hic_pardon).with(hic_pardon_fx),
        Reaction::pulled("sante", &[], Arms::None, 2.7, sante).with(clink),
        // Shared ones.
        recycled::WISHES,
        recycled::TEETH,
        recycled::PEEKS,
        recycled::THE_SPOT,
    ],
};
fn hics(mut d: Does, t: f32, at: f32, k: f32) -> Does {
    d.add = d.add + hic(Pose::default(), t, at, k);
    let up = 14.0 * hit(t, at, 0.07, 0.24) * k;
    d.toes = d.toes.map(|x| x + up);
    d.nudge(1, vec3(0.0, 0.035, 0.015) * hit(t, at, 0.09, 0.35) * k)
}
fn startled(t: f32, at: f32) -> Face {
    let h = hit(t, at, 0.05, 0.4);
    Face { wide: 0.8 * h, jaw: 0.45 * h, pupils: -0.3 * h, ..Face::default() }.brows(0.8 * h).ears(0.0, 0.0, 0.6 * h)
}
/// To you! And it means it.
const CLINK: f32 = 0.95;
fn sante(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.0, 0.40);
    let push = window(t, CLINK - 0.22, CLINK + 0.25, 0.20);
    let mut face = Face::default().grin(0.7 * k).brows(0.6 * k).ears(0.0, 0.0, 0.6 * k);
    face.blink_l = 0.95 * window(t, CLINK + 0.10, CLINK + 0.55, 0.12);
    Does { head: 0.7, ..Does::at(m.you, face) }.nudge(1, vec3(-0.02, 0.13, 0.09) * k + vec3(0.0, 0.0, 0.05) * push).torso(j(3.0 * k, -5.0 * k, 0.0)).gaze(j(-3.0 * k, 0.0, 8.0 * k)).tail(wag(t, 0.8 * k))
}
fn clink(m: &Moment, w: f32, f: &mut Frame) {
    let at = m.palms[1] + m.root.rot() * vec3(-0.03, 0.12, 0.05);
    let x = span(m.t, CLINK, CLINK + 0.4);
    if x > 0.0 && x < 1.0 {
        f.fx.push(Fx::Sprite(Sprite { at: at.into(), size: 0.05 + 0.16 * Ease::Out.at(x), color: vec4(1.0, 0.95, 0.8, 0.6 * (1.0 - x) * w), add: 0.9, dot: Dot::Ring, ..Sprite::default() }));
    }
    f.fx.push(sparks(m.t, CLINK, at, Dot::Star, 4, vec3(1.0, 0.9, 0.6), 0.4).faded(w));
}
fn hic_pardon(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.55, 2.4, 0.25);
    let aside = own(m, vec3(-m.side * 1.4, m.ctx.body.eyes - 0.1, 1.6));
    let d = Does { head: 0.5, ..Does::at(m.you.lerp(aside, window(t, 0.75, 1.45, 0.12)), startled(t, 0.12) + pardon_face(k)) }.gaze(j(5.0 * k, 0.0, 6.0 * k)).torso(j(3.0 * k, 0.0, 0.0)).shrug(6.0 * k);
    hics(d, t, 0.12, 1.1)
}
fn hic_pardon_fx(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(hic_bubble(m.ctx, m.t, 0.12).faded(w));
}
const THREE: [f32; 3] = [0.12, 0.85, 1.45];
/// And another. And another. It looks at the glass.
fn three(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 1.95, 3.1, 0.25);
    let face = THREE.iter().map(|&a| startled(t, a)).fold(pardon_face(k), |a, b| a + b);
    let mut d = Does { head: 0.6, ..Does::at(m.you.lerp(m.palms[1] + Vec3::Y * 0.1, window(t, 1.85, 2.55, 0.12)), face) }.gaze(j(4.0 * k, 0.0, -6.0 * k)).shrug(5.0 * k);
    for (a, k) in THREE.into_iter().zip([0.8, 0.95, 1.1]) {
        d = hics(d, t, a, k);
    }
    d
}
fn three_fx(m: &Moment, w: f32, f: &mut Frame) {
    THREE.iter().for_each(|&a| f.fx.push(hic_bubble(m.ctx, m.t, a).faded(w)));
}
/// Behind its back with it. Wine? What wine.
fn only_water(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.3, 0.36);
    let goal = hand(m.ctx, 1, Space::Chest, vec3(0.33, -0.36, -0.08), vec3(-0.30, -0.10, 0.90), vec3(-0.95, 0.0, -0.3), vec3(0.8, 0.1, -1.0));
    let whistles = window(t, 1.0, 2.1, 0.15);
    let still = window(t, 0.05, 0.9, 0.1);
    let face = Face { wide: 0.8 * still, cheek_puff: 0.5 * still, pucker: 0.9 * whistles, ..Face::default() }.brows(0.8 * k).ears(0.0, 0.2 * whistles, 0.7 * still);
    let up = own(m, vec3(1.3, 2.6, 2.0));
    Does { head: 0.7, ..Does::at(m.you.lerp(up, window(t, 0.95, 2.1, 0.12)), face) }.arm(1, k, STEM, Space::Chest, goal).torso(j(-4.0 * k, 0.0, 0.0)).gaze(j(-4.0 * whistles, 0.0, 7.0 * (t * 6.0).sin() * whistles)).shrug(8.0 * still)
}
fn smell_that(m: &Moment) -> Does {
    let t = m.t;
    let lift = window(t, 0.1, 2.3, 0.4);
    let inn = window(t, 0.6, 1.7, 0.4);
    let face = Face { breath: inn, ..Face::default() }.blink(0.95 * window(t, 0.6, 1.8, 0.2)).brows(0.6 * lift).smile(0.6).grin(0.6 * window(t, 1.9, 2.8, 0.2)).ears(0.0, 0.3 * inn, 0.0);
    Does { head: 0.4, ..Does::at(m.you, face) }.nudge(0, vec3(0.02, 0.05, 0.06) * lift).torso(j(-5.0 * inn, -4.0 * lift, 0.0)).gaze(j(-4.0 * inn + 6.0 * lift, -8.0 * lift, 0.0)).shrug(4.0 * inn)
}
fn mind_the_bag(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.9, 0.3);
    let phew = window(t, 1.35, 2.4, 0.2);
    let face = Face { wide: 0.7 * window(t, 0.0, 1.2, 0.12), jaw: 0.25 * window(t, 0.0, 1.0, 0.12), ..Face::default() }.brows(0.6 * k).blink(0.9 * window(t, 1.4, 1.95, 0.15)).smile(0.6 * phew).ears(0.4 * k, 0.0, 0.0);
    let to = own(m, vec3(-0.12, 1.4, 0.5));
    Does { head: 0.7, ..Does::at(m.you.lerp(to, window(t, 0.05, 1.3, 0.1)), face) }.nudge(0, vec3(0.05, 0.02, -0.02) * k).torso(j(6.0 * k, -8.0 * k, -3.0 * k)).shrug(9.0 * k - 3.0 * phew)
}
