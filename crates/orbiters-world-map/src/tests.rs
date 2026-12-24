use super::sim::{World, LATENCY_S, RATE};
use super::*;

/// The turn a 3D picture opens with: once around, where it stands.
pub fn look(start: Pose) -> Vec<Pose> {
    let n = (0.7 * RATE as f32).round() as usize;
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            [start[0], start[1], start[2], start[3] * (1.0 - (std::f32::consts::PI * t).sin()), start[4] + 360.0 * t, start[5]]
        })
        .collect()
}

/// Flies a picture of `seconds` in a world as the app does: the turn, then pieces planned a little before the last one ends, from the depth
/// that has come by then.
pub fn fly(world: &World, seconds: f32) -> (Vec<(Pose, bool)>, Explorer, f32) {
    fly_within(world, Limits::picture(seconds - 0.7))
}

fn fly_within(world: &World, limits: Limits) -> (Vec<(Pose, bool)>, Explorer, f32) {
    let mut poses = look(world.start);
    let mut e = Explorer::new(*poses.last().unwrap(), Some(world.player), limits, RATE);
    e.map.stood([world.player[0], world.player[1] - 1.6, world.player[2]], world.player[1] + 0.2);
    let mut taken = 0;
    let mut slowest = 0.0f32;
    let mut lead = 0.0;
    loop {
        let now = poses.len() as f32 / RATE as f32 - lead;
        lead = 0.1;
        let begun = std::time::Instant::now();
        for (t, i) in World::depth_moments(poses.len()).into_iter().skip(taken) {
            if t > now - LATENCY_S && taken > 0 {
                break;
            }
            let frame = world.depth_frame(&poses[i]);
            e.map.add(&frame);
            taken += 1;
        }
        let _ = begun;
        let begun = std::time::Instant::now();
        let Some(piece) = e.next() else { break };
        slowest = slowest.max(begun.elapsed().as_secs_f32());
        poses.extend(piece);
    }
    (poses.into_iter().map(|p| (p, true)).collect(), e, slowest)
}

/// The opening turn's poses, not the flight's.
const LOOK: usize = 63;

/// Flies and scores every world for both lengths, side by side.
fn scores(worlds: Vec<World>) -> Vec<(String, f32, sim::Score, Vec<(Pose, bool)>)> {
    let worlds = &worlds;
    std::thread::scope(|scope| {
        let all: Vec<_> = worlds
            .iter()
            .enumerate()
            .map(|(n, world)| {
                scope.spawn(move || {
                    let patches = world.patches();
                    [4.0, 8.0].map(|seconds| {
                        let (poses, _, _) = fly(world, seconds);
                        (format!("{} ({n})", world.name), seconds, world.score(&patches, &poses, LOOK), poses)
                    })
                })
            })
            .collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    })
}

/// Rooms made up from numbers, their panels all in the depth texture.
fn rooms_depth_sees(seeds: std::ops::Range<u64>) -> Vec<World> {
    seeds
        .map(|seed| {
            let mut w = World::made_up(seed);
            w.solids.iter_mut().for_each(|s| s.depth = true);
            w
        })
        .collect()
}

/// The camera never enters a wall, and never leaves where the player is: from the middle of a room, from its corner, from behind a sign, in
/// the open and in rooms made up.
#[test]
fn no_flight_goes_through_a_wall_or_leaves_the_players_side_of_one() {
    let mut worlds = vec![World::closed_room(), World::corner(), World::rooms(), World::behind_a_sign(true), World::open()];
    worlds.extend(rooms_depth_sees(1..9));
    for (name, seconds, s, _) in scores(worlds) {
        assert_eq!((s.in_walls, s.outside), (0, 0), "{name}, {seconds} s: {s}");
    }
}

