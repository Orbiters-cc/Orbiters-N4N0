//! `orbiters-desktop --gpu-bench frametime --customize [--size <w>x<h>] [--gpu …]` (batch 1329): what Home's "Customize" costs beside the
//! made-up avatar that stands there (`ORBITERS_SHOW_CHARACTER=<file>`: that one). Off screen and in real time, as [`super::person`]: a frame is
//! drawn when the window asks for one. Nothing open; the avatar's own menu open; what it finds; one of its sliders and a body shape's
//! slider that move in every frame; a switch pressed twice a second; and closed again. Each prints the frames a second, a frame's time,
//! the window's thread, all threads of this process, and its memory.

use super::Drawing;
use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::pages::Page;
use crate::screenshot::{b1252_home, b1329_own_menu as scene};
use egui::{vec2, Pos2, RawInput, Rect, ViewportId};
use orbiters_core::appearance::Background;
use orbiters_core::locks::*;
use orbiters_core::settings::Settings;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_secs(5);
const SCREEN: Duration = Duration::from_micros(16_667);

fn sooner(wanted: &Mutex<Option<Instant>>, delay: Duration) {
    if let Some(at) = Instant::now().checked_add(delay) {
        let mut wanted = wanted.locked();
        *wanted = Some(wanted.map_or(at, |w| w.min(at)));
    }
}

/// What a hand does before each frame of a look.
type Hand = fn(&mut App, u32);

fn nothing(_: &mut App, _: u32) {}

pub(super) fn run(draw: &Drawing, size: [f32; 2]) -> anyhow::Result<()> {
    let mut settings = Settings::default();
    settings.appearance.background = Background::None;
    let ctl = Controller::new(settings.clone());
    let mut snapshot = crate::screenshot::idle_snapshot(&settings, &[]);
    b1252_home::signed_in(&mut snapshot);
    ctl.set_snapshot(snapshot);
    let backend: Ctl = Arc::new(Local::new(ctl));
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let wanted = Arc::new(Mutex::new(None));
    let w = wanted.clone();
    ctx.set_request_repaint_callback(move |info| sooner(&w, info.delay));
    let mut app = App::offline(backend);
    app.set_gpu(draw.handles());
    app.set_page(Page::Home, 0.0);
    let (screen, from) = (Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1])), Instant::now());
    let mut frame = |app: &mut App| -> anyhow::Result<[f64; 3]> {
        *wanted.locked() = None;
        let mut raw = RawInput { screen_rect: Some(screen), time: Some(from.elapsed().as_secs_f64()), focused: true, ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
        let at = Instant::now();
        app.logic_offline(&ctx);
        let full = ctx.run_ui(raw, |ui| app.draw(ui));
        let ui = at.elapsed().as_secs_f64() * 1e3;
        sooner(&wanted, full.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay));
        let (tess, gpu) = draw.present(&ctx, full)?;
        Ok([ui, tess, gpu])
    };
    for f in 0..400 {
        scene::stage(&ctx, &mut app, "b1329-own-closed", f);
        frame(&mut app)?;
        if f > 40 && app.home_mut().character_mut().ready() {
            break;
        }
    }
    let mut look = |app: &mut App, name: &str, hand: Hand, moves: bool| -> anyhow::Result<()> {
        // (What opens or folds up has come to rest.)
        for f in 0..90 {
            hand(app, f);
            frame(app)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        let spent = || {
            let (me, all) = (crate::threads::this_thread(), crate::threads::threads());
            (all.get(&me).map_or(0, |t| t.cpu), all.values().map(|t| t.cpu).sum::<u64>())
        };
        let (start, before) = (Instant::now(), spent());
        let (mut times, mut all) = ([0.0; 3], vec![]);
        while start.elapsed() < LOOK {
            let at = Instant::now();
            hand(app, all.len() as u32);
            let t = frame(app)?;
            times.iter_mut().zip(t).for_each(|(sum, t)| *sum += t);
            all.push(t.iter().sum::<f64>());
            while start.elapsed() < LOOK && (at.elapsed() < SCREEN || (!moves && wanted.locked().is_none_or(|w| Instant::now() < w))) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let (seconds, after, n) = (start.elapsed().as_secs_f64(), spent(), all.len());
        all.sort_by(f64::total_cmp);
        let own = crate::perf::own::now();
        let share = |from: u64, to: u64| to.saturating_sub(from) as f64 * 1e-7 / seconds * 100.0;
        println!(
            "{name:>26}  {:5.1} frames/s  ui {:5.2} + tess {:4.2} + gpu {:5.2} ms, 99 % under {:5.2}  window's thread {:5.1} %, all {:5.1} % of a core  memory {:6.1} MB, commit {:6.1} MB, heap {:5.1} MB, graphics {:6.1} MB", // i18n: not shown (the bench)
            n as f64 / seconds,
            times[0] / n as f64,
            times[1] / n as f64,
            times[2] / n as f64,
            all[n * 99 / 100],
            share(before.0, after.0),
            share(before.1, after.1),
            own.private_working,
            own.commit,
            own.heap_used,
            own.graphics,
        );
        Ok(())
    };
    look(&mut app, "nothing open", nothing, false)?; // i18n: not shown (the bench)
    scene::stage(&ctx, &mut app, "b1329-own-menu", 400);
    look(&mut app, "its menu open", nothing, false)?; // i18n: not shown (the bench)
    look(&mut app, "its menu's slider moves", |app, f| scene::slide(app, (f as f32 * 0.1).sin() * 0.5 + 0.5), true)?; // i18n: not shown (the bench)
    look(&mut app, "a switch, twice a second", |app, f| if f % 30 == 0 { scene::press(app, f % 60 == 0) }, false)?; // i18n: not shown (the bench)
    scene::stage(&ctx, &mut app, "b1329-own-search", 400);
    look(&mut app, "the search, shapes", nothing, false)?; // i18n: not shown (the bench)
    look(&mut app, "a shape's slider moves", |app, f| app.home_mut().character_mut().set_shape(0, Some((f as f32 * 0.1).sin() * 0.5 + 0.5), true), true)?; // i18n: not shown (the bench)
    let (clothes, host) = app.home_mut().clothes_mut();
    clothes.close(host);
    look(&mut app, "closed again", nothing, false)?; // i18n: not shown (the bench)
    Ok(())
}
