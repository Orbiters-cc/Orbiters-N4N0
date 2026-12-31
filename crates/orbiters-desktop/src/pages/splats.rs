//! The 3D view of a session's reconstruction: its splats drawn by the same GPU rasteriser that trained them
//! (`orbiters_reconstruct::gpu::Gpu` in render-only mode, on the window's own device), through a paint callback, with
//! the sky map trained with them behind (`sky.png`, where training learnt the sky as a map).
//! It opens on the camera of the keyframe the preview shows; drag to orbit, right-drag to pan, scroll to zoom,
//! WASD/QE to fly, and step through the recorded keyframe views. What the keyframes saw poorly (weakly, rarely, from
//! one side, or from much farther than the view now is) can be faded, blurred or turned to haze, and what lies beyond
//! the reach of the depth frames fogged towards the sky's horizon or cropped; both show as trained again. On the
//! processor's integrated GPU a moving camera draws fewer pixels, then the view is drawn whole once it stops
//! ([`MOVING_PIXELS`]): a million splats at 27 frames a second instead of 19 at 1280×780 on an Intel UHD 770.
//! While the window draws on the graphics card, the splats can draw on the integrated GPU instead, by default while
//! VRChat runs ([`orbiters_core::settings::ViewGpu`], [`super::splat_worker`]); they move between the two GPUs while
//! the view is open, once loaded on the other.
//! Select splats ([`select`]) hides and deletes splats (a leftover avatar, floaters, a menu caught in the capture): they
//! are not drawn here, and leave every file shared or exported from the capture; the PLY stays as trained.
//! Export… ([`super::splat_export`]) saves what the view shows as an SPZ, GLB or PLY file for other tools.

mod edit3d;
pub(crate) mod inside;
pub(super) use inside::framing;
pub(super) mod lit;
mod select;

use orbiters_core::locks::*;
pub use select::{discard_edits, drawn, pictures};
pub(super) use select::redraw_picture;
pub(crate) use edit3d::lens_of;

use super::splat_worker::{Request, Worker};
use super::{Cx, Job};
use crate::gpu::Handles;
use crate::views::{self, View};
use eframe::egui_wgpu::{self, wgpu};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Ui, UiBuilder, Vec2};
use orbiters_core::reconstruction;
use orbiters_core::settings::ViewGpu;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_reconstruct::camera::{normalize, Camera};
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::gpu::{Confidence, ConfidenceMode, DepthOfField, FarField, FarMode, Gpu, Target};
use orbiters_reconstruct::sky::SkyMap;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Variant};
use orbiters_ui::{format, icons, tries};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Behind the splats (encoded sRGB, like the trained colours).
pub(super) const BACKGROUND: [f32; 3] = [0.035, 0.035, 0.043];

/// What the loading thread hands over.
struct Loaded {
    source: Source,
    splats: usize,
    views: Vec<View>,
    /// The recorded view to start from, where the view opens (looking its way at eye height over the ground: the
    /// recorded one itself for a shared capture, whose start view is already that) and how far ahead its subject is.
    start: usize,
    opening: View,
    depth: f32,
    /// Whether the PLY says what the keyframes saw of its splats (what the confidence control needs), and whether any
    /// lies beyond the depth frames' reach (what the far field control needs).
    seen: bool,
    far: bool,
    /// The sky's colour at the horizon (the sky map's band around it, else the sky shell's: orbiters_reconstruct::sky),
    /// else the background's: what fog and haze turn to.
    horizon: [f32; 3],
    /// The splats hidden, deleted and selected, and what draws them ([`select`]); none for a downloaded `.splat`.
    edits: Option<select::Edits>,
    /// The lamps in it ([`lit`]); none for a downloaded `.splat` and a first picture.
    lights: lit::ViewLights,
    /// A first, softer picture of a run still sharpening it (orbiters_core::reconstruction::read_first): looked at only,
    /// and changed for the final one in place once that is there ([`Viewer::follow_first`]).
    first: bool,
    /// What the session's own picture frames ([`views::pictured`]): where the view opens in its window, in the picture's place ([`inside`]).
    pictured: Option<views::Pictured>,
}

impl Loaded {
    /// The marks the splats are drawn with now, and their version (none for a downloaded `.splat`).
    fn marks(&self) -> Option<(u64, Arc<Vec<u8>>)> {
        self.edits.as_ref().map(|e| (e.version, e.drawn.clone()))
    }

    /// What fog and haze turn to in the light it shows in.
    fn horizon(&self) -> [f32; 3] {
        self.lights.now.dimmed(self.horizon)
    }
}

/// Where the splats are drawn.
enum Source {
    /// On the window's device, through the paint callback.
    Window(Arc<Mutex<Renderer>>),
    /// On the processor's integrated GPU, in a thread of its own; the window shows its frames.
    Integrated(Worker),
}

impl Source {
    fn integrated(&self) -> bool {
        matches!(self, Source::Integrated(_))
    }
}

/// Whether the 3D view draws on the integrated GPU now: the window draws on the graphics card of a computer that has
/// both, and the settings ask for it (by default while VRChat runs).
pub fn on_integrated(cx: &Cx<'_>) -> bool {
    let both = cx.gpu.is_some_and(|g| g.adapter.choice && !g.adapter.integrated);
    both && match cx.snap.settings.view_gpu {
        ViewGpu::WhilePlaying => cx.snap.vrchat.running,
        ViewGpu::Always => true,
        ViewGpu::Never => false,
    }
}

/// What the confidence control shows poorly seen splats as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsure {
    Shown,
    Faded,
    Blurred,
    Hazed,
}

/// The renderer and the texture it presents into (shared with the paint callback).
struct Renderer {
    gpu: Gpu,
    target: Option<Presented>,
    last: Option<Camera>,
    /// Why the last view could not be drawn (more splats than the GPU sorts, say): shown instead of an empty view.
    error: Option<String>,
    /// Frames left to ask whether the last one left splats out: it did not wait for the GPU's count, which comes back
    /// a frame or two later ([`Gpu::needs_redraw`]), and such a frame is drawn again.
    checks: u8,
    /// Frames drawn into the target (Edit in 3D puts each new one through its layers).
    drawn: u64,
    /// The auto focus's distance under its probe as last read back, and whether one is on its way.
    focus: Option<f32>,
    probing: bool,
    /// The version of the marks the GPU draws with ([`Loaded::marks`]).
    marks: u64,
    /// Its lights ([`lit`]).
    lamps: lit::Lamps,
}

/// How many frames after a render its count is waited for.
pub(super) const REDRAW_CHECKS: u8 = 4;

/// On the processor's integrated GPU, a moving camera draws at most this many pixels, and the view is drawn whole once
/// it has stood still for [`SHARP_AFTER`] seconds (docs/igpu-experiment.md).
/// A Mac's GPU counts as integrated here too, rightly: a window on its display has about four million pixels, and 510,687
/// splats took about 170 ms a frame at that size on an M3, about 35 ms within these.
const MOVING_PIXELS: u32 = 400_000;
const SHARP_AFTER: f64 = 0.25;

struct Presented {
    /// Told apart from every other target (the window's texture follows the newest: [`inside`]).
    serial: u64,
    size: (u32, u32),
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

/// A name for a new target of splats, unlike every other's.
pub(super) fn next_target() -> u64 {
    static PRESENTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    PRESENTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Orbiting camera: around `pivot`, up is the world's Y.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Orbit {
    pivot: [f32; 3],
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_y: f32,
}

impl Orbit {
    fn from_view(v: &View, depth: f32) -> Self {
        let f = normalize(v.forward);
        let pivot = [v.position[0] + f[0] * depth, v.position[1] + f[1] * depth, v.position[2] + f[2] * depth];
        Self { pivot, yaw: f[0].atan2(f[2]), pitch: f[1].clamp(-1.0, 1.0).asin(), distance: depth, fov_y: views::usable_fov(v.fov_y) }
    }

    fn forward(&self) -> [f32; 3] {
        [self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos()]
    }

    fn camera(&self, width: u32, height: u32) -> Camera {
        let f = self.forward();
        let eye = [self.pivot[0] - f[0] * self.distance, self.pivot[1] - f[1] * self.distance, self.pivot[2] - f[2] * self.distance];
        Camera::look(eye, f, [0.0, 1.0, 0.0], self.fov_y, width, height)
    }
}

pub struct Viewer {
    pub session: PathBuf,
    title: String,
    loading: Option<Job<Result<Loaded, String>>>,
    /// Edit in 3D ([`edit3d`]). Before the splats: dropped first, its lamps are saved when their picture is drawn.
    edit3d: edit3d::State,
    loaded: Option<Loaded>,
    error: Option<String>,
    orbit: Option<Orbit>,
    view: usize,
    unsure: Unsure,
    /// How strongly the control acts, 0 to 1.
    amount: f32,
    far: FarMode,
    /// The far field's distance: fog's thickness, the crop's soft edge (metres).
    far_distance: f32,
    /// The window drawn by the processor's integrated GPU ([`MOVING_PIXELS`]), and when the camera last moved.
    integrated: bool,
    moved: f64,
    /// The window's device, to draw the splats on when they leave the integrated GPU.
    window: (wgpu::Device, wgpu::Queue),
    /// The splats loading on the other GPU (true: the integrated one), and a GPU they could not load on (not tried
    /// again until the other is asked for).
    moving: Option<(bool, Job<Result<Source, String>>)>,
    refused: Option<bool>,
    /// Save this view: the picture of the view being made (and when it was asked, for the shutter's flash), the one
    /// saved, why it could not be, and the photo editor opened on it.
    still: Option<Job<Result<PathBuf, String>>>,
    flashed: f64,
    saved: Option<PathBuf>,
    still_error: Option<String>,
    editor: Option<super::editor::Editor>,
    /// Select splats ([`select`]).
    select: select::State,
    /// Export… ([`super::splat_export`]): the dialog over the view.
    export: Option<super::splat_export::Export>,
    /// While a first picture shows: the final one loading beside it, when it was last looked for, the run as its page
    /// last saw it, and what happened to it ([`Viewer::follow_first`]).
    sharp: Option<Job<Result<Loaded, String>>>,
    /// The final picture loaded, drawn unseen from the same camera until its frames are whole, then put in the first one's place: the
    /// first frames of a new renderer are empty (its ring of frames in flight), and showing them flashed the view to black.
    incoming: Option<(Loaded, f64)>,
    looked: f64,
    run: Option<Run>,
    unfinished: bool,
    /// Frames after a change to the final picture, timed for the log (the change must cost no visible frame).
    swapped: Option<(std::time::Instant, f32, Vec<f32>)>,
    /// Drawn in its capture's window, in the place of the picture ([`inside`]).
    inside: inside::State,
}

/// The run sharpening a first picture, as its page sees it: how far as a whole, and whether it is paused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub progress: f32,
    pub paused: bool,
}

