//! Runs right up to the glass, sniffs at you, bumps its nose on it, is delighted, and wants to play.
use super::kit::*;
use super::recycled;

const IDLE: f32 = 12.0;
const GAIT: Gait = Gait { step: 0.27, width: 0.5, lean: 14.0, arms: 34.0, air: 1.35, ..Gait::RUN };
const STEPS: u32 = 7;
const START: f32 = -0.89;
/// Where its nose is at the glass.
const NEAR: f32 = 2.5;
/// It ends turned toward the cards, so that the bent back and the tail behind it show.
const TURN: f32 = -36.0;
/// Wags a second: whole ones in the idle.
const WAGS: f32 = 26.0 / IDLE;
const BOOP: f32 = 2.12;
/// Two hops back: when each leaves, lands, and where it lands.
const HOPS: [(f32, f32, f32); 2] = [(2.62, 2.98, 1.31), (3.16, 3.54, 0.0)];

pub const ACT: Act = Act { id: "nose-boop", intro_len: 4.9, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: BOOP + 0.10, x: 0.0, low: 0.55, high: 1.85 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Playful, reactions: OWN };

fn mark(z: f32, turned: f32) -> Root {
    Root::at(vec3(-0.02 * turned, 0.0, z), -4.0 + (TURN + 4.0) * turned)
}
/// Close together, the left one ahead.
fn stance(ctx: &Ctx, z: f32, turned: f32) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(z, turned), 1.15, 9.0);
    [l.moved(0.06, 0.0, 0.0), r.moved(-0.07, 0.0, 6.0)]
}

/// Bent toward you over its own knees, head up, the tail low and awake behind it.
fn ready() -> Pose {
    let mut p = Pose {
        hips: vec3(0.0, -0.20, -0.14),
        pelvis: j(24.0, 0.0, 0.0),
        spine: j(14.0, 0.0, 0.0),
        chest: j(4.0, 0.0, 0.0),
        upper_chest: j(-2.0, 0.0, 0.0),
        neck: j(-10.0, 0.0, 4.0),
        head: j(-18.0, 0.0, 9.0),
        ..Pose::default()
    };
    let a = Arm { shrug: 9.0, reach: 8.0, fwd: 30.0, side: 14.0, elbow: 20.0, fingers: Fingers { spread: 0.5, ..fingers(0.2) }, ..Arm::default() };
    p = p.arms(a);
    // Against the bow: down and out to the side one sees, its tip already asking for a game.
    p.tail = Tail { lift: -10.0, ..Tail::counter(1.0) }.tip(26.0, 0.0).brisk(0.6);
    p
}
fn on_knees(ctx: &Ctx, hold: f32) -> [Hand; 2] {
    [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        hand(
            ctx,
            k,
            Space::Root,
            vec3(if k == 0 { -0.15 } else { 0.185 }, 0.545, if k == 0 { 0.235 } else { 0.15 }),
            vec3(s * 0.12, -0.6, 0.75),
            vec3(-s * 0.15, -0.75, -0.6),
            vec3(s * 0.9, 0.0, -0.4),
        )
        .held(hold)
    })
}
/// The tail of a happy dog: `k` strength, whole wags in a loop.
fn wag(phase: f32, k: f32) -> Tail {
    Tail::lash(phase, 118.0 * k)
}

