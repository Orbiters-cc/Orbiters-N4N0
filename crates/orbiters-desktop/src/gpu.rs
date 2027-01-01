//! GPU setup for the window. wgpu's defaults suit games: the "performance" memory hint reserves 128 MB device and
//! 64 MB host blocks (system RAM on an integrated GPU), and the D3D12 backend maps a million-entry descriptor heap
//! (32 MB). The window asks for small blocks and a small heap instead (it then costs about the driver's own floor).
//! It renders on the GPU the settings choose ([`WindowGpu`]): the processor's integrated GPU, where the 3D view on its
//! device stays off VRChat's graphics card (which still copies each frame, to show it on the monitor it drives), or
//! the graphics card; without that kind of GPU, on the adapter that drives the primary display. DX12 says every
//! adapter can present to a window, so there is nothing to test beforehand. On Windows it loads only the DX12 drivers
//! (no Vulkan or OpenGL probing), and it reports GPU errors instead of closing ([`report_errors`]). An Apple silicon Mac
//! has one GPU, which Metal calls integrated: both kinds resolve to it, [`Adapter::choice`] stays false so Settings
//! offers no choice, and the 3D view never asks for a second device ([`integrated_device`]).

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetupCreateNew};
use eframe::wgpu;
use orbiters_core::locks::*;
use orbiters_core::settings::WindowGpu;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// The closed-set log word for a wgpu error kind (never free-form driver text).
pub fn error_kind(e: &wgpu::Error) -> &'static str {
    match e {
        wgpu::Error::OutOfMemory { .. } => "out of memory", // i18n: not shown (the app log's words)
        wgpu::Error::Validation { .. } => "validation", // i18n: not shown (the app log's words)
        wgpu::Error::Internal { .. } => "internal", // i18n: not shown (the app log's words)
    }
}

fn handle_gpu_error(role: &'static str, oom: &AtomicBool, count: &AtomicU64, e: wgpu::Error) {
    if matches!(e, wgpu::Error::OutOfMemory { .. }) {
        oom.store(true, Ordering::SeqCst);
    }
    let n = count.fetch_add(1, Ordering::Relaxed);
    let kind = error_kind(&e);
    let first = {
        let mut told = TOLD.locked();
        !told.contains(&kind) && {
            told.push(kind);
            true
        }
    };
    let (role, kind) = (orbiters_core::app_log::Word(role), orbiters_core::app_log::Word(kind));
    if first {
        // (Its kind alone told nobody that a buffer was still being read, batch 1247.)
        log_warn!("{role} GPU error ({}): {kind}: {said}", n + 1, role = role, kind = kind, said = Said::of(&e));
    } else if n < 5 || n.is_multiple_of(100) {
        log_warn!("{role} GPU error ({}): {kind}: {e}", n + 1, role = role, kind = kind, e = e);
    }
}

/// What of the window could not be made and is drawn plain until it can ([`orbiters_ui::tries`]): the first is a report, one a run of the window
/// (the driver refuses all of them for one reason); what follows, and that it is there again, are lines of the log. So is a computer without
/// memory left: other programs hold it, and it is asked for again (60710).
pub fn say_tries(news: Vec<orbiters_ui::tries::News>) {
    use orbiters_core::app_log::Word;
    use orbiters_ui::tries::News;
    static SAID: AtomicBool = AtomicBool::new(false);
    for n in news {
        match n {
            News::Refused { what, short, code } => {
                let why = Unmade { short, code };
                if short || SAID.swap(true, Ordering::Relaxed) {
                    log_info!("window: {what} could not be made, drawn plain: {why}", what = Word(what), why = why); // i18n: not shown (the log)
                } else {
                    log_warn!("window: {what} could not be made, drawn plain: {why}", what = Word(what), why = why); // i18n: not shown (the log)
                }
            }
            News::Still { what, times, next } => log_info!("window: {what} could not be made again ({times}), next in {s} s", what = Word(what), times = times, s = next.as_secs()), // i18n: not shown (the log)
            News::Back { what, times } => log_info!("window: {what} is there again, asked for {times} times", what = Word(what), times = times), // i18n: not shown (the log)
        }
    }
}

/// Why something was not made: the kind and the system's code, never the driver's words (they are in the person's language).
struct Unmade {
    short: bool,
    code: Option<u32>,
}

impl std::fmt::Display for Unmade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.short { "out of memory" } else { "refused" })?; // i18n: not shown (the log)
        self.code.map_or(Ok(()), |c| write!(f, " {c:#010X}"))
    }
}

impl orbiters_core::app_log::Plain for Unmade {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// The kinds of error whose text this process's log has.
static TOLD: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// The beginning of what wgpu says of an error: its own words, the names this source gives its buffers and passes, and numbers.
/// A folder, an address or an id in a driver's words is taken out ([`orbiters_core::app_log::redacted`]).
struct Said(String);

impl Said {
    const MOST: usize = 200;

    fn of(e: &wgpu::Error) -> Self {
        let text = e.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        Self(orbiters_core::app_log::redacted(&text).chars().take(Self::MOST).collect())
    }
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl orbiters_core::app_log::Plain for Said {
    fn plain(&self) -> String {
        self.0.clone()
    }
}

/// wgpu answers an error nobody was set to catch with a panic: one frame of the 3D view the GPU refused (a sort over
/// its limits, an allocation the driver turned down, a device lost under VRChat's load) closed the whole window.
/// They are printed instead (the first few, then one in a hundred) and the window carries on; the 3D view says
/// what it could not draw.
pub fn report_errors(device: &wgpu::Device) {
    report_errors_for("window", device); // i18n: not shown (the app log's words)
}

/// Installs an uncaptured wgpu error handler labelled with `role` (e.g. `"window"` or `"3D worlds"`) and returns an
/// [`AtomicBool`] that flips to `true` on any [`wgpu::Error::OutOfMemory`] so callers can immediately release VRAM.
pub fn report_errors_for(role: &'static str, device: &wgpu::Device) -> Arc<AtomicBool> {
    let oom = Arc::new(AtomicBool::new(false));
    report_errors_into(role, device, oom.clone());
    oom
}

/// [`report_errors_for`], writing OOM notifications into a caller-owned `oom` flag.
pub fn report_errors_into(role: &'static str, device: &wgpu::Device, oom: Arc<AtomicBool>) {
    let count = Arc::new(AtomicU64::new(0));
    device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        handle_gpu_error(role, &oom, &count, e);
    }));
}

/// Typed classification of a window wgpu startup failure (N21): closed-set words safe for production logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupFailure {
    pub stage: &'static str,
    pub kind: &'static str,
    pub out_of_memory: bool,
}

