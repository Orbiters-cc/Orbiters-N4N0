//! A developer's hand on the window that never touches the computer's mouse or keyboard: `ORBITERS_DEV_INPUT=<file>`
//! makes the window read the lines appended to that file and feed them to egui as its pointer and keys, one line a frame,
//! through the same raw input a real mouse fills. Every widget, drag and shortcut then runs exactly as for a person at the
//! window (hit tests, press and release frames, Shift), while the person at the computer keeps their own cursor: a test
//! window on someone's screen can be driven without sending input to their desktop. Never set by the app.
//!
//! Lines (positions in the window's points): `move x y`, `down x y [right]`, `up x y [right]`, `click x y [right]`
//! (down, a frame, up), `tap x y [right]` (down and up in one frame, as a laser's or a remote desktop's press arrives), `drag x0 y0 x1 y1 [right] [frames]` (pressed at the start, moved in `frames` steps, released
//! at the end), `wheel x y dy` (the wheel turned over a point, `dy` points down when negative), `shift on|off`,
//! `key esc|enter|tab|space|backspace`, `text <words>` (typed into the field with the focus, the rest of the line as it
//! is), `wait <ms>`, `gone` (the pointer leaves the window).

use orbiters_core::locks::*;
use egui::{pos2, Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const VARIABLE: &str = "ORBITERS_DEV_INPUT"; // i18n: not shown (a developer's variable)
/// How often the window wakes to read the file again.
const POLL: Duration = Duration::from_millis(40);

/// One frame's input.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Move(Pos2),
    Button(Pos2, PointerButton, bool),
    Tap(Pos2, PointerButton),
    Wheel(f32),
    Shift(bool),
    Key(Key),
    Text(String),
    Wait(f64),
    Gone,
}

#[derive(Default)]
struct Feed {
    read: u64,
    partial: String,
    queue: VecDeque<Step>,
    wait_until: Option<f64>,
    modifiers: Modifiers,
}

fn file() -> Option<&'static PathBuf> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    // Never in the release build people run (Astra 1214): a development build or a harness's sandboxed process only.
    FILE.get_or_init(|| std::env::var_os(VARIABLE).filter(|_| orbiters_home::developer_switches()).map(PathBuf::from)).as_ref()
}

fn feed() -> &'static Mutex<Feed> {
    static FEED: OnceLock<Mutex<Feed>> = OnceLock::new();
    FEED.get_or_init(Default::default)
}

fn num(s: Option<&str>) -> Option<f32> {
    s?.trim().parse::<f32>().ok()
}

/// The steps of one line; nothing for a line it does not know.
fn parse(line: &str) -> Vec<Step> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let right = words.contains(&"right");
    let button = if right { PointerButton::Secondary } else { PointerButton::Primary };
    let at = |i: usize| Some(pos2(num(words.get(i).copied())?, num(words.get(i + 1).copied())?));
    match words.first().copied() {
        Some("move") => at(1).map(|p| vec![Step::Move(p)]).unwrap_or_default(),
        Some("down") => at(1).map(|p| vec![Step::Move(p), Step::Button(p, button, true)]).unwrap_or_default(),
        Some("up") => at(1).map(|p| vec![Step::Move(p), Step::Button(p, button, false)]).unwrap_or_default(),
        Some("click") => at(1).map(|p| vec![Step::Move(p), Step::Button(p, button, true), Step::Move(p), Step::Button(p, button, false)]).unwrap_or_default(),
        Some("tap") => at(1).map(|p| vec![Step::Move(p), Step::Tap(p, button)]).unwrap_or_default(),
        Some("drag") => {
            let (Some(a), Some(b)) = (at(1), at(3)) else { return Vec::new() };
            let frames = words.iter().skip(5).find_map(|w| w.parse::<usize>().ok()).unwrap_or(20).max(1);
            let mut steps = vec![Step::Move(a), Step::Button(a, button, true)];
            steps.extend((1..=frames).map(|i| Step::Move(a + (b - a) * (i as f32 / frames as f32))));
            steps.push(Step::Button(b, button, false));
            steps
        }
        Some("wheel") => match (at(1), num(words.get(3).copied())) {
            (Some(p), Some(dy)) => vec![Step::Move(p), Step::Wheel(dy)],
            _ => Vec::new(),
        },
        Some("shift") => vec![Step::Shift(words.get(1) != Some(&"off"))],
        Some("key") => match words.get(1).copied() {
            Some("esc") => vec![Step::Key(Key::Escape)],
            Some("enter") => vec![Step::Key(Key::Enter)],
            Some("tab") => vec![Step::Key(Key::Tab)],
            Some("space") => vec![Step::Key(Key::Space)],
            Some("backspace") => vec![Step::Key(Key::Backspace)],
            _ => Vec::new(),
        },
        Some("text") => line.trim_start().strip_prefix("text ").map(|t| vec![Step::Text(t.to_string())]).unwrap_or_default(),
        Some("wait") => num(words.get(1).copied()).map(|ms| vec![Step::Wait(ms as f64 / 1000.0)]).unwrap_or_default(),
        Some("gone") => vec![Step::Gone],
        _ => Vec::new(),
    }
}

