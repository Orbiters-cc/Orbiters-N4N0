//! Whoever opened the setup sees something of it, whatever its graphics card does (batch 1318). The window is watched by a process of its own
//! that draws nothing: this same program with [`ARGUMENT`], told by the window's over a pipe how far that is. It goes at the first frame. A
//! window that hangs before it is ended, and one that ends in a crash is seen to: the setup is started again in the next [`Way`]. Never while
//! an update's files are being replaced.
//!
//! What went wrong is one line in the app's logs folder ([`LOG`]): the app, once it runs, says it in its own (`orbiters-desktop`, `no_window`).

use crate::{Args, Mode};
use orbiters_ui::at_work::Idle;
use orbiters_ui::first_window::{self, Notice};
use std::io::{BufRead as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const ARGUMENT: &str = "--watch";
const DRAWS: &str = "--draws";
/// The line about a window that did not come up, in `%LOCALAPPDATA%\Orbiters\logs`.
pub const LOG: &str = "setup.log";

/// How this setup shows itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Card,
    /// Drawn by Windows on the processor (WARP).
    Software,
    /// Windows' message boxes.
    Boxes,
}

impl Way {
    const WORDS: [(Way, &str); 3] = [(Way::Card, "card"), (Way::Software, "software"), (Way::Boxes, "boxes")];

    pub fn of(args: &[String]) -> Self {
        let word = args.iter().position(|a| a == DRAWS).and_then(|i| args.get(i + 1));
        Self::WORDS.iter().find(|(_, one)| word.is_some_and(|w| w == one)).map_or(Way::Card, |(way, _)| *way)
    }

    pub(crate) fn word(self) -> &'static str {
        Self::WORDS.iter().find(|(way, _)| *way == self).map_or("", |(_, word)| word)
    }

    pub(crate) fn next(self) -> Self {
        if self == Way::Card { Way::Software } else { Way::Boxes }
    }
}

/// `args`, to do the same in `way`.
pub(crate) fn again(args: &[String], way: Way) -> Vec<String> {
    let mut again: Vec<String> = args.to_vec();
    if let Some(at) = again.iter().position(|a| a == DRAWS) {
        again.drain(at..(at + 2).min(again.len()));
    }
    again.extend([DRAWS.to_string(), way.word().to_string()]);
    again
}

// The window's side.

enum To {
    /// The watcher is being started: what it is to hear meanwhile.
    Waits(Vec<String>),
    Hears(std::process::ChildStdin),
    Nobody,
}

static TO: Mutex<To> = Mutex::new(To::Nobody);
/// The watcher is there, or is not going to be.
static SETTLED: Condvar = Condvar::new();
/// The window has been on screen.
static SHOWS: AtomicBool = AtomicBool::new(false);

fn to() -> MutexGuard<'static, To> {
    TO.lock().unwrap_or_else(|p| p.into_inner())
}

/// Has this process watched until its window's first frame. `args`: its own. On a thread: what can go wrong waits for it with [`is_there`].
pub fn begin(args: &[String]) {
    *to() = To::Waits(Vec::new());
    let args = args.to_vec();
    let start = move || {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let started = std::env::current_exe().and_then(|me| {
            let mut cmd = Command::new(me);
            cmd.arg(ARGUMENT).arg(std::process::id().to_string()).args(args);
            cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
            orbiters_update::starts::when_free(orbiters_update::starts::FREE_WITHIN, || true, || cmd.spawn()).0
        });
        if let Err(e) = &started {
            crate::opening::note(&format!("nothing watches this window: {e}")); // i18n: not shown (a file for us)
        }
        let mut to = to();
        let To::Waits(said) = std::mem::replace(&mut *to, To::Nobody) else { return };
        match started.map(|mut child| child.stdin.take()) {
            Ok(Some(mut pipe)) => {
                if said.iter().all(|word| writeln!(pipe, "{word}").is_ok()) && !said.iter().any(|word| is_last(word)) {
                    *to = To::Hears(pipe);
                }
            }
            Ok(None) | Err(_) => {}
        }
        drop(to);
        SETTLED.notify_all();
    };
    if std::thread::Builder::new().name("setup-watched".into()).spawn(start).is_err() {
        *to() = To::Nobody;
    }
}