pub fn classify_startup_error(err: &eframe::egui_wgpu::WgpuError) -> StartupFailure {
    use eframe::egui_wgpu::WgpuError;
    match err {
        WgpuError::RendererInitError(e) => {
            let out_of_memory = matches!(e, wgpu::Error::OutOfMemory { .. });
            let kind = match e {
                wgpu::Error::OutOfMemory { .. } => "out of memory", // i18n: not shown (the log)
                wgpu::Error::Internal { description, .. } => {
                    let lower = description.to_ascii_lowercase();
                    if lower.contains("outofmemory") || lower.contains("out of memory") || lower.contains("0x8007000e") {
                        "out of memory" // i18n: not shown (the log)
                    } else if lower.contains("shader") || lower.contains("translat") {
                        "shader translation" // i18n: not shown (the log)
                    } else {
                        "internal" // i18n: not shown (the log)
                    }
                }
                wgpu::Error::Validation { .. } => "validation", // i18n: not shown (the log)
            };
            StartupFailure {
                stage: "renderer init", // i18n: not shown (the log)
                kind,
                out_of_memory: out_of_memory || kind == "out of memory", // i18n: not shown (the log)
            }
        }
        WgpuError::RequestDeviceError(_) => StartupFailure { stage: "request device", kind: "device refused", out_of_memory: false }, // i18n: not shown (the log)
        WgpuError::RequestAdapterError(_) => StartupFailure { stage: "request adapter", kind: "no GPU adapter", out_of_memory: false }, // i18n: not shown (the log)
        WgpuError::CustomNativeAdapterSelectionError(_) => StartupFailure { stage: "adapter selection", kind: "no matching adapter", out_of_memory: false }, // i18n: not shown (the log)
        WgpuError::NoSurfaceFormatsAvailable => StartupFailure { stage: "surface format", kind: "no surface format", out_of_memory: false }, // i18n: not shown (the log)
        WgpuError::CreateSurfaceError(_) => StartupFailure { stage: "create surface", kind: "surface creation failed", out_of_memory: false }, // i18n: not shown (the log)
        WgpuError::HandleError(_) => StartupFailure { stage: "window handle", kind: "window handle failed", out_of_memory: false }, // i18n: not shown (the log)
    }
}

/// Whether the driver took `device` away (a reset, its update, a card that is suspended), asked of Direct3D itself: wgpu tells of it only once something
/// is asked of the device, and one that rests is asked nothing.
pub fn taken_away(device: &wgpu::Device) -> bool {
    #[cfg(windows)]
    // SAFETY: a question to a device that lives for as long as this borrow.
    return unsafe { device.as_hal::<wgpu::hal::api::Dx12>().is_some_and(|d| d.raw_device().GetDeviceRemovedReason().is_err()) };
    #[cfg(not(windows))]
    {
        let _ = device;
        false
    }
}

/// As when a driver resets a graphics card, or suspends it: from now on every call answers that it is gone, and nobody is told before the next.
#[cfg(all(windows, any(test, debug_assertions)))]
pub fn take_away(device: &wgpu::Device) {
    use windows::core::Interface as _;
    // SAFETY: Direct3D's own way to try this, of a device that lives meanwhile.
    unsafe {
        let d = device.as_hal::<wgpu::hal::api::Dx12>().expect("a Direct3D device");
        d.raw_device().cast::<windows::Win32::Graphics::Direct3D12::ID3D12Device5>().expect("of Windows 10 1809").RemoveDevice();
    }
}

/// When a device of this process was last seen taken away: for so long after it, one that cannot be made is asked for again.
static TAKEN_AWAY: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// A device of this process was taken away.
pub fn saw_one_taken_away() {
    *orbiters_core::locks::Locked::locked(&TAKEN_AWAY) = Some(std::time::Instant::now());
}

/// One was, no longer ago than `within`.
pub fn one_was_taken_away(within: std::time::Duration) -> bool {
    orbiters_core::locks::Locked::locked(&TAKEN_AWAY).is_some_and(|at| at.elapsed() < within)
}

/// Whether the window's device was lost (batch 1209: DXGI_ERROR_DEVICE_REMOVED under a driver reset, then a panic in
/// egui-wgpu that closed the window). Told by wgpu's lost-device callback, or by egui-wgpu's renderer finding no staging
/// buffer (vendor/egui-wgpu/ORBITERS.md), whichever comes first. eframe owns the window's device, surface and renderer
/// and has no way to make them again in the same process, so the window starts again on its page (`App`'s
/// `start_again_after_gpu_loss`), as when it closes to the tray to save memory.
#[derive(Clone, Default)]
pub struct Loss {
    /// 0: not lost; else 1 + wgpu's `DeviceLostReason` as a number.
    reason: Arc<std::sync::atomic::AtomicU8>,
    /// The window's renderer, whose staging buffers fail on a lost device.
    renderer: Option<orbiters_ui::blur::Textures>,
}

impl Loss {
    /// Watches `device` (only one watcher a device: wgpu keeps the last callback set).
    pub fn watch(device: &wgpu::Device) -> Self {
        Self::watch_waking(device, None)
    }

    /// [`Loss::watch`], waking `ctx` when it comes: an idle window acts on it at once, not at its next event.
    fn watch_waking(device: &wgpu::Device, ctx: Option<egui::Context>) -> Self {
        let loss = Self::default();
        let reason = loss.reason.clone();
        device.set_device_lost_callback(move |why, _words| {
            // Its words are the driver's: only its kind is said.
            reason.store(1 + why as u8, Ordering::SeqCst);
            log_warn!("the window's GPU device was lost: {why}", why = orbiters_core::app_log::Word(reason_word(why)));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
        loss
    }

    /// [`Loss::watch`] of a window's device, and its renderer.
    pub fn of_window(rs: &eframe::egui_wgpu::RenderState, ctx: &egui::Context) -> Self {
        Self { renderer: Some(rs.renderer.clone()), ..Self::watch_waking(&rs.device, Some(ctx.clone())) }
    }

    /// Why it was lost, once it was.
    pub fn lost(&self) -> Option<&'static str> {
        match self.reason.load(Ordering::SeqCst) {
            0 if self.renderer.as_ref().is_some_and(|r| r.read().staging_failed()) => Some("no staging buffer"), // i18n: not shown (the log)
            0 => None,
            n => Some(reason_word(if n == 1 + wgpu::DeviceLostReason::Destroyed as u8 { wgpu::DeviceLostReason::Destroyed } else { wgpu::DeviceLostReason::Unknown })),
        }
    }
}

fn reason_word(reason: wgpu::DeviceLostReason) -> &'static str {
    match reason {
        wgpu::DeviceLostReason::Destroyed => "destroyed", // i18n: not shown (the log)
        _ => "lost by the driver", // i18n: not shown (the log)
    }
}

/// The window's device, for pages that draw their own GPU content (the 3D view of splats), its renderer, whose
/// textures the progressive blur under the title bar draws with, and what Settings says of its GPU.
#[derive(Clone)]
pub struct Handles {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub textures: orbiters_ui::blur::Textures,
    pub adapter: Adapter,
}

