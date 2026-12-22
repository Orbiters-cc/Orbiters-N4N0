//! `orbiters-desktop --overlay-soak [--cycles n] [--parts camera,eye,eye-same,overlay-tex,view,worlds,picture,tab]` (batch 1130 O round 2): what the SteamVR
//! overlay's parts that make something of their own at each use cost after many uses, without VRChat: the camera panel's
//! reader (a thread, a D3D11 device and SteamVR's mirror textures at each opening of VRChat's camera), a reader of the eyes'
//! pictures, and the 3D captures' render device (a device, its shaders and a capture's splats). Each part is made, used for a
//! moment and dropped `n` times; this process's memory and threads are printed after each, so that what one use leaves
//! behind is a number. The camera and eye parts need SteamVR running (the VR sandbox); the 3D captures' part does not, nor
//! `tab`: the Orbiters tab of SteamVR's dashboard (the window's Home, painted on the CPU in this process) going through each of
//! Home's features and back, as the screenshots paint it.
//!
//! `--growth-budget-mb <m>`: the run fails when a part's commit or its graphics memory grew by more than `m` MB from its second use to its last
//! (the first use makes what is kept on purpose: a device, an atlas). The regression guard: with SteamVR (the sandbox),
//! `--parts eye,camera,overlay-tex,view --cycles 8 --growth-budget-mb 5`; without, `--parts worlds,tab --cycles 10 --growth-budget-mb 25`.

