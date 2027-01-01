//! The setup's window, in Orbiters - N4N0's own look (`orbiters_ui::own_look`: the colours, font and moving background a new
//! install of the app shows, from the same sources) with the app's widgets: the N4N0 mark on the left, the step on the right,
//! entering as the app's pages do. It runs a task of [`crate::install`] on a thread and
//! shows its progress; the window cannot be closed while one runs.

use crate::install::{self, Options, Progress};
use crate::uninstall::{Choices, Kept, Other, Part, Summary};
use crate::{Args, Mode};
use egui::{pos2, vec2, Align, Align2, Color32, Id, Layout, Rect, Sense, Shape, Ui, UiBuilder, ViewportCommand};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::glow::{self, Mood};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_i18n::tr;
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::background::{self, Backdrop, Motion, Stage};
use orbiters_ui::{first_window, format, icons, n4n0_logo, own_look, paint};
use orbiters_update::{payload::Index, InstallRecord, DISPLAY_NAME, RECORD_FILE};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const SIZE: [f32; 2] = first_window::SETUP_SIZE;
/// The uninstaller's window: room for its choices and its summary.
const UNINSTALL_SIZE: [f32; 2] = [880.0, 640.0];

/// The window's size for `mode`.
fn size_for(mode: Mode) -> [f32; 2] {
    if mode == Mode::Uninstall {
        UNINSTALL_SIZE
    } else {
        SIZE
    }
}
const TITLE_H: f32 = 40.0;
/// How long the setup stays, in seconds, once the app it updated is started again, if its window does not come.
const APP_WINDOW_WITHIN: f64 = 15.0;

/// The app started again after an update.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reopened {
    Starting,
    Started,
    /// It could not be, or a test's sandbox starts none.
    Not,
}

impl Reopened {
    /// Whether the setup's window goes, `for_s` seconds after it began to start the app: once the app's window is on screen (`shown`),
    /// or at once for an app that goes to the tray or was not started.
    fn lets_go(self, hidden: bool, for_s: f64, shown: impl FnOnce() -> bool) -> bool {
        match self {
            _ if for_s >= APP_WINDOW_WITHIN => true,
            Self::Not => true,
            Self::Starting => false,
            Self::Started => hidden || shown(),
        }
    }
}

/// The channel the setup's choice starts on: what the install there chose, else the default.
pub(crate) fn initial_channel(existing: Option<&InstallRecord>) -> &'static str {
    match existing {
        Some(r) if r.channel_chosen && r.channel == orbiters_update::STABLE => orbiters_update::STABLE,
        Some(r) if r.channel_chosen => orbiters_update::channels::NIGHTLY,
        _ => orbiters_update::channels::DEFAULT_CHANNEL,
    }
}

/// The channel an install that chose none follows, as the feed's signed policy says now (`cargo xtask channels
/// --default`), so that the choice shown first is the one such an install gets; asked in the background, once. Nothing
/// (no answer, no network, a policy that does not check out) leaves the built-in default shown.
fn ask_default_channel() -> mpsc::Receiver<&'static str> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("setup-channel-policy".into()).spawn(move || {
        let Some(key) = orbiters_update::public_key() else { return };
        if let orbiters_update::channels::Fetched::Signed { policy, .. } = orbiters_update::net::fetch_policy(&key) {
            let _ = tx.send(if policy.default_channel == orbiters_update::STABLE { orbiters_update::STABLE } else { orbiters_update::channels::NIGHTLY });
        }
    });
    rx
}

/// The preselected channel once the policy answered: only while the person has not picked one here and the install there
/// never chose one.
pub(crate) fn follows_default(touched: bool, existing: Option<&InstallRecord>) -> bool {
    !touched && !existing.is_some_and(|r| r.channel_chosen)
}
const BRAND_W: f32 = 300.0;
const LICENCE: &str = include_str!("../../../LICENSE.md");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Welcome,
    Licence,
    Working,
    Done,
    Failed,
    Uninstall,
    Uninstalled,
}

/// What runs on the task thread.
#[derive(Clone, Debug)]
enum Job {
    /// The options, and whether they are a fresh choice (not an install kept as it was).
    Install(Options, bool),
    Update(PathBuf),
    /// The install's folder (none: only what an earlier run or an old install left), and what the person chose.
    Uninstall(Option<PathBuf>, Choices),
}

/// The window's GPU setup: on the system's own graphics interface only (DirectX 12 on Windows, Metal on a Mac), as the
/// app's window. The library's default also loads every Vulkan driver installed, and a faulty one (an old Intel
/// `igvk64.dll`) crashes the setup the moment it opens, on a computer whose DirectX works. `from_env` is `WGPU_BACKEND`
/// when set: it wins, for a test or a diagnosis.
fn gpu_setup(from_env: Option<eframe::wgpu::Backends>) -> eframe::egui_wgpu::WgpuSetupCreateNew {
    use eframe::wgpu::Backends;
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backend_options = orbiters_ui::offscreen::backend_options();
    setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
    setup.instance_descriptor.backends = from_env.unwrap_or(if cfg!(windows) {
        Backends::DX12
    } else if cfg!(target_os = "macos") {
        Backends::METAL
    } else {
        Backends::VULKAN | Backends::GL
    });
    setup
}

/// The same on no graphics card at all: Windows draws on the processor, and no driver is asked for anything.
#[cfg(windows)]
fn software_setup() -> eframe::egui_wgpu::WgpuSetupCreateNew {
    use eframe::wgpu::{hal, Adapter, DeviceType, Surface};
    hal::dx12::expose_only_once(|d| d.software);
    let mut setup = gpu_setup(None);
    setup.native_adapter_selector = Some(Arc::new(|adapters: &[Adapter], _: Option<&Surface<'_>>| {
        adapters.iter().find(|a| a.get_info().device_type == DeviceType::Cpu).cloned().ok_or_else(|| "no software adapter".to_string()) // i18n: not shown (a log line)
    }));
    setup
}

/// The word that an update is being installed, on screen from this program's first moments until its window is
/// ([`Setup::draw`]): the programs it holds are read and the GPU starts meanwhile, seconds of nothing on a busy computer
/// (batch 1236). In the window's place, at its size, in its colours.
pub fn update_notice() -> Option<first_window::Notice> {
    let look = orbiters_ui::look::Tokens::of(&own_look::LOOK);
    let title = tr("Updating Orbiters - N4N0").to_string();
    first_window::Notice::show(first_window::Said { text: title.clone(), title, size: SIZE, ground: look.ink_950, words: look.fg, accent: look.accent, aside: false })
}

/// The word that this setup is being opened, for one that takes long ([`crate::watch`]).
pub fn opening_notice() -> Option<first_window::Notice> {
    let look = orbiters_ui::look::Tokens::of(&own_look::LOOK);
    let text = tr("The setup of Orbiters - N4N0 is opening. This takes longer than usual.").to_string();
    first_window::Notice::show(first_window::Said { title: tr("Orbiters - N4N0 setup").to_string(), text, size: [560.0, 170.0], ground: look.ink_950, words: look.fg, accent: look.accent, aside: true })
}

/// Opens the window; its exit code once closed (0 when the task succeeded). An error when it cannot open at all. `notice` goes
/// once the window shows. `software`: drawn without the graphics card, which did not open one.
pub fn run(args: Args, payload: Option<&'static [u8]>, notice: Option<first_window::Notice>, software: bool) -> anyhow::Result<i32> {
    let title = match args.mode {
        Mode::Install => tr("Orbiters - N4N0 setup"),
        Mode::Update => tr("Updating Orbiters - N4N0"),
        Mode::Uninstall => tr("Uninstall Orbiters - N4N0"),
    };
    let code = Arc::new(AtomicI32::new(1));
    let out = code.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("orbiters-setup")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(size_for(args.mode))
            .with_icon(window_icon()),
        renderer: eframe::Renderer::Wgpu,
        // The least power-hungry GPU, the processor's integrated one where there is one, as the app's window: an update
        // may install while VRChat plays on the graphics card.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: if software { software_setup() } else { gpu_setup(eframe::wgpu::Backends::from_env()) }.into(),
            on_stage: Some(Arc::new(reached)),
            ..Default::default()
        },
        centered: true,
        // `orbiters_ui::install` brings its own fallback fonts.
        system_font_fallback: false,
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(move |cc| {
        crate::watch::go_wrong();
        let mut setup = Setup::new(cc, args, payload, out);
        setup.notice = notice;
        Ok(Box::new(setup))
    })).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(code.load(Ordering::Relaxed))
}

/// The window's start is at `stage`: for whoever measures it, and for the watcher, which says it of a window that did not come.
fn reached(stage: &str) {
    crate::trace::stage(stage);
    crate::watch::stage(stage);
}

struct Setup {
    args: Args,
    payload: Option<&'static [u8]>,
    index: Option<Index>,
    page: Page,
    page_since: f64,
    /// Bumped on every page, so its entrance plays.
    visit: u64,
    started: Option<f64>,
    /// The mark, and the animation the person chose for it in the app ([`crate::logo_wanted`]).
    logo: n4n0_logo::Player,
    duo: n4n0_logo::Duo,
    dir: PathBuf,
    /// The install already there (it is updated where it is).
    existing: Option<InstallRecord>,
    /// Whether the folder held one version whole when the task failed: only then is it offered to open.
    whole_after_failure: bool,
    desktop_shortcut: bool,
    start_with_windows: bool,
    start_with_steamvr: bool,
    /// The update channel (`orbiters_update::channels`): the install's, else the default, preselected.
    channel: &'static str,
    /// The person picked [`channel`](Self::channel) here (else an install that never chose keeps following the default).
    channel_touched: bool,
    /// The feed policy's default channel, asked when the page opens ([`ask_default_channel`]).
    channel_default: Option<mpsc::Receiver<&'static str>>,
    launch: bool,
    /// What the uninstall removes beside what always goes.
    choices: Choices,
    /// The person's captures were ticked: the second confirmation shows.
    confirm_personal: bool,
    /// The second confirmation just showed: it is scrolled into view once.
    reveal_question: bool,
    /// What each choice would remove, measured off this thread (`None` while it is measured).
    measured: Option<Measured>,
    measuring: Option<mpsc::Receiver<Measured>>,
    /// SteamVR and VRChat, as last looked at (every two seconds on the uninstall page).
    others: Vec<Other>,
    others_at: f64,
    /// No install record: only what an earlier run or an old install left is removed.
    leftovers_only: bool,
    /// What the uninstall removed and kept.
    summary: Option<Summary>,
    /// Screenshots: nothing of this computer is looked at.
    offline: bool,
    picker: Option<mpsc::Receiver<Option<PathBuf>>>,
    task: Option<Arc<Progress>>,
    job: Option<Job>,
    error: Option<String>,
    /// What Windows would not take of an install that is done.
    notes: Vec<String>,
    /// The word shown until this window is on screen ([`update_notice`]).
    notice: Option<first_window::Notice>,
    /// The frames drawn so far, as far as the notice needs them.
    frames: u8,
    /// An update finished and the app is started again: this window stays until the app's is there, or this long at most.
    opening_app: Option<(f64, Arc<Mutex<Reopened>>)>,
    code: Arc<AtomicI32>,
    /// The app's own background behind the window ([`own_look::backdrop`]), its veil, and how it moves ([`Stage`]: the app's rules).
    backdrop: Backdrop,
    veil: f32,
    stage: Stage,
    /// VRChat or SteamVR runs (the background then stands still, as the app's does), as last looked at.
    playing: bool,
    playing_at: f64,
}

