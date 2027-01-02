//! The SteamVR overlay process (`orbiters-desktop --overlay --service <port> <token>`): Orbiters as a tab in
//! SteamVR's dashboard, started by the tray service while SteamVR runs. The tab is the window's Home, the same page from
//! the same code ([`tab`], batch 1130 P), painted on the CPU ([`orbiters_ui::software`], only what changed) over a
//! still picture of the window's background, and handed to SteamVR as D3D11 textures of a small device on the
//! headset's GPU (raw pixels without one), only while the dashboard shows the tab and only the part that changed. It
//! runs walk boost, the menus around VRChat's and before the person ([`orbit`]), and the watch, strip and
//! band beside VRChat used with the controllers' own lasers ([`floating`]): the dashboard takes the controllers from
//! VRChat, those do not.
//!
//! It never starts SteamVR: it initializes once as Background, which SteamVR refuses when it is not running,
//! and obtains the overlay API on that same connection. Admission and Init failures remain retryable. It ends
//! when SteamVR quits or its server is gone, with [`EXIT_STEAMVR_GONE`].

mod actions;
pub(crate) use crate::vr_log;
pub mod slots;
mod booster;
pub mod closing;
#[cfg(windows)]
mod closing_fireworks;
#[cfg(windows)]
mod fireworks_stage;
mod new_year_thanks;
pub mod coverage;
pub mod quit_veil;
mod launch_label;
pub mod launching;
pub mod ear_mark;
pub mod voice_chip;
mod space_chip;
pub(crate) mod presented;
pub mod eye_picture;
pub mod fingers;
pub mod floating;
pub(crate) mod mic_line;
mod frame_news;
mod frames;
mod pace;
mod menu;
#[cfg(windows)]
pub(crate) mod stall;
pub mod stand_in_bench;
pub mod quiet;
pub mod menu_pages;
pub mod menu_retro;
pub mod menu_ui;
pub mod elastic;
pub mod list_scroll;
pub mod offer_card;
pub mod orbit;
pub mod tab;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod headset;
pub mod translate;
pub(crate) mod calcheck_guide;
pub(crate) mod camera_shift;
pub(crate) mod translate_flat;
pub(crate) mod translate_glass;
pub(crate) mod translate_screen;
pub mod space_drag;
mod home_walk;
mod outside;
pub mod space_lines;
mod space_aside;
pub(crate) mod space_live;
mod space_mend;
mod space_beside;
mod space_other;
mod space_profile;
mod space_turn;
pub mod walk;
pub mod room;
pub mod world_motion;
pub mod codes;
pub mod worlds;
pub mod worn;

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use crate::backend::{Ctl, Remote};
use crate::ipc::{Client, Endpoint, N4n0Command, Role};
use anyhow::Context as _;
use egui::{pos2, Event, PointerButton, RawInput, Rect, ViewportId, ViewportInfo};
use orbiters_openvr::{self as vr, Pose, MAX_DEVICES};
use orbiters_ui::software::Software;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Pixels of the dashboard tab (the window's Home, laid out in points at [`tab::PPP`] pixels a point).
const WIDTH: u32 = tab::PX[0];
const HEIGHT: u32 = tab::PX[1];
pub(crate) const KEY: &str = "cc.orbiters.desktop";

/// Identifies an established overlay ending because SteamVR quit or disappeared.
/// It does not permanently suppress retries: every connection is non-launching.
/// ("ST": no runtime exits with it, unlike 3, which is the C runtime's `abort`.)
pub const EXIT_STEAMVR_GONE: i32 = if cfg!(windows) { 0x5354 } else { 0x54 };
/// SteamVR's server can end without a quit event (a crash): once the service has not seen it this long, the overlay
/// ends too, and the next SteamVR gets a new one.
const STEAMVR_GONE_AFTER: Duration = Duration::from_secs(5);
/// A turn of the loop while nothing moves the play space: every turn reads the controllers, as a binding that opens
/// N4N0's menu (a double press) is true for a moment only and SteamVR keeps no press between two reads, and the taps
/// that open it by default are timed from these reads.
const TURN: Duration = Duration::from_millis(11);
/// A turn while nothing of ours can be pointed at or pressed on: VRChat shows no world (it loads), the headset is off the face or SteamVR's dashboard has the controllers, and
/// nothing of ours shows ([`turn_length`]). One displayed frame later to the first press (the owner's answer, review 1124), for a third of the calls to SteamVR.
const CALM_TURN: Duration = Duration::from_millis(33);
/// A turn waiting on the compositor is at least this long, should the wait come back at once.
const SHORTEST_TURN: Duration = Duration::from_millis(3);
/// After the D3D11 device was lost (a driver reset), raw pixels this long, then a new device. After a refusal (a
/// texture SteamVR would not take, a device that could not be made) twice as long each time in a row.
#[cfg(windows)]
const DEVICE_RETRY: Duration = Duration::from_secs(5);

/// A turn of the menus that took long enough to be felt, in the log with what was up: what a person calls unresponsive leaves no other mark. At most one line each few seconds, and nothing
/// otherwise.
#[derive(Default)]
struct Stalls {
    said: Option<Instant>,
}

impl Stalls {
    const FELT: Duration = Duration::from_millis(150);
    const AT_MOST: Duration = Duration::from_secs(5);

    fn note(&mut self, took: Duration, doing: impl FnOnce() -> String) {
        if took < Self::FELT || self.said.is_some_and(|at| at.elapsed() < Self::AT_MOST) {
            return;
        }
        self.said = Some(Instant::now());
        let at = orbiters_core::now_utc_iso();
        let line = format!("{at} a turn took {} ms: {}\n", took.as_millis(), doing()); // i18n: not shown (a log's line)
        vr_log::append("overlay-stalls.log", None, line);
    }
}

/// What a turn's length hangs on.
#[derive(Clone, Copy, Debug)]
struct Calm {
    /// VRChat shows its world.
    in_world: bool,
    /// The headset is on the face (unknown: taken as worn).
    worn: Option<bool>,
    dashboard: bool,
    /// Something of ours shows, moves or is being timed: a menu, the tab, a panel, the 3D view, a calibration, a walk, a recording's hints, two taps.
    ours: bool,
}

fn turn_length(calm: Calm) -> Duration {
    let away = !calm.in_world || calm.worn == Some(false) || calm.dashboard;
    if away && !calm.ours { CALM_TURN } else { TURN }
}

/// The touchpads and sticks go to the worn avatar's N4N0 input parameters (contracts `Docs/n4n0-input.md`): with N4N0 and
/// its controller input on, VRChat running, and an avatar that lists at least one of them (none, and not a value could
/// reach it).
fn pads_reach_avatar(snap: &crate::state::Snapshot) -> bool {
    let n4n0 = &snap.settings.n4n0;
    n4n0.enabled && n4n0.controller_input && snap.vrchat.running && snap.n4n0.input_params > 0
}

/// Why a picture was not shown, as the log may say it (60165: "…; raw pixels for 5 s"): the call that failed and its code.
#[cfg(windows)]
fn not_shown(words: &str) -> orbiters_core::app_log::Reason<'_> {
    orbiters_core::app_log::Reason { words, phrases: &["graphics device was lost", "SetOverlayTexture", "CreateTexture2D", "GetSharedHandle", "Map", "no texture"] } // i18n: not shown (the log)
}

/// How long raw pixels last after the `refusals`-th refusal in a row: 5 s, 10 s, 20 s… up to about ten minutes.
// (Its `cfg` and these words had come to sit on `Stalls`, which every platform's session uses: off Windows that left
// no `Stalls`, and this function with no `DEVICE_RETRY`.)
#[cfg(windows)]
fn after_refusals(refusals: u32) -> Duration {
    DEVICE_RETRY * 2u32.pow(refusals.saturating_sub(1).min(7))
}

/// Hands pictures to SteamVR: through D3D11 textures (raw pixels flicker when they change every frame), uploading
/// only what changed, or as raw pixels while no device works. A lost device (a driver reset) is replaced a moment
/// later; after refusals the wait doubles each time, so a SteamVR that keeps refusing is not asked every few seconds.
struct Presenter {
    #[cfg(windows)]
    gpu: Option<vr::gpu::OverlayTextures>,
    /// The headset's GPU, for a new device.
    #[cfg(windows)]
    adapter: Option<u32>,
    /// When to make a device again, while there is none.
    #[cfg(windows)]
    retry: Option<Instant>,
    /// Refusals in a row (a texture SteamVR would not take, a device that could not be made).
    #[cfg(windows)]
    refusals: u32,
}

/// Another device of this process draws every frame of the headset (the avatar worn, a 3D picture).
#[cfg(windows)]
static CARD_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Presenter {
    fn new(steamvr: &vr::Client) -> Self {
        #[cfg(windows)]
        {
            let mut presenter = Self { gpu: None, adapter: steamvr.dxgi_adapter_index(), retry: Some(Instant::now()), refusals: 0 };
            presenter.device();
            presenter
        }
        #[cfg(not(windows))]
        {
            let _ = steamvr;
            Self {}
        }
    }

    /// The device, made again once the time for it came.
    #[cfg(windows)]
    fn device(&mut self) -> Option<&mut vr::gpu::OverlayTextures> {
        if self.gpu.is_none() && self.retry.is_some_and(|t| t <= Instant::now()) {
            match vr::gpu::OverlayTextures::new(self.adapter) {
                Ok(gpu) => {
                    self.gpu = Some(gpu);
                    self.retry = None;
                }
                Err(e) => {
                    log_warn!("overlay textures: {e}; raw pixels for now", e = e);
                    self.refusals += 1;
                    self.retry = Some(Instant::now() + after_refusals(self.refusals));
                }
            }
        }
        self.gpu.as_mut()
    }

    /// Gives SteamVR the pictures the GPU was still writing when they were shown. Whether one is still to come.
    fn settle(&mut self, overlay: &vr::Overlay) -> bool {
        #[cfg(windows)]
        return self.gpu.as_mut().is_some_and(|gpu| gpu.settle(overlay));
        #[cfg(not(windows))]
        {
            let _ = overlay;
            false
        }
    }

    /// `handle` was let go: its textures go too.
    fn forget(&mut self, handle: vr::OverlayHandle) {
        #[cfg(windows)]
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.forget(handle);
        }
        #[cfg(not(windows))]
        let _ = handle;
    }

    /// Textures of the device it gives out ([`Presenter::d3d11`]) were let go of.
    #[cfg(windows)]
    fn released(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.released();
        }
    }

    /// Flushes D3D11 and asks DXGI to trim driver-internal VRAM allocations after idle eviction.
    pub(crate) fn trim(&mut self) {
        #[cfg(windows)]
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.trim(CARD_BUSY.load(std::sync::atomic::Ordering::Relaxed));
        }
    }

    /// Shows a GPU-rendered sheet on `handle` directly via D3D11 without CPU pixel copies.
    /// Returns `Some(true)` if presented on GPU, `Some(false)` if refused (device lost/fell back), or `None` if no D3D11 device is active.
    #[cfg(windows)]
    fn present_rendered(
        &mut self,
        overlay: &vr::Overlay,
        handle: vr::OverlayHandle,
        width: u32,
        height: u32,
        render: impl FnOnce(&windows::Win32::Graphics::Direct3D11::ID3D11Device, &windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext, &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D) -> Result<(), String>,
    ) -> Option<bool> {
        let gpu = self.device()?;
        let failed = match gpu.present_rendered(overlay, handle, width, height, render) {
            Ok(()) => {
                self.refusals = 0;
                return Some(true);
            }
            Err(vr::gpu::PresentError::DeviceLost(e)) => (e, DEVICE_RETRY),
            Err(vr::gpu::PresentError::Refused(e)) => {
                self.refusals += 1;
                (e, after_refusals(self.refusals))
            }
        };
        log_warn!("{}; raw pixels for {} s", not_shown(&failed.0), failed.1.as_secs());
        self.gpu = None;
        self.retry = Some(Instant::now() + failed.1);
        Some(false)
    }

    /// The D3D11 device & context owned by this presenter, when active (used by `GpuSheetRenderer`).
    #[cfg(windows)]
    fn d3d11(&mut self) -> Option<(windows::Win32::Graphics::Direct3D11::ID3D11Device, windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext)> {
        let gpu = self.device()?;
        Some((gpu.device().clone(), gpu.context().clone()))
    }

    /// Shows a whole picture on `handle`.
    fn show(&mut self, overlay: &vr::Overlay, handle: vr::OverlayHandle, rgba: &[u8], width: u32, height: u32) {
        self.show_part(overlay, handle, rgba, width, height, [0, 0, width, height]);
    }

    /// Shows a picture on `handle` that differs from the last one shown there only in `changed` (x0, y0, x1, y1). Says whether
    /// SteamVR took it.
    fn show_part(&mut self, overlay: &vr::Overlay, handle: vr::OverlayHandle, rgba: &[u8], width: u32, height: u32, changed: [u32; 4]) -> bool {
        crate::perf::uploaded(u64::from(changed[2].saturating_sub(changed[0])) * u64::from(changed[3].saturating_sub(changed[1])));
        #[cfg(windows)]
        if let Some(gpu) = self.device() {
            let failed = match gpu.present_part(overlay, handle, rgba, width, height, changed) {
                Ok(()) => {
                    self.refusals = 0;
                    return true;
                }
                Err(vr::gpu::PresentError::DeviceLost(e)) => (e, DEVICE_RETRY),
                Err(vr::gpu::PresentError::Refused(e)) => {
                    self.refusals += 1;
                    (e, after_refusals(self.refusals))
                }
            };
            log_warn!("{}; raw pixels for {} s", not_shown(&failed.0), failed.1.as_secs());
            self.gpu = None;
            self.retry = Some(Instant::now() + failed.1);
        }
        #[cfg(not(windows))]
        let _ = changed;
        if let Err(code) = overlay.set_raw(handle, rgba, width, height) {
            log_warn!("overlay pixels: SteamVR overlay error {code}", code = code);
            return false;
        }
        true
    }
}

/// CPU paint phases accumulated by the headless harness only.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct PaintPhases {
    pub facts: Duration,
    pub text: Duration,
    pub tessellation: Duration,
    pub raster: Duration,
    pub finish: Duration,
}
thread_local! {
    static PAINT_PHASES: std::cell::Cell<Option<PaintPhases>> = const { std::cell::Cell::new(None) };
}
pub(crate) fn paint_phases(reset: bool) -> PaintPhases {
    PAINT_PHASES.with(|p| {
        let old = p.get().unwrap_or_default();
        p.set(if reset { Some(PaintPhases::default()) } else { None });
        old
    })
}
fn record_phase(phase: usize, took: Duration) {
    PAINT_PHASES.with(|p| {
        if let Some(mut v) = p.get() {
            match phase { 0 => v.text += took, 1 => v.tessellation += took, 2 => v.raster += took, 3 => v.finish += took, _ => v.facts += took }
            p.set(Some(v));
        }
    });
}

/// Texture registration without taking the context/font lock used by CPU layout.
#[derive(Clone)]
pub(crate) struct PaintTextures(std::sync::Arc<egui::epaint::mutex::RwLock<egui::epaint::textures::TextureManager>>);
impl PaintTextures {
    pub(crate) fn of(ctx: &egui::Context) -> Self { Self(ctx.tex_manager()) }
    /// Which interface's textures these are, for as long as any of them is held.
    pub(crate) fn id(&self) -> usize { std::sync::Arc::as_ptr(&self.0).cast::<()>() as usize }
    pub(crate) fn load_texture(&self, name: impl Into<String>, image: impl Into<egui::ImageData>, options: egui::TextureOptions) -> egui::TextureHandle {
        let id = self.0.write().alloc(name.into(), image.into(), options);
        egui::TextureHandle::new(self.0.clone(), id)
    }
}

/// What the overlay last noted for the menu mismatch reports, to note only changes.
#[derive(Default)]
struct MismatchNoted {
    scene: Option<(bool, bool)>,
    osc: Option<(bool, Option<(bool, bool)>)>,
    ours: Option<usize>,
}

/// A small picture of what the left eye shows now, for a report the person makes.
fn eye_picture(steamvr: &vr::Client) -> Option<crate::mismatch::Picture> {
    let read = orbiters_openvr::mirror::EyeReader::new(steamvr.dxgi_adapter_index())
        .and_then(|reader| reader.read(&steamvr.compositor().map_err(|e| e.to_string())?, orbiters_openvr::compositor::Eye::Left));
    match read {
        Ok(p) => crate::mismatch::Picture::small(p.width, p.height, &p.rgba),
        Err(e) => {
            log_warn!("a report's picture: the eye could not be read: {e}", e = e); // i18n: not shown (a log's line)
            None
        }
    }
}

/// A row of the menu mismatch strip was pressed in VR: the report of what led to it ([`crate::mismatch`]), with the controllers, their
/// binding, the menus' state and, when asked for, a small picture of the left eye.
#[allow(clippy::too_many_arguments)]
fn mismatch_report(kind: crate::mismatch::Kind, steamvr: &vr::Client, snap: &crate::state::Snapshot, orbit: Option<&orbit::vr::OrbitVr>, ours_up: bool, dashboard: bool, scene: bool, n4n0_menu: bool, screen_shows: bool) {
    let controllers: Vec<Option<String>> = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand]
        .into_iter()
        .map(|role| steamvr.controller_index(role).and_then(|d| steamvr.string_property(d, vr::prop::CONTROLLER_TYPE)))
        .collect();
    let mut types: Vec<String> = controllers.iter().flatten().cloned().collect();
    types.dedup();
    let bindings = types.iter().map(|c| (c.clone(), actions::binding_in_use(steamvr, c))).collect();
    let mut state = orbit.map(|o| o.mismatch_state()).unwrap_or_default();
    state.push(("a part of ours is up around VRChat's menus".into(), ours_up.to_string())); // i18n: not shown (a menu mismatch report's line)
    state.push(("N4N0's own menu open".into(), n4n0_menu.to_string())); // i18n: not shown (a menu mismatch report's line)
    state.push(("SteamVR's dashboard up".into(), dashboard.to_string())); // i18n: not shown (a menu mismatch report's line)
    state.push(("VRChat shows a scene".into(), scene.to_string())); // i18n: not shown (a menu mismatch report's line)
    state.push(("VRChat's camera open (OSC)".into(), format!("{:?}", snap.camera_open_said))); // i18n: not shown (a menu mismatch report's line)
    let picture = (crate::mismatch::switches(&snap.settings).picture && !screen_shows).then(|| eye_picture(steamvr)).flatten();
    let context = crate::mismatch::Context { surface: "vr".into(), controllers, bindings, state };
    crate::mismatch::press(kind, context, &snap.settings, snap.vrchat.world.log_file.clone(), picture);
}

#[cfg(test)]
mod calm_turns {
    use super::*;

    /// DOV-24: while VRChat loads, the headset is off or SteamVR's dashboard is up, the loop turns thirty times a second, and 88 otherwise and whenever anything of ours shows.
    #[test]
    fn the_loop_takes_its_time_only_where_nothing_can_be_pressed() {
        let playing = Calm { in_world: true, worn: Some(true), dashboard: false, ours: false };
        assert_eq!(turn_length(playing), TURN);
        assert_eq!(turn_length(Calm { worn: None, ..playing }), TURN, "not known: worn");
        for calm in [Calm { in_world: false, ..playing }, Calm { worn: Some(false), ..playing }, Calm { dashboard: true, ..playing }] {
            assert_eq!(turn_length(calm), CALM_TURN, "{calm:?}");
            assert_eq!(turn_length(Calm { ours: true, ..calm }), TURN, "{calm:?}, with something of ours up");
        }
    }

