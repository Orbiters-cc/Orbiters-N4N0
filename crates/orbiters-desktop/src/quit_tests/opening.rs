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
        let thread = std::thread::spawn(move || {
            // SAFETY: the debugger of a process this test's app started; every event is answered on the thread that asked for it.
            unsafe {
                DebugActiveProcess(pid).unwrap();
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
    word(&run, "fail 6");
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || told().is_some()), "nothing is said: {}", log(&run));
    let (first, text) = told().unwrap();
    assert!(text.starts_with("The window of Orbiters - N4N0 could not open.") && text.contains("Restart this computer."), "{text}");
    assert!(window(&run).is_none(), "nothing goes on behind it");
    // Opened again: three more that fail, and one box again, not two.
    run.ask("--show");
    assert!(until(Duration::from_secs(30), || told().is_some_and(|(hwnd, _)| hwnd != first)), "{}", log(&run));
    assert!(!run.root.join("window-word").exists(), "six windows ended");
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
