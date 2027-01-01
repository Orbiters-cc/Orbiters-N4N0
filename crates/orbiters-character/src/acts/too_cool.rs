//! Comes out from behind the cards looking elsewhere, finds their edge with a shoulder, crosses ankles and arms, and
//! only then lets its eyes come to you. It chews gum all the while, and blows the biggest bubble there ever was: a click bursts it.
use super::kit::*;
use super::recycled;
use crate::thing::{Material, Mesh, MeshProp};
use std::f32::consts::TAU;
use std::sync::OnceLock;

const IDLE: f32 = 16.0;
/// The shoulder meets the card; the ankles cross; the arms cross.
const TOUCH: f32 = 1.78;
const ANKLES: f32 = 2.12;
const ARMS: f32 = 2.62;

pub const ACT: Act = Act { id: "too-cool", intro_len: IN, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Nothing, still: Still { at: IN + LARGE[1] - 0.25, x: 0.0, low: 0.75, high: 2.1 }, intro, idle };
/// Of the idle: a small bubble, sucked back in; the great one, until it bursts; it is pulled off the nose.
const IN: f32 = 4.9;
const SMALL: [f32; 2] = [1.2, 3.0];
const LARGE: [f32; 2] = [7.5, 9.95];
const PEEL: f32 = 11.05;
/// Seconds after a click burst it: the same.
const PEELED: f32 = 1.85;
const CLEAN: f32 = 4.5;
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Cool, reactions: OWN };

/// While a bubble of its own is there, or about to be: what needs its mouth waits.
const BLOWS: Touched = Touched { hangs: &[], temper: Temper::Cool, reactions: WAITS };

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
    // Leaning, so it only hangs; the tip lies over to the side that is free.
    p.tail = Tail::hangs(1.0).tip(14.0, 0.0);
    p
}
/// Arms crossed: the left one under, its hand behind the right upper arm; the right hand lies on the left one.
fn crossed(ctx: &Ctx, hold: f32) -> [Hand; 2] {
    [
        hand(ctx, 0, Space::Chest, vec3(0.125, -0.105, 0.165), vec3(1.0, 0.12, -0.25), vec3(0.2, 0.0, -1.0), vec3(-0.75, -0.6, 0.35)).held(hold),
        hand(ctx, 1, Space::Chest, vec3(-0.14, -0.035, 0.205), vec3(-1.0, 0.32, -0.12), vec3(-0.15, 0.0, -1.0), vec3(0.75, -0.6, 0.35)).held(hold),
    ]
}

