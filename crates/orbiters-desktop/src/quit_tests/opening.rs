//! Opening the app again always gives a window (batch 1277; production 59732, 59783, 59778): the whole app of this build in a sandbox, its
//! window made to go wrong once (`window_up::test_word`), and the app opened again as a second launch does. Another window has to be up.
//!
//! Run as the rest of `quit_tests`, from a desktop nobody looks at: `py scripts/on-hidden-desktop.py cargo test -p orbiters-desktop --lib
//! quit_tests::opening -- --ignored --test-threads=6`.

use super::*;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SetWindowPos, ShowWindowAsync, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE, WM_CLOSE};

/// The window's process of `run`, if there is one.
fn window(run: &Run) -> Option<u32> {
    tree(run.service.id()).into_iter().find(|(_, c)| c.contains("--window")).map(|(pid, _)| pid)
}

/// The app's window of process `pid`: visible, and as large as one.
fn hwnd(pid: u32) -> Option<HWND> {
    use windows::core::BOOL;
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: queries of a window Windows handed over; `found` is the caller's, alive for the enumeration.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, Option<HWND>));
            let (mut owner, mut rect) = (0, Default::default());
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            let large = GetWindowRect(hwnd, &mut rect).is_ok() && rect.right - rect.left > 300;
            if owner == found.0 && IsWindowVisible(hwnd).as_bool() && (large || IsIconic(hwnd).as_bool()) {
                found.1 = Some(hwnd);
            }
        }
        true.into()
    }
    let mut found = (pid, None);
    // SAFETY: the callback writes only into `found` while this call runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found.1
}

/// Windows' message box of process `pid`, and what it says.
fn message_box(pid: u32) -> Option<(HWND, String)> {
    use windows::core::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetDlgItem, GetWindowTextW};
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: queries of a window Windows handed over; `found` is the caller's, alive for the enumeration.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, Option<(HWND, String)>));
            let (mut owner, mut class, mut text) = (0, [0u16; 16], [0u16; 600]);
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            let n = GetClassNameW(hwnd, &mut class) as usize;
            if owner == found.0 && String::from_utf16_lossy(&class[..n]) == "#32770" && IsWindowVisible(hwnd).as_bool() {
                // (0xFFFF: the text of a message box)
                let n = GetDlgItem(Some(hwnd), 0xFFFF).map_or(0, |text_of| GetWindowTextW(text_of, &mut text));
                found.1 = Some((hwnd, String::from_utf16_lossy(&text[..n.max(0) as usize])));
            }
        }
        true.into()
    }
    let mut found = (pid, None);
    // SAFETY: the callback writes only into `found` while this call runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found.1
}

/// Presses the button `id` of a message box.
fn press(message: HWND, id: i32) {
    use windows::Win32::UI::WindowsAndMessaging::WM_COMMAND;
    // SAFETY: posted to a window of the process this test started.
    unsafe { PostMessageW(Some(message), WM_COMMAND, WPARAM(id as usize), LPARAM(0)).unwrap() };
}

fn word(run: &Run, word: &str) {
    std::fs::write(run.root.join("window-word"), word).unwrap();
}

/// The app with nothing but its tray.
fn started() -> Run {
    let run = Run::start(Layout::Dev, None);
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {:?}\n{}", tree(run.service.id()), log(&run));
    run
}

/// The app with its window up: its process.
fn opened(run: &Run) -> u32 {
    run.ask("--show");
    assert!(until(Duration::from_secs(60), || window(run).and_then(hwnd).is_some()), "the window opens: {:?}", tree(run.service.id()));
    // Its first frames, and what the service asked of it answered.
    std::thread::sleep(Duration::from_secs(4));
    window(run).unwrap()
}

/// Another window than `old` is up within `limit` of now, `old` is gone, and the new one stays.
fn another_comes(run: &Run, old: Option<u32>, limit: Duration) -> Duration {
    let asked = Instant::now();
    let new = || window(run).filter(|pid| Some(*pid) != old && hwnd(*pid).is_some());
    assert!(until(limit, || new().is_some()), "no other window after {:?}: {:?}\n{}", asked.elapsed(), tree(run.service.id()), log(run));
    let took = asked.elapsed();
    let pid = new().unwrap();
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(window(run), Some(pid), "it stays, alone: {}", log(run));
    assert!(old.is_none_or(|old| !tree(old).contains_key(&old)), "the first one is gone");
    eprintln!("another window {took:?} after the app was opened again");
    took
}

