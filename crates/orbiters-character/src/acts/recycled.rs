//! Reactions that several animations share: small jokes for whoever clicks or pulls, each listed by the animations it suits. Those that
//! need a hand take the free one (`Arms::Any`), and are written for the right one, x turned round for the left.
use super::common::*;
use super::kit::*;
use std::f32::consts::TAU;

/// The arm this one has, and its side.
fn mine(m: &Moment) -> (usize, f32) {
    let a = m.arm.unwrap_or(1);
    (a, sg(a))
}
/// A goal before the upper chest, said for the right hand.
fn before(m: &Moment, a: usize, at: Vec3, fingers: Vec3, palm: Vec3, elbow: Vec3) -> Hand {
    let x = vec3(sg(a), 1.0, 1.0);
    hand(m.ctx, a, Space::Chest, at * x, fingers * x, palm * x, elbow * x)
}
/// The same as measured, not fitted: at its own head.
fn at_head(m: &Moment, a: usize, at: Vec3, fingers: Vec3, palm: Vec3, elbow: Vec3) -> Hand {
    let x = vec3(sg(a), 1.0, 1.0);
    hand_at(m.ctx, a, Space::Head, at * x, fingers * x, palm * x, elbow * x)
}
fn wink(face: &mut Face, a: usize, k: f32) {
    // (The eye that is away from the hand.)
    if a == 0 { face.blink_r = face.blink_r.max(k) } else { face.blink_l = face.blink_l.max(k) }
}
/// Whatever its hands have goes along.
fn both(d: Does, by: Vec3) -> Does {
    d.nudge(0, by).nudge(1, by)
}

/// When the palms meet.
const CLAP: f32 = 0.55;
/// That was a high five, was it not: back, against yours, and a fist of joy.
pub const THERE_IT_IS: Reaction = Reaction::click("there-it-is", &[Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR], Arms::Same, 2.5, there_it_is).with(there_it_is_fx).shared();
fn there_it_is(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let back = window(t, 0.10, CLAP, 0.22);
    let hit = Ease::InOut.over(t, CLAP - 0.20, CLAP + 0.03) * (1.0 - Ease::InOut.over(t, CLAP + 0.03, CLAP + 0.45));
    let yes = window(t, 1.05, 2.15, 0.34);
    let up = before(m, a, vec3(0.33, 0.36, 0.22), vec3(0.10, 1.0, -0.10), vec3(-0.05, 0.12, 1.0), vec3(0.75, -0.8, -0.1));
    let up = Hand { pos: up.pos + vec3(0.02 * s, 0.02, -0.05) * back + vec3(-0.02 * s, 0.0, 0.11) * hit, ..up };
    let fist = before(m, a, vec3(0.27, 0.05 - 0.05 * window(t, 1.38, 1.78, 0.18), 0.24), vec3(-0.35, 0.9, 0.2), vec3(-0.7, 0.0, -0.6), vec3(0.9, -0.9, -0.2));
    let face = Face { wide: 0.4 * hit, jaw: 0.35 * window(t, CLAP, 1.9, 0.12), ..Face::default() }.grin(0.8 * smooth(t / 0.2)).brows(0.6).ears(0.0, 0.0, 0.6).blink(0.7 * yes);
    Does::at(m.you, face)
        .arm(a, window(t, 0.0, 2.45, 0.34), Fingers { spread: 0.6 * (1.0 - yes), ..fingers(yes) }, Space::Chest, up.mix(fist, yes))
        .torso(j(6.0 * hit - 4.0 * back - 3.0 * yes, s * (5.0 * back - 6.0 * hit), 0.0))
        .tail(wag(t, 0.9))
}
fn there_it_is_fx(m: &Moment, w: f32, f: &mut Frame) {
    smack(f, m.t, CLAP, m.palms[mine(m).0] + Vec3::Z * 0.05, w, 3);
}

/// Holds it up for you, takes it away as you come, and smooths its hair with it.
pub const TOO_SLOW: Reaction = Reaction::click("too-slow", &[], Arms::Any, 3.0, too_slow).shared();
fn too_slow(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let off = Ease::InOut.over(t, 0.80, 1.15);
    let slide = Ease::InOut.over(t, 1.25, 2.0);
    let b = &m.ctx.body;
    let offer = before(m, a, vec3(0.31, 0.24, 0.27), vec3(0.10, 1.0, -0.05), vec3(-0.05, 0.10, 1.0), vec3(0.8, -0.8, -0.1));
    let at = vec3(s * b.head_side * (0.85 - 0.30 * slide), b.shoulders_up + b.eyes - b.shoulders + 0.80 * b.head_up, 0.03 - 0.13 * slide);
    let hair = hand_at(m.ctx, a, Space::Chest, at, vec3(-0.75 * s, 0.45, -0.5), vec3(-0.35 * s, -0.75, -0.2), vec3(s, 0.25, 0.2));
    let smug = off * (1.0 - smooth((t - 2.7) / 0.3));
    let mut face = Face { squint: 0.4 * smug, ..Face::default() }.grin(0.5 * (1.0 - off) + 0.3 * smug).smile(0.6).brows(0.5 * (1.0 - off)).ears(0.0, 0.0, 0.4);
    if a == 0 { face.brow_up_l = 0.8 * smug } else { face.brow_up_r = 0.8 * smug }
    Does { head: 0.6, ..Does::at(m.you, face) }
        .arm(a, window(t, 0.0, 2.75, 0.40), fingers(0.08), Space::Chest, offer.mix(hair, off))
        .torso(j(3.0 * (1.0 - off) - 5.0 * smug, 0.0, s * 5.0 * smug))
        .gaze(j(-4.0 * smug, 0.0, s * 8.0 * smug))
}

