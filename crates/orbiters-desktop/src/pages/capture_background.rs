//! A 3D capture as the window's background (batch 1232, B6; its stops, batch 1233, rows 27 and 28): the step between its "Set as background"
//! and the background. Its picture there is the capture itself, from any of the views it was captured from (the slider goes through them all) or
//! from a point of view of the person's own (moved as in the 3D view). A click in it focuses there. For a background that moves, each view kept
//! and each point clicked is a **stop** of one list: put in the order wanted, removed, and gone through slowly in a loop ([`path`]), which plays
//! in the step before it is made. Without a stop the camera swings a few degrees around the view it is on. A depth blur or none (gaussian, or a
//! lens of a shape, and its strength), and a still picture instead, as before.
//!
//! How it is drawn behind the pages: never as a live 3D view. A live view keeps the capture's splats in the graphics
//! card's memory for as long as it is the background and draws them every frame the window moves (the numbers are in
//! docs/appearance.md: on an integrated GPU one picture of a capture at the window's size takes longer than a frame of
//! VRChat). The step makes it once instead: a still picture, or a loop at [`FPS`] pictures a second
//! encoded as an MP4 video, kept in Orbiters' backgrounds folder like any picture or video chosen there. Behind the pages it
//! is then the custom background of before (B2 to B4): a picture, or a video decoded by the system only while the window is
//! in front and in use, at rest with the window, and still while a game runs unless "Moves" says otherwise; the filter and
//! blur of Appearance apply to it. The capture can be moved or deleted after: its picture or loop stays.

pub mod path;

use orbiters_core::locks::*;
use super::splats::{lens_of, Offline};
use super::Cx;
use egui::{pos2, vec2, Align2, Color32, Id, Order, Pos2, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{mark, tr};
use orbiters_reconstruct::camera::Camera;
use orbiters_reconstruct::dof::{DepthOfField, APERTURE_MAX};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::photo::blur::Aperture;
use orbiters_ui::photo::Rgba8;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{icons, paint};
use path::{Path as Way, Pose, Stop};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

/// The loop's pictures a second (a video background plays at most 30).
pub const FPS: u32 = 24;
/// The loop's and the still's size at most (a 1080p screen's; the window covers it).
pub const LONGEST: u32 = 1920;
/// The swing either way of the opening view, degrees: at least, at most.
pub const MIN_SWING: f32 = 1.5;
pub const MAX_SWING: f32 = 7.0;

/// What the step asks of the picture.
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
        Self { depth: true, shape: None, strength: 0.5, moves: can_move() }
    }
}

/// Whether a background that moves can be made here: where Orbiters has an encoder for its video (Windows, and a Mac whose
/// graphics chip encodes H.264).
pub fn can_move() -> bool {
    orbiters_video::can_record()
}

/// How far the camera swings either way of the opening view (radians), from the keyframes' bearings off it seen from what
/// it looks at (radians, left negative): within the nearer side's reach, so it stays where the capture was seen from,
/// between [`MIN_SWING`] and [`MAX_SWING`] degrees.
pub fn swing(bearings: &[f32]) -> f32 {
    let left = bearings.iter().copied().filter(|b| *b < 0.0).map(f32::abs).fold(0.0, f32::max);
    let right = bearings.iter().copied().filter(|b| *b > 0.0).fold(0.0, f32::max);
    (0.8 * left.min(right)).clamp(MIN_SWING.to_radians(), MAX_SWING.to_radians())
}