/// Its own thread waits for what does not come (a graphics driver).
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_that_hangs_is_replaced() {
    let run = started();
    let old = opened(&run);
    word(&run, "turn");
    run.ask("--show");
    another_comes(&run, Some(old), Duration::from_secs(30));
    assert!(log(&run).contains("did not come up: its own thread waits for something that does not come"), "{}", log(&run));
}

/// Nothing of its process runs any more. Needs no switch in the program: an earlier version can be shown to leave the person with nothing.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_whose_whole_process_stands_still_is_replaced() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSuspendProcess(process: HANDLE) -> i32;
    }
    let run = started();
    let old = opened(&run);
    // SAFETY: a process this test started, by a handle of ours.
    unsafe {
        let process = OpenProcess(PROCESS_SUSPEND_RESUME, false, old).unwrap();
        assert_eq!(NtSuspendProcess(process), 0);
        let _ = CloseHandle(process);
    }
    run.ask("--show");
    another_comes(&run, Some(old), Duration::from_secs(45));
}

/// It was closed, and hangs on its way out.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_stuck_while_it_closes_is_replaced() {
    let run = started();
    let old = opened(&run);
    word(&run, "leave");
    // SAFETY: posted to a window of the process this test started.
    unsafe { PostMessageW(hwnd(old), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    assert!(until(Duration::from_secs(3), || !run.root.join("window-word").exists()), "it closes");
    run.ask("--show");
    another_comes(&run, Some(old), Duration::from_secs(20));
}

/// Its process ends before its first frame (no graphics device): the next one opens at once.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_that_cannot_start_is_followed_by_another() {
    let run = started();
    word(&run, "fail");
    run.ask("--show");
    another_comes(&run, None, Duration::from_secs(30));
    assert!(log(&run).contains("had ended before it was up"), "{}", log(&run));
}

/// Its start stops half way.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_whose_start_stands_still_is_replaced() {
    let run = started();
    word(&run, "start");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || !run.root.join("window-word").exists()), "it starts");
    let old = window(&run);
    // (nothing of its process runs: it is not looked at for 45 s, batch 1318)
    another_comes(&run, old, Duration::from_secs(30));
    assert!(log(&run).contains("a notice says that it is being opened"), "{}", log(&run));
}

/// 60522, the first report with addresses (0.3.20-nightly.3): minimized before its first frame, it is given none, turns no more, and
/// rests between two frames that never come. It was ended after 45 s, and the one after it too.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_minimized_before_its_first_frame_is_brought_back() {
    let run = started();
    word(&run, "small");
    run.ask("--show");
    let up = || window(&run).and_then(hwnd).is_some_and(|hwnd| {
        // SAFETY: a query.
        !unsafe { IsIconic(hwnd) }.as_bool()
    });
    assert!(until(Duration::from_secs(20), || log(&run).contains("minimized before it drew anything")), "{}", log(&run));
    let pid = window(&run);
    assert!(until(Duration::from_secs(5), up), "it is not brought back: {}", log(&run));
    std::thread::sleep(Duration::from_secs(8));
    assert!(up() && window(&run) == pid, "the same window stays: {}", log(&run));
    assert!(!log(&run).contains("did not come up"), "{}", log(&run));
}

