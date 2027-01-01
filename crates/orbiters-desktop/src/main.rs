//! Orbiters - N4N0: captures VRChat worlds (Spout frames with the avatar's pose strip) and what the avatar does
//! (avatar parameters, voice, sound, SteamVR tracking) into session bundles for Mixer. A small tray service
//! (controller, worker, OSC), a native egui window on wgpu in its own process while it is open, and a SteamVR
//! dashboard tab in another while SteamVR runs.

#[cfg(test)]
use orbiters_test_disk as _;

#[macro_use(log_error, log_info, log_warn)]
extern crate orbiters_core;

mod addon;
mod addon_ask;
mod app;
#[cfg(windows)]
mod buddy;
mod automation_open;
mod disk_full;
mod appearance;
mod arrange_map;
mod flight;
mod footprint_view;
mod live_graph;
mod screen_rate;
mod screen_unseen;
mod see_through;
mod status_view;
mod states_view;
mod wallpaper_picture;
mod wallpaper_video;
mod chat_bar;
mod closing_look;
mod children;
mod audio_devices;
mod away;
mod backend;
mod background_bench;
mod booster;
mod bench;
mod calcheck;
mod camera_fits;
mod automations_view;
mod eye_mirror;
mod panels_wanted;
mod capture_picture;
mod computer_screen;
mod controller;
mod coverage_window;
mod desktop_notify;
#[cfg_attr(not(windows), allow(dead_code))]
mod notify_card;
mod device;
mod devices;
mod developer_run;
mod dev_input;
mod transfer_view;
mod translate_words;
mod device_link;
mod device_pictures;
mod device_projects;
mod device_link_view;
mod drag_out;
mod drop_link;
mod hand_player;
mod home_character;
mod power;
mod own_sounds;
mod space;
mod vr_log;
#[cfg(windows)]
pub(crate) mod window_frames;
mod gpu;
mod ground_helper;
mod harness;
mod idle_frames;
mod idle_service;
mod ipc;
mod keys;
mod language;
mod last_ends;
#[cfg(target_os = "linux")]
mod linux;
mod link_between;
mod link_smoke;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(target_os = "macos", test))]
mod mac_cover;
#[cfg(target_os = "macos")]
mod mac_display;
mod mac_usb;
#[cfg(target_os = "macos")]
mod mac_update;
mod mailbox;
mod made_on;
mod media;
mod member;
mod menu_host;
mod mismatch;
mod problem_report;
mod mixer_inbox;
mod no_window;
#[cfg(windows)]
mod overlay_soak;
#[cfg(windows)]
mod vr_idle_bench;
#[cfg(target_os = "macos")]
mod headset_run;
mod osc_off;
mod osc_routes_view;
mod senses_view;
mod overlay;
mod overlay_bell;
mod perf;
mod pages;
mod presence_heatmap_ui;
mod play_intent_ui;
mod qr;
mod camera_links;
mod reconstruct;
mod roster;
mod quit_times;
mod relaunch;
mod release_notes;
mod remove_data;
mod restart_ask;
mod screenshot;
mod service;
mod shot_index;
mod single;
mod splat_export;
mod start_shots;
mod startup;
mod steamvr_start;
mod vr_space;
mod where_shown;
mod worn_face;
mod vr_start;
mod vr_tool_uninstall;
mod state;
mod streams;
mod threads;
mod cleared_memory;
mod tracking;
mod system_notice;
mod tray;
mod uninstall_cleanup;
mod update_offer;
mod update_pending;
mod upload_prep;
mod usage;
mod views;
mod launching;
mod shared_view_ui;
mod avatar_pack;
mod avatar_gun_picker;
mod parts;
mod public_avatars;
mod studio_player;
mod shared_marks;
mod avatar_gun_ui;
mod wake_offer;
mod home_ways;
mod world_notice;
mod friend_watch_ui;
mod social_notice_ui;
mod vrchat_link_ui;
mod with_n4n0;
mod invite_me;
mod world_favorites;
mod window_rest;
mod window_place;
mod win_cover;
mod worlds;
mod window;
mod window_up;
mod words;
mod worker;
#[cfg(test)]
mod layers;
#[cfg(test)]
mod lists_bench;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod sandbox_reach;
#[cfg(test)]
mod unseen;
#[cfg(all(windows, feature = "ram-study", not(test)))]
pub(crate) mod ram_alloc;
#[cfg(all(windows, feature = "ram-study", not(test)))]
#[global_allocator]
static RAM_ALLOC: ram_alloc::RamAlloc = ram_alloc::RamAlloc;
#[cfg(all(windows, not(feature = "ram-study"), not(test)))]
#[global_allocator]
static MEMORY: orbiters_core::diagnostics::Memory = orbiters_core::diagnostics::Memory;
#[cfg(test)]
mod test_alloc;
#[cfg(all(test, windows))]
mod test_crash;
#[cfg(all(test, windows))]
mod test_desktop;