    /// Batch 1230 idle: the fourteen pad reads a turn are asked of SteamVR only for an avatar with N4N0 input parameters.
    #[test]
    fn pads_are_read_only_for_an_avatar_that_takes_them() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.settings.n4n0.enabled = true;
        snap.settings.n4n0.controller_input = true;
        snap.vrchat.running = true;
        snap.n4n0.input_params = 0;
        assert!(!pads_reach_avatar(&snap), "an avatar without N4N0 input parameters");
        snap.n4n0.input_params = 3;
        assert!(pads_reach_avatar(&snap));
        snap.settings.n4n0.controller_input = false;
        assert!(!pads_reach_avatar(&snap), "controller input off");
        snap.settings.n4n0.controller_input = true;
        snap.vrchat.running = false;
        assert!(!pads_reach_avatar(&snap), "VRChat gone");
    }

    /// Two taps are timed at every short turn from the first touch on.
    #[test]
    fn taps_are_timed_at_the_short_turns() {
        let mut taps = actions::Taps::default();
        let start = Instant::now();
        assert!(!taps.timing(start));
        assert!(!taps.step(true, start, None));
        assert!(taps.timing(start), "touched");
        let off = start + Duration::from_millis(100);
        taps.step(false, off, None);
        assert!(taps.timing(off + Duration::from_millis(20)), "let go, perhaps a flicker");
        taps.step(false, off + Duration::from_millis(60), None);
        assert!(taps.timing(off + Duration::from_millis(60)), "the gap before a second tap");
        assert!(!taps.timing(off + Duration::from_millis(60) + actions::TAP_GAP), "no second one came");
    }
}

#[cfg(test)]
mod review_texture_registration {
    use super::*;
    #[test]
    fn review_font_memory_accounting_does_not_wait_for_page_layout() {
        use std::sync::mpsc;
        let mut canvas = Canvas::new(64, 32);
        canvas.paint(1.0, |p| { p.text(egui::Pos2::ZERO, egui::Align2::LEFT_TOP, "atlas", egui::FontId::proportional(12.0), egui::Color32::WHITE); });
        let expected = canvas.ctx.fonts(|f| { let [w,h] = f.font_image_size(); w*h*8 });
        assert_eq!(canvas.atlas_bytes(), expected);
        let (locked, has_lock) = mpsc::channel(); let (release, go) = mpsc::channel();
        let ctx = canvas.ctx.clone();
        let layout = std::thread::spawn(move || ctx.data_mut(|_| { locked.send(()).unwrap(); go.recv().unwrap(); }));
        has_lock.recv().unwrap();
        let (started, old_started) = mpsc::channel(); let (old_done, old_received) = mpsc::channel();
        let ctx = canvas.ctx.clone();
        // The exact previous accounting API is the blocking control.
        let old = std::thread::spawn(move || { started.send(()).unwrap(); let bytes = ctx.fonts(|f| { let [w,h] = f.font_image_size(); w*h*8 }); old_done.send(bytes).unwrap(); });
        old_started.recv().unwrap();
        let (done, received) = mpsc::channel();
        let input = std::thread::spawn(move || done.send(canvas.atlas_bytes()).unwrap());
        let arrived = received.recv_timeout(std::time::Duration::from_secs(20));
        let old_blocked = old_received.try_recv().is_err();
        release.send(()).unwrap(); layout.join().unwrap(); input.join().unwrap(); old.join().unwrap();
        assert!(old_blocked, "the previous font-context read must exercise the held layout lock");
        assert_eq!(arrived.expect("cache accounting waited for page layout"), expected);
        assert_eq!(old_received.recv().unwrap(), expected);
    }
    /// Batch 1202 round 4: a painter made anew for an interface that already ran (it was sent the fonts' atlas whole once, and only what changes after) still
    /// draws every letter and shape, as the first painter did.
    #[test]
    fn a_new_painter_for_an_interface_that_ran_draws_its_letters() {
        let draw = |p: &egui::Painter| {
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(4.0, 4.0), egui::vec2(20.0, 10.0)), 2.0, egui::Color32::WHITE);
            p.text(egui::pos2(30.0, 4.0), egui::Align2::LEFT_TOP, "Settings", egui::FontId::proportional(14.0), egui::Color32::WHITE);
        };
        let mut canvas = Canvas::new(120, 24);
        let first = canvas.paint(1.0, draw).to_vec();
        assert!(first.chunks_exact(4).filter(|p| p[3] != 0).count() > 200);
        canvas.painter = Some(Software::new(120, 24));
        let again = canvas.paint(1.0, draw).to_vec();
        assert_eq!(again, first, "the same frame, with its letters and its shape");
    }

    #[test]
    fn review_texture_arrival_does_not_wait_for_the_font_context() {
        use std::sync::mpsc;
        let mut canvas = Canvas::new(32, 32);
        let (locked, has_lock) = mpsc::channel(); let (release, go) = mpsc::channel();
        let ctx = canvas.ctx.clone();
        let layout = std::thread::spawn(move || ctx.data_mut(|_| { locked.send(()).unwrap(); go.recv().unwrap(); }));
        has_lock.recv().unwrap();
        let (started, old_started) = mpsc::channel(); let (old_done, old_received) = mpsc::channel();
        let ctx = canvas.ctx.clone();
        let old = std::thread::spawn(move || { started.send(()).unwrap(); let image = ctx.load_texture("old-api", egui::ColorImage::filled([4,4], egui::Color32::BLUE), egui::TextureOptions::LINEAR); old_done.send(image).unwrap(); });
        old_started.recv().unwrap();
        let (done, received) = mpsc::channel(); let textures = canvas.textures.clone();
        let input = std::thread::spawn(move || { done.send(textures.load_texture("arrival", egui::ColorImage::filled([4,4], egui::Color32::RED), egui::TextureOptions::LINEAR)).unwrap(); });
        let arrived = received.recv_timeout(std::time::Duration::from_secs(20));
        let old_blocked = old_received.try_recv().is_err();
        release.send(()).unwrap(); layout.join().unwrap(); input.join().unwrap(); old.join().unwrap();
        let image = arrived.expect("texture ingestion waited for a held layout/font context");
        assert!(old_blocked, "the original context API must exercise the blocking control");
        canvas.paint(1.0, |p| { p.image(image.id(), egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16.0,16.0)), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0,1.0)), egui::Color32::WHITE); });
        assert_eq!(&canvas.pixels()[(4*32+4)*4..(4*32+4)*4+4], &[255,0,0,255], "the raster owner receives the registered texture delta");
    }
}

#[derive(Default)]
struct SharedCtxState {
    font_gen: u64,
    /// Generation of the last full (`pos == None`) font atlas replacement (or overflow reset).
    font_base_gen: u64,
    /// Incremental partial (`pos == Some(_)`) font atlas patches since `font_base_gen`,
    /// so sibling `Software` canvases only dirty the newly added glyph cells rather than
    /// invalidating every existing glyph on every sibling panel.
    font_patches: Vec<(u64, egui::epaint::ImageDelta)>,
    tex_gen: u64,
    textures: std::collections::HashMap<egui::TextureId, (Arc<egui::ColorImage>, egui::TextureOptions, u64)>,
}

/// Shared `egui::Context` with font-atlas and non-font texture generation tracking so multiple lightweight
/// [`Canvas`]es can share one font atlas without losing `TexturesDelta` updates consumed by a sibling canvas.
#[derive(Clone)]
pub(crate) struct SharedCtx {
    ctx: egui::Context,
    state: Arc<std::sync::Mutex<SharedCtxState>>,
    font_gen: Arc<std::sync::atomic::AtomicU64>,
    tex_gen: Arc<std::sync::atomic::AtomicU64>,
}

impl SharedCtx {
    pub(crate) fn new() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        Self {
            ctx,
            state: Arc::new(std::sync::Mutex::new(SharedCtxState::default())),
            font_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            tex_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    pub(crate) fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Records `delta` into shared state and returns any missed font/texture updates for a canvas
    /// that had previously seen `(seen_font_gen, seen_tex_gen)`.
    /// Returns `(new_font_gen, new_tex_gen, need_full_font, font_patches, missed_textures)`.
    fn record_and_sync(
        &self,
        delta: &egui::TexturesDelta,
        seen_font_gen: u64,
        seen_tex_gen: u64,
    ) -> (
        u64,
        u64,
        bool,
        Vec<egui::epaint::ImageDelta>,
        Vec<(egui::TextureId, Arc<egui::ColorImage>, egui::TextureOptions)>,
    ) {
        if delta.is_empty() {
            let fg = self.font_gen.load(std::sync::atomic::Ordering::Acquire);
            let tg = self.tex_gen.load(std::sync::atomic::Ordering::Acquire);
            if seen_font_gen == fg && seen_tex_gen == tg {
                return (fg, tg, false, Vec::new(), Vec::new());
            }
        }
        let mut st = self.state.locked();
        let font_gen_before = st.font_gen;
        let mut this_frame_full_font = false;
        let mut this_frame_has_font = false;

        // First collect any missed font updates from sibling canvases BEFORE recording this frame's delta.
        let mut need_full_font = false;
        let mut missed_font_patches = Vec::new();
        if seen_font_gen < font_gen_before {
            if seen_font_gen == 0 || seen_font_gen < st.font_base_gen {
                need_full_font = true;
            } else {
                for (g, patch) in &st.font_patches {
                    if *g > seen_font_gen {
                        missed_font_patches.push(patch.clone());
                    }
                }
            }
        }

        // Now record this frame's delta for future sibling canvases.
        for (id, deltas) in &delta.set {
            if *id == egui::TextureId::default() {
                this_frame_has_font = true;
                for d in deltas {
                    st.font_gen = st.font_gen.wrapping_add(1).max(1);
                    let g = st.font_gen;
                    if d.pos.is_none() || st.font_patches.len() >= 256 {
                        st.font_base_gen = g;
                        st.font_patches.clear();
                        if d.pos.is_none() {
                            this_frame_full_font = true;
                        }
                    } else {
                        st.font_patches.push((g, d.clone()));
                    }
                }
                continue;
            }
            for d in deltas {
                let egui::ImageData::Color(image) = &d.image;
                match d.pos {
                    None => {
                        st.tex_gen = st.tex_gen.wrapping_add(1).max(1);
                        let ver = st.tex_gen;
                        st.textures.insert(*id, (image.clone(), d.options, ver));
                    }
                    Some([px, py]) => {
                        let next = st.tex_gen.wrapping_add(1).max(1);
                        let mut patched = false;
                        if let Some((existing, _, ver)) = st.textures.get_mut(id) {
                            patch_color_image(Arc::make_mut(existing), [px, py], image);
                            *ver = next;
                            patched = true;
                        }
                        if patched {
                            st.tex_gen = next;
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            if *id != egui::TextureId::default() && st.textures.remove(id).is_some() {
                st.tex_gen = st.tex_gen.wrapping_add(1).max(1);
            }
        }
        // If this frame itself produced a full font replacement, no separate pre-sync is needed.
        if this_frame_full_font {
            need_full_font = false;
            missed_font_patches.clear();
        } else if seen_font_gen == 0 && !this_frame_has_font && st.font_gen > 0 {
            need_full_font = true;
            missed_font_patches.clear();
        }

        let mut missed_textures = Vec::new();
        if seen_tex_gen != st.tex_gen {
            for (&id, (img, opts, ver)) in &st.textures {
                if *ver > seen_tex_gen {
                    missed_textures.push((id, img.clone(), *opts));
                }
            }
        }
        self.font_gen.store(st.font_gen, std::sync::atomic::Ordering::Release);
        self.tex_gen.store(st.tex_gen, std::sync::atomic::Ordering::Release);
        (st.font_gen, st.tex_gen, need_full_font, missed_font_patches, missed_textures)
    }
}

fn patch_color_image(dst: &mut egui::ColorImage, [px, py]: [usize; 2], src: &egui::ColorImage) {
    let (dw, dh) = (dst.size[0], dst.size[1]);
    let (sw, sh) = (src.size[0], src.size[1]);
    for y in 0..sh {
        let dy = py + y;
        if dy >= dh {
            break;
        }
        let max_x = sw.min(dw.saturating_sub(px));
        let dst_row = &mut dst.pixels[dy * dw + px..dy * dw + px + max_x];
        let src_row = &src.pixels[y * sw..y * sw + max_x];
        dst_row.copy_from_slice(src_row);
    }
}

fn record_gpu_pictures(
    map: &mut std::collections::HashMap<egui::TextureId, (Arc<egui::ColorImage>, egui::TextureOptions)>,
    delta: &egui::TexturesDelta,
) {
    for (id, deltas) in &delta.set {
        if *id == egui::TextureId::default() {
            continue;
        }
        for d in deltas {
            let egui::ImageData::Color(image) = &d.image;
            match d.pos {
                None => {
                    map.insert(*id, (image.clone(), d.options));
                }
                Some([px, py]) => {
                    if let Some((existing, _)) = map.get_mut(id) {
                        patch_color_image(Arc::make_mut(existing), [px, py], image);
                    }
                }
            }
        }
    }
    for id in &delta.free {
        map.remove(id);
    }
}

/// An egui canvas painted on the CPU (lazily allocated) or tessellated for the GPU sheet renderer.
pub struct Canvas {
    id: u64,
    ctx: egui::Context,
    shared: Option<SharedCtx>,
    seen_font_gen: u64,
    seen_tex_gen: u64,
    textures: PaintTextures,
    /// Allocated lazily on the first CPU `paint` / `paint_ui` call so GPU-only canvases hold 0 bytes of CPU framebuffer.
    painter: Option<Software>,
    /// Whether the software rasterizer runs in parallel when lazily created.
    parallel: bool,
    /// Non-font picture textures (`Arc<ColorImage>`, zero pixel copy) tracked while `painter` is `None`
    /// so a GPU sheet falling back to CPU `Software` still has every picture egui sent once.
    gpu_pictures: std::collections::HashMap<egui::TextureId, (Arc<egui::ColorImage>, egui::TextureOptions)>,
    width_px: u32,
    height_px: u32,
    /// In points.
    size: egui::Vec2,
    /// Pixels a point.
    zoom: f32,
    /// What its frames go through last: the look chosen for the menus around VRChat's. `restyle_off` leaves a page that has this drawing already.
    restyle: Option<orbit::retro::Pass>,
    restyle_off: bool,
    /// A frame was painted: its interface has its fonts (egui has none to ask about before a first frame).
    ran: bool,
    /// Last `(language, faces_gen, theme_gen, mark, surface)` applied via `orbiters_ui::follow`, skipping 3 `ctx.data` locks per unchanged frame.
    ui_seen: Option<(orbiters_i18n::Language, u32, u32, egui::Color32, egui::Color32)>,
    /// The software painter was handed textures the GPU sheet's bank never had (a frame painted here rather than tessellated for the GPU): the
    /// next GPU frame starts its bank over, under a new id, with every picture and the fonts' atlas whole.
    #[cfg_attr(not(windows), allow(dead_code))]
    gpu_behind: bool,
    #[cfg(test)]
    pub(crate) direct_paints: usize,
}

/// Output of running egui layout + tessellation on a [`Canvas`] without invoking the CPU rasterizer.
#[cfg(windows)]
pub(crate) struct TessellatedFrame {
    pub primitives: Vec<egui::epaint::ClippedPrimitive>,
    pub textures_delta: egui::TexturesDelta,
    pub pixels_per_point: f32,
    pub picture_look: Option<orbiters_ui::software::PictureLook>,
}

#[cfg(test)]
mod one_at_a_time_tests;
/// One interface's frame. Canvases of several threads share a context (the page's painter and the panels' own loop), and egui runs one frame of it at
/// a time: a second beside it ended in a panic (production 59707, 59722), or mixed their shapes. And one whose drawing panicked is closed, where
/// it left the context in its middle and every frame after panicked too. Never from inside a frame of the same context.
fn alone(ctx: &egui::Context, input: RawInput, draw: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    use orbiters_core::locks::*;
    let turn: Arc<std::sync::Mutex<()>> = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<std::sync::Mutex<()>>>(egui::Id::unique("canvas-turn")).clone());
    let _turn = turn.locked();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.run_ui(input, draw))) {
        Ok(full) => full,
        Err(why) => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.end_pass().drop_without_applying_deltas()));
            std::panic::resume_unwind(why)
        }
    }
}

impl Canvas {
    fn next_id() -> u64 { static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    #[cfg(windows)]
    pub(crate) fn id(&self) -> u64 { self.id }
    pub(crate) fn pixel_size(&self) -> [u32; 2] { [self.width_px, self.height_px] }
    pub fn new(width: u32, height: u32) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let textures = PaintTextures::of(&ctx);
        Self {
            id: Self::next_id(),
            ctx,
            shared: None,
            seen_font_gen: 0,
            seen_tex_gen: 0,
            textures,
            painter: None,
            parallel: false,
            gpu_pictures: std::collections::HashMap::new(),
            width_px: width,
            height_px: height,
            size: egui::vec2(width as f32, height as f32),
            zoom: 1.0,
            restyle: None,
            restyle_off: false,
            ran: false,
            ui_seen: None,
            gpu_behind: false,
            #[cfg(test)]
            direct_paints: 0,
        }
    }

    /// One of `width` x `height` pixels drawn at `zoom` pixels a point (a panel that scales with what it stands beside: text
    /// stays crisp).
    pub fn zoomed(width: u32, height: u32, zoom: f32) -> Self {
        Self { size: egui::vec2(width as f32, height as f32) / zoom, zoom, ..Self::new(width, height) }
    }