/// Keeps the process `pid` from being gone once it ended, as a graphics driver does for seconds: its debugger holds its last event.
struct Holds {
    held: std::sync::Arc<std::sync::atomic::AtomicBool>,
    over: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Holds {
    fn the(pid: u32) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::Win32::Foundation::DBG_CONTINUE;
        use windows::Win32::System::Diagnostics::Debug::{ContinueDebugEvent, DebugActiveProcess, DebugSetProcessKillOnExit, WaitForDebugEvent, DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT};
        let (held, over) = (std::sync::Arc::new(AtomicBool::new(false)), std::sync::Arc::new(AtomicBool::new(false)));
        let (holds, lets_go) = (held.clone(), over.clone());
        // (held before the caller closes it: one that ends already lets nobody hold it)
        let (is_held, holding) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: the debugger of a process this test's app started; every event is answered on the thread that asked for it.
            unsafe {
                DebugActiveProcess(pid).unwrap();
                is_held.send(()).unwrap();
                let _ = DebugSetProcessKillOnExit(false);
                let mut event = DEBUG_EVENT::default();
                while WaitForDebugEvent(&mut event, 60_000).is_ok() {
                    let last = event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT;
                    if last {
                        holds.store(true, Ordering::Release);
                        while !lets_go.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                    let _ = ContinueDebugEvent(event.dwProcessId, event.dwThreadId, DBG_CONTINUE);
                    if last {
                        return;
                    }
                }
            }
        });
        holding.recv().unwrap();
        Self { held, over, thread: Some(thread) }
    }

    /// It ended, and is still there.
    fn has_it(&self) -> bool {
        self.held.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Drop for Holds {
    fn drop(&mut self) {
        self.over.store(true, std::sync::atomic::Ordering::Release);
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

/// Found here, in no report: the process of the window that was ended is there for seconds more (a graphics driver lets go of it), was taken
/// for the second window, and no other one started.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn another_window_opens_though_the_process_of_the_first_is_not_gone() {
    let run = started();
    word(&run, "silent");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || !run.root.join("window-word").exists()), "it starts");
    let old = window(&run).unwrap();
    let holds = Holds::the(old);
    let new = || window_other_than(&run, old).is_some_and(|pid| hwnd(pid).is_some());
    let came = until(Duration::from_secs(75), new);
    assert!(holds.has_it(), "the first one's process was still there (precondition)");
    drop(holds);
    assert!(came, "no other window: {:?}\n{}", tree(run.service.id()), log(&run));
}

/// 60607: the window was closed, and Windows had yet to let go of its process, so that its link to the service was there. The app opened again
/// asked it for 20 s whether it was up; nothing answered, and a report was sent. Now another one opens at once, as the settings choose.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_closed_and_opened_again_does_not_wait_for_the_first_to_be_gone() {
    let run = started();
    let old = opened(&run);
    let drawn = |pid: u32| tree(run.service.id()).remove(&pid).unwrap_or_default();
    let gpu = |line: String| line.split("--gpu ").nth(1).and_then(|l| l.split(' ').next()).map(str::to_string);
    let chosen = gpu(drawn(old));
    let holds = Holds::the(old);
    // SAFETY: posted to a window of the process this test started.
    unsafe { PostMessageW(hwnd(old), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    assert!(until(Duration::from_secs(20), || holds.has_it()), "it closes, and is not gone");
    let asked = Instant::now();
    run.ask("--show");
    let new = || window_other_than(&run, old).filter(|pid| hwnd(*pid).is_some());
    let came = until(Duration::from_secs(40), || new().is_some());
    let took = asked.elapsed();
    let other = new().map(drawn);
    drop(holds);
    assert!(came, "no other window: {:?}\n{}", tree(run.service.id()), log(&run));
    eprintln!("another window {took:?} after the app was opened again");
    assert!(took < Duration::from_secs(12), "{took:?}: {}", log(&run));
    assert_eq!(other.and_then(gpu), chosen);
    assert!(!log(&run).contains("did not come up"), "{}", log(&run));
}

fn window_other_than(run: &Run, old: u32) -> Option<u32> {
    tree(run.service.id()).into_iter().find(|(pid, c)| *pid != old && c.contains("--window")).map(|(pid, _)| pid)
}

/// Two windows end before they are up: the third draws without the graphics card, and says so.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn where_no_graphics_card_opens_a_window_it_is_drawn_without_one() {
    let run = started();
    word(&run, "card 9");
    run.ask("--show");
    another_comes(&run, None, Duration::from_secs(60));
    let drawn = tree(run.service.id()).into_values().find(|c| c.contains("--window")).unwrap();
    assert!(drawn.contains("--gpu software"), "{drawn}");
    assert!(log(&run).contains("the window came up without a graphics card, 2 before it had not"), "{}", log(&run));
}

