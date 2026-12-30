//! `orbiters-desktop --gpu-bench frametime --glass <looks> [--size <w>x<h>] [--scale <n>] [--rounds <n>] [--frames <n>] [--gpu …]`
//! (batch 1244): what the glass of a person's window costs beside the plain one. `<looks>`: ways of drawing it with `/` between,
//! each as [`Study::parse`] reads it (`solid/panel/panel,one-colour`); a round goes through all of them, so that what the
//! machine does meanwhile meets each alike. Everyone in it is made up.
//!
//! Off screen, frames one after the other with nothing between, on a clock of its own of 60 Hz: the window closed, open and
//! still (only the dots of the side bar pulse, as they do for half a minute after the last input), at rest after that, with a frame, a nameplate and an effect that move, while it opens and closes, over a moving background, and while
//! the window is resized. A line of numbers for each: medians and the worst hundredth of the window's thread and of the GPU by
//! its own clock (what is drawn before the window's own pass, that pass, and of the first the page's copy and its blurs).

use super::Drawing;
use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::pages::Page;
use crate::screenshot::b1239_person as scene;
use egui::{vec2, Event, Pos2, RawInput, Rect, ViewportId};
use orbiters_core::appearance::{Background, Fill, WindowTheme};
use orbiters_core::settings::Settings;
use orbiters_ui::glass::{self, Study};
use std::sync::Arc;
use std::time::Instant;

/// The frame the scene is handed its made-up pictures by, and one its window stands well before.
const STANDS: u32 = 140;
/// Frames of an opening or a closing.
const MORPH: usize = 32;

pub(super) struct Options {
    pub looks: String,
    pub size: [f32; 2],
    pub scale: f32,
    pub rounds: usize,
    pub frames: usize,
}

/// What [`surfaces`] measures the window in.
#[derive(Clone, Copy)]
enum Look {
    /// The normal theme's frames and elements; with the first start's notice, which stays open over the page until it is closed.
    Surfaces([Fill; 2], bool),
    Retro,
}

struct Bench<'a> {
    draw: &'a Drawing,
    ctx: egui::Context,
    app: App,
    size: [f32; 2],
    scale: f32,
    frame: u32,
}

/// One frame: the window's thread (its interface, its shapes, its commands), the GPU before the window's pass and in it, the
/// page's copy and its blurs.
type Took = [f64; 5];

impl Bench<'_> {
    fn frame(&mut self, events: Vec<Event>) -> anyhow::Result<Took> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(self.size[0], self.size[1]) / self.scale);
        let mut raw = RawInput { screen_rect: Some(screen), time: Some(f64::from(self.frame) / 60.0), focused: true, events, ..Default::default() };
        let root = raw.viewports.entry(ViewportId::ROOT).or_default();
        root.focused = Some(true);
        root.native_pixels_per_point = Some(self.scale);
        self.frame += 1;
        let at = Instant::now();
        self.app.logic_offline(&self.ctx);
        let app = &mut self.app;
        let full = self.ctx.run_ui(raw, |ui| app.draw(ui));
        let ui = at.elapsed().as_secs_f64() * 1e3;
        let before = glass::made(&self.draw.renderer);
        let (cpu, before_pass, pass) = self.draw.timed(&self.ctx, full, self.size.map(|v| v.round() as u32), self.scale)?;
        // (Read back a frame later; a frame that made no copy has none.)
        let copied = glass::made(&self.draw.renderer) != before;
        let [copy, blurs] = if copied { glass::took(&self.draw.renderer).unwrap_or_default().map(f64::from) } else { [0.0; 2] };
        Ok([ui + cpu, before_pass, pass, copy, blurs])
    }

    fn look(&mut self, name: &str, how: &str, round: usize, frames: usize, mut each: impl FnMut(&mut Self, usize) -> Vec<Event>) -> anyhow::Result<()> {
        let mut all = Vec::with_capacity(frames);
        for n in 0..frames {
            let events = each(self, n);
            all.push(self.frame(events)?);
        }
        let of = |f: &dyn Fn(&Took) -> f64, share: f64| {
            let mut v: Vec<f64> = all.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            v[(((v.len() - 1) as f64) * share).round() as usize]
        };
        let gpu = |t: &Took| t[1] + t[2];
        let some = |i: usize| {
            let mut v: Vec<f64> = all.iter().map(|t| t[i]).filter(|v| *v > 0.0).collect();
            v.sort_by(f64::total_cmp);
            (v.get(v.len() / 2).copied().unwrap_or(0.0), v.len())
        };
        let mean = |f: &dyn Fn(&Took) -> f64| all.iter().map(f).sum::<f64>() / all.len().max(1) as f64;
        println!(
            "row,{name},{how},{round},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{:.1},{:.1}", // i18n: not shown (a developer's bench)
            all.len(),
            of(&|t| t[0], 0.5),
            of(&|t| t[0], 0.99),
            of(&gpu, 0.5),
            of(&gpu, 0.99),
            mean(&gpu),
            of(&|t| t[1], 0.5),
            of(&|t| t[2], 0.5),
            some(3).0,
            some(4).0,
            some(3).1,
            crate::perf::own::now().graphics,
            self.draw.allocated(),
        );
        Ok(())
    }

    fn key(&mut self) -> anyhow::Result<()> {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() }])?;
        }
        Ok(())
    }
}

