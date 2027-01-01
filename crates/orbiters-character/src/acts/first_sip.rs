//! Not awake yet. It shuffles in round a mug, sips too early, learns, blows, and the second sip is what mornings are for.
use super::kit::*;
use super::recycled;

const IDLE: f32 = 15.0;
const INTRO: f32 = 7.2;
const GAIT: Gait = Gait { step: 0.68, lift: 0.03, arms: 0.0, lean: 4.0, heel: 46.0, toes: 17.0, width: 0.65, ..Gait::STROLL };
const STEPS: u32 = 4;
const START: f32 = -0.62;
/// The sip that hurts; the one that does not.
const OW: f32 = 3.12;
const BLOW: f32 = 4.55;
const SIP: f32 = 5.55;

pub const ACT: Act = Act { id: "first-sip", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: INTRO + 1.0, x: 0.0, low: 0.95, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Easy, reactions: OWN };

fn mark() -> Root {
    Root::at(vec3(0.015, 0.0, 0.0), -10.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 0.85, 5.0);
    [l, r.moved(0.03, 0.0, 6.0)]
}

const R: f32 = 0.056;
const H: f32 = 0.118;
fn mug() -> Vec<Prop> {
    let clay = vec3(0.30, 0.255, 0.19);
    let ear = Quat::from_rotation_y(0.62);
    let d = R * 2.0;
    vec![
        part(Solid::Cylinder, Vec3::ZERO, vec3(d, H, d), clay).metal(0.0, 0.35),
        part(Solid::Cylinder, Vec3::Y * -0.022, vec3(d + 0.003, 0.03, d + 0.003), vec3(0.008, 0.19, 0.08)).metal(0.0, 0.35),
        Prop { bend: 0.1, ..part(Solid::Torus, Vec3::Y * H * 0.5, Vec3::splat(d + 0.002), clay).metal(0.0, 0.3) },
        part(Solid::Cylinder, Vec3::Y * (H * 0.5 + 0.001), vec3(d * 0.86, 0.003, d * 0.86), vec3(0.055, 0.020, 0.008)).metal(0.0, 0.2),
        Prop {
            bend: 0.2,
            ..part(Solid::Torus, ear * vec3(0.0, 0.004, R + 0.012), Vec3::splat(0.075), clay).turned(0.62_f32.to_degrees(), 0.0, 90.0).metal(0.0, 0.35)
        },
    ]
}
/// Before the chest; at the mouth, tipped; held off.
fn rest(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.0, -0.075, 0.255)), 0.0, -4.0, 0.0)
}
fn at_mouth(ctx: &Ctx, tip: f32) -> Place {
    place(vec3(0.0, 0.155, 0.272) + mouth(ctx), 0.0, -tip, 0.0)
}
fn below_mouth(ctx: &Ctx) -> Place {
    place(vec3(0.0, 0.06, 0.31) + mouth(ctx), 0.0, 4.0, 0.0)
}
fn away(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.03, -0.06, 0.40)), 0.0, 6.0, 0.0)
}
/// Where this one's mouth is from where that of the body it was composed on is, before the chest.
fn mouth(ctx: &Ctx) -> Vec3 {
    let (b, r) = (&ctx.body, &crate::measure::Body::REFERENCE);
    let at = |b: &crate::measure::Body| vec3(0.0, b.eyes - b.shoulders + b.shoulders_up - 0.43 * b.head_up, b.head_front);
    at(b) - at(r)
}
/// Both paws round it.
fn paws(ctx: &Ctx, m: Place) -> [Hand; 2] {
    [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        m.grip(ctx, k, Space::Chest, vec3(s * (R + 0.018), 0.0, 0.0), vec3(-s * 0.35, 0.12, 0.9), vec3(-s, 0.0, -0.3), vec3(s * 0.3, -1.0, 0.0))
    })
}
const ROUND: Fingers = Fingers { thumb: 0.3, index: 0.42, middle: 0.46, ring: 0.48, little: 0.5, spread: 0.1 };

