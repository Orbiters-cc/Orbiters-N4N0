//! A 3D capture as the window's background (batch 1232, B6): the step between its "Set as background" and the background.
//! It asks for a depth blur or none (gaussian, or a lens of a shape, and its strength) and for the camera: still, or moving
//! slowly around the views it was captured from, where it looks best (a few degrees either way of the view its 3D view
//! opens on, no further than its keyframes went on either side: never its holes nor its back). A picture of the result
//! shows as it is chosen.
//!
//! How it is drawn behind the pages: never as a live 3D view. A live view keeps the capture's splats in the graphics
//! card's memory for as long as it is the background and draws them every frame the window moves (the numbers are in
//! docs/appearance.md: on an integrated GPU one picture of a capture at the window's size takes longer than a frame of
//! VRChat). The step makes it once instead: a still picture, or a loop of [`SECONDS`] seconds at [`FPS`] pictures a second
//! encoded as an MP4 video, kept in Orbiters' backgrounds folder like any picture or video chosen there. Behind the pages it
//! is then the custom background of before (B2 to B4): a picture, or a video decoded by the system only while the window is
//! in front and in use, at rest with the window, and still while a game runs unless "Moves" says otherwise; the filter and
//! blur of Appearance apply to it. The capture can be moved or deleted after: its picture or loop stays.

use super::splats::{lens_of, Offline};
use super::Cx;
use egui::{pos2, vec2, Align2, Color32, Id, Order, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::tr;
use orbiters_reconstruct::dof::{DepthOfField, APERTURE_MAX};
use orbiters_ui::photo::blur::Aperture;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

/// The loop: this many seconds, this many pictures a second (a video background plays at most 30).
pub const SECONDS: u32 = 16;
pub const FPS: u32 = 24;
/// The loop's and the still's size at most (a 1080p screen's; the window covers it).
pub const LONGEST: u32 = 1920;
/// The swing either way of the opening view, degrees: at least, at most.
pub const MIN_SWING: f32 = 1.5;
pub const MAX_SWING: f32 = 7.0;

/// What the step asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub depth: bool,
    /// The lens's shape; none for gaussian.
    pub shape: Option<Aperture>,
    /// 0 to 1: the depth blur's aperture.
    pub strength: f32,
    pub moves: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self { depth: true, shape: None, strength: 0.5, moves: cfg!(windows) }
    }
}

/// How far the camera swings either way of the opening view (radians), from the keyframes' bearings off it seen from what
/// it looks at (radians, left negative): within the nearer side's reach, so it stays where the capture was seen from,
/// between [`MIN_SWING`] and [`MAX_SWING`] degrees.
pub fn swing(bearings: &[f32]) -> f32 {
    let left = bearings.iter().copied().filter(|b| *b < 0.0).map(f32::abs).fold(0.0, f32::max);
    let right = bearings.iter().copied().filter(|b| *b > 0.0).fold(0.0, f32::max);
    (0.8 * left.min(right)).clamp(MIN_SWING.to_radians(), MAX_SWING.to_radians())
}