/// A development build reads switches from `<its name>.env` beside it, `ORBITERS_…=value` a line: the VR sandbox's
/// shared session starts every agent's program with the session controller's own environment, so a test build cannot
/// be given its switches (`ORBITERS_TRANSLATE_ON`, …) any other way. A release build reads it only when the sandbox
/// started it (`ORBITERS_VR_SANDBOX_ROOT`, batch 1206: the release-profile proofs); otherwise never.
fn sandbox_switches() {
    if !cfg!(debug_assertions) && std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_none() {
        return;
    }
    let Some(file) = std::env::current_exe().ok().map(|e| e.with_extension("env")) else { return };
    let Ok(text) = std::fs::read_to_string(file) else { return };
    for line in text.lines() {
        if let Some((key, value)) = line.trim().split_once('=') {
            if key.starts_with("ORBITERS_") && std::env::var_os(key).is_none() {
                std::env::set_var(key, value);
            }
        }
    }
}

/// Windows: the process's multithreaded COM apartment (MTA), held from the first call until the process ends.
///
/// A thread that uses COM or WinRT objects without joining an apartment itself (Windows Graphics Capture in
/// `desk_translate::frame_of`, the translation's reading thread, the VR camera panel's frames) has the MTA only while
/// another thread is in it. When the last thread that joined it ends (the desktop's looks thread joins it with
/// `RoInitialize` and ends with its capture), COM tears the apartment down and unloads the DLLs it loaded
/// (`GraphicsCapture.dll`, `dcomp.dll`, `CoreMessaging.dll`) under the objects still in use, and windows-rs's cached
/// activation factories with them: the next call reads freed memory (the desktop tests' access violations of
/// 2026-11-22, r20/test-crash). Holding the MTA keeps every such object's code loaded. windows-rs does the same by
/// itself only when no apartment exists at its first activation.
#[cfg(windows)]
pub(crate) fn hold_the_mta() {
    static HELD: std::sync::Once = std::sync::Once::new();
    HELD.call_once(|| {
        // SAFETY: a plain call; its cookie is never handed back, so the apartment lasts as long as the process.
        if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
            log_warn!("COM: the multithreaded apartment could not be held ({e})", e = e); // i18n: not shown (a log's line)
        }
    });
}

/// A test launcher can restore the installed service with its own environment. The test switch
/// must stay in test runs, including copies of a complete install in either sandbox. Do this before
/// the first worker, setup hand-off or relaunch can inherit the service's environment.
fn installed_service_network(installed: bool) {
    if installed && orbiters_home::sandbox().is_none() && !crate::steamvr_start::sandbox_test_app()
        && std::env::var_os("ORBITERS_VRCHAT_OSCQUERY_FILE").is_none()
        && std::env::var_os("ORBITERS_SANDBOX_LOGS").is_none()
        && std::env::var_os("ORBITERS_VR_SANDBOX_LEASE").is_none()
    {
        std::env::remove_var("ORBITERS_NO_NETWORK_LISTENING");
    }
}