fn asleep() -> Pose {
    let mut p = stand::relaxed();
    p.hips += vec3(0.0, -0.012, 0.0);
    p = p.torso(j(9.0, 0.0, 0.0));
    p.neck += j(9.0, 0.0, 2.0);
    p.head += j(-6.0, 0.0, 5.0);
    let a = Arm { shrug: 11.0, reach: 9.0, fingers: ROUND, ..Arm::default() };
    p = p.arms(a);
    // It is not awake yet either.
    p.tail = Tail::tucked(0.8).brisk(-0.6);
    p
}
fn content() -> Pose {
    let mut p = asleep() + stand::shift(-0.45);
    p = p.torso(j(-5.0, 0.0, 0.0));
    p.neck += j(-4.0, 0.0, -1.0);
    p.head += j(1.0, 0.0, -9.0);
    p.tail = Tail { side: 14.0, ..Tail::hangs(1.0) }.brisk(-0.3);
    p
}
/// Head over to the mug and back with it.
fn drinks(p: Pose, k: f32) -> Pose {
    p.gaze(j(9.0, 0.0, 0.0) * k)
}

fn steam(f: &mut Frame, now: f32, period: f32, m: Place, k: f32, blown: f32) {
    let c = vec4(0.72, 0.78, 0.80, 0.0);
    f.fx.push(Fx::Emit(Emitter {
        now,
        at: Anchor::On(Part::UpperChest, m.point(vec3(0.0, H * 0.5 + 0.01, 0.0))),
        born: Born::Disc(0.02),
        count: (period * 13.0) as u32,
        period,
        life: [0.8, 1.5],
        vel: vec3(0.0, 0.17, 0.02 + 0.35 * blown),
        sway: 0.03,
        size: [0.035, 0.085, 0.14],
        follow: 0.85,
        vary: 0.4,
        color: [c, c + Vec4::W * 0.12 * k, c],
        add: 0.35,
        dot: Dot::Smoke,
        spin: 30.0,
        seed: 4,
        ..Emitter::default()
    }));
}