/// Fist, fist, scissors. And you?
pub const ONE_ROUND: Reaction = Reaction::click("one-quick-round", &[], Arms::Any, 3.0, one_round).shared();
fn one_round(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let u = window(t, 0.34, 0.74, 0.20) + window(t, 0.78, 1.18, 0.20);
    let k = Ease::InOut.over(t, 1.16, 1.44);
    let fist = before(m, a, vec3(0.14, -0.11 + 0.11 * u, 0.33), vec3(-0.50, 0.05 + 0.25 * u, 0.80), vec3(-0.75, -0.15, -0.5), vec3(0.9, -0.85, 0.0));
    let two = before(m, a, vec3(0.16, 0.02, 0.40), vec3(-0.40, 0.80, 0.42), vec3(-0.25, -0.40, 0.88), vec3(0.9, -0.9, -0.1));
    let scissors = Fingers { thumb: 0.95, index: -0.03, middle: -0.03, ring: 1.0, little: 1.0, spread: 1.0 };
    let glad = window(t, 1.55, 2.85, 0.2);
    let face = Face { wide: 0.4 * hit(t, 1.25, 0.08, 0.5), jaw: 0.22 * glad, ..Face::default() }.grin(0.8 * glad).smile(0.4).brows(0.7 * glad - 0.3 * u.min(1.0)).ears(0.0, 0.0, 0.6);
    Does::at(m.you, face).arm(a, window(t, 0.0, 2.85, 0.36), Fingers::FIST.mix(scissors, k), Space::Chest, fist.mix(two, k)).torso(j(3.0 * k - 3.0 * u, -7.0 * s * k, 0.0)).gaze(j(0.0, 0.0, s * 6.0 * glad)).tail(wag(t, glad))
}

/// A finger at you, a wink, and hearts for it.
pub const FOR_YOU: Reaction = Reaction::click("this-one-is-for-you", &[], Arms::Any, 2.8, for_you).with(for_you_fx).shared();
fn for_you(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let k = window(t, 0.05, 2.4, 0.38);
    let w = window(t, 0.95, 1.4, 0.12);
    let goal = before(m, a, vec3(0.20, 0.03, 0.42), vec3(-0.12, 0.15, 1.0), vec3(-0.7, -0.6, 0.1), vec3(0.8, -1.0, 0.0));
    let mut face = Face { squint: 0.2 * w, ..Face::default() }.grin(0.8 * k).brows(0.6 * k).ears(0.0, 0.0, 0.6 * k);
    wink(&mut face, a, w);
    Does { head: 0.8, ..Does::at(m.you, face) }.arm(a, k, Fingers::POINT, Space::Chest, goal).torso(j(3.0 * k, -7.0 * s * k, 0.0)).gaze(j(0.0, 0.0, s * 8.0 * k)).tail(wag(t, k))
}
fn for_you_fx(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(sparks(m.t, 1.0, m.palms[mine(m).0] + vec3(0.0, 0.05, 0.10), Dot::Heart, 5, vec3(1.0, 0.32, 0.38), 0.5).faded(w));
}

/// Behind its hand; two fingers part, and there is an eye.
pub const HIDES: Reaction = Reaction::click("hides-behind-its-hand", &[], Arms::Any, 3.0, hides).shared();
fn hides(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let up = window(t, 0.0, 2.55, 0.42);
    let peeps = window(t, 1.05, 2.25, 0.18);
    let b = &m.ctx.body;
    let goal = at_head(m, a, vec3(0.35 * b.head_side, b.eyes_up - 0.05 * peeps, b.head_front * 0.80 + 0.075), vec3(-0.45, 0.9, 0.1), vec3(0.0, 0.0, -1.0), vec3(0.9, -0.9, 0.2));
    let face = Face { wide: 0.5 * peeps, ..Face::default() }.blink(0.95 * window(t, 0.15, 1.05, 0.15)).grin(0.6).brows(0.6 * peeps).ears(0.0, 0.8 * up * (1.0 - 0.6 * peeps), 0.0);
    Does { head: 0.4, ..Does::at(m.you, face) }.arm(a, up, Fingers { spread: 0.1 + 0.8 * peeps, ..fingers(0.08) }, Space::Head, goal).gaze(j(9.0 * up - 5.0 * peeps, 0.0, s * 5.0 * up)).torso(j(4.0 * up, 0.0, 0.0)).shrug(7.0 * up)
}

/// Shy of so much attention: its feet are very interesting. A look up, and a smile.
pub const AT_ITS_FEET: Reaction = Reaction::click("looks-at-its-feet", &[], Arms::None, 2.7, at_its_feet).shared();
fn at_its_feet(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.8, 0.35);
    let up = smooth((t - 1.75) / 0.25);
    let face = Face { pucker: 0.4 * k, sad: 0.3 * k, ..Face::default() }.blink(0.35 * k).ears(0.0, 0.6 * k, 0.0).grin(0.6 * up).brows(0.4 * up);
    let mut d = Does { head: 0.7, ..Does::at(own(m, vec3(0.1, 0.0, 0.8)).lerp(m.you, up), face) }.gaze(j(8.0 * k, 0.0, 5.0 * up)).torso(j(3.0 * k, 0.0, 3.5 * (t * 4.0).sin() * k)).shrug(6.0 * k).tail(wag(t, 0.5 * up));
    d.toes[0] = 20.0 * window(t, 0.4, 0.9, 0.2) + 20.0 * window(t, 1.05, 1.55, 0.2);
    d
}

