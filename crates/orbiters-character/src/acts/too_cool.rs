//! Comes out from behind the cards looking elsewhere, finds their edge with a shoulder, crosses ankles and arms, and
//! only then lets its eyes come to you.
use super::kit::*;

const IDLE: f32 = 16.0;
/// The shoulder meets the card; the ankles cross; the arms cross.
const TOUCH: f32 = 1.78;
const ANKLES: f32 = 2.12;
const ARMS: f32 = 2.62;

pub const ACT: Act = Act { id: "too-cool", intro_len: 4.9, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: 5.9, x: 0.0, low: 0.75, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Cool, reactions: OWN };

fn mark() -> Root {
    Root::at(vec3(0.03, 0.0, 0.0), 14.0)
}
/// The left leg carries, away from the card; the right one is crossed before it on its toes.
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.0, 4.0);
    [l.moved(0.0, 0.05 * ctx.wide(), -4.0), Foot { roll: 46.0, bank: 0.0, knee_out: -8.0, ..r.moved(0.17, -0.235 * ctx.wide(), -12.0) }]
}
/// Where the right foot stands before it crosses.
fn open(ctx: &Ctx) -> [Foot; 2] {
    let [l, _] = stance(ctx);
    let [_, r] = ctx.feet(&mark(), 1.1, 12.0);
    [l, r]
}