fn staged<'a>(draw: &'a Drawing, o: &Options, scene_name: &str, background: Background) -> anyhow::Result<Bench<'a>> {
    staged_as(draw, o, scene_name, background, None)
}

fn staged_as<'a>(draw: &'a Drawing, o: &Options, scene_name: &str, background: Background, look: Option<Look>) -> anyhow::Result<Bench<'a>> {
    let mut settings = Settings::default();
    match look {
        Some(Look::Surfaces([frames, elements], notice)) => {
            (settings.appearance.frames, settings.appearance.elements) = (Some(frames), Some(elements));
            if !notice {
                (settings.usage, settings.diagnostics) = (orbiters_core::settings::UsageSettings::answer(true), orbiters_core::settings::DiagnosticsSettings::answer(true));
            }
        }
        Some(Look::Retro) => settings.appearance.theme = Some(WindowTheme::Retro),
        None => {}
    }
    settings.appearance.background = background;
    settings.appearance.animate = background != Background::None;
    let ctl = Controller::new(settings.clone());
    let snapshot = scene::dressed(&crate::screenshot::idle_snapshot(&settings, &[]), scene_name);
    ctl.set_snapshot(snapshot.clone());
    let backend: Ctl = Arc::new(Local::new(ctl));
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut app = App::offline(backend);
    app.set_gpu(draw.handles());
    app.set_page(Page::Home, 0.0);
    let mut b = Bench { draw, ctx, app, size: o.size, scale: o.scale, frame: 0 };
    // (Not its 30th frame, which opens the window: that is this bench's to do.)
    for f in (0..STANDS).filter(|f| *f != 30) {
        scene::act(&b.ctx, &mut b.app, scene_name, &snapshot, f, 1);
        b.frame(Vec::new())?;
    }
    Ok(b)
}

pub(super) fn run(draw: &Drawing, o: &Options) -> anyhow::Result<()> {
    let looks: Vec<(&str, Study)> = o.looks.split('/').map(|w| Study::parse(w).map(|s| (w, Study { always: true, ..s })).ok_or_else(|| anyhow::anyhow!("--glass: {w}"))).collect::<Result<_, _>>()?;
    println!("head,look,how,round,frames,cpu,cpu99,gpu,gpu99,gpu_mean,gpu_before,gpu_pass,copy,blurs,copies,graphics_mb,allocated_mb"); // i18n: not shown (a developer's bench)
    // (Round 0 makes every pipeline and is not counted.)
    for round in 0..=o.rounds {
        for (how, study) in &looks {
            glass::study(*study);
            let n = if round == 0 { 12 } else { o.frames };
            let how = how.replace(',', "+");
            let mut b = staged(draw, o, "worn-still", Background::None)?;
            b.look("closed", &how, round, n, |_, _| Vec::new())?; // i18n: not shown (the bench)
            // Openings and closings, one after the other: each frame of them.
            b.look("morph", &how, round, if round == 0 { MORPH * 2 } else { MORPH * 6 }, |b, n| { // i18n: not shown (the bench)
                if n % (2 * MORPH) == 0 {
                    scene::open(&b.ctx, &mut b.app);
                }
                let pressed = n % (2 * MORPH) == MORPH;
                if pressed || n % (2 * MORPH) == MORPH + 1 {
                    return vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() }];
                }
                Vec::new()
            })?;
            scene::open(&b.ctx, &mut b.app);
            for _ in 0..90 {
                b.frame(Vec::new())?;
            }
            b.look("still", &how, round, n, |_, _| Vec::new())?; // i18n: not shown (the bench)
            // Nothing done for longer than the dots of the side bar go on for: nothing at all moves.
            b.frame += (orbiters_ui::anim::REST_AFTER * 60.0) as u32 + 60;
            for _ in 0..4 {
                b.frame(Vec::new())?;
            }
            b.look("at-rest", &how, round, n, |_, _| Vec::new())?; // i18n: not shown (the bench)
            let whole = b.size;
            b.look("resized", &how, round, n, |b, n| { // i18n: not shown (the bench)
                let k = ((n % 60) as f32 - 30.0).abs() * 4.0;
                b.size = [whole[0] - k, whole[1] - k];
                Vec::new()
            })?;
            b.size = whole;
            b.key()?;
            for _ in 0..60 {
                b.frame(Vec::new())?;
            }
            b.look("closed-again", &how, round, n, |_, _| Vec::new())?; // i18n: not shown (the bench)
            drop(b);
            draw.shed();
            for (name, dressed, background) in [("worn-moving", "worn-1", Background::None), ("page-moving", "worn-still", Background::GradientWaves)] { // i18n: not shown (the bench)
                let mut b = staged(draw, o, dressed, background)?;
                scene::open(&b.ctx, &mut b.app);
                for _ in 0..90 {
                    b.frame(Vec::new())?;
                }
                b.look(name, &how, round, n, |_, _| Vec::new())?;
                drop(b);
                draw.shed();
            }
        }
    }
    Ok(())
}