/// Frames drawn unseen from a final picture before it takes a first one's place: what a new renderer's ring of frames in flight needs to show
/// a whole one (two empty frames showed at the change before, batch 1231's frame strip).
const INCOMING_FRAMES: u64 = 3;

/// A paint callback that draws into its own target and shows nothing: the final picture made ready behind the first one.
struct Unseen<T>(T);

impl<T: egui_wgpu::CallbackTrait> egui_wgpu::CallbackTrait for Unseen<T> {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        self.0.prepare(device, queue, screen, encoder, resources)
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, _pass: &mut wgpu::RenderPass<'static>, _resources: &egui_wgpu::CallbackResources) {}
}

/// How often a first picture looks whether its final one is there.
const FOLLOW_EVERY: f64 = 0.5;

/// The long side of a view saved as a picture (at least the view's own size).
const STILL_LONG: f32 = 2560.0;

/// The top bar's controls on the right: Recorded view, and the steps through the recorded views (‹, "View n of m", ›).
pub(crate) const RESET_W: f32 = 132.0;
pub(crate) const STEP_W: f32 = 40.0;
pub(crate) const STEP_LABEL_W: f32 = 112.0;

/// Where the view's controls on the right of its top bar start (Recorded view, the views' steps when there are several,
/// Close), for a bar ending at `right`.
pub(crate) fn view_controls_left(right: f32, views: usize) -> f32 {
    right - 44.0 - 10.0 - RESET_W - if views > 1 { 10.0 + 2.0 * STEP_W + STEP_LABEL_W } else { 0.0 }
}

/// The widest the title chip of a bar (`bar`) may be: half the bar at most, and room left before the view's controls
/// on the right (with `views` recorded views) for `actions` buttons as icons. At least 120.
pub(crate) fn title_room(bar: Rect, views: usize, actions: usize) -> f32 {
    let leave = if actions == 0 { 0.0 } else { actions as f32 * 50.0 + 10.0 };
    (bar.width() * 0.5).min((view_controls_left(bar.right(), views) - bar.left() - leave).max(120.0))
}

/// The row's buttons after the title chip (`title_r`), before the view's controls (`controls`: where they start): the
/// first `shown` of Save this view, Edit in 3D, Select splats, Export… at their `natural` widths, each becoming its
/// 40-point icon from the right while the row would reach the controls. Their rectangles, and which are icons.
pub(crate) fn action_row(title_r: Rect, controls: f32, natural: [f32; 4], shown: usize) -> ([Rect; 4], [bool; 4]) {
    row_of(title_r, controls, natural, std::array::from_fn(|i| i < shown))
}

/// [`action_row`] of `which` of its buttons (the others nowhere).
pub(crate) fn row_of(title_r: Rect, controls: f32, natural: [f32; 4], which: [bool; 4]) -> ([Rect; 4], [bool; 4]) {
    let mut widths = natural;
    let mut icon = [false; 4];
    let end = |widths: &[f32; 4]| title_r.right() + (0..4).filter(|i| which[*i]).map(|i| 10.0 + widths[i]).sum::<f32>();
    for i in (0..4).rev().filter(|i| which[*i]) {
        if end(&widths) + 10.0 <= controls {
            break;
        }
        icon[i] = true;
        widths[i] = 40.0;
    }
    let mut x = title_r.right() + 10.0;
    let rects = std::array::from_fn(|i| {
        if !which[i] {
            return Rect::NOTHING;
        }
        let r = Rect::from_min_size(pos2(x, title_r.top() + 2.0), vec2(widths[i], 40.0));
        x = r.right() + 10.0;
        r
    });
    (rects, icon)
}

/// How tall a shared capture is seen: what Orbiters has of its start view says where it stands and looks, not how wide.
pub(super) const SHARED_FOV_Y: f32 = std::f32::consts::FRAC_PI_3;

/// Where a shared capture's 3D view starts and which way it looks, from the start view Orbiters has of it (`view`, in the
/// website's coordinates).
pub(super) fn shared_start(view: &serde_json::Value) -> ([f32; 3], [f32; 3]) {
    let vector = |key: &str| view.get(key).and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()).filter(|v| v.iter().all(|n| n.is_finite()));
    let flip = |p: [f32; 3]| [p[0], p[1], -p[2]];
    let position = flip(vector("position").unwrap_or([0.0, 1.6, 0.0]));
    let target = flip(vector("target").unwrap_or([0.0, 1.6, -3.0]));
    (position, normalize([target[0] - position[0], target[1] - position[1], target[2] - position[2]]))
}

impl Viewer {
    /// Opens the 3D view of `session`, its splats on the integrated GPU with `integrated` ([`on_integrated`]).
    pub fn open(ctx: &egui::Context, gpu: &Handles, session: &Path, title: String, integrated: bool) -> Self {
        Self::open_source(ctx, gpu, session, title, integrated, None)
    }

    /// Opens the 3D view of `session` directly in Edit in 3D ([`edit3d`]), as soon as its splats are there: a capture's
    /// Edit in its window. Leaving the mode leaves the 3D view open, one step back.
    pub fn open_editing(ctx: &egui::Context, gpu: &Handles, session: &Path, title: String, integrated: bool) -> Self {
        let mut v = Self::open(ctx, gpu, session, title, integrated);
        v.edit3d.enter_once_loaded();
        v
    }

    pub fn open_shared(ctx: &egui::Context, gpu: &Handles, path: &Path, title: String, view: &serde_json::Value, integrated: bool) -> Self {
        let (position, forward) = shared_start(view);
        Self::open_source(ctx, gpu, path, title, integrated, Some(View { position, forward, fov_y: SHARED_FOV_Y, time_ns: None, framed: false }))
    }

    fn open_source(ctx: &egui::Context, gpu: &Handles, session: &Path, title: String, integrated: bool, view: Option<View>) -> Self {
        let window = (gpu.device.clone(), gpu.queue.clone());
        let (w, dir, c) = (window.clone(), session.to_path_buf(), ctx.clone());
        let loading = Job::spawn(ctx, move || load(&dir, &c, w, integrated, view).map_err(|e| format!("{e:#}")));
        Self {
            session: session.to_path_buf(),
            title,
            loading: Some(loading),
            loaded: None,
            error: None,
            orbit: None,
            view: 0,
            unsure: Unsure::Shown,
            amount: 0.75,
            far: FarMode::Shown,
            far_distance: 20.0,
            integrated: gpu.adapter.integrated,
            moved: f64::NEG_INFINITY,
            window,
            moving: None,
            refused: None,
            still: None,
            flashed: f64::NEG_INFINITY,
            saved: None,
            still_error: None,
            editor: None,
            edit3d: edit3d::State::default(),
            select: select::State::default(),
            export: None,
            sharp: None,
            incoming: None,
            looked: f64::NEG_INFINITY,
            run: None,
            unfinished: false,
            swapped: None,
            inside: inside::State::default(),
        }
    }

    /// The run that sharpens what it shows, as the page sees it now (its job, when it is this session's).
    pub fn follow_run(&mut self, snap: &crate::state::Snapshot) {
        self.run = snap.run_of(&self.session).as_ref().map(|j| Run { progress: super::sessions::overall_progress(j), paused: j.paused });
    }