impl Setup {
    fn new(cc: &eframe::CreationContext<'_>, args: Args, payload: Option<&'static [u8]>, code: Arc<AtomicI32>) -> Self {
        // Nobody is signed in here: the language the app saved, else this computer's.
        crate::speak();
        own_look::take();
        orbiters_ui::install(&cc.egui_ctx);
        reached("fonts");
        if let Some(rs) = &cc.wgpu_render_state {
            orbiters_ui::install_wgpu(&rs.device, rs.target_format, 1, &mut rs.renderer.write().callback_resources);
        }
        reached("pipelines");
        round_corners(cc);
        let mut setup = Self::build(args, payload, code);
        setup.duo = crate::logo_wanted();
        setup.logo.open();
        reached("app made"); // i18n: not shown (a stage of the start, for the log)
        setup
    }

    fn build(args: Args, payload: Option<&'static [u8]>, code: Arc<AtomicI32>) -> Self {
        let index = payload.and_then(|p| orbiters_update::payload::read_index(p).ok());
        let dir = match args.mode {
            Mode::Install => crate::target_dir(&args),
            Mode::Update | Mode::Uninstall => crate::install_dir(&args).unwrap_or_else(orbiters_update::default_install_dir),
        };
        let existing = InstallRecord::read(&dir);
        // Tests never ask the network (a page test builds the welcome page too).
        let ask_default = !cfg!(test) && matches!(args.mode, Mode::Install) && !args.silent && follows_default(false, existing.as_ref());
        let mut setup = Self {
            page: match args.mode {
                Mode::Install => Page::Welcome,
                Mode::Update => Page::Working,
                Mode::Uninstall => Page::Uninstall,
            },
            args,
            payload,
            index,
            page_since: 0.0,
            visit: 0,
            started: None,
            logo: Default::default(),
            duo: Default::default(),
            desktop_shortcut: existing.as_ref().is_none_or(|r| r.desktop_shortcut),
            start_with_windows: existing.as_ref().is_some_and(|r| r.start_with_windows),
            start_with_steamvr: existing.as_ref().is_some_and(|r| r.start_with_steamvr),
            channel: initial_channel(existing.as_ref()),
            channel_touched: false,
            channel_default: ask_default.then(ask_default_channel),
            dir,
            existing,
            whole_after_failure: false,
            launch: true,
            choices: Choices::SAFE,
            confirm_personal: false,
            reveal_question: false,
            measured: None,
            measuring: None,
            others: Vec::new(),
            others_at: f64::NEG_INFINITY,
            leftovers_only: false,
            summary: None,
            offline: false,
            picker: None,
            task: None,
            job: None,
            error: None,
            notes: Vec::new(),
            notice: None,
            frames: 0,
            opening_app: None,
            code,
            backdrop: own_look::backdrop(),
            veil: own_look::under().0,
            stage: Stage::default(),
            playing: false,
            playing_at: f64::NEG_INFINITY,
        };
        match setup.args.mode {
            Mode::Update => setup.start(Job::Update(setup.dir.clone())),
            // No install: what an earlier run or an old install left is offered, or there is nothing at all to remove.
            Mode::Uninstall if setup.existing.is_none() => {
                if crate::uninstall::leftovers(&crate::uninstall::Roots::real(), &crate::uninstall::Windows) {
                    setup.leftovers_only = true;
                } else {
                    setup.summary = Some(Summary { nothing_found: true, ..Default::default() });
                    setup.page = Page::Uninstalled;
                    setup.code.store(0, Ordering::Relaxed);
                }
            }
            _ => {}
        }
        setup
    }

    fn version(&self) -> &str {
        self.index.as_ref().map(|i| i.version.as_str()).unwrap_or(env!("ORBITERS_VERSION"))
    }

    fn go(&mut self, page: Page, now: f64) {
        self.page = page;
        self.page_since = now;
        self.visit += 1;
    }

    fn busy(&self) -> bool {
        self.task.is_some()
    }

    fn start(&mut self, job: Job) {
        let progress = Arc::new(Progress::default());
        let task = progress.clone();
        let payload = self.payload;
        let run = job.clone();
        crate::watch::works();
        std::thread::Builder::new()
            .name("setup".into())
            .spawn(move || {
                let result = match run {
                    Job::Install(options, fresh) => match payload {
                        Some(bytes) => install::install(bytes, &options, &task, false, fresh),
                        None => Err(anyhow::anyhow!("{}", tr("This setup holds no programs to install."))),
                    },
                    Job::Update(dir) => match payload {
                        // Done by hand: a retry an earlier automatic attempt left is not needed any more.
                        Some(bytes) => install::update(bytes, &dir, &task, false).map(|_| crate::system::cancel_update_retry()),
                        None => Err(anyhow::anyhow!("{}", tr("This setup holds no programs to install."))),
                    },
                    Job::Uninstall(dir, choices) => crate::uninstall::uninstall(dir.as_deref(), choices, &task, false).map(|summary| task.summarize(summary)),
                };
                crate::watch::worked(result.is_ok());
                task.finish(result);
            })
            .expect("a thread for the setup");
        self.task = Some(progress);
        self.job = Some(job);
        self.error = None;
        self.page = Page::Working;
        self.visit += 1;
        self.page_since = f64::NEG_INFINITY;
    }

    /// The running task's outcome, and the folder picker's answer.
    fn poll(&mut self, ctx: &egui::Context, now: f64) {
        if let Some(rx) = &self.picker {
            if let Ok(choice) = rx.try_recv() {
                self.picker = None;
                if let Some(dir) = choice {
                    // A folder of its own inside the one chosen, unless that already is one.
                    let own = dir.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(DISPLAY_NAME)) || dir.join(RECORD_FILE).is_file();
                    self.dir = if own { dir } else { dir.join(DISPLAY_NAME) };
                    self.existing = InstallRecord::read(&self.dir);
                }
            }
        }
        if let Some(task) = &self.task {
            match task.status().done {
                None => ctx.request_repaint_after(Duration::from_millis(50)),
                Some(Ok(())) => {
                    self.notes = task.status().notes;
                    self.summary = task.status().summary;
                    self.task = None;
                    // 3: done, with something left that a second run can finish (`uninstall::exit_code`).
                    let left = self.summary.as_ref().is_some_and(|s| !s.left.is_empty());
                    self.code.store(if left { 3 } else { 0 }, Ordering::Relaxed);
                    let uninstalled = matches!(self.job, Some(Job::Uninstall(..)));
                    self.go(if uninstalled { Page::Uninstalled } else { Page::Done }, now);
                    let reopens = self.args.mode == Mode::Update && self.args.relaunch;
                    // While the last page shows, the app readies its GPU. Not when it is started again at once: it does so itself.
                    if !uninstalled && (!reopens || self.args.hidden) {
                        crate::prepare_gpu(&self.dir);
                    }
                    if reopens {
                        self.open_app(ctx, now);
                    }
                }
                // The person cancelled the uninstall before anything was removed: back to its choices.
                Some(Err(_)) if matches!(self.job, Some(Job::Uninstall(..))) && task.cancelled() => {
                    self.task = None;
                    self.code.store(2, Ordering::Relaxed);
                    self.go(Page::Uninstall, now);
                }
                Some(Err(e)) => {
                    self.task = None;
                    self.code.store(1, Ordering::Relaxed);
                    self.whole_after_failure = crate::swap::whole(&self.dir);
                    self.error = Some(e);
                    self.go(Page::Failed, now);
                }
            }
        }
        // An update done and the app started again: this window goes once the app's is there.
        if let Some((at, app)) = &self.opening_app {
            let app = *app.lock().unwrap_or_else(|p| p.into_inner());
            if app.lets_go(self.args.hidden, now - at, || first_window::is_shown(None, Some(DISPLAY_NAME))) {
                self.opening_app = None;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
    }

    /// Starts the app again, on a thread: Windows and the antivirus read the whole new program before it runs, and this window
    /// goes on meanwhile.
    fn open_app(&mut self, ctx: &egui::Context, now: f64) {
        let app = Arc::new(Mutex::new(Reopened::Starting));
        self.opening_app = Some((now, app.clone()));
        let (dir, hidden, ctx) = (self.dir.clone(), self.args.hidden, ctx.clone());
        let open = move || {
            let started = crate::relaunch(&dir, hidden);
            *app.lock().unwrap_or_else(|p| p.into_inner()) = if started { Reopened::Started } else { Reopened::Not };
            ctx.request_repaint();
        };
        if std::thread::Builder::new().name("open-app".into()).spawn(open.clone()).is_err() {
            open();
        }
    }

    fn close(&self, ctx: &egui::Context) {
        if !self.busy() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn pick_folder(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let start = self.dir.ancestors().find(|d| d.is_dir()).map(PathBuf::from).unwrap_or_default();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let chosen = rfd::FileDialog::new().set_title(tr("Where to install Orbiters - N4N0")).set_directory(start).pick_folder();
            let _ = tx.send(chosen);
            ctx.request_repaint();
        });
        self.picker = Some(rx);
    }