/// `--surfaces <frames>:<elements>/...` (batch 1247), by the settings' names (`transparent:transparent/glass:transparent`): Home
/// with its friends list, which is there all the time; `retro` among them is the retro theme, `glass:glass+notice` has the first start's
/// notice open over the page. Nothing moving, its list scrolled, over a background that moves, both at
/// once, and the window resized.
pub(super) fn surfaces(draw: &Drawing, o: &Options) -> anyhow::Result<()> {
    let fill = |name: &str| serde_json::from_value::<Fill>(name.into()).map_err(|_| anyhow::anyhow!("--surfaces: {name}"));
    let looks: Vec<(&str, Look)> = o.looks.split('/').map(|w| {
        if w == "retro" {
            return Ok((w, Look::Retro));
        }
        let (of, notice) = w.strip_suffix("+notice").map_or((w, false), |of| (of, true));
        let (frames, elements) = of.split_once(':').ok_or_else(|| anyhow::anyhow!("--surfaces: {w}"))?;
        anyhow::Ok((w, Look::Surfaces([fill(frames)?, fill(elements)?], notice)))
    }).collect::<Result<_, _>>()?;
    glass::study(Study { always: true, ..Study::default() });
    println!("head,look,how,round,frames,cpu,cpu99,gpu,gpu99,gpu_mean,gpu_before,gpu_pass,copy,blurs,copies,graphics_mb,allocated_mb"); // i18n: not shown (a developer's bench)
    // Over the friends list, up and down.
    let scrolled = |b: &mut Bench, n: usize| {
        let at = egui::pos2(b.size[0] / b.scale - 150.0, b.size[1] / b.scale * 0.5);
        let way = if n % 60 < 30 { -14.0 } else { 14.0 };
        vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, way), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Wheel }]
    };
    for round in 0..=o.rounds {
        for (how, look) in &looks {
            let n = if round == 0 { 12 } else { o.frames };
            for (background, name) in [(Background::None, "still"), (Background::PatternWaves, "moving")] { // i18n: not shown (the bench)
                let mut b = staged_as(draw, o, "worn-still", background, Some(*look))?;
                for _ in 0..60 {
                    b.frame(Vec::new())?;
                }
                b.look(name, how, round, n, |_, _| Vec::new())?;
                b.look(&format!("{name}+scrolled"), how, round, n, scrolled)?;
                if background == Background::None {
                    b.frame += (orbiters_ui::anim::REST_AFTER * 60.0) as u32 + 60;
                    for _ in 0..4 {
                        b.frame(Vec::new())?;
                    }
                    b.look("at-rest", how, round, n, |_, _| Vec::new())?; // i18n: not shown (the bench)
                    let whole = b.size;
                    b.look("resized", how, round, n, |b, n| { // i18n: not shown (the bench)
                        let k = ((n % 60) as f32 - 30.0).abs() * 4.0;
                        b.size = [whole[0] - k, whole[1] - k];
                        Vec::new()
                    })?;
                }
                drop(b);
                draw.shed();
            }
        }
    }
    Ok(())
}