    /// A canvas sharing a [`SharedCtx`] (and its font atlas) with sibling lightweight canvases.
    pub(crate) fn with_shared(shared: SharedCtx, width: u32, height: u32, zoom: f32) -> Self {
        let ctx = shared.ctx.clone();
        let textures = PaintTextures::of(&ctx);
        Self {
            id: Self::next_id(),
            ctx,
            shared: Some(shared),
            seen_font_gen: 0,
            seen_tex_gen: 0,
            textures,
            painter: None,
            parallel: false,
            gpu_pictures: std::collections::HashMap::new(),
            width_px: width,
            height_px: height,
            size: egui::vec2(width as f32, height as f32) / zoom,
            zoom,
            restyle: None,
            restyle_off: false,
            ran: false,
            ui_seen: None,
            gpu_behind: false,
            #[cfg(test)]
            direct_paints: 0,
        }
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn with_shared_ctx(ctx: egui::Context, width: u32, height: u32, zoom: f32) -> Self {
        let textures = PaintTextures::of(&ctx);
        Self {
            id: Self::next_id(),
            ctx,
            shared: None,
            seen_font_gen: 0,
            seen_tex_gen: 0,
            textures,
            painter: None,
            parallel: false,
            gpu_pictures: std::collections::HashMap::new(),
            width_px: width,
            height_px: height,
            size: egui::vec2(width as f32, height as f32) / zoom,
            zoom,
            restyle: None,
            restyle_off: false,
            ran: false,
            ui_seen: None,
            gpu_behind: false,
            #[cfg(test)]
            direct_paints: 0,
        }
    }

    /// Builds a canvas around an existing `egui::Context` (and optional [`SharedCtx`]) without allocating a throwaway context.
    pub(crate) fn from_existing_ctx(ctx: egui::Context, shared: Option<SharedCtx>, width: u32, height: u32, zoom: f32) -> Self {
        let textures = PaintTextures::of(&ctx);
        Self {
            id: Self::next_id(),
            ctx,
            shared,
            seen_font_gen: 0,
            seen_tex_gen: 0,
            textures,
            painter: None,
            parallel: false,
            gpu_pictures: std::collections::HashMap::new(),
            width_px: width,
            height_px: height,
            size: egui::vec2(width as f32, height as f32) / zoom,
            zoom,
            restyle: None,
            restyle_off: false,
            ran: false,
            ui_seen: None,
            gpu_behind: false,
            #[cfg(test)]
            direct_paints: 0,
        }
    }

    pub(crate) fn shared_ctx(&self) -> Option<SharedCtx> {
        self.shared.clone()
    }

    pub(crate) fn set_parallel(&mut self, parallel: bool) {
        self.parallel = parallel;
        if let Some(sw) = self.painter.as_mut() {
            sw.set_parallel(parallel);
        }
    }

    pub(crate) fn take_textures(&mut self) -> Option<orbiters_ui::software::Textures> {
        self.painter.as_mut().map(Software::take_textures)
    }

    pub(crate) fn give_textures(&mut self, textures: orbiters_ui::software::Textures) {
        self.ensure_painter().give_textures(textures);
    }

    /// Bytes of this canvas's OWN font atlas (0 when sharing a [`SharedCtx`] font atlas).
    pub(crate) fn own_atlas_bytes(&self) -> usize {
        if self.shared.is_some() { 0 } else { self.atlas_bytes() }
    }

    /// Drops the CPU `Software` framebuffer (preserving non-font picture `Arc`s so fallback still works).
    pub(crate) fn release_sw_buffers(&mut self) {
        if let Some(sw) = self.painter.take() {
            for (id, image, options) in sw.texture_images() {
                if id != egui::TextureId::default() {
                    self.gpu_pictures.insert(id, (image, options));
                }
            }
        }
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn release_sw_textures(&mut self) {
        self.painter = None;
    }

    /// Every picture egui handed this canvas and has not freed, whole: what a GPU bank that holds none of them takes
    /// (`gpu_sheet::GpuTexBank::bind_canvas`). The letters' atlas is not among them (taken from the context).
    #[cfg(windows)]
    pub(crate) fn pictures_held(&self) -> Vec<(egui::TextureId, Arc<egui::ColorImage>, egui::TextureOptions)> {
        match &self.shared {
            // Beside others on one context: what any of them was handed, as a frame of this one may draw it.
            Some(shared) => shared.state.locked().textures.iter().map(|(id, (image, options, _))| (*id, image.clone(), *options)).collect(),
            None => self.gpu_pictures.iter().map(|(id, (image, options))| (*id, image.clone(), *options)).collect(),
        }
    }

    #[cfg(windows)]
    pub(crate) fn mark_gpu_behind(&mut self) {
        self.gpu_behind = true;
    }

    /// Of `width` x `height` pixels at `zoom` pixels a point from now on: the same interface, its textures and its look, painted whole next.
    pub fn resize(&mut self, width: u32, height: u32, zoom: f32) {
        self.width_px = width;
        self.height_px = height;
        if let Some(sw) = self.painter.as_mut() {
            sw.resize(width, height);
        }
        self.size = egui::vec2(width as f32, height as f32) / zoom;
        self.zoom = zoom;
    }

    /// One whose frames take the look chosen for the menus around VRChat's.
    pub fn in_orbit_look(mut self) -> Self {
        self.restyle = Some(orbit::retro::pass);
        self
    }

    /// Whether the look's drawing stays off: a page of N4N0's that draws it itself (its pictures go on as they were).
    pub fn set_restyle_off(&mut self, off: bool) {
        if self.restyle_off != off {
            self.restyle_off = off;
            if let Some(sw) = self.painter.as_mut() {
                sw.invalidate();
            }
        }
    }

    /// Ensures the CPU `Software` painter exists, feeding any non-font picture `Arc`s received during GPU frames.
    fn ensure_painter(&mut self) -> &mut Software {
        if self.painter.is_none() {
            let mut sw = Software::new(self.width_px, self.height_px);
            if self.parallel {
                sw.set_parallel(true);
            }
            if self.restyle.is_some() {
                sw.set_picture_look(orbit::panels::look::picture_look());
            }
            if !self.gpu_pictures.is_empty() {
                let mut delta = egui::TexturesDelta::default();
                for (id, (image, options)) in self.gpu_pictures.drain() {
                    delta.set.entry(id).or_default().push(egui::epaint::ImageDelta::full(egui::ImageData::Color(image), options));
                }
                sw.set_textures(&mut delta);
            }
            self.painter = Some(sw);
        }
        self.painter.as_mut().expect("just created")
    }

    /// How its pictures are drawn now.
    fn pictures_now(&mut self) {
        if self.restyle.is_some() {
            if let Some(sw) = self.painter.as_mut() {
                sw.set_picture_look(orbit::panels::look::picture_look());
            }
        }
    }

    /// The canvas's egui context (textures it paints are loaded through it).
    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Its interface made anew, with its fonts' atlas and its textures, as a new canvas has them; its CPU buffers are released. What it paints next is painted whole, and is to the
    /// pixel what a new canvas would paint: where a letter lies in the atlas depends on what the interface drew before, and the edge of a letter drawn from another place
    /// in it can come out a level or two of 255 apart.
    pub fn renew(&mut self) {
        self.renew_with(None);
    }

    /// Like [`Canvas::renew`], optionally binding onto a freshly created [`SharedCtx`].
    pub(crate) fn renew_with(&mut self, shared: Option<SharedCtx>) {
        self.id = Self::next_id();
        self.seen_font_gen = 0;
        self.seen_tex_gen = 0;
        match shared {
            Some(s) => {
                self.ctx = s.ctx().clone();
                self.shared = Some(s);
            }
            None => {
                self.shared = None;
                self.ctx = egui::Context::default();
                orbiters_ui::install(&self.ctx);
            }
        }
        self.textures = PaintTextures::of(&self.ctx);
        self.painter = None;
        self.gpu_pictures.clear();
        self.ran = false;
        self.ui_seen = None;
        self.gpu_behind = false;
    }

    /// How many bytes its fonts' atlas takes: once in its interface, once in what paints it. None before a first frame.
    pub fn atlas_bytes(&self) -> usize {
        if !self.ran {
            return 0;
        }
        // The renderer can hold the context/font lock while laying out a page.
        // Published font texture metadata is in the short-lived texture registry.
        self.textures.0.read().meta(egui::TextureId::Managed(0)).map_or(0, |m| m.size[0] * m.size[1] * 8)
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn ram_sw_stats(&self) -> (usize, usize, usize) {
        let Some(sw) = self.painter.as_ref() else {
            return (0, 0, 0);
        };
        let px_bytes = sw.pixels().len();
        let imgs = sw.texture_images();
        let tex_count = imgs.len();
        let tex_bytes: usize = imgs.iter().map(|(_, img, _)| img.pixels.len() * 4).sum();
        (px_bytes, tex_bytes, tex_count)
    }

    /// Synchronises a [`SharedCtx`] canvas with font-atlas or picture updates consumed by sibling canvases.
    fn sync_shared_to_software(&mut self, delta: &egui::TexturesDelta) {
        let Some(shared) = self.shared.as_ref().cloned() else { return };
        let (font_gen, tex_gen, need_full_font, missed_patches, missed_textures) =
            shared.record_and_sync(delta, self.seen_font_gen, self.seen_tex_gen);
        self.seen_font_gen = font_gen;
        self.seen_tex_gen = tex_gen;
        let Some(sw) = self.painter.as_mut() else { return };
        if need_full_font {
            let atlas = self.ctx.fonts(|f| f.image());
            let mut full_font = egui::TexturesDelta::default();
            full_font
                .set
                .entry(egui::TextureId::default())
                .or_default()
                .push(egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR));
            sw.set_textures(&mut full_font);
        } else if !missed_patches.is_empty() {
            let mut partial = egui::TexturesDelta::default();
            partial.set.entry(egui::TextureId::default()).or_default().extend(missed_patches);
            sw.set_textures(&mut partial);
        }
        if !missed_textures.is_empty() {
            let mut sync = egui::TexturesDelta::default();
            for (id, img, opts) in missed_textures {
                sync.set
                    .entry(id)
                    .or_default()
                    .push(egui::epaint::ImageDelta::full(egui::ImageData::Color(img), opts));
            }
            sw.set_textures(&mut sync);
        }
    }

    fn follow_ui(&mut self) {
        let key = (
            orbiters_i18n::language(),
            orbiters_ui::faces::generation(),
            orbiters_ui::theme::generation(),
            orbiters_ui::theme::mark(),
            orbiters_ui::theme::surface_strong(),
        );
        if self.ui_seen != Some(key) {
            orbiters_ui::follow(&self.ctx);
            self.ui_seen = Some(key);
        }
    }

    /// Runs egui layout and tessellation without invoking CPU rasterization (used by the Windows D3D11 sheet renderer).
    #[cfg(windows)]
    pub(crate) fn tessellate_frame(&mut self, time: f64, mut draw: impl FnMut(&egui::Painter)) -> TessellatedFrame {
        crate::perf::egui_pass();
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(self.zoom), ..Default::default() });
        let (restyle, size) = (self.restyle.filter(|_| !self.restyle_off), self.size);
        self.follow_ui();
        self.ran = true;
        let phase = Instant::now();
        let mut full = alone(&self.ctx, input, |ui| {
            draw(ui.painter());
            if let Some(pass) = restyle {
                pass(ui.ctx(), ui.layer_id(), size);
            }
        });
        orbiters_ui::text_audit::record(&full.shapes);
        record_phase(0, phase.elapsed());
        let picture_look = self.restyle.and_then(|_| orbit::panels::look::picture_look());
        // Drop any lingering CPU Software framebuffer when presenting on GPU, retaining only Arc<ColorImage> handles
        // for non-font pictures so CPU fallback remains lossless without allocating a CPU framebuffer or mirroring fonts.
        if let Some(sw) = self.painter.take() {
            for (id, image, options) in sw.texture_images() {
                if id != egui::TextureId::default() {
                    self.gpu_pictures.insert(id, (image, options));
                }
            }
        }
        if std::mem::take(&mut self.gpu_behind) {
            // What egui handed the software painter meanwhile (letters drawn for the first time, pictures) never reached the GPU's bank: a new id has
            // it start over (the fonts' atlas is taken whole when missing), and every picture goes with this frame, before what the frame changes.
            self.id = Self::next_id();
            let mut owed = egui::TexturesDelta::default();
            for (&id, (image, options)) in &self.gpu_pictures {
                owed.set.entry(id).or_default().push(egui::epaint::ImageDelta::full(egui::ImageData::Color(image.clone()), *options));
            }
            for (id, deltas) in full.textures_delta.set.drain() {
                owed.set.entry(id).or_default().extend(deltas);
            }
            owed.free.extend(full.textures_delta.free.drain());
            full.textures_delta = owed;
        }
        // Track only non-font picture Arcs (zero pixel copy, no font atlas copy, no Software allocation).
        record_gpu_pictures(&mut self.gpu_pictures, &full.textures_delta);
        if let Some(shared) = self.shared.as_ref().cloned() {
            let (font_gen, tex_gen, need_full_font, missed_patches, missed_textures) =
                shared.record_and_sync(&full.textures_delta, self.seen_font_gen, self.seen_tex_gen);
            if need_full_font {
                let atlas = self.ctx.fonts(|f| f.image());
                full.textures_delta
                    .set
                    .entry(egui::TextureId::default())
                    .or_default()
                    .push(egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR));
            } else if !missed_patches.is_empty() {
                let entry = full.textures_delta.set.entry(egui::TextureId::default()).or_default();
                let mut combined = missed_patches;
                combined.extend(entry.drain(..));
                entry.extend(combined);
            }
            for (id, img, opts) in missed_textures {
                full.textures_delta
                    .set
                    .entry(id)
                    .or_default()
                    .push(egui::epaint::ImageDelta::full(egui::ImageData::Color(img), opts));
            }
            self.seen_font_gen = font_gen;
            self.seen_tex_gen = tex_gen;
        }
        let phase = Instant::now();
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        record_phase(1, phase.elapsed());
        TessellatedFrame { primitives, textures_delta: full.textures_delta, pixels_per_point: full.pixels_per_point, picture_look }
    }

    /// Paints a frame (RGBA, premultiplied, transparent where nothing was drawn): only what changed is painted again,
    /// and [`Canvas::damage`] says where.
    pub fn paint(&mut self, time: f64, draw: impl FnMut(&egui::Painter)) -> &[u8] {
        crate::perf::egui_pass();
        #[cfg(test)] { self.direct_paints += 1; }
        let mut draw = draw;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(self.zoom), ..Default::default() });
        let (restyle, size) = (self.restyle.filter(|_| !self.restyle_off), self.size);
        self.follow_ui();
        self.ran = true;
        let phase = Instant::now();
        let mut full = alone(&self.ctx, input, |ui| {
            draw(ui.painter());
            if let Some(pass) = restyle {
                pass(ui.ctx(), ui.layer_id(), size);
            }
        });
        orbiters_ui::text_audit::record(&full.shapes);
        record_phase(0, phase.elapsed());
        self.ensure_painter();
        self.pictures_now();
        let phase = Instant::now();
        self.gpu_behind |= !full.textures_delta.is_empty();
        self.sync_shared_to_software(&full.textures_delta);
        self.painter.as_mut().expect("ensured").set_textures(&mut full.textures_delta);
        self.fonts_whole();
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        record_phase(1, phase.elapsed());
        let phase = Instant::now();
        // Textures egui let go of are freed once painted with (the frame may still draw them).
        let sw = self.painter.as_mut().expect("ensured");
        sw.paint(&primitives, full.pixels_per_point, egui::Color32::TRANSPARENT);
        record_phase(2, phase.elapsed());
        sw.free_textures(&mut full.textures_delta);
        sw.pixels()
    }

    /// The same with a whole `Ui` to draw in (widgets that lay out or animate).
    pub fn paint_ui(&mut self, time: f64, draw: impl FnMut(&mut egui::Ui)) -> &[u8] {
        #[cfg(test)] { self.direct_paints += 1; }
        let mut draw = draw;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(self.zoom), ..Default::default() });
        let (restyle, size) = (self.restyle.filter(|_| !self.restyle_off), self.size);
        self.follow_ui();
        self.ran = true;
        let phase = Instant::now();
        let mut full = alone(&self.ctx, input, |ui| {
            draw(ui);
            if let Some(pass) = restyle {
                pass(ui.ctx(), ui.layer_id(), size);
            }
        });
        orbiters_ui::text_audit::record(&full.shapes);
        record_phase(0, phase.elapsed());
        self.ensure_painter();
        self.pictures_now();
        let phase = Instant::now();
        self.gpu_behind |= !full.textures_delta.is_empty();
        self.sync_shared_to_software(&full.textures_delta);
        self.painter.as_mut().expect("ensured").set_textures(&mut full.textures_delta);
        self.fonts_whole();
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        record_phase(1, phase.elapsed());
        let phase = Instant::now();
        let sw = self.painter.as_mut().expect("ensured");
        sw.paint(&primitives, full.pixels_per_point, egui::Color32::TRANSPARENT);
        record_phase(2, phase.elapsed());
        sw.free_textures(&mut full.textures_delta);
        sw.pixels()
    }

    /// The fonts' atlas given whole to its painter where it has none (batch 1202 round 4). egui sends it whole at an interface's first frame and only what
    /// changes in it after (also when the zoom changes: one atlas holds every size); a painter made anew for an interface that already ran wrote those
    /// changes nowhere, and drew no letter and no filled shape (every one is drawn from the atlas's white texel) until egui started its atlas over:
    /// a page of another size had nothing on it but its pictures. A look-up a frame; the atlas is read only when it is missing.
    fn fonts_whole(&mut self) {
        let Some(sw) = self.painter.as_mut() else { return };
        if sw.has_texture(egui::TextureId::default()) {
            return;
        }
        let atlas = self.ctx.fonts(|f| f.image());
        vr_log::line(&format!("canvas: its painter lacked its fonts' atlas; given whole ({}x{})", atlas.size[0], atlas.size[1])); // i18n: not shown (a log's line)
        let mut delta = egui::TexturesDelta::default();
        delta.set.entry(egui::TextureId::default()).or_default().push(egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR));
        sw.set_textures(&mut delta);
    }

    /// The last frame (RGBA, premultiplied).
    pub fn pixels(&self) -> &[u8] {
        self.painter.as_ref().map_or(&[], Software::pixels)
    }

    /// What the last frame changed (x0, y0, x1, y1), `None` when it is the frame before again.
    pub fn damage(&self) -> Option<[u32; 4]> {
        self.painter.as_ref().and_then(Software::damage)
    }

    /// The next frame is painted, and counted as changed, whole.
    pub fn invalidate(&mut self) {
        if let Some(sw) = self.painter.as_mut() {
            sw.invalidate();
        }
    }
}

/// The overlay's sounds: "Reveal" as Orbiters appears in SteamVR (this process starts when SteamVR does, or with the
/// app while SteamVR runs), "Rocker" on a press. Computed on a thread at start, the short press sound first, so that a
/// press right away already has it.
struct Sounds {
    output: orbiters_sound::Output,
    click: Arc<std::sync::OnceLock<Arc<orbiters_sound::Sound>>>,
    /// A 3D picture's timer: a tick each second, a last beat at zero.
    timer: orbit::pose_timer::CountdownSounds,
}

impl Sounds {
    fn start() -> Self {
        let output = orbiters_sound::Output::new();
        let click = Arc::new(std::sync::OnceLock::new());
        let (out, slot) = (output.clone(), click.clone());
        std::thread::Builder::new().name("overlay-sounds".into()).spawn(move || {
            use orbiters_sound::{render, sounds, RATE};
            let _ = slot.set(Arc::new(render(&sounds::ROCKER, RATE)));
            out.play(&Arc::new(render(&sounds::REVEAL, RATE)));
        }).or_log("a thread could not be started");
        Self { output, click, timer: orbit::pose_timer::CountdownSounds::start() }
    }

    /// Each turn, with the service's countdown of a 3D picture.
    fn countdown(&mut self, countdown: Option<u32>) {
        self.timer.hear(countdown, &self.output);
    }

    fn click(&self) {
        if let Some(s) = self.click.get() {
            self.output.play(s);
        }
    }
}

