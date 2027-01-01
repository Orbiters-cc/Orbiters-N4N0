//! The window process (`orbiters-desktop --window --service <port> <token>`): the egui window on wgpu, fed by
//! the tray service over the IPC link. It exists only while the window is open; closing it frees its GPU memory.

use crate::app::{self, App};
use crate::backend::{Ctl, Remote};
use crate::gpu;
use crate::ipc::{Client, Endpoint, Role};
use anyhow::Context as _;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::settings::WindowGpu;
use orbiters_core::locks::*;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

const TITLE: &str = "Orbiters - N4N0";

/// The window was shown on its ground, at its place, before its GPU started: it is not placed again.
#[cfg(windows)]
static ON_ITS_GROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the window is on screen already, where the person left it.
#[cfg(windows)]
pub fn on_its_ground() -> bool {
    ON_ITS_GROUND.load(std::sync::atomic::Ordering::Relaxed)
}

/// Shows this thread's window, just made, where the person left it, with its plain ground.
#[cfg(windows)]
/// `through`: the desktop is seen through it, so its ground is Windows' own work too, before anything is drawn ([`crate::see_through::begin`]).
fn show_on_its_ground(ground: egui::Color32, through: Option<(u8, u8)>, active: bool) {
    let Some(hwnd) = orbiters_ui::first_window::own_window(TITLE) else { return };
    let placed = crate::window_place::load().and_then(|p| crate::window_place::fit(&p, &crate::window_place::win::screens()));
    if let Some(p) = &placed {
        crate::window_place::win::put(hwnd, &crate::window_place::Placement { maximized: false, ..*p });
    }
    if let Some(told) = through {
        crate::see_through::begin(hwnd, ground, told, orbiters_ui::first_window::scale_of(hwnd));
    }
    orbiters_ui::first_window::show_ground(hwnd, through.is_none().then_some(ground), active, placed.is_some_and(|p| p.maximized));
    ON_ITS_GROUND.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// A ground's colour as the service writes it on the window's command line (`--ground 09090b`).
pub fn ground_word(c: egui::Color32) -> String {
    format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The ground the service told its window; none from an older service (then the window shows with its first frame).
fn ground_from_args(args: &[String]) -> Option<egui::Color32> {
    let at = args.iter().position(|a| a == "--ground")?;
    let word = args.get(at + 1).filter(|w| w.len() == 6)?;
    let c = u32::from_str_radix(word, 16).ok()?;
    Some(egui::Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
}

/// The link begun before all else ([`link_first`]).
static FIRST: Mutex<Option<JoinHandle<anyhow::Result<Arc<Client>>>>> = Mutex::new(None);

/// The first a window's process does (`args`: the whole command line): its link, on a thread. Whatever of its start is held after that (a file
/// an antivirus looks at, a lock, a driver), the service hears where it stands, and why; a process that never linked said nothing for 60 s
/// (60317, 60388, 60389). Only where the service told the graphics card: it listens then, or is about to. It touches no file.
pub fn link_first(args: &[String]) {
    let Some(("--window", args)) = args.split_first().map(|(mode, args)| (mode.as_str(), args)) else { return };
    let Some(endpoint) = Endpoint::from_args(args).filter(|_| gpu_from_args(args).is_some()) else { return };
    // (what `--say-state` prints begins with the link's first state: main has yet to read it)
    if args.iter().any(|a| a == "--say-state") {
        return;
    }
    begins(args);
    let link = move || {
        let client = Client::connect(&endpoint, Role::Window);
        orbiters_core::start_trace::stage("linked");
        client
    };
    *FIRST.locked() = std::thread::Builder::new().name("window-link".into()).spawn(link).ok();
}

/// This thread is the window's own; and what a test makes go wrong before it links.
fn begins(args: &[String]) {
    #[cfg(windows)]
    let calls = |thread| crate::overlay::stall::stack::Calls::of(thread).to_string();
    #[cfg(not(windows))]
    let calls = |_| String::new();
    crate::window_up::begin(crate::pages::working_now, calls, args.iter().any(|a| a == "--no-focus"));
    if crate::window_up::test_word("fail") || gpu_from_args(args) != Some(gpu::On::Software) && crate::window_up::test_word("card") {
        std::process::exit(0);
    }
    if crate::window_up::test_word("silent") {
        crate::children::hang_here();
    }
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let endpoint = Endpoint::from_args(args).context("--window needs --service <port> <token>")?;
    let first = FIRST.locked().take();
    if first.is_none() {
        begins(args);
    }
    // Whoever opened a page waits for its captures.
    orbiters_core::bundle::listed_for_a_person();
    // The GPU's device first, on a thread, when the service told which GPU (batch 1230 round 2). Not when it told the ground too: the
    // window then shows first and the device comes right after it (below). Side by side, the graphics driver's loading held the
    // window's creation up on a busy computer, until the device was made (750 ms once, batch 1236).
    let told_gpu = gpu_from_args(args);
    let ground = ground_from_args(args).filter(|_| cfg!(windows));
    // Not by a window that follows one that did not come up: it does its start in another order.
    let early = match told_gpu {
        Some(gpu::On::Gpu(gpu)) if !args.iter().any(|a| a == NOT_EARLY) => Some(gpu),
        _ => None,
    };
    if let (Some(gpu), None) = (early, ground) {
        gpu::make_device_early(gpu);
    }
    // What a Library move interrupted by closing the window left, on a worker: never in the way of starting. Here and not
    // in the service, which goes on running after its window closed: a move runs in this process, so closing the window is
    // what ends one, and opening it again is the next start. Screenshot runs and benches never come through here.
    // Not in a process given a folder of its own (`--sandbox`, by `--link-smoke`): it knows none of the person's
    // projects, and must not judge their caches.
    let sandboxed = args.iter().any(|a| a == "--sandbox");
    if !sandboxed {
        let working = crate::pages::Working::begin();
        std::thread::Builder::new().name("unity-cache-orphans".into()).spawn(move || {
            // Work of the window (it removes caches): the window does not close to the tray meanwhile.
            let _working = working;
            orbiters_projects::discovery::low_priority();
            let swept = orbiters_projects::storage::remove_orphans(&std::sync::atomic::AtomicBool::new(false));
            for cache in &swept.removed {
                log_info!("removed the cache an interrupted repair left: {}", cache.display());
            }
            for (path, why) in &swept.failed {
                log_warn!("could not remove {}: {why}", path.display(), why = why);
            }
        }).or_log("a thread could not be started");
    }
    #[cfg(target_os = "macos")]
    crate::mac::stay_awake();
    // The service starts its window before it listens when it is told the GPU (`--gpu`, batch 1230): the link is made on a
    // thread meanwhile, beside the GPU's start, and taken when the app is made. Otherwise (a window started by an older
    // service, a test) it is made first, as before.
    let link = match told_gpu {
        Some(_) => {
            let endpoint = endpoint.clone();
            Link::Coming(std::thread::Builder::new().name("window-first-state".into()).spawn(move || {
                let client = match first {
                    Some(first) => first.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the link to the service failed"))), // i18n: not shown (the window's log)
                    None => {
                        let client = Client::connect(&endpoint, Role::Window);
                        orbiters_core::start_trace::stage("linked");
                        client
                    }
                };
                // (small files, for Home's first picture: in a moment, or that is without them)
                let _ = orbiters_core::at_hand::within(crate::pages::home::seen::read);
                if let Ok(client) = &client {
                    crate::home_character::ahead::begin(&client.snapshot());
                }
                client
            })?)
        }
        None => {
            crate::pages::home::seen::read();
            let client = Client::connect(&endpoint, Role::Window)?;
            orbiters_core::start_trace::stage("linked");
            Link::Made(client)
        }
    };
    // The gate that holds presenting while the window is covered: the link's, once there is one.
    let gate: Arc<std::sync::OnceLock<Arc<crate::win_cover::Gate>>> = Arc::default();
    if let Link::Made(client) = &link {
        let _ = gate.set(client.gate());
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_app_id("orbiters-desktop")
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([1040.0, 700.0])
        .with_icon(app::window_icon());
    // `--link-smoke` starts a window to read what its link holds, on a computer someone may be using: it does not take
    // the foreground. The service never passes this.
    let viewport = if args.iter().any(|a| a == "--no-focus") { viewport.with_active(false) } else { viewport };
    // The desktop shows through it: known when it is made, or never.
    let viewport = if args.iter().any(|a| a == crate::see_through::ARGUMENT) {
        crate::see_through::made();
        #[cfg(windows)]
        eframe::wgpu::hal::dx12::leave_room_behind();
        viewport.with_transparent(true)
    } else {
        viewport
    };
    // (Where no blur was told, by an older service, the window shows with its first frame.)
    #[cfg(windows)]
    let through = crate::see_through::from_args(args);
    #[cfg(windows)]
    let ground = ground.filter(|_| through.is_some() || !crate::see_through::is_made());
    // Where the person left it (batch 1228 N5). On Windows the window is put there before it first shows (`App::new`, fitted
    // to the screens there are now, in their pixels); elsewhere it is made there, in points (macOS keeps a window's title bar
    // on a screen by itself).
    #[cfg(not(windows))]
    let placed = crate::window_place::load();
    #[cfg(not(windows))]
    let viewport = match &placed {
        Some(p) => viewport
            .with_position([p.rect.left as f32, p.rect.top as f32])
            .with_inner_size([p.rect.width().max(crate::window_place::MIN_PT[0]) as f32, p.rect.height().max(crate::window_place::MIN_PT[1]) as f32])
            .with_maximized(p.maximized),
        None => viewport,
    };
    #[cfg(windows)]
    let placed: Option<crate::window_place::Placement> = None;
    // The app draws its own title bar. On Windows and elsewhere, a window without decorations. On the Mac such a window
    // would lose its rounded corners, shadow and edges: a titled window keeps them, with its title bar's every part
    // hidden under the app's.
    #[cfg(not(target_os = "macos"))]
    let viewport = viewport.with_decorations(false);
    #[cfg(target_os = "macos")]
    let viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false).with_titlebar_buttons_shown(false);
    let window_gpu = match (told_gpu, &link) {
        (Some(gpu), _) => gpu,
        (None, Link::Made(client)) => gpu::On::Gpu(client.snapshot().settings.window_gpu),
        (None, Link::Coming(_)) => unreachable!("a link is made first when the GPU is not told"), // i18n: not shown (a broken promise)
    };
    let mut wgpu_options = gpu::options(window_gpu);
    #[cfg(windows)]
    {
        let gate = gate.clone();
        wgpu_options.should_present = Some(Arc::new(move || gate.get().is_none_or(|gate| gate.should_present())));
    }
    #[cfg(not(windows))]
    let _ = gate;
    // The start trace's stages of the GPU's start (vendor/egui-wgpu): the first frame shown ends the window's start.
    #[cfg(windows)]
    let active = !args.iter().any(|a| a == "--no-focus");
    wgpu_options.on_stage = Some(Arc::new(move |stage| {
        if stage == "shown" { // i18n: not shown (the start trace)
            crate::window_up::shown();
            return;
        }
        // The start is over, or lasted a minute. Not before: whatever of a D3D12 device ended while the renderer was made may be what a start
        // waited for (60151).
        if stage == "let go" { // i18n: not shown (the start trace)
            #[cfg(windows)]
            eframe::wgpu::hal::dx12::let_go_early_device();
            return;
        }
        if stage == "refused" { // i18n: not shown (the start trace)
            crate::window_up::refused();
            return;
        }
        // The window exists and nothing of the GPU does: it shows now, on its ground (batch 1236).
        #[cfg(windows)]
        if stage == "painter" { // i18n: not shown (the start trace)
            if let Some(ground) = ground {
                show_on_its_ground(ground, through, active);
                orbiters_core::start_trace::stage("ground");
                if let Some(gpu) = early {
                    gpu::make_device_early(gpu);
                }
            }
        }
        #[cfg(windows)]
        if stage == "presented" { // i18n: not shown (the start trace)
            crate::see_through::first_drawn();
        }
        crate::gpu::say_what_was_compiled();
        if stage == "presented" {
            orbiters_core::start_trace::done("window", stage); // i18n: not shown (the start trace)
        } else {
            orbiters_core::start_trace::stage(stage);
        }
    }));
    let options = eframe::NativeOptions {
        // The application is an agent to macOS (Info.plist's LSUIElement: nothing in the Dock for the service alone): its
        // window is what makes it one with a Dock tile and a menu bar. Set by winit, when AppKit is ready for it.
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder.with_activation_policy(ActivationPolicy::Regular);
            // Its menu is ours (mac.rs).
            builder.with_default_menu(false);
            orbiters_core::start_trace::stage("event loop"); // i18n: not shown (the start trace)
        })),
        #[cfg(not(target_os = "macos"))]
        event_loop_builder: Some(Box::new(|_| orbiters_core::start_trace::stage("event loop"))), // i18n: not shown (the start trace)
        viewport,
        renderer: eframe::Renderer::Wgpu,
        // Centred the first time; after that where it was left.
        centered: placed.is_none(),
        // The GPU the settings choose: by default the integrated one, which keeps the 3D view off the game's graphics card.
        wgpu_options,
        // `orbiters_ui::install` brings its own (the system's fonts for other scripts, opened as needed): eframe's
        // stand-in would only log that it has none.
        system_font_fallback: false,
        ..Default::default()
    };
    orbiters_core::start_trace::stage("viewport");
    let made = Box::new(move |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
        let client = match link {
            Link::Made(client) => client,
            Link::Coming(thread) => thread.join().map_err(|_| anyhow::anyhow!("the link to the service failed"))??, // i18n: not shown (the window's log)
        };
        let _ = gate.set(client.gate());
        let backend: Ctl = Arc::new(Remote(client));
        crate::member::through(backend.clone());
        crate::usage::forward(backend.clone());
        #[cfg(all(windows, feature = "ram-study", not(test)))]
        crate::ram_alloc::dump_every("window", crate::gpu::held_by_the_gpu(cc));
        Ok(Box::new(App::new(cc, backend)))
    });
    match eframe::run_native(TITLE, options, made) {
        Ok(()) => Ok(()),
        Err(eframe::Error::Wgpu(err)) => {
            let failure = gpu::classify_startup_error(&err);
            log_warn!(
                "window GPU startup failed ({stage}): {kind}",
                stage = orbiters_core::app_log::Word(failure.stage),
                kind = orbiters_core::app_log::Word(failure.kind),
            );
            // Clean exit on GPU OOM / renderer pipeline init failure instead of panicking or emitting an opaque error.
            if failure.out_of_memory || matches!(err, eframe::egui_wgpu::WgpuError::RendererInitError(_)) {
                return Ok(());
            }
            Err(orbiters_core::app_log::fault(failure.stage, None, err))
        }
        Err(e) => Err(orbiters_core::app_log::fault("window startup", None, e)), // i18n: not shown (the log)
    }
}