impl Handles {
    /// A window's.
    pub fn of_window(rs: &eframe::egui_wgpu::RenderState) -> Self {
        Self { device: rs.device.clone(), queue: rs.queue.clone(), textures: rs.renderer.clone(), adapter: Adapter::of(&rs.adapter, &rs.available_adapters) }
    }

    /// An offscreen renderer's (screenshots), shown as a window on the graphics card of a computer with both kinds of
    /// GPU, as most draw (Settings then shows every GPU choice).
    pub fn of_offscreen(gpu: &orbiters_ui::offscreen::Offscreen) -> Self {
        // A Mac has one GPU, in the window as here.
        let adapter = if cfg!(target_os = "macos") { Adapter::of(gpu.adapter(), &[]) } else { Adapter { choice: true, integrated: false, ..Adapter::of(gpu.adapter(), &[]) } };
        Self { device: gpu.device().clone(), queue: gpu.queue().clone(), textures: gpu.textures().clone(), adapter }
    }

    /// Immediately destroys GPU textures for `ids` that were dropped from egui's `TextureManager` (even when no frame
    /// is being drawn, e.g. while minimized or occluded). `egui_wgpu::Renderer::free_texture` is idempotent.
    pub fn free_dropped_textures(&self, ids: &[egui::TextureId]) {
        let mut renderer = self.textures.write();
        for id in ids {
            renderer.free_texture(id);
        }
    }

    /// Releases all cached offscreen blur and background render targets (minimized / occluded / unfocused in VR).
    pub fn shed_all_ui_targets(&self) -> usize {
        let mut renderer = self.textures.write();
        let res = &mut renderer.callback_resources;
        orbiters_ui::blur::shed_all(res) + orbiters_ui::backdrop::shed_all(res) + orbiters_ui::background::shed_all(res)
    }

    /// Releases offscreen blur and background render targets not painted on `current_pass` (page or sub-tab switch).
    pub fn shed_unused_ui_targets(&self, current_pass: u64) -> usize {
        let mut renderer = self.textures.write();
        let res = &mut renderer.callback_resources;
        orbiters_ui::blur::shed_unused(res, current_pass) + orbiters_ui::background::shed_unused(res, current_pass)
    }
}

/// The GPU the window draws on, and whether Settings can move it to another kind ([`WindowGpu`]): the computer has an
/// integrated GPU and a graphics card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub integrated: bool,
    pub choice: bool,
    /// No graphics card at all: Windows draws on the processor ([`On::Software`]).
    pub software: bool,
}

impl Adapter {
    fn of(adapter: &wgpu::Adapter, available: &[wgpu::Adapter]) -> Self {
        let info = adapter.get_info();
        Self { name: info.name, integrated: info.device_type == wgpu::DeviceType::IntegratedGpu, choice: both_kinds(available) || BOTH_KINDS.load(Ordering::Relaxed), software: info.device_type == wgpu::DeviceType::Cpu }
    }
}

/// What the person reads of a window without a graphics card ([`On::Software`]): in its title, and in full in Settings and as it opens.
pub fn without_a_card() -> (&'static str, &'static str) {
    (
        orbiters_i18n::tr("Without the graphics card: slower"),
        orbiters_i18n::tr("The graphics card did not open this window, so it is drawn without it, slower. Restart this computer; if it happens again, update the driver of the graphics card."),
    )
}

/// What the window's adapter selector saw ([`options`]): this computer has an integrated GPU and a graphics card. The
/// adapters themselves are not kept past the window's start (vendor/egui-wgpu/ORBITERS.md: each one held an idle device on
/// its GPU), so Settings' choice of GPU reads this.
static BOTH_KINDS: AtomicBool = AtomicBool::new(false);

fn both_kinds(adapters: &[wgpu::Adapter]) -> bool {
    let has = |kind| adapters.iter().any(|a| a.get_info().device_type == kind);
    has(wgpu::DeviceType::IntegratedGpu) && has(wgpu::DeviceType::DiscreteGpu)
}

/// The GPUs a start of the window saw when it listed all of them (batch 1230), kept in the cache folder: a later start lists
/// only the one it draws on (`vendor/wgpu-hal/ORBITERS.md`: listing an adapter makes a device on its GPU, 50 to 200 ms
/// each), and reads here whether the computer has both kinds. A GPU that is not there any more, or none of the kind asked
/// for, lists all of them again, and what is seen then is kept.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Seen {
    vendor: u32,
    device: u32,
    name: String,
    integrated: bool,
    discrete: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Seen {
    fn of(adapters: &[wgpu::Adapter]) -> Vec<Seen> {
        adapters
            .iter()
            .map(|a| a.get_info())
            .map(|i| Seen { vendor: i.vendor, device: i.device, name: i.name, integrated: i.device_type == wgpu::DeviceType::IntegratedGpu, discrete: i.device_type == wgpu::DeviceType::DiscreteGpu })
            .collect()
    }

    fn file() -> std::path::PathBuf {
        orbiters_core::paths::cache_dir().join("gpus.json")
    }

    fn load() -> Vec<Seen> {
        // (in a moment, or as at a first start: the window waits for it)
        orbiters_core::at_hand::read(Self::file()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn keep(seen: &[Seen]) {
        if Self::load() != seen {
            if let Ok(json) = serde_json::to_vec(seen) {
                let file = Self::file();
                let _ = orbiters_core::at_hand::within(move || {
                    let _ = std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(".")));
                    std::fs::write(file, json)
                });
            }
        }
    }

    /// The GPU of `kind` to list alone, from what was seen: none when none of that kind was.
    fn to_list(seen: &[Seen], kind: wgpu::DeviceType) -> Option<&Seen> {
        seen.iter().find(|s| match kind {
            wgpu::DeviceType::IntegratedGpu => s.integrated,
            wgpu::DeviceType::DiscreteGpu => s.discrete,
            _ => false,
        })
    }

    fn both_kinds(seen: &[Seen]) -> bool {
        seen.iter().any(|s| s.integrated) && seen.iter().any(|s| s.discrete)
    }
}

/// The adapter listing of this start was narrowed to one GPU ([`Seen`]): the selector then reads the kinds from what was kept.
static LISTED_ONE: AtomicBool = AtomicBool::new(false);

/// How the window's device places what it allocates (batch 1130 O): in blocks of 4 to 8 MB of graphics memory and 4 MB of
/// system memory, and anything larger in an allocation of its own, given back whole when it is dropped. wgpu's
/// `MemoryUsage` grows its blocks to 64 and 32 MB; after the 3D view of a capture had come and gone, the window kept such
/// blocks, each held by a few small textures made later (a page's pictures), and with the driver's own pools 186 MB more
/// commit and 112 MB more graphics memory than before it opened (`--gpu-bench tour`, release build, RTX 4080).
pub const WINDOW_MEMORY: wgpu::MemoryHints = wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (4 << 20)..(8 << 20) };

