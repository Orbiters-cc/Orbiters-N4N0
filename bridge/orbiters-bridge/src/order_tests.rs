//! The order of what is pressed and what is released (BRG-1), and the guard that is there when it is needed (BRG-12): whoever
//! takes over, and at whatever moment, nothing the bridge pressed is down afterwards.

use super::e2e::{arrive, lab, until};
use super::input::{Hold, Input, MouseButton};
use super::person::Heard;
use super::*;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

/// Who takes the input back.
#[derive(Clone, Copy, Debug)]
enum By {
    TheirInput,
    Hotkey,
    Settings,
    Stop,
    Closing,
}

const ALL: [By; 5] = [By::TheirInput, By::Hotkey, By::Settings, By::Stop, By::Closing];

impl By {
    fn take(self, bridge: &Bridge) {
        match self {
            By::TheirInput => bridge.heard(Heard::PersonInput),
            By::Hotkey => bridge.heard(Heard::Hotkey),
            By::Settings => bridge.hold(true),
            By::Stop => bridge.take_over("a test's Stop"), // i18n: not shown
            By::Closing => bridge.wind_down("a test's close"), // i18n: not shown
        }
    }
}

/// Takes over on another thread, and leaves it the time to release what it can before what is going out goes: a release that
/// can come before its press does.
fn takes_over_meanwhile(by: By, bridge: &Arc<Bridge>, released: impl Fn() -> bool) {
    let taking = bridge.clone();
    std::thread::spawn(move || by.take(&taking));
    until(Duration::from_millis(400), released);
}

/// BRG-1: a takeover between a movement's being known as held and its being sent never leaves it held.
#[test]
fn brg1_a_takeover_as_a_movement_goes_out_leaves_nothing_moving() {
    for by in ALL {
        let (game, bridge, _server, client) = lab("brg1-osc");
        arrive(&client);
        let once = AtomicUsize::new(0);
        let (weak, saying) = (Arc::downgrade(&bridge), Arc::downgrade(&game));
        *game.saying.lock().unwrap() = Some(Arc::new(move |address: &str, value: f32| {
            if address == "/input/MoveForward" && value != 0.0 && once.fetch_add(1, Ordering::SeqCst) == 0 {
                let (Some(bridge), Some(game)) = (weak.upgrade(), saying.upgrade()) else { return };
                takes_over_meanwhile(by, &bridge, || game.last_value("/input/MoveForward") == Some(0.0));
            }
        }));
        let walked = client.tool("walk", json!({ "direction": "forward", "seconds": 1.5 }));
        assert!(walked.is_err(), "{by:?}: {walked:?}");
        assert!(until(Duration::from_secs(1), || game.last_value("/input/MoveForward") == Some(0.0)), "{by:?}: walking on: {:?}", game.heard());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(game.last_value("/input/MoveForward"), Some(0.0), "{by:?}");
        assert!(bridge.main.held.is_empty(), "{by:?}");
    }
}

/// BRG-1: nor a key, nor a mouse button.
#[test]
fn brg1_a_takeover_as_a_key_or_a_click_goes_out_leaves_nothing_down() {
    for by in ALL {
        for (what, nth, tool, args) in [("a key", 0, "press", json!({ "input": "e", "seconds": 1.0 })), ("a click", 1, "mouse", json!({ "action": "click", "x": 20, "y": 30 }))] {
            let (game, bridge, _server, client) = lab("brg1-keys");
            arrive(&client);
            game.set_foreground(true);
            let at = AtomicUsize::new(0);
            let (weak, sending) = (Arc::downgrade(&bridge), Arc::downgrade(&game));
            *game.sending.lock().unwrap() = Some(Box::new(move || {
                if at.fetch_add(1, Ordering::SeqCst) == nth {
                    let (Some(bridge), Some(game)) = (weak.upgrade(), sending.upgrade()) else { return };
                    takes_over_meanwhile(by, &bridge, || !game.released().is_empty());
                }
            }));
            let _ = client.tool(tool, args);
            let up = || matches!(game.pressed_and_released().last(), Some(Input::Key { down: false, .. } | Input::Button { down: false, .. }));
            assert!(until(Duration::from_secs(1), up), "{by:?}, {what}: still down: {:?}", game.pressed_and_released());
            assert!(bridge.main.held.is_empty(), "{by:?}, {what}");
        }
    }
}

