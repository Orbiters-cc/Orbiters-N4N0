//! `--only live-cards` (batch 1233, row 16): the cards of 3D captures drawn live in Photos & captures, over a disposable library in `--sessions`
//! (`ORBITERS_SHOT_GPU=card`: on the graphics card).
//!
//! Shots: the page with its flat pictures (`-flat`), live at the same place (`-live`), and scrolled a step at a time (`-scroll-N`), each once its
//! cards are drawn. Printed: how long the first took, and the page's frames while it scrolls at 60 a second in real time, flat and live in turn
//! (`ORBITERS_SHOT_ROUNDS`, 4 of each): egui's pass, the painting and the wait for the GPU. Checked: at rest nothing is drawn, and nothing at all while SteamVR runs.

use super::*;
use crate::pages::gallery::live::{Going, FLAT};
use std::sync::atomic::Ordering;

fn cards(run: &mut Run<'_>) -> Going {
    run.app.sessions_mut().gallery_mut().live_cards()
}

/// Until every card asked for is drawn and nothing more is.
fn drawn(run: &mut Run<'_>) -> anyhow::Result<()> {
    run.until("the live cards", 120.0, |run| {
        let g = cards(run);
        g.drawn == g.of
    })?;
    run.wait(1.2)
}

/// The page scrolled at 60 frames a second, five seconds with flat cards, then with live ones, in turn: other work on the computer weighs on both.
fn scrolled(run: &mut Run<'_>) -> anyhow::Result<()> {
    let rounds = std::env::var("ORBITERS_SHOT_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(4);
    let mut taken = [Vec::new(), Vec::new()];
    let (mut drawn, mut seen, mut last) = (0u64, 0usize, Going::default());
    for round in 0..2 * rounds {
        let live = round % 2 == 1;
        FLAT.store(!live, Ordering::Relaxed);
        // The cards come (their sets are on the disk by now), then five seconds count.
        let began = std::time::Instant::now();
        let mut before = 0;
        for i in 0..480u32 {
            std::thread::sleep((began + Duration::from_secs_f64(f64::from(i) / 60.0)).saturating_duration_since(std::time::Instant::now()));
            let t = run.time();
            let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, run.size)), time: Some(t), ..Default::default() };
            input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(run.scale), focused: Some(true), ..Default::default() });
            // Down for two seconds, then up as long.
            let delta = vec2(0.0, if (i / 120) % 2 == 0 { -8.0 } else { 8.0 });
            input.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
            let app = &mut run.app;
            let Some(gpu) = run.gpu.as_mut() else { return Ok(()) };
            let (laid, painted) = gpu.frame_timed(&run.ctx, input, |ui| {
                app.logic_offline(ui.ctx());
                app.draw(ui);
            })?;
            if i == 180 {
                before = cards(run).count;
            }
            if i >= 180 {
                taken[usize::from(live)].push((laid + painted).as_secs_f64() * 1e3);
            }
        }
        if live {
            last = cards(run);
            drawn += last.count - before;
            seen += 1;
        }
    }
    for (name, v) in ["flat", "live"].iter().zip(&mut taken) {
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
        let late = v.iter().filter(|t| **t > 1000.0 / 60.0).count();
        println!("{name}: {} frames, p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms, {late} over 16.7 ms", v.len(), at(0.5), at(0.95), at(0.99), at(1.0));
    }
    println!("{:.0} cards drawn a second; {last:?}", drawn as f64 / (5.0 * seen.max(1) as f64));
    Ok(())
}

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    println!("on {}", gpu.adapter().get_info().name);
    let ctl = Controller::new(settings.clone());
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let mut snapshot = idle_snapshot(settings, &sessions);
    snapshot.steamvr.running = false;
    ctl.set_snapshot(snapshot.clone());
    let backend: Ctl = std::sync::Arc::new(crate::backend::Local::new(ctl.clone()));
    let mut handles = crate::gpu::Handles::of_offscreen(gpu);
    // (An offscreen renderer passes for a graphics card.)
    let integrated = gpu.adapter().get_info().device_type == eframe::egui_wgpu::wgpu::DeviceType::IntegratedGpu;
    handles.adapter.integrated = integrated;
    let mut run = Run::new(gpu, backend, scale);
    run.app.set_gpu(handles);
    FLAT.store(true, Ordering::Relaxed);
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    run.until("the cards", 60.0, |run| {
        let g = run.app.sessions_mut().gallery_mut();
        !g.busy() && !g.shown().is_empty()
    })?;
    run.wait(2.0)?;
    let at = pos2(700.0, 600.0);
    run.frame(vec![Event::PointerMoved(at)], false)?;
    run.shoot(out, "live-cards-flat")?;
    FLAT.store(false, Ordering::Relaxed);
    if integrated && !cfg!(target_os = "macos") {
        run.wait(5.0)?;
        anyhow::ensure!(cards(&mut run) == Going::default(), "nothing of it on an integrated GPU");
        println!("flat: an integrated GPU");
        return run.shoot(out, "live-cards-integrated");
    }
    let began = run.time();
    run.until("the first live card", 60.0, |run| cards(run).drawn > 0)?;
    println!("the first live card after {:.2} s", run.time() - began);
    drawn(&mut run)?;
    println!("all {} of the screen after {:.2} s", cards(&mut run).of, run.time() - began - 1.2);
    run.shoot(out, "live-cards-live")?;
    let still = cards(&mut run).count;
    run.wait(2.0)?;
    anyhow::ensure!(cards(&mut run).count == still, "at rest nothing is drawn");
    for i in 1..=8 {
        for _ in 0..10 {
            let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -9.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
            run.frame(vec![wheel], true)?;
        }
        if i == 2 {
            run.shoot(out, "live-cards-scrolling")?;
        }
        drawn(&mut run)?;
        run.shoot(out, &format!("live-cards-scroll-{i}"))?;
    }
    println!("{:?}", cards(&mut run));
    scrolled(&mut run)?;
    snapshot.steamvr.running = true;
    ctl.set_snapshot(snapshot);
    run.wait(1.0)?;
    anyhow::ensure!(cards(&mut run) == Going::default(), "nothing of it while SteamVR runs");
    run.shoot(out, "live-cards-steamvr")?;
    Ok(())
}
