//! The overlay's sheets over a real desktop VRChat (batch 1211, live test of the GPU sheet). Two runs, both `#[ignore]`d:
//! - `live_sheets_over_vrchat`: the panel half of the desktop loop ([`super::run`] from its placement down: follow, hover, wheel, springs,
//!   [`Windows::show`], the pacer) over VRChat's window with its Quick Menu open, the sheets opened in turn, scrolled with the real wheel
//!   (`SendInput` over the sheet), slowly and fast, while another thread records the screen (GDI, as a capture program sees it);
//! - `live_sheet_cycles_beside_vrchat`: a sheet opened, scrolled and closed a hundred times, handles, windows, GDI objects and video memory
//!   before and after.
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
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_MENU,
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

fn vrchat_window(pid: u32) -> HWND {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        // SAFETY: `found` is the `(pid, window)` below, for the duration of `EnumWindows`.
        let found = unsafe { &mut *(found.0 as *mut (u32, HWND)) };
        // SAFETY: a plain query.
        if unsafe { IsWindowVisible(hwnd) }.as_bool() && is_vrchat_window(hwnd, found.0) {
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

/// One notch of the wheel (`notches` < 0: towards the person, down the list), wherever the cursor is.
fn wheel(notches: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (notches * 120) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 } },
    };
    send(&[input]);
}

