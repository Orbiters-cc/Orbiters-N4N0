//! The overlay's sheets over a real desktop VRChat (batch 1211, live test of the GPU sheet). Each run is `#[ignore]`d:
//! - `live_sheets_over_vrchat`: the panel half of the desktop loop ([`super::run`] from its placement down: follow, hover, wheel, springs,
//!   [`Windows::show`], the pacer) over VRChat's window with its Quick Menu open, the sheets opened in turn, scrolled with the real wheel
//!   (`SendInput` over the sheet), slowly and fast, while another thread records the screen (GDI, as a capture program sees it);
//! - `live_sheet_cycles_beside_vrchat`: a sheet opened, scrolled and closed a hundred times, handles, windows, GDI objects and video memory
//!   before and after.
//! - `live_vrchat_frame_rate_while_a_sheet_scrolls`: VRChat's own frame rate with a sheet scrolling against minutes without;
//! - `live_sheet_settle_hunt`: the frame-rate run's way in, again and again, for a sheet that does not settle;
//! - `live_corner_click_with_vrchat_menu`: a click at the sheet's cut corner with VRChat's Quick Menu open.
//!
//! The person's folders are never reached: `ORBITERS_SETUP_SANDBOX=<folder>` must be set (every folder of the account stands in there).
//! `ORBITERS_LIVE_PID` is VRChat's process, `ORBITERS_LIVE_OUT` the folder written to. `ORBITERS_OVERLAY_SOFTWARE=1` runs the old path. What
//! the desktop's loop has and this has not: the watcher of VRChat's menus (the Quick Menu is opened here with Esc and taken as open) and the
//! service (a still snapshot with made-up friends, pictures and video history: the scroll bench's).

use super::*;
use super::super::panels::Sheet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Mutex;
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
    DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SetCursorPos, SetForegroundWindow,
    WindowFromPoint, GA_ROOT,
};

// ------------------------------------------------------------------------------------------------ what is written

struct Out {
    dir: PathBuf,
    events: Mutex<std::fs::File>,
    t0: Instant,
}

impl Out {
    fn new() -> Arc<Self> {
        let dir = PathBuf::from(std::env::var("ORBITERS_LIVE_OUT").expect("ORBITERS_LIVE_OUT"));
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        let events = Mutex::new(std::fs::File::create(dir.join("events.jsonl")).unwrap());
        Arc::new(Self { dir, events, t0: Instant::now() })
    }

    fn t(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// One line of `events.jsonl`: the run's time, the wall clock (VRChat's log is read against it) and what happened.
    fn ev(&self, kind: &str, mut fields: serde_json::Value) {
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        if let Some(o) = fields.as_object_mut() {
            o.insert("k".into(), kind.into());
            o.insert("t".into(), serde_json::json!((self.t() * 1000.0).round() / 1000.0));
            o.insert("wall".into(), wall.into());
        }
        let line = fields.to_string();
        eprintln!("{line}"); // i18n: not shown (a developer's harness)
        let mut f = self.events.lock().unwrap();
        let _ = writeln!(f, "{line}");
        let _ = f.flush();
    }
}

// ------------------------------------------------------------------------------------------------ VRChat's window and input

/// Whether the game's window is a stand-in of the run's own (`ORBITERS_LIVE_STAND_IN=1`: any window of `ORBITERS_LIVE_PID`), for what needs
/// no VRChat: the sheet's own coming up, beside a window that is not the game.
fn stand_in() -> bool {
    std::env::var("ORBITERS_LIVE_STAND_IN").is_ok_and(|v| v == "1")
}

fn vrchat_window(pid: u32) -> HWND {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        // SAFETY: `found` is the `(pid, window)` below, for the duration of `EnumWindows`.
        let found = unsafe { &mut *(found.0 as *mut (u32, HWND)) };
        let mut owner = 0u32;
        // SAFETY: plain queries.
        let theirs = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) } != 0 && owner == found.0;
        // SAFETY: a plain query.
        if unsafe { IsWindowVisible(hwnd) }.as_bool() && (is_vrchat_window(hwnd, found.0) || (stand_in() && theirs)) {
            found.1 = hwnd;
            return false.into();
        }
        true.into()
    }
    let mut found = (pid, HWND::default());
    // SAFETY: the callback reads `found` only during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize)) };
    assert!(!found.1.is_invalid(), "no window of VRChat's process {pid}");
    found.1
}

/// VRChat's client area on the screen: its corner and size.
fn client_of(window: HWND) -> (Pos2, Vec2) {
    let mut client = RECT::default();
    let mut corner = POINT::default();
    // SAFETY: plain queries into locals.
    unsafe {
        let _ = GetClientRect(window, &mut client);
        let _ = ClientToScreen(window, &mut corner);
    }
    (pos2(corner.x as f32, corner.y as f32), vec2((client.right - client.left) as f32, (client.bottom - client.top) as f32))
}

fn send(inputs: &[INPUT]) {
    // SAFETY: well-formed inputs.
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 } },
    }
}

fn tap(vk: VIRTUAL_KEY) {
    send(&[key(vk, false)]);
    std::thread::sleep(Duration::from_millis(120));
    send(&[key(vk, true)]);
}

/// A key by its scan code alone, as a keyboard sends it (Unity reads scan codes; a virtual key alone may not reach VRChat).
fn tap_scan(scan: u16) {
    let k = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: scan, dwFlags: if up { KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP } else { KEYEVENTF_SCANCODE }, time: 0, dwExtraInfo: 0 } },
    };
    send(&[k(false)]);
    std::thread::sleep(Duration::from_millis(120));
    send(&[k(true)]);
}

