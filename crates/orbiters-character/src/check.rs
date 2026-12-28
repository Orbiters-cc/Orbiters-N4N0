//! What can be found wrong with an animation on a body without looking at it. For tests: `tests/animations.rs`.
use crate::acts::Act;
use crate::player::{Player, RATE};
use crate::rig::{PARTS, Part};
use glam::Vec3;

/// Something found: the worst of it, when, and how often.
#[derive(Clone, Debug)]
pub struct Found {
    pub what: &'static str,
    pub worst: f32,
    pub at: f32,
    pub times: u32,
}

/// Plays the intro and two rounds of the idle and says what is wrong. Lengths in hip heights, angles in degrees.
pub fn look(player: &mut Player, act: &'static Act) -> Vec<Found> {
    let (l, i) = (act.intro_len, act.idle_len);
    let u = player.rig.unit;
    let mut found: Vec<Found> = vec![];
    let mut say = |what: &'static str, v: f32, at: f32| match found.iter_mut().find(|f| f.what == what) {
        Some(f) => {
            f.times += 1;
            if v > f.worst {
                (f.worst, f.at) = (v, at);
            }
        }
        None => found.push(Found { what, worst: v, at, times: 1 }),
    };
    player.play(act);
    player.ctx.attention = 0.0;
    let mut last: Option<Vec<Vec3>> = None;
    let mut before: Vec<f32> = vec![];
    let mut held: [Option<Vec3>; 4] = [None; 4];
    let (mut idle, mut out, mut far) = (0u32, 0u32, (0.0f32, 0.0f32));
    let broad = 0.36 * player.ctx.girth().max(player.ctx.body.arm / crate::measure::Body::REFERENCE.arm).max(1.0);
    player.advance(0.0);
    for _ in 0..((l + i) * RATE) as usize {
        let t = player.time;
        let (f, s) = (&player.frame, &player.skel);
        if s.world.iter().any(|m| !m.is_finite()) || !f.camera.target.is_finite() || !f.camera.height.is_finite() {
            say("not a number", 1.0, t);
            break;
        }
        let shown = f.skin.opacity > 0.05 && f.skin.dissolve < 0.95 && f.root.size > -0.9;
        for k in 0..2 {
            let foot = f.feet[k];
            let sole = player.rig.sole(s, k).map(|p| p / u);
            let low = sole[0].y.min(sole[1].y);
            if shown && low < -0.012 {
                say("foot below the ground", -low, t);
            }
            for (j, p) in sole.iter().enumerate() {
                let q = &mut held[k * 2 + j];
                if foot.hold > 0.95 && shown && p.y < 0.006 {
                    let start = q.get_or_insert(*p);
                    let d = Vec3::new(p.x - start.x, 0.0, p.z - start.z).length();
                    if d > 0.02 {
                        say("foot slides on the ground", d, t);
                    }
                } else {
                    *q = None;
                }
            }
            if foot.hold > 0.95 && shown && foot.pos.y < 0.001 && foot.roll.abs() < 1.0 && low > 0.012 {
                say("held foot does not reach the ground", low, t);
            }
        }
        let b = player.rig.bends(s);
        for k in 0..4 {
            let (most, what) = if k < 2 { (150.0, "elbow bent too far") } else { (158.0, "knee bent too far") };
            if b[k] > most && shown {
                say(what, b[k], t);
            }
        }
        let turn = |a: Part, b: Part| player.rig.part(s, a).1.angle_between(player.rig.part(s, b).1).to_degrees();
        for (a, b, most, what) in [
            (Part::UpperChest, Part::Head, 95.0, "head turned too far from the chest"),
            (Part::Hips, Part::UpperChest, 80.0, "trunk bent too far"),
            (Part::ForearmL, Part::HandL, 95.0, "wrist bent too far"),
            (Part::ForearmR, Part::HandR, 95.0, "wrist bent too far"),
            (Part::ShinL, Part::FootL, 90.0, "ankle bent too far"),
            (Part::ShinR, Part::FootR, 90.0, "ankle bent too far"),
        ] {
            let a = turn(a, b);
            if a > most && shown {
                say(what, a, t);
            }
        }
        // A jump: much farther in one step than in the steps around it.
        let now: Vec<Vec3> = PARTS.iter().map(|&p| player.rig.part(s, p).0 / u).collect();
        if let Some(l) = &last {
            let step: Vec<f32> = now.iter().zip(l).map(|(a, b)| (*a - *b).length()).collect();
            if !before.is_empty() && shown {
                // Tail and ears are the PhysBones' own: they may whip.
                let own = PARTS.iter().position(|p| *p == Part::TailBase).unwrap_or(PARTS.len());
                for (k, d) in step.iter().enumerate().take(own) {
                    if *d > 0.05 && *d > before[k] * 4.0 + 0.03 {
                        say("a part jumps", *d, t);
                    }
                }
            }
            before = step;
        }
        if t >= l + act.crossfade && shown {
            let beyond = [Part::Head, Part::UpperChest, Part::Chest, Part::Hips, Part::ForearmL, Part::ForearmR, Part::HandL, Part::HandR]
                .iter()
                .map(|&p| (player.rig.part(s, p).0.x / u).abs() - broad)
                .fold(f32::MIN, f32::max);
            idle += 1;
            out += u32::from(beyond > 0.0);
            if beyond > far.0 {
                far = (beyond, t);
            }
        }
        last = Some(now);
        player.advance(1.0 / RATE);
    }
    if out * 2 > idle {
        say("beside its lane for most of the idle", far.0, far.1);
    }
    // The same moment from both sides of a seam, and the speed through it.
    let mut seam = |name: &'static str, speed: &'static str, at_seam: f32| {
        let e = 1.0 / 240.0;
        let mut at = |t: f32| {
            let f = act.frame_at(&player.ctx, t);
            player.rig.apply(&mut player.skel, &f);
            let mut v: Vec<Vec3> = PARTS.iter().map(|&p| player.rig.part(&player.skel, p).0 / u).collect();
            v.extend([f.camera.target, Vec3::splat(f.camera.height)]);
            v
        };
        let (a1, a0, b0, b1) = (at(at_seam - e * 2.0), at(at_seam - e), at(at_seam), at(at_seam + e));
        let gap = (0..a0.len()).map(|k| (a0[k] + (a0[k] - a1[k]) - b0[k]).length()).fold(0.0, f32::max);
        let jerk = (0..a0.len()).map(|k| ((a0[k] - a1[k]) / e - (b1[k] - b0[k]) / e).length()).fold(0.0, f32::max);
        if gap > 0.008 {
            say(name, gap, at_seam);
        }
        if jerk > 0.45 {
            say(speed, jerk, at_seam);
        }
    };
    seam("the intro does not end where the idle starts", "speed changes at once from intro to idle", l);
    seam("the idle's end does not meet its start", "speed changes at once where the idle repeats", l + i);
    found
}

