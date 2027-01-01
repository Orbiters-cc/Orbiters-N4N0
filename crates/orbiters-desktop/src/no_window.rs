//! What the person sees when the window they asked for takes long, or does not come at all (batch 1318): the app was opened, nothing came,
//! and nothing said why (45 reports in four weeks). All of it is Windows' own drawing: a graphics card that fails is the reason to be here.
//!
//! - [`Sign`]: after [`LONG`] without a window, a small notice that it is being opened. It takes neither the keyboard nor the screen of a game.
//! - [`ask`]: no window came in any of the ways there are (`service/window_watch.rs`), or the app itself could not start: a message box says
//!   what to do, and tries again when it is told to or when the app is opened once more. While something fills the screen, a notification says it, and the message box comes after it.

use orbiters_i18n::tr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Without a window for this long, a sign of life.
const LONG: Duration = Duration::from_secs(5);

/// What did not come.
#[derive(Clone, Debug)]
pub enum Case {
    /// The window, in every way there is.
    Window,
    /// The same: Windows does not let its program run.
    Blocked,
    /// The app: what stopped it, when it said so.
    App(Option<String>),
}

impl Case {
    fn what(&self) -> &'static str {
        match self {
            Case::Window | Case::Blocked => tr("The window of Orbiters - N4N0 could not open."),
            Case::App(_) => tr("Orbiters - N4N0 could not start."),
        }
    }

    fn what_to_do(&self) -> &'static str {
        match self {
            Case::Window => tr("Restart this computer. If it happens again, update the driver of your graphics card."),
            Case::Blocked => tr("Smart App Control, or a policy of this computer, stopped it. Whoever manages this computer can allow it."),
            Case::App(_) => tr("Restart this computer. If it happens again, install Orbiters - N4N0 again: your captures and settings stay."),
        }
    }

    /// The message box's text.
    fn asked(&self) -> String {
        let mut said = vec![self.what().to_string()];
        if let Case::App(Some(why)) = self {
            said.push(why.clone());
        }
        said.extend([self.what_to_do().to_string(), tr("Try again now?").to_string()]);
        said.join("\n\n")
    }
}

/// A test's app (its own folders) speaks up only where nobody is: never on the desktop of whoever sits at this computer, and without the sound
/// Windows plays with a message box.
fn may_speak() -> bool {
    #[cfg(windows)]
    return !crate::children::sandboxed() || win::desktop().is_some_and(|name| name != "Default") && orbiters_ui::no_beep::silence(); // i18n: not shown (a name of Windows')
    #[cfg(not(windows))]
    !crate::children::sandboxed()
}

/// Somebody may be looking at where this process shows its windows: a test's are on a desktop nobody sees, and may come before the others.
#[cfg(windows)]
pub fn is_looked_at() -> bool {
    win::desktop().is_none_or(|name| name == "Default") // i18n: not shown (a name of Windows')
}

/// Something fills the person's screen: nothing is put over it. (A test's app is not on that screen, `may_speak`.)
fn in_the_way() -> bool {
    !crate::children::sandboxed() && crate::away::full_screen()
}

/// Says that `case` happened and what to do; whether to try again now. Until it is answered, or `opened_again` (the app was opened once
/// more: that is an answer too) or `leaves` (the app ends). Never two at once.
pub fn ask(case: &Case, opened_again: impl Fn() -> bool, leaves: impl Fn() -> bool) -> bool {
    static ASKS: AtomicBool = AtomicBool::new(false);
    if !may_speak() || ASKS.swap(true, Ordering::AcqRel) {
        return false;
    }
    let again = asked(case, opened_again, leaves);
    ASKS.store(false, Ordering::Release);
    again
}

fn asked(case: &Case, opened_again: impl Fn() -> bool, leaves: impl Fn() -> bool) -> bool {
    if in_the_way() {
        // Windows shows no banner over a game: it is in its list. So the message comes too, once the screen is free.
        crate::system_notice::told("no window", case.what(), case.what_to_do()); // i18n: not shown (the log)
        if let Some(again) = until_free(in_the_way, &opened_again, &leaves, Duration::from_secs(2)) {
            return again;
        }
    }
    #[cfg(windows)]
    return win::ask(&case.asked(), opened_again, leaves);
    #[cfg(not(windows))]
    {
        crate::system_notice::told("no window", case.what(), case.what_to_do()); // i18n: not shown (the log)
        false
    }
}