/// The recorded places' bearings off `pose`'s around what it has in focus (radians, wrapped to ±π; only those within 60°
/// and at a third to three times its distance: another room's are no guide).
fn bearings(pose: &Pose, recorded: &[[f32; 3]]) -> Vec<f32> {
    let f = path::forward(pose.yaw, pose.pitch);
    let ahead = pose.focus.min(path::AROUND);
    let pivot: [f32; 3] = std::array::from_fn(|i| pose.eye[i] + f[i] * ahead);
    let yaw = |p: [f32; 3]| (pivot[0] - p[0]).atan2(pivot[2] - p[2]);
    let base = yaw(pose.eye);
    recorded
        .iter()
        .filter(|k| {
            let d = ((k[0] - pivot[0]).powi(2) + (k[2] - pivot[2]).powi(2)).sqrt();
            d > ahead / 3.0 && d < ahead * 3.0
        })
        .map(|k| {
            let b = yaw(*k) - base;
            (b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
        })
        .filter(|b| b.abs() < 60f32.to_radians())
        .collect()
}

/// Around one stop, where the camera is at `t` (0 to 1, the loop's share): `swing` either way along a sine (the loop meets itself), a
/// little higher and lower twice as often, and up to 1.5 % farther, never nearer (nearer shows the splats larger than they
/// were seen). (yaw, pitch, away.)
pub fn pose(t: f32, swing: f32) -> (f32, f32, f32) {
    let a = std::f32::consts::TAU * t;
    (swing * a.sin(), 0.2 * swing * (2.0 * a).sin(), 1.0 + 0.0075 * (1.0 - a.cos()))
}

/// The way through `stops`, over the places the capture was `recorded` from.
fn way(stops: &[Stop], recorded: &[[f32; 3]]) -> Way {
    let swing = stops.first().map_or(0.0, |s| swing(&bearings(&s.aimed(), recorded)));
    Way::new(stops, recorded, swing)
}

/// The camera that takes `pose`'s picture.
fn camera(pose: &Pose, (w, h): (u32, u32)) -> Camera {
    Camera::look(pose.eye, path::forward(pose.yaw, pose.pitch), [0.0, 1.0, 0.0], pose.fov_y, w, h)
}

/// `stop` as it is looked from: straight ahead, not turned to its point in focus, which is sharp.
fn looked(stop: &Stop) -> Pose {
    let f = path::forward(stop.yaw, stop.pitch);
    let focus = stop.point.map_or(stop.focus, |p| (0..3).map(|i| (p[i] - stop.eye[i]) * f[i]).sum::<f32>().max(0.05));
    Pose { eye: stop.eye, yaw: stop.yaw, pitch: stop.pitch, fov_y: stop.fov_y, focus }
}

/// Where `point` is in `pose`'s picture (0 to 1 across and down), when it is ahead.
fn seen_at(pose: &Pose, shape: f32, point: [f32; 3]) -> Option<Pos2> {
    let c = camera(pose, ((1000.0 * shape) as u32, 1000));
    let v: [f32; 3] = std::array::from_fn(|i| (0..3).map(|k| c.r[i][k] * point[k]).sum::<f32>() + c.t[i]);
    (v[2] > 0.05).then(|| pos2((c.fx * v[0] / v[2] + c.cx) / c.width as f32, (c.fy * v[1] / v[2] + c.cy) / c.height as f32))
}

/// The point `depth` metres ahead under `at` (0 to 1 across and down) of `pose`'s picture.
fn point_at(pose: &Pose, shape: f32, at: Pos2, depth: f32) -> [f32; 3] {
    let c = camera(pose, ((1000.0 * shape) as u32, 1000));
    let v = [(at.x * c.width as f32 - c.cx) / c.fx * depth, (at.y * c.height as f32 - c.cy) / c.fy * depth, depth];
    std::array::from_fn(|k| pose.eye[k] + (0..3).map(|i| c.r[i][k] * v[i]).sum::<f32>())
}

/// The depth blur of `plan`, sharp `focus` metres ahead.
fn dof_of(plan: &Plan, focus: f32) -> DepthOfField {
    if !plan.depth || plan.strength <= 0.0 {
        return DepthOfField::default();
    }
    DepthOfField { aperture: plan.strength.clamp(0.0, 1.0) * APERTURE_MAX, focus, near: 1.0, far: 1.0, show_plane: false, lens: lens_of(plan.shape) }
}

/// The background's size for a window `size` (physical pixels): its shape, at most [`LONGEST`] long, even.
pub fn size_for(size: egui::Vec2) -> (u32, u32) {
    let (w, h) = (size.x.max(64.0), size.y.max(64.0));
    let k = (LONGEST as f32 / w.max(h)).min(1.0);
    let even = |v: f32| ((v * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// The view the step opens on, as a stop.
fn opening(o: &Offline) -> Stop {
    let f = o.opening.forward;
    Stop { eye: o.opening.position, yaw: f[0].atan2(f[2]), pitch: f[1].clamp(-1.0, 1.0).asin(), fov_y: crate::views::usable_fov(o.opening.fov_y), focus: o.depth, point: None }
}

fn recorded(o: &Offline) -> Vec<[f32; 3]> {
    o.views.iter().map(|v| v.position).collect()
}

/// `n` pictures of the loop through `stops` (none: around the opening view) at even times, `size` (screenshots: the film strip of its move).
pub fn film(o: &mut Offline, plan: &Plan, stops: &[Stop], size: (u32, u32), n: u32) -> anyhow::Result<Vec<Rgba8>> {
    let alone = [opening(o)];
    let way = way(if stops.is_empty() { &alone } else { stops }, &recorded(o));
    (0..n).filter_map(|i| way.at(i as f32 / n as f32 * way.seconds())).map(|p| o.draw(&camera(&p, size), dof_of(plan, p.focus))).collect()
}

/// The median time of a picture of the loop at `size` over `n` along it: drawn and read back (milliseconds on this
/// computer's clock), and the GPU's own (timestamps, on a device that has them): what a live 3D background would cost each
/// frame (screenshots, docs/appearance.md).
pub fn picture_ms(o: &mut Offline, plan: &Plan, size: (u32, u32), n: u32) -> anyhow::Result<(f32, Option<f32>)> {
    let way = way(&[opening(o)], &recorded(o));
    let first = looked(&opening(o));
    o.draw(&camera(&first, size), dof_of(plan, first.focus))?;
    let (mut wall, mut gpu) = (Vec::with_capacity(n as usize), Vec::with_capacity(n as usize));
    for p in (0..n).filter_map(|i| way.at(i as f32 / n as f32 * way.seconds())) {
        let (camera, dof) = (camera(&p, size), dof_of(plan, p.focus));
        let at = std::time::Instant::now();
        o.draw(&camera, dof)?;
        wall.push(at.elapsed().as_secs_f32() * 1000.0);
        if let Some(ms) = o.gpu_ms(&camera, dof)? {
            gpu.push(ms as f32);
        }
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    Ok((median(&mut wall).unwrap_or(0.0), median(&mut gpu)))
}

/// A picture the step shows: from where, of what plan; `auto`: focused on what is in its middle, found as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    pose: Pose,
    auto: bool,
    plan: Plan,
}

impl Look {
    /// The same picture (one focused by itself is the same whatever its focus was thought to be).
    fn same(&self, other: &Look) -> bool {
        let focus = if self.auto && other.auto { other.pose.focus } else { self.pose.focus };
        Look { pose: Pose { focus, ..self.pose }, ..*self } == *other
    }
}

/// What the step's thread is asked.
enum Ask {
    /// The picture of the step, this size.
    View(Look, (u32, u32)),
    /// A stop's own small picture.
    Small(u64, Stop, Plan, (u32, u32)),
    /// How far ahead what is at a pixel of a picture is (its number tells the answer).
    Under(u64, Look, (u32, u32), [f32; 2]),
    /// How long a picture of the background takes to draw at this size.
    Time(Plan, (u32, u32)),
    /// The background: kept, its name.
    Make(Plan, Vec<Stop>, (u32, u32)),
}

/// What the capture is seen from, known once it is read.
#[derive(Clone)]
struct Seen {
    opening: Stop,
    start: usize,
    views: Arc<Vec<Stop>>,
    recorded: Arc<Vec<[f32; 3]>>,
}

/// What the thread has made, for the step to take.
#[derive(Default)]
struct Given {
    /// The capture read and on the GPU, or why not.
    ready: Option<Result<Seen, String>>,
    /// The newest picture, and the look it shows (its focus as found).
    shown: Option<(Look, egui::ColorImage)>,
    small: Vec<(u64, Stop, Plan, egui::ColorImage)>,
    under: Option<(u64, Option<f32>)>,
    /// Milliseconds a picture of the background takes to draw.
    each: Option<f32>,
    /// The background made: its kept name, or why not.
    made: Option<Result<String, String>>,
}

/// The thread that holds the capture's renderer for the step: pictures as asked, then the background.
struct Worker {
    tx: mpsc::Sender<Ask>,
    given: Arc<Mutex<Given>>,
    /// Pictures of the loop drawn, of how many.
    done: Arc<AtomicU32>,
    total: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

fn image_of(img: Rgba8) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.pixels)
}

/// Draws `look`; one focused by itself is drawn again when what is in its middle turns out to be elsewhere than thought. The look with its focus.
fn draw_look(o: &mut Offline, mut look: Look, size: (u32, u32)) -> anyhow::Result<(Look, Rgba8)> {
    let middle = look.auto.then_some([0.5 * size.0 as f32, 0.5 * size.1 as f32]);
    let (img, found) = o.draw_probed(&camera(&look.pose, size), dof_of(&look.plan, look.pose.focus), middle)?;
    let Some(found) = found.filter(|f| (1.0 / f - 1.0 / look.pose.focus).abs() > 0.02) else { return Ok((look, img)) };
    look.pose.focus = found;
    Ok((look, if look.plan.depth { o.draw(&camera(&look.pose, size), dof_of(&look.plan, found))? } else { img }))
}

/// The one to answer first of what was asked: the background, then what is under a click, then the newest picture (those asked before it are not
/// drawn), then the rest in their order.
fn next_of(asked: &mut Vec<Ask>) -> Option<Ask> {
    if let Some(newest) = asked.iter().rposition(|a| matches!(a, Ask::View(..))) {
        let mut i = 0;
        asked.retain(|a| {
            i += 1;
            i - 1 == newest || !matches!(a, Ask::View(..))
        });
    }
    let rank = |a: &Ask| match a {
        Ask::Make(..) => 0,
        Ask::Under(..) => 1,
        Ask::View(..) => 2,
        Ask::Small(..) => 3,
        Ask::Time(..) => 4,
    };
    let i = (0..asked.len()).min_by_key(|i| rank(&asked[*i]))?;
    Some(asked.remove(i))
}

impl Worker {
    fn start(ctx: &egui::Context, dir: PathBuf, window: (eframe::egui_wgpu::wgpu::Device, eframe::egui_wgpu::wgpu::Queue)) -> Self {
        let (tx, rx) = mpsc::channel::<Ask>();
        let w = Self { tx, given: Arc::default(), done: Arc::default(), total: Arc::default(), cancel: Arc::default() };
        let (given, done, total, cancel) = (w.given.clone(), w.done.clone(), w.total.clone(), w.cancel.clone());
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("capture-background".into()) // i18n: not shown
            .spawn(move || {
                let _working = super::Working::begin();
                let mut offline = match Offline::open(&dir, window) {
                    Ok(o) => o,
                    Err(e) => {
                        given.locked().ready = Some(Err(e.to_string()));
                        ctx.request_repaint();
                        return;
                    }
                };
                let recorded = Arc::new(recorded(&offline));
                let opening = opening(&offline);
                let views = offline.views.iter().map(|v| {
                    let f = v.forward;
                    Stop { eye: v.position, yaw: f[0].atan2(f[2]), pitch: f[1].clamp(-1.0, 1.0).asin(), fov_y: opening.fov_y, focus: opening.focus, point: None }
                });
                given.locked().ready = Some(Ok(Seen { opening, start: offline.start, views: Arc::new(views.collect()), recorded: recorded.clone() }));
                ctx.request_repaint();
                let mut asked = Vec::new();
                loop {
                    if asked.is_empty() {
                        match rx.recv() {
                            Ok(a) => asked.push(a),
                            Err(_) => return,
                        }
                    }
                    loop {
                        match rx.try_recv() {
                            Ok(a) => asked.push(a),
                            Err(mpsc::TryRecvError::Empty) => break,
                            // The step is gone.
                            Err(mpsc::TryRecvError::Disconnected) => return,
                        }
                    }
                    match next_of(&mut asked) {
                        Some(Ask::View(look, size)) => {
                            if let Ok((look, img)) = draw_look(&mut offline, look, size) {
                                given.locked().shown = Some((look, image_of(img)));
                            }
                        }
                        Some(Ask::Small(id, stop, plan, size)) => {
                            let pose = stop.aimed();
                            if let Ok(img) = offline.draw(&camera(&pose, size), dof_of(&plan, pose.focus)) {
                                given.locked().small.push((id, stop, plan, image_of(img)));
                            }
                        }
                        Some(Ask::Under(number, look, size, at)) => {
                            let found = offline.draw_probed(&camera(&look.pose, size), dof_of(&look.plan, look.pose.focus), Some(at)).ok().and_then(|(_, f)| f);
                            given.locked().under = Some((number, found));
                        }
                        Some(Ask::Time(plan, size)) => {
                            // The first at a size makes its buffers: the second is a picture's time.
                            let pose = looked(&opening);
                            let one = |o: &mut Offline| {
                                let at = std::time::Instant::now();
                                o.draw(&camera(&pose, size), dof_of(&plan, pose.focus)).ok().map(|_| at.elapsed().as_secs_f32() * 1000.0)
                            };
                            let _ = one(&mut offline);
                            given.locked().each = one(&mut offline);
                        }
                        Some(Ask::Make(plan, stops, size)) => {
                            let result = make(&mut offline, plan, &stops, &recorded, size, &done, &total, &cancel);
                            given.locked().made = Some(result.map_err(|e| e.to_string()));
                        }
                        None => {}
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        w
    }

    fn ask(&self, a: Ask) {
        let _ = self.tx.send(a);
    }
}

/// The background of `plan` from `stops` (one at least): a still picture of the first, or the loop drawn picture by picture and encoded; kept in
/// the backgrounds folder (its name). Says how long it took in the log.
#[allow(clippy::too_many_arguments)]
fn make(o: &mut Offline, plan: Plan, stops: &[Stop], recorded: &[[f32; 3]], (w, h): (u32, u32), done: &AtomicU32, total: &AtomicU32, cancel: &AtomicBool) -> anyhow::Result<String> {
    let dir = orbiters_core::paths::backgrounds_dir();
    std::fs::create_dir_all(&dir)?;
    let started = std::time::Instant::now();
    if !plan.moves || !can_move() {
        total.store(1, Ordering::Relaxed);
        let stop = stops.first().copied().unwrap_or_else(|| opening(o));
        let pose = looked(&stop);
        let img = o.draw(&camera(&pose, (w, h)), dof_of(&plan, pose.focus))?;
        let part = dir.join(format!(".capture-{}.png", std::process::id()));
        image::RgbaImage::from_raw(img.width, img.height, img.pixels).ok_or_else(|| anyhow::anyhow!("picture"))?.save(&part)?; // i18n: not shown
        done.store(1, Ordering::Relaxed);
        let kept = crate::wallpaper_picture::keep(&part).map_err(|e| anyhow::anyhow!("{e}"));
        let _ = std::fs::remove_file(&part);
        log_info!("capture background: a still {w}x{h} in {:.2} s", started.elapsed().as_secs_f32(), w = w, h = h);
        return kept;
    }
    loop_video(o, plan, &way(stops, recorded), (w, h), &dir, done, total, cancel, started)
}

/// The time a picture of the last loop made took, all in (microseconds; 0: none made yet): what the next one's is told from.
static LAST_EACH: AtomicU32 = AtomicU32::new(0);

/// How long a loop of `seconds` takes to make, seconds: from the last one made, else from how long its picture takes to draw (`each`, ms).
fn takes(seconds: f32, each: Option<f32>) -> Option<f32> {
    let last = LAST_EACH.load(Ordering::Relaxed);
    let each = if last > 0 { last as f32 / 1000.0 } else { each? * 1.15 + 1.0 };
    Some(seconds * FPS as f32 * each / 1000.0)
}

/// Seconds as a person says them: to the second under a minute, to five above, minutes and seconds.
fn said(seconds: f32) -> String {
    let s = seconds.max(1.0).round() as u32;
    if s < 60 {
        return orbiters_i18n::tr!("{seconds} s", seconds = s);
    }
    let s = (s + 2) / 5 * 5;
    if s % 60 == 0 { orbiters_i18n::tr!("{minutes} min", minutes = s / 60) } else { orbiters_i18n::tr!("{minutes} min {seconds} s", minutes = s / 60, seconds = s % 60) }
}

#[allow(clippy::too_many_arguments)]
fn loop_video(
    o: &mut Offline,
    plan: Plan,
    way: &Way,
    (w, h): (u32, u32),
    dir: &Path,
    done: &AtomicU32,
    total: &AtomicU32,
    cancel: &AtomicBool,
    started: std::time::Instant,
) -> anyhow::Result<String> {
    let frames = (way.seconds() * FPS as f32).round() as u32;
    total.store(frames, Ordering::Relaxed);
    let part = dir.join(format!(".capture-{}.mp4", std::process::id()));
    let mut drawing = std::time::Duration::ZERO;
    encode(&part, (w, h), frames, done, cancel, |i| {
        let Some(pose) = way.at(i as f32 / frames as f32 * way.seconds()) else { return Ok(None) };
        let at = std::time::Instant::now();
        let img = o.draw(&camera(&pose, (w, h)), dof_of(&plan, pose.focus))?;
        drawing += at.elapsed();
        Ok(Some(img.pixels))
    })?;
    let kept = crate::wallpaper_picture::keep_video(&part).map_err(|e| anyhow::anyhow!("{e}"));
    let _ = std::fs::remove_file(&part);
    let took = started.elapsed().as_secs_f32();
    LAST_EACH.store((took * 1e6 / frames.max(1) as f32) as u32, Ordering::Relaxed);
    log_info!("capture background: {frames} pictures {w}x{h} in {took:.1} s, {:.1} ms a picture drawn", drawing.as_secs_f32() * 1000.0 / frames.max(1) as f32, frames = frames, w = w, h = h, took = took);
    kept
}

/// The video at `part` of the `frames` pictures `draw` gives (RGBA, `w` by `h`; none ends it), encoded on a thread of its own while the next
/// one is drawn. Nothing stays at `part` when it was stopped or failed.
#[cfg(any(windows, target_os = "macos"))]
fn encode(
    part: &Path,
    (w, h): (u32, u32),
    frames: u32,
    done: &AtomicU32,
    cancel: &AtomicBool,
    mut draw: impl FnMut(u32) -> anyhow::Result<Option<Vec<u8>>>,
) -> anyhow::Result<()> {
    use orbiters_video::encoder::EncoderConfig;
    // Left by a session that ended while it made one: a Mac's encoder writes over nothing.
    let _ = std::fs::remove_file(part);
    // About 0.12 bits a pixel a picture: a soft, slow picture needs no more (16 s at 1080p is some 15 MB).
    let bitrate = ((w * h * FPS) as f32 * 0.12) as u32;
    // `None` ends the video, a hang-up without it leaves it.
    let (tx, rx) = mpsc::sync_channel::<Option<Vec<u8>>>(3);
    let path = part.to_path_buf();
    let encoding = std::thread::Builder::new()
        .name("capture-background-video".into()) // i18n: not shown
        .spawn(move || -> anyhow::Result<()> {
            let _working = crate::pages::Working::begin();
            let config = EncoderConfig { path, out_width: w, out_height: h, fps: FPS, bitrate_bps: bitrate.max(1_000_000), with_audio: false, fragmented: false };
            #[cfg(windows)]
            let mut encoder = orbiters_video::encoder::MfEncoder::open(config, None)?;
            #[cfg(target_os = "macos")]
            let mut encoder = orbiters_video::encoder::AvEncoder::open(config)?;
            let crop = orbiters_core::video::CropRect { x: 0, y: 0, width: w, height: h };
            let each = 10_000_000 / FPS as i64;
            let mut i = 0i64;
            while let Ok(picture) = rx.recv() {
                let Some(pixels) = picture else { return encoder.finalize().map(|_| ()) };
                encoder.write_rgba_frame(&pixels, w, h, w as usize * 4, false, crop, i * each, each)?;
                i += 1;
            }
            Ok(())
        })?;
    let mut drawn = Ok(());
    for i in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            drawn = Err(anyhow::anyhow!("{}", tr("Stopped.")));
            break;
        }
        match draw(i) {
            Ok(Some(pixels)) => {
                // Its thread ended: it says why below.
                if tx.send(Some(pixels)).is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                drawn = Err(e);
                break;
            }
        }
        done.store(i + 1, Ordering::Relaxed);
    }
    if drawn.is_ok() {
        let _ = tx.send(None);
    }
    drop(tx);
    let encoded = encoding.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the video's thread"))); // i18n: not shown
    drawn.and(encoded).inspect_err(|_| {
        let _ = std::fs::remove_file(part);
    })
}

/// Never asked for here ([`can_move`]).
#[cfg(not(any(windows, target_os = "macos")))]
fn encode(_: &Path, _: (u32, u32), _: u32, _: &AtomicU32, _: &AtomicBool, _: impl FnMut(u32) -> anyhow::Result<Option<Vec<u8>>>) -> anyhow::Result<()> {
    anyhow::bail!("no encoder here") // i18n: not shown
}

/// A stop of the list, told apart from the others however they are ordered.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    id: u64,
    stop: Stop,
}

/// A click in the picture whose distance is being found.
struct Click {
    number: u64,
    /// The point of view clicked in, where (0 to 1 across and down), and when.
    from: Stop,
    at: Pos2,
    since: f64,
}

/// The step, while open.
struct Step {
    dir: PathBuf,
    title: String,
    plan: Plan,
    worker: Option<Worker>,
    seen: Option<Seen>,
    /// The point of view the picture is of, what it turns about when moved (metres ahead), and which recorded view it is (none: one's own).
    current: Option<Stop>,
    ahead: f32,
    view: Option<usize>,
    /// The stops in their order, the one shown, and the next one's number.
    stops: Vec<Kept>,
    selected: Option<u64>,
    next: u64,
    /// Their small pictures, and what each was last asked for.
    small: HashMap<u64, egui::TextureHandle>,
    small_asked: HashMap<u64, (Stop, Plan)>,
    /// The picture shown and what it shows; what was last asked.
    texture: Option<(Look, egui::TextureHandle)>,
    asked: Option<Look>,
    click: Option<Click>,
    /// The loop plays in the picture, since when.
    playing: Option<f64>,
    way: Option<(Vec<Stop>, Way)>,
    /// How long a picture of the background takes, asked for at this size, and as found (ms).
    timed: Option<(u32, u32)>,
    each: Option<f32>,
    /// It was moved or clicked: the hint has done its work.
    touched: bool,
    dragged: Option<u64>,
    /// A stop was just added: the list goes to it.
    added: bool,
    /// Where the picture was drawn last (screenshots click in it).
    art: Rect,
    making: bool,
    error: Option<String>,
}

static STEP: Mutex<Option<Step>> = Mutex::new(None);

impl Step {
    fn new(dir: PathBuf, title: String) -> Self {
        Self {
            dir,
            title,
            plan: Plan::default(),
            worker: None,
            seen: None,
            current: None,
            ahead: 3.0,
            view: None,
            stops: Vec::new(),
            selected: None,
            next: 1,
            small: HashMap::new(),
            small_asked: HashMap::new(),
            texture: None,
            asked: None,
            click: None,
            playing: None,
            way: None,
            timed: None,
            each: None,
            touched: false,
            dragged: None,
            added: false,
            art: Rect::NOTHING,
            making: false,
            error: None,
        }
    }

    /// Shows `stop`; `view`: the recorded one it is.
    fn go(&mut self, stop: Stop, view: Option<usize>) {
        self.current = Some(stop);
        self.view = view;
        self.playing = None;
        self.ahead = looked(&stop).focus.min(path::AROUND);
    }

    /// `stop` at the end of the list, the one shown now.
    fn keep(&mut self, stop: Stop) {
        self.stops.push(Kept { id: self.next, stop });
        self.selected = Some(self.next);
        self.next += 1;
        self.added = true;
    }

    fn remove(&mut self, id: u64) {
        self.stops.retain(|k| k.id != id);
        self.small.remove(&id);
        self.small_asked.remove(&id);
        if self.selected == Some(id) {
            self.selected = None;
            // Its point goes with it: the view stays.
            if let Some(c) = self.current.as_mut() {
                c.point = None;
            }
        }
    }

    /// A click found what it is on, `depth` metres ahead: a stop there, or the one shown focused there when it had no point of its own; for a
    /// still picture, its focus.
    fn focus_on(&mut self, click: &Click, depth: f32, shape: f32) {
        let at = looked(&click.from);
        let stop = Stop { point: Some(point_at(&at, shape, click.at, depth)), focus: depth, ..click.from };
        if self.plan.moves {
            let selected = self.selected;
            match self.stops.iter_mut().find(|k| Some(k.id) == selected && k.stop.point.is_none() && k.stop.stands_with(&stop)) {
                Some(k) => k.stop = stop,
                None => self.keep(stop),
            }
        }
        if self.current.is_some_and(|c| c.stands_with(&stop)) {
            self.current = Some(stop);
        }
    }

    /// What the background is made of: the stops, or without one (and for a still picture) the view shown.
    fn goes_through(&self) -> Vec<Stop> {
        if self.plan.moves && !self.stops.is_empty() { self.stops.iter().map(|k| k.stop).collect() } else { self.current.into_iter().collect() }
    }

    /// The way of its loop, found again when what it goes through changed.
    fn way(&mut self) -> Option<&Way> {
        let stops = self.goes_through();
        let recorded = self.seen.as_ref()?.recorded.clone();
        if stops.is_empty() {
            return None;
        }
        if self.way.as_ref().is_none_or(|(of, _)| *of != stops) {
            let found = way(&stops, &recorded);
            self.way = Some((stops, found));
        }
        self.way.as_ref().map(|(_, w)| w)
    }

    /// What the picture is to show now.
    fn look(&mut self, now: f64) -> Option<Look> {
        let plan = self.plan;
        if let Some(since) = self.playing {
            let pose = self.way()?.at((now - since) as f32)?;
            return Some(Look { pose, auto: false, plan });
        }
        let stop = self.current?;
        Some(Look { pose: looked(&stop), auto: stop.point.is_none(), plan })
    }

    /// Which recorded view `stop` is taken from.
    fn view_of(&self, stop: &Stop) -> Option<usize> {
        let s = self.seen.as_ref()?;
        s.views.iter().position(|v| v.stands_with(stop)).or_else(|| s.opening.stands_with(stop).then_some(s.start))
    }

    /// Takes in what its thread has made. The background's kept name, once it is.
    fn take_given(&mut self, ctx: &egui::Context, shape: f32) -> Option<String> {
        let given = self.worker.as_ref().map(|w| std::mem::take(&mut *w.given.locked())).unwrap_or_default();
        match given.ready {
            Some(Ok(seen)) => {
                self.go(seen.opening, Some(seen.start));
                self.seen = Some(seen);
            }
            Some(Err(e)) => self.error = Some(e),
            None => {}
        }
        self.each = given.each.or(self.each);
        if let Some((look, image)) = given.shown {
            // What is in the middle, for the view shown and the stops kept of it.
            if let Some(c) = self.current.as_mut().filter(|c| look.auto && c.point.is_none() && c.eye == look.pose.eye && c.yaw == look.pose.yaw && c.pitch == look.pose.pitch) {
                c.focus = look.pose.focus;
                let c = *c;
                for k in self.stops.iter_mut().filter(|k| k.stop.point.is_none() && k.stop.stands_with(&c)) {
                    k.stop.focus = c.focus;
                }
            }
            match self.texture.as_mut() {
                Some((shown, t)) => {
                    t.set(image, egui::TextureOptions::LINEAR);
                    *shown = look;
                }
                None => self.texture = Some((look, ctx.load_texture("orbiters-capture-background", image, egui::TextureOptions::LINEAR))), // i18n: not shown
            }
        }
        for (id, stop, plan, image) in given.small {
            if self.small_asked.get(&id) == Some(&(stop, plan)) {
                self.small.insert(id, ctx.load_texture("orbiters-capture-background-stop", image, egui::TextureOptions::LINEAR)); // i18n: not shown
            }
        }
        if let Some((number, depth)) = given.under {
            if let Some(click) = self.click.take_if(|c| c.number == number) {
                if let Some(depth) = depth {
                    self.focus_on(&click, depth, shape);
                }
            }
        }
        match given.made? {
            Ok(name) => Some(name),
            Err(e) => {
                self.making = false;
                self.error = Some(e);
                None
            }
        }
    }

    /// Asks for what is to be drawn, once each: the picture `size`, the stops' own, and how long one of the background's `full` takes.
    fn ask_for(&mut self, now: f64, size: (u32, u32), full: (u32, u32), ppp: f32) {
        if self.making || self.seen.is_none() {
            return;
        }
        let look = self.look(now);
        let Some(w) = &self.worker else { return };
        if let Some(look) = look.filter(|l| self.asked.is_none_or(|a| !l.same(&a))) {
            w.ask(Ask::View(look, size));
            self.asked = Some(look);
        }
        if !self.plan.moves {
            return;
        }
        for k in &self.stops {
            if self.small_asked.get(&k.id) != Some(&(k.stop, self.plan)) {
                let h = CARD_H * ppp;
                let shape = full.0 as f32 / full.1 as f32;
                w.ask(Ask::Small(k.id, k.stop, self.plan, (((h * shape).round() as u32).max(2), (h.round() as u32).max(2))));
                self.small_asked.insert(k.id, (k.stop, self.plan));
            }
        }
        if self.timed != Some(full) && self.texture.is_some() {
            w.ask(Ask::Time(self.plan, full));
            self.timed = Some(full);
        }
    }
}

/// Opens the step for the 3D capture in `dir` (its title for the step's head).
pub fn open(ctx: &egui::Context, dir: PathBuf, title: String) {
    if let Ok(mut s) = STEP.lock() {
        *s = Some(Step::new(dir, title));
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

/// Screenshots and tests: whether its picture shows what it is to show, every stop has its own, and no click waits.
pub fn previewed() -> bool {
    let Ok(mut s) = STEP.lock() else { return false };
    let Some(step) = s.as_mut() else { return false };
    let look = step.look(0.0);
    let small = !step.plan.moves || step.stops.iter().all(|k| step.small.contains_key(&k.id) && step.small_asked.get(&k.id) == Some(&(k.stop, step.plan)));
    small && step.click.is_none() && look.is_some_and(|l| step.texture.as_ref().is_some_and(|(shown, _)| l.same(shown)))
}

/// Screenshots: where its picture is, how many stops it has, how many views there are.
pub fn staged() -> (Rect, usize, usize) {
    STEP.lock().ok().and_then(|s| s.as_ref().map(|s| (s.art, s.stops.len(), s.seen.as_ref().map_or(0, |s| s.views.len())))).unwrap_or((Rect::NOTHING, 0, 0))
}

/// The heights of the step's rows, and the width of its column of choices.
const HEAD_H: f32 = 56.0;
const VIEWS_H: f32 = 36.0;
const STOPS_HEAD_H: f32 = 22.0;
const CARD_H: f32 = 64.0;
const FOOT_H: f32 = 36.0;
const COLUMN: f32 = 300.0;

/// The step's panel and its picture in a window of `size` for a picture of `shape` (width over height), with room for the stops (`moves`) or not.
fn layout(size: egui::Vec2, shape: f32, moves: bool) -> (egui::Vec2, egui::Vec2) {
    let most = vec2((size.x - 24.0).min(1320.0), (size.y - 24.0).min(900.0)) - vec2(44.0, 44.0);
    let below = 10.0 + VIEWS_H + if moves { 10.0 + STOPS_HEAD_H + 6.0 + CARD_H } else { 0.0 } + 16.0 + FOOT_H;
    let h = (most.y - HEAD_H - below).max(120.0);
    let w = (h * shape).min(most.x - COLUMN - 24.0);
    let art = vec2(w, w / shape);
    // The choices beside it are 330 high at the most.
    let inner = vec2(w + 24.0 + COLUMN, HEAD_H + (art.y + below).max(330.0 + 16.0 + FOOT_H));
    (inner + vec2(44.0, 44.0), art)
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
    let now = ctx.input(|i| i.time);
    let full = size_for(viewport.size() * ppp);
    let shape = full.0 as f32 / full.1 as f32;
    let (panel_size, art_size) = layout(viewport.size(), shape, step.plan.moves);
    let size = (((art_size.x * ppp).round() as u32).max(2), ((art_size.y * ppp).round() as u32).max(2));
    if step.worker.is_none() {
        step.worker = Some(Worker::start(ctx, step.dir.clone(), (gpu.device.clone(), gpu.queue.clone())));
    }
    // The background made: it is the window's now.
    if let Some(name) = step.take_given(ctx, shape) {
        super::set_background::kept(ctx, name);
        *guard = None;
        return;
    }
    let mut close = false;
    let mut go = false;
    orbiters_ui::front::area(ctx, Id::unique("capture-background-step"), Order::Foreground, true).fixed_pos(viewport.min).show(ctx, |ui| {
        ui.set_min_size(viewport.size());
        let scrim = ui.interact(viewport, Id::unique("capture-background-scrim"), Sense::click());
        let behind = orbiters_ui::glass::page(ui.painter(), Id::unique("capture-background-glass"), viewport, Color32::from_black_alpha(180), 1.0);
        let panel = Rect::from_center_size(viewport.center(), panel_size);
        // A press beside it closes it when nothing would be lost by it.
        let beside = scrim.clicked() && ctx.pointer_interact_pos().is_some_and(|p| !panel.contains(p)) && step.stops.is_empty();
        if !step.making && (beside || ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
            close = true;
        }
        let _words = theme::wear(&behind.window(ui.painter(), panel, 18.0).tokens());
        // What is in the panel is no press beside it.
        ui.interact(panel, Id::unique("capture-background-panel"), Sense::click());
        let inner = panel.shrink(22.0);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, inner.left_top(), Align2::LEFT_TOP, &Txt::new(tr("Set as background"), 17.0).weight(weight::SEMIBOLD).color(theme::fg()), inner.width());
        widgets::text_truncated(&p, inner.left_top() + vec2(0.0, 26.0), Align2::LEFT_TOP, &Txt::new(&step.title, 12.5).color(theme::fg_3()), inner.width());

        let art = Rect::from_min_size(inner.left_top() + vec2(0.0, HEAD_H), art_size);
        step.art = art;
        picture(ui, step, art, shape, size, now);
        let views_r = Rect::from_min_size(art.left_bottom() + vec2(0.0, 10.0), vec2(art.width(), VIEWS_H));
        views_row(ui, step, views_r);
        if step.plan.moves {
            let r = Rect::from_min_size(views_r.left_bottom() + vec2(0.0, 10.0), vec2(art.width(), STOPS_HEAD_H + 6.0 + CARD_H));
            stops_row(ui, step, r, shape, now);
        }

        // The choices, beside it: one column, no scroll.
        let col = Rect::from_min_max(pos2(art.right() + 24.0, art.top()), pos2(inner.right(), inner.bottom() - FOOT_H - 16.0));
        let mut cu = ui.new_child(UiBuilder::new().max_rect(col).id_salt("capture-background-choices"));
        cu.add_enabled_ui(!step.making, |ui| choices(ui, &mut step.plan, col.width()));

        // Below: how long it is and takes, how far it got, or why not; and the two buttons.
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - FOOT_H), inner.max);
        let mut bu = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("capture-background-buttons").layout(egui::Layout::right_to_left(egui::Align::Center)));
        let can = step.seen.is_some() && !step.making;
        if Button::new(tr("Set as background")).variant(Variant::Primary).size(Size::Sm).enabled(can).id_salt("capture-background-go").show(&mut bu).clicked() && can {
            go = true;
        }
        bu.add_space(8.0);
        let cancel = if step.making { tr("Stop") } else { tr("Cancel") };
        if Button::new(cancel).variant(Variant::Ghost).size(Size::Sm).id_salt("capture-background-cancel").show(&mut bu).clicked() {
            if let (true, Some(w)) = (step.making, &step.worker) {
                w.cancel.store(true, Ordering::Relaxed);
            } else {
                close = true;
            }
        }
        foot_line(&p, step, foot.with_max_x(bu.min_rect().left() - 16.0), art.width());
        if step.making {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    });
    if go {
        step.error = None;
        step.making = true;
        step.playing = None;
        let stops = step.goes_through();
        if let Some(w) = &step.worker {
            w.cancel.store(false, Ordering::Relaxed);
            w.done.store(0, Ordering::Relaxed);
            w.total.store(0, Ordering::Relaxed);
            w.ask(Ask::Make(step.plan, stops, full));
        }
    }
    if close {
        *guard = None;
        return;
    }
    step.ask_for(now, size, full, ppp);
    if step.playing.is_some() {
        ctx.request_repaint();
    }
}

/// The step's last line: how long its loop is and takes to make, how far that got, or why it could not be.
fn foot_line(p: &egui::Painter, step: &mut Step, foot: Rect, width: f32) {
    let moves = step.plan.moves;
    if step.making {
        let (done, total) = step.worker.as_ref().map_or((0, 0), |w| (w.done.load(Ordering::Relaxed), w.total.load(Ordering::Relaxed)));
        let k = if total > 0 { done as f32 / total as f32 } else { 0.0 };
        let bar = Rect::from_min_size(pos2(foot.left(), foot.bottom() - 8.0), vec2(width.min(foot.width()), 6.0));
        p.rect_filled(bar, theme::radius(3.0), theme::white(0.08));
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * k, 6.0)), theme::radius(3.0), theme::accent());
        let label = if moves { orbiters_i18n::tr!("Making its loop… {percent} %", percent = format!("{:.0}", k * 100.0)) } else { tr("Making its picture…").to_string() };
        widgets::text_truncated(p, bar.left_top() - vec2(0.0, 6.0), Align2::LEFT_BOTTOM, &Txt::new(label, 12.0).color(theme::fg_2()), bar.width());
        return;
    }
    let at = pos2(foot.left(), foot.center().y);
    if let Some(e) = &step.error {
        widgets::text_truncated(p, at, Align2::LEFT_CENTER, &Txt::new(e, 12.0).color(theme::DANGER), foot.width());
        return;
    }
    let each = step.each;
    let Some(length) = step.way().map(Way::seconds).filter(|_| moves) else { return };
    let text = match takes(length, each) {
        Some(t) => orbiters_i18n::tr!("A loop of {length}, made in about {time}.", length = said(length), time = said(t)),
        None => orbiters_i18n::tr!("A loop of {length}.", length = said(length)),
    };
    widgets::text_truncated(p, at, Align2::LEFT_CENTER, &Txt::new(text, 12.5).color(theme::fg_2()), foot.width());
}

