#![cfg(test)]

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use egui::{pos2, vec2, Pos2, Vec2};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::time::{Duration, Instant};
#[allow(unused_imports)]
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};

/// OVL2-6 and verify-vr: the edges come in the order they happened; a button held by the game as the hook started has its up
/// passed on to the game, and a press after it is the panels'.
#[test]
fn button_edges_keep_their_order_and_the_game_keeps_its_up() {
    use super::pointer::{Edges, EDGES_AT_MOST};
    let mut edges = Edges::started(true);
    assert!(!edges.edge(false), "the game's up goes to the game");
    assert!(edges.edge(true), "a new press is the panels'");
    assert_eq!(edges.take(), [true], "a down while the finger is down, not a click");
    assert!(edges.edge(false));
    assert_eq!(edges.take(), [false]);
    let mut edges = Edges::started(false);
    assert!(edges.edge(false), "an up with no down is a plain up, and ends");
    for down in [true, false, true] {
        edges.edge(down);
    }
    assert_eq!(edges.take(), [false, true, false, true]);
    assert!(edges.take().is_empty());
    for _ in 0..EDGES_AT_MOST {
        assert!(edges.edge(true));
    }
    assert!(!edges.edge(false), "full: a release goes on to the game rather than vanish");
    assert_eq!(edges.take().len(), EDGES_AT_MOST, "bounded");
}

/// Round 8d: a hook keeps a button's release from the game only when it kept its press: a button the game held when the hook
/// took the mouse (right button held as Alt went down; left button held as the wheel scrolled) is let go in the game.
#[test]
fn a_release_is_kept_from_the_game_only_for_a_press_that_was() {
    use super::kept_from_game;
    use std::sync::atomic::AtomicBool;
    let button = AtomicBool::new(false);
    assert!(!kept_from_game(false, &button, true), "pressed before the hook takes: the game's");
    assert!(!kept_from_game(true, &button, false), "its release reaches the game although the hook takes now");
    assert!(kept_from_game(true, &button, true), "a press while the hook takes is kept");
    assert!(kept_from_game(false, &button, false), "and its release, even once the hook no longer takes (a scroll's click done)");
    assert!(!kept_from_game(true, &button, false), "a second release is nobody's: it goes on");
}

/// REL-3: a part's copy box is used only when it lies wholly inside the frame (a frame of the window's older size read with the
/// new client's parts was a box outside the texture).
#[test]
fn a_copy_box_outside_the_frame_is_never_used() {
    use super::source_box;
    let frame = (1936, 1119);
    assert_eq!(source_box([10, 20, 100, 50], (8, 31), frame), Some([18, 51, 118, 101]));
    assert_eq!(source_box([1828, 0, 100, 50], (8, 31), frame), Some([1836, 31, 1936, 81]), "exactly fitting");
    assert_eq!(source_box([1829, 0, 100, 50], (8, 31), frame), None, "beyond the right edge");
    assert_eq!(source_box([0, 1039, 100, 50], (8, 31), frame), None, "beyond the bottom");
    assert_eq!(source_box([0, 0, 0, 50], (8, 31), frame), None, "nothing to copy");
    assert_eq!(source_box([u32::MAX - 4, 0, 10, 10], (8, 31), (u32::MAX, u32::MAX)), None, "an overflow");
    // The old window's frame, the new window's part: what happened while VRChat's window grew.
    assert_eq!(source_box([1200, 600, 300, 200], (8, 31), (1296, 759)), None);
}

use super::*;

/// Those of ours that show, as they lie, top first.
fn from_the_top(ours: &[HWND]) -> Vec<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> windows::core::BOOL {
        // SAFETY: the Vec given to EnumWindows below, alive for the call.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes to that Vec.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<HWND> as isize)) };
    // SAFETY: a plain question about a window.
    all.retain(|h| ours.contains(h) && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(*h) }.as_bool());
    all
}

/// Fully clear pictures: these real windows are never seen, wherever the tests run.
fn clear_window() -> PanelWindow {
    let mut window = PanelWindow::new(8, 8, false).expect("a window");
    window.picture(&[0u8; 8 * 8 * 4], [0, 0, 8, 8]);
    window
}

/// Round 17's judges saw an opaque black box round the wheel's caption: a layered window shown without its picture. A window made anew (a panel of another size)
/// leaked its bitmap, still selected in its device context, until Windows refused pictures. Made and dropped many times, the process's GDI objects stay as they were.
#[test]
fn a_panel_window_made_again_and_again_leaks_nothing() {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS};
    // SAFETY: a plain question about this process.
    let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
    drop(clear_window());
    let before = count();
    for _ in 0..200 {
        let mut window = clear_window();
        window.place(POINT { x: -20000, y: -20000 }, 0);
        window.hide();
    }
    let after = count();
    // Process-wide: tests on other threads make and free their own. A leak is one bitmap a window at least, 200 here.
    assert!(after < before + 60, "GDI objects {before} then {after}: a window leaks");
}

/// A stand-in for VRChat's window: a plain window that takes the mouse everywhere, under ours as VRChat's is.
struct StandIn(HWND);

impl StandIn {
    fn new(at: POINT, size: Vec2) -> Self {
        unsafe extern "system" fn plain(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            use windows::Win32::UI::WindowsAndMessaging::{MINMAXINFO, WM_GETMINMAXINFO};
            // Any size, as a game's window in full screen on a screen larger than this computer's: Windows holds a window to its screens' size otherwise.
            if message == WM_GETMINMAXINFO {
                // SAFETY: the system passes a MINMAXINFO with this message.
                unsafe { (*(lparam.0 as *mut MINMAXINFO)).ptMaxTrackSize = POINT { x: 16384, y: 16384 } };
                return LRESULT(0);
            }
            // SAFETY: what the system passed on.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        let name = w!("OrbitersTestStandIn");
        // SAFETY: plain Win32 calls; the window is destroyed on drop.
        unsafe {
            let module = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSW { lpfnWndProc: Some(plain), hInstance: module.into(), lpszClassName: name, ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, name, w!(""), WS_POPUP, at.x, at.y, size.x as i32, size.y as i32, None, None, None, None)
                .expect("a stand-in window");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Self(hwnd)
        }
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        // SAFETY: made in `new`, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Where the stand-in's client area goes: left of every screen, so that nobody sees these windows and no real window lies there.
fn off_screen(client: Vec2) -> POINT {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    // SAFETY: plain queries.
    let (left, top) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    POINT { x: left - client.x as i32 - 3000, y: top }
}

/// The window that gets the mouse at `p` (screen pixels), by Windows' own hit testing: what a press there goes to.
fn under(p: POINT) -> HWND {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(p) }
}

/// Whose a window is, for a failure's message: its process and its class.
fn whose(hwnd: HWND) -> String {
    let mut pid = 0u32;
    let mut class = [0u16; 128];
    // SAFETY: plain questions about a window; the buffer outlives the call.
    let (len, _) = unsafe { (GetClassNameW(hwnd, &mut class), GetWindowThreadProcessId(hwnd, Some(&mut pid))) };
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
    format!("{hwnd:?} of process {pid} (this one is {}), class {class:?}", std::process::id())
}

/// The name of the mutex that keeps these tests' real windows one test at a time across processes, and the file that says who holds it.
const WINDOWS_MUTEX: windows::core::PCWSTR = w!("Local\\OrbitersDesktopTests.RealWindows");
const WINDOWS_HOLDER: &str = "orbiters-desktop-tests-real-windows.holder";

/// These tests' real windows lie at one place off every screen ([`off_screen`]), the same in every process, and Windows' hit testing answers for the whole desktop:
/// two test processes at once (two streams' runs, a test binary copied out and run beside the queue) lay their windows over each other's, and one finds a window
/// "neither ours nor the stand-in" (BUILD-8). One such test at a time in the process ([`super::super::flows::ONE_AT_A_TIME`]), then one across processes, always in
/// that order, held from the first window to the last one's end; let go in the other order on drop, panics included.
struct WindowsAlone {
    _across: AcrossProcesses,
    _in_process: std::sync::MutexGuard<'static, ()>,
}

fn windows_alone() -> WindowsAlone {
    let in_process = super::super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let across = across_processes(Duration::from_secs(600)).unwrap_or_else(|e| panic!("{e}"));
    WindowsAlone { _across: across, _in_process: in_process }
}

/// The real windows' place held across processes: the named mutex, owned by the thread that took it.
struct AcrossProcesses(windows::Win32::Foundation::HANDLE);

/// Takes the real windows' place across processes, waiting at most `wait` for another process to let go; the error says who holds it.
fn across_processes(wait: Duration) -> Result<AcrossProcesses, String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    let holder = std::env::temp_dir().join(WINDOWS_HOLDER);
    // SAFETY: a named mutex this process opens and closes (in `Drop` or below).
    let mutex = unsafe { CreateMutexW(None, false, WINDOWS_MUTEX) }.map_err(|e| format!("the real windows' mutex: {e}"))?;
    // SAFETY: a live handle.
    let got = unsafe { WaitForSingleObject(mutex, wait.as_millis().min(u32::MAX as u128 - 1) as u32) };
    if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
        // SAFETY: opened above, not owned.
        let _ = unsafe { CloseHandle(mutex) };
        let who = std::fs::read_to_string(&holder).unwrap_or_else(|_| "nobody said".into());
        return Err(format!("another test process kept the real windows' place for more than {wait:?} ({got:?}); its holder: {who}"));
    }
    if got == WAIT_ABANDONED {
        eprintln!("the real windows' mutex was left by a process that ended without letting go; taken over"); // i18n: not shown (a test's note)
    }
    let me = format!("process {} test {:?}", std::process::id(), std::thread::current().name().unwrap_or("?"));
    let _ = std::fs::write(&holder, me);
    Ok(AcrossProcesses(mutex))
}

impl Drop for AcrossProcesses {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        // SAFETY: owned by this thread since `across_processes` (a test holds it on its own thread), released and closed once.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Another process holding the real windows' place keeps a test here waiting, and lets it in once it goes; a test here waits for nothing when nobody holds it.
#[test]
fn the_real_windows_are_one_test_process_s_at_a_time() {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE};
    // This process's real-window tests wait outside: none of them holds the place across processes while this one plays the other process.
    let _alone = super::super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    drop(across_processes(Duration::from_secs(600)).expect("nobody else holds it"));
    // Another process, as far as the mutex knows: another thread (a mutex is its owning thread's), holding it until told.
    let (held, hold) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let other = std::thread::spawn(move || {
        // SAFETY: as in `across_processes`: opened, owned, released and closed on this thread.
        unsafe {
            let mutex = CreateMutexW(None, false, WINDOWS_MUTEX).expect("the mutex");
            assert_eq!(WaitForSingleObject(mutex, INFINITE), WAIT_OBJECT_0);
            let _ = std::fs::write(std::env::temp_dir().join(WINDOWS_HOLDER), "the other test thread");
            held.0.send(()).unwrap();
            let _ = hold.1.recv();
            let _ = ReleaseMutex(mutex);
            let _ = CloseHandle(mutex);
        }
    });
    held.1.recv().unwrap();
    let refused = across_processes(Duration::from_millis(200)).err().expect("kept out while another holds it");
    assert!(refused.contains("the other test thread"), "{refused}");
    hold.0.send(()).unwrap();
    let _in = across_processes(Duration::from_secs(600)).expect("let in once the other goes");
    other.join().unwrap();
}

/// The desktop's parts as [`run`] lays them, paints them and puts up their windows, over a stand-in for VRChat's window of `client` pixels with `open` up, turned
/// until each part rests where it goes. `sheet` presses All tools on the wing first, and waits for its page.
fn put_up(open: Around, client: Vec2, sheet: bool) -> (Panels, Windows, StandIn, Pos2) {
    let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
    let strip = snap.settings.orbit.layout == orbiters_core::settings::OrbitLayout::Strip;
    put_up_as(open, client, sheet, zones::layout_as(open, client, strip), snap)
}