    fn title_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let id = Id::unique("setup-title-bar");
        let bar = ui.interact(rect, id, Sense::click_and_drag());
        if bar.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let title = match self.args.mode {
            Mode::Install => tr("Orbiters - N4N0 · Setup"),
            Mode::Update => tr("Orbiters - N4N0 · Update"),
            Mode::Uninstall => tr("Orbiters - N4N0 · Uninstall"),
        };
        widgets::text(
            ui.painter(),
            pos2(rect.left() + 16.0, rect.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(title, 12.0).weight(weight::SEMIBOLD).tracking(0.025).color(theme::fg_2()),
        );
        let busy = self.busy();
        let buttons = [(icons::MINUS, tr("Minimize"), 15.0, false), (icons::X, if busy { tr("Wait for it to finish") } else { tr("Close") }, 16.0, true)];
        for (i, (glyph, label, size, danger)) in buttons.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(rect.right() - 4.0 - 44.0 * (2 - i) as f32, rect.top() + 4.0), vec2(44.0, 32.0));
            let enabled = !(danger && busy);
            let resp = ui.interact(b, id.with(i), Sense::click()).on_hover_text(label);
            let hover = anim::toggle(&ctx, id.with(("hover", i)), enabled && resp.hovered(), Spring::SNAPPY);
            let press = anim::toggle(&ctx, id.with(("press", i)), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
            let br = Rect::from_center_size(b.center(), b.size() * (1.0 - 0.14 * press));
            let (bg, fg) = if danger {
                (theme::alpha(theme::REC, 0.85 * hover), theme::mix(theme::fg_3(), Color32::WHITE, hover))
            } else {
                (theme::white(0.08 * hover), theme::mix(theme::fg_3(), theme::fg(), hover))
            };
            let p = ui.painter();
            p.rect_filled(br, theme::radius(8.0), bg);
            widgets::icon(p, br.center(), glyph, size, if enabled { fg } else { theme::fg_4() });
            if resp.clicked() && enabled {
                if danger {
                    self.close(&ctx);
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            }
        }
    }