/// The link to the service: made, or being made on a thread (`run`).
enum Link {
    Made(Arc<Client>),
    Coming(std::thread::JoinHandle<anyhow::Result<Arc<Client>>>),
}

/// The window makes its graphics device where it is due, not ahead of it.
pub const NOT_EARLY: &str = "--no-early-device";

const GPUS: [(&str, gpu::On); 3] =
    [("integrated", gpu::On::Gpu(WindowGpu::IntegratedGpu)), ("graphics-card", gpu::On::Gpu(WindowGpu::GraphicsCard)), ("software", gpu::On::Software)];

/// What the service tells its window to draw on (`--gpu <word>`): from the settings, or what did not open a window yet.
pub fn gpu_word(on: gpu::On) -> &'static str {
    GPUS.iter().find(|(_, one)| *one == on).map_or("", |(word, _)| word)
}

fn gpu_from_args(args: &[String]) -> Option<gpu::On> {
    let at = args.iter().position(|a| a == "--gpu")?;
    let word = args.get(at + 1)?;
    GPUS.iter().find(|(one, _)| one == word).map(|(_, on)| *on)
}

#[cfg(test)]
mod gpu_arg_tests {
    use super::{gpu_from_args, ground_from_args, ground_word};
    use crate::gpu::On;
    use orbiters_core::settings::WindowGpu;