fn path(t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    Root { pos: vec3(0.12, 0.0, -1.78).lerp(mark().pos, k), yaw: 6.0 - 16.0 * smooth(k), ..mark() }
}
fn mug_at(ctx: &Ctx, t: f32) -> Place {
    places(
        t,
        &[
            (2.35, rest(ctx), Ease::InOut),
            (2.92, at_mouth(ctx, 14.0), Ease::InOut),
            (OW, at_mouth(ctx, 26.0), Ease::InOut),
            (OW + 0.2, away(ctx), Ease::InOut),
            (4.15, away(ctx), Ease::InOut),
            (BLOW, below_mouth(ctx), Ease::InOut),
            (SIP - 0.3, below_mouth(ctx), Ease::InOut),
            (SIP, at_mouth(ctx, 20.0), Ease::InOut),
            (SIP + 0.5, at_mouth(ctx, 36.0), Ease::InOut),
            (SIP + 0.66, at_mouth(ctx, 32.0), Ease::InOut),
            (SIP + 1.35, rest(ctx), Ease::InOut),
        ],
    )
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, false, &GAIT, stance(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    let ow = |t: f32| window(t, OW, 4.35, 0.12);
    let fan = |t: f32| Ease::InOut.over(t, OW + 0.12, OW + 0.42) * (1.0 - Ease::InOut.over(t, 4.0, 4.4));
    let blow = |t: f32| window(t, BLOW, SIP - 0.28, 0.16);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut hot = asleep();
        hot.hips += vec3(0.0, 0.012, -0.035);
        hot = hot.torso(j(-19.0, 0.0, 0.0)).gaze(j(-5.0, 0.0, 0.0));
        hot.arm_l.shrug = 18.0;
        hot.arm_r.shrug = 18.0;
        hot.tail = Tail::puffed();
        let mut p = track(
            t,
            &[
                (OW, asleep(), Ease::Hold),
                (OW + 0.16, hot, Ease::InOut),
                (OW + 0.6, hot, Ease::Hold),
                (BLOW, asleep(), Ease::InOut),
                (SIP + 0.6, asleep(), Ease::Hold),
                (SIP + 1.5, content(), Ease::InOut),
            ],
        );
        p += walk(ctx, t, START, STEPS, false, &GAIT, stance(ctx), path).pose;
        // Not awake: the head sinks between two steps and is fetched back.
        p = p.gaze(j(7.0, 0.0, 6.0) * window(t, 0.7, 1.75, 0.45));
        p = drinks(p, window(t, 2.5, OW + 0.05, 0.3) + window(t, BLOW - 0.1, SIP + 0.75, 0.3));
        p = p.torso(j(3.0, 0.0, 0.0) * blow(t));
        // The good one: shoulders up with it, then everything lets go.
        let up = window(t, SIP + 0.45, SIP + 1.1, 0.3);
        p.arm_l.shrug += 7.0 * up;
        p.arm_r.shrug += 7.0 * up;
        p = p.gaze(j(-7.0, 0.0, 0.0) * up);
        p
    });
    let m = mug_at(ctx, t);
    f.hands = paws(ctx, m);
    f.hand_space = [Space::Chest; 2];
    // The left hand fans the burnt tongue.
    let k = fan(t);
    let flap = (t * 26.0).sin();
    let air = hand(ctx, 0, Space::Chest, vec3(-0.18, 0.09, 0.34), vec3(0.75, 0.62 + 0.45 * flap, 0.0), vec3(0.35, -0.2, -1.0), vec3(-0.9, -0.5, 0.0));
    f.hands[0] = f.hands[0].mix(air, k);
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(Fingers { spread: 0.2, ..fingers(0.08) }, k);
    let o = ow(t);
    let good = Ease::InOut.over(t, SIP - 0.1, SIP + 0.3);
    let shut = track(
        t,
        &[
            (0.0, 1.0, Ease::Hold),
            (1.9, 1.0, Ease::Hold),
            (2.3, 0.62, Ease::InOut),
            (OW, 0.7, Ease::InOut),
            (OW + 0.08, 0.0, Ease::InOut),
            (4.3, 0.1, Ease::InOut),
            (BLOW + 0.1, 0.45, Ease::InOut),
            (SIP, 1.0, Ease::InOut),
            (INTRO - 0.5, 1.0, Ease::Hold),
            (INTRO - 0.1, 0.12, Ease::InOut),
        ],
    );
    f.face = Face {
        wide: 0.9 * window(t, OW, OW + 0.75, 0.07),
        pupils: -0.35 * o,
        tongue_out: 0.95 * window(t, OW + 0.1, 4.25, 0.12),
        jaw: 0.5 * window(t, OW, 4.25, 0.1),
        sad: 0.5 * window(t, OW + 0.4, 4.6, 0.3),
        pucker: 0.9 * blow(t) + 0.5 * window(t, 2.8, OW, 0.1) + 0.5 * window(t, SIP - 0.1, SIP + 0.7, 0.12),
        cheek_puff: 0.5 * blow(t),
        ..Face::default()
    }
    .ears(0.75 * o, 0.25 * (1.0 - smooth((t - 6.6) / 0.6)) * (1.0 - o), 0.0)
    .smile(0.8 * good * Ease::InOut.over(t, SIP + 0.7, SIP + 1.1))
    .brows(0.7 * o)
    .blink(shut);
    let cup = f.root.point(ctx.fit(Space::Root, vec3(0.0, 1.2, 0.35)));
    f.look = Look {
        at: track(t, &[(4.0, cup, Ease::Hold), (4.0, cup, Ease::Linear), (INTRO - 0.7, cup, Ease::Hold), (INTRO - 0.3, you(ctx), Ease::InOut)]),
        eyes: 0.8,
        head: 0.5 * Ease::InOut.over(t, INTRO - 0.8, INTRO),
        body: 0.0,
        ..Look::default()
    };
    breathe(&mut f.pose, &mut f.face, window(t, BLOW - 0.45, BLOW + 0.3, 0.3) + window(t, SIP + 0.6, SIP + 1.5, 0.4), 1.6);
    f.props = faded(worn(m.put(mug()), Part::UpperChest), smooth(t / 0.4));
    steam(&mut f, t + 20.0, 40.0, m, smooth((t - 0.3) / 0.6), blow(t));
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    let blow = |t: f32| window(t, 3.7, 4.75, 0.16);
    let up = |t: f32| window(t, 2.9, 7.0, 0.5);
    let sigh = |t: f32| window(t, 9.6, 12.6, 0.7);
    let m = places(
        t,
        &[
            (2.9, rest(ctx), Ease::InOut),
            (3.6, below_mouth(ctx), Ease::InOut),
            (4.8, below_mouth(ctx), Ease::InOut),
            (5.2, at_mouth(ctx, 20.0), Ease::InOut),
            (5.8, at_mouth(ctx, 36.0), Ease::InOut),
            (6.0, at_mouth(ctx, 32.0), Ease::InOut),
            (6.9, rest(ctx), Ease::InOut),
        ],
    );
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = content();
        let w = wave(t, IDLE, 2, 0.0);
        p += stand::shift(0.12 * w);
        p = drinks(p, up(t));
        let s = sigh(t);
        // The warm sigh: up with the shoulders, and all of it goes down again, the head to the other side.
        let inn = window(t, 9.4, 11.0, 0.7);
        p.arm_l.shrug += 7.0 * inn - 3.0 * s;
        p.arm_r.shrug += 7.0 * inn - 3.0 * s;
        p = p.gaze(j(-6.0 * inn + 2.0 * s, 0.0, 14.0 * s));
        p += stand::shift(0.5 * s);
        // The tip taps while it has to wait, comes up with the sip, and all of it goes over to the other side with the sigh.
        p.tail = p.tail.mix(Tail::low_s(-0.9), s) + Tail::default().tip(24.0 * window(t, 5.1, 7.6, 0.6), 13.0 * (t * 1.9 * std::f32::consts::TAU).sin() * blow(t));
        p
    });
    drift(&mut f.pose, t, IDLE, 31, 0.9);
    f.hands = paws(ctx, m);
    f.hand_space = [Space::Chest; 2];
    let sip = window(t, 5.0, 6.3, 0.2);
    f.face = Face { pucker: 0.9 * blow(t) + 0.5 * sip, cheek_puff: 0.5 * blow(t), jaw: 0.12 * window(t, 10.9, 11.9, 0.3), ..Face::default() }
        .smile(0.8 * (1.0 - 0.8 * up(t)))
        .blink(0.12)
        .blink(0.4 * up(t))
        .blink(sip)
        .blink(sigh(t))
        .blink(blinks(t, IDLE, 4, 11));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.0);
    let you = you(ctx);
    let cup = f.root.point(ctx.fit(Space::Root, vec3(0.0, 1.2, 0.35)));
    let at = turns(t, IDLE, &[(0.0, you), (2.8, cup), (6.9, you), (8.0, page(ctx)), (9.4, you), (13.2, page(ctx)), (14.3, you)]);
    f.look.head = 0.5 * (1.0 - up(t)) * (1.0 - sigh(t));
    toward_pointer(ctx, &mut f, at, 0.0);
    f.props = worn(m.put(mug()), Part::UpperChest);
    steam(&mut f, t, IDLE, m, 1.0 + 0.6 * sigh(t), blow(t));
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("saves-its-drink", &[], Arms::None, 2.6, saves).with(slops),
    Reaction::click("hides-behind-its-mug", &[], Arms::Busy, 3.0, hides),
    Reaction::click("sips-at-you", &[], Arms::Busy, 3.2, sips),
    Reaction::click("holds-it-closer", &[], Arms::None, 2.4, hugs),
    Reaction::pulled("saves-its-drink", &[], Arms::None, 2.6, saves).with(slops),
    Reaction::pulled("counts-what-is-left", &[], Arms::Busy, 2.9, counts),
    Reaction::pulled("blows-on-it", &[], Arms::Busy, 2.8, cools),
    // Shared ones.
    recycled::HIC,
    recycled::WISHES,
    recycled::SNUGGLES,
    recycled::AT_ITS_FEET,
    recycled::WHEW_AFTER,
];

