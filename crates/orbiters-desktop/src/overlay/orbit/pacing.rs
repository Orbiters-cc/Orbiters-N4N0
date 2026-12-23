//! Adaptive scroll & animation pacing for the overlay loops (desktop and VR).
//!
//! While a sheet scrolls, flings, bounces, slides tabs, or fades in, the loop runs at the display's
//! (or headset's) refresh cadence using a per-wait high-resolution timer on Windows (no global
//! `timeBeginPeriod(1)`). Once motion settles, the loop immediately drops back to an idle cadence
//! and paints nothing.

use std::time::{Duration, Instant};

use egui::epaint::{ClippedPrimitive, Primitive, TextureId};
use egui::{Color32, Rect};

/// Hash of everything that determines an overlay sheet's rendered GPU pixels:
/// content primitives, texture versions, size, look/accent/retro settings, preserved rects, and alpha.
/// Identical hashes allow skipping GPU rasterization and presentation completely.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameSignature {
    pub hash: u64,
    pub px: [u32; 2],
    pub post_hash: u64,
}

#[inline]
fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95)
}

/// Computes a fast deterministic hash over the post-pass configuration (look, retro ramp, corner mode,
/// preserved-colour rects, and window alpha). Any change invalidates the cached GPU frame.
pub fn hash_post(cut_corners: bool, retro: bool, retro_color: Option<[u8; 3]>, keep_rects: &[Rect], alpha: u8) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = mix(h, u64::from(cut_corners) | (u64::from(retro) << 1) | (u64::from(alpha) << 8));
    if let Some([r, g, b]) = retro_color {
        h = mix(h, 1 | (u64::from(r) << 8) | (u64::from(g) << 16) | (u64::from(b) << 24));
    }
    h = mix(h, keep_rects.len() as u64);
    for r in keep_rects {
        h = mix(h, u64::from(r.min.x.to_bits()) | (u64::from(r.min.y.to_bits()) << 32));
        h = mix(h, u64::from(r.max.x.to_bits()) | (u64::from(r.max.y.to_bits()) << 32));
    }
    h
}

/// Computes a fast deterministic signature for an egui primitive list + texture versions + size + post-pass.
pub fn frame_signature(
    px: [u32; 2],
    ppp: f32,
    clear: Color32,
    primitives: &[ClippedPrimitive],
    tex_version: impl Fn(TextureId) -> u64,
    post_hash: u64,
) -> FrameSignature {
    let mut h0 = 0xcbf2_9ce4_8422_2325u64;
    let mut h1 = 0x9e37_79b9_7f4a_7c15u64;
    let mut h2 = 0xbf58_476d_1ce4_e5b9u64;
    let mut h3 = 0x94d0_49bb_1331_11ebu64;
    h0 = mix(h0, u64::from(px[0]) | (u64::from(px[1]) << 32));
    h1 = mix(h1, u64::from(ppp.to_bits()) | (u64::from(u32::from_le_bytes(clear.to_array())) << 32));
    h2 = mix(h2, post_hash);
    h3 = mix(h3, primitives.len() as u64);
    for p in primitives {
        let Primitive::Mesh(mesh) = &p.primitive else { continue };
        let c = p.clip_rect;
        h0 = mix(h0, u64::from(c.min.x.to_bits()) | (u64::from(c.min.y.to_bits()) << 32));
        h1 = mix(h1, u64::from(c.max.x.to_bits()) | (u64::from(c.max.y.to_bits()) << 32));
        let tex_id = match mesh.texture_id {
            TextureId::Managed(id) => id << 1,
            TextureId::User(id) => (id << 1) | 1,
        };
        h2 = mix(h2, tex_id ^ tex_version(mesh.texture_id).rotate_left(17));
        h3 = mix(h3, (mesh.vertices.len() as u64) | ((mesh.indices.len() as u64) << 32));
        // Fast 64-bit word hashing over `#[repr(C)]` Vertex (20 bytes, align 4) and u32 index slices.
        // SAFETY: `Vertex` is plain 20-byte POD (`[f32; 4]` + `[u8; 4]`, no padding) and `read_unaligned` handles 4-byte alignment.
        const _: () = assert!(std::mem::size_of::<egui::epaint::Vertex>() == 20);
        let v_bytes = std::mem::size_of_val(mesh.vertices.as_slice());
        let v_ptr = mesh.vertices.as_ptr().cast::<u8>();
        let mut off = 0usize;
        while off + 32 <= v_bytes {
            // SAFETY: `off + 32 <= v_bytes`, unaligned 64-bit reads are sound for any byte pointer.
            unsafe {
                h0 = mix(h0, v_ptr.add(off).cast::<u64>().read_unaligned());
                h1 = mix(h1, v_ptr.add(off + 8).cast::<u64>().read_unaligned());
                h2 = mix(h2, v_ptr.add(off + 16).cast::<u64>().read_unaligned());
                h3 = mix(h3, v_ptr.add(off + 24).cast::<u64>().read_unaligned());
            }
            off += 32;
        }
        while off + 8 <= v_bytes {
            // SAFETY: `off + 8 <= v_bytes`.
            unsafe {
                h0 = mix(h0, v_ptr.add(off).cast::<u64>().read_unaligned());
            }
            off += 8;
        }
        if off + 4 <= v_bytes {
            // SAFETY: `off + 4 <= v_bytes`.
            unsafe {
                h1 = mix(h1, u64::from(v_ptr.add(off).cast::<u32>().read_unaligned()));
            }
        }
        let (i_chunks, i_rem) = mesh.indices.as_chunks::<8>();
        for c in i_chunks {
            h0 = mix(h0, u64::from(c[0]) | (u64::from(c[1]) << 32));
            h1 = mix(h1, u64::from(c[2]) | (u64::from(c[3]) << 32));
            h2 = mix(h2, u64::from(c[4]) | (u64::from(c[5]) << 32));
            h3 = mix(h3, u64::from(c[6]) | (u64::from(c[7]) << 32));
        }
        for &idx in i_rem {
            h3 = mix(h3, u64::from(idx));
        }
    }
    let h = mix(mix(h0, h1), mix(h2, h3));
    FrameSignature { hash: h, px, post_hash }
}