/// The laser let go of the tab without its button's end (it left the tab, the dashboard closed). egui keeps a button
/// down until it hears it go up, and would press Talk or drag a slider again when the tab shows next: it hears the
/// pointer move off the tab (a press that moved that far is no click), the button go up there (which ends a drag
/// where it stood), and the pointer go.
fn let_go(events: &mut Vec<Event>) {
    let away = pos2(-100.0, -100.0);
    events.push(Event::PointerMoved(away));
    events.push(Event::PointerButton { pos: away, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
    events.push(Event::PointerGone);
}

/// A turn with the tab hidden: nothing is painted and the laser's events go, but a let-go waits for the tab's next
/// frame (once).
fn while_hidden(events: &mut Vec<Event>) {
    let waits = events.iter().any(|e| matches!(e, Event::PointerButton { pressed: false, .. } | Event::PointerGone));
    events.clear();
    if waits {
        let_go(events);
    }
}

/// Why the overlay's session ended.
#[derive(Debug)]
enum Ended {
    /// The service closed it (the setting was turned off, the app quits) or went away.
    Closed,
    /// Admission/Init was transiently unavailable; the keeper retries.
    Retry,
    /// SteamVR quit, is quitting, or its server is gone.
    SteamVrGone,
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    // How it ended, in `vr-test.log`: the overlay's own stderr reaches nobody, and an end at a press left no trace
    // (K-qr-page, 2026-11-14 22:08).
    // The overlay's logs are written off its loop (LIGHT-VR-7); dropping the writer writes what is queued, also when a
    // panic unwinds through here.
    let logs = vr_log::Queued::start();
    // The resource map's counts of every call into SteamVR: on in the bench's stand-in runs, and in a live session started with
    // `ORBITERS_STEAMVR_CALLS=1` (its log then says them every ten seconds). Off, one relaxed load a call.
    if stand_in_bench::on() {
        vr::calls::count_entries(true);
        stand_in_bench::start();
    } else {
        vr::calls::from_env();
    }
    // Every set of pictures this process makes (the dashboard's Home pages too) keeps the overlay's budget, not the window's:
    // the overlay paints on the processor, so its textures are memory of the computer, not of the graphics card.
    crate::worlds::keep_by_default(PICTURES_HOLD);
    let ended = session(args);
    match &ended {
        Ok(how) => vr_log::line(&format!("overlay ended: {how:?}")), // i18n: not shown (a log's line)
        Err(e) => vr_log::line(&format!("overlay ended with an error: {e:#}")), // i18n: not shown (a log's line)
    }
    // Before `process::exit`, which runs no destructor.
    drop(logs);
    match ended? {
        Ended::Closed | Ended::Retry => Ok(()),
        // Everything was put back as the session ended: only the exit code is left to say.
        Ended::SteamVrGone => std::process::exit(EXIT_STEAMVR_GONE),
    }
}

/// On a Mac: the memory its headset's overlay is in, from this process's arguments.
#[cfg(target_os = "macos")]
static HEADSET: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// One non-launching runtime connection, admitted after bounded passive process observation.
/// Overlay APIs use that same Background client: no probe/drop/Overlay Init window.
pub(crate) fn connect_steamvr() -> anyhow::Result<Option<vr::Client>> {
    Ok(match ask_steamvr()? {
        Asked::Answers(client) => Some(client),
        Asked::NotYet | Asked::Gone => None,
    })
}

enum Asked {
    Answers(vr::Client),
    /// Its server is there and takes nobody yet.
    NotYet,
    Gone,
}

/// The SteamVR that runs, once it takes this overlay: one that has just begun is waited for here, where the graphics card and the avatar are made
/// ready at the same time, and not by one overlay after the other.
///
/// `expected`: there is none yet, but there will be ([`EXPECTED`]).
fn await_steamvr(expected: bool) -> anyhow::Result<Option<vr::Client>> {
    if stand_in_bench::on() {
        return connect_steamvr();
    }
    // (A Mac's headset has no SteamVR to wait for: its memory is there before this process.)
    #[cfg(target_os = "macos")]
    if HEADSET.get().is_some() {
        return connect_steamvr();
    }
    use crate::steamvr_start::app_quits;
    let Some(server) = crate::steamvr_start::arrives(if expected { COMES_WITHIN } else { Duration::ZERO }, app_quits) else { return Ok(None) };
    // (One started for a SteamVR that was there: as it was started.)
    let now = std::time::SystemTime::now();
    #[cfg(windows)]
    let now = orbiters_core::start_trace::born_of(std::process::id()).filter(|_| !expected).unwrap_or(now);
    worn::noticed(server.0, now);
    std::thread::sleep(crate::steamvr_start::admission(server));
    let began = Instant::now();
    loop {
        if app_quits() {
            return Ok(None);
        }
        match ask_steamvr()? {
            Asked::Answers(client) => return Ok(Some(client)),
            Asked::NotYet if began.elapsed() < TAKES_US_WITHIN => std::thread::sleep(Duration::from_millis(250)),
            Asked::NotYet | Asked::Gone => return Ok(None),
        }
    }
}

/// Given to an overlay that is started before SteamVR: the person has just pressed Play in VR.
pub const EXPECTED: &str = "--steamvr-expected";
/// SteamVR that has not begun by then does not come: the overlay ends, and with it all it had got ready.
const COMES_WITHIN: Duration = Duration::from_secs(120);

/// After this another overlay is started for it, as for one that ended.
const TAKES_US_WITHIN: Duration = Duration::from_secs(20);

fn ask_steamvr() -> anyhow::Result<Asked> {
    if stand_in_bench::on() {
        return vr::Client::connect_stand_in().map(Asked::Answers).map_err(steamvr_refused);
    }
    #[cfg(target_os = "macos")]
    if let Some(memory) = HEADSET.get() {
        return vr::Client::connect_headset(memory).map(Asked::Answers).map_err(steamvr_refused);
    }
    let identity = crate::steamvr_start::ready_session();
    let Some(identity) = identity else { return Ok(Asked::Gone) };
    match vr::Client::connect_overlay_without_launch() {
        Ok(client) => {
            let quitting = std::iter::from_fn(|| client.poll_event()).any(|e| e.event_type == vr::event::QUIT);
            if quitting {
                client.acknowledge_quit();
                return Ok(Asked::Gone);
            }
            if crate::steamvr_start::current_session() != Some(identity) { return Ok(Asked::Gone); }
            Ok(Asked::Answers(client))
        }
        Err(e) if e.shuts_down() => Ok(Asked::Gone),
        Err(e) if e.not_running() => Ok(Asked::NotYet),
        Err(e) => Err(steamvr_refused(e)),
    }
}

/// SteamVR's refusal, its words shown as before and its kind and code said to the log (production 12-12, issues cycle 2:
/// the overlay process ended on "an error of words alone", which `anyhow!("{e}")` of this error was).
pub(crate) fn steamvr_refused(e: vr::Error) -> anyhow::Error {
    let (what, code) = match &e {
        vr::Error::NotInstalled => ("SteamVR: not installed", None), // i18n: not shown (the log)
        vr::Error::Init(code) => (REFUSED, Some(i64::from(*code))),
        vr::Error::Interface(_, code) => ("SteamVR: an interface is missing, EVRInitError", Some(i64::from(*code))), // i18n: not shown (the log)
        vr::Error::Load(_) => ("SteamVR: its client could not be loaded", None), // i18n: not shown (the log)
    };
    orbiters_core::app_log::fault(what, code, e)
}

/// Whether the overlay ended because SteamVR has no headset (`EVRInitError` 108, `Init_HmdNotFound`): one that is off or unplugged, no fault of
/// the app. It still ends with an error's exit code, by which the service waits longer before each new try.
pub fn no_headset(e: &anyhow::Error) -> bool {
    orbiters_core::app_log::fault_of(e).is_some_and(|f| f.what == REFUSED && f.code == Some(108))
}

const REFUSED: &str = "SteamVR: refused the connection, EVRInitError"; // i18n: not shown (the log)

/// SteamVR's server process, watched for its end: it can end without a quit event (a crash), and the service, which
/// looks at the processes every few seconds, may not see it go when SteamVR comes straight back.
struct Server {
    #[cfg(windows)]
    process: Option<windows::Win32::Foundation::HANDLE>,
}

impl Server {
    /// The `vrserver` running now (none found: only the service's view of it counts).
    fn find() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            let pid = crate::perf::running::programs().into_iter().find(|p| p.is_one_of(&["vrserver.exe"])).map(|p| p.pid);
            // SAFETY: a handle that can only be waited on, closed when dropped.
            let process = pid.and_then(|pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok());
            Self { process }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    /// The server ended.
    fn ended(&self) -> bool {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::WAIT_OBJECT_0;
            use windows::Win32::System::Threading::WaitForSingleObject;
            // SAFETY: a live handle, closed only when dropped.
            self.process.is_some_and(|h| unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

#[cfg(windows)]
impl Drop for Server {
    fn drop(&mut self) {
        if let Some(h) = self.process.take() {
            // SAFETY: opened by `find`, closed once.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

/// What the overlay changed in SteamVR and told the service, put back however the session ends (a quit, a close,
/// SteamVR gone, an error, a panic unwinding): what the tab's Home held let go, N4N0's menu said closed, the play space back where
/// it was, the overlays taken down. (A process killed outside leaves no moved play space: SteamVR goes back to the
/// saved chaperone once the process previewing one is gone.)
/// The calibration check's parts in the overlay's turn (`calcheck`): its switch followed, its sampler, its guide in the headset, our
/// fiducials on the camera's tools and the differential looks. Idle while no recording runs.
#[derive(Default)]
struct CalcheckHost {
    seen: bool,
    sampler: crate::calcheck::Sampler,
    guide: calcheck_guide::Guide,
    fiducials: crate::calcheck::diff::Fiducials,
    looker: Option<crate::calcheck::diff::Looker>,
    eyes: Option<([vr::Matrix34; 2], [crate::eye_mirror::Mirror; 2])>,
    /// VRChat's OSC signals counted over the current second: the last values' times, the counts, when the second began.
    osc_last: (u64, [u64; 2], u64),
    osc: crate::calcheck::Osc,
    osc_from: Option<Instant>,
}

impl Drop for CalcheckHost {
    /// SteamVR or the overlay ends while recording: the file is closed with its end line.
    fn drop(&mut self) {
        self.looker = None;
        if crate::calcheck::on() {
            crate::calcheck::end_and_wait(crate::calcheck::Ended::VrEnded);
        }
    }
}

impl CalcheckHost {
    fn follow(&mut self, snap: &crate::state::Snapshot, backend: &Ctl, steamvr: &vr::Client) {
        let settings = &snap.settings;
        if settings.calibration_check != self.seen {
            self.seen = settings.calibration_check;
            if self.seen && !crate::calcheck::on() {
                self.osc_from = None;
                self.osc = Default::default();
                match crate::calcheck::begin(crate::calcheck::Chain::of(steamvr)) {
                    Ok(path) => vr_log::line(&format!("calibration check: recording for two minutes to {}", path.display())), // i18n: not shown (a log's line)
                    Err(error) => {
                        vr_log::line(&format!("calibration check: could not start: {error}")); // i18n: not shown (a log's line)
                        backend.patch_settings(serde_json::json!({ "calibration_check": false }));
                    }
                }
            } else if !self.seen && crate::calcheck::on() {
                crate::calcheck::end(crate::calcheck::Ended::SwitchedOff);
            }
        }
        crate::calcheck::tick();
        if crate::calcheck::on() {
            self.count_osc(snap);
        }
        if let Some(done) = crate::calcheck::take_finished() {
            vr_log::line(&format!("calibration check: ended ({:?}), {} records, {} bytes, {} dropped, writer {:.0} ms of CPU: {}", done.why, done.records, done.bytes, done.dropped, done.writer_cpu_ms, done.path.display())); // i18n: not shown (a log's line)
            backend.patch_settings(crate::calcheck::settings_when_finished(&done));
        }
    }

    /// VRChat's OSC signals: each new value's time counted, the counts written once a second (counts only, never a value).
    fn count_osc(&mut self, snap: &crate::state::Snapshot) {
        let now = Instant::now();
        let from = *self.osc_from.get_or_insert_with(|| {
            self.osc_last = (snap.vrchat_camera_pose_ns, snap.vrchat_wrists_ns, snap.vrchat_world_moved_ns);
            now
        });
        let bump = |n: &mut u16, last: &mut u64, seen: u64| {
            if seen != *last {
                *last = seen;
                *n = n.saturating_add(1);
            }
        };
        bump(&mut self.osc.camera_pose, &mut self.osc_last.0, snap.vrchat_camera_pose_ns);
        for h in 0..2 {
            bump(&mut self.osc.wrists[h], &mut self.osc_last.1[h], snap.vrchat_wrists_ns[h]);
        }
        bump(&mut self.osc.world_moved, &mut self.osc_last.2, snap.vrchat_world_moved_ns);
        if now.duration_since(from) >= Duration::from_secs(1) {
            let seen = crate::calcheck::Osc { addresses: snap.osc.values as u32, receiving: snap.osc.receiving, heard_lately: snap.osc.heard_lately, ..self.osc };
            crate::calcheck::push(crate::calcheck::Rec::Osc { t: crate::calcheck::now(), seen });
            self.osc = Default::default();
            self.osc_from = Some(now);
        }
    }

    fn show(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, time: f64) {
        let elapsed = crate::calcheck::guide_elapsed();
        let placed = elapsed.and(crate::calcheck::plane_placed());
        let plane = placed.map(|(p, _)| p);
        let head = elapsed.and_then(|_| {
            let mut poses = [vr::Pose::default(); MAX_DEVICES];
            steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
            poses[0].pose_is_valid.then_some(poses[0].device_to_absolute)
        });
        let clear = plane.map(|p| calcheck_guide::keep_clear_points(&p.frame, p.unit));
        self.guide.turn(overlay, presenter, elapsed, head, clear.as_ref().map(|c| &c[..]), time);
        if elapsed.is_none() {
            if self.looker.is_some() || self.eyes.is_some() {
                self.looker = None;
                self.eyes = None;
                self.fiducials.drop_all(overlay);
            }
            return;
        }
        self.fiducials.follow(overlay, plane.map(|p| (p.frame, p.unit)));
        if self.looker.is_none() {
            if let Ok(compositor) = steamvr.compositor() {
                self.looker = Some(crate::calcheck::diff::Looker::start(compositor.mirror_source(), steamvr.dxgi_adapter_index()));
            }
        }
        let eyes = *self.eyes.get_or_insert_with(|| {
            let sides = [vr::compositor::Eye::Left, vr::compositor::Eye::Right];
            (sides.map(|e| steamvr.eye_to_head(e)), sides.map(|e| crate::eye_mirror::Mirror::whole_eye(steamvr.projection_raw(e))))
        });
        if let Some(looker) = self.looker.as_ref() {
            let cover = self.guide.cover();
            let aim = placed.zip(head).map(|((p, at), head)| crate::calcheck::diff::Aim { frame: p.frame, unit: p.unit, eye_to_head: eyes.0, mirrors: eyes.1, guided: p.guided, head, cover, placed: at });
            looker.aim(aim);
        }
    }
}

struct Teardown<'a> {
    steamvr: &'a vr::Client,
    overlay: &'a vr::Overlay<'a>,
    backend: &'a Ctl,
    main: vr::OverlayHandle,
    /// The dashboard tab: the window's Home.
    tab: tab::Tab,
    walk: walk::WalkBoost,
    space: space_drag::SpaceDrag,
    /// Walking before VRChat has an instance: what it moved is the drag's, and goes back with it.
    home_walk: home_walk::HomeWalk,
    /// The trackers' line-up with the headset: dropped, they are back where their own system has them.
    lines: space_lines::SpaceLines,
    /// What asks for N4N0's menu, and whether the person is in an instance of VRChat's: outside one the menus are ours.
    asks: menu::MenuAsks,
    outside: outside::Outside,
    /// 3D worlds: the capture shown around the person or small before them, and its pane.
    worlds: worlds::Worlds,
    coverage: coverage::CoverageOverlayPanel,
    /// Quit everything's darkening and card (overlay/quit_veil.rs): taken down here on every exit, by SteamVR on any other.
    quit_veil: quit_veil::QuitVeil,
    /// VRChat being started: what is seen until it shows its own picture (overlay/launching.rs).
    launching: launching::LaunchingHost,
    /// Whether N4N0 listens, where the person looks (overlay/voice_chip.rs).
    voice_chip: voice_chip::VoiceChip,
    /// That a flow has it hear them all along (overlay/ear_mark.rs).
    ear_mark: ear_mark::EarMark,
    /// A space drag that moved nothing (overlay/space_chip.rs).
    space_chip: space_chip::SpaceChip,
    /// The floating panel, the watch and their lasers (none when SteamVR would not make their overlays).
    floating: Option<floating::Floating>,
    /// The panels around VRChat's menus (none when SteamVR would not make their overlays).
    orbit: Option<orbit::vr::OrbitVr>,
    /// The FPS booster: its frame logger, and what it changed in SteamVR.
    booster: booster::Host,
    /// Live translation's overlays and reading thread (overlay/translate.rs): nothing runs while it is off.
    translate: translate::TranslateHost,
    /// QR codes marked in the view (overlay/codes.rs): nothing runs while it is off.
    codes: codes::CodesHost,
    /// The avatar worn before VRChat runs (overlay/worn): nothing of it while it is not.
    worn: worn::WornHost,
    /// The New Year's thanks, said once (overlay/new_year_thanks.rs).
    thanks: new_year_thanks::ThanksHost,
    /// Its trackers' marks while they are lined up.
    lining_up: worn::lining_up::LiningUp,
    /// The trackers where they are thought to be, while that is measured.
    space_live: space_live::SpaceLive,
    /// SteamVR's server ended without a quit: nothing is restored through it, as nothing can be read from it.
    steamvr_gone: bool,
}

impl Drop for Teardown<'_> {
    fn drop(&mut self) {
        use crate::ipc::{leaving_at, At};
        leaving_at(At::PlaySpace);
        self.tab.hidden(self.backend);
        // Always: the menu may have closed on this turn's effects after its state was reported, unheard yet.
        self.backend.n4n0(N4n0Command::MenuState { open: false, dictation: false, keyboard: false, called: false });
        if !self.steamvr_gone {
            if let Ok(mut play) = self.steamvr.chaperone_setup() {
                self.space.end(&mut play);
                self.walk.restore_owned(&mut play);
            }
        }
        self.walk.stop();
        self.quit_veil.destroy(self.overlay);
        self.launching.destroy(self.overlay);
        // A worker stuck in a call into a SteamVR that hangs must not hold up the rest: the process ends without unloading SteamVR's
        // client under that call. The journal, written to survive a kill, keeps what is owed, and SteamVR takes the overlays down itself.
        leaving_at(At::Booster);
        if !self.booster.teardown(self.steamvr_gone) {
            std::process::exit(if self.steamvr_gone { EXIT_STEAMVR_GONE } else { 0 });
        }
        // What is the person's is back. The overlays and their threads (one may be in the middle of reading a picture) go with the
        // process if they take long: they held a Quit for 3 s (59920).
        crate::ipc::saved();
        leaving_at(At::Overlays);
        // Its thread may hang in the graphics driver: it is told first, and waited for last. (It was waited for before the watch and the panels were
        // let go of, the process was ended meanwhile, the driver kept it for 47 s, and the overlay that started next had none of them: 2026-12-30.)
        self.worn.leaves();
        self.worlds.destroy(self.overlay);
        self.coverage.destroy(self.overlay);
        self.voice_chip.destroy(self.overlay);
        self.ear_mark.destroy(self.overlay);
        self.space_chip.destroy(self.overlay);
        self.translate.destroy(self.overlay);
        self.codes.destroy(self.overlay);
        self.thanks.destroy();
        self.lining_up.destroy(self.overlay);
        self.space_live.destroy(self.overlay);
        if let Some(f) = &mut self.floating {
            f.destroy(self.overlay);
        }
        if let Some(o) = &mut self.orbit {
            o.destroy(self.overlay);
        }
        let _ = self.overlay.destroy(self.main);
        self.worn.destroy(self.overlay);
        leaving_at(At::Threads);
    }
}

/// A look at a Mac's headset: Home gives way to a start in VR, whose words the engine shows until the game's pictures come; and an overlay it does not show is said, once.
#[cfg(target_os = "macos")]
fn headset_turn(snap: &crate::state::Snapshot, said: &mut Option<(String, u32)>) {
    if HEADSET.get().is_none() {
        return;
    }
    vr::headset::game_comes(vr::headset::game() != Some(true) && headset::game_has_it(snap, 0));
    let refused = vr::headset::refused();
    if refused != *said {
        if let Some((key, why)) = &refused {
            vr_log::line(&format!("the headset does not show {key}: {why}")); // i18n: not shown (a log's line)
        }
        *said = refused;
    }
}

fn session(args: &[String]) -> anyhow::Result<Ended> {
    let endpoint = Endpoint::from_args(args).context("--overlay needs --service <port> <token>")?;
    #[cfg(target_os = "macos")]
    if let Some(memory) = args.iter().position(|a| a == headset::FILE).and_then(|at| args.get(at + 1)) {
        let _ = HEADSET.set(memory.clone());
    }
    use crate::ipc::{leaving_at, At};
    // (first of all: whatever is waited for below, a Quit is heard)
    crate::steamvr_start::hear_quit();
    leaving_at(At::SteamVr);
    let early = worn::before_steamvr();
    // SteamVR first: an overlay that finds it gone leaves before the app ever counts it connected.
    let Some(steamvr) = await_steamvr(args.iter().any(|a| a == EXPECTED))? else { return Ok(Ended::Retry) };
    orbiters_core::start_trace::stage("steamvr");
    // Before anything else: what an overlay that died left in SteamVR's settings comes back.
    if orbiters_core::here::HERE.steam_vr {
        leaving_at(At::Booster);
        booster::recover_first(&steamvr);
    }
    // The app quits meanwhile: what it had to put back is back, and SteamVR is let go of as this returns.
    if crate::steamvr_start::app_quits() {
        return Ok(Ended::Closed);
    }
    // Apart from the link to the service, which comes next: "linked" 2 s late could be either (59123).
    orbiters_core::start_trace::stage("restored");
    let server = Server::find();
    leaving_at(At::Link);
    let client = Client::connect(&endpoint, Role::Overlay)?;
    leaving_at(At::Loop);
    orbiters_core::start_trace::stage("linked");
    let backend: Ctl = Arc::new(Remote(client.clone()));
    let worn_ahead = worn::ahead(&steamvr, &backend.view(), early);
    crate::member::through(backend.clone());
    crate::usage::forward(backend.clone());
    // Fast walk starts off in every SteamVR session unless the person keeps it on (batch 1203): never found on by surprise.
    if backend.view().settings.walk_boost.off_at_start() {
        vr_log::line("fast walk: turned off as the overlay connects to SteamVR (not kept on)"); // i18n: not shown (a log's line)
        client.send(&crate::ipc::ToService::PatchSettings { patch: serde_json::json!({"walk_boost": {"enabled": false}}) });
    }
    let mut startup_attempt = Instant::now();
    let mut startup_seen = backend.view().settings.startup.clone();
    let mut settling = crate::backend::Settling::default();
    // SteamVR's own start-up list and switches, which nothing else has.
    let steamvr_itself = !cfg!(target_os = "macos");
    if let Some(startup) = steamvr_itself.then(|| crate::startup::reconcile(&steamvr, &startup_seen)).flatten() {
        client.send(&crate::ipc::ToService::PatchSettings { patch: serde_json::json!({"startup": startup}) });
    }
    // The headset SteamVR uses, recorded; SteamVR's startup switches chosen while it ran, told (batch 1216).
    let vr = backend.view().settings.vr_start.clone();
    // (This process knows one run of SteamVR: it ends with it.)
    const THIS_RUN: u32 = 0;
    let (headset, told) = if steamvr_itself { crate::vr_start::on_steamvr(&steamvr, THIS_RUN, &vr) } else { Default::default() };
    if headset.is_some() || !told.is_empty() {
        client.send(&crate::ipc::ToService::VrStartReport { headset, told });
    }
    // A background connection is known to SteamVR by its program's name, not as the application: the bindings it then
    // reads are that name's, an old save without the menus' buttons (0.3.5-dev.42 and dev.43: no menu ever opened in VR).
    if steamvr_itself {
        crate::startup::keep_known(&steamvr);
    }
    let identified = steamvr.is_application_installed(orbiters_update::STEAMVR_APP_KEY).then(|| steamvr.identify_application(orbiters_update::STEAMVR_APP_KEY));
    vr_log::line(&format!("SteamVR knows this overlay as {:?} (told it who it is: {identified:?})", steamvr.own_application_key())); // i18n: not shown (a log's line)
    let overlay = steamvr.overlay().context("SteamVR has no overlay interface")?; // i18n: not shown (the overlay process's own stderr, a log nobody reads in a window)
    let fail = |what: &'static str, code: i32| slots::failed(what, code);
    orbiters_core::start_trace::stage("told steamvr"); // i18n: not shown (the start trace)
    let (main, thumb) = overlay.create_dashboard(KEY, "Orbiters").map_err(|c| fail("dashboard tab: SteamVR overlay error", c))?; // i18n: not shown (an error text)
    overlay.set_width_in_meters(main, 2.0).map_err(|c| fail("width: SteamVR overlay error", c))?; // i18n: not shown (an error text)
    overlay.set_mouse_input(main).map_err(|c| fail("input: SteamVR overlay error", c))?; // i18n: not shown (an error text)
    overlay.set_mouse_scale(main, WIDTH as f32, HEIGHT as f32).map_err(|c| fail("mouse scale: SteamVR overlay error", c))?; // i18n: not shown (an error text)
    let _ = overlay.set_flag(main, vr::overlay_flag::ENABLE_CLICK_STABILIZATION, true);
    // Home scrolls: the laser's thumbstick or touchpad is its wheel.
    let _ = overlay.set_flag(main, vr::overlay_flag::SEND_VR_SMOOTH_SCROLL_EVENTS, true);

    // The tab's surface: made when the person opens the tab, dropped after `TAB_EVICT_AFTER` hidden.
    use tab::Surface as TabSurface;
    const TAB_EVICT_AFTER: Duration = Duration::from_secs(20);
    let mut tab_surface: Option<TabSurface> = None;
    let mut tab_hidden_since: Option<Instant> = None;
    let mut stall = Stalls::default();
    let mut mismatch_noted = MismatchNoted::default();
    // Live translation read an uncovered view as of the last turn: "Stop translating" shows at the top of the view (batch 1213).
    let mut translating_uncovered = false;
    // A menu of VRChat's, or ours round it, was up as of the last turn: the computer's screen gives way (batch 1237).
    let mut vrchat_menu_up = false;
    let mut input_log = vr_log::Every::default();
    // Whose stick VRChat does not get, while it moves in a 3D capture or flips captures (K-small-stick).
    let mut stick_take = actions::StickTake::default();
    // The pane beside a small 3D view (batch 1201 B): a hand whose laser is on it has its trigger taken from VRChat while it stays there, by
    // the panels' own rules (`orbit::block`), with the same watch should the loop hang with it taken.
    let mut pane_block = orbit::block::Block::default();
    let mut pane_stuck: Option<orbit::block::Stuck> = None;
    let mut world_motion = world_motion::WorldMotion::new();
    let mut room = room::Room::default();
    let mut presenter = Presenter::new(&steamvr);
    // What of the dashboard tab's picture SteamVR has taken: its laser's events are taken only while its picture is current.
    let mut tab_presented = crate::overlay::presented::Presented::default();
    // (The bar it stands in is SteamVR's.)
    if let Some(icon) = steamvr_itself.then(thumbnail).flatten() {
        presenter.show(&overlay, thumb, &icon, 128, 128);
    }
    let mut bindings = actions::BindingWatch::default();
    let mut remind_on_tab = false;
    orbiters_core::start_trace::stage("dashboard");
    let mut actions = actions::Actions::load(&steamvr);
    let mut walk = walk::WalkBoost::new(actions.walk);
    walk.set_driver(Box::new(walk::SmoothLink::default()));
    walk.set_frame(steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| *hz > 1.0).map(|hz| Duration::from_secs_f32(1.0 / hz)));
    let mut devices = crate::tracking::DeviceKindsWatch::default();
    // The devices whose models were read for the error reports: read again only when one came or went.
    let mut models_of = Vec::new();
    // Which required part could not be made is said in `vr-test.log`'s "overlay ended with an error" (OVERLAY-17).
    let worlds = worlds::Worlds::new(KEY);
    let coverage = coverage::CoverageOverlayPanel::new(&overlay).context("the coverage panel's overlay")?; // i18n: not shown (a log's line)
    // "Reveal" once every required part is made: a start that fails at one of them makes no sound (it played at every
    // retry, every 2 to 4 s, OVERLAY-17).
    let mut sounds = Sounds::start();
    // The floating panel is an addition: without its overlays the tab and the rest work as before.
    let floating = floating::Floating::new(&overlay, KEY).map_err(|e| log_warn!("floating panel unavailable: {e}", e = e)).ok();
    let orbit = orbit::vr::OrbitVr::new(&overlay, KEY, backend.clone()).map(|o| o.on_a_mac(cfg!(target_os = "macos"))).map_err(|e| log_warn!("panels around VRChat's menus unavailable: {e}", e = e)).ok();
    orbiters_core::start_trace::stage("menus");
    let boost = booster::Host::new(&steamvr);
    // Let go of right after it, and before the graphics and SteamVR's client.
    let _saved = crate::ipc::Saved;
    let mut t = Teardown { steamvr: &steamvr, overlay: &overlay, backend: &backend, main, tab: if cfg!(target_os = "macos") { tab::Tab::default().in_headset() } else { tab::Tab::default() }, walk, space: space_drag::SpaceDrag::default(), home_walk: Default::default(), lines: space_lines::SpaceLines::start(), asks: Default::default(), outside: Default::default(), worlds, coverage, quit_veil: quit_veil::QuitVeil::default(), launching: Default::default(), voice_chip: voice_chip::VoiceChip::default(), ear_mark: ear_mark::EarMark::default(), space_chip: space_chip::SpaceChip::default(), floating, orbit, booster: boost, translate: translate::TranslateHost::default(), codes: codes::CodesHost::default(), worn: worn_ahead, thanks: Default::default(), lining_up: Default::default(), space_live: Default::default(), steamvr_gone: false };
    // Orbiters' translation service is reached through the desktop service, which holds the account's credential.
    *translate::REMOTE.locked() = Some({
        let backend = backend.clone();
        Arc::new(move |batch: &orbiters_translate::provider::Batch| backend.translate(batch.clone()).map_err(Into::into))
    });
    let mut frames = frames::FrameSampler::new(&steamvr);
    let mut frame_news = frame_news::FrameNews::default();
    let mut pace = pace::Pace::default();
    // What of the touchpads and sticks goes to the avatar's input parameters.
    let mut pads = orbiters_n4n0::input::Pacer::default();

    orbiters_core::start_trace::done("overlay", "first turn"); // i18n: not shown (the start trace)
    let started = Instant::now();
    // The watch and the panels round VRChat's menus, where SteamVR refused them as this began.
    let mut panels_again = slots::Again::default();
    let mut events: Vec<Event> = Vec::new();
    let mut shown = None::<Arc<crate::state::Snapshot>>;
    let mut next_frame: Option<Instant> = Some(Instant::now());
    let mut last_frame: Option<Instant> = None;
    // Whether the tab showed last turn.
    let mut was_visible = false;
    // When the service last saw SteamVR's server; VRChat's part of the compositor, read ten times a second.
    let mut steamvr_seen = Instant::now();
    let mut vrchat_scene = false;
    // VRChat has SteamVR's scene and shows its own picture, in a world or on its way to one.
    let mut vrchat_shows = false;
    let mut vrchat_read: Option<Instant> = None;
    // Whether someone wears the headset, read every second and told when it changes.
    let mut worn: Option<bool> = None;
    let mut worn_read: Option<Instant> = None;
    // Where the person stands, as last said to the log (with their avatar worn here: asked for, there).
    let mut place_noted: Option<(outside::Place, bool, bool)> = None;
    // A frame of the headset, the longest wait for the compositor's next one (its advice).
    let frame_ms = steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| *hz > 1.0).map_or(11, |hz| (1000.0 / hz).ceil() as u32).clamp(4, 50);
    // The performance self-check: what each part of the turn costs, sent to the service every ten seconds (`perf`).
    // Read again every few seconds (batch 1208, verification L5): a headset's rate changes with its settings (72, 90, 120 Hz), and
    // the Live view's headset line is drawn from it, never from a guess.
    let mut refresh_hz = crate::perf::live::display_rate(steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY));
    let mut refresh_read = Instant::now();
    let mut meter = crate::perf::TurnMeter::new("overlay", Instant::now());
    meter.headset(steamvr.string_property(0, vr::prop::MODEL_NUMBER));
    #[cfg(windows)]
    let vr_timer = orbit::pacing::HighResTimer::new();
    let mut vr_pacer = orbit::pacing::ScrollPacer::new(refresh_hz.unwrap_or(90.0));
    #[cfg(windows)]
    let watch = stall::watch();
    crate::flight::start("overlay", format!("display rate {refresh_hz:?} Hz")); // i18n: not shown (flight recorder)
    let mut flight_modes = (false, false);
    let read_controllers = |vr: &vr::Client| [vr.controller_index(vr::ControllerRole::LeftHand), vr.controller_index(vr::ControllerRole::RightHand)];
    let mut controllers = read_controllers(&steamvr);
    let mut controllers_read = Instant::now();
    // The calibration check (`calcheck`): idle (one atomic load a turn) until its switch is turned on.
    let mut calcheck = CalcheckHost::default();
    // Settings' "3D picture timings" (batch 1229 M): one bool test a turn until its switch is turned on.
    let mut picture_timings = worlds::live_timings::LiveTimings::default();
    let mut call_counts = CallCounts::default();
    let mut quiet_gate = quiet::Gate::default();
    // What was asked of VR settings before this overlay is not done again.
    let mut space_turn = space_turn::SpaceTurn::new(&backend);
    #[cfg(target_os = "macos")]
    let mut headset_said = None;
    loop {
        let turn = Instant::now();
        #[cfg(windows)]
        watch.turn();
        let mut part = turn;
        let mut pane_seen = false;
        orbit::block::step("SteamVR's events"); // i18n: not shown (a log's word)
        t.worlds.view.input_turn(turn);
        if client.should_close() {
            vr_log::line(&format!("overlay: its link to the service ended: {}", client.ended_because().unwrap_or_else(|| "no reason given".into()))); // i18n: not shown (a log's line)
            crate::ipc::leaving_at(crate::ipc::At::Threads);
            return Ok(Ended::Closed);
        }
        while let Some(e) = steamvr.poll_event() {
            match e.event_type {
                vr::event::QUIT => {
                    // Everything put back, then SteamVR told this process is going.
                    drop(t);
                    steamvr.acknowledge_quit();
                    return Ok(Ended::SteamVrGone);
                }
                vr::event::TRACKED_DEVICE_ACTIVATED | vr::event::TRACKED_DEVICE_DEACTIVATED | vr::event::TRACKED_DEVICE_ROLE_CHANGED => {
                    devices.changed();
                    t.walk.devices_changed();
                    controllers = read_controllers(&steamvr);
                    controllers_read = turn;
                    if let Some(orbit)=t.orbit.as_mut() { orbit.invalidate_camera_tracking(); }
                }
                // Use both edges immediately. The one-second activity poll also covers missed events.
                kind @ (vr::event::TRACKED_DEVICE_USER_INTERACTION_STARTED | vr::event::TRACKED_DEVICE_USER_INTERACTION_ENDED) if e.device == 0 => {
                    let on = kind == vr::event::TRACKED_DEVICE_USER_INTERACTION_STARTED;
                    if worn != Some(on) {
                        worn = Some(on);
                        backend.headset(on);
                    }
                    worn_read = Some(Instant::now());
                }
                _ => {
                    // A recenter, room setup, another universe: walk boost ends its carry; its own previews' echoes
                    // change nothing.
                    if let Some(event) = walk::PlaySpaceEvent::from_event(&e) {
                        if let Some(orbit)=t.orbit.as_mut() { orbit.invalidate_camera_tracking(); }
                        t.walk.play_space_event(&steamvr, event);
                        if matches!(event, walk::PlaySpaceEvent::StandingReset | walk::PlaySpaceEvent::SeatedReset) { t.launching.recentred(); }
                        if let Ok(mut play) = steamvr.chaperone_setup() { t.space.play_space_event(&mut play, event); }
                    }
                }
            }
        }
        if controllers_read.elapsed() >= Duration::from_secs(2) {
            controllers = read_controllers(&steamvr);
            controllers_read = turn;
        }
        // Which device is which, for tracking smoothing's strengths: the service asks SteamVR nothing itself while this
        // overlay runs (its connections, every few seconds, disturbed this one's input and play space).
        if let Some(kinds) = devices.due(Instant::now(), |i| steamvr.device_class(i)) {
            if steamvr_itself && models_of != kinds {
                if let Some(models) = crate::vr_start::models(&steamvr) {
                    backend.vr_models(models);
                }
                models_of.clone_from(&kinds);
            }
            backend.steamvr_devices(kinds);
        }
        let dashboard = overlay.is_dashboard_visible();
        let visible = if dashboard || was_visible { overlay.is_visible(main) } else { false };
        // Laser-pointer input (SteamVR's mouse coordinates start at the bottom left) and SteamVR's keyboard for Home's fields.
        if dashboard || visible || was_visible {
            while let Some(e) = overlay.poll_event(main) {
                if t.tab.keyboard_mut().event(&e, &mut events) {
                    continue;
                }
                if !tab_presented.admits(e.event_type) {
                    continue;
                }
                if tab::laser(&e, &mut events) {
                    continue;
                }
                match e.event_type {
                    vr::event::FOCUS_LEAVE => let_go(&mut events),
                    vr::event::OVERLAY_SHOWN => {
                        // Shown again: a whole picture, should SteamVR have dropped the last one.
                        next_frame = Some(Instant::now());
                        if let Some(s) = tab_surface.as_mut() {
                            s.painter.invalidate();
                        }
                    }
                    _ => {}
                }
            }
        }
        if was_visible && !visible {
            // The dashboard closed mid-press: the press's end went with it, and what Home's page held lets go.
            let_go(&mut events);
            tab_hidden_since = Some(turn);
            if t.tab.hidden(&backend) {
                // Only the keyboard it opened: SteamVR's call closes whoever's is up.
                overlay.hide_keyboard();
            }
        }
        if visible {
            tab_hidden_since = None;
        } else if tab_surface.is_some() && tab_hidden_since.is_some_and(|at| turn.saturating_duration_since(at) >= TAB_EVICT_AFTER) {
            tab_surface = None;
            tab_hidden_since = None;
            t.tab.evict();
            tab_presented = Default::default();
            presenter.forget(main);
            presenter.trim();
        }
        remind_on_tab |= visible && !was_visible;
        was_visible = visible;
        // What Home's page watches on its threads (the music) looks only while the tab shows: no frame drawn would read as
        // a page at rest, still looked at (`pages::watch`).
        if let Some(s) = tab_surface.as_ref() {
            crate::pages::watch::follow_window_as(&s.ctx, Some(visible));
        }
        let snap = backend.view();
        sounds.countdown(snap.n4n0.photo_countdown);
        // What is pressed this turn was pressed on pictures of the member shown before it.
        backend.shown(settling.turn(snap.n4n0.account_epoch, Instant::now()), orbiters_n4n0::Surface::Overlay);
        // (A new choice at once, and one SteamVR did not take a few times more.)
        let pending = &snap.settings.vr_start.steamvr_pending;
        if steamvr_itself && crate::vr_start::switches_due(THIS_RUN, pending) {
            let told = crate::vr_start::on_steamvr_switches(&steamvr, THIS_RUN, pending);
            if !told.is_empty() {
                client.send(&crate::ipc::ToService::VrStartReport { headset: None, told });
            }
        }
        // The runtime can accept our connection before its applications service is ready.
        if steamvr_itself && (snap.settings.startup != startup_seen || (startup_seen.steamvr_pending && startup_attempt.elapsed() >= Duration::from_secs(30))) {
            startup_attempt = Instant::now();
            startup_seen = snap.settings.startup.clone();
            if let Some(startup) = crate::startup::reconcile(&steamvr, &startup_seen) {
                client.send(&crate::ipc::ToService::PatchSettings { patch: serde_json::json!({"startup": startup}) });
            }
        }
        // The language the settings ask for, for the dashboard tab too, whether or not the menus around VRChat are on.
        crate::language::follow(&snap.settings);
        orbit::ground::follow_settings(&snap.settings);
        // The VR motion recorder writes only while its Settings switch is on (off by default), and stops at once when it goes off.
        crate::flight::set_wanted(snap.settings.flight_recorder);
        // The calibration check follows its switch; it ends by itself after two minutes and turns the switch off, saying its file.
        calcheck.follow(&snap, &backend, &steamvr);
        #[cfg(target_os = "macos")]
        headset_turn(&snap, &mut headset_said);
        // SteamVR's server can end without a quit event: its process is watched here, and by the service.
        if snap.steamvr.running {
            steamvr_seen = Instant::now();
        }
        if server.ended() || steamvr_seen.elapsed() > STEAMVR_GONE_AFTER {
            t.steamvr_gone = true;
            return Ok(Ended::SteamVrGone);
        }
        let now = started.elapsed().as_secs_f64();
        // What the recording has covered, on a hand (never in VRChat's camera: overlay/coverage.rs).
        t.coverage.update(&overlay, &steamvr, &mut presenter, &snap, now);
        // Quit everything: the view darkened with what goes on, until it is over (overlay/quit_veil.rs); either hand's menu button
        // cancels it while it can be. Skip SteamVR input polling when no quit is active.
        if snap.quit_all.state.under_way() || !t.quit_veil.is_idle() {
            let menu_held = actions.orbit_menu_buttons(&steamvr).map(|(held, _)| held);
            t.quit_veil.update(&overlay, &mut presenter, &snap.quit_all, menu_held, &backend, now);
        }
        // N4N0 listening or thinking, at a glance (overlay/voice_chip.rs).
        t.voice_chip.update(&overlay, &mut presenter, &snap, now);
        t.ear_mark.update(&overlay, &mut presenter, &snap);
        t.space_chip.update(&overlay, &mut presenter, t.space.says(Instant::now()), now);
        // VRChat has the scene (not a loading screen): its frames count, and walking may be boosted.
        if vrchat_read.is_none_or(|r| r.elapsed() >= Duration::from_millis(100)) {
            vrchat_read = Some(Instant::now());
            let compositor = steamvr.compositor().ok();
            // (On a Mac the game is the engine's, and the only one its headset ever shows.)
            #[cfg(target_os = "macos")]
            let has_scene = |c: &vr::compositor::Compositor| c.scene_focus_process() != 0;
            #[cfg(not(target_os = "macos"))]
            let has_scene = |c: &vr::compositor::Compositor| snap.vrchat.pid.is_some_and(|pid| c.scene_focus_process() == pid);
            vrchat_shows = compositor.as_ref().is_some_and(|c| has_scene(c) && !c.is_scene_loading());
            vrchat_scene = vrchat_shows && snap.vrchat.world.in_world;
        }
        // From the press on Play until VRChat shows its own picture (overlay/launching.rs).
        let taken = t.worlds.view.active();
        let menu = t.orbit.as_ref().is_some_and(|o| o.menu_is_open());
        t.launching.update(&overlay, &steamvr, &mut presenter, &snap, vrchat_shows, menu, taken, Instant::now());
        if t.launching.takes_the_room() {
            if let Some(orbit) = t.orbit.as_mut() {
                orbit.make_room();
            }
        }
        if worn_read.is_none_or(|r| r.elapsed() >= Duration::from_secs(1)) {
            worn_read = Some(Instant::now());
            let activity = steamvr.activity(0);
            if activity != vr::Activity::Unknown && worn != Some(activity.in_use()) {
                worn = Some(activity.in_use());
                backend.headset(activity.in_use());
            }
        }
        // VRChat's frame times also pace N4N0's projected screen (the owner's steps follow the frame rate).
        // Read whatever the settings say: the FPS booster's logger runs at every level, Off included.
        meter.add(crate::perf::Part::SteamVr, part);
        part = Instant::now();
        let chunk = frames.update(&steamvr, vrchat_scene);
        frame_news.set(
            vrchat_scene && menu::on_avatar_screen(&snap) && snap.n4n0.screen_open,
            || Some(steamvr.compositor().ok()?.mirror_source()),
            || {
                let backend = backend.clone();
                Box::new(move |index| backend.frame_drawn(index))
            },
        );
        if refresh_read.elapsed() >= Duration::from_secs(5) {
            refresh_read = Instant::now();
            // A failed read is no rate (never the last one kept): no headset line is drawn from it (re-check of batch 1208, L5).
            refresh_hz = crate::perf::live::display_rate(steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY));
        }
        meter.frames(frames.fresh(), refresh_hz);
        if let Some(second) = pace.turn(snap.senses.frames && vrchat_scene, frames.fresh(), Instant::now()) {
            backend.pace(Some(second));
        }
        if snap.settings.world_performance || snap.settings.n4n0.enabled {
            if let Some(chunk) = chunk {
                backend.frames(chunk);
            }
        }
        if orbiters_core::here::HERE.steam_vr {
            let panel_3d = t.worlds.view.active();
            t.booster.update(&steamvr, &backend, &snap, frames.fresh(), vrchat_scene, dashboard, panel_3d);
        }
        let world = &snap.vrchat.world;
        let place = if snap.settings.walk_boost.enabled || t.walk.has_active_state() {
            world.world_id.as_deref().zip(world.instance.as_deref()).filter(|_| snap.vrchat.running).map(|(world, instance)| format!("{world}:{instance}"))
        } else {
            None
        };
        // Every action set at once, then what reads them; a failed read leaves the last frame's states, not to be
        // taken for new ones (a press counted twice, a stick still pushed).
        meter.add(crate::perf::Part::Frames, part);
        part = Instant::now();
        orbit::block::step("actions and walking"); // i18n: not shown (a log's word)
        let held = actions.triggers();
        actions.recover(&steamvr);
        let input_read = actions.update(&steamvr);
        if bindings.check(&steamvr, &actions, dashboard, snap.settings.n4n0.menu.button, snap.settings.orbit.any_in_vr()) {
            if let Some(unavailable) = bindings.warning {
                client.send(&crate::ipc::ToService::ControllerWarning { unavailable });
            }
        }
        t.walk.actions = actions.walk;
        if std::mem::take(&mut actions.reset_buttons) {
            if let Some(orbit) = &mut t.orbit { orbit.input_reconnected(); }
            for (hand, down) in held.into_iter().enumerate() {
                if down && snap.settings.n4n0.enabled {
                    backend.n4n0(N4n0Command::Trigger { right: hand == 1, down: false });
                }
            }
        }
        let moment = walk::Moment {
            settings: &snap.settings.walk_boost,
            walking_allowed: vrchat_scene && !dashboard,
            place: place.as_deref(),
            game_running: snap.vrchat.running,
            spawn_started: world.spawn_started,
            in_world: world.in_world,
            arrived: world.arrived,
            held: false,
            away: snap.n4n0.afk,
            // VRChat's InStation, Seated and VelocityMagnitude tell whether it walks the avatar; without them (VRChat
            // not talking to Orbiters, or not lately) a sustained unknown state stops and requires stick release.
            motion: snap
                .vrchat
                .motion
                .filter(|_| snap.vrchat.running && snap.osc.receiving)
                .map(|m| walk::Motion { in_station: m.in_station || m.seated, speed: if m.speed_at_ms.is_some() { m.speed } else { f32::NAN }, speed_at_ms: m.speed_at_ms }),
            input_read,
        };
        meter.add(crate::perf::Part::SteamVr, part);
        part = Instant::now();
        // Outside an instance the stick that walks in VRChat walks through SteamVR's play space; that is taken back before fast walk's turn.
        let walking = {
            // The hand that walks, and the one that turns.
            let hands = t.home_walk.hands(&snap.settings.walk_boost);
            let read = actions.walk.filter(|_| t.home_walk.listens() && input_read);
            let sticks = hands.map(|hand| {
                let walk = read.as_ref()?;
                let stick = steamvr.input().ok()?.analog(if hand == 0 { walk.left } else { walk.right }).ok()?;
                stick.active.then_some([stick.x, stick.y])
            });
            let blocked = dashboard
                || t.worn.mirror_held()
                || snap.quit_all.state.under_way()
                || t.worlds.small_showing()
                || t.lines.measuring()
                || t.orbit.as_ref().is_some_and(|o| o.holds_the_person());
            let frame = refresh_hz.filter(|hz| *hz > 1.0).map(|hz| Duration::from_secs_f32(1.0 / hz));
            let taken = actions.sticks_taken();
            t.home_walk.update(&steamvr, &snap, &mut t.space, worn, hands.map(|hand| blocked || taken[hand]), sticks, frame)
        };
        t.walk.update(&steamvr, &moment);
        if let Some(path) = t.walk.path_changed() {
            backend.walk_path(path);
        }
        if std::mem::take(&mut space_turn.walk_back) {
            t.walk.back_to_my_place(&steamvr);
        }
        if let Some(left) = t.walk.left_changed(&snap.settings.walk_boost) {
            backend.walk_left(left);
        }
        let dragging = space_turn.turn(&steamvr, &backend, &snap, &mut actions, &mut t.space, &mut t.lines, dashboard, controllers, [dashboard; 2], input_read);
        // Where that leaves the person's room: what stands by them goes with it.
        room.turn(&steamvr, t.walk.driven_by(), t.walk.sets_off());
        if let Some(orbit) = t.orbit.as_mut() {
            orbit.room_is(room);
        }
        t.translate.room_is(room);
        meter.add(crate::perf::Part::Walk, part);
        part = Instant::now();
        // The triggers press where the index fingers point on N4N0's screen (N4N0 reads them only while its menu is open
        // there): each change goes, nothing else. The floating panel reads them held (read whether N4N0 is on or not).
        if input_read {
            let changes = actions.presses(&steamvr);
            if snap.settings.n4n0.enabled {
                for (hand, change) in changes.into_iter().enumerate() {
                    if let Some(down) = change {
                        backend.n4n0(N4n0Command::Trigger { right: hand == 1, down });
                    }
                }
            }
        }
        // The touchpads and sticks reach the avatar's N4N0 input parameters (contracts `Docs/n4n0-input.md`), paced; turned
        // off (or VRChat gone), they go back to rest once. Nor are they read for an avatar that lists none of those parameters
        // (`input_params`): nothing of them could reach it, and they were 14 of a turn's 27 calls to SteamVR (batch 1230 idle).
        let pads_wanted = pads_reach_avatar(&snap);
        // The touchpads and sticks as this turn's read has them (fourteen actions asked of SteamVR): read once, for the
        // avatar's parameters here, for the menus around VRChat's (walking closes the Quick Menu, a stick scrolls a
        // sheet) and for a held capture or the turning stick below, which each read them again.
        let mut pads_now: Option<Option<orbiters_n4n0::input::Pads>> = None;
        // Whether `pads_now` is a whole read, or the sticks alone (`Actions::sticks`, two actions asked of SteamVR): what all but the
        // avatar's pads and the small 3D view read (batch 1230 idle).
        let mut pads_full = false;
        // What VRChat said of how the player moves since the last turn, for all that follows its world (the 3D view, live translation).
        let locomotion = backend.take_locomotion();
        let paced = match (pads_wanted, input_read) {
            (true, true) => {
                pads_full = true;
                (*pads_now.insert(actions.pads(&steamvr))).and_then(|read| pads.step(Instant::now(), read))
            }
            _ => pads.stop(),
        };
        if let Some(state) = paced {
            backend.n4n0(N4n0Command::Input { pads: state });
        }
        let button = input_read && actions.menu_pressed(&steamvr);
        // The menu mismatch buttons' switch, and what VRChat and SteamVR say that the menus' rules hang on.
        crate::mismatch::set_on(crate::mismatch::switches(&snap.settings).buttons);
        crate::mismatch::note_change("vr: VRChat shows a scene, SteamVR's dashboard is up", &mut mismatch_noted.scene, (vrchat_scene, dashboard)); // i18n: not shown (a menu mismatch report's line)
        crate::mismatch::note_change("vrchat: OSC receiving, in a station or seated", &mut mismatch_noted.osc, (snap.osc.receiving, snap.vrchat.motion.map(|m| (m.in_station, m.seated)))); // i18n: not shown (a menu mismatch report's line)
        let mut mismatch_pressed = None;
        let since_vsync = steamvr.time_since_vsync();
        let since_vsync_read = Instant::now();
        if crate::calcheck::on() {
            let since = since_vsync.unwrap_or(0.0);
            let horizon = (frame_ms as f32 / 1000.0 - since).clamp(0.0, 0.05);
            calcheck.sampler.turn(&mut &steamvr, since, horizon, refresh_hz.unwrap_or(0.0));
        }
        // The floating panel and the watch, used with the controllers' own lasers beside VRChat (overlay/floating): first, so that the watch
        // opens the menu now.
        meter.add(crate::perf::Part::SteamVr, part);
        part = Instant::now();
        orbit::block::step("the watch and the lasers"); // i18n: not shown (a log's word)
        let mut watch = false;
        let mut screen_hands = [false; 2];
        if (t.floating.is_none() || t.orbit.is_none()) && panels_again.due(turn) {
            // The process before this one may have had them still (KEY_IN_USE, `slots`): nobody is to be without for the rest of the session.
            if t.floating.is_none() {
                t.floating = floating::Floating::new(&overlay, KEY).ok();
                if t.floating.is_some() {
                    log_info!("floating panel: made after all"); // i18n: not shown (the log)
                }
            }
            if t.orbit.is_none() {
                t.orbit = orbit::vr::OrbitVr::new(&overlay, KEY, backend.clone()).map(|o| o.on_a_mac(cfg!(target_os = "macos"))).ok();
                if t.orbit.is_some() {
                    log_info!("panels around VRChat's menus: made after all"); // i18n: not shown (the log)
                }
            }
        }
        if let Some(floating) = t.floating.as_mut() {
            let menu_open = t.orbit.as_ref().is_some_and(|o| o.stands_open()) || (menu::on_avatar_screen(&snap) && snap.n4n0.screen_open);
            let cx = floating::Cx {
                overlay: &overlay,
                steamvr: &steamvr,
                presenter: &mut presenter,
                snap: &snap,
                backend: &backend,
                actions: &actions,
                input_read,
                dashboard,
                menu_open,
                translating: translating_uncovered,
                vrchat_menu: vrchat_menu_up,
                in_game: vrchat_scene,
                worn: worn != Some(false),
                codes: t.codes.targets(),
                launching: t.launching.card(),
                controllers,
                since_vsync,
                fingers_away: [0, 1].map(|h| t.orbit.as_ref().is_some_and(|o| o.finger_here(h))),
            };
            let turn = floating.update(cx);
            if turn.stop_translating {
                vr_log::line("stop translating pressed: live translation off"); // i18n: not shown (a log's line)
                if let Some(patch) = crate::footprint_view::TurnOff::Translation.patch() {
                    backend.patch_settings(patch);
                }
            }
            if turn.clicked {
                sounds.click();
            }
            if let Some(part) = turn.launching {
                t.launching.pressed(part, &backend, Instant::now());
            }
            // A QR code marked in the view: pressed, its page opens; pointed at, that page's engine is made ready.
            t.codes.point(turn.code_pointed);
            if let Some(orbit) = t.orbit.as_mut() {
                orbit.page_ahead(turn.code_pointed.is_some(), &snap);
                if let Some(url) = turn.code_pressed.and_then(|mark| t.codes.link(mark)) {
                    vr_log::line("codes in view: one pressed, its page opens"); // i18n: not shown (a log's line)
                    orbit.open_page_from_view(&url);
                }
            }
            watch = turn.toggle_menu;
            screen_hands = turn.screen_hands;
            let (triggers, grips) = floating.screen_block();
            actions.set_desk_block(triggers, grips);
            mismatch_pressed = turn.mismatch;
            // "Share with friends…" on a 3D picture's card: the menu opens on its friends to choose (batch 1201 B round 2).
            if let Some(key) = turn.share_friends.clone() {
                t.worlds.ask_share(std::path::PathBuf::from(key));
            }
            if let Some(user_id) = turn.open_social.clone() {
                backend.show_page(&format!("social-user:{user_id}")); // i18n: not shown (route id)
            }
        }
        // In the VR sandbox only (a debug build it started): a press of the strip asked for by a file, for making reports of known cases.
        if mismatch_pressed.is_none() && crate::steamvr_start::sandbox_test_app() {
            if let Some(file) = std::env::var_os("ORBITERS_SANDBOX_LOGS").map(|d| std::path::PathBuf::from(d).join("mismatch-press.txt")).filter(|f| f.is_file()) {
                let asked = std::fs::read_to_string(&file).unwrap_or_default();
                let _ = std::fs::remove_file(&file);
                mismatch_pressed = crate::mismatch::Kind::from_key(asked.trim());
                vr_log::line(&format!("mismatch: the sandbox asked for a press: {asked:?}")); // i18n: not shown (a log's line)
            }
        }
        // The 3D view found SteamVR's overlay slots all taken (Enzo's overlay apps hold many of its 128): the parts around VRChat's menus that
        // are not up give theirs back (they are made again when they next show), and the view tries once more.
        if t.worlds.view.wants_room() {
            let freed = t.orbit.as_mut().map_or(0, |orbit| orbit.give_back_hidden(&overlay, &mut presenter));
            vr_log::line(&format!("3D view: SteamVR had no overlay slot left; {freed} hidden parts gave theirs back, trying again")); // i18n: not shown (a log's line)
            t.worlds.view.room_made(&overlay, &steamvr);
        }
        meter.add(crate::perf::Part::Floating, part);
        part = Instant::now();
        // Whether a menu of ours is up (live translation does not read what is under one).
        let mut menus_up = false;
        let mut before_mirror = Vec::new();
        let mut camera_only = false;
        let mut in_vrchat = true;
        // A page painter that panicked too often ends the session, through the teardown (verify2: it exited the process itself).
        if t.orbit.as_ref().is_some_and(|o| o.painter_failed()) {
            anyhow::bail!("the page painter panicked three times in ten seconds"); // i18n: not shown (a log's line)
        }
        // VRChat's world moving through the play space (the sticks, VRChat's speeds, jumps): a 3D capture stays where it is in it
        // (`world_motion`). It moves with a menu up too: a capture shown from these menus goes when they close, so holding it still then
        // meant it never followed at all. A stick taken from VRChat (on the capture, its carousel) moves nothing of VRChat's.
        {
            let capture = snap.settings.orbit.immersive_turn && t.worlds.view.active();
            let player = t.orbit.as_ref().is_some_and(|o| o.player_following());
            let following = capture || player;
            // The marks on codes in the view stay in the world too.
            let codes = t.codes.running();
            let reads = following || codes || world_motion.recording();
            let read = if reads { *pads_now.get_or_insert_with(|| actions.sticks(&steamvr)) } else { None };
            let taken = actions.sticks_taken();
            let sticks: [[f32; 2]; 2] = std::array::from_fn(|h| read.as_ref().filter(|_| !taken[h]).map_or([0.0; 2], |p| [p.sticks[h].x, p.sticks[h].y]));
            let mut head = [Pose::default(); MAX_DEVICES];
            if reads {
                steamvr.poses(vr::Universe::Standing, &mut head);
            }
            let walk_hand = if snap.settings.walk_boost.hand == orbiters_core::settings::Hand::Left { 0 } else { 1 };
            let grips = if reads { actions.grabs(&steamvr) } else { [false; 2] };
            let moved = world_motion.turn(&backend, world_motion::Turn { following, player, translating: t.translate.running(), codes, head: head[0].pose_is_valid.then_some(head[0].device_to_absolute.m), sticks, walk_hand, dashboard, grips, locomotion: &locomotion });
            if let Some(orbit) = t.orbit.as_mut().filter(|_| player) {
                orbit.player_motion(Instant::now(), vr::Matrix34 { m: world_motion.tracking() });
            }
            if capture {
                t.worlds.view.world_moved(moved.map(|m| vr::Matrix34 { m }).as_ref());
                let every = if moved.is_some() { Duration::from_millis(250) } else { Duration::from_secs(2) };
                if input_log.due(every) {
                    vr_log::line(&format!("world motion: read {} sticks {sticks:?} moved {moved:?} menus up {menus_up}", read.is_some())); // i18n: not shown (a log's line)
                }
            }
        }
        // The panels around VRChat's menus, and whose trigger VRChat does not get from the next read on.
        if let Some(orbit) = t.orbit.as_mut() {
            let since = since_vsync.unwrap_or(0.0);
            let frame = frame_ms as f32 / 1000.0;
            orbit.headset(worn != Some(false));
            // Its menus are ours while the person is in no instance of VRChat's, their avatar worn here or not.
            let place = t.outside.turn(&steamvr, &snap, worn, Instant::now());
            let before = (place != outside::Place::VrChat).then(|| {
                let calibration = t.worn.calibration();
                orbit::before::Worn { avatar: t.worn.active(), mirror: t.worn.mirror_open(), trackers: t.worn.active() && !calibration.trackers.is_empty(), calibrating: calibration.known == orbiters_character::wear::Known::Calibrating }
            });
            let noted = (place, before.is_some_and(|b| b.avatar), t.worn.stands());
            if place_noted.replace(noted) != Some(noted) {
                vr_log::line(&format!("menus: {}", place.words(noted.1, noted.2))); // i18n: not shown (a log's line)
            }
            in_vrchat = place == outside::Place::VrChat;
            let cx = orbit::vr::Cx {
                overlay: &overlay,
                steamvr: &steamvr,
                presenter: &mut presenter,
                snap: &snap,
                backend: &backend,
                actions: &mut actions,
                input_read,
                pads: &mut pads_now,
                dashboard,
                in_game: vrchat_scene,
                before,
                elsewhere: place == outside::Place::Elsewhere,
                mirror: t.worn.mirror_at(),
                frame,
                game_frame: frames.game_frame(),
                world_status: t.worlds.view_status(),
                prediction: (frame - since).clamp(0.0, 0.05),
                vsync: since_vsync.filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| since_vsync_read.checked_sub(std::time::Duration::from_secs_f32(s))),
            };
            orbit::block::step("the panels round VRChat's menus"); // i18n: not shown (a log's word)
            let began = Instant::now();
            let turn = orbit.update(cx);
            stall.note(began.elapsed(), || orbit.doing());
            if let Some(paint_took) = turn.sheet_presented {
                meter.presented(Instant::now(), paint_took);
            }
            let (passes, drawn) = orbit.take_drawn();
            // Up: an overlay of ours SteamVR shows, not VRChat's menu (which `menus_up` has for the captures' sake).
            meter.drawn(passes, drawn, orbit.ours_up());
            if turn.clicked {
                sounds.click();
            }
            for ask in turn.asks {
                match ask {
                    orbit::before::Ask::Mirror(open) => t.worn.mirror(open),
                    orbit::before::Ask::Calibrate => {
                        // They stand for the avatar now and shake no tracker: a shake that went on would take their steps for one.
                        t.lines.end_shaking();
                        t.worn.start_calibrating();
                    }
                    orbit::before::Ask::Done => t.worn.finish_calibrating(),
                    orbit::before::Ask::Leave => t.worn.cancel_calibrating(),
                }
            }
            crate::mismatch::note_change("decide: ours up around VRChat's menus", &mut mismatch_noted.ours, turn.menus_up.len()); // i18n: not shown (a menu mismatch report's line)
            t.worlds.from_elsewhere(turn.worlds);
            t.worlds.small_place(turn.small_place);
            t.worlds.small_opening(turn.small_opening);
            orbit::block::step("after the panels: sticks and the small 3D view"); // i18n: not shown (a log's word)
            let menu_up = !turn.menus_up.is_empty();
            menus_up = menu_up;
            camera_only = turn.camera_only;
            let menu_hand = turn.menu_hand;
            if t.worn.mirror_open() {
                before_mirror = turn.menus_up.iter().map(|m| floating::space::Quad { transform: m.place, width: m.width, height: m.height }).collect();
            }
            t.worlds.menus_up(turn.menus_up);
            // Whose stick is taken from VRChat from the next read on: a hand pointing at the capture or its panel's carousel, and both while a hand holds the
            // capture (one zooms, the other moves in it). The rules are the trigger's: `actions::StickTake`.
            // Skip the 14-call `actions.pads(&steamvr)` IPC read when nothing wants a stick and none is currently taken.
            {
                let held = t.worlds.view.small_now().is_some_and(|s| s.held());
                let wants: [bool; 2] = std::array::from_fn(|h| turn.stick_spots[h].is_some() || held || screen_hands[h] || turn.wheel_thumb == Some(h));
                let before = stick_take.taken();
                if wants != [false, false] || before != [false, false] {
                    let read = *pads_now.get_or_insert_with(|| actions.sticks(&steamvr));
                    let pushed = read.as_ref().map_or([0.0; 2], |pads| pads.sticks.map(|s| s.x.hypot(s.y)));
                    // A read that failed lets every stick go: nothing could say when to give one back.
                    let taken = stick_take.step(wants, pushed, input_read);
                    actions.set_sticks_taken(taken);
                    if taken != before {
                        vr_log::line(&format!("sticks taken from VRChat {taken:?} (were {before:?}): spots {:?} held {held} pushed {pushed:?}", turn.stick_spots)); // i18n: not shown (a log's line)
                    }
                }
            }
            if t.worlds.small_showing() {
                // Its touchpads too: a whole read, unless this turn's was one.
                let read = match pads_now.filter(|_| pads_full) {
                    Some(read) => read,
                    None => *pads_now.insert(actions.pads(&steamvr)),
                };
                let sticks = read.as_ref().map_or([0.0; 2], |pads| [pads.sticks[0].y, pads.sticks[1].y]);
                // What moves what shows, for the hand holding it: a touchpad where there is one, else the other hand's stick. SteamVR's profile for Enzo's controllers has only a button at the
                // thumb rest (`trackpad` is an invalid input on them), so no thumb position ever comes.
                let moves = read.as_ref().map_or([[0.0; 2]; 2], |pads| [0, 1].map(|h| if pads.touchpads[h].touch { [pads.touchpads[h].x, pads.touchpads[h].y] } else { [pads.sticks[1 - h].x, pads.sticks[1 - h].y] }));
                let lasers = actions.lasers(&steamvr, 0.0);
                // The hand holding the menu closes on it without meaning to take what lies in its hole.
                let mut grabs = actions.grabs(&steamvr);
                if let Some(hand) = menu_hand {
                    grabs[hand] = false;
                }
                // A laser on it where it lies: that hand's stick moves in it (its stick is taken from VRChat meanwhile, above).
                let pointing = (0..2).find(|&h| turn.stick_spots[h] == Some(worlds::panel::StickSpot::InCapture));
                let pointed = pointing.and_then(|h| Some((lasers[h]?, read.as_ref().map(|pads| [pads.sticks[h].x, pads.sticks[h].y])?)));
                if input_log.due(Duration::from_secs(1)) {
                    vr_log::line(&format!("small input: read {} sticks {:?} moves {:?} grips {grabs:?} menu hand {menu_hand:?} pointing {pointing:?} pointed stick {:?} taken {:?}", read.is_some(), sticks, moves, pointed.map(|p| p.1), actions.sticks_taken())); // i18n: not shown (a log's line)
                }
                t.worlds.small_input(lasers, grabs, sticks, moves, pointed);
                // Read through what took them at this read, whoever did: the pane's hand reads its own trigger there.
                let triggers = actions.orbit_triggers(&steamvr, actions.blocked_active());
                let on_pane = t.worlds.small_pane_hands(lasers);
                pane_block.step(std::array::from_fn(|h| orbit::block::HandNow { on_panel: on_pane[h], trigger: triggers[h] }), true);
                pane_seen = true;
                t.worlds.small_tools(lasers, triggers);
            }
        }
        let modes = (t.translate.running(), t.orbit.as_ref().is_some_and(|o| o.qr_scanning()));
        if modes != flight_modes {
            for (on, was, start, stop) in [(modes.0, flight_modes.0, "translate_on", "translate_off"), (modes.1, flight_modes.1, "qr_on", "qr_off")] {
                if on != was { crate::flight::event(if on { start } else { stop }, None, None, None); }
            }
            flight_modes = modes;
        }
        // Nothing small showing (or no panels around VRChat's): nothing of the pane's is taken, at once.
        if !pane_seen {
            pane_block.release();
        }
        actions.set_pane_block(pane_block.blocked());
        let pane_taking = pane_block.blocked() != [false; 2];
        if pane_taking || pane_stuck.is_some() {
            pane_stuck.get_or_insert_with(orbit::block::Stuck::start).beat(pane_taking);
        }
        // The bug was pressed: what this eye shows, for its report ([`crate::problem_report`]).
        let screen_shows = t.floating.as_ref().is_some_and(|f| f.screen_shows());
        if crate::problem_report::board().wanted() {
            // Never with the computer's screen in it (batch 1237): then the report has no picture.
            crate::problem_report::board().taken(if screen_shows { None } else { eye_picture(&steamvr) });
        }
        if let Some(kind) = mismatch_pressed {
            mismatch_report(kind, &steamvr, &snap, t.orbit.as_ref(), menus_up, dashboard, vrchat_scene, t.orbit.as_ref().is_some_and(|o| o.stands_open()), screen_shows);
            // Then the button helps, as what it says asks (batch 1130 L): the report above has what showed before.
            if let Some(orbit) = t.orbit.as_mut() {
                vr_log::line(&format!("mismatch: {}", orbit.feedback(kind, &snap))); // i18n: not shown (a log's line)
            }
        }
        meter.add(crate::perf::Part::Orbit, part);
        part = Instant::now();
        // The calibration check's guide, fiducials and looks, after the camera's tools were placed this turn (nothing while it is off).
        calcheck.show(&overlay, &steamvr, &mut presenter, now);
        // The wrist's N4N0 button, N4N0's menu button and the service's requests open the menu before the person, wherever they are.
        orbit::block::step("N4N0's menu"); // i18n: not shown (a log's word)
        let asked = menu::Asked { button, watch, in_vrchat, open: t.orbit.as_ref().is_some_and(|o| o.stands_open()) };
        match (t.asks.turn(&snap, asked, Instant::now()), t.orbit.as_mut()) {
            (Some(menu::To::Avatar), _) => backend.n4n0(N4n0Command::ToggleScreen),
            (Some(menu::To::Ours(ask)), Some(orbit)) => orbit.ask_standalone(ask),
            _ => {}
        }
        // The 3D view goes on whatever menu shows; what the pane beside a small one asked opens the menu on it.
        t.worlds.update(&overlay, &steamvr, &mut presenter, &snap, &backend);
        if let (Some(ask), Some(orbit)) = (t.worlds.take_pane_ask(), t.orbit.as_mut()) {
            orbit.ask_page(ask);
            sounds.click();
        }
        meter.add(crate::perf::Part::Menu, part);
        part = Instant::now();
        t.worlds.view.publish(&overlay);
        if let Some(pictures) = t.launching.pictures() {
            pictures.publish(&overlay);
        }
        picture_timings.turn(snap.settings.splat_timings, &steamvr, &mut t.worlds.view, Instant::now());
        meter.add(crate::perf::Part::View3d, part);
        // Live translation: the turn only records the head and shows what the reading thread found.
        // Nor while VRChat has no scene to show (a loading screen's texts were read and translated in the sandbox).
        let covered = dashboard || menus_up || t.worlds.small_showing() || !vrchat_scene;
        // What the camera shows is read with only VRChat's camera and our tools round it up.
        let covered_but_camera = dashboard || (menus_up && !camera_only) || t.worlds.small_showing() || !vrchat_scene;
        translating_uncovered = t.translate.running() && !covered;
        vrchat_menu_up = menus_up && !camera_only;
        let began = Instant::now();
        // The sticks, while translating: walking and turning with them move VRChat's world, and the translations with it.
        let sticks = if t.translate.running() {
            let read = *pads_now.get_or_insert_with(|| actions.sticks(&steamvr));
            // A stick taken from VRChat moves nothing of its world.
            let taken = actions.sticks_taken();
            read.map(|p| std::array::from_fn(|h| if taken[h] { [0.0, 0.0] } else { [p.sticks[h].x, p.sticks[h].y] }))
        } else {
            None
        };
        let walk_hand = if snap.settings.walk_boost.hand == orbiters_core::settings::Hand::Left { 0 } else { 1 };
        orbit::block::step("live translation"); // i18n: not shown (a log's word)
        t.translate.update(translate::Cx { overlay: &overlay, steamvr: &steamvr, presenter: &mut presenter, snap: &snap, backend: &backend, covered, covered_but_camera, frames: frames.fresh(), sticks, walk_hand, dashboard, locomotion: &locomotion, actions: &mut actions, input_read });
        stall.note(began.elapsed(), || t.translate.doing());
        // The QR codes in the view: found by their own thread, marked where they are (never under what covers the view).
        let began_codes = Instant::now();
        orbit::block::step("the codes in the view"); // i18n: not shown (a log's word)
        let codes_on = codes::wanted(&snap.settings.orbit, snap.vrchat.running, worn) && t.orbit.is_some();
        t.codes.update(codes::Cx { overlay: &overlay, steamvr: &steamvr, presenter: &mut presenter, on: codes_on, covered, frames: frames.fresh(), world: &world_motion, live: !snap.settings.reduce_motion });
        stall.note(began_codes.elapsed(), || t.codes.doing());
        meter.add(crate::perf::Part::Translate, began);
        orbit::block::step("the avatar worn"); // i18n: not shown (a log's word)
        let over_it = dashboard || menus_up;
        t.worn.update(&worn::Cx { steamvr: &steamvr, snap: &snap, backend: &backend, actions: &actions, worn, hz: refresh_hz, covered: over_it, menus: &before_mirror, dashboard, lined: t.lines.lined_up() }, &overlay, &mut presenter, Instant::now());
        #[cfg(windows)]
        CARD_BUSY.store(t.worn.active() || t.worlds.view.active() || t.launching.up(), std::sync::atomic::Ordering::Relaxed);
        let known = (t.worn.active() || t.lining_up.up()).then(|| t.worn.calibration());
        t.lining_up.update(&overlay, &steamvr, &mut presenter, known.as_ref(), t.worn.mirror_at(), frame_ms as f32 / 1000.0);
        orbit::block::step("the trackers being lined up"); // i18n: not shown (a log's word)
        t.space_live.update(&overlay, &steamvr, &mut presenter, t.lines.live(), worn != Some(false), frame_ms as f32 / 1000.0);
        orbit::block::step("the new year's thanks"); // i18n: not shown (a log's word)
        let thanks_now = new_year_thanks::Now {
            worn: worn != Some(false),
            in_world: vrchat_scene,
            menu: dashboard || (menus_up && !camera_only) || t.worlds.small_showing(),
            camera: camera_only,
            calls: snap.quit_all.state.under_way() || snap.n4n0.calls.call.as_ref().is_some_and(|c| matches!(c.phase, crate::state::CallPhase::Calling | crate::state::CallPhase::Ringing)),
            button: button || (input_read && actions.orbit_menu_buttons(&steamvr).iter().any(|(held, _)| *held)),
        };
        t.thanks.update(&new_year_thanks::Cx { steamvr: &steamvr, snap: &snap, key: KEY, hz: refresh_hz, now: thanks_now }, Instant::now());
        part = Instant::now();
        actions.finish_frame(&steamvr, (vrchat_scene || !in_vrchat || t.orbit.as_ref().is_some_and(|o| o.stands_open())) && !dashboard, t.orbit.as_ref().is_some_and(|o| o.ours_up() || o.takes_triggers()));
        meter.add(crate::perf::Part::SteamVr, part);
        orbit::block::step("the dashboard tab and the frame's end"); // i18n: not shown (a log's word)
        part = Instant::now();
        if !shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, &snap)) {
            shown = Some(snap.clone());
            next_frame = Some(next_frame.map_or(Instant::now(), |f| f.min(Instant::now())));
        }
        if !events.is_empty() {
            next_frame = Some(Instant::now());
        }
        // What Home's page asked for from its threads (a thumbnail, YouTube's answers, the friends list read again).
        if let Some(at) = tab_surface.as_ref().and_then(|s| s.repaint.take()) {
            next_frame = Some(next_frame.map_or(at, |f| f.min(at)));
        }
        // The service's notices: the tab's toasts while it shows (they are the window's too, and are not kept here).
        let notices = backend.take_notices();
        if visible {
            let s = tab_surface.get_or_insert_with(TabSurface::new);
            t.tab.notices(&s.ctx, notices);
            // The window's background behind Home: made once for its look, then painted under every frame.
            if let Some(still) = t.tab.backdrop(&snap, Instant::now()) {
                if s.painter.set_backdrop(Some(&still.rgba)) {
                    next_frame = Some(Instant::now());
                }
            }
        } else if let Some(orbit) = t.orbit.as_mut() {
            orbit.notices(notices);
        }
        // At most 45 pictures a second, whatever asks for them (the laser moving, the service's news), or 30 while the FPS
        // booster paces them.
        let min_frame = booster::panel_pace();
        let due = next_frame.is_some_and(|f| f <= Instant::now()) && last_frame.is_none_or(|f| f.elapsed() >= min_frame);
        if visible {
            let s = tab_surface.get_or_insert_with(TabSurface::new);
            tab_presented.hand_over(None, std::time::Instant::now(), |r| presenter.show_part(&overlay, main, s.painter.pixels(), WIDTH, HEIGHT, r));
        }
        if visible && due {
            last_frame = Some(Instant::now());
            let s = tab_surface.get_or_insert_with(TabSurface::new);
            orbiters_ui::anim::set_live(&s.ctx, !snap.settings.reduce_motion);
            let mut full = s.run(&mut t.tab, &snap, &backend, std::mem::take(&mut events), started.elapsed().as_secs_f64());
            if std::mem::take(&mut remind_on_tab) {
                if let Some(unavailable) = bindings.warning {
                    use crate::controller::{Notice, NoticeKind};
                    t.tab.notices(&s.ctx, vec![Notice::Toast { kind: NoticeKind::Warning, message: crate::ipc::controller_warning(unavailable).to_owned() }]);
                }
            }
            if orbiters_ui::widgets::take_press(&s.ctx) {
                sounds.click();
            }
            t.tab.platform(&s.ctx, &full.platform_output);
            match t.tab.keyboard_after(&s.ctx) {
                Some(tab::KeyboardCall::Show) => {
                    if let Err(code) = overlay.show_keyboard_for(main) {
                        vr_log::line(&format!("dashboard: SteamVR's keyboard did not open (overlay error {code})")); // i18n: not shown (a log's line)
                    }
                }
                Some(tab::KeyboardCall::Hide) => overlay.hide_keyboard(),
                None => {}
            }
            // Only what changed is painted, and only that part sent; a frame like the last one costs no upload.
            s.paint(&mut full);
            let damage = s.painter.damage();
            tab_presented.hand_over(damage, std::time::Instant::now(), |r| presenter.show_part(&overlay, main, s.painter.pixels(), WIDTH, HEIGHT, r));
            // The next frame is due when egui says; the background's picture being made brings one when it is there.
            let delay = TabSurface::delay(&full);
            next_frame = if delay < Duration::from_secs(3600) {
                Some(Instant::now() + delay.max(min_frame))
            } else if t.tab.backdrop_coming() {
                Some(Instant::now() + Duration::from_millis(100))
            } else {
                None
            };
        } else if !visible {
            while_hidden(&mut events);
        }
        meter.add(crate::perf::Part::Tab, part);
        part = Instant::now();
        t.worlds.view.publish(&overlay);
        meter.add(crate::perf::Part::View3d, part);
        let mut busy = turn.elapsed();
        if t.walk.moving() || dragging || walking || t.space_live.up() {
            // Walk boost moves the play space once per frame the compositor shows: unsynchronised steps judder.
            let sync = orbiters_core::frame_progress::doing(orbiters_core::frame_progress::Work::FrameSync);
            let waited = overlay.wait_frame_sync(frame_ms);
            drop(sync);
            if waited.is_err() {
                std::thread::sleep(TURN.saturating_sub(turn.elapsed()));
            }
            std::thread::sleep(SHORTEST_TURN.saturating_sub(turn.elapsed()));
            // As in the other branch: without it no picture shown before was let go of while the person dragged, walked by the stick or shook their
            // headset, and one that was late came only after that (1.9 GB, 2026-12-30).
            presenter.settle(&overlay);
            let began = Instant::now();
            t.worlds.view.update(&overlay, &steamvr);
            meter.add(crate::perf::Part::View3d, began);
            busy += began.elapsed();
        } else {
            // Keep input at its existing cadence. Only displayed 3D content gets short, high-resolution service
            // slices: a completed texture need not wait through the rest of this turn. No tick-based channel waits.
            let ours = visible
                || menus_up
                || t.worlds.view.active()
                || t.worlds.view.preparing()
                || t.worlds.small_showing()
                || t.floating.as_ref().is_some_and(|f| !f.quiet())
                || t.translate.running() && vrchat_scene
                || t.worn.active() && worn == Some(true)
                || t.thanks.playing()
                || t.launching.up()
                || snap.capture.state != crate::state::CaptureState::Idle
                || t.orbit.as_ref().is_some_and(|o| o.space_card_up())
                || actions.timing_taps(Instant::now());
            let orbit_animating = t.floating.as_ref().is_some_and(|f| f.screen_leaves()) || t.orbit.as_ref().is_some_and(|o| o.animating());
            if let Some(hz) = refresh_hz {
                vr_pacer.set_refresh_hz(hz);
            }
            let camera_carried = t.orbit.as_ref().is_some_and(|o| o.camera_carried());
            let pace = if camera_carried { vr_pacer.every_refresh(Instant::now()) } else { vr_pacer.step(orbit_animating, false, Instant::now()) };
            let base_turn = turn_length(Calm { in_world: vrchat_scene, worn, dashboard, ours });
            // The same in every mode: with a menu up the parts follow the hand and the laser at each turn, whether or not a page moves.
            let target_turn = if pace.high_res { base_turn.min(pace.interval) } else { base_turn };
            // Nothing of ours shown, held, timed or moving for a moment: the loop waits for what opens something of
            // ours (the menu-input thread's reads, the watch's wrist, the service's news) and turns only as a heartbeat.
            let calm = quiet_gate.step(
                quiet::Turn {
                    ours,
                    seen: vr::seen::count(),
                    moving: orbit_animating || camera_carried || pace.high_res,
                    sticks: pads_wanted || snap.settings.walk_boost.enabled || snap.settings.vr_space.drag || t.home_walk.listens(),
                    held: actions.held() || (menu::on_avatar_screen(&snap) && snap.n4n0.screen_open),
                },
                Instant::now(),
            );
            let floating = &snap.settings.floating;
            let watch_hand = usize::from(floating.watch_hand == orbiters_core::settings::Hand::Right);
            let watch = ((floating.watch || (floating.screen.button && floating::screen::OFFERED)) && !dashboard).then(|| controllers[watch_hand].map(|device| (device, watch_hand == 1))).flatten();
            let unseen = worn == Some(false) || dashboard;
            let quiet = calm && input_read && actions.set_quiet(Some(actions::SamplerQuiet { period: quiet::sampler_period(orbit::ground::optimized(), unseen), watch }));
            if !quiet {
                actions.set_quiet(None);
            }
            let target_turn = if quiet { target_turn.max(quiet::heartbeat(dashboard)) } else { target_turn };
            // While something moves, one turn each refresh just after its vsync, where SteamVR says where that is.
            let since_vsync = pace.high_res.then(|| steamvr.time_since_vsync()).flatten();
            let end = match (since_vsync, refresh_hz) {
                (Some(since), Some(hz)) => Instant::now() + orbit::pacing::until_after_vsync(hz, since, orbit::pacing::AFTER_VSYNC),
                _ => turn + target_turn,
            };
            // What was painted this turn shows as soon as the GPU has it, most often before the turn ends.
            let mut to_come = presenter.settle(&overlay);
            quiet::turned(quiet);
            if quiet {
                quiet::BELL.wait_until(end);
            }
            while !quiet && Instant::now() < end {
                let now = Instant::now();
                let left = end.saturating_duration_since(now);
                let slice = worlds::pacing::service_slice(left, t.worlds.view.wake_after(now));
                #[cfg(windows)]
                vr_timer.sleep(slice, pace.high_res);
                #[cfg(not(windows))]
                std::thread::sleep(slice);
                to_come = to_come && presenter.settle(&overlay);
                if t.worlds.view.active() {
                    let began = Instant::now();
                    t.worlds.view.update(&overlay, &steamvr);
                    meter.add(crate::perf::Part::View3d, began);
                    busy += began.elapsed();
                }
                if let Some(pictures) = t.launching.pictures() {
                    pictures.update(&overlay, &steamvr);
                }
            }
        }
        meter.turn(busy);
        call_counts.say(Instant::now());
        if let Some(mut turns) = meter.take(Instant::now()) {
            if vr::calls::counting_entries() {
                vr_log::line(&format!("overlay parts, ms a second: {:?}", turns.parts)); // i18n: not shown (a log's line)
            }
            turns.holds = held_bytes(&t).into_iter().map(|(what, bytes)| (what.to_string(), crate::perf::megabytes(bytes))).collect();
            // What Windows counts as this process's graphics memory, beside what its caches say they hold (batch 1233).
            if let Some(mb) = crate::perf::own::graphics_memory() {
                turns.holds.push(("graphics memory".into(), mb)); // i18n: not shown (a name in a log)
            }
            backend.perf_turns(turns);
        }
        // The N4N0 page's Live view: this loop's last second, only while it shows.
        if let Some(live) = meter.take_live(Instant::now(), || snap.footprint.live) {
            backend.perf_live(live);
        }
    }
}

