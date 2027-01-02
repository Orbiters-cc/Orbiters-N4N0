//! How one sits whose thighs are thick. Soft legs press together where they meet the trunk and lie beside each other farther on: they are
//! opened as far as their own skin asks for that and no farther than one sits, both the same, and the legs below the knees hang as
//! straight down as those of one whose thighs are thin.
use glam::{Mat3, Quat, Vec3};

/// How far ahead a thigh is and how far its knee is bent while it sits so, degrees.
const AHEAD: f32 = 81.0;
const BENT: f32 = 80.0;
/// As near as thin legs come, [`crate::pose::Leg::side`]; and how far a thigh may point beside straight ahead at most: farther looks like
/// something else than sitting.
const NEAREST: f32 = -1.0;
const FARTHEST: f32 = 14.0;
/// From here to the knee the legs are to lie beside each other, by parts of a thigh. (Nearer to the trunk they are one with it.)
const FROM: f32 = 0.3;
const PARTS: usize = 6;
/// How far each may reach past the middle there and from the second on, hip heights: pressed, and touching.
const PRESSED: [f32; 2] = [0.035, 0.003];
const TOUCHES: f32 = 0.7;
/// Where a hand beside the hips is, by parts of a thigh: from the palm to the fingers' ends.
const HAND: [f32; 2] = [0.1, 0.5];
const HAND_PARTS: usize = 4;

/// A leg of one who stands, of both the mean: its joints, the middle between the legs at 0, its own side at +x.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Joints {
    pub hip: Vec3,
    pub knee: Vec3,
    pub ankle: Vec3,
}

/// The thighs of one who sits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lap {
    /// [`crate::pose::Leg::side`] and [`crate::pose::Leg::out`] of each.
    pub side: f32,
    pub out: f32,
    /// How far each then points beside straight ahead, degrees.
    pub open: f32,
    /// How far beside the middle their skin reaches where a hand beside the hips is, in the measure of the joints.
    pub(crate) beside: f32,
}

/// Thigh and lower leg, turned from how it stands: as [`crate::rig::Rig`] poses a leg of its right side.
fn turned(side: f32, out: f32) -> (Quat, Quat) {
    let thigh = Quat::from_scaled_axis(Vec3::new(-AHEAD.to_radians(), 0.0, side.to_radians())) * Quat::from_rotation_y(out.to_radians());
    (thigh, thigh * Quat::from_rotation_x(BENT.to_radians()))
}

