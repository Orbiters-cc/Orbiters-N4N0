//! The person's own calibration: which tracker is taken for what as they calibrate, and that it holds, through whatever happens after.
mod people;
use orbiters_character::frame::Frame;
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::rig::Part;
use orbiters_character::wear::{How, Input, Kept, Known, Pose, Role, Seen, Wearer, Why};
use people::*;

const DT: f32 = 1.0 / 72.0;
const TALL: f32 = 1.75;

/// With a tracker on the belly and one on each foot, each mounted another way round.
fn dressed(system: u64, space: (f32, Vec3)) -> Person {
    let mut p = Person::new(Build::HUMAN, TALL);
    for (k, on) in [Role::Waist, Role::FootL, Role::FootR].into_iter().enumerate() {
        let k = k as f32;
        p.wear(10 + k as u32, on, Quat::from_rotation_y(0.7 + k) * Quat::from_rotation_x(1.1 * k), system, space);
    }
    p
}

fn how() -> How {
    How { height: Some(TALL), ..How::default() }
}

/// Somebody who stands, never quite still, and turns a little from side to side.
fn stands(p: &Person, t: f32) -> Frame {
    let mut f = p.frame();
    f.pose = orbiters_character::anim::stand::relaxed();
    f.pose.hips += Vec3::new(0.010 * (1.7 * t).sin(), 0.0, 0.010 * (1.1 * t).cos());
    f
}

fn stand(p: &mut Person, w: &mut Wearer, t: &mut f32, seconds: f32) {
    let until = *t + seconds;
    while *t < until {
        let f = stands(p, *t);
        p.step(w, &f, DT);
        *t += DT;
    }
}

fn calibrate(p: &mut Person, w: &mut Wearer, t: &mut f32) {
    w.start_calibrating();
    stand(p, w, t, 0.5);
    w.finish_calibrating();
    stand(p, w, t, 1.0);
}

fn role(w: &Wearer, id: u32) -> Option<Role> {
    w.calibration().trackers.iter().find(|t| t.id == id)?.role
}

/// How far each foot is from the person's, metres and radians; the worse one.
fn feet_off(p: &Person, w: &Wearer) -> (f32, f32) {
    [Part::FootL, Part::FootR].map(|q| (p.part(q), p.rig.part(w.skeleton(), q))).iter().fold((0.0, 0.0), |m, (a, b)| (m.0.max(a.0.distance(b.0)), m.1.max(a.1.angle_between(b.1))))
}

/// SteamVR's roles are of another day, or the same for two: each foot has the tracker that is on it all the same.
#[test]
fn a_foot_has_the_tracker_that_is_on_it_whatever_its_role_says() {
    use Role::*;
    for said in [[None, None, None], [Some(Waist), Some(FootR), Some(FootR)], [None, Some(KneeR), None], [None, Some(Other), None], [None, Some(FootR), Some(FootL)], [Some(ElbowL), Some(Chest), Some(ElbowL)]] {
        let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
        p.worn.iter_mut().zip(said).for_each(|(w, s)| w.said = s);
        stand(&mut p, &mut w, &mut t, 1.0);
        calibrate(&mut p, &mut w, &mut t);
        assert_eq!([10, 11, 12].map(|id| role(&w, id)), [Some(Waist), Some(FootL), Some(FootR)], "{said:?}");
        assert_eq!(w.calibration().known, Known::Done);
        let off = feet_off(&p, &w);
        assert!(off.0 < 0.05 && off.1 < 0.35, "{said:?}: {off:?}");
    }
}

/// The left foot's is out of sight just as they pull the triggers: it is taken all the same. One that is off is not, and that is said; it has its foot
/// once it is there.
#[test]
fn one_that_blinks_is_taken_and_one_that_sleeps_later() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    stand(&mut p, &mut w, &mut t, 1.0);
    w.start_calibrating();
    stand(&mut p, &mut w, &mut t, 0.5);
    p.worn[1].lost = true;
    stand(&mut p, &mut w, &mut t, 0.4);
    w.finish_calibrating();
    stand(&mut p, &mut w, &mut t, 0.3);
    p.worn[1].lost = false;
    stand(&mut p, &mut w, &mut t, 1.0);
    assert_eq!(role(&w, 11), Some(Role::FootL));
    assert_eq!(w.kept().unwrap().trackers.len(), 3);

    p.worn[1].lost = true;
    stand(&mut p, &mut w, &mut t, 3.0);
    w.start_calibrating();
    stand(&mut p, &mut w, &mut t, 0.5);
    let it = w.calibration().trackers.iter().find(|t| t.id == 11).copied().unwrap();
    assert_eq!((it.role, it.why, it.seen), (None, Some(Why::Lost), false));
    w.finish_calibrating();
    stand(&mut p, &mut w, &mut t, 1.0);
    assert_eq!((w.kept().unwrap().trackers.len(), role(&w, 11)), (2, None));
    p.worn[1].lost = false;
    stand(&mut p, &mut w, &mut t, 4.0);
    assert_eq!((w.calibration().known, role(&w, 11)), (Known::Done, Some(Role::FootL)));
    assert_eq!(w.kept().unwrap().trackers.len(), 3, "it belongs to the calibration from then on");
}