/// BRG-1: what was asked for before somebody took over, and has not gone out, does not.
#[test]
fn brg1_what_has_not_gone_out_at_a_takeover_never_does() {
    let (game, bridge, _server, client) = lab("brg1-late");
    arrive(&client);
    game.set_foreground(true);
    let window = game::GameWindow { handle: 0, width: 800, height: 600 };
    let walk = [(Hold::OscButton("/input/MoveForward"), Some(game::OscArg::Int(1)), None)];
    let key = [(Hold::Key { scan: 0x12, extended: false }, None, Some(Input::Key { scan: 0x12, extended: false, down: true }))];
    for by in ALL {
        // The call was begun, and its own checks made, when the person took over.
        let call = bridge.begin_call(Arc::default());
        by.take(&bridge);
        let before = (game.heard().len(), game.pressed_and_released().len());
        let walked = bridge.press_for(&bridge.main, &call, &walk, Duration::from_millis(60), None, &|| Ok(()));
        let pressed = bridge.press_for(&bridge.main, &call, &key, Duration::from_millis(60), Some(&window), &|| Ok(()));
        bridge.end_call();
        std::thread::sleep(Duration::from_millis(60));
        assert!(walked.is_err() && pressed.is_err(), "{by:?}: {walked:?}, {pressed:?}");
        assert_eq!((game.heard().len(), game.pressed_and_released().len()), before, "{by:?}: {:?}, {:?}", game.heard(), game.pressed_and_released());
        bridge.hold(false);
    }
    let _ = (MouseButton::Left, client);
}

/// The app's words on Pause, by whichever way and in whatever order they come: the latest is what holds.
#[test]
fn the_latest_of_the_app_s_words_holds_whichever_comes_last() {
    let (_game, bridge, _server, _client) = lab("words");
    let word = |revision, paused| Standing { revision, paused };
    let held = || bridge.paused() == Some(Paused::Held);
    for (told, holds) in [(word(4, true), true), (word(6, false), false), (word(5, true), false), (word(6, false), false), (word(7, true), true), (word(6, false), true)] {
        bridge.told(told);
        assert_eq!(held(), holds, "{told:?}");
    }
    // The key's answer, made before what was told meanwhile.
    let telling = Arc::downgrade(&bridge);
    bridge.set_pause(Arc::new(move || {
        let bridge = telling.upgrade().unwrap();
        // The press made it go on (8), and by then the person had paused it again in Settings (9).
        bridge.told(Standing { revision: 9, paused: true });
        Standing { revision: 8, paused: false }
    }));
    bridge.heard(Heard::Hotkey);
    assert!(held(), "paused since");
    // A press whose word is the latest, told before it is answered, as the app does.
    let telling = Arc::downgrade(&bridge);
    bridge.set_pause(Arc::new(move || {
        telling.upgrade().unwrap().told(Standing { revision: 10, paused: false });
        Standing { revision: 10, paused: false }
    }));
    bridge.heard(Heard::Hotkey);
    assert!(!held());
    // Whoever pauses, what is down is up before they are answered.
    let call = bridge.begin_call(Arc::default());
    bridge.main.held.order().press(Hold::OscButton("/input/MoveForward"), Instant::now() + Duration::from_secs(9));
    bridge.told(word(11, true));
    assert!(bridge.main.held.is_empty());
    assert!(bridge.its_turn(&bridge.main, &call, false).is_err());
    bridge.told(word(10, false));
    assert!(bridge.its_turn(&bridge.main, &call, false).is_err(), "an older word opens nothing");
    bridge.end_call();
}

/// A guard of a test's own: a program that says it is ready and then either keeps what it is told in a file, or waits for a
/// test to end it.
struct Stand {
    dir: PathBuf,
}

