use super::*;
use crate::overlay::floating::space::{length, position, sub, V3};
use crate::overlay::orbit::standalone::{Ask, Standalone};

/// A head at `at` looking along -Z, turned `yaw` radians to the left.
fn head(at: V3, yaw: f32) -> Matrix34 {
    let (s, c) = yaw.sin_cos();
    Matrix34 { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
}

/// How Fast walk carries the person.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    PlaySpace,
    Driver,
}

/// How the menu goes: left where it is and placed again, as until 2027-01-01; told on the headset all the while; as it is told now.
#[derive(Clone, Copy, PartialEq)]
enum Goes {
    Left,
    OnTheHeadset,
    Now,
}

/// What the person saw of the menu: the largest step it made in their room from one of the game's frames to the next, how far from its place it ever was
/// (metres), and how often it was placed again.
struct Seen {
    step: f32,
    off: f32,
    placed_again: usize,
}

/// Two seconds of Fast walk at `speed` with the menu before the person, a headset of 72 Hz and a game of `game` frames a second, none as long as the last.
/// As filmed in the sandbox (2027-01-02): a frame is drawn from the play space as it was when that frame began, and put together with the overlays, where
/// they were told last, when the next one begins; a place on a device is made by the play space of that later moment. `turns`: the head looks to and fro, radians a
/// second at most; it sways two centimetres meanwhile. The stick is pushed at a quarter of a second, and the walk sets off two frames of the game later.
fn walked(way: Way, speed: f32, game: f32, goes: Goes, turns: f32) -> Seen {
    const HZ: f32 = 72.0;
    let (mut menu, mut room) = (Standalone::default(), Room::default());
    let mut seen = Seen { step: 0.0, off: 0.0, placed_again: 0 };
    let (start, sets_off, stops) = (Instant::now(), 0.25 + 2.0 / game, 1.5);
    let mut told = (On::Standing, Matrix34::IDENTITY);
    // The play space now, and the frame being drawn: from where the room was, and the headset as the game was given it.
    let (mut live, mut drawn, mut next, mut frames) = (Matrix34::IDENTITY, None::<(Matrix34, Matrix34)>, 1.0f32, 0usize);
    let (mut place, mut last) = (None::<V3>, None::<V3>);
    for n in 0..=(2.0 * HZ) as usize {
        let t = n as f32 / HZ;
        // Standing for a moment, then off at once to `speed`, and at once to a stop.
        let gone = (t.min(stops) - sets_off).max(0.0) * speed;
        let (away, walking) = ([0.3 * gone, 0.0, -0.95 * gone], t >= sets_off && t < stops);
        let raw = head([0.1 + 0.02 * (6.0 * t).sin(), 1.6, 0.2], 0.25 * turns * (4.0 * t).sin());
        let (drives, device) = if way == Way::Driver { (moved(away), compose(&moved(away), &raw)) } else { (Matrix34::IDENTITY, raw) };
        if n as f32 >= next {
            next += HZ / game * [0.7, 1.3, 1.0][frames % 3];
            frames += 1;
            if let Some((was, eyes)) = drawn {
                let at = match told.0 {
                    On::Standing | On::Drawn(_) => told.1,
                    // (On a device of this frame's poses, in the play space of now.)
                    On::Device(..) => compose(&compose(&live, &compose(&inverse(&if way == Way::Driver { Matrix34::IDENTITY } else { was }), &eyes)), &told.1),
                };
                let at = position(&compose(&inverse(&was), &at));
                seen.off = seen.off.max(length(sub(at, *place.get_or_insert(at))));
                seen.step = seen.step.max(last.replace(at).map_or(0.0, |was| length(sub(at, was))));
            }
            drawn = Some((compose(&live, &drives), compose(&live, &device)));
        }
        // Our turn: the walk goes on, then everything is told.
        if way == Way::PlaySpace {
            live = moved(away);
        }
        let standing = compose(&live, &device);
        let walk = if way == Way::Driver { WalkNow { offset: away, velocity: if walking { [0.3 * speed, 0.0, -0.95 * speed] } else { [0.0; 3] } } } else { WalkNow::default() };
        room.see(Some((device, standing)), walk, way == Way::Driver && (0.25..stops).contains(&t), start + Duration::from_secs_f32(t));
        room.draws_from(drawn.as_ref().map(|(_, eyes)| eyes), &device);
        if goes != Goes::Left {
            menu.in_room(&room.standing(0.0).unwrap());
        }
        if n == 0 {
            menu.ask(Ask::Open, &standing);
        }
        seen.placed_again += usize::from(menu.follow(&standing));
        let on = match goes {
            Goes::Left => On::Standing,
            Goes::OnTheHeadset => On::Device(0, standing),
            Goes::Now => On::of(&room, Some(standing)),
        };
        told = (on, on.told(&menu.frame().unwrap()));
    }
    assert!(goes != Goes::Now || told.0 == On::Standing, "still again, it stands in the room");
    seen
}