/// The DX12 swap chain kind for the window on Windows: DirectComposition (`DxgiFromVisual`) by default to avoid
/// Windows 11 DWM / hardware MPO flip-model z-order glitches on HWND swap chains, while honoring
/// `WGPU_DX12_PRESENTATION_SYSTEM` (e.g. `hwnd`) as an explicit override.
#[cfg(windows)]
fn dx12_presentation_system(from_env: Option<wgpu::Dx12SwapchainKind>) -> wgpu::Dx12SwapchainKind {
    from_env.unwrap_or(wgpu::Dx12SwapchainKind::DxgiFromVisual)
}

/// What the window draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Gpu(WindowGpu),
    /// Windows' own drawing on the processor (WARP): what is left when the window opened on no graphics card. The same picture, slower.
    Software,
}

/// The kind of adapter the window draws on for `on`.
fn kind_of(on: On) -> wgpu::DeviceType {
    match on {
        On::Gpu(WindowGpu::IntegratedGpu) => wgpu::DeviceType::IntegratedGpu,
        On::Gpu(WindowGpu::GraphicsCard) => wgpu::DeviceType::DiscreteGpu,
        On::Software => wgpu::DeviceType::Cpu,
    }
}

/// Whether the DX12 instance the window makes is the plain one: no backend chosen from the environment and no debug layer
/// or validation (the debug layer, enabled once a device is made, removes it).
#[cfg(windows)]
fn plain_dx12_instance() -> bool {
    let checked = wgpu::InstanceFlags::DEBUG | wgpu::InstanceFlags::VALIDATION | wgpu::InstanceFlags::GPU_BASED_VALIDATION;
    wgpu::Backends::from_env().is_none() && !wgpu::InstanceFlags::from_build_config().with_env().intersects(checked)
}

/// NVIDIA's driver keeps the shaders it compiles in a folder of the account's, and weighs how full it is as a graphics device is made. Where
/// that folder is not there (a new account; one that emptied it by hand against stutters) it goes through the whole disk of Windows instead:
/// the first window took over a minute, or was taken for one that hangs (seen 2026-12-29 on a driver of 2026). The driver makes the folder
/// itself once it is through; made before, it has nothing to go through. Nothing is made on a computer without NVIDIA's driver.
#[cfg(windows)]
pub fn room_for_nvidias_shaders() {
    let of = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from);
    // The driver goes by the profile's folder. A sandbox names the two apart; for an account they are one.
    let of_the_profile = of("USERPROFILE").map(|home| home.join("AppData").join("Local"));
    if !of("SystemRoot").is_some_and(|windows| windows.join("System32").join("nvapi64.dll").is_file()) {
        return;
    }
    for local in [of_the_profile, of("LOCALAPPDATA")].into_iter().flatten() {
        let kept = local.join("NVIDIA").join("DXCache");
        if !kept.is_dir() {
            // (refused: the start is as slow as it was)
            let _ = std::fs::create_dir_all(kept);
        }
    }
}

/// The window's first stage (batch 1230 round 2): the D3D12 device of the GPU it will draw on, made on a thread now, beside
/// what the window does before its GPU instance; the instance's listing then finds it made
/// (`wgpu::hal::dx12::make_device_early`). Only when the GPU it draws on was seen at an earlier start ([`Seen`]).
pub fn make_device_early(gpu: WindowGpu) {
    #[cfg(windows)]
    if plain_dx12_instance() {
        if let Some(one) = Seen::to_list(&Seen::load(), kind_of(On::Gpu(gpu))).cloned() {
            wgpu::hal::dx12::make_device_early(move |d| d.vendor == one.vendor && d.device == one.device);
        }
    }
    #[cfg(not(windows))]
    let _ = gpu;
}

/// The same for the avatar out on the desktop (`crate::buddy`), a process of its own that draws on the strongest GPU: its device is begun
/// while the avatar is read, that GPU alone is listed, and what the window compiled for Home is not compiled again.
#[cfg(windows)]
pub fn for_the_buddy() {
    wgpu::hal::dx12::keep_compiled_shaders(orbiters_core::paths::cache_dir().join("shaders"));
    let seen = Seen::load();
    let one = [wgpu::DeviceType::DiscreteGpu, wgpu::DeviceType::IntegratedGpu].into_iter().find_map(|kind| Seen::to_list(&seen, kind)).cloned();
    if let Some(one) = one {
        let listed = one.clone();
        wgpu::hal::dx12::expose_only_once(move |d| !d.software && d.vendor == listed.vendor && d.device == listed.device);
        wgpu::hal::dx12::make_device_early(move |d| d.vendor == one.vendor && d.device == one.device);
    }
}

/// Tells the start's trace how many shaders were compiled for the first time so far: before the stage they were compiled in is said.
pub fn say_what_was_compiled() {
    #[cfg(windows)]
    orbiters_core::start_trace::compiled(wgpu::hal::dx12::compiled_anew());
}