/// A left click where the cursor is.
fn click() {
    let m = |flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    send(&[m(MOUSEEVENTF_LEFTDOWN)]);
    std::thread::sleep(Duration::from_millis(90));
    send(&[m(MOUSEEVENTF_LEFTUP)]);
}

/// One notch of the wheel (`notches` < 0: towards the person, down the list), wherever the cursor is.
fn wheel(notches: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (notches * 120) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 } },
    };
    send(&[input]);
}

/// VRChat in front (an Alt tap first: Windows lets the program that gave the last input choose the window in front), then its Quick Menu
/// with Esc, which frees the cursor.
fn vrchat_in_front_with_its_menu(window: HWND, out: &Out) {
    tap(VK_MENU);
    // SAFETY: plain calls.
    let front = unsafe {
        let _ = SetForegroundWindow(window);
        std::thread::sleep(Duration::from_millis(300));
        GetForegroundWindow()
    };
    out.ev("front", serde_json::json!({"vrchat": front == window}));
    assert_eq!(front, window, "VRChat could not be put in front");
    tap(VK_ESCAPE);
    std::thread::sleep(Duration::from_millis(1500));
    out.ev("quick_menu_key", serde_json::json!({"cursor_free": cursor_free(window)}));
}

/// Whether the cursor stays where it is put over VRChat's window (its Quick Menu frees it; while the game looks around with the mouse it is held
/// in the middle).
fn cursor_free(window: HWND) -> bool {
    let (origin, size) = client_of(window);
    let at = ((origin.x + size.x * 0.3) as i32, (origin.y + size.y * 0.3) as i32);
    // SAFETY: a plain call.
    let _ = unsafe { SetCursorPos(at.0, at.1) };
    std::thread::sleep(Duration::from_millis(300));
    cursor_at() == at
}

// ------------------------------------------------------------------------------------------------ the screen, as a capture program reads it

/// What the recorder grabs: the screen's rectangle (x, y, w, h), the sheet's (x, y, w, h; w 0: none shown), whether to keep every frame
/// (a sheet opening, closing or changing) or one in `every`.
struct Recorder {
    area: [AtomicI32; 4],
    sheet: [AtomicI32; 4],
    burst_until_ms: AtomicU64,
    stop: AtomicBool,
    frames: AtomicU64,
}

impl Recorder {
    fn set(cells: &[AtomicI32; 4], v: [i32; 4]) {
        for (c, v) in cells.iter().zip(v) {
            c.store(v, Ordering::Relaxed);
        }
    }

    fn get(cells: &[AtomicI32; 4]) -> [i32; 4] {
        [0, 1, 2, 3].map(|i| cells[i].load(Ordering::Relaxed))
    }

    fn burst(&self, out: &Out, ms: u64) {
        self.burst_until_ms.store((out.t() * 1000.0) as u64 + ms, Ordering::Relaxed);
    }
}

/// The screen's pixels in `r` (x, y, w, h) as BGRA rows, top first: GDI's copy of what DWM composed, layered and composition windows included,
/// those kept out of captures left out (as a recording program has it).
fn grab(r: [i32; 4]) -> Option<Vec<u8>> {
    let [x, y, w, h] = r;
    if w <= 0 || h <= 0 {
        return None;
    }
    // SAFETY: a memory DC and a DIB section of ours, released before returning.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            return None;
        };
        let old = SelectObject(dc, bitmap.into());
        let ok = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
        let pixels = ok.then(|| std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec());
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        pixels
    }
}

fn save_jpeg(path: &std::path::Path, bgra: &[u8], w: u32, h: u32, half: bool) {
    let (ow, oh) = if half { (w / 2, h / 2) } else { (w, h) };
    let mut rgb = image::RgbImage::new(ow, oh);
    for (x, y, p) in rgb.enumerate_pixels_mut() {
        let (sx, sy) = if half { (x * 2, y * 2) } else { (x, y) };
        let i = ((sy * w + sx) * 4) as usize;
        *p = image::Rgb([bgra[i + 2], bgra[i + 1], bgra[i]]);
    }
    let _ = rgb.save(path);
}

fn save_png(path: &std::path::Path, bgra: &[u8], w: u32, h: u32) {
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, p) in rgb.enumerate_pixels_mut() {
        let i = ((y * w + x) * 4) as usize;
        *p = image::Rgb([bgra[i + 2], bgra[i + 1], bgra[i]]);
    }
    let _ = rgb.save(path);
}