/// Poked in the belly: hic. That stays between us.
pub const HIC: Reaction = Reaction::click("poked-a-hiccup-out", &[Spot::Chest, Spot::Back], Arms::None, 2.4, hiccups).with(hic_fx).shared();
pub const HIC_AGAIN: Reaction = Reaction::pulled("shaken-a-hiccup-out", &[], Arms::None, 2.4, hiccups).with(hic_fx).shared();
const HIC_AT: f32 = 0.15;
fn hiccups(m: &Moment) -> Does {
    let t = m.t;
    let h = hit(t, HIC_AT, 0.05, 0.4);
    let who = window(t, 0.75, 1.55, 0.16);
    let me = window(t, 1.55, 2.35, 0.2);
    let aside = own(m, vec3(-m.side * 1.4, m.ctx.body.eyes - 0.1, 1.6));
    let face = Face { wide: 0.8 * h, jaw: 0.4 * h, pupils: -0.3 * h, sad: 0.2 * who, ..Face::default() }.brows(0.8 * h + 0.5 * who).ears(0.0, 0.4 * who, 0.6 * h).grin(0.6 * me).smile(0.3 * me);
    let mut d = Does { head: 0.6, ..Does::at(m.you.lerp(aside, who), face) }.gaze(j(1.0 * who - 3.0 * me, 0.0, m.side * 6.0 * me)).shrug(5.0 * me);
    d.add = hic(d.add, t, HIC_AT, 1.0);
    d.toes = [9.0 * hit(t, HIC_AT, 0.08, 0.30); 2];
    both(d, vec3(0.0, 0.028, 0.012) * hit(t, HIC_AT, 0.09, 0.35))
}
fn hic_fx(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(hic_bubble(m.ctx, m.t, HIC_AT).faded(w));
}

/// A deep breath in, and all of it out again.
pub const WHEW: Reaction = Reaction::click("whew", &[], Arms::None, 2.5, whew).shared();
pub const WHEW_AFTER: Reaction = Reaction::pulled("whew-that-was-close", &[], Arms::None, 2.5, whew).shared();
fn whew(m: &Moment) -> Does {
    let t = m.t;
    let inn = window(t, 0.05, 0.95, 0.4);
    let out = window(t, 0.95, 2.0, 0.22);
    let face = Face { cheek_puff: 0.5 * out, pucker: 0.9 * out, breath: inn, ..Face::default() }.blink(0.9 * window(t, 0.7, 1.8, 0.2)).smile(0.5 * smooth((t - 1.8) / 0.3)).brows(0.5 * inn);
    Does { head: 0.4, ..Does::at(m.you, face) }.torso(j(-8.0 * inn + 4.0 * out, 0.0, 0.0)).gaze(j(6.0 * inn + 8.0 * out, 0.0, 0.0)).shrug(9.0 * inn - 4.0 * out)
}

/// The knees go, and come back.
pub const NO_LEGS: Reaction = Reaction::pulled("no-legs-left", &[], Arms::None, 2.7, no_legs).standing().shared();
fn no_legs(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 1.5, 0.32);
    let shiver = (t * 24.0).sin() * k;
    let ha = window(t, 1.5, 2.5, 0.22);
    let face = Face { wide: 0.6 * k, jaw: 0.3 * k + 0.2 * ha, sad: 0.3 * k, ..Face::default() }.grin(0.7 * ha).brows(0.7 * k).ears(0.0, 0.5 * k, 0.0);
    laughs(Does::at(m.you, face).hips(0.005 * shiver, -0.050 * k, 0.0).torso(j(-3.0 * k, 0.0, 1.3 * shiver)), t, 0.7 * ha)
}

