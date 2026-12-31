//! `orbiters-desktop --hand-player-test <video id> [--seconds N] [--script] [--volume 0..1] [--at X,Y] [--size W,H]`: the window's hand
//! player alone, in a window of its own, over folders of its own (the harness's private roots: the player's tools are
//! downloaded there, unless `ORBITERS_PLAYER_TOOLS` names a folder that has them). What it costs is printed every 10 s:
//! pictures shown a second, how far the video's clock has gone from the wall's since it last started or moved,
//! the process's CPU and memory. With `--script` it also does what a person would: a seek, a pause, play again, the
//! sound lower, 10 s back, and prints how long each took to show.
//!
//! It takes no focus and sends no input to anything: a person (or a test) can use its controls with the mouse.

use super::view::View;
use super::{Phase, Session};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `icon`: the window's own (`app::window_icon`), handed in by `main` so that the player stays below the programs (`layers`).
pub fn run(args: &[String], icon: egui::IconData) -> anyhow::Result<()> {
    #[cfg(windows)]
    if args.first().is_some_and(|s| s == "--viewer-replay") {
        return viewer_replay(&args[1..]);
    }
    #[cfg(windows)]
    if args.first().is_some_and(|s| s == "--bench") {
        return super::bench::run(&args[1..]);
    }
    let id = args.first().filter(|a| !a.starts_with("--")).cloned().ok_or_else(|| anyhow::anyhow!("--hand-player-test needs a video id"))?; // i18n: not shown (a developer's command line)
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let pair = |flag: &str| value(flag).and_then(|v| v.split_once(',').and_then(|(a, b)| Some([a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?])));
    let seconds = value("--seconds").and_then(|v| v.parse::<f64>().ok()).unwrap_or(120.0);
    let check_close = args.iter().any(|a| a == "--check-close");
    let script = args.iter().any(|a| a == "--script");
    // `--shot <png> [--shot-at S] [--open-quality] [--language fr]`: a picture of the window S seconds into playing (the
    // quality picker opened by a press first), then the window closes.
    let shot = value("--shot").map(|path| Shot {
        path: path.into(),
        at_s: value("--shot-at").and_then(|v| v.parse().ok()).unwrap_or(6.0),
        open_quality: args.iter().any(|a| a == "--open-quality"),
        step: 0,
    });
    // `--choose 360`: that size chosen 2 s into playing, as the picker does (the switch is printed when done).
    let choose = value("--choose").map(|w| super::quality::Quality::from_word(&w));
    if let Some(language) = value("--language").and_then(|l| orbiters_i18n::normalize(&l)) {
        orbiters_i18n::pin_language(language);
    }
    // As heard (the slider's place): 0.7 by default, as the window's player starts.
    let volume = value("--volume").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.7);
    let size = pair("--size").unwrap_or([1280.0, 800.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Orbiters - N4N0 hand player test") // i18n: not shown (a developer's test window)
        .with_app_id("orbiters-desktop-hand-player-test")
        .with_inner_size(size)
        .with_active(false)
        .with_icon(icon);
    if let Some(at) = pair("--at") {
        viewport = viewport.with_position(at);
    }
    let centered = pair("--at").is_none();
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        centered,
        wgpu_options: crate::gpu::options(crate::gpu::On::Gpu(Default::default())),
        system_font_fallback: false,
        ..Default::default()
    };
    println!("pid {}", std::process::id());
    eframe::run_native(
        "Orbiters - N4N0 hand player test", // i18n: not shown (a developer's test window)
        options,
        Box::new(move |cc| {
            orbiters_ui::install(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let session = Session::start(&id, "", 0.0, super::volume_of_slider(volume), Arc::new(move || ctx.request_repaint()));
            let mut page = Page::new(session, seconds, script);
            page.check_close = check_close;
            page.shot = shot;
            page.choose = choose;
            Ok(Box::new(page))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

/// A step of `--script`: at `at_s` seconds of playing, what is done.
#[derive(Clone, Copy, Debug)]
enum Step {
    Seek(f64),
    Pause,
    Play,
    Volume(f32),
    Back10,
}

const SCRIPT: [(f64, Step); 6] = [(25.0, Step::Seek(120.0)), (35.0, Step::Pause), (40.0, Step::Play), (45.0, Step::Volume(0.02)), (50.0, Step::Back10), (60.0, Step::Seek(30.0))];

/// A picture of the window asked from the command line.
struct Shot {
    path: std::path::PathBuf,
    at_s: f64,
    open_quality: bool,
    /// 0 waiting, 1 picker pressed, 2 picture asked.
    step: u8,
}

struct Page {
    shot: Option<Shot>,
    choose: Option<super::quality::Quality>,
    /// When the choice was made, the position then, and whether a switch was seen under way.
    chose_at: Option<(Instant, f64, bool)>,
    /// A press to give the window at its next frame (the scripted quality press).
    press_at: Option<egui::Pos2>,
    session: Session,
    view: View,
    started: Instant,
    seconds: f64,
    script: Vec<(f64, Step)>,
    /// The moment playing began (first picture), for the script's times.
    playing_since: Option<Instant>,
    /// Wall clock and video clock when they were last matched (after a start, a seek, a pause or a stall).
    anchor: Option<(Instant, f64)>,
    max_drift_ms: f64,
    drifts: Vec<f64>,
    /// A step waiting to be seen done: what, when, and the position it waits for.
    waiting: Option<(Step, Instant, Option<f64>)>,
    last_report: Instant,
    frames_at_report: u64,
    system: sysinfo::System,
    pid: sysinfo::Pid,
    check_close: bool,
    closed: Option<Closed>,
    frame_delta_ms: Vec<f64>,
    last_frame: u64,
    peak_ws_mb: f64,
    cpu: Vec<f32>,
}

// Neither observation keeps a decoder, window, or frame alive. All the
// decoder workers for this play share the same repaint callback.
struct Closed {
    at: Instant,
    repaint: std::sync::Weak<dyn Fn() + Send + Sync>,
    picture: Option<std::sync::Weak<orbiters_video::stream::StreamFrame>>,
    reported: bool,
}

impl Page {
    fn new(session: Session, seconds: f64, script: bool) -> Self {
        let pid = sysinfo::Pid::from_u32(std::process::id());
        Self {
            shot: None,
            choose: None,
            chose_at: None,
            press_at: None,
            session,
            view: View::default(),
            started: Instant::now(),
            seconds,
            script: if script { SCRIPT.to_vec() } else { Vec::new() },
            playing_since: None,
            anchor: None,
            max_drift_ms: 0.0,
            drifts: Vec::new(),
            waiting: None,
            last_report: Instant::now(),
            frames_at_report: 0,
            system: sysinfo::System::new(),
            pid,
            check_close: false,
            closed: None,
            frame_delta_ms: Vec::new(),
            last_frame: 0,
            peak_ws_mb: 0.0,
            cpu: Vec::new(),
        }
    }

    fn measure(&mut self) -> (f32, f64) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
        self.system.refresh_processes_specifics(ProcessesToUpdate::Some(&[self.pid]), true, ProcessRefreshKind::nothing().with_cpu().with_memory());
        let Some(p) = self.system.process(self.pid) else { return (0.0, 0.0) };
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
        (p.cpu_usage() / cores, p.memory() as f64 / 1_048_576.0)
    }

    fn tick(&mut self) {
        let state = self.session.state();
        let now = Instant::now();
        if self.playing_since.is_none() && state.frames > 0 {
            self.playing_since = Some(now);
            println!("first picture {} ms after start ({}x{}, sound {}, volume {:.3})", self.started.elapsed().as_millis(), state.width, state.height, state.has_audio, state.volume);
        }
        // The clocks are matched again whenever the video does not simply play on.
        let steady = state.playing && !state.paused && !state.buffering && !state.seeking && state.frames > 30;
        // The picture's timestamp against the player clock that drives sound,
        // sampled on the same turn as View. This cannot measure speaker latency.
        if self.check_close && steady {
            if let Some(frame) = self.session.frame_after(self.last_frame) {
                self.last_frame = frame.serial;
                self.frame_delta_ms.push((state.position_s - frame.pts_s).abs() * 1000.);
            }
        }
        match (steady, self.anchor) {
            (false, _) => self.anchor = None,
            (true, None) => self.anchor = Some((now, state.position_s)),
            (true, Some((wall, video))) => {
                let drift = ((state.position_s - video) - now.duration_since(wall).as_secs_f64()) * 1000.0;
                // A position read lags its picture by up to a frame: drift is what lasts beyond that.
                self.max_drift_ms = self.max_drift_ms.max(drift.abs());
            }
        }
        if let Some((step, at, wants)) = self.waiting {
            let done = match (step, wants) {
                (Step::Seek(_) | Step::Back10, Some(to)) => !state.seeking && (state.position_s - to).abs() < 1.0 && state.frames > 0,
                (Step::Pause, _) => state.paused,
                (Step::Play, _) => !state.paused && state.playing,
                _ => true,
            };
            if done {
                println!("step {step:?}: shown after {} ms (at {:.2} s)", at.elapsed().as_millis(), state.position_s);
                self.waiting = None;
            } else if at.elapsed() > Duration::from_secs(10) {
                println!("step {step:?}: NOT shown after 10 s");
                self.waiting = None;
            }
        }
        if let (Some(since), Some(&(at_s, step))) = (self.playing_since, self.script.first()) {
            if self.waiting.is_none() && since.elapsed().as_secs_f64() >= at_s {
                self.script.remove(0);
                let wants = match step {
                    Step::Seek(to) => {
                        self.session.seek(to);
                        Some(to)
                    }
                    Step::Back10 => {
                        let to = (state.position_s - 10.0).max(0.0);
                        self.session.seek(to);
                        Some(to)
                    }
                    Step::Pause => {
                        self.session.pause();
                        None
                    }
                    Step::Play => {
                        self.session.play();
                        None
                    }
                    Step::Volume(v) => {
                        self.session.set_volume(v);
                        None
                    }
                };
                self.waiting = Some((step, now, wants));
            }
        }
        if self.last_report.elapsed() >= Duration::from_secs(10) {
            let fps = state.frames.saturating_sub(self.frames_at_report) as f64 / self.last_report.elapsed().as_secs_f64();
            let (cpu, ws) = self.measure();
            self.peak_ws_mb = self.peak_ws_mb.max(ws);
            if self.playing_since.is_some() {
                self.cpu.push(cpu);
            }
            self.drifts.push(self.max_drift_ms);
            println!(
                "t {:>4.0} s  pos {:>7.2} s  {}  fps {:>5.1}  drift max {:>5.1} ms  cpu {:>4.1} %  ws {:>5.0} MB  {}x{}",
                self.started.elapsed().as_secs_f64(),
                state.position_s,
                match self.session.phase() {
                    Phase::Readying { read, total } => format!("readying {read}/{total}"), // i18n: not shown (a developer's command line)
                    Phase::Finding => "finding".into(),
                    Phase::Playing if state.paused => "paused".into(),
                    Phase::Playing if state.buffering => "buffering".into(),
                    Phase::Playing => "playing".into(),
                    Phase::Failed(f) => format!("failed {f:?}"), // i18n: not shown (a developer's command line)
                },
                fps,
                self.max_drift_ms,
                cpu,
                ws,
                state.width,
                state.height
            );
            self.max_drift_ms = 0.0;
            self.frames_at_report = state.frames;
            self.last_report = Instant::now();
        }
    }
}

impl eframe::App for Page {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(pos) = self.press_at.take() {
            raw_input.events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                raw_input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(closed) = &mut self.closed {
            if closed.at.elapsed() >= Duration::from_secs(5) {
                if !closed.reported {
                    closed.reported = true;
                    let callbacks = closed.repaint.strong_count();
                    let frames = closed.picture.as_ref().map(std::sync::Weak::strong_count);
                    let (cpu, ws) = self.measure();
                    println!("closed for 5 s, cpu {cpu:.1} %, ws {ws:.0} MB, callback owners {callbacks}, frame owners {frames:?}"); // i18n: not shown (developer command)
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        self.session.poll();
        self.tick();
        // A failed download has no more pictures to wake this test window.
        ctx.request_repaint_after(Duration::from_secs(1));
        if let (Some(q), Some(since)) = (self.choose, self.playing_since) {
            if since.elapsed().as_secs_f64() >= 2.0 {
                self.choose = None;
                let position = self.session.state().position_s;
                self.session.set_quality(q);
                println!("chose {} at {position:.2} s, playing {:?} lines", q.word(), self.session.playing_lines()); // i18n: not shown (a developer's command line)
                self.chose_at = Some((Instant::now(), position, self.session.switching()));
            }
        }
        if let Some((at, position, seen)) = self.chose_at {
            let state = self.session.state();
            if self.session.switching() {
                self.chose_at = Some((at, position, true));
            } else if seen || at.elapsed().as_secs_f64() > 20.0 {
                self.chose_at = None;
                println!(
                    "switched after {} ms: {:?} lines, position {:.2} s (chosen at {position:.2} s), {} frames, {}x{}", // i18n: not shown (a developer's command line)
                    at.elapsed().as_millis(),
                    self.session.playing_lines(),
                    state.position_s,
                    state.frames,
                    state.width,
                    state.height
                );
            }
        }
        if let (Some(shot), Some(since)) = (self.shot.as_mut(), self.playing_since) {
            let playing = since.elapsed().as_secs_f64();
            if shot.step == 0 && playing >= shot.at_s - 1.0 {
                shot.step = 1;
                if shot.open_quality {
                    self.press_at = self.view.quality_at.map(|r| r.center());
                }
            } else if shot.step == 1 && playing >= shot.at_s {
                shot.step = 2;
                let path = shot.path.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                    if let Some(img) = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, image.as_raw().to_vec()) {
                        let _ = img.save(&path);
                        println!("shot {}", path.display()); // i18n: not shown (a developer's command line)
                    }
                })));
                self.seconds = self.started.elapsed().as_secs_f64() + 1.5;
            }
            ctx.request_repaint();
        }
        if self.started.elapsed().as_secs_f64() >= self.seconds {
            let worst = self.drifts.iter().copied().fold(0.0, f64::max);
            let cpu = if self.cpu.is_empty() { 0.0 } else { self.cpu.iter().sum::<f32>() / self.cpu.len() as f32 };
            println!("SUMMARY drift worst {worst:.1} ms over {} windows, cpu mean {cpu:.1} % of the machine, ws peak {:.0} MB", self.drifts.len(), self.peak_ws_mb);
            if self.check_close {
                self.frame_delta_ms.sort_unstable_by(f64::total_cmp);
                let n = self.frame_delta_ms.len();
                if n > 0 {
                    println!("picture vs player clock over {n} samples, p95 {:.1} ms, max {:.1} ms", self.frame_delta_ms[n * 95 / 100], self.frame_delta_ms[n - 1]); // i18n: not shown (developer command)
                }
                self.closed = Some(Closed {
                    at: Instant::now(),
                    repaint: Arc::downgrade(&self.session.repaint),
                    picture: self.session.frame_after(0).as_ref().map(Arc::downgrade),
                    reported: false,
                });
                self.view = View::default();
                self.session = Session::empty("", "", 0., 0., Arc::new(|| {}), false);
                ctx.request_repaint();
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(orbiters_ui::theme::surface())).show(ui, |ui| {
            let full = ui.max_rect().shrink(24.0);
            let w = full.width().min((full.height() - super::view::CONTROLS_H) * 16.0 / 9.0);
            let rect = egui::Rect::from_center_size(full.center(), egui::vec2(w, w * 9.0 / 16.0 + super::view::CONTROLS_H));
            if self.view.show(ui, rect, &mut self.session).closed {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

/// Local A/B in the built desktop. No headset, network, broadcast or window.
/// Use the actual decoder, detector, and D3D11 overlay texture upload.
/// Timings include CPU submission, not the compositor's GPU work.
#[cfg(windows)]
fn viewer_replay(args: &[String]) -> anyhow::Result<()> {
    use orbiters_video::stream::{StreamOptions, StreamPlayer};
    let [movie, card, ..] = args else { anyhow::bail!("viewer replay needs a movie and a card") }; // i18n: not shown (developer command)
    let viewer = !args.iter().any(|a| a == "--full");
    let late = args.iter().any(|a| a == "--late");
    let path = std::path::absolute(movie)?;
    let url = format!("file:///{}", path.to_string_lossy().replace('\\', "/")); // i18n: not shown (local fixture)
    let pixels = image::open(card)?.into_rgba8();
    let height = if viewer { super::VIEWER_HEIGHT } else { super::MAX_HEIGHT };
    let mut textures = orbiters_openvr::gpu::OverlayTextures::new(None).map_err(anyhow::Error::msg)?;
    let mut writing = Duration::ZERO;
    let stream = StreamPlayer::open(url, StreamOptions {
        max_height: height, max_width: height * 16 / 9, volume: 0.,
        max_fps: if viewer { super::VIEWER_FPS } else { 0 }, ..Default::default()
    }, Arc::new(|| {}))?;
    let began = Instant::now();
    let mut next = began;
    let mut read = began;
    let mut seen = 0;
    let mut frames = 0;
    let mut bytes = 0;
    let mut polls = 0;
    let mut matched = 0;
    let mut busy = Duration::ZERO;
    loop {
        let now = Instant::now();
        let state = stream.state();
        anyhow::ensure!(state.error.is_none(), "stream error {:?}", state.error); // i18n: not shown (developer command)
        if state.ended || began.elapsed() >= Duration::from_secs(24) {
            println!("elapsed={:.3} native={}x{} output={}x{} mailbox={} consumed={frames} bytes={bytes} polls={polls} matched={matched} tracking_ms={} texture_us={} ended={}",
                began.elapsed().as_secs_f64(), state.native_width, state.native_height, state.width, state.height, state.frames, busy.as_millis(), writing.as_micros(), state.ended);
            anyhow::ensure!(frames > 0 && matched > 0, "missing video or card"); // i18n: not shown (developer command)
            return Ok(());
        }
        if now >= read {
            if let Some(frame) = stream.frame_after(seen) {
                let upload = Instant::now();
                textures.write_part(1, &frame.rgba, frame.width, frame.height, [0, 0, frame.width, frame.height])
                    .map_err(|e| match e {
                        orbiters_openvr::gpu::PresentError::DeviceLost(s) | orbiters_openvr::gpu::PresentError::Refused(s) => anyhow::Error::msg(s),
                    })?;
                writing += upload.elapsed();
                bytes += frame.rgba.len();
                seen = frame.serial;
                frames += 1;
            }
            read = now + Duration::from_millis(if late { 150 } else { 5 });
        }
        if now >= next {
            let detecting = Instant::now();
            let image = super::quad5::Luma::from_rgba(pixels.width() as usize, pixels.height() as usize, &pixels);
            matched += usize::from(!super::quad5::find_near_or_far(&image, 4, 4).is_empty());
            polls += 1;
            let elapsed = detecting.elapsed();
            busy += elapsed;
            next = now + super::screen_watch::poll_interval(true, 0, viewer, elapsed.as_millis() > 40);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
