//! `orbiters-desktop --gpu-bench <scenario> [--gpu integrated|graphics-card] [--seconds <s>] [--warmup <s>]
//! [--session <name>] [--publish <hz> [--background]] [--size <w>x<h>] [--position <x>,<y>] [--alternate <s>]
//! [--watches]` opens
//! the real window on the GPU asked for, over a stand-in controller (the screenshots' made-up snapshot and the real
//! session library; the controller is not started), without taking the focus, drives it with synthetic input and
//! prints its frames each second and a summary: what docs/igpu-experiment.md measured with scripts/gpu-lab.
//!
//! `--backdrop <id>` (a background of Settings, Appearance) with `live` is a focused window with an animated background;
//! `backgrounds` times each background alone, without a window ([`crate::background_bench`]).
//!
//! Scenarios: `idle` (Home, nothing moves: its music is looked at on a thread, which asks for a frame when it
//! changed; `--idle-frames` counts every page's frames at rest without a window), `still` (Settings, no frame at all), `live` (Home as if focused, so looping animations run), `scroll` (Settings scrolled up and down), `pages`
//! (another page every second), `splats` (the 3D view of the session whose folder name contains `--session`,
//! orbiting), `splats-still` (that 3D view, still). `--publish` republishes the snapshot that many times a second, as
//! the tray service does while recording or with N4N0's menu open; with `--background` it is drawn as a window behind
//! VRChat draws it ([`crate::ipc::BACKGROUND_PACE`]). `--alternate` has `scroll` and `splats` move for that long, then
//! rest as long, and so on. `--view-gpu always` draws the 3D view's splats on the integrated GPU while the window draws
//! on the graphics card (`settings::ViewGpu`; `never`, the default here, keeps them on the window's GPU). `--watches`
//! adds, each second, how many of the pages' watches look (`pages::watch`): with `still` (Settings, whose watch keeps
//! the microphones open) and the window minimized then restored by hand, it shows that they end and start again.
//!
//! `tour [--rounds n] [--rest s] [--budget-mb m]` (batch 1130 O): Home at rest, then every page, Home's features and the 3D
//! view of `--session` in turn, back to Home and `--rest` seconds there, `--rounds` times; this process's memory
//! ([`crate::perf::own`]) and the GPU allocations of the window's device are printed at every step. With `--budget-mb`,
//! the run fails when the commit after the last rest on Home is over it: memory a page took that did not come back.

mod character;
mod customize;
mod glass;
mod person;

use orbiters_core::locks::*;
use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::{self, Controller};
use crate::pages::Page;
use anyhow::Context as _;
use egui::{pos2, vec2, Event, Pos2, RawInput, Rect, ViewportCommand, ViewportId};
use orbiters_core::settings::{Settings, ViewGpu, WindowGpu};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `--watches`: the count of the pages' watches is printed each second.
static WATCHES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scenario {
    Idle,
    Still,
    Live,
    Scroll,
    Pages,
    Splats,
    SplatsStill,
    Tour,
}