/// The owner, 2027-01-01: "When walking / having fast walk with the world space overlay menu, the menu reposition in chopped way, it teleports". Left behind
/// by the walk, it was put before them anew several times a second; told on the headset, it was off by a step of the walk or three, another number at every
/// frame. Now it is where it belongs in every frame, whatever VRChat's pace.
#[test]
fn fast_walk_takes_the_menu_along_without_a_step() {
    for (way, name) in [(Way::PlaySpace, "play space"), (Way::Driver, "driver")] {
        for game in [17.0, 24.0, 38.0, 72.0] {
            for speed in [3.0, 12.0] {
                let [left, on, now] = [Goes::Left, Goes::OnTheHeadset, Goes::Now].map(|goes| walked(way, speed, game, goes, 0.0));
                println!("{name}, {speed} m/s, VRChat at {game}: largest step {:.0} mm, placed again {} times; on the headset {:.0} mm; now {:.2} mm, {}", left.step * 1000.0, left.placed_again, on.step * 1000.0, now.step * 1000.0, now.placed_again);
                assert!(left.step > 0.5 && left.placed_again > 0, "the failure it was: {} m", left.step);
                assert!(way == Way::Driver || on.step > 0.8 * speed / 72.0, "on the headset it is off by a step of the walk at least: {} m", on.step);
                // (The driver's walk is told on the headset, which sways: it is seen as far off as the head went in a frame.)
                let allowed = if way == Way::Driver { 0.012 } else { 0.001 };
                assert!(now.off < allowed && now.placed_again == 0, "{name} at {speed} m/s, VRChat at {game}: off by {} m", now.off);
            }
        }
    }
    // Looking about while they are walked: the play space's way has nothing of it, the driver's a turn of the head as late as a frame.
    for (way, allowed) in [(Way::PlaySpace, 0.001), (Way::Driver, 0.08)] {
        let now = walked(way, 12.0, 24.0, Goes::Now, 1.0);
        println!("12 m/s, the head turning 57 degrees a second: {:.1} mm", now.step * 1000.0);
        assert!(now.step < allowed && now.placed_again == 0, "{} m", now.step);
    }
    // So slow that a step is as small as the head's own sway: no further off than that step.
    let slow = walked(Way::PlaySpace, 0.5, 24.0, Goes::Now, 0.0);
    assert!(slow.off < 0.015, "{} m", slow.off);
}

/// What stands in the room stays where it was put in it, to the millimetre, after an hour of walking; what puts it elsewhere is kept.
#[test]
fn nothing_adds_up_while_it_is_carried() {
    let (mut stays, mut at) = (Stays::default(), head([0.0, 1.4, -0.9], 0.2));
    let raw = head([0.1, 1.6, 0.2], 0.4);
    let off = |at: &Matrix34, room: &Matrix34| compose(&inverse(room), at);
    let first = head([0.0, 0.0, 0.0], 0.0);
    at = stays.now(&at, &first);
    let stood = off(&at, &first);
    for n in 0..200_000 {
        let t = n as f32 / 72.0;
        let room = compose(&moved([150.0 * (t * 0.05).sin(), 0.0, 150.0 * (t * 0.03).cos()]), &head([0.0; 3], t * 0.01));
        at = stays.now(&at, &room);
        if n % 1000 == 0 {
            assert!(near(&off(&at, &room), &stood, 0.001, 1e-5), "turn {n}: {:?}", off(&at, &room));
        }
        if n == 100_000 {
            // A hand puts it elsewhere.
            at = compose(&room, &raw);
            let room = compose(&moved([3.0, 0.0, 0.0]), &room);
            at = stays.now(&at, &room);
            assert!(near(&off(&at, &room), &raw, 0.001, 1e-5));
            at = compose(&room, &stood);
        }
    }
}