/// Every call into SteamVR by entry, said to the log every ten seconds while the counts are on (`ORBITERS_STEAMVR_CALLS=1`): the
/// resource map's numbers read in a live session. Nothing while they are off.
#[derive(Default)]
struct CallCounts {
    last: Option<(Instant, Vec<(&'static str, usize, &'static str, u64)>)>,
    /// [`quiet::counts`] at `last`.
    quiet: ([u64; 2], [u64; 2]),
}

impl CallCounts {
    const EVERY: Duration = Duration::from_secs(10);

    fn say(&mut self, now: Instant) {
        if !vr::calls::counting_entries() || self.last.as_ref().is_some_and(|(at, _)| now.saturating_duration_since(*at) < Self::EVERY) {
            return;
        }
        let counts = vr::calls::entries();
        if let Some((at, before)) = self.last.take() {
            let seconds = now.saturating_duration_since(at).as_secs_f64().max(0.001);
            let mut rows: Vec<(f64, String)> = counts
                .iter()
                .map(|(i, e, name, n)| {
                    let was = before.iter().find(|r| r.0 == *i && r.1 == *e).map_or(0, |r| r.3);
                    ((n - was) as f64 / seconds, format!("{i}#{e} {name}"))
                })
                .filter(|(per_s, _)| *per_s > 0.0)
                .collect();
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            let total: f64 = rows.iter().map(|r| r.0).sum();
            let list = rows.iter().map(|(per_s, what)| format!("{what} {per_s:.1}")).collect::<Vec<_>>().join(", ");
            vr_log::line(&format!("steamvr calls a second: {total:.1} in all; {list}")); // i18n: not shown (a log's line)
            let (turns, wakes) = quiet::counts();
            let per_s = |n: u64, was: u64| n.saturating_sub(was) as f64 / seconds;
            let ([busy, calm], [input, news]) = (turns, wakes);
            let ([busy_was, calm_was], [input_was, news_was]) = self.quiet;
            let (busy, calm, input, news, seen) = (per_s(busy, busy_was), per_s(calm, calm_was), per_s(input, input_was), per_s(news, news_was), vr::seen::count());
            vr_log::line(&format!("overlay turns a second: {busy:.1} busy, {calm:.1} quiet; quiet wakes a second: {input:.1} input, {news:.1} news; overlays seen {seen}")); // i18n: not shown (a log's line)
        }
        self.quiet = quiet::counts();
        self.last = Some((now, counts));
    }
}

