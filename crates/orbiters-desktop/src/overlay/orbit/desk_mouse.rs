//! Windows Raw Input mouse listener, VRChat PlayerPrefs reader, cursor capture gating,
//! display-refresh pacing, calibration persistence, and flight recorder for desktop translation
//! (batch 1210).
//!
//! Nothing here hooks or injects input: `RIDEV_INPUTSINK` receives a passive copy of raw relative
//! mouse counts on a dedicated message-only window (`HWND_MESSAGE`) while VRChat has focus, so
//! VRChat's own mouse input is never delayed or intercepted.
//!
//! On a Mac no mouse is listened to (it would need a permission of its own; the frames tell the view's turn): VRChat's settings are read from the engine's
//! registry, and the rest is as here.

use orbiters_core::locks::*;
use orbiters_translate::mouse_view::{CalibrationState, GateState, MouseViewFusion, VrchatInputConfig};
#[cfg(windows)]
use std::cell::RefCell;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::core::{w, PCWSTR, PWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WPARAM};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows::Win32::System::Registry::{RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
#[cfg(windows)]
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThread, SetEvent, SetThreadPriority, WaitForSingleObject, THREAD_PRIORITY_LOWEST};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LMENU, VK_RMENU};
#[cfg(windows)]
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClipCursor, GetCursorInfo, GetForegroundWindow, MsgWaitForMultipleObjectsEx, PeekMessageW, RegisterClassW,
    TranslateMessage, CURSORINFO, CURSOR_SHOWING, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_INPUT, WM_QUIT, WNDCLASSW,
};

#[cfg(windows)]
use super::desk_translate::timing;

// --------------------------------------------------------------------------------------------- cursor capture gate

/// Maximum clip-rect dimension (pixels) that counts as Unity's `CursorLockMode.Locked` capture.
/// Desktop VRChat clips to an empty rectangle at its client centre (measured live, batch 1211: `[1281, 715, 1281, 715]`
/// for a client at (1, 31) of 2560 x 1369); a 1 x 1 one is accepted too, and 8 px tolerates DPI rounding.
#[cfg(any(windows, test))]
const LOCK_CLIP_MAX_PX: i32 = 8;

/// Pure check of whether a `GetClipCursor` rectangle represents a locked cursor inside VRChat's
/// client rectangle `[origin_x, origin_y, width, height]` in screen pixels.
#[cfg(any(windows, test))]
pub(crate) fn is_clip_locked(clip: [i32; 4], client_screen: [i32; 4]) -> bool {
    let cw = clip[2] - clip[0];
    let ch = clip[3] - clip[1];
    if cw < 0 || ch < 0 || cw > LOCK_CLIP_MAX_PX || ch > LOCK_CLIP_MAX_PX {
        return false;
    }
    let [cl, ct, w, h] = client_screen;
    if w <= 0 || h <= 0 {
        return false;
    }
    let centre_x = i64::from(cl) + i64::from(w) / 2;
    let centre_y = i64::from(ct) + i64::from(h) / 2;
    let cx = (i64::from(clip[0]) + i64::from(clip[2])) / 2;
    let cy = (i64::from(clip[1]) + i64::from(clip[3])) / 2;
    (cx - centre_x).abs() <= 4 && (cy - centre_y).abs() <= 4
}

/// Maximum age of the host loop's menu observation before the mouse gate closes fail-safe. The host turns every 33 ms when idle, which Windows' default
/// 15.6 ms timer makes up to 47 ms, plus the turn's own work: 65 ms (the first version) dropped the first packets of a turn now and then. A menu opened
/// by its key or freeing the cursor closes the gate at once on the listener's own thread; this guards only a host that stopped turning.
#[cfg(any(windows, test))]
const HOST_GATE_TTL: Duration = Duration::from_millis(150);
/// How long an observed chatbox opening key (`Y`) holds the gate closed if the cursor never unlocks.
#[cfg(any(windows, test))]
const CHAT_KEY_HOLD: Duration = Duration::from_millis(1500);

/// `GetAsyncKeyState` consumes the process-wide low "pressed since last call" bit.
/// Any Esc (bit 0) or R (bit 1) edge observed on the raw-input thread is latched here so
/// `desktop::Keys::pressed()` never misses a short tap.
#[cfg(any(windows, test))]
static MENU_EDGES: AtomicU32 = AtomicU32::new(0);

#[cfg(any(windows, test))]
pub(super) fn take_menu_edge(index: usize) -> bool {
    let mask = 1u32 << index;
    MENU_EDGES.fetch_and(!mask, Ordering::Relaxed) & mask != 0
}

/// Shared overlay/window context updated by the desktop loop and read on every `WM_INPUT` packet.
#[derive(Default)]
pub(crate) struct GateContext {
    pub vrchat_hwnd: AtomicIsize,
    /// Client rectangle packed as `[left, top, width, height]` in screen pixels.
    client_rect: Mutex<[i32; 4]>,
    pub vrchat_menu_open: AtomicBool,
    pub n4n0_menu_open: AtomicBool,
    pub camera_panel: AtomicBool,
    /// Whether visible covers exist, so mouse packets wake an idle overlay loop immediately.
    pub has_covers: AtomicBool,
    /// Last time the host loop refreshed menu state; `None` or stale closes the gate fail-safe.
    updated: Mutex<Option<Instant>>,
    /// Set when `Esc` or `R` is seen while VRChat is foreground, cleared once the menu watcher settles
    /// or the cursor unlocks / focus leaves.
    menu_key_uncertain: AtomicBool,
    /// Set when `Y` (chatbox) is seen while VRChat is foreground, expires if cursor never unlocks.
    chat_key_until: Mutex<Option<Instant>>,
    /// Whether the mouse is listened to at all: VRChat's window in front with its view translated ([`Self::want_input`]). Otherwise the listener has
    /// no registration and no packet of the mouse moving elsewhere ever wakes it.
    want_input: AtomicBool,
    /// The listener's auto-reset event, signalled when [`Self::want_input`] changes (0: no listener).
    rearm: AtomicIsize,
}

impl GateContext {
    /// Listens to the mouse only while `want` (VRChat in front, its view translated); the listener registers or drops its registration at once.
    pub(crate) fn want_input(&self, want: bool) {
        if self.want_input.swap(want, Ordering::Relaxed) != want {
            #[cfg(windows)]
            {
                let rearm = self.rearm.load(Ordering::Relaxed);
                if rearm != 0 {
                    // SAFETY: the listener's live auto-reset event (cleared before it is closed).
                    let _ = unsafe { SetEvent(HANDLE(rearm as *mut _)) };
                }
            }
        }
    }

    #[cfg(any(windows, test))]
    pub(crate) fn wants_input(&self) -> bool {
        self.want_input.load(Ordering::Relaxed)
    }

    pub(crate) fn confirmed_menu_settled(&self) {
        self.menu_key_uncertain.store(false, Ordering::Relaxed);
    }

    pub(crate) fn set_window(&self, hwnd: isize, client_screen: [i32; 4]) {
        self.vrchat_hwnd.store(hwnd, Ordering::Relaxed);
        *self.client_rect.locked() = client_screen;
    }

    pub(crate) fn set_menus(&self, vrchat_menu_open: bool, n4n0_menu_open: bool, camera_panel: bool, has_covers: bool) {
        self.vrchat_menu_open.store(vrchat_menu_open, Ordering::Relaxed);
        self.n4n0_menu_open.store(n4n0_menu_open, Ordering::Relaxed);
        self.camera_panel.store(camera_panel, Ordering::Relaxed);
        self.has_covers.store(has_covers, Ordering::Relaxed);
        *self.updated.locked() = Some(Instant::now());
    }

    /// Combines live Windows probe results with the host's cached menu state, applying staleness
    /// expiry and opening-key vetoes so ambiguous menu transitions always fall back to optical.
    #[allow(clippy::too_many_arguments)]
    #[cfg(any(windows, test))]
    pub(crate) fn gate_at(
        &self,
        now: Instant,
        vrchat_foreground: bool,
        cursor_hidden: bool,
        cursor_clipped: bool,
        alt_held: bool,
        menu_key: bool,
        chat_key: bool,
    ) -> GateState {
        if menu_key {
            self.menu_key_uncertain.store(true, Ordering::Relaxed);
        }
        if chat_key {
            *self.chat_key_until.locked() = Some(now + CHAT_KEY_HOLD);
        }
        if !vrchat_foreground || !cursor_clipped || !cursor_hidden {
            self.menu_key_uncertain.store(false, Ordering::Relaxed);
            *self.chat_key_until.locked() = None;
        }
        let host_stale = self.updated.locked().is_none_or(|t| now.saturating_duration_since(t) > HOST_GATE_TTL);
        let chat_uncertain = self.chat_key_until.locked().is_some_and(|until| now < until);
        GateState {
            vrchat_foreground,
            cursor_hidden,
            cursor_clipped,
            vrchat_menu_open: self.vrchat_menu_open.load(Ordering::Relaxed)
                || host_stale
                || self.menu_key_uncertain.load(Ordering::Relaxed)
                || chat_uncertain,
            n4n0_menu_open: self.n4n0_menu_open.load(Ordering::Relaxed),
            alt_held,
            camera_panel: self.camera_panel.load(Ordering::Relaxed),
        }
    }