/// No way brings a window up: a message box says so. Opening the app again is an answer to it, and so is its own button.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn when_no_window_opens_a_message_box_says_so_and_tries_again() {
    let run = started();
    let service = run.service.id();
    let told = || message_box(service);
    word(&run, "fail 99");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || told().is_some()), "nothing is said: {}", log(&run));
    let (first, text) = told().unwrap();
    assert!(text.starts_with("The window of Orbiters - N4N0 could not open.") && text.contains("Restart this computer."), "{text}");
    assert!(window(&run).is_none(), "nothing goes on behind it");
    // Opened again: the others fail as well, and one box again, not two. (A window that fails at once may be over before the box is, and is one more.)
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || told().is_some_and(|(hwnd, _)| hwnd != first)), "{}", log(&run));
    std::fs::remove_file(run.root.join("window-word")).unwrap();
    press(told().unwrap().0, 4); // IDRETRY
    another_comes(&run, None, Duration::from_secs(30));
    assert!(told().is_none());
}

/// The app itself ends as it is opened: said too. (A hidden start says nothing: nobody waits for it.)
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn an_app_that_cannot_start_says_so() {
    let run = started();
    run.ask("--quit");
    assert!(until(Duration::from_secs(30), || tree(run.service.id()).is_empty()), "it quits");
    word(&run, "app");
    let mut cmd = Command::new(&run.exe);
    cmd.args(["--page", "home", "--sandbox"]).arg(&run.root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    sandboxed(&mut cmd, &run.root, None);
    let mut app = cmd.spawn().unwrap();
    let told = until(Duration::from_secs(30), || message_box(app.id()).is_some());
    let text = message_box(app.id()).map(|(hwnd, text)| {
        press(hwnd, 2); // IDCANCEL
        text
    });
    let left = until(Duration::from_secs(10), || matches!(app.try_wait(), Ok(Some(_))));
    let _ = app.kill();
    assert!(told, "nothing is said: {}", log(&run));
    let text = text.unwrap();
    assert!(text.starts_with("Orbiters - N4N0 could not start.") && text.contains("made to end"), "{text}");
    assert!(left, "it ends once it is answered");
}

/// One that is well is only brought back: from the taskbar, from where no screen is, and asked for many times.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_that_is_well_stays_and_comes_back() {
    let run = started();
    let pid = opened(&run);
    let at = || hwnd(pid).unwrap();
    // SAFETY: a window of the process this test started.
    unsafe {
        let _ = ShowWindowAsync(at(), SW_MINIMIZE);
        assert!(until(Duration::from_secs(3), || IsIconic(at()).as_bool()), "minimized");
        run.ask("--show");
        assert!(until(Duration::from_secs(8), || !IsIconic(at()).as_bool()), "back from the taskbar: {}", log(&run));
        SetWindowPos(at(), None, -20_000, -20_000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        run.ask("--show");
        let left = || {
            let mut rect = Default::default();
            GetWindowRect(at(), &mut rect).map(|()| rect.left).unwrap_or(-20_000)
        };
        assert!(until(Duration::from_secs(8), || left() > -10_000), "back on a screen: {}", log(&run));
    }
    for _ in 0..5 {
        run.ask("--show");
    }
    std::thread::sleep(Duration::from_secs(15));
    assert_eq!(window(&run), Some(pid), "the same window: {}", log(&run));
    assert!(!log(&run).contains("did not come up"), "{}", log(&run));
}

impl Run {
    /// Starts the app once more, as the person does (`--page`) or Windows and SteamVR do (`--hidden`), and waits until that start has left.
    fn start_again(&self, as_what: &[&str]) {
        let mut cmd = Command::new(&self.exe);
        cmd.args(as_what).arg("--sandbox").arg(&self.root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        sandboxed(&mut cmd, &self.root, None);
        assert!(cmd.status().unwrap().success());
    }

    fn lines(&self, with: &str) -> usize {
        log(self).lines().filter(|l| l.contains(with)).count()
    }
}

/// 60666: the app was started again after its window had been closed, and no line told whether a window was asked for, came, or where it
/// stood. Each start says so now, and the window comes: none there, one in the taskbar, one that is hidden.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn every_start_of_the_app_says_what_came_of_it() {
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let run = started();
    run.start_again(&["--hidden"]);
    assert!(until(Duration::from_secs(5), || run.lines("a hidden start beside the app that runs") == 1), "{}", log(&run));
    assert_eq!((run.lines("asks for the window"), window(&run)), (0, None));
    run.start_again(&["--page", "home"]);
    assert!(until(Duration::from_secs(30), || run.lines("the window stands") == 1), "{}", log(&run));
    assert_eq!(run.lines("another start of the app asks for the window: none is there, one is started"), 1, "{}", log(&run));
    assert_eq!(run.lines("was asked for its window, and heard it"), 1);
    let pid = window(&run).unwrap();
    let at = hwnd(pid).unwrap();
    for (n, (how, said)) in [(SW_MINIMIZE, "in the taskbar"), (SW_HIDE, "hidden")].into_iter().enumerate() {
        // SAFETY: a window of the process this test started.
        let _ = unsafe { ShowWindowAsync(at, how) };
        std::thread::sleep(Duration::from_secs(1));
        run.start_again(&["--page", "home"]);
        assert!(until(Duration::from_secs(10), || run.lines("the window stands") == 2 + n), "{said}: {}", log(&run));
        let asked = log(&run).lines().rfind(|l| l.contains("another start of the app asks")).unwrap().to_string();
        assert!(asked.contains("one is there for") && asked.contains(said), "{asked}");
        // SAFETY: queries.
        assert!(unsafe { IsWindowVisible(at).as_bool() && !IsIconic(at).as_bool() }, "{said}: {}", log(&run));
    }
    assert_eq!(window(&run), Some(pid), "the same window all along");
}

/// Found beside 60666: the window had been told to close as the app was opened again. It was asked, said that it had been closed since (or that
/// it was there), and nothing came.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_that_closes_right_as_it_is_asked_for_is_followed_by_another() {
    let run = started();
    let old = opened(&run);
    let at = hwnd(old).unwrap();
    run.start_again(&["--page", "home"]);
    // (it has been asked by then, and has not been up for long)
    std::thread::sleep(Duration::from_millis(300));
    // SAFETY: posted to a window of the process this test started.
    unsafe { PostMessageW(Some(at), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    another_comes(&run, Some(old), Duration::from_secs(20));
}

/// A window over the whole desktop that puts itself before the app's, as a program does that fills the screen.
struct Cover(HWND);

impl Cover {
    fn new() -> Self {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_POPUP, WS_VISIBLE};
        assert!(!crate::no_window::is_looked_at(), "only on a desktop nobody looks at");
        // SAFETY: a window of this thread's own, on a desktop nobody sees.
        Self(unsafe {
            let size = |n| GetSystemMetrics(n);
            CreateWindowExW(Default::default(), w!("STATIC"), w!("cover"), WS_POPUP | WS_VISIBLE, size(SM_XVIRTUALSCREEN), size(SM_YVIRTUALSCREEN), size(SM_CXVIRTUALSCREEN), size(SM_CYVIRTUALSCREEN), None, None, None, None).unwrap()
        })
    }

    /// Stays before every other window until `done` is over. (That is on a thread: the processes are looked through for longer than a window may
    /// stand before this one.)
    fn stays_until<T: Send>(&self, done: impl FnOnce() -> T + Send) -> T {
        use windows::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE};
        std::thread::scope(|s| {
            let done = s.spawn(done);
            while !done.is_finished() {
                // (Windows puts no window before another program's that was just opened, unless it was before all for a moment: the app does the same.)
                for order in [HWND_TOPMOST, HWND_NOTOPMOST] {
                    // SAFETY: this thread's own window.
                    unsafe { SetWindowPos(self.0, Some(order), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).unwrap() };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            done.join().unwrap()
        })
    }

    /// Whether the window `raw` stands before this one.
    fn is_behind(&self, raw: isize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV};
        // SAFETY: queries: the windows before this one, from it up.
        unsafe { std::iter::successors(GetWindow(self.0, GW_HWNDPREV).ok(), |w| GetWindow(*w, GW_HWNDPREV).ok()).take(1000).any(|w| w.0 as isize == raw) }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        // SAFETY: this thread's own window.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) };
    }
}

/// The app's window of `run`, once it is there.
fn comes(run: &Run) -> isize {
    let mut at = None;
    assert!(until(Duration::from_secs(40), || { at = window(run).and_then(hwnd).map(|w| w.0 as isize); at.is_some() }), "no window: {}", log(run));
    at.unwrap()
}

/// The same: a new window that Windows lets open behind another one only (something filled the screen) stayed there, and nobody saw it.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_new_window_that_opens_behind_another_comes_before_it() {
    let run = Run::alone(&["--hidden"]);
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {}", log(&run));
    let cover = Cover::new();
    run.start_again(&["--page", "home"]);
    let at = cover.stays_until(|| {
        let at = comes(&run);
        std::thread::sleep(Duration::from_millis(400));
        at
    });
    assert!(until(Duration::from_secs(5), || cover.is_behind(at)), "it stays behind: {}", log(&run));
    assert!(until(Duration::from_secs(5), || run.lines("the window stands") == 1), "{}", log(&run));
}

