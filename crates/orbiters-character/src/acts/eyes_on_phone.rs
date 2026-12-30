//! Walks in with its eyes on the phone and straight into the edge of the page. Says sorry to it. Back to the phone.
use super::kit::*;
use super::recycled;
use crate::screen;
use crate::thing::MeshProp;

const IDLE: f32 = 15.0;
const INTRO: f32 = 6.0;
const GAIT: Gait = Gait { step: 0.56, arms: 12.0, ..Gait::WALK };
const STEPS: u32 = 5;
const START: f32 = -1.24;
/// Meets the page.
const BONK: f32 = 1.72;
/// Just before it shows you the screen ([`crate::extras::shows_at`]).
pub const SHOWS: f32 = INTRO + 8.2;

pub const ACT: Act = Act { id: "eyes-on-phone", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.8, brings: Brings::Screen, still: Still { at: INTRO + 1.0, x: 0.0, low: 0.95, high: 2.1 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[Hang::floats(Part::HandR, 0.5)], temper: Temper::Busy, reactions: OWN };

/// Its nose at the page's edge.
fn hit(ctx: &Ctx) -> Root {
    let nose = 0.155 + ctx.body.head_front - crate::measure::Body::REFERENCE.head_front;
    Root::at(vec3(ctx.edge() + nose.max(0.10), 0.0, 0.0), -80.0)
}
fn back(ctx: &Ctx) -> Root {
    Root::at(hit(ctx).pos + Vec3::X * 0.20, -72.0)
}
fn mark() -> Root {
    Root::at(vec3(-0.012, 0.0, 0.0), -16.0)
}
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 0.95, 8.0);
    [l.moved(0.055, -0.02, -8.0), r]
}

/// The screen looks to -z, its back to +z.
fn phone() -> Vec<Prop> {
    let (w, h, d) = (0.088, 0.172, THICK);
    let case = vec3(0.045, 0.15, 0.135);
    let lit = vec3(0.03, 0.22, 0.16);
    let dot = |x: f32, y: f32, s: Vec3, c: Vec3| part(Solid::Box, vec3(x, y, -d * 0.5 - 0.0022), s, Vec3::ZERO).glowing(c);
    vec![
        part(Solid::Box, Vec3::ZERO, vec3(w, h, d), case).metal(0.1, 0.4),
        part(Solid::Box, vec3(0.0, 0.0, -d * 0.5), vec3(screen::ACROSS, screen::TALL, 0.002), Vec3::splat(0.01)).glowing(lit),
        // A face on the screen: whoever wrote is smiling.
        dot(-0.017, 0.022, vec3(0.010, 0.022, 0.001), Vec3::splat(1.6)),
        dot(0.017, 0.022, vec3(0.010, 0.022, 0.001), Vec3::splat(1.6)),
        dot(0.0, -0.018, vec3(0.036, 0.009, 0.001), Vec3::splat(1.6)),
        dot(-0.022, -0.011, vec3(0.009, 0.012, 0.001), Vec3::splat(1.6)),
        dot(0.022, -0.011, vec3(0.009, 0.012, 0.001), Vec3::splat(1.6)),
        // Camera on the back.
        part(Solid::Box, vec3(-0.022, h * 0.36, d * 0.5), vec3(0.032, 0.036, 0.007), vec3(0.01, 0.012, 0.012)).metal(0.4, 0.3),
        part(Solid::Cylinder, vec3(-0.022, h * 0.40, d * 0.5 + 0.004), vec3(0.012, 0.003, 0.012), vec3(0.02, 0.02, 0.03))
            .turned(0.0, 90.0, 0.0)
            .metal(0.9, 0.1),
        part(Solid::Cylinder, vec3(-0.022, h * 0.31, d * 0.5 + 0.004), vec3(0.012, 0.003, 0.012), vec3(0.02, 0.02, 0.03))
            .turned(0.0, 90.0, 0.0)
            .metal(0.9, 0.1),
    ]
}
const THICK: f32 = 0.012;
/// Which of its parts are the face on the screen.
const SMILES: std::ops::Range<usize> = 2..7;
/// The phone there, with the person's own picture on it where there is one.
fn put(f: &mut Frame, ctx: &Ctx, at: Place, seen: f32) {
    let mut parts = phone();
    if let Some(own) = ctx.ready.screen() {
        parts.drain(SMILES);
        let mut shows = MeshProp::new(&own.mesh, at.point(vec3(0.0, 0.0, -THICK * 0.5 - 0.0022)), at.turn).worn(Part::UpperChest).keyed(5);
        shows.opacity = seen;
        f.meshes.push(shows);
    }
    f.props = faded(worn(at.put(parts), Part::UpperChest), seen);
}
/// Read at the side of the chest; in front while it walks; shown to you.
fn reading(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.175, 0.045, 0.285)), 30.0, 26.0, 0.0)
}
fn walking(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.09, -0.03, 0.235)), 12.0, 38.0, 0.0)
}
fn shown(ctx: &Ctx) -> Place {
    place(ctx.at_chest(vec3(0.165, 0.10, 0.37)), 184.0, -4.0, 8.0)
}
/// `flat`: only behind it, so that nothing covers the screen.
fn holds(ctx: &Ctx, p: Place, flat: f32) -> Hand {
    p.grip(ctx, 1, Space::Chest, vec3(0.012, -0.042 - 0.045 * flat, 0.026 + 0.02 * flat), vec3(-0.5, 0.85, -0.05), vec3(0.15, 0.0, -1.0), vec3(0.45, -1.0, 0.0))
}
fn round_it(scroll: f32) -> Fingers {
    Fingers { thumb: 0.42 + 0.22 * scroll, index: 0.24, middle: 0.30, ring: 0.36, little: 0.42, spread: 0.15 }
}
/// The other arm folded under it.
fn folded(ctx: &Ctx) -> Hand {
    hand(ctx, 0, Space::Chest, vec3(0.085, -0.185, 0.165), vec3(0.95, 0.12, -0.15), vec3(0.0, 0.55, -0.85), vec3(-0.9, -0.6, 0.1))
}
/// A thumb that scrolls: a flick, a pause to read, a flick.
fn scrolling(t: f32) -> f32 {
    let x = (t / 1.25).rem_euclid(1.0);
    window(x, 0.05, 0.42, 0.14)
}