    /// A first picture changes for the final one once that is there, in place: the same camera, the same recorded view, and
    /// no frame without splats (the final one loads beside it on its own thread, as the first one did). A run that ended
    /// without one (stopped, failed) is said so.
    fn follow_first(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if let Some((sharp, since)) = &self.incoming {
            // Whole once three frames were drawn from it (the ring's depth); on the integrated GPU, once one is shown and a moment passed.
            let ready = match &sharp.source {
                Source::Window(renderer) => renderer.locked().drawn >= INCOMING_FRAMES,
                Source::Integrated(worker) => worker.shown().get().is_some_and(|(_, _, frames)| frames >= 1) && now - since > 0.5,
            };
            ctx.request_repaint();
            if !ready {
                return;
            }
            let (sharp, _) = self.incoming.take().expect("incoming");
            let began = std::time::Instant::now();
            if let Some(l) = self.loaded.as_mut() {
                // What the person did stays: where they look from, and which recorded view they stepped to.
                self.view = self.view.min(sharp.views.len().saturating_sub(1));
                *l = sharp;
            }
            let ms = began.elapsed().as_secs_f32() * 1000.0;
            self.swapped = Some((began, ms, Vec::new()));
            return;
        }
        if let Some(job) = self.sharp.as_mut() {
            let Some(result) = job.take() else { return };
            self.sharp = None;
            match result {
                Ok(sharp) if !sharp.first => {
                    self.incoming = Some((sharp, now));
                    ctx.request_repaint();
                }
                Ok(_) => {}
                Err(e) => log_warn!("3D view: the final picture could not be loaded: {e}", e = e), // i18n: not shown (the log)
            }
            return;
        }
        if now - self.looked < FOLLOW_EVERY {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(FOLLOW_EVERY));
            return;
        }
        self.looked = now;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(FOLLOW_EVERY));
        if reconstruction::read_report(&self.session).is_some() {
            let (dir, c, window, integrated) = (self.session.clone(), ctx.clone(), self.window.clone(), self.loaded.as_ref().is_some_and(|l| l.source.integrated()));
            self.sharp = Some(Job::spawn(ctx, move || load(&dir, &c, window, integrated, None).map_err(|e| format!("{e:#}"))));
            self.unfinished = false;
        } else {
            self.unfinished = !self.session.join(reconstruction::FIRST_DIR).is_dir();
        }
    }

    /// The frames after a change to the final picture, for the log: how long the change took on the window's thread, and the
    /// frames that followed.
    fn time_swap(&mut self, ctx: &egui::Context) {
        let Some((at, ms, frames)) = self.swapped.as_mut() else { return };
        frames.push(ctx.input(|i| i.unstable_dt) * 1000.0);
        ctx.request_repaint();
        if frames.len() >= 30 || at.elapsed().as_secs_f32() > 3.0 {
            let worst = frames.iter().copied().fold(0.0f32, f32::max);
            log_info!("3D view: changed to the final picture in {ms:.2} ms on the window's thread; the {n} frames after it took at most {worst:.1} ms ({frames:?})", ms = *ms, n = frames.len(), worst = worst, frames = frames.iter().map(|f| (f * 10.0).round() / 10.0).collect::<Vec<_>>()); // i18n: not shown (the log)
            self.swapped = None;
        }
    }

    pub fn loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// Whether it shows a first picture still sharpening, and where the camera stands (screenshots: the change keeps it).
    pub fn first_and_camera(&self) -> (bool, Option<[f32; 7]>) {
        let camera = self.orbit.as_ref().map(|o| [o.pivot[0], o.pivot[1], o.pivot[2], o.yaw, o.pitch, o.distance, o.fov_y]);
        (self.loaded.as_ref().is_some_and(|l| l.first), camera)
    }

    /// A picture of the view being saved, for as long as the test likes (it never ends).
    #[cfg(test)]
    pub fn hold_for_test(&mut self) {
        self.still = Some(Job::spawn(&egui::Context::default(), || {
            std::thread::sleep(std::time::Duration::from_secs(3600));
            Err(String::new())
        }));
    }

    /// Nothing of the view would be lost if it closed now (batch 1130 O, [`super::sessions::State::let_go_of_unseen_view`]):
    /// no picture of it being saved, neither the photo editor, Export, Edit in 3D nor Select splats open, and no splat edit
    /// that could not be saved (edits are saved as they are made).
    pub fn closes_unseen(&self) -> bool {
        self.still.is_none()
            && self.editor.is_none()
            && self.export.is_none()
            && !self.editing()
            && !self.select.on()
            && self.loaded.as_ref().is_none_or(|l| l.edits.as_ref().is_none_or(|e| !e.unsaved()))
    }

    /// Moves the splats to the integrated GPU or the window's, as `integrated` asks, once loaded there (the view stays
    /// where it is until then).
    fn place(&mut self, ctx: &egui::Context, integrated: bool) {
        if self.refused.is_some_and(|r| r != integrated) {
            self.refused = None;
        }
        if let Some((to, job)) = self.moving.as_mut() {
            let to = *to;
            if let Some(result) = job.take() {
                match result {
                    Ok(source) => {
                        if let Some(l) = self.loaded.as_mut() {
                            l.source = source;
                        }
                    }
                    Err(e) => {
                        log_warn!("3D view: {e}", e = e);
                        self.refused = Some(to);
                    }
                }
                self.moving = None;
            }
            return;
        }
        let Some(l) = self.loaded.as_ref() else { return };
        if l.source.integrated() != integrated && self.refused != Some(integrated) {
            let (dir, window, c, marks) = (self.session.clone(), self.window.clone(), ctx.clone(), l.marks());
            let expected = l.edits.as_ref().map(|e| e.edit.ply);
            let job = Job::spawn(ctx, move || {
                // The PLY the view loaded, or none: marks of one PLY never go onto another.
                let (g, sky) = select::read_again(&dir, expected).map_err(|e| format!("{e:#}"))?;
                // With the marks as they were; newer ones follow with the next frame (their version differs).
                source(&c, window, integrated, &g, sky.as_ref(), marks.as_ref().map(|(v, m)| (*v, m.as_slice()))).map_err(|e| format!("{e:#}"))
            });
            self.moving = Some((integrated, job));
        }
    }

    /// Draws the viewer over `rect`, its splats on the integrated GPU with `integrated` ([`on_integrated`]); returns
    /// false once closed.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, integrated: bool) -> bool {
        let ctx = ui.ctx().clone();
        // The photo editor on the view saved, over the 3D view (which draws nothing meanwhile).
        if let Some(e) = self.editor.as_mut() {
            if e.show(ui, rect) {
                // A copy saved in Edit in 3D of this capture, asked back there.
                if let Some((view, edit)) = e.take_3d().filter(|(v, _)| v.capture == self.session) {
                    self.editor = None;
                    self.edit3d.reopen(view, edit);
                }
                return true;
            }
            self.editor = None;
        }
        self.tend(&ctx, integrated);
        if let Some(open) = edit3d::show(self, ui, rect) {
            return open;
        }
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, theme::ink_950());
        let id = Id::unique(("splat-viewer", &self.session));
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let ppp = ctx.pixels_per_point();
        let (w, h) = (((rect.width() * ppp).round() as u32).max(16), ((rect.height() * ppp).round() as u32).max(16));
        // Select splats: its tools take the left button's drags (the right one orbits then) and its clicks.
        let (selecting, tool_drags) = (self.select.on(), self.select.takes_drags());
        if let (Some(l), Some(orbit)) = (self.loaded.as_ref(), self.orbit.as_mut()) {
            let before = *orbit;
            steer(ui, &resp, orbit, rect, h, tool_drags, true);
            if resp.double_clicked() && !selecting {
                if let Some(v) = l.views.get(self.view) {
                    *orbit = Orbit::from_view(v, l.depth);
                }
            }
            let now = ctx.input(|i| i.time);
            if *orbit != before {
                self.moved = now;
            }
            let (w, h) = if (self.integrated || l.source.integrated()) && now - self.moved < SHARP_AFTER {
                // Drawn whole once it stops.
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(SHARP_AFTER - (now - self.moved)));
                within(w, h, MOVING_PIXELS)
            } else {
                (w, h)
            };
            let camera = orbit.camera(w, h);
            let error = self.draw_splats(&ctx, &p, rect, camera, false);
            if let Some(e) = error {
                widgets::text(&p, rect.center(), Align2::CENTER_CENTER, &Txt::new(tr!("This view could not be drawn: {e}", e = e), 13.0).color(theme::DANGER));
            }
        } else {
            let (text, color) = match &self.error {
                Some(e) => (tr!("The splats could not be shown: {e}", e = e), theme::DANGER),
                None => (tr("Loading the splats…").to_string(), theme::fg_3()),
            };
            widgets::text(&p, rect.center(), Align2::CENTER_CENTER, &Txt::new(text, 13.0).color(color));
        }
        self.select_pointer(ui, &resp, rect, &p);
        self.chrome(ui, rect, false) == Asked::Stay
    }

    /// What lies over the splats when the view has the whole window: its bar (title, counts, what it does, its recorded views, Close), the
    /// hint and how the far and the poorly seen show. `inside`: it is its capture's window's, so that it goes back to its details too.
    pub(crate) fn chrome(&mut self, ui: &mut Ui, rect: Rect, inside: bool) -> Asked {
        let ctx = ui.ctx().clone();
        let p = ui.painter().with_clip_rect(rect);
        // Top bar: title, counts, views, reset, close.
        let whole = Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(rect.width() - 32.0, 44.0));
        let bar = Rect::from_min_max(whole.min, pos2(whole.right() - if inside { 54.0 } else { 0.0 }, whole.bottom()));
        let mut asked = Asked::Stay;
        let chip = |p: &egui::Painter, r: Rect| p.rect_filled(r, theme::radius(r.height() * 0.5), theme::black(0.55));
        // Under the title, its splats (those its edits keep of them).
        let first = self.loaded.as_ref().is_some_and(|l| l.first);
        let sub = match &self.loaded {
            // A first picture says what it is, quietly, where the count of splats goes (batch 1231).
            Some(_) if first => sharpening_line(self.run, self.unfinished),
            Some(l) => match l.edits.as_ref().map(|e| e.hidden() + e.deleted()).filter(|n| *n > 0) {
                Some(removed) => tr!("{kept} of {count} splats", kept = format::integer((l.splats - removed) as f64), count = format::integer(l.splats as f64)),
                None => tr!("{count} splats", count = format::integer(l.splats as f64)),
            },
            None => tr("3D view").into(),
        };
        let sub_t = Txt::new(sub, 11.0).color(if first && !self.unfinished { theme::accent() } else { theme::fg_3() });
        let title_t = Txt::new(&self.title, 14.0).weight(weight::SEMIBOLD);
        let views = self.loaded.as_ref().map_or(0, |l| l.views.len());
        // The row's buttons: Save this view and Edit in 3D, and Select splats and Export… for a capture of this
        // computer (a downloaded `.splat` has no edits).
        let actions = if first { 0 } else if self.loaded.as_ref().is_some_and(|l| l.edits.is_some()) { 4 } else { 2 };
        let title_max = title_room(bar, views, if self.select.on() { 0 } else { actions });
        let title_w = (widgets::text_size(ui, &title_t).x.max(widgets::text_size(ui, &sub_t).x) + 40.0).min(title_max);
        let title_r = Rect::from_min_size(bar.min, vec2(title_w, 44.0));
        chip(&p, title_r);
        widgets::text_truncated(&p, pos2(title_r.left() + 20.0, title_r.center().y - 7.0), Align2::LEFT_CENTER, &title_t, title_w - 40.0);
        widgets::text_truncated(&p, pos2(title_r.left() + 20.0, title_r.center().y + 9.0), Align2::LEFT_CENTER, &sub_t, title_w - 40.0);
        if self.select.on() {
            let controls = view_controls_left(bar.right(), views);
            self.select_bar(ui, &p, title_r, controls);
        } else if !first {
            // A first picture is only looked at: nothing of it is saved, edited, shared or exported (batch 1231).
            self.save_view(ui, &p, rect, title_r, view_controls_left(bar.right(), views), [true, true, actions == 4, actions == 4]);
        }
        self.problem_chip(ui, &p, rect, title_r);
        let close_r = Rect::from_min_size(pos2(bar.right() - 44.0, bar.top()), vec2(44.0, 44.0));
        if inside {
            // In its capture's window: back to its details here, the window's own Close at the end.
            let end = close_r.translate(vec2(54.0, 0.0));
            if IconButton::new(icons::CORNERS_IN, mark("Back to its details")).size(44.0, 18.0).backdrop(theme::black(0.55)).show_at(ui, close_r).clicked() {
                asked = Asked::Back;
            }
            if IconButton::new(icons::X, mark("Close")).size(44.0, 18.0).backdrop(theme::black(0.55)).show_at(ui, end).clicked() {
                asked = Asked::Close;
            }
        } else if IconButton::new(icons::X, mark("Close the 3D view")).size(44.0, 18.0).backdrop(theme::black(0.55)).show_at(ui, close_r).clicked() {
            asked = Asked::Close;
        }
        if let Some(l) = self.loaded.as_ref() {
            let reset_w = RESET_W;
            let reset_r = Rect::from_min_size(pos2(close_r.left() - 10.0 - reset_w, bar.top() + 2.0), vec2(reset_w, 40.0));
            if Button::new(tr("Recorded view")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Glass).width(reset_w).show_at(ui, reset_r).clicked() {
                if let (Some(v), Some(o)) = (l.views.get(self.view), self.orbit.as_mut()) {
                    *o = Orbit::from_view(v, l.depth);
                }
            }
            if l.views.len() > 1 {
                let (step_w, label_w) = (STEP_W, STEP_LABEL_W);
                let next_r = Rect::from_min_size(pos2(reset_r.left() - 10.0 - step_w, bar.top() + 2.0), vec2(step_w, 40.0));
                let label_r = Rect::from_min_size(pos2(next_r.left() - label_w, bar.top() + 2.0), vec2(label_w, 40.0));
                let prev_r = Rect::from_min_size(pos2(label_r.left() - step_w, bar.top() + 2.0), vec2(step_w, 40.0));
                chip(&p, Rect::from_min_max(prev_r.min, next_r.max));
                widgets::text(
                    &p,
                    label_r.center(),
                    Align2::CENTER_CENTER,
                    &Txt::new(tr!("View {n} of {total}", n = self.view + 1, total = l.views.len()), 12.0).color(theme::fg_2()),
                );
                let mut step = 0i64;
                if Button::new("‹").variant(Variant::Ghost).width(step_w).show_at(ui, prev_r).clicked() {
                    step = -1;
                }
                if Button::new("›").variant(Variant::Ghost).width(step_w).show_at(ui, next_r).clicked() {
                    step = 1;
                }
                if step != 0 {
                    self.view = (self.view as i64 + step).rem_euclid(l.views.len() as i64) as usize;
                    if let Some(o) = self.orbit.as_mut() {
                        *o = Orbit::from_view(&l.views[self.view], l.depth);
                    }
                }
            }
            if self.select.on() {
                self.select_controls(ui, &p, rect);
            } else {
                let hint_t = Txt::new(move_hint(), 11.5).color(theme::fg_2());
                let hs = widgets::text_size(ui, &hint_t);
                let hint_r = Rect::from_min_size(pos2(rect.left() + 16.0, rect.bottom() - 16.0 - 30.0), vec2(hs.x + 28.0, 30.0));
                chip(&p, hint_r);
                widgets::text(&p, hint_r.center(), Align2::CENTER_CENTER, &hint_t);
                if l.seen {
                    let far = l.far;
                    self.controls(ui, &p, rect, hint_r, far);
                }
            }
        }
        // Export's dialog over the view (in the tooltip layer, where the gallery draws the view itself).
        let exporting = self.export.is_some();
        if let Some(e) = self.export.as_mut() {
            if !e.show(&ctx) {
                self.export = None;
            }
        }
        // Select splats takes Esc itself (the selection cleared, then the mode left), as Export's dialog does. In its capture's window,
        // that window answers Esc.
        if !inside && !self.select.on() && !exporting && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            asked = Asked::Close;
        }
        asked
    }

    /// Its work each frame, wherever it is drawn: what its jobs came back with, the final picture in the first one's place, the GPU it draws
    /// on, its edits.
    fn tend(&mut self, ctx: &egui::Context, integrated: bool) {
        if let Some(r) = self.still.as_mut().and_then(|j| j.take()) {
            self.still = None;
            match r {
                Ok(path) => {
                    self.saved = Some(path);
                    self.still_error = None;
                }
                Err(e) => self.still_error = Some(e),
            }
        }
        if let Some(job) = self.loading.as_mut() {
            if let Some(result) = job.take() {
                match result {
                    Ok(l) => {
                        self.view = l.start;
                        self.orbit = Some(Orbit::from_view(&l.opening, l.depth));
                        self.loaded = Some(l);
                    }
                    Err(e) => self.error = Some(e),
                }
                self.loading = None;
            }
        }
        if self.loaded.as_ref().is_some_and(|l| l.first) || self.sharp.is_some() || self.incoming.is_some() {
            self.follow_first(ctx);
        }
        self.time_swap(ctx);
        self.place(ctx, integrated);
        self.tend_edits(ctx);
    }

    /// How the view shows poorly seen and far splats now.
    fn shown_as(&self) -> (Confidence, FarField) {
        let mode = match self.unsure {
            Unsure::Shown => None,
            Unsure::Faded => Some(ConfidenceMode::Fade),
            Unsure::Blurred => Some(ConfidenceMode::Blur),
            Unsure::Hazed => Some(ConfidenceMode::Haze),
        };
        let horizon = self.loaded.as_ref().map_or(BACKGROUND, |l| l.horizon());
        (mode.map(|mode| Confidence { amount: self.amount, mode }).unwrap_or_default(), FarField { mode: self.far, distance: self.far_distance, horizon })
    }

    /// The splats seen by `camera`, drawn into their texture and, unless `unseen`, over `rect`; why they could not be.
    fn draw_splats(&mut self, ctx: &egui::Context, p: &egui::Painter, rect: Rect, camera: Camera, unseen: bool) -> Option<String> {
        let (confidence, far) = self.shown_as();
        let l = self.loaded.as_mut()?;
        let (marks, lit) = (l.marks(), l.lights.lit(false));
        // The final picture on its way in: drawn from this camera where nothing shows it, until its frames are whole.
        if let Some((sharp, _)) = self.incoming.as_mut() {
            let sharp_marks = sharp.marks();
            match &mut sharp.source {
                Source::Window(renderer) => {
                    renderer.locked().last = None;
                    let callback = SplatCallback { renderer: renderer.clone(), camera, confidence, far, dof: DepthOfField::default(), probe: None, marks: sharp_marks, lit: sharp.lights.lit(false) };
                    p.add(egui_wgpu::Callback::new_paint_callback(rect, Unseen(callback)));
                }
                Source::Integrated(worker) => {
                    worker.set_lit(sharp.lights.lit(false));
                    worker.ask(Request { camera, confidence, far, dof: DepthOfField::default(), probe: None, marks: worker.marks(), lit: worker.lit() });
                    p.add(egui_wgpu::Callback::new_paint_callback(rect, Unseen(worker.callback())));
                }
            }
        }
        match &mut l.source {
            Source::Window(renderer) => {
                let callback = SplatCallback { renderer: renderer.clone(), camera, confidence, far, dof: DepthOfField::default(), probe: None, marks, lit };
                p.add(if unseen { egui_wgpu::Callback::new_paint_callback(rect, Unseen(callback)) } else { egui_wgpu::Callback::new_paint_callback(rect, callback) });
                let (error, checking) = {
                    let r = renderer.locked();
                    (r.error.clone(), r.checks > 0)
                };
                if checking {
                    ctx.request_repaint();
                }
                error
            }
            Source::Integrated(worker) => {
                // Its thread asks for a repaint with each frame.
                if let Some((version, m)) = marks {
                    worker.set_marks(version, m);
                }
                worker.set_lit(lit);
                worker.ask(Request { camera, confidence, far, dof: DepthOfField::default(), probe: None, marks: worker.marks(), lit: worker.lit() });
                p.add(if unseen { egui_wgpu::Callback::new_paint_callback(rect, Unseen(worker.callback())) } else { egui_wgpu::Callback::new_paint_callback(rect, worker.callback()) });
                worker.error()
            }
        }
    }
}