/// How long the loop stays at display rate after the last active animation/scroll tick so consecutive
/// wheel steps or final settle frames do not dip to the idle cadence mid-gesture.
pub const SETTLE_GRACE: Duration = Duration::from_millis(120);

/// Loop cadence when panels are visible and the pointer just moved (responsive hover).
pub const HOVER_TURN: Duration = Duration::from_millis(16);

/// Loop cadence when panels are visible, stationary, and idle (low CPU cost at rest).
pub const IDLE_TURN: Duration = Duration::from_millis(33);

/// Lower/upper bounds for an active display-rate turn interval.
const MIN_ACTIVE_TURN: Duration = Duration::from_micros(4_000);
const MAX_ACTIVE_TURN: Duration = Duration::from_millis(16);

/// Small lead subtracted from `1 / refresh_hz` so a fast ~1 ms frame lands cleanly inside each vsync
/// interval without drifting above `1 / refresh_hz` due to scheduler wake jitter.
const VSYNC_LEAD: Duration = Duration::from_micros(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaceState {
    Idle,
    Animating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaceDecision {
    pub state: PaceState,
    pub interval: Duration,
    /// Use the high-resolution waitable timer for this sleep (only while animating).
    pub high_res: bool,
}

/// Adaptive frame-pacing state machine (`Idle -> Animating -> Idle`).
#[derive(Clone, Debug)]
pub struct ScrollPacer {
    state: PaceState,
    refresh_hz: f32,
    last_active: Option<Instant>,
    settle: Duration,
    hover_turn: Duration,
    idle_turn: Duration,
}

impl ScrollPacer {
    pub fn new(refresh_hz: f32) -> Self {
        Self {
            state: PaceState::Idle,
            refresh_hz: sanitize_hz(refresh_hz),
            last_active: None,
            settle: SETTLE_GRACE,
            hover_turn: HOVER_TURN,
            idle_turn: IDLE_TURN,
        }
    }

    pub fn set_refresh_hz(&mut self, hz: f32) {
        self.refresh_hz = sanitize_hz(hz);
    }

    pub fn refresh_hz(&self) -> f32 {
        self.refresh_hz
    }

    pub fn state(&self) -> PaceState {
        self.state
    }

    /// Target interval while scrolling/animating at the display's refresh rate, in every mode: Optimized saves on what is drawn, never on
    /// how often (batch 1235: its 30 a second while something moved, and ten a second with a menu up, were what Enzo called atrocious).
    pub fn active_interval(&self) -> Duration {
        let period = Duration::from_secs_f64(1.0 / f64::from(self.refresh_hz));
        period.saturating_sub(VSYNC_LEAD).clamp(MIN_ACTIVE_TURN, MAX_ACTIVE_TURN)
    }

    /// A turn each refresh, whatever moves or not (the held camera's tools: [`super::vr::OrbitVr::camera_carried`]).
    pub fn every_refresh(&mut self, now: Instant) -> PaceDecision {
        self.state = PaceState::Animating;
        self.last_active = Some(now);
        PaceDecision { state: PaceState::Animating, interval: self.active_interval(), high_res: true }
    }

    /// Computes the next sleep decision for this turn.
    pub fn step(&mut self, animating: bool, pointer_moved: bool, now: Instant) -> PaceDecision {
        if animating {
            self.state = PaceState::Animating;
            self.last_active = Some(now);
            return PaceDecision { state: PaceState::Animating, interval: self.active_interval(), high_res: true };
        }
        if self.last_active.is_some_and(|at| now.saturating_duration_since(at) < self.settle) {
            self.state = PaceState::Animating;
            return PaceDecision { state: PaceState::Animating, interval: self.active_interval(), high_res: true };
        }
        self.state = PaceState::Idle;
        let interval = if pointer_moved { self.hover_turn } else { self.idle_turn };
        PaceDecision { state: PaceState::Idle, interval, high_res: false }
    }

    /// Forces immediate transition back to `Idle` (e.g. when the menu closes or VRChat hides).
    pub fn reset(&mut self) {
        self.state = PaceState::Idle;
        self.last_active = None;
    }
}

/// In the headset, while something moves: how long from now until a turn `after` the next vsync of a display at `hz`, `since` seconds after its last
/// one (SteamVR's `GetTimeSinceLastVsync`). One turn a refresh, at the same place in each: a loop on its own clock (1/hz less a lead) handed
/// SteamVR two pictures in one refresh and none in another every few tenths of a second, a visible hitch in a steady scroll at 72 Hz. Never
/// less than 2 ms: a turn that ran late waits for the vsync after.
pub fn until_after_vsync(hz: f32, since: f32, after: Duration) -> Duration {
    let period = 1.0 / f64::from(sanitize_hz(hz));
    let since = f64::from(since).rem_euclid(period);
    let mut wait = after.as_secs_f64() - since;
    while wait < 0.002 {
        wait += period;
    }
    Duration::from_secs_f64(wait)
}

/// Where in a refresh the headset's turns land while something moves: right after the vsync, so the picture is in SteamVR's hands long before
/// the compositor takes it for the next one.
pub const AFTER_VSYNC: Duration = Duration::from_millis(1);

fn sanitize_hz(hz: f32) -> f32 {
    if hz.is_finite() && (30.0..=240.0).contains(&hz) {
        hz
    } else {
        60.0
    }
}

/// Per-wait high-resolution sleep timer on Windows (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`).
/// Never alters the system-wide multimedia timer resolution (`timeBeginPeriod`) and has zero cost
/// when not waiting.
#[cfg(windows)]
pub struct HighResTimer {
    handle: Option<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
impl HighResTimer {
    pub fn new() -> Self {
        use windows::Win32::System::Threading::{CreateWaitableTimerExW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION};
        // TIMER_ALL_ACCESS = STANDARD_RIGHTS_REQUIRED (0x000F0000) | SYNCHRONIZE (0x00100000) | 0x3.
        const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
        // SAFETY: unnamed waitable timer owned by this struct and closed on Drop.
        let handle = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) }.ok();
        Self { handle }
    }

    /// Sleeps for `dur` with ~0.5 ms precision when `high_res` is true, or standard OS sleep when idle.
    pub fn sleep(&self, dur: Duration, high_res: bool) {
        if dur.is_zero() {
            return;
        }
        if !high_res {
            std::thread::sleep(dur);
            return;
        }
        let Some(handle) = self.handle else {
            std::thread::sleep(dur);
            return;
        };
        if dur < Duration::from_micros(400) {
            return;
        }
        use windows::Win32::System::Threading::{SetWaitableTimer, WaitForSingleObject, INFINITE};
        // Negative 100-nanosecond relative interval for SetWaitableTimer.
        let ticks_100ns = -((dur.as_nanos() / 100).min(i64::MAX as u128) as i64);
        // SAFETY: `handle` is live for `&self` and `ticks_100ns` lives through the call.
        let ok = unsafe { SetWaitableTimer(handle, &ticks_100ns, 0, None, None, false) }.is_ok();
        if ok {
            // SAFETY: valid waitable timer handle.
            unsafe {
                let _ = WaitForSingleObject(handle, INFINITE);
            }
        } else {
            std::thread::sleep(dur);
        }
    }
}

#[cfg(windows)]
impl Default for HighResTimer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            // SAFETY: handle created by `CreateWaitableTimerExW`, closed once.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

/// Queries the current vertical refresh rate (Hz) of the monitor showing `hwnd` (or the primary monitor).
#[cfg(windows)]
pub fn monitor_refresh_hz(hwnd: Option<windows::Win32::Foundation::HWND>) -> f32 {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
    };
    // SAFETY: plain Win32 display queries with initialized struct sizes.
    unsafe {
        let monitor = match hwnd {
            Some(h) if !h.is_invalid() => MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY),
            _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            return 60.0;
        }
        let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
            return 60.0;
        }
        let hz = mode.dmDisplayFrequency as f32;
        if (30.0..=240.0).contains(&hz) {
            hz
        } else {
            60.0
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn headset_turns_land_once_a_refresh_just_after_its_vsync() {
        for hz in [72.0f32, 90.0, 120.0] {
            let period = 1.0 / hz;
            // A turn that started anywhere in a refresh, and took 1.5 ms: it wakes 1 ms after the next vsync.
            for k in 0..20 {
                let start = period * k as f32 / 20.0;
                let since = start + 0.0015;
                let wait = until_after_vsync(hz, since, AFTER_VSYNC).as_secs_f32();
                let woke = (since + wait).rem_euclid(period);
                assert!((woke - 0.001).abs() < 1e-4, "{hz} Hz from {start}: woke {woke} s into a refresh");
                assert!(wait >= 0.002 - 1e-6 && wait <= period + 0.002, "{hz} Hz: waited {wait}");
            }
            // Turns one after another: exactly one a refresh, no beat.
            let mut t = 0.0005f32;
            let mut wakes = Vec::new();
            for _ in 0..200 {
                t += 0.0012 + until_after_vsync(hz, t.rem_euclid(period), AFTER_VSYNC).as_secs_f32();
                wakes.push((t / period).floor() as i64);
            }
            assert!(wakes.windows(2).all(|w| w[1] - w[0] == 1), "{hz} Hz: a refresh with none or two turns");
        }
    }
    use super::*;

    #[test]
    fn idle_to_animating_and_back_to_idle_after_settle() {
        let t0 = Instant::now();
        let mut pacer = ScrollPacer::new(60.0);
        assert_eq!(pacer.state(), PaceState::Idle);

        // At rest without pointer movement: calm idle turn, no high-res timer.
        let d = pacer.step(false, false, t0);
        assert_eq!(d.state, PaceState::Idle);
        assert_eq!(d.interval, IDLE_TURN);
        assert!(!d.high_res);

        // Pointer moves while idle: responsive hover turn, still idle state.
        let d = pacer.step(false, true, t0 + Duration::from_millis(10));
        assert_eq!(d.state, PaceState::Idle);
        assert_eq!(d.interval, HOVER_TURN);
        assert!(!d.high_res);

        // Scroll starts: enters Animating at display rate with high-res timer.
        let t_scroll = t0 + Duration::from_millis(50);
        let d = pacer.step(true, false, t_scroll);
        assert_eq!(d.state, PaceState::Animating);
        assert!(d.high_res);
        assert!(d.interval <= Duration::from_millis(16) && d.interval >= Duration::from_millis(15), "{:?}", d.interval);

        // Immediately after scroll stops, stays Animating within SETTLE_GRACE.
        let d = pacer.step(false, false, t_scroll + Duration::from_millis(50));
        assert_eq!(d.state, PaceState::Animating);
        assert!(d.high_res);

        // Once SETTLE_GRACE elapses, immediately falls back to Idle (no permanent 60 Hz cost).
        let d = pacer.step(false, false, t_scroll + SETTLE_GRACE);
        assert_eq!(d.state, PaceState::Idle);
        assert_eq!(d.interval, IDLE_TURN);
        assert!(!d.high_res);
    }

    #[test]
    fn adapts_to_monitor_and_headset_refresh_rates() {
        let mut pacer = ScrollPacer::new(60.0);
        assert_eq!(pacer.active_interval(), Duration::from_millis(16));

        pacer.set_refresh_hz(72.0);
        let d72 = pacer.active_interval();
        assert!(d72 >= Duration::from_millis(13) && d72 <= Duration::from_millis(14), "{d72:?}");

        pacer.set_refresh_hz(120.0);
        let d120 = pacer.active_interval();
        assert!(d120 >= Duration::from_micros(7_500) && d120 <= Duration::from_micros(8_000), "{d120:?}");

        pacer.set_refresh_hz(144.0);
        let d144 = pacer.active_interval();
        assert!(d144 >= Duration::from_micros(6_000) && d144 <= Duration::from_micros(6_600), "{d144:?}");

        // Nonsense rates fall back cleanly to 60 Hz.
        pacer.set_refresh_hz(0.0);
        assert_eq!(pacer.refresh_hz(), 60.0);
        pacer.set_refresh_hz(f32::NAN);
        assert_eq!(pacer.refresh_hz(), 60.0);
    }

    /// The held camera's tools turn each refresh, Optimized mode or not (batch 1227 B).
    #[test]
    fn the_held_camera_turns_each_refresh_in_every_mode() {
        let mut pacer = ScrollPacer::new(90.0);
        let d = pacer.every_refresh(Instant::now());
        assert!(d.high_res && d.state == PaceState::Animating);
        assert!(d.interval >= Duration::from_micros(10_500) && d.interval <= Duration::from_micros(10_700), "{:?}", d.interval);
    }

    /// Batch 1235, Enzo: Optimized was "super low frame rate". What moves moves as often as in Normal, on the precise timer.
    #[test]
    fn optimized_turns_as_often_as_normal() {
        let paces = |optimized: bool| {
            super::super::ground::set_optimized(optimized);
            let t0 = Instant::now();
            let mut pacer = ScrollPacer::new(90.0);
            let moving = pacer.step(true, false, t0);
            let settling = pacer.step(false, false, t0 + Duration::from_millis(60));
            let hovering = pacer.step(false, true, t0 + Duration::from_millis(400));
            let still = pacer.step(false, false, t0 + Duration::from_millis(800));
            super::super::ground::set_optimized(false);
            [moving, settling, hovering, still]
        };
        assert_eq!(paces(true), paces(false));
    }

    #[test]
    fn reset_drops_back_to_idle_immediately() {
        let t0 = Instant::now();
        let mut pacer = ScrollPacer::new(120.0);
        let _ = pacer.step(true, false, t0);
        assert_eq!(pacer.state(), PaceState::Animating);
        pacer.reset();
        assert_eq!(pacer.state(), PaceState::Idle);
        let d = pacer.step(false, false, t0 + Duration::from_millis(5));
        assert_eq!(d.state, PaceState::Idle);
        assert!(!d.high_res);
    }

    #[test]
    fn frame_signature_invalidates_on_content_texture_look_and_resize() {
        let make_prim = |y: f32, color: Color32| {
            let mut mesh = egui::Mesh::with_texture(TextureId::Managed(1));
            mesh.add_rect_with_uv(Rect::from_min_size(egui::pos2(10.0, y), egui::vec2(100.0, 50.0)), Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), color);
            vec![ClippedPrimitive { clip_rect: Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0)), primitive: Primitive::Mesh(mesh) }]
        };
        let post_modern = hash_post(true, false, None, &[], 255);
        let base_prims = make_prim(20.0, Color32::WHITE);
        let s0 = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 1, post_modern);
        let s_same = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 1, post_modern);
        assert_eq!(s0, s_same, "identical frame must produce identical signature");

        // Content change (scrolled by 1 unit).
        let s_scroll = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &make_prim(21.0, Color32::WHITE), |_| 1, post_modern);
        assert_ne!(s0, s_scroll, "scroll movement must invalidate signature");

        // Texture version change (thumbnail loaded or font atlas updated).
        let s_tex = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 2, post_modern);
        assert_ne!(s0, s_tex, "texture update must invalidate signature");

        // Look / accent / retro change.
        let post_retro = hash_post(true, true, Some([0, 255, 128]), &[], 255);
        let s_look = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 1, post_retro);
        assert_ne!(s0, s_look, "look/retro change must invalidate signature");

        // Accent colour change in Retro.
        let post_retro2 = hash_post(true, true, Some([255, 160, 0]), &[], 255);
        let s_accent = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 1, post_retro2);
        assert_ne!(s_look, s_accent, "accent colour change must invalidate signature");

        // Resize.
        let s_resize = frame_signature([1056, 594], 1.03125, Color32::TRANSPARENT, &base_prims, |_| 1, post_modern);
        assert_ne!(s0, s_resize, "resize must invalidate signature");

        // Window fade alpha change.
        let post_fade = hash_post(true, false, None, &[], 180);
        let s_fade = frame_signature([1408, 792], 1.375, Color32::TRANSPARENT, &base_prims, |_| 1, post_fade);
        assert_ne!(s0, s_fade, "appear alpha change must invalidate signature");
    }
}