impl Stand {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-bridge-guard-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = "@echo off\r\necho ready\r\nif exist \"%~dp0healthy.txt\" findstr \"^\" > \"%~dp0told.txt\" & exit\r\nfor /l %%i in (0,0,1) do if exist \"%~dp0stop.txt\" (echo x> \"%~dp0ended.txt\" & exit)\r\n";
        std::fs::write(dir.join("guard.cmd"), script).unwrap();
        Self { dir }
    }

    fn exe(&self) -> PathBuf {
        self.dir.join("guard.cmd")
    }

    /// The one running ends.
    fn ends(&self) {
        std::fs::write(self.dir.join("stop.txt"), b"").unwrap();
        // It says so as it goes (on a busy computer it takes its time to look).
        let begun = Instant::now();
        while !self.dir.join("ended.txt").is_file() && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    /// The next one works, and keeps what it is told.
    fn next_works(&self) {
        std::fs::write(self.dir.join("healthy.txt"), b"").unwrap();
    }

    /// There is no next one.
    fn no_next(&self) {
        std::fs::remove_file(self.exe()).unwrap();
    }

    fn told(&self) -> String {
        std::fs::read_to_string(self.dir.join("told.txt")).unwrap_or_default()
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::write(self.dir.join("stop.txt"), b"");
        std::thread::sleep(Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn guarded(name: &str, stand: &Stand) -> (Arc<super::lab::LabGame>, Arc<Bridge>, orbiters_addon::front_door::Server, super::e2e::Client) {
    super::e2e::lab_guarded(name, stand.exe())
}

/// BRG-12: a guard that ended is not a guard: nothing is pressed while there is none, and it is said.
#[test]
fn brg12_nothing_is_pressed_without_a_guard() {
    let stand = Stand::new();
    let (game, bridge, _server, client) = guarded("brg12-none", &stand);
    arrive(&client);
    game.set_foreground(true);
    stand.no_next();
    stand.ends();
    for (tool, args) in [("walk", json!({ "direction": "forward", "seconds": 0.2 })), ("press", json!({ "input": "e" })), ("mouse", json!({ "action": "click", "x": 20, "y": 30 }))] {
        client.fails(tool, args, "input_guard_gone");
    }
    assert_eq!((game.last_value("/input/MoveForward"), game.pressed_and_released().len()), (None, 0));
    assert!(bridge.main.held.is_empty());
    // It ended since it was looked at: the line that does not reach it is enough.
    let hold = Hold::OscButton("/input/MoveForward");
    let order = bridge.main.held.order();
    let pressed = bridge.go_down(&order, &bridge.main, &hold, Instant::now() + Duration::from_secs(1), || panic!("sent")); // i18n: not shown
    assert_eq!(pressed.err().map(|f| f.code), Some("input_guard_gone"));
    assert!(bridge.main.held.is_empty());
    drop(order);
    bridge.stop_guard();
}

/// BRG-12: another takes its place, and knows what it has to.
#[test]
fn brg12_another_guard_takes_its_place_and_is_told() {
    let stand = Stand::new();
    let (game, bridge, _server, client) = guarded("brg12-next", &stand);
    arrive(&client);
    stand.next_works();
    stand.ends();
    client.tool("walk", json!({ "direction": "forward", "seconds": 0.2 })).expect("a guard again");
    assert_eq!(game.last_value("/input/MoveForward"), Some(0.0));
    bridge.stop_guard();
    let told = stand.told();
    for line in ["target 127.0.0.1:", "down osc-button /input/MoveForward @127.0.0.1:", "up osc-button /input/MoveForward @127.0.0.1:"] {
        assert!(told.contains(line), "{line} in {told}");
    }
}

/// BRG-12: one that ends while something is down: another is told of it at once, or what is down comes up and the call ends.
#[test]
fn brg12_a_guard_that_ends_while_something_is_down() {
    for works in [true, false] {
        let stand = Stand::new();
        let (game, bridge, _server, client) = guarded("brg12-while", &stand);
        arrive(&client);
        let port = client.port;
        let walking = std::thread::spawn(move || super::e2e::Client { port }.tool("walk", json!({ "direction": "forward", "seconds": 4 })));
        assert!(until(Duration::from_secs(2), || game.last_value("/input/MoveForward") == Some(1.0)));
        if works {
            stand.next_works();
        } else {
            stand.no_next();
        }
        stand.ends();
        if works {
            let walked = walking.join().unwrap();
            assert!(walked.is_ok(), "{walked:?}");
            bridge.stop_guard();
            let told = stand.told();
            assert!(told.contains("target 127.0.0.1:") && told.contains("down osc-button /input/MoveForward @127.0.0.1:"), "{told}");
        } else {
            assert!(until(Duration::from_millis(1500), || game.last_value("/input/MoveForward") == Some(0.0)), "nothing would bring it up if the app ended now");
            let walked = walking.join().unwrap();
            assert_eq!(walked.unwrap_err()["code"], "input_guard_gone");
            bridge.stop_guard();
        }
    }
}