/// The recorder's thread: VRChat's client area about 8 times a second, every frame it can while a sheet opens, closes or changes; for each,
/// in `frames.jsonl`, how much of the sheet's rectangle is pure black (a frame the sheet's window showed before anything was drawn in it).
fn record(rec: Arc<Recorder>, out: Arc<Out>) {
    let mut log = std::fs::File::create(out.dir.join("frames.jsonl")).unwrap();
    let mut last_kept = -1.0f64;
    while !rec.stop.load(Ordering::Relaxed) {
        let at = out.t();
        let area = Recorder::get(&rec.area);
        let sheet = Recorder::get(&rec.sheet);
        let Some(px) = grab(area) else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let n = rec.frames.fetch_add(1, Ordering::Relaxed);
        let [ax, ay, aw, _] = area;
        // The sheet's rectangle inside the area: its share of pure black pixels, and its mean.
        let (mut black, mut total, mut sum) = (0u64, 0u64, 0u64);
        if sheet[2] > 0 {
            for y in (sheet[1] - ay).max(0)..(sheet[1] - ay + sheet[3]).min(area[3]) {
                for x in ((sheet[0] - ax).max(0)..(sheet[0] - ax + sheet[2]).min(aw)).step_by(3) {
                    let i = ((y * aw + x) * 4) as usize;
                    let (b, g, r) = (px[i], px[i + 1], px[i + 2]);
                    total += 1;
                    sum += (r as u64 + g as u64 + b as u64) / 3;
                    if r <= 2 && g <= 2 && b <= 2 {
                        black += 1;
                    }
                }
            }
        }
        let burst = (at * 1000.0) as u64 <= rec.burst_until_ms.load(Ordering::Relaxed);
        let keep = burst || at - last_kept >= 0.125;
        let name = keep.then(|| format!("f{n:06}.jpg"));
        if let Some(name) = &name {
            save_jpeg(&out.dir.join("frames").join(name), &px, area[2] as u32, area[3] as u32, true);
            last_kept = at;
        }
        let line = serde_json::json!({
            "n": n, "t": (at * 1000.0).round() / 1000.0, "sheet": sheet, "black": if total > 0 { black as f64 / total as f64 } else { 0.0 },
            "mean": if total > 0 { sum as f64 / total as f64 } else { 0.0 }, "file": name, "burst": burst,
        });
        let _ = writeln!(log, "{line}");
        if !burst {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

// ------------------------------------------------------------------------------------------------ the panels, as the desktop's loop turns them

struct Rig {
    out: Arc<Out>,
    rec: Arc<Recorder>,
    window: HWND,
    pid: u32,
    panels: Panels,
    windows: Windows,
    snap: Snapshot,
    pacer: super::super::pacing::ScrollPacer,
    timer: super::super::pacing::HighResTimer,
    origin: Pos2,
    client: Vec2,
    last: Instant,
    /// Each presented sheet frame: (run time s, paint-to-present ms).
    presents: Vec<(f64, f64)>,
    /// Where the panels take the pointer to be, when the game holds the cursor in its middle (no Quick Menu): the wheel goes through the
    /// real hook all the same, and Windows' cursor in the middle of the screen lies over the sheet.
    point_at: Option<(i32, i32)>,
}

impl Rig {
    fn new(out: Arc<Out>, rec: Arc<Recorder>, pid: u32, scratch: &std::path::Path) -> Self {
        let window = vrchat_window(pid);
        let settings = orbiters_core::settings::Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Default::default() };
        let mut snap = crate::screenshot::idle_snapshot(&settings, &[]);
        snap.vrchat.pid = Some(pid);
        let mut panels = desktop_panels(Arc::new(crate::screenshot::Still));
        super::super::scroll_bench::live_fixtures(&mut panels, &mut snap, scratch).expect("the bench's made-up friends, pictures and videos");
        let (origin, client) = client_of(window);
        Recorder::set(&rec.area, [origin.x as i32, origin.y as i32, client.x as i32, client.y as i32]);
        let pacer = super::super::pacing::ScrollPacer::new(super::super::pacing::monitor_refresh_hz(Some(window)));
        out.ev("rig", serde_json::json!({"origin": [origin.x, origin.y], "client": [client.x, client.y], "refresh_hz": pacer.refresh_hz(), "software_switch": super::super::gpu_sheet::switched_off()}));
        Self { out, rec, window, pid, panels, windows: Windows::default(), snap, pacer, timer: super::super::pacing::HighResTimer::new(), origin, client, last: Instant::now(), presents: Vec::new(), point_at: None }
    }

    /// A turn of the desktop loop's panel half (`run`, from the placement down), with VRChat's Quick Menu open.
    fn turn(&mut self, open: bool) {
        let turn = Instant::now();
        pump();
        let pumped = turn.elapsed();
        let (origin, client) = client_of(self.window);
        (self.origin, self.client) = (origin, client);
        let around = open.then_some(Around::QuickMenu);
        let places = if open { zones::layout_as(Around::QuickMenu, client, false) } else { Vec::new() };
        (self.panels.takeover_place, self.panels.back_place) = zones::sheet_places(client, self.snap.settings.orbit.page_size(true));
        self.panels.hint_place = zones::place(Zone::SheetHint, client);
        self.panels.set_open(around, places, &self.snap);
        let set_open = turn.elapsed();
        if self.panels.is_empty() {
            self.windows.hide_all();
            if let Some(gpu) = self.windows.gpu_sheet.as_mut() {
                gpu.hide_and_clear();
            }
            self.pacer.reset();
            Recorder::set(&self.rec.sheet, [0; 4]);
            std::thread::sleep(TURN);
            return;
        }
        self.panels.follow(&self.snap, 0);
        self.panels.menu_turn(&self.snap);
        let menu = turn.elapsed();
        let cursor = self.point_at.unwrap_or_else(cursor_at);
        let on = hit(&self.panels, pos2(cursor.0 as f32, cursor.1 as f32) - origin.to_vec2());
        self.panels.hover(on);
        let _ = take_presses();
        let notches = WHEEL.swap(0, Ordering::Relaxed);
        if notches != 0 {
            self.panels.wheel(notches as f32 / 120.0);
        }
        let dt = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        self.panels.step_springs(dt);
        let springs = turn.elapsed();
        let (_, presented) = self.windows.show(&mut self.panels, &self.snap, origin, around);
        let shown = turn.elapsed();
        // A turn that blocks: which part of it, in ms from the turn's start (a sheet stood part-way up for seconds, batch 1211).
        if shown > Duration::from_millis(150) {
            let ms = |d: Duration| (d.as_secs_f64() * 1e5).round() / 100.0;
            self.out.ev("slow_turn", serde_json::json!({"pump": ms(pumped), "set_open": ms(set_open), "menu": ms(menu), "springs": ms(springs), "show": ms(shown),
                "dt": dt, "presented": presented.map(ms), "state": self.settle_state()}));
        }
        if let Some(paint) = presented {
            self.presents.push((self.out.t(), paint.as_secs_f64() * 1000.0));
        }
        Recorder::set(&self.rec.sheet, self.sheet_rect().unwrap_or([0; 4]));
        let pace = self.pacer.step(self.panels.animating() || presented.is_some(), false, Instant::now());
        let wait = turn_wait(pace).saturating_sub(turn.elapsed());
        self.timer.sleep(wait, pace.high_res);
    }

    fn turns_for(&mut self, open: bool, d: Duration) {
        let until = Instant::now() + d;
        while Instant::now() < until {
            self.turn(open);
        }
    }

    /// Turns until `done`, at most `limit`; whether it came.
    fn turns_until(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) -> bool {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            self.turn(true);
            if done(self) {
                return true;
            }
        }
        false
    }

    /// The window showing the sheet, whichever path draws it: the composition window, or the layered one.
    fn sheet_hwnd(&self) -> Option<HWND> {
        let gpu = self.windows.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).filter(|w| w.shown()).map(super::super::dcomp::DCompWindow::hwnd);
        gpu.or_else(|| self.windows.list.get(&Zone::Takeover).filter(|w| w.shown).map(|w| w.hwnd))
    }

    fn sheet_rect(&self) -> Option<[i32; 4]> {
        let hwnd = self.sheet_hwnd()?;
        let mut r = RECT::default();
        // SAFETY: a plain query of a live window of this thread.
        unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
        Some([r.left, r.top, r.right - r.left, r.bottom - r.top])
    }

    /// Where the sheet is in coming up: whether it is there, painted, its appear, the painter's work, which path draws it.
    fn settle_state(&self) -> serde_json::Value {
        let take = self.panels.takeover.as_ref();
        serde_json::json!({
            "takeover": take.is_some(), "painted": take.is_some_and(|p| p.painted), "dirty": take.is_some_and(|p| p.dirty),
            "appear": take.map(|p| p.appear.position()), "settled": take.is_some_and(|p| p.appear.settled()), "shown": take.is_some_and(|p| p.shown),
            "painter_busy": self.panels.stage.painter.busy(), "gpu_window": self.windows.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).is_some_and(|w| w.shown()),
            "layered_shown": self.windows.list.get(&Zone::Takeover).is_some_and(|w| w.shown),
        })
    }

    fn sheet_ready(&self) -> bool {
        self.panels.takeover.as_ref().is_some_and(|p| p.painted && p.appear.settled()) && self.sheet_rect().is_some()
    }

    /// Our windows on the screen now (this process's visible top-level windows).
    fn ours_visible(&self) -> Vec<(String, [i32; 4])> {
        unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
            // SAFETY: `found` is the vector below, for the duration of `EnumWindows`.
            let found = unsafe { &mut *(found.0 as *mut Vec<(String, [i32; 4])>) };
            let mut pid = 0u32;
            // SAFETY: plain queries.
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == std::process::id() && IsWindowVisible(hwnd).as_bool() {
                    let mut name = [0u16; 64];
                    let n = GetClassNameW(hwnd, &mut name);
                    let mut r = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut r);
                    found.push((String::from_utf16_lossy(&name[..n as usize]), [r.left, r.top, r.right - r.left, r.bottom - r.top]));
                }
            }
            true.into()
        }
        let mut found: Vec<(String, [i32; 4])> = Vec::new();
        // SAFETY: the callback reads `found` only during the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize)) };
        found
    }

    /// A still of the sheet's rectangle from the screen, full size, as `name`.png.
    fn still(&self, name: &str) -> Option<Vec<u8>> {
        let r = self.sheet_rect()?;
        let px = grab(r)?;
        save_png(&self.out.dir.join(format!("{name}.png")), &px, r[2] as u32, r[3] as u32);
        Some(px)
    }

    /// Where a press at the sheet window's four corners lands (the sheet's corners are cut round: its window's region leaves them to VRChat),
    /// and whether its middle is ours.
    fn corners(&self) -> Vec<(String, bool, String)> {
        let Some([x, y, w, h]) = self.sheet_rect() else { return Vec::new() };
        let mut said = Vec::new();
        for (name, cx, cy) in [("top-left", 1, 1), ("top-right", w - 2, 1), ("bottom-left", 1, h - 2), ("bottom-right", w - 2, h - 2), ("middle", w / 2, h / 2)] {
            // SAFETY: plain queries.
            let (root, class, rect) = unsafe {
                let root = GetAncestor(WindowFromPoint(POINT { x: x + cx, y: y + cy }), GA_ROOT);
                let mut name = [0u16; 64];
                let n = GetClassNameW(root, &mut name);
                let mut r = RECT::default();
                let _ = GetWindowRect(root, &mut r);
                (root, String::from_utf16_lossy(&name[..n as usize]), [r.left, r.top, r.right - r.left, r.bottom - r.top])
            };
            let right = if name == "middle" { Some(root) == self.sheet_hwnd() } else { root == self.window };
            said.push((name.to_string(), right, format!("{class} {rect:?}{}", if Some(root) == self.sheet_hwnd() { " (the sheet)" } else { "" })));
        }
        said
    }

    /// Where the sheet's list is and may go: what the wheel moved.
    fn scroll_state(&self) -> serde_json::Value {
        let sheet = self.panels.facts.sheet;
        serde_json::json!({
            "scroll": self.panels.facts.gallery_scroll, "to": self.panels.gallery_to,
            "max": sheet.map(|s| super::super::panels::max_scroll(s, &self.panels.facts)),
            "social_on": format!("{:?}", self.panels.facts.social.scroll_on), "social_list_h": self.panels.facts.social.list_h,
            "sheet_pointer": self.panels.sheet_pointer.map(|p| [p.x, p.y]),
        })
    }

    fn frame_times(&self, from: f64, to: f64) -> serde_json::Value {
        let shown: Vec<&(f64, f64)> = self.presents.iter().filter(|(t, _)| *t >= from && *t <= to).collect();
        let mut gaps: Vec<f64> = shown.windows(2).map(|p| (p[1].0 - p[0].0) * 1000.0).collect();
        let mut paints: Vec<f64> = shown.iter().map(|p| p.1).collect();
        gaps.sort_by(f64::total_cmp);
        paints.sort_by(f64::total_cmp);
        let q = |v: &[f64], p: f64| if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f64 * p).round() as usize] };
        let mean = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
        serde_json::json!({
            "frames": shown.len(), "fps": shown.len() as f64 / (to - from).max(0.001),
            "interval_ms": {"mean": mean(&gaps), "p50": q(&gaps, 0.5), "p95": q(&gaps, 0.95), "p99": q(&gaps, 0.99), "max": q(&gaps, 1.0)},
            "paint_ms": {"mean": mean(&paints), "p50": q(&paints, 0.5), "p95": q(&paints, 0.95), "max": q(&paints, 1.0)},
        })
    }
}