use crate::overlay::orbit::camera_frames::{CameraWatch, From};
use crate::backend::{Ctl, Local};
use std::time::{Duration, Instant};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let cycles: usize = args.iter().position(|a| a == "--cycles").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(20);
    let parts: Vec<String> = args.iter().position(|a| a == "--parts").and_then(|i| args.get(i + 1)).map_or_else(|| vec!["camera".into(), "eye".into(), "worlds".into()], |v| v.split(',').map(str::to_string).collect());
    let budget: Option<f32> = args.iter().position(|a| a == "--growth-budget-mb").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok());
    let grown = std::cell::RefCell::new(Vec::<(String, &str, f32)>::new());
    let second = std::cell::RefCell::new(None::<(f32, f32)>);
    let say = |part: &str, n: usize| {
        let own = crate::perf::own::now();
        if n == 2 {
            *second.borrow_mut() = Some((own.commit, own.graphics));
        }
        if n == cycles && n > 2 {
            if let Some((commit, graphics)) = second.borrow_mut().take() {
                grown.borrow_mut().push((part.to_string(), "commit", own.commit - commit)); // i18n: not shown (a developer's harness)
                grown.borrow_mut().push((part.to_string(), "graphics memory", own.graphics - graphics)); // i18n: not shown (a developer's harness)
            }
        }
        let threads = crate::perf::scan().into_iter().find(|p| p.pid == std::process::id()).map_or(0, |p| p.threads);
        println!("{part:8} {n:4}: {own}; {threads} threads"); // i18n: not shown (a developer's harness)
        let _ = std::io::Write::flush(&mut std::io::stdout());
    };
    say("start", 0);
    let steamvr = if parts.iter().any(|p| p.starts_with("camera") || p.starts_with("eye") || p.starts_with("overlay") || p == "view") { crate::overlay::connect_steamvr()? } else { None };
    for part in &parts {
        match part.as_str() {
            "camera" => {
                let Some(client) = steamvr.as_ref() else { println!("camera: SteamVR is not running"); continue }; // i18n: not shown (a developer's harness)
                let compositor = client.compositor().map_err(|e| anyhow::anyhow!("{e}"))?;
                for n in 1..=cycles {
                    let mut watch = CameraWatch::start(From { mirror: Some(compositor.mirror_source()), adapter: client.dxgi_adapter_index(), keep_frames: false });
                    std::thread::sleep(Duration::from_secs(2));
                    let _ = watch.take();
                    watch.finish();
                    drop(watch);
                    say("camera", n);
                }
            }
            "eye" => {
                let Some(client) = steamvr.as_ref() else { println!("eye: SteamVR is not running"); continue }; // i18n: not shown (a developer's harness)
                let compositor = client.compositor().map_err(|e| anyhow::anyhow!("{e}"))?;
                for n in 1..=cycles {
                    let reader = orbiters_openvr::mirror::EyeReader::new(client.dxgi_adapter_index()).map_err(anyhow::Error::msg)?;
                    for _ in 0..5 {
                        let _ = reader.read(&compositor, orbiters_openvr::compositor::Eye::Left);
                    }
                    drop(reader);
                    say("eye", n);
                }
            }
            "eye-same" => {
                let Some(client) = steamvr.as_ref() else { println!("eye: SteamVR is not running"); continue }; // i18n: not shown (a developer's harness)
                let compositor = client.compositor().map_err(|e| anyhow::anyhow!("{e}"))?;
                let reader = orbiters_openvr::mirror::EyeReader::new(client.dxgi_adapter_index()).map_err(anyhow::Error::msg)?;
                for n in 1..=cycles {
                    for _ in 0..5 {
                        let _ = reader.read(&compositor, orbiters_openvr::compositor::Eye::Left);
                    }
                    reader.release_mirrors();
                    say("eye-same", n);
                }
            }
            "overlay-tex" => {
                // What the 3D view makes at each warm-up: a D3D11 device of its own whose shared textures SteamVR shows.
                let Some(client) = steamvr.as_ref() else { println!("overlay-tex: SteamVR is not running"); continue }; // i18n: not shown (a developer's harness)
                let overlay = client.overlay().ok_or_else(|| anyhow::anyhow!("no overlay interface"))?; // i18n: not shown (a developer's harness)
                let luid = client.dxgi_adapter_index().and_then(crate::overlay::worlds::interop::luid_of_index).ok_or_else(|| anyhow::anyhow!("no headset GPU"))?; // i18n: not shown (a developer's harness)
                let (_adapter, device, _queue) = crate::overlay::worlds::render::device(Some(luid))?;
                for n in 1..=cycles {
                    let render = crate::overlay::worlds::interop::RenderSide::new(&device)?;
                    let mut side = crate::overlay::worlds::interop::OverlaySide::new(luid)?;
                    let handle = overlay.create(&format!("cc.orbiters.soak.{n}"), "soak").map_err(|e| anyhow::anyhow!("overlay {e}"))?; // i18n: not shown (a developer's harness)
                    let _ = side.show(&overlay, handle, render.fresh(&device, 256)?.1);
                    let _ = overlay.show(handle);
                    std::thread::sleep(Duration::from_millis(500));
                    let _ = overlay.destroy(handle);
                    drop(side);
                    drop(render);
                    say("overlay-tex", n);
                }
            }
            // A 3D picture as the overlay shows it, around the person and small, opened, looked at for a while and closed (batch 1233: SteamVR
            // kept 150 MB of copies). `--open <seconds>`, and `speed <degrees a second>` said for whatever turns the head.
            "view" => {
                use crate::overlay::worlds::view::{Quality, View};
                let Some(client) = steamvr.as_ref() else { println!("view: SteamVR is not running"); continue }; // i18n: not shown (a developer's harness)
                let overlay = client.overlay().ok_or_else(|| anyhow::anyhow!("no overlay interface"))?; // i18n: not shown (a developer's harness)
                let compositor = client.compositor().map_err(|e| anyhow::anyhow!("{e}"))?;
                let open = args.iter().position(|a| a == "--open").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(4.0f32);
                let capture = std::sync::Arc::new(crate::overlay::worlds::sequence::made_up(7, 1_000_000));
                for n in 1..=cycles {
                    let mut view = View::new("cc.orbiters.soak");
                    // Every third one changes its quality while it is open.
                    let around = n % 2 == 1;
                    view.set_small(!around, &overlay, client);
                    let began = Instant::now();
                    let mut shown = None;
                    let (mut last, mut late, mut frames, mut changed) = (None::<u32>, 0, 0, false);
                    view.show(&overlay, client, capture.clone());
                    while began.elapsed() < Duration::from_secs_f32(open) {
                        view.update(&overlay, client);
                        if shown.is_none() && view.report(&overlay).contains("phase shown") {
                            shown = Some(began.elapsed().as_millis());
                            println!("speed 90"); // i18n: not shown (a developer's harness)
                            let _ = std::io::Write::flush(&mut std::io::stdout());
                        }
                        if n % 3 == 0 && !changed && began.elapsed() > Duration::from_secs_f32(open * 0.7) {
                            changed = true;
                            view.set_quality(Quality::High);
                        }
                        let mut t = [orbiters_openvr::compositor::FrameTiming::default(); 8];
                        let got = compositor.frame_timings(&mut t);
                        for f in t[..got].iter().filter(|_| shown.is_some()) {
                            if last.is_none_or(|l| f.frame_index > l) {
                                (frames, late, last) = (frames + 1, late + f.num_dropped_frames + f.num_mis_presented, Some(f.frame_index));
                            }
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    println!("speed 0"); // i18n: not shown (a developer's harness)
                    println!("view {n}, around {around}: shown after {shown:?} ms, {} pictures, {late} of {frames} frames late; {}", view.batches, view.report(&overlay)); // i18n: not shown (a developer's harness)
                    say("shown", n + 10_000);
                    view.hide();
                    let hidden = Instant::now();
                    while hidden.elapsed() < Duration::from_secs(1) {
                        view.update(&overlay, client);
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    drop(view);
                    std::thread::sleep(Duration::from_secs(1));
                    say("view", n);
                }
            }
            "worlds" => {
                let capture = crate::overlay::worlds::sequence::made_up(7, 300_000);
                for n in 1..=cycles {
                    let began = Instant::now();
                    let (_adapter, device, queue) = crate::overlay::worlds::render::device(None)?;
                    let mut renderer = crate::overlay::worlds::render::FaceRenderer::new(device.clone(), queue.clone());
                    renderer.load(&capture)?;
                    let _ = device.poll(eframe::wgpu::PollType::wait_indefinitely());
                    drop(renderer);
                    drop((device, queue));
                    say("worlds", n);
                    let _ = began;
                }
            }
            // The whole of a 3D picture around the person, a million splats (a typical capture), opened and closed.
            "picture" => {
                let capture = crate::overlay::worlds::sequence::made_up(7, 1_000_000);
                for n in 1..=cycles {
                    let open = crate::overlay::worlds::sequence::open_picture(&capture)?;
                    say("open", n + 10_000);
                    drop(open);
                    // Closed: what the next opening finds. The driver gives memory back a little later.
                    std::thread::sleep(Duration::from_secs(2));
                    say("picture", n);
                }
            }
            "tab" => {
                use orbiters_n4n0_core::menu::Target;
                let settings = orbiters_core::settings::Settings::default();
                let ctl = crate::controller::Controller::new(settings.clone());
                ctl.set_snapshot(crate::screenshot::idle_snapshot(&settings, &[]));
                let backend: Ctl = std::sync::Arc::new(Local::new(ctl));
                let snap = backend.view();
                let ctx = egui::Context::default();
                orbiters_ui::install(&ctx);
                let mut tab = crate::overlay::tab::Tab::default();
                let mut sw = crate::overlay::painter();
                let mut frame = 0u64;
                let mut paint = |tab: &mut crate::overlay::tab::Tab, frames: u32| {
                    for _ in 0..frames {
                        frame += 1;
                        let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, crate::overlay::tab::SIZE)), time: Some(frame as f64 / 60.0), ..Default::default() };
                        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(crate::overlay::tab::PPP), focused: Some(true), ..Default::default() });
                        let mut full = ctx.run_ui(input, |ui| tab.show(ui, &snap, &backend));
                        sw.set_textures(&mut full.textures_delta);
                        let prims = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
                        let _ = sw.paint(&prims, full.pixels_per_point, orbiters_ui::theme::ink_950());
                        sw.free_textures(&mut full.textures_delta);
                    }
                };
                paint(&mut tab, 30);
                for n in 1..=cycles {
                    for feature in [Target::YouTube, Target::Call, Target::Photo, Target::Music, Target::Light] {
                        if let Some(host) = tab.home_mut().menu_host() {
                            let _ = host.press(feature);
                        }
                        paint(&mut tab, 20);
                        if let Some(host) = tab.home_mut().menu_host() {
                            let _ = host.press(Target::Back);
                        }
                        paint(&mut tab, 10);
                    }
                    say("tab", n);
                }
            }
            other => println!("no part {other}"), // i18n: not shown (a developer's harness)
        }
    }
    let mut over = Vec::new();
    for (part, what, mb) in grown.borrow().iter() {
        println!("{part}: {what} grew {mb:.1} MB from its second use to its {cycles}th"); // i18n: not shown (a developer's harness)
        if budget.is_some_and(|b| *mb > b) {
            over.push(format!("{part} ({what})"));
        }
    }
    anyhow::ensure!(over.is_empty(), "over the growth budget: {}", over.join(", ")); // i18n: not shown (a developer's harness)
    Ok(())
}