/// Waits `within` for the watcher to run by itself: a process that ends while Windows still makes another takes that one with it, and an
/// antivirus that looks at a program so large holds it there for seconds. Nothing that may end this process is done before. Whether it is there.
pub fn is_there(within: Duration) -> bool {
    matches!(&*SETTLED.wait_timeout_while(to(), within, |to| matches!(to, To::Waits(_))).unwrap_or_else(|p| p.into_inner()).0, To::Hears(_))
}

/// Whether somebody watches now. (Asked by a process that crashed: never waited for.)
pub fn hears() -> bool {
    TO.try_lock().is_ok_and(|to| matches!(&*to, To::Hears(_)))
}

/// Whether the window has been on screen.
pub fn shown() -> bool {
    SHOWS.load(Ordering::Acquire)
}

const SHOWN: &str = "shown";
const OVER: &str = "over";
const WORKS: &str = "works";
const WORKED: &str = "worked";
const FAILED: &str = "failed";

fn is_last(word: &str) -> bool {
    word == SHOWN || word == OVER
}

/// Tells the watcher `word`; nobody is told once it has gone.
fn say(word: &str) {
    let mut to = to();
    let hears = match &mut *to {
        To::Waits(said) => {
            said.push(word.to_string());
            return;
        }
        To::Hears(pipe) => writeln!(pipe, "{word}").is_ok(),
        To::Nobody => return,
    };
    if !hears || is_last(word) {
        *to = To::Nobody;
    }
}

/// A stage of the window's start (`vendor/egui-wgpu`'s, and this setup's own).
pub fn stage(stage: &str) {
    // (the graphics cards not used are let go of beside the start: it says nothing of how far that is)
    if stage != "let go" { // i18n: not shown (a stage of the start, for the log)
        say(stage);
    }
    if stage == SHOWN && !SHOWS.swap(true, Ordering::AcqRel) {
        crate::opening::note("its window is there"); // i18n: not shown (a file for us)
    }
}

/// This process goes on by itself now, or ends: it is watched no more.
pub fn over() {
    say(OVER);
}

/// The files are being replaced.
pub fn works() {
    say(WORKS);
}

pub fn worked(ok: bool) {
    say(if ok { WORKED } else { FAILED });
}

/// A development build's window made to go wrong: `ORBITERS_TEST_SETUP=<file>`, whose words are how (`hang`, `crash`) and how many windows do.
pub fn go_wrong() {
    let Some(file) = std::env::var_os("ORBITERS_TEST_SETUP").filter(|_| cfg!(debug_assertions)) else { return };
    let said = std::fs::read_to_string(&file).unwrap_or_default();
    let mut said = said.split_whitespace();
    let (Some(how), times) = (said.next(), said.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(1)) else { return };
    if times == 0 {
        return;
    }
    let _ = std::fs::write(&file, format!("{how} {}", times - 1));
    match how {
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
        "crash" => std::process::abort(),
        _ => {}
    }
}

// The watcher's side.

/// No window for this long: a word that it takes longer.
const LONG: Duration = Duration::from_secs(5);
/// A window that has not drawn after this long is not going to.
const COMES_WITHIN: Duration = Duration::from_secs(60);
/// The same of one drawn by a graphics card, which has another way after it: the longest wait for a driver that did come is 16 s (reports of
/// 2026-12), and 60689 sat before nothing for the whole minute.
const CARD_WITHIN: Duration = Duration::from_secs(30);
/// The same of one whose whole process did nothing for [`NOTHING_FOR`].
const STANDS_WITHIN: Duration = Duration::from_secs(15);
const NOTHING_FOR: Duration = Duration::from_secs(10);

fn hangs(way: Way, age: Duration, idle: Duration) -> bool {
    age >= if way == Way::Card { CARD_WITHIN } else { COMES_WITHIN } || age >= STANDS_WITHIN && idle >= NOTHING_FOR
}

/// How far the window's process is, by what it said.
#[derive(Debug, Default, PartialEq)]
struct Heard {
    /// The files are being replaced: it is not ended meanwhile.
    works: bool,
    worked: Option<bool>,
    stage: String,
}