/// What the view's own controls ask of whatever shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Stay,
    /// Back to its capture's details, in that capture's window.
    Back,
    Close,
}

/// How the view is moved.
fn move_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("Drag or two fingers to orbit · Shift and two fingers to pan · pinch to zoom · WASD and QE to fly · double-click for the recorded view")
    } else {
        tr("Drag to orbit · right-drag to pan · scroll to zoom · WASD and QE to fly · double-click for the recorded view")
    }
}

/// What the title chip says under a first picture's title: that it sharpens and how far, that it waits, or that its run
/// ended without a final one.
fn sharpening_line(run: Option<Run>, unfinished: bool) -> String {
    let percent = |r: Run| format!("{:.0}", (r.progress * 100.0).clamp(0.0, 99.0));
    match run {
        _ if unfinished => tr("Not finished: reconstruct it to see it sharp").to_string(),
        Some(r) if r.paused => tr!("Sharpening paused at {percent}%", percent = percent(r)),
        Some(r) => tr!("Sharpening {percent}% · it updates by itself", percent = percent(r)),
        None => tr("Sharpening · it updates by itself").to_string(),
    }
}

/// A slider beside a segmented control: its value, range, step and how its value reads.
type ChipSlider<'a> = (&'a mut f32, std::ops::RangeInclusive<f32>, f32, &'a dyn Fn(f32) -> String);

