//! `--only capture-background` (batch 1232, B6): the first reconstructed capture of `--sessions` set as background.
//! The step as it opens (`capture-background-step`: the camera moving, a gaussian depth blur), with a lens blur of a
//! hexagon (`-lens-hexagon`) and a star (`-lens-star`), still without blur (`-still`); its views gone through (`-slider`), points clicked
//! (`-points`), a view of one's own (`-own`), four stops (`-stops`), their order changed (`-reordered`), the loop playing (`-playing-0` to
//! `-5`), the step at other sizes (`-step-1040`, `-step-1920`); its loop being made (`-making`), then
//! the window with it behind Home (`capture-background-home`) and Settings on the background (`capture-background-settings`).
//! It is opened as a person would: from the capture's card menu (`capture-background-menu`), then from the open capture's
//! button (`capture-background-window`).
//! Also: eight pictures of the camera's loop (`camera-move-0` to `-7`, a film strip's), and how long a picture of the capture
//! takes at the background's size on the window's GPU and on the integrated one (what a live 3D background would cost).

use super::capture_actions::drag;
use super::{controller, idle_snapshot, Controller, Ctl, Local, Page, Run};
use crate::pages::capture_background::{self as step, Plan};
use orbiters_ui::photo::blur::Aperture;
use std::path::Path;

pub(super) fn walk(gpu: &mut orbiters_ui::offscreen::Offscreen, out: &Path, settings: &orbiters_core::settings::Settings, scale: f32) -> anyhow::Result<()> {
    let ctl = Controller::new(settings.clone());
    let sessions = controller::list_sessions(&settings.sessions_dir);
    ctl.set_snapshot(idle_snapshot(settings, &sessions));
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl));
    let handles = crate::gpu::Handles::of_offscreen(gpu);
    let wanted = std::env::var("ORBITERS_SHOT_CAPTURE").unwrap_or_default();
    let dir = sessions.iter().map(|s| s.dir.clone()).find(|d| d.to_string_lossy().ends_with(&wanted) && orbiters_core::reconstruction::result_dir(d).join(orbiters_core::reconstruction::PLY_FILE).is_file());
    let dir = dir.ok_or_else(|| anyhow::anyhow!("no reconstructed capture in {}", settings.sessions_dir.display()))?;
    bench(&dir, (handles.device.clone(), handles.queue.clone()), out)?;
    let mut run = Run::new(gpu, backend, scale);
    run.app.set_gpu(handles.clone());
    // Where it is offered: the card's menu (right click), then the open capture's button, which opens the step.
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    run.size = egui::vec2(1280.0, 1500.0);
    let n = super::capture_actions::open_window(&mut run, &dir)?;
    super::capture_actions::close_window(&mut run)?;
    let ctx = run.ctx.clone();
    run.app.sessions_mut().gallery_mut().stage_menu(&ctx, n);
    run.wait(0.6)?;
    anyhow::ensure!(super::capture_actions::on(&run, "Set as background") == Some(true), "the card's menu offers it");
    run.shoot(out, "capture-background-menu")?;
    super::capture_actions::key(&mut run, egui::Key::Escape)?;
    run.size = egui::vec2(1280.0, 820.0);
    run.wait(0.6)?;
    super::capture_actions::open_window(&mut run, &dir)?;
    run.wait(0.6)?;
    run.shoot(out, "capture-background-window")?;
    run.click("Set as background", 20.0)?;
    run.until("the step", 10.0, |_| step::is_open())?;
    let t = run.time();
    run.app.set_page(Page::Home, t);
    run.wait(1.0)?;
    for (shot, plan) in [
        ("capture-background-step", Plan::default()),
        ("capture-background-lens-hexagon", Plan { shape: Some(Aperture::Hexagon), strength: 0.8, ..Plan::default() }),
        ("capture-background-lens-star", Plan { shape: Some(Aperture::Star), strength: 1.0, ..Plan::default() }),
        ("capture-background-still", Plan { depth: false, moves: false, ..Plan::default() }),
    ] {
        step::stage(plan);
        run.until("its preview", 120.0, |_| step::previewed())?;
        run.wait(0.6)?;
        run.shoot(out, shot)?;
    }
    // As a person makes a loop: a view of the slider kept, another one, a point clicked in it and a second one, a view of one's own.
    step::stage(Plan { shape: Some(Aperture::Hexagon), strength: 0.6, ..Plan::default() });
    run.until("its preview", 120.0, |_| step::previewed())?;
    let (art, _, views) = step::staged();
    let track = slider(&run)?;
    let on = |k: f32| egui::pos2(track.left() + 9.0 + (track.width() - 18.0) * k, track.center().y);
    println!("{views} views in the slider");
    drag(&mut run, on(0.1), on(0.72))?;
    run.until("the view's picture", 30.0, |_| step::previewed())?;
    run.shoot(out, "capture-background-slider")?;
    run.click("Keep this view", 10.0)?;
    drag(&mut run, on(0.72), on(0.3))?;
    run.until("the view's picture", 30.0, |_| step::previewed())?;
    for (i, at) in [(2, egui::vec2(0.3, 0.62)), (3, egui::vec2(0.72, 0.42))] {
        press(&mut run, art.min + at * art.size())?;
        run.until("the point clicked a stop", 30.0, |_| step::staged().1 == i && step::previewed())?;
    }
    run.wait(0.6)?;
    run.shoot(out, "capture-background-points")?;
    drag(&mut run, art.center(), art.center() + egui::vec2(-120.0, 18.0))?;
    run.until("one's own view", 30.0, |_| step::previewed())?;
    run.shoot(out, "capture-background-own")?;
    run.click("Keep this view", 10.0)?;
    run.until("its stop", 30.0, |_| step::staged().1 == 4 && step::previewed())?;
    run.wait(0.8)?;
    run.shoot(out, "capture-background-stops")?;
    // The last stop put first.
    let card = |run: &Run<'_>, n: usize| mark(run, &format!("capture-background-stop-{n}")); // i18n: not shown
    let (from, to) = (card(&run, 4)?.center(), card(&run, 1)?.center());
    drag(&mut run, from, to)?;
    run.wait(0.8)?;
    run.shoot(out, "capture-background-reordered")?;
    run.click("Play the loop", 10.0)?;
    for i in 0..6 {
        run.wait(1.6)?;
        run.shoot(out, &format!("capture-background-playing-{i}"))?;
    }
    run.click("Stop the loop", 10.0)?;
    for (w, h) in [(1040.0, 700.0), (1920.0, 1080.0), (1280.0, 820.0)] {
        run.size = egui::vec2(w, h);
        run.wait(1.0)?;
        run.until("its picture at this size", 60.0, |_| step::previewed())?;
        run.shoot(out, &format!("capture-background-step-{w}"))?;
    }
    let started = std::time::Instant::now();
    run.click("Set as background", 20.0)?;
    run.wait(2.0)?;
    run.shoot(out, "capture-background-making")?;
    run.until("the background made", 900.0, |_| !step::is_open())?;
    println!("made in {:.1} s", started.elapsed().as_secs_f32());
    run.wait(3.0)?;
    run.shoot(out, "capture-background-home")?;
    let t = run.time();
    run.app.open_settings("appearance.background", t);
    run.wait(2.5)?;
    run.shoot(out, "capture-background-settings")?;
    Ok(())
}