    /// The N4N0 mark coming in with its signal echoes, who makes it, the version: as the app's splash.
    fn brand(&mut self, ui: &mut Ui, rect: Rect, started: f64, now: f64) {
        let ctx = ui.ctx().clone();
        let resp = ui.interact(rect, Id::unique("setup-brand"), Sense::click_and_drag());
        if resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let center = pos2(rect.center().x, rect.top() + rect.height() * 0.40);
        let rest = Rect::from_center_size(center, n4n0_logo::size_for_width(128.0));
        // Under the pointer, on it or on the name under it. Its opening waits until this window is the one on screen.
        let over = Rect::from_min_max(rest.min, pos2(rest.right(), rest.bottom() + 40.0)).expand(12.0);
        let over = ctx.input(|i| i.pointer.hover_pos()).filter(|p| over.contains(*p) && ui.rect_contains_pointer(over));
        self.logo.show(ui.painter(), rest, self.duo, n4n0_logo::Now { over, still: background::system_reduces_motion(), waits: self.notice.is_some() });
        if now - started < 2.0 {
            ctx.request_repaint();
        }

        // The mark spells N4N0: under it, only who makes it (the app's splash).
        let t = anim::ease::segment((now - started) as f32, 0.75, 0.6, anim::ease::out_expo);
        let mut p = ui.painter().clone();
        p.multiply_opacity(t);
        let y = rest.bottom() + 24.0 + 14.0 * (1.0 - t);
        let galley = p.layout_job(Txt::new("ORBITERS", 13.0).weight(weight::MEDIUM).tracking(0.32).color(theme::fg_3()).job(f32::INFINITY));
        p.galley(pos2(rect.center().x - galley.size().x * 0.5 + 0.16 * 13.0, y + 6.0 - galley.size().y * 0.5), galley, theme::fg());

        let version = Txt::new(tr!("Version {version}", version = self.version()), 11.5).weight(weight::MEDIUM).color(theme::fg_3());
        let size = widgets::text_size(ui, &version);
        let pill = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 44.0), vec2(size.x + 24.0, 26.0));
        p.rect_filled(pill, theme::radius(13.0), theme::white(0.06));
        widgets::text(&p, pill.center(), Align2::CENTER_CENTER, &version);
        p.vline(rect.right(), (rect.top() + 24.0)..=(rect.bottom() - 24.0), egui::Stroke::new(1.0, theme::white(0.05)));
    }

    /// The title of the welcome page, its primary button and what it says of an install already there.
    fn action(&self) -> (&'static str, &'static str, Option<String>, bool) {
        let new = self.version();
        match &self.existing {
            None => (tr("Install Orbiters - N4N0"), tr("Install"), None, false),
            Some(r) if orbiters_update::is_newer(new, &r.version) => {
                (tr("Update Orbiters - N4N0"), tr("Update"), Some(tr!("Version {version} is installed: this updates it to {new}, where it is.", version = r.version, new = new)), false)
            }
            Some(r) if r.version == new => {
                (tr("Reinstall Orbiters - N4N0"), tr("Reinstall"), Some(tr!("Version {new} is already installed: this installs it again.", new = new)), false)
            }
            Some(r) => {
                (tr("Install an older version"), tr("Install anyway"), Some(tr!("Version {version} is installed, newer than this setup's {new}.", version = r.version, new = new)), true)
            }
        }
    }

    fn welcome(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let (title, verb, note, warn) = self.action();
        let (visit, since) = (self.visit, self.page_since);
        let sub = note.unwrap_or_else(|| tr("N4N0 and its menu for VRChat: fast walk, YouTube, calls, 3D pictures, music and the light.").into());
        let head = block(ui, visit, since, 0, r, |ui| heading(ui, title, Some(&sub), if warn { theme::WARN } else { theme::fg_3() }));

        let locked = self.existing.is_some();
        let dir_full = self.dir.display().to_string();
        let mut change = false;
        let (desktop, autostart, steamvr) = (&mut self.desktop_shortcut, &mut self.start_with_windows, &mut self.start_with_steamvr);
        if let Some(answer) = self.channel_default.as_ref().map(|rx| rx.try_recv()) {
            match answer {
                Ok(default) => {
                    if follows_default(self.channel_touched, self.existing.as_ref()) {
                        self.channel = default;
                    }
                    self.channel_default = None;
                }
                Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(250)),
                Err(mpsc::TryRecvError::Disconnected) => self.channel_default = None,
            }
        }
        let (channel, touched) = (&mut self.channel, &mut self.channel_touched);
        let card_area = Rect::from_min_max(pos2(r.left(), under(r, 92.0, head)), r.max);
        let mut card_bottom = card_area.top();
        block(ui, visit, since, 1, card_area, |ui| {
            card(ui, |ui| {
                // On one line: a folder that wrapped pushed the card into the note under it.
                let dir_text = fit_path(ui, &dir_full, ui.available_width() - 104.0 - 24.0);
                widgets::field(ui, tr("Install location"), Some(&dir_text), 104.0, |ui| {
                    let button = Button::new(tr("Change")).icon(icons::FOLDER).size(Size::Sm).enabled(!locked);
                    let button = if locked { button.hint(tr("An install is updated where it is: uninstall it to move it.")) } else { button };
                    change = button.show(ui).clicked();
                });
                widgets::separator(ui);
                widgets::field(ui, tr("Desktop shortcut"), None, 48.0, |ui| {
                    widgets::toggle(ui, "desktop-shortcut", desktop);
                });
                widgets::separator(ui);
                widgets::field(ui, tr("Start with Windows"), Some(tr("Waits in the tray, ready when VRChat starts.")), 48.0, |ui| {
                    widgets::toggle(ui, "start-with-windows", autostart);
                });
                widgets::separator(ui);
                widgets::field(ui, tr("Start with SteamVR"), Some(tr("Opens when SteamVR starts, in its dashboard.")), 48.0, |ui| {
                    widgets::toggle(ui, "start-with-steamvr", steamvr);
                });
                widgets::separator(ui);
                let about = if *channel == orbiters_update::channels::NIGHTLY {
                    tr("New builds as they are made: may have rough edges.")
                } else {
                    tr("Tested releases, less often.")
                };
                let options = [widgets::SegOption::new(orbiters_update::channels::NIGHTLY, tr("Nightly")), widgets::SegOption::new(orbiters_update::STABLE, tr("Stable"))];
                let width = widgets::segmented_width(ui, &options, true);
                widgets::field(ui, tr("Updates"), Some(about), width, |ui| {
                    *touched |= widgets::segmented(ui, "update-channel", channel, &options, true);
                });
            });
            // Where the card ends at rest (the block slides in as it enters).
            card_bottom = ui.min_rect().bottom() - (ui.max_rect().top() - card_area.top());
        });
        if change && self.picker.is_none() {
            self.pick_folder(ui.ctx());
        }

        let by_installing = tr("By installing, you accept the licence.");
        let needs = self.index.as_ref().map(|i| tr!("Needs {size} of space.", size = format::bytes(i.total() as f64))).unwrap_or_default();
        // Under the card, above the buttons: a note on two lines (Japanese) stays clear of both.
        let note_rect = Rect::from_min_max(pos2(r.left(), card_bottom + 12.0), pos2(r.right(), r.bottom() - 48.0));
        block(ui, visit, since, 2, note_rect, |ui| {
            paragraph(ui, &if needs.is_empty() { by_installing.to_string() } else { format!("{needs} {by_installing}") }, 12.0, theme::fg_4());
        });

        let mut install = false;
        let mut licence = false;
        let mut cancel = false;
        footer(ui, visit, since, 3, r, |ui, row| {
            licence = left_button(ui, row, Button::new(tr("Licence")).icon(icons::SCROLL).variant(Variant::Ghost));
            let primary = Button::new(verb).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Primary);
            let w = primary.desired_width(ui);
            install = primary.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 40.0))).clicked();
            let secondary = Button::new(tr("Cancel"));
            let sw = secondary.desired_width(ui);
            cancel = secondary.show_at(ui, Rect::from_min_size(pos2(row.right() - w - 10.0 - sw, row.top()), vec2(sw, 40.0))).clicked();
        });
        install |= ui.input(|i| i.key_pressed(egui::Key::Enter));
        if licence {
            self.go(Page::Licence, now);
        } else if cancel {
            self.close(ui.ctx());
        } else if install && self.picker.is_none() {
            let options = Options {
                dir: self.dir.clone(),
                desktop_shortcut: self.desktop_shortcut,
                start_with_windows: self.start_with_windows,
                start_with_steamvr: self.start_with_steamvr,
                channel: self.channel.to_string(),
                // Chosen when picked here, or chosen before; a preselection left alone follows the feed's default.
                channel_chosen: self.channel_touched || self.existing.as_ref().is_some_and(|r| r.channel_chosen),
            };
            self.start(Job::Install(options, true));
        }
    }

    fn licence(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let (visit, since) = (self.visit, self.page_since);
        let head = block(ui, visit, since, 0, r, |ui| heading(ui, tr("Licence"), Some(tr("Free to use, under these terms.")), theme::fg_3()));
        let body = Rect::from_min_max(pos2(r.left(), under(r, 84.0, head)), pos2(r.right(), r.bottom() - 60.0));
        block(ui, visit, since, 1, body, |ui| {
            egui::ScrollArea::vertical().id_salt("licence").auto_shrink([false, false]).max_height(body.height()).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                licence_text(ui);
            });
        });
        let mut back = false;
        footer(ui, visit, since, 2, r, |ui, row| {
            let b = Button::new(tr("Back")).icon(icons::ARROW_LEFT).variant(Variant::Primary);
            let w = b.desired_width(ui);
            back = b.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 40.0))).clicked();
        });
        if back || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.go(Page::Welcome, now);
        }
    }

    fn working(&mut self, ui: &mut Ui, r: Rect) {
        let Some(task) = self.task.clone() else { return };
        let status = task.status();
        let (visit, since) = (self.visit, self.page_since);
        let (title, sub) = match &self.job {
            Some(Job::Update(_)) => (
                tr("Updating Orbiters - N4N0").to_string(),
                match &self.existing {
                    Some(old) => tr!("From version {old} to {new}. It opens again once done.", old = old.version, new = self.version()),
                    None => tr!("To version {version}.", version = self.version()),
                },
            ),
            Some(Job::Uninstall(_, choices)) => (
                tr("Uninstalling Orbiters - N4N0").into(),
                if choices.personal { tr("Its files are removed, and your captures and pictures as you asked.") } else { tr("Its files are removed; your captures and pictures stay.") }.into(),
            ),
            _ => (tr("Installing Orbiters - N4N0").into(), tr!("Version {version}, in {folder}.", version = self.version(), folder = self.dir.display())),
        };
        let head = block(ui, visit, since, 0, r, |ui| heading(ui, &title, Some(&sub), theme::fg_3()));
        let area = Rect::from_min_max(pos2(r.left(), under(r, 104.0, head)), r.max);
        let below = area.top() + 72.0;
        block(ui, visit, since, 1, area, |ui| {
            let w = ui.available_width();
            let (row, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            let percent = Txt::new(format!("{:.0} %", status.fraction * 100.0), 12.5).weight(weight::MEDIUM).color(theme::fg_2());
            let pw = widgets::text_size(ui, &percent).x;
            widgets::text(ui.painter(), pos2(row.right(), row.center().y), Align2::RIGHT_CENTER, &percent);
            widgets::text_truncated(
                ui.painter(),
                pos2(row.left(), row.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(&status.label, 13.0).color(theme::fg_2()),
                w - pw - 16.0,
            );
            ui.add_space(10.0);
            bar(ui, Id::unique(("setup-bar", visit)), status.fraction);
        });
        if status.stuck {
            let area = Rect::from_min_max(pos2(r.left(), below), r.max);
            let can_cancel = !matches!(self.job, Some(Job::Update(_)));
            let mut force = false;
            let mut cancel = false;
            block(ui, visit, since, 2, area, |ui| {
                card(ui, |ui| {
                    ui.add_space(12.0);
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    widgets::icon(ui.painter(), pos2(row.left() + 10.0, row.center().y), icons::WARNING, 18.0, theme::WARN);
                    widgets::text(
                        ui.painter(),
                        pos2(row.left() + 30.0, row.center().y),
                        Align2::LEFT_CENTER,
                        &Txt::new(tr("Orbiters - N4N0 is still closing"), 14.0).weight(weight::SEMIBOLD),
                    );
                    ui.add_space(6.0);
                    paragraph(ui, tr("It finishes saving a recording before it quits. Close it now, and what it has not saved yet is lost."), 12.5, theme::fg_3());
                    ui.add_space(12.0);
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    let b = Button::new(tr("Close it now")).icon(icons::X_CIRCLE).variant(Variant::Danger).size(Size::Sm);
                    let w = b.desired_width(ui);
                    force = b.show_at(ui, Rect::from_min_size(row.min, vec2(w, 32.0))).clicked();
                    if can_cancel {
                        let c = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm);
                        let cw = c.desired_width(ui);
                        cancel = c.show_at(ui, Rect::from_min_size(pos2(row.left() + w + 8.0, row.top()), vec2(cw, 32.0))).clicked();
                    }
                    ui.add_space(14.0);
                });
            });
            if force {
                task.force();
            }
            if cancel {
                task.cancel();
            }
        }
        // SteamVR or VRChat runs: the uninstall waits for them to close, never pulling a driver or an overlay out of a live
        // session; the person may go on at once.
        if !status.waiting.is_empty() && !status.stuck {
            let area = Rect::from_min_max(pos2(r.left(), below), r.max);
            let title = match status.waiting.as_slice() {
                [one] => tr!("Waiting for {name} to close", name = one),
                _ => tr("Waiting for SteamVR and VRChat to close").to_string(),
            };
            let (mut go_on, mut cancel) = (false, false);
            block(ui, visit, since, 2, area, |ui| {
                card(ui, |ui| {
                    ui.add_space(12.0);
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    widgets::icon(ui.painter(), pos2(row.left() + 10.0, row.center().y), icons::HOURGLASS_MEDIUM, 18.0, theme::WARN);
                    widgets::text(
                        ui.painter(),
                        pos2(row.left() + 30.0, row.center().y),
                        Align2::LEFT_CENTER,
                        &Txt::new(&title, 14.0).weight(weight::SEMIBOLD),
                    );
                    ui.add_space(6.0);
                    paragraph(
                        ui,
                        tr("Close them and the uninstall goes on by itself: nothing is pulled out of a running session. Going on now is safe too: SteamVR lets go of the driver when it closes, and SteamVR's own settings for the app stay until you run the uninstall again."),
                        12.5,
                        theme::fg_3(),
                    );
                    ui.add_space(12.0);
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    let b = Button::new(tr("Go on now")).icon(icons::ARROW_RIGHT).variant(Variant::Secondary).size(Size::Sm);
                    let w = b.desired_width(ui);
                    go_on = b.show_at(ui, Rect::from_min_size(row.min, vec2(w, 32.0))).clicked();
                    let c = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm);
                    let cw = c.desired_width(ui);
                    cancel = c.show_at(ui, Rect::from_min_size(pos2(row.left() + w + 8.0, row.top()), vec2(cw, 32.0))).clicked();
                    ui.add_space(14.0);
                });
            });
            if go_on {
                task.go_on();
            }
            if cancel {
                task.cancel();
            }
        }
    }

    fn done(&mut self, ui: &mut Ui, r: Rect) {
        let (visit, since) = (self.visit, self.page_since);
        let updating = self.args.mode == Mode::Update;
        let (title, sub) = if updating {
            (
                tr!("Updated to {version}", version = self.version()),
                if self.args.relaunch { tr("Orbiters - N4N0 is opening again…").to_string() } else { tr!("Version {version} is in place.", version = self.version()) },
            )
        } else if !self.notes.is_empty() {
            // In place all the same; not where the shortcuts are, which are not all there.
            (tr("Orbiters - N4N0 is installed").to_string(), format!("{}\n{}", tr!("Version {version} is in place.", version = self.version()), self.notes.join("\n")))
        } else {
            // Two whole sentences: where the shortcuts are cannot be a piece of one in every language.
            let sub = if self.desktop_shortcut {
                tr!("Version {version}. Find it in the Start menu and on your desktop.", version = self.version())
            } else {
                tr!("Version {version}. Find it in the Start menu.", version = self.version())
            };
            (tr("Orbiters - N4N0 is installed").to_string(), sub)
        };
        block(ui, visit, since, 0, r, |ui| badge(ui, icons::CHECK, theme::accent()));
        let text = Rect::from_min_max(pos2(r.left(), r.top() + 84.0), r.max);
        let head = block(ui, visit, since, 1, text, |ui| heading(ui, &title, Some(&sub), theme::fg_3()));
        if updating && self.args.relaunch {
            return;
        }
        let launch = &mut self.launch;
        let card_area = Rect::from_min_max(pos2(r.left(), under(r, 168.0, head)), r.max);
        block(ui, visit, since, 2, card_area, |ui| {
            card(ui, |ui| {
                widgets::field(ui, tr("Open Orbiters - N4N0 now"), None, 48.0, |ui| {
                    widgets::toggle(ui, "launch", launch);
                });
            });
        });
        let mut finish = false;
        footer(ui, visit, since, 3, r, |ui, row| {
            let b = Button::new(tr("Finish")).icon(icons::CHECK).variant(Variant::Primary);
            let w = b.desired_width(ui);
            finish = b.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 40.0))).clicked();
        });
        if finish || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if self.launch {
                crate::relaunch(&self.dir, false);
            }
            self.close(ui.ctx());
        }
    }

    fn failed(&mut self, ui: &mut Ui, r: Rect) {
        let (visit, since) = (self.visit, self.page_since);
        let title = match (&self.job, self.args.mode) {
            (Some(Job::Update(_)), _) | (None, Mode::Update) => tr("The update did not finish"),
            (Some(Job::Uninstall(..)), _) | (None, Mode::Uninstall) => tr("The uninstall did not finish"),
            _ => tr("The install did not finish"),
        };
        let error = self.error.clone().unwrap_or_default();
        block(ui, visit, since, 0, r, |ui| badge(ui, icons::WARNING, theme::DANGER));
        let text = Rect::from_min_max(pos2(r.left(), r.top() + 84.0), r.max);
        block(ui, visit, since, 1, text, |ui| {
            heading(ui, title, None, theme::fg_3());
            ui.add_space(14.0);
            card(ui, |ui| {
                ui.add_space(12.0);
                paragraph(ui, &error, 12.5, theme::fg_2());
                ui.add_space(14.0);
            });
        });
        let retry = self.job.clone();
        // Only a version whole is offered to open (W1-4): not the old program beside new files after a put-back that could not end.
        let reopen = self.args.mode == Mode::Update && self.whole_after_failure;
        let (mut again, mut close, mut open) = (false, false, false);
        footer(ui, visit, since, 2, r, |ui, row| {
            let mut right = row.right();
            if retry.is_some() {
                let b = Button::new(tr("Try again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Primary);
                let w = b.desired_width(ui);
                again = b.show_at(ui, Rect::from_min_size(pos2(right - w, row.top()), vec2(w, 40.0))).clicked();
                right -= w + 10.0;
            }
            let c = Button::new(tr("Close"));
            let w = c.desired_width(ui);
            close = c.show_at(ui, Rect::from_min_size(pos2(right - w, row.top()), vec2(w, 40.0))).clicked();
            if reopen {
                open = left_button(ui, row, Button::new(tr("Open Orbiters - N4N0")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost));
            }
        });
        if again {
            if let Some(job) = retry {
                self.start(job);
            }
        } else if open {
            crate::relaunch(&self.dir, self.args.hidden);
            self.close(ui.ctx());
        } else if close {
            self.close(ui.ctx());
        }
    }

    /// What each choice would remove, measured on a thread once the page shows; SteamVR and VRChat looked at every two
    /// seconds. Nothing of this computer is looked at for the screenshots.
    fn watch_uninstall(&mut self, ctx: &egui::Context, now: f64) {
        if self.offline {
            return;
        }
        if self.measured.is_none() && self.measuring.is_none() {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            let programs = self.existing.iter().flat_map(|r| r.files.iter()).filter_map(|f| f.strip_suffix(".exe")).filter(|s| !s.contains(['/', '\\'])).map(str::to_string).collect::<Vec<_>>();
            std::thread::spawn(move || {
                let plan = crate::uninstall::plan(&crate::uninstall::Roots::real(), &programs);
                let _ = tx.send(Measured::of(&plan));
                ctx.request_repaint();
            });
            self.measuring = Some(rx);
        }
        if let Some(rx) = &self.measuring {
            if let Ok(measured) = rx.try_recv() {
                self.measured = Some(measured);
                self.measuring = None;
            }
        }
        if now - self.others_at >= 2.0 {
            self.others_at = now;
            self.others = crate::system::others_running();
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn uninstall(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        self.watch_uninstall(&ctx, now);
        let (visit, since) = (self.visit, self.page_since);
        let sub = match &self.existing {
            Some(e) => tr!("Version {version}, in {folder}.", version = e.version, folder = self.dir.display()),
            None => tr("It is not installed any more, and some of it is still on this Windows account.").to_string(),
        };
        let title = if self.leftovers_only { tr("Remove what is left of Orbiters - N4N0?") } else { tr("Uninstall Orbiters - N4N0?") };
        let head = block(ui, visit, since, 0, r, |ui| heading(ui, title, Some(&sub), theme::fg_3()));
        let body = Rect::from_min_max(pos2(r.left(), under(r, 84.0, head)), pos2(r.right(), r.bottom() - 56.0));
        let measured = self.measured.clone();
        let size = |part: Part| match &measured {
            Some(m) => format::bytes(m.size(part) as f64),
            None => tr("Measuring…").to_string(),
        };
        let (choices, confirm, reveal, others, from_app) = (&mut self.choices, &mut self.confirm_personal, &mut self.reveal_question, self.others.clone(), self.args.from_app);
        let mut open = None;
        block(ui, visit, since, 1, body, |ui| {
            egui::ScrollArea::vertical().id_salt("uninstall-choices").auto_shrink([false, false]).max_height(body.height()).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if !others.is_empty() {
                    let title = match others.as_slice() {
                        [one] => tr!("{name} is running", name = one.name()),
                        _ => tr("SteamVR and VRChat are running").to_string(),
                    };
                    note_card(ui, icons::WARNING, theme::WARN, &title, tr("The uninstall waits until SteamVR and VRChat are closed before it takes Orbiters' SteamVR driver and overlay away. You can also tell it to go on."));
                    ui.add_space(12.0);
                }
                card(ui, |ui| {
                    widgets::field(ui, tr("Settings and sign-ins"), Some(&format!("{} · {}", size(Part::Settings), tr("Kept, the app finds them again if you install it later. This includes its copies of the databases of VRCX, VRCX-0 and VRCNext."))), 48.0, |ui| {
                        widgets::toggle(ui, "remove-settings", &mut choices.settings);
                    });
                    widgets::separator(ui);
                    widgets::field(ui, tr("Caches"), Some(&format!("{} · {}", size(Part::Caches), tr("Thumbnails, Unity project caches, logs: made again when needed."))), 48.0, |ui| {
                        widgets::toggle(ui, "remove-caches", &mut choices.caches);
                    });
                    widgets::separator(ui);
                    widgets::field(ui, tr("Downloaded speech models"), Some(&format!("{} · {}", size(Part::Models), tr("Downloaded again if you install it later."))), 48.0, |ui| {
                        widgets::toggle(ui, "remove-models", &mut choices.models);
                    });
                });
                ui.add_space(12.0);
                card(ui, |ui| {
                    let mut wanted = choices.personal || *confirm;
                    let before = wanted;
                    widgets::field(ui, tr("Your captures and pictures"), Some(&format!("{} · {}", size(Part::Personal), tr("Off: they stay where they are. They are never removed without a second yes."))), 48.0, |ui| {
                        widgets::toggle(ui, "remove-personal", &mut wanted);
                    });
                    if wanted != before {
                        // On: asked a second time below before it counts. Off: off at once.
                        choices.personal = false;
                        *confirm = wanted;
                        *reveal = wanted;
                    }
                    let folders = measured.as_ref().map(|m| m.personal.clone()).unwrap_or_default();
                    for (folder, bytes) in &folders {
                        widgets::separator(ui);
                        widgets::field(ui, &short_path(&folder.display().to_string(), 56), Some(&format::bytes(*bytes as f64)), 120.0, |ui| {
                            if Button::new(tr("Open folder")).icon(icons::FOLDER_OPEN).size(Size::Sm).variant(Variant::Ghost).id_salt(("open", folder.display().to_string())).show(ui).clicked() {
                                open = Some(folder.clone());
                            }
                        });
                    }
                    if folders.is_empty() && measured.is_some() {
                        ui.add_space(4.0);
                        paragraph(ui, tr("No folder of captures or pictures was found."), 12.0, theme::fg_3());
                        ui.add_space(10.0);
                    }
                    if *confirm && !choices.personal {
                        widgets::separator(ui);
                        ui.add_space(10.0);
                        paragraph(ui, &tr!("Delete {size} of your captures and pictures in the folders above too? They do not go to the Recycle Bin and cannot be recovered.", size = size(Part::Personal)), 12.5, theme::DANGER);
                        if std::mem::take(reveal) {
                            // Just asked: in view, whatever was scrolled.
                            ui.scroll_to_rect(ui.min_rect().expand2(vec2(0.0, 60.0)), Some(Align::Center));
                        }
                        ui.add_space(10.0);
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                        let yes = Button::new(tr("Yes, delete them too")).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm);
                        let w = yes.desired_width(ui);
                        if yes.show_at(ui, Rect::from_min_size(row.min, vec2(w, 32.0))).clicked() {
                            choices.personal = true;
                        }
                        let no = Button::new(tr("Keep them")).variant(Variant::Ghost).size(Size::Sm);
                        let nw = no.desired_width(ui);
                        if no.show_at(ui, Rect::from_min_size(pos2(row.left() + w + 8.0, row.top()), vec2(nw, 32.0))).clicked() {
                            *confirm = false;
                        }
                        ui.add_space(12.0);
                    }
                });
                ui.add_space(12.0);
                note_card(
                    ui,
                    icons::TRASH,
                    theme::fg_3(),
                    tr("Always removed"),
                    tr("The program and its shortcuts, its start with Windows and with SteamVR, its SteamVR driver and overlay settings, downloaded updates, and the VRChat bridge's entry it added to Claude Code and Codex. What the FPS booster changed is put back."),
                );
                for kept in measured.iter().flat_map(|m| m.kept.iter()) {
                    ui.add_space(12.0);
                    note_card(ui, icons::INFO, theme::fg_3(), tr("Kept"), &kept.what);
                }
                if !from_app {
                    ui.add_space(12.0);
                    paragraph(ui, tr("To sign out of VRChat and leave My devices on Orbiters' side first, start the uninstall from Orbiters - N4N0's Settings instead. Either way, the sign-ins kept on this computer go with its settings."), 12.0, theme::fg_3());
                }
                ui.add_space(8.0);
            });
        });
        if let Some(folder) = open {
            open_in_explorer(&folder);
        }
        let waiting = self.confirm_personal && !self.choices.personal;
        let (mut go, mut cancel) = (false, false);
        footer(ui, visit, since, 2, r, |ui, row| {
            let b = Button::new(if self.leftovers_only { tr("Remove") } else { tr("Uninstall") }).icon(icons::TRASH).variant(Variant::Danger).enabled(!waiting);
            let b = if waiting { b.hint(tr("Answer the question about your captures first.")) } else { b };
            let w = b.desired_width(ui);
            go = b.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 40.0))).clicked();
            let c = Button::new(tr("Cancel"));
            let cw = c.desired_width(ui);
            cancel = c.show_at(ui, Rect::from_min_size(pos2(row.right() - w - 10.0 - cw, row.top()), vec2(cw, 40.0))).clicked();
        });
        if go && !waiting {
            let dir = self.existing.is_some().then(|| self.dir.clone());
            self.start(Job::Uninstall(dir, self.choices));
        } else if cancel || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.code.store(2, Ordering::Relaxed);
            self.close(ui.ctx());
        }
    }

    fn uninstalled(&mut self, ui: &mut Ui, r: Rect) {
        let (visit, since) = (self.visit, self.page_since);
        let summary = self.summary.clone().unwrap_or_default();
        let (title, sub) = if summary.nothing_found {
            (tr("Nothing to uninstall"), tr("Orbiters - N4N0 is not installed, and nothing of it is left on this Windows account."))
        } else if summary.left.is_empty() {
            (tr("Orbiters - N4N0 is uninstalled"), tr("Here is what was removed, and what stays and where."))
        } else {
            (tr("Orbiters - N4N0 is uninstalled, with a few things left"), tr("They were in use. Run the uninstall again once nothing uses them, from Windows' installed apps or by starting it again."))
        };
        let head = block(ui, visit, since, 0, r, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let (row, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                let color = if summary.left.is_empty() { theme::accent() } else { theme::WARN };
                ui.painter().circle_filled(row.center(), 18.0, theme::alpha(color, 0.14));
                widgets::icon(ui.painter(), row.center(), if summary.left.is_empty() { icons::CHECK } else { icons::WARNING }, 18.0, color);
            });
            ui.add_space(10.0);
            heading(ui, title, Some(sub), theme::fg_3());
        });
        let body = Rect::from_min_max(pos2(r.left(), under(r, 136.0, head)), pos2(r.right(), r.bottom() - 56.0));
        let mut open = None;
        block(ui, visit, since, 1, body, |ui| {
            egui::ScrollArea::vertical().id_salt("uninstall-summary").auto_shrink([false, false]).max_height(body.height()).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if !summary.removed.is_empty() {
                    card(ui, |ui| {
                        ui.add_space(12.0);
                        paragraph(ui, tr("Removed"), 13.5, theme::fg());
                        ui.add_space(6.0);
                        for line in &summary.removed {
                            list_row(ui, icons::CHECK, theme::accent(), line);
                        }
                        ui.add_space(10.0);
                    });
                    ui.add_space(12.0);
                }
                if !summary.left.is_empty() {
                    card(ui, |ui| {
                        ui.add_space(12.0);
                        paragraph(ui, tr("Could not be removed"), 13.5, theme::fg());
                        ui.add_space(6.0);
                        for line in &summary.left {
                            list_row(ui, icons::WARNING, theme::WARN, line);
                        }
                        ui.add_space(10.0);
                    });
                    ui.add_space(12.0);
                }
                if !summary.kept.is_empty() {
                    card(ui, |ui| {
                        ui.add_space(12.0);
                        paragraph(ui, tr("Kept"), 13.5, theme::fg());
                        ui.add_space(6.0);
                        for (i, kept) in summary.kept.iter().enumerate() {
                            list_row(ui, icons::INFO, theme::fg_3(), &kept.what);
                            if let Some(path) = &kept.path {
                                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                                widgets::text_truncated(ui.painter(), pos2(row.left() + 26.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(path.display().to_string(), 11.5).color(theme::fg_3()), row.width() - 150.0);
                                let b = Button::new(tr("Open folder")).icon(icons::FOLDER_OPEN).size(Size::Sm).variant(Variant::Ghost).id_salt(("kept", i));
                                let w = b.desired_width(ui);
                                if b.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 28.0))).clicked() {
                                    open = Some(if path.is_dir() { path.clone() } else { path.parent().map(PathBuf::from).unwrap_or_default() });
                                }
                                ui.add_space(4.0);
                            }
                        }
                        ui.add_space(10.0);
                    });
                    ui.add_space(12.0);
                }
                if let Some(log) = &summary.log {
                    paragraph(ui, &tr!("A log of every step is in {path}", path = log.display()), 11.5, theme::fg_3());
                }
            });
        });
        if let Some(folder) = open {
            open_in_explorer(&folder);
        }
        let mut close = false;
        let log = summary.log.clone();
        let mut show_log = false;
        footer(ui, visit, since, 2, r, |ui, row| {
            let b = Button::new(tr("Close")).variant(Variant::Primary);
            let w = b.desired_width(ui);
            close = b.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 40.0))).clicked();
            if log.is_some() {
                show_log = left_button(ui, row, Button::new(tr("Open the log")).icon(icons::NOTE).variant(Variant::Ghost));
            }
        });
        if show_log {
            if let Some(log) = log {
                let _ = std::process::Command::new("notepad.exe").arg(log).spawn();
            }
        }
        if close || ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)) {
            self.close(ui.ctx());
        }
    }
}