fn reads() -> Pose {
    let mut p = stand::relaxed() + stand::shift(0.62);
    p.hips.z -= 0.01;
    p = p.torso(j(3.0, 2.0, 0.0));
    p.neck += j(9.0, 7.0, 3.0);
    p.head += j(8.0, 8.0, 4.0);
    p.arm_l = Arm { reach: 8.0, fingers: Fingers { spread: 0.0, ..fingers(0.3) }, ..Arm::default() };
    p.arm_r = Arm { reach: 4.0, ..Arm::default() };
    p.tail = Tail { lift: 0.0, side: -2.0, sway: 14.0, curl: 22.0, ..Tail::default() };
    p
}

fn path(ctx: &Ctx, t: f32) -> Root {
    let k = along(t, START, STEPS, &GAIT);
    let hit = hit(ctx);
    Root { pos: vec3(2.80, 0.0, -0.20).lerp(hit.pos, k), ..hit }
}
fn phone_at(ctx: &Ctx, t: f32) -> Place {
    let jolt = place(ctx.at_chest(vec3(0.12, 0.05, 0.27)), 20.0, 10.0, 14.0);
    let low = place(ctx.at_chest(vec3(0.19, -0.10, 0.24)), 22.0, 30.0, 10.0);
    places(
        t,
        &[
            (BONK, walking(ctx), Ease::Linear),
            (BONK + 0.13, jolt, Ease::InOut),
            (BONK + 0.7, low, Ease::InOut),
            (4.2, low, Ease::InOut),
            (4.9, reading(ctx), Ease::InOut),
        ],
    )
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let shut = ctx.feet(&hit(ctx), 0.7, 5.0);
    let w = walk(ctx, t, START, STEPS, true, &GAIT, shut, |t| path(ctx, t));
    let rec = Ease::InOut.over(t, BONK + 0.02, BONK + 0.4);
    let turn = Ease::InOut.over(t, 3.25, 3.95);
    f.root = w.root.mix(back(ctx), rec).mix(mark(), turn);
    // One step back from it, and later round to you.
    let after = ctx.feet(&back(ctx), 0.9, 6.0);
    let after = [after[0].moved(0.05, 0.0, 0.0), after[1].moved(-0.06, 0.0, 6.0)];
    let home = stance(ctx);
    if t < BONK {
        f.feet = w.feet;
    } else {
        f.feet = [step(t, shut[0], after[0], BONK + 0.24, BONK + 0.5, 0.03), step(t, shut[1], after[1], BONK + 0.02, BONK + 0.26, 0.05)];
        f.feet = [turn_step(t, f.feet[0], home[0], 3.55, 3.95), turn_step(t, f.feet[1], home[1], 3.25, 3.62)];
    }
    let sorry = |t: f32| Ease::InOut.over(t, 2.5, 2.8) * (1.0 - Ease::InOut.over(t, 3.3, 3.75));
    f.pose = overlap(t, Lag::default(), |t| {
        let mut go = stand::relaxed();
        go = go.torso(j(4.0, 0.0, 0.0));
        go.neck += j(13.0, 0.0, 0.0);
        go.head += j(13.0, 0.0, 0.0);
        go.tail = Tail { lift: 8.0, sway: 10.0, curl: 30.0, ..Tail::default() };
        // Nose first: the head is stopped, the rest comes after it.
        let mut bonk = go;
        bonk.hips.z += 0.045;
        bonk = bonk.torso(j(-6.0, 0.0, 0.0));
        bonk.neck = j(-14.0, 0.0, 0.0);
        bonk.head = j(-24.0, 0.0, 6.0);
        let mut reel = go;
        reel.hips += vec3(0.0, -0.035, -0.05);
        reel = reel.torso(j(-17.0, 0.0, 3.0));
        reel.neck = j(-4.0, 0.0, 0.0);
        reel.head = j(-9.0, 0.0, -5.0);
        reel.arm_l = Arm { shrug: 14.0, fwd: 26.0, side: 46.0, elbow: 62.0, wrist: -16.0, fingers: Fingers::OPEN, ..Arm::default() };
        reel.tail = Tail { lift: 28.0, sway: -10.0, curl: 50.0, ..Tail::default() };
        // What was that? Up along the edge of the page.
        let mut see = stand::relaxed();
        see.hips.y -= 0.01;
        see = see.torso(j(3.0, 0.0, 0.0));
        see.neck = j(-5.0, 0.0, 0.0);
        see.head = j(-12.0, 0.0, -10.0);
        see.tail = Tail { lift: 10.0, sway: 12.0, curl: 30.0, ..Tail::default() };
        // Oops. To you.
        let mut oops = stand::relaxed() + stand::shift(0.4);
        oops = oops.torso(j(3.0, 0.0, 0.0)).gaze(j(5.0, 0.0, 9.0));
        oops.arm_l = Arm {
            shrug: 20.0,
            fwd: 14.0,
            side: 22.0,
            elbow: 86.0,
            forearm: -70.0,
            wrist: -20.0,
            fingers: Fingers { spread: 0.5, ..fingers(0.12) },
            ..Arm::default()
        };
        oops.arm_r.shrug = 18.0;
        oops.tail = Tail { lift: 4.0, side: 2.0, sway: 26.0, curl: 26.0, ..Tail::default() };
        let mut p = track(
            t,
            &[
                (BONK - 0.02, go, Ease::Hold),
                (BONK + 0.11, bonk, Ease::InOut),
                (BONK + 0.34, reel, Ease::InOut),
                (BONK + 0.55, reel, Ease::Hold),
                (2.5, see, Ease::InOut),
                (3.25, see, Ease::Hold),
                (3.85, oops, Ease::InOut),
                (4.3, oops, Ease::Hold),
                (5.0, reads(), Ease::InOut),
            ],
        );
        if t < BONK + 0.4 {
            p += w_pose(ctx, t) * (1.0 - smooth((t - BONK) / 0.15));
        }
        // "Sorry" is a small bow of the head as the hand pats.
        p = p.gaze(j(13.0, 0.0, 0.0) * window(t, 2.75, 3.25, 0.18));
        p
    });
    f.hands[1] = holds(ctx, phone_at(ctx, t), 0.0);
    f.hand_space = [Space::Chest; 2];
    f.pose.arm_r.fingers = round_it(if t < BONK { scrolling(t + 0.4) } else { scrolling(t - 4.9) * smooth((t - 4.8) / 0.2) });
    let pat = 0.035 * (window(t, 2.72, 2.95, 0.09) + window(t, 2.98, 3.2, 0.09));
    if t < 4.2 {
        // Flat on the page's edge, which is where the lane ends.
        f.hands[0] = Hand {
            hold: sorry(t),
            pos: vec3(ctx.edge() + 0.035 + pat, ctx.fit(Space::Stage, vec3(0.0, 1.36, 0.0)).y, 0.05),
            turn: 0.9,
            fingers: vec3(-0.25, 0.95, 0.1),
            palm: vec3(-1.0, -0.2, 0.0),
            elbow_out: -15.0,
        };
        f.hand_space[0] = Space::Stage;
    } else {
        f.hands[0] = folded(ctx).held(Ease::InOut.over(t, 4.3, 5.0));
    }
    let screen = f.root.point(ctx.fit(Space::Root, vec3(0.17, 1.35, 0.32)));
    let edge = vec3(ctx.edge() - 0.1, ctx.body.eyes + 0.05, 0.3);
    let y = you(ctx);
    f.look = Look {
        at: track(
            t,
            &[
                (BONK + 0.3, screen, Ease::Hold),
                (BONK + 0.5, edge, Ease::InOut),
                (3.25, edge, Ease::Hold),
                (3.5, y, Ease::InOut),
                (4.45, y, Ease::Hold),
                (4.6, screen, Ease::InOut),
            ],
        ),
        eyes: 1.0,
        head: track(
            t,
            &[
                (BONK + 0.4, 0.0, Ease::Hold),
                (BONK + 0.7, 0.25, Ease::InOut),
                (3.2, 0.25, Ease::Hold),
                (3.6, 0.7, Ease::InOut),
                (4.4, 0.7, Ease::Hold),
                (4.9, 0.0, Ease::InOut),
            ],
        ),
        body: 0.0,
        ..Look::default()
    };
    let ouch = window(t, BONK, BONK + 0.5, 0.05);
    let shy = window(t, 3.4, 4.6, 0.25);
    f.face = Face {
        wide: 0.75 * window(t, BONK + 0.42, 2.7, 0.12),
        sad: 0.6 * window(t, BONK + 0.5, 3.3, 0.2),
        jaw: 0.35 * window(t, BONK, BONK + 0.8, 0.08),
        ..Face::default()
    }
    .ears(0.8 * window(t, BONK, 2.6, 0.2) + 0.35 * window(t, 2.6, 4.4, 0.3), 0.3 * shy, 0.0)
    .smile(0.35 * (1.0 - ouch) * (1.0 - shy))
    .grin(0.9 * shy)
    .brows(0.8 * shy)
    .blink(ouch)
    .blink(0.35 * (1.0 - smooth((t - BONK) / 0.05)))
    .blink(blink_at(t, 2.42).max(blink_at(t, 3.4)).max(blink_at(t, 4.5)))
    .blink(0.3 * smooth((t - 4.6) / 0.3));
    put(&mut f, ctx, phone_at(ctx, t), smooth(t / 0.4));
    // The page takes it well: its edge lights up where it was hit.
    let glow = Ease::Out.over(t, BONK, BONK + 0.06) * (1.0 - smooth((t - BONK - 0.1) / 0.7));
    if glow > 0.0 {
        let c = vec4(0.10, 1.1, 0.5, 0.75 * glow);
        let x = ctx.edge() - 0.004;
        let nose = ctx.body.eyes - 0.07;
        let points = (0..=8)
            .map(|i| {
                let k = i as f32 / 8.0;
                let e = (k * std::f32::consts::PI).sin();
                (vec3(x, nose - 0.32 + 0.56 * k, 0.16), 0.022, c * vec4(1.0, 1.0, 1.0, e))
            })
            .collect();
        f.fx.push(Fx::Ribbon(Ribbon { points, add: 1.0, weave: Weave::Core, time: 0.0 }));
        let s = vec4(1.0, 0.85, 0.35, 0.0);
        f.fx.push(Fx::Emit(Emitter {
            now: t,
            at: Anchor::At(vec3(x + 0.05, nose + 0.06, 0.18)),
            start: BONK,
            count: 5,
            life: [0.45, 0.7],
            vel: vec3(0.25, 0.35, 0.0),
            burst: [0.1, 0.3],
            random: 0.35,
            pull: vec3(0.0, -1.0, 0.0),
            size: [0.02, 0.045, 0.02],
            vary: 0.3,
            color: [s + Vec4::W, s + Vec4::W * 0.9, s],
            dot: Dot::Star,
            spin: 160.0,
            seed: 6,
            ..Emitter::default()
        }));
    }
    f.skin.opacity = smooth(t / 0.4);
    f
}
fn w_pose(ctx: &Ctx, t: f32) -> Pose {
    walk(ctx, t, START, STEPS, true, &GAIT, ctx.feet(&hit(ctx), 0.7, 5.0), |t| path(ctx, t)).pose
}
fn turn_step(t: f32, from: Foot, to: Foot, a: f32, z: f32) -> Foot {
    step(t, from, to, a, z, 0.045)
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    let laugh = |t: f32| window(t, 4.1, 6.4, 0.35);
    let show = |t: f32| Ease::InOut.over(t, 8.6, 9.3) * (1.0 - Ease::InOut.over(t, 11.3, 12.0));
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = reads();
        p += stand::shift(0.10 * wave(t, IDLE, 2, 0.1));
        // Shoulders shake, the head goes back a little and down again.
        let l = laugh(t);
        let ha = (t * 4.6 * std::f32::consts::TAU).sin() * l;
        p.arm_l.shrug += 6.0 * l + 2.6 * ha;
        p.arm_r.shrug += 6.0 * l + 2.6 * ha;
        p = p.torso(j(6.0 * l + 1.3 * ha, 0.0, 0.0)).gaze(j(-19.0 * window(t, 4.1, 5.3, 0.35) + 1.6 * ha, 0.0, 6.0 * l));
        let s = show(t);
        p += stand::shift(-0.35) * s;
        p = p.torso(j(3.0, -7.0, 0.0) * s);
        p = p.gaze(j(-13.0, -14.0, -9.0) * s);
        p.tail += Tail { sway: 12.0 * wave(t, IDLE, 4, 0.1) + 8.0 * s, curl: 8.0 * wave(t, IDLE, 3, 0.3), ..Tail::default() };
        p
    });
    drift(&mut f.pose, t, IDLE, 53, 0.8);
    let p = reading(ctx).to(shown(ctx), show(t));
    f.hands = [folded(ctx), holds(ctx, p, show(t))];
    f.hand_space = [Space::Chest; 2];
    let busy = (1.0 - laugh(t)) * (1.0 - show(t));
    f.pose.arm_r.fingers = round_it(scrolling(t) * busy).mix(Fingers { thumb: 0.15, spread: 0.2, ..fingers(-0.06) }, show(t));
    f.face = Face { jaw: 0.4 * laugh(t) * (0.6 + 0.4 * (t * 28.0).sin()), ..Face::default() }
        .smile(0.45 + 0.4 * show(t))
        .grin(0.85 * laugh(t) + 0.6 * show(t))
        .brows(0.7 * show(t))
        .blink(0.3 * busy)
        .blink(0.75 * laugh(t))
        .blink(blinks(t, IDLE, 5, 23));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 4), 0.9);
    let y = you(ctx);
    let screen = f.root.point(ctx.fit(Space::Root, vec3(0.17, 1.35, 0.32)));
    let at = glances(t, IDLE, &[(0.0, screen), (2.3, y), (3.2, screen), (8.5, y), (11.6, screen), (13.2, page(ctx)), (14.1, screen)]);
    f.look.at = at.lerp(ctx.pointer, 0.8 * ctx.attention);
    f.look.eyes = 1.0;
    f.look.head = 0.55 * show(t) + 0.35 * ctx.attention * (1.0 - show(t)) * (1.0 - laugh(t));
    put(&mut f, ctx, p, 1.0);
    f
}

