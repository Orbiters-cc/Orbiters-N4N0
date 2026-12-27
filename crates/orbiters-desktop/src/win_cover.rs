//! Whether the desktop window can be seen and whether incoming state updates or timers should wake,
//! render, or present it.
//!
//! On Windows, `winit` never emits `WindowEvent::Occluded`, so `eframe` treats a window completely
//! covered behind another program (e.g. a maximized browser or VRChat) as visible and renders and
//! calls `IDXGISwapChain::Present` whenever a snapshot update or timer fires. This module keeps
//! incoming snapshots fresh in memory while holding off repaints and presents whenever the window
//! is minimized, fully occluded, or unchanged in every field visible on its current page.

use crate::state::Snapshot;
use orbiters_core::locks::*;
use orbiters_core::slice::{Parts, Slice};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};

/// Pixel-space rectangle (`left..right`, `top..bottom`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    pub fn inset(self, px: i32) -> Self {
        Self {
            left: self.left.saturating_add(px),
            top: self.top.saturating_add(px),
            right: self.right.saturating_sub(px),
            bottom: self.bottom.saturating_sub(px),
        }
    }

    /// Appends the portion of `self` not covered by `cover` (at most 4 strips) to `out`.
    fn subtract(self, cover: Self, out: &mut Vec<Self>) {
        let hit = self.intersect(cover);
        if hit.is_empty() {
            out.push(self);
            return;
        }
        // Top strip above `hit`.
        if hit.top > self.top {
            out.push(Self::new(self.left, self.top, self.right, hit.top));
        }
        // Bottom strip below `hit`.
        if hit.bottom < self.bottom {
            out.push(Self::new(self.left, hit.bottom, self.right, self.bottom));
        }
        // Left strip beside `hit`.
        if hit.left > self.left {
            out.push(Self::new(self.left, hit.top, hit.left, hit.bottom));
        }
        // Right strip beside `hit`.
        if hit.right < self.right {
            out.push(Self::new(hit.right, hit.top, self.right, hit.bottom));
        }
    }
}

/// Cap on split rectangles while subtracting covers: if a pathological layout fragments beyond
/// this, we conservatively treat the window as visible rather than risking a false occlusion.
const MAX_STRIPS: usize = 64;

/// Whether every on-screen pixel of `target` (clipped to `monitors` when non-empty) is covered by
/// the opaque `covers` lying above it in z-order.
pub fn covered_by(target: Rect, monitors: &[Rect], covers: &[Rect]) -> bool {
    if target.is_empty() {
        return true;
    }
    let mut remaining: Vec<Rect> = if monitors.is_empty() {
        vec![target]
    } else {
        monitors.iter().copied().map(|m| target.intersect(m)).filter(|r| !r.is_empty()).collect()
    };
    if remaining.is_empty() {
        return true;
    }
    let mut next = Vec::new();
    for &cover in covers {
        if cover.is_empty() {
            continue;
        }
        next.clear();
        for piece in remaining.drain(..) {
            piece.subtract(cover, &mut next);
            if next.len() > MAX_STRIPS {
                return false;
            }
        }
        std::mem::swap(&mut remaining, &mut next);
        if remaining.is_empty() {
            return true;
        }
    }
    remaining.is_empty()
}

/// Whether the window can currently be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// At least one on-screen pixel is uncovered and the window is not minimized.
    Visible,
    /// Minimized (`IsIconic`), invisible, or cloaked by DWM.
    Minimized,
    /// Non-minimized, but every on-screen pixel is covered by opaque windows above it.
    Occluded,
}

/// Why the IPC client is considering waking the window for a repaint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeReason {
    /// Service state snapshot or delta arrived (`visible_change`: whether anything visible on the
    /// window's current page changed; `background`: window is behind a running VRChat).
    State { visible_change: bool, background: bool },
    /// Urgent command or lifecycle message (`Show`, `ShowPage`, `Close`, notice, disconnect).
    Urgent,
}