const PINK: Vec3 = vec3(0.90, 0.24, 0.42);
/// Where this one's mouth is, from the head.
fn lips(ctx: &Ctx) -> Vec3 {
    let b = &ctx.body;
    vec3(0.0, b.eyes_up - 0.43 * b.head_up, b.head_front)
}
/// How large the bubble is over a breath from `a` to the bang at `b`: it comes in puffs.
fn size(t: f32, a: f32, b: f32, most: f32) -> f32 {
    if t < a || t >= b {
        return 0.0;
    }
    let x = span(t, a, b);
    let puffs = x - 0.030 * (x * 6.0 * TAU).sin();
    most * (0.10 + 0.90 * puffs.clamp(0.0, 1.0).powf(0.85)) * smooth(x / 0.05)
}
/// The jaw goes round, in no hurry.
fn chew(t: f32) -> f32 {
    0.5 - 0.5 * (t * TAU * 1.5).cos()
}
fn soft(at: Anchor, size: f32, color: Vec4) -> Sprite {
    Sprite { at, size, color, add: 0.0, dot: Dot::Soft, ..Sprite::default() }
}
fn bubble(f: &mut Frame, ctx: &Ctx, t: f32, r: f32) {
    if r <= 0.0 {
        return;
    }
    let l = lips(ctx);
    let w = 1.0 + 0.03 * (t * 14.0).sin();
    let at = l + vec3(0.0, -0.004 - 0.11 * r, 0.85 * r);
    // Thinner as it grows: the light comes through.
    let thin = 1.0 - 0.42 * (r / 0.14).min(1.0);
    f.props.push(Prop { opacity: thin, ..part(Solid::Sphere, at, vec3(2.0 * r * w, 2.0 * r * (2.0 - w), 2.0 * r), PINK).metal(0.0, 0.08).worn(Part::Head) });
    f.props.push(part(Solid::Sphere, l - vec3(0.0, 0.004, 0.0), vec3(0.030, 0.026, 0.026), PINK * 0.8).metal(0.0, 0.3).worn(Part::Head));
    f.fx.push(Fx::Sprite(Sprite { add: 0.7, ..soft(Anchor::On(Part::Head, at + vec3(0.42, 0.48, 0.80) * r), 0.34 * r, vec4(1.0, 0.92, 0.95, 0.75)) }));
    if r > 0.025 {
        f.bubble = Some(Bubble { on: Part::Head, at, round: r * 1.05, does: "bursts-on-its-nose" });
    }
}
/// `x`: seconds since it burst, as large as `r`.
fn bang(f: &mut Frame, ctx: &Ctx, x: f32, r: f32) {
    if !(0.0..0.7).contains(&x) {
        return;
    }
    let l = Anchor::On(Part::Head, lips(ctx) + vec3(0.0, 0.0, 0.8 * r));
    // A thin line of a ring that is gone before one has seen it.
    let ring = span(x, 0.0, 0.13);
    if ring < 1.0 {
        let wide = 2.0 * r * (1.0 + 0.40 * Ease::Out.at(ring));
        let line = Prop { bend: 0.05, opacity: 0.75 * (1.0 - ring), ..part(Solid::Torus, lips(ctx) + vec3(0.0, 0.0, 0.8 * r), vec3(wide, 0.35 * wide, wide), PINK) };
        f.props.push(line.turned(0.0, 90.0, 0.0).worn(Part::Head));
    }
    let c = PINK.extend(0.95);
    f.fx.push(Fx::Emit(Emitter { now: x, at: l, born: Born::Sphere(0.6 * r), start: 0.0, count: 14, life: [0.3, 0.55], burst: [0.5, 1.1], pull: vec3(0.0, -2.0, 0.0), drag: 2.2, size: [0.026, 0.020, 0.008], color: [c, c, c * vec4(1.0, 1.0, 1.0, 0.0)], add: 0.0, dot: Dot::Soft, stretch: 0.03, seed: 4, ..Emitter::default() }));
}
/// Rings of the skin from its middle out, corners in each, and how many of the rings are drawn out into the string.
const RINGS: usize = 24;
const ROUND: usize = 72;
const STRING: usize = 12;
/// How large and how thick the skin is round its middle: thin, with runs, folds and a hem that is nowhere the same.
fn skin(ring: usize, a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    let x = ring as f32 / RINGS as f32;
    // Wider than high, and it wants to go down: two runs, one longer than the other.
    let run = |at: f32, wide: f32| (-((a - at) / wide).powi(2)).exp();
    let most = (0.058 * s).hypot(if c > 0.0 { 0.040 * c } else { 0.043 * c });
    let uneven = 1.0 + 0.10 * (3.0 * a + 0.6).sin() + 0.075 * (5.0 * a - 1.1).sin() + 0.05 * (9.0 * a + 2.0).sin() + 0.42 * run(3.50, 0.13) + 0.24 * run(2.72, 0.10) + 0.22 * run(5.15, 0.13) + 0.20 * run(1.05, 0.11);
    // (The last ring is the hem, turned in behind it.)
    let last = ring == RINGS;
    let r = most * uneven * if last { 0.955 } else { x * (RINGS as f32 / (RINGS - 1) as f32) };
    let (px, py) = (s * r, c * r);
    // Over the tip of a nose and what is round it.
    let lies = -(2.0 * px * px + 2600.0 * px.powi(4)) - if py > 0.0 { 6.0 * py * py } else { 3.0 * py * py + 1500.0 * py.powi(4) };
    let folds = 0.0016 * ((70.0 * px + 95.0 * py).sin() + (130.0 * px - 60.0 * py + 1.3).sin()) + 0.0022 * (7.0 * a + 40.0 * r).sin() * x;
    let hem = 0.0030 * (-((x - 0.90) / 0.05).powi(2)).exp();
    vec3(px, py, lies + folds + hem - if last { 0.016 } else { 0.0 })
}
/// All over its nose and mouth: `k` how much is still there, `drawn` how far it is pulled out toward the hand.
fn on_nose(f: &mut Frame, ctx: &Ctx, k: f32, drawn: f32) {
    if k <= 0.01 {
        return;
    }
    static M: OnceLock<Mesh> = OnceLock::new();
    let mut m = M
        .get_or_init(|| {
            let mut m = Mesh::default();
            for ring in 0..=RINGS {
                for i in 0..ROUND {
                    let p = skin(ring, i as f32 / ROUND as f32 * TAU);
                    m.positions.push(p);
                    // Paler where it is stretched thin.
                    let thin = 0.5 + 0.5 * (90.0 * p.x + 0.7).sin() * (75.0 * p.y - 0.4).cos();
                    m.colors.push((PINK * (0.86 + 0.20 * thin)).extend(1.0));
                    if ring < RINGS {
                        let (a, b) = ((ring * ROUND + i) as u32, (ring * ROUND + (i + 1) % ROUND) as u32);
                        m.indices.extend([a, b, a + ROUND as u32, b, b + ROUND as u32, a + ROUND as u32]);
                    }
                }
            }
            m.materials.push(Material { rough: 0.34, ..Material::default() });
            m
        })
        .clone();
    // Its middle is drawn out to a string that gets thin; let go of at the nose, all of it goes to the fingers.
    let to = PULLED * drawn;
    let side = Vec3::Y.cross(PULLED).normalize();
    let up = PULLED.cross(side).normalize();
    let out = smooth(drawn / 0.25);
    let grown = 0.35 + 0.65 * k;
    for (n, p) in m.positions.iter_mut().enumerate() {
        let (ring, a) = (n / ROUND, (n % ROUND) as f32 / ROUND as f32 * TAU);
        *p = vec3(p.x * grown, p.y * grown, p.z * grown * grown + 0.006 * (1.0 - k));
        if ring <= STRING && out > 0.0 {
            let x: f32 = 1.0 - ring as f32 / STRING as f32;
            let r: f32 = (0.0050 + 0.0075 * (1.0 - x).powi(3) * k + 0.0065 * smooth((x - 0.70) / 0.2)) * (1.0 - smooth((x - 0.90) / 0.10)).sqrt();
            let round = side * a.sin() + up * a.cos();
            // (Its end is between the fingers.)
            let string = (to + vec3(0.022, -0.006, 0.004) * out) * x - Vec3::Y * 0.05 * drawn * x * (1.0 - x) + round * r;
            let w = out * smooth((1.0 - ring as f32 / STRING as f32) / 0.35);
            *p = p.lerp(string, w);
        }
        *p += to * (1.0 - k) * if ring <= STRING { ring as f32 / STRING as f32 } else { 1.0 };
    }
    let at = ctx.nose() + vec3(0.0, -0.009, ON_IT);
    f.meshes.push(MeshProp::new(&m.new(), at, Quat::IDENTITY).worn(Part::Head).keyed(81));
}
/// How far before the tip of its nose the skin is.
const ON_IT: f32 = 0.030;
/// The gum on its face from the bang on, `x` seconds ago, till it is off at `off`.
fn stuck(f: &mut Frame, ctx: &Ctx, x: f32, off: f32) {
    if x >= 0.0 && x < off + 0.4 {
        on_nose(f, ctx, smooth(x / 0.05) * (1.0 - smooth((x - off - 0.18) / 0.14)), Ease::InOut.over(x, off - 0.12, off + 0.22));
    }
}
/// How far from the nose it comes off.
const PULLED: Vec3 = vec3(0.085, -0.05, 0.10);
/// Two fingers at its nose; and then at its lips: it is still good.
fn peels(ctx: &Ctx, drawn: f32, eats: f32) -> Hand {
    let n = (ctx.nose() + PULLED * drawn).lerp(lips(ctx) + vec3(0.012, -0.012, 0.012), eats);
    hand_at(ctx, 1, Space::Head, n + vec3(0.055, -0.045, 0.055), vec3(-0.62, 0.62, -0.30), vec3(-0.45, -0.15, -0.88), vec3(0.95, -0.9, 0.05))
}
const PINCH: Fingers = Fingers { thumb: 0.42, index: 0.50, middle: 0.62, ring: 0.78, little: 0.82, spread: 0.0 };

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    if t > TOUCH {
        f.held = Upheld::Leans(0);
    }
    let gait = Gait { step: 0.58, arms: 15.0, ..Gait::SWAGGER };
    const STEPS: u32 = 5;
    let start = TOUCH - 0.02 - 5.0 * gait.step;
    let path = |t: f32| {
        let k = along(t, start, STEPS, &gait);
        let from = vec3(-1.05, 0.0, -2.64);
        Root {
            pos: from.lerp(mark().pos, k) + vec3(0.16, 0.0, 0.0) * (k * std::f32::consts::PI).sin(),
            yaw: track(t, &[(0.55, 26.0, Ease::Hold), (1.55, 14.0, Ease::InOut)]),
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
        easy.tail = Tail::hangs(0.6);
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
    f.face.jaw += 0.17 * chew(t - IN) * (1.0 - window(t, 3.95, 4.5, 0.15));
    f.face.pucker += 0.18 * chew(t - IN);
    breathe(&mut f.pose, &mut f.face, window(t, 3.05, 4.3, 0.45), 1.6);
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = if t < SMALL[1] || (LARGE[0] - 1.4..PEEL + 0.7).contains(&t) || t > IDLE - 0.3 { BLOWS } else { TOUCHED };
    f.held = Upheld::Leans(0);
    f.root = mark();
    f.feet = stance(ctx);
    // Two bubbles, the second one too large; what a click burst is gone, and so is the next one until it is off its nose.
    let mine = ctx.burst.filter(|b| b.0 < CLEAN);
    let there = f32::from(u8::from(mine.is_none()));
    let small = if t < SMALL[1] - 0.45 { size(t, SMALL[0], SMALL[1], 0.075) } else { size(SMALL[1] - 0.45, SMALL[0], SMALL[1], 0.075) * (1.0 - Ease::In.over(t, SMALL[1] - 0.45, SMALL[1] - 0.2)) };
    let large = size(t, LARGE[0], LARGE[1], 0.145);
    let blows = |t: f32| there * (window(t, SMALL[0] - 0.3, SMALL[1] - 0.3, 0.3) + window(t, LARGE[0] - 0.35, LARGE[1] + 0.02, 0.35)).min(1.0);
    let shock = |t: f32| there * window(t, LARGE[1], PEEL + 0.1, 0.05);
    let bang_at = |t: f32| there * window(t, LARGE[1], LARGE[1] + 0.64, 0.11);
    let ankle = window(t, 5.0, 6.6, 0.3) * (0.5 - 0.5 * ((t - 5.0) * 1.9 * std::f32::consts::TAU).cos());
    f.feet[1].roll += 7.0 * ankle;
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = leaning();
        p.hips.x += 0.006 * wave(t, IDLE, 2, 0.1);
        p = p.torso(j(0.0, 0.0, 0.8 * wave(t, IDLE, 2, 0.2)));
        p = p.gaze(j(-4.0, 0.0, 6.0) * window(t, 13.2, 14.2, 0.3));
        // Its head goes back from the thing as it grows.
        let x = there * span(t, LARGE[0], LARGE[1]) * window(t, LARGE[0], LARGE[1], 0.02);
        p = p.gaze(j(-7.0, 0.0, -5.0) * x + j(-9.0, 0.0, 0.0) * bang_at(t) + j(6.0, 0.0, 3.0) * there * window(t, LARGE[1] + 0.4, PEEL + 0.1, 0.25));
        p = p.torso(j(-3.0, 0.0, 0.0) * (x + 1.4 * bang_at(t)));
        p.arm_l.shrug += 9.0 * bang_at(t);
        p.arm_r.shrug += 9.0 * bang_at(t);
        // Bored, tip only. It holds its breath as the thing grows, puffs up at the bang, and then it is annoyed: twice.
        let bang = there * LARGE[1] + (1.0 - there) * 99.0;
        p.tail = p.tail.tip(0.0, 26.0 * wave(t, IDLE, 4, 0.1)) + Tail { lift: 10.0 * x, still: 0.6 * x, ..Tail::default() } + Tail::puffed() * bang_at(t) + Tail::flick(t - bang - 1.05, 44.0) + Tail::flick(t - bang - 1.55, 36.0) + Tail::flick(t - 13.1, -28.0);
        p
    });
    drift(&mut f.pose, t, IDLE, 51, 0.8);
    f.hands = crossed(ctx, 1.0);
    f.hand_space = [Space::Chest; 2];
    // Fine, a greeting: two fingers leave the brow, and the arm goes back to where it was.
    let out = Ease::InOut.over(t, 12.5, 13.1) * (1.0 - Ease::InOut.over(t, 14.0, 14.7));
    let flick = Ease::InOut.over(t, 13.25, 13.5);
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
    f.hands[1].pos.z += 0.09 * window(t, 12.5, 13.1, 0.3) + 0.09 * window(t, 14.0, 14.7, 0.3);
    let off = there * Ease::InOut.over(t, PEEL - 0.65, PEEL - 0.12) * (1.0 - Ease::InOut.over(t, PEEL + 0.75, PEEL + 1.30));
    let to_nose = peels(ctx, Ease::InOut.over(t, PEEL - 0.12, PEEL + 0.22), Ease::InOut.over(t, PEEL + 0.28, PEEL + 0.58));
    f.over.push(Over { hand: 1, hold: off, goal: Reach::To(Space::Head, to_nose) });
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(Fingers { thumb: 0.6, index: 0.02, middle: 0.04, ring: 0.85, little: 0.9, spread: 0.0 }, out);
    f.pose.arm_r.fingers = f.pose.arm_r.fingers.mix(PINCH, off);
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
        smile_l: 0.8 * (1.0 - blows(t)) * (1.0 - shock(t)),
        smile_r: 0.2 * (1.0 - blows(t)),
        brow_up_r: 0.5 * window(t, 12.9, 14.9, 0.25) + 0.3,
        ..Face::default()
    };
    // The jaw works when there is nothing to blow; nothing at all moves when that bursts, but its eyes.
    let (b, s) = (blows(t), shock(t));
    let c = chew(t) * (1.0 - b) * (1.0 - s);
    let big = there * smooth((large - 0.055) / 0.06);
    f.face.jaw += 0.18 * c;
    f.face.pucker += 0.9 * b + 0.18 * c;
    f.face.cheek_puff += 0.80 * b;
    f.face = f.face.brows(0.5 * big + 0.6 * s).ears(0.2 * big, 0.0, 0.5 * bang_at(t)).blink(blinks(t, IDLE, 4, 17) * (1.0 - big)).blink(hit(t, LARGE[1], 0.03, 0.12) * there);
    let open = 1.0 - 0.9 * (0.6 * big + s).min(1.0);
    (f.face.blink_l, f.face.blink_r) = (f.face.blink_l * open.max(f32::from(t > LARGE[1]) * hit(t, LARGE[1], 0.03, 0.12)), f.face.blink_r * open.max(f32::from(t > LARGE[1]) * hit(t, LARGE[1], 0.03, 0.12)));
    f.face.wide += 0.45 * big + 0.55 * s;
    match mine {
        Some((x, r)) => {
            bang(&mut f, ctx, x, r);
            stuck(&mut f, ctx, x, PEELED);
        }
        None => {
            bubble(&mut f, ctx, t, small.max(large));
            bang(&mut f, ctx, t - LARGE[1], 0.145);
            stuck(&mut f, ctx, t - LARGE[1], PEEL - LARGE[1]);
        }
    }
    f.face.ear_back_l = 0.3 * window(t, 7.4, 7.7, 0.11);
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.1);
    let you = you(ctx);
    let near = f.root.point(vec3(-0.08, ctx.body.eyes - 0.06, 0.62));
    let at = glances(
        t,
        IDLE,
        &[
            (0.0, you),
            (1.9, vec3(2.4, ctx.body.eyes + 0.1, 3.0)),
            (6.9, page(ctx)),
            (LARGE[0] + 0.7, if there > 0.0 { near } else { you }),
            (PEEL + 0.3, you),
            (14.9, vec3(2.0, ctx.body.eyes - 0.4, 3.4)),
            (15.7, you),
        ],
    );
    f.look.head = 0.4;
    toward_pointer(ctx, &mut f, at, 0.45);
    f.look.cross = f.look.cross.max(there * 0.75 * smooth((t - LARGE[0] - 1.1) / 0.4) * (1.0 - smooth((t - PEEL) / 0.2)));
    f
}