/// The whole body slants to its left onto the shoulder; the head stays upright, tipped back a little.
fn leaning() -> Pose {
    let mut p = Pose {
        hips: vec3(-0.03, -0.025, 0.0),
        pelvis: j(4.0, 0.0, -4.0),
        spine: j(2.0, 0.0, -8.0),
        chest: j(3.0, 0.0, -8.0),
        upper_chest: j(2.0, 0.0, -4.0),
        neck: j(1.0, 2.0, 7.0),
        head: j(-7.0, 4.0, 9.0),
        ..Pose::default()
    };
    p.arm_l = Arm {
        shrug: 8.0,
        fwd: 26.0,
        side: 9.0,
        twist: 40.0,
        elbow: 96.0,
        forearm: 10.0,
        wrist: 4.0,
        fingers: Fingers { spread: 0.1, ..fingers(0.3) },
        ..Arm::default()
    };
    p.arm_r = Arm { fwd: 28.0, side: 12.0, twist: 42.0, elbow: 98.0, fingers: Fingers { spread: 0.2, ..fingers(0.18) }, ..Arm::default() };
    p.tail = Tail { lift: 4.0, side: 26.0, sway: 66.0, curl: 30.0, ..Tail::default() };
    p
}
/// Arms crossed: the left one under, its hand behind the right upper arm; the right hand lies on the left one.
fn crossed(ctx: &Ctx, hold: f32) -> [Hand; 2] {
    [
        hand(ctx, 0, Space::Chest, vec3(0.125, -0.105, 0.165), vec3(1.0, 0.12, -0.25), vec3(0.2, 0.0, -1.0), vec3(-0.75, -0.6, 0.35)).held(hold),
        hand(ctx, 1, Space::Chest, vec3(-0.14, -0.035, 0.205), vec3(-1.0, 0.32, -0.12), vec3(-0.15, 0.0, -1.0), vec3(0.75, -0.6, 0.35)).held(hold),
    ]
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    if t > TOUCH {
        f.held = Upheld::Leans(0);
    }
    let gait = Gait { step: 0.47, width: 0.5, arms: 15.0, ..Gait::SWAGGER };
    const STEPS: u32 = 5;
    let start = TOUCH - 0.02 - 5.0 * gait.step;
    let path = |t: f32| {
        let k = travel(t, start, walk_end(start, STEPS, &gait), 0.6, 0.6);
        let from = vec3(-0.7, 0.0, -1.75);
        Root {
            pos: from.lerp(mark().pos, k) + vec3(0.16, 0.0, 0.0) * (k * std::f32::consts::PI).sin(),
            yaw: track(t, &[(0.3, 38.0, Ease::Hold), (1.5, 14.0, Ease::InOut)]),
            ..Root::default()
        }
    };
    let w = walk(ctx, t, start, STEPS, true, &gait, open(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    // The free foot swings round before the other and comes down on its toes.
    let x = span(t, ANKLES, ANKLES + 0.42);
    if x > 0.0 {
        let to = stance(ctx)[1];
        f.feet[1] = f.feet[1].mix(to, Ease::InOut.at(x));
        f.feet[1].pos.y += 0.085 * (x * std::f32::consts::PI).sin();
        f.feet[1].pos.z += 0.07 * (x * std::f32::consts::PI).sin();
    }
    // Knock of the shoulder on the card: it gives and so does the body.
    let knock = wobble(t - TOUCH, 1.35, 0.38);
    f.pose = overlap(t, Lag::default().times(1.2), |t| {
        let mut easy = stand::relaxed();
        easy.head = j(-6.0, 0.0, 0.0);
        easy.tail = Tail { lift: 8.0, side: 12.0, sway: 30.0, curl: 20.0, ..Tail::default() };
        let mut lean = leaning();
        lean.arm_l = Arm { side: 6.0, fwd: -4.0, elbow: 14.0, ..easy.arm_l };
        lean.arm_r = Arm { side: 14.0, ..easy.arm_r };
        lean.head = j(-3.0, 4.0, 6.0);
        let mut p =
            track(t, &[(TOUCH - 0.42, easy, Ease::Hold), (TOUCH, lean, Ease::In), (ARMS - 0.05, lean, Ease::Hold), (ARMS + 0.4, leaning(), Ease::InOut)]);
        p += walk(ctx, t, start, STEPS, true, &gait, open(ctx), path).pose;
        let knock = wobble(t - TOUCH, 1.35, 0.38);
        p = p.torso(j(1.5, 0.0, 4.0) * knock).gaze(j(2.0, 0.0, -7.0) * knock);
        p.arm_r.fwd += 14.0 * knock;
        // A sigh through the nose when it is comfortable.
        let sigh = window(t, 3.2, 4.1, 0.35);
        p = p.torso(j(-3.0, 0.0, 0.0) * sigh);
        // The chin says hello.
        let nod = window(t, 4.0, 4.55, 0.2);
        p.gaze(j(-8.0, 0.0, 1.0) * nod)
    });
    f.pose.hips += vec3(-0.018 * knock, -0.006 * knock, 0.0);
    // The arms swing up and fold, the left one first.
    f.hands = crossed(ctx, 1.0);
    let lift = |a: f32| 0.05 * window(t, a, a + 0.55, 0.25);
    f.hands[0] = Hand { hold: Ease::InOut.over(t, ARMS, ARMS + 0.45), pos: f.hands[0].pos + vec3(0.0, 0.0, lift(ARMS)), ..f.hands[0] };
    f.hands[1] = Hand { hold: Ease::InOut.over(t, ARMS + 0.14, ARMS + 0.62), pos: f.hands[1].pos + vec3(0.0, 0.03, 2.0 * lift(ARMS + 0.14)), ..f.hands[1] };
    f.hand_space = [Space::Chest; 2];
    // Anywhere but at you, until it is settled.
    let away = vec3(2.4, ctx.body.eyes + 0.25, 3.0);
    let eyes_come = Ease::InOut.over(t, 3.62, 3.78);
    f.look = Look {
        at: away.lerp(vec3(1.4, ctx.body.eyes - 0.5, 4.0), window(t, 1.6, 3.2, 0.2)).lerp(you(ctx), eyes_come),
        eyes: 1.0,
        head: 0.75 - 0.5 * Ease::InOut.over(t, 3.45, 3.62) + 0.15 * Ease::InOut.over(t, 3.9, 4.4),
        body: 0.0,
        ..Look::default()
    };
    let lids = 0.34;
    f.face = Face { blink_l: lids, blink_r: lids, ..Face::default() }.blink(blink_at(t, 0.8).max(blink_at(t, 3.55))).blink(0.9 * window(t, 2.95, 3.4, 0.14));
    f.face.brow_up_r = 0.9 * Ease::InOut.over(t, 3.95, 4.15) - 0.4 * Ease::InOut.over(t, 4.6, 5.2);
    f.face.smile_l = 0.85 * Ease::InOut.over(t, 4.05, 4.4);
    f.face.smile_r = 0.2 * Ease::InOut.over(t, 4.05, 4.4);
    f.face.ear_back_l = 0.3 * window(t, TOUCH, TOUCH + 0.4, 0.1);
    breathe(&mut f.pose, &mut f.face, window(t, 3.05, 4.3, 0.45), 1.6);
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.held = Upheld::Leans(0);
    f.root = mark();
    f.feet = stance(ctx);
    // It blows a tuft of hair out of its eyes; later it changes nothing but the angle of a foot.
    let puff = |t: f32| window(t, 9.0, 9.95, 0.2);
    let ankle = window(t, 5.0, 6.6, 0.3) * (0.5 - 0.5 * ((t - 5.0) * 1.9 * std::f32::consts::TAU).cos());
    f.feet[1].roll += 7.0 * ankle;
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = leaning();
        p.hips.x += 0.006 * wave(t, IDLE, 2, 0.1);
        p = p.torso(j(-3.0 * puff(t), 0.0, 0.8 * wave(t, IDLE, 2, 0.2)));
        p = p.gaze(j(-9.0, 0.0, 3.0) * puff(t) + j(-4.0, 0.0, 6.0) * window(t, 12.3, 13.3, 0.3));
        p.tail += Tail { sway: 30.0 * wave(t, IDLE, 4, 0.1), curl: 22.0 * wave(t, IDLE, 3, 0.3), ..Tail::default() };
        p
    });
    drift(&mut f.pose, t, IDLE, 51, 0.8);
    f.hands = crossed(ctx, 1.0);
    f.hand_space = [Space::Chest; 2];
    // Fine, a greeting: two fingers leave the brow, and the arm goes back to where it was.
    let out = Ease::InOut.over(t, 11.6, 12.2) * (1.0 - Ease::InOut.over(t, 13.1, 13.8));
    let flick = Ease::InOut.over(t, 12.35, 12.6);
    let salute = hand(
        ctx,
        1,
        Space::Chest,
        vec3(0.19 + 0.07 * flick, 0.27 + 0.03 * flick, 0.20 + 0.07 * flick),
        vec3(-0.45 + 0.75 * flick, 1.0, 0.1 + 0.2 * flick),
        vec3(-0.5, 0.1, 0.8),
        vec3(0.6, -0.8, 0.0),
    );
    f.hands[1] = f.hands[1].mix(salute, out);
    f.hands[1].pos.z += 0.09 * window(t, 11.6, 12.2, 0.3) + 0.09 * window(t, 13.1, 13.8, 0.3);
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(Fingers { thumb: 0.6, index: 0.02, middle: 0.04, ring: 0.85, little: 0.9, spread: 0.0 }, out);
    // Fingers tap on the arm, one after the other.
    let tap = window(t, 2.4, 4.7, 0.25);
    let beat = |k: f32| (((t * 2.2 - k * 0.13) * std::f32::consts::TAU).sin().max(0.0)).powi(2) * -0.3 * tap;
    let g = &mut f.pose.arm_r.fingers;
    g.index += beat(3.0);
    g.middle += beat(2.0);
    g.ring += beat(1.0);
    g.little += beat(0.0);
    let lids = 0.32 + 0.06 * wave(t, IDLE, 2, 0.4);
    f.face = Face {
        blink_l: lids,
        blink_r: lids,
        smile_l: 0.8 - 0.4 * puff(t),
        smile_r: 0.2,
        brow_up_r: 0.5 * window(t, 12.0, 14.0, 0.25) + 0.3,
        pucker: puff(t - 0.12),
        cheek_puff: 0.7 * window(t, 8.95, 9.3, 0.12),
        jaw: 0.12 * puff(t - 0.12),
        ..Face::default()
    };
    f.face = f.face.blink(blinks(t, IDLE, 4, 17)).blink(0.8 * window(t, 9.05, 9.7, 0.12));
    f.face.ear_back_l = 0.3 * window(t, 7.4, 7.7, 0.11);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.1);
    let you = you(ctx);
    let at = glances(
        t,
        IDLE,
        &[
            (0.0, you),
            (1.9, vec3(2.4, ctx.body.eyes + 0.1, 3.0)),
            (6.9, page(ctx)),
            (8.6, vec3(0.5, ctx.body.eyes + 1.6, 4.0)),
            (10.2, you),
            (14.6, vec3(2.0, ctx.body.eyes - 0.4, 3.4)),
            (15.6, you),
        ],
    );
    f.look.head = 0.4;
    toward_pointer(ctx, &mut f, at, 0.45);
    f
}

