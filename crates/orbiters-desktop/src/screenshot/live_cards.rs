//! `--only live-cards` (batch 1233, row 16): the cards of 3D captures drawn live in Photos & captures, over a disposable library in `--sessions`
//! (`ORBITERS_SHOT_GPU=card`: on the graphics card).
//!
//! Shots: the page with its flat pictures (`-flat`), live at the same place (`-live`), and scrolled a step at a time (`-scroll-N`), each once its
//! cards are drawn. Printed: how long the first took, and the page's frames while it scrolls at 60 a second in real time, flat and live in turn
//! (`ORBITERS_SHOT_ROUNDS`, 4 of each): egui's pass, the painting and the wait for the GPU. Checked: at rest nothing is drawn, and nothing at all while SteamVR runs.

use super::*;
use crate::pages::gallery::live::{Going, ALL, FLAT};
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

/// The film: pictures of what happens to the cards, and how far any of their cameras turned from a frame to the next.
#[derive(Default)]
struct Film {
    last: std::collections::HashMap<String, [f32; 2]>,
    largest: f32,
    ends: [f32; 2],
    /// Frames so far, each painted; every third is kept (`all`: each), from the first to the last in one run, and written at the end (writing
    /// takes longer than a frame).
    count: usize,
    all: bool,
    kept: Vec<(usize, egui::ColorImage)>,
}

impl Film {
    fn frame(&mut self, run: &mut Run<'_>, events: Vec<Event>) -> anyhow::Result<()> {
        let began = std::time::Instant::now();
        self.count += 1;
        let image = run.frame(events, true)?;
        self.kept.extend(image.filter(|_| self.all || self.count % 3 == 0).map(|i| (self.count, i)));
        let now: std::collections::HashMap<_, _> = run.app.sessions_mut().gallery_mut().live_poses().into_iter().map(|(k, _, p, _)| (k, p)).collect();
        // (A card that comes in starts as its picture is; on the film's first frame, where it is.)
        let first = self.last.is_empty();
        for (k, p) in &now {
            let was = self.last.get(k).copied().unwrap_or(if first { *p } else { [0.0; 2] });
            self.largest = self.largest.max((p[0] - was[0]).hypot(p[1] - was[1]));
            self.ends = [self.ends[0].min(p[1]), self.ends[1].max(p[1])];
        }
        self.last = now;
        std::thread::sleep(Duration::from_millis(17).saturating_sub(began.elapsed()));
        Ok(())
    }

    fn rest(&mut self, run: &mut Run<'_>, frames: usize) -> anyhow::Result<()> {
        (0..frames).try_for_each(|_| self.frame(run, Vec::new()))
    }
}

fn wheel(by: f32) -> Event {
    Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, by), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel }
}

/// A scroll down the page, the pointer across a card and off it, its capture opened, moved in and closed.
fn film(run: &mut Run<'_>, out: &Path) -> anyhow::Result<()> {
    let mut film = Film::default();
    run.stepped = Some(run.time());
    let went = act(run, &mut film);
    // (As far as it came: what went wrong shows in it.)
    for (n, image) in film.kept.drain(..) {
        save_png(&out.join(format!("film-{n:04}.png")), &image)?;
    }
    run.stepped = None;
    went?;
    anyhow::ensure!(film.largest.to_degrees() < 3.0, "a card's view jumped");
    let count = cards(run).count;
    film.rest(run, 90)?;
    anyhow::ensure!(cards(run).count == count, "at rest nothing is drawn");
    Ok(())
}

/// Where the lowest live card is now.
fn lowest(run: &mut Run<'_>) -> anyhow::Result<Rect> {
    run.app.sessions_mut().gallery_mut().live_poses().into_iter().map(|c| c.1).max_by(|a, b| a.center().y.total_cmp(&b.center().y)).context("a card")
}