/// The whole lines appended since the last read (a line still being written waits for its end).
fn read_new(f: &mut Feed, path: &PathBuf) {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len < f.read {
        // The file was started again.
        f.read = 0;
        f.partial.clear();
    }
    if len == f.read || file.seek(SeekFrom::Start(f.read)).is_err() {
        return;
    }
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return;
    }
    f.read += text.len() as u64;
    f.partial.push_str(&text);
    while let Some(end) = f.partial.find('\n') {
        let line: String = f.partial.drain(..=end).collect();
        f.queue.extend(parse(line.trim()));
    }
}

/// Each frame, before egui reads its input: the next queued step joins it.
pub fn raw_input(ctx: &egui::Context, raw: &mut RawInput) {
    let Some(path) = file() else { return };
    // A repaint asked for from here can be dropped when the frame begins, and an idle window then never reads the lines
    // written later: a thread of its own keeps the frames coming while there is something new in it.
    static AWAKE: OnceLock<()> = OnceLock::new();
    AWAKE.get_or_init(|| {
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("dev-input".into()).spawn(move || {
            let (mut len, mut grew) = (0, std::time::Instant::now());
            loop {
                std::thread::sleep(POLL);
                let now = std::fs::metadata(path).map_or(0, |m| m.len());
                if now != len {
                    (len, grew) = (now, std::time::Instant::now());
                }
                // Not once it is all played: the window can then come to rest as a person's does (the signed-in bench).
                if grew.elapsed() < Duration::from_secs(10) {
                    ctx.request_repaint();
                }
            }
        });
    });
    let mut f = feed().locked();
    read_new(&mut f, path);
    let now = raw.time.unwrap_or(0.0);
    if f.wait_until.is_some_and(|t| now < t) {
        return;
    }
    f.wait_until = None;
    if let Some(step) = f.queue.pop_front() {
        let modifiers = f.modifiers;
        match step {
            Step::Move(p) => raw.events.push(Event::PointerMoved(p)),
            Step::Button(pos, button, pressed) => raw.events.push(Event::PointerButton { pos, button, pressed, modifiers }),
            Step::Tap(pos, button) => {
                raw.events.extend([true, false].map(|pressed| Event::PointerButton { pos, button, pressed, modifiers }));
            }
            Step::Wheel(dy) => raw.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                modifiers,
                source: egui::MouseWheelSource::Wheel,
            }),
            Step::Shift(on) => {
                f.modifiers.shift = on;
                raw.events.push(Event::ModifiersChanged(f.modifiers));
            }
            Step::Key(key) => {
                raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                raw.events.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers });
            }
            Step::Text(t) => raw.events.push(Event::Text(t)),
            Step::Wait(s) => f.wait_until = Some(now + s),
            Step::Gone => raw.events.push(Event::PointerGone),
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_presses_moves_in_frames_and_lets_go_where_it_ends() {
        let steps = parse("drag 10 20 30 60 right 4");
        assert_eq!(steps.first(), Some(&Step::Move(pos2(10.0, 20.0))));
        assert_eq!(steps.get(1), Some(&Step::Button(pos2(10.0, 20.0), PointerButton::Secondary, true)));
        assert_eq!(steps.get(3), Some(&Step::Move(pos2(20.0, 40.0))));
        assert_eq!(steps.last(), Some(&Step::Button(pos2(30.0, 60.0), PointerButton::Secondary, false)));
        assert_eq!(steps.len(), 2 + 4 + 1);
    }

    #[test]
    fn a_click_is_a_press_and_a_release_in_separate_frames() {
        let steps = parse("click 5 6");
        assert_eq!(steps.len(), 4);
        assert!(matches!(steps[1], Step::Button(_, PointerButton::Primary, true)));
        assert!(matches!(steps[3], Step::Button(_, PointerButton::Primary, false)));
        assert_eq!(parse("tap 5 6 right"), vec![Step::Move(pos2(5.0, 6.0)), Step::Tap(pos2(5.0, 6.0), PointerButton::Secondary)]);
    }

    #[test]
    fn keys_shift_waits_and_unknown_lines() {
        assert_eq!(parse("key esc"), vec![Step::Key(Key::Escape)]);
        assert_eq!(parse("shift on"), vec![Step::Shift(true)]);
        assert_eq!(parse("shift off"), vec![Step::Shift(false)]);
        assert_eq!(parse("wait 250"), vec![Step::Wait(0.25)]);
        assert_eq!(parse("wheel 3 4 -120"), vec![Step::Move(pos2(3.0, 4.0)), Step::Wheel(-120.0)]);
        assert_eq!(parse("text Friday  walk"), vec![Step::Text("Friday  walk".into())]);
        assert_eq!(parse("key backspace"), vec![Step::Key(Key::Backspace)]);
        assert!(parse("fly 1 2").is_empty());
        assert!(parse("move 1").is_empty());
    }
}