/// The same with the parts in `places` and the service saying `snap`.
fn put_up_as(open: Around, client: Vec2, sheet: bool, places: Vec<Placed>, snap: Snapshot) -> (Panels, Windows, StandIn, Pos2) {
    let mut panels = Panels::new(Arc::new(crate::screenshot::Still), 1.0, true);
    let mut windows = Windows::default();
    let corner = off_screen(client);
    let stand_in = StandIn::new(corner, client);
    let origin = pos2(corner.x as f32, corner.y as f32);
    panels.takeover_place = zones::place(Zone::Takeover, client);
    panels.back_place = zones::place(Zone::SheetBack, client);
    panels.hint_place = zones::place(Zone::SheetHint, client);
    let turn = |panels: &mut Panels, windows: &mut Windows| {
        pump();
        panels.set_open(Some(open), places.clone(), &snap);
        panels.follow(&snap, 0);
        panels.menu_turn(&snap);
        panels.step_springs(0.05);
        windows.show(panels, &snap, origin, Some(open));
    };
    let rests = |panels: &Panels| panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled()) && (!sheet || panels.takeover.as_ref().is_some_and(|p| p.painted));
    let until = |panels: &mut Panels, windows: &mut Windows, what: &str, done: &dyn Fn(&Panels) -> bool| {
        let began = Instant::now();
        loop {
            turn(panels, windows);
            if done(panels) {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{what}: it never came");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    until(&mut panels, &mut windows, "the menu's parts at rest", &|p: &Panels| p.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled()));
    if sheet {
        let (i, at) = panels
            .all()
            .enumerate()
            .find(|(_, p)| matches!(p.zone, Zone::WingAll | Zone::QmStrip))
            .map(|(i, p)| (i, p.to_logical([0.5, 0.5])))
            .expect("All tools beside the Quick Menu");
        panels.hover(Some((i, at)));
        turn(&mut panels, &mut windows);
        panels.press(&snap);
        turn(&mut panels, &mut windows);
        panels.release();
        panels.hover(None);
        until(&mut panels, &mut windows, "All tools' page", &rests);
        assert!(panels.sheet_open(), "All tools opened its page");
    }
    until(&mut panels, &mut windows, "everything at rest", &rests);
    (panels, windows, stand_in, origin)
}

/// What gets the mouse at each point of a grid over the game's window, every 6 pixels, and at its centre, where VRChat holds the pointer while its wheel is open:
/// `None` VRChat (the stand-in), or the zone of ours. Any other window there fails.
fn grid(windows: &Windows, stand_in: &StandIn, origin: Pos2, client: Vec2) -> Vec<(Pos2, Option<Zone>)> {
    let mut points: Vec<Pos2> = (0..(client.y as i32 / 6)).flat_map(|y| (0..(client.x as i32 / 6)).map(move |x| pos2(x as f32 * 6.0 + 3.0, y as f32 * 6.0 + 3.0))).collect();
    points.push(pos2((client.x / 2.0).floor(), (client.y / 2.0).floor()));
    points
        .into_iter()
        .map(|p| {
            let got = under(POINT { x: origin.x as i32 + p.x as i32, y: origin.y as i32 + p.y as i32 });
            if got == stand_in.0 {
                return (p, None);
            }
            let zone = windows.zone_of(got);
            (p, Some(zone.unwrap_or_else(|| panic!("at {p:?} the mouse goes to a window that is neither ours nor the stand-in: {}", whose(got)))))
        })
        .collect()
}

/// [`grid`], with the points that go to `besides` (the mismatch corner) left out.
fn grid_besides(windows: &Windows, stand_in: &StandIn, origin: Pos2, client: Vec2, besides: Option<HWND>) -> Vec<(Pos2, Option<Zone>)> {
    let mut points: Vec<Pos2> = (0..(client.y as i32 / 6)).flat_map(|y| (0..(client.x as i32 / 6)).map(move |x| pos2(x as f32 * 6.0 + 3.0, y as f32 * 6.0 + 3.0))).collect();
    points.push(pos2((client.x / 2.0).floor(), (client.y / 2.0).floor()));
    points
        .into_iter()
        .filter_map(|p| {
            let got = under(POINT { x: origin.x as i32 + p.x as i32, y: origin.y as i32 + p.y as i32 });
            if Some(got) == besides {
                return None;
            }
            if got == stand_in.0 {
                return Some((p, None));
            }
            let zone = windows.zone_of(got);
            Some((p, Some(zone.unwrap_or_else(|| panic!("at {p:?} the mouse goes to a window that is neither ours nor the stand-in: {}", whose(got))))))
        })
        .collect()
}

/// Windows' hit testing as these tests ask it: a painted pixel of a window of ours that takes the mouse is ours, a clear one is the stand-in's.
fn hit_testing_reads_the_pixels(origin: Pos2, stand_in: &StandIn) {
    let at = POINT { x: origin.x as i32 + 40, y: origin.y as i32 + 40 };
    let mut opaque = PanelWindow::new(8, 8, true).expect("a window");
    opaque.picture(&[255u8; 8 * 8 * 4], [0, 0, 8, 8]);
    opaque.place(at, 255);
    let mut clear = PanelWindow::new(8, 8, true).expect("a window");
    clear.picture(&[0u8; 8 * 8 * 4], [0, 0, 8, 8]);
    clear.place(POINT { x: at.x + 20, y: at.y }, 255);
    assert_eq!(under(POINT { x: at.x + 4, y: at.y + 4 }), opaque.hwnd, "a painted pixel of a window that takes the mouse takes it");
    assert_eq!(under(POINT { x: at.x + 24, y: at.y + 4 }), stand_in.0, "a clear pixel lets the mouse through");
    opaque.catch_mouse(false);
    assert_eq!(under(POINT { x: at.x + 4, y: at.y + 4 }), stand_in.0, "a painted pixel of a window that lets the mouse through lets it through");
    opaque.catch_mouse(true);
    assert_eq!(under(POINT { x: at.x + 4, y: at.y + 4 }), opaque.hwnd, "and takes it again");
}

/// Enzo, 2026-11-15, desktop mode: with VRChat's wheel open, a click on its buttons did nothing. VRChat holds Windows' pointer at its window's centre while the wheel
/// is open (its slice follows the mouse's movement, the click goes where the pointer is held), and the ring's 3D pictures cell lies there at any window size: Windows
/// gave that cell's window every press, and the cell, which only Left Alt's pointer presses, did nothing with it. With the wheel open no window of ours may take the
/// mouse anywhere; the ring's cells are pressed through Left Alt's pointer and the number keys, as ever.
#[test]
fn with_vrchat_s_wheel_open_every_click_reaches_vrchat() {
    let _alone = windows_alone();
    for client in [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(1000.0, 1000.0)] {
        let (panels, windows, stand_in, origin) = put_up(Around::Wheel, client, false);
        hit_testing_reads_the_pixels(origin, &stand_in);
        // The ring is up, painted, in its windows: what this test is about is there to take the mouse.
        let cells: Vec<&Panel> = panels.all().filter(|p| p.shown && p.zone.ring().is_some() && p.zone.group().is_none()).collect();
        assert_eq!(cells.len(), 6, "{client:?}: the ring's six cells show");
        assert!(cells.iter().all(|p| p.pixels().chunks_exact(4).any(|px| px[3] > 0) && windows.list.get(&p.zone).is_some_and(|w| w.shown)), "{client:?}: each cell has its picture on screen");
        let seen = grid(&windows, &stand_in, origin, client);
        let ours: Vec<&(Pos2, Option<Zone>)> = seen.iter().filter(|(_, z)| z.is_some()).collect();
        let centre = seen.last().expect("the centre");
        eprintln!("wheel {client:?}: {} points, {} reach VRChat, {} ours (centre: {:?})", seen.len(), seen.len() - ours.len(), ours.len(), centre.1); // i18n: not shown (a test's measurement)
        assert_eq!(centre.1, None, "{client:?}: the centre of VRChat's window, where it holds the pointer with its wheel open, is VRChat's");
        assert!(ours.is_empty(), "{client:?}: with the wheel open {} points of the window go to ours, first {:?}", ours.len(), ours.first());
        // The ring's cells are still pressed where Left Alt's pointer is: the middle of each is on it.
        for cell in &cells {
            let ring = cell.zone.ring().expect("a cell");
            let middle = cell.placed.center + zones::polar((ring.inner + ring.outer) / 2.0, (ring.from + ring.to) / 2.0) * cell.placed.unit;
            let found = hit(&panels, middle).map(|(i, _)| panels.all().nth(i).expect("a part").zone);
            assert_eq!(found, Some(cell.zone), "{client:?}: Left Alt's pointer at the middle of {:?} is on it", cell.zone);
        }
    }
}

/// The same rule with VRChat's Quick Menu up and the mouse free, with the side tiles alone and with a page open beside them: a point goes to ours only on a part
/// of ours that is pressed there, and every part's middle is ours (its buttons still work).
#[test]
fn with_the_quick_menu_open_only_our_parts_take_the_mouse() {
    let _alone = windows_alone();
    let client = vec2(1280.0, 720.0);
    for sheet in [false, true] {
        let (panels, windows, stand_in, origin) = put_up(Around::QuickMenu, client, sheet);
        hit_testing_reads_the_pixels(origin, &stand_in);
        let seen = grid(&windows, &stand_in, origin, client);
        let ours = seen.iter().filter(|(_, z)| z.is_some()).count();
        eprintln!("quick menu, page {sheet}: {} points, {} reach VRChat, {ours} ours", seen.len(), seen.len() - ours); // i18n: not shown (a test's measurement)
        for (p, zone) in &seen {
            if zone.is_some() {
                assert!(hit(&panels, *p).is_some(), "page {sheet}: {p:?} goes to {zone:?}, where nothing of ours is pressed");
            }
        }
        assert!(ours > 0, "page {sheet}: our parts take the mouse");
        for panel in panels.all().filter(|p| p.shown && !p.zone.passes_clicks()) {
            let middle = panel.placed.rect.center();
            let got = under(POINT { x: origin.x as i32 + middle.x as i32, y: origin.y as i32 + middle.y as i32 });
            assert!(got != stand_in.0, "page {sheet}: the middle of {:?} is ours", panel.zone);
        }
    }
}

/// The menu mismatch corner (Settings › Beta feedback), as the real loop shows it over VRChat's window with the wheel open and with the Quick Menu and a page:
/// only its rows take the mouse, it lies above every part of ours, the centre where VRChat holds the pointer with its wheel open stays VRChat's, and a click on
/// each row's middle is that row.
#[test]
fn the_mismatch_corner_takes_only_its_rows_and_never_the_wheel_s_centre() {
    let _alone = windows_alone();
    for (open, client) in [(Around::Wheel, vec2(1280.0, 720.0)), (Around::Wheel, vec2(1920.0, 1080.0)), (Around::QuickMenu, vec2(1280.0, 720.0)), (Around::QuickMenu, vec2(1000.0, 900.0))] {
        let (_panels, windows, stand_in, origin) = put_up(open, client, open == Around::QuickMenu);
        let mut corner = Corner::default();
        corner.show(true, origin, client, &[], Instant::now(), &mut WidgetCtx::default());
        corner.raise();
        pump();
        let hwnd = corner.window.as_ref().expect("its window").hwnd; // i18n: not shown (a menu mismatch report's line)
        let (rect, zoom) = Corner::rect(client);
        let mut points: Vec<Pos2> = (0..(client.y as i32 / 6)).flat_map(|y| (0..(client.x as i32 / 6)).map(move |x| pos2(x as f32 * 6.0 + 3.0, y as f32 * 6.0 + 3.0))).collect();
        let centre = pos2((client.x / 2.0).floor(), (client.y / 2.0).floor());
        points.push(centre);
        let (mut on_corner, mut on_ours) = (0, 0);
        for p in points {
            let got = under(POINT { x: origin.x as i32 + p.x as i32, y: origin.y as i32 + p.y as i32 });
            if got == hwnd {
                on_corner += 1;
                // A row's edge is smoothed over a pixel or so.
                let q = ((p - rect.min) / zoom).to_pos2();
                let on_row = [0.0, -2.0, 2.0].iter().any(|dy| {
                    [q + vec2(0.0, dy / zoom), q + vec2(dy / zoom, 0.0)].into_iter().any(|q| Corner::row_at(q).is_some() || Corner::close_at(q) || Corner::fold_at(q, false))
                });
                assert!(rect.expand(2.0).contains(p) && on_row, "{open:?} {client:?}: {p:?} goes to the corner off its rows and its X"); // i18n: not shown (a menu mismatch report's line)
            } else if got != stand_in.0 {
                assert!(windows.zone_of(got).is_some(), "{open:?} {client:?}: {p:?} goes to a window neither ours nor VRChat's: {}", whose(got)); // i18n: not shown (a menu mismatch report's line)
                assert!(open != Around::Wheel, "{open:?} {client:?}: with the wheel open {p:?} goes to a part of ours"); // i18n: not shown (a menu mismatch report's line)
                on_ours += 1;
            }
        }
        eprintln!("mismatch corner, {open:?} {client:?}: {on_corner} points on its rows, {on_ours} on our parts"); // i18n: not shown (a test's measurement)
        assert!(on_corner > 0);
        if open == Around::Wheel {
            assert_eq!(under(POINT { x: origin.x as i32 + centre.x as i32, y: origin.y as i32 + centre.y as i32 }), stand_in.0, "{open:?} {client:?}: the centre, where VRChat holds the pointer with its wheel open, is VRChat's");
        } // i18n: not shown (a menu mismatch report's line)
        for kind in crate::mismatch::Kind::ALL {
            let i = crate::mismatch::Kind::ALL.iter().position(|k| *k == kind).expect("a kind");
            let middle = rect.min + Corner::row_middle(i).to_vec2() * zoom;
            let screen = (origin.x as i32 + middle.x as i32, origin.y as i32 + middle.y as i32);
            assert_eq!(under(POINT { x: screen.0, y: screen.1 }), hwnd, "{open:?} {client:?}: the middle of {kind:?} is the corner's, above everything of ours"); // i18n: not shown (a menu mismatch report's line)
            assert_eq!(corner.clicked(screen), Some(kind), "{open:?} {client:?}: a click there is {kind:?}"); // i18n: not shown (a menu mismatch report's line)
            assert!(!corner.close_clicked(screen));
        }
        // Batch 1216 [13]: its X takes the mouse too, and is no row.
        let x = rect.min + Corner::close_middle().to_vec2() * zoom;
        let screen = (origin.x as i32 + x.x as i32, origin.y as i32 + x.y as i32);
        assert_eq!(under(POINT { x: screen.0, y: screen.1 }), hwnd, "{open:?} {client:?}: the X is the corner's"); // i18n: not shown (a menu mismatch report's line)
        assert!(corner.close_clicked(screen) && corner.clicked(screen).is_none(), "{open:?} {client:?}: a click there closes it"); // i18n: not shown (a menu mismatch report's line)
        // Batch 1235: the arrow beside it folds it; folded, its handle alone takes the mouse, in the same corner of the window.
        let on = |at: Pos2, rect: egui::Rect| ((origin.x + rect.min.x) as i32 + (at.x * zoom) as i32, (origin.y + rect.min.y) as i32 + (at.y * zoom) as i32);
        let arrow = on(Corner::fold_middle(), rect);
        assert_eq!(under(POINT { x: arrow.0, y: arrow.1 }), hwnd);
        assert!(corner.fold_clicked(arrow) && !corner.close_clicked(arrow) && corner.clicked(arrow).is_none());
        corner.folded = true;
        corner.show(true, origin, client, &[], Instant::now(), &mut WidgetCtx::default());
        corner.raise();
        pump();
        let hwnd = corner.window.as_ref().expect("its window").hwnd; // i18n: not shown (a menu mismatch report's line)
        let small = corner.shown_at().expect("shown");
        assert!(small.width() < rect.width() / 4.0 && small.height() < rect.height() / 4.0, "{small:?}");
        assert!((small.left() - rect.left()).abs() < 1.0 && small.bottom() <= client.y, "{small:?} {rect:?}");
        let handle = on((Corner::HANDLE / 2.0).to_pos2(), small);
        assert_eq!(under(POINT { x: handle.0, y: handle.1 }), hwnd);
        assert!(corner.fold_clicked(handle) && corner.clicked(handle).is_none() && !corner.close_clicked(handle));
        assert_ne!(under(POINT { x: arrow.0, y: arrow.1 }), hwnd, "what it covered is VRChat's again");
    }
}

/// Where the corner lies: in the window, in its bottom part (VRChat's hints are in its top corners), on no part of any of our menus' layouts.
#[test]
fn the_mismatch_corner_lies_on_nothing_of_ours_nor_on_vrchat_s_hints() {
    for client in [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(960.0, 540.0), vec2(1000.0, 900.0), vec2(1000.0, 1000.0), vec2(1280.0, 800.0), vec2(2560.0, 1080.0), vec2(3440.0, 1440.0), vec2(800.0, 600.0)] {
        let (rect, _) = Corner::rect(client);
        let column = egui::Rect::from_min_max(pos2(0.0, client.y * 0.3), pos2(rect.right() + 8.0, client.y));
        let blocking: Vec<(Zone, egui::Rect)> = [zones::layout_as(Around::QuickMenu, client, true), zones::layout(Around::QuickMenu, client), zones::layout(Around::Wheel, client)]
            .concat()
            .into_iter()
            .filter(|p| p.rect.intersects(column))
            .map(|p| (p.zone, p.rect))
            .collect();
        eprintln!("corner {client:?}: {rect:?}; in its column: {blocking:?}"); // i18n: not shown (a test's measurement)
        assert!(egui::Rect::from_min_size(pos2(0.0, 0.0), client).contains_rect(rect), "{client:?}: in the window"); // i18n: not shown (a menu mismatch report's line)
        assert!(rect.top() >= client.y * 0.3, "{client:?}: clear of VRChat's hints in the top corners"); // i18n: not shown (a menu mismatch report's line)
        let parts = [zones::layout_as(Around::QuickMenu, client, true), zones::layout(Around::QuickMenu, client), zones::layout(Around::Wheel, client)].concat();
        for part in parts.iter().chain(zones::place(Zone::SheetHint, client).iter()) {
            assert!(!part.rect.intersects(rect), "{client:?}: the corner {rect:?} lies on {:?} {:?}", part.zone, part.rect); // i18n: not shown (a menu mismatch report's line)
        }
    }
}

/// Batch 1216 [13]: with VRChat's camera open the column of tiles fills the left side from top to foot (the Links tile under the QR code's reaches the
/// bottom left corner, batch 1215). The corner then lies on none of the tiles, nor on the camera's panel and its buttons: at the bottom right, where
/// the window has room; a list opened from a tile, while it shows, also.
#[test]
fn with_vrchat_s_camera_open_the_mismatch_corner_lies_on_no_tile() {
    for client in [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(2560.0, 1440.0), vec2(1600.0, 900.0), vec2(2560.0, 1080.0), vec2(1280.0, 800.0)] {
        let s = client.y / 720.0;
        let panel = egui::Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), vec2(616.0, 350.0) * s);
        let parts = zones::camera_on_screen(panel, client);
        let links = parts.iter().find(|p| p.zone == Zone::CameraLinks).map(|p| p.rect).expect("the Links tile");
        if client.x / client.y < 2.0 {
            assert!(Corner::rect(client).0.intersects(links), "{client:?}: the case of batch 1215: the corner of the menus lies on the Links tile");
        }
        let keep_off = camera_keep_off(panel, client, |_| false);
        let (rect, _) = Corner::place(client, &keep_off);
        eprintln!("corner with the camera {client:?}: {rect:?}"); // i18n: not shown (a test's measurement)
        assert!(egui::Rect::from_min_size(pos2(0.0, 0.0), client).contains_rect(rect) && rect.top() >= client.y * 0.3, "{client:?}: in the window's bottom part");
        assert!(!rect.intersects(panel), "{client:?}: off VRChat's camera");
        let opens = [Zone::CameraFramingPicker, Zone::CameraShareDesk, Zone::CameraLinkList];
        for part in parts.iter().filter(|p| !opens.contains(&p.zone)) {
            assert!(!part.rect.intersects(rect), "{client:?}: the corner {rect:?} lies on {:?} {:?}", part.zone, part.rect);
        }
        // Its place stays the same from turn to turn for the same camera.
        assert_eq!(Corner::place(client, &keep_off).0, rect);
    }
}

