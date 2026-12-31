//! There is somebody behind the glass. It knocks, looks in, breathes on the glass, and draws you a face, or what a person has
//! drawn for it ([`crate::extras::Extras::drawing`]).
use super::kit::*;
use super::recycled;
use crate::extras::Drawing;
use glam::Vec2;
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

const IDLE: f32 = 16.0;
const INTRO: f32 = 8.0;
const GAIT: Gait = Gait { step: 0.56, arms: 15.0, ..Gait::WALK };
const STEPS: u32 = 4;
const START: f32 = -0.86;
const KNOCK: f32 = 1.72;
const PEER: f32 = 2.35;
const HAA: f32 = 3.75;
const DRAW: f32 = 4.75;
/// The second time, its mouth just open: it stands there already ([`crate::extras::shows_at`]).
pub(crate) const SHOWS: f32 = INTRO + 3.3;

pub const ACT: Act = Act { id: "hello-in-there", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: INTRO + 8.6, x: 0.0, low: 0.92, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Playful, reactions: OWN };

/// The glass, and where on it the breath goes.
const GLASS: f32 = 0.50;
const FOG: Vec3 = Vec3::new(-0.110, 1.225, GLASS + 0.004);

fn mark() -> Root {
    Root::at(vec3(-0.015, 0.0, 0.0), 0.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 0.95, 7.0);
    [l.moved(0.02, 0.0, 0.0), r.moved(-0.09, 0.0, 6.0)]
}

fn leans() -> Pose {
    let mut p = stand::relaxed() + stand::shift(-0.55);
    p.hips.z += 0.02;
    p = p.torso(j(8.0, -5.0, 2.0));
    p.neck += j(-1.0, 3.0, -4.0);
    p.head += j(-3.0, 2.0, -9.0);
    p.arm_r = Arm { shrug: 7.0, reach: 12.0, fingers: Fingers { thumb: -0.1, spread: 0.55, ..fingers(-0.02) }, ..Arm::default() };
    p.arm_l = Arm { fwd: 2.0, side: 10.0, twist: 14.0, elbow: 26.0, forearm: 16.0, wrist: 6.0, fingers: Fingers::RELAXED, ..Arm::default() };
    p.tail = Tail::low_s(1.0);
    p
}
/// Flat on the glass beside the shoulder. `off` a little away from it.
fn palm(ctx: &Ctx, off: f32) -> Hand {
    Hand {
        hold: 1.0,
        pos: ctx.fit(Space::Stage, vec3(0.185, 1.335, GLASS)) - Vec3::Z * (0.030 + off),
        turn: 0.95,
        fingers: vec3(0.10, 1.0, 0.06),
        palm: vec3(0.0, -0.05, 1.0),
        elbow_out: 12.0,
    }
}
/// The left first finger with its tip at a place on the glass.
fn finger(ctx: &Ctx, tip: Vec3, off: f32) -> Hand {
    let dir = vec3(0.24, 0.62, 0.75).normalize();
    Hand { hold: 1.0, pos: tip - dir * 0.128 * ctx.reach() - vec3(0.022, 0.0, off), turn: 0.95, fingers: dir, palm: vec3(0.55, -0.62, 0.40), elbow_out: 6.0 }
}
fn knuckles(ctx: &Ctx, on: f32) -> Hand {
    Hand {
        hold: 1.0,
        pos: knock_at(ctx) - vec3(0.030, 0.0, 0.058 + 0.085 * (1.0 - on)),
        turn: 0.9,
        fingers: vec3(0.30, 0.86, 0.35 - 0.3 * (1.0 - on)),
        palm: vec3(0.35, -0.28, -0.85),
        elbow_out: 5.0,
    }
}

/// Half as wide as what is drawn may be.
const HALF: f32 = 0.095;