/// What each choice would remove, as the uninstall page shows it.
#[derive(Clone, Debug, Default)]
struct Measured {
    sizes: Vec<(Part, u64)>,
    /// The person's own folders, each with its size.
    personal: Vec<(PathBuf, u64)>,
    /// What stays whatever is chosen.
    kept: Vec<Kept>,
}

impl Measured {
    fn of(plan: &crate::uninstall::Plan) -> Self {
        Measured {
            sizes: Part::ALL.iter().map(|p| (*p, plan.size(*p))).collect(),
            personal: plan.personal_folders().into_iter().map(|f| {
                let bytes = crate::uninstall::size_of(&f);
                (f, bytes)
            }).collect(),
            kept: plan.kept.clone(),
        }
    }

    fn size(&self, part: Part) -> u64 {
        self.sizes.iter().find(|(p, _)| *p == part).map_or(0, |(_, n)| *n)
    }
}

/// A card with a glyph, a title and a paragraph.
fn note_card(ui: &mut Ui, glyph: &str, color: Color32, title: &str, text: &str) {
    card(ui, |ui| {
        ui.add_space(12.0);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        widgets::icon(ui.painter(), pos2(row.left() + 9.0, row.center().y), glyph, 16.0, color);
        widgets::text(ui.painter(), pos2(row.left() + 28.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(title, 13.5).weight(weight::SEMIBOLD));
        ui.add_space(4.0);
        paragraph(ui, text, 12.5, theme::fg_3());
        ui.add_space(12.0);
    });
}

/// One line of a list, its glyph before it.
fn list_row(ui: &mut Ui, glyph: &str, color: Color32, text: &str) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 12.5).color(theme::fg_2()).line_height(18.0).job(w - 26.0));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 6.0), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.0), glyph, 13.0, color);
    ui.painter().galley(pos2(r.left() + 26.0, r.top()), g, theme::fg_2());
}