/// What the IPC client should do with `egui::Context` when a message arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeAction {
    /// Do not wake or schedule a repaint (the new state is kept in memory).
    Skip,
    /// Wake on the background pace (`BACKGROUND_PACE`).
    Pace,
    /// Wake immediately.
    Now,
}

/// Decides whether an incoming IPC message should wake the desktop window and whether a pending
/// visible update must wait until the window becomes visible again.
/// Returns `(action, mark_pending)`.
pub fn decide_wake(visibility: Visibility, reason: WakeReason) -> (WakeAction, bool) {
    match (visibility, reason) {
        (_, WakeReason::Urgent) => (WakeAction::Now, false),
        (Visibility::Minimized | Visibility::Occluded, WakeReason::State { visible_change, .. }) => {
            (WakeAction::Skip, visible_change)
        }
        (Visibility::Visible, WakeReason::State { visible_change: false, .. }) => (WakeAction::Skip, false),
        (Visibility::Visible, WakeReason::State { visible_change: true, background: true }) => (WakeAction::Pace, false),
        (Visibility::Visible, WakeReason::State { visible_change: true, background: false }) => (WakeAction::Now, false),
    }
}

/// Whether the wgpu painter should render and call `Present` for this frame.
/// Screenshot captures (`capture == true`) always render; otherwise only visible windows present.
pub fn should_present_frame(visibility: Visibility, capture: bool) -> bool {
    capture || visibility == Visibility::Visible
}

/// Whether anything visible to the desktop window changed between `before` and `after`.
///
/// Uses a conservative deny-list of fields proven never to be drawn by the desktop window (or only
/// drawn on Settings' N4N0 / Translation cards when `shows_resources` is true), so any new field
/// added to [`Snapshot`] defaults to visible.
pub fn visible_state_changed(before: &Snapshot, after: &Snapshot, shows_resources: bool) -> bool {
    if before.same(after) {
        return false;
    }
    let mut a = before.clone();
    let mut b = after.clone();

    // Overlay / VR-only tracking & camera fields never rendered by the desktop window.
    let strip_non_window = |s: &mut Snapshot| {
        s.vrchat.motion = None;
        s.vrchat_wrists = [None; 2];
        s.vrchat_wrists_ns = [0; 2];
        s.vrchat_camera_pose = None;
        s.vrchat_camera_pose_ns = 0;
        s.vrchat_camera_flying = false;
        s.vrchat_camera_smooth = None;
        s.vrchat_camera_level = None;
        s.vrchat_world_moved_ns = 0;
        s.vrchat_eye_height = None;
    };
    strip_non_window(&mut a);
    strip_non_window(&mut b);

    // `orbit.camera_panel_seen_ns` (updated every 500 ms while VRChat's camera is open) and
    // camera-tracking flags are internal/overlay-only; Settings reads `note`, `needs`, `pointing`,
    // `steamvr_overrides`, and `camera_note`.
    if !Slice::same(&a.orbit, &b.orbit) {
        for s in [&mut a, &mut b] {
            s.orbit.camera_panel_seen_ns = None;
            s.orbit.camera_marks = false;
            s.orbit.camera_provisional = false;
            s.orbit.camera_scale_measured = false;
        }
    }

    // `n4n0.resources` (every 2–3 s) and `footprint` (every 1–2 s while watched) are only shown on
    // Settings' N4N0 and Translation cards.
    if !shows_resources {
        a.footprint = Default::default();
        b.footprint = Default::default();
        a.n4n0.resources = b.n4n0.resources.clone();
    }

    b.settle(&a);
    !b.same(&a)
}

/// Records whether the desktop window is currently shown (neither minimized nor occluded) in `ctx`,
/// so cards with periodic watchers (`footprint_view`, `pages::n4n0`, `pages::translate_card`) stop
/// scheduling repaints and service polls while the window is hidden.
pub fn set_shown(ctx: &egui::Context, shown: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("orbiters-window-shown"), shown));
}

/// Whether the desktop window is currently shown (`true` by default for offscreen/tests).
pub fn is_shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("orbiters-window-shown"))).unwrap_or(true)
}