/// What is drawn when a person has not drawn anything: eyes and a mouth, then a heart.
static FACE: LazyLock<Drawing> = LazyLock::new(|| {
    let line = |x: f32| (0..=4).map(|i| on_paper(x, 0.064 - 0.044 * i as f32 / 4.0)).collect::<Vec<_>>();
    let mouth = (0..=16)
        .map(|i| {
            let a = PI * (1.06 + 0.88 * i as f32 / 16.0);
            on_paper(0.080 * a.cos(), 0.064 * a.sin() - 0.008)
        })
        .collect();
    Drawing::new(&[line(0.038), line(-0.038), mouth]).expect("three strokes")
});
static HEART: LazyLock<Drawing> = LazyLock::new(|| {
    let round = (0..=40)
        .map(|i| {
            let a = TAU * i as f32 / 40.0;
            let up = 13.0 * a.cos() - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos() + 2.0;
            on_paper(-16.0 * a.sin().powi(3) * 0.0056, up * 0.0056)
        })
        .collect();
    Drawing::new(&[round]).expect("a stroke")
});
/// From hip heights round the middle of the breath, +x the character's right, to a drawing's own measure.
fn on_paper(x: f32, y: f32) -> [f32; 2] {
    [0.5 - x / (2.0 * HALF), 0.5 - y / (2.0 * HALF)]
}

/// A drawing on this one's glass.
struct Glass<'a> {
    drawing: &'a Drawing,
    /// Seconds it takes.
    secs: f32,
    line: f32,
    middle: Vec3,
    /// How large it is: as this one's arms are.
    k: f32,
}
impl<'a> Glass<'a> {
    /// `least` is what its own drawing takes; a person's may take up to `most`.
    fn new(ctx: &'a Ctx, own: &'a Drawing, least: f32, most: f32) -> Self {
        let (drawing, secs, line) = match &ctx.ready.extras().drawing {
            Some(d) => (&**d, d.secs(least, most), 0.014),
            None => (own, least, 0.017),
        };
        Self { drawing, secs, line, middle: ctx.fit(Space::Stage, FOG), k: ctx.reach() }
    }
    fn at(&self, p: Vec2) -> Vec3 {
        self.middle + vec3(0.5 - p.x, 0.5 - p.y, 0.0) * (2.0 * HALF * self.k)
    }
    /// Where the finger's tip is after `x` of it (0 to 1), and how far off the glass.
    fn tip(&self, x: f32) -> (Vec3, f32) {
        let (p, off) = self.drawing.finger(x);
        (self.at(p), 0.03 * off)
    }
    /// The breath on the glass, and what a finger wiped off it.
    fn fogged(&self, f: &mut Frame, fog: f32, x: f32) {
        if fog <= 0.003 {
            return;
        }
        let c = vec3(0.62, 0.70, 0.72);
        for i in 0..17u32 {
            let a = TAU * if i < 11 { i as f32 / 11.0 } else { i as f32 / 5.0 };
            let r = if i == 16 {
                0.0
            } else if i < 11 {
                0.086
            } else {
                0.045
            };
            let at = self.middle + vec3(r * a.cos() * 1.15, r * a.sin(), 0.0) * self.k;
            let size = if i == 16 { 0.30 } else { 0.19 } * self.k;
            let color = c.extend(if i == 16 { 0.35 } else { 0.17 } * fog);
            f.fx.push(Fx::Sprite(Sprite { at: at.into(), size, color, add: 0.0, seed: i as f32, ..Sprite::default() }));
        }
        let ink = vec4(0.012, 0.020, 0.022, 0.92 * fog.min(1.0));
        for line in self.drawing.lines(x) {
            let points = line.iter().map(|p| (self.at(*p) + Vec3::Z * 0.004, self.line * self.k, ink)).collect();
            f.fx.push(Fx::Ribbon(Ribbon { points, add: 0.0, weave: Weave::Flat, time: 0.0 }));
        }
    }
}
/// Where it knocks.
fn knock_at(ctx: &Ctx) -> Vec3 {
    ctx.fit(Space::Stage, vec3(-0.105, 1.40, GLASS))
}
fn knocked(f: &mut Frame, since: f32, at: Vec3) {
    if (0.0..0.45).contains(&since) {
        let x = since / 0.45;
        f.fx.push(Fx::Sprite(Sprite {
            at: at.into(),
            size: 0.05 + 0.20 * Ease::Out.at(x),
            color: vec4(0.55, 0.85, 0.75, 0.55 * (1.0 - x)),
            add: 0.8,
            dot: Dot::Ring,
            ..Sprite::default()
        }));
    }
}
/// Down to the glass where the breath goes.
fn breathing_on(p: Pose, k: f32) -> Pose {
    let mut p = p.torso(j(9.0, -6.0, -3.0) * k);
    p.hips.y -= 0.02 * k;
    p.neck += j(11.0, -5.0, 0.0) * k;
    p.head += j(-3.0, -6.0, 6.0) * k;
    p
}