impl Heard {
    /// Takes `word`; whether this watcher is done.
    fn takes(&mut self, word: &str) -> bool {
        match word {
            SHOWN | OVER => return true,
            WORKS => self.works = true,
            WORKED | FAILED => (self.works, self.worked) = (false, Some(word == WORKED)),
            stage => self.stage = stage.to_string(),
        }
        false
    }
}

/// `--watch <process> <its arguments>`.
pub fn run(args: &[String]) -> i32 {
    let Some(pid) = args.first().and_then(|a| a.parse::<u32>().ok()) else { return 1 };
    let args = &args[1..];
    let Some(process) = crate::system::Watched::open(pid) else { return 1 };
    let wanted = Args::parse(args.iter().cloned());
    let (tx, rx) = mpsc::channel();
    let hears = std::thread::Builder::new().name("setup-hears".into()).spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    if hears.is_err() {
        return 1;
    }
    let (begun, mut since) = (Instant::now(), Instant::now());
    let (mut heard, mut idle, mut quiet) = (Heard::default(), Idle::default(), Duration::ZERO);
    let mut notice: Option<Notice> = None;
    let mut told = false;
    let how = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(word) if heard.takes(&word) => return 0,
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break "ended", // i18n: not shown (the log)
            Err(RecvTimeoutError::Timeout) => {}
        }
        if heard.works {
            // Its own thread replaces the files, whatever the window does: the time to show itself begins after it.
            since = Instant::now();
            continue;
        }
        // One minimized before it drew has nothing to draw: it is brought back, and hangs no more than that.
        if begun.elapsed() > Duration::from_secs(1) && first_window::bring_back(pid) {
            since = Instant::now();
        }
        quiet = idle.of(pid, None);
        if hangs(Way::of(args), since.elapsed(), quiet) {
            break "hung"; // i18n: not shown (the log)
        }
        // (an update has said so itself)
        if !told && begun.elapsed() >= LONG && wanted.mode != Mode::Update {
            told = true;
            notice = crate::ui::opening_notice();
        }
    };
    // (its end is why its words ended: what it ended with says by whom, or of what)
    let code = if how == "ended" { process.code(Duration::from_secs(2)) } else { None }; // i18n: not shown (the log)
    process.end();
    drop(notice);
    // Windows ends every program as it shuts down: nothing went wrong, and nothing is opened again.
    if crate::system::windows_ends() {
        return 0;
    }
    let way = Way::of(args);
    let line = left(how, way, since.elapsed(), quiet, code, &heard);
    keep(wanted.mode, &line);
    if wanted.mode != Mode::Uninstall {
        crate::opening::begin("its watcher"); // i18n: not shown (a file for us)
        crate::opening::note(&format!("no window of process {pid}: {line}")); // i18n: not shown (a file for us)
    }
    if only_its_window_is_missing(wanted.mode, &heard) {
        if let Some(dir) = crate::install_dir(&wanted).filter(|_| wanted.relaunch) {
            crate::relaunch(&dir, wanted.hidden);
        }
        return 0;
    }
    let started = std::env::current_exe().and_then(|me| {
        let args = again(args, way.next());
        crate::system::launch(&me, &args.iter().map(String::as_str).collect::<Vec<_>>())
    });
    if let Err(e) = started {
        crate::system::message(&crate::opening::with_file(orbiters_i18n::tr!("The setup's window could not open: {error}", error = e)), false, true);
        return 1;
    }
    0
}

/// The update is done and only its window is missing, whether that hung or ended: the app opens. Done once more by another window, the update
/// would close the app that this one may have opened already.
fn only_its_window_is_missing(mode: Mode, heard: &Heard) -> bool {
    mode == Mode::Update && heard.worked == Some(true)
}