/// The wheel turned over the sheet by another thread while this one turns the loop, at a person's pace (`gap` between notches).
fn scroll_while_turning(rig: &mut Rig, notches: Vec<i32>, gap: Duration) {
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    let mover = std::thread::spawn(move || {
        for n in notches {
            wheel(n);
            std::thread::sleep(gap);
        }
        flag.store(true, Ordering::Relaxed);
    });
    while !done.load(Ordering::Relaxed) {
        rig.turn(true);
    }
    mover.join().unwrap();
    rig.turns_for(true, Duration::from_millis(900));
}

fn live_setup() -> (Arc<Out>, Arc<Recorder>, u32, PathBuf) {
    assert!(orbiters_home::sandbox().is_some(), "ORBITERS_SETUP_SANDBOX must be set: nothing of the person's is touched");
    let pid: u32 = std::env::var("ORBITERS_LIVE_PID").expect("ORBITERS_LIVE_PID").parse().unwrap();
    let out = Out::new();
    let scratch = orbiters_home::sandbox().unwrap().join("live-scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let rec = Arc::new(Recorder {
        area: Default::default(),
        sheet: Default::default(),
        burst_until_ms: AtomicU64::new(0),
        stop: AtomicBool::new(false),
        frames: AtomicU64::new(0),
    });
    (out, rec, pid, scratch)
}