/// A labelled segmented control in a chip ending at `right` with its bottom at `bottom`, with a slider after it while
/// `slider` is given; returns the chip.
#[allow(clippy::too_many_arguments)]
fn control_chip<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &egui::Painter,
    id: &str,
    right: f32,
    bottom: f32,
    label: &str,
    value: &mut T,
    options: &[SegOption<'_, T>],
    slider: Option<ChipSlider<'_>>,
) -> Rect {
    let label = Txt::new(label, 12.0).color(theme::fg_3());
    let label_w = widgets::text_size(ui, &label).x;
    // The segmented track's width for these labels (widgets::segmented: small labels, 12 px padding, 4 px inset).
    let seg_w = options.iter().map(|o| widgets::text_size(ui, &Txt::new(o.label, 12.0).weight(weight::MEDIUM)).x + 24.0).sum::<f32>() + 8.0;
    let slider_w = if slider.is_some() { 284.0 + 16.0 } else { 0.0 };
    let (w, h) = (18.0 + label_w + 12.0 + seg_w + slider_w + 6.0, 44.0);
    let r = Rect::from_min_size(pos2(right - w, bottom - h), vec2(w, h));
    p.rect_filled(r, theme::radius(h * 0.5), theme::black(0.55));
    widgets::text(p, pos2(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, &label);
    let seg_r = Rect::from_min_size(pos2(r.left() + 18.0 + label_w + 12.0, r.center().y - 18.0), vec2(seg_w, 36.0));
    let mut seg = ui.new_child(UiBuilder::new().max_rect(seg_r).id_salt(id));
    widgets::segmented(&mut seg, id, value, options, true);
    if let Some((v, range, step, format)) = slider {
        let slider_r = Rect::from_min_size(pos2(seg_r.right() + 16.0, r.center().y - 14.0), vec2(284.0, 28.0));
        let mut s = ui.new_child(UiBuilder::new().max_rect(slider_r).id_salt((id, "amount")));
        widgets::slider(&mut s, (id, "amount"), v, range, step, format);
    }
    r
}

impl Viewer {
    /// The display controls in chips at the bottom right (above the hint where the first does not fit beside it): what
    /// poorly seen splats show as and how strongly, and above it, with `far`, the far field and its distance.
    fn controls(&mut self, ui: &mut Ui, p: &egui::Painter, rect: Rect, hint: Rect, far: bool) {
        let unsure = [
            SegOption::new(Unsure::Shown, tr_ctx("splats", "Show")),
            SegOption::new(Unsure::Faded, tr("Fade")),
            SegOption::new(Unsure::Blurred, tr_ctx("splats", "Blur")),
            SegOption::new(Unsure::Hazed, tr("Haze")),
        ];
        let percent = |v: f32| format!("{:.0} %", v * 100.0);
        let right = rect.right() - 16.0;
        // Beside the hint when the widest chip fits there.
        let widest = 18.0 + 90.0 + 12.0 + 230.0 + 300.0 + 6.0;
        let bottom = if hint.right() + 12.0 + widest <= right { rect.bottom() - 16.0 + 7.0 } else { hint.top() - 10.0 };
        let amount = (self.unsure != Unsure::Shown).then_some((&mut self.amount, 0.0..=1.0, 0.05, &percent as &dyn Fn(f32) -> String));
        let first = control_chip(ui, p, "splat-unsure", right, bottom, tr("Poorly seen"), &mut self.unsure, &unsure, amount);
        if far {
            let options = [SegOption::new(FarMode::Shown, tr_ctx("splats", "Show")), SegOption::new(FarMode::Fog, tr("Fog")), SegOption::new(FarMode::Crop, tr("Crop"))];
            let metres = |v: f32| format!("{v:.0} m");
            let distance = (self.far != FarMode::Shown).then_some((&mut self.far_distance, 5.0..=100.0, 5.0, &metres as &dyn Fn(f32) -> String));
            control_chip(ui, p, "splat-far", right, first.top() - 10.0, tr("Far away"), &mut self.far, &options, distance);
        }
    }
}

/// `w`×`h` scaled down to at most `pixels`, its aspect kept.
fn within(w: u32, h: u32, pixels: u32) -> (u32, u32) {
    let k = (pixels as f64 / (w as f64 * h as f64)).sqrt().min(1.0);
    (((w as f64 * k) as u32).max(16), ((h as f64 * k) as u32).max(16))
}

/// What a frame's two fingers on a Mac's trackpad, or its mouse wheel, ask of the orbit, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Gestures {
    orbit: Vec2,
    pan: Vec2,
    wheel: f32,
}

/// A MacBook has no middle button and a trackpad's two fingers rest on two axes, so there they orbit as a drag does, and
/// with Shift pan as a right-drag does. A pinch zooms, and so do two fingers with Cmd ([`egui::InputState::zoom_delta`]
/// has both, so they do not count here). A wheel still zooms. The glide the system adds after the fingers leave moves
/// nothing: a view moved by hand stops where the hand did.
fn gestures(events: &[egui::Event], height: f32) -> Gestures {
    let mut g = Gestures::default();
    for e in events {
        let egui::Event::MouseWheel { unit, delta, source, modifiers, .. } = e else { continue };
        if modifiers.command {
            continue;
        }
        match source {
            egui::MouseWheelSource::Momentum => {}
            egui::MouseWheelSource::Trackpad if modifiers.shift => g.pan += *delta,
            egui::MouseWheelSource::Trackpad => g.orbit += *delta,
            egui::MouseWheelSource::Wheel | egui::MouseWheelSource::Unknown => {
                g.wheel += delta.y
                    * match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        // What egui scrolls by a line.
                        egui::MouseWheelUnit::Line => 40.0,
                        egui::MouseWheelUnit::Page => height,
                    };
            }
        }
    }
    g
}

/// Mouse and keyboard to the orbit. While a tool takes the left button's drags (`tool`: Select splats' brush, box and
/// sphere), the right button orbits and the middle one pans. On a Mac, its trackpad too ([`gestures`]). `flies`: the keys fly (not while
/// something is typed).
fn steer(ui: &Ui, resp: &egui::Response, orbit: &mut Orbit, rect: Rect, height_px: u32, tool: bool, flies: bool) {
    let ctx = ui.ctx();
    // Its middle drag pans: the wheel button's scrolling (`orbiters_ui::autoscroll`) does not start here.
    orbiters_ui::autoscroll::keep_middle(ctx, resp.rect);
    let delta = resp.drag_delta();
    let (orbits, pans) = if tool {
        (resp.dragged_by(egui::PointerButton::Secondary), resp.dragged_by(egui::PointerButton::Middle))
    } else {
        (resp.dragged_by(egui::PointerButton::Primary), resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle))
    };
    if orbits {
        orbit.yaw += delta.x * 0.006;
        orbit.pitch = (orbit.pitch - delta.y * 0.006).clamp(-1.54, 1.54);
    }
    // World units per point at the pivot, for panning and flying.
    let per_point = orbit.distance * 2.0 * (0.5 * views::usable_fov(orbit.fov_y)).tan() / rect.height().max(1.0);
    let cam = orbit.camera(16, height_px.max(16));
    let (right, up, forward) = (cam.r[0], cam.up(), cam.forward());
    let mut moved = [0f32; 3];
    if pans {
        for k in 0..3 {
            moved[k] += -right[k] * delta.x * per_point + up[k] * delta.y * per_point;
        }
    }
    if resp.hovered() {
        if cfg!(target_os = "macos") {
            let (g, zoom) = ctx.input(|i| (gestures(&i.events, rect.height()), i.zoom_delta()));
            orbit.yaw += g.orbit.x * 0.006;
            orbit.pitch = (orbit.pitch - g.orbit.y * 0.006).clamp(-1.54, 1.54);
            for k in 0..3 {
                moved[k] += -right[k] * g.pan.x * per_point + up[k] * g.pan.y * per_point;
            }
            if g.wheel != 0.0 || zoom != 1.0 {
                orbit.distance = (orbit.distance / zoom.max(0.01) * (-g.wheel * 0.002).exp()).clamp(0.05, 5000.0);
            }
        } else {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                orbit.distance = (orbit.distance * (-scroll * 0.002).exp()).clamp(0.05, 5000.0);
            }
        }
        let (dt, keys) = ctx.input(|i| {
            // Ctrl (Cmd on a Mac) with a key is a shortcut (Ctrl+A selects all splats), not a flight.
            let k = |key| if i.key_down(key) && !i.modifiers.command { 1.0f32 } else { 0.0 };
            let fast = if i.modifiers.shift { 3.0 } else { 1.0 };
            (i.stable_dt.min(0.05) * fast, [k(egui::Key::D) - k(egui::Key::A), k(egui::Key::E) - k(egui::Key::Q), k(egui::Key::W) - k(egui::Key::S)])
        });
        if flies && keys != [0.0; 3] {
            let speed = orbit.distance.max(0.5) * dt;
            for k in 0..3 {
                moved[k] += (right[k] * keys[0] + up[k] * keys[1] + forward[k] * keys[2]) * speed;
            }
            ctx.request_repaint();
        }
    }
    for (p, m) in orbit.pivot.iter_mut().zip(moved) {
        *p += m;
    }
}