/// Shows `folder` in Explorer.
fn open_in_explorer(folder: &std::path::Path) {
    let _ = std::process::Command::new("explorer.exe").arg(folder).spawn();
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some(rs) = frame.wgpu_render_state() {
            let _ = orbiters_ui::tries::look(ui.ctx(), &rs.renderer);
        }
        self.draw(ui);
    }

    fn on_exit(&mut self) {
        crate::done_relocated(&self.args);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::ink_950().to_normalized_gamma_f32()
    }
}

impl Setup {
    /// One frame of the window.
    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = anim::time(&ctx);
        let started = *self.started.get_or_insert(now);
        if self.page_since == 0.0 || self.page_since == f64::NEG_INFINITY {
            self.page_since = now;
        }
        anim::set_live(&ctx, ctx.input(|i| i.viewport().focused.unwrap_or(true)));
        self.poll(&ctx, now);
        // The window shows once its first frame is drawn: at the second, what stood in for it goes.
        if self.notice.is_some() {
            self.frames += 1;
            if self.frames > 2 {
                self.notice = None;
            }
            ctx.request_repaint();
        }

        let full = ui.max_rect();
        // As the app's window: its glow until the background lies whole over it, then the page's ink under the background.
        if self.stage.covers(self.backdrop.scene) {
            ui.painter().rect_filled(full, 0.0, theme::ink_950());
        } else {
            glow::paint(ui.painter(), full, if self.page == Page::Working { Mood::Importing } else { Mood::Idle });
        }
        let motion = self.motion(&ctx, now);
        self.stage.paint(ui.painter(), full, self.backdrop, self.veil, motion);
        self.brand(ui, Rect::from_min_max(pos2(full.left(), full.top() + TITLE_H), pos2(full.left() + BRAND_W, full.bottom())), started, now);
        let right = Rect::from_min_max(pos2(full.left() + BRAND_W + 36.0, full.top() + TITLE_H + 24.0), pos2(full.right() - 36.0, full.bottom() - 28.0));
        match self.page {
            Page::Welcome => self.welcome(ui, right, now),
            Page::Licence => self.licence(ui, right, now),
            Page::Working => self.working(ui, right),
            Page::Done => self.done(ui, right),
            Page::Failed => self.failed(ui, right),
            Page::Uninstall => self.uninstall(ui, right, now),
            Page::Uninstalled => self.uninstalled(ui, right),
        }
        self.title_bar(ui, Rect::from_min_size(full.min, vec2(full.width(), TITLE_H)));
        // Alt+F4 and the taskbar's Close wait for a running task too.
        if self.busy() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }
}

impl Setup {
    /// Whether the background may move now, by the app's rules ([`Motion`]) and its default switches ([`own_look`]): only while
    /// the window is in front and used, never while VRChat or SteamVR runs, and never when Windows asks for less motion.
    fn motion(&mut self, ctx: &egui::Context, now: f64) -> Motion {
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true) && !i.viewport().minimized.unwrap_or(false) && !i.viewport().occluded.unwrap_or(false));
        let resting = anim::is_resting(ctx);
        let reduced = background::system_reduces_motion();
        // The list of processes, every two seconds, and only while the background could move.
        if focused && !resting && !reduced && now - self.playing_at >= 2.0 {
            self.playing_at = now;
            self.playing = !crate::system::others_running().is_empty();
        }
        Motion { animate: own_look::ANIMATE, while_playing: own_look::ANIMATE_WHILE_PLAYING, reduced, focused, playing: self.playing, resting }
    }
}

/// A part of the page that enters after the ones before it (`index`), laid out top-down in `rect`. Where it ends once it has
/// entered: what comes under a heading starts there, whatever lines the heading takes in a language and a font.
fn block(ui: &mut Ui, visit: u64, since: f64, index: usize, rect: Rect, add: impl FnOnce(&mut Ui)) -> f32 {
    let (alpha, dy) = widgets::entrance(ui, Id::unique(("setup-enter", visit, index)), since, index);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.translate(vec2(0.0, dy))).layout(Layout::top_down(Align::Min)).id_salt(("setup-block", index)));
    child.multiply_opacity(alpha);
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    add(&mut child);
    child.min_rect().bottom() - dy
}

/// The top of what comes under a heading ending at `head`: `least` from the page's top, or lower when the heading takes more lines.
fn under(r: Rect, least: f32, head: f32) -> f32 {
    (r.top() + least).max(head + 14.0)
}

/// The buttons along the bottom of the page: `add` places them in the row it gets.
fn footer(ui: &mut Ui, visit: u64, since: f64, index: usize, page: Rect, add: impl FnOnce(&mut Ui, Rect)) {
    let row = Rect::from_min_max(pos2(page.left(), page.bottom() - 40.0), page.max);
    block(ui, visit, since, index, row, |ui| {
        let row = Rect::from_min_size(ui.max_rect().min, vec2(row.width(), 40.0));
        add(ui, row);
    });
}

/// A button at the left end of a footer row; whether it was clicked.
fn left_button(ui: &mut Ui, row: Rect, button: Button<'_>) -> bool {
    let w = button.desired_width(ui);
    button.show_at(ui, Rect::from_min_size(row.min, vec2(w, 40.0))).clicked()
}

/// The page's title, and what it says under it.
fn heading(ui: &mut Ui, title: &str, sub: Option<&str>, sub_color: Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(title, 22.0).weight(weight::SEMIBOLD).tracking(-0.01).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg());
    if let Some(sub) = sub {
        ui.add_space(6.0);
        paragraph(ui, sub, 13.0, sub_color);
    }
}

/// Wrapped text across the width.
fn paragraph(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, size).color(color).line_height((size * 1.45).round()).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// A card (the app's settings sections) around what `add` lays out.
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let bg = ui.painter().add(Shape::Noop);
    let top = ui.cursor().min;
    let w = ui.available_width();
    let inner = Rect::from_min_size(top + vec2(20.0, 4.0), vec2(w - 40.0, 10_000.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)).id_salt(("setup-card", top.y as i32)));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    add(&mut child);
    let h = child.min_rect().height() + 8.0;
    let rect = Rect::from_min_size(top, vec2(w, h));
    let fill = theme::surface().gamma_multiply(ui.opacity());
    ui.painter().set(bg, Shape::mesh(paint::squircle_mesh(rect, theme::squircle(theme::CARD_RADIUS), fill, 1.0 / ui.ctx().pixels_per_point())));
    ui.allocate_exact_size(vec2(w, h), Sense::hover());
}

