use super::*;
use crate::overlay::walk::Setup;
use orbiters_core::settings::Settings;

/// SteamVR's play space, the headset still in the room.
struct Room {
    saved: Setup,
    working: Setup,
    preview: Option<Setup>,
}

impl PlaySpace for Room {
    fn revert(&mut self) {
        self.working = self.preview.clone().unwrap_or_else(|| self.saved.clone());
    }
    fn read(&mut self) -> Option<Setup> {
        Some(self.working.clone())
    }
    fn write(&mut self, setup: &Setup) {
        self.working = setup.clone();
    }
    fn show(&mut self) {
        self.preview = Some(self.working.clone());
    }
    fn hide(&mut self) {
        self.preview = None;
    }
    fn live_standing(&mut self) -> Option<Matrix34> {
        Some(self.preview.as_ref().unwrap_or(&self.saved).standing)
    }
}

struct Person {
    room: Room,
    drag: SpaceDrag,
    walk: HomeWalk,
    now: Instant,
    m: Moment,
    /// Where the head is and looks in its room, as the standing universe had it before anything here.
    looks: Matrix34,
}

const FRAME: Duration = Duration::from_micros(13_889);

/// Turned by `yaw` about the vertical (to the left), at `at`.
fn turned(yaw: f32, at: [f32; 3]) -> Matrix34 {
    let (s, c) = yaw.sin_cos();
    Matrix34 { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
}

impl Person {
    fn new() -> Self {
        // The room lies turned in the raw space, as a headset's usually does.
        let saved = Setup { standing: turned(0.8, [1.0, 0.0, -2.0]), seated: None, bounds: Vec::new() };
        let room = Room { working: saved.clone(), saved, preview: None };
        let m = Moment { on: true, blocked: [false; 2], stick: Some([0.0, 0.0]), turn: Some(0.0), steps: false };
        Self { room, drag: SpaceDrag::default(), walk: HomeWalk::default(), now: Instant::now(), m, looks: turned(0.0, [0.0, 1.6, 0.0]) }
    }

    fn turns(&mut self, n: usize) -> bool {
        (0..n).fold(false, |_, i| {
            // The loop's turns are never quite a frame long.
            self.now += FRAME + Duration::from_micros(if i % 2 == 0 { 900 } else { 0 }) - Duration::from_micros(if i % 2 == 0 { 0 } else { 900 });
            let head = self.raw(&self.looks);
            self.walk.step(&mut self.room, &mut self.drag, &self.m, || Some(Sees { ahead: head, head }), Some(FRAME), self.now)
        })
    }

    /// Something that stays where it is in the room, in the raw tracking space.
    fn raw(&self, at: &Matrix34) -> Matrix34 {
        compose(&self.room.saved.standing, at)
    }

    /// The same in the space everyone sees now.
    fn seen(&mut self, at: &Matrix34) -> Matrix34 {
        compose(&inverse(&self.room.live_standing().unwrap()), &self.raw(at))
    }

    /// Which way the head looks in the space everyone sees, in degrees to the right of where it looked at first.
    fn heading(&mut self) -> f32 {
        let looks = self.looks;
        let now = self.seen(&looks);
        (-now.m[0][2].atan2(now.m[0][0])).to_degrees()
    }

    /// Where a headset that never moved in its room is in the space everyone sees, from where it was.
    fn went(&mut self) -> [f32; 3] {
        let raw = compose(&self.room.saved.standing, &turned(0.0, [0.2, 1.6, 0.3]));
        let now = compose(&inverse(&self.room.live_standing().unwrap()), &raw);
        [now.m[0][3] - 0.2, now.m[1][3] - 1.6, now.m[2][3] - 0.3]
    }
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// The owner: "allows the user to walk in the SteamVR playspace until he is into a vrchat instance".
#[test]
fn the_stick_walks_where_the_head_looks_at_vrchats_speed_and_an_instance_puts_it_back() {
    let mut p = Person::new();
    p.turns(5);
    assert!(p.room.preview.is_none(), "a stick at rest shows SteamVR nothing");
    p.m.stick = Some([0.0, 1.0]);
    assert!(p.turns(73), "each frame wants the next");
    let far = p.went();
    // A second at 4 m/s, less what it takes to gather it: ahead is the head's -Z.
    assert!(near(far, [0.0, 0.0, -3.75], 0.15), "{far:?}");
    // Every step but the first ones is a whole frame's, whatever the turns took: nothing trembles.
    let mut last = p.went()[2];
    for _ in 0..20 {
        p.turns(1);
        let z = p.went()[2];
        assert!(((last - z) - 4.0 * FRAME.as_secs_f32()).abs() < 1e-3, "{}", last - z);
        last = z;
    }
    // Let go: it stands within a step or two, and stays.
    p.m.stick = Some([0.0, 0.0]);
    p.turns(12);
    let stands = p.went();
    assert!(!p.turns(100) && near(stands, p.went(), 1e-4) && last - stands[2] < 0.3);
    // Turned a quarter to the left, ahead is there.
    p.looks = turned(std::f32::consts::FRAC_PI_2, [0.0, 1.6, 0.0]);
    p.m.stick = Some([0.0, 1.0]);
    p.turns(40);
    let far = p.went();
    assert!(far[0] < stands[0] - 1.5 && (far[2] - stands[2]).abs() < 0.05, "{stands:?} {far:?}");
    // VRChat joins an instance, the stick still pushed.
    p.m.on = false;
    p.turns(1);
    assert!(p.room.preview.is_none() && near(p.went(), [0.0; 3], 1e-4), "exactly where they were: {:?}", p.went());
    assert!(!p.turns(20) && !p.drag.active());
}

/// As fast walk has it: a stick lightly off its middle walks nobody away, half way walks at half the speed.
#[test]
fn the_dead_zone_is_fast_walks_and_half_a_push_walks_half_as_fast() {
    let mut p = Person::new();
    p.turns(2);
    p.m.stick = Some([0.05, 0.1]);
    assert!(!p.turns(100) && p.room.preview.is_none());
    p.m.stick = Some([0.0, 0.56]);
    p.turns(73);
    let far = -p.went()[2];
    assert!((1.7..2.1).contains(&far), "{far}");
}

/// The wheel's choice is made by a push: once it is gone, that same push must not carry the person off.
#[test]
fn a_push_that_was_a_menus_walks_nobody_until_the_stick_has_been_at_rest() {
    let mut p = Person::new();
    p.turns(2);
    p.m.stick = Some([0.0, 1.0]);
    p.m.blocked = [true; 2];
    p.turns(30);
    p.m.blocked = [false; 2];
    assert!(!p.turns(60) && p.room.preview.is_none(), "still the menu's push");
    p.m.stick = Some([0.0, 0.0]);
    p.turns(2);
    p.m.stick = Some([0.0, 1.0]);
    assert!(p.turns(10));
    // A menu opened while walking stops it at once and leaves the person where they are.
    p.m.blocked = [true; 2];
    let there = p.went();
    assert!(!p.turns(30) && near(there, p.went(), 1e-6));
}

/// OVR Advanced Settings shows its own space at every step of its drag: neither pulls the person back and forth.
#[test]
fn another_applications_drag_is_waited_for() {
    let mut p = Person::new();
    p.turns(2);
    p.m.stick = Some([0.0, 1.0]);
    p.turns(60);
    for step in 0..30 {
        p.room.preview = Some(Setup { standing: turned(0.8, [3.0 + step as f32 * 0.05, 0.0, 1.0]), ..p.room.saved.clone() });
        let theirs = p.room.preview.clone();
        assert!(!p.turns(1));
        assert_eq!(p.room.preview, theirs, "left alone");
    }
    p.turns(20);
    assert!(!p.drag.walks(), "not yet");
    assert!(p.turns(30) && p.drag.walks(), "on again from there");
}

#[test]
fn an_instance_is_one_from_the_moment_it_is_joined_and_the_last_runs_log_says_nothing() {
    let (mut joined, t) = (Joined::default(), Instant::now());
    let mut snap = Snapshot::new(Settings::default());
    let mut set = |running: bool, in_world: bool, log: &str| {
        snap.vrchat.running = running;
        snap.vrchat.world.in_world = in_world;
        snap.vrchat.world.log_file = Some(log.into());
        snap.clone()
    };
    assert!(!joined.step(&set(false, true, "output_log_1.txt"), t), "VRChat has ended");
    assert!(!joined.step(&set(true, true, "output_log_1.txt"), t), "it starts: the old log's instance");
    assert!(!joined.step(&set(true, false, "output_log_2.txt"), t), "loading");
    assert!(joined.step(&set(true, true, "output_log_2.txt"), t), "joining, nobody placed yet");
    assert!(!joined.step(&set(true, false, "output_log_2.txt"), t), "between two worlds");
    let mut late = Joined::default();
    assert!(!late.step(&set(false, true, "output_log_1.txt"), t));
    assert!(!late.step(&set(true, true, "output_log_1.txt"), t));
    assert!(late.step(&set(true, true, "output_log_1.txt"), t + OLD_FOR), "it is this run's after all");
    assert!(Settings::default().vr_space.walk, "on unless turned off");
}

/// What is drawn for a place while the play space goes on under it: placed in the space there is now, it is where it was drawn for.
#[test]
fn a_picture_drawn_while_walking_stands_where_it_was_drawn_for() {
    let (then, now) = (turned(0.8, [1.0, 0.0, -2.0]), turned(0.8, [1.04, 0.0, -1.97]));
    let at = turned(0.3, [0.4, 1.2, -0.7]);
    let (was, is) = (compose(&then, &at), compose(&now, &as_it_stands(&at, &then, &now)));
    assert!(was.m.as_flattened().iter().zip(is.m.as_flattened()).all(|(a, b)| (a - b).abs() < 1e-5));
    assert_eq!(as_it_stands(&at, &then, &then), at);
}

/// The owner: turning outside VRChat, "like in VRChat". As fast as VRChat turns, about the head, which stays where it is.
#[test]
fn the_other_stick_turns_the_person_about_their_head_as_fast_as_vrchat() {
    let turns = |push: f32| {
        let mut p = Person::new();
        // Away from the middle of the room, as one stands: a turn about that would take them along.
        p.looks = turned(0.3, [1.4, 1.6, -0.9]);
        let looks = p.looks;
        p.turns(3);
        let (was, from) = (p.seen(&looks), p.heading());
        p.m.turn = Some(push);
        // The first only starts the clock.
        p.turns(1 + 36);
        let is = p.seen(&looks);
        assert!((0..3).all(|r| (was.m[r][3] - is.m[r][3]).abs() < 1e-3), "the head stays: {was:?} {is:?}");
        (p.heading() - from) / (36.0 * FRAME.as_secs_f32())
    };
    assert_eq!(turns(0.1), 0.0);
    assert_eq!(turns(0.45), 0.0, "VRChat turns from half a push on");
    let near = |push: f32, by: f32| {
        let is = turns(push);
        assert!((is - by).abs() < 2.0, "{push}: {is} degrees a second");
    };
    near(0.6, 40.0);
    near(1.0, 200.0);
    near(-1.0, -200.0);
}

#[test]
fn in_steps_a_push_turns_once_and_the_stick_has_to_come_back_first() {
    let mut p = Person::new();
    p.m.steps = true;
    p.turns(3);
    p.m.turn = Some(1.0);
    p.turns(60);
    assert!((p.heading() - 30.0).abs() < 0.05, "{}", p.heading());
    // Eased and pushed again without having been let go: still the same push.
    p.m.turn = Some(0.4);
    p.turns(5);
    p.m.turn = Some(1.0);
    p.turns(30);
    assert!((p.heading() - 30.0).abs() < 0.05);
    p.m.turn = Some(0.0);
    p.turns(3);
    p.m.turn = Some(-0.9);
    p.turns(30);
    assert!(p.heading().abs() < 0.05, "{}", p.heading());
    assert!(p.drag.walks(), "still a play space of ours, to be put back");
}

/// Walked, turned and walked again: ahead is where they look now, whoever is worn stays in one piece (head, hands and trackers are moved
/// alike), and an instance finds the play space exactly as it was, to the bit.
#[test]
fn walking_and_turning_keep_the_body_together_and_leave_the_play_space_as_it_was() {
    let mut p = Person::new();
    p.looks = turned(0.0, [0.7, 1.6, 0.4]);
    let looks = p.looks;
    let body = [looks, turned(0.4, [0.4, 1.1, 0.1]), turned(-0.7, [1.0, 1.2, 0.0]), turned(0.1, [0.7, 0.95, 0.45]), turned(0.2, [0.6, 0.1, 0.5]), turned(-0.2, [0.8, 0.1, 0.3])];
    let pieces = |p: &mut Person| {
        let head = inverse(&p.seen(&looks));
        body.map(|part| compose(&head, &p.seen(&part)))
    };
    p.turns(3);
    let was = pieces(&mut p);
    let place = |p: &mut Person| {
        let m = p.seen(&looks);
        [m.m[0][3], m.m[1][3], m.m[2][3]]
    };
    let mut from = place(&mut p);
    // Ahead, to the right, back, and to the right again: the third turn is to the left.
    for (push, x, z) in [(1.0, 0.0, -1.0), (1.0, 1.0, 0.0), (-1.0, 0.0, 1.0), (-1.0, 1.0, 0.0)] {
        p.m.stick = Some([0.0, 1.0]);
        p.turns(73);
        p.m.stick = Some([0.0, 0.0]);
        p.turns(12);
        let to = place(&mut p);
        assert!(near([to[0] - from[0], to[1] - from[1], to[2] - from[2]], [3.9 * x, 0.0, 3.9 * z], 0.3), "{from:?} {to:?}");
        // A quarter in three steps.
        p.m.steps = true;
        for _ in 0..3 {
            p.m.turn = Some(push);
            p.turns(3);
            p.m.turn = Some(0.0);
            p.turns(3);
        }
        assert!(near(place(&mut p), to, 2e-3));
        from = to;
    }
    // Both at once, for a minute: what is worked out step by step stays a play space.
    p.m.steps = false;
    (p.m.stick, p.m.turn) = (Some([0.3, 0.9]), Some(0.8));
    p.turns(72 * 60);
    for (a, b) in was.iter().zip(&pieces(&mut p)) {
        assert!(a.m.as_flattened().iter().zip(b.m.as_flattened()).all(|(a, b)| (a - b).abs() < 2e-3), "{a:?} {b:?}");
    }
    let live = p.room.live_standing().unwrap();
    let up = [live.m[0][1], live.m[1][1], live.m[2][1]];
    assert!(near(up, [0.0, 1.0, 0.0], 1e-4) && (live.m[1][3] - p.room.saved.standing.m[1][3]).abs() < 1e-2, "the floor stays the floor: {live:?}");
    p.m.on = false;
    p.turns(1);
    assert!(p.room.preview.is_none() && p.room.live_standing() == Some(p.room.saved.standing));
}

/// Each stick on its own: the one that a menu scrolls with turns nobody while the other walks, and its push there turns nobody after it.
#[test]
fn a_stick_something_else_has_turns_nobody_while_the_other_walks() {
    let mut p = Person::new();
    p.turns(2);
    p.m.blocked = [false, true];
    (p.m.stick, p.m.turn) = (Some([0.0, 1.0]), Some(1.0));
    assert!(p.turns(40) && p.heading().abs() < 1e-2 && p.went()[2] < -1.0);
    p.m.blocked = [false; 2];
    p.turns(20);
    assert!(p.heading().abs() < 1e-2, "still the menu's push");
    p.m.turn = Some(0.0);
    p.turns(2);
    p.m.turn = Some(1.0);
    p.turns(20);
    assert!(p.heading() > 20.0);
    // The other way round: turning goes on, walking stops.
    p.m.blocked = [true, false];
    p.turns(1);
    let looks = p.looks;
    let (was, from) = (p.seen(&looks), p.heading());
    p.turns(10);
    let is = p.seen(&looks);
    assert!((0..3).all(|r| (was.m[r][3] - is.m[r][3]).abs() < 1e-3) && (p.heading() - from).abs() > 10.0);
}

#[test]
fn steamvrs_own_home_turns_by_itself() {
    assert!(turns_by_itself("D:\\SteamVR\\steamtours.exe") && when::leaves_room("steamtours.exe"), "walked in, and not turned twice");
    assert!(!turns_by_itself("VRChat.exe") && !turns_by_itself("vrcompositor.exe"));
}