/// Enzo, 2026-11-15 (L-desk-camera): with VRChat's camera panel open on the desktop the mouse is free, as with the Quick Menu. N4N0's column at the panel's left
/// takes a plain click on each of its tools; every other point of the window, the camera's picture and VRChat's own buttons under it above all, is VRChat's, also
/// while the corners round the panel say a code is looked for (their window lets every click through).
#[test]
fn with_vrchat_s_camera_open_only_the_column_takes_the_mouse() {
    let _alone = windows_alone();
    for (client, panel) in [
        (vec2(1280.0, 720.0), egui::Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0))),
        (vec2(1920.0, 1080.0), egui::Rect::from_min_max(pos2(498.0, 277.5), pos2(1422.0, 802.5))),
    ] {
        for looking in [false, true] {
            let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
            snap.steamvr.running = false;
            snap.camera_open_said = Some(true);
            if looking {
                snap.camera_tools.qr = crate::controller::camera_tools::Qr::Looking;
            } else {
                // Batch 1209: an avatar known without the capture kit: its two tiles beside the 3D pictures take the mouse too.
                snap.worn_kit = Some(false);
            }
            let (panels, windows, stand_in, origin) = put_up_as(Around::Camera, client, false, zones::camera_on_screen(panel, client), snap);
            hit_testing_reads_the_pixels(origin, &stand_in);
            let mut column = vec![Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraQr, Zone::CameraLinks, Zone::CameraTranslate, Zone::CameraFraming];
            if orbiters_core::here::HERE.video_recording {
                column.extend([Zone::CameraVideo, Zone::CameraFirstPerson]);
            }
            if !looking {
                column.extend([Zone::CameraKitDemo, Zone::CameraKitAdd]);
            }
            assert_eq!(panels.all().any(|p| p.zone == Zone::CameraKitAdd && p.shown), !looking, "{client:?}: the kit tiles only without the kit");
            for zone in column.iter().copied() {
                let part = panels.all().find(|p| p.zone == zone && p.shown).unwrap_or_else(|| panic!("{client:?}: no {zone:?}"));
                let middle = part.placed.rect.center();
                let got = under(POINT { x: origin.x as i32 + middle.x as i32, y: origin.y as i32 + middle.y as i32 });
                assert_eq!(windows.list.get(&zone).map(|w| w.hwnd), Some(got), "{client:?}: a click on {zone:?} is not ours");
                assert_eq!(hit(&panels, middle).map(|(i, _)| panels.all().nth(i).expect("a part").zone), Some(zone), "{client:?}: the pointer on {zone:?} is not on it");
            }
            assert_eq!(panels.all().any(|p| p.zone == Zone::CameraScan && p.shown), looking, "the corners show while a code is looked for, and only then");
            let seen = grid(&windows, &stand_in, origin, client);
            let ours = seen.iter().filter(|(_, z)| z.is_some()).count();
            eprintln!("camera {client:?}, looking {looking}: {} points, {} reach VRChat, {ours} ours", seen.len(), seen.len() - ours); // i18n: not shown (a test's measurement)
            let k = panel.height() / 350.0;
            let buttons = egui::Rect::from_min_max(pos2(panel.left() + 51.0 * k, panel.bottom()), pos2(panel.right() + 25.0 * k, panel.bottom() + 86.0 * k));
            for (p, zone) in &seen {
                if zone.is_some() {
                    assert!(hit(&panels, *p).is_some(), "{client:?}: {p:?} goes to {zone:?}, where nothing of ours is pressed");
                    assert!(column.contains(&zone.unwrap()) || matches!(zone, Some(Zone::CameraAct | Zone::CameraTimer)), "{client:?}: {p:?} goes to {zone:?}");
                }
                if panel.expand(2.0).contains(*p) || buttons.contains(*p) {
                    assert_eq!(*zone, None, "{client:?}: {p:?}, on VRChat's camera, goes to ours");
                }
            }
            assert!(ours > 0);
        }
    }
}

/// The camera's column is the person's: a VRChat the add-on started (main's or a side session's, lent to the app or not) never gets it, as an agent clicks on
/// that panel; and the setting turns it off.
#[test]
fn the_camera_column_is_only_for_the_person_s_own_vrchat() {
    let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
    snap.vrchat.pid = Some(4242);
    assert!(camera_tools_here(&snap));
    snap.bridge.driven = vec![17, 4242];
    assert!(!camera_tools_here(&snap), "a VRChat the add-on drives");
    snap.bridge.driven = vec![17];
    assert!(camera_tools_here(&snap), "the add-on drives another one beside it");
    snap.settings.orbit.camera_tiles = false;
    assert!(!camera_tools_here(&snap), "turned off in Settings");
}

/// L-deskcam-glitch, the column's lag: at rest beside VRChat's camera panel at Enzo's screen size (2560 x 1440), a turn of the loop paints nothing and moves no
/// window, and costs little; when a recording starts, only what changed is painted again (Record and the words). Measured times are printed for the report.
#[test]
fn the_camera_column_at_rest_costs_a_turn_nothing_and_a_change_only_its_parts() {
    let _alone = windows_alone();
    for client in [vec2(1280.0, 720.0), vec2(2560.0, 1440.0)] {
        let panel = egui::Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), vec2(616.0, 350.0) * client.y / 720.0);
        let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        snap.steamvr.running = false;
        snap.camera_open_said = Some(true);
        snap.worn_kit = Some(true);
        let places = zones::camera_on_screen(panel, client);
        let (mut panels, mut windows, _stand_in, origin) = put_up_as(Around::Camera, client, false, places.clone(), snap.clone());
        let turn = |panels: &mut Panels, windows: &mut Windows, snap: &Snapshot| {
            let began = Instant::now();
            pump();
            panels.set_open(Some(Around::Camera), places.clone(), snap);
            panels.follow(snap, 0);
            panels.menu_turn(snap);
            panels.step_springs(0.008);
            let moved: Vec<POINT> = windows.list.values().map(|w| w.at).collect();
            windows.show(panels, snap, origin, Some(Around::Camera));
            let still = windows.list.values().map(|w| w.at).collect::<Vec<_>>() == moved;
            (began.elapsed(), still)
        };
        for _ in 0..20 {
            turn(&mut panels, &mut windows, &snap);
        }
        let painted = windows.painted;
        let mut at_rest = Vec::new();
        for _ in 0..200 {
            let (took, still) = turn(&mut panels, &mut windows, &snap);
            assert!(still, "{client:?}: a window moved at rest");
            at_rest.push(took.as_secs_f64() * 1000.0);
        }
        assert_eq!(windows.painted, painted, "{client:?}: a part was painted again with nothing changed");
        // A recording starts: Record becomes its clock and Stop, and the words under the tiles say so.
        let mut counting = snap.clone();
        counting.capture.state = crate::state::CaptureState::Recording;
        let (took, _) = turn(&mut panels, &mut windows, &counting);
        let repainted = windows.painted - painted;
        at_rest.sort_by(f64::total_cmp);
        let (median, worst) = (at_rest[at_rest.len() / 2], at_rest[at_rest.len() - 1]);
        eprintln!("column turn {client:?}: at rest median {median:.3} ms, slowest {worst:.3} ms; recording-starts turn {:.3} ms, {repainted} parts painted", took.as_secs_f64() * 1000.0); // i18n: not shown (a test's measurement)
        assert!((1..=3).contains(&repainted), "{client:?}: a recording starting painted {repainted} parts");
        assert!(median < 4.0, "{client:?}: a turn at rest takes {median} ms");
    }
}

/// The loop never waits for the capture: asking for looks and taking their answers return at once, while the looks' thread is busy failing to capture a window
/// that cannot be captured (and so sleeps between tries).
#[test]
fn asking_for_looks_never_waits_for_the_capture() {
    let looker = Looker::start();
    let ask = Ask { window: 0x7fff_fff0, pid: 0, client: vec2(2560.0, 1440.0), menus: true, menu_every: Duration::ZERO, camera: true, shown: None, open: true };
    let mut slowest = Duration::ZERO;
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(400) {
        let t = Instant::now();
        looker.ask(Some(ask));
        let answers = looker.answers();
        slowest = slowest.max(t.elapsed());
        assert!(answers.is_empty(), "nothing can be looked at in no window");
        std::thread::sleep(Duration::from_millis(8));
    }
    looker.ask(None);
    eprintln!("asking for looks: slowest {:.3} ms", slowest.as_secs_f64() * 1000.0); // i18n: not shown (a test's measurement)
    assert!(slowest < Duration::from_millis(5), "{slowest:?}");
}

/// r20/test-crash, 2026-11-22: the desktop tests died twice of an access violation. Windows Graphics Capture's objects live in the process's
/// multithreaded apartment (MTA). A thread that does not join it itself ([`super::super::desk_translate::frame_of`]'s, the translation's
/// reading thread) has one only while another thread is in it; when the last thread that joined it ends (the looks thread joins it with
/// `RoInitialize` and never leaves), COM tears the apartment down under objects still in use. Made in a child process, so a fault fails this
/// test instead of ending the run: a thread joins the MTA and ends while this one holds a frame pool, then the pool is closed and another made.
#[test]
fn capture_objects_outlive_the_last_thread_that_joined_the_mta() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "overlay::orbit::desktop::tests::the_mta_left_under_a_frame_pool", "--test-threads=1", "--nocapture"])
        .env("ORBITERS_TEST_MTA_CHILD", "1")
        .output()
        .unwrap();
    let text = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the child ended with {:?}:\n{text}", output.status.code().map(|c| format!("{:#x}", c as u32)));
    assert!(text.contains("no Direct3D device here") || text.contains("a frame pool made after the MTA's last member left"), "{text}");
    assert!(!text.contains("[test-crash]"), "{text}");
}

#[test]
#[ignore = "run in a child process by capture_objects_outlive_the_last_thread_that_joined_the_mta"]
fn the_mta_left_under_a_frame_pool() {
    if std::env::var_os("ORBITERS_TEST_MTA_CHILD").is_none() {
        return;
    }
    let (joined_tx, joined) = std::sync::mpsc::channel();
    let (leave_tx, leave) = std::sync::mpsc::channel::<()>();
    let member = std::thread::spawn(move || {
        // SAFETY: joins the MTA as the looks thread does, and ends without leaving it, as that thread does.
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        joined_tx.send(()).unwrap();
        let _ = leave.recv();
    });
    joined.recv().unwrap();
    // This thread never joins an apartment: as frame_of's.
    let Ok(gpu) = Gpu::new() else {
        println!("no Direct3D device here");
        return;
    };
    let size = windows::Graphics::SizeInt32 { Width: 8, Height: 8 };
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, size).expect("a frame pool");
    let mark = crate::test_crash::dlls_noted_count();
    leave_tx.send(()).unwrap();
    member.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let unloaded = crate::test_crash::dlls_unloaded_since(mark);
    println!("DLLs unloaded since the MTA's last member left: {unloaded:?}");
    assert!(!unloaded.iter().any(|d| d.eq_ignore_ascii_case("GraphicsCapture.dll")), "the capture's code went under its objects: {unloaded:?}");
    let again = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, size).expect("another frame pool");
    let _ = pool.Close();
    let _ = again.Close();
    drop(gpu);
    println!("a frame pool made after the MTA's last member left, and both closed");
}