fn path(t: f32) -> Root {
    let k = travel(t, START, walk_end(START, STEPS, &GAIT), 0.1, 0.3);
    Root::at(vec3(-0.1, 0.0, -3.0).lerp(vec3(0.0, 0.0, NEAR), k), 3.0 - 7.0 * k)
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx, NEAR, 0.0), path);
    f.root = w.root;
    f.feet = w.feet;
    // The hops back.
    let hop = |t: f32| {
        let (mut z, mut y, mut press, mut air) = (NEAR, 0.0, 0.0f32, 0.0f32);
        let turned = 0.25 * span(t, HOPS[0].0, HOPS[0].1) + 0.75 * span(t, HOPS[1].0, HOPS[1].1);
        for (up, down, to) in HOPS {
            let (h, p, _) = leap(t, up, down, 0.13, 0.22, 0.42);
            y += h;
            press = press.max(p);
            air = air.max(window(t, up - 0.03, down + 0.02, 0.1));
            z += (to - z) * span(t, up, down);
        }
        (z, y, press, air, turned)
    };
    let (z, y, _, air, turned) = hop(t);
    if t > HOPS[0].0 - 0.3 {
        f.root = mark(z, turned);
        f.root.pos.y = y;
        f.feet = stance(ctx, z, turned);
        for foot in &mut f.feet {
            foot.pos.y += y;
            foot.roll = 34.0 * air * smooth(y / 0.05);
        }
    }
    f.pose = overlap(t, Lag::default(), |t| {
        let (_, _, press, air, _) = hop(t);
        let mut stop = stand::relaxed();
        stop.hips = vec3(0.0, -0.08, -0.05);
        let run = Arm { fwd: 4.0, side: 12.0, elbow: 62.0, twist: 14.0, fingers: fingers(0.45), ..Arm::default() };
        stop = stop.arms(run);
        // It leans to the glass from the waist.
        let mut close = ready();
        close.hips = vec3(0.0, -0.10, -0.10);
        close.arm_l = Arm { fwd: -22.0, side: 20.0, elbow: 38.0, ..close.arm_l };
        close.arm_r = close.arm_l;
        let mut boop = close;
        boop.hips.z += 0.075;
        boop.neck.pitch += 9.0;
        boop.head.pitch += 2.0;
        let mut away = close.torso(j(-15.0, 0.0, 0.0));
        away.hips.z -= 0.06;
        away.neck.pitch = -2.0;
        away.head.pitch = 6.0;
        let end = walk_end(START, STEPS, &GAIT);
        let mut p = track(
            t,
            &[
                (end - 0.25, stop, Ease::Hold),
                (end + 0.22, close, Ease::Over(0.10)),
                (BOOP - 0.16, close.torso(j(-3.0, 0.0, 0.0)), Ease::InOut),
                (BOOP, boop, Ease::InOut),
                (BOOP + 0.17, away, Ease::InOut),
                (BOOP + 0.5, ready(), Ease::InOut),
            ],
        );
        p += walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx, NEAR, 0.0), path).pose;
        // It looks you over: one side, the other side, sniffing.
        let tilt = track(
            t,
            &[
                (1.15, 0.0, Ease::Hold),
                (1.36, 1.0, Ease::InOut),
                (1.58, 1.0, Ease::InOut),
                (1.78, -1.0, Ease::InOut),
                (1.96, -0.9, Ease::InOut),
                (2.06, 0.0, Ease::InOut),
            ],
        );
        p.head += j(0.0, 7.0, 13.0) * tilt;
        p.neck += j(0.0, 6.0, 5.0) * tilt;
        p.hips.x += 0.035 * tilt;
        let sniff = window(t, 1.4, 2.02, 0.1) * (t * 38.0).sin();
        p.head.pitch += 1.6 * sniff;
        // The hops: press, arms thrown up, spine long in the air.
        p.hips.y -= 0.13 * press;
        p = p.torso(j(10.0 * press - 16.0 * air, 0.0, 0.0));
        for a in [&mut p.arm_l, &mut p.arm_r] {
            a.fwd += 26.0 * air - 12.0 * press;
            a.side += 34.0 * air;
            a.elbow += 40.0 * air;
        }
        // Down on the last one and the whole back half wiggles.
        let wiggle = window(t, 3.72, 4.75, 0.2);
        let s = ((t - 3.72) * 3.1 * std::f32::consts::TAU).sin() * wiggle;
        p.hips += vec3(0.03 * s, -0.07 * wiggle, -0.02 * wiggle);
        p.pelvis += j(4.0 * wiggle, 0.0, -7.0 * s);
        p = p.torso(j(9.0 * wiggle, 0.0, 6.5 * s)).gaze(j(-10.0 * wiggle, 0.0, 0.0));
        let glad = Ease::InOut.over(t, BOOP + 0.1, BOOP + 0.4);
        // Kept low while it hops backwards: up there it would fly over the head.
        p.tail = p.tail.mix(Tail::trails(-0.4), window(t, 2.3, 3.95, 0.35));
        p.tail += wag((t - 4.9) * WAGS, glad * (1.0 - 0.8 * Ease::InOut.over(t, 4.2, 4.9)));
        p
    });
    f.hands = on_knees(ctx, Ease::InOut.over(t, 3.6, 3.95));
    f.hand_space = [Space::Root; 2];
    let glad = smooth((t - BOOP - 0.2) / 0.25);
    f.face = Face {
        wide: 0.55 * window(t, 1.05, BOOP - 0.05, 0.2) + 0.25 * glad,
        pupils: 0.8,
        jaw: 0.35 * glad,
        nose_snarl: 0.25 * window(t, 1.4, 2.02, 0.1) * (0.5 + 0.5 * (t * 38.0).sin()),
        tongue_out: 0.0,
        ..Face::default()
    };
    f.face = f.face.grin(0.75 * glad).brows(0.4 * glad).blink(window(t, BOOP - 0.05, BOOP + 0.17, 0.05)).blink(blink_at(t, 1.62)).blink(blink_at(t, 3.6));
    f.face = f.face.ears(0.25 * window(t, BOOP - 0.03, BOOP + 0.3, 0.06), 0.0, 0.35 * window(t, 1.1, 2.1, 0.15) + 0.3 * glad);
    breathe(&mut f.pose, &mut f.face, window(t, 3.4, 4.9, 0.4), 1.2);
    f.look = Look { at: vec3(0.05, ctx.body.eyes - 0.12, 7.0), eyes: 1.0, head: 0.7, body: 0.0, ..Look::default() };
    // The nose on the glass: rings from where it touched.
    let since = t - BOOP;
    if since > 0.0 && since < 0.8 {
        let nose = ctx.place(&intro(BOOP, ctx), Part::Mouth) + Vec3::Y * 0.02;
        for (k, late) in [0.0, 0.12].into_iter().enumerate() {
            let x = span(since - late, 0.0, 0.34);
            if x > 0.0 {
                f.fx.push(Fx::Ground(Decal {
                    at: nose,
                    radius: 0.02 + 0.085 * Ease::Out.at(x),
                    color: vec4(0.5, 1.2, 0.85, 0.55 * (1.0 - x)),
                    mark: Mark::Ring,
                    upright: true,
                    line: 0.7 - 0.2 * k as f32,
                    ..Decal::default()
                }));
            }
        }
    }
    f.fx.push(Fx::dust(vec3(0.0, 0.0, HOPS[0].2), t - HOPS[0].1, 0.45, 3));
    f.fx.push(Fx::dust(Vec3::ZERO, t - HOPS[1].1, 0.6, 5));
    // The camera keeps the face in the picture while it is at the glass.
    let at_glass = Ease::InOut.over(t, 0.45, 1.1) * (1.0 - Ease::InOut.over(t, 2.6, 3.5));
    f.camera.target.y += 0.42 * at_glass;
    f.camera.pitch -= 3.0 * at_glass;
    let far = 1.0 - smooth(t / 0.45);
    f.skin.opacity = 1.0 - far;
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark(0.0, 1.0);
    f.feet = stance(ctx, 0.0, 1.0);
    // When it can wait no longer it is up on its toes, paws before the chest, bounces twice, and folds again.
    let up = |t: f32| Ease::InOut.over(t, 7.25, 7.7) * (1.0 - Ease::InOut.over(t, 8.75, 9.35));
    let bounce = |t: f32| window(t, 7.62, 8.02, 0.17) + window(t, 8.1, 8.5, 0.17);
    let dip = |t: f32| window(t, 6.9, 7.4, 0.24) + 0.8 * window(t, 7.92, 8.2, 0.12) + 0.8 * window(t, 8.42, 8.8, 0.16);
    let side = [(0.0, 1.0), (3.1, 1.0), (3.6, -1.0), (6.9, -1.0), (7.4, 0.2), (8.6, 0.3), (9.2, 1.0)];
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = ready();
        // The head tips to one side, then to the other.
        let k = track(t, &side.map(|(at, v)| (at, v, Ease::InOut)));
        p.neck.lean = 4.0 * k;
        p.head.lean = 10.0 * k;
        p.head.yaw = 3.0 * k;
        p.hips.x += 0.014 * wave(t, IDLE, 3, 0.1);
        let u = up(t);
        // (Up on its feet for joy, and for as long as that lasts the tail is up with it.)
        p.tail = p.tail.mix(Tail::raised(0.8), 0.7 * u);
        p.hips += vec3(0.0, 0.115, 0.115) * u;
        p.pelvis.pitch -= 16.0 * u;
        p = p.torso(j(-13.0, 0.0, 0.0) * u);
        p.neck.pitch += 9.0 * u;
        p.head.pitch += 11.0 * u;
        let paw = Arm { shrug: 14.0, reach: 0.0, fwd: 34.0, side: 13.0, twist: -8.0, elbow: 112.0, wrist: 46.0, fingers: fingers(0.4), ..Arm::default() };
        p.arm_l = p.arm_l.mix(paw, u);
        p.arm_r = p.arm_r.mix(paw, u);
        p.hips.y += 0.075 * bounce(t) - 0.05 * dip(t);
        p = p.torso(j(-4.0 * bounce(t) + 6.0 * dip(t), 0.0, 1.5 * wave(t, IDLE, 3, 0.2)));
        // Wags in bouts, never quite still.
        let bout = 0.2 + 0.5 * window(t, 1.0, 3.4, 0.6) + 0.72 * window(t, 6.6, 10.4, 0.7);
        p.tail += wag(t * WAGS, bout);
        p.pelvis.lean += 1.6 * bout * (t * WAGS * std::f32::consts::TAU - 0.4).sin();
        p
    });
    drift(&mut f.pose, t, IDLE, 41, 0.8);
    for foot in &mut f.feet {
        foot.roll = 26.0 * bounce(t);
    }
    f.hands = on_knees(ctx, 1.0 - Ease::InOut.over(t, 7.2, 7.5) * (1.0 - Ease::InOut.over(t, 8.95, 9.35)));
    f.hand_space = [Space::Root; 2];
    let eager = window(t, 6.8, 9.4, 0.4);
    f.face = Face { wide: 0.2 + 0.2 * eager, pupils: 0.7, jaw: 0.22 + 0.2 * eager, ..Face::default() }
        .grin(0.6 + 0.25 * eager)
        .brows(0.35)
        .blink(blinks(t, IDLE, 4, 13))
        .ears(0.0, 0.0, 0.15 + 0.25 * eager);
    f.face.ear_back_l += 0.3 * window(t, 4.9, 5.2, 0.11);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 6), 1.1);
    f.look.head = 0.6;
    let you = vec3(0.05, ctx.body.eyes - 0.12, 7.0);
    let at = glances(t, IDLE, &[(0.0, you), (4.6, page(ctx)), (6.0, you)]);
    toward_pointer(ctx, &mut f, at, 0.7);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("play-bow", &[], Arms::None, 2.4, bows),
    Reaction::click("nips-at-you", &[Spot::Head, Spot::Nose, Spot::Chest, Spot::HandL, Spot::HandR, Spot::EarL, Spot::EarR], Arms::None, 1.9, nips),
    Reaction::click("foot-thumps", &[Spot::Head, Spot::EarL, Spot::EarR, Spot::Back, Spot::ShoulderL, Spot::ShoulderR], Arms::None, 2.6, thumps),
    Reaction::click("after-its-tail", &[Spot::Tail, Spot::Back], Arms::None, 2.4, after_its_tail),
    Reaction::click("barks-at-you", &[], Arms::None, 1.9, barks),
    Reaction::pulled("gives-its-paw", &[], Arms::Any, 2.6, gives_its_paw),
    Reaction::pulled("tugs-back", &[], Arms::None, 2.2, tugs_back),
    Reaction::pulled("shakes-all-over", &[], Arms::None, 2.2, shakes_all_over),
    Reaction::pulled("play-bow", &[Spot::Tail, Spot::Back, Spot::Chest], Arms::None, 2.4, bows),
    // Shared ones.
    recycled::HIC,
    recycled::ACHOO,
    recycled::QUICK_TOES,
    recycled::THE_SPOT,
    recycled::WHEW_AFTER,
];

