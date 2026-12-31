//! What a tail does in every animation, on bodies with all sorts of them: it is never a stick for long, never through the ground,
//! and nothing throws it about.
use orbiters_character::acts::ACTS;
use orbiters_character::format::Character;
use orbiters_character::glam::Vec3;
use orbiters_character::made_up::{Build, character};
use orbiters_character::rig::Part;
use orbiters_character::{mesh::Model, player::Player, rig::Rig};
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;
/// Its ends this far apart, of its length, are a stick; and for so many seconds without a break is too long.
const STICK: (f32, f32) = (0.965, 1.5);
/// A stump only perks up, it has no length to hang in a bow.
const STUMP: (f32, f32) = (0.98, 1.5);
/// Three bones have a single joint in the part one sees: with 16 degrees there it is bent as such a tail is, and with nothing else to
/// bend it is straight whenever that joint goes from one side to the other.
const THREE: (f32, f32) = (0.99, 3.5);

fn player(c: &Character) -> Player {
    let (rig, skel) = Rig::new(c).unwrap();
    let m = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(c, Arc::new(rig), skel, m.binds, &ACTS[0])
}

/// How a tail fares in one animation, hip heights and seconds.
#[derive(Clone, Copy, Debug, Default)]
struct Fares {
    /// The longest it is a stick, and when that ends.
    stick: (f32, f32),
    /// How far under the ground it gets.
    under: (f32, f32),
    /// The quickest its tip is thrown about, against the hips.
    jolt: (f32, f32),
    /// How far its tip goes about while nothing much happens.
    travel: f32,
}

fn fares(p: &mut Player, act: &'static orbiters_character::acts::Act, stick: (f32, f32)) -> Fares {
    let tail = p.rig.tails[0].clone();
    let shown = (p.ctx.tail().unwrap().shown() + 1).min(tail.len());
    let u = p.rig.unit;
    let (mut out, mut since) = (Fares::default(), 0.0);
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    let mut tips = [Vec3::ZERO; 3];
    p.play(act);
    p.advance(0.0);
    for i in 0..((act.intro_len + act.idle_len) / DT) as usize {
        p.advance(DT);
        let at: Vec<Vec3> = tail[..shown].iter().map(|b| p.skel.world_pos(*b) / u).collect();
        let long: f32 = at.windows(2).map(|w| w[0].distance(w[1])).sum();
        since = if at[0].distance(at[shown - 1]) > stick.0 * long { since + DT } else { 0.0 };
        if since > out.stick.0 {
            out.stick = (since, p.time);
        }
        // (Below the stage there is no ground: it comes up from there.)
        let ground = p.frame.root.pos.y.min(0.0);
        let low = ground - at.iter().map(|q| q.y).fold(f32::MAX, f32::min);
        if low > out.under.0 {
            out.under = (low, p.time);
        }
        let (o, q) = p.rig.part(&p.skel, Part::Hips);
        let tip = q.inverse() * (at[shown - 1] - o / u);
        tips = [tips[1], tips[2], tip];
        let push = (tips[2] - tips[1] * 2.0 + tips[0]).length() / DT / DT;
        if i > 2 && push > out.jolt.0 {
            out.jolt = (push, p.time);
        }
        if p.time > act.intro_len {
            (lo, hi) = (lo.min(tip), hi.max(tip));
        }
    }
    out.travel = (hi - lo).length();
    out
}

fn all_of(name: &str, c: &Character, stick: (f32, f32)) {
    let mut p = player(c);
    let mut found = vec![];
    for a in ACTS {
        let f = fares(&mut p, a, stick);
        println!("{name:>12} {:>18}: stick {:.1} s at {:.1} | under {:.3} at {:.1} | jolt {:5.0} at {:.1} | travel {:.2}", a.id, f.stick.0, f.stick.1, f.under.0, f.under.1, f.jolt.0, f.jolt.1, f.travel);
        if f.stick.0 > stick.1 || f.under.0 > 0.03 || f.jolt.0 > 1500.0 || f.travel < 0.1 {
            found.push(format!("{}: {f:?}", a.id));
        }
    }
    assert!(found.is_empty(), "{name}\n{}", found.join("\n"));
}

const FOX: Build = Build::DIGITIGRADE;

#[test]
fn a_tail_as_most_have_it() {
    all_of("seven bones", &character(FOX), STICK);
}
#[test]
fn one_of_three_bones() {
    all_of("three bones", &character(Build { tail_bones: 3, ..FOX }), THREE);
}
#[test]
fn a_long_one_of_many_bones() {
    all_of("long", &character(Build { tail_bones: 16, tail_long: 1.6, ..FOX }), STICK);
}
#[test]
fn a_short_thick_one() {
    all_of("short", &character(Build { tail_bones: 5, tail_long: 0.6, tail_thick: 1.6, ..FOX }), STUMP);
}
/// Nothing in the project swings it: we do.
#[test]
fn one_without_phys_bones() {
    let mut c = character(FOX);
    c.phys_bones.retain(|p| p.object != "Tail");
    all_of("no PhysBone", &c, STICK);
}
/// One that VRChat would swing round the shape it was modelled in follows what we bend all the same.
#[test]
fn one_that_says_it_is_animated_does_the_same() {
    let mut c = character(FOX);
    let mut a = player(&c);
    c.phys_bones.iter_mut().for_each(|p| p.is_animated = true);
    let mut b = player(&c);
    let tip = *a.rig.tails[0].last().unwrap();
    for p in [&mut a, &mut b] {
        p.play(&ACTS[0]);
        p.seek(9.0);
    }
    assert!(a.skel.world_pos(tip).distance(b.skel.world_pos(tip)) < 1e-4);
    // And whoever takes the avatar back has its PhysBones as they were.
    assert!(a.into_parts().2.iter().all(|c| !c.settings.is_animated) && b.into_parts().2.iter().all(|c| c.settings.is_animated));
}
/// Where there is none nothing is worked out for one.
#[test]
fn without_a_tail_there_is_none() {
    let mut p = player(&character(Build::HUMAN));
    assert!(p.rig.tails.is_empty() && p.ctx.tail().is_none() && p.chains_mut().is_empty());
}