/// It comes, it comes. Achoo!
pub const ACHOO: Reaction = Reaction::click("that-did-it", &[], Arms::None, 2.9, sneezes).with(sneeze_fx).shared();
pub const ACHOO_AFTER: Reaction = Reaction::pulled("that-did-it", &[], Arms::None, 2.9, sneezes).with(sneeze_fx).shared();
const SNEEZE: f32 = 1.15;
fn sneezes(m: &Moment) -> Does {
    let t = m.t;
    let up = 0.6 * window(t, 0.05, 0.55, 0.22) + window(t, 0.55, SNEEZE + 0.03, 0.22);
    let c = Ease::InOut.over(t, SNEEZE - 0.03, SNEEZE + 0.19) * (1.0 - Ease::InOut.over(t, SNEEZE + 0.26, SNEEZE + 1.0));
    let after = window(t, SNEEZE + 0.75, 2.8, 0.22);
    let face = Face { jaw: 0.6 * up.min(1.0) + 0.2 * c, nose_snarl: 0.5 * up.min(1.0) + 0.5 * c, wide: 0.5 * after, ..Face::default() }.blink((0.75 * up + c).min(1.0)).brows(0.6 * up.min(1.0) + 0.6 * after).ears(0.8 * c, 0.0, 0.5 * after).smile(0.4 * after);
    let mut d = Does { head: 0.3, ..Does::at(m.you, face) };
    d = d.torso(j(-8.0 * up + 19.0 * c, 0.0, 0.0)).gaze(j(-12.0 * up + 15.0 * c, 0.0, 0.0)).shrug(11.0 * up + 9.0 * c).hips(0.0, 0.006 * up - 0.018 * c, -0.024 * c).tail(Tail { lift: 26.0 * c, curl: 24.0 * c, ..Tail::default() });
    d.toes = [7.0 * window(t, SNEEZE - 0.04, SNEEZE + 0.44, 0.20); 2];
    d
}
fn sneeze_fx(m: &Moment, w: f32, f: &mut Frame) {
    let c = vec4(0.85, 0.90, 0.92, 0.8);
    f.fx.push(Fx::Emit(Emitter { now: m.t, at: Anchor::On(Part::Head, lips(m.ctx) + Vec3::Z * 0.03), start: SNEEZE, secs: 0.06, count: 14, life: [0.25, 0.5], vel: vec3(0.0, -0.25, 1.0), random: 0.35, drag: 3.0, size: [0.012, 0.02, 0.01], color: [c, c, c * vec4(1.0, 1.0, 1.0, 0.0)], add: 0.4, dot: Dot::Soft, stretch: 0.04, seed: 8, ..Emitter::default() }).faded(w));
}

/// A deep one, for the applause.
pub const BOWS: Reaction = Reaction::click("thank-you-thank-you", &[], Arms::None, 2.9, bows).shared();
fn bows(m: &Moment) -> Does {
    let t = m.t;
    let down = window(t, 0.2, 1.55, 0.42);
    let up = window(t, 1.6, 2.7, 0.25);
    let face = Face::default().blink(0.95 * down).smile(0.6).grin(0.8 * up).brows(0.5 * up).ears(0.0, 0.4 * down, 0.6 * up);
    Does { head: 0.4, ..Does::at(m.you, face) }.torso(j(19.0 * down - 3.0 * up, 0.0, 0.0)).gaze(j(12.0 * down, 0.0, 6.0 * up)).hips(0.0, -0.010 * down, -0.040 * down).tail(wag(t, up))
}

/// Bolt upright: awake, all the time! And it sinks again.
pub const AWAKE: Reaction = Reaction::click("i-am-awake", &[], Arms::None, 2.8, awake).shared();
pub const AWAKE_AFTER: Reaction = Reaction::pulled("i-am-awake", &[], Arms::None, 2.8, awake).shared();
fn awake(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 1.05, 0.16);
    let sinks = window(t, 1.0, 2.6, 0.5);
    let face = Face { wide: 0.9 * up, jaw: 0.1, ..Face::default() }.brows(0.9 * up).grin(0.4).ears(0.0, 0.5 * sinks, 0.9 * up).blink(0.7 * sinks);
    Does { head: 0.7, ..Does::at(m.you, face) }.torso(j(-7.0 * up + 2.0 * sinks, 0.0, 0.0)).gaze(j(-10.0 * up + 4.0 * sinks, 0.0, 6.0 * sinks)).shrug(10.0 * up)
}

/// Two fingers: two minutes, no more.
pub const TWO_MINUTES: Reaction = Reaction::click("two-minutes", &[], Arms::Any, 2.9, two).shared();
pub const TWO_MINUTES_AFTER: Reaction = Reaction::pulled("two-minutes", &[], Arms::Any, 2.9, two).shared();
fn two(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let k = window(t, 0.05, 2.45, 0.40);
    let goal = before(m, a, vec3(0.28, 0.10, 0.24), vec3(0.05, 1.0, 0.05), vec3(-0.1, 0.0, 1.0), vec3(0.8, -1.0, 0.0));
    let face = Face { squint: 0.4 * k, jaw: 0.08, ..Face::default() }.grin(0.45).blink(0.45).brows(0.4 * k);
    Does { head: 0.8, ..Does::at(m.you, face) }.arm(a, k, Fingers { thumb: 0.95, index: -0.03, middle: -0.03, ring: 1.0, little: 1.0, spread: 0.9 }, Space::Chest, goal).gaze(j(0.0, 0.0, s * 7.0 * k)).torso(j(-3.0 * k, 0.0, 0.0))
}

/// All its teeth, this way and that. Ting.
pub const TEETH: Reaction = Reaction::click("shows-its-teeth", &[], Arms::None, 2.5, teeth).with(gleam).shared();
fn teeth(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.15, 2.1, 0.25);
    let face = Face { wide: 0.25 * k, jaw: 0.10 * k, ..Face::default() }.grin(k).brows(0.8 * k).ears(0.0, 0.0, 0.6 * k);
    Does { head: 0.8, ..Does::at(m.you, face) }.torso(j(3.0 * k, 0.0, 0.0)).gaze(j(-7.0 * k, 5.0 * (t * 4.5).sin() * k, 0.0))
}
fn gleam(m: &Moment, w: f32, f: &mut Frame) {
    let x = span(m.t, 0.8, 1.35);
    if x > 0.0 && x < 1.0 {
        let k = (x * std::f32::consts::PI).sin() * w;
        f.fx.push(Fx::Sprite(Sprite { angle: 50.0 * x, ..sprite(Anchor::On(Part::Head, lips(m.ctx) + vec3(-0.02, 0.012, 0.01)), 0.17 * k, vec4(1.0, 1.0, 1.0, 0.95 * k), Dot::Spark) }));
    }
}

