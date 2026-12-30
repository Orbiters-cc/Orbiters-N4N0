//! How an avatar's feet stand when nothing is asked of them. In its project it stands as its maker left it: legs apart, and the feet
//! tipped with them, turned out, toes bent. Here they are put down as feet are: flat, pointing ahead, toes on the ground. How they lie
//! is read from their skin, for the bones say nothing about it.
use crate::anim::smooth;
use crate::format::Character;
use crate::measure::{Bones, Corner, FOOT, TOES, corners};
use crate::skeleton::Skeleton;
use glam::{Quat, Vec2, Vec3, Vec3Swizzles};

/// Its inner or outer edge down (about ahead), its toes down or up (about its side), degrees.
fn level(bank: f32, pitch: f32) -> Quat {
    Quat::from_rotation_x(pitch.to_radians()) * Quat::from_rotation_z(bank.to_radians())
}
/// The mean height of the lowest ones: one that sticks out says little.
fn lowest(y: &mut [f32]) -> f32 {
    let n = (y.len() / 200).max(1).min(y.len());
    y.select_nth_unstable_by(n - 1, f32::total_cmp);
    y[..n].iter().sum::<f32>() / n as f32
}
/// How much ground there is under what stands on it: the outline of everything that touches it, within three small heights.
/// `size`: a hip height.
fn stands_on(v: &[Vec3], q: Quat, size: f32, y: &mut Vec<f32>) -> f32 {
    let up = q.inverse() * Vec3::Y;
    y.clear();
    y.extend(v.iter().map(|p| up.dot(*p)));
    let low = lowest(&mut y.clone());
    let mut under: Vec<(f32, Vec2)> = v.iter().zip(y.iter()).filter(|(_, y)| **y < low + 0.016 * size).map(|(p, y)| (*y, (q * *p).xz())).collect();
    under.sort_unstable_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.y.total_cmp(&b.1.y)));
    [0.003, 0.008, 0.016].iter().map(|near| outline(under.iter().filter(|(y, _)| *y < low + near * size).map(|p| p.1))).sum::<f32>() / 3.0
}
/// What the outline round these holds; they come from left to right.
fn outline(p: impl DoubleEndedIterator<Item = Vec2> + Clone) -> f32 {
    let half = |p: &mut dyn Iterator<Item = Vec2>| {
        let mut h: Vec<Vec2> = vec![];
        for at in p {
            while h.len() > 1 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(at - h[h.len() - 2]) <= 0.0 {
                h.pop();
            }
            h.push(at);
        }
        h.windows(2).map(|e| e[0].perp_dot(e[1])).sum::<f32>()
    };
    (half(&mut p.clone()) + half(&mut p.rev())) * 0.5
}
/// Further than this no foot is tipped, degrees.
const FAR: f32 = 45.0;
/// The turn that gives it the most ground to stand on. The nearest one counts most, for a shoe can lie on its side as well; so does
/// `leg`, the bank that undoes how far its leg stands out. `tips`: how far its toes may go up and down.
fn settles(v: &[Vec3], size: f32, leg: f32, tips: f32) -> (f32, f32) {
    let mut y = vec![];
    let mut good = |b: f32, p: f32| {
        let off = b.abs().min((b - leg).abs());
        if b.abs() > FAR || p.abs() > tips { -1.0 } else { stands_on(v, level(b, p), size, &mut y) * (1.0 - 0.35 * (off * off + p * p) / (FAR * FAR)) }
    };
    // From several places to the best one near by: the ground under a flat sole goes all at once.
    let mut best = (good(0.0, 0.0), 0.0f32, 0.0f32);
    for from in [0.0, leg, -10.0, 10.0, -20.0, 20.0, -30.0, 30.0, -40.0, 40.0] {
        for lifts in if tips > 20.0 { &[0.0f32, -20.0, 20.0, -36.0, 36.0][..] } else { &[0.0] } {
            let mut at = (good(from, *lifts), from, *lifts);
            for step in [6.0, 3.0, 1.5, 0.7] {
                for _ in 0..3 {
                    let was = at;
                    for (b, p) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        let (b, p) = (was.1 + b * step, was.2 + p * step);
                        let is = good(b, p);
                        if is > at.0 {
                            at = (is, b, p);
                        }
                    }
                    if at == was {
                        break;
                    }
                }
            }
            if at.0 > best.0 {
                best = at;
            }
        }
    }
    (best.1, best.2)
}
/// Which way it points, seen from above, degrees toward +x: along its skin where that is long, else to its toes.
fn points(v: &[Vec3], toes: Option<Vec3>) -> f32 {
    let mid = v.iter().sum::<Vec3>() / v.len() as f32;
    let (mut xx, mut zz, mut xz) = (0.0f32, 0.0f32, 0.0f32);
    for p in v {
        let d = *p - mid;
        (xx, zz, xz) = (xx + d.x * d.x, zz + d.z * d.z, xz + d.x * d.z);
    }
    // The long axis of that cloud, and how much longer it is than the short one.
    let (half, off) = ((zz + xx) * 0.5, ((zz - xx) * 0.5).hypot(xz));
    let longer = ((half + off) / (half - off).max(1e-12)).sqrt();
    let along = (0.5 * (2.0 * xz).atan2(zz - xx)).to_degrees();
    let sure = smooth((longer - 1.25) / 0.35);
    let to_toes = toes.filter(|t| t.x.hypot(t.z) > 0.25 * (v.iter().map(|p| p.z).fold(f32::MIN, f32::max) - v.iter().map(|p| p.z).fold(f32::MAX, f32::min)));
    let to_toes = to_toes.map_or(0.0, |t| t.x.atan2(t.z).to_degrees());
    let yaw = along * sure + to_toes * (1.0 - sure);
    if yaw.abs() < 60.0 { yaw } else { 0.0 }
}
/// A foot whose bone stands out just as far as its leg does was tipped with it: the bank that undoes it.
fn with_its_leg(way: Vec3, toes: Option<Vec3>) -> Quat {
    let out = |d: Vec3| -d.x.atan2(-d.y).to_degrees();
    let leg = out(way);
    let as_far = toes.filter(|t| -t.y > 0.35 * t.length()).map_or(0.0, |t| 1.0 - smooth(((out(t) - leg).abs() - 5.0) / 6.0));
    level(leg.clamp(-FAR, FAR) * smooth((leg.abs() - 4.0) / 4.0) * as_far, 0.0)
}
/// The turn that puts a foot down, and how far it takes it round (degrees, + was toward +x). `v` are its corners from its ankle,
/// `way` the one from hip to ankle, `size` a hip height. What is as feet are is left alone, and so is what turning would not
/// bring down onto the ground.
fn lies(v: &[Vec3], toes: Option<Vec3>, way: Vec3, size: f32) -> Option<(Quat, f32)> {
    if v.len() < 12 {
        return None;
    }
    // (Some hundreds of its corners say it.)
    let few: Vec<Vec3> = v.iter().copied().step_by(v.len().div_ceil(800)).collect();
    // Its edges and its toes are where it points; and that is seen right once it lies flat.
    let mut seen = points(&few, toes);
    let mut best = (0.0, Quat::IDENTITY, seen);
    let mut sure = 0.0f32;
    for _ in 0..3 {
        let ahead = Quat::from_rotation_y(-seen.to_radians());
        let along: Vec<Vec3> = few.iter().map(|p| ahead * *p).collect();
        let leg = ahead * way;
        let leg = -leg.x.atan2(-leg.y).to_degrees().clamp(-40.0, 40.0);
        let mut y = vec![];
        let mut on = |b: f32, p: f32| stands_on(&along, level(b, p), size, &mut y).max(1e-9);
        let now = on(0.0, 0.0);
        let (mut bank, mut pitch) = settles(&along, size, leg, FAR);
        // A foot made for a high heel stands on its toes, and that is as it should be. One that hangs is put down.
        let tips = smooth((pitch.abs() - 10.0) / 8.0) * smooth((on(bank, pitch) / now - 2.0) / 1.0);
        if tips > 0.0 {
            pitch *= tips;
        } else {
            (bank, pitch) = settles(&along, size, leg, 10.0);
        }
        // A round one without a sole stands on anything alike: only its bones say something then.
        let mut plan: Vec<Vec2> = along.iter().map(|p| (level(bank, pitch) * *p).xz()).collect();
        plan.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        if on(bank, pitch) < 0.28 * outline(plan.iter().copied()) {
            best = (1.0, with_its_leg(way, toes), 0.0);
            break;
        }
        // Tipped just as far as its leg stands out it was tipped with it: then less has to speak for it. For a small turn more has.
        let with_leg = smooth((leg.abs() - 4.0) / 4.0) * (1.0 - smooth(((bank - leg).abs() - 3.0) / 5.0));
        let (from, over) = (1.22 + 0.35 * (1.0 - smooth((bank.abs().max(pitch.abs()) - 8.0) / 12.0)), 0.12);
        let better = smooth((on(bank, pitch) / now - (from + (1.05 - from) * with_leg)) / (over + (0.08 - over) * with_leg));
        // (What was wrong at the first look is wrong at the next.)
        sure = sure.max(better);
        let better = sure;
        // (Toes that point a little up or down with nothing else wrong are left so.)
        let much = better * smooth((bank.abs() - 3.0) / 4.0);
        let q = level(bank * much, pitch * much.max(tips * better));
        let flat: Vec<Vec3> = along.iter().map(|p| q * *p).collect();
        let more = points(&flat, toes.map(|t| q * (ahead * t)));
        let is = on(bank, pitch);
        if is > 0.96 * best.0 {
            best = (is, q * ahead, seen);
        }
        if more.abs() < 0.5 || q == Quat::IDENTITY {
            break;
        }
        seen += more;
    }
    let (_, q, seen) = best;
    let flat: Vec<Vec3> = few.iter().map(|p| q * *p).collect();
    let yaw = seen + points(&flat, toes.map(|t| q * t));
    // Back round to where it was, but for what is too much.
    let off = yaw * smooth((yaw.abs() - 6.0) / 8.0);
    if off == 0.0 && q == Quat::from_rotation_y(-seen.to_radians()) {
        return None;
    }
    Some((Quat::from_rotation_y((seen - off).to_radians()) * q, off))
}

