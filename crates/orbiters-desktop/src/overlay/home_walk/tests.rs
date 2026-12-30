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
    /// Where the head looks, in the standing universe.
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
        let m = Moment { on: true, blocked: false, stick: Some([0.0, 0.0]) };
        Self { room, drag: SpaceDrag::default(), walk: HomeWalk::default(), now: Instant::now(), m, looks: turned(0.0, [0.0, 1.6, 0.0]) }
    }

    fn turns(&mut self, n: usize) -> bool {
        (0..n).fold(false, |_, i| {
            // The loop's turns are never quite a frame long.
            self.now += FRAME + Duration::from_micros(if i % 2 == 0 { 900 } else { 0 }) - Duration::from_micros(if i % 2 == 0 { 0 } else { 900 });
            let looks = self.looks;
            self.walk.step(&mut self.room, &mut self.drag, &self.m, || Some(looks), Some(FRAME), self.now)
        })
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
    p.m.blocked = true;
    p.turns(30);
    p.m.blocked = false;
    assert!(!p.turns(60) && p.room.preview.is_none(), "still the menu's push");
    p.m.stick = Some([0.0, 0.0]);
    p.turns(2);
    p.m.stick = Some([0.0, 1.0]);
    assert!(p.turns(10));
    // A menu opened while walking stops it at once and leaves the person where they are.
    p.m.blocked = true;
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