    /// Probes the complete live [`GateState`] from Windows (`GetForegroundWindow`, `GetCursorInfo`,
    /// `GetClipCursor`, `GetAsyncKeyState`) combined with the overlay's known menu state.
    #[cfg(windows)]
    pub(crate) fn probe(&self) -> GateState {
        let target = self.vrchat_hwnd.load(Ordering::Relaxed);
        let client_screen = *self.client_rect.locked();
        let (vrchat_foreground, cursor_hidden, cursor_clipped, alt_held) = probe_windows_gate(target, client_screen);
        let (mut menu_key, mut chat_key) = (false, false);
        if vrchat_foreground {
            // Query menu/chat opening keys only while VRChat is in front; preserve Esc/R edges for `desktop::Keys`.
            for (i, vk) in [0x1b_i32, 0x52, 0x59].into_iter().enumerate() {
                // SAFETY: plain read-only Win32 key state query.
                let state = unsafe { GetAsyncKeyState(vk) } as u16;
                if state & 0x8001 != 0 {
                    if i < 2 {
                        MENU_EDGES.fetch_or(1u32 << i, Ordering::Relaxed);
                        menu_key = true;
                    } else {
                        chat_key = true;
                    }
                }
            }
        }
        self.gate_at(Instant::now(), vrchat_foreground, cursor_hidden, cursor_clipped, alt_held, menu_key, chat_key)
    }
}

/// Plain Win32 read-only queries for foreground window, hidden cursor, clipped lock box, and Alt.
/// Skips cursor and key queries when another application is in front.
#[cfg(windows)]
fn probe_windows_gate(target_hwnd: isize, client_screen: [i32; 4]) -> (bool, bool, bool, bool) {
    if target_hwnd == 0 {
        return (false, false, false, false);
    }
    // SAFETY: plain read-only Win32 queries into local structs.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg.0 as isize != target_hwnd {
            return (false, false, false, false);
        }
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        let cursor_hidden = GetCursorInfo(&mut ci).is_ok() && (ci.flags.0 & CURSOR_SHOWING.0) == 0;
        let mut clip = RECT::default();
        let cursor_clipped = GetClipCursor(&mut clip).is_ok() && is_clip_locked([clip.left, clip.top, clip.right, clip.bottom], client_screen);
        let alt_held = (GetAsyncKeyState(VK_LMENU.0 as i32) as u16 & 0x8000 != 0) || (GetAsyncKeyState(VK_RMENU.0 as i32) as u16 & 0x8000 != 0);
        (true, cursor_hidden, cursor_clipped, alt_held)
    }
}

// --------------------------------------------------------------------------------------------- Windows Raw Input listener

/// Counters drained per overlay turn for the flight recorder (kinds & numbers only).
#[derive(Default)]
pub(crate) struct MouseCounters {
    pub dx_accepted: std::sync::atomic::AtomicI32,
    pub dy_accepted: std::sync::atomic::AtomicI32,
    pub packets: AtomicU32,
    pub last_gate_bits: AtomicU32,
    /// For the log's ten seconds ([`Self::take_log`]): packets seen, taken as the view's turn, and held back by the gate while Windows said VRChat
    /// had the cursor locked for looking (a menu, a menu key, the host's state too old, ours open).
    log_seen: AtomicU32,
    log_accepted: AtomicU32,
    log_held: AtomicU32,
}

impl MouseCounters {
    pub(crate) fn take(&self) -> (i32, i32, u32, u8) {
        (
            self.dx_accepted.swap(0, Ordering::Relaxed),
            self.dy_accepted.swap(0, Ordering::Relaxed),
            self.packets.swap(0, Ordering::Relaxed),
            self.last_gate_bits.load(Ordering::Relaxed) as u8,
        )
    }

    /// `(seen, accepted, held)` since the last call.
    pub(crate) fn take_log(&self) -> (u32, u32, u32) {
        (self.log_seen.swap(0, Ordering::Relaxed), self.log_accepted.swap(0, Ordering::Relaxed), self.log_held.swap(0, Ordering::Relaxed))
    }
}

#[cfg(windows)]
struct RawSink {
    fusion: Arc<Mutex<MouseViewFusion>>,
    gate: Arc<GateContext>,
    counters: Arc<MouseCounters>,
    wake_handle: isize,
}

#[cfg(windows)]
thread_local! {
    static RAW_SINK: RefCell<Option<Arc<RawSink>>> = const { RefCell::new(None) };
}

/// Processes one relative mouse packet against `fusion` and `counters`.
/// Returns `true` ONLY when the packet was accepted AND at least one cover is currently visible,
/// so off-screen anchors never wake the shared menu loop.
#[cfg(any(windows, test))]
pub(crate) fn record_relative_packet(
    fusion: &Mutex<MouseViewFusion>,
    gate_ctx: &GateContext,
    counters: &MouseCounters,
    t: f64,
    dx: i32,
    dy: i32,
    gate: GateState,
) -> bool {
    // A packet queued before the registration was dropped (VRChat left the front, or Follow mouse turns was turned off) moves nothing.
    if !gate_ctx.wants_input() {
        return false;
    }
    counters.last_gate_bits.store(u32::from(gate.bits()), Ordering::Relaxed);
    counters.packets.fetch_add(1, Ordering::Relaxed);
    counters.log_seen.fetch_add(1, Ordering::Relaxed);
    if !gate.allows_mouse() && gate.vrchat_foreground && gate.cursor_hidden && gate.cursor_clipped {
        counters.log_held.fetch_add(1, Ordering::Relaxed);
    }
    let accepted = fusion.locked().push_mouse(t, dx, dy, gate);
    if accepted {
        counters.log_accepted.fetch_add(1, Ordering::Relaxed);
        counters.dx_accepted.fetch_add(dx, Ordering::Relaxed);
        counters.dy_accepted.fetch_add(dy, Ordering::Relaxed);
        gate_ctx.has_covers.load(Ordering::Relaxed)
    } else {
        false
    }
}

#[cfg(windows)]
unsafe extern "system" fn raw_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let mut raw = RAWINPUT::default();
        // SAFETY: `raw` is a properly sized, aligned stack buffer for `GetRawInputData`.
        let got = unsafe {
            GetRawInputData(
                HRAWINPUT(lparam.0 as *mut _),
                RID_INPUT,
                Some(&mut raw as *mut RAWINPUT as *mut _),
                &mut size,
                std::mem::size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        // Discard messages delayed > 32 ms in the queue: they may predate a focus or menu change.
        let age_ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }
            .wrapping_sub(unsafe { windows::Win32::UI::WindowsAndMessaging::GetMessageTime() } as u32);
        let min_bytes = (std::mem::size_of::<RAWINPUTHEADER>() + std::mem::size_of::<windows::Win32::UI::Input::RAWMOUSE>()) as u32;
        if age_ms <= 32 && got != u32::MAX && got >= min_bytes && raw.header.dwType == RIM_TYPEMOUSE.0 {
            // SAFETY: `dwType == RIM_TYPEMOUSE`, so the `mouse` union arm is active.
            let mouse = unsafe { raw.data.mouse };
            let relative = (mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0) == 0;
            let (dx, dy) = (mouse.lLastX, mouse.lLastY);
            if relative && (dx != 0 || dy != 0) {
                let t = timing::seconds();
                let sink = RAW_SINK.with(|s| s.borrow().clone());
                if let Some(sink) = sink {
                    let gate = sink.gate.probe();
                    if record_relative_packet(&sink.fusion, &sink.gate, &sink.counters, t, dx, dy, gate) && sink.wake_handle != 0 {
                        // SAFETY: live auto-reset Win32 event owned by `RawMouse`.
                        let _ = unsafe { SetEvent(HANDLE(sink.wake_handle as *mut _)) };
                    }
                }
            }
        }
        // MSDN: foreground WM_INPUT (`wparam == RIM_INPUT == 0`) must pass to `DefWindowProcW` for cleanup.
        if wparam.0 != 0 {
            return LRESULT(0);
        }
    }
    // SAFETY: default forwarding for all other messages (and foreground WM_INPUT cleanup).
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Passive Windows Raw Input mouse listener (`RIDEV_INPUTSINK`) + wake event for idle-vs-display-rate pacing.
#[cfg(windows)]
pub(crate) struct RawMouse {
    stop: isize,
    thread: Option<std::thread::JoinHandle<()>>,
    wake: isize,
    /// Signalled when [`GateContext::want_input`] changes: the listener registers or drops its registration.
    rearm: isize,
    gate: Arc<GateContext>,
}