/// The sheets over VRChat, opened, scrolled slowly and fast, looked at, and closed; then the menu closed.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_sheets_over_vrchat() {
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec.clone(), pid, &scratch);
    let recorder = {
        let (rec, out) = (rec.clone(), out.clone());
        std::thread::spawn(move || record(rec, out))
    };
    // VRChat alone with its menu: its frame rate to compare with (its log says it every 10 s).
    let calm = std::env::var("ORBITERS_LIVE_CALM_S").ok().and_then(|s| s.parse().ok()).unwrap_or(35u64);
    out.ev("phase", serde_json::json!({"name": "vrchat-alone", "seconds": calm}));
    rig.turns_for(false, Duration::from_secs(calm));
    // Our menu's parts around VRChat's, no sheet.
    rec.burst(&out, 800);
    out.ev("phase", serde_json::json!({"name": "panels"}));
    rig.turns_for(true, Duration::from_secs(3));
    let titles = [(Sheet::Social, "Social"), (Sheet::All, "All tools"), (Sheet::Pictures, "Pictures"), (Sheet::Settings, "Settings"), (Sheet::VideoHistory, "Video history")];
    for (sheet, title) in titles {
        let name = format!("{sheet:?}");
        rec.burst(&out, 900);
        out.ev("open", serde_json::json!({"sheet": name}));
        let opened = Instant::now();
        rig.panels.open_sheet(sheet, title, &rig.snap);
        let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
        let expected = rig.panels.takeover_place.map(|p| [p.rect.min.x + rig.origin.x, p.rect.min.y + rig.origin.y, p.rect.width(), p.rect.height()]);
        out.ev("shown", serde_json::json!({"sheet": name, "ready": ready, "after_ms": opened.elapsed().as_millis() as u64, "window": rig.sheet_rect(), "place": expected}));
        // The pictures load in their own time.
        rig.turns_for(true, Duration::from_millis(1500));
        let Some([x, y, w, h]) = rig.sheet_rect() else { continue };
        // The cursor over the list (Social: its people on the left).
        let (cx, cy) = if sheet == Sheet::Social { (x + w / 5, y + h / 2) } else { (x + w / 2, y + h * 3 / 5) };
        // SAFETY: a plain call; VRChat's Quick Menu leaves the cursor free.
        let _ = unsafe { SetCursorPos(cx, cy) };
        rig.turns_for(true, Duration::from_millis(300));
        let free = cursor_at() == (cx, cy);
        rig.point_at = (!free).then_some((cx, cy));
        out.ev("pointer", serde_json::json!({"sheet": name, "cursor_free": free, "at": [cx, cy]}));
        rig.still(&format!("{name}-top"));
        for (corner, right, what) in rig.corners() {
            out.ev("corner", serde_json::json!({"sheet": name, "corner": corner, "right": right, "under": what}));
        }
        out.ev("scroll_state", serde_json::json!({"sheet": name, "when": "before", "state": rig.scroll_state()}));
        let from = out.t();
        out.ev("scroll", serde_json::json!({"sheet": name, "how": "slow", "notches": 12, "gap_ms": 280}));
        scroll_while_turning(&mut rig, vec![-1; 12], Duration::from_millis(280));
        out.ev("frame_times", serde_json::json!({"sheet": name, "how": "slow", "times": rig.frame_times(from, out.t())}));
        out.ev("scroll_state", serde_json::json!({"sheet": name, "when": "slow", "state": rig.scroll_state()}));
        rig.still(&format!("{name}-middle"));
        let from = out.t();
        out.ev("scroll", serde_json::json!({"sheet": name, "how": "fast", "notches": 40, "gap_ms": 12}));
        scroll_while_turning(&mut rig, vec![-1; 40], Duration::from_millis(12));
        out.ev("frame_times", serde_json::json!({"sheet": name, "how": "fast", "times": rig.frame_times(from, out.t())}));
        out.ev("scroll_state", serde_json::json!({"sheet": name, "when": "fast", "state": rig.scroll_state()}));
        rig.still(&format!("{name}-bottom"));
        let from = out.t();
        scroll_while_turning(&mut rig, vec![1; 60], Duration::from_millis(12));
        out.ev("frame_times", serde_json::json!({"sheet": name, "how": "fast-up", "times": rig.frame_times(from, out.t())}));
        out.ev("scroll_state", serde_json::json!({"sheet": name, "when": "fast-up", "state": rig.scroll_state()}));
        rig.still(&format!("{name}-back-top"));
        // Kept out of a window video: what a capture reads of the sheet's place, with and without.
        let before = rig.still(&format!("{name}-capture-allowed"));
        {
            let (pointer, corner, pill, badge, translations) = (pointer::Pointer::default(), Corner::default(), Pill::default(), VideoBadge::default(), super::super::desk_translate::Host::default());
            set_all_overlays_excluded(true, &rig.windows, &pointer, &corner, &pill, &badge, &translations, &[]);
            rig.turns_for(true, Duration::from_millis(400));
            let during = grab([x, y, w, h]);
            if let Some(px) = &during {
                save_png(&out.dir.join(format!("{name}-capture-excluded.png")), px, w as u32, h as u32);
            }
            set_all_overlays_excluded(false, &rig.windows, &pointer, &corner, &pill, &badge, &translations, &[]);
            let differs = before.zip(during).map(|(a, b)| a.iter().zip(&b).filter(|(p, q)| p.abs_diff(**q) > 24).count() as f64 / a.len() as f64);
            out.ev("excluded", serde_json::json!({"sheet": name, "share_of_bytes_changed": differs}));
        }
        rig.turns_for(true, Duration::from_millis(300));
        rec.burst(&out, 900);
        out.ev("close", serde_json::json!({"sheet": name}));
        rig.panels.close_sheet();
        rig.point_at = None;
        let gone = rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none() && r.sheet_rect().is_none());
        rig.turns_for(true, Duration::from_millis(500));
        out.ev("closed", serde_json::json!({"sheet": name, "gone": gone, "gpu_window_kept": rig.windows.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).is_some(), "ours": rig.ours_visible()}));
    }
    // Long scrolling on the video history: our frame times and VRChat's frame rate while a sheet scrolls without a pause.
    let long = std::env::var("ORBITERS_LIVE_LONG_S").ok().and_then(|s| s.parse().ok()).unwrap_or(40u64);
    rig.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap);
    rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
    rig.turns_for(true, Duration::from_millis(1500));
    if let Some([x, y, w, h]) = rig.sheet_rect() {
        // SAFETY: a plain call.
        let _ = unsafe { SetCursorPos(x + w / 2, y + h * 3 / 5) };
    }
    out.ev("phase", serde_json::json!({"name": "scrolling", "seconds": long}));
    let from = out.t();
    let laps = (long * 1000 / (2 * 30 * 25)).max(1) as usize;
    let mut notches = Vec::new();
    for _ in 0..laps {
        notches.extend(std::iter::repeat_n(-1, 30));
        notches.extend(std::iter::repeat_n(1, 30));
    }
    scroll_while_turning(&mut rig, notches, Duration::from_millis(25));
    out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": "long", "times": rig.frame_times(from, out.t())}));
    out.ev("phase", serde_json::json!({"name": "sheet-at-rest", "seconds": 12}));
    let from = out.t();
    rig.turns_for(true, Duration::from_secs(12));
    out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": "at-rest", "times": rig.frame_times(from, out.t())}));
    // Everything closed: nothing of ours left on the screen.
    rec.burst(&out, 1200);
    out.ev("close", serde_json::json!({"sheet": "menu"}));
    rig.panels.close_sheet();
    rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
    rig.turns_for(false, Duration::from_secs(2));
    out.ev("closed", serde_json::json!({"sheet": "menu", "ours": rig.ours_visible()}));
    rec.stop.store(true, Ordering::Relaxed);
    recorder.join().unwrap();
    out.ev("end", serde_json::json!({"frames": rec.frames.load(Ordering::Relaxed)}));
    tap(VK_ESCAPE);
}