/// The play space read a little differently at every turn, as it is while the person moves, is the same one; another is another at once, and what stands in it is told where the game's frame still has it.
#[test]
fn readings_a_moment_apart_are_one_play_space() {
    let (mut room, still, start) = (Room::default(), WalkNow::default(), Instant::now());
    assert_eq!((room.standing(0.0), On::of(&room, None)), (None, On::Standing));
    let raw = head([0.2, 1.6, 0.1], 0.3);
    room.see(Some((raw, raw)), still, false, start);
    assert!(!room.carried(), "seen for the first time is not gone anywhere");
    let first = room.standing(0.0);
    for n in 0..50 {
        let apart = moved([0.0001 * (n % 7) as f32, 0.0, -0.0001 * (n % 5) as f32]);
        room.see(Some((raw, compose(&apart, &raw))), still, false, start);
        assert_eq!((room.standing(0.0), room.carried()), (first, false));
    }
    room.see(None, still, false, start);
    assert_eq!(room.standing(0.0), first, "the headset not seen: where it was");
    // Dragged by whatever moves it: told where it was while the game draws from there, and where it is from its next frame on.
    let there = Some((raw, compose(&moved([0.05, 0.0, 0.0]), &raw)));
    room.see(there, still, false, start);
    assert!((position(&room.standing(0.0).unwrap())[0] - 0.05).abs() < 1e-5);
    let menu = |room: &Room| position(&On::of(room, Some(raw)).told(&moved([0.3, 1.0, 0.0])))[0];
    room.draws_from(Some(&raw), &raw);
    assert!(!room.carried() && (menu(&room) - 0.25).abs() < 1e-5, "{}", menu(&room));
    room.see(there, still, false, start + Duration::from_millis(20));
    room.draws_from(Some(&there.unwrap().1), &raw);
    assert!((menu(&room) - 0.3).abs() < 1e-5, "{}", menu(&room));
    // A word that comes again from before changes nothing: the game never goes back.
    room.draws_from(Some(&raw), &raw);
    assert_eq!(On::of(&room, Some(raw)), On::Standing);
    room.see(there, still, false, start + Duration::from_millis(400));
    assert_eq!((room.plays[1], On::of(&room, Some(raw))), (None, On::Standing));
    // The driver walks: on the headset, until it was still for a moment.
    let walk = WalkNow { offset: [0.1, 0.0, 0.0], velocity: [0.0; 3] };
    let at = |ms| start + Duration::from_millis(ms);
    room.see(there, walk, false, at(500));
    assert_eq!(On::of(&room, Some(raw)), On::Device(0, raw));
    room.see(there, walk, false, at(700));
    assert!(room.carried());
    room.see(there, walk, false, at(900));
    assert_eq!((room.carried(), On::of(&room, Some(raw))), (false, On::Standing));
}

/// Where the walk will be when the picture shows is as much of it as SteamVR foresees of the headset, measured while it goes on.
#[test]
fn the_walk_is_foreseen_as_the_headset_is() {
    let (mut room, raw, v) = (Room::default(), head([0.0, 1.6, 0.0], 0.0), [0.0, 0.0, -12.0]);
    room.see(Some((raw, raw)), WalkNow { offset: [0.0; 3], velocity: v }, false, Instant::now());
    let ahead = |room: &Room| -position(&room.standing(0.02).unwrap())[2];
    assert!((ahead(&room) - 0.24).abs() < 1e-5, "all of it until measured");
    for (share, name) in [(0.0, "none"), (1.0, "all")] {
        for _ in 0..60 {
            room.foresee(&raw, &compose(&moved([0.0, 0.0, -12.0 * 0.03 * share]), &raw), 0.03);
        }
        assert!((ahead(&room) - 0.24 * share).abs() < 0.001, "{name}: {}", ahead(&room));
    }
}

/// Placed again when it is far or behind, it goes there round the person, quickly and without a jump; with Reduce motion it is there at once.
#[test]
fn placed_again_it_goes_there_and_does_not_jump() {
    let (start, behind) = (head([0.0, 1.6, 0.0], 0.0), head([0.0, 1.6, 0.0], 3.0));
    let mut menu = Standalone::default();
    menu.ask(Ask::Open, &start);
    let (mut last, mut turns, mut nearest) = (position(&menu.frame().unwrap()), 0, f32::MAX);
    assert!(menu.follow_in(&behind, Some(1.0 / 72.0)));
    loop {
        let at = position(&menu.frame().unwrap());
        // (1.8 m round the person within a second: 15 cm at its quickest frame, where it was all of it at one.)
        assert!(length(sub(at, last)) < 0.2, "a jump of {} m at turn {turns}", length(sub(at, last)));
        nearest = nearest.min((at[0].powi(2) + at[2].powi(2)).sqrt());
        last = at;
        turns += 1;
        assert!(turns < 72, "a second and not there");
        let there = crate::overlay::orbit::standalone::place(&behind);
        if near(&menu.frame().unwrap(), &there, 0.003, 1e-4) {
            break;
        }
        assert!(!menu.follow_in(&behind, Some(1.0 / 72.0)), "once");
    }
    assert!(nearest > 0.6, "round them, not through them: {nearest} m");
    let mut menu = Standalone::default();
    menu.ask(Ask::Open, &start);
    assert!(menu.follow_in(&behind, None));
    assert_eq!(menu.frame(), Some(crate::overlay::orbit::standalone::place(&behind)));
}