/// Bytes of textures each set of fetched pictures keeps here, but for what shows: ~25–30 thumbnails (evicted when menus close).
pub(crate) const PICTURES_HOLD: usize = 12 << 20;

/// A developer's switch, to measure what batch 1213 took off the overlay's memory, in the same states on the same build: with
/// `ORBITERS_OVERLAY_RAM_BEFORE` set, the background is painted in the overlay's own process, the sheet's shaders are compiled there, the
/// page worker's thread is made at once, and the menus beside VRChat keep the pictures' larger budget, as before. Never set by the app.
pub(crate) fn ram_before() -> bool {
    static BEFORE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BEFORE.get_or_init(|| std::env::var_os("ORBITERS_OVERLAY_RAM_BEFORE").is_some())
}

/// The bytes of every texture of an interface.
fn texture_bytes(ctx: &egui::Context) -> u64 {
    ctx.tex_manager().read().allocated().map(|(_, meta)| meta.bytes_used() as u64).sum()
}

/// What this process's caches hold, in bytes: the pictures of the menus and the captures in 3D, each by its own name in the memory log
/// ([`crate::perf::MEMORY_LOG`]), so that a process of gigabytes says what they are (DOV-1).
fn held_bytes(t: &Teardown) -> Vec<(&'static str, u64)> {
    let mut out = t.worlds.held_bytes();
    if let Some(orbit) = t.orbit.as_ref() {
        out.extend(orbit.held_bytes());
    }
    out
}