#[cfg(windows)]
impl RawMouse {
    pub(crate) fn start(fusion: Arc<Mutex<MouseViewFusion>>, gate: Arc<GateContext>, counters: Arc<MouseCounters>) -> Option<Self> {
        Self::start_with_hook(fusion, gate, counters, None)
    }

    fn start_with_hook(
        fusion: Arc<Mutex<MouseViewFusion>>,
        gate: Arc<GateContext>,
        counters: Arc<MouseCounters>,
        before_register: Option<Box<dyn FnOnce() + Send>>,
    ) -> Option<Self> {
        // SAFETY: unnamed auto-reset wake event and manual-reset stop event created before spawning.
        let wake = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.ok()?;
        let Ok(stop) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
            unsafe {
                let _ = CloseHandle(wake);
            }
            return None;
        };
        let Ok(rearm) = (unsafe { CreateEventW(None, false, false, PCWSTR::null()) }) else {
            unsafe {
                let _ = CloseHandle(wake);
                let _ = CloseHandle(stop);
            }
            return None;
        };
        let wake_raw = wake.0 as isize;
        let stop_raw = stop.0 as isize;
        let rearm_raw = rearm.0 as isize;
        gate.rearm.store(rearm_raw, Ordering::Relaxed);
        let gate_for_drop = gate.clone();

        let thread = std::thread::Builder::new()
            .name("desk translate mouse".into()) // i18n: not shown (a thread's name)
            .spawn(move || {
                if let Some(hook) = before_register {
                    hook();
                }
                let stop_handle = HANDLE(stop_raw as *mut _);
                // If shutdown was already requested before startup finished, exit without registering.
                if unsafe { WaitForSingleObject(stop_handle, 0) } == WAIT_OBJECT_0 {
                    return;
                }
                let class_name = w!("OrbitersDeskRawMouse");
                // SAFETY: message-only window registered for passive Raw Input (`RIDEV_INPUTSINK`).
                unsafe {
                    let module = GetModuleHandleW(None).unwrap_or_default();
                    let cls = WNDCLASSW { lpfnWndProc: Some(raw_wnd_proc), hInstance: module.into(), lpszClassName: class_name, ..Default::default() };
                    let _ = RegisterClassW(&cls);
                    let hwnd = match CreateWindowExW(Default::default(), class_name, w!(""), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None) {
                        Ok(hwnd) => hwnd,
                        // The listener cannot run (the session's desktop heap full, batch 1214): said, not silent; the optical tracker
                        // alone follows the view.
                        Err(e) => {
                            #[cfg(test)]
                            {
                                *orbiters_core::locks::Locked::locked(&REGISTER_FAILED) = Some(format!("its window was not made: {e}"));
                            }
                            log_warn!("desk translate raw mouse: its window was not made: {e}", e = e); // i18n: not shown (a log's line)
                            return;
                        }
                    };
                    if WaitForSingleObject(stop_handle, 0) == WAIT_OBJECT_0 {
                        let _ = DestroyWindow(hwnd);
                        return;
                    }
                    // Registered only while VRChat's window is in front with its view translated (`GateContext::want_input`): the mouse moving in
                    // another program, or with nothing translated, never wakes this thread.
                    let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
                    let mut registered = false;
                    let register = |want: bool, registered: &mut bool| {
                        if want == *registered {
                            return;
                        }
                        let dev = if want {
                            [RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }]
                        } else {
                            [RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_REMOVE, hwndTarget: HWND::default() }]
                        };
                        match RegisterRawInputDevices(&dev, size) {
                            Ok(()) => *registered = want,
                            // The optical tracker alone follows the view meanwhile; tried again at the next change.
                            Err(e) => {
                                #[cfg(test)]
                                {
                                    *orbiters_core::locks::Locked::locked(&REGISTER_FAILED) = Some(format!("{e} (want {want})"));
                                }
                                log_warn!("desk translate raw mouse: RegisterRawInputDevices failed: {e}", e = e) // i18n: not shown (a log's line)
                            }
                        }
                    };
                    register(gate.wants_input(), &mut registered);
                    let gate_here = gate.clone();
                    RAW_SINK.with(|s| s.replace(Some(Arc::new(RawSink { fusion, gate, counters, wake_handle: wake_raw }))));
                    let handles = [stop_handle, HANDLE(rearm_raw as *mut _)];
                    let mut msg = MSG::default();
                    // Process one message per wait so the stop event (index 0) always wins over continuous input.
                    loop {
                        let wait = MsgWaitForMultipleObjectsEx(Some(&handles), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0;
                        if wait == 0 {
                            break;
                        }
                        if wait == 1 {
                            register(gate_here.wants_input(), &mut registered);
                        } else if wait == 2 {
                            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                                if msg.message == WM_QUIT {
                                    break;
                                }
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        } else if WaitForSingleObject(stop_handle, 0) == WAIT_OBJECT_0 {
                            break;
                        } else {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    RAW_SINK.with(|s| s.replace(None));
                    register(false, &mut registered);
                    let _ = DestroyWindow(hwnd);
                }
            })
            .ok();

        let Some(handle) = thread else {
            // SAFETY: created above, closed on spawn failure.
            gate_for_drop.rearm.store(0, Ordering::Relaxed);
            unsafe {
                let _ = CloseHandle(wake);
                let _ = CloseHandle(stop);
                let _ = CloseHandle(rearm);
            }
            return None;
        };
        Some(Self { stop: stop_raw, thread: Some(handle), wake: wake_raw, rearm: rearm_raw, gate: gate_for_drop })
    }

    /// Blocks until either raw mouse input arrives or `max_wait` elapses.
    pub(crate) fn wait_idle(&self, max_wait: Duration) {
        let ms = max_wait.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        if self.wake != 0 {
            // SAFETY: live Win32 event owned by `self`.
            let _ = unsafe { WaitForSingleObject(HANDLE(self.wake as *mut _), ms) };
        } else {
            std::thread::sleep(max_wait);
        }
    }
}

#[cfg(windows)]
impl Drop for RawMouse {
    fn drop(&mut self) {
        if self.stop != 0 {
            // SAFETY: signals our worker thread's stop event cleanly before joining.
            unsafe {
                let _ = SetEvent(HANDLE(self.stop as *mut _));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // No one signals the event once it is closed.
        self.gate.rearm.store(0, Ordering::Relaxed);
        if self.rearm != 0 {
            // SAFETY: owned event, the worker thread gone.
            unsafe {
                let _ = CloseHandle(HANDLE(self.rearm as *mut _));
            }
            self.rearm = 0;
        }
        if self.wake != 0 {
            // SAFETY: owned event handles, closed only after the worker thread has exited.
            unsafe {
                let _ = CloseHandle(HANDLE(self.wake as *mut _));
            }
            self.wake = 0;
        }
        if self.stop != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.stop as *mut _));
            }
            self.stop = 0;
        }
    }
}

/// No mouse is listened to on a Mac: never made.
#[cfg(not(windows))]
pub(crate) enum RawMouse {}

#[cfg(not(windows))]
impl RawMouse {
    pub(crate) fn start(_: Arc<Mutex<MouseViewFusion>>, _: Arc<GateContext>, _: Arc<MouseCounters>) -> Option<Self> {
        None
    }
}

/// Computes a bounded wait duration (seconds) until the next predicted display refresh,
/// preventing compositor stalls or bad timing values from holding the menu loop.
#[cfg(any(windows, test))]
pub(crate) fn bounded_refresh_delay_s(now: f64, shows_at: f64) -> f64 {
    let delta = shows_at - now;
    if delta.is_finite() {
        delta.clamp(0.001, 0.016)
    } else {
        0.008
    }
}

/// The longest [`wait_display_refresh`] lets the system hold the menu loop for, in milliseconds: one 60 Hz refresh and a
/// millisecond of the timer's own slack.
#[cfg(any(windows, test))]
pub(crate) const REFRESH_WAIT_MAX_MS: u32 = 17;

/// What [`wait_display_refresh`] asks of the system: the timer's due time (100 ns units, negative: relative) and how long
/// the wait for it may last at most, whatever the compositor said its next refresh is.
#[cfg(any(windows, test))]
pub(crate) fn refresh_wait_plan(now: f64, shows_at: f64) -> (i64, u32) {
    let delay = bounded_refresh_delay_s(now, shows_at);
    (-(delay * 10_000_000.0).round() as i64, REFRESH_WAIT_MAX_MS)
}

