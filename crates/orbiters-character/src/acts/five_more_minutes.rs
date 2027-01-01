//! Floats down asleep in a ball, carried by its own sleep bubble, until that pops. It gets up because it must, and sleeps on standing.
use super::kit::*;
use super::recycled;

const IDLE: f32 = 18.0;
const POP: f32 = 1.25;

pub const ACT: Act = Act { id: "five-more-minutes", intro_len: 6.0, idle_len: IDLE, echo: 0.0, crossfade: 0.9, brings: Brings::Nothing, still: Still { at: 13.9, x: 0.0, low: 0.85, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Sleepy, reactions: OWN };

fn mark() -> Root {
    Root::at(vec3(0.025, 0.0, 0.0), 20.0)
}
/// The feet never move: it sits behind them and stands up over them.
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.15, 7.0);
    [l.moved(0.05, 0.0, -8.0), r.moved(-0.02, 0.0, 2.0)]
}

/// How high it still floats; the bubble pops a hand above the ground.
fn floats(t: f32) -> f32 {
    const LEFT: f32 = 0.24;
    if t < POP {
        track(t, &[(-0.75, 3.3, Ease::Hold), (POP, LEFT, Ease::InOut)]) + 0.012 * (t * 7.0).sin() * (1.0 - smooth((t - POP + 0.2) / 0.2))
    } else {
        (LEFT - 5.2 * (t - POP).powi(2)).max(0.0)
    }
}
const LAND: f32 = POP + 0.215;

/// Everything hangs: shoulders, arms, spine, tail.
fn slouch() -> Pose {
    let mut p = stand::relaxed() + stand::shift(1.05);
    p.hips += vec3(0.0, -0.05, 0.035);
    p.pelvis.pitch = -5.0;
    p.spine += j(7.0, 0.0, 0.0);
    p.chest += j(13.0, -3.0, 0.0);
    p.upper_chest += j(9.0, 0.0, 0.0);
    p.neck += j(13.0, 0.0, 5.0);
    p.head += j(-19.0, 0.0, 11.0);
    p.arm_r = Arm {
        shrug: -8.0,
        reach: 12.0,
        fwd: 9.0,
        side: 19.0,
        twist: 26.0,
        elbow: 17.0,
        forearm: 40.0,
        wrist: 10.0,
        fingers: Fingers::RELAXED,
        ..Arm::default()
    };
    p.arm_l = Arm { fwd: 15.0, side: 11.0, elbow: 24.0, ..p.arm_r };
    p.tail = Tail::tucked(-0.9).brisk(-0.7);
    p
}
fn on_neck(ctx: &Ctx, hold: f32, rub: f32) -> Hand {
    hand(ctx, 0, Space::Chest, vec3(-0.075, 0.305 + 0.025 * rub, -0.13), vec3(0.8, 0.45 + 0.35 * rub, -0.15), vec3(0.35, -0.1, 0.9), vec3(-0.8, 0.45, 0.1))
        .held(hold)
}

/// Sitting on the ground, knees up, arms round them, head on them.
fn ball() -> Pose {
    let mut p = Pose {
        pelvis: j(-22.0, 0.0, 0.0),
        spine: j(22.0, 0.0, 0.0),
        chest: j(24.0, 0.0, -2.0),
        upper_chest: j(16.0, 0.0, -3.0),
        neck: j(14.0, -14.0, -5.0),
        head: j(4.0, -28.0, -17.0),
        ..Pose::default()
    };
    let a = Arm { reach: 16.0, fwd: 50.0, side: 14.0, elbow: 50.0, fingers: fingers(0.35), ..Arm::default() };
    p = p.arms(a);
    // Round itself on the ground, like a blanket.
    p.tail = Tail { lift: 14.0, side: -60.0, sway: -170.0, brisk: -0.7, ..Tail::default() };
    p
}
fn hips(ctx: &Ctx, t: f32) -> Vec3 {
    let seat = ctx.seat() - 1.0;
    curve(
        t,
        &[
            (2.35, vec3(0.0, seat, -0.50)),
            (2.75, vec3(-0.01, seat + 0.005, -0.49)),
            (3.1, vec3(0.0, -0.62, -0.24)),
            (3.45, vec3(0.01, -0.30, -0.10)),
            (3.85, vec3(0.03, -0.09, -0.02)),
            (4.15, slouch().hips),
        ],
    )
}