/// How fast something turns or goes in an animation at most: a second, and a second squared.
#[derive(Clone, Copy, Debug, Default)]
pub struct Most {
    pub speed: f32,
    pub push: f32,
    /// When that push was.
    pub at: f32,
}

/// The head's turning on the chest, and what the chest, the upper arms and the hands do: degrees, the hands in hip heights.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub head: Most,
    pub chest: Most,
    pub upper_arms: Most,
    pub hands: Most,
    /// Turn of the upper arm about itself against its shoulder, at most, and when.
    pub twist: (f32, f32),
    /// The highest an upper arm is, from hanging down, and when.
    pub high: (f32, f32),
    /// How far its weight is beside both feet while they stand (hip heights), and when: what it leans on and sits on counts as nothing.
    pub beside: (f32, f32),
    /// How deep a hand's middle is in its own chest (hip heights), and when.
    pub inside: (f32, f32),
}

/// Where its weight is: the share of a body's parts, each at its middle.
fn weight(at: impl Fn(Part) -> Vec3) -> Vec3 {
    use Part::*;
    let mid = |a, b| (at(a) + at(b)) * 0.5;
    at(Head) * 0.08
        + mid(Hips, UpperChest) * 0.498
        + (mid(UpperArmL, ForearmL) + mid(UpperArmR, ForearmR)) * 0.028
        + (mid(ForearmL, HandL) + mid(ForearmR, HandR)) * 0.022
        + (mid(ThighL, ShinL) + mid(ThighR, ShinR)) * 0.1
        + (mid(ShinL, FootL) + mid(ShinR, FootR)) * 0.0465
        + (at(FootL) + at(FootR)) * 0.0145
}