// Touched.
/// Up at once, down slower; 0 before `at`.
fn hit(t: f32, at: f32, up: f32, down: f32) -> f32 {
    if t <= at { 0.0 } else { Ease::Out.over(t, at, at + up) * (1.0 - Ease::InOut.over(t, at + up, at + up + down)) }
}
const OWN: &[Reaction] = &[
    // (Only when somebody bursts its bubble: `Frame::bubble`.)
    Reaction::click("bursts-on-its-nose", &[], Arms::Right, 4.2, bursts).nth(u32::MAX, u32::MAX),
    Reaction::click("pops-one-at-you", &[], Arms::None, 2.8, pops).with(pops_fx),
    Reaction::click("want-one", &[], Arms::Right, 3.0, want_one).with(stick),
    Reaction::click("swallowed-it", &[], Arms::Right, 3.2, swallowed).nth(3, 99),
    Reaction::click("only-its-eyes-move", &[], Arms::None, 2.8, only_eyes),
    Reaction::click("did-not-notice", &[], Arms::None, 3.2, whistles).nth(1, 3),
    Reaction::click("two-fingers", &[], Arms::Right, 2.5, salutes),
    Reaction::click("blows-its-hair-up", &[], Arms::None, 2.4, puffs),
    Reaction::click("all-right-a-smile", &[], Arms::None, 3.0, gives_in).nth(3, 99),
    Reaction::pulled("looks-at-its-nails", &[], Arms::Right, 3.2, nails),
    Reaction::pulled("settles-back", &[], Arms::None, 2.8, settles),
    Reaction::pulled("really", &[], Arms::None, 2.8, really),
    // Shared ones.
    Reaction { arms: Arms::Right, ..recycled::TOO_SLOW },
    recycled::TEETH,
    Reaction { arms: Arms::Right, ..recycled::ONE_ROUND },
    recycled::THE_SPOT,
];
const LIDS: f32 = 0.34;
fn cool() -> Face {
    Face { blink_l: LIDS, blink_r: LIDS, smile_l: 0.45, smile_r: 0.1, ..Face::default() }
}
const WAITS: &[Reaction] = &[
    Reaction::click("bursts-on-its-nose", &[], Arms::Right, 4.2, bursts).nth(u32::MAX, u32::MAX),
    Reaction::click("only-its-eyes-move", &[], Arms::None, 2.8, only_eyes),
    Reaction::click("two-fingers", &[], Arms::Right, 2.5, salutes),
    Reaction::pulled("settles-back", &[], Arms::None, 2.8, settles),
    Reaction::pulled("really", &[], Arms::None, 2.8, really),
];
/// Bang. Nothing in its face moves. Its eyes go to its nose; to you; it pulls the stuff off, and it is still good.
fn bursts(m: &Moment) -> Does {
    let t = m.t;
    // (Counted from the bang, that was a moment before this.)
    let at = m.ctx.burst.map_or(t, |b| b.0.min(t + 0.4));
    let bang = hit(t, 0.0, 0.08, 0.35);
    let sees = window(at, 0.10, 0.95, 0.10);
    let k = window(at, PEELED - 0.75, PEELED + 1.25, 0.50);
    let (drawn, eats) = (Ease::InOut.over(at, PEELED - 0.12, PEELED + 0.22), Ease::InOut.over(at, PEELED + 0.28, PEELED + 0.58));
    let still = 1.0 - smooth((at - PEELED - 0.2) / 0.3);
    let fine = smooth((at - PEELED - 0.7) / 0.3);
    let near = m.root.point(vec3(-0.08, m.ctx.body.eyes - 0.06, 0.62));
    let face = Face { wide: 0.8 * bang + 0.35 * sees, blink_l: 0.55 * (still - sees).max(0.0), blink_r: 0.55 * (still - sees).max(0.0), jaw: 0.18 * chew(at) * fine, brow_up_r: 0.9 * fine, smile_l: 0.7 * fine, ..Face::default() }
        .brows(0.8 * bang + 0.4 * sees)
        .ears(0.0, 0.2 * still, 0.6 * bang)
        .blink(hit(t, 0.0, 0.03, 0.10))
        .blink(blink_at(at, 1.0).max(blink_at(at, PEELED + 0.9)))
        .blink(LIDS * fine);
    let mut d = Does { head: 0.35, ..Does::at(if at < 0.95 { near } else { m.you }, face) }.arm(1, k, PINCH, Space::Head, peels(m.ctx, drawn, eats));
    d.cross = 0.8 * sees;
    d.gaze(j(-10.0 * bang + 5.0 * sees - 3.0 * fine, 0.0, 5.0 * fine)).torso(j(-5.0 * bang, 0.0, 0.0)).shrug(9.0 * bang)
}
const QUICK: [f32; 2] = [0.30, 1.35];
/// A small one, just for you: pop.
fn pops(m: &Moment) -> Does {
    let t = m.t;
    let blow = window(t, 0.12, QUICK[1], 0.16);
    let after = window(t, QUICK[1] + 0.05, 2.7, 0.2);
    let bang = hit(t, QUICK[1], 0.08, 0.4);
    let face = Face { cheek_puff: 0.7 * blow, pucker: 0.9 * blow, wide: 0.3 * bang, smile_l: 0.8 * after, brow_up_r: 0.8 * after, jaw: 0.16 * chew(t) * after, blink_l: LIDS, blink_r: LIDS, ..Face::default() }.ears(0.0, 0.0, 0.4 * bang);
    Does { head: 0.7, ..Does::at(m.you, face) }.torso(j(2.0 * blow - 4.0 * bang, 0.0, 0.0)).gaze(j(-3.0 * blow - 6.0 * bang - 3.0 * after, 0.0, 6.0 * after))
}
fn pops_fx(m: &Moment, w: f32, f: &mut Frame) {
    // (Not a second one beside the one that is there.)
    if w > 0.5 && m.ctx.burst.is_none_or(|b| b.0 > CLEAN) {
        // (A click on that is one more on its face.)
        let own = f.bubble;
        bubble(f, m.ctx, m.t, size(m.t, QUICK[0], QUICK[1], 0.080));
        f.bubble = own;
        bang(f, m.ctx, m.t - QUICK[1], 0.080);
    }
}
/// A stick of it, held out between two fingers.
fn want_one(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.1, 2.45, 0.42);
    let tick = window(t, 0.95, 1.25, 0.14) + window(t, 1.4, 1.7, 0.14);
    let goal = hand(m.ctx, 1, Space::Chest, vec3(0.17, 0.04 + 0.02 * tick, 0.42), vec3(-0.35, 0.55, 0.75), vec3(-0.5, 0.25, -0.6), vec3(0.8, -1.0, 0.0));
    let face = Face { jaw: 0.18 * chew(t), brow_up_l: 0.7 * tick, ..cool() };
    let face = Face { brow_up_r: 0.8 * tick, smile_l: 0.7 * k, ..face };
    Does { head: 0.6, ..Does::at(m.you, face) }.arm(1, k, PINCH, Space::Chest, goal).gaze(j(-4.0 * tick, 0.0, 5.0 * k))
}
fn stick(m: &Moment, w: f32, f: &mut Frame) {
    let k = window(m.t, 0.35, 2.2, 0.2) * w;
    if k > 0.02 {
        let at = m.palms[1] + m.root.rot() * vec3(-0.075, 0.075, 0.045);
        let turn = |p: Prop| Prop { opacity: k, ..p.turned(m.root.yaw - 12.0, 0.0, -18.0) };
        f.props.push(turn(part(Solid::Box, at, vec3(0.034, 0.100, 0.007), PINK).metal(0.0, 0.5)));
        f.props.push(turn(part(Solid::Box, at + vec3(0.0, -0.018, 0.0), vec3(0.036, 0.062, 0.009), vec3(0.7, 0.72, 0.72)).metal(0.6, 0.35)));
    }
}
/// Gulp. A hand to its throat. Gone. Nothing happened.
fn swallowed(m: &Moment) -> Does {
    let t = m.t;
    let gulp = hit(t, 0.25, 0.12, 0.35);
    let k = window(t, 0.35, 2.2, 0.42);
    let fine = window(t, 2.1, 3.1, 0.22);
    let goal = hand_at(m.ctx, 1, Space::Chest, m.ctx.at_chest(vec3(0.02, 0.105, 0.20)), vec3(-0.85, 0.5, 0.0), vec3(0.0, 0.1, -1.0), vec3(1.0, -0.8, 0.1));
    let face = Face { wide: 0.7 * k, pucker: 0.3 * k, pupils: -0.3 * k, blink_l: LIDS * fine, blink_r: LIDS * fine, smile_l: 0.6 * fine, ..Face::default() }.brows(0.8 * k).ears(0.0, 0.0, 0.7 * k).blink(blink_at(t, 1.1).max(blink_at(t, 1.45)));
    Does { head: 0.6, ..Does::at(m.you, face) }.arm(1, k, Fingers { spread: 0.2, ..fingers(0.08) }, Space::Chest, goal).gaze(j(7.0 * gulp - 4.0 * fine, 0.0, 5.0 * fine)).shrug(7.0 * gulp + 2.0 * k)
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