/// VRChat's own frame rate with the sheet scrolling without a pause against the same minutes with nothing of ours up, alternated (its log says
/// its rate every 10 s; `ORBITERS_LIVE_PHASE_S` each, default 60), and our frame times meanwhile. Nothing records the screen here: a recorder's
/// own grabs would cost VRChat frames.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_vrchat_frame_rate_while_a_sheet_scrolls() {
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec, pid, &scratch);
    let phase: u64 = std::env::var("ORBITERS_LIVE_PHASE_S").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    for round in 0..2 {
        out.ev("phase", serde_json::json!({"name": format!("alone {round}"), "seconds": phase}));
        rig.turns_for(false, Duration::from_secs(phase));
        // Our menu up around VRChat's first, as a person opens it: a sheet opens from it.
        rig.turns_for(true, Duration::from_secs(2));
        rig.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap);
        let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
        rig.turns_for(true, Duration::from_millis(1500));
        out.ev("shown", serde_json::json!({"sheet": "VideoHistory", "ready": ready, "window": rig.sheet_rect()}));
        assert!(ready, "the sheet did not show");
        if let Some([x, y, w, h]) = rig.sheet_rect() {
            // SAFETY: a plain call.
            let _ = unsafe { SetCursorPos(x + w / 2, y + h * 3 / 5) };
        }
        out.ev("phase", serde_json::json!({"name": format!("scrolling {round}"), "seconds": phase}));
        let from = out.t();
        let laps = (phase * 1000 / (2 * 30 * 25)).max(1) as usize;
        let mut notches = Vec::new();
        for _ in 0..laps {
            notches.extend(std::iter::repeat_n(-1, 30));
            notches.extend(std::iter::repeat_n(1, 30));
        }
        scroll_while_turning(&mut rig, notches, Duration::from_millis(25));
        out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": format!("scrolling {round}"), "times": rig.frame_times(from, out.t())}));
        out.ev("close", serde_json::json!({"sheet": "VideoHistory"}));
        rig.panels.close_sheet();
        rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
    }
    out.ev("phase", serde_json::json!({"name": "alone 2", "seconds": phase}));
    rig.turns_for(false, Duration::from_secs(phase));
    out.ev("end", serde_json::json!({}));
    tap(VK_ESCAPE);
}

