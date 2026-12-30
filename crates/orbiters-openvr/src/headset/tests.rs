use super::file::{self, Place, Sample};
use super::stand_in::Host;
use super::*;
use crate::input::{ActiveSet, OVERLAY_GLOBAL_PRIORITY_MIN};
use crate::{event, Client, Overlay, Universe};

/// One session with its own memory; one at a time, as one process has one overlay.
struct Session {
    host: Host,
    client: Option<Client>,
    name: String,
    _one: MutexGuard<'static, ()>,
}

impl Session {
    fn new(what: &str) -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let name = format!("/n4n0-t-{what}-{}", std::process::id());
        file::make(&name).unwrap();
        let host = Host::open(&name).unwrap();
        Self { host, client: Some(Client::connect_headset(&name).unwrap()), name, _one: one }
    }

    fn client(&self) -> &Client {
        self.client.as_ref().unwrap()
    }

    fn overlay(&self) -> Overlay<'_> {
        self.client().overlay().unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        file::unlink(&self.name);
    }
}

fn picture(shade: u8) -> Vec<u8> {
    [shade, 1, 2, 255].repeat(70 * 5)
}

/// What the headset still reads is never written: not by the next pictures, not by another overlay after this one is gone. A picture with no place waits and comes; the newest one counts.
#[test]
fn a_picture_that_is_read_is_left_alone() {
    let s = Session::new("pic");
    let overlay = s.overlay();
    s.host.look();
    let a = overlay.create("a", "a").unwrap();
    overlay.set_flag(a, overlay_flag::IS_PREMULTIPLIED, true).unwrap();
    overlay.show(a).unwrap();
    overlay.set_raw(a, &picture(1), 70, 5).unwrap();
    let held: Vec<_> = (1..=3)
        .map(|shade| {
            overlay.set_raw(a, &picture(shade), 70, 5).unwrap();
            s.host.beat();
            let quad = s.host.look()[0];
            assert_eq!(s.host.picture(&quad).unwrap(), picture(shade));
            (quad, shade)
        })
        .collect();
    // All three are being read: two more pictures, of which the second is to come.
    overlay.set_raw(a, &picture(8), 70, 5).unwrap();
    overlay.set_raw(a, &picture(9), 70, 5).unwrap();
    for (quad, shade) in &held {
        assert_eq!(s.host.picture(quad).unwrap(), picture(*shade), "untouched");
    }
    s.host.done(0, (held[0].0.latest & 0xff) as usize);
    s.client().poll_event();
    assert_eq!(s.host.picture(&s.host.look()[0]).unwrap(), picture(9));
    // Gone while the second is still read: another overlay in its place keeps off it.
    overlay.destroy(a).unwrap();
    let b = overlay.create("b", "b").unwrap();
    overlay.show(b).unwrap();
    for shade in 20..26 {
        overlay.set_raw(b, &picture(shade), 70, 5).unwrap();
        s.host.beat();
        let quad = s.host.look()[0];
        (0..file::BUFFERS).filter(|&i| i as u64 != held[1].0.latest & 0xff && i as u64 != quad.latest & 0xff).for_each(|i| s.host.done(0, i));
        s.client().poll_event();
    }
    assert_eq!(s.host.picture(&s.host.look()[0]).unwrap(), picture(25));
    assert_eq!(s.host.picture(&held[1].0).unwrap(), picture(2), "untouched");
    // No sign of life from the headset's side: nobody reads.
    s.host.dies();
    s.client().poll_event();
    overlay.set_raw(b, &picture(30), 70, 5).unwrap();
    assert_eq!(s.host.picture(&s.host.look()[0]).unwrap(), picture(30));
}

/// Places given and taken in any order never overlap, and all of the pool comes back.
#[test]
fn the_pool_is_whole_again() {
    let mut pool = file::Pool(vec![(100, 1000)]);
    let mut out: Vec<(u64, u64)> = Vec::new();
    for step in 0..200u64 {
        if step % 3 != 2 {
            if let Some(place) = pool.take(1 + step * 37 % 190) {
                assert!(out.iter().all(|o| o.0 + o.1 <= place.0 || place.0 + place.1 <= o.0), "{place:?} in {out:?}");
                out.push(place);
            }
        } else if !out.is_empty() {
            pool.give(out.swap_remove((step * 7 % out.len() as u64) as usize));
        }
    }
    out.into_iter().for_each(|place| pool.give(place));
    assert_eq!(pool.0, [(100, 1000)]);
}