#[test]
fn what_comes_into_view_says_so_and_the_pointer_goes_back_over_it() {
    let at = POINT { x: 0, y: 0 };
    let mut list = HashMap::new();
    list.insert(Zone::WheelWorlds, clear_window());
    list.insert(Zone::BloomPeople, clear_window());
    let mut pointer = clear_window();
    let (ring, bloom, arrow) = (list[&Zone::WheelWorlds].hwnd, list[&Zone::BloomPeople].hwnd, pointer.hwnd);

    // The ring, with the pointer put up over it.
    assert!(place_in_order(&mut list, &[(Zone::WheelWorlds, at, 255)]));
    pointer.place(at, 255);
    assert_eq!(from_the_top(&[ring, bloom, arrow]), [arrow, ring]);
    // Nothing new: nothing to raise, nothing moves.
    assert!(!place_in_order(&mut list, &[(Zone::WheelWorlds, at, 255)]));

    // The second ring blooms: it lands over the pointer, as Enzo saw, and is said to have.
    assert!(place_in_order(&mut list, &[(Zone::WheelWorlds, at, 255), (Zone::BloomPeople, at, 255)]));
    assert_eq!(from_the_top(&[bloom, arrow])[0], bloom, "what the raise below is for");
    pointer.raise();
    assert_eq!(from_the_top(&[ring, bloom, arrow]), [arrow, bloom, ring]);
}

// --------------------------------------------------------------------------------------------- L-fullscreen-resize

use super::super::{Action, Pressed, Sheet};

/// VRChat's camera panel's rim in a window of `client`: centred, scaling with the window (measured at 960 x 540, 1280 x 720 and 1920 x 1080, `done7-deskcam.md`).
fn camera_rim(client: Vec2) -> egui::Rect {
    egui::Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), vec2(616.0, 350.0) * client.y / 720.0)
}

/// What is up over the stand-in: VRChat's menu, and what of ours shows with it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Up {
    /// The Quick Menu with its side tiles alone.
    Tiles,
    /// The Quick Menu with this page open beside its tiles.
    Page(Sheet),
    /// The 3D worlds' page, its list scrolled down: Enzo's picture (`logs7/fullscreen-resize.png`).
    WorldsList,
    /// The 3D worlds' page on a world chosen, with its small 3D view.
    WorldChosen,
    /// VRChat's wheel with our ring.
    Wheel,
    /// A page opened from the wheel.
    WheelPage,
    /// VRChat's camera with our column at its left.
    Camera,
}

impl Up {
    fn name(self) -> String {
        match self {
            Up::Page(sheet) => format!("page-{sheet:?}").to_lowercase(),
            other => format!("{other:?}").to_lowercase(),
        }
    }
}

/// What a part had that a change of the window's size must leave as it was.
#[derive(Debug, PartialEq)]
struct Held {
    sheet: Option<Sheet>,
    title: String,
    scroll: f32,
    world: Option<(crate::overlay::worlds::panel::Page, String, bool)>,
    list: Option<f32>,
}

/// The desktop's parts as [`run`] turns them, over a stand-in for VRChat's window that is moved and resized for real through Windows: each turn reads its client
/// area's size and place back as `run` does ([`client_size`], [`client_origin`]) and lays everything out from them.
struct Rig {
    panels: Panels,
    windows: Windows,
    /// The menu mismatch corner, on as a tester has it: it follows the window as every part does.
    corner: Corner,
    stand_in: StandIn,
    snap: Snapshot,
    open: Around,
    up: Up,
}