/// The same for the app opened with nothing of it there ("it loads, then nothing"): its first window is as much asked for.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn the_first_window_of_the_app_comes_before_what_fills_the_screen() {
    // (before the window is: that takes the app half a second)
    let run = Run::alone(&["--page", "home"]);
    let cover = Cover::new();
    let at = cover.stays_until(|| {
        let at = comes(&run);
        std::thread::sleep(Duration::from_millis(400));
        at
    });
    assert!(until(Duration::from_secs(5), || cover.is_behind(at)), "it stays behind: {}", log(&run));
    assert!(until(Duration::from_secs(5), || run.lines("the window stands") == 1), "{}", log(&run));
    assert_eq!(run.lines("the start of the app asks for the window: one was started with it"), 1, "{}", log(&run));
}

/// The window is asked for again and again until it is seen: one that was up and that the person puts in the taskbar right away stays there.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_put_in_the_taskbar_right_after_it_came_stays_there() {
    let run = Run::alone(&["--hidden"]);
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {}", log(&run));
    let minimized = |at: isize| {
        let at = HWND(at as *mut _);
        // SAFETY: a window of the process this test started.
        let _ = unsafe { ShowWindowAsync(at, SW_MINIMIZE) };
        std::thread::sleep(Duration::from_secs(4));
        // SAFETY: a query.
        unsafe { IsIconic(at).as_bool() }
    };
    // A new one, behind another program's: it is up, and tries to come before that.
    let cover = Cover::new();
    run.start_again(&["--page", "home"]);
    let (at, stays) = cover.stays_until(|| {
        let at = comes(&run);
        assert!(until(Duration::from_secs(20), || run.lines("the window stands") == 1), "{}", log(&run));
        (at, minimized(at))
    });
    assert!(stays, "a new one came back: {}", log(&run));
    drop(cover);
    // One that was there.
    for _ in 0..2 {
        run.start_again(&["--page", "home"]);
        // SAFETY: a query.
        assert!(until(Duration::from_secs(5), || unsafe { !IsIconic(HWND(at as *mut _)).as_bool() }), "it comes: {}", log(&run));
        std::thread::sleep(Duration::from_millis(300));
        assert!(minimized(at), "one that was there came back: {}", log(&run));
    }
}