/// A stop's number, white on dark; `on`: the one shown.
fn number(p: &egui::Painter, at: Pos2, n: usize, on: bool) {
    p.circle_filled(at, 10.0, if on { theme::accent() } else { theme::black(0.7) });
    p.circle_stroke(at, 10.0, egui::Stroke::new(1.5, Color32::WHITE));
    widgets::text(p, at, Align2::CENTER_CENTER, &Txt::new(n.to_string(), 10.5).weight(weight::SEMIBOLD).color(Color32::WHITE));
}

/// The picture: the capture from the point of view shown, moved as the 3D view is, focused where it is clicked, or the loop playing.
fn picture(ui: &mut Ui, step: &mut Step, art: Rect, shape: f32, size: (u32, u32), now: f64) {
    let ctx = ui.ctx().clone();
    let p = ui.painter().with_clip_rect(art.intersect(ui.clip_rect()));
    let live = step.seen.is_some() && !step.making;
    let resp = ui.interact(art, Id::unique("capture-background-picture"), if live { Sense::click_and_drag() } else { Sense::hover() });
    let resp = resp.on_hover_cursor(if live { egui::CursorIcon::Crosshair } else { egui::CursorIcon::Default });
    p.rect_filled(art, theme::radius(12.0), theme::ink_950());
    match &step.texture {
        Some((_, t)) => paint::squircle_texture(&p, art, [theme::squircle(12.0); 4], t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE),
        None if step.error.is_none() => orbiters_ui::feedback::spinner(&p, art.center(), 10.0, 2.2, theme::fg_3()),
        None => {}
    }
    if !live {
        return;
    }
    if step.playing.is_some() {
        // A click stops the loop; a drag takes the camera where it is: a point of view of the person's own.
        if resp.drag_started() {
            if let Some(l) = step.look(now) {
                step.go(Stop { eye: l.pose.eye, yaw: l.pose.yaw, pitch: l.pose.pitch, fov_y: l.pose.fov_y, focus: l.pose.focus, point: None }, None);
                step.selected = None;
            }
        } else if resp.clicked() {
            step.playing = None;
        }
    } else if let Some(c) = step.current.as_mut() {
        if super::splats::fly(ui, &resp, art, size.1, &mut c.eye, &mut c.yaw, &mut c.pitch, c.fov_y, &mut step.ahead) {
            c.point = None;
            step.view = None;
            step.selected = None;
            step.touched = true;
        }
        if let (true, Some(at)) = (resp.clicked(), resp.interact_pointer_pos()) {
            let at = pos2(((at.x - art.left()) / art.width()).clamp(0.0, 1.0), ((at.y - art.top()) / art.height()).clamp(0.0, 1.0));
            step.next += 1;
            let from = *c;
            step.click = Some(Click { number: step.next, from, at, since: now });
            step.touched = true;
            if let Some(w) = &step.worker {
                w.ask(Ask::Under(step.next, Look { pose: looked(&from), auto: false, plan: step.plan }, size, [at.x * size.0 as f32, at.y * size.1 as f32]));
            }
        }
    }
    let on = |at: Pos2| art.min + vec2(at.x * art.width(), at.y * art.height());
    // The points in focus from here.
    if let (Some(c), None) = (step.current, step.playing) {
        let pose = looked(&c);
        if step.plan.moves {
            for (i, k) in step.stops.iter().enumerate().filter(|(_, k)| k.stop.stands_with(&c)) {
                if let Some(at) = k.stop.point.and_then(|pt| seen_at(&pose, shape, pt)) {
                    number(&p, on(at), i + 1, step.selected == Some(k.id));
                }
            }
        } else if let Some(at) = c.point.and_then(|pt| seen_at(&pose, shape, pt)) {
            p.circle_stroke(on(at), 11.0, egui::Stroke::new(3.5, theme::black(0.5)));
            p.circle_stroke(on(at), 11.0, egui::Stroke::new(1.5, Color32::WHITE));
        }
    }
    if let Some(c) = &step.click {
        let k = ((now - c.since) / 0.35).min(1.0) as f32;
        p.circle_stroke(on(c.at), 22.0 - 11.0 * k, egui::Stroke::new(1.5, theme::white(0.4 + 0.6 * k)));
        ctx.request_repaint();
    }
    // Play, bottom left.
    if step.plan.moves {
        let r = Rect::from_min_size(pos2(art.left() + 12.0, art.bottom() - 48.0), vec2(36.0, 36.0));
        let (glyph, label) = if step.playing.is_some() { (icons::PAUSE, mark("Stop the loop")) } else { (icons::PLAY, mark("Play the loop")) };
        if IconButton::new(glyph, label).size(36.0, 16.0).backdrop(theme::black(0.6)).id_salt("capture-background-play").show_at(ui, r).clicked() {
            step.playing = if step.playing.is_some() {
                None
            } else {
                // From the stop shown.
                let i = step.selected.and_then(|id| step.stops.iter().position(|k| k.id == id)).unwrap_or(0);
                step.way().map(|w| now - f64::from(w.rests_at(i)))
            };
        }
    }
    // How, until the person did.
    let k = anim::toggle(&ctx, Id::unique("capture-background-hint"), !step.touched && step.playing.is_none() && step.texture.is_some(), Spring::SOFT).clamp(0.0, 1.0);
    if k > 0.01 {
        let t = Txt::new(tr("Click to focus there · drag to look around · scroll to come closer · WASD to fly"), 11.5).color(theme::fg_2());
        let tw = widgets::text_size(ui, &t).x.min(art.width() - 60.0);
        let mut p = p.clone();
        p.multiply_opacity(k);
        let r = Rect::from_center_size(pos2(art.center().x, art.top() + 27.0), vec2(tw + 28.0, 30.0));
        p.rect_filled(r, theme::radius(15.0), theme::black(0.6));
        widgets::text_truncated(&p, r.center(), Align2::CENTER_CENTER, &t, tw);
    }
}