/// How far to turn a thigh that is so far aside about itself for the leg below the knee to lean no farther outward than `lean` (a sine).
fn hangs(side: f32, shin: Vec3, lean: f32) -> f32 {
    let x = Mat3::from_quat(turned(side, 0.0).0).row(0);
    let bent = Quat::from_rotation_x(BENT.to_radians()) * shin;
    // (Its way aside for a turn of `o`: a·cos o + b·sin o + c.)
    let (a, b, c) = (x.x * bent.x + x.z * bent.z, x.x * bent.z - x.z * bent.x, x.y * bent.y);
    let long = a.hypot(b);
    if !(long > 1e-4) || a + c <= lean {
        return 0.0;
    }
    let (at, by) = (b.atan2(a), ((lean - c) / long).clamp(-1.0, 1.0).acos());
    let near = |o: f32| (o + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let (o, p) = (near(at + by), near(at - by));
    (if o.abs() < p.abs() { o } else { p }).to_degrees().clamp(0.0, 35.0)
}

fn part_of(v: &mut [f32], share: f32) -> Option<f32> {
    let at = (v.len().checked_sub(1)? as f32 * share) as usize;
    Some(*v.select_nth_unstable_by(at, f32::total_cmp).1)
}

impl Lap {
    /// `skin`: what the thighs hold, of one who stands, both on one side. `unit`: a hip height in that measure.
    pub(crate) fn of(j: &Joints, skin: impl Iterator<Item = Vec3>, unit: f32) -> Self {
        let (along, shin) = (j.knee - j.hip, (j.ankle - j.knee).normalize_or(-Vec3::Y));
        let long = along.length_squared();
        let thigh = along.normalize_or(-Vec3::Y);
        let lean = (turned(NEAREST, 0.0).1 * shin).x.min(0.05);
        let set = |side: f32| {
            let out = hangs(side, shin, lean);
            Self { side, out, open: (turned(side, out).0 * thigh).x.clamp(-1.0, 1.0).asin().to_degrees(), beside: 0.0 }
        };
        let (mut near, mut by_hand): ([Vec<Vec3>; PARTS], [Vec<Vec3>; HAND_PARTS]) = Default::default();
        for p in skin.filter(|_| long > 1e-8) {
            let p = p - j.hip;
            let t = p.dot(along) / long;
            if (FROM..1.0).contains(&t) {
                near[((t - FROM) / (1.0 - FROM) * PARTS as f32) as usize].push(p);
            }
            if (HAND[0]..HAND[1]).contains(&t) {
                by_hand[((t - HAND[0]) / (HAND[1] - HAND[0]) * HAND_PARTS as f32) as usize].push(p);
            }
        }
        let mut ways = vec![];
        // How far most of these reach toward `way` (+1: outward), from the middle.
        let mut reach = |of: &[Vec3], l: &Self, way: f32| {
            let x = Mat3::from_quat(turned(l.side, l.out).0).row(0);
            ways.clear();
            ways.extend(of.iter().map(|p| (j.hip.x + x.dot(*p)) * way));
            part_of(&mut ways, 0.95)
        };
        let mut fits = |l: &Self| {
            near.iter().enumerate().all(|(i, part)| {
                let t = FROM + (1.0 - FROM) * (i as f32 + 0.5) / PARTS as f32;
                let may = PRESSED[0] + (PRESSED[1] - PRESSED[0]) * crate::anim::smooth((t - FROM) / (TOUCHES - FROM));
                reach(part, l, -1.0).is_none_or(|past| past <= may * unit)
            })
        };
        let mut l = set(NEAREST);
        if !fits(&l) {
            // (As far as it may be opened; and then the least of it that is enough.)
            let (mut less, mut enough) = (NEAREST, NEAREST);
            for _ in 0..10 {
                let more = (enough + FARTHEST - set(enough).open).clamp(NEAREST, 40.0);
                let done = (more - enough).abs() < 0.05;
                enough = more;
                if done {
                    break;
                }
            }
            if fits(&set(enough)) {
                for _ in 0..7 {
                    let half = (less + enough) * 0.5;
                    if fits(&set(half)) { enough = half } else { less = half }
                }
            }
            l = set(enough);
        }
        l.beside = by_hand.iter().filter_map(|part| reach(part, &l, 1.0)).fold(0.0, f32::max);
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leg as round as this, a little aside and ahead as it stands.
    fn leg(thick: f32, aside: f32) -> Lap {
        let j = Joints { hip: Vec3::new(0.09, 1.0, 0.0), knee: Vec3::new(0.09 + aside, 0.55, 0.02), ankle: Vec3::new(0.09 + aside * 2.0, 0.08, -0.02) };
        let skin = (0..40).flat_map(|i| (0..32).map(move |k| (i as f32 / 40.0, k as f32 / 32.0 * std::f32::consts::TAU)));
        Lap::of(&j, skin.map(|(t, a)| j.hip.lerp(j.knee, t) + Vec3::new(a.cos(), 0.0, a.sin()) * thick * (1.0 - 0.35 * t)), 1.0)
    }

    #[test]
    fn thighs_open_only_as_far_as_they_are_thick() {
        let thin = leg(0.07, 0.0);
        assert!(thin.side == NEAREST && thin.out == 0.0 && thin.open.abs() < 3.0, "{thin:?}");
        let all: Vec<Lap> = [0.11, 0.14, 0.17].iter().map(|t| leg(*t, 0.0)).collect();
        assert!(all.windows(2).all(|w| w[0].open < w[1].open + 0.01 && w[0].beside < w[1].beside), "{all:?}");
        assert!(all.iter().all(|l| l.open <= FARTHEST + 0.2), "{all:?}");
        // One that stands with its legs apart needs no more than one that does not: it is where the thighs point that counts.
        for thick in [0.13, 0.16, 0.18] {
            let (a, b) = (leg(thick, 0.0), leg(thick, 0.05));
            assert!((a.open - b.open).abs() < 0.6 || b.side == NEAREST, "{a:?} {b:?}");
        }
    }

    #[test]
    fn what_hangs_from_open_knees_hangs_straight() {
        for thick in [0.07, 0.11, 0.13, 0.15, 0.2] {
            for aside in [0.0, 0.02, 0.05] {
                let l = leg(thick, aside);
                let shin = (Vec3::new(aside, -0.47, -0.04)).normalize();
                let lean = (turned(l.side, l.out).1 * shin).x.asin().to_degrees();
                assert!(lean < 3.2, "{thick} {aside}: {l:?} leans {lean}");
            }
        }
    }
}