impl Rig {
    fn new(up: Up, client: Vec2) -> Self {
        let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let open = match up {
            Up::Wheel | Up::WheelPage => Around::Wheel,
            Up::Camera => Around::Camera,
            _ => Around::QuickMenu,
        };
        if up == Up::Camera {
            snap.steamvr.running = false;
            snap.camera_open_said = Some(true);
        }
        let stand_in = StandIn::new(off_screen(client), client);
        let mut rig = Self { panels: Panels::new(Arc::new(crate::screenshot::Still), 1.0, true), windows: Windows::default(), corner: Corner::default(), stand_in, snap, open, up };
        rig.settle("the menu's parts");
        let snap = rig.snap.clone();
        match up {
            Up::Page(sheet) => {
                if sheet == Sheet::Menu {
                    rig.panels.stage.host.menu.page = orbiters_n4n0_core::menu::Page::States;
                }
                rig.panels.open_sheet(sheet, "", &snap);
            }
            Up::WheelPage => rig.panels.open_sheet(Sheet::All, "", &snap),
            Up::WorldsList | Up::WorldChosen => {
                rig.panels.act(Action::Worlds, &snap, &mut Pressed::default());
                assert_eq!(rig.panels.facts.sheet, Some(Sheet::Worlds), "the 3D worlds' page opened");
                let listing = (1..=40)
                    .map(|n| format!(r#"{{"slot":{n},"key":{n},"id":{n},"worldId":"wrld_00000000-0000-0000-0000-{n:012}","name":"World {n}","author":"Maker {n}","uploader":"a","view":{{"position":[0,1,0],"target":[0,1,1]}}}}"#))
                    .collect::<Vec<_>>()
                    .join(",");
                let entries = crate::overlay::worlds::catalog::parse(&format!(r#"{{"previews":[{listing}]}}"#)).expect("a listing");
                // The page's own read of the listing first: what it brings would replace this one, and take the list back to its top, at any moment.
                let began = Instant::now();
                while rig.panels.stage.worlds.as_ref().is_some_and(|w| w.listing_read_for_test()) {
                    assert!(began.elapsed() < Duration::from_secs(30), "the listing's read never ended");
                    rig.turn();
                    std::thread::sleep(Duration::from_millis(20));
                }
                let worlds = rig.panels.stage.worlds.as_mut().expect("the worlds' page");
                worlds.listing_for_test(entries.clone());
                rig.settle("its list");
                if up == Up::WorldsList {
                    // The list knows how far it goes once it has drawn the 40 worlds: until then a scroll is held at its top.
                    let began = Instant::now();
                    while rig.panels.stage.worlds.as_ref().is_some_and(|w| w.list_scroll_for_test() < 260.0) {
                        assert!(began.elapsed() < Duration::from_secs(20), "the list never scrolled");
                        if let Some(worlds) = rig.panels.stage.worlds.as_mut() {
                            worlds.scroll_by(260.0 - worlds.list_scroll_for_test());
                        }
                        rig.turn();
                        std::thread::sleep(Duration::from_millis(5));
                    }
                } else {
                    rig.panels.stage.worlds.as_mut().expect("the worlds' page").pick_for_test(entries[6].clone());
                }
            }
            _ => {}
        }
        rig.settle("everything at rest");
        if up == Up::WorldsList {
            assert!(rig.held().list.is_some_and(|s| s > 100.0), "the list is scrolled down: {:?}", rig.held());
            assert!(!rig.panels.stage.worlds.as_ref().is_some_and(|w| w.listing_read_for_test()), "no read of the listing under way");
        }
        rig
    }

    fn client(&self) -> Vec2 {
        client_size(self.stand_in.0)
    }

    fn origin(&self) -> Pos2 {
        client_origin(self.stand_in.0)
    }

    /// Where the parts go in a window of `client`, as `run` lays them.
    /// What the corner keeps clear of, as `run` has it.
    fn keep_off(&self, client: Vec2) -> Vec<egui::Rect> {
        match self.open {
            Around::Camera => camera_keep_off(camera_rim(client), client, |z| self.panels.all().any(|p| p.zone == z && p.shown)),
            _ => Vec::new(),
        }
    }

    fn places(&self, client: Vec2) -> Vec<Placed> {
        match self.open {
            Around::Camera => zones::camera_on_screen(camera_rim(client), client),
            menu => zones::layout_as(menu, client, self.snap.settings.orbit.layout == orbiters_core::settings::OrbitLayout::Strip),
        }
    }

    /// One turn of [`run`]'s loop, from the window as it is now.
    fn turn(&mut self) {
        pump();
        let (client, origin) = (self.client(), self.origin());
        let places = self.places(client);
        self.panels.takeover_place = zones::place(Zone::Takeover, client);
        self.panels.back_place = zones::place(Zone::SheetBack, client);
        self.panels.hint_place = zones::place(Zone::SheetHint, client);
        self.panels.set_open(Some(self.open), places, &self.snap);
        self.panels.follow(&self.snap, 0);
        self.panels.menu_turn(&self.snap);
        self.panels.step_springs(0.05);
        // As `run`: the corner each turn at the window's size, clear of VRChat's camera and our tiles round it, back on top when a part came into view.
        let keep_off = self.keep_off(client);
        self.corner.show(true, origin, client, &keep_off, Instant::now(), &mut WidgetCtx::default());
        if self.windows.show(&mut self.panels, &self.snap, origin, Some(self.open)).0 {
            self.corner.raise();
        }
    }

    fn at_rest(&self) -> bool {
        self.panels.all().filter(|p| p.shown).all(|p| p.painted && p.appear.settled()) && (!self.panels.sheet_open() || self.panels.takeover.as_ref().is_some_and(|p| p.painted))
    }

    fn settle(&mut self, what: &str) {
        let began = Instant::now();
        loop {
            self.turn();
            if self.at_rest() {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{:?} {what}: it never came", self.up);
            std::thread::sleep(Duration::from_millis(2));
        }
        // A few more, for what loads on a first picture.
        for _ in 0..3 {
            self.turn();
        }
    }

    /// VRChat's window goes to `at` with a client area of `client`, through Windows, as full screen, maximising, a drag or a change of screen does.
    fn change(&mut self, at: POINT, client: Vec2) {
        // SAFETY: the stand-in's own window.
        unsafe {
            SetWindowPos(self.stand_in.0, None, at.x, at.y, client.x as i32, client.y as i32, SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER)
                .expect("the stand-in moves");
        }
        pump();
        assert_eq!(self.client(), client, "Windows gave the stand-in another size");
    }

    fn held(&self) -> Held {
        let worlds = self.panels.stage.worlds.as_ref().filter(|_| self.panels.facts.sheet == Some(Sheet::Worlds));
        Held {
            sheet: self.panels.facts.sheet,
            title: self.panels.facts.sheet_title.clone(),
            scroll: self.panels.facts.gallery_scroll,
            world: worlds.and_then(|w| w.shown_world_for_test()),
            list: worlds.map(|w| w.list_scroll_for_test()),
        }
    }

    /// What is wrong with what shows now: a part not where the window's size puts it, a window of ours not where its part is or of another size, a window up with no
    /// part, a part up with no window.
    fn wrong(&self, when: &str) -> Vec<String> {
        let (client, origin) = (self.client(), self.origin());
        let mut wants: HashMap<Zone, Placed> = self.places(client).into_iter().map(|p| (p.zone, p)).collect();
        for zone in [Zone::Takeover, Zone::SheetBack, Zone::SheetHint] {
            if let Some(place) = zones::place(zone, client) {
                wants.insert(zone, place);
            }
        }
        let mut wrong = Vec::new();
        for panel in self.panels.all() {
            if let Some(want) = wants.get(&panel.zone) {
                if panel.placed.rect != want.rect {
                    wrong.push(format!("{when}: {:?} lies at {:?}, the window puts it at {:?}", panel.zone, panel.placed.rect, want.rect));
                }
            }
            if !(panel.shown && panel.painted) {
                continue;
            }
            match self.windows.shown_geom(panel.zone) {
                Some((win_at, win_size)) => {
                    let (_, at, _) = placed_at(panel, origin);
                    if win_at != at || win_size.cx != panel.px[0] as i32 || win_size.cy != panel.px[1] as i32 {
                        wrong.push(format!("{when}: the window of {:?} is at {win_at:?} {win_size:?}, its part at {at:?} {:?}", panel.zone, panel.px));
                    }
                }
                None => wrong.push(format!("{when}: {:?} shows with no window up", panel.zone)),
            }
        }
        for (zone, window) in &self.windows.list {
            if window.shown && !self.panels.all().any(|p| p.zone == *zone && p.shown && p.painted) {
                wrong.push(format!("{when}: the window of {zone:?} shows with no part of it up"));
            }
        }
        if self.windows.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).is_some_and(|w| w.shown())
            && !self.panels.all().any(|p| p.zone == Zone::Takeover && p.shown && p.painted)
        {
            wrong.push(format!("{when}: the GPU window of Takeover shows with no part of it up"));
        }
        // The mismatch corner: where this size puts it, at its size, on no part of ours that shows (batch 1216 [13]: also with VRChat's camera open).
        let (rect, _) = Corner::place(client, &self.keep_off(client));
        for part in self.panels.all().filter(|p| p.shown && p.painted && !matches!(p.zone, Zone::Takeover | Zone::SheetBack) && !p.zone.passes_clicks()) {
            if part.placed.rect.intersects(rect) {
                wrong.push(format!("{when}: the mismatch corner {rect:?} lies on {:?} {:?}", part.zone, part.placed.rect));
            }
        }
        let at = POINT { x: (origin.x + rect.min.x) as i32, y: (origin.y + rect.min.y) as i32 };
        let size = [rect.width().ceil() as i32, rect.height().ceil() as i32];
        match self.corner.window.as_ref().filter(|w| w.shown) {
            Some(w) if w.at == at && [w.size.cx, w.size.cy] == size => {}
            Some(w) => wrong.push(format!("{when}: the mismatch corner is at {:?} {:?}, this window puts it at {at:?} {size:?}", w.at, w.size)),
            None => wrong.push(format!("{when}: the mismatch corner is not up")),
        }
        wrong
    }

    /// What is wrong with the mouse now (the grid test of `done6-deskwheel.md`, at the window's new size): a point that goes to a window of ours where nothing of ours
    /// is pressed, a part whose middle Windows gives to another window than the one of the part the pointer is found on there; with the wheel, any point of ours.
    fn mouse_wrong(&self, when: &str) -> Vec<String> {
        let (client, origin) = (self.client(), self.origin());
        let mut wrong = Vec::new();
        // The corner's own rows take the mouse: each row's middle is the corner's, and the corner's points are left out of the grid of our parts.
        let corner = self.corner.window.as_ref().map(|w| w.hwnd);
        let (rect, zoom) = Corner::place(client, &self.keep_off(client));
        for (i, kind) in crate::mismatch::Kind::ALL.into_iter().enumerate() {
            let middle = rect.min + Corner::row_middle(i).to_vec2() * zoom;
            if Some(under(POINT { x: origin.x as i32 + middle.x as i32, y: origin.y as i32 + middle.y as i32 })) != corner {
                wrong.push(format!("{when}: the middle of the corner's {kind:?} row is not the corner's"));
            }
        }
        let seen = grid_besides(&self.windows, &self.stand_in, origin, client, corner);
        for (p, zone) in &seen {
            if zone.is_some() && (self.open == Around::Wheel || hit(&self.panels, *p).is_none()) {
                wrong.push(format!("{when}: {p:?} goes to {zone:?}, where nothing of ours is pressed"));
                break;
            }
        }
        if self.open != Around::Wheel {
            for panel in self.panels.all().filter(|p| p.shown && p.painted && !p.zone.passes_clicks()) {
                let middle = panel.placed.rect.center();
                let got = under(POINT { x: origin.x as i32 + middle.x as i32, y: origin.y as i32 + middle.y as i32 });
                let found = hit(&self.panels, middle).map(|(i, _)| self.panels.all().nth(i).expect("a part").zone);
                let window = found.and_then(|z| self.windows.hwnd_of(z));
                // The beta's mismatch corner lies on no part of ours, VRChat's camera's column included (batch 1216 [13]; batch 1215 let it lie
                // on the Links tile).
                if window != Some(got) {
                    // What tells a window lying under another from a window with nothing painted there.
                    let ours: Vec<HWND> = self.windows.all_hwnds();
                    let order: Vec<Zone> = from_the_top(&ours).iter().filter_map(|h| self.windows.zone_of(*h)).collect();
                    let facts = found.and_then(|z| self.windows.list.get(&z)).map(|w| {
                        let (x, y) = (origin.x as i32 + middle.x as i32 - w.at.x, origin.y as i32 + middle.y as i32 - w.at.y);
                        let inside = x >= 0 && y >= 0 && x < w.size.cx && y < w.size.cy;
                        // SAFETY: the DIB section holds the window's pixels while it lives; read inside them only.
                        let alpha = inside.then(|| unsafe { *w.bits.add(((y * w.size.cx + x) * 4 + 3) as usize) });
                        format!("its window shown {} at {:?} size {:?} alpha {}, its pixel there alpha {alpha:?}", w.shown, w.at, w.size, w.alpha)
                    });
                    wrong.push(format!(
                        "{when}: the middle of {:?} is found on {found:?}, and Windows gives it to {} ({}; ours from the top: {order:?})",
                        panel.zone,
                        if got == self.stand_in.0 { "VRChat".to_string() } else { self.windows.zone_of(got).map_or_else(|| whose(got), |z| format!("{z:?}")) },
                        facts.unwrap_or_default()
                    ));
                }
            }
        }
        wrong
    }

    /// What shows over the window now, as Windows composes it (each window of ours at its place, its pixels with its alpha, in the order they lie) over a stand-in of
    /// the game and of VRChat's menu, saved as `<name>.png` in `ORBITERS_RESIZE_SHOTS` when that is set.
    fn picture(&self, name: &str) {
        let Some(dir) = std::env::var_os("ORBITERS_RESIZE_SHOTS") else { return };
        let (client, origin) = (self.client(), self.origin());
        let (w, h) = (client.x as i32, client.y as i32);
        let mut image = image::RgbImage::from_fn(w as u32, h as u32, |_, y| {
            let t = y as f32 / h as f32;
            image::Rgb([(14.0 + 10.0 * t) as u8, (20.0 + 18.0 * t) as u8, (34.0 + 30.0 * t) as u8])
        });
        let mut fill = |r: egui::Rect, c: [u8; 3], round: bool| {
            for y in r.top().max(0.0) as i32..(r.bottom() as i32).min(h) {
                for x in r.left().max(0.0) as i32..(r.right() as i32).min(w) {
                    let d = (pos2(x as f32 + 0.5, y as f32 + 0.5) - r.center()) / (r.size() / 2.0);
                    if !round || d.length() <= 1.0 {
                        image.put_pixel(x as u32, y as u32, image::Rgb(c));
                    }
                }
            }
        };
        let (center, unit) = zones::frame(self.open, client);
        match self.open {
            Around::Wheel => {
                fill(egui::Rect::from_center_size(center, vec2(200.0, 200.0) * unit), [7, 55, 58], true);
                fill(egui::Rect::from_center_size(center, vec2(96.0, 96.0) * unit), [22, 34, 43], true);
            }
            Around::QuickMenu => {
                let r = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(center + vec2(x0, y0) * unit, center + vec2(x1, y1) * unit);
                fill(r(-351.0, -150.0, 351.0, 186.0), [25, 34, 42], false);
                fill(r(-188.0, -204.0, 188.0, 204.0), [22, 34, 43], false);
            }
            Around::Camera => {
                let rim = camera_rim(client);
                fill(rim, [40, 44, 52], false);
                fill(rim.shrink(8.0 * client.y / 720.0), [120, 150, 170], false);
            }
        }
        let ours: Vec<HWND> = self.windows.list.values().map(|w| w.hwnd).collect();
        for hwnd in from_the_top(&ours).into_iter().rev() {
            let Some(window) = self.windows.list.values().find(|w| w.hwnd == hwnd) else { continue };
            let (ww, wh) = (window.size.cx, window.size.cy);
            // SAFETY: the DIB section holds ww x wh 32-bit pixels while the window lives.
            let bits = unsafe { std::slice::from_raw_parts(window.bits, (ww * wh * 4) as usize) };
            let (ox, oy) = (window.at.x - origin.x as i32, window.at.y - origin.y as i32);
            let k = window.alpha as f32 / 255.0;
            for y in 0..wh {
                for x in 0..ww {
                    let (dx, dy) = (ox + x, oy + y);
                    if dx < 0 || dy < 0 || dx >= w || dy >= h {
                        continue;
                    }
                    let i = ((y * ww + x) * 4) as usize;
                    let a = bits[i + 3] as f32 / 255.0 * k;
                    if a <= 0.0 {
                        continue;
                    }
                    let d = image.get_pixel_mut(dx as u32, dy as u32);
                    for (c, s) in [(0, bits[i + 2]), (1, bits[i + 1]), (2, bits[i])] {
                        d.0[c] = (s as f32 * k + d.0[c] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
        image.save(&path).expect("the picture is saved");
        eprintln!("picture: {}", path.display()); // i18n: not shown (a test's output)
    }
}

/// The changes of VRChat's window a person makes, from a 1280 x 720 window: where its client area goes and its size. Full screen (Alt+Enter, F11 and VRChat's own
/// setting all make the same change: the client area becomes the screen's) and back, maximised and restored, dragged to other sizes and shapes, onto a larger screen
/// with another scale (this process is per-monitor DPI aware, so a new scale is a new size in pixels), the screen's resolution changed, moved without a new size.
fn changes() -> Vec<(&'static str, Vec2, POINT)> {
    // Off every screen, with room for the largest.
    let base = off_screen(vec2(2560.0, 1440.0));
    let at = |dx: i32, dy: i32| POINT { x: base.x + dx, y: base.y + dy };
    vec![
        ("full-screen", vec2(1920.0, 1080.0), at(0, 0)),
        ("windowed-again", vec2(1280.0, 720.0), at(300, 160)),
        ("maximised", vec2(1920.0, 1017.0), at(0, 23)),
        ("restored", vec2(1280.0, 720.0), at(300, 160)),
        ("dragged-wider", vec2(1366.0, 768.0), at(300, 160)),
        ("dragged-taller", vec2(1100.0, 800.0), at(300, 160)),
        ("other-screen", vec2(2560.0, 1440.0), at(0, 0)),
        ("resolution", vec2(1600.0, 900.0), at(0, 0)),
        ("moved", vec2(1600.0, 900.0), at(120, 40)),
        ("windowed-last", vec2(1280.0, 720.0), at(300, 160)),
    ]
}

/// Runs `up` through `changes`, from a 1280 x 720 window: after each change, from the very next turn, every part of ours is where the new window puts it (never at
/// the old size or place, nor a mix of both), and at rest the mouse goes where they are drawn and what they had is still there. Says all that went wrong.
fn follow_through(up: Up, changes: &[(&'static str, Vec2, POINT)], pictures: &[Vec2]) -> Vec<String> {
    let start = vec2(1280.0, 720.0);
    let mut rig = Rig::new(up, start);
    let name = up.name();
    let mut wrong = rig.wrong(&format!("{name} windowed"));
    let held = rig.held();
    rig.picture(&format!("{name}-1280x720-windowed"));
    for (what, client, at) in changes {
        rig.change(*at, *client);
        rig.turn();
        let size = format!("{}x{}", client.x, client.y);
        let shot = pictures.contains(client);
        if shot {
            rig.picture(&format!("{name}-{size}-{what}-first-turn"));
        }
        wrong.extend(rig.wrong(&format!("{name} {what} {size}, the first turn")));
        rig.settle(what);
        if shot {
            rig.picture(&format!("{name}-{size}-{what}"));
        }
        let when = format!("{name} {what} {size}, at rest");
        wrong.extend(rig.wrong(&when));
        wrong.extend(rig.mouse_wrong(&when));
        if rig.panels.sheet_open() || matches!(up, Up::Page(_) | Up::WheelPage | Up::WorldsList | Up::WorldChosen) {
            assert!(rig.panels.takeover.as_ref().is_some_and(|p| p.painted && p.shown), "{when}: the page is still up");
        }
        let now = rig.held();
        if now != held {
            wrong.push(format!("{when}: it had {held:?}, it has {now:?}"));
        }
    }
    wrong
}

/// Enzo, 2026-11-15 (`logs7/fullscreen-resize.png`): the 3D worlds' page open beside VRChat's Quick Menu in a window, and VRChat put in full screen. The page's head
/// and its frame, and the side tiles, came to the full screen's size and place; the page itself (its search, chips and cards) stayed at the window's old size and
/// place, in a corner, over an empty body. Every part must be where the full screen puts it from the next turn on, the list where it was scrolled to, and back.
#[test]
fn the_worlds_page_follows_vrchat_going_full_screen() {
    let _alone = windows_alone();
    let all = changes();
    let his: Vec<_> = all.iter().filter(|(what, _, _)| matches!(*what, "full-screen" | "windowed-again" | "other-screen")).cloned().collect();
    let wrong = follow_through(Up::WorldsList, &his, &[vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(2560.0, 1440.0)]);
    assert!(wrong.is_empty(), "{} things wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Every kind of change of VRChat's window, with every kind of part of ours up: the side tiles alone, a page of each kind (the 3D worlds' list and a world chosen
/// with its small 3D view among them), the wheel's ring, a page from the wheel, the camera's column.
#[test]
fn every_part_follows_every_change_of_vrchat_s_window() {
    let _alone = windows_alone();
    let ups = [
        Up::Tiles,
        Up::WorldsList,
        Up::WorldChosen,
        Up::Page(Sheet::All),
        Up::Page(Sheet::Pictures),
        Up::Page(Sheet::Instances),
        Up::Page(Sheet::Menu),
        Up::Page(Sheet::Social),
        Up::Page(Sheet::Settings),
        Up::Wheel,
        Up::WheelPage,
        Up::Camera,
    ];
    let pictures = [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(2560.0, 1440.0)];
    let mut wrong = Vec::new();
    for up in ups {
        let found = follow_through(up, &changes(), &pictures);
        eprintln!("{up:?}: {} things wrong", found.len()); // i18n: not shown (a test's measurement)
        wrong.extend(found);
    }
    assert!(wrong.is_empty(), "{} things wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// REQUEST15 item 1: ours stay while VRChat's window is on the screen, whoever has the keyboard; they go when it is minimised, hidden, closed or in exclusive
/// full screen; the keys of ours are read only while VRChat has the keyboard. Before, `in_front` hid everything the moment another program was in front.
#[test]
fn ours_stay_while_vrchat_shows_whoever_has_the_keyboard() {
    let other_program_in_front = Presence::of(true, true, false, false);
    assert_eq!(other_program_in_front, Presence { show: true, keyboard: false }, "shown, but nothing typed elsewhere is ours");
    assert_eq!(Presence::of(true, true, false, true), Presence { show: true, keyboard: true }, "VRChat in front: as ever");
    assert_eq!(Presence::of(true, false, false, true), Presence { show: false, keyboard: false }, "minimised or hidden: gone");
    assert_eq!(Presence::of(false, false, false, false), Presence { show: false, keyboard: false }, "closed: gone");
    assert_eq!(Presence::of(true, true, true, true), Presence { show: false, keyboard: false }, "exclusive full screen: gone");
}

/// The window seen as on the screen: shown yes; minimised (Windows keeps it, iconic) or hidden no.
#[test]
fn a_minimised_or_hidden_vrchat_window_is_not_on_the_screen() {
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let game = StandIn::new(off_screen(client), client);
    assert!(on_screen(game.0), "shown");
    // SAFETY: plain calls on the test's own window.
    let _ = unsafe { ShowWindow(game.0, SW_SHOWMINNOACTIVE) };
    assert!(!on_screen(game.0), "minimised");
    // SAFETY: as above.
    let _ = unsafe { ShowWindow(game.0, SW_SHOWNOACTIVATE) };
    assert!(on_screen(game.0), "back");
    // SAFETY: as above.
    let _ = unsafe { ShowWindow(game.0, SW_HIDE) };
    assert!(!on_screen(game.0), "hidden");
}

/// REQUEST15 item 5: the pointer over ours is VRChat's desktop arrow (its tip the hotspot, a notch at its back) in the accent chosen, a cursor of Windows'
/// at its usual sizes, made again only when the accent changes.
#[test]
fn the_pointer_over_ours_is_vrchat_s_arrow_in_the_accent() {
    let accent = egui::Color32::from_rgb(220, 60, 140);
    let px = cursor::picture(24, 1.0, accent);
    let at = |x: usize, y: usize| -> [u8; 4] { let i = (y * 24 + x) * 4; [px[i], px[i + 1], px[i + 2], px[i + 3]] };
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 3);
    assert!(near(at(9, 6), [220, 60, 140, 255]), "the accent inside it: {:?}", at(9, 6));
    assert!(near(at(8, 12), [220, 60, 140, 255]), "both wings: {:?}", at(8, 12));
    assert!(at(2, 2)[3] > 180 && at(2, 2)[0] < 40, "dark outline at the tip: {:?}", at(2, 2));
    for (x, y) in [(17, 17), (18, 18), (23, 0), (0, 23)] {
        assert_eq!(at(x, y)[3], 0, "clear behind its concave tail and round it at {x},{y}");
    }
    for side in [32, 48, 64] {
        assert!(cursor::make(side, accent).is_some(), "a cursor of {side} pixels");
    }
    cursor::follow(accent, 96);
    let first = cursor::current();
    assert!(first.is_some());
    cursor::follow(accent, 96);
    assert_eq!(cursor::current(), first, "the same accent: the same cursor");
    cursor::follow(egui::Color32::from_rgb(10, 200, 120), 96);
    assert_ne!(cursor::current(), first, "another accent: another cursor");
    // verify-r15: the one replaced is destroyed, not leaked; a larger screen scale makes a larger one.
    let mut info = windows::Win32::UI::WindowsAndMessaging::ICONINFO::default();
    // SAFETY: a plain query about a cursor handle; one destroyed only fails.
    assert!(unsafe { windows::Win32::UI::WindowsAndMessaging::GetIconInfo(windows::Win32::UI::WindowsAndMessaging::HICON(first.unwrap().0), &mut info) }.is_err(), "the replaced cursor is gone");
    let second = cursor::current();
    cursor::follow(egui::Color32::from_rgb(10, 200, 120), 192);
    assert_ne!(cursor::current(), second, "another scale: another cursor");
    assert!(cursor::side_for(192) > cursor::side_for(96), "larger at 200 %");
}

/// verify-r15: a kept window handle is VRChat's only while it is of VRChat's process and Unity's class: another window, or one that closed, is not.
#[test]
fn a_window_is_vrchat_s_only_while_its_process_and_class_say_so() {
    let _alone = windows_alone();
    unsafe extern "system" fn plain(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: what the system passed on.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }
    // SAFETY: plain Win32 calls on this test's own hidden window, destroyed below.
    let unity = unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: module.into(), lpszClassName: w!("UnityWndClass"), ..Default::default() });
        CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("UnityWndClass"), w!(""), WS_POPUP, 0, 0, 8, 8, None, None, None, None).expect("a window of Unity's class")
    };
    let me = std::process::id();
    assert!(is_vrchat_window(unity, me), "its process, its class");
    assert!(!is_vrchat_window(unity, me + 1), "another process's VRChat");
    let other = StandIn::new(off_screen(vec2(8.0, 8.0)), vec2(8.0, 8.0));
    assert!(!is_vrchat_window(other.0, me), "another class");
    // SAFETY: made above.
    let _ = unsafe { DestroyWindow(unity) };
    assert!(!is_vrchat_window(unity, me), "closed");
}

/// verify-r15: VRChat's window topmost (its own setting, a tool's): with another program in front ours stay right above it, under a topmost window that
/// covers it, not over that one. And the Alt pointer's hook keeps nothing once VRChat is not in front.
#[test]
fn ours_stay_under_a_topmost_cover_of_a_topmost_vrchat() {
    let _alone = windows_alone();
    use windows::core::{HSTRING, Owned};
    use windows::Win32::System::StationsAndDesktops::{
        CreateDesktopW, SetThreadDesktop, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, HDESK,
    };

    // A system error dialog on the input desktop can override even a successful SetWindowPos.
    // Give these three windows their own real z-order for the duration of this test.
    let name = HSTRING::from(format!("OrbitersTopmostCover-{}", uuid::Uuid::new_v4()));
    let access = DESKTOP_CREATEWINDOW.0 | DESKTOP_ENUMERATE.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0;
    // SAFETY: this test owns the new desktop until its window thread has exited.
    let desktop = unsafe { Owned::new(CreateDesktopW(&name, None, None, Default::default(), access, None).expect("create test desktop")) };
    let handle = (*desktop).0 as usize;
    // The window thread's own check of the keyboard sees its private desktop only; the input desktop is asked here.
    // SAFETY: a plain query.
    let input_front = unsafe { GetForegroundWindow() };
    let result = std::thread::spawn(move || {
        // SAFETY: the desktop handle is process-wide. This new thread has no windows or hooks yet.
        unsafe { SetThreadDesktop(HDESK(handle as *mut _)) }.expect("attach test window thread");
        check_topmost_cover_order();
    })
    .join();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
    // SAFETY: a plain query.
    assert_eq!(unsafe { GetForegroundWindow() }, input_front, "nothing took the keyboard on the input desktop");
}

fn check_topmost_cover_order() {
    let client = vec2(320.0, 180.0);
    let at = off_screen(client);
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() };
    let game = StandIn::new(at, client);
    let cover = StandIn::new(at, client);
    let flags = SWP_NOSIZE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | SWP_NOACTIVATE;
    // SAFETY: the test's own windows.
    unsafe {
        let _ = SetWindowPos(game.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(cover.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
    stack::set(Some(game.0));
    let mut ours = clear_window();
    ours.place(at, 255);
    assert_eq!(order(&[cover.0, ours.hwnd, game.0]), [cover.0, ours.hwnd, game.0], "under the cover, right above VRChat");
    assert!(stack::holds(game.0, &[ours.hwnd]));
    check_system_dialog_placement(at, client, game.0, cover.0, ours.hwnd);
    stack::set(None);
    // SAFETY: a plain query.
    assert_eq!(unsafe { GetForegroundWindow() }, front, "nothing took the keyboard");
    assert!(!pointer::takes_now(game.0 .0 as isize), "VRChat not in front: the hook keeps nothing");
    assert!(!pointer::takes_now(0));
}

// Model the observed system dialog without generating a real OS error: while our panel is already topmost,
// a nominally successful insert after the cover lands directly under the dialog. Only the test panel is subclassed.
// This guards the remedy in stack::lay against removal; it is no evidence of how the real dialog behaves (the model
// redirects exactly what the remedy avoids). The evidence is the live probe with the real dialog up: zfix1208-verified.log.
fn check_system_dialog_placement(at: POINT, client: Vec2, game: HWND, cover: HWND, panel: HWND) {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, WINDOWPOS, WM_WINDOWPOSCHANGING};

    unsafe extern "system" fn redirect(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, cover: usize, dialog: usize) -> LRESULT {
        if msg == WM_WINDOWPOSCHANGING {
            // SAFETY: this message supplies the mutable WINDOWPOS for the duration of the callback.
            let pos = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
            if pos.hwndInsertAfter.0 as usize == cover && stack::topmost(hwnd) {
                pos.hwndInsertAfter = HWND(dialog as *mut _);
            }
        }
        // SAFETY: forward the same message on the panel's window thread.
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }

    let dialog = StandIn::new(at, client);
    let flags = SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: all handles are live on this thread. The callback keeps only HWND values and is removed before we assert.
    let (before, after) = unsafe {
        SetWindowPos(dialog.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags).expect("topmost dialog");
        assert!(SetWindowSubclass(panel, Some(redirect), cover.0 as usize, dialog.0.0 as usize).as_bool());
        SetWindowPos(panel, Some(cover), 0, 0, 0, 0, flags).expect("Windows accepted the redirected move");
        let before = order(&[dialog.0, cover, panel, game]);
        stack::lay(panel);
        let after = order(&[dialog.0, cover, panel, game]);
        assert!(RemoveWindowSubclass(panel, Some(redirect), cover.0 as usize).as_bool());
        (before, after)
    };
    assert_eq!(before, [dialog.0, panel, cover, game], "the dialog redirected the insert-after");
    assert_eq!(after, [dialog.0, cover, panel, game], "the cover and the system dialog both stay above ours");
    assert!(stack::topmost(panel) && stack::holds(game, &[panel]));
}

/// verify-r15: a window at rest is not given to Windows again; moved, faded or repainted it is.
#[test]
fn a_window_at_rest_is_not_placed_again() {
    let _alone = windows_alone();
    let at = off_screen(vec2(8.0, 8.0));
    let mut w = clear_window();
    assert!(w.place_if_changed(at, 255), "first shown");
    assert!(!w.place_if_changed(at, 255), "at rest");
    assert!(w.place_if_changed(POINT { x: at.x + 1, y: at.y }, 255), "moved");
    assert!(w.place_if_changed(POINT { x: at.x + 1, y: at.y }, 200), "faded");
    w.picture(&[0u8; 8 * 8 * 4], [0, 0, 8, 8]);
    assert!(w.place_if_changed(POINT { x: at.x + 1, y: at.y }, 200), "repainted");
}

/// Where real windows lie, by Windows' own order (top first), among `among`.
fn order(among: &[HWND]) -> Vec<HWND> {
    from_the_top(among)
}

/// REQUEST15 item 1: while another program has the keyboard, ours lie right above VRChat's window and under the window that covers it (they do not float over
/// other programs), are not topmost, and take no focus; with VRChat's keyboard again they are topmost, in the order they had. A window that comes between
/// VRChat's and ours is seen ([`stack::holds`]) and ours are laid again.
#[test]
fn ours_lie_right_above_vrchat_and_under_what_covers_it() {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SWP_NOMOVE};
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let at = off_screen(client);
    // SAFETY: a plain query. Before any window is made: none of this test's may take the keyboard.
    let front = unsafe { GetForegroundWindow() };
    let game = StandIn::new(at, client);
    // Another program's window over VRChat's (made after it, it lies above).
    let cover = StandIn::new(at, client);
    assert!(stack::set(Some(game.0)), "the layer changes");
    let (mut low, mut high) = (clear_window(), clear_window());
    low.place(at, 255);
    high.place(at, 255);
    let all = [cover.0, high.hwnd, low.hwnd, game.0];
    assert_eq!(order(&all), all, "cover, then ours in their order, then VRChat");
    assert!(!stack::topmost(low.hwnd) && !stack::topmost(high.hwnd), "not topmost while another program has the keyboard");
    assert!(stack::holds(game.0, &[low.hwnd, high.hwnd]));
    assert_eq!(stack::over(game.0), Some(cover.0), "what covers VRChat, ours skipped");
    // VRChat brought above ours (clicked, then another program in front again before our next turn): seen, and laid again.
    // SAFETY: the test's own window.
    let _ = unsafe { SetWindowPos(game.0, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
    assert!(!stack::holds(game.0, &[low.hwnd, high.hwnd]), "VRChat over ours is seen");
    low.raise();
    high.raise();
    assert!(stack::holds(game.0, &[low.hwnd, high.hwnd]));
    // VRChat now lies over the cover: ours right above it, in their order.
    assert_eq!(order(&all), [high.hwnd, low.hwnd, game.0, cover.0]);
    // VRChat's keyboard again: topmost, over the cover, same order.
    assert!(stack::set(None));
    low.raise();
    high.raise();
    assert_eq!(order(&all)[..2], [high.hwnd, low.hwnd], "topmost, above everything");
    assert!(stack::topmost(low.hwnd) && stack::topmost(high.hwnd));
    // The other program brought in front again: it lies between VRChat's window and ours, which stay topmost. (Before, the
    // cover still lay under VRChat here, as the order above says, and what lay between was whatever topmost window another
    // program showed, the taskbar: with none, batch 1214 w3 y14 y15, ours were "right above VRChat".)
    // SAFETY: the test's own window.
    let _ = unsafe { SetWindowPos(cover.0, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
    assert_eq!(order(&all), [high.hwnd, low.hwnd, cover.0, game.0], "ours topmost over the cover, the cover over VRChat");
    assert!(!stack::holds(game.0, &[low.hwnd, high.hwnd]), "the cover lies between: not right above VRChat");
    // And back, with the other program's keyboard: a topmost window laid after an ordinary one is ordinary again.
    assert!(stack::set(Some(game.0)));
    low.raise();
    high.raise();
    assert!(!stack::topmost(low.hwnd) && stack::holds(game.0, &[low.hwnd, high.hwnd]));
    assert_eq!(order(&all), all, "the cover covers ours again");
    // Nothing of all that took the keyboard.
    // SAFETY: a plain query.
    assert_eq!(unsafe { GetForegroundWindow() }, front, "the focus stayed where it was");
    assert!(!stack::set(Some(game.0)), "no change: nothing laid again");
    stack::set(None);
}

/// A test window of `class` filled with `colour` (its class's background), shown without taking the keyboard.
struct Painted(HWND);

impl Painted {
    fn new(class: windows::core::PCWSTR, colour: u32, at: POINT, size: Vec2) -> Self {
        use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
        unsafe extern "system" fn plain(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            // SAFETY: what the system passed on.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // SAFETY: plain Win32 calls; the window is destroyed on drop (the class and its brush last the process, as a test's).
        unsafe {
            let module = GetModuleHandleW(None).unwrap_or_default();
            let brush: HBRUSH = CreateSolidBrush(COLORREF(colour));
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: module.into(), lpszClassName: class, hbrBackground: brush, ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!(""), WS_POPUP, at.x, at.y, size.x as i32, size.y as i32, None, None, None, None).expect("a painted window");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
            Self(hwnd)
        }
    }
}

impl Drop for Painted {
    fn drop(&mut self) {
        // SAFETY: made in `new`, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// verify2-r15 blocker 2: a report's picture is VRChat's own frame with ours over it. Another program's window lying over VRChat (as a notification
/// would) is in none of it: the picture is made of the frame and our windows' own pixels, never of the screen.
#[test]
fn a_report_s_picture_holds_vrchat_and_ours_and_nothing_else() {
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let size = [320u32, 180];
    let at = off_screen(client);
    // Another program's window, blue, over a third of VRChat's place on the screen, as a notification coming would be.
    let cover = Painted::new(w!("OrbitersTestCoverBlue"), 0x00C8_2010, POINT { x: at.x + 100, y: at.y + 40 }, vec2(160.0, 100.0));
    // VRChat's own frame: red. Ours: green, in its corner.
    let frame = [200u8, 32, 0, 255].repeat((size[0] * size[1]) as usize);
    let mut ours = PanelWindow::new(16, 16, false).expect("a window");
    ours.picture(&[20u8, 200, 40, 255].repeat(16 * 16), [0, 0, 16, 16]);
    ours.place(POINT { x: at.x + 8, y: at.y + 8 }, 255);
    let origin = pos2(at.x as f32, at.y as f32);
    let picture = composed(frame, size, &[&ours], origin).expect("a picture");
    let px = |x: u32, y: u32| { let i = ((y * picture.width + x) * 4) as usize; [picture.rgba[i], picture.rgba[i + 1], picture.rgba[i + 2]] };
    let blue = |p: [u8; 3]| p[2] > 150 && p[0] < 80;
    assert!((0..picture.height).all(|y| (0..picture.width).all(|x| !blue(px(x, y)))), "nothing of the other program's window");
    let (sx, sy) = (picture.width as f32 / client.x, picture.height as f32 / client.y);
    let at_px = |x: f32, y: f32| px((x * sx) as u32, (y * sy) as u32);
    assert!(at_px(180.0, 90.0)[0] > 150, "VRChat where the other window lies over it: {:?}", at_px(180.0, 90.0));
    assert!(at_px(14.0, 14.0)[1] > 150, "ours where they lie: {:?}", at_px(14.0, 14.0));
    drop(cover);
}

/// verify2-r15 blocker 2: no frame of VRChat's own (minimised, hidden, or none in time): no picture at all, never a copy of the screen instead.
#[test]
fn no_frame_of_vrchat_s_own_means_no_picture() {
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let at = off_screen(client);
    let game = Painted::new(w!("OrbitersTestGameRed"), 0x0000_20C8, at, client);
    // SAFETY: the test's own window.
    let _ = unsafe { ShowWindow(game.0, SW_SHOWMINNOACTIVE) };
    assert!(report_picture(game.0, pos2(at.x as f32, at.y as f32), client, &[]).is_none(), "minimised: nothing");
    assert!(report_picture(HWND(std::ptr::null_mut()), pos2(0.0, 0.0), client, &[]).is_none(), "no window: nothing");
}
/// With nothing ordinary over VRChat's window (the person clicked the desktop's background, or a window on another screen that lies lower), ours lie on top
/// of the ordinary windows, which is right above VRChat, and still under every topmost window.
#[test]
fn with_nothing_over_vrchat_ours_lie_right_above_it() {
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let at = off_screen(client);
    let game = StandIn::new(at, client);
    stack::set(Some(game.0));
    let mut ours = clear_window();
    ours.place(at, 255);
    assert!(!stack::topmost(ours.hwnd));
    assert!(stack::holds(game.0, &[ours.hwnd]), "right above VRChat");
    stack::set(None);
}

/// b1214 live (r5): a desktop video stopped by itself the moment VRChat was restored from the taskbar. VRChat took the
/// keyboard, every window of ours was laid again as topmost, but not the recording's badge: it stayed an ordinary window
/// under VRChat, its Stop chip was seen covered, and the recording ended. The badge is laid with the others.
#[test]
fn the_recording_badge_is_laid_again_when_vrchat_takes_the_keyboard() {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, SWP_NOMOVE};
    let _alone = windows_alone();
    let client = vec2(320.0, 180.0);
    let at = off_screen(client);
    let game = StandIn::new(at, client);
    // Another program has the keyboard: the badge lies right above VRChat.
    stack::set(Some(game.0));
    let mut badge = VideoBadge::default();
    let mut window = clear_window();
    window.place(at, 255);
    badge.window = Some(window);
    let hwnd = badge.window.as_ref().unwrap().hwnd;
    assert!(stack::holds(game.0, &[hwnd]));
    // VRChat restored and in front: it lies over the badge, and the layer changes to topmost.
    // SAFETY: the test's own window.
    let _ = unsafe { SetWindowPos(game.0, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE) };
    assert_eq!(order(&[hwnd, game.0]), [game.0, hwnd], "VRChat over the badge before ours are laid again");
    assert!(stack::set(None), "the layer changes");
    badge.raise();
    assert!(stack::topmost(hwnd), "the badge is topmost with the others");
    assert_eq!(order(&[hwnd, game.0]), [hwnd, game.0], "the badge over VRChat again");
    // A badge that is not shown is not laid (nothing to show).
    badge.hide();
    badge.raise();
    stack::set(None);
}

/// Overlay exclusion for desktop window video recording: `PanelWindow::set_exclude_from_capture` applies
/// `WDA_EXCLUDEFROMCAPTURE` during recording and restores `WDA_NONE` afterwards.
#[test]
fn panel_window_excludes_itself_from_capture_and_restores_after() {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
    let _alone = windows_alone();
    let existing = PanelWindow::new(16, 16, false).expect("panel window");
    EXCLUDE_OVERLAYS.with(|c| c.set(true));
    let new_window = PanelWindow::new(16, 16, false).expect("panel created during recording");
    EXCLUDE_OVERLAYS.with(|c| c.set(false));
    existing.set_exclude_from_capture(true);
    for window in [&existing, &new_window] {
        let mut affinity = 0;
        unsafe { GetWindowDisplayAffinity(window.hwnd, &mut affinity) }.expect("read excluded affinity");
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        window.set_exclude_from_capture(false);
        unsafe { GetWindowDisplayAffinity(window.hwnd, &mut affinity) }.expect("read restored affinity");
        assert_eq!(affinity, WDA_NONE.0);
    }
}

#[test]
fn review_clipped_layered_window_hides_on_empty_or_out_of_dib_and_supports_negative_origins() {
    use orbiters_translate::mouse_view::clip_cover_to_client;
    let _alone = windows_alone();
    // Pure intersection checks: zero area, out-of-DIB, and partial overlap.
    assert_eq!(intersect_dib_rect([40, 20], [0, 0], [0, 20]), None);
    assert_eq!(intersect_dib_rect([40, 20], [0, 0], [40, 0]), None);
    assert_eq!(intersect_dib_rect([40, 20], [40, 0], [10, 10]), None);
    assert_eq!(intersect_dib_rect([40, 20], [0, 20], [10, 10]), None);
    assert_eq!(intersect_dib_rect([40, 20], [30, 10], [20, 20]), Some(([30, 10], [10, 10])));

    // All four client edges + wholly outside quad + signed negative monitor origin (e.g. left secondary monitor).
    let client = [1920u32, 1080];
    let cover = [40u32, 20];
    let neg_origin = POINT { x: -1920, y: -100 };
    let edges = [
        ([10.0, 500.0], [10u32, 0], [30u32, 20], [0i32, 490]),         // left edge
        ([1910.0, 500.0], [0, 0], [30, 20], [1890, 490]),              // right edge
        ([500.0, 4.0], [0, 6], [40, 14], [480, 0]),                    // top edge
        ([500.0, 1076.0], [0, 0], [40, 14], [480, 1066]),              // bottom edge
    ];
    let mut w = PanelWindow::new(cover[0], cover[1], false).expect("panel window");
    w.picture(&[30u8, 180, 90, 255].repeat((cover[0] * cover[1]) as usize), [0, 0, cover[0], cover[1]]);
    for (centre, exp_src, exp_size, exp_dst) in edges {
        let cr = clip_cover_to_client(centre, cover, client).expect("partially visible");
        assert_eq!(cr.src, exp_src);
        assert_eq!(cr.size, exp_size);
        assert_eq!(cr.dst, exp_dst);
        let screen_at = POINT { x: neg_origin.x + cr.dst[0], y: neg_origin.y + cr.dst[1] };
        w.place_if_changed_clipped(screen_at, cr.src, cr.size, 255);
        assert!(w.shown, "visible clipped edge must show");
        assert_eq!(w.at, screen_at);
        assert_eq!(w.visible_size, SIZE { cx: cr.size[0] as i32, cy: cr.size[1] as i32 });
    }
    // Wholly outside quad produces None from clip_cover_to_client.
    assert!(clip_cover_to_client([-100.0, 500.0], cover, client).is_none());
    // Zero-area or out-of-DIB source hides the layered window instead of leaving a 1x1 stray pixel.
    w.place_if_changed_clipped(neg_origin, [0, 0], [0, 20], 255);
    assert!(!w.shown && !w.presented(), "zero-width clip must hide window");
    w.place_clipped(neg_origin, [0, 0], cover, 255);
    assert!(w.shown);
    w.place_clipped(neg_origin, [cover[0], 0], [10, 10], 255);
    assert!(!w.shown && !w.presented(), "out-of-DIB source must hide window");
}

/// A press at the sheet's cut corner goes to the game's window under it, as it did through a layered window's clear pixels, though the game's
/// window belongs to another thread (another process, in life): `HTTRANSPARENT` alone hands a press only to windows of the same thread.
#[test]
fn a_press_at_the_sheet_s_corner_reaches_a_window_of_another_thread_under_it() {
    let _alone = windows_alone();
    let Ok(mut gpu) = DesktopGpuSheet::new() else {
        eprintln!("no DirectComposition here: the layered window shows the sheet");
        return;
    };
    let size = [1408u32, 792];
    let client = vec2(size[0] as f32, size[1] as f32);
    let at = off_screen(client);
    let (made, stop) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let game_thread = std::thread::spawn(move || {
        let stand_in = StandIn::new(at, client);
        made.0.send(stand_in.0 .0 as isize).unwrap();
        while stop.1.try_recv().is_err() {
            pump();
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let game = HWND(made.1.recv().unwrap() as *mut _);
    gpu.ensure_window(size[0], size[1], true).expect("the sheet's window");
    let sheet = gpu.window().expect("made").hwnd();
    gpu.window_mut().expect("made").place(at, 255);
    let zoom = size[0] as f32 / 1024.0;
    let (cx, cy) = (0i32, size[1] as i32 - 1);
    assert!(super::super::panels::on_the_sheet(cx as f32 + 0.5, cy as f32 + 0.5, zoom) <= 0.0, "the corner pixel is outside the sheet");
    let corner = POINT { x: at.x + cx, y: at.y + cy };
    let middle = POINT { x: at.x + size[0] as i32 / 2, y: at.y + size[1] as i32 / 2 };
    let (got_corner, got_middle) = (under(corner), under(middle));
    // What the window did without its region, for the record (the test's output).
    // SAFETY: a live window of this thread; no region is given.
    unsafe { windows::Win32::Graphics::Gdi::SetWindowRgn(sheet, None, false) };
    let unshaped = under(corner);
    eprintln!("without a region the corner went to {}", if unshaped == game { "the game" } else if unshaped == sheet { "the sheet" } else { "another window" });
    stop.0.send(()).unwrap();
    game_thread.join().unwrap();
    assert_eq!(got_middle, sheet, "the sheet's middle is the sheet's");
    assert_eq!(got_corner, game, "a press at the sheet's cut corner stays with N4N0 instead of reaching VRChat");
}

/// The silhouette's runs cover exactly the pixels the sheet covers at all, in either look.
#[test]
fn the_sheet_s_region_is_its_silhouette() {
    for retro in [false, true] {
        super::super::panels::look::set_retro_for_test(retro);
        for size in [[1408u32, 792], [1024, 576], [700, 394]] {
            let spans = super::super::dcomp::sheet_spans(size);
            let zoom = size[0] as f32 / 1024.0;
            for y in (0..size[1] as i32).step_by(7).chain(size[1] as i32 - 30..size[1] as i32) {
                for x in (0..size[0] as i32).step_by(5).chain(0..30).chain(size[0] as i32 - 30..size[0] as i32) {
                    let covered = super::super::panels::on_the_sheet(x as f32 + 0.5, y as f32 + 0.5, zoom) > 0.0;
                    let inside = spans.iter().any(|(t, b, l, r)| y >= *t && y < *b && x >= *l && x < *r);
                    assert_eq!(covered, inside, "retro {retro} {size:?}: pixel {x},{y}");
                }
            }
        }
    }
    super::super::panels::look::set_retro_for_test(false);
}

/// At rest the loop turns as often as before the pacer (keys, VRChat's camera and menus are read each turn); only moving goes by the screen's rate.
#[test]
fn at_rest_the_desktop_loop_turns_as_often_as_before() {
    let mut pacer = super::super::pacing::ScrollPacer::new(60.0);
    let now = Instant::now();
    assert_eq!(turn_wait(pacer.step(false, false, now)), TURN, "still and the pointer still");
    assert_eq!(turn_wait(pacer.step(false, true, now)), TURN, "the pointer moving");
    let moving = turn_wait(pacer.step(true, false, now));
    assert!(moving > Duration::from_millis(15) && moving < Duration::from_millis(17), "scrolling goes by a 60 Hz screen: {moving:?}");
    assert_eq!(turn_wait(pacer.step(false, false, now + Duration::from_secs(1))), TURN, "settled again");
}

#[test]
fn a_page_opened_beside_the_camera_hides_the_translations_as_any_other() {
    assert!(!ours_cover(false, false, false), "nothing of ours up");
    assert!(!ours_cover(true, true, false), "the camera's tiles lie beside the view");
    assert!(ours_cover(true, true, true), "a page opened from them is up");
    assert!(ours_cover(true, false, false) && ours_cover(true, false, true), "a menu of ours");
}

/// With a menu up, one wait ends a turn: the pacer's while the menu moves (translations then move at that rate too), the display's refresh while
/// only translations move (as with no menu up), else TURN less what the turn took.
#[test]
fn a_turn_with_a_menu_up_waits_once_for_what_moves() {
    let mut pacer = super::super::pacing::ScrollPacer::new(60.0);
    let now = Instant::now();
    let spent = Duration::from_millis(2);
    let rest = pacer.step(false, false, now);
    assert_eq!(menu_up_wait(rest, false, spent), MenuUpWait::Timed(TURN - spent, false), "nothing moves");
    assert_eq!(menu_up_wait(rest, true, spent), MenuUpWait::DisplayRefresh, "translations move with their text");
    let moving = pacer.step(true, false, now);
    for translations in [false, true] {
        match menu_up_wait(moving, translations, spent) {
            MenuUpWait::Timed(wait, true) => assert!(wait > Duration::from_millis(13) && wait < Duration::from_millis(15), "a 60 Hz refresh less the turn: {wait:?}"),
            other => panic!("scrolling goes by the pacer alone, translations moving {translations}: {other:?}"),
        }
    }
}

/// Opening and closing a sheet two hundred times leaves no window, handle or GDI object behind.
#[test]
fn a_sheet_opened_and_closed_two_hundred_times_leaves_nothing_behind() {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
    let _alone = windows_alone();
    let Ok(mut gpu) = DesktopGpuSheet::new() else { return };
    let count = || {
        let mut handles = 0u32;
        // SAFETY: plain queries of this process.
        unsafe {
            let me = GetCurrentProcess();
            let _ = GetProcessHandleCount(me, &mut handles);
            (handles, GetGuiResources(me, GR_USEROBJECTS), GetGuiResources(me, GR_GDIOBJECTS))
        }
    };
    let cycle = |gpu: &mut DesktopGpuSheet| {
        gpu.ensure_window(1408, 792, true).expect("the sheet's window");
        gpu.window_mut().expect("made").place(off_screen(vec2(1408.0, 792.0)), 255);
        gpu.hide_and_clear();
        pump();
    };
    for _ in 0..10 {
        cycle(&mut gpu);
    }
    let before = count();
    let types_before = handle_types();
    const CYCLES: usize = 200;
    for _ in 0..CYCLES {
        cycle(&mut gpu);
    }
    let after = count();
    assert!(gpu.window().is_none(), "the window stays while the sheet is closed");
    let grown = |before: &std::collections::BTreeMap<String, i64>| {
        let now = handle_types();
        now.iter().map(|(k, v)| (k.clone(), v - before.get(k).copied().unwrap_or(0))).filter(|(_, d)| *d != 0).collect::<Vec<_>>()
    };
    let by_type = grown(&types_before);
    // The handles are the whole process's, and the tests beside this one start threads, events and timers of their own
    // meanwhile (green-main, batch 1214: +83, all threads, events, semaphores and timers, with ten builds running). What a
    // cycle leaves behind is left two hundred times: no kind of handle grows by half the cycles. Windows and GDI objects
    // are this test's alone (the real windows' place is held: `windows_alone`), and stay as they were.
    assert!(by_type.iter().all(|(_, grew)| *grew < CYCLES as i64 / 2) && after.1 <= before.1 + 2 && after.2 <= before.2 + 2, "handles, windows, GDI objects grew: {before:?} -> {after:?}; by type: {by_type:?}");
}

/// This process's handles counted by their type's name (a failing count says what grew).
fn handle_types() -> std::collections::BTreeMap<String, i64> {
    #[repr(C)]
    struct Entry {
        object: usize,
        pid: usize,
        handle: usize,
        access: u32,
        backtrace: u16,
        type_index: u16,
        attributes: u32,
        reserved: u32,
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: u32, info: *mut u8, len: u32, needed: *mut u32) -> i32;
        fn NtQueryObject(handle: isize, class: u32, info: *mut u8, len: u32, needed: *mut u32) -> i32;
    }
    let me = std::process::id() as usize;
    let mut out = std::collections::BTreeMap::new();
    let mut buffer = vec![0u64; 1 << 21];
    // SAFETY: the system fills a buffer of the size said; entries are read within what it says it wrote, and a type is asked of this process's own handles.
    unsafe {
        let mut needed = 0u32;
        for _ in 0..4 {
            if NtQuerySystemInformation(64, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) >= 0 {
                break;
            }
            buffer = vec![0u64; needed as usize / 8 + (1 << 18)];
        }
        let count = *(buffer.as_ptr() as *const usize);
        let entries = std::slice::from_raw_parts((buffer.as_ptr() as *const u8).add(16).cast::<Entry>(), count.min((buffer.len() * 8 - 16) / std::mem::size_of::<Entry>()));
        let mut info = vec![0u64; 512];
        for e in entries.iter().filter(|e| e.pid == me) {
            let mut needed = 0u32;
            let name = if NtQueryObject(e.handle as isize, 2, info.as_mut_ptr().cast(), (info.len() * 8) as u32, &mut needed) >= 0 {
                let len = *(info.as_ptr() as *const u16) as usize / 2;
                let ptr = *((info.as_ptr() as *const u8).add(8) as *const *const u16);
                if ptr.is_null() { format!("#{}", e.type_index) } else { String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)) }
            } else {
                format!("#{}", e.type_index)
            };
            *out.entry(name).or_insert(0) += 1;
        }
    }
    out
}

/// The sheet drawn through DirectComposition is one of ours like the others: a window video leaves it out while it records, from the
/// first frame of a window made meanwhile, and lets it back after (merge of the GPU sheet with window recording).
#[test]
fn the_sheet_s_composition_window_is_out_of_a_window_video_as_every_other() {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
    let _alone = windows_alone();
    let affinity = |hwnd: HWND| {
        let mut aff = 0u32;
        // SAFETY: a plain query of a live window of this thread.
        unsafe { GetWindowDisplayAffinity(hwnd, &mut aff) }.expect("its affinity");
        aff
    };
    let Ok(mut gpu) = DesktopGpuSheet::new() else {
        eprintln!("no DirectComposition here: the layered window, tested above, is what shows");
        return;
    };
    gpu.ensure_window(64, 48, true).expect("the sheet's window");
    let hwnd = gpu.window().expect("made").hwnd();
    let windows = Windows { gpu_sheet: Some(gpu), ..Default::default() };
    let (pointer, corner, pill, badge, translations) = (pointer::Pointer::default(), Corner::default(), Pill::default(), VideoBadge::default(), super::super::desk_translate::Host::default());
    set_all_overlays_excluded(true, &windows, &pointer, &corner, &pill, &badge, &translations, &[]);
    assert_eq!(affinity(hwnd), WDA_EXCLUDEFROMCAPTURE.0, "the sheet shows in the window video");
    set_all_overlays_excluded(false, &windows, &pointer, &corner, &pill, &badge, &translations, &[]);
    assert_eq!(affinity(hwnd), WDA_NONE.0, "the sheet stays out of captures after the recording");
    drop(windows);
    // One made while a recording runs.
    EXCLUDE_OVERLAYS.with(|c| c.set(true));
    let mut gpu = DesktopGpuSheet::new().expect("made once already");
    gpu.ensure_window(64, 48, true).expect("the sheet's window");
    EXCLUDE_OVERLAYS.with(|c| c.set(false));
    assert_eq!(affinity(gpu.window().expect("made").hwnd()), WDA_EXCLUDEFROMCAPTURE.0, "a sheet opened during a window video shows in it");
}

/// `PanelWindow::place` must lay the panel into its target z-order band BEFORE making it visible,
/// and then show it in place (`SWP_NOZORDER | SWP_SHOWWINDOW`), so it never flashes visible while
/// topmost or above a covering window on first show or re-show.
#[test]
fn place_lays_z_order_before_showing() {
    use windows::core::{HSTRING, Owned};
    use windows::Win32::System::StationsAndDesktops::{
        CreateDesktopW, SetThreadDesktop, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE,
        DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, HDESK,
    };
    let name = HSTRING::from(format!("OrbitersPlaceOrder-{}", uuid::Uuid::new_v4()));
    let access = DESKTOP_CREATEWINDOW.0 | DESKTOP_ENUMERATE.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0;
    // SAFETY: isolated test desktop owned until the window thread exits.
    let desktop = unsafe { Owned::new(CreateDesktopW(&name, None, None, Default::default(), access, None).expect("create test desktop")) };
    let handle = (*desktop).0 as usize;
    let input_front = unsafe { GetForegroundWindow() };
    let result = std::thread::spawn(move || {
        // SAFETY: fresh thread with no windows yet.
        unsafe { SetThreadDesktop(HDESK(handle as *mut _)) }.expect("attach test desktop");
        check_place_lays_before_showing();
    })
    .join();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
    assert_eq!(unsafe { GetForegroundWindow() }, input_front, "nothing took the keyboard on the input desktop");
}

fn check_place_lays_before_showing() {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW, WINDOWPOS, WM_WINDOWPOSCHANGED,
    };

    #[derive(Debug)]
    struct Step {
        visible: bool,
        topmost: bool,
        above_cover: bool,
        z_changed: bool,
        show_flag: bool,
    }
    struct Log {
        cover: HWND,
        steps: Vec<Step>,
    }

    unsafe extern "system" fn watch(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, data: usize) -> LRESULT {
        let ret = unsafe { DefSubclassProc(hwnd, msg, w, l) };
        if msg == WM_WINDOWPOSCHANGED && data != 0 {
            // SAFETY: `data` points to `Log` on the caller's stack for the duration of `place`.
            let pos = unsafe { &*(l.0 as *const WINDOWPOS) };
            let log = unsafe { &mut *(data as *mut Log) };
            let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
            let topmost = stack::topmost(hwnd);
            let above_cover = order(&[log.cover, hwnd]) == [hwnd, log.cover];
            log.steps.push(Step {
                visible,
                topmost,
                above_cover,
                z_changed: (pos.flags & SWP_NOZORDER).0 == 0,
                show_flag: (pos.flags & SWP_SHOWWINDOW).0 != 0,
            });
        }
        ret
    }

    let client = vec2(320.0, 180.0);
    let at = off_screen(client);

    // Scenario A: ordinary VRChat covered by an ordinary window (e.g. browser or Orbiters main window).
    let game = StandIn::new(at, client);
    let cover = StandIn::new(at, client);
    stack::set(Some(game.0));
    let mut ours = clear_window();
    let mut log = Log { cover: cover.0, steps: Vec::new() };
    unsafe {
        assert!(SetWindowSubclass(ours.hwnd, Some(watch), 1, (&mut log as *mut Log) as usize).as_bool());
        ours.place(at, 255);
        assert!(RemoveWindowSubclass(ours.hwnd, Some(watch), 1).as_bool());
    }
    let z_idx = log.steps.iter().position(|s| s.z_changed && !s.visible).expect("z-order laid while still hidden");
    let show_idx = log.steps.iter().position(|s| s.show_flag && s.visible).expect("shown in place");
    assert!(z_idx < show_idx, "z-order must be laid before showing: {:?}", log.steps);
    assert!(
        log.steps.iter().all(|s| !(s.visible && (s.topmost || s.above_cover))),
        "panel was visible while topmost or above cover: {:?}",
        log.steps
    );
    assert!(unsafe { IsWindowVisible(ours.hwnd) }.as_bool());
    assert!(!stack::topmost(ours.hwnd));
    assert_eq!(order(&[cover.0, ours.hwnd, game.0]), [cover.0, ours.hwnd, game.0]);
    assert!(stack::holds(game.0, &[ours.hwnd]));

    // Scenario B: hide, promote game & cover to topmost, then re-show — still never visible above cover.
    ours.hide();
    let flags = SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE;
    unsafe {
        let _ = SetWindowPos(game.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(cover.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
    let mut log2 = Log { cover: cover.0, steps: Vec::new() };
    unsafe {
        assert!(SetWindowSubclass(ours.hwnd, Some(watch), 2, (&mut log2 as *mut Log) as usize).as_bool());
        ours.place(at, 255);
        assert!(RemoveWindowSubclass(ours.hwnd, Some(watch), 2).as_bool());
    }
    let z_idx2 = log2.steps.iter().position(|s| s.z_changed && !s.visible).expect("topmost z-order laid while hidden");
    let show_idx2 = log2.steps.iter().position(|s| s.show_flag && s.visible).expect("re-shown in place");
    assert!(z_idx2 < show_idx2, "z-order must precede show on re-show: {:?}", log2.steps);
    assert!(
        log2.steps.iter().all(|s| !(s.visible && s.above_cover)),
        "panel flashed visible above topmost cover: {:?}",
        log2.steps
    );
    assert!(unsafe { IsWindowVisible(ours.hwnd) }.as_bool());
    assert_eq!(order(&[cover.0, ours.hwnd, game.0]), [cover.0, ours.hwnd, game.0]);
    assert!(stack::holds(game.0, &[ours.hwnd]));

    stack::set(None);
}

#[test]
fn shared_d3d11_device_reused_across_callers() {
    use windows::core::Interface;
    let Ok(a) = Gpu::new() else { return };
    let b = Gpu::new().expect("second Gpu::new reuses shared D3D11 device");
    assert_eq!(a.device.as_raw(), b.device.as_raw(), "Looker, DesktopGpuSheet, and desk_translate must share one D3D11 device");
    assert_eq!(a.context.as_raw(), b.context.as_raw());
    a.trim();
}

#[test]
fn looker_idles_and_exits_cleanly_on_condvar() {
    let looker = Looker::start();
    looker.ask(None);
    assert!(looker.answers().is_empty());
    let t0 = Instant::now();
    drop(looker);
    assert!(t0.elapsed() < Duration::from_secs(2), "Condvar-driven Looker must wake and exit promptly on drop");
}

#[test]
fn widget_ctx_shares_context_and_evicts() {
    let mut ctx = WidgetCtx::default();
    assert!(!ctx.is_loaded(), "WidgetCtx is lazy until first desktop widget shows");
    let s1 = ctx.get_or_init();
    let s2 = ctx.get_or_init();
    assert!(ctx.is_loaded());
    let c1 = crate::overlay::Canvas::with_shared(s1, 64, 32, 1.0);
    let c2 = crate::overlay::Canvas::with_shared(s2, 64, 32, 1.0);
    assert_eq!(c1.pixel_size(), [64, 32]);
    assert_eq!(c2.pixel_size(), [64, 32]);
    drop((c1, c2));
    ctx.evict();
    assert!(!ctx.is_loaded(), "WidgetCtx drops its SharedCtx on idle eviction");
}

#[test]
fn windows_evict_idle_releases_hidden_panel_windows() {
    let mut windows = Windows::default();
    let mut w = PanelWindow::new(32, 32, false).expect("PanelWindow");
    w.hide();
    windows.list.insert(Zone::SheetHint, w);
    assert_eq!(windows.list.len(), 1);
    windows.evict_idle();
    assert!(windows.list.is_empty(), "evict_idle drops hidden PanelWindow HWNDs and GDI HBITMAPs");
}

/// Batch 1239: the frames counted for a flow are the window's own, at a low rate as at a higher one, on a screen or not, and a freeze has its own
/// length. A window presenting as a game does, with work of its own between two pictures.
#[test]
fn the_frames_of_a_window_are_counted_at_their_own_rate() {
    use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory2, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT};
    let _alone = windows_alone();
    let size = vec2(320.0, 200.0);
    let window = StandIn::new(off_screen(size), size);
    let gpu = Gpu::new().expect("a graphics card");
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: size.x as u32,
        Height: size.y as u32,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        ..Default::default()
    };
    // SAFETY: this test's own window and device.
    let chain = unsafe { CreateDXGIFactory1::<IDXGIFactory2>().and_then(|f| f.CreateSwapChainForHwnd(&gpu.device, window.0, &desc, None, None)) }.expect("a swap chain");
    let mut pace = pace::Pace::default();
    let mut presented = 0u32;
    // Presents at `fps` for `for_s`, the loop turning as the panels' does: the seconds told meanwhile, and the rate it did reach.
    let mut run = |fps: f64, for_s: f64, counting: bool| {
        let (began, before) = (Instant::now(), presented);
        let (mut next, mut told) = (0.0, Vec::new());
        while began.elapsed().as_secs_f64() < for_s {
            if fps > 0.0 && began.elapsed().as_secs_f64() >= next {
                presented += 1;
                // SAFETY: this test's own device, chain and picture.
                unsafe {
                    let picture: ID3D11Texture2D = chain.GetBuffer(0).expect("the picture");
                    let mut target = None;
                    gpu.device.CreateRenderTargetView(&picture, None, Some(&mut target)).expect("a target");
                    for part in 0..3 {
                        gpu.context.ClearRenderTargetView(target.as_ref().expect("a target"), &[(presented % 2) as f32, 0.3, part as f32 / 3.0, 1.0]);
                        gpu.context.Flush();
                    }
                    chain.Present(0, DXGI_PRESENT(0)).ok().expect("presented");
                }
                next += 1.0 / fps;
            }
            told.extend(pace.turn(counting.then_some(window.0)).map(|s| s.expect("Windows counts this program's own pictures")));
            std::thread::sleep(Duration::from_millis(4));
        }
        (told, f64::from(presented - before) / began.elapsed().as_secs_f64())
    };
    assert!(run(40.0, 1.2, false).0.is_empty(), "nothing is counted that nobody wants");
    run(8.0, 1.2, true);
    let low = run(8.0, 3.0, true);
    run(40.0, 1.0, true);
    let high = run(40.0, 3.0, true);
    let frozen = run(0.0, 1.6, true);
    let after = run(20.0, 1.5, true);
    println!("low: {low:?}\nhigh: {high:?}\nfrozen: {frozen:?}\nafter: {after:?}");
    let rate = |of: &[orbiters_n4n0_core::senses::Second]| of.iter().map(|s| s.frames).sum::<u32>() as f64 * 1000.0 / of.iter().map(|s| s.span_ms).sum::<u32>().max(1) as f64;
    assert!((rate(&low.0) - low.1).abs() < 1.5, "{low:?}");
    assert!((rate(&high.0) - high.1).abs() < 4.0, "{high:?}");
    let longest = frozen.0.iter().chain(&after.0).map(|s| s.longest_ms).max().unwrap_or(0);
    assert!((1500..=1900).contains(&longest), "a freeze of 1.6 s: {longest} ms");
}