/// All the views it was captured from, one slider: the picture follows it; then the one shown kept as a stop.
fn views_row(ui: &mut Ui, step: &mut Step, r: Rect) {
    let Some(seen) = step.seen.clone() else { return };
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let n = seen.views.len();
    let mut right = r.right();
    if step.plan.moves {
        let b = Button::new(tr("Keep this view")).icon(icons::PLUS).size(Size::Sm).enabled(!step.making).id_salt("capture-background-keep");
        let w = b.desired_width(ui);
        let at = Rect::from_center_size(pos2(right - w * 0.5, r.center().y), vec2(w, 32.0));
        if b.show_at(ui, at).clicked() {
            if let Some(c) = step.current {
                step.playing = None;
                step.keep(c);
                step.touched = true;
            }
        }
        right = at.left() - 12.0;
    }
    let label = match step.view {
        Some(i) => orbiters_i18n::tr!("View {n} of {total}", n = i + 1, total = n),
        None => tr("Your own view").to_string(),
    };
    let label_w = 116.0;
    widgets::text_truncated(&p, pos2(right, r.center().y), Align2::RIGHT_CENTER, &Txt::new(label, 12.5).color(theme::fg_2()), label_w);
    let track = Rect::from_min_max(r.min, pos2(right - label_w - 12.0, r.bottom()));
    widgets::note_control(&ctx, "capture-background-views", track, !step.making);
    let resp = ui.interact(track, Id::unique("capture-background-views"), if step.making || n < 2 { Sense::hover() } else { Sense::click_and_drag() });
    let mut to = None;
    if let (true, Some(at)) = (resp.is_pointer_button_down_on() || resp.dragged(), resp.interact_pointer_pos()) {
        let t = ((at.x - track.left() - 9.0) / (track.width() - 18.0)).clamp(0.0, 1.0);
        to = Some((t * (n - 1) as f32).round() as usize);
    }
    if resp.hovered() && ctx.memory(|m| m.focused().is_none()) && !step.making {
        let by = ctx.input(|i| i64::from(i.key_pressed(egui::Key::ArrowRight)) - i64::from(i.key_pressed(egui::Key::ArrowLeft)));
        if by != 0 {
            to = Some((step.view.unwrap_or(seen.start) as i64 + by).clamp(0, n as i64 - 1) as usize);
        }
    }
    if let Some(i) = to.filter(|i| step.view != Some(*i) || step.playing.is_some()) {
        // The view it opens on is at eye level, as the 3D view opens.
        step.go(if i == seen.start { seen.opening } else { seen.views[i] }, Some(i));
        step.selected = None;
        step.touched = true;
    }
    let x_of = |i: usize| track.left() + 9.0 + (track.width() - 18.0) * if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 };
    let bar = Rect::from_center_size(track.center(), vec2(track.width(), 6.0));
    p.rect_filled(bar, theme::radius(3.0), theme::white(0.09));
    // The views kept, marked on it.
    if step.plan.moves {
        for i in step.stops.iter().filter_map(|k| step.view_of(&k.stop)) {
            p.rect_filled(Rect::from_center_size(pos2(x_of(i), bar.center().y), vec2(4.0, 14.0)), theme::radius(2.0), theme::accent());
        }
    }
    let on = step.view.is_some() && step.playing.is_none();
    let t = anim::value(&ctx, Id::unique("capture-background-views-knob"), step.view.unwrap_or(seen.start) as f32 / (n.max(2) - 1) as f32, Spring::SNAPPY).clamp(0.0, 1.0);
    let hover = anim::toggle(&ctx, Id::unique("capture-background-views-hover"), resp.hovered() || resp.dragged(), Spring::SNAPPY);
    let knob = pos2(track.left() + 9.0 + (track.width() - 18.0) * t, bar.center().y);
    p.circle_filled(knob, 9.0 + hover, if on { Color32::WHITE } else { theme::mix(theme::ink_600(), Color32::WHITE, 0.45) });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// The stops in their order, dragged into another, each removed by its cross; more than fit scroll sideways.