// Touched.
use std::f32::consts::TAU;
const OWN: &[Reaction] = &[
    Reaction::click("only-its-eyes-move", &[], Arms::None, 2.8, only_eyes),
    Reaction::click("did-not-notice", &[], Arms::None, 3.2, whistles).nth(1, 3),
    Reaction::click("two-fingers", &[], Arms::Right, 2.5, salutes),
    Reaction::click("blows-its-hair-up", &[], Arms::None, 2.4, puffs),
    Reaction::click("all-right-a-smile", &[], Arms::None, 3.0, gives_in).nth(3, 99),
    Reaction::pulled("looks-at-its-nails", &[], Arms::Right, 3.2, nails),
    Reaction::pulled("settles-back", &[], Arms::None, 2.8, settles),
    Reaction::pulled("really", &[], Arms::None, 2.8, really),
];
const LIDS: f32 = 0.34;
fn cool() -> Face {
    Face { blink_l: LIDS, blink_r: LIDS, smile_l: 0.45, smile_r: 0.1, ..Face::default() }
}
fn only_eyes(m: &Moment) -> Does {
    let t = m.t;
    let there = window(t, 0.15, 1.1, 0.14);
    let at = own(m, vec3(m.side * 0.55, m.ctx.body.shoulders - 0.15, 0.7));
    let brow = smooth((t - 1.2) / 0.2) * (1.0 - smooth((t - 2.3) / 0.3));
    let face = Face { brow_up_r: 0.9 * brow, ..cool() }.blink(blink_at(t, 1.15)).blink(0.8 * window(t, 1.75, 2.15, 0.15));
    Does { head: 0.08, ..Does::at(m.you.lerp(at, there), face) }.gaze(j(-4.0 * brow, 0.0, 3.0 * brow))
}
/// Whistles at the ceiling; one eye comes back to see whether you are still there.
fn whistles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.1, 2.7, 0.35);
    let blow = window(t, 0.45, 0.95, 0.12) + window(t, 1.1, 1.75, 0.12);
    let peeks = window(t, 1.85, 2.45, 0.12);
    let away = own(m, vec3(-m.side * 1.4, m.ctx.body.eyes + 0.75, 1.6));
    let face = Face { pucker: 0.85 * blow, brow_up_l: 0.5 * k, brow_up_r: 0.5 * k, ..cool() }.blink(blink_at(t, 1.82)).smile(0.4 * peeks);
    let mut d = Does { head: 0.55 * (1.0 - peeks) + 0.12 * peeks, ..Does::at(m.you.lerp(away, k * (1.0 - peeks)), face) }.gaze(j(-6.0 * k, -9.0 * m.side * peeks, 4.0 * k)).torso(j(-2.0 * k, 0.0, 0.0));
    d.toes[1] = 8.0 * (0.5 - 0.5 * (t * 1.9 * TAU).cos()) * k;
    d
}
fn salutes(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.0, 0.45);
    let flick = track(t, &[(0.72, 0.0, Ease::Hold), (0.96, 1.0, Ease::InOut), (1.6, 0.8, Ease::InOut)]);
    let goal = hand(m.ctx, 1, Space::Chest, vec3(0.19 + 0.07 * flick, 0.27 + 0.03 * flick, 0.20 + 0.07 * flick), vec3(-0.45 + 0.75 * flick, 1.0, 0.1 + 0.2 * flick), vec3(-0.5, 0.1, 0.8), vec3(0.6, -0.8, 0.0));
    let face = Face { brow_up_r: 0.7 * flick, ..cool() }.blink(blink_at(t, 0.85));
    Does { head: 0.4, ..Does::at(m.you, face) }.arm(1, up, Fingers { thumb: 0.6, index: 0.02, middle: 0.04, ring: 0.85, little: 0.9, spread: 0.0 }, Space::Chest, goal).gaze(j(-5.0 * flick * up, 0.0, 3.0 * up))
}
fn puffs(m: &Moment) -> Does {
    let t = m.t;
    let puff = window(t, 0.5, 1.15, 0.13);
    let fills = window(t, 0.1, 0.55, 0.18);
    let up = own(m, vec3(0.1, m.ctx.body.eyes + 1.5, 1.6));
    let after = smooth((t - 1.3) / 0.2);
    let face = Face { pucker: puff, jaw: 0.10 * puff, cheek_puff: 0.7 * fills, brow_up_r: 0.5 * after, ..cool() }.blink(0.8 * window(t, 0.55, 1.05, 0.12));
    Does { head: 0.25, ..Does::at(m.you.lerp(up, window(t, 0.15, 1.2, 0.18)), face) }.gaze(j(-9.0 * puff - 2.0 * fills, 0.0, 4.0 * puff)).torso(j(-3.0 * puff, 0.0, 0.0)).shrug(3.0 * fills - 2.0 * puff)
}
/// It does not want to, and there it is.
fn gives_in(m: &Moment) -> Does {
    let t = m.t;
    let holds = window(t, 0.1, 1.0, 0.2);
    let out = window(t, 0.95, 2.1, 0.16);
    let ha = (t * 4.4 * TAU).sin() * window(t, 1.0, 1.75, 0.15);
    let again = smooth((t - 2.15) / 0.25);
    let away = own(m, vec3(-m.side * 1.2, m.ctx.body.eyes - 0.25, 1.4));
    let face = Face { cheek_puff: 0.65 * holds, pucker: 0.3 * holds, blink_l: LIDS * again, blink_r: LIDS * again, squint: 0.6 * out, jaw: 0.10 * out, ..Face::default() }.blink(0.85 * window(t, 1.0, 1.6, 0.12)).smile(0.2 + 0.7 * out).grin(0.8 * out).ears(0.0, 0.0, 0.5 * out);
    Does { head: 0.6, ..Does::at(m.you.lerp(away, holds), face) }.gaze(j(6.0 * out - 2.0 * ha, 0.0, 4.0 * out)).torso(j(5.0 * out + 2.2 * ha, 0.0, 0.0)).shrug(5.0 * holds + 3.0 * ha)
}
fn nails(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.7, 0.45);
    let blow = window(t, 1.35, 1.8, 0.12);
    let shine = window(t, 1.9, 2.4, 0.15);
    let goal = hand(m.ctx, 1, Space::Chest, vec3(0.13 - 0.02 * shine, 0.13 - 0.09 * shine, 0.27 - 0.045 * shine), vec3(-0.35, 0.75, 0.10), vec3(0.15, 0.25 - 0.3 * shine, -0.95), vec3(0.8, -0.8, 0.0));
    let sees = 1.0 - smooth((t - 2.0) / 0.2);
    let face = Face { pucker: 0.8 * blow, brow_up_r: 0.6 * (1.0 - sees), ..cool() }.blink(blink_at(t, 1.0)).blink(0.3 * sees);
    Does { head: 0.6, ..Does::at(m.you.lerp(m.palms[1] + vec3(0.0, 0.07, 0.0), sees), face) }.arm(1, up, Fingers { thumb: 0.35, ..fingers(0.5) }, Space::Chest, goal).gaze(j(2.0 * sees, 0.0, 5.0 * up)).torso(j(1.0 * up, -3.0 * up, 0.0))
}
/// The shoulder finds its place on the card again, and out goes the breath.
fn settles(m: &Moment) -> Does {
    let t = m.t;
    let wiggle = (t * 1.7 * TAU).sin() * window(t, 0.15, 1.15, 0.2);
    let sigh = window(t, 1.2, 2.3, 0.35);
    let face = Face { breath: 0.8 * window(t, 0.9, 1.5, 0.25), pucker: 0.25 * sigh, ..cool() }.blink(0.95 * window(t, 1.2, 1.85, 0.2));
    Does { head: 0.35, ..Does::at(m.you, face) }.torso(j(-2.0 * sigh, 3.0 * wiggle, 4.0 * wiggle)).hips(-0.012 * wiggle, -0.006 * sigh, 0.0).gaze(j(-4.0 * sigh, 0.0, -4.0 * wiggle)).shrug(5.0 * window(t, 0.6, 1.3, 0.25) - 5.0 * sigh)
}
fn really(m: &Moment) -> Does {
    let t = m.t;
    let down = window(t, 0.1, 0.95, 0.18);
    let no = (t * 1.5 * TAU).sin() * window(t, 1.25, 2.2, 0.25);
    let at = own(m, vec3(m.side * 0.45, m.ctx.body.shoulders - 0.45, 0.7));
    let up = smooth((t - 0.95) / 0.2);
    let face = Face { brow_up_l: 0.7 * up, brow_up_r: 0.35 * up, smile_l: 0.5 * smooth((t - 1.9) / 0.3), smile_r: 0.0, ..cool() }.blink(blink_at(t, 0.98));
    Does { head: 0.6, ..Does::at(m.you.lerp(at, down), face) }.gaze(j(2.0 * down - 2.0 * up, 9.0 * no, 0.0)).torso(j(-2.0 * up, 0.0, 0.0))
}