const MANIFEST: &str = r#"{ "default_bindings": [ { "controller_type": "knuckles", "binding_url": "none.json" }, { "controller_type": "oculus_touch", "binding_url": "touch.json" } ] }"#;
const TOUCH: &str = r#"{ "bindings": {
    "/actions/free": { "poses": [ { "output": "/actions/free/in/laser_left", "path": "/user/hand/left/pose/tip" } ], "sources": [
        { "path": "/user/hand/left/input/trigger", "mode": "trigger", "inputs": { "click": { "output": "/actions/free/in/press_left" } } },
        { "path": "/user/hand/left/input/y", "mode": "button", "inputs": { "click": { "output": "/actions/free/in/menu_left" } } } ] },
    "/actions/block": { "sources": [
        { "path": "/user/hand/left/input/trigger", "mode": "trigger", "inputs": { "click": { "output": "/actions/block/in/press_left" } } },
        { "path": "/user/hand/right/input/trigger", "mode": "trigger", "inputs": { "click": { "output": "/actions/block/in/press_right" } } },
        { "path": "/user/hand/right/input/joystick", "mode": "joystick", "inputs": { "position": { "output": "/actions/block/in/stick_right" } } } ] } } }"#;

/// A short press between two looks is a press and a release; one whose end was lost is over; and a set at overlay priority has its hand's controls to itself, for as long as it is asked for.
#[test]
fn a_press_is_told_once_and_kept_from_the_game_for_its_hand_alone() {
    let mut s = Session::new("press");
    let folder = std::env::temp_dir().join(format!("orbiters-headset-actions-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("actions.json"), MANIFEST).unwrap();
    std::fs::write(folder.join("touch.json"), TOUCH).unwrap();
    let input = s.client().input().unwrap();
    input.set_action_manifest(&folder.join("actions.json")).unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    let (free, block) = (input.action_set("/actions/free").unwrap(), input.action_set("/actions/block").unwrap());
    let press = input.action("/actions/free/in/press_left").unwrap();
    let menu = input.action("/actions/free/in/menu_left").unwrap();
    let kept = [input.action("/actions/block/in/press_left").unwrap(), input.action("/actions/block/in/press_right").unwrap()];
    let left = input.input_source("/user/hand/left").unwrap();
    let read = |action| input.digital(action).map(|d| (d.active, d.state, d.changed)).unwrap();

    input.update(free).unwrap();
    assert_eq!(read(menu), (true, false, false));
    s.host.press(0, file::SECONDARY, true);
    s.host.press(0, file::SECONDARY, false);
    input.update(free).unwrap();
    assert_eq!(read(menu), (true, true, true));
    input.update(free).unwrap();
    assert_eq!(read(menu), (true, false, true));
    input.update(free).unwrap();
    assert_eq!(read(menu), (true, false, false));

    let both = [ActiveSet { set: free, ..Default::default() }, ActiveSet { set: block, device: left, priority: OVERLAY_GLOBAL_PRIORITY_MIN }];
    input.update_active(&both).unwrap();
    assert_eq!(s.host.taken(), [1 << file::TRIGGER, 0]);
    s.host.press(0, file::TRIGGER, true);
    s.host.press(1, file::TRIGGER, true);
    input.update_active(&both).unwrap();
    assert_eq!((read(press).0, read(kept[0]), read(kept[1]).0), (false, (true, true, true), false));
    // Its release, among more than the ring holds.
    s.host.press(0, file::TRIGGER, false);
    for _ in 0..40 {
        s.host.press(1, file::GRIP, true);
        s.host.press(1, file::GRIP, false);
    }
    input.update_active(&both).unwrap();
    assert_eq!(read(kept[0]), (true, false, true));
    // The stick goes whole: its way and its click.
    input.update_active(&[ActiveSet { set: block, device: 0, priority: OVERLAY_GLOBAL_PRIORITY_MIN }]).unwrap();
    assert_eq!(s.host.taken(), [1 << file::TRIGGER, 1 << file::TRIGGER | 1 << file::STICK | 1 << file::STICK_MOVE]);
    input.update(free).unwrap();
    assert_eq!(s.host.taken(), [0, 0]);
    // The overlay's end gives everything back.
    input.update_active(&both).unwrap();
    let a = s.overlay().create("a", "a").unwrap();
    s.overlay().show(a).unwrap();
    assert!(s.host.taken() != [0, 0] && s.host.look()[0].flags != 0);
    s.client = None;
    assert!(s.host.taken() == [0, 0] && s.host.look()[0].flags == 0);
}

/// What is put on a hand is where that hand's pose says, for either hand, now and carried on by its speed; and an older time gives the older place.
#[test]
fn what_is_on_a_hand_is_where_its_pose_is() {
    let s = Session::new("pose");
    let overlay = s.overlay();
    let now = file::now_ns() as i64;
    let quarter = std::f32::consts::FRAC_1_SQRT_2;
    let grip = [Place { q: [0.0, quarter, 0.0, quarter], p: [-0.3, 1.0, -0.2], pad: 0.0 }, Place { q: [quarter, 0.0, 0.0, quarter], p: [0.3, 1.1, -0.2], pad: 0.0 }];
    let at = |at_ns: i64, x: f32| {
        let mut grip = grip;
        grip[1].p[0] += x;
        Sample { at_ns, valid: 7 | 64, head: Place { p: [0.0, 1.7, 0.0], ..Default::default() }, grip, aim: grip, linear: [[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]], ..Default::default() }
    };
    s.host.sample(at(now - 100_000_000, -0.1));
    s.host.sample(at(now, 0.0));
    s.host.beat();
    let mut poses = [Pose::default(); MAX_DEVICES];
    s.client().poses(Universe::Standing, &mut poses);
    let on_hand = Matrix34 { m: [[0.0, 0.0, 1.0, 0.05], [0.0, 1.0, 0.0, 0.02], [-1.0, 0.0, 0.0, -0.04]] };
    for hand in 0..2 {
        let handle = overlay.create(&format!("on {hand}"), "x").unwrap();
        overlay.set_transform_device_relative(handle, hand as u32 + 1, &on_hand).unwrap();
        let quad = s.host.look()[hand];
        assert_eq!(quad.anchor, [file::LEFT, file::RIGHT][hand]);
        let shown = times(&grip[hand].matrix(), &quad.pose.matrix());
        let mut wanted = times(&poses[hand + 1].device_to_absolute, &on_hand);
        // (The right hand went on since the sample was taken.)
        if hand == 1 {
            wanted.m[0][3] = shown.m[0][3];
        }
        assert!((0..3).all(|r| (0..4).all(|c| (shown.m[r][c] - wanted.m[r][c]).abs() < 1e-4)), "{shown:?} {wanted:?}");
    }
    let x = |seconds| {
        let mut poses = [Pose::default(); MAX_DEVICES];
        s.client().predicted_poses(Universe::Standing, seconds, &mut poses);
        assert!(poses[2].pose_is_valid);
        poses[2].device_to_absolute.m[0][3]
    };
    let (still, soon, before) = (x(0.0), x(0.05), x(-0.05));
    assert!((soon - still - 0.05).abs() < 0.01, "{still} {soon}");
    assert!((still - before - 0.05).abs() < 0.01, "{before} {still}");
    // The controller fell asleep: no pose, not the last one.
    s.host.sample(Sample { valid: 3, ..at(file::now_ns() as i64, 0.0) });
    s.client().poses(Universe::Standing, &mut poses);
    assert_eq!([0, 1, 2].map(|d: usize| poses[d].pose_is_valid), [true, true, false]);
}

/// Home is there without a game and gives way to one; over it, the left menu button calls it, and it has the hands to itself then. What is pressed on it is let go on it.
#[test]
fn home_is_before_the_wearer_when_no_game_is() {
    let s = Session::new("home");
    let (home, _) = s.overlay().create_dashboard("home", "Home").unwrap();
    s.overlay().set_mouse_scale(home, 200.0, 100.0).unwrap();
    let shows = |s: &Session| {
        s.host.beat();
        s.client().input().unwrap().update(1).unwrap();
        (s.overlay().is_visible(home), s.host.look()[0].flags & file::SHOWN != 0, s.host.taken())
    };
    const MENU: [u32; 2] = [1 << file::MENU, 0];
    assert_eq!(shows(&s), (true, true, [file::ALL; 2]));
    let first = s.host.recentred();
    s.host.headset(file::CONNECTED | file::WORN | file::GAME);
    assert_eq!(shows(&s), (false, false, MENU));
    s.host.press(0, file::MENU, true);
    assert_eq!(shows(&s), (true, true, [file::ALL; 2]));
    assert_eq!(s.host.recentred(), first + 1);

    s.host.hand(1, |h| (h.on, h.u, h.v) = (0, 0.5, 0.25));
    s.host.press(1, file::TRIGGER, true);
    s.host.hand(1, |h| h.on = file::NO_QUAD);
    s.host.press(1, file::TRIGGER, false);
    shows(&s);
    let did: Vec<_> = std::iter::from_fn(|| s.overlay().poll_event(home)).map(|e| (e.event_type, e.mouse())).collect();
    assert_eq!(did[..3], [(event::MOUSE_MOVE, (100.0, 75.0, 0)), (event::MOUSE_BUTTON_DOWN, (100.0, 75.0, 1)), (event::MOUSE_BUTTON_UP, (100.0, 75.0, 1))]);
    assert_eq!(did[3..].iter().map(|e| e.0).collect::<Vec<_>>(), [event::FOCUS_LEAVE]);

    s.host.press(0, file::MENU, false);
    s.host.press(0, file::MENU, true);
    shows(&s);
    assert_eq!(shows(&s), (false, false, MENU));
}