fn stops_row(ui: &mut Ui, step: &mut Step, r: Rect, shape: f32, now: f64) {
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    widgets::text_truncated(&p, pos2(r.left(), r.top() + 0.5 * STOPS_HEAD_H), Align2::LEFT_CENTER, &Txt::new(tr("Stops"), 13.0).weight(weight::MEDIUM).color(theme::fg()), 160.0);
    let strip = Rect::from_min_max(pos2(r.left(), r.top() + STOPS_HEAD_H + 6.0), r.max);
    if step.stops.is_empty() {
        p.rect_filled(strip, theme::radius(12.0), theme::white(0.04));
        let text = tr("Click the picture to focus there, or keep a view. The camera goes slowly from one stop to the next, then back to the first.");
        let g = p.layout_job(Txt::new(text, 12.0).color(theme::fg_3()).line_height(17.0).job(strip.width() - 32.0));
        p.galley(pos2(strip.left() + 16.0, strip.center().y - 0.5 * g.size().y), g, theme::fg_3());
        return;
    }
    if step.stops.len() > 1 {
        widgets::text_truncated(&p, pos2(r.right(), r.top() + 0.5 * STOPS_HEAD_H), Align2::RIGHT_CENTER, &Txt::new(tr("Drag to change their order"), 12.0).color(theme::fg_3()), r.width() - 180.0);
    }
    let playing = step.playing.and_then(|since| step.way().map(|w| w.from_stop((now - since) as f32)));
    let card = vec2(CARD_H * shape.min(1.8), CARD_H);
    let each = card.x + 8.0;
    let n = step.stops.len();
    let (mut gone, mut shown, mut order) = (None, None, None);
    let mut su = ui.new_child(UiBuilder::new().max_rect(strip).id_salt("capture-background-stops"));
    if step.making {
        su.disable();
    }
    let added = std::mem::take(&mut step.added);
    egui::ScrollArea::horizontal().id_salt("capture-background-stops-scroll").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut su, |ui| {
        let (all, _) = ui.allocate_exact_size(vec2(each * n as f32 - 8.0, CARD_H), Sense::hover());
        let mut cards: Vec<(usize, Kept)> = step.stops.iter().copied().enumerate().collect();
        // The one in hand is drawn over the others.
        cards.sort_by_key(|(_, k)| step.dragged == Some(k.id));
        for (i, k) in cards {
            let id = Id::unique(("capture-background-stop", k.id));
            let x = anim::value(&ctx, id.with("x"), each * i as f32, Spring::SNAPPY);
            let mut at = Rect::from_min_size(pos2(all.left() + x, all.top()), card);
            let resp = ui.interact(at, id, Sense::click_and_drag());
            widgets::note_control(&ctx, &format!("capture-background-stop-{}", i + 1), at, true); // i18n: not shown
            if resp.drag_started() {
                step.dragged = Some(k.id);
            }
            if step.dragged == Some(k.id) {
                match (resp.dragged(), ctx.pointer_interact_pos()) {
                    (true, Some(pointer)) => {
                        let to = (((pointer.x - all.left()) / each).floor().max(0.0) as usize).min(n - 1);
                        if to != i {
                            order = Some((i, to));
                        }
                        let x = pointer.x.max(all.left() + 0.5 * card.x).min(all.left() + each * n as f32 - 8.0 - 0.5 * card.x);
                        at = Rect::from_center_size(pos2(x, at.center().y), card);
                    }
                    _ => step.dragged = None,
                }
            } else if resp.clicked() {
                shown = Some(k);
            }
            if added && i + 1 == n {
                ui.scroll_to_rect(at, None);
            }
            let p = ui.painter();
            let on = playing.map_or(step.selected == Some(k.id), |s| s == i);
            p.rect_filled(at, theme::radius(10.0), theme::ink_800());
            match step.small.get(&k.id) {
                Some(t) => {
                    // Cut at the sides when wider than the card.
                    let u = (card.x / card.y / shape).min(1.0);
                    paint::squircle_texture(p, at, [theme::squircle(10.0); 4], t.id(), Rect::from_center_size(pos2(0.5, 0.5), vec2(u, 1.0)), Color32::WHITE);
                }
                None => orbiters_ui::feedback::spinner(p, at.center(), 7.0, 2.0, theme::fg_3()),
            }
            if on {
                paint::stroke_squircle(p, at, theme::squircle(10.0), egui::Stroke::new(2.0, theme::accent()));
            }
            number(p, at.left_top() + vec2(15.0, 15.0), i + 1, on);
            let cross = Rect::from_min_size(pos2(at.right() - 26.0, at.top() + 4.0), vec2(22.0, 22.0));
            if IconButton::new(icons::X, mark("Remove this stop")).size(22.0, 11.0).backdrop(theme::black(0.6)).id_salt(("capture-background-stop-out", k.id)).show_at(ui, cross).clicked() {
                gone = Some(k.id);
            }
            resp.on_hover_cursor(if step.dragged == Some(k.id) { egui::CursorIcon::Grabbing } else { egui::CursorIcon::PointingHand });
        }
    });
    if let Some((from, to)) = order {
        let k = step.stops.remove(from);
        step.stops.insert(to, k);
    }
    if let Some(k) = shown {
        let view = step.view_of(&k.stop);
        step.go(k.stop, view);
        step.selected = Some(k.id);
    }
    if let Some(id) = gone {
        step.remove(id);
    }
}