/// Where what the step marks as `key` was drawn last.
fn mark(run: &Run<'_>, key: &str) -> anyhow::Result<egui::Rect> {
    orbiters_ui::widgets::control(&run.ctx, key).map(|(r, _)| r).ok_or_else(|| anyhow::anyhow!("no {key}"))
}

fn slider(run: &Run<'_>) -> anyhow::Result<egui::Rect> {
    mark(run, "capture-background-views")
}

fn press(run: &mut Run<'_>, at: egui::Pos2) -> anyhow::Result<()> {
    super::capture_actions::click_at(run, at)
}

/// The camera's loop at eight times (a film strip), and a picture's time at the background's size on both GPUs.
fn bench(dir: &Path, window: (eframe::egui_wgpu::wgpu::Device, eframe::egui_wgpu::wgpu::Queue), out: &Path) -> anyhow::Result<()> {
    let plan = Plan { shape: Some(Aperture::Hexagon), strength: 0.6, ..Plan::default() };
    let (w, h) = step::size_for(egui::vec2(1280.0, 820.0));
    let mut o = crate::pages::splats::Offline::open(dir, window)?;
    for (i, frame) in step::film(&mut o, &plan, &[], (w / 2, h / 2), 8)?.into_iter().enumerate() {
        let path = out.join(format!("camera-move-{i}.png"));
        image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels).ok_or_else(|| anyhow::anyhow!("picture"))?.save(&path)?; // i18n: not shown
        println!("{}", path.display());
    }
    let time = |o: &mut crate::pages::splats::Offline, name: &str| -> anyhow::Result<()> {
        // The profiler's readings are deferred: its first, as it starts, is not a picture's whole time.
        step::picture_ms(o, &plan, (w, h), 4)?;
        for (label, plan) in [("no blur", Plan { depth: false, ..plan }), ("gaussian", Plan { shape: None, ..plan }), ("hexagon lens", plan)] {
            for (w, h) in [(w, h), (1920, 1080)] {
                let (wall, gpu) = step::picture_ms(o, &plan, (w, h), 24)?;
                let gpu = gpu.map_or("no timestamps".to_string(), |ms| format!("{ms:.2} ms on the GPU"));
                println!("{name}: {label}: {w}x{h}: {gpu}, {wall:.1} ms drawn and read back");
            }
        }
        Ok(())
    };
    drop(o);
    for (name, integrated) in [("graphics card", false), ("integrated GPU", true)] {
        match timed_device(integrated) {
            Ok((adapter, device)) => {
                let mut o = crate::pages::splats::Offline::open(dir, device)?;
                time(&mut o, &format!("{name} ({adapter})"))?;
            }
            Err(e) => println!("{name}: none ({e})"),
        }
    }
    Ok(())
}

/// A device of the graphics card or of the integrated GPU with timestamps (as `--gpu-bench backgrounds` opens them): its
/// adapter's name.
fn timed_device(integrated: bool) -> anyhow::Result<(String, (eframe::egui_wgpu::wgpu::Device, eframe::egui_wgpu::wgpu::Queue))> {
    use eframe::egui_wgpu::wgpu;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let power_preference = if integrated { wgpu::PowerPreference::LowPower } else { wgpu::PowerPreference::HighPerformance };
    let adapter = orbiters_ui::offscreen::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false }))?;
    let timed = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let required_features = adapter.features() & timed;
    let (device, queue) = orbiters_ui::offscreen::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features, required_limits: adapter.limits(), ..Default::default() }))?;
    Ok((adapter.get_info().name, (device, queue)))
}