/// One on the floor of the other side of the room, and one held before the belly: neither is taken, and each says why.
#[test]
fn what_is_not_taken_says_why() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    w.start_calibrating();
    while t < 1.0 {
        let f = stands(&p, t);
        p.pose(&f);
        let mut seen = p.seen();
        let more = |id, at: Vec3| Seen { id, key: 0, what: orbiters_character::wear::What::Tracker, system: 1, pose: Some(Pose::new(at + Vec3::X * 0.004 * (t * 9.0).sin(), Quat::IDENTITY).flipped()), said: None };
        seen.push(more(40, Vec3::new(2.0, 0.1, 1.0)));
        seen.push(more(41, Vec3::new(0.0, 0.98, 0.17)));
        w.step(&Input { seen: &seen, hands: p.hands, dt: DT });
        t += DT;
    }
    let why = |id: u32| w.calibration().trackers.iter().find(|t| t.id == id).map(|t| (t.role, t.why)).unwrap();
    assert_eq!(why(40), (None, Some(Why::Far)));
    // (Either of the two before the belly may be the one that is on it.)
    let pair = [why(10), why(41)];
    assert!(pair.contains(&(None, Some(Why::Taken))) && pair.iter().any(|p| p.0 == Some(Role::Waist)), "{pair:?}");
    assert_eq!([why(11).0, why(12).0], [Some(Role::FootL), Some(Role::FootR)]);
}

/// VRChat's run ends, another avatar is worn, SteamVR starts anew and gives every tracker another number: it goes on where it was, at once, by whichever
/// avatar.
#[test]
fn it_is_taken_up_again_by_the_next_avatar() {
    for (system, space) in [(1, (0.0, Vec3::ZERO)), (2, (1.4, Vec3::new(0.6, 0.0, -0.8)))] {
        let (mut p, mut w, mut t) = (dressed(system, space), wearer(Build::HUMAN, how()), 0.0);
        if system == 2 {
            // Lined up by how they walk about.
            while t < 12.0 {
                let mut f = stands(&p, t);
                let way = t * 0.8;
                f.root = orbiters_character::frame::Root::at(Vec3::new(way.sin(), 0.0, way.cos() - 1.0) * 0.8 / (p.rig.unit * p.size), way.to_degrees() + 90.0);
                f.feet = p.ctx.stand(&f.root);
                p.step(&mut w, &f, DT);
                t += DT;
            }
        }
        stand(&mut p, &mut w, &mut t, 1.0);
        calibrate(&mut p, &mut w, &mut t);
        let kept = w.kept().expect("calibrated");
        let text = serde_json::to_string(&kept).unwrap();
        let kept: Kept = serde_json::from_str(&text).unwrap();
        let before = feet_off(&p, &w);

        p.worn.iter_mut().for_each(|w| w.id = 40 - w.id);
        for (same, build) in [(true, Build::HUMAN), (false, Build::DIGITIGRADE)] {
            let mut next = wearer(build, how());
            next.recall(vec![Kept::default(), kept.clone()]);
            let mut now = 0.0;
            stand(&mut p, &mut next, &mut now, 1.5);
            let name = format!("system {system}, the same avatar: {same}");
            assert_eq!(next.calibration().known, Known::Done, "{name}");
            assert_eq!([30, 29, 28].map(|id| role(&next, id)), [Some(Role::Waist), Some(Role::FootL), Some(Role::FootR)], "{name}");
            if same {
                let off = feet_off(&p, &next);
                assert!(off.0 < before.0 + 0.03 && off.1 < before.1 + 0.1, "{name}: {off:?}, was {before:?}");
            }
            assert_eq!(next.kept().unwrap().trackers.len(), 3);
        }
        // Of trackers nobody has seen, nothing is taken up.
        let mut other = wearer(Build::HUMAN, how());
        other.recall(vec![Kept { trackers: vec![], ..kept.clone() }]);
        stand(&mut p, &mut other, &mut t, 0.5);
        assert_ne!(other.calibration().known, Known::Done);
    }
}