/// The program this run's service starts its window from ([`Layout::Own`]).
fn program(run: &Run) -> PathBuf {
    run.root.join("Programs").join("Orbiters - N4N0").join(format!("orbiters-desktop{}", std::env::consts::EXE_SUFFIX))
}

/// 60388: an antivirus looks at the program of the window, and Windows is at its start for as long as that takes. Nothing was on screen
/// meanwhile, and no line in the log; now it is said after 5 s, the app goes on, and the window comes as soon as it can.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn while_windows_is_held_at_the_windows_program_it_is_said_and_the_window_comes_after() {
    let run = Run::start(Layout::Own, None);
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {}", log(&run));
    let held = crate::children::tests::HeldFile::new(&program(&run));
    run.ask("--show");
    assert!(until(Duration::from_secs(10), || held.is_waited_for()), "its start is held (precondition)");
    let said = until(Duration::from_secs(12), || log(&run).contains("a notice says that it is being opened"));
    drop(held);
    assert!(said, "nothing is said: {}", log(&run));
    let freed = Instant::now();
    assert!(until(Duration::from_secs(20), || window(&run).and_then(hwnd).is_some()), "no window: {:?}\n{}", tree(run.service.id()), log(&run));
    eprintln!("a window {:?} after its program was free", freed.elapsed());
    std::thread::sleep(Duration::from_secs(4));
    assert!(log(&run).contains("ms to start the window's program") && !log(&run).contains("did not come up"), "{}", log(&run));
}