impl Viewer {
    /// Save this view beside the title, then what became of it under the bar (Edit, Show in its folder).
    /// `controls`: where what is at the right of the row starts; `which` of the row's buttons it has (Save this view, Edit in 3D, Select splats,
    /// Export…).
    fn save_view(&mut self, ui: &mut Ui, p: &egui::Painter, rect: Rect, title_r: Rect, controls: f32, which: [bool; 4]) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        // The shutter.
        let flash = ((now - self.flashed) / 0.35) as f32;
        if (0.0..1.0).contains(&flash) {
            orbiters_ui::feedback::fill_corners(p, rect, self.inside.corners(), theme::white(0.3 * (1.0 - flash)));
            ctx.request_repaint();
        }
        let Some(l) = self.loaded.as_ref() else { return };
        // Whether its splats can be selected (None for a downloaded `.splat`, false while edits wait to be discarded).
        let selectable = l.edits.as_ref().map(|e| e.problem.is_none());
        // Whether its last save of edits failed (Export waits for Retry, below).
        let unsaved = l.edits.as_ref().is_some_and(|e| e.unsaved());
        let saving = self.still.is_some();
        let save_b = Button::new(if saving { tr("Saving the view…") } else { tr("Save this view") })
            .icon(icons::CAMERA)
            .variant(Variant::Glass)
            .enabled(!saving)
            .hint(tr("Saves the picture of this view in Photos & captures, larger than on screen, to edit or share"))
            .id_salt("splat-save-view");
        let edit_b = Button::new(tr("Edit in 3D"))
            .icon(icons::SLIDERS_HORIZONTAL)
            .variant(Variant::Glass)
            .hint(tr("Edits this view with the photo editor's layers while you keep moving around in 3D"))
            .id_salt("splat-edit-3d");
        let can = selectable.unwrap_or(false);
        let select_b = Button::new(tr("Select splats"))
            .icon(icons::CROSSHAIR)
            .variant(Variant::Glass)
            .enabled(can)
            .hint(if can { tr("Selects splats to hide or delete them (a leftover avatar, floaters): they leave everything shared from this capture") } else { tr("Discard the edits that could not be applied first") })
            .id_salt("splat-select");
        // Export…: what the view shows, as a file for other tools. The file is made from the edits saved beside the PLY:
        // while the last save failed, it would hold splats this view leaves out, so Export waits for Retry (in Select
        // splats) as it waits for edits that could not be applied.
        let ok = can && !unsaved;
        let export_b = Button::new(tr("Export…"))
            .icon(icons::UPLOAD_SIMPLE)
            .variant(Variant::Glass)
            .enabled(ok)
            .hint(if !can {
                tr("Discard the edits that could not be applied first")
            } else if unsaved {
                tr("Its splat edits are not saved: Retry in Select splats first, so that the file leaves out what this view hides")
            } else {
                tr("Saves what this view shows as an SPZ, GLB or PLY file, for a VRChat splat world, Unity, SuperSplat, Cesium or Blender")
            })
            .id_salt("splat-export");
        // One rule for the row (Night PG2-1: only Export… made room, and the others ran under "View n of m" and
        // Recorded view on a narrow window or with a long world name): where the whole row would reach the view's
        // controls on the right (Recorded view, the views' steps when there are several, Close), its buttons become
        // their icons (the label their tooltip), from the right.
        let natural = [save_b.desired_width(ui), edit_b.desired_width(ui), select_b.desired_width(ui), export_b.desired_width(ui)];
        let (rects, icon) = row_of(title_r, controls, natural, which);
        // Its icon alone, dimmed and deaf while it waits as the whole button is.
        let icon_button = |ui: &mut Ui, r: Rect, glyph: &str, label: &'static str, enabled: bool, salt: &str| {
            let mut iu = ui.new_child(UiBuilder::new().max_rect(r).id_salt(salt));
            if !enabled {
                iu.disable();
            }
            IconButton::new(glyph, label).size(40.0, 17.0).backdrop(theme::black(0.55)).id_salt(salt).show_at(&mut iu, r).clicked()
        };
        let save_r = rects[0];
        let save_clicked = if !which[0] { false } else if icon[0] { icon_button(ui, save_r, icons::CAMERA, mark("Save this view"), !saving, "splat-save-view-icon") } else { save_b.show_at(ui, save_r).clicked() };
        if save_clicked && !saving {
            if let Some(orbit) = self.orbit {
                let ppp = ctx.pixels_per_point();
                let (vw, vh) = ((rect.width() * ppp).max(16.0), (rect.height() * ppp).max(16.0));
                let k = (STILL_LONG / vw.max(vh)).max(1.0);
                let camera = orbit.camera((vw * k).round() as u32, (vh * k).round() as u32);
                let mode = match self.unsure {
                    Unsure::Shown => None,
                    Unsure::Faded => Some(ConfidenceMode::Fade),
                    Unsure::Blurred => Some(ConfidenceMode::Blur),
                    Unsure::Hazed => Some(ConfidenceMode::Haze),
                };
                let confidence = mode.map(|mode| Confidence { amount: self.amount, mode }).unwrap_or_default();
                let far = FarField { mode: self.far, distance: self.far_distance, horizon: l.horizon() };
                let (dir, window, drawn) = (self.session.clone(), self.window.clone(), l.drawn());
                self.still = Some(Job::spawn(&ctx, move || still(&dir, window, camera, confidence, far, drawn?).map_err(|e| format!("{e:#}"))));
                self.flashed = now;
                self.saved = None;
                self.still_error = None;
            }
        }
        // Edit in 3D beside it.
        let edit_r = rects[1];
        let edit_clicked = if !which[1] { false } else if icon[1] { icon_button(ui, edit_r, icons::SLIDERS_HORIZONTAL, mark("Edit in 3D"), true, "splat-edit-3d-icon") } else { edit_b.show_at(ui, edit_r).clicked() };
        if edit_clicked {
            self.enter_edit(&ctx, rect);
        }
        // Select splats beside it, for a capture of this computer (a downloaded `.splat` has no edits), and Export….
        if which[2] {
            let select_r = rects[2];
            let select_clicked = if icon[2] { icon_button(ui, select_r, icons::CROSSHAIR, mark("Select splats"), can, "splat-select-icon") } else { select_b.show_at(ui, select_r).clicked() };
            if select_clicked && can {
                self.enter_select(&ctx);
            }
        }
        if which[3] {
            let export_r = rects[3];
            let clicked = if icon[3] { icon_button(ui, export_r, icons::UPLOAD_SIMPLE, mark("Export…"), ok, "splat-export-icon") } else { export_b.show_at(ui, export_r).clicked() };
            if clicked && ok {
                self.export = Some(super::splat_export::Export::open(&ctx, &self.session, &self.title, export_r).order(egui::Order::Tooltip));
            }
        }
        // Saved: where, and Edit right after.
        let (text, tone) = match (&self.saved, &self.still_error) {
            (Some(_), _) => (tr("Saved in Photos & captures"), theme::OK),
            (None, Some(_)) => (tr("This view could not be saved"), theme::DANGER),
            _ => return,
        };
        let t = Txt::new(text, 13.0).color(theme::fg());
        let tw = widgets::text_size(ui, &t).x;
        let saved = self.saved.clone();
        let small = orbiters_ui::widgets::Size::Sm;
        let edit = Button::new(tr("Edit")).icon(icons::SLIDERS_HORIZONTAL).variant(Variant::Primary).size(small).id_salt("splat-saved-edit");
        let folder = Button::new("").icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(small).hint(tr("Show it in its folder")).id_salt("splat-saved-folder");
        let (ew, fw) = (edit.desired_width(ui), folder.desired_width(ui));
        let buttons = if saved.is_some() { 12.0 + ew + 4.0 + fw } else { 0.0 };
        let w = 42.0 + tw + buttons + 8.0 + 30.0 + 8.0;
        let chip_r = Rect::from_center_size(pos2(rect.center().x, title_r.bottom() + 16.0 + 22.0), vec2(w, 44.0));
        p.rect_filled(chip_r, theme::radius(22.0), theme::black(0.72));
        widgets::icon(p, pos2(chip_r.left() + 26.0, chip_r.center().y), if saved.is_some() { icons::CHECK_CIRCLE } else { icons::WARNING }, 16.0, tone);
        let mut x = chip_r.left() + 42.0;
        widgets::text(p, pos2(x, chip_r.center().y), Align2::LEFT_CENTER, &t);
        x += tw + 12.0;
        if let Some(path) = saved {
            if edit.show_at(ui, Rect::from_min_size(pos2(x, chip_r.center().y - 16.0), vec2(ew, 32.0))).clicked() {
                self.editor = Some(super::editor::Editor::open(&ctx, super::editor::Source::picture(path.clone()), self.title.clone()));
            }
            x += ew + 4.0;
            if folder.show_at(ui, Rect::from_min_size(pos2(x, chip_r.center().y - 16.0), vec2(fw, 32.0))).clicked() {
                if let Err(e) = super::editor::files::reveal(&path) {
                    self.still_error = Some(e.to_string());
                }
            }
        }
        let close = Rect::from_center_size(pos2(chip_r.right() - 24.0, chip_r.center().y), vec2(28.0, 28.0));
        if IconButton::new(icons::X, mark("Dismiss")).size(28.0, 14.0).id_salt("splat-saved-dismiss").show_at(ui, close).clicked() {
            self.saved = None;
            self.still_error = None;
        }
        if let Some(e) = &self.still_error {
            widgets::text_truncated(p, pos2(chip_r.center().x, chip_r.bottom() + 14.0), Align2::CENTER_CENTER, &Txt::new(e, 12.0).color(theme::DANGER), rect.width() * 0.6);
        }
    }
}

/// What a picture of the view draws the splats with: the view's marks, for the PLY it loaded.
#[derive(Clone)]
struct Drawn {
    marks: Arc<Vec<u8>>,
    ply: orbiters_reconstruct::edit::Identity,
    /// The lights as the view shows them (none: the capture has none).
    lit: Option<lit::Lit>,
}

impl Loaded {
    /// What a picture of the view draws (none for a downloaded `.splat`), or why none may be made: while edits that
    /// could not be applied wait to be discarded, the view shows the splats as trained, and a picture of it would hold
    /// what they removed.
    fn drawn(&self) -> Result<Option<Drawn>, String> {
        match &self.edits {
            None => Ok(None),
            Some(e) => match &e.problem {
                Some(p) => Err(tr!("No picture of this view until its splat edits are discarded: {problem}", problem = p)),
                None => Ok(Some(Drawn { marks: e.drawn.clone(), ply: e.edit.ply, lit: self.lights.lit(false).filter(|l| !l.lights.changes_nothing()) })),
            },
        }
    }
}

/// `camera`'s view of the splats of `dir` (at the camera's size, as `confidence` and `far` show them, without the
/// splats `drawn` hides or deletes), drawn by a renderer of its own on the window's device, so that the view on screen
/// carries on; saved as a picture of the capture's world ([`super::editor::files::save_view`]).
fn still(dir: &Path, window: (wgpu::Device, wgpu::Queue), camera: Camera, confidence: Confidence, far: FarField, drawn: Option<Drawn>) -> anyhow::Result<PathBuf> {
    let view = shoot(dir, window, camera, confidence, far, &[DepthOfField::default()], drawn)?.pop().expect("one view");
    super::editor::files::save_view(dir, &view)
}

