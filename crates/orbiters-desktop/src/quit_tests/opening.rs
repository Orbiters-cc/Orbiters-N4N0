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
    another_comes(&run, old, Duration::from_secs(75));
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
