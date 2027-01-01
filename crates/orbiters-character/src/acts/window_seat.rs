//! A card of the interface slides out behind it and nudges it. It pats the thing, hops on, the card sinks and rocks,
//! and then this is the best seat in the house.
use super::kit::*;
use super::recycled;

const IDLE: f32 = 16.0;
/// The card arrives; the hand pats it; the hop: feet leave, seat meets card.
const BUMP: f32 = 1.72;
const PAT: f32 = 2.42;
const UP: f32 = 3.02;
const DOWN: f32 = 3.30;
/// How far the card gives under it.
const GIVES: f32 = 0.075;
const TURN: f32 = -42.0;
/// Where it stands before it sits, and the card's middle.
const FRONT: f32 = 0.20;
const GAIT: Gait = Gait { step: 0.51, arms: 21.0, ..Gait::HAPPY };
const STEPS: u32 = 4;
const START: f32 = -0.86;

pub const ACT: Act = Act { id: "window-seat", intro_len: 5.7, idle_len: IDLE, echo: 0.0, crossfade: 0.9, brings: Brings::Nothing, still: Still { at: 6.7, x: 0.05, low: 0.15, high: 2.0 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Easy, reactions: OWN };

fn stand_at() -> Root {
    Root::at(vec3(0.05, 0.0, FRONT), -8.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&stand_at(), 1.0, 8.0);
    [l.moved(0.05, 0.0, -4.0), r]
}
fn seated() -> Root {
    Root::at(vec3(0.03, 0.0, 0.0), TURN)
}

/// The card: its top's middle, its roll toward +x, its pitch.
#[derive(Clone, Copy)]
struct Card {
    at: Vec3,
    roll: f32,
}
/// Its top while it carries: high enough for the legs to dangle.
fn low(ctx: &Ctx) -> f32 {
    0.585 + ctx.shin_longer()
}
/// What the tail lies on.
fn seat(ctx: &Ctx, c: Card) -> crate::tail::Block {
    crate::tail::Block { mid: c.at - Vec3::Y * 0.018, half: vec3(0.28 * ctx.girth(), 0.018, 0.14), yaw: TURN, round: 0.010 }
}
fn card_props(ctx: &Ctx, c: Card, light: f32) -> Vec<Prop> {
    let (w, d, h) = (0.56 * ctx.girth(), 0.28, 0.036);
    let body = vec3(0.020, 0.024, 0.027);
    let green = vec3(0.03, 0.85, 0.36) * light;
    let q = Quat::from_rotation_y(TURN.to_radians()) * Quat::from_rotation_z(-c.roll.to_radians());
    let put = |p: Vec3, s: Vec3| Prop::new(Solid::Box, c.at + q * (p - Vec3::Y * h * 0.5), s).turned(TURN, 0.0, c.roll);
    vec![
        put(Vec3::ZERO, vec3(w, h, d)).color(body).metal(0.1, 0.55),
        // The lit line of a chosen card, all round its edge.
        put(vec3(0.0, 0.0, d * 0.5), vec3(w + 0.006, 0.008, 0.006)).glowing(green),
        put(vec3(0.0, 0.0, -d * 0.5), vec3(w + 0.006, 0.008, 0.006)).glowing(green),
        put(vec3(w * 0.5, 0.0, 0.0), vec3(0.006, 0.008, d)).glowing(green),
        put(vec3(-w * 0.5, 0.0, 0.0), vec3(0.006, 0.008, d)).glowing(green),
    ]
}
fn card(ctx: &Ctx, t: f32) -> Card {
    // Out from behind the page, past its place, back into it.
    let x = track(
        t,
        &[(0.75, -2.5, Ease::Hold), (BUMP, 0.02, Ease::Out), (BUMP + 0.4, -0.07, Ease::InOut), (PAT + 0.4, -0.07, Ease::Hold), (UP, 0.03, Ease::InOut)],
    );
    let loaded = spring(t - DOWN, 1.05, 0.20);
    let pats = 0.028 * wobble(t - PAT, 1.9, 0.22) + 0.028 * wobble(t - PAT - 0.26, 1.9, 0.22);
    let y = low(ctx) + GIVES - GIVES * loaded - pats * (1.0 - smooth((t - UP) / 0.2)) + 0.008 * (t * 2.2).sin() * (1.0 - smooth((t - 4.6) / 0.8));
    let roll = -9.0 * window(t, 0.9, BUMP, 0.3) + 6.0 * wobble(t - BUMP, 1.3, 0.25) * (1.0 - smooth((t - DOWN) / 0.2)) + 10.0 * wobble(t - DOWN, 0.95, 0.17);
    Card { at: vec3(x, y, -0.015), roll }
}
fn card_idle(ctx: &Ctx, t: f32) -> Card {
    Card { at: vec3(0.03, low(ctx) + 0.007 * wave(t, IDLE, 3, 0.0), -0.015), roll: 1.1 * wave(t, IDLE, 2, 0.2) }
}

/// Hips on the card: what the hips' offset is when its top is at `y`.
fn on(ctx: &Ctx, y: f32) -> f32 {
    y + ctx.seat() - 1.0
}
/// Sitting: arms straight at its sides, shoulders up to the ears, head tipped.
fn sitting(ctx: &Ctx) -> Pose {
    let mut p = Pose {
        hips: vec3(0.0, on(ctx, low(ctx)), -0.01),
        pelvis: j(-5.0, 0.0, 0.0),
        spine: j(4.0, 0.0, 2.0),
        chest: j(3.0, 6.0, 2.0),
        upper_chest: j(3.0, 5.0, 1.0),
        neck: j(2.0, 5.0, 0.0),
        head: j(-3.0, 6.0, 7.0),
        ..Pose::default()
    };
    let a = Arm { shrug: 17.0, reach: 4.0, fwd: 2.0, side: 16.0, elbow: 6.0, fingers: Fingers { thumb: 0.3, spread: 0.2, ..fingers(0.42) }, ..Arm::default() };
    p = p.arms(a);
    let side = ctx.lap(81.0);
    p.leg_l = Leg { fwd: 82.0, side, out: 0.0, knee: 78.0, foot: -14.0 };
    p.leg_r = Leg { fwd: 80.0, side, out: 0.0, knee: 82.0, foot: -14.0 };
    p.tail = Tail::over_edge(-1.0);
    p
}
/// Hands on the card's edge beside the hips, and beside thighs that are thick and so lie apart: never in them.
fn gripping(ctx: &Ctx, hold: f32) -> [Hand; 2] {
    // (As far ahead of the hips as the fingers get.)
    let out = 0.2 * ctx.lap(81.0).max(0.0).to_radians().tan();
    [0, 1].map(|k| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let mut h = hand(ctx, k, Space::Hips, vec3(s * 0.185, -0.115, 0.055), vec3(s * 0.25, -0.35, 0.9), vec3(0.0, -1.0, -0.3), vec3(s, 0.0, -0.7)).held(hold);
        h.pos.x += s * out;
        h
    })
}
/// Legs swinging by turns; `x` in swings.
fn swing(p: &mut Pose, x: f32, k: f32) {
    let s = (x * std::f32::consts::TAU).sin();
    let late = ((x - 0.12) * std::f32::consts::TAU).sin();
    p.leg_l.knee -= 17.0 * s * k;
    p.leg_r.knee += 17.0 * s * k;
    p.leg_l.foot += 9.0 * late * k;
    p.leg_r.foot -= 9.0 * late * k;
}
const SWINGS: f32 = 14.0;