/// Waits until nothing is in the way for two looks in a row, `apart` from each other (between two games, or a film's end): none. What answered
/// meanwhile, otherwise.
fn until_free(in_the_way: impl Fn() -> bool, opened_again: impl Fn() -> bool, leaves: impl Fn() -> bool, apart: Duration) -> Option<bool> {
    let mut free = 0;
    while free < 2 {
        if leaves() {
            return Some(false);
        }
        if opened_again() {
            return Some(true);
        }
        std::thread::sleep(apart);
        free = if in_the_way() { 0 } else { free + 1 };
    }
    None
}

/// The app was opened by the person and ended before it was there, on `why`: says so, and starts it again when told to.
pub fn the_app_did_not_start(why: Option<String>) {
    // (a test's app that refuses to start is waited for by whoever started it)
    if crate::children::sandboxed_service().is_some() && !crate::window_up::may_go_wrong() {
        return;
    }
    crate::language::follow(&orbiters_core::settings::Settings::load());
    // (behind a game this process waits for it, and not for good)
    let begun = std::time::Instant::now();
    if !ask(&Case::App(why), || false, || in_the_way() && begun.elapsed() > Duration::from_secs(1800)) {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    use orbiters_core::app_log::OrLog as _;
    std::env::current_exe().and_then(|exe| crate::relaunch::start_detached(&exe, &args)).or_log("the app could not start again"); // i18n: not shown (the log)
}

/// The setup's windows that did not come up (`orbiters-setup`, `watch`: a line each), said in this app's log, and gone.
#[cfg(windows)]
pub fn what_the_setup_left() {
    let file = orbiters_core::paths::logs_dir().join("setup.log");
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    for left in text.lines().take(6).filter_map(Left::of) {
        orbiters_core::log_warn!(
            "the setup's window drawn by {way} {how} {after} ms after it was opened, after {stage}; nothing of its process ran for {idle} ms; it ended with {code}, its files {work}", // i18n: not shown (the log)
            way = left.way, how = left.how, after = left.after, stage = left.stage, idle = left.idle, code = ended_with(left.code), work = left.work
        );
    }
}

/// A process's exit code as the log says it.
#[cfg_attr(not(windows), allow(dead_code))]
fn ended_with(code: Option<u32>) -> orbiters_core::app_log::Word {
    orbiters_core::app_log::Word(match code {
        None => "no code of its own", // i18n: not shown (the log)
        Some(0) => "code 0", // i18n: not shown (the log)
        Some(1) => "code 1 (ended from outside, or a failure it saw itself)", // i18n: not shown (the log)
        Some(101) => "code 101 (a panic)", // i18n: not shown (the log)
        Some(0xC000_0005) => "0xC0000005 (an access violation)", // i18n: not shown (the log)
        Some(0xC000_0409) => "0xC0000409 (it ended itself on a fault)", // i18n: not shown (the log)
        Some(0xC000_00FD) => "0xC00000FD (its stack was full)", // i18n: not shown (the log)
        Some(0xC000_0374) => "0xC0000374 (its memory was damaged)", // i18n: not shown (the log)
        Some(0xC000_0135 | 0xC000_0139 | 0xC000_0142) => "a library it needs not there or not starting", // i18n: not shown (the log)
        Some(0x4001_0004 | 0xC000_013A) => "the word of Windows ending it", // i18n: not shown (the log)
        Some(0xC000_0000..=0xCFFF_FFFF) => "another fault of Windows' list", // i18n: not shown (the log)
        Some(_) => "another code", // i18n: not shown (the log)
    })
}

/// A line the setup left, in words of the log's own only.
#[cfg_attr(not(windows), allow(dead_code))]
struct Left {
    how: orbiters_core::app_log::Word,
    way: orbiters_core::app_log::Word,
    after: u64,
    idle: u64,
    /// What it ended with; none of one that was ended by the setup itself.
    code: Option<u32>,
    /// What had become of the files it replaces.
    work: orbiters_core::app_log::Word,
    stage: orbiters_core::app_log::Word,
}

impl Left {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn of(line: &str) -> Option<Self> {
        use orbiters_core::app_log::Word;
        let mut words = line.splitn(7, ' ');
        let how = match words.next()? {
            "hung" => Word("hung"), // i18n: not shown (the log)
            "ended" => Word("ended by itself"), // i18n: not shown (the log)
            _ => return None,
        };
        let way = Word(match words.next()? {
            "software" => "Windows itself", // i18n: not shown (the log)
            _ => "a graphics card", // i18n: not shown (the log)
        });
        let (after, idle) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        let code = words.next().and_then(|code| u32::from_str_radix(code.strip_prefix("0x")?, 16).ok());
        let work = Word(match words.next() {
            Some("worked") => "replaced", // i18n: not shown (the log)
            Some("failed") => "not replaced, on a failure", // i18n: not shown (the log)
            _ => "not replaced yet", // i18n: not shown (the log)
        });
        Some(Self { how, way, after, idle, code, work, stage: crate::window_up::stage_word(words.next().unwrap_or_default()) })
    }
}

/// The sign of life of one opening: gone when it is dropped.
#[derive(Default)]
pub struct Sign {
    given: bool,
    /// Something filled the screen, and that is in the log.
    #[cfg(windows)]
    kept_back: bool,
    #[cfg(windows)]
    notice: Option<orbiters_ui::first_window::Notice>,
    #[cfg(windows)]
    looked: Duration,
}

impl Sign {
    /// The window was asked for `waited` ago and is not up. `seen`: the person sees one that has something in it.
    pub fn follow(&mut self, waited: Duration, seen: impl FnOnce() -> bool) {
        #[cfg(windows)]
        {
            if self.given || waited < LONG.max(self.looked) {
                return;
            }
            self.looked = waited + Duration::from_secs(1);
            if seen() || !may_speak() {
                return;
            }
            if in_the_way() {
                if !std::mem::replace(&mut self.kept_back, true) {
                    orbiters_core::log_info!("no window after {ms} ms, and no notice of it: something fills the screen", ms = waited.as_millis() as u64); // i18n: not shown (the log)
                }
                return;
            }
            self.given = true;
            let text = tr("Orbiters - N4N0 is opening. This takes longer than usual.");
            self.notice = notice("Orbiters - N4N0", text, [560.0, 170.0], true);
            orbiters_core::log_info!("no window after {ms} ms: a notice says that it is being opened", ms = waited.as_millis() as u64); // i18n: not shown (the log)
        }
        #[cfg(not(windows))]
        let _ = (waited, seen, self.given, LONG);
    }
}

/// `text` in a small window of Windows' own drawing, in the app's colours and language.
#[cfg(windows)]
pub fn notice(title: &str, text: &str, size: [f32; 2], aside: bool) -> Option<orbiters_ui::first_window::Notice> {
    use orbiters_ui::first_window::{Notice, Said};
    let look = orbiters_ui::look::Tokens::of(&crate::appearance::look(&orbiters_core::settings::Settings::load().appearance));
    Notice::show(Said { title: title.into(), text: text.into(), size, ground: look.ink_950, words: look.fg, accent: look.accent, aside })
}

#[cfg(windows)]
mod win {
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::{w, BOOL, HSTRING};
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
    use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, SetThreadDesktop, HDESK, UOI_NAME};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, MessageBoxW, PostMessageW, IDCANCEL, IDRETRY, MB_ICONWARNING, MB_RETRYCANCEL, MB_SETFOREGROUND, WM_COMMAND,
    };

    /// The name of the desktop this process is on (the person's is "Default").
    pub fn desktop() -> Option<String> {
        let mut name = [0u16; 128];
        // SAFETY: the calling thread's own desktop, a handle nobody closes; a query into this frame's buffer.
        unsafe {
            let desktop = GetThreadDesktop(GetCurrentThreadId()).ok()?;
            GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None).ok()?;
        }
        Some(String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]))
    }

    /// Windows' message box with `text`, on a thread of its own: whether to try again.
    pub fn ask(text: &str, opened_again: impl Fn() -> bool, leaves: impl Fn() -> bool) -> bool {
        let text = HSTRING::from(text);
        let (tx, rx) = mpsc::channel();
        // SAFETY: a query of the calling thread.
        let here = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.map_or(0, |desktop| desktop.0 as usize);
        let asks = move || {
            // SAFETY: a plain call; the texts outlive it.
            unsafe {
                // (a new thread is on its process's desktop, which is not that of whoever asks in a test)
                let _ = SetThreadDesktop(HDESK(here as *mut _));
                let _ = tx.send(Err(GetCurrentThreadId()));
                let answer = MessageBoxW(None, &text, w!("Orbiters - N4N0"), MB_RETRYCANCEL | MB_ICONWARNING | MB_SETFOREGROUND);
                let _ = tx.send(Ok(answer == IDRETRY));
            }
        };
        if std::thread::Builder::new().name("no-window".into()).spawn(asks).is_err() {
            return false;
        }
        let Ok(Err(thread)) = rx.recv() else { return false };
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(again)) => return again,
                Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                _ => {}
            }
            // (the box says so itself, and is gone)
            if opened_again() {
                press(thread, IDRETRY.0);
            } else if leaves() {
                press(thread, IDCANCEL.0);
            }
        }
    }

    /// Presses the button `id` of the message box of `thread`.
    fn press(thread: u32, id: i32) {
        unsafe extern "system" fn each(hwnd: HWND, id: LPARAM) -> BOOL {
            // SAFETY: a message to a window of ours.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(id.0 as usize), LPARAM(0)) };
            true.into()
        }
        // SAFETY: the callback only posts.
        let _ = unsafe { EnumThreadWindows(thread, Some(each), LPARAM(id as isize)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_says_what_happened_why_when_it_is_known_and_what_to_do() {
        let window = Case::Window.asked();
        assert!(window.starts_with("The window of Orbiters - N4N0 could not open.\n\nRestart this computer."), "{window}");
        assert!(window.ends_with("Try again now?"));
        let app = Case::App(Some("no room (os error 112)".into())).asked();
        assert_eq!(app.split("\n\n").nth(1), Some("no room (os error 112)"));
        assert_eq!(Case::App(None).asked().split("\n\n").count(), 3);
    }

    #[test]
    fn what_the_setup_left_is_said_in_words_of_the_log() {
        let left = Left::of("hung card 15230 11004 - worked surface made").unwrap();
        assert_eq!((left.how.0, left.way.0, left.after, left.idle, left.stage.0), ("hung", "a graphics card", 15230, 11004, "surface made"));
        assert_eq!((left.code, left.work.0), (None, "replaced"));
        let left = Left::of("ended card 2084 0 0xc0000005 - pipelines").unwrap();
        assert_eq!((left.code, left.work.0, left.stage.0), (Some(0xC000_0005), "not replaced yet", "pipelines"));
        assert_eq!(ended_with(left.code).0, "0xC0000005 (an access violation)");
        assert_eq!(Left::of("ended software 40 0 - - C:/Users/somebody").unwrap().stage.0, "another step", "nothing else of the file is said");
        assert!(Left::of("anything else").is_none() && Left::of("hung card soon 3 x").is_none() && Left::of("").is_none());
    }

    /// A notification behind a game is seen by nobody: the message is there once the game is over.
    #[test]
    fn behind_a_game_the_message_waits_for_its_end() {
        use std::cell::Cell;
        let looks = Cell::new(0);
        // A game, a moment between two, the second one, and its end.
        let in_the_way = || {
            looks.set(looks.get() + 1);
            [true, true, false, true, false, false][looks.get() - 1]
        };
        assert_eq!(until_free(in_the_way, || false, || false, Duration::ZERO), None);
        assert_eq!(looks.get(), 6);
        assert_eq!(until_free(|| true, || true, || false, Duration::ZERO), Some(true), "opened again meanwhile");
        assert_eq!(until_free(|| true, || false, || true, Duration::ZERO), Some(false), "the app ends");
    }

    /// The box is closed by what answers it from outside too: the app opened again, or its end.
    #[cfg(windows)]
    #[test]
    fn a_box_is_answered_by_opening_the_app_again_and_leaves_with_it() {
        crate::test_desktop::on_its_own("no-window", || {
            assert_ne!(win::desktop().as_deref(), Some("Default"), "never on the desktop of whoever sits here");
            assert!(may_speak() && orbiters_ui::no_beep::silence(), "and without a sound");
            let begun = std::time::Instant::now();
            let due = move || begun.elapsed() > Duration::from_millis(700);
            assert!(win::ask("again", due, || false), "opened once more: that is trying again");
            assert!(begun.elapsed() > Duration::from_millis(700), "the box stood until then");
            assert!(!win::ask("over", || false, || true), "the app ends");
            assert_eq!(orbiters_ui::no_beep::held(), 2, "the sound of each was held back");
        });
    }
}