/// Puts the feet of an avatar down flat and ahead in the skeleton it is at rest in. For [`crate::rig::Rig::new`], before its legs are closed.
pub(crate) fn put_down(c: &Character, s: &mut Skeleton, b: &Bones) {
    let ankles = [0, 1].map(|k| s.world_pos(b.legs[k].foot));
    let size = s.world_pos(b.hips).y - ankles[0].y.min(ankles[1].y);
    if !(size.is_finite() && size > 1e-4) {
        return;
    }
    let of = |all: &[Corner], k: usize, held: u8, from: Vec3| -> Vec<Vec3> {
        all.iter().filter(|p| p.held & held != 0 && p.at.distance_squared(ankles[k]) <= p.at.distance_squared(ankles[1 - k])).map(|p| p.at - from).collect()
    };
    let all = corners(c, s, b);
    let mut any = false;
    for (k, l) in b.legs.iter().enumerate() {
        let toes = l.toes.map(|t| s.world_pos(t) - ankles[k]);
        let leg = ankles[k] - s.world_pos(l.thigh);
        let Some((q, yaw)) = lies(&of(&all, k, FOOT, ankles[k]), toes, leg, size) else { continue };
        any = true;
        let turned = q * s.world_rot[l.foot];
        // As far as its knee looks that way too it is the whole leg that is turned.
        let (hip, knee) = (s.world_pos(l.thigh), s.world_pos(l.shin));
        let down = (ankles[k] - hip).normalize_or(-Vec3::Y);
        let bow = (knee - hip) - down * (knee - hip).dot(down);
        if bow.length() > 0.02 * size && bow.z > 0.0 {
            let looks = bow.x.atan2(bow.z).to_degrees();
            let turn = if looks * yaw > 0.0 { looks.abs().min(yaw.abs()).copysign(looks) } else { 0.0 };
            // (About the line from hip to ankle, which points down.)
            let q = Quat::from_axis_angle(down, turn.to_radians()) * s.world_rot[l.thigh];
            s.set_world_rot(l.thigh, q);
        }
        s.set_world_rot(l.foot, turned);
        for i in [l.thigh, l.foot] {
            s.rest_rot[i] = s.local_rot[i];
        }
    }
    // Toes that are bent up or wrung against the sole.
    let all = if any { corners(c, s, b) } else { all };
    for (k, l) in b.legs.iter().enumerate() {
        let Some(t) = l.toes else { continue };
        let joint = s.world_pos(t);
        let q = toes_flat(&of(&all, k, TOES, joint));
        if q != Quat::IDENTITY {
            s.set_world_rot(t, q * s.world_rot[t]);
            s.rest_rot[t] = s.local_rot[t];
        }
    }
}