/// Plays it as [`look`] does and measures how it moves.
pub fn motion(player: &mut Player, act: &'static Act) -> Motion {
    let u = player.rig.unit;
    player.play(act);
    player.ctx.attention = 0.0;
    player.advance(0.0);
    let mut m = Motion::default();
    // (part it turns against, part)
    let turns = [(Part::UpperChest, Part::Head), (Part::Hips, Part::UpperChest), (Part::UpperChest, Part::UpperArmL), (Part::UpperChest, Part::UpperArmR)];
    let mut before: Option<([glam::Quat; 4], [Vec3; 2])> = None;
    let mut speeds: Option<([Vec3; 4], [Vec3; 2])> = None;
    for _ in 0..((act.intro_len + act.crossfade + act.idle_len) * RATE) as usize {
        let (s, t) = (&player.skel, player.time);
        let shown = player.frame.skin.opacity > 0.05 && player.frame.skin.dissolve < 0.95 && player.frame.root.size > -0.9;
        let part = |p| player.rig.part(s, p);
        let now = (turns.map(|(a, b)| part(a).1.inverse() * part(b).1), [Part::HandL, Part::HandR].map(|p| part(p).0 / u));
        if shown && player.frame.feet.iter().all(|f| f.hold > 0.95 && f.pos.y < 0.01) {
            let on: Vec<Vec3> = (0..2).flat_map(|k| player.rig.sole(s, k)).collect();
            let at = weight(|p| part(p).0);
            // The farthest it is beyond them in any direction, their own breadth let off.
            let far = (0..32).map(|i| Vec3::new((i as f32 * 0.19635).cos(), 0.0, (i as f32 * 0.19635).sin())).map(|d| at.dot(d) - on.iter().map(|p| p.dot(d)).fold(f32::MIN, f32::max)).fold(f32::MIN, f32::max) / u - player.rig.body.foot_half;
            if far > m.beside.0 {
                m.beside = (far, t);
            }
        }
        if shown {
            let (at, turn) = part(Part::Chest);
            let (b, up) = (&player.rig.body, (part(Part::UpperChest).0 - at).length() / u);
            for hand in [Part::HandL, Part::HandR] {
                let q = turn.inverse() * (part(hand).0 - at) / u;
                let deep = (1.0 - (q.x / b.chest_side).hypot(q.z / b.chest_front)) * b.chest_front;
                if (0.0..up + 0.1).contains(&q.y) && deep > m.inside.0 {
                    m.inside = (deep, t);
                }
            }
        }
        for k in 0..2 {
            let up = (now.0[2 + k] * -Vec3::Y).angle_between(-Vec3::Y).to_degrees();
            if shown && up > m.high.0 {
                m.high = (up, t);
            }
        }
        let twist = (0..2).map(|k| player.rig.arm_twist(s, k).abs()).fold(0.0, f32::max);
        if shown && twist > m.twist.0 {
            m.twist = (twist, t);
        }
        if let Some(b) = before.filter(|_| shown) {
            let turn = |k: usize| {
                let q = b.0[k].inverse() * now.0[k];
                (if q.w < 0.0 { -q } else { q }).to_scaled_axis().map(f32::to_degrees) * RATE
            };
            let speed = ([0, 1, 2, 3].map(turn), [0, 1].map(|k: usize| (now.1[k] - b.1[k]) * RATE));
            if let Some(l) = speeds {
                let see = |of: &mut Most, v: Vec3, w: Vec3| {
                    of.speed = of.speed.max(v.length());
                    let push = (v - w).length() * RATE;
                    if push > of.push {
                        (of.push, of.at) = (push, t);
                    }
                };
                see(&mut m.head, speed.0[0], l.0[0]);
                see(&mut m.chest, speed.0[1], l.0[1]);
                (0..2).for_each(|k| {
                    see(&mut m.upper_arms, speed.0[2 + k], l.0[2 + k]);
                    see(&mut m.hands, speed.1[k], l.1[k]);
                });
            }
            speeds = Some(speed);
        } else {
            speeds = None;
        }
        before = Some(now);
        player.advance(1.0 / RATE);
    }
    m
}