/// The window's GPU setup, on what `on` asks for (see the module).
pub fn options(on: On) -> WgpuConfiguration {
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backend_options = orbiters_ui::offscreen::backend_options();
    if wgpu::Backends::from_env().is_none() {
        setup.instance_descriptor.backends = if cfg!(windows) {
            wgpu::Backends::DX12
        } else if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        };
    }
    #[cfg(windows)]
    {
        setup.instance_descriptor.backend_options.dx12.presentation_system =
            dx12_presentation_system(wgpu::Dx12SwapchainKind::from_env());
    }
    let kind = kind_of(on);
    // One GPU listed, not every one (batch 1230, [`Seen`]); and what FXC compiles kept for the next start.
    #[cfg(windows)]
    let seen = {
        let seen = Seen::load();
        if on == On::Software {
            // (no driver of a graphics card is touched)
            wgpu::hal::dx12::expose_only_once(|d| d.software);
            // Direct3D's own checker, in development builds only, loses this device within a second of drawing.
            setup.instance_descriptor.flags.remove(wgpu::InstanceFlags::DEBUG);
        } else if let Some(one) = Seen::to_list(&seen, kind).cloned() {
            if wgpu::Backends::from_env().is_none() {
                LISTED_ONE.store(true, Ordering::Relaxed);
                wgpu::hal::dx12::expose_only_once(move |d| !d.software && d.vendor == one.vendor && d.device == one.device);
            }
        }
        wgpu::hal::dx12::keep_compiled_shaders(orbiters_core::paths::cache_dir().join("shaders"));
        seen
    };
    #[cfg(not(windows))]
    let seen = Vec::<Seen>::new();
    setup.native_adapter_selector = Some(Arc::new(move |adapters: &[wgpu::Adapter], surface: Option<&wgpu::Surface<'_>>| {
        let one = LISTED_ONE.load(Ordering::Relaxed) && adapters.len() == 1 && adapters[0].get_info().device_type == kind;
        if one {
            BOTH_KINDS.store(Seen::both_kinds(&seen), Ordering::Relaxed);
        } else {
            BOTH_KINDS.store(both_kinds(adapters), Ordering::Relaxed);
            if cfg!(windows) && adapters.len() > 1 {
                Seen::keep(&Seen::of(adapters));
            }
        }
        let shows = |a: &wgpu::Adapter| a.get_info().device_type == kind && surface.is_none_or(|s| a.is_surface_supported(s));
        match adapters.iter().find(|a| shows(a)) {
            Some(a) => Ok(a.clone()),
            None => select(adapters),
        }
    }));
    setup.device_descriptor = Arc::new(|adapter: &wgpu::Adapter| {
        let base = if adapter.get_info().backend == wgpu::Backend::Gl { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::default() };
        // The 3D view sorts millions of tile entries: buffers as large as the GPU allows (a limit, not an allocation).
        let gpu = adapter.limits();
        let base = wgpu::Limits { max_buffer_size: gpu.max_buffer_size, max_storage_buffer_binding_size: gpu.max_storage_buffer_binding_size, ..base };
        wgpu::DeviceDescriptor {
            label: Some("orbiters window"), // i18n: not shown
            // Its clock, where it has one: panels are glass only where the GPU keeps up (`orbiters_ui::glass::SLOW`).
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            required_limits: within(limits(base), &gpu),
            memory_hints: WINDOW_MEMORY,
            ..Default::default()
        }
    });
    WgpuConfiguration {
        wgpu_setup: setup.into(),
        // N21: install uncaptured error handling immediately after `request_device` (before `Renderer::new` and surface
        // configuration) so GPU errors during window startup never panic the main thread.
        // (The device made early, `make_device_early`, is the instance's own by now: it is let go when the start is over, `window.rs`.)
        on_device_created: Some(Arc::new(report_errors)),
        ..Default::default()
    }
}

/// `--prepare-gpu` (batch 1230 round 2): what the window's first start makes on its GPU, made with no window, so that the
/// first window after the app is installed or updated finds it there: the GPUs seen ([`Seen`]: a later start lists only
/// the one it draws on), and the shaders FXC compiles (egui's, the interface's and every background's, kept by
/// `wgpu::hal::dx12::keep_compiled_shaders`). Started by the setup when it has put the app in place
/// (`orbiters-setup`'s `prepare_gpu`). Nothing is drawn or shown.
pub fn prepare() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use eframe::egui_wgpu::WgpuSetup;
    use orbiters_reconstruct::gpu::block_on;
    let config = options(On::Gpu(orbiters_core::settings::Settings::load().window_gpu));
    let WgpuSetup::CreateNew(setup) = &config.wgpu_setup else { anyhow::bail!("the window's setup makes its own device") }; // i18n: not shown (a developer's command line)
    let instance = block_on(config.wgpu_setup.new_instance());
    let adapters = block_on(instance.enumerate_adapters(setup.instance_descriptor.backends));
    let choose = setup.native_adapter_selector.as_ref().context("no adapter selector")?; // i18n: not shown (a developer's command line)
    let adapter = choose(&adapters, None).map_err(|e| anyhow::anyhow!(e))?;
    let (device, _queue) = block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))?;
    // The window's own format (egui's choice on DX12, Vulkan and Metal): what the shaders compile does not depend on it.
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let mut renderer = eframe::egui_wgpu::Renderer::new(&device, format, eframe::egui_wgpu::RendererOptions::default());
    orbiters_ui::install_wgpu(&device, format, 1, &mut renderer.callback_resources);
    // Home's avatar, whichever it is and whatever it does.
    let pipes = orbiters_character::stage::Pipes::new(&device);
    pipes.ready(&device, [true; 3]);
    orbiters_character::acts::ACTS.iter().for_each(|act| pipes.ready_for(&device, act));
    let mut left = orbiters_ui::background::Key::every();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !left.is_empty() && std::time::Instant::now() < until {
        left.retain(|&key| !orbiters_ui::background::ahead(&device, &mut renderer.callback_resources, key, || {}));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    anyhow::ensure!(left.is_empty(), "backgrounds not made in 30 s: {left:?}"); // i18n: not shown (a developer's command line)
    Ok(())
}

/// The window's GPU allocations and egui's textures by name, for [`crate::ram_alloc::dump_every`].
#[cfg(all(windows, feature = "ram-study", not(test)))]
pub(crate) fn held_by_the_gpu(cc: &eframe::CreationContext<'_>) -> impl Fn() -> String + Send + 'static {
    let (device, ctx) = (cc.wgpu_render_state.as_ref().map(|r| r.device.clone()), cc.egui_ctx.clone());
    move || {
        use std::fmt::Write;
        let mut out = String::new();
        if let Some(r) = device.as_ref().and_then(|d| d.generate_allocator_report()) {
            let _ = writeln!(out, "GPU {} KB used of {} KB in {} blocks", r.total_allocated_bytes >> 10, r.total_reserved_bytes >> 10, r.blocks.len());
            let mut all: Vec<_> = r.allocations.iter().map(|a| (a.size >> 10, a.name.clone())).collect();
            all.sort_by_key(|a| std::cmp::Reverse(a.0));
            for (kb, name) in all.iter().take(60) {
                let _ = writeln!(out, "  gpu {kb} KB {name}");
            }
        }
        let textures = ctx.tex_manager();
        let textures = textures.read();
        let mut all: Vec<_> = textures.allocated().map(|(_, m)| (m.bytes_used() >> 10, m.size, m.name.clone())).collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.0));
        let _ = writeln!(out, "textures {} of {} KB", all.len(), all.iter().map(|a| a.0).sum::<usize>());
        for (kb, size, name) in all.iter().take(60) {
            let _ = writeln!(out, "  texture {kb} KB {size:?} {name}");
        }
        out
    }
}

/// A device on the processor's integrated GPU for the 3D view's splats while the window draws on the graphics card
/// (`settings::ViewGpu`), with the window's limits and small memory blocks.
pub fn integrated_device() -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    use anyhow::Context as _;
    let backends = wgpu::Backends::from_env().unwrap_or(if cfg!(windows) {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    });
    let backend_options = orbiters_ui::offscreen::backend_options();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, backend_options, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    use orbiters_reconstruct::gpu::block_on;
    let adapter = block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .find(|a| a.get_info().device_type == wgpu::DeviceType::IntegratedGpu)
        .with_context(|| orbiters_i18n::tr("no integrated GPU"))?;
    let gpu = adapter.limits();
    let base = wgpu::Limits { max_buffer_size: gpu.max_buffer_size, max_storage_buffer_binding_size: gpu.max_storage_buffer_binding_size, ..wgpu::Limits::default() };
    let desc = wgpu::DeviceDescriptor { label: Some("orbiters 3D view"), required_limits: within(limits(base), &gpu), memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() }; // i18n: not shown
    let (device, queue) = block_on(adapter.request_device(&desc)).map_err(|e| anyhow::anyhow!("{}: {e}", adapter.get_info().name))?;
    report_errors(&device);
    crate::cleared_memory::after_a_new_device();
    Ok((device, queue))
}