/// `camera`'s view of the splats of `dir` as [`still`] draws it, once for each depth of field of `dofs`: RGBA8,
/// encoded sRGB, opaque. `drawn` holds the marks of the view on screen ([`select::Edits`]): what they hide or delete is
/// not drawn and what they select is not tinted, only on the PLY they were made for ([`select::read_again`]).
fn shoot(
    dir: &Path,
    window: (wgpu::Device, wgpu::Queue),
    camera: Camera,
    confidence: Confidence,
    far: FarField,
    dofs: &[DepthOfField],
    drawn: Option<Drawn>,
) -> anyhow::Result<Vec<orbiters_ui::photo::Rgba8>> {
    let (g, sky) = select::read_again(dir, drawn.as_ref().map(|d| d.ply))?;
    let mut gpu = Gpu::renderer(window.0, window.1);
    gpu.upload(&g);
    let marks = drawn.as_ref().map(|d| d.marks.iter().map(|&m| if m >= 2 { 2 } else { 0 }).collect::<Vec<u8>>());
    if let Some(m) = &marks {
        gpu.set_marks(m);
    }
    if let Some(map) = &sky {
        gpu.set_sky(Some((map.width, &map.rgb)))?;
    }
    drop(g);
    gpu.confidence = confidence;
    gpu.far = far;
    if let Some(lit) = drawn.as_ref().and_then(|d| d.lit.as_ref()) {
        let mut lamps = lit::Lamps::default();
        lamps.follow(&mut gpu, Some(lit), marks.as_deref().map(|m| (0, m)))?;
        return dofs.iter().map(|dof| lit::shoot(&mut gpu, &lamps, &camera, *dof)).collect();
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut out = Vec::with_capacity(dofs.len());
    for dof in dofs {
        gpu.dof = *dof;
        let image = orbiters_reconstruct::train::render(&mut gpu, &camera, BACKGROUND)?;
        let rgba: Vec<u8> = image.iter().flat_map(|p| [byte(p[0]), byte(p[1]), byte(p[2]), 255]).collect();
        out.push(orbiters_ui::photo::Rgba8::new(camera.width, camera.height, rgba));
    }
    Ok(out)
}


/// A 3D capture drawn away from its view (batch 1232: as the window's background, [`super::capture_background`]): its
/// splats as the view shows them (what its edits hide or delete left out) and its sky map, on a renderer of its own on
/// the window's device, with the place its 3D view opens from (the keyframe its preview shows, at eye level), how far
/// ahead what that looks at is, and the views it was captured from, where it looks best.
pub(crate) struct Offline {
    gpu: Gpu,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub opening: View,
    pub depth: f32,
    pub views: Vec<View>,
    /// Which of them it opens on.
    pub start: usize,
    readback: Option<super::splat_worker::Readback>,
}

impl Offline {
    pub(crate) fn open(dir: &Path, window: (wgpu::Device, wgpu::Queue)) -> anyhow::Result<Self> {
        let (mut g, sky, found) = select::read(dir)?;
        if let Some((_, orbiters_reconstruct::edit::Found::Current(edit))) = &found {
            orbiters_reconstruct::edit::apply(&mut g, edit);
        }
        let (views, start) = views::recorded(dir)?;
        let opening = views::eye_level(dir, &g, &views[start]).0;
        let depth = views::depth_ahead(&g, &opening);
        let sky = if found.is_some() {
            lit::bake(dir, &mut g);
            sky.map(|map| lit::sky_of(dir, map))
        } else {
            sky
        };
        let mut gpu = Gpu::renderer(window.0.clone(), window.1.clone());
        gpu.upload(&g);
        if let Some(map) = &sky {
            gpu.set_sky(Some((map.width, &map.rgb)))?;
        }
        Ok(Self { gpu, device: window.0, queue: window.1, opening, depth, views, start, readback: None })
    }

    /// The GPU's milliseconds for `camera`'s view with `dof` (timestamps; none on a device without them): a bench's.
    pub(crate) fn gpu_ms(&mut self, camera: &Camera, dof: DepthOfField) -> anyhow::Result<Option<f64>> {
        if !self.gpu.profile_batches() {
            return Ok(None);
        }
        let _ = self.gpu.take_profile();
        self.draw(camera, dof)?;
        Ok(self.gpu.take_profile().map(|p| p.busy_ms))
    }

    /// `camera`'s view with `dof`: RGBA8, encoded sRGB, opaque.
    pub(crate) fn draw(&mut self, camera: &Camera, dof: DepthOfField) -> anyhow::Result<orbiters_ui::photo::Rgba8> {
        Ok(self.draw_probed(camera, dof, None)?.0)
    }

    /// As [`Offline::draw`], and how far ahead (metres along the look) what is at the pixel `at` is ([`orbiters_reconstruct::dof`]'s auto
    /// focus): the frame is made of bytes on the GPU and read back as they are, so a loop's pictures come as fast as they are drawn.
    pub(crate) fn draw_probed(&mut self, camera: &Camera, dof: DepthOfField, at: Option<[f32; 2]>) -> anyhow::Result<(orbiters_ui::photo::Rgba8, Option<f32>)> {
        self.gpu.dof = dof;
        self.gpu.probe = at;
        let size = (camera.width, camera.height);
        let r = match self.readback.take() {
            Some(r) if r.size == size => r,
            _ => super::splat_worker::Readback::new(&self.device, size.0, size.1),
        };
        let mut found = None;
        let mut tries = 0;
        let frame = loop {
            self.gpu.step(camera, BACKGROUND, Target::None, None)?;
            self.gpu.present(&r.view);
            // The read waits for the GPU: the probe came back with it, and whether the frame had room for all of its splats.
            let frame = r.read(&self.device, &self.queue)?;
            if at.is_some() {
                found = self.gpu.probed().or(found);
            }
            tries += 1;
            if !self.gpu.needs_redraw() || tries == 3 {
                break frame;
            }
        };
        self.readback = Some(r);
        Ok((orbiters_ui::photo::Rgba8::new(size.0, size.1, frame.pixels), found))
    }
}

/// Moves a camera as the 3D view is moved (`resp` over `rect`, `height_px` its height in pixels): its place, its look, and how far ahead what it
/// turns about is. Whether it moved.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fly(ui: &Ui, resp: &egui::Response, rect: Rect, height_px: u32, eye: &mut [f32; 3], yaw: &mut f32, pitch: &mut f32, fov_y: f32, ahead: &mut f32) -> bool {
    let mut orbit = Orbit { pivot: [0.0; 3], yaw: *yaw, pitch: *pitch, distance: *ahead, fov_y };
    let f = orbit.forward();
    orbit.pivot = std::array::from_fn(|i| eye[i] + f[i] * *ahead);
    let before = orbit;
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    steer(ui, resp, &mut orbit, rect, height_px, false, !typing);
    if orbit == before {
        return false;
    }
    let f = orbit.forward();
    *eye = std::array::from_fn(|i| orbit.pivot[i] - f[i] * orbit.distance);
    (*yaw, *pitch, *ahead) = (orbit.yaw, orbit.pitch, orbit.distance);
    true
}

/// A renderer of `g` and its sky map on the integrated GPU (with `integrated`) or the window's device, drawing with
/// `marks` (and their version) from its first frame.
fn source(ctx: &egui::Context, window: (wgpu::Device, wgpu::Queue), integrated: bool, g: &Gaussians, sky: Option<&SkyMap>, marks: Option<(u64, &[u8])>) -> anyhow::Result<Source> {
    let renderer = |device: wgpu::Device, queue: wgpu::Queue| -> anyhow::Result<Gpu> {
        let mut gpu = Gpu::renderer(device, queue);
        gpu.upload(g);
        if let Some((_, m)) = marks {
            gpu.set_marks(m);
        }
        if let Some(map) = sky {
            gpu.set_sky(Some((map.width, &map.rgb)))?;
        }
        Ok(gpu)
    };
    let version = marks.map_or(0, |(v, _)| v);
    if integrated {
        let (device, queue) = crate::gpu::integrated_device()?;
        let gpu = renderer(device.clone(), queue.clone())?;
        return Ok(Source::Integrated(Worker::start(ctx, gpu, device, queue, version)));
    }
    let gpu = renderer(window.0, window.1)?;
    Ok(Source::Window(Arc::new(Mutex::new(Renderer { gpu, target: None, last: None, error: None, checks: 0, drawn: 0, focus: None, probing: false, marks: version, lamps: Default::default() }))))
}

/// Reads the splats, their sky map, their edits and the recorded views, and sets the renderer up on the integrated GPU
/// (with `integrated`, else or when that fails on the window's device).
fn load(dir: &Path, ctx: &egui::Context, window: (wgpu::Device, wgpu::Queue), integrated: bool, view: Option<View>) -> anyhow::Result<Loaded> {
    let (g, sky, found) = select::read(dir)?;
    let shared = view.is_some();
    let (views, start) = if let Some(v) = view { (vec![v], 0) } else { views::recorded(dir)? };
    let edits = found.map(|(identity, found)| select::Edits::new(dir, g.len(), identity, found, window.clone()));
    // The view opens and orbits as it would without what the edits leave out (a removed floater is no subject).
    let kept;
    let shown = match edits.as_ref().filter(|e| !e.edit.removes_nothing()) {
        Some(e) => {
            let mut k = g.clone();
            orbiters_reconstruct::edit::apply(&mut k, &e.edit);
            kept = k;
            &kept
        }
        None => &g,
    };
    let opening = if shared { views[start] } else { views::eye_level(dir, shown, &views[start]).0 };
    // Orbit around what that view looks at.
    let depth = views::depth_ahead(shown, &opening);
    let marks = edits.as_ref().map(|e| (e.version, e.drawn.as_slice()));
    let lights = if edits.is_some() { lit::ViewLights::open(dir, &g, sky.as_ref(), &window.0) } else { Default::default() };
    let source = match integrated.then(|| source(ctx, window.clone(), true, &g, sky.as_ref(), marks)) {
        Some(Ok(s)) => s,
        Some(Err(e)) => {
            log_warn!("3D view on the window's GPU, not the integrated one: {e:#}", e = e);
            source(ctx, window, false, &g, sky.as_ref(), marks)?
        }
        None => source(ctx, window, false, &g, sky.as_ref(), marks)?,
    };
    let seen = g.seen.iter().any(|s| s.weight >= 0.0);
    let far = g.seen.iter().any(|s| s.beyond > 0.0);
    let horizon = sky.as_ref().map(SkyMap::horizon).or_else(|| orbiters_reconstruct::sky::horizon(&g)).unwrap_or(BACKGROUND);
    let first = !shared && edits.is_none() && dir.extension().is_none_or(|e| e != "splat");
    let pictured = (!shared).then(|| views::pictured(dir)).flatten().filter(|p| p.index < views.len());
    Ok(Loaded { source, splats: g.len(), views, start, opening, depth, seen, far, horizon, edits, lights, first, pictured })
}

const BLIT: &str = r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
/// Whether the target encodes to sRGB itself, then the one colour of `fs_mono` (gamma).
@group(0) @binding(2) var<uniform> params: vec4<f32>;

struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> V {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var v: V;
    v.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    v.uv = uv;
    return v;
}

/// The image holds encoded sRGB; an sRGB target encodes again.
fn put(c: vec3<f32>) -> vec4<f32> {
    if (params.x > 0.5) {
        return vec4<f32>(select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045)), 1.0);
    }
    return vec4<f32>(c, 1.0);
}

@fragment
fn fs_main(v: V) -> @location(0) vec4<f32> {
    return put(textureSample(image, image_sampler, v.uv).rgb);
}

