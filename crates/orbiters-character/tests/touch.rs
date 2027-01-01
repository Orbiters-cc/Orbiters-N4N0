//! A hand on it: whatever it does and wherever it is taken, no foot slides, nothing jumps, and it goes back to what it did.
use glam::Vec3;
use orbiters_character::acts::{ACTS, Act, Brings, Still};
use orbiters_character::ctx::Ctx;
use orbiters_character::frame::{Frame, Upheld};
use orbiters_character::check::{Felt, Hands, touched, touched_for};
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use orbiters_character::touch::own::Mood;
use orbiters_character::touch::{Spot, common};
use std::sync::{Arc, LazyLock};

fn player(b: Build) -> Player {
    let c = character(b);
    let (rig, skel) = Rig::new(&c).unwrap();
    let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(&c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// The most a joint's speed changes in one frame of 1/60 s, hip heights a second, and how far a foot may slide. A friendly bump
/// alone gives 0.6; a hand that is thrown up for a high five 1.3.
const JOLT: f32 = 1.55;
const SLIDE: f32 = 0.02;
/// What shakes itself does so several times a second, a line that jerks jerks, and so does a hiccup: as quick as it is meant.
const SHAKES: [&str; 5] = ["shakes-the-water-off", "foot-thumps", "the-line-jerks", "hic-pardon", "hic-hic-hic"];
const SHAKEN: f32 = 2.8;
/// What a wrist is past its limits, and what a hand turns in one frame, degrees, beside what the animation does.
const WRUNG: f32 = 4.0;
const WHIPS: f32 = 26.0;
fn wrung(f: &Felt) -> Vec<String> {
    let hand = |k: usize| ["left", "right"][k];
    let mut wrong = vec![];
    if f.wrist.0 > WRUNG {
        wrong.push(format!("the {} hand {:.0} past what a wrist does at {:.2}", hand(f.wrist.2), f.wrist.0, f.wrist.1));
    }
    if f.whips.0 > WHIPS {
        wrong.push(format!("the {} hand whips by {:.0} at {:.2}", hand(f.whips.2), f.whips.0, f.whips.1));
    }
    wrong
}

fn all(name: &str, build: Build) {
    let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let hands = [
        Hands::Click(Spot::Head),
        Hands::Click(Spot::ShoulderR),
        Hands::Click(Spot::Chest),
        Hands::Click(Spot::Back),
        Hands::Clicks(Spot::HandL, 4),
        Hands::Pull(Spot::HandR, v(0.75, 0.1, 0.5), 1.4),
        Hands::Pull(Spot::HandL, v(-0.9, 0.2, 0.2), 0.0),
        Hands::Pull(Spot::Head, v(0.3, -0.15, 0.1), 0.8),
        Hands::Pull(Spot::Tail, v(-0.9, 0.1, -0.3), 1.0),
    ];
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS
            .iter()
            .enumerate()
            .map(|(n, act)| {
                s.spawn(move || {
                    let mut p = player(build);
                    let mut q = p.again();
                    let mut found = vec![];
                    for (k, h) in hands.into_iter().enumerate() {
                        // Any moment of it, the same one every time.
                        let x = ((n * 31 + k * 17 + 7) as f32 * 0.618_034).fract();
                        let at = (act.intro_len + act.idle_len) * x;
                        p.touch.seed((n * 100 + k) as u32);
                        let f = touched(&mut p, &mut q, act, at, h);
                        let mut wrong = f.wrong.clone();
                        wrong.extend(wrung(&f));
                        if f.slides.0 > SLIDE {
                            wrong.push(format!("a foot slides {:.3} at {:.2}", f.slides.0, f.slides.1));
                        }
                        if f.jolt.0 > if f.reactions.iter().any(|r| SHAKES.contains(r)) { SHAKEN } else { JOLT } {
                            wrong.push(format!("{:?} jolts by {:.2} at {:.2}", f.jolt.2, f.jolt.0, f.jolt.1));
                        }
                        println!("{} from {at:.2} {h:?}: jolt {:.2} {:?} at {:.2}, far {:.2}, back {:.1}, {:?}", act.id, f.jolt.0, f.jolt.2, f.jolt.1, f.far, f.back, f.reactions);
                        found.extend(wrong.into_iter().map(|w| format!("{name}, {} from {at:.2}, {h:?} {:?}: {w}", act.id, f.reactions)));
                    }
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}

#[test]
fn a_human_takes_it() {
    all("human", Build::HUMAN);
}
#[test]
fn one_with_paws_and_a_tail_takes_it() {
    all("digitigrade", Build::DIGITIGRADE);
}
#[test]
fn a_small_one_with_a_big_head_takes_it() {
    all("small", Build::SMALL);
}
#[test]
fn long_arms_and_no_fingers_take_it() {
    all("long arms", Build { arms: 1.35, scale: 1.7, chest: false, fingers: false, ..Build::HUMAN });
}

/// Each of an animation's own reactions, in several moments of its idle: smooth like the rest, and one that never finds the hand it
/// needs has no business there.
fn own(name: &str, build: Build) {
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS
            .iter()
            .map(|act| {
                s.spawn(move || {
                    let (mut p, mut found) = (player(build), vec![]);
                    let mut q = p.again();
                    p.play(act);
                    p.time = act.intro_len + act.idle_len * 0.4;
                    p.advance(0.0);
                    for (n, r) in p.frame.touched.reactions.iter().enumerate() {
                        // (A bubble of its own has to be there for these.)
                        if r.nth[0] == u32::MAX {
                            continue;
                        }
                        let mut seen = 0;
                        for k in 0..5 {
                            let at = act.intro_len + act.idle_len * ((n * 7 + k * 21) as f32 / 100.0).fract();
                            let spot = r.spots.first().copied().unwrap_or([Spot::Chest, Spot::ShoulderL, Spot::Head][k % 3]);
                            let hand = if r.mood == Mood::Pulled { Hands::Pull(Spot::HandR, Vec3::new(0.25, 0.05, 0.15), 0.4) } else { Hands::Click(spot) };
                            p.touch.seed((n * 100 + k) as u32);
                            let f = touched_for(&mut p, &mut q, act, at, hand, Some(r.id));
                            if !f.reactions.contains(&r.id) {
                                println!("miss {name} {} {} at {at:.2}: {:?}", act.id, r.id, f.reactions);
                                continue;
                            }
                            seen += 1;
                            println!("own {name} {} {} at {at:.2}: jolt {:.2} {:?} at {:.2}, slides {:.3}", act.id, r.id, f.jolt.0, f.jolt.2, f.jolt.1, f.slides.0);
                            let most = if SHAKES.contains(&r.id) { SHAKEN } else { JOLT };
                            let wrong: Vec<String> = f.wrong.iter().cloned().chain(wrung(&f)).collect();
                            if f.jolt.0 > most || f.slides.0 > SLIDE || !wrong.is_empty() {
                                found.push(format!("{name}, {} from {at:.2}, {}: {:?} jolts by {:.2} at {:.2}, slides {:.3} {:?}", act.id, r.id, f.jolt.2, f.jolt.0, f.jolt.1, f.slides.0, wrong));
                            }
                        }
                        if seen == 0 {
                            found.push(format!("{name}, {}, {}: never", act.id, r.id));
                        }
                    }
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}
#[test]
fn a_human_has_all_its_own_to_say() {
    own("human", Build::HUMAN);
}
#[test]
fn one_with_a_tail_has_all_its_own_to_say() {
    own("digitigrade", Build::DIGITIGRADE);
}

/// Whatever it has to say to a click, the wall it leans on and the seat it sits on stay where they are under it.
fn holds(name: &str, build: Build) {
    // (Its shoulder at the wall, and its hips on the seat, hip heights.)
    const STAYS: f32 = 0.03;
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS
            .iter()
            .map(|act| {
                s.spawn(move || {
                    let (mut p, mut found) = (player(build), vec![]);
                    let mut q = p.again();
                    let u = p.rig.unit;
                    // (What several animations share is written for any seat too.)
                    p.play(act);
                    p.time = act.intro_len;
                    p.advance(0.0);
                    let shared: Vec<_> = p.frame.touched.reactions.iter().filter(|r| r.shared && r.mood == Mood::Friendly).map(|r| r.id).collect();
                    for id in common().chain(shared) {
                        for x in [&mut p, &mut q] {
                            x.play(act);
                            x.ctx.attention = 0.0;
                            x.time = act.intro_len + act.idle_len * 0.4;
                            x.advance(0.0);
                        }
                        let on = match p.frame.held {
                            Upheld::Leans(0) => Part::UpperArmL,
                            Upheld::Leans(_) => Part::UpperArmR,
                            _ if p.frame.feet.iter().any(|f| f.hold < 0.5) || p.frame.root.pos.y > 0.1 || p.frame.pose.hips.y < -0.25 => Part::Hips,
                            _ => return found,
                        };
                        p.touch.wish(id);
                        let h = p.aim(Spot::Chest);
                        p.press(h);
                        let mut worst = (0.0f32, 0.0);
                        for k in 0..300 {
                            if k == 5 {
                                p.let_go();
                            }
                            p.advance(1.0 / 60.0);
                            q.advance(1.0 / 60.0);
                            if p.touch.shown().off > 0.02 {
                                break;
                            }
                            // (The bump itself may push it.)
                            let d = (p.rig.part(&p.skel, on).0 - q.rig.part(&q.skel, on).0) / u;
                            let d = if on == Part::Hips { d.length() } else { d.x.abs() };
                            if k > 40 && d > worst.0 {
                                worst = (d, k as f32 / 60.0);
                            }
                        }
                        println!("holds {name} {} {id}: {:.3} at {:.2}", act.id, worst.0, worst.1);
                        if worst.0 > STAYS {
                            found.push(format!("{name}, {}, {id}: {on:?} {:.3} away at {:.2}", act.id, worst.0, worst.1));
                        }
                    }
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}
#[test]
fn what_holds_it_stays_under_it() {
    holds("human", Build::HUMAN);
    holds("digitigrade", Build::DIGITIGRADE);
}

/// Feet that never leave the ground: one crossed before the other, wide and turned out, on the toes of one.
fn planted(t: f32, ctx: &Ctx, by: [(Vec3, f32); 2], tips: f32) -> Frame {
    let mut f = Frame::new(ctx);
    for (foot, (at, yaw)) in f.feet.iter_mut().zip(by) {
        foot.pos += at;
        foot.yaw += yaw;
    }
    f.feet[1].roll += tips;
    f.pose.hips.x += 0.05 + 0.01 * (t * 1.5).sin();
    f
}
fn act(id: &'static str, idle: fn(f32, &Ctx) -> Frame) -> Act {
    let still = Still { at: 0.0, x: 0.0, low: 0.0, high: 2.0 };
    Act { id, intro_len: 0.5, idle_len: 8.0, echo: 0.0, crossfade: 0.0, brings: Brings::Nothing, still, intro: idle, idle }
}
static PLANTED: LazyLock<[Act; 4]> = LazyLock::new(|| {
    [
        act("crossed", |t, c| planted(t, c, [(Vec3::ZERO, 0.0), (Vec3::new(-0.13, 0.0, 0.10), 8.0)], 0.0)),
        act("wide", |t, c| planted(t, c, [(Vec3::new(-0.10, 0.0, 0.03), -14.0), (Vec3::new(0.10, 0.0, -0.05), 16.0)], 0.0)),
        act("one ahead", |t, c| planted(t, c, [(Vec3::new(0.02, 0.0, -0.09), -5.0), (Vec3::new(0.0, 0.0, 0.10), 12.0)], 12.0)),
        act("close", |t, c| planted(t, c, [(Vec3::new(0.02, 0.0, 0.0), 0.0), (Vec3::new(-0.02, 0.0, 0.0), 0.0)], 0.0)),
    ]
});

/// Let go in the middle of a step, it still ends in its own stance, though the animation never lifts a foot to help.
#[test]
fn a_foot_that_never_leaves_the_ground_finds_home_too() {
    let v = Vec3::new;
    let pulls = [(Spot::Head, v(0.3, -0.15, 0.1)), (Spot::HandR, v(0.75, 0.1, 0.5)), (Spot::HandL, v(-0.6, 0.0, -0.3)), (Spot::Tail, v(-0.5, 0.1, -0.5)), (Spot::Chest, v(0.0, 0.0, 0.6))];
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = PLANTED
            .iter()
            .flat_map(|act| [Build::HUMAN, Build::DIGITIGRADE, Build::SMALL].map(|b| (act, b)))
            .map(|(act, build)| {
                s.spawn(move || {
                    let (mut p, mut found) = (player(build), vec![]);
                    let mut q = p.again();
                    for (spot, by) in pulls {
                        for held in [0.3, 0.5, 0.7, 0.8, 0.9, 1.1, 1.4] {
                            p.touch.seed((held * 10.0) as u32);
                            let f = touched(&mut p, &mut q, act, 2.0, Hands::Pull(spot, by, held));
                            // (Seconds after it was let go; what it has to say about it is among them.)
                            if !(f.back < 9.0) || f.slides.0 > SLIDE || f.jolt.0 > JOLT {
                                found.push(format!("{} {spot:?} {held}: back {:.1}, far {:.3}, slides {:.3}, {:?} jolts {:.2} at {:.2} {:?}", act.id, f.back, f.far, f.slides.0, f.jolt.2, f.jolt.0, f.jolt.1, f.reactions));
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}

/// Less motion is wanted: it gives way a little and makes a face, on the spot, no arm goes anywhere, and the moment of its animation
/// stays the moment.
#[test]
fn with_less_motion_a_touch_is_a_small_thing() {
    for (n, act) in ACTS.iter().enumerate() {
        let mut p = player(Build::HUMAN);
        p.touch.small(true);
        p.play(act);
        p.seek(act.intro_len + act.crossfade);
        let time = p.time;
        let parts = [Part::Head, Part::Hips, Part::HandL, Part::HandR, Part::FootL, Part::FootR];
        let at = |p: &Player| parts.map(|k| p.rig.part(&p.skel, k).0 / p.rig.unit);
        (0..90).for_each(|_| p.stand(1.0 / 60.0));
        let (was, mut far, mut seen) = (at(&p), [0.0f32; 6], 0.0f32);
        for (k, spot) in [Spot::Head, Spot::HandR, Spot::Chest].into_iter().enumerate() {
            p.touch.seed((n * 3 + k) as u32);
            let h = p.aim(spot);
            p.press(h);
            // A pull is nothing to it.
            for i in 0..12 {
                p.drag(h.at + Vec3::new(0.1 * i as f32, 0.0, 0.0) * p.rig.unit);
                p.stand(1.0 / 60.0);
            }
            p.let_go();
            for _ in 0..200 {
                p.stand(1.0 / 60.0);
                seen = seen.max(p.touch.shown().weight);
                let now = at(&p);
                (0..6).for_each(|i| far[i] = far[i].max(now[i].distance(was[i])));
            }
        }
        assert!(seen > 0.9, "{}: it does react", act.id);
        assert!(far[0] < 0.16 && far[1] < 0.05 && far[2].max(far[3]) < 0.14 && far[4].max(far[5]) < 0.01, "{}: head, hips, hands, feet went {far:.3?}", act.id);
        for _ in 0..240 {
            p.stand(1.0 / 60.0);
        }
        assert!(p.time == time && !p.touch.awake(), "{}: over, and where it was", act.id);
    }
}

/// Where a tail ends is a point set by hand, and some are far off in the open: the bone has the size of an avatar a hundred times
/// smaller. It swings by that point, but nobody clicks on it, it lies on the ground no differently, and a click throws nothing about.
#[test]
fn a_tail_that_ends_far_off_is_touched_where_it_is() {
    // (All of the tail, or its last bone alone: then there is none before it to say how long that is.)
    let with = |far: f32, alone: bool| {
        let mut c = character(Build::DIGITIGRADE);
        let last = c.skeleton.names.iter().rposition(|n| n.starts_with("Tail")).unwrap();
        let tail = c.phys_bones.iter_mut().find(|p| p.object == "Tail").unwrap();
        tail.endpoint_position = Vec3::new(0.0, 0.3, -1.0).normalize() * far;
        if alone {
            tail.root = last;
        }
        let (rig, skel) = Rig::new(&c).unwrap();
        let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
        Player::new(&c, Arc::new(rig), skel, model.binds, &ACTS[0])
    };
    let mut found = vec![];
    for (act, alone) in ACTS.iter().flat_map(|a| [(a, false), (a, true)]) {
        // The same avatar with a tail that ends where it is seen to, and with one that ends 17 metres away.
        let [mut near, mut far] = [with(0.12, alone), with(17.0, alone)].map(|mut p| {
            p.play(act);
            p.seek(act.intro_len + 3.2);
            (0..5).for_each(|_| p.advance(1.0 / 60.0));
            p
        });
        let u = far.rig.unit;
        let at = |p: &Player, k: Part| p.rig.part(&p.skel, k).0 / u;
        let hit = far.aim(Spot::Tail);
        let off = hit.at.distance(at(&far, Part::Hips) * u) / u;
        if off > 2.0 {
            found.push(format!("{}, alone {alone}: its tail is taken {off:.1} from its hips", act.id));
        }
        // Beside it there is nothing. (Its last bone may be seen to go on for 0.35, and a click so near that end is one on it.)
        let near_it = 0.35 + 0.05 + 0.35 * 0.6;
        let from = Vec3::new(0.0, 1.0, 5.0) * u;
        let beside = (0..200).filter_map(|i| {
            let (x, y) = ((i % 20) as f32 * 0.4 - 3.8, (i / 20) as f32 * 0.4 - 0.8);
            let to = Vec3::new(x, y, 0.0) * u;
            let hit = far.hit(from, (to - from).normalize())?;
            let bones = far.skel.world.iter().map(|m| m.w_axis.truncate()).filter(|b| (*b - from).cross((to - from).normalize()).length() < near_it * u).count();
            (bones == 0).then_some(hit.spot)
        });
        let beside = beside.count();
        if beside > 0 {
            found.push(format!("{}, alone {alone}: {beside} places beside it are its {:?}", act.id, hit.spot));
        }
        for p in [&mut near, &mut far] {
            let hit = p.aim(Spot::Tail);
            p.touch.seed(7);
            p.press(hit);
        }
        let mut most = 0.0f32;
        for i in 0..40 {
            if i == 6 {
                near.let_go();
                far.let_go();
            }
            near.advance(1.0 / 60.0);
            far.advance(1.0 / 60.0);
            most = [Part::HandL, Part::HandR, Part::UpperChest].into_iter().map(|k| at(&near, k).distance(at(&far, k))).fold(most, f32::max);
        }
        println!("{}, alone {alone}: taken {off:.2} from the hips, {beside} beside, {most:.4} apart", act.id);
        if most > 0.06 {
            found.push(format!("{}, alone {alone}: a click throws it {most:.2} farther than with a tail that ends at its end", act.id));
        }
    }
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}