/// Shared visibility & repaint gate connecting the IPC client, `App`, and `egui-wgpu` presenter.
#[derive(Default)]
pub struct Gate {
    hwnd: AtomicIsize,
    /// True once the window has presented at least one initial frame (so DWM always has a valid
    /// backbuffer even if the window starts behind another program).
    painted_once: AtomicBool,
    /// Whether the window's active page displays `n4n0.resources` or `footprint`.
    shows_resources: AtomicBool,
    /// A visible state update or skipped paint is waiting for the window to become visible again.
    pending: AtomicBool,
    /// Whether the background uncover-watcher thread is currently running.
    watching: AtomicBool,
    /// Whether the thread that looks for the window being covered or minimized is running.
    cover_watching: AtomicBool,
    ctx: Mutex<Option<egui::Context>>,
    #[cfg(test)]
    test_visibility: Mutex<Option<Visibility>>,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            shows_resources: AtomicBool::new(true),
            ..Default::default()
        })
    }

    /// Binds this gate to the native window handle (`0` on non-Windows) and egui context.
    pub fn attach(&self, hwnd: isize, ctx: &egui::Context) {
        self.hwnd.store(hwnd, Ordering::Release);
        *self.ctx.locked() = Some(ctx.clone());
    }

    pub fn set_shows_resources(&self, shows: bool) {
        self.shows_resources.store(shows, Ordering::Relaxed);
    }

    pub fn shows_resources(&self) -> bool {
        self.shows_resources.load(Ordering::Relaxed)
    }

    /// Current live visibility of the attached desktop window (`Visible` on non-Windows or headless).
    pub fn visibility(&self) -> Visibility {
        #[cfg(test)]
        if let Some(vis) = *self.test_visibility.locked() {
            return vis;
        }
        // A developer's timing of the thumbnail studio (pages/projects/photoshoot/dev_click.rs) runs in a window under
        // other programs: drawn as a window in view is, or the studio's pictures would wait for it to uncover.
        if std::env::var_os("ORBITERS_STUDIO_CLICK").is_some() { // i18n: not shown (a developer's variable)
            return Visibility::Visible;
        }
        #[cfg(windows)]
        {
            let raw = self.hwnd.load(Ordering::Acquire);
            if raw != 0 {
                return query_visibility(raw, self.painted_once.load(Ordering::Acquire));
            }
        }
        Visibility::Visible
    }

    #[cfg(test)]
    pub fn set_test_visibility(&self, vis: Option<Visibility>) {
        *self.test_visibility.locked() = vis;
    }

    #[cfg(test)]
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Called by `egui-wgpu` immediately before GPU upload / swap chain acquire / `Present`.
    pub fn should_present(self: &Arc<Self>) -> bool {
        if !self.painted_once.load(Ordering::Acquire) {
            self.painted_once.store(true, Ordering::Release);
            self.pending.store(false, Ordering::Release);
            return true;
        }
        if should_present_frame(self.visibility(), false) {
            self.pending.store(false, Ordering::Release);
            true
        } else {
            self.note_pending();
            false
        }
    }

    /// Notes that a visible update or skipped paint is waiting for the window to uncover, and
    /// ensures the lightweight read-only uncover watcher is running on Windows.
    pub fn note_pending(self: &Arc<Self>) {
        self.pending.store(true, Ordering::Release);
        #[cfg(windows)]
        self.ensure_uncover_watch();
    }

    /// A window that shows without being the one in use is told nothing when it is minimized or another window comes to lie over
    /// it, and at rest it draws no frame that would find out: it kept its pictures and previews for hours. Looked at now and
    /// then until it is hidden, which brings one pass, or in use again (losing that brings a pass of its own).
    #[cfg(windows)]
    pub fn watch_for_cover(self: &Arc<Self>) {
        if !self.in_use() {
            self.watch_for_cover_every(COVER_LOOK);
        }
    }

    #[cfg(windows)]
    fn watch_for_cover_every(self: &Arc<Self>, every: std::time::Duration) {
        if self.cover_watching.swap(true, Ordering::AcqRel) {
            return;
        }
        let gate = Arc::clone(self);
        let watch = move || {
            loop {
                std::thread::sleep(every);
                let hidden = gate.visibility() != Visibility::Visible;
                if hidden || gate.in_use() {
                    gate.cover_watching.store(false, Ordering::Release);
                    let ctx = gate.ctx.locked().clone().filter(|_| hidden);
                    if let Some(ctx) = ctx {
                        orbiters_ui::anim::wake(&ctx);
                    }
                    return;
                }
            }
        };
        if std::thread::Builder::new().name("win-cover".into()).spawn(watch).is_err() {
            self.cover_watching.store(false, Ordering::Release);
        }
    }

    /// The window is the one in use, or there is none (any more) to look at.
    #[cfg(windows)]
    fn in_use(&self) -> bool {
        #[cfg(test)]
        if self.test_visibility.locked().is_some() {
            return false;
        }
        let raw = self.hwnd.load(Ordering::Acquire);
        // SAFETY: plain read-only query.
        raw == 0 || !hwnd_alive(raw) || unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize == raw
    }

    #[cfg(windows)]
    fn ensure_uncover_watch(self: &Arc<Self>) {
        if self.hwnd.load(Ordering::Acquire) == 0 {
            return;
        }
        if self.watching.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
        let gate = Arc::clone(self);
        if std::thread::Builder::new()
            .name("win-uncover".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let raw = gate.hwnd.load(Ordering::Acquire);
                    if raw == 0 || !gate.pending.load(Ordering::Acquire) || !hwnd_alive(raw) {
                        gate.watching.store(false, Ordering::Release);
                        return;
                    }
                    if query_visibility(raw, true) == Visibility::Visible {
                        gate.watching.store(false, Ordering::Release);
                        if let Some(ctx) = gate.ctx.locked().clone() {
                            orbiters_ui::anim::wake(&ctx);
                        }
                        return;
                    }
                }
            })
            .is_err()
        {
            self.watching.store(false, Ordering::Release);
        }
    }
}

