//! The pattern others copy: walks in from the side, stops, settles, stands at ease.
use super::kit::*;

pub const ACT: Act = Act { id: "stroll-in", intro_len: INTRO, idle_len: IDLE, echo: 0.0, crossfade: 0.9, brings: Brings::Nothing, still: Still { at: 0.72, x: -0.45, low: -0.08, high: 2.15 }, intro, idle };
const TOUCHED: Touched = Touched { hangs: &[], temper: Temper::Easy, reactions: &[] };

const INTRO: f32 = 3.4;
const IDLE: f32 = 12.0;
const GAIT: Gait = Gait { step: 0.52, ..Gait::WALK };
const STEPS: u32 = 5;
/// Weight over the idle: mostly on the right leg, once onto the left and back.
const SIDE: &[(f32, f32)] = &[(0.0, 0.9), (4.2, 0.98), (5.7, -0.5), (9.4, -0.6), (10.9, 0.86)];
/// Before 0: it is already walking when the picture opens.
const START: f32 = -0.95;
/// The feet it ends on and keeps: the left one, free of weight, a little ahead and turned out.
fn stance(ctx: &Ctx) -> [Foot; 2] {
    let [l, r] = ctx.feet(&mark(), 1.1, 8.0);
    [l.moved(0.09, -0.03, -14.0), r.moved(-0.03, 0.0, 2.0)]
}

/// Where it stands in the end: turned a little toward Home's content, on its left.
fn mark() -> Root {
    Root::at(Vec3::ZERO, -9.0)
}

fn path(t: f32) -> Root {
    let k = travel(t, START, walk_end(START, STEPS, &GAIT), 0.35, 0.9);
    let from = vec3(-1.85, 0.0, -1.06);
    // A slightly curved way, and the body turns to the viewer over the last steps.
    let bow = vec3(-0.25, 0.0, 0.3) * (k * std::f32::consts::PI).sin();
    Root { pos: from.lerp(mark().pos, k) + bow, yaw: track(t, &[(0.2, 62.0, Ease::InOut), (1.75, -9.0, Ease::Strong)]), ..Root::default() }
}

fn intro(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    let w = walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path);
    f.root = w.root;
    f.feet = w.feet;
    // The walk is layered on the way it carries itself; everything arrives from the hips outward.
    let stop = 1.62;
    f.pose = overlap(t, Lag::default(), |t| {
        let mut p = stand::relaxed() + walk(ctx, t, START, STEPS, true, &GAIT, stance(ctx), path).pose;
        // The trunk goes on a little when the feet have stopped, and comes back.
        let give = wobble(t - stop + 0.25, 0.85, 0.42);
        p.hips += vec3(0.0, -0.016 * give, 0.022 * give);
        p = p.torso(j(5.0 * give, 0.0, 0.0));
        p.arm_l.fwd += 9.0 * give;
        p.arm_r.fwd += 6.0 * give;
        // Then the weight goes onto the right leg.
        p + stand::shift(0.9) * Ease::InOut.over(t, 1.95, 2.95)
    });
    f.face =
        Face::default().smile(0.45 * smooth((t - 2.0) / 0.5)).ears(0.0, 0.0, 0.10 * window(t, 1.5, 2.5, 0.2)).blink(blink_at(t, 0.5).max(blink_at(t, 1.72)));
    breathe(&mut f.pose, &mut f.face, window(t, 1.75, 3.35, 0.75), 1.0);
    // It looks where it goes, then at you before the body has turned.
    let ahead = f.root.point(vec3(0.0, ctx.body.eyes, 3.0));
    let you = vec3(0.1, ctx.body.eyes, 7.0);
    f.look = Look { at: ahead.lerp(you, Ease::InOut.over(t, 0.35, 0.85)), eyes: 1.0, head: 0.85, body: 0.0, ..Look::default() };
    f.pose.tail.lift += 6.0;
    // It comes out of the dark behind the page, which hides nothing by itself.
    f.skin.opacity = smooth(t / 0.4);
    f
}

fn idle(t: f32, ctx: &Ctx) -> Frame {
    let mut f = Frame::new(ctx);
    f.touched = TOUCHED;
    f.root = mark();
    f.feet = stance(ctx);
    // Two changes of weight in a loop, three breaths, small wandering that never repeats within it.
    let side = curve_loop(t, IDLE, SIDE);
    let n = noise3(t, IDLE, 5, 4);
    f.pose = overlap(t, Lag::default(), |t| {
        let side = curve_loop(t, IDLE, SIDE);
        let mut p = stand::relaxed() + stand::shift(side);
        // It rises a little while the weight passes over.
        p.hips.y += 0.012 * (1.0 - side.abs() / 0.7).max(0.0);
        p
    });
    f.pose.head = f.pose.head + j(n.x * 1.3, n.y * 1.6, n.z * 1.2);
    f.pose.arm_l.fwd += n.y * 1.2;
    f.pose.arm_r.fwd += n.z * 1.2;
    f.pose.arm_l.fingers = f.pose.arm_l.fingers + fingers(0.05 * noise(t, IDLE, 3, 8));
    f.pose.arm_r.fingers = f.pose.arm_r.fingers + fingers(0.05 * noise(t, IDLE, 3, 9));
    f.pose.tail = f.pose.tail + Tail { lift: 6.0, sway: 24.0 * wave(t, IDLE, 3, 0.1), curl: 8.0 * wave(t, IDLE, 2, 0.3), ..Tail::default() };
    f.face = Face { ear_back_l: 0.16 * window(t, 7.3, 7.62, 0.12), ..Face::default() }.smile(0.45 - 0.2 * smooth(side.abs())).blink(blinks(t, IDLE, 4, 5));
    breathe(&mut f.pose, &mut f.face, breath(t, IDLE, 3), 1.0);
    let eyes = ctx.body.eyes;
    let seen =
        glances(t, IDLE, &[(0.0, vec3(0.1, eyes, 7.0)), (4.6, ctx.page()), (7.0, vec3(0.1, eyes, 7.0)), (9.3, ctx.tabs()), (10.6, vec3(0.1, eyes, 7.0))]);
    f.look.head = 0.6;
    toward_pointer(ctx, &mut f, seen, 0.7);
    f
}
