//! What can be found wrong with an animation on a body without looking at it. For tests: `tests/animations.rs`.
use crate::acts::Act;
use crate::player::{Player, RATE};
use crate::rig::{PARTS, Part};
use glam::{Quat, Vec3};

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

/// What a hand does in [`touched`].
#[derive(Clone, Copy, Debug)]
pub enum Hands {
    Click(crate::touch::Spot),
    /// So many, one every 0.7 s.
    Clicks(crate::touch::Spot, u32),
    /// Held and drawn that far (hip heights, stage axes) in so many seconds, held for as long again, let go; 0: thrown.
    Pull(crate::touch::Spot, Vec3, f32),
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Felt {
    /// How far a standing foot slides, hip heights.
    pub slides: (f32, f32),
    /// How much the speed of a joint changes from one frame to the next more than in the animation alone, hip heights a second; a
    /// fingertip's counts half, a hand's seven tenths.
    pub jolt: (f32, f32, Option<Part>),
    /// The farthest a joint was from where the animation has it.
    pub far: f32,
    /// Seconds from the last of the hand until all is as the animation has it.
    pub back: f32,
    /// How far a hand is past what a wrist does, and how far it turns from one frame to the next: degrees, when, which hand.
    pub wrist: (f32, f32, usize),
    pub whips: (f32, f32, usize),
    pub reactions: Vec<&'static str>,
    pub wrong: Vec<String>,
}

/// Plays an animation to a moment, does something to it there, and compares it with one nobody touches. The second player is
/// another of the same avatar ([`Player::again`]).
pub fn touched(p: &mut Player, alone: &mut Player, act: &'static Act, at: f32, hands: Hands) -> Felt {
    touched_for(p, alone, act, at, hands, None)
}
/// The same, and what it has to say about it is told.
pub fn touched_for(p: &mut Player, alone: &mut Player, act: &'static Act, at: f32, hands: Hands, wish: Option<&str>) -> Felt {
    const DT: f32 = 1.0 / RATE;
    let u = p.rig.unit;
    for q in [&mut *p, &mut *alone] {
        q.play(act);
        q.ctx.attention = 0.0;
        q.time = at;
        q.advance(0.0);
    }
    if let Some(id) = wish {
        p.touch.wish(id);
    }
    let mut felt = Felt { back: f32::NAN, ..Felt::default() };
    // (Long arms swing farther with the same turn.)
    let arms = (0.85 / p.rig.body.arm.max(0.1)).min(1.0);
    // (Ears and the tail are the PhysBones' own.)
    let own = PARTS.iter().position(|p| *p == Part::TailBase).unwrap_or(PARTS.len());
    let mut last: Option<[Vec<Vec3>; 2]> = None;
    let mut speeds: Option<[Vec<Vec3>; 2]> = None;
    let mut held: [Option<Vec3>; 4] = [None; 4];
    let (mut from, mut done, mut time, mut end) = (Vec3::ZERO, 0, 0.0f32, 0.0f32);
    let mut pulling = false;
    let mut palms: Option<[[Quat; 2]; 2]> = None;
    while time < end + 16.0 {
        // The hand.
        match hands {
            Hands::Click(spot) | Hands::Clicks(spot, _) => {
                let n = if let Hands::Clicks(_, n) = hands { n } else { 1 };
                if done < n * 2 && time >= (done / 2) as f32 * 0.7 + 0.1 + (done % 2) as f32 * 0.09 {
                    if done % 2 == 0 { p.press(p.aim(spot)) } else { p.let_go() }
                    (done, end) = (done + 1, time);
                }
            }
            Hands::Pull(spot, by, secs) => {
                if done == 0 && time >= 0.1 {
                    let h = p.aim(spot);
                    (from, done, pulling) = (h.at, 1, true);
                    p.press(h);
                }
                if pulling {
                    let t = time - 0.1;
                    let out = secs.max(0.13);
                    p.drag(from + by * u * if secs > 0.0 { crate::anim::smooth(t / out) } else { (t / out).min(1.0) });
                    if t >= if secs > 0.0 { secs * 2.0 } else { out } {
                        p.let_go();
                        (pulling, end) = (false, time);
                    }
                }
            }
        }
        p.advance(DT);
        alone.advance(DT);
        time += DT;
        let s = p.touch.shown();
        if !s.reaction.is_empty() && felt.reactions.last() != Some(&s.reaction) {
            felt.reactions.push(s.reaction);
        }
        if p.skel.world.iter().any(|m| !m.is_finite()) {
            felt.wrong.push(format!("not a number at {time:.2}"));
            break;
        }
        let places = |p: &Player| -> Vec<Vec3> { PARTS.iter().map(|&k| p.rig.part(&p.skel, k).0 / u).collect() };
        let now = [places(p), places(alone)];
        let far = (0..own).map(|k| now[0][k].distance(now[1][k])).fold(0.0, f32::max);
        felt.far = felt.far.max(far);
        if let Some(l) = &last {
            let speed: [Vec<Vec3>; 2] = std::array::from_fn(|i| now[i].iter().zip(&l[i]).map(|(a, b)| (*a - *b) * RATE).collect());
            if let Some(b) = &speeds {
                for k in 0..own {
                    // (A hand is at the end of an arm, and a fingertip at the end of everything: they flick.)
                    let change = |i: usize| speed[i][k].distance(b[i][k]);
                    let d = (change(0) - change(1)) * match PARTS[k] {
                        Part::HandL | Part::HandR => 0.7 * arms,
                        Part::IndexTipL | Part::IndexTipR => 0.5 * arms,
                        _ => 1.0,
                    };
                    if d > felt.jolt.0 {
                        felt.jolt = (d, time, Some(PARTS[k]));
                    }
                }
            }
            speeds = Some(speed);
        }
        last = Some(now);
        for k in 0..2 {
            for (j, q) in p.rig.sole(&p.skel, k).map(|q| q / u).iter().enumerate() {
                let kept = &mut held[k * 2 + j];
                // (Where the animation itself moves the foot it is its own affair.)
                let foot = &p.frame.feet[k];
                // (From the moment it is on its way up it is a step.)
                if foot.hold > 0.95 && foot.pos.y < 0.004 && q.y < 0.006 {
                    let start = kept.get_or_insert(*q);
                    let d = Vec3::new(q.x - start.x, 0.0, q.z - start.z).length();
                    if d > felt.slides.0 {
                        felt.slides = (d, time);
                    }
                } else {
                    *kept = None;
                }
                if foot.hold > 0.95 && q.y < -0.02 {
                    felt.wrong.push(format!("a foot {:.3} below the ground at {time:.2}", -q.y));
                }
            }
        }
        // (What the animation alone does is its own affair here too.)
        let hands = |p: &Player| [Part::HandL, Part::HandR].map(|h| p.rig.part(&p.skel, h).1);
        let turned = [hands(p), hands(alone)];
        for k in 0..2 {
            let over = p.rig.seen_wrist(&p.skel, k).over() - alone.rig.seen_wrist(&alone.skel, k).over();
            if over > felt.wrist.0 {
                felt.wrist = (over, time, k);
            }
            if let Some(was) = &palms {
                let by = |i: usize| turned[i][k].angle_between(was[i][k]).to_degrees();
                let by = by(0) - by(1);
                if by > felt.whips.0 {
                    felt.whips = (by, time, k);
                }
            }
        }
        palms = Some(turned);
        let b = p.rig.bends(&p.skel);
        if b[0].max(b[1]) > 156.0 || b[2].max(b[3]) > 160.0 {
            felt.wrong.push(format!("a joint bent too far at {time:.2}: {b:.0?}"));
        }
        let turn = |a: Part, b: Part| p.rig.part(&p.skel, a).1.angle_between(p.rig.part(&p.skel, b).1).to_degrees();
        for (a, b, most) in [(Part::UpperChest, Part::Head, 100.0), (Part::Hips, Part::UpperChest, 85.0)] {
            if turn(a, b) > most {
                felt.wrong.push(format!("{b:?} turned {:.0} on {a:?} at {time:.2}", turn(a, b)));
            }
        }
        if end > 0.0 && !pulling && far < 0.003 && !p.touch.shown().pulls && p.touch.shown().reaction.is_empty() && time > end + 0.5 {
            felt.back = time - end;
            break;
        }
    }
    if felt.back.is_nan() {
        felt.wrong.push(format!("not back after {:.0} s", time - end));
    }
    felt.wrong.dedup_by(|a, b| a[..12.min(a.len())] == b[..12.min(b.len())]);
    felt.wrong.truncate(4);
    felt
}