/// The step's choices, one under the other in `width`: the camera, the depth blur, its kind, its lens's shape, its strength.
fn choices(ui: &mut Ui, plan: &mut Plan, width: f32) {
    let label = |ui: &mut Ui, text: &str| {
        let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(text, 13.0).weight(weight::MEDIUM).color(theme::fg()), width);
    };
    if can_move() {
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

    /// Batch 1222: a background that moves was Windows' only, though a Mac plays one and has an encoder. It is offered, and what is made
    /// opens as a video of its own pictures, in their colours; one stopped half way leaves no file.
    #[test]
    #[cfg(any(windows, target_os = "macos"))]
    fn a_background_that_moves_is_made_wherever_a_video_can_be() {
        assert_eq!(Plan::default().moves, orbiters_video::can_record(), "offered as it opens");
        if !can_move() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("orbiters-capture-loop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join(".capture.mp4");
        std::fs::write(&part, b"left by a session that ended").unwrap();
        let (done, cancel) = (AtomicU32::new(0), AtomicBool::new(false));
        let orange = [230u8, 120, 20, 255].repeat(320 * 180);
        encode(&part, (320, 180), FPS, &done, &cancel, |_| Ok(Some(orange.clone()))).expect("made");
        assert_eq!(done.load(Ordering::Relaxed), FPS);
        let first = crate::wallpaper_picture::first_frame(&part).expect("it plays here");
        assert_eq!(first.dimensions(), (320, 180));
        let p = first.get_pixel(160, 90).0;
        assert!(p[0].abs_diff(230) < 16 && p[1].abs_diff(120) < 16 && p[2].abs_diff(20) < 24, "its colours: {p:?}");
        // Stopped half way.
        let stopped = encode(&part, (320, 180), FPS, &done, &cancel, |i| {
            cancel.store(i == 5, Ordering::Relaxed);
            Ok(Some(orange.clone()))
        });
        assert!(stopped.is_err() && !part.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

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

    fn stop() -> Stop {
        Stop { eye: [1.0, 1.6, -2.0], yaw: 0.7, pitch: -0.1, fov_y: 1.0, focus: 3.0, point: None }
    }

    /// The point under a click is found where it was clicked, and is seen there again.
    #[test]
    fn a_click_s_point_is_seen_where_it_was_clicked() {
        let pose = looked(&stop());
        for at in [pos2(0.5, 0.5), pos2(0.1, 0.8), pos2(0.93, 0.2)] {
            let p = point_at(&pose, 1.6, at, 4.2);
            let again = seen_at(&pose, 1.6, p).unwrap();
            assert!((again - at).length() < 2e-3, "{at:?} {again:?}");
        }
        assert_eq!(seen_at(&pose, 1.6, [1.0 - 0.7f32.sin(), 1.6, -2.0 - 0.7f32.cos()]), None, "behind the camera");
    }

    /// Views kept and points clicked are one list: a click on a view just kept focuses it, another one from there is a stop of its own; removed,
    /// a stop is gone and the others keep their order.
    #[test]
    fn views_and_points_are_one_list_of_stops() {
        let mut step = Step::new(PathBuf::new(), String::new());
        step.plan.moves = true;
        step.go(stop(), None);
        step.keep(stop());
        let click = |x: f32| Click { number: 1, from: stop(), at: pos2(x, 0.5), since: 0.0 };
        step.focus_on(&click(0.2), 2.0, 1.6);
        assert_eq!(step.stops.len(), 1, "the view kept has its point now");
        assert!(step.stops[0].stop.point.is_some());
        step.focus_on(&click(0.8), 6.0, 1.6);
        step.keep(Stop { eye: [4.0, 1.6, 0.0], ..stop() });
        let ids: Vec<u64> = step.stops.iter().map(|k| k.id).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(step.goes_through().len(), 3);
        step.remove(ids[1]);
        assert_eq!(step.stops.iter().map(|k| k.id).collect::<Vec<_>>(), [ids[0], ids[2]]);
        // A still picture is of the view shown: its click is its focus, no stop.
        step.plan.moves = false;
        step.go(stop(), None);
        step.focus_on(&click(0.4), 2.5, 1.6);
        assert_eq!(step.stops.len(), 2);
        assert!(step.goes_through().len() == 1 && step.goes_through()[0].point.is_some());
    }

    /// The newest picture alone is drawn; a click is answered before it, a stop's own picture after it.
    #[test]
    fn the_newest_picture_is_drawn_and_a_click_first() {
        let look = |yaw: f32| Look { pose: looked(&Stop { yaw, ..stop() }), auto: true, plan: Plan::default() };
        let mut asked = vec![Ask::View(look(0.1), (4, 4)), Ask::Small(1, stop(), Plan::default(), (4, 4)), Ask::View(look(0.2), (4, 4)), Ask::Under(7, look(0.2), (4, 4), [1.0, 1.0])];
        assert!(matches!(next_of(&mut asked), Some(Ask::Under(7, ..))));
        assert!(matches!(next_of(&mut asked), Some(Ask::View(l, _)) if l == look(0.2)));
        assert!(matches!(next_of(&mut asked), Some(Ask::Small(1, ..))));
        assert!(next_of(&mut asked).is_none());
    }

    /// The panel fits the smallest window the app takes and a large one, the picture the background's shape.
    #[test]
    fn the_step_fits_every_window() {
        for size in [vec2(1040.0, 700.0), vec2(1280.0, 820.0), vec2(1920.0, 1080.0), vec2(1100.0, 1400.0), vec2(2560.0, 1080.0)] {
            for moves in [true, false] {
                let (panel, art) = layout(size, size.x / size.y, moves);
                assert!(panel.x <= size.x && panel.y <= size.y, "{size:?}: {panel:?}");
                assert!((art.x / art.y - size.x / size.y).abs() < 1e-3 && art.x > 440.0, "{size:?}: {art:?}");
            }
        }
    }

    #[test]
    fn a_time_is_said_as_a_person_says_it() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            assert_eq!((said(0.2), said(34.4), said(59.4)), ("1 s".into(), "34 s".into(), "59 s".into()));
            assert_eq!((said(61.0), said(83.0)), ("1 min".into(), "1 min 25 s".into()));
        });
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
