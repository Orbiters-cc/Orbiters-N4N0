//! `--only live-cards` (batch 1233, row 16): the cards of 3D captures drawn live in Photos & captures, over a disposable library in `--sessions`
//! (`ORBITERS_SHOT_GPU=card`: on the graphics card).
//!
//! Shots: the page with its flat pictures (`-flat`), live at the same place (`-live`), and scrolled a step at a time (`-scroll-N`), each once its
//! cards are drawn. Printed: how long the first took and one costs. Checked: at rest nothing is drawn, and nothing at all while SteamVR runs.

use super::*;
use crate::pages::gallery::live::FLAT;
use std::sync::atomic::Ordering;

fn cards(run: &mut Run<'_>) -> (usize, usize, f32, u64) {
    run.app.sessions_mut().gallery_mut().live_cards()
}

/// Until every card asked for is drawn and nothing more is.
fn drawn(run: &mut Run<'_>) -> anyhow::Result<()> {
    run.until("the live cards", 120.0, |run| {
        let (drawn, of, ..) = cards(run);
        of > 0 && drawn == of
    })?;
    run.wait(1.2)
}

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    println!("on {}", gpu.adapter().get_info().name);
    let ctl = Controller::new(settings.clone());
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let mut snapshot = idle_snapshot(settings, &sessions);
    snapshot.steamvr.running = false;
    ctl.set_snapshot(snapshot.clone());
    let backend: Ctl = std::sync::Arc::new(crate::backend::Local::new(ctl.clone()));
    let handles = crate::gpu::Handles::of_offscreen(gpu);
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
    let began = run.time();
    run.until("the first live card", 60.0, |run| cards(run).0 > 0)?;
    println!("the first live card after {:.2} s", run.time() - began);
    drawn(&mut run)?;
    println!("all {} of the screen after {:.2} s", cards(&mut run).1, run.time() - began - 1.2);
    run.shoot(out, "live-cards-live")?;
    let still = cards(&mut run).3;
    run.wait(2.0)?;
    anyhow::ensure!(cards(&mut run).3 == still, "at rest nothing is drawn");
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
    let (drawn, of, each, count) = cards(&mut run);
    println!("{drawn} of {of} live, {:.2} ms each, {count} drawn", each * 1e3);
    snapshot.steamvr.running = true;
    ctl.set_snapshot(snapshot);
    run.wait(1.0)?;
    anyhow::ensure!(cards(&mut run) == (0, 0, 0.0, 0), "nothing of it while SteamVR runs");
    run.shoot(out, "live-cards-steamvr")?;
    Ok(())
}