/// `--budget-mb`: the tour's last look on Home was over it.
static OVER_BUDGET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn run(args: &[String]) -> anyhow::Result<()> {
    // As the window lists them (window.rs).
    orbiters_core::bundle::listed_for_a_person();
    // (`--sandbox <folder>` is taken before anything is read: harness.rs.)
    let mut args = args.to_vec();
    if let Some(at) = args.iter().position(|a| a == "--sandbox") {
        args.drain(at..(at + 2).min(args.len()));
    }
    let args = args.as_slice();
    if args.first().map(String::as_str) == Some("backgrounds") {
        return crate::background_bench::run(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("frametime") {
        return run_frametime(&args[1..]);
    }
    let scenario = match args.first().map(String::as_str) {
        Some("idle") => Scenario::Idle,
        Some("still") => Scenario::Still,
        Some("live") => Scenario::Live,
        Some("scroll") => Scenario::Scroll,
        Some("pages") => Scenario::Pages,
        Some("splats") => Scenario::Splats,
        Some("splats-still") => Scenario::SplatsStill,
        Some("tour") => Scenario::Tour,
        _ => anyhow::bail!("usage: --gpu-bench idle|still|live|scroll|pages|splats|splats-still|tour|frametime|backgrounds [--rounds n] [--rest s] [--budget-mb m] [--gpu integrated|graphics-card] [--seconds s] [--warmup s] [--session name] [--publish hz [--background]] [--size WxH] [--position x,y] [--alternate s] [--view-gpu always|never]"),
    };
    let mut gpu = WindowGpu::IntegratedGpu;
    let mut view_gpu = ViewGpu::Never;
    let (mut seconds, mut warmup, mut publish, mut alternate) = (30.0f64, 3.0f64, 0.0f64, 0.0f64);
    let mut size = [1280.0f32, 820.0];
    let mut background = false;
    let mut position: Option<[f32; 2]> = None;
    let mut session = String::new(); // The library's first, when none is named.
    let (mut rounds, mut rest, mut budget) = (2usize, 20.0f64, None::<f32>);
    let mut appearance = orbiters_core::appearance::AppearanceSettings::default();
    let mut optimized = false;
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--gpu" => {
                gpu = match it.next().map(String::as_str) {
                    Some("integrated") => WindowGpu::IntegratedGpu,
                    Some("graphics-card") => WindowGpu::GraphicsCard,
                    _ => anyhow::bail!("--gpu integrated|graphics-card"),
                }
            }
            "--view-gpu" => {
                view_gpu = match it.next().map(String::as_str) {
                    Some("always") => ViewGpu::Always,
                    Some("never") => ViewGpu::Never,
                    _ => anyhow::bail!("--view-gpu always|never"),
                }
            }
            "--seconds" => seconds = it.next().context("--seconds <s>")?.parse()?,
            "--warmup" => warmup = it.next().context("--warmup <s>")?.parse()?,
            "--publish" => publish = it.next().context("--publish <hz>")?.parse()?,
            "--background" => background = true,
            "--watches" => WATCHES.store(true, std::sync::atomic::Ordering::Relaxed),
            "--backdrop" => {
                let id = it.next().context("--backdrop <website id>")?;
                appearance.background = crate::appearance::BACKGROUNDS.into_iter().find(|b| crate::appearance::scene(*b).id() == id).context("no such background")?;
            }
            "--alternate" => alternate = it.next().context("--alternate <s>")?.parse()?,
            "--session" => session = it.next().context("--session <name>")?.clone(),
            "--rounds" => rounds = it.next().context("--rounds <n>")?.parse()?,
            "--rest" => rest = it.next().context("--rest <s>")?.parse()?,
            "--budget-mb" => budget = Some(it.next().context("--budget-mb <MB>")?.parse()?),
            "--size" => {
                let (w, h) = it.next().and_then(|s| s.split_once('x')).context("--size <w>x<h>")?;
                size = [w.parse()?, h.parse()?];
            }
            "--position" => {
                let (x, y) = it.next().and_then(|s| s.split_once(',')).context("--position <x>,<y>")?;
                position = Some([x.parse()?, y.parse()?]);
            }
            "--optimized" => optimized = true,
            other => anyhow::bail!("unknown option {other}"),
        }
    }
    let mut settings = Settings { view_gpu, appearance, ..Default::default() };
    if optimized {
        settings.orbit.rendering = orbiters_core::settings::MenuRendering::Optimized;
    }
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let chosen = sessions.iter().find(|s| s.dir.file_name().is_some_and(|n| n.to_string_lossy().contains(&session))).map(|s| s.dir.clone());
    if matches!(scenario, Scenario::Splats | Scenario::SplatsStill) && chosen.is_none() {
        anyhow::bail!("no session named like {session} in {}", settings.sessions_dir.display());
    }
    let ctl = Controller::new(settings.clone());
    let snapshot = crate::screenshot::idle_snapshot(&settings, &sessions);
    ctl.set_snapshot(snapshot.clone());
    let news = (publish > 0.0).then(|| News { ctl: ctl.clone(), snapshot, hz: publish, background });
    let backend: Ctl = Arc::new(Local::new(ctl));
    println!("pid {}", std::process::id());
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Orbiters - N4N0 GPU bench")
        .with_app_id("orbiters-desktop-bench")
        .with_decorations(false)
        .with_inner_size(size)
        .with_active(false)
        .with_icon(crate::app::window_icon());
    if let Some(p) = position {
        viewport = viewport.with_position(p);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        centered: position.is_none(),
        wgpu_options: crate::gpu::options(crate::gpu::On::Gpu(gpu)),
        system_font_fallback: false,
        ..Default::default()
    };
    eframe::run_native(
        "Orbiters - N4N0 GPU bench",
        options,
        Box::new(move |cc| {
            let mut bench = Bench::new(cc, backend, scenario, chosen, seconds, warmup, alternate, view_gpu == ViewGpu::Always && gpu == WindowGpu::GraphicsCard);
            if scenario == Scenario::Tour {
                bench.tour = Some(Tour::new(bench.session.is_some(), rounds, rest, budget));
            }
            if let Some(news) = news {
                news.start(&cc.egui_ctx);
            }
            Ok(Box::new(bench))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    anyhow::ensure!(!OVER_BUDGET.load(std::sync::atomic::Ordering::Relaxed), "over the memory budget"); // i18n: not shown (a developer's bench)
    Ok(())
}

/// The tray service's news, republished `hz` times a second.
struct News {
    ctl: controller::Shared,
    snapshot: crate::state::Snapshot,
    hz: f64,
    /// Drawn as by a window behind VRChat ([`crate::ipc::BACKGROUND_PACE`]) instead of a frame each.
    background: bool,
}

impl News {
    fn start(self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        if self.background {
            // The controller asks for a frame on every change: it asks a context nobody draws instead.
            self.ctl.attach(&egui::Context::default());
        }
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs_f64(1.0 / self.hz));
            self.ctl.set_snapshot(self.snapshot.clone());
            if self.background {
                ctx.request_repaint_after(crate::ipc::BACKGROUND_PACE);
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    /// The page shows; the 3D view waits for the session list.
    Start,
    /// The session's detail opened at this time.
    Detail(f64),
    /// The 3D view loads its splats since this time.
    Loading(f64),
    /// Warming up until this time, then measuring.
    Warmup(f64),
    /// Measuring since this time.
    Measure(f64),
}

struct Bench {
    app: App,
    gpu: Option<crate::gpu::Handles>,
    scenario: Scenario,
    session: Option<PathBuf>,
    seconds: f64,
    warmup: f64,
    stage: Stage,
    /// Frames this second, the intervals between frames while measuring, the last frame.
    frames: Arc<Mutex<Frames>>,
    next_page: f64,
    pages: usize,
    pressed: bool,
    /// Seconds of moving, then of rest, in turn (0: always moving).
    alternate: f64,
    /// The 3D view's splats on the integrated GPU.
    view_integrated: bool,
    /// `tour`: where it is.
    tour: Option<Tour>,
    /// CPU time spent in `App::logic` for the current frame (ms).
    last_logic_ms: f64,
}

/// A step of the tour (`--gpu-bench tour`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Page(Page),
    /// A feature of Home's (N4N0's menu), pressed on Home.
    Feature(orbiters_n4n0_core::menu::Target),
    /// The session's detail, then its 3D view, waited for, then closed.
    OpenSession,
    OpenViewer,
    CloseViewer,
    /// Public Avatars in Home's place (Home's button), then Home again.
    PublicAvatars,
    HomeAgain,
    /// Back on Home, at rest for the tour's `rest`.
    Rest,
}

struct Tour {
    steps: Vec<Step>,
    at: usize,
    /// When the step at `at` is done.
    until: f64,
    /// Seconds on Home at rest, before the tour and after each round.
    rest: f64,
    budget: Option<f32>,
}

impl Tour {
    /// How long each page shows: its pictures and lists are read meanwhile.
    const DWELL: f64 = 2.5;

    fn new(session: bool, rounds: usize, rest: f64, budget: Option<f32>) -> Self {
        use orbiters_n4n0_core::menu::Target;
        let mut round = vec![Step::Page(Page::Projects), Step::Page(Page::Social), Step::Page(Page::Sessions)];
        if session {
            round.extend([Step::OpenSession, Step::OpenViewer, Step::CloseViewer]);
        }
        round.extend([Step::Page(Page::History), Step::Page(Page::Events), Step::Page(Page::Settings), Step::Page(Page::Home)]);
        for feature in [Target::YouTube, Target::Call, Target::Photo, Target::Music, Target::Light] {
            round.extend([Step::Feature(feature), Step::Feature(Target::Back)]);
        }
        round.extend([Step::PublicAvatars, Step::HomeAgain, Step::Rest]);
        let mut steps = vec![Step::Rest];
        for _ in 0..rounds.max(1) {
            steps.extend(round.iter().copied());
        }
        Self { steps, at: 0, until: f64::INFINITY, rest, budget }
    }
}

#[derive(Default)]
struct Frames {
    this_second: u32,
    intervals: Vec<f64>,
    cpu_ms: Vec<f64>,
    last: Option<Instant>,
}

impl Bench {
    #[allow(clippy::too_many_arguments)]
    fn new(cc: &eframe::CreationContext<'_>, backend: Ctl, scenario: Scenario, session: Option<PathBuf>, seconds: f64, warmup: f64, alternate: f64, view_integrated: bool) -> Self {
        let mut app = App::new(cc, backend);
        if let Some(rs) = &cc.wgpu_render_state {
            let info = rs.adapter.get_info();
            println!("adapter {} ({:?}, {:04x}:{:04x}), {:?}", info.name, info.device_type, info.vendor, info.device, rs.target_format);
        }
        let gpu = cc.wgpu_render_state.as_ref().map(crate::gpu::Handles::of_window);
        let page = match scenario {
            Scenario::Idle | Scenario::Live | Scenario::Pages | Scenario::Tour => Page::Home,
            Scenario::Scroll | Scenario::Still => Page::Settings,
            Scenario::Splats | Scenario::SplatsStill => Page::Sessions,
        };
        app.set_page(page, 0.0);
        Self {
            app,
            gpu,
            scenario,
            session,
            seconds,
            warmup,
            stage: Stage::Start,
            frames: Default::default(),
            next_page: 0.0,
            pages: 0,
            pressed: false,
            alternate,
            view_integrated,
            tour: None,
            last_logic_ms: 0.0,
        }
    }

    /// The tour's step at `now`: done when its time is up (the 3D view once it shows).
    fn tour(&mut self, ctx: &egui::Context, now: f64) {
        let Some(tour) = self.tour.as_mut() else { return };
        // Over: the window closes.
        let Some(&step) = tour.steps.get(tour.at) else { return };
        let loading = step == Step::OpenViewer && !self.app.sessions_mut().viewer_loaded() && now < tour.until + 20.0;
        if now < tour.until || loading {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        // The step is over: what the process holds now, then the next one.
        let label = match step {
            Step::Page(p) => format!("{p:?}"),
            Step::Feature(t) => format!("Home {t:?}"),
            other => format!("{other:?}"),
        };
        let own = crate::perf::own::now();
        let gpu = self.gpu.as_ref().and_then(|g| g.device.generate_allocator_report());
        let textures = ctx.tex_manager().read().allocated().map(|(_, meta)| meta.bytes_used() as u64).sum::<u64>();
        let n = ctx.tex_manager().read().num_allocated();
        println!(
            "memory after {label}: {own}; GPU allocations {:.1} MB in blocks of {:.1} MB; {n} textures of {:.1} MB", // i18n: not shown (a developer's bench)
            gpu.as_ref().map_or(0.0, |r| crate::perf::megabytes(r.total_allocated_bytes)),
            gpu.as_ref().map_or(0.0, |r| crate::perf::megabytes(r.total_reserved_bytes)),
            crate::perf::megabytes(textures)
        );
        if step == Step::Rest {
            if let Some(r) = gpu.as_ref() {
                let mut by: std::collections::BTreeMap<String, u64> = Default::default();
                for a in &r.allocations {
                    // A texture's label without its number: one line a kind.
                    let kind: String = a.name.chars().take_while(|c| !c.is_ascii_digit()).collect();
                    *by.entry(kind).or_default() += a.size;
                }
                let mut by: Vec<_> = by.into_iter().collect();
                by.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
                for (kind, bytes) in by.iter().take(8) {
                    println!("  GPU {:.1} MB {kind}", crate::perf::megabytes(*bytes));
                }
            }
            // (Who holds the memory of ours, by call: a build with this feature and ORBITERS_RAM_TRACE=1.)
            #[cfg(all(windows, feature = "ram-study", not(test)))]
            println!("ram {}", crate::ram_alloc::snapshot_json(128));
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
        tour.at += 1;
        if tour.at == tour.steps.len() {
            if tour.budget.is_some_and(|b| own.commit > b) {
                println!("over budget: commit {:.1} MB > {:.1} MB", own.commit, tour.budget.unwrap_or_default()); // i18n: not shown (a developer's bench)
                OVER_BUDGET.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let next = tour.steps[tour.at];
        tour.until = now + if next == Step::Rest { tour.rest } else { Tour::DWELL };
        match next {
            Step::Page(p) => self.app.set_page(p, orbiters_ui::anim::time(ctx)),
            Step::Rest => self.app.set_page(Page::Home, orbiters_ui::anim::time(ctx)),
            Step::Feature(t) => {
                if let Some(host) = self.app.home_mut().menu_host() {
                    let _ = host.press(t);
                }
            }
            Step::OpenSession => {
                if let Some(dir) = self.session.clone() {
                    self.app.sessions_mut().open_session(ctx, dir, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
                }
            }
            Step::OpenViewer => {
                if let Some(gpu) = self.gpu.clone() {
                    self.app.sessions_mut().open_viewer(ctx, &gpu, self.view_integrated);
                }
            }
            Step::CloseViewer => self.app.sessions_mut().to_gallery(),
            Step::PublicAvatars => {
                let _ = self.app.home_mut().open_public_avatars();
            }
            Step::HomeAgain => self.app.home_mut().back_home(),
        }
        ctx.request_repaint();
    }

    fn measuring(&self) -> Option<f64> {
        match self.stage {
            Stage::Measure(t) => Some(t),
            _ => None,
        }
    }

    /// The viewer's centre (the 3D view covers the window below the title bar).
    fn centre(ctx: &egui::Context) -> Pos2 {
        let r = ctx.content_rect();
        pos2(r.center().x, (r.top() + crate::pages::TITLE_H + r.bottom()) * 0.5)
    }

    /// Prints the frames each second from another thread (so that nothing wakes the window to count), then the
    /// summary, and closes the window.
    fn watch(&self, ctx: &egui::Context) {
        let (frames, seconds, ctx) = (self.frames.clone(), self.seconds, ctx.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut tick = start;
            let views = || crate::pages::splat_worker::DRAWN.load(std::sync::atomic::Ordering::Relaxed);
            let (views_start, mut views_last) = (views(), views());
            while start.elapsed().as_secs_f64() < seconds {
                tick += Duration::from_secs(1);
                std::thread::sleep(tick.saturating_duration_since(Instant::now()));
                let n = std::mem::take(&mut frames.locked().this_second);
                let k = views() - views_last;
                views_last += k;
                if k > 0 {
                    println!("{n} frames, {k} of the 3D view from the integrated GPU");
                } else {
                    println!("{n} frames");
                }
                if WATCHES.load(std::sync::atomic::Ordering::Relaxed) {
                    println!("{} watches at {:.0} s", crate::pages::watch::live(), start.elapsed().as_secs_f64());
                }
                let _ = std::io::Write::flush(&mut std::io::stdout());
            }
            let (mut v, mut cpu, drawn) = {
                let f = frames.locked();
                (f.intervals.clone(), f.cpu_ms.clone(), f.intervals.len() + f.last.is_some() as usize)
            };
            v.sort_by(f64::total_cmp);
            let n = v.len();
            let pick = |p: f64| if n == 0 { f64::NAN } else { v[((n - 1) as f64 * p).round() as usize] };
            println!(
                "summary: {drawn} frames in {seconds:.1} s ({:.1} a second); frame interval ms p50 {:.2} p95 {:.2} p99 {:.2} max {:.2}",
                drawn as f64 / seconds,
                pick(0.5),
                pick(0.95),
                pick(0.99),
                v.last().copied().unwrap_or(f64::NAN)
            );
            if !cpu.is_empty() {
                cpu.sort_by(f64::total_cmp);
                let cn = cpu.len();
                let cmean = cpu.iter().sum::<f64>() / cn as f64;
                let cpick = |p: f64| cpu[((cn - 1) as f64 * p).round() as usize];
                println!(
                    "frame gen cpu ms (logic+ui): mean {:.2} p50 {:.2} p95 {:.2} max {:.2}",
                    cmean,
                    cpick(0.5),
                    cpick(0.95),
                    cpu.last().copied().unwrap_or(f64::NAN)
                );
            }
            let k = views() - views_start;
            if k > 0 {
                println!("3D view: {k} frames from the integrated GPU ({:.1} a second)", k as f64 / seconds);
            }
            let _ = std::io::Write::flush(&mut std::io::stdout());
            ctx.send_viewport_cmd(ViewportCommand::Close);
            ctx.request_repaint();
        });
    }
}

impl eframe::App for Bench {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut RawInput) {
        let Some(since) = self.measuring() else { return };
        let t = raw.time.unwrap_or(0.0) - since;
        let moving = self.alternate <= 0.0 || (t / self.alternate) as i64 % 2 == 0;
        if !moving {
            if self.pressed {
                self.pressed = false;
                let p = Self::centre(ctx);
                raw.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            }
            return;
        }
        match self.scenario {
            Scenario::Live => {
                raw.focused = true;
                raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
                // Someone at the window: looping decorations rest after half a minute without input.
                if self.pages != (t / 5.0) as usize {
                    self.pages = (t / 5.0) as usize;
                    raw.events.push(Event::PointerMoved(pos2(900.0 + self.pages as f32, 700.0)));
                }
            }
            Scenario::Scroll => {
                let delta = if (t / 1.5) as i64 % 2 == 0 { -40.0 } else { 40.0 };
                raw.events.push(Event::PointerMoved(pos2(760.0, 450.0)));
                raw.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, delta),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                });
                ctx.request_repaint();
            }
            Scenario::Splats => {
                let c = Self::centre(ctx);
                let a = t as f32 * 1.2;
                let p = c + vec2(160.0 * a.cos(), 50.0 * (2.0 * a).sin());
                if !self.pressed {
                    self.pressed = true;
                    raw.events.push(Event::PointerMoved(c + vec2(160.0, 0.0)));
                    raw.events.push(Event::PointerButton {
                        pos: c + vec2(160.0, 0.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    });
                }
                raw.events.push(Event::PointerMoved(p));
                ctx.request_repaint();
            }
            Scenario::Idle | Scenario::Still | Scenario::Pages | Scenario::SplatsStill | Scenario::Tour => {}
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        eframe::App::logic(&mut self.app, ctx, frame);
        self.last_logic_ms = t0.elapsed().as_secs_f64() * 1e3;
        let now = ctx.input(|i| i.time);
        match self.stage {
            Stage::Start => match self.scenario {
                Scenario::Splats | Scenario::SplatsStill => {
                    if self.app.sessions_mut().loaded() {
                        if let Some(dir) = self.session.clone() {
                            self.app.sessions_mut().open_session(ctx, dir, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
                        }
                        self.stage = Stage::Detail(now);
                    }
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                _ => {
                    self.stage = Stage::Warmup(now + self.warmup);
                    ctx.request_repaint();
                }
            },
            Stage::Detail(at) => {
                if now - at > 1.0 {
                    if let Some(gpu) = self.gpu.clone() {
                        self.app.sessions_mut().open_viewer(ctx, &gpu, self.view_integrated);
                    }
                    self.stage = Stage::Loading(now);
                }
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Stage::Loading(at) => {
                if self.app.sessions_mut().viewer_loaded() {
                    println!("3D view loaded in {:.1} s", now - at);
                    self.stage = Stage::Warmup(now + self.warmup);
                }
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Stage::Warmup(until) => {
                if now >= until {
                    let size = ctx.content_rect().size() * ctx.pixels_per_point();
                    println!("measuring {:.0} s, {:.0}x{:.0} pixels", self.seconds, size.x, size.y);
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                    self.stage = Stage::Measure(now);
                    *self.frames.locked() = Frames::default();
                    self.next_page = now;
                    if let Some(tour) = self.tour.as_mut() {
                        tour.until = now + tour.rest;
                    } else {
                        self.watch(ctx);
                    }
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_secs_f64(until - now));
                }
            }
            Stage::Measure(_) if self.tour.is_some() => self.tour(ctx, now),
            Stage::Measure(since) => {
                // Wakes up when the next turn of moving starts.
                if self.alternate > 0.0 {
                    let next = since + ((now - since) / self.alternate).floor() * self.alternate + self.alternate;
                    ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.001)));
                }
                if self.scenario == Scenario::Pages {
                    if now >= self.next_page {
                        const PAGES: [Page; 5] = [Page::Social, Page::Sessions, Page::History, Page::Settings, Page::Home];
                        self.app.set_page(PAGES[self.pages % PAGES.len()], orbiters_ui::anim::time(ctx));
                        self.pages += 1;
                        self.next_page += 1.0;
                    }
                    ctx.request_repaint_after(Duration::from_secs_f64((self.next_page - now).max(0.0)));
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        eframe::App::ui(&mut self.app, ui, frame);
        let ui_ms = t0.elapsed().as_secs_f64() * 1e3;
        if self.measuring().is_some() {
            let now = Instant::now();
            let mut f = self.frames.locked();
            if let Some(last) = f.last {
                f.intervals.push((now - last).as_secs_f64() * 1e3);
            }
            f.cpu_ms.push(self.last_logic_ms + ui_ms);
            f.last = Some(now);
            f.this_second += 1;
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        eframe::App::clear_color(&self.app, visuals)
    }
}

/// What a frame is drawn with and into, off screen (`--gpu-bench frametime`).
struct Drawing {
    device: eframe::wgpu::Device,
    queue: eframe::wgpu::Queue,
    renderer: Arc<egui::mutex::RwLock<eframe::egui_wgpu::Renderer>>,
    target_view: eframe::wgpu::TextureView,
    desc: eframe::egui_wgpu::ScreenDescriptor,
    info: eframe::wgpu::AdapterInfo,
    /// The GPU's own clock, where it has one: before anything, before the window's pass, after it ([`Drawing::timed`]).
    marks: Option<(eframe::wgpu::QuerySet, eframe::wgpu::Buffer, eframe::wgpu::Buffer)>,
}

impl Drawing {
    /// What the device holds in allocations of its own, in MB.
    fn allocated(&self) -> f64 {
        self.device.generate_allocator_report().map_or(0.0, |r| r.total_allocated_bytes as f64 / 1e6)
    }

    /// As [`Drawing::present`], into the first `size` pixels of the target, and timed by the GPU: this thread's part (shapes made,
    /// commands written; not the waiting), the GPU's before the window's pass and in it, in ms.
    fn timed(&self, ctx: &egui::Context, mut full: egui::FullOutput, size: [u32; 2], scale: f32) -> anyhow::Result<(f64, f64, f64)> {
        use eframe::wgpu;
        let (marks, resolved, read) = self.marks.as_ref().context("this GPU has no clock")?;
        let desc = eframe::egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: scale };
        let at = Instant::now();
        let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
        let mut r = self.renderer.write();
        for (id, deltas) in full.textures_delta.set.drain() {
            for delta in deltas {
                r.update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.write_timestamp(marks, 0);
        let mut commands = r.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &desc);
        encoder.write_timestamp(marks, 1);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            r.render(&mut pass.forget_lifetime(), &jobs, &desc);
        }
        encoder.write_timestamp(marks, 2);
        encoder.resolve_query_set(marks, 0..3, resolved, 0);
        encoder.copy_buffer_to_buffer(resolved, 0, read, 0, 24);
        commands.push(encoder.finish());
        self.queue.submit(commands);
        let cpu = at.elapsed().as_secs_f64() * 1e3;
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("GPU frametime poll")?;
        let t: [u64; 3] = bytemuck::pod_read_unaligned(&read.slice(..).get_mapped_range()?[..]);
        read.unmap();
        for id in full.textures_delta.free.drain() {
            r.free_texture(&id);
        }
        let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * f64::from(self.queue.get_timestamp_period()) / 1e6;
        Ok((cpu, ms(t[0], t[1]), ms(t[1], t[2])))
    }

    fn handles(&self) -> crate::gpu::Handles {
        crate::gpu::Handles {
            device: self.device.clone(),
            queue: self.queue.clone(),
            textures: self.renderer.clone(),
            adapter: crate::gpu::Adapter {
                name: self.info.name.clone(),
                integrated: self.info.device_type == eframe::wgpu::DeviceType::IntegratedGpu,
                choice: true,
                software: false,
            },
        }
    }

    /// Draws a frame and waits for the GPU: how long its shapes took to be made, and its drawing, in ms.
    fn present(&self, ctx: &egui::Context, mut full: egui::FullOutput) -> anyhow::Result<(f64, f64)> {
        use eframe::wgpu;
        let t_tess = Instant::now();
        let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
        let dt_tess = t_tess.elapsed().as_secs_f64() * 1e3;

        let t_gpu = Instant::now();
        {
            let mut r = self.renderer.write();
            for (id, deltas) in full.textures_delta.set.drain() {
                for delta in deltas {
                    r.update_texture(&self.device, &self.queue, id, &delta);
                }
            }
        }
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("orbiters frametime"), // i18n: not shown
        });
        let mut commands = {
            let mut r = self.renderer.write();
            let cmds = r.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &self.desc);
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbiters frametime"), // i18n: not shown
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, _] = orbiters_ui::theme::ink_950().to_normalized_gamma_f32();
                            wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: 1.0 }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            r.render(&mut pass.forget_lifetime(), &jobs, &self.desc);
            cmds
        };
        commands.push(encoder.finish());
        self.queue.submit(commands);
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("GPU frametime poll")?;
        {
            let mut r = self.renderer.write();
            for id in full.textures_delta.free.drain() {
                r.free_texture(&id);
            }
        }
        let dt_gpu = t_gpu.elapsed().as_secs_f64() * 1e3;
        Ok((dt_tess, dt_gpu))
    }

    /// Lets go of the interface's targets, so that each case starts cleanly.
    fn shed(&self) {
        let mut r = self.renderer.write();
        orbiters_ui::blur::shed_all(&mut r.callback_resources);
        orbiters_ui::backdrop::shed_all(&mut r.callback_resources);
        orbiters_ui::background::shed_all(&mut r.callback_resources);
    }
}

/// Unthrottled end-to-end desktop window frame generation benchmark (`--gpu-bench frametime`),
/// measuring CPU (`logic+ui`), egui tessellation, and wgpu render+submit+GPU completion per frame
/// across core pages (static, scrolling with progressive blur, and animated backgrounds) without
/// VSync clamping.
fn run_frametime(args: &[String]) -> anyhow::Result<()> {
    use eframe::wgpu;
    use orbiters_core::appearance::Background;

    let mut gpu = WindowGpu::GraphicsCard;
    let mut size = [1280.0f32, 820.0];
    let mut frames = 60usize;
    let mut warmup = 15usize;
    // Explore groups alone, 2,500 made-up groups: its 2D graph dragged, its 3D one turned, and that one still (batch 1233).
    let mut groups = false;
    // The friends' graph alone, with this many made-up friends: turned, then still (batch 1260).
    let mut friends = None::<usize>;
    // The same with one of them pointed at who knows this many: still, then turned with the pointer held on them (batch 1329).
    let mut known = None::<usize>;
    let mut optimized = false;
    // A person's window with what they wear, at rest and moving ([`person`]).
    let mut person = false;
    // Home's "Customize", closed, open and in use ([`customize`]).
    let mut of_customize = false;
    let mut avatar = character::Options::default();
    // The same window's glass beside the plain one ([`glass`]).
    let mut of_glass = None::<String>;
    // Home with the friends list, in each of these surfaces.
    let mut of_surfaces = None::<String>;
    // The pages in a theme, named as for `--screenshot`.
    let mut appearance = orbiters_core::appearance::AppearanceSettings::default();
    let (mut scale, mut rounds) = (1.0f32, 5usize);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--gpu" => {
                gpu = match it.next().map(String::as_str) {
                    Some("integrated") => WindowGpu::IntegratedGpu,
                    Some("graphics-card") => WindowGpu::GraphicsCard,
                    _ => anyhow::bail!("--gpu integrated|graphics-card"),
                }
            }
            "--size" => {
                let (w, h) = it.next().and_then(|s| s.split_once('x')).context("--size <w>x<h>")?;
                size = [w.parse()?, h.parse()?];
            }
            "--frames" => frames = it.next().context("--frames <n>")?.parse()?,
            "--warmup" => warmup = it.next().context("--warmup <n>")?.parse()?,
            "--optimized" => optimized = true,
            "--groups" => groups = true,
            "--friends" => friends = Some(it.next().context("--friends <n>")?.parse()?),
            "--known" => known = Some(it.next().context("--known <n>")?.parse()?),
            "--person" => person = true,
            "--customize" => of_customize = true,
            "--character" => avatar.file = Some(it.next().context("--character <file|made-up>")?.clone()),
            "--act" => avatar.act = Some(it.next().context("--act <animation>")?.clone()),
            "--captures" => avatar.captures = Some(it.next().context("--captures <folder>")?.into()),
            "--moving-background" => avatar.moving = true,
            "--bend" => avatar.bend = it.next().context("--bend <corners>")?.parse()?,
            "--appearance" => appearance = it.next().and_then(|l| crate::appearance::parse(l)).context("--appearance <theme or palette>")?,
            "--surfaces" => of_surfaces = Some(it.next().context("--surfaces <frames>:<elements>/...")?.clone()),
            "--glass" => of_glass = Some(it.next().context("--glass <looks>")?.clone()),
            "--scale" => scale = it.next().context("--scale <n>")?.parse()?,
            "--rounds" => rounds = it.next().context("--rounds <n>")?.parse()?,
            other => anyhow::bail!("unknown option {other}"),
        }
    }

    let backends = wgpu::Backends::from_env().unwrap_or(if cfg!(windows) {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    });
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::default().with_env().difference(wgpu::InstanceFlags::DEBUG),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let want_kind = match gpu {
        WindowGpu::IntegratedGpu => wgpu::DeviceType::IntegratedGpu,
        WindowGpu::GraphicsCard => wgpu::DeviceType::DiscreteGpu,
    };
    let adapters = orbiters_ui::offscreen::block_on(instance.enumerate_adapters(backends));
    let adapter = adapters
        .into_iter()
        .find(|a| a.get_info().device_type == want_kind)
        .context("no matching GPU adapter")?;
    let info = adapter.get_info();
    let base_limits = wgpu::Limits::default();
    let gpu_limits = adapter.limits();
    let limits = crate::gpu::limits(wgpu::Limits {
        max_buffer_size: gpu_limits.max_buffer_size,
        max_storage_buffer_binding_size: gpu_limits.max_storage_buffer_binding_size,
        ..base_limits
    });
    let clock = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let clock = if adapter.features().contains(clock) { clock } else { wgpu::Features::empty() };
    let (device, queue) = orbiters_ui::offscreen::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("orbiters frametime bench"), // i18n: not shown
        required_features: clock,
        required_limits: limits,
        memory_hints: crate::gpu::WINDOW_MEMORY,
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = eframe::egui_wgpu::Renderer::new(
        &device,
        format,
        eframe::egui_wgpu::RendererOptions { msaa_samples: 1, dithering: true, ..Default::default() },
    );
    orbiters_ui::install_wgpu(&device, format, 1, &mut renderer.callback_resources);
    orbiters_ui::background::at_once(&mut renderer.callback_resources);
    orbiters_ui::glass::at_once(&mut renderer.callback_resources);
    let renderer = Arc::new(egui::mutex::RwLock::new(renderer));

    let (w, h) = (size[0].round() as u32, size[1].round() as u32);
    let target_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("orbiters frametime target"), // i18n: not shown
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

    println!("adapter {} ({:?}, {:?}) {}x{}", info.name, info.device_type, info.backend, w, h);
    let desc = eframe::egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
    let marks = (!clock.is_empty()).then(|| {
        let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 24, usage, mapped_at_creation: false });
        (
            device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 3 }),
            buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        )
    });
    let drawing = Drawing { device, queue, renderer, target_view, desc, info, marks };
    if let Some(file) = &avatar.file {
        return character::run(&drawing, &avatar, file, warmup, frames);
    }
    if let Some(looks) = of_surfaces {
        return glass::surfaces(&drawing, &glass::Options { looks, size, scale, rounds, frames });
    }
    if let Some(looks) = of_glass {
        return glass::run(&drawing, &glass::Options { looks, size, scale, rounds, frames });
    }
    if of_customize {
        return customize::run(&drawing, size);
    }
    if person {
        return person::run(&drawing, size);
    }

    let cases: &[(&str, Page, Background, bool, bool)] = &[
        // (name, page, background, scroll, pre_scroll_static)
        ("home-static", Page::Home, Background::None, false, false),
        ("home-bg-aero2", Page::Home, Background::AeroShards2, false, false),
        ("home-bg-neon", Page::Home, Background::NeonGlyphs, false, false),
        ("social-scroll", Page::Social, Background::None, true, false),
        ("projects-scroll", Page::Projects, Background::None, true, false),
        ("projects-static-blur", Page::Projects, Background::None, false, true),
        ("sessions-scroll", Page::Sessions, Background::None, true, false),
        ("history-scroll", Page::History, Background::None, true, false),
        ("events-scroll", Page::Events, Background::None, true, false),
        ("settings-scroll", Page::Settings, Background::None, true, false),
        ("settings-static-blur", Page::Settings, Background::None, false, true),
    ];

    let cases = if groups {
        &[("groups-2d-drag", Page::Home, Background::None, false, false), ("groups-3d-turn", Page::Home, Background::None, false, false), ("groups-3d-still", Page::Home, Background::None, false, false), ("groups-3d-pictures-turn", Page::Home, Background::None, false, false), ("groups-3d-pictures-still", Page::Home, Background::None, false, false), ("groups-2d-pictures-drag", Page::Home, Background::None, false, false)]
    } else if known.is_some() {
        anyhow::ensure!(friends > known, "--known <n> goes with --friends <more>");
        &[("known-still", Page::Home, Background::None, false, false), ("known-turn", Page::Home, Background::None, false, false)]
    } else if friends.is_some() {
        &[("friends-list", Page::Home, Background::None, false, false), ("friends-turn", Page::Home, Background::None, false, false), ("friends-still", Page::Home, Background::None, false, false)]
    } else {
        cases
    };

    let mut all_means = Vec::with_capacity(cases.len());
    let mut all_cpu_means = Vec::with_capacity(cases.len());
    let mut all_tess_means = Vec::with_capacity(cases.len());
    let mut all_gpu_means = Vec::with_capacity(cases.len());

    let screen = Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1]));

    for &(name, page, bg, do_scroll, pre_scroll) in cases {
        let mut settings = Settings { appearance: appearance.clone(), ..Default::default() };
        settings.appearance.background = bg;
        settings.appearance.animate = bg != Background::None;
        if optimized {
            settings.orbit.rendering = orbiters_core::settings::MenuRendering::Optimized;
        }
        let sessions = controller::list_sessions(&settings.sessions_dir);
        let ctl = Controller::new(settings.clone());
        let mut snapshot = crate::screenshot::idle_snapshot(&settings, &sessions);
        if groups || friends.is_some() {
            snapshot = crate::screenshot::b1233_groups_3d::signed_in(&snapshot);
        }
        ctl.set_snapshot(snapshot.clone());
        let backend: Ctl = Arc::new(Local::new(ctl));
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut app = App::offline(backend);
        app.set_gpu(drawing.handles());
        app.set_page(page, 0.0);
        // Near enough for the groups' pictures: the scene of batch 1260, its wheel turned first.
        let near = name.contains("-pictures").then_some(if name.contains("2d") { "graph-groups-flat-near" } else { "graph-groups-near" });
        if let Some(n) = friends {
            crate::screenshot::launcher::stand_in(&ctx, &mut app, crate::screenshot::b1260_graph::list(n));
        } else if groups && near.is_none() {
            crate::screenshot::b1233_groups_3d::open(&ctx, &mut app, &snapshot, name != "groups-2d-drag", orbiters_core::group_explore::View::Friends, false);
        }

        let mut total_ms = Vec::with_capacity(frames);
        let mut cpu_ms = Vec::with_capacity(frames);
        let mut tess_ms = Vec::with_capacity(frames);
        let mut gpu_ms = Vec::with_capacity(frames);

        // (The graph's pictures are read, and it is in place.)
        let warmup = if friends.is_some() || near.is_some() { warmup.max(240) } else { warmup };
        let total_iters = warmup + frames;
        let mut rests = Duration::ZERO;
        for step in 0..total_iters {
            let t = step as f64 / 60.0;
            let mut raw = RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                focused: true,
                ..Default::default()
            };
            raw.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
            // (The list's own frames come first; what `friends-list` holds is what the graph adds to.)
            if step == 5 && friends.is_some() && name != "friends-list" {
                let n = friends.unwrap_or_default();
                let input = known.map_or_else(|| orbiters_core::friend_graph::made_up(n, n, n / 25), |known| crate::screenshot::b1329_common::who_knows(n, known));
                crate::screenshot::b1260_graph::open(&ctx, &mut app, input);
            }
            if known.is_some() && step >= 200 {
                crate::screenshot::b1329_common::look(&mut app);
                let at = crate::screenshot::b1329_common::place().unwrap_or_default();
                // (On them; then round and round, pressed.)
                let round = t as f32 * 2.0;
                if step == 200 || (name == "known-turn" && step > 215) {
                    raw.events.push(Event::PointerMoved(if step <= 215 { at } else { pos2(760.0, 500.0) + vec2(160.0 * round.cos(), 60.0 * (2.0 * round).sin()) }));
                }
                if step == 215 && name == "known-turn" {
                    raw.events.push(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                }
            }
            if let Some(scene) = near {
                crate::screenshot::b1260_graph::stage(&ctx, &mut app, scene, &snapshot, step as u32);
                raw.events.extend(crate::screenshot::b1260_graph::act(scene, step as u32, vec2(size[0], size[1])));
            }
            let pressed = if friends.is_some() || near.is_some() { 210 } else { 1 };
            if (groups || name == "friends-turn") && !name.ends_with("-still") && step + 1 >= pressed {
                // A drag round and round the graph's middle.
                let a = t as f32 * 1.2;
                let at = pos2(760.0, 500.0) + vec2(160.0 * a.cos(), 60.0 * (2.0 * a).sin());
                raw.events.push(Event::PointerMoved(at));
                if step == pressed {
                    raw.events.push(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                }
            }
            if do_scroll || (pre_scroll && step < 8) {
                let delta = if pre_scroll {
                    -60.0
                } else if (step / 20) % 2 == 0 {
                    -36.0
                } else {
                    36.0
                };
                raw.events.push(Event::PointerMoved(pos2(760.0, 450.0)));
                raw.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, delta),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                });
            }

            let t_frame = Instant::now();
            app.logic_offline(&ctx);
            let full = ctx.run_ui(raw, |ui| app.draw(ui));
            let dt_cpu = t_frame.elapsed().as_secs_f64() * 1e3;

            rests = full.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
            let (dt_tess, dt_gpu) = drawing.present(&ctx, full)?;
            let dt_total = t_frame.elapsed().as_secs_f64() * 1e3;

            if step >= warmup {
                total_ms.push(dt_total);
                cpu_ms.push(dt_cpu);
                tess_ms.push(dt_tess);
                gpu_ms.push(dt_gpu);
            }
        }

        if groups || friends.is_some() {
            let next = if rests > Duration::from_secs(3600) { "never".to_owned() } else { format!("in {:.2} s", rests.as_secs_f32()) }; // i18n: not shown (a developer's bench)
            println!("{name:>20}  {}; next frame asked for: {next}", crate::perf::own::now()); // i18n: not shown (a developer's bench)
            let who: std::collections::BTreeSet<String> = ctx.repaint_causes().iter().map(|c| format!("{}:{}", c.file.rsplit("/src/").next().unwrap_or(c.file), c.line)).collect();
            println!("{name:>20}  asked by {}", who.into_iter().collect::<Vec<_>>().join(", ")); // i18n: not shown (a developer's bench)
        }
        drawing.shed();

        let stats = |v: &mut Vec<f64>| -> (f64, f64, f64) {
            v.sort_by(f64::total_cmp);
            let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
            let p50 = v[((v.len().saturating_sub(1)) as f64 * 0.5).round() as usize];
            let p95 = v[((v.len().saturating_sub(1)) as f64 * 0.95).round() as usize];
            (mean, p50, p95)
        };
        let (tm, tp50, tp95) = stats(&mut total_ms);
        let (cm, _, _) = stats(&mut cpu_ms);
        let (tsm, _, _) = stats(&mut tess_ms);
        let (gm, _, _) = stats(&mut gpu_ms);
        all_means.push(tm);
        all_cpu_means.push(cm);
        all_tess_means.push(tsm);
        all_gpu_means.push(gm);
        println!(
            "{name:>20}  total mean {tm:6.2} p50 {tp50:6.2} p95 {tp95:6.2} ms  (cpu {cm:5.2} + tess {tsm:4.2} + gpu {gm:5.2})"
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!(
        "OVERALL AVERAGE:      total mean {:6.2} ms  (cpu {:5.2} + tess {:4.2} + gpu {:5.2})",
        avg(&all_means),
        avg(&all_cpu_means),
        avg(&all_tess_means),
        avg(&all_gpu_means)
    );
    let _ = std::io::Write::flush(&mut std::io::stdout());
    Ok(())
}