/// Limits for egui: big enough textures, and a D3D12 view heap for thousands of bind groups instead of the default
/// million (32 MB mapped at device creation).
pub fn limits(base: wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits { max_texture_dimension_2d: 8192, max_non_sampler_bindings: 16_384, ..base }
}

/// On Linux, no more than the GPU has: a small one (a Raspberry Pi 4's: textures of 4096, four colour attachments) refuses a device asked
/// with more, and the window then never opened. Every GPU that Windows and macOS run the app on has them.
fn within(wanted: wgpu::Limits, gpu: &wgpu::Limits) -> wgpu::Limits {
    if cfg!(target_os = "linux") {
        wanted.or_worse_values_from(gpu)
    } else {
        wanted
    }
}

/// The adapter driving the primary display, else the best other GPU (discrete, integrated, virtual), never the
/// software rasterizer unless it is all there is.
fn select(adapters: &[wgpu::Adapter]) -> Result<wgpu::Adapter, String> {
    #[cfg(windows)]
    if let Some((vendor, device)) = primary_display_adapter() {
        if let Some(a) = adapters.iter().find(|a| {
            let info = a.get_info();
            info.vendor == vendor && info.device == device
        }) {
            return Ok(a.clone());
        }
    }
    adapters
        .iter()
        .min_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::Cpu => 4,
        })
        .cloned()
        .ok_or_else(|| "no GPU adapter".to_string()) // i18n: not shown
}

/// PCI vendor and device id of the adapter whose output shows the primary monitor.
#[cfg(windows)]
fn primary_display_adapter() -> Option<(u32, u32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    unsafe {
        let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut j = 0;
            while let Ok(output) = adapter.EnumOutputs(j) {
                if output.GetDesc().is_ok_and(|d| d.Monitor == primary) {
                    let desc = adapter.GetDesc1().ok()?;
                    return Some((desc.VendorId, desc.DeviceId));
                }
                j += 1;
            }
            i += 1;
        }
    }
    None
}

/// Tests that use a GPU: one at a time in the test process, each on a device of the platform's own backend only.
/// (night5: GPU tests run at once, each on its own device of every backend wgpu knows, OpenGL included, stalled the
/// test process for ever 4 times in 10 rounds; the app itself never makes an OpenGL device on Windows.)
#[cfg(test)]
pub mod testing {
    use eframe::wgpu;
    use std::sync::{Mutex, MutexGuard};
    use std::time::Duration;

    static GPU: Mutex<()> = Mutex::new(());