    #[test]
    fn the_gpu_told_is_read_and_an_unknown_one_is_not() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(gpu_from_args(&args(&["--window", "--gpu", "integrated"])), Some(On::Gpu(WindowGpu::IntegratedGpu)));
        assert_eq!(gpu_from_args(&args(&["--gpu", "graphics-card", "--sandbox", "x"])), Some(On::Gpu(WindowGpu::GraphicsCard)));
        for (word, on) in super::GPUS {
            assert_eq!((super::gpu_word(on), gpu_from_args(&args(&["--gpu", word]))), (word, Some(on)));
        }
        assert_eq!(gpu_from_args(&args(&["--gpu", "other"])), None);
        assert_eq!(gpu_from_args(&args(&["--window"])), None);
    }

    /// Batch 1236: the window is shown at the painter's first stage, and AccessKit's adapter panics on a window shown before it.
    #[test]
    fn a_screen_reader_can_be_told_of_the_window_before_it_shows() {
        let eframe = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/eframe/src/native/wgpu_integration.rs");
        let source = std::fs::read_to_string(eframe).unwrap();
        let at = |what: &str| source.find(what).unwrap_or_else(|| panic!("no {what}"));
        assert!(at("egui_winit.init_accesskit(") < at("egui_wgpu::winit::Painter::new("), "updating eframe: apply vendor/eframe/ORBITERS.md again");
    }

    /// Batch 1260: what our copies of eframe and wgpu-hal do for a see-through window. Without the first it shows a white surface of its own and never
    /// the desktop; without the second Windows refuses the tree behind it.
    #[test]
    fn a_see_through_window_has_nothing_of_its_own_before_the_desktop() {
        let read = |path: &str| std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor").join(path)).unwrap();
        assert!(read("eframe/src/native/wgpu_integration.rs").contains("with_no_redirection_bitmap(true)"), "updating eframe: apply vendor/eframe/ORBITERS.md again");
        assert!(read("wgpu-hal/src/dx12/dcomp.rs").contains("is_room_behind()"), "updating wgpu: apply vendor/wgpu-hal/ORBITERS.md again");
    }

    #[test]
    fn the_ground_told_is_the_one_read() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let c = egui::Color32::from_rgb(9, 0, 171);
        assert_eq!(ground_word(c), "0900ab");
        assert_eq!(ground_from_args(&args(&["--window", "--ground", &ground_word(c)])), Some(c));
        for not in [&["--ground"][..], &["--ground", "--no-focus"], &["--ground", "12"], &["--window"]] {
            assert_eq!(ground_from_args(&args(not)), None, "{not:?}");
        }
    }
}