/// The process's handles, windows, GDI objects, and the video memory it uses on the sheet's adapter (MB, local and shared).
fn holdings(rig: &Rig) -> serde_json::Value {
    use windows::Win32::Graphics::Dxgi::{IDXGIAdapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
    let mut handles = 0u32;
    // SAFETY: plain queries of this process.
    let (user, gdi) = unsafe {
        let me = GetCurrentProcess();
        let _ = GetProcessHandleCount(me, &mut handles);
        (GetGuiResources(me, GR_USEROBJECTS), GetGuiResources(me, GR_GDIOBJECTS))
    };
    let vram = rig.windows.gpu_sheet.as_ref().and_then(|g| {
        let dxgi: IDXGIDevice = g.device().cast().ok()?;
        // SAFETY: plain queries of the sheet's own device.
        let adapter: IDXGIAdapter3 = unsafe { dxgi.GetAdapter() }.ok()?.cast().ok()?;
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut shared = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: outputs are valid.
        unsafe {
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local).ok()?;
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut shared).ok()?;
        }
        Some([local.CurrentUsage as f64 / 1048576.0, shared.CurrentUsage as f64 / 1048576.0])
    });
    serde_json::json!({"handles": handles, "user": user, "gdi": gdi, "vram_mb": vram})
}

/// A sheet opened, scrolled and closed a hundred times beside VRChat (`ORBITERS_LIVE_CYCLES`): what the process holds before and after.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_sheet_cycles_beside_vrchat() {
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec, pid, &scratch);
    let cycles: usize = std::env::var("ORBITERS_LIVE_CYCLES").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    let cycle = |rig: &mut Rig, n: usize| -> bool {
        rig.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap);
        let shown = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
        if let Some([x, y, w, h]) = rig.sheet_rect() {
            // SAFETY: a plain call.
            let _ = unsafe { SetCursorPos(x + w / 2, y + h * 3 / 5) };
        }
        scroll_while_turning(rig, vec![if n % 2 == 0 { -1 } else { 1 }; 6], Duration::from_millis(15));
        rig.panels.close_sheet();
        let gone = rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none() && r.sheet_rect().is_none());
        rig.turns_for(true, Duration::from_millis(100));
        shown && gone
    };
    rig.turns_for(true, Duration::from_secs(2));
    for n in 0..5 {
        cycle(&mut rig, n);
    }
    let before = holdings(&rig);
    out.ev("before", before.clone());
    let mut failed = 0;
    for n in 0..cycles {
        if !cycle(&mut rig, n) {
            failed += 1;
        }
        if n % 20 == 19 {
            out.ev("cycles", serde_json::json!({"done": n + 1, "holds": holdings(&rig)}));
        }
    }
    let after = holdings(&rig);
    out.ev("after", serde_json::json!({"cycles": cycles, "failed": failed, "before": before, "after": after}));
    rig.panels.close_sheet();
    rig.turns_for(false, Duration::from_secs(1));
    tap(VK_ESCAPE);
    assert_eq!(failed, 0, "a sheet did not open or close in time");
    let (b, a) = (&before, &after);
    assert!(a["handles"].as_u64().unwrap() <= b["handles"].as_u64().unwrap() + 30, "handles grew: {b} -> {a}");
    assert!(a["gdi"].as_u64().unwrap() <= b["gdi"].as_u64().unwrap() + 4 && a["user"].as_u64().unwrap() <= b["user"].as_u64().unwrap() + 4, "GDI or USER objects grew: {b} -> {a}");
}