/// A CPU painter for the tab: the page's ink under it until the window's background has its picture ([`tab::Tab::backdrop`]).
pub fn painter() -> Software {
    Software::new(WIDTH, HEIGHT)
}

/// The dashboard button's picture: the Orbiters mark on ink, 128 × 128 (its own context: the tab's keeps its state).
fn thumbnail() -> Option<Vec<u8>> {
    let ctx = &egui::Context::default();
    orbiters_ui::install(ctx);
    let mut sw = Software::new(128, 128);
    let mut input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(128.0, 128.0))), ..Default::default() };
    input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() });
    // The mark's textures load on the first frame; the second one paints them.
    let mut out = None;
    for _ in 0..2 {
        let mut full = ctx.run_ui(input.clone(), |ui| {
            let size = orbiters_ui::n4n0_logo::size_for_width(88.0);
            orbiters_ui::n4n0_logo::paint(ui.painter(), Rect::from_center_size(pos2(64.0, 64.0), size), orbiters_ui::theme::mark());
        });
        sw.set_textures(&mut full.textures_delta);
        let primitives = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        out = Some(sw.paint(&primitives, full.pixels_per_point, orbiters_ui::theme::ink_900()).to_vec());
        sw.free_textures(&mut full.textures_delta);
    }
    out
}