/// In Retro's one colour, as the pictures beside it are (`in_mono` of the painter's `mono.wgsl`).
@fragment
fn fs_mono(v: V) -> @location(0) vec4<f32> {
    let c = textureSample(image, image_sampler, v.uv).rgb;
    let light = pow(clamp(dot(c, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0), 0.8);
    let full = params.yzw;
    let low = mix(full * 0.06, full, pow(min(light / 0.55, 1.0), 1.7));
    return put(mix(low, full + (vec3<f32>(1.0) - full) * 0.72, max((light - 0.55) / 0.45, 0.0)));
}
"#;

/// The blit pipeline for the renderer's target (created on first use, kept in its callback resources).
pub(super) struct Blit {
    pipeline: wgpu::RenderPipeline,
    target: orbiters_ui::RenderTarget,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
}

/// [`Blit`]'s of Retro's one colour, made when it is first asked for.
pub(super) struct Mono(wgpu::RenderPipeline);

impl Blit {
    fn new(device: &wgpu::Device, target: orbiters_ui::RenderTarget) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("splat blit"), // i18n: not shown
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pipeline = Self::pipeline(device, &layout, target, "fs_main"); // i18n: not shown
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("splat blit"), // i18n: not shown
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let linear = if target.format.is_srgb() { 1.0f32 } else { 0.0 };
        let params = eframe::egui_wgpu::buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("splat blit"), // i18n: not shown
            contents: bytemuck::cast_slice(&[linear, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self { pipeline, target, layout, sampler, params }
    }

    fn pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, target: orbiters_ui::RenderTarget, entry: &str) -> wgpu::RenderPipeline {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("splat blit"), source: wgpu::ShaderSource::Wgsl(BLIT.into()) }); // i18n: not shown
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("splat blit"), // i18n: not shown
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("splat blit"), // i18n: not shown
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: target.msaa_samples.max(1), mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// Before it draws: the one colour pictures are in now, if they are.
    fn follow(&self, queue: &wgpu::Queue) {
        let Some(mono) = egui_wgpu::mono::now() else { return };
        let [r, g, b] = mono.color.map(|v| f32::from(v) / 255.0);
        let linear = if self.target.format.is_srgb() { 1.0f32 } else { 0.0 };
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&[linear, r, g, b]));
    }

    /// The window's, made on first use, for a frame that draws with it. None where the GPU refused it: the view stays empty until there is one.
    pub(super) fn of<'a>(device: &wgpu::Device, queue: &wgpu::Queue, resources: &'a mut egui_wgpu::CallbackResources) -> Option<&'a Blit> {
        let target = resources.get::<orbiters_ui::RenderTarget>().copied()?;
        let layout = tries::there(device, resources, "3D view", move |d| Blit::new(d, target))?.layout.clone(); // i18n: not shown (the log)
        if egui_wgpu::mono::now().is_some() {
            tries::there(device, resources, "3D view in one colour", move |d| Mono(Self::pipeline(d, &layout, target, "fs_mono"))); // i18n: not shown (the log)
        }
        resources.get::<Blit>().inspect(|b| b.follow(queue))
    }

    /// What draws `view` (an RGBA8 image of encoded sRGB) over the callback's rectangle.
    pub(super) fn bind_group(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("splat blit"), // i18n: not shown
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.params.as_entire_binding() },
            ],
        })
    }

    /// `resources`: those it is in.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources, bind_group: &wgpu::BindGroup) {
        let mono = resources.get::<Mono>().filter(|_| egui_wgpu::mono::now().is_some());
        pass.set_pipeline(mono.map_or(&self.pipeline, |m| &m.0));
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct SplatCallback {
    renderer: Arc<Mutex<Renderer>>,
    camera: Camera,
    confidence: Confidence,
    far: FarField,
    /// Edit in 3D's depth blur, and its auto focus's pixel.
    dof: DepthOfField,
    probe: Option<[f32; 2]>,
    /// The marks to draw with and their version ([`Loaded::marks`]).
    marks: Option<(u64, Arc<Vec<u8>>)>,
    /// The lights to draw with ([`lit`]).
    lit: Option<lit::Lit>,
}

impl egui_wgpu::CallbackTrait for SplatCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(blit) = Blit::of(device, queue, resources) else { return Vec::new() };
        let mut r = self.renderer.locked();
        let size = (self.camera.width, self.camera.height);
        if r.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("splats"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let bind_group = blit.bind_group(device, &view);
            r.target = Some(Presented { serial: next_target(), size, view, bind_group });
            r.last = None;
        }
        let mut changed = r.gpu.confidence != self.confidence || r.gpu.far != self.far || r.gpu.dof != self.dof || r.gpu.probe != self.probe;
        if let Some((version, marks)) = self.marks.as_ref().filter(|(v, _)| *v != r.marks) {
            r.gpu.set_marks(marks);
            r.marks = *version;
            changed = true;
        }
        {
            let Renderer { gpu, lamps, error, .. } = &mut *r;
            match lamps.follow(gpu, self.lit.as_ref(), self.marks.as_ref().map(|(v, m)| (*v, m.as_slice()))) {
                Ok(lit) => changed |= lit,
                Err(e) => *error = Some(format!("{e:#}")),
            }
        }
        r.gpu.confidence = self.confidence;
        r.gpu.far = self.far;
        r.gpu.dof = self.dof;
        r.gpu.probe = self.probe;
        let moved = r.last != Some(self.camera) || changed;
        let left_out = !moved && r.checks > 0 && {
            r.checks -= 1;
            r.gpu.needs_redraw()
        };
        if moved || left_out {
            match r.gpu.step(&self.camera, BACKGROUND, Target::None, None) {
                Ok(_) => {
                    let view = r.target.as_ref().expect("target").view.clone();
                    r.gpu.present(&view);
                    r.lamps.draw(&self.camera, &view);
                    r.error = None;
                    r.checks = REDRAW_CHECKS;
                    r.drawn += 1;
                }
                Err(e) => r.error = Some(format!("{e:#}")),
            }
            r.last = Some(self.camera);
        }
        // The auto focus's probe as it comes back (never waited for).
        if self.probe.is_some() || r.probing {
            if let Some(f) = r.gpu.probed() {
                r.focus = Some(f);
            }
            r.probing = r.gpu.probing();
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let (Some(blit), r) = (resources.get::<Blit>(), self.renderer.locked()) else { return };
        let Some(t) = r.target.as_ref() else { return };
        blit.draw(pass, resources, &t.bind_group);
    }
}

#[cfg(test)]
mod tests {
    use super::{gestures, vec2, Gestures};

    /// Night3, verifier point 7 (PG2-1): the 3D view's top row never runs into the view's controls on the right (with
    /// several recorded views too), whatever the width, the title and the language's labels, as long as its buttons fit
    /// as icons; and a download (two buttons) keeps room for two, not four (a 776-point bar: half of it, 388, where it
    /// had 380).
    #[test]
    fn the_top_row_keeps_clear_of_the_views_controls() {
        use super::{action_row, title_room, view_controls_left};
        use egui::{pos2, Rect};
        let bar_of = |w: f32| Rect::from_min_size(pos2(16.0, 16.0), vec2(w, 44.0));
        assert_eq!(title_room(bar_of(776.0), 1, 2), 388.0, "a download: room for its two buttons only");
        let labels = [[143.0, 118.0, 133.0, 109.0], [196.0, 152.0, 205.0, 121.0]];
        for w in (600..=1700).step_by(25).map(|w| w as f32) {
            for views in [1, 3] {
                for actions in [2, 4] {
                    for title in [80.0f32, 200.0, 400.0, 700.0] {
                        for natural in labels {
                            let bar = bar_of(w);
                            let controls = view_controls_left(bar.right(), views);
                            let title_r = Rect::from_min_size(bar.min, vec2(title.min(title_room(bar, views, actions)), 44.0));
                            let (rects, icon) = action_row(title_r, controls, natural, actions);
                            let fits_as_icons = title_r.right() + actions as f32 * 50.0 + 10.0 <= controls;
                            let last = rects[actions - 1];
                            if fits_as_icons {
                                assert!(last.right() + 10.0 <= controls + 0.01, "{w} {views} {actions} {title}: {last:?} reaches {controls}");
                            }
                            for i in 1..actions {
                                assert!(rects[i].left() >= rects[i - 1].right() + 9.99, "{w}: buttons {i} and {} overlap", i - 1);
                                assert!(!icon[i - 1] || icon[i], "icons come from the right");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn two_fingers_orbit_and_with_shift_pan_while_a_wheel_zooms() {
        let wheel = |unit, delta, source, modifiers| egui::Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, source, modifiers };
        let (point, line) = (egui::MouseWheelUnit::Point, egui::MouseWheelUnit::Line);
        let (shift, cmd, none) = (egui::Modifiers::SHIFT, egui::Modifiers::COMMAND, egui::Modifiers::NONE);
        let g = gestures(&[wheel(point, vec2(3.0, 4.0), egui::MouseWheelSource::Trackpad, none), wheel(point, vec2(1.0, 1.0), egui::MouseWheelSource::Trackpad, none)], 800.0);
        assert_eq!(g, Gestures { orbit: vec2(4.0, 5.0), ..Default::default() });
        let g = gestures(&[wheel(point, vec2(3.0, 4.0), egui::MouseWheelSource::Trackpad, shift)], 800.0);
        assert_eq!(g, Gestures { pan: vec2(3.0, 4.0), ..Default::default() });
        // A wheel zooms, by what egui scrolls a line.
        let g = gestures(&[wheel(line, vec2(0.0, 2.0), egui::MouseWheelSource::Wheel, none)], 800.0);
        assert_eq!(g, Gestures { wheel: 80.0, ..Default::default() });
        // The glide after the fingers leave moves nothing, and Cmd with two fingers is egui's zoom, not a move.
        assert_eq!(gestures(&[wheel(point, vec2(9.0, 9.0), egui::MouseWheelSource::Momentum, none)], 800.0), Gestures::default());
        assert_eq!(gestures(&[wheel(point, vec2(9.0, 9.0), egui::MouseWheelSource::Trackpad, cmd)], 800.0), Gestures::default());
    }

    /// Batch 1231: a first picture says that it sharpens and how far, that it waits while its run is paused, and, once its run
    /// ended without a final one, that it is not finished; never 100 % while it is not the final one.
    #[test]
    fn a_first_picture_says_how_its_sharpening_goes() {
        use super::{sharpening_line, Run};
        assert_eq!(sharpening_line(Some(Run { progress: 0.42, paused: false }), false), "Sharpening 42% · it updates by itself");
        assert_eq!(sharpening_line(Some(Run { progress: 0.999, paused: false }), false), "Sharpening 99% · it updates by itself");
        assert_eq!(sharpening_line(Some(Run { progress: 0.5, paused: true }), false), "Sharpening paused at 50%");
        assert_eq!(sharpening_line(None, false), "Sharpening · it updates by itself");
        assert_eq!(sharpening_line(Some(Run { progress: 0.5, paused: false }), true), "Not finished: reconstruct it to see it sharp");
    }

    #[test]
    fn a_moving_view_on_the_integrated_gpu_keeps_its_aspect_within_its_pixels() {
        assert_eq!(super::within(640, 390, 400_000), (640, 390), "small enough already");
        let (w, h) = super::within(2560, 1400, 400_000);
        assert!(w * h <= 400_000, "{w}x{h}");
        assert!((w as f32 / h as f32 - 2560.0 / 1400.0).abs() < 0.01, "{w}x{h}");
    }
}