/// The keyframes' bearings off the opening view around what it looks at (radians, wrapped to ±π; only those within 60°
/// and at a third to three times its distance: another room's are no guide).
fn bearings(o: &Offline) -> Vec<f32> {
    let pivot = o.pivot();
    let yaw = |p: [f32; 3]| (pivot[0] - p[0]).atan2(pivot[2] - p[2]);
    let base = yaw(o.opening.position);
    o.keyframes
        .iter()
        .filter(|k| {
            let d = ((k[0] - pivot[0]).powi(2) + (k[2] - pivot[2]).powi(2)).sqrt();
            d > o.depth / 3.0 && d < o.depth * 3.0
        })
        .map(|k| {
            let b = yaw(*k) - base;
            (b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
        })
        .filter(|b| b.abs() < 60f32.to_radians())
        .collect()
}

/// Where the camera is at `t` (0 to 1, the loop's share): `swing` either way along a sine (the loop meets itself), a
/// little higher and lower twice as often, and up to 1.5 % farther, never nearer (nearer shows the splats larger than they
/// were seen). (yaw, pitch, away.)
pub fn pose(t: f32, swing: f32) -> (f32, f32, f32) {
    let a = std::f32::consts::TAU * t;
    (swing * a.sin(), 0.2 * swing * (2.0 * a).sin(), 1.0 + 0.0075 * (1.0 - a.cos()))
}

/// The depth blur of `plan` focused on what the camera looks at, `away` times its distance.
fn dof_of(plan: &Plan, o: &Offline, away: f32) -> DepthOfField {
    if !plan.depth || plan.strength <= 0.0 {
        return DepthOfField::default();
    }
    DepthOfField { aperture: plan.strength.clamp(0.0, 1.0) * APERTURE_MAX, focus: o.depth * away, near: 1.0, far: 1.0, show_plane: false, lens: lens_of(plan.shape) }
}

/// The background's size for a window `size` (physical pixels): its shape, at most [`LONGEST`] long, even.
pub fn size_for(size: egui::Vec2) -> (u32, u32) {
    let (w, h) = (size.x.max(64.0), size.y.max(64.0));
    let k = (LONGEST as f32 / w.max(h)).min(1.0);
    let even = |v: f32| ((v * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// `n` pictures of the camera's loop at even times, `size` (screenshots: the film strip of its move).
pub fn film(o: &mut Offline, plan: &Plan, (w, h): (u32, u32), n: u32) -> anyhow::Result<Vec<orbiters_ui::photo::Rgba8>> {
    let swing = swing(&bearings(o));
    (0..n)
        .map(|i| {
            let (yaw, pitch, away) = pose(i as f32 / n as f32, swing);
            o.draw(&o.camera(yaw, pitch, away, w, h), dof_of(plan, o, away))
        })
        .collect()
}

/// The median time of a picture of the loop at `size` over `n` along it: drawn and read back (milliseconds on this
/// computer's clock), and the GPU's own (timestamps, on a device that has them): what a live 3D background would cost each
/// frame (screenshots, docs/appearance.md).
pub fn picture_ms(o: &mut Offline, plan: &Plan, (w, h): (u32, u32), n: u32) -> anyhow::Result<(f32, Option<f32>)> {
    let swing = swing(&bearings(o));
    o.draw(&o.camera(0.0, 0.0, 1.0, w, h), dof_of(plan, o, 1.0))?;
    let (mut wall, mut gpu) = (Vec::with_capacity(n as usize), Vec::with_capacity(n as usize));
    for i in 0..n {
        let (yaw, pitch, away) = pose(i as f32 / n as f32, swing);
        let camera = o.camera(yaw, pitch, away, w, h);
        let at = std::time::Instant::now();
        o.draw(&camera, dof_of(plan, o, away))?;
        wall.push(at.elapsed().as_secs_f32() * 1000.0);
        if let Some(ms) = o.gpu_ms(&camera, dof_of(plan, o, away))? {
            gpu.push(ms as f32);
        }
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    Ok((median(&mut wall).unwrap_or(0.0), median(&mut gpu)))
}

/// What the step's thread is asked.
enum Ask {
    /// A picture of the opening view with this plan, this size.
    Preview(Plan, (u32, u32)),
    /// The background: kept, its name.
    Make(Plan, (u32, u32)),
}

/// The thread that holds the capture's renderer for the step: pictures as asked, then the background.
struct Worker {
    tx: mpsc::Sender<Ask>,
    /// The capture read and on the GPU, or why not.
    ready: Arc<Mutex<Option<Result<(), String>>>>,
    /// The newest preview, and the plan it shows.
    shown: Arc<Mutex<Option<(Plan, egui::ColorImage)>>>,
    /// The background made: its kept name, or why not.
    made: Arc<Mutex<Option<Result<String, String>>>>,
    /// Pictures of the loop drawn, of how many.
    done: Arc<AtomicU32>,
    total: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl Worker {
    fn start(ctx: &egui::Context, dir: PathBuf, window: (eframe::egui_wgpu::wgpu::Device, eframe::egui_wgpu::wgpu::Queue)) -> Self {
        let (tx, rx) = mpsc::channel::<Ask>();
        let w = Self {
            tx,
            ready: Arc::default(),
            shown: Arc::default(),
            made: Arc::default(),
            done: Arc::default(),
            total: Arc::default(),
            cancel: Arc::default(),
        };
        let (ready, shown, made, done, total, cancel) = (w.ready.clone(), w.shown.clone(), w.made.clone(), w.done.clone(), w.total.clone(), w.cancel.clone());
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("capture-background".into()) // i18n: not shown
            .spawn(move || {
                let working = super::Working::begin();
                let mut offline = match Offline::open(&dir, window) {
                    Ok(o) => {
                        *ready.lock().unwrap() = Some(Ok(()));
                        o
                    }
                    Err(e) => {
                        *ready.lock().unwrap() = Some(Err(e.to_string()));
                        ctx.request_repaint();
                        return;
                    }
                };
                ctx.request_repaint();
                let swing = swing(&bearings(&offline));
                while let Ok(mut ask) = rx.recv() {
                    // Only the newest preview: those asked meanwhile are not drawn.
                    while let Ok(next) = rx.try_recv() {
                        if matches!(ask, Ask::Make(..)) {
                            break;
                        }
                        ask = next;
                    }
                    match ask {
                        Ask::Preview(plan, (w, h)) => {
                            let camera = offline.camera(0.0, 0.0, 1.0, w, h);
                            if let Ok(img) = offline.draw(&camera, dof_of(&plan, &offline, 1.0)) {
                                *shown.lock().unwrap() = Some((plan, egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.pixels)));
                            }
                        }
                        Ask::Make(plan, size) => {
                            let result = make(&mut offline, plan, size, swing, &done, &total, &cancel);
                            *made.lock().unwrap() = Some(result.map_err(|e| e.to_string()));
                        }
                    }
                    ctx.request_repaint();
                }
                drop(working);
            })
            .ok();
        w
    }
}

/// The background of `plan`: a still picture, or the loop drawn picture by picture and encoded; kept in the backgrounds
/// folder (its name). Says how long it took in the log.
fn make(o: &mut Offline, plan: Plan, (w, h): (u32, u32), swing: f32, done: &AtomicU32, total: &AtomicU32, cancel: &AtomicBool) -> anyhow::Result<String> {
    let dir = orbiters_core::paths::backgrounds_dir();
    std::fs::create_dir_all(&dir)?;
    let started = std::time::Instant::now();
    if !plan.moves || !cfg!(windows) {
        total.store(1, Ordering::Relaxed);
        let img = o.draw(&o.camera(0.0, 0.0, 1.0, w, h), dof_of(&plan, o, 1.0))?;
        let part = dir.join(format!(".capture-{}.png", std::process::id()));
        image::RgbaImage::from_raw(img.width, img.height, img.pixels).ok_or_else(|| anyhow::anyhow!("picture"))?.save(&part)?; // i18n: not shown
        done.store(1, Ordering::Relaxed);
        let kept = crate::wallpaper_picture::keep(&part).map_err(|e| anyhow::anyhow!("{e}"));
        let _ = std::fs::remove_file(&part);
        log_info!("capture background: a still {w}x{h} in {:.2} s", started.elapsed().as_secs_f32());
        return kept;
    }
    loop_video(o, plan, (w, h), swing, &dir, done, total, cancel, started)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn loop_video(
    o: &mut Offline,
    plan: Plan,
    (w, h): (u32, u32),
    swing: f32,
    dir: &Path,
    done: &AtomicU32,
    total: &AtomicU32,
    cancel: &AtomicBool,
    started: std::time::Instant,
) -> anyhow::Result<String> {
    use orbiters_video::encoder::{EncoderConfig, MfEncoder};
    let frames = SECONDS * FPS;
    total.store(frames, Ordering::Relaxed);
    let part = dir.join(format!(".capture-{}.mp4", std::process::id()));
    // About 0.12 bits a pixel a picture: a soft, slow picture needs no more (16 s at 1080p is some 15 MB).
    let bitrate = ((w * h * FPS) as f32 * 0.12) as u32;
    let mut encoder = MfEncoder::open(EncoderConfig { path: part.clone(), out_width: w, out_height: h, fps: FPS, bitrate_bps: bitrate.max(1_000_000), with_audio: false, fragmented: false }, None)?;
    let crop = orbiters_core::video::CropRect { x: 0, y: 0, width: w, height: h };
    let each = 10_000_000 / FPS as i64;
    let mut drawing = std::time::Duration::ZERO;
    for i in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            drop(encoder);
            let _ = std::fs::remove_file(&part);
            anyhow::bail!("{}", tr("Stopped."));
        }
        let (yaw, pitch, away) = pose(i as f32 / frames as f32, swing);
        let at = std::time::Instant::now();
        let img = o.draw(&o.camera(yaw, pitch, away, w, h), dof_of(&plan, o, away))?;
        drawing += at.elapsed();
        encoder.write_rgba_frame(&img.pixels, w, h, w as usize * 4, false, crop, i as i64 * each, each)?;
        done.store(i + 1, Ordering::Relaxed);
    }
    encoder.finalize()?;
    let kept = crate::wallpaper_picture::keep_video(&part).map_err(|e| anyhow::anyhow!("{e}"));
    let _ = std::fs::remove_file(&part);
    log_info!(
        "capture background: {frames} pictures {w}x{h} in {:.1} s, {:.1} ms a picture drawn",
        started.elapsed().as_secs_f32(),
        drawing.as_secs_f32() * 1000.0 / frames as f32
    );
    kept
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
fn loop_video(_: &mut Offline, _: Plan, _: (u32, u32), _: f32, _: &Path, _: &AtomicU32, _: &AtomicU32, _: &AtomicBool, _: std::time::Instant) -> anyhow::Result<String> {
    anyhow::bail!("{}", tr("A moving background is made on Windows only."))
}

/// The step, while open.
struct Step {
    dir: PathBuf,
    title: String,
    plan: Plan,
    worker: Option<Worker>,
    /// The preview shown and the plan it shows; the plan last asked.
    texture: Option<(Plan, egui::TextureHandle)>,
    asked: Option<Plan>,
    making: bool,
    error: Option<String>,
}

static STEP: Mutex<Option<Step>> = Mutex::new(None);

/// Opens the step for the 3D capture in `dir` (its title for the step's head).
pub fn open(ctx: &egui::Context, dir: PathBuf, title: String) {
    if let Ok(mut s) = STEP.lock() {
        *s = Some(Step { dir, title, plan: Plan::default(), worker: None, texture: None, asked: None, making: false, error: None });
    }
    ctx.request_repaint();
}

/// Whether the step is open.
pub fn is_open() -> bool {
    STEP.lock().map(|s| s.is_some()).unwrap_or(false)
}

/// Screenshots: the step's plan as given.
pub fn stage(plan: Plan) {
    if let Ok(mut s) = STEP.lock() {
        if let Some(step) = s.as_mut() {
            step.plan = plan;
        }
    }
}

/// Screenshots and tests: whether its preview shows the plan it has.
pub fn previewed() -> bool {
    STEP.lock().map(|s| s.as_ref().is_some_and(|st| st.texture.as_ref().is_some_and(|(p, _)| *p == st.plan))).unwrap_or(false)
}

/// The step over the window, while it is open: the app calls it every frame.
pub fn show(ctx: &egui::Context, cx: &mut Cx) {
    let Ok(mut guard) = STEP.lock() else { return };
    let Some(step) = guard.as_mut() else { return };
    let Some(gpu) = cx.gpu else {
        *guard = None;
        return;
    };
    let viewport = ctx.content_rect();
    let ppp = ctx.pixels_per_point();
    let worker = step.worker.get_or_insert_with(|| Worker::start(ctx, step.dir.clone(), (gpu.device.clone(), gpu.queue.clone())));
    let ready = worker.ready.lock().unwrap().clone();
    if let Some(Err(e)) = &ready {
        step.error = Some(e.clone());
    }
    // The newest preview in, and the next asked once the one before is in.
    let shown = worker.shown.lock().unwrap().take();
    if let Some((plan, image)) = shown {
        step.texture = Some((plan, ctx.load_texture("orbiters-capture-background", image, egui::TextureOptions::LINEAR))); // i18n: not shown
    }
    let preview_w = (viewport.width() * 0.4).clamp(260.0, 520.0);
    let shape = size_for(viewport.size() * ppp);
    let preview_size = {
        let k = (preview_w * ppp) / shape.0 as f32;
        (((shape.0 as f32 * k) as u32).max(2), ((shape.1 as f32 * k) as u32).max(2))
    };
    if matches!(ready, Some(Ok(()))) && step.asked != Some(step.plan) && !step.making {
        let _ = worker.tx.send(Ask::Preview(step.plan, preview_size));
        step.asked = Some(step.plan);
    }
    // The background made: it is the window's now.
    let made = worker.made.lock().unwrap().take();
    if let Some(result) = made {
        step.making = false;
        match result {
            Ok(name) => {
                super::set_background::kept(ctx, name);
                *guard = None;
                return;
            }
            Err(e) => step.error = Some(e),
        }
    }
    let progress = (worker.done.load(Ordering::Relaxed), worker.total.load(Ordering::Relaxed));
    let mut close = false;
    let mut go = false;
    orbiters_ui::front::area(ctx, Id::unique("capture-background-step"), Order::Foreground, true).fixed_pos(viewport.min).show(ctx, |ui| {
        ui.set_min_size(viewport.size());
        let scrim = ui.interact(viewport, Id::unique("capture-background-scrim"), Sense::click());
        ui.painter().rect_filled(viewport, 0.0, Color32::from_black_alpha(180));
        let column = 330.0;
        let panel_w = (preview_w + column + 3.0 * 22.0).min(viewport.width() - 24.0);
        let preview_h = preview_w * shape.1 as f32 / shape.0 as f32;
        let panel_h = (preview_h + 170.0).max(470.0).min(viewport.height() - 24.0);
        let panel = Rect::from_center_size(viewport.center(), vec2(panel_w, panel_h));
        if (scrim.clicked() && ctx.pointer_interact_pos().is_some_and(|p| !panel.contains(p)) && !step.making) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !step.making {
            close = true;
        }
        widgets::panel(ui.painter(), panel, 18.0);
        let inner = panel.shrink(22.0);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, inner.left_top(), Align2::LEFT_TOP, &Txt::new(tr("Set as background"), 17.0).weight(weight::SEMIBOLD).color(theme::fg()), inner.width());
        widgets::text_truncated(&p, inner.left_top() + vec2(0.0, 26.0), Align2::LEFT_TOP, &Txt::new(&step.title, 12.5).color(theme::fg_3()), inner.width());
        // The picture of it, as chosen.
        let art = Rect::from_min_size(inner.left_top() + vec2(0.0, 56.0), vec2(preview_w, preview_h));
        p.rect_filled(art, theme::radius(12.0), theme::ink_950());
        match &step.texture {
            Some((_, t)) => {
                p.image(t.id(), art, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if step.texture.as_ref().is_some_and(|(shown, _)| *shown != step.plan) {
                    orbiters_ui::feedback::spinner(&p, art.right_top() + vec2(-18.0, 18.0), 7.0, 2.0, theme::fg_2());
                }
            }
            None if step.error.is_none() => orbiters_ui::feedback::spinner(&p, art.center(), 10.0, 2.2, theme::fg_3()),
            None => {}
        }
        let caption = if step.plan.moves { tr("It moves slowly around the views it was captured from, where it looks best.") } else { tr("Its picture from the view its 3D view opens on.") };
        let job = Txt::new(caption, 12.0).color(theme::fg_3()).line_height(17.0).job(preview_w);
        let g = p.layout_job(job);
        p.galley(art.left_bottom() + vec2(0.0, 10.0), g, theme::fg_3());

        // The choices, beside it: one column, no scroll.
        let col = Rect::from_min_max(pos2(art.right() + 22.0, art.top()), pos2(inner.right(), inner.bottom() - 52.0));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(col).id_salt("capture-background-choices"));
        cu.add_enabled_ui(!step.making, |ui| choices(ui, &mut step.plan, col.width()));

        // Below: how far it got, why not, and the two buttons.
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 36.0), inner.max);
        if step.making {
            let k = if progress.1 > 0 { progress.0 as f32 / progress.1 as f32 } else { 0.0 };
            let bar = Rect::from_min_size(pos2(foot.left(), foot.center().y - 3.0), vec2(preview_w, 6.0));
            p.rect_filled(bar, theme::radius(3.0), theme::white(0.08));
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * k, 6.0)), theme::radius(3.0), theme::accent());
            let label = if step.plan.moves { orbiters_i18n::tr!("Making its loop… {percent} %", percent = format!("{:.0}", k * 100.0)) } else { tr("Making its picture…").to_string() };
            widgets::text_truncated(&p, bar.left_top() - vec2(0.0, 6.0), Align2::LEFT_BOTTOM, &Txt::new(label, 12.0).color(theme::fg_2()), preview_w);
        } else if let Some(e) = &step.error {
            widgets::text_truncated(&p, pos2(foot.left(), foot.center().y), Align2::LEFT_CENTER, &Txt::new(e, 12.0).color(theme::DANGER), preview_w);
        }
        let mut bu = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("capture-background-buttons").layout(egui::Layout::right_to_left(egui::Align::Center)));
        let can = matches!(ready, Some(Ok(()))) && !step.making;
        if Button::new(tr("Set as background")).variant(Variant::Primary).size(Size::Sm).enabled(can).id_salt("capture-background-go").show(&mut bu).clicked() && can {
            go = true;
        }
        bu.add_space(8.0);
        let cancel = if step.making { tr("Stop") } else { tr("Cancel") };
        if Button::new(cancel).variant(Variant::Ghost).size(Size::Sm).id_salt("capture-background-cancel").show(&mut bu).clicked() {
            if step.making {
                worker.cancel.store(true, Ordering::Relaxed);
            } else {
                close = true;
            }
        }
    });
    if go {
        step.error = None;
        step.making = true;
        worker.cancel.store(false, Ordering::Relaxed);
        worker.done.store(0, Ordering::Relaxed);
        let _ = worker.tx.send(Ask::Make(step.plan, shape));
    }
    if close {
        *guard = None;
    }
}