/// So tired: a hand before a great yawn.
pub const YAWNS: Reaction = Reaction::click("so-tired", &[], Arms::Any, 3.3, yawns).shared();
fn yawns(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let open = window(t, 0.30, 2.0, 0.45);
    let cover = window(t, 0.20, 2.5, 0.42);
    let b = &m.ctx.body;
    let goal = Hand { elbow_out: 30.0, ..at_head(m, a, vec3(0.015, b.eyes_up - 0.42 * b.head_up, b.head_front + 0.085), vec3(-0.8, 0.55, -0.1), vec3(-0.1, -0.1, -1.0), vec3(1.0, -0.8, 0.2)) };
    let after = window(t, 2.3, 3.2, 0.2);
    let face = Face { jaw: 0.95 * open, say_oh: 0.4 * open, breath: open, ..Face::default() }.blink(0.95 * open).brows(0.5 * open).smile(0.6 * after).ears(0.6 * open, 0.3 * open, 0.0);
    Does { head: 0.35, ..Does::at(m.you, face) }.arm(a, cover, fingers(0.14), Space::Head, goal).torso(j(-8.0 * open, 0.0, 0.0)).gaze(j(-6.0 * open, 0.0, -s * 6.0 * open)).shrug(8.0 * open)
}

/// Look at all this!
pub const ARMS_WIDE: Reaction = Reaction::click("look-at-all-this", &[], Arms::Both, 2.7, arms_wide).eased(0.34, 0.55).shared();
fn arms_wide(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.1, 0.42);
    let a = Arm { shrug: 7.0, reach: -4.0, fwd: 26.0, side: 60.0, twist: -34.0, elbow: 38.0, forearm: -60.0, wrist: -10.0, fingers: Fingers { spread: 0.6, ..fingers(0.0) }, ..Arm::default() };
    let x = (t * 3.4).sin() * k;
    let at = m.you.lerp(page(m.ctx) + Vec3::Y * 0.5, window(t, 0.35, 1.35, 0.18));
    let face = Face { jaw: 0.35 * k, wide: 0.3 * k, ..Face::default() }.grin(0.8 * k).brows(0.8 * k).ears(0.0, 0.0, 0.6 * k);
    Does { head: 0.7, ..Does::at(at, face) }.loose(0, k, a).loose(1, window(t, 0.12, 2.15, 0.42), a).torso(j(-12.0 * k, 6.0 * x, 0.0)).gaze(j(7.0 * k, 0.0, 0.0)).tail(wag(t, k))
}

/// Eyes shut, a wish, and it has to do with you.
pub const WISHES: Reaction = Reaction::click("wishes-for-you", &[], Arms::None, 2.9, wishes).with(wishes_fx).shared();
fn wishes(m: &Moment) -> Does {
    let t = m.t;
    let shut = window(t, 0.15, 1.5, 0.27);
    let glad = window(t, 1.55, 2.7, 0.24);
    let face = Face { squint: 0.3 * shut, ..Face::default() }.blink(0.97 * shut).smile(0.6).grin(0.8 * glad).brows(0.4 * shut + 0.7 * glad).ears(0.0, 0.3 * shut, 0.6 * glad);
    Does { head: 0.6, ..Does::at(m.you, face) }.torso(j(-3.0 * shut + 4.0 * glad, 0.0, 0.0)).gaze(j(-3.0 * shut - 2.0 * glad, 0.0, 7.0 * glad)).shrug(7.0 * shut).tail(wag(t, glad))
}
fn wishes_fx(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(sparks(m.t, 1.6, Anchor::On(Part::UpperChest, m.ctx.at_chest(vec3(0.0, 0.0, 0.16))), Dot::Heart, 6, vec3(1.0, 0.35, 0.40), 0.55).faded(w));
}

/// Both elbows down at once, and it laughs.
pub const TICKLISH: Reaction = Reaction::click("ticklish-there", &[Spot::Chest, Spot::Back, Spot::ArmL, Spot::ArmR], Arms::Both, 2.5, ticklish).shared();
fn ticklish(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.03, 1.8, 0.32);
    let face = Face { squint: 0.5 * k, ..Face::default() }.grin(0.95 * k).blink(0.9 * window(t, 0.1, 1.1, 0.12)).ears(0.7 * k, 0.0, 0.0).brows(0.4 * k);
    let mut d = Does { head: 0.6, ..Does::at(m.you, face) };
    for a in 0..2 {
        d = d.arm(a, k, fingers(0.55), Space::Chest, before(m, a, vec3(0.085, -0.10, 0.225), vec3(-0.55, 0.80, -0.1), vec3(-0.35, -0.2, -0.9), vec3(0.45, -1.0, -0.1)));
    }
    laughs(d.torso(j(5.0 * k, 0.0, m.side * -6.0 * k)).hips(0.015 * m.side * k, 0.0, -0.015 * k).tail(wag(t, k)), t, k)
}