/// The flight is one smooth line: no stop, no jerk, no whirl, and each picture shares most of what it shows with the one before.
#[test]
fn a_flight_is_smooth_and_its_pictures_overlap() {
    let limits = Limits::picture(8.0);
    for (name, seconds, s, _) in scores(vec![World::closed_room(), World::corner(), World::rooms(), World::behind_a_sign(true), World::open()]) {
        assert!(s.speed <= limits.speed * 1.02 && s.turn <= limits.turn * 1.05, "{name}, {seconds} s: {s}");
        // Where what it flies towards turns out not to be open it may stop short: at most 2 m/s at once.
        assert!(s.accel <= 2.0 * RATE as f32, "{name}, {seconds} s: {s}");
        assert!(s.overlap >= 0.6, "{name}, {seconds} s: nine pictures in ten share too little with the one before: {s}");
    }
}

/// Where the camera begins outside of the room the player is in, it goes in to them, once, and stays.
#[test]
fn a_camera_left_outside_goes_in_to_the_player_and_stays() {
    for (name, seconds, s, poses) in scores(vec![World::camera_outside()]) {
        let world = World::camera_outside();
        let inside = |p: &Pose| p[0] > -5.0;
        let first = poses.iter().position(|(p, _)| inside(p)).expect("it goes in");
        assert!(first < 135, "{name}, {seconds} s: in after {first} poses");
        assert!(poses[first..].iter().all(|(p, _)| inside(p) && !world.inside(place(p), 0.0)), "{name}, {seconds} s: and stays in");
        assert!(s.near > 0.8, "{name}, {seconds} s: {s}");
    }
}

/// Without depth nothing says where a wall is: the camera keeps to where the player stands, and still sees all around from several sides.
#[test]
fn without_depth_the_camera_keeps_to_the_player() {
    let world = World::without_depth();
    for (name, seconds, s, poses) in scores(vec![World::without_depth()]) {
        assert_eq!((s.in_walls, s.outside), (0, 0), "{name}, {seconds} s: {s}");
        for (p, _) in &poses[LOOK..] {
            let d = length(sub(place(p), world.player));
            assert!(d <= length(sub(place(&world.start), world.player)) + 0.05, "{name}, {seconds} s: {d} m from the player");
        }
    }
}

/// Something is right where the camera is opened (a sleeve, the edge of a panel): it goes to where the player stands and flies from there,
/// where it once hung on to the spot for the whole picture.
#[test]
fn a_camera_opened_inside_something_gets_out_of_it() {
    let mut world = World::closed_room();
    let s = world.start;
    world.player = [s[0], s[1], s[2] - 0.4];
    let mut poses = look(s);
    let mut e = Explorer::new(*poses.last().unwrap(), Some(world.player), Limits::picture(7.3), RATE);
    e.map.stood([world.player[0], world.player[1] - 1.6, world.player[2]], world.player[1] + 0.2);
    for i in 0..5 * 5 * 5 {
        let [x, y, z] = [i % 5, i / 5 % 5, i / 25].map(|k| k as f32 * 0.2);
        e.map.solid([s[0] + x - 0.4, s[1] + y - 0.4, s[2] + z - 0.1]);
    }
    for p in poses.iter().step_by(11) {
        e.map.add(&world.depth_frame(p));
    }
    while let Some(piece) = e.next() {
        for p in piece.iter().step_by(11) {
            e.map.add(&world.depth_frame(p));
        }
        poses.extend(piece);
    }
    let far = poses.iter().map(|p| length(sub(place(p), world.player))).fold(0.0, f32::max);
    assert!(far > 2.0, "never more than {far} m from the player in {} s, {:?}", e.flown(), e.log);
}

/// At the edge of a place some sides read as nothing, the ground too: the camera looks at all the rest from many places, and goes out over
/// the side without a ground no farther than a step.
#[test]
fn at_the_edge_of_a_place_the_camera_flies_by_the_sides_that_have_depth() {
    for (name, seconds, s, poses) in scores(vec![World::edge()]) {
        assert_eq!(s.in_walls, 0, "{name}, {seconds} s: {s}");
        let from = World::edge().player;
        let far = poses.iter().map(|(p, _)| length(sub(place(p), from))).fold(0.0, f32::max);
        let out = poses.iter().map(|(p, _)| -2.4 - p[2]).fold(f32::MIN, f32::max);
        assert!(far > 3.0, "{name}, {seconds} s: never more than {far} m from the player");
        assert!(out < 1.0, "{name}, {seconds} s: {out} m out over nothing");
    }
}

