//! `orbiters-desktop --gpu-bench frametime --person [--size <w>x<h>] [--gpu …]` (batch 1239): what a person's window costs
//! with what they wear on their profile, everyone in it made up. Off screen and in real time: a frame is drawn when the
//! window asks for one, as on a screen of 60 Hz, never sooner. Four looks: nothing open, their window open with nothing
//! that moves, open with a frame, a nameplate and an effect that move, and closed again; the last two once more with
//! pictures three times as large. Each prints the frames a second, a frame's time, the window's thread and the decoders'
//! (how many there are, and their time), and this process's memory.

use super::Drawing;
use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::pages::Page;
use crate::screenshot::b1239_person as scene;
use egui::{vec2, Event, Pos2, RawInput, Rect, ViewportId};
use orbiters_core::appearance::Background;
use orbiters_core::locks::*;
use orbiters_core::settings::Settings;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long each look lasts, and the shortest time between two frames.
const LOOK: Duration = Duration::from_secs(4);
const SCREEN: Duration = Duration::from_micros(16_667);
/// The scene opens the window at its 30th frame; it stands well before this one.
const STANDS: u32 = 150;

/// The decoders' threads, by the name they are started with.
const DECODER: &str = "worn on a profile"; // i18n: not shown (a thread)

struct Bench<'a> {
    draw: &'a Drawing,
    ctx: egui::Context,
    app: App,
    screen: Rect,
    from: Instant,
    /// When the window wants its next frame, whoever asked for it (as eframe is told).
    wanted: Arc<Mutex<Option<Instant>>>,
}

fn sooner(wanted: &Mutex<Option<Instant>>, delay: Duration) {
    if let Some(at) = Instant::now().checked_add(delay) {
        let mut wanted = wanted.locked();
        *wanted = Some(wanted.map_or(at, |w| w.min(at)));
    }
}

impl Bench<'_> {
    /// One frame; the time its interface and its drawing took.
    fn frame(&mut self, events: Vec<Event>) -> anyhow::Result<[f64; 3]> {
        *self.wanted.locked() = None;
        let mut raw = RawInput { screen_rect: Some(self.screen), time: Some(self.from.elapsed().as_secs_f64()), focused: true, events, ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
        let at = Instant::now();
        self.app.logic_offline(&self.ctx);
        let app = &mut self.app;
        let full = self.ctx.run_ui(raw, |ui| app.draw(ui));
        let ui = at.elapsed().as_secs_f64() * 1e3;
        sooner(&self.wanted, full.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay));
        let (tess, gpu) = self.draw.present(&self.ctx, full)?;
        Ok([ui, tess, gpu])
    }

    /// Frames as the window asks for them, for `LOOK`.
    fn look(&mut self, name: &str) -> anyhow::Result<()> {
        let spent = |decoders: bool| -> (usize, u64) {
            let me = crate::threads::this_thread();
            let all = crate::threads::threads();
            let of: Vec<u64> = all.iter().filter(|(id, t)| if decoders { t.name == DECODER } else { **id == me }).map(|(_, t)| t.cpu).collect();
            (of.len(), of.iter().sum())
        };
        let (start, window, decoders) = (Instant::now(), spent(false).1, spent(true).1);
        let (mut times, mut frames) = ([0.0; 3], 0u32);
        while start.elapsed() < LOOK {
            let at = Instant::now();
            let t = self.frame(Vec::new())?;
            times.iter_mut().zip(t).for_each(|(sum, t)| *sum += t);
            frames += 1;
            while start.elapsed() < LOOK && (at.elapsed() < SCREEN || self.wanted.locked().is_none_or(|w| Instant::now() < w)) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let seconds = start.elapsed().as_secs_f64();
        let (n, busy) = spent(true);
        let own = crate::perf::own::now();
        let each = |ms: f64| ms / f64::from(frames.max(1));
        let share = |from: u64, to: u64| to.saturating_sub(from) as f64 * 1e-7 / seconds * 100.0;
        println!(
            "{name:>28}  {:5.1} frames/s  each {:5.2} ms (ui {:5.2} + tess {:4.2} + gpu {:5.2})  window's thread {:5.1} %  decoders {n}, {:5.1} % of a core  memory {:6.1} MB, commit {:6.1} MB, heap {:6.1} MB, graphics {:6.1} MB", // i18n: not shown (a developer's bench)
            f64::from(frames) / seconds,
            each(times.iter().sum()),
            each(times[0]),
            each(times[1]),
            each(times[2]),
            share(window, spent(false).1),
            share(decoders, busy),
            own.private_working,
            own.commit,
            own.heap_used,
            own.graphics,
        );
        Ok(())
    }
}

pub(super) fn run(draw: &Drawing, size: [f32; 2]) -> anyhow::Result<()> {
    for (scene_name, large, name) in [("worn-still", 1, "still"), ("worn-1", 1, "moving"), ("worn-1", 3, "moving, large")] { // i18n: not shown (the bench)
        let mut settings = Settings::default();
        settings.appearance.background = Background::None;
        let ctl = Controller::new(settings.clone());
        let snapshot = scene::dressed(&crate::screenshot::idle_snapshot(&settings, &[]), scene_name);
        ctl.set_snapshot(snapshot.clone());
        let backend: Ctl = Arc::new(Local::new(ctl));
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let wanted = Arc::new(Mutex::new(None));
        let w = wanted.clone();
        ctx.set_request_repaint_callback(move |info| sooner(&w, info.delay));
        let mut app = App::offline(backend);
        app.set_gpu(draw.handles());
        app.set_page(Page::Home, 0.0);
        let mut b = Bench { draw, ctx, app, screen: Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1])), from: Instant::now(), wanted };
        for f in 0..STANDS {
            scene::act(&b.ctx, &mut b.app, scene_name, &snapshot, f, large);
            // (Before the window opens, once: the page alone.)
            if f == 29 && name == "still" {
                for _ in 0..90 {
                    b.frame(Vec::new())?;
                    std::thread::sleep(Duration::from_millis(8));
                }
                b.look("nothing open")?; // i18n: not shown (the bench)
            }
            b.frame(Vec::new())?;
            std::thread::sleep(Duration::from_millis(8));
        }
        b.look(&format!("open, {name}"))?; // i18n: not shown (the bench)
        let key = |pressed| Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        b.frame(vec![key(true)])?;
        b.frame(vec![key(false)])?;
        for _ in 0..90 {
            b.frame(Vec::new())?;
            std::thread::sleep(Duration::from_millis(8));
        }
        b.look(&format!("closed again, {name}"))?; // i18n: not shown (the bench)
        draw.shed();
    }
    Ok(())
}
