//! A developer's press on the cards over VRChat's desktop window ("Stop translating", the corner cards) that never touches
//! the computer's mouse: the window's dev feed (`ORBITERS_DEV_INPUT=<file>`, `crate::dev_input`) is read here too, for its
//! `press x y` lines (screen pixels; the window's feed skips them). The card window of this thread under that point gets a
//! press and, a frame later, a release, the pointer taken to be at that point meanwhile: what its window procedure fills
//! for a real mouse, so the card's own hit test and press run as for a person. Never set by the app.

use std::cell::RefCell;
use std::collections::VecDeque;

/// One press: where, and on which window (filled when it is taken).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    at: (i32, i32),
}

#[derive(Default)]
struct Feed {
    read: u64,
    partial: String,
    queue: VecDeque<Press>,
    /// The press under way: its window and point, released on the next frame.
    held: Option<(isize, (i32, i32))>,
    /// The point the pointer is taken to be at, this frame.
    cursor: Option<(i32, i32)>,
}

thread_local! {
    static FEED: RefCell<Feed> = RefCell::new(Feed::default());
}

/// The presses of one line; nothing for a line it does not know.
fn parse(line: &str) -> Option<Press> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["press", x, y, ..] => Some(Press { at: (x.parse::<f32>().ok()?.round() as i32, y.parse::<f32>().ok()?.round() as i32) }),
        _ => None,
    }
}

fn file() -> Option<&'static std::path::PathBuf> {
    static FILE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    FILE.get_or_init(|| std::env::var_os("ORBITERS_DEV_INPUT").filter(|_| orbiters_home::developer_switches()).map(std::path::PathBuf::from)).as_ref() // i18n: not shown (a developer's variable)
}

/// New whole lines of the feed since the last read.
fn read_lines(feed: &mut Feed, path: &std::path::Path) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return Vec::new() };
    if len < feed.read {
        feed.read = 0;
        feed.partial.clear();
    }
    let mut text = String::new();
    if f.seek(SeekFrom::Start(feed.read)).is_err() || f.read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    feed.read += text.len() as u64;
    feed.partial.push_str(&text);
    let Some(end) = feed.partial.rfind('\n') else { return Vec::new() };
    let whole: String = feed.partial.drain(..=end).collect();
    whole.lines().map(str::to_string).collect()
}

/// Once a frame, before the cards take their clicks: the release of last frame's press, or the next press, pushed as the
/// window procedure pushes a real one (`push(down, window)`); `window_at` finds this thread's card window under a point.
pub(super) fn step(push: impl Fn(bool, isize), window_at: impl Fn((i32, i32)) -> Option<isize>) {
    if let Some(path) = file() {
        step_in(path, push, window_at);
    }
}

fn step_in(path: &std::path::Path, push: impl Fn(bool, isize), window_at: impl Fn((i32, i32)) -> Option<isize>) {
    FEED.with(|f| {
        let mut f = f.borrow_mut();
        for line in read_lines(&mut f, path) {
            f.queue.extend(parse(&line));
        }
        if let Some((window, at)) = f.held.take() {
            push(false, window);
            f.cursor = Some(at);
            return;
        }
        f.cursor = None;
        while let Some(p) = f.queue.pop_front() {
            if let Some(window) = window_at(p.at) {
                push(true, window);
                f.held = Some((window, p.at));
                f.cursor = Some(p.at);
                log_info!("dev press at {:?} on a card window", p.at); // i18n: not shown (a log's line)
                return;
            }
            log_info!("dev press at {:?}: no card window there", p.at); // i18n: not shown (a log's line)
        }
    });
}

/// Where the pointer is taken to be this frame, while a dev press is under way.
pub(super) fn cursor() -> Option<(i32, i32)> {
    FEED.with(|f| f.borrow().cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_line_is_a_screen_point_and_other_lines_are_left_to_the_window() {
        assert_eq!(parse("press 1280 24"), Some(Press { at: (1280, 24) }));
        assert_eq!(parse("press 10.6 3.2"), Some(Press { at: (11, 3) }));
        assert_eq!(parse("click 100 200"), None, "the window's own line");
        assert_eq!(parse("press 5"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn a_press_goes_down_on_the_window_under_it_and_up_the_next_frame() {
        let dir = std::env::temp_dir().join(format!("orbiters-dev-press-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("feed.txt");
        std::fs::write(&path, "click 1 2\npress 50 60\npress 900 900\npress 1").unwrap();
        let pushed = RefCell::new(Vec::new());
        let push = |down, window| pushed.borrow_mut().push((down, window));
        let window_at = |p: (i32, i32)| (p.0 < 100).then_some(7isize);
        step_in(&path, push, window_at);
        assert_eq!(*pushed.borrow(), vec![(true, 7)], "down on the card under the point");
        assert_eq!(cursor(), Some((50, 60)));
        step_in(&path, push, window_at);
        assert_eq!(*pushed.borrow(), vec![(true, 7), (false, 7)], "up the next frame, the pointer still there");
        assert_eq!(cursor(), Some((50, 60)));
        step_in(&path, push, window_at);
        assert_eq!(pushed.borrow().len(), 2, "no card window at 900 900: nothing pressed");
        assert_eq!(cursor(), None);
        std::fs::write(&path, "click 1 2\npress 50 60\npress 900 900\npress 10 10\n").unwrap();
        step_in(&path, push, window_at);
        assert_eq!(pushed.borrow().last(), Some(&(true, 7)), "the half line, once whole, is a press");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