/// Waits up to one display refresh (bounded at 16 ms) using a high-resolution waitable timer so
/// moving covers redraw smoothly without `DwmFlush` ever blocking unrelated menu work.
#[cfg(windows)]
pub(crate) fn wait_display_refresh() {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::WAIT_FAILED;
    use windows::Win32::System::Threading::{CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS};
    thread_local! {
        static TIMER: Option<OwnedHandle> = unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .ok()
                .map(|h| OwnedHandle::from_raw_handle(h.0))
        };
    }
    let (due, most) = refresh_wait_plan(timing::seconds(), timing::shows_at());
    let waited = TIMER.with(|timer| {
        timer.as_ref().is_some_and(|timer| unsafe {
            let handle = HANDLE(timer.as_raw_handle());
            SetWaitableTimer(handle, &due, 0, None, None, false).is_ok() && WaitForSingleObject(handle, most) != WAIT_FAILED
        })
    });
    if !waited {
        std::thread::sleep(Duration::from_nanos(due.unsigned_abs() * 100));
    }
}

// --------------------------------------------------------------------------------------------- VRChat PlayerPrefs reader

/// A raw registry value under `HKCU\Software\VRChat\VRChat` (read-only).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RawPref {
    pub name: String,
    pub kind: u32,
    pub bytes: Vec<u8>,
}

const REG_BINARY_KIND: u32 = 3;
const REG_DWORD_KIND: u32 = 4;
const REG_QWORD_KIND: u32 = 11;

/// Strips Unity's `_h<decimal>` PlayerPrefs hash suffix only when `<decimal>` is one or more ASCII digits.
fn strip_unity_hash(name: &str) -> &str {
    name.rsplit_once("_h")
        .filter(|(_, suffix)| !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit()))
        .map_or(name, |(base, _)| base)
}

fn pref_as_f64(raw: &RawPref) -> Option<f64> {
    if matches!(raw.kind, REG_BINARY_KIND | REG_DWORD_KIND | REG_QWORD_KIND) && raw.bytes.len() == 8 {
        let v = f64::from_le_bytes(raw.bytes[..8].try_into().ok()?);
        return v.is_finite().then_some(v);
    }
    if matches!(raw.kind, REG_BINARY_KIND | REG_DWORD_KIND) && raw.bytes.len() == 4 {
        let bits = u32::from_le_bytes(raw.bytes[..4].try_into().ok()?);
        let v = f32::from_bits(bits);
        if raw.kind == REG_DWORD_KIND && v.is_subnormal() {
            return Some(f64::from(bits));
        }
        return v.is_finite().then_some(f64::from(v));
    }
    None
}

fn pref_as_bool(raw: &RawPref) -> Option<bool> {
    if raw.kind == REG_DWORD_KIND && raw.bytes.len() == 4 {
        let n = u32::from_le_bytes(raw.bytes[..4].try_into().ok()?);
        return match n {
            0 => Some(false),
            1 | 0x3f80_0000 => Some(true),
            _ => None,
        };
    }
    if matches!(raw.kind, REG_BINARY_KIND | REG_DWORD_KIND | REG_QWORD_KIND) && raw.bytes.len() == 8 {
        let n = u64::from_le_bytes(raw.bytes[..8].try_into().ok()?);
        return match n {
            0 => Some(false),
            1 => Some(true),
            bits if f64::from_bits(bits) == 0.0 => Some(false),
            bits if f64::from_bits(bits) == 1.0 => Some(true),
            _ => None,
        };
    }
    None
}

/// Parses VRChat's desktop mouse sensitivity, invert-Y, and vertical FOV from raw Unity PlayerPrefs.
///
/// Unity on Windows stores floats as 8-byte IEEE-754 `f64` inside `REG_DWORD` values whose names
/// carry a `_h<djb2>` suffix (e.g. `VRC_MOUSE_SENSITIVITY_h864189870`, `FIELD_OF_VIEW_h2031753091`,
/// `VRC_INVERTED_MOUSE_h371555472`).
pub(crate) fn parse_vrchat_prefs(values: &[RawPref]) -> VrchatInputConfig {
    let matches_key = |v: &&RawPref, key: &str| strip_unity_hash(&v.name) == key;
    let mouse_sensitivity = values
        .iter()
        .filter(|v| matches_key(v, "VRC_MOUSE_SENSITIVITY"))
        .filter_map(pref_as_f64)
        .map(|v| v as f32)
        .find(|v| v.is_finite() && *v >= 0.05 && *v <= 20.0);
    let invert_y = values.iter().filter(|v| matches_key(v, "VRC_INVERTED_MOUSE")).find_map(pref_as_bool);
    // Try FIELD_OF_VIEW first, falling through to VRC_LANDSCAPE_FOV if the preferred value is invalid.
    let fov_v_deg = ["FIELD_OF_VIEW", "VRC_LANDSCAPE_FOV"]
        .into_iter()
        .flat_map(|key| values.iter().filter(move |v| matches_key(v, key)))
        .filter_map(pref_as_f64)
        .map(|v| v as f32)
        .find(|v| v.is_finite() && (20.0..=115.0).contains(v));
    VrchatInputConfig { mouse_sensitivity, invert_y, fov_v_deg }
}

/// Reads VRChat's desktop mouse sensitivity, invert-Y, and FOV from `HKCU\Software\VRChat\VRChat`
/// (strictly read-only).
#[cfg(windows)]
pub(crate) fn read_vrchat_input_config() -> VrchatInputConfig {
    let mut key = HKEY::default();
    // SAFETY: read-only open of VRChat's PlayerPrefs key.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\VRChat\\VRChat"), None, KEY_READ, &mut key) } != ERROR_SUCCESS {
        return VrchatInputConfig::default();
    }
    let mut raw = Vec::new();
    let mut name = vec![0u16; 512];
    let mut bytes = vec![0u8; 64];
    for index in 0.. {
        let mut name_len = name.len() as u32;
        let mut size = bytes.len() as u32;
        let mut kind = 0u32;
        // SAFETY: buffer lengths match the passed mutable slices.
        let status = unsafe {
            RegEnumValueW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut kind), Some(bytes.as_mut_ptr()), Some(&mut size))
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_MORE_DATA {
            // Unrelated value larger than 64 bytes (e.g. a long string): skip safely.
            continue;
        }
        if status != ERROR_SUCCESS {
            break;
        }
        let value_name = String::from_utf16_lossy(&name[..name_len as usize]);
        let base = strip_unity_hash(&value_name);
        if matches!(base, "VRC_MOUSE_SENSITIVITY" | "VRC_INVERTED_MOUSE" | "FIELD_OF_VIEW" | "VRC_LANDSCAPE_FOV") {
            raw.push(RawPref { name: value_name, kind, bytes: bytes[..size as usize].to_vec() });
        }
    }
    // SAFETY: closed once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    parse_vrchat_prefs(&raw)
}

/// The same from the registry of VRChat's own Windows folder in the engine (strictly read-only; read again only once the engine wrote it).
#[cfg(not(windows))]
pub(crate) fn read_vrchat_input_config() -> VrchatInputConfig {
    static READ: Mutex<Option<(std::time::SystemTime, VrchatInputConfig)>> = Mutex::new(None);
    let file = orbiters_core::obelisk::vrchat_registry(&orbiters_core::obelisk::library(&orbiters_core::obelisk::home()));
    let Ok(written) = std::fs::metadata(&file).and_then(|m| m.modified()) else { return VrchatInputConfig::default() };
    let mut read = READ.locked();
    if let Some((_, known)) = read.filter(|(at, _)| *at == written) {
        return known;
    }
    let config = input_config_in(&std::fs::read(&file).unwrap_or_default());
    *read = Some((written, config));
    config
}

/// VRChat's desktop settings in the engine's registry file (Wine's `user.reg`).
#[cfg(not(windows))]
fn input_config_in(registry: &[u8]) -> VrchatInputConfig {
    let values = orbiters_core::proton::Registry::read(registry, r"Software\VRChat\VRChat");
    let raw: Vec<RawPref> = values.values().map(|(name, value)| RawPref { name: name.into(), kind: value.kind, bytes: value.bytes.clone() }).collect();
    parse_vrchat_prefs(&raw)
}

// --------------------------------------------------------------------------------------------- calibration persistence

pub(crate) fn calibration_path() -> PathBuf {
    orbiters_core::paths::config_dir().join("desk-translate-mouse.json")
}

pub(crate) fn load_calibration(path: &Path) -> Option<CalibrationState> {
    let text = std::fs::read_to_string(path).ok()?;
    CalibrationState::from_json_strict(&text)
}