/// A round badge with an icon that springs in (done, failed).
fn badge(ui: &mut Ui, glyph: &str, color: Color32) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let k = anim::spring_from(ui.ctx(), ui.scope_id().with(("badge", glyph)), [0.5], [1.0], Spring::BOUNCY)[0];
    let center = pos2(row.left() + 32.0, row.center().y);
    let p = ui.painter();
    p.circle_filled(center, 30.0 * k, theme::alpha(color, 0.14));
    widgets::icon(p, center, glyph, 28.0 * k, color);
}

/// The task's progress: a green bar whose fill springs to the fraction, with a sheen moving along it while it runs.
fn bar(ui: &mut Ui, id: Id, fraction: f32) {
    let h = 8.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(h * 0.5), theme::white(0.07));
    let f = anim::spring_from(ui.ctx(), id, [0.0], [fraction.clamp(0.0, 1.0)], Spring::SOFT)[0].clamp(0.0, 1.0);
    let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(h), h));
    p.rect_filled(fill, theme::radius(h * 0.5), theme::accent());
    if f < 0.999 && anim::is_live(ui.ctx()) {
        let t = (anim::clock(ui.ctx(), 60.0) * 0.6).fract() as f32;
        let x = fill.left() + (fill.width() + 80.0) * t - 40.0;
        let sheen = Rect::from_min_max(pos2((x - 40.0).max(fill.left()), fill.top()), pos2((x + 40.0).min(fill.right()), fill.bottom()));
        if sheen.width() > 0.0 {
            p.rect_filled(sheen, theme::radius(h * 0.5), theme::white(0.18));
        }
    }
}

/// The licence (LICENSE.md) as text: headings, paragraphs, list items; links show their text.
fn licence_text(ui: &mut Ui) {
    for line in LICENCE.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            ui.add_space(8.0);
        } else if let Some(h) = line.strip_prefix("# ") {
            paragraph_styled(ui, Txt::new(unlink(h), 16.0).weight(weight::SEMIBOLD));
            ui.add_space(4.0);
        } else if let Some(h) = line.strip_prefix("## ") {
            ui.add_space(6.0);
            paragraph_styled(ui, Txt::new(unlink(h), 13.5).weight(weight::SEMIBOLD));
            ui.add_space(2.0);
        } else if let Some(item) = line.strip_prefix("- ") {
            paragraph_styled(ui, Txt::new(format!("•  {}", unlink(item)), 12.5).color(theme::fg_2()).line_height(18.0));
            ui.add_space(3.0);
        } else {
            paragraph_styled(ui, Txt::new(unlink(line), 12.5).color(theme::fg_2()).line_height(18.0));
        }
    }
}

fn paragraph_styled(ui: &mut Ui, txt: Txt) {
    let w = ui.available_width() - 12.0;
    let color = txt.color;
    let g = ui.painter().layout_job(txt.job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// A folder short enough for two lines: its drive and first folders, an ellipsis, and its last two folders (where
/// it is, and its own name).
/// [`short_path`] as long as it fits on one line `width` wide in a field's description.
fn fit_path(ui: &Ui, path: &str, width: f32) -> String {
    let fits = |text: &str| ui.painter().layout_job(Txt::new(text, 12.0).color(theme::fg_3()).job(f32::INFINITY)).size().x <= width;
    shortenings(path).find(|t| fits(t)).unwrap_or_else(|| short_path(path, 16))
}

/// `path` as it is, then shorter and shorter: whole folders left out in the middle first (its start and the install's own
/// folder stay), then letters ([`short_path`]).
fn shortenings(path: &str) -> impl Iterator<Item = String> + '_ {
    let parts: Vec<&str> = path.split('\\').collect();
    let by_folders: Vec<String> = (1..parts.len().saturating_sub(3)).rev().map(|k| format!("{}\\…\\{}", parts[..3].join("\\"), parts[parts.len() - k..].join("\\"))).collect();
    std::iter::once(path.to_string()).chain(by_folders).chain((16..=64).rev().map(move |max| short_path(path, max)))
}

fn short_path(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('\\').collect();
    if parts.len() > 5 {
        let short = format!("{}\\…\\{}", parts[..3].join("\\"), parts[parts.len() - 2..].join("\\"));
        if short.chars().count() <= max {
            return short;
        }
    }
    let chars: Vec<char> = path.chars().collect();
    let keep = max.saturating_sub(1) / 2;
    format!("{}…{}", chars[..keep].iter().collect::<String>(), chars[chars.len() - keep..].iter().collect::<String>())
}

/// Markdown links (`[text](address)`) as their text.
fn unlink(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else { break };
        let Some(end) = rest[close..].find(')').map(|i| close + i) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Windows 11 rounds the corners of a frameless window only when asked.
fn round_corners(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    let Ok(handle) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        let hwnd = HWND(h.hwnd.get() as *mut _);
        let pref = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
        }
    }
}

/// The app's icon (taskbar, Alt+Tab).
fn window_icon() -> egui::IconData {
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../../orbiters-desktop/assets/128x128@2x.png")));
    let Ok(mut reader) = decoder.read_info() else { return egui::IconData::default() };
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let Ok(info) = reader.next_frame(&mut buf) else { return egui::IconData::default() };
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return egui::IconData::default(),
    };
    egui::IconData { rgba, width: info.width, height: info.height }
}

/// `--screenshots <folder>`: every page rendered offscreen with the window's own renderer, for review.
pub fn screenshots(dir: &std::path::Path, payload: Option<&'static [u8]>) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use egui::{Pos2, RawInput, ViewportId, ViewportInfo};
    use orbiters_ui::offscreen::{save_png, Offscreen};
    std::fs::create_dir_all(dir)?;
    let mut gpu = Offscreen::new()?;
    let older = InstallRecord {
        product: orbiters_update::PRODUCT.into(),
        version: "0.0.9".into(),
        channel: orbiters_update::STABLE.into(),
        channel_chosen: false,
        files: Vec::new(),
        desktop_shortcut: true,
        start_with_windows: false,
        start_with_steamvr: false,
        installed: String::new(),
        made: Vec::new(),
        app_cleanup: false,
    };
    fn working(label: &str, fraction: f32, stuck: bool) -> Arc<Progress> {
        let progress = Arc::new(Progress::default());
        progress.show(fraction, label, stuck);
        progress
    }
    type Prepare = Box<dyn Fn(&mut Setup)>;
    let shots: Vec<(&str, Prepare)> = vec![
        ("welcome", Box::new(|_| {})),
        ("welcome-update", Box::new(move |s| s.existing = Some(older.clone()))),
        ("licence", Box::new(|s| s.page = Page::Licence)),
        (
            "installing",
            Box::new(move |s| {
                s.page = Page::Working;
                s.job = Some(Job::Install(
                    Options { dir: s.dir.clone(), desktop_shortcut: true, start_with_windows: false, start_with_steamvr: false, channel: "stable".into(), channel_chosen: false },
                    true,
                ));
                s.task = Some(working("Unpacking orbiters-desktop.exe", 0.42, false));
            }),
        ),
        (
            "closing",
            Box::new(move |s| {
                s.page = Page::Working;
                s.job = Some(Job::Install(
                    Options { dir: s.dir.clone(), desktop_shortcut: true, start_with_windows: false, start_with_steamvr: false, channel: "stable".into(), channel_chosen: false },
                    true,
                ));
                s.task = Some(working(tr("Closing Orbiters - N4N0…"), 0.8, true));
            }),
        ),
        ("done", Box::new(|s| s.page = Page::Done)),
        (
            "failed",
            Box::new(|s| {
                s.page = Page::Failed;
                s.error = Some(r"C:\Users\you\AppData\Local\Programs\Orbiters - N4N0\orbiters-voice.exe is in use by another program: The process cannot access the file because it is being used by another process. (os error 32): The previous version was put back".into());
                s.job = Some(Job::Update(s.dir.clone()));
            }),
        ),
        (
            "updating",
            Box::new(|s| {
                s.args.mode = Mode::Update;
                s.page = Page::Working;
                s.existing = Some(InstallRecord {
                    version: "0.0.9".into(),
                    ..s.existing.clone().unwrap_or_else(|| InstallRecord {
                        product: orbiters_update::PRODUCT.into(),
                        version: String::new(),
                        channel: "stable".into(),
                        channel_chosen: false,
                        files: Vec::new(),
                        desktop_shortcut: true,
                        start_with_windows: false,
                        start_with_steamvr: false,
                        installed: String::new(),
                        made: Vec::new(),
                        app_cleanup: false,
                    })
                });
                s.job = Some(Job::Update(s.dir.clone()));
                s.task = Some(working(tr("Putting the new version in place…"), 0.86, false));
            }),
        ),
        ("uninstall", Box::new(|s| uninstall_shot(s, false, false, Vec::new()))),
        ("uninstall-measuring", Box::new(|s| {
            uninstall_shot(s, false, false, Vec::new());
            s.measured = None;
        })),
        ("uninstall-personal-confirm", Box::new(|s| uninstall_shot(s, true, false, Vec::new()))),
        ("uninstall-personal-chosen", Box::new(|s| uninstall_shot(s, true, true, Vec::new()))),
        ("uninstall-steamvr-running", Box::new(|s| uninstall_shot(s, false, false, vec![Other::SteamVr, Other::VrChat]))),
        (
            "uninstall-waiting",
            Box::new(|s| {
                uninstall_shot(s, false, false, Vec::new());
                s.page = Page::Working;
                s.job = Some(Job::Uninstall(Some(s.dir.clone()), Choices::SAFE));
                let progress = working(tr("Waiting for SteamVR and VRChat to close…"), 0.06, false);
                progress.waiting(vec!["SteamVR".into(), "VRChat".into()]);
                s.task = Some(progress);
            }),
        ),
        (
            "uninstalling",
            Box::new(|s| {
                uninstall_shot(s, false, false, Vec::new());
                s.page = Page::Working;
                s.job = Some(Job::Uninstall(Some(s.dir.clone()), Choices::SAFE));
                s.task = Some(working(tr("Removing its files…"), 0.52, false));
            }),
        ),
        ("uninstalled", Box::new(|s| {
            uninstall_shot(s, false, false, Vec::new());
            s.page = Page::Uninstalled;
            s.summary = Some(example_summary(false));
        })),
        ("uninstalled-left", Box::new(|s| {
            uninstall_shot(s, false, false, Vec::new());
            s.page = Page::Uninstalled;
            s.summary = Some(example_summary(true));
        })),
        ("uninstall-nothing-left", Box::new(|s| {
            uninstall_shot(s, false, false, Vec::new());
            s.page = Page::Uninstalled;
            s.summary = Some(Summary { nothing_found: true, ..Default::default() });
        })),
        ("uninstall-leftovers", Box::new(|s| {
            uninstall_shot(s, false, false, Vec::new());
            s.existing = None;
            s.leftovers_only = true;
        })),
    ];
    let args = Args { mode: Mode::Install, silent: false, dir: Some(orbiters_update::default_install_dir()), relaunch: true, hidden: false, relocated: false, retry: false, recover: false, from_app: false, at_quit: false, channel: None };
    own_look::take();
    // Each of the mark's animations, as it opens and under the pointer.
    let (w, h) = (BRAND_W, SIZE[1] - TITLE_H);
    let marks = n4n0_logo::Duo::ALL.into_iter().flat_map(|duo| {
        let of = |what: &str, frames, at| (format!("mark-{}-{what}", duo.id()), Box::new(move |s: &mut Setup| s.duo = duo) as Prepare, frames, at);
        [of("opening", 36, None), of("hover", 160, Some(pos2(w * 0.5 + 24.0, TITLE_H + h * 0.4 - 20.0)))]
    });
    let shots = shots.into_iter().map(|(name, prepare)| (name.to_string(), prepare, 160, None)).chain(marks);
    for (name, prepare, frames, pointer) in shots {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut setup = Setup::build(args.clone(), payload, Arc::new(AtomicI32::new(1)));
        setup.existing = None;
        // Nothing of this computer: its running games would stop the background.
        setup.playing_at = f64::INFINITY;
        prepare(&mut setup);
        setup.logo.open();
        let mut image = None;
        for f in 0..frames {
            let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size_for(setup.args.mode).into())), time: Some(f as f64 / 60.0), ..Default::default() };
            input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), focused: Some(true), ..Default::default() });
            input.events.extend(pointer.map(egui::Event::PointerMoved));
            image = gpu.frame(&ctx, input, |ui| setup.draw(ui), f + 1 == frames)?;
        }
        let path = dir.join(format!("{name}.png"));
        save_png(&path, &image.context("the frame gave no picture")?)?; // i18n: not shown (the setup's own screenshot command, for developers)
        println!("{}", path.display());
    }
    Ok(())
}