/// Come on, both arms up. Good, is it not?
pub const YOU_TOO: Reaction = Reaction::click("stretch-you-too", &[], Arms::Both, 3.3, you_too).eased(0.36, 0.55).shared();
fn you_too(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.6, 0.50);
    let high = window(t, 0.6, 2.0, 0.38);
    let s = (t * 5.0).sin() * high;
    let face = Face { jaw: 0.25 * high, ..Face::default() }.grin(0.8 * k).brows(0.7 * k).ears(0.0, 0.0, 0.6 * k).blink(0.9 * window(t, 0.8, 1.45, 0.14));
    let mut d = Does { head: 0.7, ..Does::at(m.you, face) };
    let b = &m.ctx.body;
    for a in 0..2 {
        let g = sg(a);
        let goal = hand_at(m.ctx, a, Space::Chest, vec3(g * 0.30, b.shoulders_up + 0.70 * b.arm, 0.10), vec3(g * 0.30, 0.95, 0.0), vec3(0.0, 0.0, 1.0), vec3(g, -0.3, 0.1));
        d = d.arm(a, k, Fingers::OPEN, Space::Chest, goal);
    }
    d.toes = [15.0 * high; 2];
    d.torso(j(-5.0 * k, 0.0, 5.0 * s)).tail(wag(t, k))
}

/// Laced, turned out, pushed away. Crack.
pub const KNUCKLES: Reaction = Reaction::click("cracks-its-knuckles", &[], Arms::Both, 2.9, knuckles).with(crack).eased(0.34, 0.5).shared();
fn knuckles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.3, 0.42);
    let push = Ease::InOut.over(t, 0.62, 1.02) * (1.0 - Ease::InOut.over(t, 1.6, 2.05));
    let face = Face { squint: 0.4 * push, ..Face::default() }.grin(0.6 * k).blink(0.9 * window(t, 0.95, 1.45, 0.12)).ears(0.5 * push, 0.0, 0.3 * k).brows(0.4 * push);
    let mut d = Does { head: 0.7, ..Does::at(m.you, face) };
    for a in 0..2 {
        let goal = before(m, a, vec3(0.040, -0.05 + 0.04 * push, 0.30 + 0.17 * push), vec3(-1.0, 0.20, 0.0), vec3(0.0, -0.1, 0.75 + 0.25 * push), vec3(1.0, -0.35, 0.0));
        d = d.arm(a, k, Fingers { thumb: 0.2, index: 0.22, middle: 0.25, ring: 0.28, little: 0.30, spread: 0.35 }, Space::Chest, goal);
    }
    d.torso(j(4.0 * push, 0.0, 0.0)).gaze(j(0.0, 0.0, 9.0 * push)).shrug(5.0 * push)
}
fn crack(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(sparks(m.t, 1.0, (m.palms[0] + m.palms[1]) * 0.5 + Vec3::Z * 0.04, Dot::Streak, 9, vec3(1.0, 0.95, 0.75), 0.9).faded(w));
}

/// Pulled just where it was stiff: aah.
pub const THE_SPOT: Reaction = Reaction::pulled("aah-that-is-the-spot", &[], Arms::None, 2.8, the_spot).shared();
fn the_spot(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.7, 0.45);
    let ok = window(t, 1.7, 2.7, 0.22);
    let face = Face { jaw: 0.22 * k, sad: 0.2 * k, ..Face::default() }.blink(0.96 * k).smile(0.6 * k + 0.5 * ok).grin(0.5 * ok).brows(0.5 * k + 0.4 * ok).ears(0.0, 0.7 * k, 0.4 * ok);
    Does { head: 0.4, ..Does::at(m.you, face) }.torso(j(-4.0 * k, 0.0, -m.side * 11.0 * k)).gaze(j(-4.0 * k, 0.0, -m.side * 9.0 * k)).tail(wag(t, ok))
}

/// Thumb and finger a little apart, before one eye: only this much more.
pub const THIS_MUCH: Reaction = Reaction::click("only-this-much", &[], Arms::Any, 3.0, this_much).shared();
fn this_much(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let k = window(t, 0.05, 2.5, 0.40);
    let pinch = window(t, 1.2, 1.9, 0.2);
    let goal = before(m, a, vec3(0.12, 0.10, 0.36), vec3(-0.25, 0.80, 0.50), vec3(-0.90, -0.1, 0.1), vec3(0.85, -1.0, 0.0));
    let mut face = Face { squint: 0.4 * k, ..Face::default() }.grin(0.6 * k).brows(0.5 * k).ears(0.0, 0.0, 0.5 * k);
    wink(&mut face, a, 0.95 * window(t, 0.6, 2.1, 0.15));
    Does { head: 0.7, ..Does::at(m.you, face) }.arm(a, k, Fingers { thumb: 0.28 + 0.1 * pinch, index: 0.36 + 0.12 * pinch, middle: 0.75, ring: 0.85, little: 0.9, spread: 0.0 }, Space::Chest, goal).torso(j(4.0 * k, -7.0 * s * k, 0.0)).gaze(j(-5.0 * k, 0.0, s * 8.0 * k)).shrug(4.0 * k)
}

/// As tall as it goes, and it holds its breath for that.
pub const STRAIGHTER: Reaction = Reaction::click("stands-even-straighter", &[], Arms::None, 2.4, straighter).standing().shared();
fn straighter(m: &Moment) -> Does {
    let t = m.t;
    let k = Ease::InOut.over(t, 0.02, 0.32) * (1.0 - Ease::InOut.over(t, 1.6, 2.2));
    let face = Face { wide: 0.5 * window(t, 0.02, 0.5, 0.1), cheek_puff: 0.5 * k, breath: k, ..Face::default() }.brows(0.8 * k).smile(0.4 * k).ears(0.0, 0.0, 0.9 * k);
    let mut d = Does { head: 0.4, ..Does::at(m.you, face) }.torso(j(-6.0 * k, 0.0, 0.0)).hips(0.0, 0.014 * k, 0.0).shrug(8.0 * k);
    d.toes = [8.0 * k; 2];
    d
}