fn body(ctx: &Ctx, t: f32) -> Pose {
    let b = ball();
    // The start of the pop: head and shoulders up, then all of it sinks again.
    let mut awake = b;
    awake.chest.pitch = 9.0;
    awake.upper_chest.pitch = 6.0;
    awake.neck = j(2.0, -4.0, 4.0);
    awake.head = j(-6.0, -6.0, 6.0);
    let mut again = b;
    again.neck.pitch = 12.0;
    again.head = j(4.0, -20.0, -18.0);
    // Over the feet, head first, the back still round.
    let mut push = b;
    push.pelvis = j(26.0, 0.0, 0.0);
    push = push.torso(j(6.0, 0.0, 4.0));
    push.neck = j(4.0, 0.0, 0.0);
    push.head = j(-22.0, 0.0, 0.0);
    push.tail = Tail::counter(-0.7);
    let hang = Arm { shrug: -8.0, reach: 14.0, fwd: 6.0, side: 6.0, elbow: 12.0, twist: 14.0, wrist: 8.0, fingers: Fingers::RELAXED, ..Arm::default() };
    push = push.arms(Arm { fwd: 34.0, side: 16.0, elbow: 22.0, ..hang });
    // Up, but the trunk still hangs from the hips.
    let mut hung = slouch().arms(hang).torso(j(20.0, 0.0, 0.0));
    hung.arm_l.fwd = 24.0;
    hung.arm_r.fwd = 22.0;
    hung.pelvis.pitch = 8.0;
    hung.neck.pitch = 14.0;
    hung.head = j(6.0, 0.0, 6.0);
    // The stretch: up through the hands, back hollow, one arm holding the other's wrist by feel.
    let mut long = stand::relaxed();
    long.pelvis = j(7.0, 0.0, 2.0);
    long.spine = j(-9.0, 0.0, -4.0);
    long.chest = j(-15.0, 0.0, -6.0);
    long.upper_chest = j(-10.0, 0.0, -4.0);
    long.neck = j(-6.0, 0.0, 0.0);
    long.head = j(-14.0, 0.0, 6.0);
    long.arm_l = Arm { shrug: 14.0, fwd: 142.0, side: 34.0, elbow: 78.0, twist: 42.0, forearm: 10.0, wrist: -18.0, fingers: Fingers::OPEN, ..Arm::default() };
    long.arm_r = Arm { shrug: 14.0, fwd: 150.0, side: 24.0, elbow: 40.0, twist: 50.0, forearm: 10.0, wrist: -26.0, fingers: Fingers::OPEN, ..Arm::default() };
    // The stretch goes out at its tip.
    long.tail = Tail { still: 0.5, ..Tail::trails(-0.5).tip(56.0, 0.0) };
    // Arms fold on their way up.
    let mut fold = hung.mix(long, 0.35);
    let bent = Arm { shrug: 6.0, fwd: 52.0, side: 46.0, elbow: 118.0, twist: 0.0, wrist: 14.0, fingers: fingers(0.7), ..Arm::default() };
    fold = fold.arms(bent);
    let drop = slouch().torso(j(9.0, 0.0, 0.0)).gaze(j(16.0, 0.0, 0.0));
    let mut p = track(
        t,
        &[
            (POP, b, Ease::Hold),
            (POP + 0.17, awake, Ease::InOut),
            (POP + 0.55, awake.torso(j(-1.0, 0.0, 0.0)), Ease::InOut),
            (2.3, again, Ease::InOut),
            (2.62, again.torso(j(-7.0, 0.0, 0.0)), Ease::InOut),
            (3.12, push, Ease::InOut),
            (3.62, hung, Ease::InOut),
            (4.05, fold, Ease::InOut),
            (4.62, long, Ease::Strong),
            (5.12, long.torso(j(-3.0, 0.0, -3.0)), Ease::InOut),
            (5.52, drop, Ease::InOut),
            (6.3, slouch(), Ease::Over(0.08)),
        ],
    );
    p.hips = hips(ctx, t);
    // It sits down hard: the spine gives, the head after it.
    let thud = wobble(t - LAND, 2.2, 0.16);
    p = p.torso(j(9.0, 0.0, 0.0) * thud).gaze(j(8.0, 0.0, 0.0) * wobble(t - LAND - 0.05, 2.2, 0.16));
    p.tail += Tail::puffed() * (0.9 * window(t, POP, LAND + 0.1, 0.1));
    // On its toes at the top of the stretch, and down it comes.
    let tall = Ease::InOut.over(t, 4.2, 4.65) * (1.0 - Ease::In.over(t, 5.12, 5.32));
    p.hips.y += 0.085 * tall;
    p.hips.z += 0.03 * tall;
    p.hips.y -= 0.05 * window(t, 5.28, 5.8, 0.18);
    // It trembles when it is longest.
    let shiver = window(t, 4.62, 5.14, 0.15) * (t * 71.0).sin();
    p.arm_l.side += 1.1 * shiver;
    p.arm_r.side -= 1.0 * shiver;
    p.torso(j(0.3, 0.0, 0.5) * shiver)
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    let high = floats(t);
    f.root.pos.y = high;
    f.root.pos.x += 0.03 * (t * 3.1).sin() * smooth(high - 0.2);
    for foot in &mut f.feet {
        foot.pos.y += high;
        foot.pos.x += f.root.pos.x - mark().pos.x;
    }
    f.pose = overlap(t, Lag::default(), |t| body(ctx, t));
    let toes = Ease::InOut.over(t, 4.2, 4.65) * (1.0 - Ease::In.over(t, 5.12, 5.32));
    for foot in &mut f.feet {
        foot.roll = 22.0 * toes + 12.0 * window(t, 2.75, 3.6, 0.3);
    }
    // Arms round the knees; then hands to the ground; then on the knees while it rises.
    let keys = |k: usize| {
        let s = if k == 0 { -1.0 } else { 1.0 };
        let shin = Hand {
            hold: 1.0,
            pos: ctx.fit(Space::Root, vec3(-s * 0.045, 0.27 + 0.03 * k as f32, 0.03 + 0.03 * k as f32)),
            turn: 0.8,
            fingers: vec3(-s, -0.25, 0.1),
            palm: vec3(0.0, 0.0, -1.0),
            elbow_out: -20.0,
        };
        let floor = Hand {
            pos: ctx.fit(Space::Root, vec3(s * 0.25, 0.03, -0.42 - 0.05 * k as f32)),
            fingers: vec3(s * 0.7, -0.15, 0.7),
            palm: vec3(0.0, -1.0, 0.0),
            elbow_out: 0.0,
            ..shin
        };
        let knee = Hand {
            pos: ctx.fit(Space::Root, vec3(s * 0.115, 0.52, 0.17)),
            turn: 0.6,
            fingers: vec3(-s * 0.2, -0.7, 0.7),
            palm: vec3(0.0, -0.7, -0.7),
            elbow_out: -30.0,
            ..shin
        };
        track(
            t,
            &[
                (2.3, shin, Ease::Hold),
                (2.66, floor, Ease::InOut),
                (2.92, floor, Ease::InOut),
                (3.44, knee, Ease::InOut),
                (3.54, knee, Ease::InOut),
                (3.9, Hand { hold: 0.0, ..knee }, Ease::InOut),
            ],
        )
    };
    f.hands = [keys(0), keys(1)];
    f.hand_space = [Space::Root; 2];
    // Eyes: shut, wide, heavy, shut again, one opens.
    let shut_l = track(
        t,
        &[
            (POP, 1.0, Ease::Hold),
            (POP + 0.08, 0.0, Ease::Out),
            (1.75, 0.35, Ease::InOut),
            (2.25, 1.0, Ease::InOut),
            (2.6, 0.95, Ease::InOut),
            (3.2, 0.5, Ease::InOut),
            (4.2, 0.6, Ease::InOut),
            (4.5, 1.0, Ease::InOut),
            (5.3, 1.0, Ease::Hold),
            (5.75, 0.36, Ease::InOut),
        ],
    );
    let shut_r = track(
        t,
        &[
            (POP, 1.0, Ease::Hold),
            (POP + 0.08, 0.0, Ease::Out),
            (1.75, 0.45, Ease::InOut),
            (2.2, 1.0, Ease::InOut),
            (2.45, 1.0, Ease::Hold),
            (2.62, 0.35, Ease::InOut),
            (4.2, 0.6, Ease::InOut),
            (4.5, 1.0, Ease::InOut),
            (5.3, 1.0, Ease::Hold),
            (5.65, 0.42, Ease::InOut),
        ],
    );
    f.face = Face { blink_l: shut_l, blink_r: shut_r, ..Face::default() };
    f.face.wide = 0.8 * window(t, POP, 1.7, 0.1);
    let yawn = window(t, 4.3, 5.35, 0.35);
    f.face.jaw = 0.95 * yawn + 0.25 * window(t, POP, POP + 0.4, 0.08);
    f.face.tongue_out = 0.25 * yawn;
    f.face.sad = 0.35 * Ease::InOut.over(t, 1.7, 2.2);
    f.face = f.face.ears(
        0.35 * yawn + 0.2 * (1.0 - span(t, POP, POP + 0.1)),
        0.4 * (1.0 - span(t, POP, POP + 0.12)) + 0.22 * smooth((t - 2.0) / 0.5),
        0.45 * window(t, POP, POP + 0.6, 0.1),
    );
    f.look = Look { at: you(ctx), eyes: smooth((t - POP) / 0.1), head: 0.75 * window(t, POP + 0.1, 2.3, 0.3) + 0.6 * Ease::InOut.over(t, 5.6, 6.2), body: 0.0, ..Look::default() };
    // Slow sleeping breath, in time with the bubble; a deep one for the yawn.
    let sleep = 0.5 - 0.5 * ((t + 0.1) / 1.3 * std::f32::consts::TAU).cos();
    breathe(&mut f.pose, &mut f.face, if t < POP { sleep } else { yawn + 0.3 * window(t, POP, 2.3, 0.2) }, 1.5);
    if t < POP {
        let size = 0.15 + 0.06 * smooth(t / POP) + 0.03 * sleep;
        f.fx.push(Fx::Sprite(Sprite {
            at: Anchor::On(Part::Mouth, vec3(0.0, 0.0, 0.02 + size * 0.42)),
            size,
            color: vec4(0.55, 0.95, 0.9, 0.75),
            add: 0.6,
            dot: Dot::Bubble,
            ..Sprite::default()
        }));
    } else {
        f.fx.push(Fx::Emit(Emitter {
            now: t - POP,
            at: Part::Mouth.into(),
            born: Born::Sphere(0.06),
            count: 12,
            life: [0.18, 0.4],
            burst: [0.5, 1.1],
            pull: vec3(0.0, -2.2, 0.0),
            drag: 2.0,
            size: [0.022, 0.016, 0.0],
            color: [vec4(0.6, 1.1, 1.0, 0.9); 3],
            seed: 4,
            ..Emitter::default()
        }));
    }
    f.fx.push(Fx::dust(vec3(0.0, 0.0, -0.4), t - LAND, 0.7, 6));
    // Room for the arms at the top of the stretch.
    let room = Ease::InOut.over(t, 3.9, 4.6) * (1.0 - Ease::InOut.over(t, 5.2, 6.2));
    f.camera.height += 0.14 * room;
    f.camera.target.y += 0.06 * room;
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    // It goes under slowly, tips, and catches itself.
    const CATCH: f32 = 9.3;
    let gone = |t: f32| Ease::In.over(t, 5.6, CATCH) * (1.0 - Ease::InOut.over(t, CATCH, CATCH + 0.22));
    let jolt = |t: f32| window(t, CATCH, CATCH + 0.9, 0.12);
    let yawn = |t: f32| window(t, 13.0, 15.6, 0.7);
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = slouch();
        p += stand::shift(0.12 * wave(t, IDLE, 2, 0.2));
        let (g, u, y) = (gone(t), jolt(t), yawn(t));
        p.hips += vec3(-0.05, -0.03, 0.02) * g + vec3(0.02, -0.02, -0.01) * u;
        p = p.torso(j(17.0, 4.0, -7.0) * g + j(-13.0, 0.0, 2.0) * u + j(-9.0, 0.0, 0.0) * y);
        p = p.gaze(j(30.0, 0.0, -10.0) * g + j(-6.0, 0.0, 0.0) * u + j(-9.0, 0.0, 4.0) * y);
        p.arm_r.fwd += 8.0 * g - 6.0 * u;
        p.arm_r.side += 16.0 * u;
        p.arm_r.fingers = p.arm_r.fingers.mix(Fingers::OPEN, u);
        // Limp, and limper as it goes under; wide awake for a moment; and it yawns as well, tip last.
        p.tail = p.tail.mix(Tail::trails(-0.5).tip(44.0, 0.0), 0.75 * y) + Tail { lift: -5.0 * g, ..Tail::default() }.tip(-18.0 * g, 0.0) + Tail::puffed() * (0.75 * u);
        p
    });
    drift(&mut f.pose, t, IDLE, 21, 0.8);
    // A hand goes to the back of the neck, rubs it, and drops again.
    let rub = window(t, 2.3, 3.7, 0.3) * (0.5 - 0.5 * (t * 13.0).cos());
    f.hands[0] = on_neck(ctx, Ease::InOut.over(t, 1.5, 2.3) * (1.0 - Ease::InOut.over(t, 3.7, 4.5)), rub);
    // The other hand covers the yawn.
    let cover = Ease::InOut.over(t, 12.9, 13.7) * (1.0 - Ease::InOut.over(t, 15.1, 16.0));
    f.hands[1] = hand(ctx, 1, Space::Head, vec3(0.045, -0.055, 0.235), vec3(-1.0, 0.12, 0.05), vec3(0.0, 0.1, -1.0), vec3(0.5, -0.8, 0.2)).held(cover);
    f.hand_space = [Space::Chest, Space::Head];
    let heavy = 0.38 + 0.12 * wave(t, IDLE, 2, 0.6);
    let lids = heavy.max(Ease::InOut.over(t, 4.9, 6.6) * (1.0 - Ease::Snap.over(t, CATCH, CATCH + 0.1))).max(yawn(t))
        * (1.0 - 0.95 * window(t, CATCH, CATCH + 1.3, 0.1));
    f.face = Face { blink_l: lids, blink_r: lids + 0.05, sad: 0.3, wide: 0.7 * jolt(t), jaw: 0.8 * yawn(t) + 0.22 * gone(t), ..Face::default() };
    f.face = f.face.blink(blinks(t, IDLE, 5, 3)).ears(0.3 * yawn(t), 0.22 + 0.25 * gone(t) - 0.2 * jolt(t), 0.5 * jolt(t));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 1.3);
    let at = you(ctx).lerp(vec3(-1.5, 0.9, 3.0), window(t, 9.75, 10.5, 0.14)).lerp(page(ctx), window(t, 16.0, 17.4, 0.18));
    f.look.head = 0.6 * (1.0 - gone(t)).max(0.0);
    toward_pointer(ctx, &mut f, at, 0.0);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("grumbles", &[], Arms::None, 2.8, grumbles).nth(1, 2),
    Reaction::click("shoulder-up", &[], Arms::None, 2.8, shoulder_up).nth(1, 2),
    Reaction::click("swats-at-it", &[], Arms::Any, 2.8, swats).nth(1, 3),
    Reaction::click("five-more", &[], Arms::Any, 3.4, five_more).nth(2, 4),
    Reaction::click("wakes-up", &[], Arms::None, 3.6, wakes).nth(3, 99),
    Reaction::pulled("nods-off-again", &[], Arms::None, 3.4, nods_off),
    Reaction::pulled("yawns-at-you", &[], Arms::Any, 3.2, yawns),
    Reaction::pulled("grumbles", &[], Arms::None, 2.8, grumbles),
    // Shared ones.
    recycled::AWAKE,
    recycled::TWO_MINUTES,
    recycled::SNUGGLES,
    recycled::THE_SPOT,
    recycled::TWO_MINUTES_AFTER,
    recycled::AWAKE_AFTER,
];