    /// The GPU, for this test alone while the guard lives.
    pub fn lock() -> MutexGuard<'static, ()> {
        GPU.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The backends tests use: the platform's own (DX12 on Windows), never OpenGL.
    pub fn backends() -> wgpu::Backends {
        if cfg!(windows) {
            wgpu::Backends::DX12
        } else if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN
        }
    }

    /// How long a test waits for its device.
    const SET_UP: Duration = Duration::from_secs(30);

    /// A device for the test `what`, with the GPU held for it (None: no GPU here, the test passes as before). Its set-up
    /// fails, naming `what`, instead of waiting for ever.
    pub fn device(what: &str) -> Option<(wgpu::Device, wgpu::Queue, MutexGuard<'static, ()>)> {
        let held = lock();
        let (device, queue) = fresh(what)?;
        Some((device, queue, held))
    }

    /// [`device`]'s, of an instance of its own, beside one the test holds the GPU with.
    pub fn fresh(what: &str) -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: backends(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
        use orbiters_reconstruct::gpu::block_on_within;
        let adapter = block_on_within(&format!("{what}: the GPU adapter"), SET_UP, instance.request_adapter(&Default::default())).unwrap_or_else(|e| panic!("{e}")).ok()?;
        block_on_within(&format!("{what}: the GPU device"), SET_UP, adapter.request_device(&Default::default())).unwrap_or_else(|e| panic!("{e}")).ok()
    }

    /// A device of Windows' own drawing on the processor, which [`super::take_away`] takes with no graphics card touched. It is the process's only one: hold
    /// [`lock`]. None where there is none.
    #[cfg(windows)]
    pub fn software() -> Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
        use orbiters_reconstruct::gpu::block_on;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: backends(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: true, ..Default::default() })).ok()?;
        let (device, queue) = block_on(adapter.request_device(&Default::default())).ok()?;
        Some((adapter, device, queue))
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui_wgpu::{self, wgpu, WgpuSetup};
    use orbiters_core::settings::WindowGpu;

    /// The window opened nowhere on a GPU below WebGPU's own limits (Linux on a small computer); elsewhere what is asked stays as it was.
    #[test]
    fn a_small_gpu_is_asked_for_no_more_than_it_has() {
        let small = wgpu::Limits { max_texture_dimension_2d: 4096, max_color_attachments: 4, ..wgpu::Limits::default() };
        let asked = super::within(super::limits(wgpu::Limits::default()), &small);
        let here = cfg!(target_os = "linux");
        assert_eq!((asked.max_texture_dimension_2d, asked.max_color_attachments), if here { (4096, 4) } else { (8192, 8) });
        assert_eq!(asked.max_non_sampler_bindings, super::limits(wgpu::Limits::default()).max_non_sampler_bindings.min(if here { small.max_non_sampler_bindings } else { u32::MAX }));
    }

    /// Production 60075: an old `dxcompiler.dll` of another program's compiled the window's shaders, and refused the avatar's.
    #[test]
    fn another_programs_shader_compiler_is_not_taken() {
        let config = super::options(super::On::Gpu(WindowGpu::IntegratedGpu));
        let WgpuSetup::CreateNew(setup) = &config.wgpu_setup else { unreachable!() };
        assert!(matches!(setup.instance_descriptor.backend_options.dx12.shader_compiler, wgpu::Dx12Compiler::Fxc));
    }

    /// Batch 1230: the GPU listed alone is the first seen of the kind asked for; none of that kind lists all of them.
    #[test]
    fn one_gpu_is_listed_from_what_was_seen() {
        use super::Seen;
        let gpu = |name: &str, integrated, discrete| Seen { vendor: 1, device: name.len() as u32, name: name.into(), integrated, discrete };
        let here = [gpu("RTX", false, true), gpu("UHD 770", true, false), gpu("Basic Render Driver", false, false)];
        assert_eq!(Seen::to_list(&here, wgpu::DeviceType::DiscreteGpu).map(|s| s.name.as_str()), Some("RTX"));
        assert_eq!(Seen::to_list(&here, wgpu::DeviceType::IntegratedGpu).map(|s| s.name.as_str()), Some("UHD 770"));
        assert!(Seen::both_kinds(&here));
        let card_only = [gpu("RTX", false, true), gpu("Basic Render Driver", false, false)];
        assert!(Seen::to_list(&card_only, wgpu::DeviceType::IntegratedGpu).is_none(), "none of that kind: all are listed");
        assert!(!Seen::both_kinds(&card_only));
        assert!(Seen::to_list(&[], wgpu::DeviceType::DiscreteGpu).is_none(), "nothing seen yet: all are listed");
    }

    /// Batch 1209: after DXGI_ERROR_DEVICE_REMOVED the window panicked in egui-wgpu ("Failed to create staging buffer for
    /// index data"). A device lost (here by `destroy`, which goes through the same lost callback as a driver reset)
    /// is seen by the window's watch, and egui's renderer draws a frame on it without a panic, saying it found no
    /// staging buffer. On this computer's GPU (skipped without one).
    #[test]
    fn a_lost_device_is_seen_and_draws_no_panic() {
        let Some((device, queue, _held)) = super::testing::device("a lost device") else {
            eprintln!("no GPU: skipped");
            return;
        };
        super::report_errors(&device);
        let renderer = std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default())));
        let loss = super::Loss { renderer: Some(renderer.clone()), ..super::Loss::watch(&device) };
        assert_eq!(loss.lost(), None);
        device.destroy();
        let _ = device.poll(wgpu::PollType::Poll);
        assert_eq!(loss.lost(), Some("destroyed"), "the lost callback came");
        // A frame of egui on the dead device: a triangle's indices and vertices.
        let mesh = egui::epaint::Mesh {
            indices: vec![0, 1, 2],
            vertices: vec![egui::epaint::Vertex { pos: egui::pos2(0.0, 0.0), uv: egui::pos2(0.0, 0.0), color: egui::Color32::WHITE }; 3],
            texture_id: egui::TextureId::default(),
        };
        let jobs = [egui::ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: egui::epaint::Primitive::Mesh(mesh) }];
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [64, 64], pixels_per_point: 1.0 };
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.write().update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
        assert!(renderer.read().staging_failed(), "no staging buffer on a lost device, and no panic");
        // The renderer alone tells it too (a loss the callback has not said yet).
        let by_renderer = super::Loss { renderer: Some(renderer), ..Default::default() };
        assert_eq!(by_renderer.lost(), Some("no staging buffer"));
        // Production 57358, 57376: what is first drawn between the loss and the window's new start makes its buffers then, and
        // wgpu's own `create_buffer_init` panics there. So does a second renderer, as the blur's.
        orbiters_ui::glow::install(&device, wgpu::TextureFormat::Bgra8Unorm, 1, &mut egui_wgpu::CallbackResources::default());
        let late = egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default());
        assert!(late.staging_failed(), "a renderer made on a lost device says so");
    }

    /// Production, 2027-01-01: the driver suspended the graphics card, and the next letter's picture ended the window. What is written to a texture or a
    /// buffer first after the loss is the first that can know of it: wgpu unwrapped it (vendor/wgpu-core/ORBITERS.md). Without that change this panics.
    #[cfg(windows)]
    #[test]
    fn a_card_taken_away_ends_nothing() {
        let _gpu = super::testing::lock();
        let size = wgpu::Extent3d { width: 8, height: 8, depth_or_array_layers: 1 };
        let buffer = |device: &wgpu::Device, mapped| device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 256, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::VERTEX, mapped_at_creation: mapped });
        for first in ["a picture of egui's", "a texture", "a buffer", "a buffer filled before", "a picture sent"] {
            let Some((_adapter, device, queue)) = super::testing::software() else {
                eprintln!("no software adapter: skipped");
                return;
            };
            super::report_errors(&device);
            let loss = super::Loss::watch(&device);
            let mut renderer = egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default());
            let letters = egui::epaint::ImageDelta::full(egui::ColorImage::filled([8, 8], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
            renderer.update_texture(&device, &queue, egui::TextureId::default(), &letters);
            let texture = device.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::COPY_DST, view_formats: &[] });
            let (plain, filled) = (buffer(&device, false), buffer(&device, true));
            // (All of it is sent and done, as in a window that rests: the next write begins a list.)
            queue.submit([]);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            super::take_away(&device);
            assert!(super::taken_away(&device) && loss.lost().is_none(), "nobody has asked anything of it yet");
            match first {
                "a picture of egui's" => renderer.update_texture(&device, &queue, egui::TextureId::default(), &letters),
                "a texture" => queue.write_texture(texture.as_image_copy(), &[7; 256], wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(32), rows_per_image: None }, size),
                "a buffer" => queue.write_buffer(&plain, 0, &[1; 64]),
                "a buffer filled before" => filled.unmap(),
                _ => {
                    queue.submit([device.create_command_encoder(&Default::default()).finish()]);
                }
            }
            // What a frame that is on its way still does.
            renderer.update_texture(&device, &queue, egui::TextureId::default(), &letters);
            queue.write_buffer(&plain, 0, &[1; 64]);
            queue.submit([device.create_command_encoder(&Default::default()).finish()]);
            let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) });
            assert_eq!(loss.lost(), Some("lost by the driver"), "{first}: the window knows, and starts again");
            drop((renderer, texture, plain, filled));
        }
    }

    /// Batch 1130 O (vendor/egui-wgpu/ORBITERS.md): the window's render state keeps only the adapter it draws on (each
    /// adapter kept held an idle D3D12 device on its GPU), and Settings still knows whether the computer has both kinds of
    /// GPU. On this computer's GPUs (skipped without one).
    #[test]
    fn the_window_keeps_only_the_gpu_it_draws_on() {
        let _gpu = super::testing::lock();
        let config = super::options(super::On::Gpu(WindowGpu::GraphicsCard));
        let WgpuSetup::CreateNew(setup) = &config.wgpu_setup else { unreachable!() };
        let instance = orbiters_reconstruct::gpu::block_on(config.wgpu_setup.new_instance());
        let every = orbiters_reconstruct::gpu::block_on(instance.enumerate_adapters(setup.instance_descriptor.backends));
        if every.is_empty() {
            eprintln!("no GPU adapter: skipped");
            return;
        }
        let both = super::both_kinds(&every);
        drop(every);
        let state = orbiters_reconstruct::gpu::block_on(egui_wgpu::RenderState::create(&config, &instance, None, Default::default())).expect("the window's GPU");
        assert_eq!(state.available_adapters.len(), 1, "only the adapter in use is kept");
        assert_eq!(state.available_adapters[0].get_info(), state.adapter.get_info());
        let adapter = super::Adapter::of(&state.adapter, &state.available_adapters);
        assert_eq!(adapter.choice, both, "Settings' choice of GPU as before");
    }

    #[cfg(windows)]
    #[test]
    fn windows_presents_through_direct_composition_by_default_with_env_override() {
        assert_eq!(super::dx12_presentation_system(None), wgpu::Dx12SwapchainKind::DxgiFromVisual);
        assert_eq!(
            super::dx12_presentation_system(Some(wgpu::Dx12SwapchainKind::DxgiFromHwnd)),
            wgpu::Dx12SwapchainKind::DxgiFromHwnd
        );
        assert_eq!(
            super::dx12_presentation_system(Some(wgpu::Dx12SwapchainKind::DxgiFromVisual)),
            wgpu::Dx12SwapchainKind::DxgiFromVisual
        );
        if wgpu::Dx12SwapchainKind::from_env().is_none() {
            for gpu in [WindowGpu::GraphicsCard, WindowGpu::IntegratedGpu] {
                let config = super::options(super::On::Gpu(gpu));
                let WgpuSetup::CreateNew(setup) = &config.wgpu_setup else { unreachable!() };
                assert_eq!(
                    setup.instance_descriptor.backend_options.dx12.presentation_system,
                    wgpu::Dx12SwapchainKind::DxgiFromVisual,
                    "DirectComposition default for {gpu:?}"
                );
            }
        }
    }

    /// N21: `report_errors_for` sets its OOM flag on `wgpu::Error::OutOfMemory` and leaves it false for
    /// validation/internal errors.
    #[test]
    fn report_errors_for_sets_oom_flag_only_on_out_of_memory() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        let oom = AtomicBool::new(false);
        let count = AtomicU64::new(0);
        let dummy = || Box::new(std::io::Error::other("synthetic")) as Box<dyn std::error::Error + Send + Sync>;

        super::handle_gpu_error("3D worlds", &oom, &count, wgpu::Error::Validation { source: dummy(), description: "bad binding".into() });
        assert!(!oom.load(Ordering::SeqCst));
        assert_eq!(count.load(Ordering::Relaxed), 1);

        super::handle_gpu_error("3D worlds", &oom, &count, wgpu::Error::Internal { source: dummy(), description: "driver internal".into() });
        assert!(!oom.load(Ordering::SeqCst));
        assert_eq!(count.load(Ordering::Relaxed), 2);

        super::handle_gpu_error("3D worlds", &oom, &count, wgpu::Error::OutOfMemory { source: dummy() });
        assert!(oom.load(Ordering::SeqCst), "OutOfMemory must flip the OOM flag");
        assert_eq!(count.load(Ordering::Relaxed), 3);
    }

    /// The log says what the GPU refused, briefly, and nothing of the person's.
    #[test]
    fn an_errors_words_are_in_the_log_without_folders() {
        let said = |text: &str| super::Said::of(&wgpu::Error::Validation { source: Box::new(std::io::Error::other("synthetic")), description: text.into() }).0;
        let refused = said("Validation Error\n\nCaused by:\n  In Queue::submit\n    Buffer with 'orbiters meter' label is still mapped\n");
        assert!(refused.contains("In Queue::submit Buffer with 'orbiters meter' label is still mapped"), "{refused}");
        let folder = said(r"compiling C:\Users\Somebody\AppData\Local\x.hlsl failed");
        assert!(!folder.contains("Somebody") && folder.contains("failed"), "{folder}");
        assert!(said(&"a word ".repeat(100)).chars().count() <= super::Said::MOST);
    }

    /// N21: window startup error classification names OOM and shader translation with closed-set log words.
    #[test]
    fn classify_startup_error_names_renderer_init_oom_and_shader_translation() {
        use egui_wgpu::WgpuError;
        let dummy = || Box::new(std::io::Error::other("synthetic")) as Box<dyn std::error::Error + Send + Sync>;

        let oom = super::classify_startup_error(&WgpuError::RendererInitError(wgpu::Error::OutOfMemory { source: dummy() }));
        assert_eq!(oom, super::StartupFailure { stage: "renderer init", kind: "out of memory", out_of_memory: true });

        let dx12_oom = super::classify_startup_error(&WgpuError::RendererInitError(wgpu::Error::Internal {
            source: dummy(),
            description: "DX12 shader translation failed: 0x8007000E".into(),
        }));
        assert_eq!(dx12_oom, super::StartupFailure { stage: "renderer init", kind: "out of memory", out_of_memory: true });

        let shader = super::classify_startup_error(&WgpuError::RendererInitError(wgpu::Error::Internal {
            source: dummy(),
            description: "shader translation failed".into(),
        }));
        assert_eq!(shader, super::StartupFailure { stage: "renderer init", kind: "shader translation", out_of_memory: false });

        let fmt = super::classify_startup_error(&WgpuError::NoSurfaceFormatsAvailable);
        assert_eq!(fmt, super::StartupFailure { stage: "surface format", kind: "no surface format", out_of_memory: false });
    }

    /// N21: `egui-wgpu`'s `RenderState::create` invokes `on_device_created` before `Renderer::new` and captures GPU
    /// errors inside `Renderer::new` via error scopes, returning `Err(WgpuError::RendererInitError(_))` instead of
    /// panicking on wgpu's default uncaptured error handler.
    #[test]
    fn render_state_installs_device_error_handler_before_renderer_new_and_captures_errors() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let _gpu = super::testing::lock();
        let backends = super::testing::backends();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let Ok(adapter) = orbiters_reconstruct::gpu::block_on(instance.request_adapter(&Default::default())) else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let Ok((device, queue)) = orbiters_reconstruct::gpu::block_on(adapter.request_device(&Default::default())) else {
            eprintln!("no GPU device: skipped");
            return;
        };
        // Destroy the device before RenderState::create so Renderer::new fails inside wgpu instead of succeeding.
        // Without error scopes / handler before Renderer::new, wgpu panics on the main thread.
        device.destroy();
        let _ = device.poll(wgpu::PollType::Poll);

        let hook_called = Arc::new(AtomicBool::new(false));
        let hook_flag = hook_called.clone();
        let config = egui_wgpu::WgpuConfiguration {
            wgpu_setup: WgpuSetup::Existing(egui_wgpu::WgpuSetupExisting {
                instance: instance.clone(),
                adapter,
                device,
                queue,
            }),
            on_device_created: Some(Arc::new(move |dev| {
                hook_flag.store(true, Ordering::SeqCst);
                super::report_errors(dev);
            })),
            ..Default::default()
        };
        let result = orbiters_reconstruct::gpu::block_on(egui_wgpu::RenderState::create(&config, &instance, None, Default::default()));
        assert!(hook_called.load(Ordering::SeqCst), "on_device_created must run before Renderer::new");
        assert!(
            matches!(result, Err(egui_wgpu::WgpuError::RendererInitError(_))),
            "destroyed device must return Err(RendererInitError) instead of panicking",
        );
    }
}