/// Another avatar from one picture to the next, and one that was on somebody else before: every tracker is on its part in the first picture, and
/// nothing is calibrated again.
#[test]
fn another_avatar_goes_on_where_the_last_one_was() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    stand(&mut p, &mut w, &mut t, 1.0);
    calibrate(&mut p, &mut w, &mut t);
    let (all, before) = (w.calibration().clone(), feet_off(&p, &w));
    let mut other = wearer(Build::DIGITIGRADE, How::default());
    let mut somebody = dressed(1, (2.0, Vec3::new(3.0, 0.0, 3.0)));
    stand(&mut somebody, &mut other, &mut 0.0, 1.0);
    other.goes_on(&w);
    stand(&mut p, &mut other, &mut t, 0.9 * DT);
    assert_eq!([10, 11, 12].map(|id| role(&other, id)), [Some(Role::Waist), Some(Role::FootL), Some(Role::FootR)]);
    let is = other.calibration();
    assert_eq!((is.known, is.finished, is.ended), (Known::Done, all.finished, all.ended));
    stand(&mut p, &mut other, &mut t, 0.5);
    // Back to the first: as if it had never been off.
    w.goes_on(&other);
    stand(&mut p, &mut w, &mut t, 0.9 * DT);
    let off = feet_off(&p, &w);
    assert!(off.0 < before.0 + 0.03 && off.1 < before.1 + 0.1, "{off:?}, was {before:?}");
}

/// One goes to sleep for minutes: its foot rests, the others go on, and it has its foot again as it was, mounted as it was. Another tracker lies about
/// all the while.
#[test]
fn a_tracker_that_sleeps_comes_back_with_its_calibration() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    stand(&mut p, &mut w, &mut t, 1.0);
    calibrate(&mut p, &mut w, &mut t);
    let was = feet_off(&p, &w);
    p.worn[1].lost = true;
    stand(&mut p, &mut w, &mut t, 100.0);
    assert_eq!(w.calibration().known, Known::Done);
    assert_eq!(role(&w, 12), Some(Role::FootR));
    p.worn[1].lost = false;
    stand(&mut p, &mut w, &mut t, 1.5);
    let off = feet_off(&p, &w);
    assert!(role(&w, 11) == Some(Role::FootL) && off.0 < was.0 + 0.02 && off.1 < was.1 + 0.05, "{off:?}, was {was:?}");
    assert_eq!(w.calibration().ended, 0);
}

/// They stand on one leg, crouch and sit: no tracker has moved to another place. They swap what is on the belly and on a foot: that is another
/// calibration.
#[test]
fn it_ends_only_where_the_trackers_sit_elsewhere() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    stand(&mut p, &mut w, &mut t, 1.0);
    calibrate(&mut p, &mut w, &mut t);
    for (name, pose) in poses() {
        for i in 0..(8.0 / DT) as usize {
            let f = pose(&p, (i as f32 * DT).min(1.0));
            p.step(&mut w, &f, DT);
        }
        assert_eq!((w.calibration().known, w.calibration().ended), (Known::Done, 0), "{name}");
        assert_eq!([10, 11, 12].map(|id| role(&w, id)), [Some(Role::Waist), Some(Role::FootL), Some(Role::FootR)], "{name}");
    }
    (p.worn[0].key, p.worn[1].key) = (p.worn[1].key, p.worn[0].key);
    (p.worn[0].id, p.worn[1].id) = (p.worn[1].id, p.worn[0].id);
    stand(&mut p, &mut w, &mut t, 9.0);
    assert_eq!(w.calibration().ended, 1);
    assert_ne!(w.calibration().known, Known::Done);
    assert!(w.kept().is_none());
}

/// The play space is moved under them, headset and trackers alike: the calibration goes with it.
#[test]
fn it_goes_with_the_play_space() {
    let (mut p, mut w, mut t) = (dressed(1, (0.0, Vec3::ZERO)), wearer(Build::HUMAN, how()), 0.0);
    stand(&mut p, &mut w, &mut t, 1.0);
    calibrate(&mut p, &mut w, &mut t);
    let was = feet_off(&p, &w);
    let moved = Pose::new(Vec3::new(1.3, 0.0, -0.7), Quat::from_rotation_y(0.9));
    for _ in 0..200 {
        let f = stands(&p, t);
        p.pose(&f);
        let seen: Vec<Seen> = p.seen().into_iter().map(|s| Seen { pose: s.pose.map(|q| moved.of(q.flipped()).flipped()), ..s }).collect();
        w.step(&Input { seen: &seen, hands: p.hands, dt: DT });
        t += DT;
    }
    assert_eq!(w.calibration().known, Known::Done);
    for q in [Part::FootL, Part::FootR] {
        let (a, b) = (p.part(q), p.rig.part(w.skeleton(), q));
        let a = moved.of(Pose::new(a.0, a.1));
        assert!(a.at.distance(b.0) < was.0 + 0.02, "{q:?}: {}", a.at.distance(b.0));
    }
}