/// The uninstall page as the screenshots show it: an invented install and person, measured sizes, nothing of this computer.
fn uninstall_shot(s: &mut Setup, confirm_personal: bool, personal: bool, others: Vec<Other>) {
    s.offline = true;
    s.args.mode = Mode::Uninstall;
    s.page = Page::Uninstall;
    s.dir = PathBuf::from(r"C:\Users\Alex\AppData\Local\Programs\Orbiters - N4N0");
    s.existing = Some(InstallRecord {
        product: orbiters_update::PRODUCT.into(),
        version: "0.3.14".into(),
        channel: "stable".into(),
        channel_chosen: false,
        files: Vec::new(),
        desktop_shortcut: true,
        start_with_windows: true,
        start_with_steamvr: true,
        installed: String::new(),
        made: Vec::new(),
        app_cleanup: true,
    });
    s.confirm_personal = confirm_personal;
    s.reveal_question = confirm_personal;
    s.choices.personal = personal;
    s.others = others;
    s.others_at = f64::INFINITY;
    s.measured = Some(Measured {
        sizes: vec![(Part::Settings, 41 << 20), (Part::Caches, 3_400 << 20), (Part::Models, 612 << 20), (Part::Personal, 18_200 << 20)],
        personal: vec![
            (PathBuf::from(r"C:\Users\Alex\Documents\Orbiters\Sessions"), 17_900 << 20),
            (PathBuf::from(r"C:\Users\Alex\Documents\Orbiters\Downloaded pictures"), 300 << 20),
        ],
        kept: vec![Kept {
            what: tr!(
                "A Unity cache, kept: the Library of {project} is a link to it, and removing it would break that project. Use Unity projects' storage in the app to move it back, or delete the project's Library link first.",
                project = EXAMPLE_PROJECT
            ),
            path: Some(PathBuf::from(r"D:\Orbiters\UnityCache\5f0c")),
        }],
    });
}

/// The screenshots' invented project, tool and install folder.
const EXAMPLE_PROJECT: &str = r"D:\Unity\My Avatar"; // i18n: not shown (an invented example)
const CLAUDE_CODE: &str = "Claude Code"; // i18n: not shown (a product's name)
const EXAMPLE_FOLDER: &str = r"C:\Users\Alex\AppData\Local\Programs\Orbiters - N4N0"; // i18n: not shown (an invented example)

/// What an uninstall says it did, for the screenshots (`left`: with something it could not remove).
fn example_summary(left: bool) -> Summary {
    Summary {
        removed: vec![
            tr!("The VRChat bridge's entry in {name}", name = CLAUDE_CODE),
            tr("Its entry in Windows' installed apps").to_string(),
            tr("Its start with Windows").to_string(),
            tr("Its shortcuts").to_string(),
            tr("Its SteamVR driver (tracking smoothing) and its start with SteamVR").to_string(),
            tr!("The program, in {folder}", folder = EXAMPLE_FOLDER),
            tr("Caches").to_string(),
            tr("Downloaded speech models").to_string(),
        ],
        kept: vec![
            Kept { what: tr!("{part}: kept, as you chose.", part = tr("Settings and sign-ins")), path: Some(PathBuf::from(r"C:\Users\Alex\AppData\Roaming\Orbiters\Desktop")) },
            Kept { what: tr!("{part}: kept, as you chose.", part = tr("Your captures and pictures")), path: Some(PathBuf::from(r"C:\Users\Alex\Documents\Orbiters")) },
        ],
        left: if left { vec![r"C:\Users\Alex\AppData\Local\Orbiters\logs\perf.jsonl (in use)".to_string()] } else { Vec::new() },
        log: Some(PathBuf::from(r"C:\Users\Alex\AppData\Local\Temp\Orbiters-N4N0-uninstall-1764748800.log")),
        nothing_found: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub issue 1: the setup crashed as it opened inside Intel's Vulkan driver. Its window loads no Vulkan driver on
    /// Windows unless `WGPU_BACKEND` asks for one, and still prefers the integrated GPU.
    #[test]
    fn the_window_loads_no_vulkan_driver_on_windows() {
        use eframe::wgpu::Backends;
        let setup = gpu_setup(None);
        if cfg!(windows) {
            assert_eq!(setup.instance_descriptor.backends, Backends::DX12);
        }
        assert_eq!(setup.power_preference, eframe::wgpu::PowerPreference::LowPower);
        assert_eq!(gpu_setup(Some(Backends::VULKAN)).instance_descriptor.backends, Backends::VULKAN);
    }

    /// Batch 1261: the mark's opening plays once, from when this window is on screen, and not again on another page.
    #[test]
    fn the_marks_opening_plays_once() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let args = Args { mode: Mode::Install, silent: false, dir: Some(std::env::temp_dir().join("orbiters-no-install-here")), relaunch: true, hidden: false, relocated: false, retry: false, recover: false, from_app: false, at_quit: false, channel: None };
        let mut setup = Setup::build(args, None, Arc::new(AtomicI32::new(1)));
        setup.playing_at = f64::INFINITY;
        setup.logo.open();
        let mut time = 0.0;
        let mut frame = |setup: &mut Setup| {
            time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE.into())), time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| setup.draw(ui));
            output.textures_delta.clear();
            setup.logo.is_playing()
        };
        let frames = (0..240).take_while(|_| frame(&mut setup)).count() as f32 / 60.0;
        assert!((frames - n4n0_logo::Duo::Typed.len()).abs() < 0.06, "{frames}");
        setup.go(Page::Licence, 9.0);
        assert!(!(0..30).any(|_| frame(&mut setup)));
    }

    #[test]
    fn long_folders_are_shortened_in_the_middle() {
        let default = r"C:\Users\Juno\AppData\Local\Programs\Orbiters - N4N0";
        assert_eq!(short_path(default, 64), default);
        let deep = r"C:\Users\Juno\AppData\Local\Temp\claude\H--metaverse-ORBITERS-OrbitersDesktop\c2740cea\scratchpad\e2e\Orbiters - N4N0";
        assert_eq!(short_path(deep, 64), r"C:\Users\Juno\…\e2e\Orbiters - N4N0");
        let long_name = format!(r"D:\{}", "x".repeat(100));
        let short = short_path(&long_name, 64);
        assert_eq!(short.chars().count(), 63);
        assert!(short.starts_with(r"D:\x") && short.contains('…'));
    }

    #[test]
    fn a_folder_is_shortened_by_whole_folders_before_letters() {
        let default = r"C:\Users\Juno\AppData\Local\Programs\Orbiters - N4N0";
        let mut all = shortenings(default);
        assert_eq!(all.next().as_deref(), Some(default));
        let next: Vec<String> = all.take(3).collect();
        assert_eq!(next, [r"C:\Users\Juno\…\Local\Programs\Orbiters - N4N0", r"C:\Users\Juno\…\Programs\Orbiters - N4N0", r"C:\Users\Juno\…\Orbiters - N4N0"]);
        assert_eq!(shortenings(r"D:\Orbiters").nth(1), Some(r"D:\Orbiters".to_string()), "nothing to leave out: letters next");
    }

    /// Batch 1236: nothing was on screen between the setup's window and the app's.
    #[test]
    fn the_setup_stays_until_the_app_it_started_is_on_screen() {
        use Reopened::*;
        assert!(!Starting.lets_go(false, 1.0, || true), "a window seen before the app was started is another's");
        assert!(!Started.lets_go(false, 1.0, || false));
        assert!(Started.lets_go(false, 1.0, || true));
        assert!(Started.lets_go(true, 0.1, || false), "an app started in the tray shows no window");
        assert!(Not.lets_go(false, 0.1, || false), "nothing to wait for");
        for app in [Starting, Started, Not] {
            assert!(app.lets_go(false, APP_WINDOW_WITHIN, || false), "never longer than that");
        }
    }

    #[test]
    fn links_show_their_text() {
        assert_eq!(unlink("listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Nothing"), "listed in THIRD_PARTY_NOTICES.md. Nothing");
        assert_eq!(unlink("no link [here"), "no link [here");
        assert_eq!(unlink("[a](b) and [c](d)"), "a and c");
    }
}