/// Depth that says nothing of most of a place leaves it unknown, not seen: the picture goes on for its whole time.
#[test]
fn a_picture_goes_on_where_depth_says_little() {
    let world = World::closed_room();
    let told = |p: &Pose| {
        let ([right, up, forward], eye) = (axes(p), place(p));
        let [p00, p11, ..] = sim::PROJECTION;
        let samples = world.samples(p, 192, 108).into_iter().filter(move |([u, v], _)| {
            let d: V = std::array::from_fn(|k| forward[k] + right[k] * (u * 2.0 - 1.0) / p00 + up[k] * (1.0 - v * 2.0) / p11);
            d[0].atan2(d[2]).abs() < 0.35
        });
        DepthFrame::new([right, up, forward], eye, sim::PROJECTION, samples)
    };
    let limits = Limits::picture(7.3);
    let mut poses = look(world.start);
    let mut e = Explorer::new(*poses.last().unwrap(), Some(world.player), limits, RATE);
    for p in poses.iter().step_by(6) {
        e.map.add(&told(p));
    }
    while let Some(piece) = e.next() {
        for p in piece.iter().step_by(11) {
            e.map.add(&told(p));
        }
        poses.extend(piece);
    }
    assert!(e.flown() > limits.seconds - 0.1, "over after {} s: {:?}", e.flown(), e.log);
}

/// A flight given more time than a room is worth ends by itself.
#[test]
fn a_flight_ends_once_little_new_is_left() {
    let world = World::closed_room();
    let mut e = Explorer::new(world.start, Some(world.player), Limits::scan(300.0), RATE);
    for p in look(world.start).iter().step_by(9) {
        e.map.add(&world.depth_frame(p));
    }
    while let Some(piece) = e.next() {
        for p in piece.iter().step_by(9) {
            e.map.add(&world.depth_frame(p));
        }
    }
    assert!(e.flown() < 150.0, "{} s", e.flown());
    assert_eq!(e.log.len(), 1, "{:?}", e.log);
}

/// A scan never hangs in one place: it goes on to what is still unseen, into the next room and behind the sign too.
#[test]
fn a_scan_goes_on_to_the_next_room_and_behind_the_sign() {
    std::thread::scope(|scope| {
        for (world, least) in [(World::closed_room(), 0.9), (World::rooms(), 0.6), (World::behind_a_sign(true), 0.9)] {
            scope.spawn(move || {
                let (poses, _, _) = fly_within(&world, Limits::scan(45.0));
                let s = world.score(&world.patches(), &poses, LOOK);
                assert!(s.held >= least, "{}: {s}", world.name);
                assert_eq!((s.in_walls, s.outside), (0, 0), "{}: {s}", world.name);
            });
        }
    });
}

/// A frame looking along +Z from the origin at eye height, every sample `z` away but those `other` says.
fn frame(z: f32, other: impl Fn(f32, f32) -> Option<f32>) -> DepthFrame {
    let p = [0.0, 1.6, 0.0, 0.0, 0.0, 0.0];
    let samples = (0..108 * 192).map(|i| ((i % 192) as f32 / 192.0 + 0.002, (i / 192) as f32 / 108.0 + 0.004));
    DepthFrame::new(axes(&p), place(&p), sim::PROJECTION, samples.map(|(u, v)| ([u, v], other(u, v).unwrap_or(z))))
}

/// A surface something better than depth has shown stays, however many frames look through it; where a body stood is free, whatever depth
/// says.
#[test]
fn better_evidence_wins_over_depth() {
    let mut map = Map::new([0.0, 1.6, 0.0]);
    let sign = [0.1, 1.7, 2.1];
    map.solid(sign);
    map.stood([0.1, 0.0, 4.9], 1.8);
    for _ in 0..50 {
        map.add(&frame(5.0, |_, _| None));
    }
    assert_eq!(map.at(sign), Kind::Solid);
    assert!(map.solid_between([0.1, 1.7, 1.0], [0.1, 1.7, 3.5]));
    assert_eq!(map.at([0.1, 1.5, 5.1]), Kind::Free);
    assert_eq!(map.at([1.5, 1.5, 5.1]), Kind::Solid);
}