/// Smaller and smaller, eyes shut, smiling.
pub const SNUGGLES: Reaction = Reaction::click("snuggles-in", &[], Arms::None, 3.0, snuggles).shared();
pub const SNUGGLES_AFTER: Reaction = Reaction::pulled("snuggles-in", &[], Arms::None, 3.0, snuggles).shared();
fn snuggles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.8, 0.5);
    let face = Face { squint: 0.4 * k, cheek_puff: 0.3 * k, ..Face::default() }.blink(0.9 * window(t, 0.45, 2.3, 0.25)).smile(0.8 * k).ears(0.0, 0.45 * k, 0.0);
    let sway = (t * 4.2).sin() * k;
    Does { head: 0.2, ..Does::at(m.you, face) }.torso(j(2.0 * k, 0.0, 2.5 * sway)).gaze(j(-5.0 * k, 0.0, 9.0 * k + 3.0 * sway)).shrug(10.0 * k).tail(wag(t, 0.7 * k))
}

/// The face goes down behind what it has there. Two eyes come up over it.
pub const PEEKS: Reaction = Reaction::click("hides-and-peeks", &[], Arms::None, 3.3, peeks).shared();
fn peeks(m: &Moment) -> Does {
    let t = m.t;
    let hid = Ease::InOut.over(t, 0.05, 0.50) * (1.0 - Ease::InOut.over(t, 2.35, 2.80));
    let peek = Ease::InOut.over(t, 1.15, 1.50) * (1.0 - Ease::InOut.over(t, 2.35, 2.80));
    let there = window(t, 2.45, 3.2, 0.2);
    let face = Face { squint: 0.4 * peek, pupils: 0.6 * peek, ..Face::default() }.brows(0.7 * peek).grin(0.9 * there).ears(0.35 * hid, 0.0, 0.8 * there).blink(0.9 * hid * (1.0 - peek));
    Does { head: 0.25, ..Does::at(m.you, face) }.torso(j(8.0 * hid - 3.0 * peek, 0.0, 0.0)).gaze(j(15.0 * hid - 15.0 * peek, 0.0, 0.0)).shrug(9.0 * hid).tail(wag(t, peek + there))
}

/// From toe to toe, as fast as it can.
pub const QUICK_TOES: Reaction = Reaction::click("quick-toes", &[], Arms::None, 2.4, quick_toes).standing().shared();
fn quick_toes(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 1.9, 0.26);
    let step = (t * TAU * 2.6).sin();
    let face = Face { squint: 0.25 * k, tongue_out: 0.3 * k, ..Face::default() }.grin(0.5 * k).ears(0.0, 0.0, 0.4 * k);
    Does { head: 0.7, toes: [k * (13.0 + 11.0 * step), k * (13.0 - 11.0 * step)], ..Does::at(m.you, face) }.hips(0.013 * step * k, 0.008 * k, 0.0).torso(j(3.0 * k, 0.0, 1.8 * step * k)).gaze(j(-3.0 * k, 0.0, -1.8 * step * k)).shrug(3.0 * k).tail(wag(t, k))
}

/// Both fists up: the crowd is somewhere else.
pub const CHAMPION: Reaction = Reaction::click("a-champion", &[], Arms::Both, 3.1, champion).eased(0.36, 0.55).shared();
fn champion(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.5, 0.46);
    let pump = (t * TAU * 1.5).sin() * window(t, 0.6, 2.1, 0.2);
    let b = &m.ctx.body;
    let face = Face::default().blink(0.9 * window(t, 0.4, 2.0, 0.2)).grin(k).brows(0.5 * k);
    let mut d = Does { head: 0.4, toes: [10.0 * k; 2], ..Does::at(m.you, face) };
    for a in 0..2 {
        let s = sg(a);
        let goal = hand_at(m.ctx, a, Space::Chest, vec3(s * 0.33, b.shoulders_up + 0.40 * m.ctx.reach() + 0.045 * pump, 0.10), vec3(-0.30 * s, 0.95, 0.0), vec3(-s, -0.3, 0.1), vec3(s, -0.3, 0.0));
        d = d.arm(a, k, Fingers::FIST, Space::Chest, goal);
    }
    d.torso(j(-5.0 * k, 0.0, 2.0 * pump)).gaze(j(-5.0 * k, 0.0, 3.0 * pump)).shrug(5.0 * k).tail(wag(t, k))
}

/// But it was not finished! The toes stamp, twice.
pub const STAMPS: Reaction = Reaction::click("stamps-its-foot", &[], Arms::None, 2.5, stamps).standing().shared();
fn stamps(m: &Moment) -> Does {
    let t = m.t;
    let sag = window(t, 0.1, 1.0, 0.3);
    let up = window(t, 1.05, 2.1, 0.22);
    let face = Face { pucker: 0.6 * sag, sad: 0.4 * sag, squint: 0.4 * up, ..Face::default() }.brows(0.5 * sag - 0.3 * up).grin(0.5 * up).ears(0.4 * up, 0.6 * sag, 0.0);
    let mut d = Does { head: 0.6, ..Does::at(m.you, face) }.torso(j(5.0 * sag, 0.0, 0.0)).gaze(j(7.0 * sag, 0.0, 8.0 * sag)).shrug(-5.0 * sag + 6.0 * up);
    d.toes[1] = 18.0 * window(t, 1.05, 1.33, 0.13) + 18.0 * window(t, 1.42, 1.70, 0.13);
    d
}