/// How often a window that shows without being in use is looked at for being covered or minimized.
#[cfg(windows)]
const COVER_LOOK: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(windows)]
fn hwnd_alive(raw: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    // SAFETY: plain read-only window validity check.
    unsafe { IsWindow(Some(HWND(raw as *mut _))).as_bool() }
}

/// Non-maximized covering windows on Windows 11 have ~8 px rounded corners and shadow margins;
/// inset them conservatively so a rounded corner never causes a false occlusion.
#[cfg(windows)]
const ROUNDED_CORNER_INSET: i32 = 10;

/// Read-only Win32 visibility check for `raw` (`HWND`).
#[cfg(windows)]
fn query_visibility(raw: isize, painted_once: bool) -> Visibility {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetWindowRgnBox, HDC, HMONITOR, RGN_ERROR};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindow, GetWindowLongPtrW, IsIconic, IsWindow, IsWindowVisible,
        IsZoomed, GWL_EXSTYLE, GW_HWNDPREV, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    let hwnd = HWND(raw as *mut _);
    // SAFETY: read-only Win32 queries on top-level window handles; invalid handles simply fail.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Visibility::Visible;
        }
        if IsIconic(hwnd).as_bool() {
            return Visibility::Minimized;
        }
        if painted_once && !IsWindowVisible(hwnd).as_bool() {
            return Visibility::Minimized;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), std::mem::size_of::<u32>() as u32).is_ok()
            && cloaked != 0
        {
            return Visibility::Minimized;
        }
        if GetForegroundWindow() == hwnd {
            return Visibility::Visible;
        }

        let target = window_bounds(hwnd);
        if target.is_empty() {
            return Visibility::Minimized;
        }

        // Collect all monitor rects so off-screen portions of the window do not keep it "uncovered".
        unsafe extern "system" fn collect_monitor(_: HMONITOR, _: HDC, rect: *mut RECT, data: LPARAM) -> BOOL {
            if !rect.is_null() && data.0 != 0 {
                // SAFETY: `data` points to `monitors` on our stack for the duration of `EnumDisplayMonitors`.
                let r = unsafe { *rect };
                let list = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
                list.push(Rect::new(r.left, r.top, r.right, r.bottom));
            }
            BOOL(1)
        }
        let mut monitors: Vec<Rect> = Vec::with_capacity(4);
        let _ = EnumDisplayMonitors(None, None, Some(collect_monitor), LPARAM((&mut monitors as *mut Vec<Rect>) as isize));

        let mut covers: Vec<Rect> = Vec::new();
        let mut at = GetWindow(hwnd, GW_HWNDPREV).ok();
        for _ in 0..4096 {
            let Some(other) = at.filter(|h| !h.is_invalid()) else { break };
            if IsWindowVisible(other).as_bool() && !IsIconic(other).as_bool() {
                let ex = GetWindowLongPtrW(other, GWL_EXSTYLE) as u32;
                // Skip layered or transparent windows conservatively (they may have per-pixel alpha).
                if ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) == 0 {
                    let mut other_cloaked = 0u32;
                    let uncloaked = DwmGetWindowAttribute(
                        other,
                        DWMWA_CLOAKED,
                        (&mut other_cloaked as *mut u32).cast(),
                        std::mem::size_of::<u32>() as u32,
                    )
                    .is_err()
                        || other_cloaked == 0;
                    // Skip windows with custom non-rectangular regions.
                    let mut rgn = RECT::default();
                    let rectangular = GetWindowRgnBox(other, &mut rgn) == RGN_ERROR;
                    if uncloaked && rectangular {
                        let mut bounds = window_bounds(other);
                        if !IsZoomed(other).as_bool() {
                            bounds = bounds.inset(ROUNDED_CORNER_INSET);
                        }
                        if !bounds.is_empty() && !bounds.intersect(target).is_empty() {
                            covers.push(bounds);
                        }
                    }
                }
            }
            at = GetWindow(other, GW_HWNDPREV).ok();
        }

        if covered_by(target, &monitors, &covers) {
            Visibility::Occluded
        } else {
            Visibility::Visible
        }
    }
}