/// A place looked through again and again stays free however long the camera is there: a stray sample now and then, off a door's edge,
/// never adds up to a wall across it.
#[test]
fn a_long_look_never_closes_a_door() {
    let mut map = Map::new([0.0, 1.6, 0.0]);
    let door = |u: f32, v: f32| ((0.499..0.505).contains(&u) && (0.448..0.457).contains(&v)).then_some(2.1);
    let stray = frame(5.0, door);
    let at = stray.points().iter().copied().find(|p| p[2] < 3.0).expect("a stray sample");
    for i in 0..1200 {
        map.add(&if i % 7 == 0 { stray.clone() } else { frame(5.0, |_, _| None) });
        assert!(i < 7 || map.at(at) == Kind::Free, "closed after {i} frames");
    }
    assert_eq!(map.at([0.1, 1.7, 5.1]), Kind::Solid);
}

/// A hole in a wall that depth reads nothing in (a window, a door's screen) opens nothing behind that wall; the open sky does.
#[test]
fn nothing_there_opens_no_space_past_what_surrounds_it() {
    let hole = |u: f32, v: f32| ((0.4..0.6).contains(&u) && (0.3..0.5).contains(&v)).then_some(f32::INFINITY);
    let mut map = Map::new([0.0, 1.6, 0.0]);
    map.add(&frame(4.0, hole));
    assert_eq!(map.at([0.1, 1.9, 3.0]), Kind::Free);
    assert_eq!(map.at([0.1, 1.9, 6.0]), Kind::Unknown);
    let mut map = Map::new([0.0, 1.6, 0.0]);
    map.add(&frame(8.0, |_, v| (v < 0.5).then_some(f32::INFINITY)));
    assert_eq!(map.at([0.1, 6.5, 12.0]), Kind::Free, "over a yard's far wall");
}

/// A world that writes no depth reads as nothing everywhere, the ground too: no sky, and nothing opens.
#[test]
fn a_world_without_depth_opens_nothing() {
    let mut map = Map::new([0.0, 1.6, 0.0]);
    for _ in 0..3 {
        // Someone's avatar is there: it does write.
        map.add(&frame(f32::INFINITY, |u, v| ((0.1..0.2).contains(&u) && v > 0.4).then_some(3.0)));
    }
    assert!(map.blind());
    assert_eq!(map.at([0.1, 3.0, 6.0]), Kind::Unknown);
    // One side of a place that ends there: not this world, but no sky that way either.
    let mut map = Map::new([0.0, 1.6, 0.0]);
    for yaw in [0.0, 90.0, 180.0, 270.0] {
        let p = [0.0, 1.6, 0.0, 0.0, yaw, 0.0];
        let world = World { player: place(&p), ..World::edge() };
        map.add(&world.depth_frame(&p));
    }
    assert!(!map.blind());
    // Nor for who stands right at the edge, or at a corner of it.
    for (x, corner) in [(0.0, -60.0), (0.0, -0.3)] {
        let mut world = World::edge();
        world.solids.truncate(1);
        world.solids[0].lo[0] = corner;
        let mut map = Map::new([x, 1.6, -2.1]);
        for k in 0..8 {
            map.add(&world.depth_frame(&[x, 1.6, -2.1, 0.0, 45.0 * k as f32, 0.0]));
        }
        assert!(!map.blind(), "{corner}");
    }
    assert_eq!(map.at([0.1, 3.0, -6.0]), Kind::Unknown);
    assert_eq!(map.at([-1.9, 2.4, 6.0]), Kind::Free);
}

#[test]
#[ignore = "a table to read"]
fn table() {
    std::thread::scope(|scope| {
        for world in World::all().into_iter().chain([World::without_depth()]) {
            scope.spawn(move || {
                let patches = world.patches();
                for seconds in [4.0, 8.0] {
                    let (poses, e, slowest) = fly(&world, seconds);
                    let s = world.score(&patches, &poses, LOOK);
                    println!("MAP   {seconds} {:38} {s} | plan {:.0} ms {:?}", world.name, slowest * 1e3, e.log);
                }
            });
        }
    });
}