/// What the program (program.rs) does, and all it does.
pub fn main() -> anyhow::Result<()> {
    // The release's version, for the libraries too (orbiters-version says why it is given here).
    orbiters_version::set(env!("ORBITERS_VERSION"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    // How far a window comes before it links is read by the service, from outside.
    #[cfg(windows)]
    if args.first().is_some_and(|a| a == "--window") {
        orbiters_core::start_trace::outside::show();
    }
    // The start trace's first stage: the loader's time and the C runtime's are what comes before it.
    orbiters_core::start_trace::stage("main");
    // A double click on a shared automation: the app's window, on its page.
    let (args, automations) = automation_open::asked(args);
    // Lightweight WebView2 profile guard (`--web-guard <root> <folder> <pid>`, LF-10): runs before COM, logs or
    // diagnostics so it stays ~2 MB private RAM and 0.0% idle CPU.
    #[cfg(windows)]
    if let Some(res) = orbiters_web::maybe_run_guard(&args) {
        return res;
    }
    harness::start_allowed(&args)?;
    // A window's link before anything that waits for a file, a lock or a driver: from then on it says itself where it stands.
    window::link_first(&args);
    #[cfg(windows)]
    hold_the_mta();
    sandbox_switches();
    let private_roots = harness::prepare(&args)?;
    #[cfg(windows)]
    gpu::room_for_nvidias_shaders();
    orbiters_core::start_trace::stage("prepared"); // i18n: not shown (the start trace)
    automation_open::leave(&automations);
    if !cfg!(debug_assertions) && orbiters_core::osc::no_network_listening()
        && matches!(args.first().map(String::as_str), None | Some("--hidden" | "--page"))
        && crate::children::sandboxed_service().is_none()
    {
        installed_service_network(orbiters_update::InstallRecord::of_this_program().is_some());
    }
    if args.iter().any(|a| a == "--say-state") {
        ipc::SAY_STATE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    orbiters_core::panic_log::install();
    // The window's background painted for the menus beside VRChat, and nothing else: no log of its own, no reports.
    if args.first().map(String::as_str) == Some(ground_helper::ARGUMENT) {
        return ground_helper::serve();
    }
    // Which process of the app this is, in its log (`orbiters_core::app_log`).
    let role = args.first().and_then(|a| a.strip_prefix("--")).filter(|a| *a != "hidden" && *a != "page").unwrap_or("service");
    orbiters_core::app_log::open(&orbiters_core::paths::logs_dir(), role);
    // Its warnings, errors and panics reported to Orbiters (the app's own processes, in a release build), masked; sent by the
    // service once the person was told (`orbiters_core::diagnostics`, docs/diagnostics.md).
    orbiters_core::diagnostics::start(&orbiters_core::paths::logs_dir(), role);
    orbiters_core::diagnostics::bridge_logs();
    orbiters_core::start_trace::stage("log");
    #[cfg(target_os = "macos")]
    {
        use orbiters_core::mac_descriptors;
        if role == "service" {
            if let Err(e) = mac_descriptors::raise_limit() {
                log_warn!("this process keeps the few open files macOS allows it ({e})", e = e); // i18n: not shown (the log)
            }
        }
        if let Err(e) = mac_descriptors::guard_zero() {
            log_warn!("descriptor 0 is not guarded ({e})", e = e); // i18n: not shown (the log)
        }
    }
    #[cfg(all(windows, feature = "ram-study", not(test)))]
    if role == "service" {
        ram_alloc::dump_every("service", String::new);
    }
    // The person opened the app, and it ended before it was there.
    let mut opened = false;
    let result = match args.first().map(String::as_str) {
        Some("--screenshot") => {
            // On a thread of its own: its table of scenarios and a page's frames outgrow the main thread's 1 MB stack in
            // debug builds (screenshot::run alone takes some 700 KB there).
            let args = args[1..].to_vec();
            std::thread::Builder::new()
                .name("screenshots".into())
                .stack_size(16 << 20)
                .spawn(move || screenshot::run(&args))
                .map_err(anyhow::Error::from)
                .and_then(|t| t.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the screenshots stopped on a panic")))) // i18n: not shown (a developer's command line, in English)
        }
        // From RunOnce, at sign-in, after something died with a change of the FPS booster in force.
        Some(orbiters_booster::system::RESTORE_ARGUMENT) => controller::booster_restore_at_sign_in(),
        Some("--gpu-bench") => bench::run(&args[1..]),
        Some("--prepare-gpu") => gpu::prepare(),
        Some("--idle-frames") => idle_frames::run(&args[1..]),
        Some("--idle-service") => idle_service::run(&args[1..]),
        Some("--publish-cost") => controller::publish_cost::run(&args[1..]),
        Some("--repair-capture-pictures") => controller::picture_repair::run(&args[1..]),
        Some("--link-smoke") => link_smoke::run(&args[1..]),
        Some("--window") => window::run(&args[1..]),
        Some("--overlay") => overlay::run(&args[1..]),
        #[cfg(windows)]
        Some("--buddy") => buddy::run(&args[1..]),
        #[cfg(windows)]
        Some("--orbit-desktop") => overlay::orbit::desktop::run(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("--orbit-desktop") => overlay::orbit::desktop_mac::run(&args[1..]),
        #[cfg(target_os = "macos")]
        Some(overlay::headset::ARGUMENT) => overlay::headset::run(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("--orbit-lab") => overlay::orbit::desktop_mac::lab::run(&args[1..]),
        #[cfg(windows)]
        Some("--orbit-bench") => overlay::orbit::desktop::bench(&args[1..]),
        #[cfg(windows)]
        Some("--hand-screen-record") => overlay::orbit::desktop::hand_record::run(&args[1..]),
        #[cfg(windows)]
        Some("--orbit-paint-bench") => overlay::orbit::paint_bench::run(&args[1..]),
        #[cfg(all(windows, feature = "scroll-bench"))]
        Some("--orbit-scroll-bench") => overlay::orbit::scroll_bench::run(&args[1..], screenshot::idle_snapshot, std::sync::Arc::new(screenshot::Still)),
        #[cfg(all(windows, feature = "ram-study"))]
        Some("--ram-study") => overlay::orbit::ram_study::run(&args[1..], screenshot::idle_snapshot, std::sync::Arc::new(screenshot::Still)),
        Some("--n4n0-menu") => overlay::menu_pages::run(&args[1..]),
        Some("--world-view") => overlay::worlds::shots::run(&args[1..]),
        Some("--world-bench") => overlay::worlds::bench::run(&args[1..]),
        Some("--world-timing") => overlay::worlds::timing_lab::run(&args[1..]),
        Some("--world-sequence") => overlay::worlds::sequence::run(&args[1..]),
        Some("--n4n0-menu-strings") => overlay::menu_pages::run_strings(&args[1..]),
        Some("--prepare-upload") => upload_prep::run(&args[1..]),
        Some("--keep-projects") => controller::kept_projects::run(),
        Some(avatar_pack::ARGUMENT) => avatar_pack::run(),
        #[cfg(windows)]
        Some("--eye-picture") => overlay::eye_picture::run(&args[1..]),
        #[cfg(windows)]
        Some("--overlay-soak") => overlay_soak::run(&args[1..]),
        #[cfg(windows)]
        Some("--vr-idle-bench") => vr_idle_bench::run(&args[1..]),
        #[cfg(target_os = "macos")]
        Some("--headset-overlay-run") => headset_run::run(&args[1..]),
        Some("--hand-player-test") => hand_player::test_page::run(&args[1..], app::window_icon()),
        #[cfg(target_os = "macos")]
        Some("--apply-update") => mac_update::run(&args[1..]),
        // "Restart N4N0": waits for the app to have quit, then starts it again (relaunch.rs).
        Some(relaunch::ARGUMENT) => relaunch::run(&args[1..]),
        // Run by the uninstaller once the app has closed: what only the app knows how to undo (uninstall_cleanup.rs).
        Some(uninstall_cleanup::ARGUMENT) => uninstall_cleanup::run(&args[1..]),
        // A Mac's "Remove its data and quit" (Settings, About): once the app has quit (remove_data.rs).
        Some(remove_data::ARGUMENT) => remove_data::run(&args[1..]),
        Some("--quit") => {
            single::signal(single::Request::Quit);
            Ok(())
        }
        // (What was the add-on's own in this program once: nothing is started in its place.)
        Some(other) if other.starts_with("--bridge-") => Err(anyhow::anyhow!("{other}: that is not in this program any more")), // i18n: not shown (a command line's answer)
        // As a second launch does: the running app's window (a sandboxed service's, with `--sandbox`).
        Some("--show") => {
            single::signal(single::Request::Show);
            Ok(())
        }
        // An option this program was built without (a developer build's, another system's): never a start of the app.
        Some(other) if !harness::starts_the_app(other) => {
            #[cfg(windows)]
            harness::join_the_console();
            Err(anyhow::anyhow!("{other}: {}", harness::UNKNOWN)) // i18n: not shown (a developer's command line)
        }
        _ => {
            let start = relaunch::Relaunch::parse(&args);
            opened = !start.hidden;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| service::run(start.hidden, start.page))).unwrap_or_else(|panic| {
                // (noted already, `panic_log`)
                if opened && !service::was_there() {
                    orbiters_core::app_log::flush(std::time::Duration::from_secs(1));
                    no_window::the_app_did_not_start(None);
                }
                std::panic::resume_unwind(panic)
            })
        }
    };
    if let Err(e) = &result {
        if overlay::no_headset(e) {
            log_info!("the process ends: {e:#}", e = e); // i18n: not shown (the log)
        } else {
            log_error!("the process ends: {e:#}", e = e);
        }
        // The service's run ends on it: the next start reports that error, not an end of unknown cause.
        orbiters_core::diagnostics::ended_on_error(e);
    }
    orbiters_core::app_log::flush(std::time::Duration::from_secs(1));
    if let Some(e) = result.as_ref().err().filter(|_| opened && !service::was_there()) {
        no_window::the_app_did_not_start(Some(format!("{e:#}")));
    }
    if let Some(private_roots) = private_roots { private_roots.cleanup()?; }
    // The window is over and all of it saved. Going on to the end of `main`, Windows would stop every other thread first (the one that sees
    // to it that a closed window is gone too, `ipc::leave_from_now`) and then tell each library: a graphics driver held there kept the
    // process and its link to the service, and the app opened again asked a window of which nothing answered (production 59931, 60073).
    if role == "window" && result.is_ok() {
        ipc::end_here(0);
    }
    result
}

#[cfg(all(test, windows))]
mod main_stack {
    /// The SizeOfStackReserve of the executable's PE header (the main thread's stack). The unit tests link with the same
    /// `/STACK` as the program (build.rs): a debug build's SteamVR overlay overflowed the default 1 MB (2026-12-12).
    #[test]
    fn main_stack_is_reserved() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let pe = u32::from_le_bytes(exe[0x3C..0x40].try_into().unwrap()) as usize;
        assert_eq!(&exe[pe..pe + 4], b"PE\0\0");
        let optional = pe + 24;
        assert_eq!(u16::from_le_bytes(exe[optional..optional + 2].try_into().unwrap()), 0x20B, "a PE32+ (64-bit) header");
        let reserve = u64::from_le_bytes(exe[optional + 72..optional + 80].try_into().unwrap());
        assert!(reserve >= 8 << 20, "the main thread's stack is {reserve} bytes; the overlay needs 8 MB in a debug build");
    }

    /// Batch 1237: the manifest asks for Windows' newer heap (`build.rs`, `SEGMENT_HEAP`). Without it the app holds some 5 MB more at rest, 11 after a video.
    #[test]
    fn the_newer_heap_is_asked_for() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        // The manifest is in the resources, a small part of the file: found by its name in the section table.
        let word = |at: usize| u32::from_le_bytes(exe[at..at + 4].try_into().unwrap()) as usize;
        let pe = word(0x3C);
        let sections = pe + 24 + (word(pe + 20) & 0xFFFF);
        let at = (0..word(pe + 6) & 0xFFFF).map(|i| sections + i * 40).find(|at| exe[*at..].starts_with(b".rsrc\0")).expect("the program has resources");
        let (long, from) = (word(at + 16), word(at + 20));
        let asked = b"SegmentHeap</heapType>";
        assert!(exe[from..from + long].windows(asked.len()).any(|at| at == asked), "the manifest names no heap");
    }
}