/// The same as the app is opened: the rest of it was held with it, its tray too, and it could not quit.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn an_app_whose_window_is_held_starts_all_the_same_and_quits() {
    // Held from where the folder of the captures is made, just before the window is started: the program's own start reads its file as well.
    let held_at_its_window = || {
        let run = Run::start_as(Layout::Own, None, &["--page", "home"]);
        let begun = Instant::now();
        while !run.root.join("documents").join("Sessions").is_dir() && begun.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let held = crate::children::tests::HeldFile::new(&program(&run));
        let it_is = until(Duration::from_secs(4), || held.is_waited_for()) && window(&run).is_none();
        it_is.then_some((run, held))
    };
    let (mut run, held) = (0..5).find_map(|_| held_at_its_window()).expect("its window's start is held (precondition)");
    let ready = until(Duration::from_secs(20), || log(&run).contains("ready"));
    let quit = ready && {
        run.ask("--quit");
        // (Windows keeps the process until it is done with the start that its thread is in: nothing of the app runs any more)
        let service = &mut run.service;
        until(Duration::from_secs(12), || crate::children::ended(service).is_some())
    };
    drop(held);
    assert!(ready, "the app waits for its window: {}", log(&run));
    assert!(log(&run).contains("Windows is still at the start of the window's program"), "it was its window that was held (precondition): {}", log(&run));
    assert!(quit, "it does not quit: {}", log(&run));
    std::thread::sleep(Duration::from_secs(2));
    assert!(tree(run.service.id()).is_empty(), "nothing of it comes after");
}

/// An antivirus has the program for itself for some seconds: Windows refuses its start. Three were refused within a second, and the person was
/// told to restart the computer.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_whose_program_is_in_use_opens_once_it_is_free() {
    use std::os::windows::fs::OpenOptionsExt;
    let run = Run::start(Layout::Own, None);
    assert!(until(Duration::from_secs(60), || log(&run).contains("ready")), "the service runs: {}", log(&run));
    let for_itself = std::fs::File::options().read(true).share_mode(0).open(program(&run)).unwrap();
    run.ask("--show");
    std::thread::sleep(Duration::from_secs(4));
    let told = message_box(run.service.id()).is_some();
    drop(for_itself);
    assert!(!told && !log(&run).contains("no window came up"), "{}", log(&run));
    assert!(until(Duration::from_secs(20), || window(&run).and_then(hwnd).is_some()), "no window: {}", log(&run));
}

/// 60317, 60388, 60389: a window's process that never linked, looked at for 60 s, and nothing was known of it. Another one comes, and the line
/// says how far the first came.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_window_of_which_nothing_runs_is_replaced_and_told() {
    let run = started();
    word(&run, "stopped");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || window(&run).is_some()), "it starts");
    let old = window(&run);
    another_comes(&run, old, Duration::from_secs(30));
    let said = log(&run);
    assert!(said.contains("never linked, nothing of its own has run"), "{said}");
    // And what was before it, for whoever reads the report.
    assert!(said.contains("before it: no window and no desktop avatar of this run had ended"), "{said}");
}

