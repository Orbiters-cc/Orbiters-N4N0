//! The window process (`orbiters-desktop --window --service <port> <token>`): the egui window on wgpu, fed by
//! the tray service over the IPC link. It exists only while the window is open; closing it frees its GPU memory.

use crate::app::{self, App};
use crate::backend::{Ctl, Remote};
use crate::gpu;
use crate::ipc::{Client, Endpoint, Role};
use anyhow::Context as _;
use orbiters_core::app_log::OrLog as _;
use std::sync::Arc;

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let endpoint = Endpoint::from_args(args).context("--window needs --service <port> <token>")?;
    let splash = args.iter().any(|a| a == "--splash");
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
    let client = Client::connect(&endpoint, Role::Window)?;
    orbiters_core::start_trace::mark("linked");
    let gate = client.gate();
    let backend: Ctl = Arc::new(Remote(client));
    crate::member::through(backend.clone());
    crate::usage::forward(backend.clone());
    let viewport = egui::ViewportBuilder::default()
        .with_title("Orbiters - N4N0")
        .with_app_id("orbiters-desktop")
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([1040.0, 700.0])
        .with_icon(app::window_icon());
    // `--link-smoke` starts a window to read what its link holds, on a computer someone may be using: it does not take
    // the foreground. The service never passes this.
    let viewport = if args.iter().any(|a| a == "--no-focus") { viewport.with_active(false) } else { viewport };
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
    let mut wgpu_options = gpu::options(backend.view().settings.window_gpu);
    #[cfg(windows)]
    {
        wgpu_options.should_present = Some(Arc::new(move || gate.should_present()));
    }
    #[cfg(not(windows))]
    let _ = gate;
    // The start trace's stages of the GPU's start (vendor/egui-wgpu): the first frame shown ends the window's start.
    wgpu_options.on_stage = Some(Arc::new(|stage| {
        if stage == "presented" {
            orbiters_core::start_trace::done("window", stage);
        } else {
            orbiters_core::start_trace::mark(stage);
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
            orbiters_core::start_trace::mark("event loop");
        })),
        #[cfg(not(target_os = "macos"))]
        event_loop_builder: Some(Box::new(|_| orbiters_core::start_trace::mark("event loop"))),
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
    orbiters_core::start_trace::mark("viewport");
    match eframe::run_native("Orbiters - N4N0", options, Box::new(move |cc| Ok(Box::new(App::new(cc, backend, splash))))) {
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