/// The line of a window that did not come up: how, drawn by what, how long after it began (after its files were replaced, if they were), how
/// long it had done nothing, what it ended with, what it had done of its work, and after which step.
fn left(how: &str, way: Way, age: Duration, quiet: Duration, code: Option<u32>, heard: &Heard) -> String {
    let code = code.map_or("-".to_string(), |code| format!("{code:#010x}"));
    let work = match heard.worked {
        Some(true) => WORKED,
        Some(false) => FAILED,
        None => "-",
    };
    let stage = if heard.stage.is_empty() { "main" } else { &heard.stage }; // i18n: not shown (the log)
    format!("{how} {} {} {} {code} {work} {stage}", way.word(), age.as_millis(), quiet.as_millis())
}

/// One line for the app to say later. Not for an uninstall: it leaves nothing.
fn keep(mode: Mode, line: &str) {
    if mode == Mode::Uninstall {
        return;
    }
    let Some(logs) = orbiters_update::local_data_dir().map(|d| d.join("Orbiters").join("logs")) else { return };
    let _ = std::fs::create_dir_all(&logs);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(logs.join(LOG)) {
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &[&str]) -> Vec<String> {
        all.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn each_way_is_followed_by_the_next_with_the_same_errand() {
        let first = args(&["--update", "--dir", "C:/x", "--relaunch"]);
        assert_eq!(Way::of(&first), Way::Card);
        let second = again(&first, Way::of(&first).next());
        assert_eq!(second, args(&["--update", "--dir", "C:/x", "--relaunch", "--draws", "software"]));
        let third = again(&second, Way::of(&second).next());
        assert_eq!((Way::of(&third), third.len()), (Way::Boxes, 6));
        let parsed = Args::parse(third);
        assert!(parsed.mode == Mode::Update && parsed.relaunch && parsed.dir.is_some());
        assert_eq!(Way::Boxes.next(), Way::Boxes);
    }

    /// 60640: a window that had ended, and nothing said of what; an update that was done was done again.
    #[test]
    fn a_window_that_ended_says_with_what_and_an_update_that_is_done_opens_the_app() {
        let mut heard = Heard::default();
        let ms = Duration::from_millis;
        assert_eq!(left("ended", Way::Card, ms(2084), ms(0), Some(0xC000_0005), &heard), "ended card 2084 0 0xc0000005 - main");
        assert!(!only_its_window_is_missing(Mode::Update, &heard), "nothing of it is done");
        for word in [WORKS, WORKED, "surface made"] {
            assert!(!heard.takes(word));
        }
        assert_eq!(left("hung", Way::Software, ms(15000), ms(11000), None, &heard), "hung software 15000 11000 - worked surface made");
        assert!(only_its_window_is_missing(Mode::Update, &heard) && !only_its_window_is_missing(Mode::Install, &heard), "an install's last page is still to be seen");
        heard.takes(FAILED);
        assert!(!only_its_window_is_missing(Mode::Update, &heard));
    }

    /// The code is the process's own, and one that is there has none.
    #[test]
    fn a_watched_process_says_what_it_ended_with() {
        use std::os::windows::process::CommandExt as _;
        let mut child = Command::new("cmd.exe").args(["/d", "/q", "/c", "set /p x= & exit 77"]).creation_flags(0x0800_0000).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let watched = crate::system::Watched::open(child.id()).unwrap();
        assert_eq!(watched.code(Duration::ZERO), None, "it waits for its input");
        drop(child.stdin.take());
        assert_eq!(watched.code(Duration::from_secs(20)), Some(77));
        let _ = child.wait();
    }

    #[test]
    fn an_update_at_work_is_never_cut_and_a_slow_window_is_waited_for() {
        let mut heard = Heard::default();
        assert!(!heard.takes("device") && !heard.takes(WORKS) && heard.works, "its files are being replaced");
        assert!(!heard.takes(WORKED));
        assert_eq!(heard, Heard { works: false, worked: Some(true), stage: "device".into() });
        assert!(heard.takes(SHOWN) && Heard::default().takes(OVER));
        let s = Duration::from_secs;
        for way in [Way::Card, Way::Software] {
            assert!(!hangs(way, s(14), s(14)) && hangs(way, s(15), s(10)) && !hangs(way, s(29), s(9)) && hangs(way, s(60), s(0)));
        }
        assert!(hangs(Way::Card, s(30), s(0)) && !hangs(Way::Software, s(59), s(9)), "one drawn by a graphics card has another way after it");
    }
}