fn path(t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    Root { pos: vec3(-0.14, 0.0, -2.15).lerp(stand_at().pos, k), ..stand_at() }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    let c = card(ctx, t);
    let sat = Ease::InOut.over(t, UP - 0.04, DOWN);
    f.root = w.root.mix(seated(), sat);
    f.feet = w.feet;
    // Feet leave the ground, and from there on the legs hang.
    let off = Ease::InOut.over(t, UP, UP + 0.20);
    for foot in &mut f.feet {
        foot.roll += 34.0 * Ease::In.over(t, UP - 0.12, UP);
        foot.pos.y += 0.16 * Ease::In.over(t, UP, UP + 0.2);
        foot.hold = 1.0 - off;
    }
    let press = window(t, UP - 0.36, UP + 0.02, 0.17);
    let body = |t: f32| {
        let c = card(ctx, t);
        let mut easy = stand::relaxed();
        easy.tail = Tail::hangs(0.7);
        easy = easy.gaze(j(-3.0, 0.0, 3.0));
        // The nudge: hips go with it, the head stays behind, arms come up a little.
        let mut hit = easy;
        hit.hips += vec3(0.055, -0.02, 0.05);
        hit = hit.torso(j(-7.0, 0.0, -11.0)).gaze(j(0.0, 0.0, 9.0));
        hit.arm_l = Arm { shrug: 12.0, fwd: 24.0, side: 34.0, elbow: 58.0, fingers: Fingers::OPEN, ..Arm::default() };
        hit.arm_r = Arm { shrug: 12.0, fwd: 12.0, side: 40.0, elbow: 48.0, fingers: Fingers::OPEN, ..Arm::default() };
        hit.tail = Tail::counter(1.0);
        // What have we here? Turned over the left shoulder to look down at it.
        let mut look = easy + stand::shift(0.7);
        look.hips.z += 0.03;
        look = look.torso(j(5.0, -26.0, -4.0));
        look.neck = j(10.0, -20.0, 0.0);
        look.head = j(14.0, -20.0, -4.0);
        let mut load = easy;
        load.hips = vec3(0.0, -0.10, -0.06);
        load = load.torso(j(20.0, 0.0, 0.0)).gaze(j(-14.0, 0.0, 0.0));
        load.arm_l = Arm { fwd: -34.0, side: 18.0, elbow: 20.0, fingers: Fingers::RELAXED, ..Arm::default() };
        load.arm_r = load.arm_l;
        let mut fly = sitting(ctx);
        fly.hips.y = -0.14;
        fly = fly.torso(j(6.0, 0.0, 0.0));
        fly.arm_l = Arm { shrug: 10.0, fwd: 40.0, side: 44.0, elbow: 30.0, fingers: Fingers::OPEN, ..Arm::default() };
        fly.arm_r = fly.arm_l;
        fly.tail = Tail::trails(0.0);
        fly.leg_l.fwd = 58.0;
        fly.leg_r.fwd = 50.0;
        // The seat gives way.
        let mut whoa = sitting(ctx);
        whoa = whoa.torso(j(-9.0, 0.0, 0.0)).gaze(j(5.0, 0.0, 0.0));
        whoa.arm_l = Arm { shrug: 16.0, fwd: 46.0, side: 70.0, elbow: 34.0, wrist: -18.0, fingers: Fingers::OPEN, ..Arm::default() };
        whoa.arm_r = Arm { shrug: 16.0, fwd: 14.0, side: 84.0, elbow: 40.0, wrist: -18.0, fingers: Fingers::OPEN, ..Arm::default() };
        whoa.tail = Tail::counter(-1.0);
        whoa.leg_l.knee = 34.0;
        whoa.leg_r.knee = 46.0;
        let mut p = track(
            t,
            &[
                (BUMP - 0.03, easy, Ease::Hold),
                (BUMP + 0.15, hit, Ease::InOut),
                (BUMP + 0.5, look, Ease::InOut),
                (UP - 0.32, look, Ease::Hold),
                (UP - 0.07, load, Ease::InOut),
                (UP + 0.13, fly, Ease::InOut),
                (DOWN + 0.14, whoa, Ease::InOut),
                (DOWN + 0.55, whoa, Ease::Hold),
                (DOWN + 1.15, sitting(ctx), Ease::InOut),
            ],
        );
        p += walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        // On the card the hips are where the card is; the trunk keeps upright against its rocking.
        let on_it = Ease::InOut.over(t, DOWN - 0.06, DOWN + 0.02);
        p.hips.y += (on(ctx, c.at.y) - p.hips.y) * on_it;
        p.pelvis.lean += c.roll * on_it;
        p = p.torso(j(0.0, 0.0, -1.5 * c.roll) * on_it).gaze(j(0.0, 0.0, 0.5 * c.roll) * on_it);
        let flap = window(t, DOWN + 0.02, DOWN + 0.95, 0.2) * c.roll;
        p.arm_l.side += 3.0 * flap;
        p.arm_r.side -= 3.0 * flap;
        // Relief: the shoulders come down, then up again for fun.
        p = p.torso(j(5.0, 0.0, 0.0) * window(t, DOWN + 0.95, DOWN + 1.75, 0.35));
        swing(&mut p, (t - 5.7) * SWINGS / IDLE, Ease::InOut.over(t, 4.5, 5.6) * 1.03);
        p
    };
    f.pose = overlap(t, Lag::default(), body);
    // The left hand pats the card: twice, flat.
    let pat = window(t, PAT - 0.26, PAT + 0.44, 0.2);
    let clap = 0.045 * (window(t, PAT - 0.24, PAT + 0.0, 0.1) + window(t, PAT + 0.06, PAT + 0.26, 0.09));
    let grips = gripping(ctx, Ease::InOut.over(t, DOWN + 0.62, DOWN + 1.05));
    if t < UP {
        f.hands[0] = Hand {
            hold: pat,
            pos: vec3(c.at.x - 0.155 * ctx.girth(), c.at.y + 0.022 + clap, 0.03),
            turn: 0.9,
            fingers: vec3(-0.7, 0.05, -0.7),
            palm: vec3(0.0, -1.0, 0.0),
            elbow_out: 0.0,
        };
        f.hand_space[0] = Space::Stage;
    } else {
        f.hands = grips;
    }
    let you = you(ctx);
    let thing = vec3(-0.5, 0.55, 0.1);
    f.look = Look {
        at: track(
            t,
            &[
                (BUMP + 0.1, you, Ease::Hold),
                (BUMP + 0.28, thing, Ease::InOut),
                (PAT + 0.36, thing, Ease::Hold),
                (PAT + 0.5, you, Ease::InOut),
                (DOWN, you, Ease::Hold),
                (DOWN + 0.12, vec3(-0.6, 0.0, 1.2), Ease::InOut),
                (DOWN + 0.62, vec3(-0.6, 0.0, 1.2), Ease::Hold),
                (DOWN + 0.8, you, Ease::InOut),
            ],
        ),
        eyes: 1.0,
        head: 0.65 - 0.3 * window(t, BUMP + 0.2, PAT + 0.4, 0.15),
        body: 0.0,
        ..Look::default()
    };
    let fright = window(t, BUMP, BUMP + 0.6, 0.08) + window(t, DOWN, DOWN + 0.75, 0.08);
    let glad = Ease::InOut.over(t, DOWN + 0.72, DOWN + 1.0);
    f.face = Face {
        wide: 0.8 * fright,
        pupils: -0.3 * fright,
        jaw: 0.4 * window(t, DOWN, DOWN + 0.75, 0.08) + 0.15 * window(t, BUMP, BUMP + 0.4, 0.08),
        ..Face::default()
    }
    .smile(0.5 * window(t, PAT, 7.0, 0.3))
    .grin(0.75 * glad * (1.0 - 0.6 * smooth((t - 5.0) / 0.7)))
    .brows(0.5 * fright + 0.3 * glad);
    f.face = f.face.ears(0.25 * fright, 0.0, 0.2 * glad).blink(blink_at(t, 0.7).max(blink_at(t, PAT + 0.4)).max(blink_at(t, DOWN + 0.72))).blink(0.0 * press);
    breathe(&mut f.pose, &mut f.face, window(t, DOWN + 0.7, DOWN + 1.8, 0.4), 1.4);
    f.props = card_props(ctx, c, 0.55 + 0.6 * window(t, BUMP - 0.05, BUMP + 0.4, 0.1) + 0.5 * window(t, DOWN, DOWN + 0.5, 0.1));
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = seated();
    let c = card_idle(ctx, t);
    for foot in &mut f.feet {
        foot.hold = 0.0;
    }
    // It bends over to see its own feet dangle; later it stretches both legs and wiggles the toes.
    let under = |t: f32| window(t, 5.0, 7.4, 0.6);
    let kick = |t: f32| Ease::InOut.over(t, 10.6, 11.1) * (1.0 - Ease::InOut.over(t, 12.5, 13.2));
    f.pose = overlap(t, Lag::default(), |t| {
        let c = card_idle(ctx, t);
        let mut p = sitting(ctx);
        p.hips.y = on(ctx, c.at.y);
        p.pelvis.lean += c.roll;
        p = p.torso(j(17.0 * under(t) - 9.0 * kick(t), 0.0, -1.5 * c.roll)).gaze(j(16.0 * under(t) - 2.0 * kick(t), 0.0, 6.0 * under(t) - 9.0 * kick(t)));
        let easy = 0.85 + 0.3 * wave(t, IDLE, 1, 0.1);
        swing(&mut p, t * SWINGS / IDLE, easy * (1.0 - kick(t)));
        let k = kick(t);
        let toes = (t * 9.0).sin() * window(t, 11.0, 12.6, 0.3);
        p.leg_l.knee += (22.0 - p.leg_l.knee) * k;
        p.leg_r.knee += (26.0 - p.leg_r.knee) * k;
        p.leg_l.foot += (16.0 + 15.0 * toes) * k;
        p.leg_r.foot += (16.0 - 15.0 * toes) * k;
        // It swings with the legs, behind them, over the edge; up against the trunk that bends down; and is glad with the toes.
        let x = t * SWINGS / IDLE;
        let at = |x: f32| (x * std::f32::consts::TAU).sin();
        p.tail += Tail { side: -6.0 * at(x), lift: 14.0 * under(t), ..Tail::default() }.tip(0.0, -22.0 * at(x - 0.2)) + Tail::lash(t * 1.6, 34.0 * window(t, 11.0, 12.7, 0.3));
        p
    });
    drift(&mut f.pose, t, IDLE, 71, 0.9);
    f.hands = gripping(ctx, 1.0);
    f.face = Face::default().smile(0.7).grin(0.55 * kick(t)).brows(0.2 + 0.4 * under(t)).blink(blinks(t, IDLE, 5, 37)).ears(0.0, 0.0, 0.2 * under(t));
    f.face.ear_back_r = 0.3 * window(t, 8.6, 8.9, 0.11);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.1);
    let you = you(ctx);
    let feet = vec3(-0.35, 0.15, 0.5);
    let at = glances(t, IDLE, &[(0.0, you), (3.2, page(ctx)), (4.9, feet), (7.0, you), (10.7, feet), (12.4, you)]);
    f.look.head = 0.6 - 0.3 * under(t);
    toward_pointer(ctx, &mut f, at, 0.3);
    f.props = card_props(ctx, c, 0.5);
    f.tail_meets = Some(seat(ctx, c));
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("holds-on", &[], Arms::None, 2.5, holds_on),
    Reaction::click("swings-its-legs", &[], Arms::None, 2.7, swings),
    Reaction::click("bounces-on-it", &[], Arms::None, 2.4, bounces),
    Reaction::click("theres-room-here", &[], Arms::Right, 3.0, pats_the_seat),
    Reaction::pulled("scoots-back", &[], Arms::None, 2.6, scoots),
    Reaction::pulled("holds-on", &[], Arms::None, 2.5, holds_on),
    Reaction::pulled("looks-down", &[], Arms::None, 2.9, looks_down),
    // Shared ones.
    recycled::THERE_IT_IS,
    recycled::ONE_ROUND,
    recycled::YOU_TOO,
    recycled::SNUGGLES,
    recycled::HIC,
    recycled::THE_SPOT,
];