/// The left button pressed and let go, wherever the cursor is.
fn left_click() {
    let button = |flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    send(&[button(MOUSEEVENTF_LEFTDOWN)]);
    std::thread::sleep(Duration::from_millis(90));
    send(&[button(MOUSEEVENTF_LEFTUP)]);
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
    /// What the run sets in the facts each turn that only the service would give (batch 1213: what plays, for Now playing's copy-link button).
    facts_fix: Option<fn(&mut super::super::panels::Facts)>,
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
        Self { out, rec, window, pid, panels, windows: Windows::default(), snap, pacer, timer: super::super::pacing::HighResTimer::new(), origin, client, last: Instant::now(), presents: Vec::new(), point_at: None, facts_fix: None }
    }

    /// A turn of the desktop loop's panel half (`run`, from the placement down), with VRChat's Quick Menu open.
    fn turn(&mut self, open: bool) {
        let turn = Instant::now();
        pump();
        let (origin, client) = client_of(self.window);
        (self.origin, self.client) = (origin, client);
        let around = open.then_some(Around::QuickMenu);
        let places = if open { zones::layout_as(Around::QuickMenu, client, false) } else { Vec::new() };
        (self.panels.takeover_place, self.panels.back_place) = zones::sheet_places(client, self.snap.settings.orbit.page_size(true));
        self.panels.hint_place = zones::place(Zone::SheetHint, client);
        self.panels.set_open(around, places, &self.snap);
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
        if let Some(fix) = self.facts_fix {
            fix(&mut self.panels.facts);
            if let Some(panel) = self.panels.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        let cursor = self.point_at.unwrap_or_else(cursor_at);
        let on = hit(&self.panels, pos2(cursor.0 as f32, cursor.1 as f32) - origin.to_vec2());
        self.panels.hover(on);
        // The presses our windows heard, as the desktop's loop takes them (`press`): what they choose is saved through the backend.
        for (down, _) in take_presses() {
            if down {
                let _ = self.panels.press(&self.snap);
            } else {
                self.panels.release();
            }
        }
        let notches = WHEEL.swap(0, Ordering::Relaxed);
        if notches != 0 {
            self.panels.wheel(notches as f32 / 120.0);
        }
        let dt = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        self.panels.step_springs(dt);
        let (_, presented) = self.windows.show(&mut self.panels, &self.snap, origin, around);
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

    /// Where on the screen the open page's target that `wanted` picks is: the middle of the points the panels' own hit testing puts on it.
    fn point_of(&mut self, wanted: impl Fn(&super::super::panels::Action) -> bool) -> Option<(i32, i32)> {
        let [x, y, w, h] = self.sheet_rect()?;
        let (mut sum, mut n) = ((0i64, 0i64), 0i64);
        for py in (y..y + h).step_by(3) {
            for px in (x..x + w).step_by(3) {
                let on = hit(&self.panels, pos2(px as f32, py as f32) - self.origin.to_vec2());
                self.panels.hover(on);
                let page = self.panels.takeover.as_ref();
                if page.and_then(|p| p.hover.and_then(|i| p.items.get(i))).is_some_and(|item| wanted(&item.action)) {
                    (sum, n) = ((sum.0 + px as i64, sum.1 + py as i64), n + 1);
                }
            }
        }
        self.panels.hover(None);
        (n > 0).then(|| ((sum.0 / n) as i32, (sum.1 / n) as i32))
    }

    /// A press on the page's target that `wanted` picks, as a person gives it: the cursor taken there and the left button clicked (Windows sends it
    /// to our window under the cursor); when VRChat keeps the cursor in its middle, the panels told the pointer is there and the window's press
    /// recorded as its procedure records it. What it saved is applied as the service applies it. Whether the cursor was free.
    fn press_target(&mut self, wanted: impl Fn(&super::super::panels::Action) -> bool) -> Option<bool> {
        let (cx, cy) = self.point_of(wanted)?;
        // SAFETY: a plain call.
        let _ = unsafe { SetCursorPos(cx, cy) };
        self.turns_for(true, Duration::from_millis(400));
        let free = cursor_at() == (cx, cy);
        let _ = crate::screenshot::STILL_PATCHES.lock().map(|mut p| p.clear());
        if free {
            left_click();
        } else {
            self.point_at = Some((cx, cy));
            self.turns_for(true, Duration::from_millis(200));
            let id = self.sheet_hwnd().map_or(0, |h| h.0 as isize);
            super::record_mouse(true, id);
            self.turn(true);
            super::record_mouse(false, id);
        }
        self.turns_for(true, Duration::from_millis(400));
        self.point_at = None;
        let patches = std::mem::take(&mut *crate::screenshot::STILL_PATCHES.lock().unwrap());
        for patch in &patches {
            self.snap.settings = self.snap.settings.patched(patch).0.into();
        }
        super::super::panels::set_style(&self.snap.settings.orbit);
        self.out.ev("pressed", serde_json::json!({"at": [cx, cy], "cursor_free": free, "saved": patches}));
        Some(free)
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
    let titles = [(Sheet::Social, "Social"), (Sheet::All, "All tools"), (Sheet::Pictures, "Media"), (Sheet::Settings, "Settings"), (Sheet::VideoHistory, "Video history")];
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

/// Batch 1213 (the menus' two looks): the sheets over VRChat in Optimized, then in Best look, as the app paints them, the window's background made
/// as the app makes it (`ground`, by the helper program `ORBITERS_GROUND_HELPER` names). In each look: All tools opened and watched while its
/// background plays (Best look) or stands still (Optimized), a page under its head with the tabs, and Settings; the screen recorded in bursts as
/// each opens, a still of each at rest. Each phase is written with the wall clock's time (`epoch_ms`), for what measures this process's memory
/// from outside meanwhile (`ORBITERS_OVERLAY_RAM_BEFORE` set: as before batch 1213).
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_looks_over_vrchat() {
    use orbiters_core::settings::MenuRendering;
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec.clone(), pid, &scratch);
    let epoch = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let phase = |out: &Out, name: &str| out.ev("phase", serde_json::json!({"name": name, "epoch_ms": epoch()}));
    // The window's background as the app's default look has it, made as the app makes it.
    super::super::ground::REAL.store(true, Ordering::Relaxed);
    rig.snap.settings.appearance.background = orbiters_core::appearance::Background::PatternWaves;
    super::super::ground::follow_settings(&rig.snap.settings);
    let recorder = {
        let (rec, out) = (rec.clone(), out.clone());
        std::thread::spawn(move || record(rec, out))
    };
    phase(&out, "vrchat-alone");
    rig.turns_for(false, Duration::from_secs(5));
    phase(&out, "panels");
    rig.turns_for(true, Duration::from_secs(3));
    for rendering in [MenuRendering::Optimized, MenuRendering::BestLook] {
        let look = if rendering == MenuRendering::BestLook { "best" } else { "optimized" };
        // Best look is chosen on the Settings page itself, with the mouse (below); Optimized is where a person starts.
        if rendering == MenuRendering::Optimized {
            rig.snap.settings.orbit.rendering = rendering;
            super::super::panels::set_style(&rig.snap.settings.orbit);
        }
        assert_eq!(rig.snap.settings.orbit.rendering, rendering, "the look chosen on the Settings page");
        rig.turns_for(true, Duration::from_millis(500));
        for (sheet, title) in [(Sheet::All, "All tools"), (Sheet::Pictures, "Pictures"), (Sheet::Settings, "Settings"), (Sheet::All, "All tools")] {
            let name = format!("{look}-{sheet:?}");
            phase(&out, &format!("{name}-open"));
            rec.burst(&out, 5000);
            rig.panels.open_sheet(sheet, title, &rig.snap);
            let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
            out.ev("shown", serde_json::json!({"sheet": name, "ready": ready, "window": rig.sheet_rect(), "playing": super::super::ground::playing()}));
            // The opening plays (some 4 s), then rests: what is drawn at rest is counted.
            let from = out.t();
            rig.turns_for(true, Duration::from_secs(5));
            out.ev("frame_times", serde_json::json!({"sheet": name, "how": "opening", "times": rig.frame_times(from, out.t()), "playing": super::super::ground::playing()}));
            rig.still(&format!("{name}-rest"));
            phase(&out, &format!("{name}-rest"));
            let from = out.t();
            rig.turns_for(true, Duration::from_secs(4));
            out.ev("frame_times", serde_json::json!({"sheet": name, "how": "rest", "times": rig.frame_times(from, out.t())}));
            if sheet == Sheet::Settings {
                // The other look pressed on the page, then this one again: both ways, in each look's round, with the frames around each press.
                use super::super::panels::{Action, Pick};
                let other = if rendering == MenuRendering::BestLook { MenuRendering::Optimized } else { MenuRendering::BestLook };
                for (to, tag) in [(other, "other"), (rendering, "back")] {
                    let what = if to == MenuRendering::BestLook { "best-look" } else { "optimized" };
                    phase(&out, &format!("{look}-settings-press-{what}"));
                    rec.burst(&out, 3000);
                    let from = out.t();
                    let free = rig.press_target(|a| matches!(a, Action::Set(Pick::Rendering(r)) if *r == to));
                    assert!(free.is_some(), "{what} is on the Settings page");
                    assert_eq!(rig.snap.settings.orbit.rendering, to, "the press chose {what}");
                    rig.turns_for(true, Duration::from_secs(2));
                    out.ev("frame_times", serde_json::json!({"sheet": name, "how": format!("press {what} ({tag})"), "times": rig.frame_times(from, out.t())}));
                    rig.still(&format!("{look}-settings-pressed-{what}"));
                }
                phase(&out, &format!("{look}-settings-pressed"));
            }
        }
        rig.panels.close_sheet();
        rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
        rig.turns_for(true, Duration::from_secs(1));
        // The Quick Menu closed and opened again, and a page from it, in this look.
        phase(&out, &format!("{look}-menu-closed"));
        rig.turns_for(false, Duration::from_secs(2));
        phase(&out, &format!("{look}-menu-reopened"));
        rig.turns_for(true, Duration::from_secs(1));
        rec.burst(&out, 4000);
        rig.panels.open_sheet(Sheet::All, "All tools", &rig.snap);
        let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
        out.ev("shown", serde_json::json!({"sheet": format!("{look}-All-reopened"), "ready": ready, "playing": super::super::ground::playing()}));
        let from = out.t();
        rig.turns_for(true, Duration::from_secs(5));
        out.ev("frame_times", serde_json::json!({"sheet": format!("{look}-All-reopened"), "how": "opening", "times": rig.frame_times(from, out.t())}));
        rig.still(&format!("{look}-All-reopened-rest"));
        rig.panels.close_sheet();
        rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
        // Two minutes at rest with the menus closed: the memory of ours then (the sampler's file, between these two marks, has the helper too).
        phase(&out, &format!("{look}-closed-rest"));
        rig.turns_for(false, Duration::from_secs(120));
        let own = crate::perf::own::now();
        out.ev("memory", serde_json::json!({"look": look, "after_s": 120, "private_working_mb": own.private_working, "commit_mb": own.commit}));
        phase(&out, &format!("{look}-closed-rest-end"));
        // The menu up again for the next look's round.
        rig.turns_for(true, Duration::from_secs(2));
        if rendering == MenuRendering::Optimized {
            // Best look for the next round, chosen on the Settings page with the mouse.
            use super::super::panels::{Action, Pick};
            rig.panels.open_sheet(Sheet::Settings, "Settings", &rig.snap);
            rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
            rig.turns_for(true, Duration::from_millis(800));
            let free = rig.press_target(|a| matches!(a, Action::Set(Pick::Rendering(MenuRendering::BestLook))));
            assert!(free.is_some() && rig.snap.settings.orbit.rendering == MenuRendering::BestLook, "the press chose Best look");
        }
        rig.panels.close_sheet();
        rig.turns_until(Duration::from_secs(3), |r| r.panels.takeover.is_none());
    }
    phase(&out, "closed");
    rig.turns_for(false, Duration::from_secs(25));
    phase(&out, "closed-after-linger");
    rig.turns_for(false, Duration::from_secs(3));
    rec.stop.store(true, Ordering::Relaxed);
    recorder.join().unwrap();
    out.ev("end", serde_json::json!({"frames": rec.frames.load(Ordering::Relaxed), "epoch_ms": epoch()}));
    super::super::ground::REAL.store(false, Ordering::Relaxed);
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

/// Batch 1213 over a real desktop VRChat: a friend's activity in their head row, then opened and its period changed with the conversation scrolled
/// (where it stays), Only friends with N4N0 on and off, the Media page's head buttons under the real cursor, a picture saved in VRChat's picture
/// folder while Media shows (how soon it is at the top, and what the view did), and Now playing's copy-link button. Presses are the page's own
/// actions (this rig takes no clicks); the pointer, the wheel and what is seen are real. Stills in `ORBITERS_LIVE_OUT`.
#[test]
#[ignore = "drives a real VRChat window: see the module's comment"]
fn live_b1213_social_media() {
    use super::super::panels::{social_sheet, Action, Sheet, SocialKey};
    use orbiters_core::presence_history::{sample_heatmap, Period, PresenceHeatmap};
    init_dpi_and_winrt();
    let (out, rec, pid, scratch) = live_setup();
    let window = vrchat_window(pid);
    vrchat_in_front_with_its_menu(window, &out);
    let mut rig = Rig::new(out.clone(), rec.clone(), pid, &scratch);
    let recorder = {
        let (rec, out) = (rec.clone(), out.clone());
        std::thread::spawn(move || record(rec, out))
    };
    let now = orbiters_core::launcher_seen::now() as i64;
    let act = |rig: &mut Rig, action: Action| {
        let snap = rig.snap.clone();
        rig.panels.act(action, &snap, &mut super::super::Pressed::default());
        rig.turns_for(true, Duration::from_millis(400));
    };
    // Screen position of a point of the sheet's page (1024 units wide).
    let on_screen = |rig: &Rig, x: f32, y: f32| -> (i32, i32) {
        let place = rig.panels.takeover_place.expect("the sheet's place").rect;
        let unit = place.width() / 1024.0;
        ((rig.origin.x + place.min.x + x * unit) as i32, (rig.origin.y + place.min.y + y * unit) as i32)
    };
    let point = |rig: &mut Rig, at: (i32, i32)| {
        // SAFETY: a plain call; VRChat's Quick Menu leaves the cursor free.
        let _ = unsafe { SetCursorPos(at.0, at.1) };
        rig.turns_for(true, Duration::from_millis(500));
    };

    // 1) Social: a friend who has N4N0, their activity in their head row.
    let friends: Vec<String> = rig.snap.launcher.friends.iter().map(|f| f.id.clone()).collect();
    let friend = friends.first().cloned().expect("the bench's friends");
    let publish = |rig: &mut Rig, hm: PresenceHeatmap| {
        let mut social = (*rig.snap.social).clone();
        social.heatmap_overlay = Some(hm);
        social.play_intents.open = true;
        social.play_intents.eligible = friends.iter().step_by(3).cloned().collect();
        rig.snap.social.set(social);
        rig.turns_for(true, Duration::from_millis(400));
    };
    publish(&mut rig, sample_heatmap(&friend, Period::Days90, now));
    let snap = rig.snap.clone();
    rig.panels.open_sheet(Sheet::Social, social_sheet::TITLE, &snap);
    rig.panels.social.open = SocialKey::Person(super::super::panels::share_sheet::person_key(&friend));
    let ready = rig.turns_until(Duration::from_secs(5), Rig::sheet_ready);
    out.ev("social", serde_json::json!({"ready": ready, "strip": social_sheet::head_strip(&rig.panels.facts).map(|(r, c, cell)| ([r.min.x, r.min.y, r.width(), r.height()], c, cell))}));
    rig.turns_for(true, Duration::from_millis(1200));
    if let Some((r, _, _)) = social_sheet::head_strip(&rig.panels.facts) {
        let at = on_screen(&rig, r.center().x, r.center().y);
        point(&mut rig, at);
    }
    rig.still("1-social-activity-in-head-row-pointed");

    // 2) The activity opened, the conversation scrolled into it with the real wheel, then another period chosen.
    act(&mut rig, Action::SocialHeatmapToggle);
    let talk = on_screen(&rig, 760.0, 380.0);
    point(&mut rig, talk);
    rig.still("2-activity-open");
    scroll_while_turning(&mut rig, vec![-1, -1], Duration::from_millis(250));
    let before = rig.panels.facts.gallery_scroll;
    out.ev("activity_scrolled", serde_json::json!({"scroll": before, "state": rig.scroll_state()}));
    rig.still("3-activity-scrolled");
    let mut seen = Vec::new();
    act(&mut rig, Action::SocialHeatmapPeriod(Period::Days30));
    seen.push(("pressed", rig.panels.facts.gallery_scroll));
    publish(&mut rig, PresenceHeatmap { person: friend.clone(), period: Period::Days30, loading: true, ..Default::default() });
    seen.push(("loading", rig.panels.facts.gallery_scroll));
    rig.still("4-period-loading");
    rig.turns_for(true, Duration::from_millis(700));
    publish(&mut rig, sample_heatmap(&friend, Period::Days30, now));
    rig.turns_for(true, Duration::from_millis(800));
    seen.push(("read", rig.panels.facts.gallery_scroll));
    rig.still("5-period-30-days");
    out.ev("period_changed", serde_json::json!({"before": before, "seen": seen, "max": social_sheet::talk_max(&rig.panels.facts), "period": rig.panels.facts.social.heatmap.as_ref().map(|h| format!("{:?} loading {}", h.period, h.loading))}));
    act(&mut rig, Action::SocialHeatmapToggle);

    // 3) Only friends with N4N0, on then off.
    act(&mut rig, Action::SocialWithN4n0);
    rig.turns_for(true, Duration::from_millis(600));
    out.ev("only_n4n0_on", serde_json::json!({"on": rig.panels.facts.social.with_n4n0, "eligible": friends.iter().step_by(3).count()}));
    rig.still("6-only-friends-with-n4n0-on");
    act(&mut rig, Action::SocialWithN4n0);
    rig.turns_for(true, Duration::from_millis(600));
    rig.still("7-only-friends-with-n4n0-off");

    // 4) Media: the real listing of a picture folder of VRChat's (the bench's own list let go), its head buttons under the real cursor.
    let vrchat_pictures = scratch.join("VRChat-pictures");
    std::fs::create_dir_all(&vrchat_pictures).unwrap();
    for n in 0..6 {
        let path = vrchat_pictures.join("2026-12").join(format!("VRChat_2026-12-0{}_20-00-00.000_1280x720.png", n + 1));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbaImage::from_fn(320, 180, |x, y| image::Rgba([(n * 40) as u8, x as u8, y as u8, 255])).save(&path).unwrap();
    }
    let mut settings = (*rig.snap.settings).clone();
    settings.picture_folders = vec![vrchat_pictures.clone()];
    rig.snap.settings.set(settings);
    rig.panels.recents.lister = None;
    let snap = rig.snap.clone();
    rig.panels.open_sheet(Sheet::Pictures, super::super::panels::MEDIA, &snap);
    let listed = rig.turns_until(Duration::from_secs(20), |rig| rig.panels.facts.recent.len() >= 6);
    rig.turns_for(true, Duration::from_millis(1500));
    out.ev("media", serde_json::json!({"listed": listed, "tiles": rig.panels.facts.recent.len(), "title": rig.panels.facts.sheet_title}));
    rig.still("8-media");
    let head: Vec<(String, egui::Rect)> = super::super::panels::sheet_items(Sheet::Pictures, &rig.panels.facts)
        .into_iter()
        .filter(|i| i.rect.top() < super::super::panels::GALLERY_TOP)
        .map(|i| (format!("{:?}", i.look), i.rect))
        .collect();
    for (n, (look, r)) in head.iter().enumerate() {
        let at = on_screen(&rig, r.center().x, r.center().y);
        point(&mut rig, at);
        out.ev("head_pointed", serde_json::json!({"n": n, "look": look}));
        rig.still(&format!("9-media-head-pointed-{n}"));
    }
    // A picture saved by VRChat while Media shows, the view scrolled down a little: how soon it is at the top, and where the view is then.
    let tiles = on_screen(&rig, 512.0, 360.0);
    point(&mut rig, tiles);
    scroll_while_turning(&mut rig, vec![-1], Duration::from_millis(250));
    let top_before = rig.panels.facts.recent.first().map(|r| r.dir.clone());
    let scroll_before = rig.panels.facts.gallery_scroll;
    rig.still("10-media-before-the-new-picture");
    let path = vrchat_pictures.join("2026-12").join("VRChat_2026-12-11_23-59-00.000_1280x720.png");
    let saved = Instant::now();
    image::RgbaImage::from_fn(320, 180, |x, y| image::Rgba([250, x as u8, y as u8, 255])).save(&path).unwrap();
    let came = rig.turns_until(Duration::from_secs(5), |rig| rig.panels.facts.recent.first().is_some_and(|r| r.dir == path));
    let after_ms = saved.elapsed().as_millis() as u64;
    rig.turns_for(true, Duration::from_millis(300));
    out.ev("new_picture", serde_json::json!({"came": came, "after_ms": after_ms, "top_before": top_before, "scroll_before": scroll_before, "scroll_after": rig.panels.facts.gallery_scroll, "notices": crate::worlds::media_notices(&rig.panels.media_folders)}));
    rig.still("11-media-after-the-new-picture");
    // Scrolled back to the top: the new picture first.
    scroll_while_turning(&mut rig, vec![3], Duration::from_millis(200));
    rig.still("12-media-top-with-the-new-picture");
    rig.panels.close_sheet();
    rig.turns_for(true, Duration::from_millis(800));

    // 5) Now playing on the wing, with a link to copy.
    rig.facts_fix = Some(|f| {
        f.music = Some(("Sample Band - Night Drive".into(), true));
        f.can_copy_playing = true;
    });
    rig.turns_for(true, Duration::from_millis(1000));
    out.ev("wing", serde_json::json!({"ours": rig.ours_visible()}));
    if let Some(r) = grab([rig.origin.x as i32, rig.origin.y as i32, rig.client.x as i32, rig.client.y as i32]) {
        save_png(&out.dir.join("13-now-playing-copy-link.png"), &r, rig.client.x as u32, rig.client.y as u32);
    }
    rig.facts_fix = None;
    rig.turns_for(false, Duration::from_millis(600));
    rec.stop.store(true, Ordering::Relaxed);
    recorder.join().unwrap();
}