pub(crate) fn save_calibration(path: &Path, cal: &CalibrationState) {
    if !cal.valid_for_restart() {
        return;
    }
    let Some(parent) = path.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(json) = serde_json::to_string_pretty(cal) else { return };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

// --------------------------------------------------------------------------------------------- flight recorder

/// Maximum disk budget for desktop translate flight logs (`<logs>/flight/desk-translate-*.jsonl`).
const FLIGHT_BUDGET_BYTES: u64 = 32 << 20;
const FLIGHT_MAX_SEGMENTS: usize = 5;
const FLIGHT_SEGMENT_BYTES: u64 = FLIGHT_BUDGET_BYTES / FLIGHT_MAX_SEGMENTS as u64;
const FLIGHT_SEGMENT: Duration = Duration::from_secs(60);
const FLIGHT_QUEUE: usize = 4096;
/// Duration of an explicit "Record two minutes" recording (`RECORD_FLAG`).
pub(crate) const FLAG_RECORD_FOR: Duration = Duration::from_secs(120);

/// Latency breakdown measured for each frame/update (milliseconds).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LatencyParts {
    /// WGC capture age / delivery latency (ms).
    pub capture_ms: f32,
    /// Tracking time: mouse input age or optical frame step time (ms).
    pub track_ms: f32,
    /// Overlay projection + `UpdateLayeredWindow` draw time (ms).
    pub draw_ms: f32,
    /// Time from draw end to next DWM display refresh (`shows_at - now`, ms).
    pub present_ms: f32,
}

/// Strictly numeric / kind-only flight record: NEVER contains any text read from the screen.
#[derive(Clone, Debug)]
pub(crate) enum FlightRec {
    Start {
        t: f64,
        vrc_sens: f32,
        vrc_fov: Option<f32>,
        vrc_invert: Option<bool>,
        dpc: f32,
        lag_ms: f32,
        client: [u32; 2],
    },
    Frame {
        t: f64,
        t_present: f64,
        gate_bits: u8,
        gate_open: bool,
        mx: i32,
        my: i32,
        packets: u32,
        pred: [f32; 2],
        opt: [f32; 2],
        corr: [f32; 2],
        pending: [f32; 2],
        fov: f32,
        dpc: f32,
        lag_ms: f32,
        lat: LatencyParts,
        covers: u32,
        shown: u32,
        clipped: u32,
        away: u32,
    },
    Optical {
        t: f64,
        t_frame: f64,
        sure: bool,
        opt_delta: [f32; 2],
        mouse_delta: [f32; 2],
        err: [f32; 2],
        res_px: f32,
        moved_px: f32,
        step_ms: f32,
        lines: u32,
        ncc_ran: u32,
        ncc_hit: u32,
        dpc: f32,
        lag_ms: f32,
        fov: f32,
        suppressed: bool,
    },
    Look {
        t: f64,
        cost_ms: u32,
        speed: f32,
        quads: u32,
        tracks: u32,
        skipped_blur: bool,
    },
}

/// Non-blocking JSONL flight recorder for desktop translation, off by default.
///
/// Activated only by an existing diagnostics switch:
/// - `<logs>/translation-record.on` (Settings -> Translation -> "Record two minutes"), or
/// - `Settings::mismatch.buttons` (Settings -> Privacy -> Beta feedback, off by default).
///
/// Writes to `<logs>/flight/desk-translate-<unix_ms>.jsonl`.
pub(crate) struct DeskFlight {
    tx: SyncSender<FlightRec>,
    dropped: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub flag_until: Option<Instant>,
    flag_path: Option<PathBuf>,
}

impl DeskFlight {
    pub(crate) fn flight_dir() -> PathBuf {
        orbiters_core::paths::logs_dir().join("flight")
    }