fn wags(t: f32, k: f32) -> Tail {
    crate::touch::own::wag(t, 1.25 * k)
}
fn bows(m: &Moment) -> Does {
    let t = m.t;
    let down = window(t, 0.10, 1.55, 0.28);
    let hop = window(t, 1.55, 1.95, 0.16);
    let face = Face { wide: 0.3 * down, pupils: 0.8, jaw: 0.3, ..Face::default() }.grin(0.85).brows(0.5 * down).ears(0.0, 0.0, 0.6);
    let wiggle = (t * 16.0).sin() * down;
    let mut d = Does::at(m.you, face)
        .hips(0.012 * wiggle, 0.055 * down + 0.03 * hop, -0.085 * down)
        .torso(j(27.0 * down - 8.0 * hop, 0.0, 2.0 * wiggle))
        .gaze(j(-31.0 * down + 3.0 * hop, 0.0, 6.0 * m.side * down))
        .tail(wags(t, 1.0));
    d.add.pelvis.pitch += 13.0 * down;
    d
}
fn nips(m: &Moment) -> Does {
    let t = m.t;
    let snap = |a: f32| track(t, &[(a - 0.16, 0.0, Ease::Hold), (a - 0.05, -0.35, Ease::InOut), (a + 0.09, 1.0, Ease::InOut), (a + 0.34, 0.0, Ease::InOut)]);
    let go = snap(0.42) + snap(0.95);
    let open = window(t, 0.26, 0.52, 0.10) + window(t, 0.79, 1.05, 0.10);
    let face = Face { jaw: 0.75 * open, squint: 0.35 * go.max(0.0), pupils: 0.8, ..Face::default() }.grin(0.7 * (1.0 - 0.5 * open)).ears(0.35 * go.max(0.0), 0.0, 0.4);
    Does { head: 0.85, ..Does::at(m.you, face) }
        .torso(j(6.0 * go, 0.0, 0.0))
        .gaze(j(-7.0 * go, 0.0, m.side * 7.0 * go))
        .hips(0.0, 0.0, 0.03 * go)
        .tail(wags(t, 0.9))
}
fn thumps(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.15, 2.05, 0.3);
    // The foot of that side has a life of its own.
    let beat = 0.5 - 0.5 * (t * 27.0).cos();
    let face = Face { tongue_out: 0.35 * k, jaw: 0.22 * k, ..Face::default() }.blink(0.95 * window(t, 0.2, 1.9, 0.2)).smile(0.9).ears(0.1, 0.6 * k, 0.0);
    let mut d = Does::at(m.you, face)
        .gaze(j(-9.0 * k, 0.0, m.side * 17.0 * k))
        .torso(j(0.0, 0.0, m.side * 6.0 * k))
        .hips(-m.side * 0.02 * k, 0.0, 0.0)
        .tail(wags(t, 0.6 * k));
    d.toes[usize::from(m.side > 0.0)] = 15.0 * beat * k;
    d
}
fn after_its_tail(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.75, 0.36);
    let snap = window(t, 0.75, 1.0, 0.11) + window(t, 1.12, 1.37, 0.11);
    let behind = m.root.point(vec3(m.side * 0.75, 0.75, -0.55));
    let face = Face { jaw: 0.55 * snap, pupils: 0.8, wide: 0.3 * k, ..Face::default() }.grin(0.7).ears(0.0, 0.0, 0.5);
    Does { head: 0.9, ..Does::at(m.you.lerp(behind, k), face) }
        .torso(j(0.0, m.side * (17.0 + 5.0 * snap) * k, m.side * 5.0 * k))
        .gaze(j(0.0, m.side * (10.0 + 8.0 * snap) * k, 0.0))
        .tail(Tail { sway: -m.side * 26.0 * k, ..Tail::default() } + wags(t, 0.7 * (1.0 - k)))
}
fn barks(m: &Moment) -> Does {
    let t = m.t;
    let b = window(t, 0.30, 0.52, 0.09) + window(t, 0.72, 0.94, 0.09);
    let dip = window(t, 0.05, 0.34, 0.13) + 0.6 * window(t, 0.50, 0.75, 0.12);
    let face = Face { jaw: 0.65 * b, pupils: 0.7, ..Face::default() }.grin(0.6).brows(0.4 * b).ears(0.0, 0.0, 0.7 * b);
    Does::at(m.you, face)
        .hips(0.0, 0.03 * b - 0.025 * dip, 0.02 * b)
        .torso(j(5.0 * dip - 5.0 * b, 0.0, 0.0))
        .gaze(j(5.0 * dip - 11.0 * b, 0.0, m.side * 5.0 * smooth((t - 1.0) / 0.3)))
        .tail(wags(t, 1.0))
}
fn gives_its_paw(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.15, 0.42);
    let shake = 0.022 * ((t - 0.7) * 13.0).sin() * window(t, 0.75, 1.75, 0.2);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.12, 0.02 + shake, 0.42), vec3(-s * 0.1, 0.25, 1.0), vec3(0.0, -1.0, 0.25), vec3(s * 0.6, -1.0, 0.0));
    let face = Face { pupils: 0.9, wide: 0.25, jaw: 0.2, ..Face::default() }.grin(0.6).brows(0.6).ears(0.0, 0.25, 0.0);
    Does::at(m.you, face).arm(a, up, fingers(0.45), Space::Chest, goal).gaze(j(0.0, 0.0, -s * 11.0 * up)).torso(j(0.0, -s * 4.0 * up, 0.0)).tail(wags(t, 0.8))
}
fn tugs_back(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.7, 0.3);
    let to = (t * 15.0).sin() * window(t, 0.3, 1.5, 0.25);
    let face = Face { squint: 0.6 * k, nose_snarl: 0.25 * k, pupils: 0.7, ..Face::default() }.grin(0.95 * k).ears(0.5 * k, 0.0, 0.0);
    Does::at(m.you, face)
        .hips(0.0, -0.025 * k, -0.05 * k)
        .torso(j(5.0 * k, 5.0 * to, 0.0))
        .gaze(j(-6.0 * k, 13.0 * to, 5.0 * to))
        .tail(wags(t, 1.1))
}
fn shakes_all_over(m: &Moment) -> Does {
    let t = m.t;
    let wave = |late: f32, a: f32, b: f32| ((t - late) * 21.0).sin() * window(t, a, b, 0.2);
    let k = window(t, 0.1, 1.4, 0.2);
    let face = Face { jaw: 0.15, ..Face::default() }.blink(window(t, 0.08, 1.3, 0.12)).grin(0.6 * smooth((t - 1.35) / 0.15)).ears(0.4 * k, 0.4 * k, 0.6 * smooth((t - 1.35) / 0.15));
    // From the nose to the tail.
    let mut d = Does::at(m.you, face)
        .gaze(j(8.0 * k, 17.0 * wave(0.0, 0.12, 0.9), 0.0))
        .torso(j(3.0 * k, 9.0 * wave(0.07, 0.25, 1.15), 0.0))
        .shrug(6.0 * k)
        .tail(Tail { side: 10.0 * wave(0.17, 0.45, 1.45), ..Tail::default() }.tip(0.0, 60.0 * wave(0.26, 0.6, 1.7)));
    d.add.pelvis.yaw += 5.0 * wave(0.13, 0.4, 1.3);
    d
}