#[cfg(windows)]
unsafe fn window_bounds(hwnd: windows::Win32::Foundation::HWND) -> Rect {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT::default();
    if unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut RECT).cast(), std::mem::size_of::<RECT>() as u32) }.is_ok() {
        let rect = Rect::new(r.left, r.top, r.right, r.bottom);
        if !rect.is_empty() {
            return rect;
        }
    }
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
        Rect::new(r.left, r.top, r.right, r.bottom)
    } else {
        Rect::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ProcessUsage;
    use orbiters_core::settings::Settings;

    #[test]
    fn covered_by_handles_single_split_partial_and_offscreen_windows() {
        let screen = [Rect::new(0, 0, 2560, 1440)];
        let target = Rect::new(640, 310, 1920, 1130);

        assert!(!covered_by(target, &screen, &[]), "nothing above");
        assert!(covered_by(target, &screen, &[Rect::new(0, 0, 2560, 1440)]), "maximized window covers all");
        assert!(!covered_by(target, &screen, &[Rect::new(640, 310, 1280, 1130)]), "half exposed");
        // Two windows side by side together cover all of target.
        assert!(
            covered_by(target, &screen, &[Rect::new(640, 310, 1280, 1130), Rect::new(1280, 310, 1920, 1130)]),
            "two covers tile the whole target"
        );
        // Window pushed partially off the left edge of the monitor (like -468..812 on 0..2560):
        // covering the on-screen portion (0..812) fully occludes it.
        let half_off = Rect::new(-468, 575, 812, 1395);
        assert!(covered_by(half_off, &screen, &[Rect::new(0, 0, 2560, 1440)]), "off-screen part does not keep it visible");
        assert!(!covered_by(half_off, &screen, &[Rect::new(0, 0, 500, 1440)]), "right edge still exposed");
        // Entirely off-screen window is occluded.
        assert!(covered_by(Rect::new(-2000, 0, -100, 800), &screen, &[]));
    }

    /// A window at rest behind the one in use got no pass when it was minimized or covered, so nothing it held was let go of.
    #[cfg(windows)]
    #[test]
    fn a_window_at_rest_is_told_that_it_is_hidden() {
        use std::time::Duration;
        for hidden in [Visibility::Minimized, Visibility::Occluded] {
            let (told, asked) = std::sync::mpsc::channel();
            let ctx = egui::Context::default();
            ctx.set_request_repaint_callback(move |_| drop(told.send(())));
            let gate = Gate::new();
            gate.attach(0, &ctx);
            gate.set_test_visibility(Some(Visibility::Visible));
            gate.watch_for_cover_every(Duration::from_millis(5));
            gate.watch_for_cover_every(Duration::from_millis(5));
            assert!(asked.recv_timeout(Duration::from_millis(100)).is_err(), "in view: no pass is asked for");
            gate.set_test_visibility(Some(hidden));
            asked.recv_timeout(Duration::from_secs(60)).expect("hidden: one pass");
            assert!(asked.recv_timeout(Duration::from_millis(50)).is_err(), "and one alone: a single look ran");
            assert!(!gate.cover_watching.load(Ordering::Acquire), "nothing is looked at while it is hidden");
        }
    }

    #[test]
    fn decide_wake_skips_occluded_minimized_and_unchanged_but_always_handles_urgent() {
        // Occluded or minimized: never wakes on state updates, marks pending only on visible change.
        for vis in [Visibility::Minimized, Visibility::Occluded] {
            for bg in [false, true] {
                assert_eq!(decide_wake(vis, WakeReason::State { visible_change: true, background: bg }), (WakeAction::Skip, true));
                assert_eq!(decide_wake(vis, WakeReason::State { visible_change: false, background: bg }), (WakeAction::Skip, false));
            }
            assert_eq!(decide_wake(vis, WakeReason::Urgent), (WakeAction::Now, false));
        }

        // Visible: unchanged skips; changed wakes immediately or paced in background.
        assert_eq!(decide_wake(Visibility::Visible, WakeReason::State { visible_change: false, background: false }), (WakeAction::Skip, false));
        assert_eq!(decide_wake(Visibility::Visible, WakeReason::State { visible_change: false, background: true }), (WakeAction::Skip, false));
        assert_eq!(decide_wake(Visibility::Visible, WakeReason::State { visible_change: true, background: false }), (WakeAction::Now, false));
        assert_eq!(decide_wake(Visibility::Visible, WakeReason::State { visible_change: true, background: true }), (WakeAction::Pace, false));
        assert_eq!(decide_wake(Visibility::Visible, WakeReason::Urgent), (WakeAction::Now, false));
    }

    #[test]
    fn visible_state_changed_filters_non_visible_periodic_churn_and_keeps_visible_changes() {
        let base = Snapshot::new(Settings::default());
        assert!(!visible_state_changed(&base, &base.clone(), true), "identical snapshot is unchanged");

        // Periodic 2-3 s resource / footprint updates: ignored off N4N0/Translation pages, visible on them.
        let mut res_only = base.clone();
        *res_only.n4n0.resources = vec![ProcessUsage { name: "VRChat".into(), role: "vrchat".into(), cpu_percent: 42.0, memory_mb: 2048.0, ..Default::default() }];
        res_only.footprint.cpu_percent = Some(19.5);
        assert!(!visible_state_changed(&base, &res_only, false), "resources/footprint hidden on Home");
        assert!(visible_state_changed(&base, &res_only, true), "resources/footprint visible on N4N0/Translation");

        // Overlay-only 500 ms camera_panel_seen_ns and VR wrist/motion updates never wake the desktop window.
        let mut overlay_only = base.clone();
        overlay_only.orbit.camera_panel_seen_ns = Some(123_456_789);
        overlay_only.vrchat_wrists_ns = [999, 1000];
        overlay_only.vrchat_world_moved_ns = 555;
        overlay_only.vrchat.motion = Some(crate::state::AvatarMotion { speed: 1.5, ..Default::default() });
        assert!(!visible_state_changed(&base, &overlay_only, true), "overlay-only churn ignored");

        // Real desktop-visible changes always wake, on any page.
        let mut world_change = base.clone();
        world_change.vrchat.running = true;
        assert!(visible_state_changed(&base, &world_change, false));

        let mut orbit_note = base.clone();
        orbit_note.orbit.note = Some("exclusive full screen".into());
        assert!(visible_state_changed(&base, &orbit_note, false));
    }

    #[cfg(windows)]
    #[test]
    fn query_visibility_detects_real_cover_layered_cover_and_minimize() {
        use windows::core::{w, HSTRING, Owned};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::System::StationsAndDesktops::{
            CreateDesktopW, SetThreadDesktop, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE,
            DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, HDESK,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetForegroundWindow, SetWindowPos, ShowWindow,
            HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_MINIMIZE, SW_RESTORE,
            SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_POPUP,
        };

        let name = HSTRING::from(format!("OrbitersWinCover-{}", uuid::Uuid::new_v4()));
        let access = DESKTOP_CREATEWINDOW.0 | DESKTOP_ENUMERATE.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0;
        // SAFETY: isolated test desktop owned by this test until the worker thread exits.
        let desktop = unsafe { Owned::new(CreateDesktopW(&name, None, None, Default::default(), access, None).expect("create test desktop")) };
        let handle = (*desktop).0 as usize;
        let input_front = unsafe { GetForegroundWindow() };

        let result = std::thread::spawn(move || {
            // SAFETY: attach fresh thread to our private desktop before creating any windows.
            unsafe { SetThreadDesktop(HDESK(handle as *mut _)) }.expect("attach test desktop");
            let module = unsafe { GetModuleHandleW(None) }.expect("module");
            let make = |ex: WINDOW_EX_STYLE, x: i32, y: i32, w_px: i32, h_px: i32| unsafe {
                let hwnd = CreateWindowExW(ex | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, x, y, w_px, h_px, None, None, Some(module.into()), None)
                    .expect("create window");
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                hwnd
            };
            let target = make(WINDOW_EX_STYLE(0), 200, 200, 120, 80);
            assert_eq!(query_visibility(target.0 as isize, true), Visibility::Visible, "uncovered window is visible");

            // A layered window covering target is conservatively treated as visible (may have alpha).
            let layered = make(WS_EX_LAYERED, 150, 150, 240, 200);
            unsafe { let _ = SetWindowPos(layered, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
            assert_eq!(query_visibility(target.0 as isize, true), Visibility::Visible, "layered cover does not occlude");

            // An opaque window wider than target + 2 * ROUNDED_CORNER_INSET covers it completely.
            let cover = make(WINDOW_EX_STYLE(0), 150, 150, 240, 200);
            unsafe { let _ = SetWindowPos(cover, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
            assert_eq!(query_visibility(target.0 as isize, true), Visibility::Occluded, "opaque window above occludes target");

            // Minimizing target marks it Minimized regardless of covers.
            unsafe { let _ = ShowWindow(target, SW_MINIMIZE); }
            assert_eq!(query_visibility(target.0 as isize, true), Visibility::Minimized, "minimized target");

            // Restoring target without covering it returns Visible once cover is destroyed.
            unsafe {
                let _ = DestroyWindow(cover);
                let _ = DestroyWindow(layered);
                let _ = ShowWindow(target, SW_RESTORE);
            }
            assert_eq!(query_visibility(target.0 as isize, true), Visibility::Visible, "restored & uncovered");
            unsafe { let _ = DestroyWindow(target); }
        })
        .join();
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        assert_eq!(unsafe { GetForegroundWindow() }, input_front, "nothing touched input desktop focus");
    }
}