/// One finger over the edge. A look at it. Blown off.
pub const INSPECTS: Reaction = Reaction::click("finger-over-the-edge", &[], Arms::Any, 3.0, inspects).shared();
fn inspects(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let k = window(t, 0.05, 2.5, 0.40);
    let blow = window(t, 1.35, 1.85, 0.12);
    let sees = window(t, 0.5, 1.3, 0.15);
    let goal = before(m, a, vec3(0.16, 0.05, 0.34), vec3(-0.92, 0.38, 0.12), vec3(0.1, 0.25, -0.95), vec3(0.9, -1.0, 0.0));
    let face = Face { squint: 0.5 * sees, pucker: 0.9 * blow, cheek_puff: 0.5 * blow, ..Face::default() }.brows(-0.3 * sees + 0.6 * window(t, 1.9, 2.8, 0.2)).smile(0.6 * window(t, 1.9, 2.9, 0.2));
    let at = own(m, vec3(s * 0.08, m.ctx.body.shoulders + 0.10, 0.55));
    Does { head: 0.7, ..Does::at(m.you.lerp(at, window(t, 0.3, 1.9, 0.14)), face) }.arm(a, k, Fingers::POINT, Space::Chest, goal).torso(j(3.0 * k, 0.0, 0.0)).gaze(j(5.0 * k, 0.0, 0.0))
}

/// It has something in its paw from that. Shaken, blown on.
pub const THAT_STUNG: Reaction = Reaction::pulled("that-stung", &[], Arms::Any, 3.1, that_stung).shared();
fn that_stung(m: &Moment) -> Does {
    let ((a, s), t) = (mine(m), m.t);
    let shake = shaken(t, 0.25, 1.0);
    let near = window(t, 1.0, 2.55, 0.36);
    let blow = window(t, 1.45, 2.3, 0.14);
    let loose = before(m, a, vec3(0.31 + 0.035 * shake, 0.04, 0.25), vec3(0.25 * shake, -0.35, 0.8), vec3(0.0, -1.0, -0.4), vec3(0.9, -0.9, -0.2));
    let lips = mouth(m.ctx);
    let cup = hand_at(m.ctx, a, Space::Chest, vec3(s * 0.19, lips.y - 0.115, lips.z + 0.01), vec3(-0.12 * s, 0.95, 0.25), vec3(-0.95 * s, 0.0, -0.2), vec3(0.9 * s, -1.0, -0.1));
    let ow = window(t, 0.05, 1.0, 0.14);
    let face = Face { wide: 0.45 * ow, pucker: 0.9 * blow, cheek_puff: 0.5 * blow, sad: 0.3 * ow, jaw: 0.2 * ow, ..Face::default() }.brows(0.6 * ow).smile(0.4).blink(0.3 * near).ears(0.4 * ow, 0.0, 0.0);
    Does { head: 0.75 - 0.45 * near, ..Does::at(m.you, face) }.arm(a, window(t, 0.0, 2.95, 0.36), Fingers { spread: 0.4, ..fingers(0.12) }, Space::Chest, loose.mix(cup, near)).torso(j(4.0 * ow, 0.0, 0.0)).gaze(j(6.0 * near, s * 20.0 * near, -s * 3.0 * near)).shrug(5.0 * ow)
}

/// Both arms round as much of the glass as there is, a cheek on it: that is for you.
pub const HUGS_THE_GLASS: Reaction = Reaction::click("hugs-the-glass", &[], Arms::Busy, 3.4, hugs).with(hugs_fx).eased(0.36, 0.6).shared();
fn hugs(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.7, 0.50);
    let tight = window(t, 0.75, 2.3, 0.35);
    let rocks = (t * 3.6).sin() * tight;
    let face = Face { cheek_puff: 0.35 * tight, squint: 0.3 * tight, ..Face::default() }.blink(0.96 * window(t, 0.7, 2.35, 0.2)).smile(0.9 * k).brows(0.5 * k).ears(0.0, 0.6 * tight, 0.0);
    let mut d = Does { head: 0.35, ..Does::at(m.you, face) };
    for a in 0..2 {
        let goal = before(m, a, vec3(0.40 - 0.05 * tight, 0.13, 0.27), vec3(0.55 - 0.35 * tight, 0.85, 0.05), vec3(-0.10, 0.0, 1.0), vec3(1.0, -0.55, 0.0));
        d = d.arm(a, k, Fingers { spread: 0.6, ..fingers(0.0) }, Space::Chest, goal);
    }
    d.torso(j(2.0 * tight, 0.0, 2.5 * rocks)).hips(0.0, 0.0, 0.030 * tight).gaze(j(0.0, -14.0 * tight, 12.0 * tight)).tail(wag(t, k))
}
fn hugs_fx(m: &Moment, w: f32, f: &mut Frame) {
    f.fx.push(sparks(m.t, 1.1, Anchor::On(Part::UpperChest, m.ctx.at_chest(vec3(0.0, 0.10, 0.22))), Dot::Heart, 7, vec3(1.0, 0.32, 0.40), 0.55).faded(w));
}