#[cfg(test)]
mod tests {
    /// The avatar's thread can hang in the graphics driver, and the process is ended while it is waited for: whatever else SteamVR has of this
    /// process goes first, or the overlay that starts next has no watch and no panels (2026-12-30).
    #[test]
    fn the_avatar_s_thread_is_told_first_and_waited_for_last() {
        let source = include_str!("mod.rs");
        let teardown = source.split("impl Drop for Teardown<'_>").nth(1).unwrap().split("fn session(").next().unwrap();
        let at = |what: &str| teardown.find(what).unwrap_or_else(|| panic!("{what} is not in the teardown"));
        let last = at("self.worn.destroy(self.overlay)");
        assert!(at("self.worn.leaves()") < at("self.worlds.destroy(self.overlay)"));
        assert_eq!(teardown.matches(".destroy(").count(), 1 + teardown[..last].matches(".destroy(").count(), "something is let go of only after the avatar");
        assert!(at("f.destroy(self.overlay)") < last && at("o.destroy(self.overlay)") < last && at("self.overlay.destroy(self.main)") < last);
    }

    /// A canvas whose frames went to the GPU sheet still paints its pictures and letters on the software painter it falls back to: egui gives
    /// each texture once, and the frame the GPU took had it.
    #[cfg(windows)]
    #[test]
    fn a_canvas_drawn_on_the_gpu_keeps_its_pictures_for_the_software_painter() {
        use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureOptions};
        let mut canvas = super::Canvas::new(64, 64);
        let red = canvas.ctx().load_texture("red", ColorImage::new([8, 8], vec![Color32::RED; 64]), TextureOptions::NEAREST);
        let draw = |p: &egui::Painter| {
            p.image(red.id(), Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 32.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            p.rect_filled(Rect::from_min_size(pos2(0.0, 40.0), vec2(64.0, 24.0)), 0.0, Color32::BLUE);
        };
        // Two frames on the GPU: the picture and the fonts' atlas go with the first.
        // (what the GPU would have taken from the frames is dropped here, as the GPU path takes it)
        canvas.tessellate_frame(1.0, draw).textures_delta.clear();
        canvas.tessellate_frame(2.0, draw).textures_delta.clear();
        let pixels = canvas.paint(3.0, draw).to_vec();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(32, 16), &[255, 0, 0, 255], "the picture is missing once the sheet falls back to the software painter");
        assert_eq!(at(32, 52), &[0, 0, 255, 255], "a filled shape (the atlas's white texel) is missing");
    }

    /// The other way: a canvas painted in software (the headset's presenter without a device yet, a report's picture) and then drawn on the GPU hands
    /// the GPU's bank what egui gave the software painter meanwhile: the bank starts over (a new id: the fonts' atlas taken whole) with every picture,
    /// once. Letters first drawn in software were missing from the GPU sheet, pictures too.
    #[cfg(windows)]
    #[test]
    fn a_canvas_painted_in_software_hands_the_gpu_what_it_missed_once() {
        use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureOptions};
        let mut canvas = super::Canvas::new(64, 64);
        let red = canvas.ctx().load_texture("red", ColorImage::new([8, 8], vec![Color32::RED; 64]), TextureOptions::NEAREST);
        let draw = |p: &egui::Painter| {
            p.image(red.id(), Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 32.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        };
        let _ = canvas.paint(1.0, draw);
        let before = canvas.id();
        let mut frame = canvas.tessellate_frame(2.0, draw);
        assert_ne!(canvas.id(), before, "the GPU's bank keeps what it had, without the letters and pictures painted in software");
        let given = frame.textures_delta.set.get(&red.id()).is_some_and(|d| d.iter().any(|d| d.pos.is_none() && d.options == TextureOptions::NEAREST));
        frame.textures_delta.clear();
        assert!(given, "the picture painted in software is not handed to the GPU");
        let id = canvas.id();
        let mut again = canvas.tessellate_frame(3.0, draw);
        let resent = !again.textures_delta.set.is_empty();
        again.textures_delta.clear();
        assert_eq!(canvas.id(), id, "the bank started over again with nothing painted in software");
        assert!(!resent, "the pictures handed over again with nothing painted in software");
    }

    #[cfg(windows)]
    #[test]
    fn a_gpu_only_canvas_never_allocates_a_software_framebuffer() {
        use egui::{pos2, vec2, Color32, Rect};
        let mut canvas = super::Canvas::new(256, 128);
        assert!(canvas.painter.is_none(), "Canvas::new must not eagerly allocate Software");
        assert!(canvas.pixels().is_empty());
        let mut frame = canvas.tessellate_frame(1.0, |p| {
            p.rect_filled(Rect::from_min_size(pos2(4.0, 4.0), vec2(40.0, 20.0)), 2.0, Color32::WHITE);
            p.text(pos2(8.0, 30.0), egui::Align2::LEFT_TOP, "GPU only", egui::FontId::proportional(14.0), Color32::WHITE);
        });
        frame.textures_delta.clear();
        assert!(canvas.painter.is_none(), "tessellate_frame must keep Software unallocated");
        assert!(canvas.pixels().is_empty());
    }

    #[test]
    fn shared_ctx_canvases_deliver_new_glyphs_and_textures_across_siblings() {
        use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureOptions};
        let shared = super::SharedCtx::new();
        let mut a = super::Canvas::with_shared(shared.clone(), 96, 32, 1.0);
        let mut b = super::Canvas::with_shared(shared.clone(), 96, 32, 1.0);
        // Load texture into shared ctx; A drains the delta before B ever runs.
        let green = shared.ctx().load_texture("green", ColorImage::filled([8, 8], Color32::GREEN), TextureOptions::NEAREST);
        a.paint(1.0, |p| {
            p.text(pos2(2.0, 2.0), egui::Align2::LEFT_TOP, "Alpha", egui::FontId::proportional(14.0), Color32::WHITE);
        });
        // B paints a different glyph + the green texture whose delta A already drained.
        let b_px = b.paint(2.0, |p| {
            p.image(green.id(), Rect::from_min_size(pos2(0.0, 0.0), vec2(16.0, 16.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            p.text(pos2(20.0, 4.0), egui::Align2::LEFT_TOP, "Omega", egui::FontId::proportional(14.0), Color32::WHITE);
        }).to_vec();
        let at = |x: usize, y: usize| &b_px[(y * 96 + x) * 4..(y * 96 + x) * 4 + 4];
        assert_eq!(at(8, 8), &[0, 255, 0, 255], "B must receive custom texture whose delta A drained");
        let lit_text = (20..90).flat_map(|x| (4..24).map(move |y| at(x, y)[3])).filter(|&alpha| alpha > 0).count();
        assert!(lit_text > 30, "B must render glyphs on the shared font atlas: {lit_text}");
    }

    use super::*;

    /// L-fullscreen-resize: a page's canvas taken to another size and back (VRChat's window full screen, then windowed again) still draws its text: the textures its
    /// interface sent once are kept. A canvas made anew under the same interface drew nothing at a size the interface had drawn at before.
    #[test]
    fn a_canvas_resized_and_back_still_draws_its_text() {
        let draw = |p: &egui::Painter| {
            p.rect_filled(egui::Rect::from_min_size(pos2(4.0, 4.0), egui::vec2(40.0, 20.0)), 4.0, egui::Color32::from_rgb(40, 160, 120));
            p.text(pos2(8.0, 30.0), egui::Align2::LEFT_TOP, "Worlds", egui::FontId::proportional(14.0), egui::Color32::WHITE);
        };
        let seen = |pixels: &[u8]| pixels.chunks_exact(4).filter(|px| px[3] > 0).count();
        let mut canvas = Canvas::zoomed(200, 100, 1.0);
        let first = seen(canvas.paint(0.0, draw));
        assert!(first > 0);
        canvas.resize(400, 200, 2.0);
        let bigger = seen(canvas.paint(0.1, draw));
        assert!(bigger > first * 3, "twice as large: {bigger} painted pixels, {first} before");
        canvas.resize(200, 100, 1.0);
        let back = seen(canvas.paint(0.2, draw));
        assert_eq!(back, first, "back at the first size, the same picture");
        assert_eq!(canvas.damage(), Some([0, 0, 200, 100]), "painted whole after a new size");
    }

    #[test]
    fn a_press_cut_by_the_dashboard_closing_is_let_go() {
        let ctx = egui::Context::default();
        let (talk, slider) = (Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(100.0, 100.0)), Rect::from_min_size(pos2(10.0, 140.0), egui::vec2(180.0, 20.0)));
        // What a hold button and a slider see after `events`: Talk held, Talk clicked, the slider following the laser
        // (as the toolkit's slider does: down on it or dragged, with a pointer).
        let frame = |events: Vec<Event>| {
            let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(200.0, 200.0))), events, ..Default::default() };
            let mut seen = (false, false, false);
            let mut full = ctx.run_ui(input, |ui| {
                let t = ui.interact(talk, egui::Id::unique("talk"), egui::Sense::click_and_drag());
                let s = ui.interact(slider, egui::Id::unique("slider"), egui::Sense::click_and_drag());
                seen = (t.is_pointer_button_down_on(), t.clicked(), (s.is_pointer_button_down_on() || s.dragged()) && s.interact_pointer_pos().is_some());
            });
            full.textures_delta.clear();
            seen
        };
        let press =
            |at| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }];
        frame(Vec::new());
        assert_eq!(frame(press(pos2(50.0, 50.0))), (true, false, false), "the laser holds Talk");
        // Its events dropped while hidden, egui would still hold it when the tab shows again.
        assert_eq!(frame(Vec::new()), (true, false, false));
        // The dashboard closes: the let-go waits through hidden turns, once.
        let mut events = Vec::new();
        let_go(&mut events);
        while_hidden(&mut events);
        let_go(&mut events);
        events.push(Event::PointerMoved(pos2(5.0, 5.0)));
        while_hidden(&mut events);
        assert_eq!(events.len(), 3);
        // Shown again: let go, and not counted as a click.
        assert_eq!(frame(events), (false, false, false));
        assert_eq!(frame(Vec::new()), (false, false, false));
        // A slider dragged as the dashboard closes stops where it was, not at the let-go's place.
        assert!(frame(press(pos2(40.0, 150.0))).2);
        assert!(frame(vec![Event::PointerMoved(pos2(80.0, 150.0))]).2, "dragged");
        let mut events = Vec::new();
        let_go(&mut events);
        assert_eq!(frame(events), (false, false, false));
        // Nothing to let go of: hidden turns keep nothing.
        let mut events = vec![Event::PointerMoved(pos2(50.0, 50.0))];
        while_hidden(&mut events);
        assert!(events.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn refusals_wait_longer_each_time() {
        assert_eq!(after_refusals(1), DEVICE_RETRY);
        assert_eq!(after_refusals(2), DEVICE_RETRY * 2);
        assert_eq!(after_refusals(8), Duration::from_secs(640));
        assert_eq!(after_refusals(1000), Duration::from_secs(640), "about ten minutes at most");
    }
}

#[cfg(test)]
mod steamvr_refused_tests {
    /// Production 12-12 (issues cycle 2): the overlay process ended on "an error of words alone": SteamVR's refusal made
    /// into words alone. Its kind and code reach the log now; the words shown stay SteamVR's.
    #[test]
    fn steamvr_s_refusal_says_its_kind_and_code_to_the_log() {
        use orbiters_core::app_log::Plain;
        let refused = orbiters_openvr::Error::Init(108);
        assert_eq!(anyhow::anyhow!("{refused}").plain(), "an error of words alone", "what the line said");
        let e = super::steamvr_refused(refused.clone());
        assert_eq!(e.plain(), "SteamVR: refused the connection, EVRInitError 108");
        assert_eq!(e.to_string(), refused.to_string());
        assert_eq!(super::steamvr_refused(orbiters_openvr::Error::NotInstalled).plain(), "SteamVR: not installed");
        // 60382: no headset is no report; any other refusal, or that number of an interface, still is one.
        assert!(super::no_headset(&e));
        for other in [orbiters_openvr::Error::Init(110), orbiters_openvr::Error::Interface("IVROverlay", 108)] {
            assert!(!super::no_headset(&super::steamvr_refused(other)));
        }
    }
}