/// They walk round two circles and a bit, facing about the way they go, and end where they began.
fn walks_about(p: &mut Person, w: &mut Wearer, t: &mut f32, seconds: f32) {
    let (begins, until) = (*t, *t + seconds);
    while *t < until {
        let mut f = stands(p, *t);
        let far = ((*t - begins) / seconds).clamp(0.0, 1.0);
        let way = std::f32::consts::TAU * 2.0 * far;
        let ahead = 90.0 * (far * 12.0).min((1.0 - far) * 12.0).min(1.0);
        f.root = orbiters_character::frame::Root::at(Vec3::new(way.sin(), 0.0, way.cos() - 1.0) * 0.8 / (p.rig.unit * p.size), way.to_degrees() + ahead);
        f.feet = p.ctx.stand(&f.root);
        p.step(w, &f, DT);
        *t += DT;
    }
}

/// Trackers of base stations on somebody whose headset knows the room by itself: the two know nothing of each other, whichever way round and however
/// far apart. They calibrate at once, standing; then walk about; the headset's play space is set anew; the next day they only stand there. Left stays
/// left all along, whatever SteamVR calls the trackers.
#[test]
fn trackers_of_base_stations_beside_a_headset_that_tracks_itself() {
    use Role::*;
    let parts = [Some(Waist), Some(FootL), Some(FootR)];
    for (k, turned) in [0.0, 0.8, 1.6, 2.4, std::f32::consts::PI, -2.4, -1.6, -0.8].into_iter().enumerate() {
        let space = (turned, Vec3::new(1.5 - 0.5 * k as f32, 0.15, 0.7 * k as f32 - 2.0));
        let (mut p, mut w, mut t) = (dressed(2, space), wearer(Build::HUMAN, how()), 0.0);
        p.worn.iter_mut().zip([Some(Waist), Some(Other), Some(FootR)]).for_each(|(w, s)| w.said = s);
        let roles = |w: &Wearer| [10, 11, 12].map(|id| role(w, id));
        stand(&mut p, &mut w, &mut t, 1.0);
        calibrate(&mut p, &mut w, &mut t);
        let (at_once, stood) = (roles(&w), feet_off(&p, &w));
        assert_eq!(w.calibration().known, Known::Done, "turned {turned}");
        // They are told to walk, until that has put it right; not where the two are one already.
        assert!(w.calibration().wants_steps || (at_once == parts && stood.0 < 0.05), "turned {turned}: {at_once:?}, {stood:?} and nobody is told to walk");
        walks_about(&mut p, &mut w, &mut t, 14.0);
        stand(&mut p, &mut w, &mut t, 1.0);
        let walked = feet_off(&p, &w);
        println!("turned {turned}: at once {at_once:?}, feet off by {:.1} cm and {:.0} degrees; having walked {:?}, {:.1} cm and {:.0} degrees, let go of {}", stood.0 * 100.0, stood.1.to_degrees(), roles(&w), walked.0 * 100.0, walked.1.to_degrees(), w.calibration().ended);
        assert_eq!((roles(&w), w.calibration().known, w.calibration().ended), (parts, Known::Done, 0), "turned {turned}, having walked");
        assert!(walked.0 < 0.03, "turned {turned}, having walked: {walked:?}");
        assert!(!w.calibration().wants_steps, "turned {turned}, having walked: still told to");

        // The next day, both systems where they were: nobody has to walk or calibrate.
        let mut next = wearer(Build::DIGITIGRADE, how());
        next.recall(vec![w.kept().expect("calibrated")]);
        let mut now = 0.0;
        stand(&mut p, &mut next, &mut now, 1.5);
        assert_eq!((roles(&next), next.calibration().known), (parts, Known::Done), "turned {turned}, the next day");
        assert!(!next.calibration().wants_steps, "turned {turned}, the next day: told to walk");

        // The headset's play space is set anew: they walk a little, and it is right again.
        p.worn.iter_mut().for_each(|w| w.space = (turned + 1.9, space.1 + Vec3::new(0.9, 0.0, -1.1)));
        walks_about(&mut p, &mut w, &mut t, 20.0);
        stand(&mut p, &mut w, &mut t, 1.0);
        let anew = feet_off(&p, &w);
        println!("  the play space set anew: {:?}, {:.1} cm, let go of {}", roles(&w), anew.0 * 100.0, w.calibration().ended);
        assert_eq!(roles(&w), parts, "turned {turned}, the play space set anew");
        assert!(anew.0 < 0.03, "turned {turned}, the play space set anew: {anew:?}");
    }
}