/// The turn that lays toes flat: `v` are their corners from their joint.
fn toes_flat(v: &[Vec3]) -> Quat {
    if v.len() < 12 {
        return Quat::IDENTITY;
    }
    let mid = v.iter().sum::<Vec3>() / v.len() as f32;
    // How much the underside rises along an axis: the lowest of one half against the lowest of the other.
    let rises = |of: fn(Vec3) -> f32| {
        let half = |ahead: bool| {
            let part: Vec<Vec3> = v.iter().copied().filter(|p| (of(*p) > of(mid)) == ahead).collect();
            let mut y: Vec<f32> = part.iter().map(|p| p.y).collect();
            if y.len() < 6 { None } else { Some((lowest(&mut y), part.iter().map(|p| of(*p)).sum::<f32>() / part.len() as f32)) }
        };
        half(true).zip(half(false)).map_or(0.0, |(a, b)| (a.0 - b.0).atan2((a.1 - b.1).max(1e-6)).to_degrees())
    };
    let (up, aside) = (rises(|p| p.z), rises(|p| p.x));
    let take = |a: f32, from: f32| if a.abs() < 60.0 { a * smooth((a.abs() - from) / 8.0) } else { 0.0 };
    let (up, aside) = (take(up, 14.0), take(aside, 10.0));
    if up == 0.0 && aside == 0.0 { Quat::IDENTITY } else { level(-aside, up) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{Build, character};
    use crate::measure::upright;
    use crate::rig::Rig;

    /// The same person with a bone turned about the axes it stands in.
    fn with(c: &Character, turns: &[(usize, Quat)]) -> Character {
        let mut c = c.clone();
        for (b, q) in turns {
            let mut s = upright(&c);
            s.set_world_rot(*b, *q * s.world_rot[*b]);
            c.skeleton.rest_rot[*b] = s.local_rot[*b];
        }
        c
    }
    fn legs(c: &Character) -> [crate::measure::LegBones; 2] {
        Bones::find(c, &upright(c)).expect("a body").legs
    }
    /// How each foot is turned against another skeleton of the same body, degrees.
    fn apart(a: &Skeleton, b: &Skeleton, bones: [usize; 2]) -> [f32; 2] {
        bones.map(|i| a.world_rot[i].angle_between(b.world_rot[i]).to_degrees())
    }

    #[test]
    fn feet_that_stand_are_left_alone() {
        for build in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE] {
            let c = character(build);
            let mut s = upright(&c);
            let was = s.clone();
            let bones = Bones::find(&c, &s).expect("a body");
            put_down(&c, &mut s, &bones);
            assert!(s.rest_rot == was.rest_rot, "{} high", build.tall);
        }
    }

    #[test]
    fn made_with_its_legs_apart_it_stands_on_its_soles() {
        for build in [Build::HUMAN, Build::DIGITIGRADE] {
            let c = character(build);
            let l = legs(&c);
            let feet = [l[0].foot, l[1].foot];
            let (rig, straight) = Rig::new(&c).expect("a body");
            for by in [14.0f32, 27.0] {
                // (The left one is at -x.)
                let c = with(&c, &[(l[0].thigh, Quat::from_rotation_z(-by.to_radians())), (l[1].thigh, Quat::from_rotation_z(by.to_radians()))]);
                let (r, s) = Rig::new(&c).expect("a body");
                assert!(apart(&s, &straight, feet).iter().all(|a| *a < 2.5), "{by}: {:?}", apart(&s, &straight, feet));
                assert!((r.body.toe - rig.body.toe).abs() < 0.02 && (r.body.ankle - rig.body.ankle).abs() < 0.02, "{by}");
            }
        }
    }

    #[test]
    fn feet_turned_out_point_ahead_and_each_by_itself() {
        let c = character(Build::HUMAN);
        let l = legs(&c);
        let feet = [l[0].foot, l[1].foot];
        let (_, straight) = Rig::new(&c).expect("a body");
        let out = Quat::from_rotation_y(28f32.to_radians());
        // Both; and only the right one, which is tipped as well.
        let (_, s) = Rig::new(&with(&c, &[(feet[0], out.inverse()), (feet[1], out)])).expect("a body");
        assert!(apart(&s, &straight, feet).iter().all(|a| *a < 5.0), "{:?}", apart(&s, &straight, feet));
        let (_, s) = Rig::new(&with(&c, &[(feet[1], out * Quat::from_rotation_z(0.47))])).expect("a body");
        let off = apart(&s, &straight, feet);
        assert!(off[0] < 0.1 && off[1] < 6.0, "{off:?}");
    }

    #[test]
    fn a_foot_that_hangs_is_put_down() {
        let c = character(Build::HUMAN);
        let l = legs(&c);
        let feet = [l[0].foot, l[1].foot];
        let (_, straight) = Rig::new(&c).expect("a body");
        let hangs = Quat::from_rotation_x(35f32.to_radians());
        let (_, s) = Rig::new(&with(&c, &[(feet[0], hangs), (feet[1], hangs)])).expect("a body");
        assert!(apart(&s, &straight, feet).iter().all(|a| *a < 5.0), "{:?}", apart(&s, &straight, feet));
    }
}