fn holds_on(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.35, 0.2);
    let rock = (t * 7.5).sin() * (1.0 - smooth(t / 1.6));
    let glad = smooth((t - 1.4) / 0.25);
    let face = Face { wide: 0.85 * k, jaw: 0.3 * k, ..Face::default() }.brows(0.8 * k).grin(0.7 * glad).smile(0.6 * glad).blink(blink_at(t, 1.42)).ears(0.5 * k, 0.0, 0.3 * glad);
    let mut d = Does::at(m.you, face).torso(j(-9.0 * k, 0.0, -m.side * 7.0 * rock)).gaze(j(5.0 * k, 0.0, m.side * 5.0 * rock)).shrug(11.0 * k);
    // The legs go up with the fright.
    for (l, s) in [(&mut d.add.leg_l, -1.0), (&mut d.add.leg_r, 1.0)] {
        l.fwd += 13.0 * k + 4.0 * rock * s;
        l.knee -= 24.0 * k;
        l.foot += 10.0 * k;
    }
    d.tail(Tail::puffed() * (0.6 * k))
}
fn swings(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.2, 0.35);
    let x = (t * 6.6).sin() * k;
    let face = Face::default().smile(0.6).grin(0.6 * k).ears(0.0, 0.0, 0.4 * k);
    let mut d = Does::at(m.you, face).torso(j(-4.0 * k + 2.0 * x, 0.0, 0.0)).gaze(j(0.0, 0.0, 7.0 * (t * 3.3).sin() * k)).tail(wag(t, 0.7 * k));
    // (Knees that hang are bent far already on one with paws: they swing out further than in.)
    d.add.leg_l.knee += 21.0 * x - 10.0 * k;
    d.add.leg_r.knee -= 21.0 * x + 10.0 * k;
    d.add.leg_l.foot -= 8.0 * x;
    d.add.leg_r.foot += 8.0 * x;
    d
}
fn bounces(m: &Moment) -> Does {
    let t = m.t;
    let hop = |a: f32| window(t, a, a + 0.36, 0.17);
    let b = hop(0.16) + 0.8 * hop(0.56) + 0.5 * hop(0.94);
    let face = Face { wide: 0.25 * b, ..Face::default() }.smile(0.7).grin(0.7).brows(0.4 * b).ears(0.0, 0.4 * (1.0 - b) * window(t, 0.1, 1.5, 0.1), 0.6 * b);
    let mut d = Does::at(m.you, face).hips(0.0, 0.028 * b, 0.0).torso(j(-3.0 * b, 0.0, 0.0)).gaze(j(3.0 - 6.0 * b, 0.0, m.side * 5.0)).shrug(-5.0 * b).tail(wag(t, 0.6));
    d.add.leg_l.knee += 12.0 * b;
    d.add.leg_r.knee += 12.0 * b;
    d
}
fn pats_the_seat(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.4, 0.42);
    let pat = [0.62, 0.95, 1.28].iter().map(|a| window(t, *a, a + 0.3, 0.14)).sum::<f32>();
    // Its own right, beside its hip.
    let goal = hand(m.ctx, 1, Space::Hips, vec3(0.29, -0.10 + 0.010 * pat, 0.05), vec3(0.35, -0.1 + 0.6 * pat, 0.9), vec3(0.0, -1.0, 0.55 * pat), vec3(1.0, 0.1, -0.5));
    let face = Face::default().smile(0.75).brows(0.55 * smooth((t - 1.2) / 0.2)).ears(0.0, 0.0, 0.4);
    let asks = smooth((t - 1.2) / 0.22);
    Does { head: 0.65, ..Does::at(m.palms[1].lerp(m.you, asks), face) }.arm(1, k, fingers(0.08), Space::Hips, goal).torso(j(2.0 * k, 5.0 * k, 5.0 * k)).gaze(j(0.0, 0.0, -9.0 * asks))
}
fn scoots(m: &Moment) -> Does {
    let t = m.t;
    let a = window(t, 0.10, 0.68, 0.28);
    let b = window(t, 0.68, 1.26, 0.28);
    let done = smooth((t - 1.2) / 0.25);
    let face = Face { pucker: 0.35 * (a + b), squint: 0.2, ..Face::default() }.smile(0.65 * done).blink(0.8 * window(t, 1.3, 1.7, 0.12));
    let mut d = Does::at(m.root.point(vec3(0.0, 0.6, 0.5)).lerp(m.you, done), face)
        .hips(0.014 * (a - b), 0.012 * (a + b), -0.010 * (a + b))
        .torso(j(5.0 * (a + b), 5.0 * (a - b), 7.0 * (b - a)))
        .shrug(5.0 * (a + b) - 3.0 * window(t, 1.25, 2.2, 0.3));
    d.add.pelvis.lean += 1.2 * (a - b);
    d
}
fn looks_down(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.7, 0.4);
    let gulp = window(t, 1.35, 1.8, 0.14);
    let up = smooth((t - 1.75) / 0.22);
    let face = Face { wide: 0.55 * k, pupils: -0.4 * k, pucker: 0.4 * gulp, sad: 0.3 * k, ..Face::default() }.brows(0.7 * k).smile(0.5 * up).ears(0.45 * k, 0.0, 0.0);
    let mut d = Does { head: 0.8, ..Does::at(m.root.point(vec3(0.0, 0.0, 0.75)).lerp(m.you, up), face) }.torso(j(11.0 * k, 0.0, 0.0)).gaze(j(6.0 * k - 5.0 * gulp, 0.0, 0.0)).shrug(6.0 * k);
    d.add.leg_l.knee += 9.0 * k;
    d.add.leg_r.knee += 9.0 * k;
    d
}