/// What the film shows.
fn act(run: &mut Run<'_>, film: &mut Film) -> anyhow::Result<()> {
    run.frame(vec![Event::PointerMoved(pos2(5.0, 700.0))], false)?;
    run.frame(vec![Event::PointerMoved(pos2(300.0, 5.0))], false)?;
    for _ in 0..90 {
        film.frame(run, vec![Event::PointerMoved(pos2(700.0, 600.0)), wheel(40.0)])?;
    }
    film.rest(run, 60)?;
    for _ in 0..160 {
        film.frame(run, vec![wheel(-7.0)])?;
    }
    println!("[frame {}] scrolled: turned from {:.1} to {:.1} degrees, {:.2} at most from a frame to the next", film.count, film.ends[0].to_degrees(), film.ends[1].to_degrees(), film.largest.to_degrees());
    film.rest(run, 60)?;
    let middle = run.size.y * 0.5;
    let card = run.app.sessions_mut().gallery_mut().live_poses().into_iter().map(|c| c.1).min_by(|a, b| (a.center().y - middle).abs().total_cmp(&(b.center().y - middle).abs())).context("a card")?;
    let at = |x: f32, y: f32| pos2(card.left() + card.width() * x, card.top() + card.height() * y);
    for i in 0..60 {
        let k = i as f32 / 59.0;
        film.frame(run, vec![Event::PointerMoved(at(0.03 + 0.94 * k, 0.5 + 0.45 * (k * 9.0).sin()))])?;
    }
    for _ in 0..40 {
        film.frame(run, vec![Event::PointerMoved(pos2(700.0, 5.0))])?;
    }
    println!("[frame {}] with the pointer: {:.2} degrees at most from a frame to the next", film.count, film.largest.to_degrees());
    let press = |p: Pos2, pressed: bool| Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let on = at(0.85, 0.3);
    for _ in 0..30 {
        film.frame(run, vec![Event::PointerMoved(on)])?;
    }
    // (Where the card is now: the page moves up when the note under its last card goes.)
    let on = lowest(run)?.center();
    film.frame(run, vec![Event::PointerMoved(on)])?;
    film.frame(run, vec![press(on, true)])?;
    film.frame(run, vec![press(on, false)])?;
    for _ in 1..60 {
        film.frame(run, Vec::new())?;
    }
    // (Painted meanwhile: the view is there once whole frames of it are.)
    let since = run.time();
    while !run.app.sessions_mut().gallery_mut().window().and_then(|d| d.view_mut()).is_some_and(|v| v.shows_inside()) {
        anyhow::ensure!(run.time() - since < 60.0, "the splats never came in the window");
        film.frame(run, Vec::new())?;
    }
    println!("[frame {}] the splats in the window {:.2} s after", film.count, run.time() - since);
    film.rest(run, 90)?;
    super::capture_actions::drag(run, pos2(run.size.x * 0.4, 300.0), pos2(run.size.x * 0.4 - 220.0, 360.0))?;
    film.rest(run, 40)?;
    let key = |pressed| Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
    println!("[frame {}] closing", film.count + 1);
    film.all = true;
    film.frame(run, vec![key(true)])?;
    for i in 1..50 {
        film.frame(run, if i == 1 { vec![key(false)] } else { Vec::new() })?;
        if i < 24 {
            if let Some(v) = run.app.sessions_mut().gallery_mut().window().and_then(|d| d.view_mut()) {
                println!("[frame {}] {}", film.count, v.looks());
            }
        }
    }
    film.all = false;
    film.rest(run, 60)?;
    // Opened again, turned away, and pressed on its way back: it opens again from where it is, and closes from there.
    let on = lowest(run)?.center();
    film.frame(run, vec![Event::PointerMoved(on)])?;
    film.frame(run, vec![press(on, true)])?;
    film.frame(run, vec![press(on, false)])?;
    film.rest(run, 60)?;
    let since = run.time();
    while !run.app.sessions_mut().gallery_mut().window().and_then(|d| d.view_mut()).is_some_and(|v| v.shows_inside()) {
        let waited = run.time() - since;
        let window = run.app.sessions_mut().gallery_mut().window();
        anyhow::ensure!(waited < 8.0, "the splats never came in the window again: window {}, view {}", window.is_some(), window.and_then(|d| d.view_mut()).map_or_else(|| "none".into(), |v| v.looks()));
        film.frame(run, Vec::new())?;
    }
    film.rest(run, 90)?;
    super::capture_actions::drag(run, pos2(run.size.x * 0.4, 300.0), pos2(run.size.x * 0.4 - 220.0, 360.0))?;
    film.rest(run, 40)?;
    film.all = true;
    for (what, again) in [("closing, pressed on its way", true), ("closing once more", false)] {
        println!("[frame {}] {what}", film.count + 1);
        for i in 0..50 {
            let events = match i {
                0 => vec![Event::PointerMoved(on), key(true)],
                1 => vec![key(false)],
                4 if again => vec![press(on, true)],
                5 if again => vec![press(on, false)],
                _ => Vec::new(),
            };
            film.frame(run, events)?;
            if let Some(v) = run.app.sessions_mut().gallery_mut().window().and_then(|d| d.view_mut()).filter(|_| i < 24) {
                println!("[frame {}] {}", film.count, v.looks());
            }
        }
    }
    film.all = false;
    film.rest(run, 60)?;
    film.frame(run, Vec::new())?;
    println!("[frame {}] opened and closed: {:.2} degrees at most from a frame to the next", film.count, film.largest.to_degrees());
    Ok(())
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
    // (With VRChat there the window's 3D view draws on the integrated GPU of a PC with both: ORBITERS_SHOT_PLAYING=0 for the graphics card's.)
    snapshot.vrchat.running &= std::env::var("ORBITERS_SHOT_PLAYING").map_or(true, |v| v != "0");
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
    ALL.store(true, Ordering::Relaxed);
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
        let mut all = run.app.sessions_mut().gallery_mut().live_poses();
        all.sort_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y).then(a.1.min.x.total_cmp(&b.1.min.x)));
        for (_, r, p, reach) in all {
            println!("  {i}: at {:.0} {:.0}, turned {:.1} {:.1}, up to {:.1?}", r.left(), r.top(), p[0].to_degrees(), p[1].to_degrees(), reach.map(f32::to_degrees));
        }
    }
    println!("{:?}", cards(&mut run));
    film(&mut run, out)?;
    ALL.store(false, Ordering::Relaxed);
    scrolled(&mut run)?;
    snapshot.steamvr.running = true;
    ctl.set_snapshot(snapshot);
    run.wait(1.0)?;
    anyhow::ensure!(cards(&mut run) == Going::default(), "nothing of it while SteamVR runs");
    run.shoot(out, "live-cards-steamvr")?;
    Ok(())
}