/// Both hands and the mug at a place of its own.
fn with_mug(d: Does, m: &Moment, at: Place, share: f32) -> Does {
    let [l, r] = paws(m.ctx, at);
    d.arm(0, share, ROUND, Space::Chest, l).arm(1, share, ROUND, Space::Chest, r)
}
fn saves(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.35, 0.2);
    // It swings to one side, to the other, and stands.
    let swing = (t * 8.6).sin() * (1.0 - smooth(t / 1.4)) * smooth(t / 0.15);
    let phew = window(t, 1.35, 2.4, 0.25);
    let cup = (m.palms[0] + m.palms[1]) * 0.5;
    let face = Face { wide: 0.8 * k, jaw: 0.3 * k, sad: 0.2 * phew, pucker: 0.6 * phew, ..Face::default() }.brows(0.8 * k).blink(0.9 * window(t, 1.4, 1.9, 0.15)).smile(0.6 * phew);
    let by = vec3(0.065 * swing * -m.side, 0.045 * k, 0.05 * k);
    Does { head: 0.7, ..Does::at(m.you.lerp(cup, 1.0 - smooth((t - 1.75) / 0.2)), face) }
        .nudge(0, by)
        .nudge(1, by)
        .torso(j(6.0 * k - 3.0 * phew, 0.0, 6.0 * swing * m.side))
        .hips(-0.02 * swing * m.side, -0.022 * k, 0.0)
        .shrug(7.0 * k - 4.0 * phew)
}
fn slops(m: &Moment, w: f32, f: &mut Frame) {
    let at = (m.palms[0] + m.palms[1]) * 0.5 + vec3(0.0, 0.07, 0.0);
    f.fx.push(
        Fx::Emit(Emitter {
            now: m.t - 0.14,
            at: Anchor::At(at),
            born: Born::Circle(0.03),
            count: 5,
            life: [0.45, 0.7],
            vel: vec3(-0.22 * m.side, 0.85, 0.12),
            burst: [0.05, 0.2],
            pull: vec3(0.0, -3.4, 0.0),
            size: [0.016, 0.014, 0.010],
            color: [vec4(0.42, 0.24, 0.12, 0.95), vec4(0.42, 0.24, 0.12, 0.9), vec4(0.42, 0.24, 0.12, 0.0)],
            add: 0.0,
            dot: Dot::Soft,
            seed: 411,
            ..Emitter::default()
        })
        .faded(w),
    );
}
fn hides(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.45, 0.42);
    let peeps = window(t, 1.05, 2.2, 0.2);
    let face = Face { blink_l: 0.2 * up, blink_r: 0.2 * up, wide: 0.35 * peeps, ..Face::default() }.brows(0.75 * peeps).smile(0.5).ears(0.0, 0.6 * up * (1.0 - peeps), 0.4 * peeps);
    let at = below_mouth(m.ctx).to(at_mouth(m.ctx, 0.0), 0.75);
    with_mug(Does { head: 0.7, ..Does::at(m.you, face) }, m, at, up).gaze(j(9.0 * up, 0.0, m.side * 5.0 * peeps)).shrug(11.0 * up).torso(j(3.0 * up, 0.0, 0.0))
}
fn sips(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.45);
    let sip = window(t, 0.65, 1.75, 0.3);
    let ah = window(t, 2.2, 3.1, 0.22);
    // The whole time it looks at whoever that was.
    let face = Face { pucker: 0.6 * sip, brow_up_l: 0.8 * sip, jaw: 0.14 * ah, ..Face::default() }.blink(0.35 * up).blink(0.9 * window(t, 2.25, 2.75, 0.14)).smile(0.75 * ah);
    let at = below_mouth(m.ctx).to(at_mouth(m.ctx, 20.0 + 9.0 * sip), smooth(sip * 1.4));
    with_mug(Does { head: 0.55, ..Does::at(m.you, face) }, m, at, up).gaze(j(-4.0 * sip, 0.0, 0.0)).shrug(3.0 * up + 4.0 * window(t, 2.1, 2.6, 0.2) - 3.0 * ah)
}
fn hugs(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.95, 0.34);
    let face = Face { cheek_puff: 0.35 * k, squint: 0.4 * k, ..Face::default() }.smile(0.1).ears(0.45 * k, 0.0, 0.0).blink(blink_at(t, 1.2));
    let by = vec3(-m.side * 0.05, 0.035, -0.05) * k;
    // Turned away with it, the eyes stay.
    Does { head: 0.55, ..Does::at(m.you, face) }.nudge(0, by).nudge(1, by).torso(j(5.0 * k, -m.side * 17.0 * k, 0.0)).gaze(j(2.0 * k, m.side * 6.0 * k, m.side * 4.0 * k)).shrug(9.0 * k)
}
fn counts(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.0, 0.42);
    let sad = window(t, 0.95, 2.7, 0.25);
    let cup = (m.palms[0] + m.palms[1]) * 0.5;
    let up = smooth((t - 1.75) / 0.25);
    let face = Face { sad: 0.75 * sad, pucker: 0.35 * sad, squint: 0.3 * k * (1.0 - sad), ..Face::default() }.brows(0.4 * sad).ears(0.0, 0.7 * sad, 0.0);
    let at = rest(m.ctx).to(below_mouth(m.ctx), 0.45);
    with_mug(Does { head: 0.75, ..Does::at(cup.lerp(m.you, up), face) }, m, at, k).gaze(j(8.0 * k, 0.0, m.side * 7.0 * k)).torso(j(3.0 * k, 0.0, 0.0)).shrug(-3.0 * sad)
}
fn cools(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.2, 0.45);
    let blow = window(t, 0.7, 1.75, 0.16);
    let face = Face { pucker: 0.95 * blow, cheek_puff: 0.55 * blow, ..Face::default() }.blink(0.45 * k).smile(0.7 * smooth((t - 1.9) / 0.2));
    with_mug(Does { head: 0.6, ..Does::at(m.you.lerp((m.palms[0] + m.palms[1]) * 0.5, k), face) }, m, below_mouth(m.ctx), k).gaze(j(3.0 * k, 0.0, 0.0)).shrug(6.0 * window(t, 0.35, 0.8, 0.15) - 2.0 * blow)
}