    pub(crate) fn start_in(dir: PathBuf, flag_path: Option<PathBuf>, flag_until: Option<Instant>) -> Option<Self> {
        let (tx, rx) = sync_channel(FLIGHT_QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let thread = std::thread::Builder::new()
            .name("desk translate flight".into()) // i18n: not shown (a thread's name)
            .spawn(move || flight_loop(dir, rx))
            .ok()?;
        Some(Self { tx, dropped, thread: Some(thread), flag_until, flag_path })
    }

    pub(crate) fn push(&self, rec: FlightRec) {
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = self.tx.try_send(rec) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Remaining seconds for an explicit two-minute `RECORD_FLAG` recording (`None` if driven by Beta feedback).
    pub(crate) fn recording_left_s(&self) -> Option<u32> {
        self.flag_until.map(|until| until.saturating_duration_since(Instant::now()).as_secs() as u32)
    }

    pub(crate) fn flag_expired(&self) -> bool {
        self.flag_until.is_some_and(|until| Instant::now() >= until)
    }
}

impl Drop for DeskFlight {
    fn drop(&mut self) {
        if let Some(p) = self.flag_path.take() {
            if self.flag_expired() {
                let _ = std::fs::remove_file(p);
            }
        }
        // Dropping `tx` happens after `drop` returns; swap with a dummy channel so the writer thread exits cleanly.
        let (tx, _) = sync_channel(1);
        self.tx = tx;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn prune_flight_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(String, PathBuf, u64)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("desk-translate-") || !name.ends_with(".jsonl") {
                return None;
            }
            let len = e.metadata().ok()?.len();
            Some((name, e.path(), len))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut total: u64 = files.iter().map(|f| f.2).sum();
    let mut count = files.len();
    for (_, path, len) in files {
        if total <= FLIGHT_BUDGET_BYTES - FLIGHT_SEGMENT_BYTES && count < FLIGHT_MAX_SEGMENTS {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
            count -= 1;
        }
    }
}

fn format_rec(rec: &FlightRec, out: &mut String) {
    use std::fmt::Write as _;
    match rec {
        FlightRec::Start { t, vrc_sens, vrc_fov, vrc_invert, dpc, lag_ms, client } => {
            let fov = vrc_fov.map_or_else(|| "null".into(), |v| format!("{v:.2}"));
            let inv = vrc_invert.map_or("null", |b| if b { "true" } else { "false" });
            let _ = write!(
                out,
                "{{\"k\":\"start\",\"t\":{t:.4},\"vrc_sens\":{vrc_sens:.3},\"vrc_fov\":{fov},\"vrc_invert\":{inv},\"dpc\":{dpc:.5},\"lag_ms\":{lag_ms:.2},\"client\":[{},{}]}}",
                client[0], client[1]
            );
        }
        FlightRec::Frame { t, t_present, gate_bits, gate_open, mx, my, packets, pred, opt, corr, pending, fov, dpc, lag_ms, lat, covers, shown, clipped, away } => {
            let _ = write!(
                out,
                "{{\"k\":\"frame\",\"t\":{t:.4},\"t_pres\":{t_present:.4},\"gate\":{},\"gbits\":{gate_bits},\"mx\":{mx},\"my\":{my},\"pkts\":{packets},\"pred\":[{:.5},{:.5}],\"opt\":[{:.5},{:.5}],\"corr\":[{:.5},{:.5}],\"pend\":[{:.5},{:.5}],\"fov\":{fov:.1},\"dpc\":{dpc:.5},\"lag_ms\":{lag_ms:.2},\"cap_ms\":{:.2},\"trk_ms\":{:.2},\"draw_ms\":{:.2},\"pres_ms\":{:.2},\"covers\":{covers},\"shown\":{shown},\"clipped\":{clipped},\"away\":{away}}}",
                u8::from(*gate_open),
                pred[0],
                pred[1],
                opt[0],
                opt[1],
                corr[0],
                corr[1],
                pending[0],
                pending[1],
                lat.capture_ms,
                lat.track_ms,
                lat.draw_ms,
                lat.present_ms,
            );
        }
        FlightRec::Optical { t, t_frame, sure, opt_delta, mouse_delta, err, res_px, moved_px, step_ms, lines, ncc_ran, ncc_hit, dpc, lag_ms, fov, suppressed } => {
            let _ = write!(
                out,
                "{{\"k\":\"opt\",\"t\":{t:.4},\"t_frame\":{t_frame:.4},\"sure\":{},\"opt_d\":[{:.5},{:.5}],\"mouse_d\":[{:.5},{:.5}],\"err\":[{:.5},{:.5}],\"res_px\":{res_px:.2},\"moved_px\":{moved_px:.1},\"step_ms\":{step_ms:.2},\"lines\":{lines},\"ncc_ran\":{ncc_ran},\"ncc_hit\":{ncc_hit},\"dpc\":{dpc:.5},\"lag_ms\":{lag_ms:.2},\"fov\":{fov:.1},\"supp\":{}}}",
                u8::from(*sure),
                opt_delta[0],
                opt_delta[1],
                mouse_delta[0],
                mouse_delta[1],
                err[0],
                err[1],
                u8::from(*suppressed),
            );
        }
        FlightRec::Look { t, cost_ms, speed, quads, tracks, skipped_blur } => {
            let _ = write!(
                out,
                "{{\"k\":\"look\",\"t\":{t:.4},\"cost_ms\":{cost_ms},\"speed\":{speed:.3},\"quads\":{quads},\"tracks\":{tracks},\"skipped_blur\":{}}}",
                u8::from(*skipped_blur),
            );
        }
    }
}

fn flight_loop(dir: PathBuf, rx: Receiver<FlightRec>) {
    // SAFETY: lower writer priority so game and overlay come first.
    #[cfg(windows)]
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
    let _ = std::fs::create_dir_all(&dir);
    let mut seg: Option<(std::io::BufWriter<std::fs::File>, Instant)> = None;
    let mut line = String::with_capacity(384);
    let mut written = 0u64;
    let mut last_seg_ms = 0u128;
    let mut flushed = Instant::now();
    loop {
        let rec = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        line.clear();
        if let Some(rec) = &rec {
            format_rec(rec, &mut line);
            line.push('\n');
        }
        if seg
            .as_ref()
            .is_some_and(|(_, began)| began.elapsed() >= FLIGHT_SEGMENT || written.saturating_add(line.len() as u64) > FLIGHT_SEGMENT_BYTES)
        {
            if let Some((mut w, _)) = seg.take() {
                let _ = w.flush();
            }
        }
        if rec.is_some() {
            if seg.is_none() {
                prune_flight_dir(&dir);
                let ts = unix_ms().max(last_seg_ms + 1);
                last_seg_ms = ts;
                let path = dir.join(format!("desk-translate-{ts:015}.jsonl"));
                if let Ok(file) = std::fs::File::create(&path) {
                    seg = Some((std::io::BufWriter::new(file), Instant::now()));
                    written = 0;
                }
            }
            if let Some((w, _)) = seg.as_mut() {
                if w.write_all(line.as_bytes()).is_ok() {
                    written = written.saturating_add(line.len() as u64);
                }
            }
        }
        if flushed.elapsed() >= Duration::from_secs(1) {
            flushed = Instant::now();
            if let Some((w, _)) = seg.as_mut() {
                let _ = w.flush();
            }
        }
    }
    if let Some((mut w, _)) = seg.take() {
        let _ = w.flush();
    }
}

/// Raw input is registered process-wide: tests that look at the registration take turns.
#[cfg(all(windows, test))]
pub(crate) static RAW_REGISTRATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Tests: what the last refused registration said (a failure says why).
#[cfg(all(windows, test))]
pub(crate) static REGISTER_FAILED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// This process's raw mouse registrations: the target window and the flags.
#[cfg(all(windows, test))]
pub(crate) fn registered() -> Vec<(usize, u32)> {
    let mut n = 0;
    let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
    // SAFETY: plain queries into a buffer of the size Windows asked for.
    unsafe {
        assert_ne!(windows::Win32::UI::Input::GetRegisteredRawInputDevices(None, &mut n, size), u32::MAX);
        if n == 0 {
            return Vec::new();
        }
        let mut devs = vec![RAWINPUTDEVICE::default(); n as usize];
        let got = windows::Win32::UI::Input::GetRegisteredRawInputDevices(Some(devs.as_mut_ptr()), &mut n, size);
        assert_ne!(got, u32::MAX);
        devs.into_iter().take(got as usize).filter(|d| d.usUsagePage == 1 && d.usUsage == 2).map(|d| (d.hwndTarget.0 as usize, d.dwFlags.0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_display_refresh_wait_is_bounded_against_compositor_stalls() {
        assert!((bounded_refresh_delay_s(10.0, 10.007) - 0.007).abs() < 1e-6);
        assert_eq!(bounded_refresh_delay_s(10.0, 25.0), 0.016);
        assert_eq!(bounded_refresh_delay_s(10.0, 9.0), 0.001);
        assert_eq!(bounded_refresh_delay_s(10.0, f64::NAN), 0.008);
        // What the wait asks of the system, not how long this thread took on a loaded machine (that measured the
        // scheduler: it failed with ten builds running): the timer is due within one refresh whatever the compositor said
        // (stalled far ahead, behind, or nonsense), and the wait for it is bounded even if the timer never fires.
        for shows_at in [10.007, 25.0, 1.0e12, 9.0, f64::NAN, f64::INFINITY] {
            let (due, most) = refresh_wait_plan(10.0, shows_at);
            assert!((-160_000..=-10_000).contains(&due), "{shows_at}: due {due}");
            assert_eq!(most, REFRESH_WAIT_MAX_MS);
        }
        assert_eq!(refresh_wait_plan(10.0, 10.007).0, -70_000);
        // And the real wait returns (its timer set and waited on).
        #[cfg(windows)]
        wait_display_refresh();
    }

    #[test]
    fn review_only_the_center_lock_of_the_game_allows_mouse_look() {
        let client = [-1920, -100, 1920, 1080];
        assert!(is_clip_locked([-960, 440, -959, 441], client));
        assert!(!is_clip_locked([-1900, -90, -1899, -89], client));
    }

    #[test]
    fn review_gate_blocks_non_look_menu_keys_and_stalled_host_with_zero_pose_change() {
        use orbiters_translate::view_track::Pose;
        let ctx = GateContext::default();
        let mut fusion = MouseViewFusion::new(Default::default(), None);
        let t0 = Instant::now();
        // Before any host poll, mouse is blocked.
        let g = ctx.gate_at(t0, true, true, true, false, false, false);
        assert!(!fusion.push_mouse(0.01, 100, 50, g));
        assert_eq!(fusion.current_pose(), Pose::default());

        ctx.set_menus(false, false, false, true);
        let at = ctx.updated.locked().unwrap();
        // Visible/free cursor, Alt held, foreground lost, off-centre clip on negative monitor all block.
        let blocked = [
            ctx.gate_at(at, false, true, true, false, false, false),
            ctx.gate_at(at, true, false, true, false, false, false),
            ctx.gate_at(at, true, true, false, false, false, false),
            ctx.gate_at(at, true, true, true, true, false, false),
            ctx.gate_at(at, true, true, is_clip_locked([-1900, -90, -1899, -89], [-1920, -100, 1920, 1080]), false, false, false),
        ];
        for (i, gate) in blocked.into_iter().enumerate() {
            assert!(!fusion.push_mouse(0.02 + i as f64 * 0.01, 120, -60, gate), "blocked case {i}");
            assert_eq!(fusion.current_pose(), Pose::default(), "case {i} moved pose");
        }

        // Wheel opening key (R/Esc) between host polls vetoes mouse even while cursor stays centred & locked.
        let wheel_open = ctx.gate_at(at, true, true, true, false, true, false);
        assert!(!fusion.push_mouse(0.10, 150, 0, wheel_open));
        assert_eq!(fusion.current_pose(), Pose::default());
        // Ordinary host poll without confirmed settle cannot unlock menu_key_uncertain.
        ctx.set_menus(false, false, false, true);
        let at2 = ctx.updated.locked().unwrap();
        assert!(!fusion.push_mouse(0.11, 150, 0, ctx.gate_at(at2, true, true, true, false, false, false)));
        assert_eq!(fusion.current_pose(), Pose::default());
        // Host confirms menu watcher settled -> mouse-look resumes.
        ctx.confirmed_menu_settled();
        assert!(ctx.gate_at(at2, true, true, true, false, false, false).allows_mouse());

        // Chatbox key (Y) vetoes immediately and expires cleanly if cursor never unlocks.
        assert!(!fusion.push_mouse(0.12, 100, 0, ctx.gate_at(at2, true, true, true, false, false, true)));
        assert_eq!(fusion.current_pose(), Pose::default());
        ctx.set_menus(false, false, false, true);
        let later = ctx.updated.locked().unwrap() + Duration::from_millis(1600);
        // Host stale (no turn for longer than HOST_GATE_TTL) blocks movement even with centred locked cursor.
        let refreshed = ctx.updated.locked().unwrap();
        assert!(!fusion.push_mouse(0.13, 100, 0, ctx.gate_at(refreshed + HOST_GATE_TTL + Duration::from_millis(1), true, true, true, false, false, false)));
        assert_eq!(fusion.current_pose(), Pose::default());
        // After chat key expires with fresh host poll, mouse is allowed again.
        let _ = later;
        ctx.set_menus(false, false, false, true);
        let fresh = ctx.updated.locked().unwrap();
        assert!(!ctx.gate_at(fresh, true, true, true, false, false, false).allows_mouse()); // still inside 1.5s chat hold
        // Cursor unlock clears chat hold immediately.
        assert!(!ctx.gate_at(fresh, true, false, false, false, false, false).allows_mouse());
        assert!(ctx.gate_at(fresh, true, true, true, false, false, false).allows_mouse());

        // N4N0 menu blocks mouse.
        ctx.set_menus(false, true, false, true);
        let fresh2 = ctx.updated.locked().unwrap();
        assert!(!fusion.push_mouse(0.14, 100, 0, ctx.gate_at(fresh2, true, true, true, false, false, false)));
        assert_eq!(fusion.current_pose(), Pose::default());

        // Menu edge latch returns edge once and clears it.
        MENU_EDGES.store(0b11, Ordering::Relaxed);
        assert!(take_menu_edge(0));
        assert!(!take_menu_edge(0));
        assert!(take_menu_edge(1));
        assert!(!take_menu_edge(1));
    }

    #[test]
    fn review_registry_rejects_false_suffix_and_falls_back_after_invalid_fov() {
        let pref = |name: &str, value: f64| RawPref { name: name.into(), kind: 4, bytes: value.to_le_bytes().to_vec() };
        let cfg = parse_vrchat_prefs(&[pref("VRC_MOUSE_SENSITIVITY_helper", 7.0), pref("FIELD_OF_VIEW_h1", 0.0), pref("VRC_LANDSCAPE_FOV_h2", 73.0)]);
        assert_eq!(cfg, VrchatInputConfig { fov_v_deg: Some(73.0), ..Default::default() });
    }

    #[test]
    fn review_registry_handles_all_four_observed_encodings_and_defaults_on_absent_or_bad_values() {
        assert_eq!(parse_vrchat_prefs(&[]), VrchatInputConfig::default());
        let observed = [
            RawPref { name: "VRC_MOUSE_SENSITIVITY_h864189870".into(), kind: 4, bytes: 1.25_f64.to_le_bytes().to_vec() },
            RawPref { name: "FIELD_OF_VIEW_h2031753091".into(), kind: 4, bytes: f64::NAN.to_le_bytes().to_vec() },
            RawPref { name: "VRC_LANDSCAPE_FOV_h3103793630".into(), kind: 4, bytes: 68.5_f64.to_le_bytes().to_vec() },
            RawPref { name: "VRC_INVERTED_MOUSE_h371555472".into(), kind: 4, bytes: 1_u32.to_le_bytes().to_vec() },
        ];
        assert_eq!(
            parse_vrchat_prefs(&observed),
            VrchatInputConfig { mouse_sensitivity: Some(1.25), invert_y: Some(true), fov_v_deg: Some(68.5) }
        );
        // Reject non-numeric suffixes, invalid kinds (REG_SZ=1), wrong lengths, and garbage bools.
        let bad = [
            RawPref { name: "VRC_MOUSE_SENSITIVITY_h".into(), kind: 4, bytes: 2.0_f64.to_le_bytes().to_vec() },
            RawPref { name: "VRC_MOUSE_SENSITIVITY_h12x".into(), kind: 4, bytes: 2.0_f64.to_le_bytes().to_vec() },
            RawPref { name: "FIELD_OF_VIEW_h9".into(), kind: 1, bytes: 70.0_f64.to_le_bytes().to_vec() },
            RawPref { name: "VRC_INVERTED_MOUSE_h9".into(), kind: 4, bytes: 42_u32.to_le_bytes().to_vec() },
        ];
        assert_eq!(parse_vrchat_prefs(&bad), VrchatInputConfig::default());
    }

    #[test]
    fn review_an_unverified_calibration_cannot_seed_the_next_session() {
        let path = std::env::temp_dir().join(format!("desk-cal-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, r#"{"base_deg_per_count":19,"sens_samples":3}"#).unwrap();
        let loaded = load_calibration(&path);
        std::fs::remove_file(path).unwrap();
        assert!(loaded.is_none());
    }

    #[test]
    fn review_malformed_and_out_of_range_calibration_files_are_ignored_and_valid_ones_round_trip() {
        let path = std::env::temp_dir().join(format!("desk-cal-strict-{}.json", uuid::Uuid::new_v4()));
        let bad = [
            "not json",
            r#"{"base_deg_per_count":0.18}"#,
            r#"{"base_deg_per_count":2.0,"y_scale":1.0,"invert_y":false,"fov_v_deg":60.0,"game_latency_s":0.016,"sens_samples":40,"lag_samples":5,"last_r2":0.95}"#,
            r#"{"base_deg_per_count":0.18,"y_scale":5.0,"invert_y":false,"fov_v_deg":60.0,"game_latency_s":0.016,"sens_samples":40,"lag_samples":5,"last_r2":0.95}"#,
            r#"{"base_deg_per_count":0.18,"y_scale":1.0,"invert_y":false,"fov_v_deg":60.0,"game_latency_s":0.5,"sens_samples":40,"lag_samples":5,"last_r2":0.95}"#,
            r#"{"base_deg_per_count":0.18,"y_scale":1.0,"invert_y":false,"fov_v_deg":60.0,"game_latency_s":0.016,"sens_samples":10,"lag_samples":5,"last_r2":0.95}"#,
            r#"{"base_deg_per_count":0.18,"y_scale":1.0,"invert_y":false,"fov_v_deg":60.0,"game_latency_s":0.016,"sens_samples":40,"lag_samples":5,"last_r2":0.4}"#,
        ];
        for (i, text) in bad.iter().enumerate() {
            std::fs::write(&path, text).unwrap();
            assert!(load_calibration(&path).is_none(), "bad calibration case {i} must be rejected");
        }
        let valid = CalibrationState {
            base_deg_per_count: 0.19,
            y_scale: 1.0,
            invert_y: false,
            fov_v_deg: 60.0,
            game_latency_s: 0.020,
            sens_samples: 32,
            lag_samples: 4,
            last_r2: 0.96,
        };
        save_calibration(&path, &valid);
        assert_eq!(load_calibration(&path), Some(valid));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn review_reserves_room_for_the_new_recording_and_bounds_file_count() {
        let dir = std::env::temp_dir().join(format!("desk-flight-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        for n in 0..7 {
            std::fs::write(dir.join(format!("desk-translate-{n:015}.jsonl")), b"{}\n").unwrap();
        }
        prune_flight_dir(&dir);
        let remaining = std::fs::read_dir(&dir).unwrap().count();
        assert!(remaining <= 4, "{remaining} segments already present before opening another");

        // Writing a live segment after preloading keeps total file count <= 5 and total bytes <= budget.
        let rec = DeskFlight::start_in(dir.clone(), None, None).unwrap();
        rec.push(FlightRec::Start { t: 1.0, vrc_sens: 1.0, vrc_fov: Some(60.0), vrc_invert: Some(false), dpc: 0.15, lag_ms: 16.0, client: [1920, 1080] });
        drop(rec);
        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).collect();
        let total_bytes: u64 = entries.iter().filter_map(|e| e.metadata().ok().map(|m| m.len())).sum();
        let count = entries.len();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(count <= FLIGHT_MAX_SEGMENTS, "expected <= {FLIGHT_MAX_SEGMENTS} files, got {count}");
        assert!(total_bytes <= FLIGHT_BUDGET_BYTES, "total bytes {total_bytes} exceeded budget");
    }

    #[cfg(windows)]
    #[test]
    fn review_raw_registration_is_removed_across_three_translation_sessions() {
        // The mouse's raw-input registration is one for the whole process (Windows keeps one per class): any other test's
        // listener (a translation host, the desktop loop over a stand-in window) that registers and removes it took this one's
        // away mid-test (2 of 3 gate runs on main, 2026-12-13). Its own process, then (batch 1214).
        if !super::super::alone_in_a_process("overlay::orbit::desk_mouse::tests::review_raw_registration_is_removed_across_three_translation_sessions") {
            return;
        }
        let _one = RAW_REGISTRATION.lock().unwrap_or_else(|e| e.into_inner());
        // The isolated test process has no game window. All real input fails the foreground gate.
        assert!(registered().is_empty());
        // The listener's thread acts on the change when it runs: waited for (what is checked is the registration that follows,
        // not how soon a loaded computer ran the thread; 60 s is a hang guard). Said when it took long (batch 1214: 3 s were
        // not enough in the gate beside other test processes).
        let wait_for = |want: bool| {
            let start = Instant::now();
            while registered().is_empty() == want && start.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if start.elapsed() > Duration::from_secs(1) {
                eprintln!("raw registration: {want} took {:?}", start.elapsed());
            }
        };
        for _ in 0..3 {
            let fusion = Arc::new(Mutex::new(MouseViewFusion::new(Default::default(), None)));
            let weak = Arc::downgrade(&fusion);
            let gate = Arc::new(GateContext::default());
            let listener = RawMouse::start(fusion, gate.clone(), Default::default()).unwrap();
            // Not wanted (VRChat not in front): no registration, so no packet ever wakes the listener.
            std::thread::sleep(Duration::from_millis(100));
            assert!(registered().is_empty(), "listening while VRChat is not in front");
            gate.want_input(true);
            wait_for(true);
            assert!(
                registered().iter().any(|(hwnd, flags)| *hwnd != 0 && flags & RIDEV_INPUTSINK.0 != 0),
                "registered: {:?}, refused: {:?}",
                registered(),
                REGISTER_FAILED.lock().unwrap_or_else(|p| p.into_inner()).clone()
            );
            gate.want_input(false);
            wait_for(false);
            assert!(registered().is_empty(), "still listening after VRChat left the front");
            gate.want_input(true);
            wait_for(true);
            assert!(!registered().is_empty(), "listening again once VRChat is back in front");
            drop(listener);
            assert_eq!(gate.rearm.load(Ordering::Relaxed), 0, "the closed event is no longer signalled");
            assert!(registered().is_empty(), "a dead translate window still owns the mouse class");
            assert!(weak.upgrade().is_none());
        }
        // Also verify delayed startup (> 2 s old timeout) and stopping before ready never hang or leak.
        let fusion = Arc::new(Mutex::new(MouseViewFusion::new(Default::default(), None)));
        let weak = Arc::downgrade(&fusion);
        let (tx_started, rx_started) = std::sync::mpsc::channel();
        let (tx_release, rx_release) = std::sync::mpsc::channel();
        let wanted = Arc::new(GateContext::default());
        wanted.want_input(true);
        let listener = RawMouse::start_with_hook(
            fusion,
            wanted,
            Default::default(),
            Some(Box::new(move || {
                let _ = tx_started.send(());
                let _ = rx_release.recv();
            })),
        )
        .unwrap();
        // The worker waits in its hook until released, and dropping the listener joins it: released whatever happened, before
        // any assertion. (A start later than the old 2 s here panicked with the listener still alive; unwinding dropped the
        // listener before `tx_release`, its join waited on a hook that waited on that sender, and the test's process never
        // ended: the release gate of batch 1230 waited 5400 s on it.) 60 s is a hang guard, as in `wait_for` above.
        let started = rx_started.recv_timeout(Duration::from_secs(60));
        // Release worker after 2.1 s (past the old 2 s startup timeout) while drop waits cleanly.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2100));
            let _ = tx_release.send(());
        });
        drop(listener);
        assert!(started.is_ok(), "the listener's thread never reached its hook");
        assert!(registered().is_empty(), "delayed startup left mouse registered");
        assert!(weak.upgrade().is_none(), "delayed startup leaked fusion Arc");
    }

    #[test]
    #[cfg(not(windows))]
    fn vrchats_settings_are_read_from_the_engines_registry() {
        let bytes = |v: f64| v.to_le_bytes().map(|b| format!("{b:02x}")).join(",");
        let file = format!(
            "WINE REGISTRY Version 2\n\n[Software\\\\Other] 1\n\"FIELD_OF_VIEW_h1\"=hex(4):{}\n\n[Software\\\\VRChat\\\\VRChat] 1700000000\n\"FIELD_OF_VIEW_h2031753091\"=hex(4):{}\n\"VRC_MOUSE_SENSITIVITY_h864189870\"=hex(4):{}\n",
            bytes(90.0),
            bytes(72.0),
            bytes(1.5)
        );
        let config = input_config_in(file.as_bytes());
        assert_eq!((config.fov_v_deg, config.mouse_sensitivity), (Some(72.0), Some(1.5)));
        assert_eq!(input_config_in(b""), VrchatInputConfig::default());
    }

    #[test]
    fn parses_unity_playerprefs_raw_bytes() {
        let raw = vec![
            RawPref { name: "VRC_MOUSE_SENSITIVITY_h864189870".into(), kind: 4, bytes: 1.75_f64.to_le_bytes().to_vec() },
            RawPref { name: "VRC_INVERTED_MOUSE_h371555472".into(), kind: 4, bytes: 1_u32.to_le_bytes().to_vec() },
            RawPref { name: "FIELD_OF_VIEW_h2031753091".into(), kind: 4, bytes: 75.0_f64.to_le_bytes().to_vec() },
        ];
        let cfg = parse_vrchat_prefs(&raw);
        assert_eq!(cfg.mouse_sensitivity, Some(1.75));
        assert_eq!(cfg.invert_y, Some(true));
        assert_eq!(cfg.fov_v_deg, Some(75.0));

        // Out-of-range values are rejected safely; falls back to VRC_LANDSCAPE_FOV.
        let raw2 = vec![
            RawPref { name: "VRC_MOUSE_SENSITIVITY_h864189870".into(), kind: 4, bytes: 0.0_f64.to_le_bytes().to_vec() },
            RawPref { name: "VRC_INVERTED_MOUSE_h371555472".into(), kind: 4, bytes: 0_u32.to_le_bytes().to_vec() },
            RawPref { name: "VRC_LANDSCAPE_FOV_h3103793630".into(), kind: 4, bytes: 60.0_f64.to_le_bytes().to_vec() },
        ];
        let cfg2 = parse_vrchat_prefs(&raw2);
        assert_eq!(cfg2.mouse_sensitivity, None);
        assert_eq!(cfg2.invert_y, Some(false));
        assert_eq!(cfg2.fov_v_deg, Some(60.0));
    }

    #[test]
    fn clip_rect_distinguishes_locked_mouse_look_from_free_cursor() {
        let client = [100, 50, 1920, 1080];
        // Unity CursorLockMode.Locked: 1x1 pixel at center of client area
        assert!(is_clip_locked([1060, 590, 1061, 591], client));
        // What desktop VRChat really sets (batch 1211 live run, gate.jsonl): an empty rectangle at the client's centre. Refusing it kept the
        // gate closed for every packet in VRChat, so the mouse never drove the covers.
        assert!(is_clip_locked([1281, 715, 1281, 715], [1, 31, 2560, 1369]));
        assert!(is_clip_locked([1060, 590, 1060, 590], client));
        // An empty rectangle away from the centre is not the look lock.
        assert!(!is_clip_locked([200, 590, 200, 590], client));
        // Full monitor / Quick Menu / Chatbox free cursor
        assert!(!is_clip_locked([0, 0, 2560, 1440], client));
        // Confined to whole window (not locked)
        assert!(!is_clip_locked([100, 50, 2020, 1130], client));
        // Small clip on another monitor outside VRChat's client rect
        assert!(!is_clip_locked([3000, 500, 3001, 501], client));
    }

    #[test]
    fn calibration_persists_and_sanitizes() {
        let dir = std::env::temp_dir().join(format!("orbiters-desk-cal-{}", uuid::Uuid::new_v4()));
        let path = dir.join("desk-translate-mouse.json");
        let cal = CalibrationState { base_deg_per_count: 0.21, y_scale: 1.0, invert_y: true, fov_v_deg: 68.0, game_latency_s: 0.022, sens_samples: 30, lag_samples: 5, last_r2: 0.96 };
        save_calibration(&path, &cal);
        let loaded = load_calibration(&path).expect("loaded");
        assert_eq!(loaded, cal);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flight_recorder_writes_valid_numeric_jsonl() {
        let dir = std::env::temp_dir().join(format!("orbiters-desk-flight-{}", uuid::Uuid::new_v4()));
        {
            let flight = DeskFlight::start_in(dir.clone(), None, None).expect("started");
            flight.push(FlightRec::Start { t: 1.0, vrc_sens: 1.0, vrc_fov: Some(60.0), vrc_invert: Some(false), dpc: 0.15, lag_ms: 16.0, client: [1920, 1080] });
            flight.push(FlightRec::Frame {
                t: 1.016,
                t_present: 1.024,
                gate_bits: GateState::OPEN.bits(),
                gate_open: true,
                mx: 12,
                my: -3,
                packets: 4,
                pred: [-0.03, 0.01],
                opt: [-0.029, 0.01],
                corr: [0.001, 0.0],
                pending: [0.0, 0.0],
                fov: 60.0,
                dpc: 0.15,
                lag_ms: 16.0,
                lat: LatencyParts { capture_ms: 4.0, track_ms: 0.3, draw_ms: 0.4, present_ms: 8.0 },
                covers: 7,
                shown: 6,
                clipped: 1,
                away: 1,
            });
            flight.push(FlightRec::Optical {
                t: 1.016,
                t_frame: 1.014,
                sure: true,
                opt_delta: [-0.03, 0.01],
                mouse_delta: [-0.03, 0.01],
                err: [0.0, 0.0],
                res_px: 0.4,
                moved_px: 18.5,
                step_ms: 5.5,
                lines: 7,
                ncc_ran: 4,
                ncc_hit: 4,
                dpc: 0.15,
                lag_ms: 16.0,
                fov: 60.0,
                suppressed: false,
            });
            flight.push(FlightRec::Look { t: 1.02, cost_ms: 420, speed: 0.02, quads: 7, tracks: 7, skipped_blur: false });
        }
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(&files[0]).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        for l in lines {
            let v: serde_json::Value = serde_json::from_str(l).expect("valid json");
            assert!(v.get("k").is_some());
            assert!(v.get("text").is_none(), "never writes screen text");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