fn path(t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    Root { pos: vec3(0.12, 0.0, -2.15).lerp(mark().pos, k), ..mark() }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    let peer = |t: f32| Ease::InOut.over(t, PEER, PEER + 0.35) * (1.0 - Ease::InOut.over(t, 3.2, 3.5));
    let haa = |t: f32| Ease::InOut.over(t, HAA - 0.3, HAA) * (1.0 - Ease::InOut.over(t, HAA + 0.6, HAA + 0.95));
    let glass = Glass::new(ctx, &FACE, 1.75, 2.5);
    let drawn = DRAW + glass.secs;
    let x = span(t, DRAW, drawn);
    let drawing_now = |t: f32| Ease::InOut.over(t, DRAW - 0.35, DRAW - 0.02) * (1.0 - Ease::InOut.over(t, drawn, drawn + 0.5));
    let knock = window(t, KNOCK - 0.06, KNOCK + 0.08, 0.055) + window(t, KNOCK + 0.17, KNOCK + 0.31, 0.055);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut easy = stand::relaxed();
        easy = easy.gaze(j(0.0, 0.0, 5.0));
        easy.tail = Tail::hangs(0.7);
        // Nose nearly on the glass, both paws round the eyes.
        let mut looks = easy;
        looks.hips += vec3(0.0, -0.025, 0.045);
        looks = looks.torso(j(15.0, 0.0, 0.0));
        looks.neck = j(6.0, 0.0, 0.0);
        looks.head = j(-15.0, 0.0, 0.0);
        looks = looks.arms(Arm { shrug: 12.0, reach: 10.0, fingers: Fingers { thumb: 0.2, spread: -0.2, ..fingers(0.12) }, ..Arm::default() });
        // So curious that it cannot keep still.
        looks.tail = Tail::hangs(0.3).tip(18.0, 0.0) + Tail::lash(t * 1.1, 34.0);
        let mut p = track(t, &[(PEER - 0.02, easy, Ease::Hold), (PEER + 0.4, looks, Ease::InOut), (3.15, looks, Ease::Hold), (3.65, leans(), Ease::InOut)]);
        p += walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        p = breathing_on(p, haa(t));
        let d = drawing_now(t);
        p = p.torso(j(2.0, -3.0, 0.0) * d).gaze(j(6.0, -9.0, 4.0) * d);
        // Look what I made.
        p = p.gaze(j(-3.0, 0.0, -5.0) * window(t, drawn + 0.2, INTRO + 0.9, 0.3));
        p
    });
    // The right hand: at the eyes, then on the glass for good. The left one knocks, shades, draws.
    let shade = |k: usize| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let mut pos = ctx.fit(Space::Stage, vec3(s * 0.135, 1.575, GLASS - 0.10));
        pos.x = s * pos.x.abs().max(ctx.body.head_side + 0.021) + mark().pos.x;
        Hand { hold: 1.0, pos, turn: 0.95, fingers: vec3(-s * 0.18, 0.90, 0.40), palm: vec3(-s * 0.95, -0.1, -0.2), elbow_out: 0.0 }
    };
    let to_palm = Ease::InOut.over(t, 3.12, 3.55);
    f.hands[1] = shade(1).mix(palm(ctx, 0.05 * (1.0 - smooth((t - 3.3) / 0.3))), to_palm).held(Ease::InOut.over(t, PEER - 0.05, PEER + 0.35));
    let (at, off) = glass.tip(x);
    let draws = finger(ctx, at, off + 0.05 * (1.0 - smooth((t - DRAW + 0.2) / 0.2)) + 0.06 * smooth((t - drawn) / 0.2));
    f.hands[0] = if t < 3.6 {
        knuckles(ctx, knock)
            .mix(shade(0), Ease::InOut.over(t, PEER - 0.05, PEER + 0.35))
            .held(Ease::InOut.over(t, KNOCK - 0.45, KNOCK - 0.1) * (1.0 - Ease::InOut.over(t, 3.15, 3.58)))
    } else {
        draws.held(drawing_now(t))
    };
    f.hand_space = [Space::Stage; 2];
    let fist = window(t, KNOCK - 0.4, PEER + 0.1, 0.2);
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(Fingers { thumb: 0.6, ..Fingers::FIST }, fist).mix(Fingers::POINT, drawing_now(t));
    let y = you(ctx);
    f.look = Look {
        at: track(
            t,
            &[(HAA - 0.3, y, Ease::Hold), (HAA - 0.1, glass.middle, Ease::InOut), (drawn + 0.05, glass.middle, Ease::Hold), (drawn + 0.2, y, Ease::InOut)],
        ),
        eyes: 1.0,
        head: 0.45 * (1.0 - window(t, PEER, 3.4, 0.2)) * (1.0 - window(t, HAA - 0.3, drawn + 0.35, 0.25)),
        body: 0.0,
        ..Look::default()
    };
    let p = peer(t);
    let glad = Ease::InOut.over(t, drawn + 0.15, drawn + 0.45);
    f.face = Face {
        wide: 0.7 * p + 0.5 * window(t, KNOCK - 0.2, PEER, 0.1),
        pupils: 0.6 * p,
        jaw: 0.75 * window(t, HAA - 0.05, HAA + 0.6, 0.1),
        say_aa: 0.4 * window(t, HAA - 0.05, HAA + 0.6, 0.1),
        tongue_out: 0.28 * drawing_now(t) * window(t, DRAW, drawn - 0.05, 0.1),
        ..Face::default()
    }
    .smile(0.35 + 0.35 * glad)
    .grin(0.8 * glad * (1.0 - 0.6 * smooth((t - INTRO + 0.6) / 0.5)))
    .brows(0.5 * p + 0.5 * glad)
    .ears(0.0, 0.0, 0.4 * p)
    .blink(blink_at(t, 1.2).max(blink_at(t, 2.75)).max(blink_at(t, 2.98)).max(blink_at(t, drawn + 0.1)));
    breathe(&mut f.pose, &mut f.face, window(t, HAA - 0.6, HAA + 0.2, 0.3), 2.0);
    knocked(&mut f, t - KNOCK, knock_at(ctx));
    knocked(&mut f, t - KNOCK - 0.23, knock_at(ctx));
    glass.fogged(&mut f, Ease::Out.over(t, HAA, HAA + 0.65) * (1.0 - smooth((t - drawn - 0.5) / 0.95)), x);
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    // Breathes on the glass again and draws a heart; two soft knocks when you do not answer.
    const HA: f32 = 3.6;
    const ON: f32 = 4.75;
    const TAP: f32 = 12.6;
    let haa = |t: f32| Ease::InOut.over(t, HA - 0.4, HA) * (1.0 - Ease::InOut.over(t, HA + 0.6, HA + 1.0));
    let glass = Glass::new(ctx, &HEART, 1.65, 3.6);
    let drawn = ON + glass.secs;
    // What follows waits for a drawing that takes longer.
    let late = glass.secs - 1.65;
    let draws = |t: f32| Ease::InOut.over(t, ON - 0.4, ON - 0.02) * (1.0 - Ease::InOut.over(t, drawn + 0.05, drawn + 0.65));
    let taps = |t: f32| Ease::InOut.over(t, TAP - 0.55, TAP - 0.15) * (1.0 - Ease::InOut.over(t, TAP + 0.45, TAP + 1.0));
    let x = span(t, ON, drawn);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = leans() + stand::shift(0.12 * wave(t, IDLE, 2, 0.1));
        p = breathing_on(p, haa(t));
        let d = draws(t);
        p = p.torso(j(2.0, -3.0, 0.0) * d).gaze(j(6.0, -9.0, 4.0) * d);
        // The head to the other side: well?
        let k = window(t, 7.4 + late, 11.6, 0.5);
        p = p.gaze(j(-2.0, 0.0, 20.0) * k);
        p = p.gaze(j(2.0, 0.0, 5.0) * taps(t));
        // The tip breathes in with it and draws along; it turns up as the head goes over; and it knocks as well.
        let (y, x) = (t * 4.4).sin_cos();
        p.tail = p.tail.mix(Tail::hangs(1.0).tip(18.0, 0.0), k) + Tail::default().tip(22.0 * haa(t) + 14.0 * d * y, 24.0 * d * x) + Tail::flick(t - TAP, 30.0) + Tail::flick(t - TAP - 0.23, 30.0);
        p
    });
    drift(&mut f.pose, t, IDLE, 67, 0.7);
    let (at, off) = glass.tip(x);
    let d = finger(ctx, at, off + 0.05 * (1.0 - smooth((t - ON + 0.2) / 0.2)) + 0.06 * smooth((t - drawn) / 0.2));
    let hit = window(t, TAP - 0.06, TAP + 0.08, 0.055) + window(t, TAP + 0.17, TAP + 0.31, 0.055);
    f.hands[1] = palm(ctx, 0.0);
    f.hands[0] = if t < 11.0 { d.held(draws(t)) } else { knuckles(ctx, hit).held(taps(t)) };
    f.hand_space = [Space::Stage; 2];
    f.pose.arm_l.fingers = f.pose.arm_l.fingers.mix(Fingers::POINT, draws(t)).mix(Fingers { thumb: 0.6, ..Fingers::FIST }, taps(t));
    // The fingers on the glass are not dead: one after the other, now and then.
    let play = window(t, 8.6, 10.4, 0.3);
    f.pose.arm_r.fingers.index += 0.22 * play * (0.5 - 0.5 * (t * 1.4 * TAU).cos());
    f.pose.arm_r.fingers.middle += 0.22 * play * (0.5 - 0.5 * ((t - 0.09) * 1.4 * TAU).cos());
    f.pose.arm_r.fingers.ring += 0.22 * play * (0.5 - 0.5 * ((t - 0.18) * 1.4 * TAU).cos());
    let open = window(t, HA - 0.05, HA + 0.6, 0.1);
    f.face = Face { jaw: 0.75 * open, say_aa: 0.4 * open, tongue_out: 0.28 * window(t, ON, drawn - 0.05, 0.1), pupils: 0.25, ..Face::default() }
        .smile(0.65)
        .grin(0.6 * window(t, drawn + 0.35, 9.2 + late, 0.3))
        .brows(0.4 * window(t, 7.4 + late, 11.6, 0.4) + 0.4 * taps(t))
        .blink(blinks(t, IDLE, 5, 71));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 0.9);
    let y = you(ctx);
    let at = glances(t, IDLE, &[(0.0, y), (HA - 0.5, glass.middle), (drawn + 0.15, y), (11.0, page(ctx)), (12.0, y)]);
    f.look.head = 0.45 * (1.0 - haa(t)) * (1.0 - draws(t));
    toward_pointer(ctx, &mut f, at, 0.0);
    knocked(&mut f, t - TAP, knock_at(ctx));
    knocked(&mut f, t - TAP - 0.23, knock_at(ctx));
    glass.fogged(&mut f, Ease::Out.over(t, HA, HA + 0.65) * (1.0 - smooth((t - 8.6 - late) / 3.0)), x);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("knocks-back", &[], Arms::Left, 2.4, knocks).with(rings),
    Reaction::click("nose-on-the-glass", &[], Arms::None, 2.7, noses).with(nose_fog),
    Reaction::click("follows-you-with-a-finger", &[], Arms::Left, 3.4, follows_you),
    Reaction::click("its-palm-to-yours", &[], Arms::Left, 2.9, palms),
    Reaction::pulled("wipes-the-glass", &[], Arms::Left, 2.9, wipes),
    Reaction::pulled("looks-where-you-went", &[], Arms::Left, 3.0, peers),
    Reaction::pulled("breathes-on-it", &[], Arms::None, 2.8, hahs).with(nose_fog),
    // Shared ones.
    recycled::HUGS_THE_GLASS,
    recycled::ONE_ROUND,
    recycled::HIDES,
    recycled::WHEW_AFTER,
];
fn knocks(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.85, 0.42);
    let hit = window(t, 0.66, 0.82, 0.07) + window(t, 0.90, 1.06, 0.07) + window(t, 1.14, 1.30, 0.07);
    let ask = smooth((t - 1.35) / 0.2);
    let face = Face { jaw: 0.10 * hit, ..Face::default() }.smile(0.6).brows(0.7 * ask).ears(0.0, 0.0, 0.6 * ask);
    Does { head: 0.55, ..Does::at(m.you, face) }.arm(0, up, Fingers { thumb: 0.6, ..Fingers::FIST }, Space::Stage, knuckles(m.ctx, hit)).torso(j(3.0 * up, 0.0, 0.0)).gaze(j(0.0, 0.0, 11.0 * ask))
}
fn rings(m: &Moment, w: f32, f: &mut Frame) {
    if w > 0.5 {
        for at in [0.74, 0.98, 1.22] {
            knocked(f, m.t - at, knock_at(m.ctx));
        }
    }
}
/// Flat against it, both eyes on its own nose.
fn noses(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.1, 0.4);
    let on = window(t, 0.4, 1.85, 0.12);
    let face = Face { nose_snarl: 0.7 * on, cheek_puff: 0.35 * on, tongue_out: 0.3 * window(t, 0.9, 1.7, 0.2), jaw: 0.1 * on, ..Face::default() }.smile(0.7).brows(0.4 * on).ears(0.0, 0.0, 0.4 * on);
    Does { head: 0.55, cross: 0.7 * window(t, 0.7, 1.7, 0.2), ..Does::at(m.you, face) }.hips(0.0, -0.012 * k, 0.07 * k).torso(j(15.0 * k, 0.0, 0.0)).gaze(j(-12.0 * k, 0.0, m.side * 6.0 * window(t, 1.0, 1.7, 0.25))).tail(wag(t, 0.6 * k))
}
fn nose_fog(m: &Moment, w: f32, f: &mut Frame) {
    let fog = Ease::Out.over(m.t, 0.55, 1.0) * (1.0 - smooth((m.t - 1.5) / 1.1)) * w;
    let nose = m.ctx.place(f, Part::Head) + m.root.rot() * m.ctx.nose();
    for i in 0..5u32 {
        let a = TAU * i as f32 / 5.0;
        let at = vec3(nose.x + 0.04 * a.cos(), nose.y - 0.03 + 0.032 * a.sin(), GLASS + 0.004);
        f.fx.push(Fx::Sprite(Sprite { at: at.into(), size: 0.13, color: vec4(0.62, 0.70, 0.72, 0.42 * fog), add: 0.0, seed: i as f32, ..Sprite::default() }));
    }
}
/// Where the way from its eyes to the pointer goes through the glass, within what a finger reaches.
fn on_the_glass(m: &Moment) -> Vec3 {
    let eyes = m.root.point(vec3(0.0, m.ctx.body.eyes, 0.1));
    let to = m.you - eyes;
    let at = eyes + to * ((GLASS - eyes.z) / to.z.max(0.3)).clamp(0.0, 1.0);
    let mid = m.ctx.fit(Space::Stage, vec3(-0.10, 1.30, GLASS));
    let d = at - mid;
    vec3(mid.x + 0.13 * (d.x / 0.13).tanh(), mid.y + 0.14 * (d.y / 0.14).tanh(), GLASS)
}
fn follows_you(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.85, 0.42);
    let tip = on_the_glass(m) + vec3(0.02 * (t * 0.9 * TAU).sin(), 0.02 * (t * 0.9 * TAU).cos(), 0.0) * smooth((t - 0.6) / 0.3);
    let face = Face { squint: 0.2 * up, tongue_out: 0.25 * window(t, 0.6, 2.5, 0.2), jaw: 0.06 * up, pupils: 0.4, ..Face::default() }.smile(0.65).brows(0.4 * up).ears(0.0, 0.0, 0.5 * up);
    Does { head: 0.75, ..Does::at(m.you, face) }.arm(0, up, Fingers::POINT, Space::Stage, finger(m.ctx, tip, 0.012)).torso(j(3.0 * up, 0.0, 0.0)).gaze(j(0.0, 0.0, -5.0 * up)).tail(wag(t, 0.7 * up))
}
fn palms(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.42);
    let sees = window(t, 0.35, 1.2, 0.18);
    let r = palm(m.ctx, 0.05 * (1.0 - smooth((t - 0.3) / 0.25)));
    let l = Hand { pos: r.pos * vec3(-1.0, 1.0, 1.0) + vec3(-0.02, 0.0, 0.0), fingers: r.fingers * vec3(-1.0, 1.0, 1.0), palm: r.palm * vec3(-1.0, 1.0, 1.0), elbow_out: 12.0, ..r };
    let face = Face { wide: 0.25 * sees, ..Face::default() }.smile(0.8).brows(0.3 * up).ears(0.0, 0.25 * up, 0.0).blink(blink_at(t, 1.25));
    Does { head: 0.55, ..Does::at(m.you.lerp(l.pos, sees), face) }.arm(0, up, Fingers { thumb: -0.1, spread: 0.55, ..fingers(-0.02) }, Space::Stage, l).torso(j(5.0 * up, 0.0, 0.0)).gaze(j(2.0 * up, 0.0, 9.0 * up)).hips(0.0, 0.0, 0.012 * up)
}
fn wipes(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.42);
    let x = (t - 0.4) * 1.25 * TAU;
    let k = window(t, 0.4, 2.0, 0.25);
    let r = palm(m.ctx, 0.05 * (1.0 - smooth((t - 0.3) / 0.25)));
    let at = m.ctx.fit(Space::Stage, vec3(-0.115, 1.33, GLASS)) - Vec3::Z * 0.030 + vec3(0.055 * x.cos(), 0.055 * x.sin(), 0.0) * k;
    let l = Hand { pos: vec3(at.x, at.y, r.pos.z), fingers: vec3(0.25 - 0.2 * x.cos() * k, 1.0, 0.06), palm: r.palm, elbow_out: 12.0, ..r };
    let face = Face { squint: 0.3 * k, tongue_out: 0.25 * k, jaw: 0.05 * k, ..Face::default() }.smile(0.45 + 0.35 * (1.0 - k)).blink(blink_at(t, 2.05));
    Does { head: 0.5, ..Does::at(m.you.lerp(l.pos, 0.8 * k), face) }.arm(0, up, Fingers { spread: 0.35, ..fingers(0.0) }, Space::Stage, l).torso(j(4.0 * up, 3.0 * x.cos() * k, 0.0)).gaze(j(0.0, 0.0, -5.0 * up))
}
/// A hand over its eyes, this way and that.
fn peers(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.4, 0.42);
    let to = track(t, &[(0.4, 0.0, Ease::Hold), (0.75, -1.0, Ease::InOut), (1.2, -1.0, Ease::Hold), (1.6, 1.0, Ease::InOut), (2.0, 1.0, Ease::Hold), (2.25, 0.0, Ease::InOut)]);
    let b = m.ctx.body;
    let goal = hand(m.ctx, 0, Space::Head, vec3(-0.10, 0.13, 0.14), vec3(0.95, 0.12, 0.25), vec3(0.05, -0.95, 0.15), vec3(-0.9, -0.55, 0.2));
    let there = m.root.point(vec3(1.1 * to, b.eyes - 0.05, 1.6));
    let face = Face { squint: 0.4 * up, ..Face::default() }.smile(0.35 + 0.4 * smooth((t - 2.2) / 0.2)).brows(0.3 * up).ears(0.0, 0.0, 0.6 * up);
    Does { head: 0.8, ..Does::at(m.you.lerp(there, window(t, 0.4, 2.2, 0.2)), face) }.arm(0, up, Fingers { thumb: 0.1, ..fingers(0.08) }, Space::Head, goal).torso(j(7.0 * up, 6.0 * to, 0.0)).hips(0.0, 0.0, 0.02 * up)
}
fn hahs(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.5, 0.35);
    let ha = window(t, 0.45, 1.2, 0.14);
    let sees = window(t, 1.3, 2.4, 0.25);
    let face = Face { jaw: 0.7 * ha, say_aa: 0.4 * ha, ..Face::default() }.smile(0.8 * sees).brows(0.4 * sees).blink(blink_at(t, 1.35));
    Does { head: 0.5, ..Does::at(m.you, face) }.hips(0.0, -0.012 * k, 0.06 * k).torso(j(14.0 * k, 0.0, 0.0)).gaze(j(-8.0 * k, 0.0, 10.0 * sees)).tail(wag(t, 0.5 * sees))
}