/// A file the window reads before it linked was held: it never linked. What Home showed last is not worth a window.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn a_file_of_homes_that_is_held_does_not_hold_the_window() {
    let run = started();
    let file = run.root.join("cache").join("home-seen.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{}").unwrap();
    let held = crate::children::tests::HeldFile::new(&file);
    run.ask("--show");
    assert!(until(Duration::from_secs(20), || held.is_waited_for()), "it reads it (precondition): {}", log(&run));
    let asked = Instant::now();
    assert!(until(Duration::from_secs(12), || window(&run).and_then(hwnd).is_some() && log(&run).contains("presented")), "held: {}", log(&run));
    eprintln!("a window {:?} after it read that file", asked.elapsed());
    std::thread::sleep(Duration::from_secs(14));
    drop(held);
    assert!(!log(&run).contains("did not come up"), "{}", log(&run));
}

/// A window that closed is in the log with how long Windows held it, and once more before one that does not come up.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn how_long_the_last_window_was_held_is_in_the_trail_of_one_that_does_not_come_up() {
    let run = started();
    let old = opened(&run);
    let holds = Holds::the(old);
    // SAFETY: posted to a window of the process this test started.
    unsafe { PostMessageW(hwnd(old), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    assert!(until(Duration::from_secs(10), || holds.has_it()), "it closes");
    std::thread::sleep(Duration::from_secs(3));
    drop(holds);
    assert!(until(Duration::from_secs(5), || log(&run).contains("was held by Windows for")), "{}", log(&run));
    word(&run, "stopped");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || log(&run).contains("did not come up")), "{}", log(&run));
    let said = log(&run);
    let held = said.lines().find(|l| l.contains("before it: a window ended")).unwrap_or_else(|| panic!("{said}"));
    let ms: u64 = held.rsplit("held by Windows for ").next().and_then(|l| l.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{held}"));
    assert!((2500..9000).contains(&ms), "{held}");
}

/// Each of the small files that the window's own thread reads before its first picture, held: every window waited for it, and after 50 s the
/// person was told that none could open. They are a help, and done without.
#[test]
#[ignore = "runs the built programs on an idle computer: see the module's note"]
fn no_file_of_its_own_that_is_held_keeps_the_window_from_coming() {
    let run = started();
    let close = || {
        let pid = window(&run).unwrap();
        // SAFETY: posted to a window of the process this test started.
        unsafe { PostMessageW(hwnd(pid), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
        assert!(until(Duration::from_secs(10), || window(&run).is_none()), "it closes");
    };
    opened(&run);
    close();
    let (config, cache) = (run.root.join("config"), run.root.join("cache"));
    let mut files: Vec<PathBuf> = [config.join("window-place.json"), cache.join("gpus.json"), cache.join("where.json"), cache.join("home-seen.json")].into_iter().filter(|f| f.is_file()).collect();
    files.extend(files_of(&cache.join("shaders")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "dxbc")).take(3));
    assert!(files.len() >= 5, "they are there (precondition): {files:?}");
    let mut waited = 0;
    // (the person's own place for it, which is not where a window opens that does not know it)
    let mut place: serde_json::Value = serde_json::from_slice(&std::fs::read(&files[0]).unwrap()).unwrap();
    for side in ["left", "right"] {
        place["rect"][side] = (place["rect"][side].as_i64().unwrap() + 40).into();
    }
    std::fs::write(&files[0], place.to_string()).unwrap();
    for file in &files {
        let pictures = log(&run).matches(" presented ").count();
        let held = crate::children::tests::HeldFile::new(file);
        run.ask("--show");
        let begun = Instant::now();
        let came = until(Duration::from_secs(9), || log(&run).matches(" presented ").count() > pictures);
        let took = begun.elapsed();
        waited += usize::from(held.is_waited_for());
        drop(held);
        assert!(came, "{} held the window: {}", file.display(), log(&run));
        eprintln!("held {}: a window after {took:?}", file.file_name().unwrap().to_string_lossy());
        std::thread::sleep(Duration::from_secs(2));
        close();
        if file == &files[0] {
            let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            assert_eq!(kept, place, "where the person left it is not lost");
        }
    }
    assert!(waited >= 4, "they are read (precondition): {waited} of {}", files.len());
    assert!(!log(&run).contains("did not come up"), "{}", log(&run));
}