/// The software path's sheet that once stood 16 px above its place and never settled (`fps-sw`, batch 1211), hunted: the frame-rate run's
/// way in, `ORBITERS_LIVE_TRIES` times in one process (default 3): `ORBITERS_LIVE_IDLE_S` (default 20) with nothing of ours up, our menu for
/// 2 s, the video history opened. A sheet not settled in 5 s is followed 15 s more, its appear and paint said every half second.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_sheet_settle_hunt() {
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec, pid, &scratch);
    let tries: usize = std::env::var("ORBITERS_LIVE_TRIES").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    let idle: u64 = std::env::var("ORBITERS_LIVE_IDLE_S").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
    let mut missed = 0;
    for n in 0..tries {
        rig.turns_for(false, Duration::from_secs(idle));
        rig.turns_for(true, Duration::from_secs(2));
        let opened = Instant::now();
        rig.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap);
        let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
        let place = rig.panels.takeover_place.map(|p| [p.rect.min.x + rig.origin.x, p.rect.min.y + rig.origin.y, p.rect.width(), p.rect.height()]);
        out.ev("try", serde_json::json!({"n": n, "ready": ready, "after_ms": opened.elapsed().as_millis() as u64, "window": rig.sheet_rect(), "place": place, "state": rig.settle_state()}));
        if !ready {
            missed += 1;
            for _ in 0..30 {
                rig.turns_for(true, Duration::from_millis(500));
                out.ev("missed", serde_json::json!({"n": n, "window": rig.sheet_rect(), "state": rig.settle_state()}));
            }
        }
        rig.panels.close_sheet();
        rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
    }
    out.ev("hunt", serde_json::json!({"tries": tries, "missed": missed}));
    rig.turns_for(false, Duration::from_secs(1));
    tap(VK_ESCAPE);
    assert_eq!(missed, 0, "a sheet did not settle in 5 s");
}

/// A click at the sheet's cut corner with VRChat's own Quick Menu open (Esc sent as a keyboard's scan code, which frees the cursor): the screen
/// under and around the corner before and after the click, and whether VRChat's window is what the click reached.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_corner_click_with_vrchat_menu() {
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    tap(VK_MENU);
    // SAFETY: plain calls.
    let front = unsafe {
        let _ = SetForegroundWindow(window);
        std::thread::sleep(Duration::from_millis(300));
        GetForegroundWindow()
    };
    out.ev("front", serde_json::json!({"vrchat": front == window, "cursor_free_before": cursor_free(window)}));
    tap_scan(0x01);
    std::thread::sleep(Duration::from_millis(1500));
    let free = cursor_free(window);
    out.ev("quick_menu_key", serde_json::json!({"how": "scan code", "cursor_free": free}));
    let mut rig = Rig::new(out.clone(), rec, pid, &scratch);
    let (origin, client) = (rig.origin, rig.client);
    let whole = [origin.x as i32, origin.y as i32, client.x as i32, client.y as i32];
    if let Some(px) = grab(whole) {
        save_jpeg(&out.dir.join("menu-before-sheet.jpg"), &px, whole[2] as u32, whole[3] as u32, true);
    }
    rig.turns_for(true, Duration::from_secs(2));
    rig.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap);
    let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
    rig.turns_for(true, Duration::from_millis(1000));
    out.ev("shown", serde_json::json!({"ready": ready, "window": rig.sheet_rect()}));
    let Some([x, y, w, h]) = rig.sheet_rect() else { panic!("the sheet did not show") };
    for (corner, right, what) in rig.corners() {
        out.ev("corner", serde_json::json!({"corner": corner, "right": right, "under": what}));
    }
    // Around each bottom corner (the cut ones): 120 px square, before and after a click 2 px inside the sheet's rectangle at that corner.
    for (name, cx, cy) in [("bottom-left", x + 2, y + h - 3), ("bottom-right", x + w - 3, y + h - 3)] {
        let area = [cx - 60, cy - 60, 120, 120];
        // SAFETY: a plain call.
        let _ = unsafe { SetCursorPos(cx, cy) };
        rig.turns_for(true, Duration::from_millis(600));
        let at = cursor_at();
        let before = grab(area);
        if let Some(px) = &before {
            save_png(&out.dir.join(format!("{name}-before.png")), px, 120, 120);
        }
        let whole_before = grab(whole);
        click();
        rig.turns_for(true, Duration::from_millis(1200));
        let after = grab(area);
        if let Some(px) = &after {
            save_png(&out.dir.join(format!("{name}-after.png")), px, 120, 120);
        }
        let whole_after = grab(whole);
        if let Some(px) = &whole_after {
            save_jpeg(&out.dir.join(format!("{name}-after-whole.jpg")), px, whole[2] as u32, whole[3] as u32, true);
        }
        let changed = |a: Option<Vec<u8>>, b: Option<Vec<u8>>| a.zip(b).map(|(a, b)| a.iter().zip(&b).filter(|(p, q)| p.abs_diff(**q) > 24).count() as f64 / a.len() as f64);
        // SAFETY: a plain query.
        let reached = unsafe { GetAncestor(WindowFromPoint(POINT { x: cx, y: cy }), GA_ROOT) } == window;
        out.ev("click", serde_json::json!({"corner": name, "at": [cx, cy], "cursor": [at.0, at.1], "vrchat_window_there": reached,
            "corner_area_changed": changed(before, after), "screen_changed": changed(whole_before, whole_after), "sheet_still": rig.sheet_rect()}));
    }
    rig.panels.close_sheet();
    rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
    rig.turns_for(false, Duration::from_secs(1));
    if free {
        tap_scan(0x01);
    }
}