fn grumbles(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.2, 0.45);
    let mm = (t * 12.0).sin().abs() * window(t, 0.5, 1.5, 0.2);
    let face = Face { frown: 0.45 * k, jaw: 0.10 * mm, pucker: 0.35 * mm, brow_down_l: 0.5 * k, brow_down_r: 0.5 * k, ..Face::default() }.blink(0.95 * k).ears(0.4 * k, 0.3 * k, 0.0);
    // Away from it, the eyes stay shut.
    let mut d = Does::at(m.you, face).gaze(j(5.0 * k, -m.side * 21.0 * k, -m.side * 9.0 * k)).torso(j(3.0 * k, -m.side * 8.0 * k, 0.0)).shrug(6.0 * k - 6.0 * window(t, 1.6, 2.6, 0.35));
    d.look = None;
    d
}
fn shoulder_up(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.05, 2.1, 0.42);
    let face = Face { cheek_puff: 0.25 * k, pucker: 0.25 * k, ..Face::default() }.blink(0.92).ears(0.0, 0.5 * k, 0.0);
    let mut d = Does::at(m.you, face).gaze(j(6.0 * k, 0.0, m.side * 17.0 * k)).torso(j(2.0 * k, 0.0, m.side * 5.0 * k));
    d.look = None;
    let a = if m.side < 0.0 { &mut d.add.arm_l } else { &mut d.add.arm_r };
    a.shrug += 19.0 * k;
    d
}
fn swats(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.2, 0.5);
    // Slowly, at something that is not even there.
    let w = ((t - 0.45) * 5.2).sin() * window(t, 0.45, 1.85, 0.3);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * (0.24 + 0.09 * w), 0.14 + 0.02 * w, 0.24), vec3(s * 0.75 * w, 0.75, 0.35), vec3(-s * 0.1, -0.4, 0.9), vec3(s * 0.8, -0.8, 0.0));
    let face = Face { frown: 0.25, ..Face::default() }.blink(0.92).ears(0.3 * up, 0.2, 0.0);
    let mut d = Does::at(m.you, face).arm(a, up, Fingers { spread: 0.2, ..fingers(0.3 + 0.12 * w) }, Space::Chest, goal).gaze(j(6.0 * up, 0.0, -s * 8.0 * up));
    d.look = None;
    d
}
fn five_more(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let up = window(t, 0.0, 2.7, 0.5);
    let sinks = smooth((t - 1.6) / 1.0);
    let goal = hand(m.ctx, a, Space::Chest, vec3(s * 0.22, 0.13 - 0.05 * sinks, 0.27), vec3(-s * 0.05, 1.0, 0.1), vec3(0.0, -0.05, 1.0), vec3(s * 0.7, -0.9, 0.0));
    let one = window(t, 0.6, 1.5, 0.25);
    let mut face = Face { jaw: 0.12 * window(t, 0.7, 1.3, 0.15), sad: 0.4 * up, ..Face::default() }.blink(0.9).smile(0.3 * sinks);
    // One eye, for as long as that takes.
    if s < 0.0 { face.blink_r -= 0.45 * one } else { face.blink_l -= 0.45 * one }
    Does { head: 0.35, ..Does::at(m.you, face) }.arm(a, up, Fingers { spread: 0.75, ..fingers(0.02 + 0.2 * sinks) }, Space::Chest, goal).gaze(j(2.0 + 7.0 * sinks * up, 0.0, s * 8.0 * up))
}
fn wakes(m: &Moment) -> Does {
    let t = m.t;
    let jolt = track(t, &[(0.0, 0.0, Ease::Hold), (0.20, 1.0, Ease::InOut), (0.55, 0.45, Ease::InOut), (2.1, 0.35, Ease::InOut), (3.1, 0.0, Ease::InOut)]);
    let awake = window(t, 0.0, 2.35, 0.16);
    let to = track(t, &[(0.5, 0.0, Ease::Hold), (0.75, -1.0, Ease::InOut), (1.05, -1.0, Ease::Hold), (1.35, 1.0, Ease::InOut), (1.6, 1.0, Ease::Hold), (1.85, 0.0, Ease::InOut)]);
    let b = m.ctx.body;
    let around = m.root.point(vec3(1.6 * to, b.eyes + 0.05, 1.6));
    let sees = smooth((t - 1.75) / 0.15);
    let face = Face { wide: 0.95 * awake * (1.0 - 0.6 * sees), jaw: 0.35 * awake * (1.0 - sees), blink_l: 0.75 * smooth((t - 2.3) / 0.6), blink_r: 0.75 * smooth((t - 2.3) / 0.6), ..Face::default() }
        .brows(0.9 * awake)
        .blink(blink_at(t, 1.7))
        .ears(0.0, 0.0, 0.9 * awake);
    let mut d = Does { head: 0.85, ..Does::at(around.lerp(m.you, sees), face) }.torso(j(-13.0 * jolt, 0.0, 0.0)).gaze(j(-11.0 * jolt, 0.0, 0.0)).shrug(13.0 * jolt).hips(0.0, 0.004 * jolt, -0.015 * jolt);
    for a in [&mut d.add.arm_l, &mut d.add.arm_r] {
        (a.side, a.elbow) = (17.0 * jolt, 20.0 * jolt);
    }
    d.tail(Tail::puffed() * (0.8 * jolt))
}
fn nods_off(m: &Moment) -> Does {
    let t = m.t;
    let g = track(t, &[(0.1, 0.0, Ease::Hold), (1.45, 1.0, Ease::In), (1.66, -0.35, Ease::InOut), (2.1, 0.15, Ease::InOut), (3.0, 0.3, Ease::InOut)]);
    let start = window(t, 1.48, 2.2, 0.12);
    let face = Face { jaw: 0.25 * g.max(0.0), wide: 0.4 * start, ..Face::default() }.blink(0.97 * (1.0 - start)).ears(0.0, 0.5 * g.max(0.0), 0.5 * start);
    let mut d = Does::at(m.you, face).gaze(j(24.0 * g, 0.0, m.side * 9.0 * g)).torso(j(11.0 * g, 0.0, m.side * 5.0 * g)).hips(m.side * 0.03 * g, -0.02 * g.max(0.0), 0.012 * g);
    d.look_k = 0.0;
    d
}
fn yawns(m: &Moment) -> Does {
    let (t, a) = (m.t, m.arm.unwrap_or(1));
    let s = sg(a);
    let y = window(t, 0.3, 2.2, 0.55);
    let up = window(t, 0.1, 2.5, 0.5);
    let goal = hand(m.ctx, a, Space::Head, vec3(s * 0.045, -0.055, 0.235), vec3(-s, 0.12, 0.05), vec3(0.0, 0.1, -1.0), vec3(s * 0.5, -0.8, 0.2));
    let face = Face { jaw: 0.85 * y, squint: 0.5 * y, ..Face::default() }.blink(0.97 * window(t, 0.2, 2.5, 0.3)).ears(0.5 * y, 0.2 * y, 0.0);
    Does { head: 0.45, ..Does::at(m.you, face) }.arm(a, up, fingers(0.15), Space::Head, goal).gaze(j(-11.0 * y, 0.0, s * 4.0 * y)).torso(j(-8.0 * y, 0.0, 0.0)).shrug(8.0 * y - 5.0 * window(t, 2.2, 3.1, 0.35))
}