// Touched.
const OWN: &[Reaction] = &[
    Reaction::click("holds-it-away", &[], Arms::Right, 2.7, away_with_it),
    Reaction::click("one-moment", &[], Arms::Left, 2.8, one_moment),
    Reaction::click("looks-up-annoyed", &[], Arms::None, 2.6, looks_up_annoyed),
    Reaction::click("takes-your-picture", &[], Arms::Right, 3.1, takes_your_picture).with(flash),
    Reaction::click("takes-your-picture", &[], Arms::Right, 3.1, takes_your_picture).with(flash).nth(3, 4),
    Reaction::pulled("nearly-drops-it", &[], Arms::Right, 2.7, nearly_drops_it),
    Reaction::pulled("wipes-its-screen", &[], Arms::Left, 2.8, wipes_it),
    Reaction::pulled("holds-it-away", &[], Arms::Right, 2.7, away_with_it),
    // Shared ones.
    recycled::STAMPS,
    recycled::THIS_MUCH,
    recycled::STRAIGHTER,
    recycled::HIC,
    recycled::THE_SPOT,
];

fn screen(m: &Moment) -> Vec3 {
    m.palms[1] + vec3(0.0, 0.07, 0.03)
}
fn away_with_it(m: &Moment) -> Does {
    let t = m.t;
    let k = window(t, 0.0, 2.15, 0.36);
    // Out to its own right and up, out of reach; it goes on reading there. One look at whoever that is.
    let glance = window(t, 0.55, 1.35, 0.18);
    let face = Face { squint: 0.3 * k, brow_down_l: 0.35 * glance, brow_down_r: 0.35 * glance, ..Face::default() }.blink(0.35 * k).smile(0.2);
    Does { head: 0.5 + 0.2 * glance, ..Does::at(screen(m).lerp(m.you, glance), face) }
        .nudge(1, vec3(0.09, 0.07, 0.02) * k)
        .torso(j(-3.0 * k, 11.0 * k, 4.0 * k))
        .gaze(j(0.0, 3.0 * k, 5.0 * k))
        .shrug(4.0 * k)
}
fn one_moment(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.3, 0.4);
    let tick = window(t, 0.6, 0.85, 0.11) + window(t, 0.95, 1.2, 0.11);
    let goal = hand(m.ctx, 0, Space::Chest, vec3(-0.19, 0.17 + 0.02 * tick, 0.25 + 0.03 * tick), vec3(-0.05, 1.0, 0.12), vec3(0.1, -0.1, 1.0), vec3(-0.7, -0.9, 0.0));
    let face = Face { pucker: 0.2 * up, ..Face::default() }.brows(0.55 * up).blink(0.3 * up);
    // (It does not look up for that.)
    Does { head: 0.45, ..Does::at(screen(m), face) }.arm(0, up, Fingers::POINT, Space::Chest, goal).gaze(j(2.0 * up, 0.0, 4.0 * up))
}
fn looks_up_annoyed(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.15, 1.85, 0.3);
    let face = Face { brow_down_l: 0.65 * up, brow_down_r: 0.65 * up, frown: 0.3 * up, ..Face::default() }.blink(0.45 * up).blink(blink_at(t, 1.0)).ears(0.35 * up, 0.0, 0.0);
    Does { head: 0.75 * up, ..Does::at(screen(m).lerp(m.you, up), face) }
        .nudge(1, vec3(0.0, -0.05, 0.0) * up)
        .gaze(j(-3.0 * up, 0.0, -m.side * 8.0 * up))
        .torso(j(-3.0 * up, 0.0, 0.0))
        .shrug(3.0 * up - 6.0 * window(t, 1.7, 2.3, 0.2))
}
fn takes_your_picture(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.35, 0.45);
    let aims = 0.012 * (t * 9.0).sin() * window(t, 0.5, 1.2, 0.2);
    let after = smooth((t - 1.5) / 0.25);
    let face = Face { tongue_out: 0.35 * up * (1.0 - after), ..Face::default() }.smile(0.45).grin(0.6 * after).brows(0.5 * up);
    let mut face = face;
    face.blink_l = 0.95 * up * (1.0 - after);
    Does { head: 0.6, ..Does::at(m.you.lerp(screen(m), window(t, 1.45, 2.6, 0.2)), face) }
        .nudge(1, vec3(-0.06 + aims, 0.12, 0.13 + aims) * up)
        .gaze(j(0.0, 0.0, 9.0 * up))
        .torso(j(-3.0 * up, 0.0, -4.0 * up))
        .hips(0.0, -0.02 * up, 0.0)
}
fn flash(m: &Moment, w: f32, f: &mut Frame) {
    let k = track(m.t, &[(1.24, 0.0, Ease::Hold), (1.28, 1.0, Ease::InOut), (1.52, 0.0, Ease::Out)]) * w;
    if k > 0.01 {
        let at = m.palms[1] + (m.you - m.palms[1]).normalize_or(Vec3::Z) * 0.07 + vec3(0.0, 0.11, 0.0);
        f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: 0.16 + 0.30 * k, color: vec4(1.7, 1.8, 2.0, 0.9 * k), dot: Dot::Soft, ..Sprite::default() }));
        f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: 0.26 * k, color: vec4(2.4, 2.4, 2.6, k), dot: Dot::Star, ..Sprite::default() }));
    }
}
fn nearly_drops_it(m: &Moment) -> Does {
    let t = m.t;
    // Out of the fingers, up, caught, out again, and then to the chest with it.
    let hop = |a: f32, b: f32| window(t, a, b, (b - a) * 0.5);
    let y = 0.13 * hop(0.10, 0.52) + 0.09 * hop(0.55, 0.92);
    let x = -0.05 * hop(0.12, 0.7) + 0.06 * hop(0.6, 1.1);
    let safe = window(t, 0.95, 2.1, 0.25);
    let panic = window(t, 0.02, 1.05, 0.12);
    let face = Face { wide: 0.9 * panic, jaw: 0.4 * panic, ..Face::default() }.brows(0.8 * panic).blink(0.95 * window(t, 1.12, 1.75, 0.14)).smile(0.5 * safe);
    Does { head: 0.7, ..Does::at(screen(m).lerp(m.you, smooth((t - 1.8) / 0.2)), face) }
        .nudge(1, vec3(x - 0.05 * safe, y + 0.02 * safe, 0.05 * panic - 0.07 * safe))
        .torso(j(6.0 * panic, -4.0 * x / 0.05, 0.0))
        .hips(0.0, -0.02 * panic, 0.0)
        .shrug(8.0 * panic - 5.0 * window(t, 1.5, 2.6, 0.3))
}
fn wipes_it(m: &Moment) -> Does {
    let t = m.t;
    let up = window(t, 0.0, 2.2, 0.42);
    let rub = (t * 11.0).sin() * window(t, 0.5, 1.7, 0.2);
    let q = m.root.rot();
    let goal = Hand { hold: 1.0, pos: screen(m) + q * vec3(-0.045 + 0.015 * rub, 0.0 + 0.022 * rub, -0.03), fingers: q * vec3(0.8, 0.5, 0.25), palm: q * vec3(0.2, -0.1, 1.0), elbow_out: 18.0, ..Hand::default() };
    let face = Face { squint: 0.4 * up, pucker: 0.3 * window(t, 0.4, 0.8, 0.12), ..Face::default() }.smile(0.3 * smooth((t - 1.6) / 0.2));
    Does { head: 0.6, ..Does::at(screen(m), face) }.arm(0, up, fingers(0.3), Space::Stage, goal).nudge(1, vec3(-0.03, 0.02, 0.0) * up).gaze(j(4.0 * up, 0.0, 5.0 * up))
}