/// The step's choices, one under the other in `width`: the camera, the depth blur, its kind, its lens's shape, its strength.
fn choices(ui: &mut Ui, plan: &mut Plan, width: f32) {
    let label = |ui: &mut Ui, text: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(text, 13.0).weight(weight::MEDIUM).color(theme::fg()), width);
    };
    if cfg!(windows) {
        label(ui, tr("Camera"));
        let options = [SegOption::new(true, tr("Moves slowly")), SegOption::new(false, tr("Still"))];
        widgets::segmented(ui, "capture-background-camera", &mut plan.moves, &options, true);
        ui.add_space(14.0);
    }
    ui.horizontal(|ui| {
        ui.set_width(width);
        let (r, _) = ui.allocate_exact_size(vec2(width - 56.0, 28.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Depth blur"), 13.0).weight(weight::MEDIUM).color(theme::fg()), r.width());
        widgets::toggle(ui, "capture-background-depth", &mut plan.depth);
    });
    if plan.depth {
        ui.add_space(8.0);
        let mut shaped = plan.shape.is_some();
        let options = [SegOption::new(false, tr("Gaussian")), SegOption::new(true, tr("Lens"))];
        if widgets::segmented(ui, "capture-background-lens", &mut shaped, &options, true) {
            plan.shape = shaped.then_some(Aperture::Round);
        }
        if let Some(shape) = plan.shape {
            ui.add_space(8.0);
            if let Some(picked) = super::appearance::shape_row(ui, "capture-background-shape", shape, width) {
                plan.shape = Some(picked);
            }
        }
        ui.add_space(6.0);
        label(ui, tr("Blur strength"));
        let mut percent = plan.strength * 100.0;
        if widgets::slider(ui, "capture-background-strength", &mut percent, 5.0..=100.0, 1.0, |v| format!("{v:.0} %")) {
            plan.strength = percent / 100.0;
        }
        ui.add_space(4.0);
        let job = Txt::new(tr("What it looks at stays sharp; nearer and farther soften."), 12.0).color(theme::fg_3()).line_height(17.0).job(width);
        let g = ui.painter().layout_job(job);
        let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
        ui.painter().galley(r.min, g, theme::fg_3());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The camera stays where the capture was seen from: its swing within the nearer side's keyframes, at least a little
    /// and at most MAX_SWING; the loop meets itself and never goes nearer.
    #[test]
    fn the_camera_moves_within_the_views_it_was_captured_from_and_loops() {
        let deg = |d: f32| d.to_radians();
        assert!((swing(&[deg(-20.0), deg(-5.0), deg(18.0)]) - deg(MAX_SWING)).abs() < 1e-5, "wide: at most");
        assert!((swing(&[deg(-3.0), deg(4.0)]) - deg(2.4)).abs() < 1e-4, "within the nearer side's reach");
        assert!((swing(&[deg(10.0), deg(14.0)]) - deg(MIN_SWING)).abs() < 1e-5, "seen from one side: barely");
        assert!((swing(&[]) - deg(MIN_SWING)).abs() < 1e-5, "one view (a 3D picture): barely");
        let s = deg(5.0);
        let (y0, p0, a0) = pose(0.0, s);
        let (y1, p1, a1) = pose(1.0, s);
        assert!((y0 - y1).abs() < 1e-5 && (p0 - p1).abs() < 1e-5 && (a0 - a1).abs() < 1e-5, "the loop meets itself");
        assert_eq!((y0, p0, a0), (0.0, 0.0, 1.0), "it starts on the opening view");
        for i in 0..100 {
            let (yaw, pitch, away) = pose(i as f32 / 100.0, s);
            assert!(yaw.abs() <= s + 1e-6 && pitch.abs() <= 0.2 * s + 1e-6);
            assert!((1.0..=1.016).contains(&away), "never nearer: {away}");
        }
    }

    /// The loop's size: the window's shape, at most 1920 long, even (an H.264 video's sides are).
    #[test]
    fn the_background_is_made_at_the_windows_shape() {
        assert_eq!(size_for(vec2(1280.0, 820.0)), (1280, 820));
        let (w, h) = size_for(vec2(3840.0, 2160.0));
        assert_eq!((w, h), (1920, 1080));
        let (w, h) = size_for(vec2(1001.0, 667.0));
        assert!(w % 2 == 0 && h % 2 == 0 && w == 1002);
    }
}
